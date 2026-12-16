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
//! ownership of physical JVM forms. Sema also records the verifier-local state at
//! method entry and around every statement; branch-local declarations remain an
//! explicit unsupported boundary.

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
    pub(crate) const EMPTY: Self = Self(0);

    pub(crate) fn index(self) -> usize {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn for_test(index: usize) -> Self {
        Self(index)
    }
}

struct StmtFrameLocals {
    entry: FrameLocalsId,
    exit: FrameLocalsId,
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExpressionAttribution {
    Missing,
    Leaf,
    Operand(Conversion),
    Binary(BinaryExpressionFacts),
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
    expr_facts_base: Option<usize>,
    expr_types: Vec<Option<Type>>,
    expr_attributions: Vec<ExpressionAttribution>,
    expr_constants: Vec<ConstantFact>,
    expr_boolean_flows: Vec<Option<BooleanFlow>>,
    calls: Vec<(ExprId, ResolvedCall)>,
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

    pub fn expr_type(&self, expr: ExprId) -> &Type {
        self.expr_types
            .get(self.expression_index(expr))
            .and_then(Option::as_ref)
            .unwrap_or_else(|| panic!("sema did not record expression type for {expr:?}"))
    }

    fn expression_index(&self, expr: ExprId) -> usize {
        let base = self
            .expr_facts_base
            .expect("method has no expression facts");
        expr.index()
            .checked_sub(base)
            .expect("expression belongs to a different method")
    }

    fn expression_attribution(&self, expr: ExprId) -> ExpressionAttribution {
        *self
            .expr_attributions
            .get(self.expression_index(expr))
            .filter(|facts| **facts != ExpressionAttribution::Missing)
            .unwrap_or_else(|| panic!("sema did not record expression attribution for {expr:?}"))
    }

    pub(crate) fn operand_conversion(&self, expr: ExprId) -> Conversion {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Operand(conversion) => conversion,
            _ => panic!("expression {expr:?} has no attributed operand conversion"),
        }
    }

    pub(crate) fn binary(&self, expr: ExprId) -> BinaryExpressionFacts {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Binary(facts) => facts,
            _ => panic!("expression {expr:?} has no attributed binary operands"),
        }
    }

    pub(crate) fn call(&self, expr: ExprId) -> &ResolvedCall {
        self.calls
            .iter()
            .find(|(id, _)| *id == expr)
            .map(|(_, call)| call)
            .unwrap_or_else(|| panic!("sema did not resolve call {expr:?}"))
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

    pub(crate) fn expr_constant(&self, expr: ExprId) -> Option<PrimitiveConstant> {
        match self.expr_constants.get(self.expression_index(expr)) {
            Some(ConstantFact::Value(value)) => Some(*value),
            Some(ConstantFact::NonConstant) => None,
            Some(ConstantFact::Missing) | None => {
                panic!("sema did not record constant fact for {expr:?}")
            }
        }
    }

    pub(crate) fn boolean_flow(&self, expr: ExprId) -> BooleanFlow {
        self.expr_boolean_flows
            .get(self.expression_index(expr))
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("sema did not record boolean flow for {expr:?}"))
    }

    pub(crate) fn entry_frame_locals_id(&self) -> FrameLocalsId {
        self.entry_frame_locals
    }

    pub(crate) fn stmt_entry_frame_locals_id(&self, span: Span) -> FrameLocalsId {
        self.stmt_facts(span).entry
    }

    pub(crate) fn stmt_exit_frame_locals_id(&self, span: Span) -> FrameLocalsId {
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

/// Whole-program analysis result: one `MethodInfo` per method, in method order.
pub struct Analysis {
    arena_identity: (usize, usize),
    default_constructor: ResolvedInvocation,
    pub(crate) methods: Vec<MethodInfo>,
}

/// Analyze a parsed compilation unit, assigning local slots for each method.
pub fn analyze(unit: &CompilationUnit) -> CompileResult<Analysis> {
    validate_class_shape(unit)?;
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
        methods: vec![analyzer::analyze_method(
            &unit.class.methods[0],
            &unit.exprs,
        )?],
    })
}

impl Analysis {
    pub(crate) fn arena_identity(&self) -> (usize, usize) {
        self.arena_identity
    }

    pub(crate) fn default_constructor(&self) -> &ResolvedInvocation {
        &self.default_constructor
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
        let sum_facts = info.binary(sum);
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
        let comparison = info.binary(*cond);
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
        let call = info.call(*call_expr);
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
        let string_call = info.call(*string_call_expr);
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
}
