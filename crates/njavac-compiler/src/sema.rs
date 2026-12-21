//! Semantic analysis: validation, name/slot resolution, DA/DU, and expression typing.
//!
//! Walks `main`'s statements, resolves every local-variable name occurrence to a
//! stable local ID, enforces enclosing-scope no-shadowing, and assigns each
//! declaration a JVM slot. Parameters occupy the low slots; lexical scopes reclaim
//! their slots on exit while `max_locals` retains the high-water mark.
//! `long`/`double` are two slots wide.
//!
//! Attribution records each expression's static type, selected operand
//! conversions and promoted types, constant values, boolean flows, resolved
//! invocation facts, and lazy per-expression verifier-local snapshots. Lowering
//! consumes those decisions while retaining ownership of physical JVM forms.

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalId(usize);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Finality {
    Mutable,
    BlankFinal,
    NonBlankFinal,
}

/// Semantic information recorded for one parameter or local declaration.
pub struct LocalInfo {
    pub name: String,
    pub declaration: Span,
    pub ty: Type,
    pub slot: u16,
    pub(crate) finality: Finality,
    pub(crate) constant: Option<PrimitiveConstant>,
    pub(crate) init_conversion: Option<Conversion>,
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
pub(crate) struct FrameLocalsId(u32);

impl FrameLocalsId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("frame locals table index exceeds u32"))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }

    #[cfg(test)]
    pub(crate) const fn for_test(index: u32) -> Self {
        Self(index)
    }
}

/// Dense typed index into `ExprFacts::bool_frames`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct BoolFramesId(u32);

impl BoolFramesId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("bool frames table index exceeds u32"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct BoolFrames {
    when_true: FrameLocalsId,
    when_false: FrameLocalsId,
    after: FrameLocalsId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExprFrames {
    None,
    Same(FrameLocalsId),
    Split(BoolFramesId),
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
pub(crate) struct ConditionalFacts {
    then_conv: Conversion,
    else_conv: Conversion,
}

impl ConditionalFacts {
    pub(crate) fn then_conv(&self) -> Conversion {
        self.then_conv
    }

    pub(crate) fn else_conv(&self) -> Conversion {
        self.else_conv
    }
}

/// Dense typed index into `ExprFacts::calls`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CallId(u32);

impl CallId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("call table index exceeds u32"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExpressionAttribution {
    Missing,
    Leaf,
    Operand(Conversion),
    Binary(BinaryExpressionFacts),
    Compound(CompoundAssignmentFacts),
    Conditional(ConditionalFacts),
    Call(CallId),
}

enum DirectAttribution {
    Leaf,
    Operand(Conversion),
    Binary(BinaryExpressionFacts),
    Compound(CompoundAssignmentFacts),
    Conditional(ConditionalFacts),
}

/// Compilation-unit expression facts indexed directly by `ExprId`, paired with
/// dense append-only side tables for calls and split boolean frames.
struct ExprFacts {
    types: Vec<Option<Type>>,
    attributions: Vec<ExpressionAttribution>,
    constants: Vec<Option<ConstantFact>>,
    boolean_flows: Vec<Option<BooleanFlow>>,
    frames: Vec<ExprFrames>,
    bool_frames: Vec<BoolFrames>,
    calls: Vec<ResolvedCall>,
}

impl ExprFacts {
    fn new(expr_count: usize) -> Self {
        Self {
            types: vec![None; expr_count],
            attributions: vec![ExpressionAttribution::Missing; expr_count],
            constants: vec![None; expr_count],
            boolean_flows: vec![None; expr_count],
            frames: vec![ExprFrames::None; expr_count],
            bool_frames: Vec::new(),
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
            DirectAttribution::Compound(facts) => ExpressionAttribution::Compound(facts),
            DirectAttribution::Conditional(facts) => ExpressionAttribution::Conditional(facts),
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
                let id = CallId::new(self.calls.len());
                self.calls.push(call);
                self.attributions[index] = ExpressionAttribution::Call(id);
            }
            ExpressionAttribution::Call(id) => {
                assert_eq!(
                    &self.calls[id.index()],
                    &call,
                    "call resolution changed between visits"
                );
            }
            previous => {
                panic!("expression attribution changed between visits: {previous:?}");
            }
        }
    }

    fn record_same_frame(&mut self, expr: ExprId, id: FrameLocalsId) {
        let index = expr.index();
        match self.frames[index] {
            ExprFrames::None => self.frames[index] = ExprFrames::Same(id),
            ExprFrames::Same(previous) => {
                assert_eq!(previous, id, "expression frame changed between visits");
            }
            previous => panic!("expression frame changed between visits: {previous:?}"),
        }
    }

    fn record_split_frame(
        &mut self,
        expr: ExprId,
        when_true: FrameLocalsId,
        when_false: FrameLocalsId,
        after: FrameLocalsId,
    ) {
        let index = expr.index();
        let expected = BoolFrames {
            when_true,
            when_false,
            after,
        };
        match self.frames[index] {
            ExprFrames::None => {
                let id = BoolFramesId::new(self.bool_frames.len());
                self.bool_frames.push(expected);
                self.frames[index] = ExprFrames::Split(id);
            }
            ExprFrames::Split(id) => {
                assert_eq!(
                    self.bool_frames[id.index()],
                    expected,
                    "expression split frames changed between visits"
                );
            }
            previous => panic!("expression frame changed between visits: {previous:?}"),
        }
    }

    fn copy_frames(&mut self, dest: ExprId, src: ExprId) {
        let copied = self.frames[src.index()];
        let index = dest.index();
        match self.frames[index] {
            ExprFrames::None => self.frames[index] = copied,
            previous => assert_eq!(
                previous, copied,
                "copied expression frame changed between visits"
            ),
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

    fn compound(&self, expr: ExprId) -> CompoundAssignmentFacts {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Compound(facts) => facts,
            _ => panic!("expression {expr:?} has no attributed compound-assignment facts"),
        }
    }

    fn conditional(&self, expr: ExprId) -> ConditionalFacts {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Conditional(facts) => facts,
            _ => panic!("expression {expr:?} has no attributed conditional facts"),
        }
    }

    fn call(&self, expr: ExprId) -> &ResolvedCall {
        match self.attributions.get(expr.index()) {
            Some(ExpressionAttribution::Call(id)) => &self.calls[id.index()],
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

    fn expr_when_true(&self, expr: ExprId) -> FrameLocalsId {
        assert!(
            self.boolean_flow(expr).when_true(),
            "queried expr_when_true on unreachable true side of {expr:?}"
        );
        match self.frames[expr.index()] {
            ExprFrames::Same(id) => id,
            ExprFrames::Split(id) => self.bool_frames[id.index()].when_true,
            ExprFrames::None => panic!("sema did not record frame locals for {expr:?}"),
        }
    }

    fn expr_when_false(&self, expr: ExprId) -> FrameLocalsId {
        assert!(
            self.boolean_flow(expr).when_false(),
            "queried expr_when_false on unreachable false side of {expr:?}"
        );
        match self.frames[expr.index()] {
            ExprFrames::Same(id) => id,
            ExprFrames::Split(id) => self.bool_frames[id.index()].when_false,
            ExprFrames::None => panic!("sema did not record frame locals for {expr:?}"),
        }
    }

    fn expr_after(&self, expr: ExprId) -> FrameLocalsId {
        match self.frames[expr.index()] {
            ExprFrames::Same(id) => id,
            ExprFrames::Split(id) => self.bool_frames[id.index()].after,
            ExprFrames::None => panic!("sema did not record frame locals for {expr:?}"),
        }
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

/// Dense typed index into `MethodInfo::switch_plans`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SwitchPlanId(u32);

impl SwitchPlanId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("switch plan table index exceeds u32"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

/// Lazily materialized verifier-local frames for a single loop statement.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct LoopFrames {
    pub(crate) head: Option<FrameLocalsId>,
    pub(crate) cont: Option<FrameLocalsId>,
    pub(crate) exit: Option<FrameLocalsId>,
}

/// Per-statement verifier-local metadata stored lazily in `MethodInfo::stmt_frames`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StmtFrames {
    Exit(FrameLocalsId),
    Loop(LoopFrames),
    Switch(SwitchPlanId),
}

/// Resolved switch dispatch table and verifier-local frames for one reachable `switch`.
pub(crate) struct SwitchPlan {
    /// Sorted unique `(key, group_index)` pairs in strictly ascending `i32` order.
    pub(crate) cases: Vec<(i32, usize)>,
    /// Index of the `SwitchGroup` carrying `default:`, if present.
    pub(crate) default_group: Option<usize>,
    /// Verifier locals at entry to any switch group (equals `after_selector` frame).
    pub(crate) entry_frame: FrameLocalsId,
    /// Verifier locals at `end_label` when a switch dispatch, trailing empty group,
    /// or emitted `break` targets the end of the switch.
    pub(crate) exit_frame: Option<FrameLocalsId>,
}

/// Analysis result for one method: ordered locals, occurrence resolution, and
/// lazily materialized verifier-local snapshots.
pub struct MethodInfo {
    /// Parameters followed by locals in declaration order.
    pub locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, LocalId>,
    stmt_frames: FxHashMap<Span, StmtFrames>,
    switch_plans: Vec<SwitchPlan>,
    frame_locals: Vec<Vec<FrameLocal>>,
    entry_frame_locals: FrameLocalsId,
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

    pub(crate) fn init_conversion(&self, name: &Name) -> Conversion {
        self.local(name).init_conversion.unwrap_or_else(|| {
            panic!(
                "local `{}` at {:?} has no initializer conversion",
                name.text, name.span
            )
        })
    }

    pub(crate) fn entry_frame_locals_id(&self) -> FrameLocalsId {
        self.entry_frame_locals
    }

    pub(crate) fn exit_frame(&self, span: Span) -> FrameLocalsId {
        match self.stmt_frames.get(&span) {
            Some(StmtFrames::Exit(id)) => *id,
            other => panic!("sema did not record exit frame locals at {span:?}: {other:?}"),
        }
    }

    pub(crate) fn loop_frames(&self, span: Span) -> LoopFrames {
        match self.stmt_frames.get(&span) {
            None => LoopFrames::default(),
            Some(StmtFrames::Loop(frames)) => *frames,
            Some(other) => panic!("expected loop frames at {span:?}, found {other:?}"),
        }
    }

    pub(crate) fn switch_plan(&self, span: Span) -> &SwitchPlan {
        match self.stmt_frames.get(&span) {
            Some(StmtFrames::Switch(id)) => &self.switch_plans[id.index()],
            other => panic!("sema did not record switch plan at {span:?}: {other:?}"),
        }
    }

    pub(crate) fn frame_locals_table(&self) -> &[Vec<FrameLocal>] {
        &self.frame_locals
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

    pub(crate) fn compound(&self, expr: ExprId) -> CompoundAssignmentFacts {
        self.expr_facts.compound(expr)
    }

    pub(crate) fn conditional(&self, expr: ExprId) -> ConditionalFacts {
        self.expr_facts.conditional(expr)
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

    pub(crate) fn expr_when_true(&self, expr: ExprId) -> FrameLocalsId {
        self.expr_facts.expr_when_true(expr)
    }

    pub(crate) fn expr_when_false(&self, expr: ExprId) -> FrameLocalsId {
        self.expr_facts.expr_when_false(expr)
    }

    pub(crate) fn expr_after(&self, expr: ExprId) -> FrameLocalsId {
        self.expr_facts.expr_after(expr)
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

/// Whether an `int` constant fits a `byte`, `short`, `char`, or `int` target.
fn fits_integral_target(target: PrimitiveType, value: i32) -> bool {
    match target {
        PrimitiveType::Byte => i8::try_from(value).is_ok(),
        PrimitiveType::Short => i16::try_from(value).is_ok(),
        PrimitiveType::Char => u16::try_from(value).is_ok(),
        PrimitiveType::Int => true,
        PrimitiveType::Boolean
        | PrimitiveType::Long
        | PrimitiveType::Float
        | PrimitiveType::Double => false,
    }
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
    use crate::ast::{ExprKind, LocalDeclarator, PrimitiveType, StmtKind, Type};

    use super::{
        BoolFrames, Conversion, ExprFrames, ExpressionAttribution, FrameLocal, FrameLocalsId,
        InvocationKind, analyze,
    };

    fn primitive_conversion(conversion: Conversion, source: PrimitiveType, target: PrimitiveType) {
        assert_eq!(conversion.source(), source);
        assert_eq!(conversion.target(), target);
    }

    fn analyze_main(body: &str) -> (crate::ast::CompilationUnit, super::Analysis) {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        let tokens = crate::lexer::lex(&source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit).unwrap();
        (unit, analysis)
    }

    fn args_frame() -> FrameLocal {
        FrameLocal::Object("[Ljava/lang/String;".into())
    }

    #[test]
    fn dense_fact_layouts_stay_compact() {
        assert_eq!(std::mem::size_of::<ExpressionAttribution>(), 8);
        assert_eq!(std::mem::size_of::<ExprFrames>(), 8);
        assert_eq!(std::mem::size_of::<BoolFrames>(), 12);
    }

    #[test]
    fn attribution_records_complete_lowering_facts() {
        let source = "public class X { public static void main(String[] args) { byte b = 1; long l = 2L; double d = b + l; b += l; l <<= l; if (b < d) {} System.out.println(b); System.out.println(\"text\"); } }";
        let tokens = crate::lexer::lex(source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit).unwrap();
        let info = &analysis.methods[0];
        let body = &unit.class.methods[0].body;

        let StmtKind::LocalDecl(decl) = &body[0].kind else {
            panic!("expected byte local decl");
        };
        primitive_conversion(
            info.init_conversion(&decl.declarators[0].name),
            PrimitiveType::Int,
            PrimitiveType::Byte,
        );

        let StmtKind::LocalDecl(decl) = &body[2].kind else {
            panic!("expected double local decl");
        };
        let sum = decl.declarators[0]
            .init
            .expect("expected initialized local");
        assert!(matches!(unit.exprs[sum], ExprKind::Binary { .. }));
        let sum_facts = analysis.binary(sum);
        assert_eq!(sum_facts.promoted_type(), PrimitiveType::Long);
        primitive_conversion(sum_facts.left(), PrimitiveType::Byte, PrimitiveType::Long);
        primitive_conversion(sum_facts.right(), PrimitiveType::Long, PrimitiveType::Long);
        primitive_conversion(
            info.init_conversion(&decl.declarators[0].name),
            PrimitiveType::Long,
            PrimitiveType::Double,
        );

        let StmtKind::Expr(compound_expr) = body[3].kind else {
            panic!("expected compound assign statement");
        };
        let compound = analysis.compound(compound_expr);
        assert_eq!(compound.promoted_type(), PrimitiveType::Long);
        primitive_conversion(compound.left(), PrimitiveType::Byte, PrimitiveType::Long);
        primitive_conversion(compound.right(), PrimitiveType::Long, PrimitiveType::Long);
        primitive_conversion(compound.result(), PrimitiveType::Long, PrimitiveType::Byte);

        let StmtKind::Expr(shift_expr) = body[4].kind else {
            panic!("expected shift compound assign statement");
        };
        let shift = analysis.compound(shift_expr);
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

    #[test]
    fn straight_line_500_locals_and_expressions_uses_entry_frame_only_and_dense_call_ids() {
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
        // Straight-line value-position Assign, CompoundAssign, Update, Unary::Plus,
        // final constants, and folded ternary expressions allocate zero extra snapshots.
        body.push_str(
            "final int FC = 7; int straight = (v0 = +v0) + (v0 += 2) + (++v0) + (v0++) + (true ? FC : 1 / 0);\n",
        );
        for i in 0..500usize {
            let _ = writeln!(body, "System.out.println(v{i});");
        }

        let (unit, analysis) = analyze_main(&body);
        let info = &analysis.methods[0];
        let stmts = &unit.class.methods[0].body;
        assert_eq!(stmts.len(), 1_002);
        assert_eq!(info.frame_locals.len(), 1);
        assert_eq!(info.frame_locals.capacity(), 1);
        assert!(analysis.expr_facts.bool_frames.is_empty());
        assert!(info.stmt_frames.is_empty());
        assert_eq!(info.stmt_frames.capacity(), 0);
        assert!(info.switch_plans.is_empty());
        assert_eq!(info.switch_plans.capacity(), 0);
        assert_eq!(info.entry_frame_locals_id().index(), 0);
        assert_eq!(info.frame_locals[0], vec![args_frame()]);
        assert!(
            analysis
                .expr_facts
                .frames
                .iter()
                .all(|f| *f == ExprFrames::None)
        );

        assert_eq!(analysis.expr_facts.calls.len(), 500);
        for (i, stmt) in stmts[502..].iter().enumerate() {
            let StmtKind::Expr(call_expr) = stmt.kind else {
                panic!("expected println statement at index {i}");
            };
            assert_eq!(
                analysis.expr_facts.attributions[call_expr.index()],
                ExpressionAttribution::Call(super::CallId::new(i))
            );
            let resolved = analysis.call(call_expr);
            assert!(std::ptr::eq(resolved, &analysis.expr_facts.calls[i]));
            assert_eq!(resolved.invocation().descriptor(), expected_descs[i]);
        }
    }

    #[test]
    fn lexical_scope_reclaims_slots_and_retains_max_locals_high_water() {
        let body = "\
            { long l1 = 1L; long l2 = 2L; }
            { int reused = 3; }
            boolean c = true;
            if (c) { int thenLocal = 4; } else { int elseLocal = 5; }";
        let (_, analysis) = analyze_main(body);
        let info = &analysis.methods[0];

        assert_eq!(info.locals[0].name, "args");
        assert_eq!(info.locals[0].slot, 0);
        assert_eq!(info.locals[1].name, "l1");
        assert_eq!(info.locals[1].slot, 1);
        assert_eq!(info.locals[2].name, "l2");
        assert_eq!(info.locals[2].slot, 3);
        assert_eq!(info.locals[3].name, "reused");
        assert_eq!(info.locals[3].slot, 1);
        assert_eq!(info.locals[4].name, "c");
        assert_eq!(info.locals[4].slot, 1);
        assert_eq!(info.locals[5].name, "thenLocal");
        assert_eq!(info.locals[5].slot, 2);
        assert_eq!(info.locals[6].name, "elseLocal");
        assert_eq!(info.locals[6].slot, 2);
        assert_eq!(info.max_locals, 5);
    }

    #[test]
    #[should_panic(expected = "queried expr_when_false on unreachable false side")]
    fn expr_when_false_panics_on_always_true() {
        let (unit, analysis) = analyze_main("int x = 1, y = 2; if ((x < y) || true) {}");
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[1].kind else {
            panic!("expected if");
        };
        assert_eq!(
            analysis.boolean_flow(cond),
            super::BooleanFlow::Always(true)
        );
        let _ = analysis.expr_when_false(cond);
    }

    #[test]
    #[should_panic(expected = "queried expr_when_true on unreachable true side")]
    fn expr_when_true_panics_on_always_false() {
        let (unit, analysis) = analyze_main("int x = 1, y = 2; if ((x < y) && false) {}");
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[1].kind else {
            panic!("expected if");
        };
        assert_eq!(
            analysis.boolean_flow(cond),
            super::BooleanFlow::Always(false)
        );
        let _ = analysis.expr_when_true(cond);
    }

    #[test]
    fn record_bool_frames_canonicalizes_always_equal_da_asymmetric_and_three_way_splits() {
        // Always(true) compresses to ExprFrames::Same with zero BoolFrames entries.
        let (unit, analysis) = analyze_main("int x = 1, y = 2; if ((x < y) || true) {}");
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[1].kind else {
            panic!("expected if");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Same(_)
        ));
        assert!(analysis.expr_facts.bool_frames.is_empty());
        assert_eq!(analysis.expr_when_true(cond), analysis.expr_after(cond));

        // Cached equal-da Dynamic (`c && d`) compresses to ExprFrames::Same with zero duplicates.
        let (unit, analysis) = analyze_main("boolean c = true, d = false; if (c && d) {}");
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[1].kind else {
            panic!("expected if");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Same(_)
        ));
        assert!(analysis.expr_facts.bool_frames.is_empty());
        assert_eq!(analysis.expr_when_true(cond), analysis.expr_after(cond));
        assert_eq!(analysis.expr_when_false(cond), analysis.expr_after(cond));
        assert_eq!(analysis.methods[0].frame_locals_table().len(), 2);

        // Unmaterialized strict-intersection equal-da ternary compresses to ExprFrames::Same
        // with exactly five pairwise distinct entries in frame_locals_table.
        let (unit, analysis) = analyze_main(
            "boolean c = true; int x, y, z; if (c ? (((x = 1) + (y = 2)) == 3) : (((x = 3) + (z = 4)) == 7)) {}",
        );
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[2].kind else {
            panic!("expected if");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Same(_)
        ));
        assert!(analysis.expr_facts.bool_frames.is_empty());
        assert_eq!(analysis.expr_when_true(cond), analysis.expr_after(cond));
        assert_eq!(analysis.expr_when_false(cond), analysis.expr_after(cond));
        let table = analysis.methods[0].frame_locals_table();
        assert_eq!(table.len(), 5);
        for i in 0..table.len() {
            for j in (i + 1)..table.len() {
                assert_ne!(
                    table[i], table[j],
                    "duplicate frame_locals entries at {i} and {j}: {:?}",
                    table[i]
                );
            }
        }

        // Asymmetric Dynamic allocates one Split entry where when_false == after != when_true.
        let (unit, analysis) = analyze_main("boolean c = true; int x; if (c && (x = 1) > 0) {}");
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[2].kind else {
            panic!("expected if");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Split(_)
        ));
        assert_eq!(analysis.expr_facts.bool_frames.len(), 1);
        assert_eq!(analysis.expr_when_false(cond), analysis.expr_after(cond));
        assert_ne!(analysis.expr_when_true(cond), analysis.expr_after(cond));

        // Three-way distinct Dynamic produces pairwise distinct when_true, when_false, and after,
        // while reusing the outer condition's incoming snapshot for after.
        let (unit, analysis) = analyze_main(
            "boolean c = true; int x, y; if (c ? ((x = 1) > 0 || true) : ((y = 2) > 0 && false)) {}",
        );
        let StmtKind::If { cond, .. } = unit.class.methods[0].body[2].kind else {
            panic!("expected if");
        };
        let ExprKind::Conditional { cond: c_expr, .. } = unit.exprs[cond] else {
            panic!("expected conditional");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Split(_)
        ));
        let wt = analysis.expr_when_true(cond);
        let wf = analysis.expr_when_false(cond);
        let after = analysis.expr_after(cond);
        assert_ne!(wt, wf);
        assert_ne!(wt, after);
        assert_ne!(wf, after);
        assert_eq!(after, analysis.expr_after(c_expr));
        assert_eq!(analysis.methods[0].frame_locals_table().len(), 4);
    }

    #[test]
    fn multi_word_frame_locals_preserves_category_two_widths_and_interior_top_holes() {
        use std::fmt::Write as _;

        let mut body = String::new();
        let mut expected = vec![args_frame()];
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
        let StmtKind::If { cond, .. } = unit.class.methods[0].body.last().unwrap().kind else {
            panic!("expected if");
        };
        let cond_id = analysis.expr_after(cond);
        assert_eq!(info.frame_locals_table()[cond_id.index()], expected);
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
                    kind: StmtKind::LocalDecl(crate::ast::LocalDecl {
                        is_final: false,
                        ty: t1.into(),
                        declarators: vec![LocalDeclarator {
                            span: Span::new(24, 30),
                            line: 2,
                            name: Name {
                                text: "a".into(),
                                span: Span::new(24, 25),
                            },
                            init: Some(e1),
                        }],
                    }),
                },
                Stmt {
                    span: Span::new(31, 60),
                    line: 3,
                    kind: StmtKind::Expr(call_expr),
                },
            ],
            close_line: 4,
        };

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
            facts.record_same_frame(leaf_expr, FrameLocalsId::for_test(0));
            facts.record_split_frame(
                call_expr,
                FrameLocalsId::for_test(1),
                FrameLocalsId::for_test(2),
                FrameLocalsId::for_test(0),
            );
        }
        assert_eq!(facts.calls.len(), 1);
        assert_eq!(facts.bool_frames.len(), 1);
        assert_eq!(facts.call(call_expr).invocation().descriptor(), "(I)V");
        assert_eq!(facts.expr_type(leaf_expr), &PrimitiveType::Int.into());
        assert_eq!(
            facts.expr_constant(leaf_expr),
            Some(super::PrimitiveConstant::Int(1))
        );
    }

    #[test]
    #[should_panic(expected = "expression frame changed between visits")]
    fn expr_facts_frame_revisit_panics_on_mismatch() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_same_frame(expr, FrameLocalsId::for_test(0));
        facts.record_same_frame(expr, FrameLocalsId::for_test(1));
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
    fn lazy_frame_locals_omits_non_branching_and_unreachable_snapshots() {
        let preamble =
            "int i0 = 1; int i1 = 2; boolean flag = true; boolean p = true; boolean q = false;";
        for shape in [
            "boolean out = false && (i0 < i1);",
            "boolean out = true || (i0 < i1);",
            "boolean out = true && p;",
            "boolean out = false || p;",
            "boolean out = true ? p : q;",
            "boolean out = false ? p : q;",
            "int out = true ? i0 : i1;",
            "boolean out = (boolean) (true || p);",
            "boolean out = p;",
            "int out = -(~((int) (i0 + i1)));",
            "boolean out = p & (q);",
            "flag = p;",
            "flag &= p;",
            "System.out.println(\"text\");",
            "if (true) { i0 = 9; }",
            "do { int z = 1; } while (false);",
            "while (false && p) { if (i0 < i1) { break; } switch (i0) { case 1: break; } }",
            "for (int z = 0; false && p; z++) { if (i0 < i1) { break; } switch (i0) { case 1: break; } }",
        ] {
            let body = format!("{preamble} {shape}");
            let (_, analysis) = analyze_main(&body);
            let info = &analysis.methods[0];
            assert_eq!(
                info.frame_locals_table().len(),
                1,
                "non-branching `{shape}` allocated an extra snapshot"
            );
            assert!(info.stmt_frames.is_empty());
            assert!(info.switch_plans.is_empty());
            assert!(analysis.expr_facts.bool_frames.is_empty());
        }

        // Unreachable statements and every nested control-flow form allocate zero snapshots.
        let (_, analysis) = analyze_main(
            "int i0 = 1; int i1 = 2; boolean flag = true; boolean out; if (false) { out = i0 < i1; flag &= i0 < i1; System.out.println(i0 < i1); if (i0 < i1) { out = true; } while (i0 < i1) { if (i0 < i1) { out = true; } } for (int j = 0; j < 2; j += (i0 < i1 ? 1 : 2)) { if (i0 < i1) { out = true; } } do { if (i0 < i1) { out = true; } } while (i0 < i1); L: { if (i0 < i1) { break L; } } switch (i0) { case 1: if (i0 < i1) { out = true; } break; } if (i0 < i1) { out = true; } }",
        );
        let info = &analysis.methods[0];
        assert_eq!(info.frame_locals_table().len(), 1);
        assert!(info.stmt_frames.is_empty());
        assert!(info.switch_plans.is_empty());
        assert!(analysis.expr_facts.bool_frames.is_empty());

        // Code after any bytecode-diverging statement form allocates zero trailing snapshots
        // or switch plans, and diverging switches allocate no exit snapshot.
        let tail = "if (i0 < i1) { out = true; } switch (i0) { case 1: out = true; break; }";
        for (div, expected_stmt_frames, expected_switch_plans) in [
            ("if (true) { while (true) {} }", 1, 0),
            ("if (false) {} else { while (true) {} }", 1, 0),
            (
                "if (i0 < i1) { if (false) {} else { while (true) {} } } else { while (true) {} }",
                2,
                0,
            ),
            ("L: { if (false) { break L; } while (true) {} }", 1, 0),
            ("L: { if (true) { while (true) {} } }", 1, 0),
            (
                "L: { if (false) { while (i0 < i1) { break L; } } while (true) {} }",
                1,
                0,
            ),
            ("while (true) { if (false) { break; } }", 1, 0),
            ("while (true || flag) {}", 1, 0),
            ("for (;;) { if (false) { break; } }", 1, 0),
            ("for (; true || flag; ) {}", 1, 0),
            ("do {} while (true || flag);", 1, 0),
            ("do { if (true) { while (true) {} } } while (false);", 1, 0),
            ("do { if (false) { break; } } while (true);", 1, 0),
            (
                "do { if (false) { continue; } while (true) {} } while (false);",
                1,
                0,
            ),
            (
                "switch (i0) { case 1: if (false) { break; } while (true) {} default: while (true) {} }",
                3,
                1,
            ),
            (
                "switch (i0) { default: if (true) { while (true) {} } int deadInGroup = 1; }",
                2,
                1,
            ),
            (
                "switch (i0) { default: i0 = 2; case 1: if (true) { while (true) {} } }",
                2,
                1,
            ),
        ] {
            let prefix = "int i0 = 1; int i1 = 2; boolean flag = false; boolean out;";
            let (_, base_analysis) = analyze_main(&format!("{prefix} {div}"));
            let (_, analysis) = analyze_main(&format!("{prefix} {div} {tail}"));
            let info = &analysis.methods[0];
            assert_eq!(
                info.stmt_frames.len(),
                expected_stmt_frames,
                "unexpected stmt_frames after diverging `{div}`"
            );
            assert_eq!(
                info.switch_plans.len(),
                expected_switch_plans,
                "unexpected switch_plans after diverging `{div}`"
            );
            assert_eq!(
                info.frame_locals_table().len(),
                base_analysis.methods[0].frame_locals_table().len(),
                "trailing snapshots allocated after diverging `{div}`"
            );
            if expected_switch_plans == 1 {
                assert_eq!(info.switch_plans[0].exit_frame, None);
                assert_eq!(
                    info.frame_locals_table().len(),
                    2,
                    "diverging switch `{div}` materialized an unused exit snapshot"
                );
            }
            assert!(
                analysis.expr_facts.bool_frames.is_empty(),
                "trailing bool_frames allocated after diverging `{div}`"
            );
        }

        // Unreachable branching for-update and do-condition allocate zero extra snapshots.
        let (_, base_for) = analyze_main("int u; for (int i = 0; i < 3; i++) { break; }");
        let (_, dead_upd_for) =
            analyze_main("int u; for (int i = 0; i < 3; u = 1, i += (u < 2 ? 1 : 2)) { break; }");
        assert_eq!(
            dead_upd_for.methods[0].frame_locals_table().len(),
            base_for.methods[0].frame_locals_table().len()
        );
        let (_, base_do) = analyze_main("int u; boolean p = true; do { break; } while (false);");
        let (_, dead_cond_do) =
            analyze_main("int u; boolean p = true; do { break; } while (p && (u = 2) > 0);");
        assert_eq!(
            dead_cond_do.methods[0].frame_locals_table().len(),
            base_do.methods[0].frame_locals_table().len()
        );
        assert!(dead_cond_do.expr_facts.bool_frames.is_empty());

        // Always(false) while and for loops allocate no stmt_frames entry.
        for body in [
            "int i0 = 1; int i1 = 2; while ((i0 < i1) && false) {}",
            "int i0 = 1; int i1 = 2; for (; (i0 < i1) && false; ) {}",
        ] {
            let (_, analysis) = analyze_main(body);
            assert!(
                analysis.methods[0].stmt_frames.is_empty(),
                "Always(false) loop `{body}` allocated stmt_frames"
            );
        }

        // Single-pass breaking loops omit head and cont snapshots (verified via both fields and
        // table length starting from an uncached state); empty-update continuing for loops
        // materialize head without cont; non-breaking dynamic do-while omits exit.
        for (body, expect_head, expect_exit, expected_table_len) in [
            (
                "int a = 1; int b; while (true) { b = 2; break; }",
                false,
                true,
                2,
            ),
            (
                "int a = 1; int b; for (int i = 0; i < 3; i++) { b = 2; break; }",
                false,
                true,
                3,
            ),
            (
                "int a = 1; int b; boolean p = true; do { b = 2; break; } while (p);",
                false,
                true,
                2,
            ),
            (
                "for (int i = 0; i < 3; ) { if (i == 0) continue; break; }",
                true,
                true,
                4,
            ),
            ("int d = 0; do { d++; } while (d < 3);", true, false, 3),
        ] {
            let (unit, analysis) = analyze_main(body);
            let loop_stmt = unit.class.methods[0]
                .body
                .iter()
                .find(|s| s.kind.is_loop())
                .expect("expected loop statement");
            let frames = analysis.methods[0].loop_frames(loop_stmt.span);
            assert_eq!(
                frames.head.is_some(),
                expect_head,
                "head frame for `{body}`"
            );
            assert!(frames.cont.is_none(), "unexpected cont frame for `{body}`");
            assert_eq!(
                frames.exit.is_some(),
                expect_exit,
                "exit frame for `{body}`"
            );
            assert_eq!(
                analysis.methods[0].frame_locals_table().len(),
                expected_table_len,
                "unexpected snapshot count for `{body}`"
            );
        }
    }

    #[test]
    fn lazy_frame_locals_reuses_and_merges_if_snapshots() {
        use super::{FrameLocal, FrameLocalsId};
        use crate::ast::Stmt;

        fn last_println_arg_frame(
            arm: &Stmt,
            exprs: &crate::ast::ExprArena,
            analysis: &super::Analysis,
        ) -> Option<FrameLocalsId> {
            let StmtKind::Block(stmts) = &arm.kind else {
                return None;
            };
            let StmtKind::Expr(call_expr) = stmts.last()?.kind else {
                return None;
            };
            let ExprKind::Call { args, .. } = &exprs[call_expr] else {
                return None;
            };
            args.first.map(|arg| analysis.expr_after(arg))
        }

        struct IfSnapshots {
            cond: FrameLocalsId,
            exit: FrameLocalsId,
            then_cmp: Option<FrameLocalsId>,
            else_cmp: Option<FrameLocalsId>,
            exit_locals: Vec<FrameLocal>,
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
                cond,
                then_branch,
                else_branch,
            } = &if_stmt.kind
            else {
                unreachable!();
            };
            let exit = info.exit_frame(if_stmt.span);
            IfSnapshots {
                cond: analysis.expr_after(*cond),
                exit,
                then_cmp: last_println_arg_frame(then_branch, &unit.exprs, &analysis),
                else_cmp: else_branch
                    .as_deref()
                    .and_then(|arm| last_println_arg_frame(arm, &unit.exprs, &analysis)),
                exit_locals: info.frame_locals_table()[exit.index()].clone(),
                table_len: info.frame_locals_table().len(),
            }
        };

        let locals_x = vec![args_frame(), FrameLocal::Integer];
        let locals_xy = vec![args_frame(), FrameLocal::Integer, FrameLocal::Integer];

        // CodeFree allocates zero extra snapshots.
        let (_, analysis) = analyze_main("int x = 1; int y; if (true) { y = 1; }");
        assert_eq!(analysis.methods[0].frame_locals_table().len(), 1);
        assert!(analysis.methods[0].stmt_frames.is_empty());

        // Always(true) and Always(false) materialize cond, omit stmt_frames, and propagate taken-arm locals.
        for body in [
            "int x = 1; int y; if ((x < 2) || true) { y = 1; } System.out.println(x < 3);",
            "int x = 1; int y; if ((x < 2) && false) {} else { y = 1; } System.out.println(x < 3);",
        ] {
            let (unit, analysis) = analyze_main(body);
            let info = &analysis.methods[0];
            let StmtKind::If { cond, .. } = unit.class.methods[0].body[2].kind else {
                panic!("expected if");
            };
            let StmtKind::Expr(call_expr) = unit.class.methods[0].body[3].kind else {
                panic!("expected call");
            };
            let ExprKind::Call { args, .. } = &unit.exprs[call_expr] else {
                panic!("expected call");
            };
            let post_cmp = args.first.unwrap();
            let cond_id = analysis.expr_after(cond);
            assert_eq!(info.frame_locals_table()[cond_id.index()], locals_x);
            assert!(info.stmt_frames.is_empty());
            let post_id = analysis.expr_after(post_cmp);
            assert_ne!(post_id, cond_id);
            assert_eq!(info.frame_locals_table()[post_id.index()], locals_xy);
            assert_eq!(info.frame_locals_table().len(), 3);
        }

        // Dynamic without else reuses cond snapshot as exit.
        let no_else = inspect_if("int x = 1; int y; if (x < 2) { y = 1; }");
        assert_eq!(no_else.exit, no_else.cond);
        assert_eq!(no_else.exit_locals, locals_x);
        assert_eq!(no_else.table_len, 2);

        // Else arm restores cond's cached snapshot instead of inheriting then's snapshot.
        let restore_else = inspect_if(
            "int x = 1; int y; if (x < 2) { y = 1; System.out.println(y < 3); } else { System.out.println(x < 3); }",
        );
        assert_eq!(restore_else.else_cmp, Some(restore_else.cond));
        assert_eq!(restore_else.exit, restore_else.cond);
        assert_ne!(restore_else.then_cmp, Some(restore_else.cond));
        assert_eq!(restore_else.exit_locals, locals_x);
        assert_eq!(restore_else.table_len, 3);

        // Dynamic with disjoint arm assignments and arm-local branches reuses incoming cond snapshot as exit.
        let disjoint = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; System.out.println(y < 2); } else { z = 2; System.out.println(z < 3); }",
        );
        assert_eq!(disjoint.exit, disjoint.cond);
        assert_ne!(Some(disjoint.exit), disjoint.then_cmp);
        assert_ne!(Some(disjoint.exit), disjoint.else_cmp);
        assert_eq!(disjoint.exit_locals, locals_x);
        assert_eq!(disjoint.table_len, 4);

        // Dynamic with matching unmaterialized arms allocates one exit snapshot.
        let matching = inspect_if("int x = 1; int y; if (x < 2) { y = 1; } else { y = 2; }");
        assert_ne!(matching.exit, matching.cond);
        assert_eq!(matching.exit_locals, locals_xy);
        assert_eq!(matching.table_len, 3);

        // Dynamic where only then materialized {args, x, y} reuses then's snapshot.
        let then_only = inspect_if(
            "int x = 1; int y; if (x < 2) { y = 1; System.out.println(y < 3); } else { y = 2; }",
        );
        assert_eq!(Some(then_only.exit), then_only.then_cmp);
        assert_eq!(then_only.exit_locals, locals_xy);
        assert_eq!(then_only.table_len, 3);

        // Dynamic where only else materialized {args, x, y} reuses else's snapshot.
        let else_only = inspect_if(
            "int x = 1; int y; if (x < 2) { y = 1; } else { y = 2; System.out.println(y < 3); }",
        );
        assert_eq!(Some(else_only.exit), else_only.else_cmp);
        assert_eq!(else_only.exit_locals, locals_xy);
        assert_eq!(else_only.table_len, 3);

        // Dynamic strict-subset (true, false), both arms materialized -> exit == then_cmp, excludes z.
        let sub_then = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; System.out.println(y < 2); } else { y = 1; z = 2; System.out.println(z < 3); }",
        );
        assert_eq!(Some(sub_then.exit), sub_then.then_cmp);
        assert_eq!(sub_then.exit_locals, locals_xy);
        assert_eq!(sub_then.table_len, 4);

        // Dynamic strict-subset (false, true), both arms materialized -> exit == else_cmp, excludes z.
        let sub_else = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; z = 2; System.out.println(z < 3); } else { y = 1; System.out.println(y < 2); }",
        );
        assert_eq!(Some(sub_else.exit), sub_else.else_cmp);
        assert_eq!(sub_else.exit_locals, locals_xy);
        assert_eq!(sub_else.table_len, 4);

        // Dynamic asymmetric strict-subset (true, false) where smaller arm does not branch:
        // must never reuse larger arm's snapshot containing unassigned z.
        let asym_then = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; } else { y = 1; z = 2; System.out.println(z < 3); }",
        );
        assert_ne!(Some(asym_then.exit), asym_then.else_cmp);
        assert_eq!(asym_then.exit_locals, locals_xy);
        assert_eq!(asym_then.table_len, 4);

        // Dynamic asymmetric strict-subset (false, true) where smaller arm does not branch:
        // must never reuse larger arm's snapshot containing unassigned z.
        let asym_else = inspect_if(
            "int x = 1; int y; int z; if (x < 2) { y = 1; z = 2; System.out.println(z < 3); } else { y = 1; }",
        );
        assert_ne!(Some(asym_else.exit), asym_else.then_cmp);
        assert_eq!(asym_else.exit_locals, locals_xy);
        assert_eq!(asym_else.table_len, 4);

        // Dynamic with strict intermediate intersection ({args, x, y, z} & {args, x, y, w} == {args, x, y})
        // allocates a fresh exit snapshot rather than reusing incoming or either arm.
        let intermediate = inspect_if(
            "int x = 1; int y; int z; int w; if (x < 2) { y = 1; z = 2; System.out.println(z < 3); } else { y = 1; w = 3; System.out.println(w < 4); }",
        );
        assert_ne!(intermediate.exit, intermediate.cond);
        assert_ne!(Some(intermediate.exit), intermediate.then_cmp);
        assert_ne!(Some(intermediate.exit), intermediate.else_cmp);
        assert_eq!(intermediate.exit_locals, locals_xy);
        assert_eq!(intermediate.table_len, 5);

        // Re-assigning an already-DA local via =, +=, or ++ preserves the cached frame_locals
        // snapshot, and parenthesizing a non-constant boolean expression allocates zero extra snapshots.
        let (unit, analysis) = analyze_main(
            "int x = 1; System.out.println(x < 2); x = 2; x += 1; x++; if ((x < 5)) {}",
        );
        let StmtKind::Expr(first_call) = unit.class.methods[0].body[1].kind else {
            panic!("expected first println");
        };
        let ExprKind::Call { args, .. } = &unit.exprs[first_call] else {
            panic!("expected call");
        };
        let first_cmp = args.first.unwrap();
        let StmtKind::If {
            cond: paren_cond, ..
        } = unit.class.methods[0].body[5].kind
        else {
            panic!("expected if");
        };
        let ExprKind::Paren(inner_cmp) = unit.exprs[paren_cond] else {
            panic!("expected parenthesized comparison");
        };
        let first_id = analysis.expr_after(first_cmp);
        assert_eq!(analysis.expr_after(inner_cmp), first_id);
        assert_eq!(analysis.expr_after(paren_cond), first_id);
        assert_eq!(analysis.methods[0].frame_locals_table().len(), 2);
        assert!(analysis.expr_facts.bool_frames.is_empty());

        // Untargeted default switch fallthrough allocates no unused exit_frame (even when DA
        // changes inside default) and leaves the unchanged-DA cache reusable by a later branch.
        let (unit, analysis) =
            analyze_main("int y = 1; int x; switch (y) { default: x = 1; } System.out.println(x);");
        let info = &analysis.methods[0];
        let switch_stmt = &unit.class.methods[0].body[2];
        assert_eq!(info.switch_plan(switch_stmt.span).exit_frame, None);
        assert_eq!(info.frame_locals_table().len(), 2);

        let (unit, analysis) =
            analyze_main("int x = 1; switch (x) { default: int tmp = 2; } if (x < 2) {}");
        let info = &analysis.methods[0];
        let switch_stmt = &unit.class.methods[0].body[1];
        let if_stmt = &unit.class.methods[0].body[2];
        let plan = info.switch_plan(switch_stmt.span);
        assert_eq!(plan.exit_frame, None);
        assert_eq!(info.exit_frame(if_stmt.span), plan.entry_frame);
        assert_eq!(info.frame_locals_table().len(), 2);

        // Missing default, trailing empty group, and emitted break all materialize switch exit_frame.
        for body in [
            "int x = 1; switch (x) { case 1: x = 2; }",
            "int x = 1; switch (x) { case 1: x = 2; break; default: }",
            "int x = 1; switch (x) { default: x = 2; break; }",
        ] {
            let (unit, analysis) = analyze_main(body);
            let switch_stmt = &unit.class.methods[0].body[1];
            assert!(
                analysis.methods[0]
                    .switch_plan(switch_stmt.span)
                    .exit_frame
                    .is_some(),
                "expected switch exit_frame for `{body}`"
            );
        }
    }
}
