//! Semantic analysis: validation, name/slot resolution, and expression typing.
//!
//! Walks `main`'s statements, resolves every name occurrence to a stable local
//! ID, and assigns each declaration a JVM slot. Parameters occupy the low slots;
//! lexical scopes reclaim their slots on exit while `max_locals` retains the
//! high-water mark. `long`/`double` are **two slots wide**.
//!
//! Attribution records each expression's static type, selected operand
//! conversions and promoted type, statement-context conversions, and complete
//! resolved invocation facts. Lowering consumes those decisions while retaining
//! ownership of physical JVM forms. Sema also records verifier-local snapshots
//! at method entry and control-flow boundaries; branch-local declarations
//! remain an explicit unsupported boundary.

mod analyzer;
mod constants;

use constants::ConstantFact;
pub(crate) use constants::{BooleanFlow, PrimitiveConstant};

use std::borrow::Cow;

use crate::ast::{CompilationUnit, ExprId, JAVA_LANG_OBJECT, Name, PrimitiveType, Type};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::span::Span;

/// Stable identity of one local declaration within a method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalId(usize);

/// Semantic information recorded for one parameter or local declaration.
pub struct LocalInfo {
    pub name: String,
    pub declaration: Span,
    pub ty: Type,
    pub slot: u16,
}

/// Sema's classfile-independent view of one verifier-local entry. `Long` and
/// `Double` each consume two physical local slots but occupy one entry here.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum FrameLocal {
    Top,
    Integer,
    Float,
    Long,
    Double,
    Object(String),
}

/// Typed index into a method's verifier-local snapshot table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct FrameLocalsId(usize);

impl FrameLocalsId {
    pub(crate) fn index(self) -> usize {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn for_test(index: usize) -> Self {
        Self(index)
    }
}

struct StmtFrameLocals {
    entry: Option<FrameLocalsId>,
    exit: Option<FrameLocalsId>,
    attribution: StmtAttribution,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Conversion {
    source: PrimitiveType,
    target: PrimitiveType,
}

impl Conversion {
    fn new(source: PrimitiveType, target: PrimitiveType) -> Self {
        Self { source, target }
    }

    pub(crate) fn source(&self) -> PrimitiveType {
        self.source
    }

    pub(crate) fn target(&self) -> PrimitiveType {
        self.target
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct BinaryExpressionFacts {
    left: Conversion,
    right: Conversion,
    promoted_type: PrimitiveType,
}

impl BinaryExpressionFacts {
    pub(crate) fn left(&self) -> Conversion {
        self.left
    }

    pub(crate) fn right(&self) -> Conversion {
        self.right
    }

    pub(crate) fn promoted_type(&self) -> PrimitiveType {
        self.promoted_type
    }
}

/// Dense typed index into `ExprFacts::calls`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CallId(usize);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExpressionAttribution {
    Missing,
    Leaf,
    Operand(Conversion),
    Binary(BinaryExpressionFacts),
    Call(CallId),
}

enum DirectAttribution {
    Leaf,
    Operand(Conversion),
    Binary(BinaryExpressionFacts),
}

/// Compilation-unit expression facts indexed directly by `ExprId`, paired with
/// a dense append-only call table indexed by `CallId`.
struct ExprFacts {
    types: Vec<Option<Type>>,
    attributions: Vec<ExpressionAttribution>,
    constants: Vec<Option<ConstantFact>>,
    boolean_flows: Vec<Option<BooleanFlow>>,
    calls: Vec<ResolvedCall>,
}

impl ExprFacts {
    fn new(expr_count: usize) -> Self {
        Self {
            types: vec![None; expr_count],
            attributions: vec![ExpressionAttribution::Missing; expr_count],
            constants: vec![None; expr_count],
            boolean_flows: vec![None; expr_count],
            calls: Vec::new(),
        }
    }

    fn len(&self) -> usize {
        self.types.len()
    }

    fn record_common(
        &mut self,
        index: usize,
        ty: Type,
        constant: ConstantFact,
        boolean_flow: BooleanFlow,
    ) {
        match &self.types[index] {
            Some(previous) => assert_eq!(previous, &ty, "expression type changed between visits"),
            None => self.types[index] = Some(ty),
        }
        match self.constants[index] {
            None => self.constants[index] = Some(constant),
            Some(previous) => assert_eq!(
                previous, constant,
                "expression constant changed between visits"
            ),
        }
        match self.boolean_flows[index] {
            None => self.boolean_flows[index] = Some(boolean_flow),
            Some(previous) => assert_eq!(
                previous, boolean_flow,
                "expression boolean flow changed between visits"
            ),
        }
    }

    fn record_expr(
        &mut self,
        expr: ExprId,
        ty: Type,
        attribution: DirectAttribution,
        constant: ConstantFact,
        boolean_flow: BooleanFlow,
    ) {
        let index = expr.index();
        self.record_common(index, ty, constant, boolean_flow);
        let expected = match attribution {
            DirectAttribution::Leaf => ExpressionAttribution::Leaf,
            DirectAttribution::Operand(conversion) => ExpressionAttribution::Operand(conversion),
            DirectAttribution::Binary(facts) => ExpressionAttribution::Binary(facts),
        };
        match self.attributions[index] {
            ExpressionAttribution::Missing => self.attributions[index] = expected,
            previous => assert_eq!(
                previous, expected,
                "expression attribution changed between visits"
            ),
        }
    }

    fn record_call(
        &mut self,
        expr: ExprId,
        ty: Type,
        call: ResolvedCall,
        constant: ConstantFact,
        boolean_flow: BooleanFlow,
    ) {
        let index = expr.index();
        self.record_common(index, ty, constant, boolean_flow);
        match self.attributions[index] {
            ExpressionAttribution::Missing => {
                let id = CallId(self.calls.len());
                self.calls.push(call);
                self.attributions[index] = ExpressionAttribution::Call(id);
            }
            ExpressionAttribution::Call(id) => {
                assert_eq!(
                    &self.calls[id.0], &call,
                    "call resolution changed between visits"
                );
            }
            previous => {
                panic!("expression attribution changed between visits: {previous:?}");
            }
        }
    }

    fn expr_type(&self, expr: ExprId) -> &Type {
        self.types
            .get(expr.index())
            .and_then(Option::as_ref)
            .unwrap_or_else(|| panic!("sema did not record expression type for {expr:?}"))
    }

    fn expression_attribution(&self, expr: ExprId) -> ExpressionAttribution {
        *self
            .attributions
            .get(expr.index())
            .filter(|facts| **facts != ExpressionAttribution::Missing)
            .unwrap_or_else(|| panic!("sema did not record expression attribution for {expr:?}"))
    }

    fn operand_conversion(&self, expr: ExprId) -> Conversion {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Operand(conversion) => conversion,
            _ => panic!("expression {expr:?} has no attributed operand conversion"),
        }
    }

    fn binary(&self, expr: ExprId) -> BinaryExpressionFacts {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Binary(facts) => facts,
            _ => panic!("expression {expr:?} has no attributed binary operands"),
        }
    }

    fn call(&self, expr: ExprId) -> &ResolvedCall {
        match self.attributions.get(expr.index()) {
            Some(ExpressionAttribution::Call(id)) => &self.calls[id.0],
            _ => panic!("sema did not resolve call {expr:?}"),
        }
    }

    fn constant_fact(&self, expr: ExprId) -> ConstantFact {
        self.constants
            .get(expr.index())
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("sema did not record constant fact for {expr:?}"))
    }

    fn expr_constant(&self, expr: ExprId) -> Option<PrimitiveConstant> {
        self.constant_fact(expr).value()
    }

    fn boolean_flow(&self, expr: ExprId) -> BooleanFlow {
        self.boolean_flows
            .get(expr.index())
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("sema did not record boolean flow for {expr:?}"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CompoundAssignmentFacts {
    left: Conversion,
    right: Conversion,
    result: Conversion,
    promoted_type: PrimitiveType,
}

impl CompoundAssignmentFacts {
    pub(crate) fn left(&self) -> Conversion {
        self.left
    }

    pub(crate) fn right(&self) -> Conversion {
        self.right
    }

    pub(crate) fn result(&self) -> Conversion {
        self.result
    }

    pub(crate) fn promoted_type(&self) -> PrimitiveType {
        self.promoted_type
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum StmtAttribution {
    None,
    Assignment(Conversion),
    Compound(CompoundAssignmentFacts),
}

/// Analysis result for one method: ordered locals and occurrence resolution.
pub struct MethodInfo {
    /// Parameters followed by locals in declaration order.
    pub locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, LocalId>,
    frame_locals: Vec<Vec<FrameLocal>>,
    entry_frame_locals: FrameLocalsId,
    stmt_frame_locals: FxHashMap<Span, StmtFrameLocals>,
    /// High-water local-slot count, counting `long`/`double` as two.
    pub max_locals: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InvocationKind {
    Virtual,
    Special,
}

#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ResolvedStaticField {
    owner: Cow<'static, str>,
    member: Cow<'static, str>,
    descriptor: Cow<'static, str>,
    ty: Type,
}

impl ResolvedStaticField {
    fn new(
        owner: impl Into<Cow<'static, str>>,
        member: impl Into<Cow<'static, str>>,
        descriptor: impl Into<Cow<'static, str>>,
        ty: Type,
    ) -> Self {
        let descriptor = descriptor.into();
        assert!(type_descriptor_matches(&descriptor, &ty));
        Self {
            owner: owner.into(),
            member: member.into(),
            descriptor,
            ty,
        }
    }

    pub(crate) fn owner(&self) -> &str {
        &self.owner
    }

    pub(crate) fn member(&self) -> &str {
        &self.member
    }

    pub(crate) fn descriptor(&self) -> &str {
        &self.descriptor
    }

    pub(crate) fn ty(&self) -> &Type {
        &self.ty
    }
}

#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ResolvedInvocation {
    owner: Cow<'static, str>,
    member: Cow<'static, str>,
    kind: InvocationKind,
    descriptor: Cow<'static, str>,
    parameter_type: Option<Type>,
    return_type: Type,
}

impl ResolvedInvocation {
    fn new(
        owner: impl Into<Cow<'static, str>>,
        member: impl Into<Cow<'static, str>>,
        kind: InvocationKind,
        descriptor: impl Into<Cow<'static, str>>,
        parameter_type: Option<Type>,
        return_type: Type,
    ) -> Self {
        let descriptor = descriptor.into();
        assert!(method_descriptor_matches(
            &descriptor,
            parameter_type.as_ref(),
            &return_type
        ));
        Self {
            owner: owner.into(),
            member: member.into(),
            kind,
            descriptor,
            parameter_type,
            return_type,
        }
    }

    pub(crate) fn owner(&self) -> &str {
        &self.owner
    }

    pub(crate) fn member(&self) -> &str {
        &self.member
    }

    pub(crate) fn kind(&self) -> InvocationKind {
        self.kind
    }

    pub(crate) fn descriptor(&self) -> &str {
        &self.descriptor
    }

    pub(crate) fn parameter_types(&self) -> std::option::Iter<'_, Type> {
        self.parameter_type.iter()
    }

    pub(crate) fn return_type(&self) -> &Type {
        &self.return_type
    }
}

/// Complete classfile-independent selection for one source invocation. The
/// receiver field and method facts are resolved once; source spelling never
/// reaches lowering.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ResolvedCall {
    receiver: ResolvedStaticField,
    invocation: ResolvedInvocation,
    argument_conversion: ArgumentConversion,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ArgumentConversion {
    Primitive(Conversion),
    IdentityReference,
}

impl ResolvedCall {
    fn println(argument_type: Type, parameter_type: Type) -> Self {
        let argument_conversion =
            match (argument_type.as_primitive(), parameter_type.as_primitive()) {
                (Some(source), Some(target)) => {
                    ArgumentConversion::Primitive(Conversion::new(source, target))
                }
                (None, None) => {
                    assert_eq!(argument_type, parameter_type);
                    ArgumentConversion::IdentityReference
                }
                _ => panic!("unsupported primitive/reference println conversion"),
            };
        Self {
            receiver: ResolvedStaticField::new(
                "java/lang/System",
                "out",
                "Ljava/io/PrintStream;",
                Type::Class("java/io/PrintStream".into()),
            ),
            invocation: ResolvedInvocation::new(
                "java/io/PrintStream",
                "println",
                InvocationKind::Virtual,
                println_descriptor(&parameter_type),
                Some(parameter_type),
                Type::Void,
            ),
            argument_conversion,
        }
    }

    pub(crate) fn receiver(&self) -> &ResolvedStaticField {
        &self.receiver
    }

    pub(crate) fn invocation(&self) -> &ResolvedInvocation {
        &self.invocation
    }

    pub(crate) fn argument_conversion(&self) -> &ArgumentConversion {
        &self.argument_conversion
    }
}

fn println_descriptor(parameter_type: &Type) -> &'static str {
    match parameter_type.as_primitive() {
        Some(PrimitiveType::Int) => "(I)V",
        Some(PrimitiveType::Long) => "(J)V",
        Some(PrimitiveType::Float) => "(F)V",
        Some(PrimitiveType::Double) => "(D)V",
        Some(PrimitiveType::Char) => "(C)V",
        Some(PrimitiveType::Boolean) => "(Z)V",
        Some(PrimitiveType::Byte | PrimitiveType::Short) => {
            unreachable!("println parameter was not promoted to int")
        }
        None if parameter_type.is_string() => "(Ljava/lang/String;)V",
        None => unreachable!("unsupported resolved println parameter"),
    }
}

fn method_descriptor_matches(
    descriptor: &str,
    parameter_type: Option<&Type>,
    return_type: &Type,
) -> bool {
    let bytes = descriptor.as_bytes();
    let mut offset = 0;
    if bytes.get(offset) != Some(&b'(') {
        return false;
    }
    offset += 1;
    if let Some(parameter) = parameter_type
        && !consume_type_descriptor(bytes, &mut offset, parameter)
    {
        return false;
    }
    if bytes.get(offset) != Some(&b')') {
        return false;
    }
    offset += 1;
    consume_type_descriptor(bytes, &mut offset, return_type) && offset == bytes.len()
}

fn type_descriptor_matches(descriptor: &str, ty: &Type) -> bool {
    let mut offset = 0;
    consume_type_descriptor(descriptor.as_bytes(), &mut offset, ty) && offset == descriptor.len()
}

fn consume_type_descriptor(bytes: &[u8], offset: &mut usize, ty: &Type) -> bool {
    match ty {
        Type::Void => consume_descriptor_byte(bytes, offset, b'V'),
        Type::Primitive(primitive) => consume_descriptor_byte(
            bytes,
            offset,
            match primitive {
                PrimitiveType::Int => b'I',
                PrimitiveType::Long => b'J',
                PrimitiveType::Float => b'F',
                PrimitiveType::Double => b'D',
                PrimitiveType::Boolean => b'Z',
                PrimitiveType::Char => b'C',
                PrimitiveType::Byte => b'B',
                PrimitiveType::Short => b'S',
            },
        ),
        Type::Class(name) => {
            if !consume_descriptor_byte(bytes, offset, b'L') {
                return false;
            }
            let end = (*offset).saturating_add(name.len());
            if bytes.get(*offset..end) != Some(name.as_bytes()) {
                return false;
            }
            *offset = end;
            consume_descriptor_byte(bytes, offset, b';')
        }
        Type::Array(element) => {
            consume_descriptor_byte(bytes, offset, b'[')
                && consume_type_descriptor(bytes, offset, element)
        }
    }
}

fn consume_descriptor_byte(bytes: &[u8], offset: &mut usize, expected: u8) -> bool {
    if bytes.get(*offset) != Some(&expected) {
        return false;
    }
    *offset += 1;
    true
}

impl MethodInfo {
    pub fn local_id(&self, name: &Name) -> LocalId {
        *self.resolutions.get(&name.span).unwrap_or_else(|| {
            panic!(
                "sema did not resolve local occurrence `{}` at {:?}",
                name.text, name.span
            )
        })
    }

    pub fn local(&self, name: &Name) -> &LocalInfo {
        &self.locals[self.local_id(name).0]
    }

    pub fn slot(&self, name: &Name) -> u16 {
        self.local(name).slot
    }

    pub fn ty(&self, name: &Name) -> PrimitiveType {
        self.local(name).ty.primitive()
    }

    pub fn declared_type(&self, name: &Name) -> &Type {
        &self.local(name).ty
    }

    pub(crate) fn assignment_conversion(&self, span: Span) -> Conversion {
        match &self.stmt_facts(span).attribution {
            StmtAttribution::Assignment(conversion) => *conversion,
            _ => panic!("statement at {span:?} has no assignment conversion"),
        }
    }

    pub(crate) fn compound_assignment(&self, span: Span) -> CompoundAssignmentFacts {
        match &self.stmt_facts(span).attribution {
            StmtAttribution::Compound(facts) => *facts,
            _ => panic!("statement at {span:?} has no compound-assignment facts"),
        }
    }

    pub(crate) fn entry_frame_locals_id(&self) -> FrameLocalsId {
        self.entry_frame_locals
    }

    pub(crate) fn stmt_entry_frame_locals_id(&self, span: Span) -> Option<FrameLocalsId> {
        self.stmt_facts(span).entry
    }

    pub(crate) fn stmt_exit_frame_locals_id(&self, span: Span) -> Option<FrameLocalsId> {
        self.stmt_facts(span).exit
    }

    pub(crate) fn frame_locals_table(&self) -> &[Vec<FrameLocal>] {
        &self.frame_locals
    }

    fn stmt_facts(&self, span: Span) -> &StmtFrameLocals {
        self.stmt_frame_locals
            .get(&span)
            .unwrap_or_else(|| panic!("sema did not record statement facts at {span:?}"))
    }
}

/// Whole-program analysis result: compilation-unit expression facts and one
/// `MethodInfo` per method, in method order.
pub struct Analysis {
    arena_identity: (usize, usize),
    default_constructor: ResolvedInvocation,
    expr_facts: ExprFacts,
    pub(crate) methods: Vec<MethodInfo>,
}

/// Analyze a parsed compilation unit, assigning local slots for each method.
pub fn analyze(unit: &CompilationUnit) -> CompileResult<Analysis> {
    validate_class_shape(unit)?;
    let mut expr_facts = ExprFacts::new(unit.exprs.len());
    let main = analyzer::analyze_method(&unit.class.methods[0], &unit.exprs, &mut expr_facts)?;
    Ok(Analysis {
        arena_identity: unit.exprs.identity(),
        default_constructor: ResolvedInvocation::new(
            if unit.class.super_class == JAVA_LANG_OBJECT {
                Cow::Borrowed(JAVA_LANG_OBJECT)
            } else {
                Cow::Owned(unit.class.super_class.clone())
            },
            "<init>",
            InvocationKind::Special,
            "()V",
            None,
            Type::Void,
        ),
        expr_facts,
        methods: vec![main],
    })
}

impl Analysis {
    pub(crate) fn arena_identity(&self) -> (usize, usize) {
        self.arena_identity
    }

    pub(crate) fn default_constructor(&self) -> &ResolvedInvocation {
        &self.default_constructor
    }

    pub fn expr_type(&self, expr: ExprId) -> &Type {
        self.expr_facts.expr_type(expr)
    }

    pub(crate) fn operand_conversion(&self, expr: ExprId) -> Conversion {
        self.expr_facts.operand_conversion(expr)
    }

    pub(crate) fn binary(&self, expr: ExprId) -> BinaryExpressionFacts {
        self.expr_facts.binary(expr)
    }

    pub(crate) fn call(&self, expr: ExprId) -> &ResolvedCall {
        self.expr_facts.call(expr)
    }

    pub(crate) fn expr_constant(&self, expr: ExprId) -> Option<PrimitiveConstant> {
        self.expr_facts.expr_constant(expr)
    }

    pub(crate) fn boolean_flow(&self, expr: ExprId) -> BooleanFlow {
        self.expr_facts.boolean_flow(expr)
    }
}

fn validate_class_shape(unit: &CompilationUnit) -> CompileResult<()> {
    let methods = &unit.class.methods;
    if methods.is_empty() {
        return Err(Diagnostic::unsupported_semantic(
            unit.class.name_span,
            "the supported class must declare main(String[])",
        ));
    }

    for method in methods {
        let mut names = FxHashSet::default();
        for param in &method.params {
            if !names.insert(param.name.text.as_str()) {
                return Err(Diagnostic::semantic(
                    param.name.span,
                    format!("duplicate parameter `{}`", param.name.text),
                ));
            }
        }
    }

    if methods.len() != 1 {
        return Err(Diagnostic::unsupported_semantic(
            methods[1].span,
            "the supported class must contain exactly one method",
        ));
    }

    let method = &methods[0];
    if method.name != "main" {
        return Err(Diagnostic::unsupported_semantic(
            method.name_span,
            "the supported method must be named `main`",
        ));
    }
    if !method.is_static {
        return Err(Diagnostic::unsupported_semantic(
            method.span,
            "the supported `main` method must be static",
        ));
    }
    if !method.return_type.is_void() {
        return Err(Diagnostic::unsupported_semantic(
            method.name_span,
            "the supported `main` method must return void",
        ));
    }
    if method.params.len() != 1 {
        let span = method
            .params
            .get(1)
            .map_or(method.name_span, |param| param.span);
        return Err(Diagnostic::unsupported_semantic(
            span,
            "the supported `main` method must have one String[] parameter",
        ));
    }
    if !method.params[0].ty.is_string_array() {
        return Err(Diagnostic::unsupported_semantic(
            method.params[0].span,
            "the supported `main` parameter must have type String[]",
        ));
    }
    Ok(())
}

/// Unary numeric promotion: `byte`/`short`/`char` become `int`; wider numeric
/// types are unchanged. `boolean` is preserved for boolean operators. Applied to
/// the operand of a unary op and to the left operand of a shift.
fn unary_promote(t: PrimitiveType) -> PrimitiveType {
    match t {
        PrimitiveType::Long => PrimitiveType::Long,
        PrimitiveType::Float => PrimitiveType::Float,
        PrimitiveType::Double => PrimitiveType::Double,
        PrimitiveType::Boolean => PrimitiveType::Boolean,
        _ => PrimitiveType::Int,
    }
}

/// Binary numeric promotion: the wider of the two operand types, with everything
/// narrower than `int` promoted to `int`.
fn binary_promote(a: PrimitiveType, b: PrimitiveType) -> PrimitiveType {
    use PrimitiveType::*;
    if a == Double || b == Double {
        Double
    } else if a == Float || b == Float {
        Float
    } else if a == Long || b == Long {
        Long
    } else {
        Int
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{ExprKind, PrimitiveType, StmtKind, Type};

    use super::{Conversion, InvocationKind, analyze};

    fn primitive_conversion(conversion: Conversion, source: PrimitiveType, target: PrimitiveType) {
        assert_eq!(conversion.source(), source);
        assert_eq!(conversion.target(), target);
    }

    #[test]
    fn attribution_records_complete_lowering_facts() {
        let source = "public class X { public static void main(String[] args) { byte b = 1; long l = 2L; double d = b + l; b += l; l <<= l; if (b < d) {} System.out.println(b); System.out.println(\"text\"); } }";
        let tokens = crate::lexer::lex(source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit).unwrap();
        let info = &analysis.methods[0];
        let body = &unit.class.methods[0].body;

        primitive_conversion(
            info.assignment_conversion(body[0].span),
            PrimitiveType::Int,
            PrimitiveType::Byte,
        );

        let StmtKind::LocalDecl {
            init: Some(sum), ..
        } = &body[2].kind
        else {
            panic!("expected initialized local");
        };
        let sum = *sum;
        assert!(matches!(unit.exprs[sum], ExprKind::Binary { .. }));
        let sum_facts = analysis.binary(sum);
        assert_eq!(sum_facts.promoted_type(), PrimitiveType::Long);
        primitive_conversion(sum_facts.left(), PrimitiveType::Byte, PrimitiveType::Long);
        primitive_conversion(sum_facts.right(), PrimitiveType::Long, PrimitiveType::Long);
        primitive_conversion(
            info.assignment_conversion(body[2].span),
            PrimitiveType::Long,
            PrimitiveType::Double,
        );

        let compound = info.compound_assignment(body[3].span);
        assert_eq!(compound.promoted_type(), PrimitiveType::Long);
        primitive_conversion(compound.left(), PrimitiveType::Byte, PrimitiveType::Long);
        primitive_conversion(compound.right(), PrimitiveType::Long, PrimitiveType::Long);
        primitive_conversion(compound.result(), PrimitiveType::Long, PrimitiveType::Byte);

        let shift = info.compound_assignment(body[4].span);
        assert_eq!(shift.promoted_type(), PrimitiveType::Long);
        primitive_conversion(shift.left(), PrimitiveType::Long, PrimitiveType::Long);
        primitive_conversion(shift.right(), PrimitiveType::Long, PrimitiveType::Long);
        primitive_conversion(shift.result(), PrimitiveType::Long, PrimitiveType::Long);

        let StmtKind::If { cond, .. } = &body[5].kind else {
            panic!("expected if statement");
        };
        let comparison = analysis.binary(*cond);
        assert_eq!(comparison.promoted_type(), PrimitiveType::Double);
        primitive_conversion(
            comparison.left(),
            PrimitiveType::Byte,
            PrimitiveType::Double,
        );
        primitive_conversion(
            comparison.right(),
            PrimitiveType::Double,
            PrimitiveType::Double,
        );

        let StmtKind::Expr(call_expr) = &body[6].kind else {
            panic!("expected call statement");
        };
        let call = analysis.call(*call_expr);
        assert_eq!(call.receiver().owner(), "java/lang/System");
        assert_eq!(call.receiver().member(), "out");
        assert_eq!(call.receiver().descriptor(), "Ljava/io/PrintStream;");
        let invocation = call.invocation();
        assert_eq!(invocation.owner(), "java/io/PrintStream");
        assert_eq!(invocation.member(), "println");
        assert_eq!(invocation.kind(), InvocationKind::Virtual);
        assert_eq!(invocation.descriptor(), "(I)V");
        assert_eq!(
            invocation.parameter_types().next(),
            Some(&Type::Primitive(PrimitiveType::Int))
        );
        assert_eq!(invocation.return_type(), &Type::Void);
        primitive_conversion(
            match call.argument_conversion() {
                super::ArgumentConversion::Primitive(conversion) => *conversion,
                super::ArgumentConversion::IdentityReference => {
                    panic!("byte argument recorded as a reference identity")
                }
            },
            PrimitiveType::Byte,
            PrimitiveType::Int,
        );

        let StmtKind::Expr(string_call_expr) = &body[7].kind else {
            panic!("expected string call statement");
        };
        let string_call = analysis.call(*string_call_expr);
        assert_eq!(
            string_call.invocation().descriptor(),
            "(Ljava/lang/String;)V"
        );
        assert_eq!(
            string_call.argument_conversion(),
            &super::ArgumentConversion::IdentityReference
        );

        let default_constructor = analysis.default_constructor();
        assert_eq!(default_constructor.owner(), "java/lang/Object");
        assert_eq!(default_constructor.member(), "<init>");
        assert_eq!(default_constructor.kind(), InvocationKind::Special);
        assert_eq!(default_constructor.descriptor(), "()V");
        assert!(default_constructor.parameter_types().next().is_none());
        assert_eq!(default_constructor.return_type(), &Type::Void);
    }

    fn analyze_main(body: &str) -> (crate::ast::CompilationUnit, super::Analysis) {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        let tokens = crate::lexer::lex(&source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit).unwrap();
        (unit, analysis)
    }

    fn args_frame() -> super::FrameLocal {
        super::FrameLocal::Object("[Ljava/lang/String;".into())
    }

    #[test]
    fn straight_line_500_locals_and_500_calls_uses_entry_frame_only_and_dense_call_ids() {
        use std::fmt::Write as _;

        let mut body = String::new();
        let mut expected_descs = Vec::with_capacity(500);
        for i in 0..500usize {
            let (decl, desc) = match i % 8 {
                0 => (format!("int v{i} = {i};"), "(I)V"),
                1 => (format!("long v{i} = {i}L;"), "(J)V"),
                2 => (format!("double v{i} = {i}.5;"), "(D)V"),
                3 => (format!("float v{i} = {i}.25f;"), "(F)V"),
                4 => (format!("byte v{i} = {};", (i % 100) as i8), "(I)V"),
                5 => (format!("short v{i} = {i};"), "(I)V"),
                6 => (format!("char v{i} = 'a';"), "(C)V"),
                _ => (
                    format!(
                        "boolean v{i} = {};",
                        if (i / 8).is_multiple_of(2) {
                            "true"
                        } else {
                            "false"
                        }
                    ),
                    "(Z)V",
                ),
            };
            let _ = writeln!(body, "{decl}");
            expected_descs.push(desc);
        }
        for i in 0..500usize {
            let _ = writeln!(body, "System.out.println(v{i});");
        }

        let (unit, analysis) = analyze_main(&body);
        let info = &analysis.methods[0];
        let stmts = &unit.class.methods[0].body;
        assert_eq!(stmts.len(), 1_000);
        assert_eq!(info.frame_locals.len(), 1);
        assert_eq!(info.frame_locals.capacity(), 1);
        assert_eq!(info.entry_frame_locals_id().index(), 0);
        assert_eq!(info.frame_locals[0], vec![args_frame()]);

        for stmt in stmts {
            assert_eq!(info.stmt_entry_frame_locals_id(stmt.span), None);
            assert_eq!(info.stmt_exit_frame_locals_id(stmt.span), None);
        }

        assert_eq!(analysis.expr_facts.calls.len(), 500);
        for (i, stmt) in stmts[500..].iter().enumerate() {
            let StmtKind::Expr(call_expr) = stmt.kind else {
                panic!("expected println statement at index {i}");
            };
            assert_eq!(
                analysis.expr_facts.attributions[call_expr.index()],
                super::ExpressionAttribution::Call(super::CallId(i))
            );
            let resolved = analysis.call(call_expr);
            assert!(std::ptr::eq(resolved, &analysis.expr_facts.calls[i]));
            assert_eq!(resolved.invocation().descriptor(), expected_descs[i]);
        }
    }

    #[test]
    fn multi_word_frame_locals_preserves_category_two_widths_and_interior_top_holes() {
        use super::FrameLocal;
        use std::fmt::Write as _;

        let mut body = String::new();
        let mut expected = vec![args_frame()];
        // 70 locals (LocalId 1..=70) span words 0 and 1 of LocalBitSet, with
        // category-2 widths and unassigned interior holes in both words.
        for i in 0..70usize {
            if i == 10 || i == 66 {
                let _ = writeln!(body, "int hole_i{i};");
                expected.push(FrameLocal::Top);
            } else if i == 20 || i == 67 {
                let _ = writeln!(body, "long hole_l{i};");
                expected.push(FrameLocal::Top);
                expected.push(FrameLocal::Top);
            } else {
                match i % 4 {
                    0 => {
                        let _ = writeln!(body, "int v{i} = {i};");
                        expected.push(FrameLocal::Integer);
                    }
                    1 => {
                        let _ = writeln!(body, "long v{i} = {i}L;");
                        expected.push(FrameLocal::Long);
                    }
                    2 => {
                        let _ = writeln!(body, "double v{i} = {i}.5;");
                        expected.push(FrameLocal::Double);
                    }
                    _ => {
                        let _ = writeln!(body, "float v{i} = {i}.25f;");
                        expected.push(FrameLocal::Float);
                    }
                }
            }
        }
        let _ = writeln!(body, "if (v0 < v4) {{}}");

        let (unit, analysis) = analyze_main(&body);
        let info = &analysis.methods[0];
        let if_stmt = unit.class.methods[0].body.last().unwrap();
        let entry_id = info
            .stmt_entry_frame_locals_id(if_stmt.span)
            .expect("dynamic if should materialize multi-word frame locals");
        assert_eq!(info.frame_locals_table()[entry_id.index()], expected);
    }

    #[test]
    fn shared_multi_method_expr_facts_handles_out_of_order_and_interleaved_expr_ids() {
        use crate::ast::{CallArgs, ExprArena, Method, Name, Stmt};
        use crate::span::Span;

        let alloc_println = |arena: &mut ExprArena, arg: crate::ast::ExprId, base: usize| {
            let sys = arena.alloc(ExprKind::Name(Name {
                text: "System".into(),
                span: Span::new(base, base + 6),
            }));
            let out = arena.alloc(ExprKind::Select {
                qualifier: sys,
                name: Name {
                    text: "out".into(),
                    span: Span::new(base + 7, base + 10),
                },
            });
            let prn = arena.alloc(ExprKind::Select {
                qualifier: out,
                name: Name {
                    text: "println".into(),
                    span: Span::new(base + 11, base + 18),
                },
            });
            arena.alloc(ExprKind::Call {
                target: prn,
                args: CallArgs {
                    first: Some(arg),
                    rest: Vec::new(),
                },
            })
        };

        let mk_method = |name: &str, e1, t1: PrimitiveType, call_expr| Method {
            span: Span::new(0, 80),
            name: name.into(),
            name_span: Span::new(1, 5),
            is_static: true,
            return_type: Type::Void,
            params: Vec::new(),
            body: vec![
                Stmt {
                    span: Span::new(20, 30),
                    line: 2,
                    kind: StmtKind::LocalDecl {
                        ty: t1.into(),
                        name: Name {
                            text: "a".into(),
                            span: Span::new(24, 25),
                        },
                        init: Some(e1),
                    },
                },
                Stmt {
                    span: Span::new(31, 60),
                    line: 3,
                    kind: StmtKind::Expr(call_expr),
                },
            ],
            close_line: 4,
        };

        // Allocate m1's second-statement call before its first-statement initializer,
        // interleaved with m2's expressions across a single shared ExprFacts table.
        let mut shared_exprs = ExprArena::default();
        let m1_call_arg = shared_exprs.alloc(ExprKind::BoolLit(true));
        let m1_call = alloc_println(&mut shared_exprs, m1_call_arg, 200);
        let m2_first = shared_exprs.alloc(ExprKind::IntLit(10));
        let m1_first = shared_exprs.alloc(ExprKind::LongLit(20));
        let m2_call_arg = shared_exprs.alloc(ExprKind::DoubleLit(3.5));
        let m2_call = alloc_println(&mut shared_exprs, m2_call_arg, 100);
        assert!(m1_call.index() < m1_first.index());
        assert!(m2_first.index() < m1_first.index());

        let method_one = mk_method("m1", m1_first, PrimitiveType::Long, m1_call);
        let method_two = mk_method("m2", m2_first, PrimitiveType::Int, m2_call);

        let mut shared_facts = super::ExprFacts::new(shared_exprs.len());
        let _ =
            super::analyzer::analyze_method(&method_one, &shared_exprs, &mut shared_facts).unwrap();
        let _ =
            super::analyzer::analyze_method(&method_two, &shared_exprs, &mut shared_facts).unwrap();
        assert_eq!(
            shared_facts.expr_type(m1_first),
            &Type::Primitive(PrimitiveType::Long)
        );
        assert_eq!(
            shared_facts.expr_type(m2_first),
            &Type::Primitive(PrimitiveType::Int)
        );
        assert_eq!(shared_facts.calls.len(), 2);
        assert_eq!(shared_facts.call(m1_call).invocation().descriptor(), "(Z)V");
        assert_eq!(shared_facts.call(m2_call).invocation().descriptor(), "(D)V");
    }

    fn revisit_fixture() -> (crate::ast::ExprId, super::ExprFacts) {
        let mut exprs = crate::ast::ExprArena::default();
        let expr = exprs.alloc(ExprKind::IntLit(0));
        (expr, super::ExprFacts::new(exprs.len()))
    }

    #[test]
    fn expr_facts_revisit_deduplicates_identical_entries() {
        let mut exprs = crate::ast::ExprArena::default();
        let call_expr = exprs.alloc(ExprKind::IntLit(0));
        let leaf_expr = exprs.alloc(ExprKind::IntLit(1));
        let mut facts = super::ExprFacts::new(exprs.len());
        let int_call =
            || super::ResolvedCall::println(PrimitiveType::Int.into(), PrimitiveType::Int.into());

        for _ in 0..2 {
            facts.record_call(
                call_expr,
                Type::Void,
                int_call(),
                super::ConstantFact::NonConstant,
                super::BooleanFlow::Dynamic,
            );
            facts.record_expr(
                leaf_expr,
                PrimitiveType::Int.into(),
                super::DirectAttribution::Leaf,
                super::ConstantFact::Value(super::PrimitiveConstant::Int(1)),
                super::BooleanFlow::Dynamic,
            );
        }
        assert_eq!(facts.calls.len(), 1);
        assert_eq!(facts.call(call_expr).invocation().descriptor(), "(I)V");
        assert_eq!(facts.expr_type(leaf_expr), &PrimitiveType::Int.into());
        assert_eq!(
            facts.expr_constant(leaf_expr),
            Some(super::PrimitiveConstant::Int(1))
        );
    }

    #[test]
    #[should_panic(expected = "call resolution changed between visits")]
    fn expr_facts_call_revisit_panics_on_mismatched_call() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_call(
            expr,
            Type::Void,
            super::ResolvedCall::println(PrimitiveType::Int.into(), PrimitiveType::Int.into()),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_call(
            expr,
            Type::Void,
            super::ResolvedCall::println(PrimitiveType::Long.into(), PrimitiveType::Long.into()),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
    }

    #[test]
    #[should_panic(expected = "expression attribution changed between visits")]
    fn expr_facts_call_revisit_panics_when_replaced_by_leaf() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_call(
            expr,
            Type::Void,
            super::ResolvedCall::println(PrimitiveType::Int.into(), PrimitiveType::Int.into()),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            Type::Void,
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
    }

    #[test]
    #[should_panic(expected = "expression attribution changed between visits")]
    fn expr_facts_leaf_revisit_panics_when_replaced_by_call() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_expr(
            expr,
            Type::Void,
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_call(
            expr,
            Type::Void,
            super::ResolvedCall::println(PrimitiveType::Int.into(), PrimitiveType::Int.into()),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
    }

    #[test]
    #[should_panic(expected = "expression type changed between visits")]
    fn expr_facts_revisit_panics_on_mismatched_type() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_expr(
            expr,
            PrimitiveType::Int.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            PrimitiveType::Long.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
    }

    #[test]
    #[should_panic(expected = "expression constant changed between visits")]
    fn expr_facts_revisit_panics_on_mismatched_constant() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_expr(
            expr,
            PrimitiveType::Int.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::Value(super::PrimitiveConstant::Int(1)),
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            PrimitiveType::Int.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::Value(super::PrimitiveConstant::Int(2)),
            super::BooleanFlow::Dynamic,
        );
    }

    #[test]
    #[should_panic(expected = "expression boolean flow changed between visits")]
    fn expr_facts_revisit_panics_on_mismatched_boolean_flow() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_expr(
            expr,
            PrimitiveType::Boolean.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Always(true),
        );
        facts.record_expr(
            expr,
            PrimitiveType::Boolean.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Always(false),
        );
    }

    #[test]
    fn lazy_frame_locals_materializes_value_position_branches_and_preserves_cache() {
        use super::FrameLocal;

        let preamble = "int i0 = 1; int i1 = 2; int i2 = 3; int i3 = 4; boolean flag = true; boolean p = true; boolean q = false;";
        let expected_pre = vec![
            args_frame(),
            FrameLocal::Integer,
            FrameLocal::Integer,
            FrameLocal::Integer,
            FrameLocal::Integer,
            FrameLocal::Integer,
            FrameLocal::Integer,
            FrameLocal::Integer,
        ];

        for shape in [
            "boolean out = i0 < i1;",
            "boolean out; out = i0 < i1;",
            "flag &= i0 < i1;",
            "flag &= (i0 < i1) && false;",
            "System.out.println(i0 < i1);",
            "boolean out = p & (i0 < i1);",
            "boolean out = (i0 < i1) & p;",
            "boolean out = (i0 < i1) & (i2 < i3);",
            "boolean out = (boolean) (i0 < i1);",
            "boolean out = !p;",
            "boolean out = p && q;",
            "boolean out = p || q;",
            "boolean out = (i0 < i1);",
            "boolean out = (i0 < i1) && false;",
            "boolean out = (i0 < i1) || true;",
            "boolean out = 1 / 0 == 0 && false;",
            "boolean out = true && (i0 < i1);",
            "boolean out = false || (i0 < i1);",
        ] {
            let body = format!("{preamble} {shape}");
            let (unit, analysis) = analyze_main(&body);
            let info = &analysis.methods[0];
            let target_stmt = unit.class.methods[0].body.last().unwrap();
            if shape == "boolean out = 1 / 0 == 0 && false;" {
                let StmtKind::LocalDecl {
                    init: Some(init), ..
                } = target_stmt.kind
                else {
                    panic!("expected AbruptConstant local initializer");
                };
                assert_eq!(
                    analysis.expr_facts.constant_fact(init),
                    super::ConstantFact::AbruptConstant
                );
            }
            let entry_id = info
                .stmt_entry_frame_locals_id(target_stmt.span)
                .unwrap_or_else(|| panic!("expected materialized entry for `{shape}`"));
            assert_eq!(
                info.stmt_exit_frame_locals_id(target_stmt.span),
                None,
                "straight-line `{shape}` should not materialize exit"
            );
            assert_eq!(
                info.frame_locals_table()[entry_id.index()],
                expected_pre,
                "wrong entry locals for `{shape}` (must include prior locals and exclude uninitialized LHS)"
            );
            assert_eq!(
                info.frame_locals_table().len(),
                2,
                "unexpected snapshot count for `{shape}`"
            );
        }

        // Re-assigning an already-assigned local keeps current_frame_locals cached.
        let (unit, analysis) = analyze_main(
            "int i0 = 1; int i1 = 2; System.out.println(i0 < i1); i0 = 2; i0 += 1; System.out.println(i0 < i1);",
        );
        let info = &analysis.methods[0];
        let stmts = &unit.class.methods[0].body;
        let first_call = info.stmt_entry_frame_locals_id(stmts[2].span).unwrap();
        let second_call = info.stmt_entry_frame_locals_id(stmts[5].span).unwrap();
        assert_eq!(first_call, second_call);
        assert_eq!(info.frame_locals_table().len(), 2);
    }

    #[test]
    fn lazy_frame_locals_omits_non_branching_and_unreachable_snapshots() {
        let preamble =
            "int i0 = 1; int i1 = 2; boolean flag = true; boolean p = true; boolean q = false;";
        for shape in [
            "boolean out = false && (i0 < i1);",
            "boolean out = true || (i0 < i1);",
            "boolean out = (boolean) (true || p);",
            "boolean out = p;",
            "int out = -(~((int) (i0 + i1)));",
            "boolean out = p & (q);",
            "System.out.println(\"text\");",
            "if (true) { i0 = 9; }",
        ] {
            let body = format!("{preamble} {shape}");
            let (_, analysis) = analyze_main(&body);
            let info = &analysis.methods[0];
            assert_eq!(
                info.frame_locals_table().len(),
                1,
                "non-branching `{shape}` allocated an extra snapshot"
            );
        }

        // Branch-legal unreachable statements and nested if allocate zero snapshots.
        let (unit, analysis) = analyze_main(
            "int i0 = 1; int i1 = 2; boolean flag = true; boolean out; if (false) { out = i0 < i1; flag &= i0 < i1; System.out.println(i0 < i1); if (i0 < i1) { out = true; } }",
        );
        let info = &analysis.methods[0];
        assert_eq!(info.frame_locals_table().len(), 1);
        let outer_if = &unit.class.methods[0].body[4];
        assert_eq!(info.stmt_entry_frame_locals_id(outer_if.span), None);
        assert_eq!(info.stmt_exit_frame_locals_id(outer_if.span), None);
        let StmtKind::If { then_branch, .. } = &outer_if.kind else {
            panic!("expected outer if");
        };
        for inner in &then_branch.stmts {
            assert_eq!(info.stmt_entry_frame_locals_id(inner.span), None);
            assert_eq!(info.stmt_exit_frame_locals_id(inner.span), None);
        }
        let StmtKind::If {
            then_branch: nested_then,
            ..
        } = &then_branch.stmts[3].kind
        else {
            panic!("expected nested unreachable if");
        };
        assert_eq!(
            info.stmt_entry_frame_locals_id(nested_then.stmts[0].span),
            None
        );
    }

    #[test]
    fn lazy_frame_locals_reuses_and_merges_if_snapshots() {
        use super::{FrameLocal, FrameLocalsId};

        struct IfSnapshots {
            entry: Option<FrameLocalsId>,
            exit: Option<FrameLocalsId>,
            then_last_entry: Option<FrameLocalsId>,
            else_last_entry: Option<FrameLocalsId>,
            exit_locals: Option<Vec<FrameLocal>>,
            table_len: usize,
        }

        let inspect_if = |body: &str| -> IfSnapshots {
            let (unit, analysis) = analyze_main(body);
            let info = &analysis.methods[0];
            let if_stmt = unit.class.methods[0]
                .body
                .iter()
                .find(|stmt| matches!(stmt.kind, StmtKind::If { .. }))
                .expect("expected if statement");
            let StmtKind::If {
                then_branch,
                else_branch,
                ..
            } = &if_stmt.kind
            else {
                unreachable!();
            };
            let exit = info.stmt_exit_frame_locals_id(if_stmt.span);
            IfSnapshots {
                entry: info.stmt_entry_frame_locals_id(if_stmt.span),
                exit,
                then_last_entry: then_branch
                    .stmts
                    .last()
                    .and_then(|stmt| info.stmt_entry_frame_locals_id(stmt.span)),
                else_last_entry: else_branch
                    .as_ref()
                    .and_then(|arm| arm.stmts.last())
                    .and_then(|stmt| info.stmt_entry_frame_locals_id(stmt.span)),
                exit_locals: exit.map(|id| info.frame_locals_table()[id.index()].clone()),
                table_len: info.frame_locals_table().len(),
            }
        };

        // Every case begins with `int x = 1;` so `current_frame_locals == None` before the `if`.
        let locals_x = vec![args_frame(), FrameLocal::Integer];
        let locals_xy = vec![args_frame(), FrameLocal::Integer, FrameLocal::Integer];

        // CodeFree allocates zero extra snapshots.
        let code_free = inspect_if("int x = 1; int y; if (true) { y = 1; }");
        assert_eq!(code_free.table_len, 1);
        assert_eq!(code_free.entry, None);
        assert_eq!(code_free.exit, None);

        // Always(true) and Always(false) materialize entry, leave exit None, and propagate taken-arm locals.
        for body in [
            "int x = 1; int y; if ((x < 2) || true) { y = 1; } System.out.println(x < 3);",
            "int x = 1; int y; if ((x < 2) && false) {} else { y = 1; } System.out.println(x < 3);",
        ] {
            let (unit, analysis) = analyze_main(body);
            let info = &analysis.methods[0];
            let if_stmt = &unit.class.methods[0].body[2];
            let post_call = &unit.class.methods[0].body[3];
            let if_entry = info.stmt_entry_frame_locals_id(if_stmt.span).unwrap();
            assert_eq!(info.frame_locals_table()[if_entry.index()], locals_x);
            assert_eq!(info.stmt_exit_frame_locals_id(if_stmt.span), None);
            let post_entry = info.stmt_entry_frame_locals_id(post_call.span).unwrap();
            assert_ne!(post_entry, if_entry);
            assert_eq!(info.frame_locals_table()[post_entry.index()], locals_xy);
            assert_eq!(info.frame_locals_table().len(), 3);
        }

        // Dynamic without else reuses entry as exit.
        let no_else = inspect_if("int x = 1; int y; if (x < 2) { y = 1; }");
        assert_eq!(no_else.exit, no_else.entry);
        assert_eq!(no_else.exit_locals.as_deref(), Some(locals_x.as_slice()));
        assert_eq!(no_else.table_len, 2);

        // Dynamic where then assigns and branches while else branches first must restore
        // incoming frame_locals for else (never leaking y and never allocating a duplicate).
        let restore_else = inspect_if(
            "int x = 1; int y; if (x < 2) { y = 1; System.out.println(y < 3); } else { System.out.println(x < 3); }",
        );
        assert_eq!(restore_else.else_last_entry, restore_else.entry);
        assert_eq!(restore_else.exit, restore_else.entry);
        assert_ne!(restore_else.then_last_entry, restore_else.entry);
        assert_eq!(
            restore_else.exit_locals.as_deref(),
            Some(locals_x.as_slice())
        );
        assert_eq!(restore_else.table_len, 3);

        // Dynamic with disjoint arm assignments and arm-local branches reuses incoming entry as exit.
        let disjoint = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; System.out.println(y < 2); } else { z = 2; System.out.println(z < 3); }",
        );
        assert_eq!(disjoint.exit, disjoint.entry);
        assert_ne!(disjoint.exit, disjoint.then_last_entry);
        assert_ne!(disjoint.exit, disjoint.else_last_entry);
        assert_eq!(disjoint.exit_locals.as_deref(), Some(locals_x.as_slice()));
        assert_eq!(disjoint.table_len, 4);

        // Dynamic with matching unmaterialized arms allocates one exit snapshot.
        let matching = inspect_if("int x = 1; int y; if (x < 2) { y = 1; } else { y = 2; }");
        assert_ne!(matching.exit, matching.entry);
        assert_eq!(matching.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(matching.table_len, 3);

        // Dynamic where only then materialized {args, x, y} reuses then's snapshot.
        let then_only = inspect_if(
            "int x = 1; int y; if (x < 2) { y = 1; System.out.println(y < 3); } else { y = 2; }",
        );
        assert_eq!(then_only.exit, then_only.then_last_entry);
        assert_eq!(then_only.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(then_only.table_len, 3);

        // Dynamic where only else materialized {args, x, y} reuses else's snapshot.
        let else_only = inspect_if(
            "int x = 1; int y; if (x < 2) { y = 1; } else { y = 2; System.out.println(y < 3); }",
        );
        assert_eq!(else_only.exit, else_only.else_last_entry);
        assert_eq!(else_only.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(else_only.table_len, 3);

        // Dynamic strict-subset (true, false), both arms materialized -> exit == then_id, excludes z.
        let sub_then = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; System.out.println(y < 2); } else { y = 1; z = 2; System.out.println(z < 3); }",
        );
        assert_eq!(sub_then.exit, sub_then.then_last_entry);
        assert_eq!(sub_then.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(sub_then.table_len, 4);

        // Dynamic strict-subset (false, true), both arms materialized -> exit == else_id, excludes z.
        let sub_else = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; z = 2; System.out.println(z < 3); } else { y = 1; System.out.println(y < 2); }",
        );
        assert_eq!(sub_else.exit, sub_else.else_last_entry);
        assert_eq!(sub_else.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(sub_else.table_len, 4);

        // Dynamic asymmetric strict-subset (true, false) where smaller arm does not branch:
        // must never reuse larger_id containing unassigned z.
        let asym_then = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; } else { y = 1; z = 2; System.out.println(z < 3); }",
        );
        assert_ne!(asym_then.exit, asym_then.else_last_entry);
        assert_eq!(asym_then.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(asym_then.table_len, 4);

        // Dynamic asymmetric strict-subset (false, true) where smaller arm does not branch:
        // must never reuse larger_id containing unassigned z.
        let asym_else = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; z = 2; System.out.println(z < 3); } else { y = 1; }",
        );
        assert_ne!(asym_else.exit, asym_else.then_last_entry);
        assert_eq!(asym_else.exit_locals.as_deref(), Some(locals_xy.as_slice()));
        assert_eq!(asym_else.table_len, 4);

        // Dynamic strict intermediate intersection ({args, x, y, z} & {args, x, y, w} == {args, x, y})
        // with arm-local branches must allocate a fresh exit snapshot rather than reusing either arm.
        let intermediate = inspect_if(
            "int x = 1; int y; int z; int w; if (x < 2) { y = 1; z = 2; System.out.println(z < 3); } else { y = 1; w = 3; System.out.println(w < 4); }",
        );
        assert_ne!(intermediate.exit, intermediate.entry);
        assert_ne!(intermediate.exit, intermediate.then_last_entry);
        assert_ne!(intermediate.exit, intermediate.else_last_entry);
        assert_eq!(
            intermediate.exit_locals.as_deref(),
            Some(locals_xy.as_slice())
        );
        assert_eq!(intermediate.table_len, 5);
    }
}
