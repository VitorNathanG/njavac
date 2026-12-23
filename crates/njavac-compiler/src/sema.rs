//! Semantic analysis: validation, name/slot resolution, DA/DU, constant
//! pre-resolution, overload selection, and expression typing.
//!
//! Declares the classes of the file (JLS 25 §7.6), collects the field,
//! constructor, and method headers of all of them in textual order (validating
//! duplicate members, `Object` hiding/override rules, and the JVMS 25 §4.3.3 255
//! parameter-slot limit), pre-resolves acyclic `final` `ConstantValue`
//! expressions, validates field initialization (JLS 25 §8.3.3 forward references
//! and §16.8 and §16.9 blank `final` DA/DU isolated from physical local slots),
//! analyzes the instance field initializers and initializer blocks once for all
//! constructors, and analyzes each constructor and method body.
//!
//! Attribution records each expression's static type, selected operand
//! conversions and promoted types, constant values, boolean flows, resolved
//! invocation facts, and lazy per-expression verifier-local snapshots. Lowering
//! consumes those decisions while retaining ownership of physical JVM forms.

mod analyzer;
mod constants;
mod schubfach;

pub(crate) use constants::{
    BooleanFlow, CompileConstant, PrimitiveConstant, compile_constant_to_utf16,
};
use constants::{
    ConcatFact, ConstantFact, fold_binary, fold_cast, fold_compare, fold_conditional, fold_logical,
    fold_paren, fold_unary,
};

use std::borrow::Cow;
use std::cmp::Ordering;
use std::num::NonZeroU8;
use std::ops::Range;

use crate::ast::{
    ArrayElement, ArrayInitArena, ArrayInitId, ArrayType, BinOp, Class, ClassId, ClassMember,
    ClassTable, ClassTableError, ClassType, CmpOp, CompilationUnit, ExprArena, ExprId, ExprKind,
    MethodBody, MethodDecl, Name, Param, PrimitiveType, ReturnTypeSyntax, Type, TypeBase,
    TypeSyntax, UnaryOp, VarInit, Visibility,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::span::Span;

/// Internal name of every constructor.
const CONSTRUCTOR_NAME: &str = "<init>";

/// Stable identity of one local declaration within one analyzed body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalId(usize);

/// Stable identity of one field declared in the compilation unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(usize);

impl FieldId {
    pub(crate) fn index(self) -> usize {
        self.0
    }
}

/// Stable identity of one method declared in its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MethodId(usize);

impl MethodId {
    pub(crate) fn index(self) -> usize {
        self.0
    }
}

/// Stable identity of one constructor of its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConstructorId(usize);

/// Monotonic textual declaration order shared across the field declarators
/// and initializer blocks of one class for JLS 25 §8.3.3 forward-reference validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct MemberOrder(usize);

/// Resolved variable binding recorded for one source name or qualified field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedVar {
    Local(LocalId),
    Field { id: FieldId, access: FieldAccess },
}

/// How source code selects a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldAccess {
    /// By simple name, or through the class name. Evaluates no qualifier.
    Direct,
    /// Through a qualifier expression, which is evaluated even if the field is
    /// static.
    Expression,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Finality {
    Mutable,
    BlankFinal,
    NonBlankFinal,
}

/// Semantic information recorded for one field declaration.
pub struct FieldInfo {
    pub(crate) id: FieldId,
    pub(crate) owner: ClassId,
    pub(crate) is_static: bool,
    pub(crate) name: String,
    pub(crate) declaration: Span,
    pub(crate) visibility: Visibility,
    pub(crate) finality: Finality,
    pub(crate) ty: Type,
    pub(crate) member_order: MemberOrder,
    pub(crate) init: Option<VarInit>,
    pub(crate) constant_value: Option<CompileConstant>,
    pub(crate) init_conversion: Option<ValueConversion>,
}

impl FieldInfo {
    pub fn is_final(&self) -> bool {
        self.finality != Finality::Mutable
    }

    pub(crate) fn constant_value(&self) -> Option<&CompileConstant> {
        self.constant_value.as_ref()
    }

    pub(crate) fn init_conversion(&self) -> ValueConversion {
        self.init_conversion.unwrap_or_else(|| {
            panic!(
                "field `{}` has no recorded initializer conversion",
                self.name
            )
        })
    }
}

/// Resolved header for one method or constructor. A constructor is named
/// `<init>`, returns `void`, and is neither static nor final.
pub struct MethodHeader {
    pub(crate) name: String,
    pub(crate) visibility: Visibility,
    pub(crate) is_static: bool,
    pub(crate) is_final: bool,
    pub(crate) params: Vec<Type>,
    pub(crate) return_type: Type,
    pub(crate) descriptor: String,
}

/// Semantic information recorded for one parameter or local declaration.
pub struct LocalInfo {
    pub name: String,
    pub declaration: Span,
    pub ty: Type,
    pub slot: u16,
    pub(crate) finality: Finality,
    pub(crate) constant: Option<CompileConstant>,
    pub(crate) init_conversion: Option<ValueConversion>,
}

/// Sema's classfile-independent view of one verifier-local entry. `Long` and
/// `Double` each consume two physical local slots but occupy one entry here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FrameLocal {
    Top,
    Integer,
    Float,
    Long,
    Double,
    /// A class type after erasure.
    Class(ClassType),
    /// An array type after erasure.
    Array(ArrayType),
    /// `this` in a constructor before the constructor it calls returns.
    UninitializedThis,
}

/// Typed index into the verifier-local snapshots of an analyzed or emitted body.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct FrameLocalsId(u32);

impl FrameLocalsId {
    pub(crate) fn new(index: usize) -> Self {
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
pub(crate) enum ValueConversion {
    Primitive(Conversion),
    Reference,
}

impl ValueConversion {
    pub(crate) fn from_convertible(source: Type, target: Type) -> Self {
        match (source.as_primitive(), target.as_primitive()) {
            (Some(s), Some(t)) => ValueConversion::Primitive(Conversion::new(s, t)),
            (None, None) => {
                assert!(
                    is_reference_subtype(source, target),
                    "reference conversion requires subtype: {source:?} -> {target:?}"
                );
                ValueConversion::Reference
            }
            _ => panic!("cannot convert between primitive and reference: {source:?} -> {target:?}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExpressionAttribution {
    Missing,
    Leaf,
    Operand(Conversion),
    Assign(ValueConversion),
    Binary(BinaryExpressionFacts),
    StringConcat,
    RefCompare,
    Compound(CompoundAssignmentFacts),
    Conditional(ConditionalFacts),
    RefConditional,
    ArrayLength,
    ArrayClone,
    Call(CallId),
}

enum DirectAttribution {
    Leaf,
    Operand(Conversion),
    Assign(ValueConversion),
    Binary(BinaryExpressionFacts),
    StringConcat,
    RefCompare,
    Compound(CompoundAssignmentFacts),
    Conditional(ConditionalFacts),
    RefConditional,
    ArrayLength,
    ArrayClone,
}

/// Resolved type and per-element conversions of one array initializer. Nested
/// array initializers convert as references.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ArrayInitFacts {
    array_type: ArrayType,
    element_conversions: Vec<ValueConversion>,
}

impl ArrayInitFacts {
    pub(crate) fn array_type(&self) -> ArrayType {
        self.array_type
    }

    pub(crate) fn element_conversions(&self) -> &[ValueConversion] {
        &self.element_conversions
    }
}

/// Compilation-unit expression facts indexed directly by `ExprId`, paired with
/// dense append-only side tables for calls and split boolean frames, and array
/// initializer facts indexed by `ArrayInitId`.
struct ExprFacts {
    types: Vec<Option<Type>>,
    attributions: Vec<ExpressionAttribution>,
    constants: Vec<Option<ConstantFact>>,
    boolean_flows: Vec<Option<BooleanFlow>>,
    frames: Vec<ExprFrames>,
    bool_frames: Vec<BoolFrames>,
    calls: Vec<ResolvedCall>,
    array_inits: Vec<Option<ArrayInitFacts>>,
}

impl ExprFacts {
    fn new(expr_count: usize, array_init_count: usize) -> Self {
        Self {
            types: vec![None; expr_count],
            attributions: vec![ExpressionAttribution::Missing; expr_count],
            constants: vec![None; expr_count],
            boolean_flows: vec![None; expr_count],
            frames: vec![ExprFrames::None; expr_count],
            bool_frames: Vec::new(),
            calls: Vec::new(),
            array_inits: std::iter::repeat_with(|| None)
                .take(array_init_count)
                .collect(),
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
            Some(previous) => assert_eq!(*previous, ty, "expression type changed between visits"),
            None => self.types[index] = Some(ty),
        }
        match &self.constants[index] {
            None => self.constants[index] = Some(constant),
            Some(previous) => assert_eq!(
                previous, &constant,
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
            DirectAttribution::Assign(conversion) => ExpressionAttribution::Assign(conversion),
            DirectAttribution::Binary(facts) => ExpressionAttribution::Binary(facts),
            DirectAttribution::StringConcat => ExpressionAttribution::StringConcat,
            DirectAttribution::RefCompare => ExpressionAttribution::RefCompare,
            DirectAttribution::Compound(facts) => ExpressionAttribution::Compound(facts),
            DirectAttribution::Conditional(facts) => ExpressionAttribution::Conditional(facts),
            DirectAttribution::RefConditional => ExpressionAttribution::RefConditional,
            DirectAttribution::ArrayLength => ExpressionAttribution::ArrayLength,
            DirectAttribution::ArrayClone => ExpressionAttribution::ArrayClone,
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

    fn record_array_init(&mut self, id: ArrayInitId, facts: ArrayInitFacts) {
        let previous = self.array_inits[id.0 as usize].replace(facts);
        assert!(
            previous.is_none(),
            "array initializer {id:?} attributed twice"
        );
    }

    fn array_init(&self, id: ArrayInitId) -> &ArrayInitFacts {
        self.array_inits[id.0 as usize]
            .as_ref()
            .unwrap_or_else(|| panic!("sema did not attribute array initializer {id:?}"))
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

    fn expr_type(&self, expr: ExprId) -> Type {
        self.types
            .get(expr.index())
            .copied()
            .flatten()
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

    fn assign_conversion(&self, expr: ExprId) -> ValueConversion {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Assign(conversion) => conversion,
            _ => panic!("expression {expr:?} has no attributed assignment conversion"),
        }
    }

    fn binary(&self, expr: ExprId) -> BinaryExpressionFacts {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Binary(facts) => facts,
            _ => panic!("expression {expr:?} has no attributed binary operands"),
        }
    }

    fn is_string_concat(&self, expr: ExprId) -> bool {
        matches!(
            self.expression_attribution(expr),
            ExpressionAttribution::StringConcat
        )
    }

    fn is_ref_compare(&self, expr: ExprId) -> bool {
        matches!(
            self.expression_attribution(expr),
            ExpressionAttribution::RefCompare
        )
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

    fn is_ref_conditional(&self, expr: ExprId) -> bool {
        matches!(
            self.expression_attribution(expr),
            ExpressionAttribution::RefConditional
        )
    }

    fn is_array_length(&self, expr: ExprId) -> bool {
        matches!(
            self.expression_attribution(expr),
            ExpressionAttribution::ArrayLength
        )
    }

    fn is_array_clone(&self, expr: ExprId) -> bool {
        matches!(
            self.expression_attribution(expr),
            ExpressionAttribution::ArrayClone
        )
    }

    fn call(&self, expr: ExprId) -> &ResolvedCall {
        match self.attributions.get(expr.index()) {
            Some(ExpressionAttribution::Call(id)) => &self.calls[id.index()],
            _ => panic!("sema did not resolve call {expr:?}"),
        }
    }

    fn constant_fact(&self, expr: ExprId) -> &ConstantFact {
        self.constants
            .get(expr.index())
            .and_then(Option::as_ref)
            .unwrap_or_else(|| panic!("sema did not record constant fact for {expr:?}"))
    }

    fn expr_constant(&self, expr: ExprId) -> Option<&CompileConstant> {
        self.constant_fact(expr).value()
    }

    fn expr_primitive_constant(&self, expr: ExprId) -> Option<PrimitiveConstant> {
        self.constant_fact(expr).primitive()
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

/// Dispatch shape for one reachable `switch` statement.
pub(crate) enum SwitchDispatch {
    /// Integral `switch` with sorted unique `(key, group_index)` pairs in
    /// strictly ascending `i32` order and the `after_selector` entry frame.
    Integral {
        cases: Vec<(i32, usize)>,
        entry_frame: FrameLocalsId,
    },
    /// Empty or `default`-only `String` `switch`: performs an O(1) null check
    /// without allocating a temporary slot or dispatch frames.
    StringEmpty,
    /// Non-empty `String` `switch` grouped by ascending signed `i32` UTF-16
    /// `hashCode`, with deterministic source-ordered collision buckets,
    /// `entry_frame`, and scoped temporary `String` slot + `dispatch_frame`.
    String {
        buckets: Vec<(i32, Vec<(JavaString, usize)>)>,
        entry_frame: FrameLocalsId,
        tmp_slot: u16,
        dispatch_frame: FrameLocalsId,
    },
}

/// Resolved switch dispatch table and verifier-local frames for one reachable `switch`.
pub(crate) struct SwitchPlan {
    pub(crate) dispatch: SwitchDispatch,
    /// Index of the `SwitchGroup` carrying `default:`, if present.
    pub(crate) default_group: Option<usize>,
    /// Verifier locals at `end_label` when a switch dispatch, trailing empty group,
    /// or emitted `break` targets the end of the switch.
    pub(crate) exit_frame: Option<FrameLocalsId>,
}

/// Java `String.hashCode()` over UTF-16 code units.
pub(super) fn java_string_hash(value: &JavaString) -> i32 {
    value
        .units()
        .iter()
        .fold(0i32, |h, &u| h.wrapping_mul(31).wrapping_add(i32::from(u)))
}

/// Analysis result for one body (a method, a constructor, the instance
/// initializers, or `<clinit>`): ordered locals, variable resolutions, return
/// conversions, and lazily materialized verifier snapshots.
pub struct MethodInfo {
    /// Parameters followed by locals in declaration order.
    pub locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, ResolvedVar>,
    return_conversions: FxHashMap<Span, ValueConversion>,
    stmt_frames: FxHashMap<Span, StmtFrames>,
    switch_plans: Vec<SwitchPlan>,
    frame_locals: Vec<Vec<FrameLocal>>,
    entry_frame_locals: FrameLocalsId,
    /// High-water local-slot count, counting `long`/`double` as two.
    pub max_locals: u16,
}

/// A class that declares an invoked method. `PrintStream` is not a type that the
/// language subset can name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InvocationOwner {
    Class(ClassType),
    PrintStream,
}

impl InvocationOwner {
    pub(crate) fn internal_name(self, classes: &ClassTable) -> &str {
        match self {
            InvocationOwner::Class(class) => class.internal_name(classes),
            InvocationOwner::PrintStream => "java/io/PrintStream",
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ResolvedInvocation {
    owner: InvocationOwner,
    member: Cow<'static, str>,
    descriptor: String,
    parameter_types: Vec<Type>,
    return_type: Type,
}

impl ResolvedInvocation {
    fn new(
        classes: &ClassTable,
        owner: InvocationOwner,
        member: impl Into<Cow<'static, str>>,
        parameter_types: Vec<Type>,
        return_type: Type,
    ) -> Self {
        Self {
            owner,
            member: member.into(),
            descriptor: method_descriptor(classes, &parameter_types, return_type),
            parameter_types,
            return_type,
        }
    }

    /// The constructor of `java.lang.Object`.
    fn object_constructor(classes: &ClassTable) -> Self {
        Self::new(
            classes,
            InvocationOwner::Class(ClassType::Object),
            CONSTRUCTOR_NAME,
            Vec::new(),
            Type::Void,
        )
    }

    pub(crate) fn owner(&self) -> InvocationOwner {
        self.owner
    }

    pub(crate) fn member(&self) -> &str {
        &self.member
    }

    pub(crate) fn descriptor(&self) -> &str {
        &self.descriptor
    }

    pub(crate) fn parameter_types(&self) -> &[Type] {
        &self.parameter_types
    }

    pub(crate) fn return_type(&self) -> Type {
        self.return_type
    }
}

/// What an invocation puts on the stack below its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CallReceiver {
    /// Nothing: a static method selected without a qualifier expression.
    None,
    /// The current object.
    This,
    /// The value of the qualifier expression.
    Qualifier,
    /// Nothing, after evaluating the qualifier expression for its effects.
    DiscardedQualifier,
    /// The object that a creation expression allocates.
    NewObject,
    /// `java.lang.System.out`.
    SystemOut,
}

/// Complete classfile-independent selection for one source invocation. The
/// receiver and method facts are resolved once; source spelling never reaches
/// lowering.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ResolvedCall {
    receiver: CallReceiver,
    invocation: ResolvedInvocation,
    argument_conversions: Vec<ValueConversion>,
}

impl ResolvedCall {
    fn new(
        receiver: CallReceiver,
        invocation: ResolvedInvocation,
        argument_types: &[Type],
    ) -> Self {
        assert_eq!(invocation.parameter_types.len(), argument_types.len());
        let argument_conversions = argument_types
            .iter()
            .zip(&invocation.parameter_types)
            .map(|(&argument, &parameter)| ValueConversion::from_convertible(argument, parameter))
            .collect();
        Self {
            receiver,
            invocation,
            argument_conversions,
        }
    }

    fn print_stream(
        classes: &ClassTable,
        member: &'static str,
        arg_and_param: Option<(Type, Type)>,
    ) -> Self {
        let (argument, parameter) = arg_and_param.unzip();
        let invocation = ResolvedInvocation::new(
            classes,
            InvocationOwner::PrintStream,
            member,
            parameter.into_iter().collect(),
            Type::Void,
        );
        Self::new(CallReceiver::SystemOut, invocation, argument.as_slice())
    }

    /// Select a method or constructor that `owner` declares.
    fn declared(
        classes: &ClassTable,
        owner: ClassId,
        receiver: CallReceiver,
        header: &MethodHeader,
        argument_types: &[Type],
    ) -> Self {
        let invocation = ResolvedInvocation::new(
            classes,
            InvocationOwner::Class(ClassType::Source(owner)),
            header.name.clone(),
            header.params.clone(),
            header.return_type,
        );
        Self::new(receiver, invocation, argument_types)
    }

    pub(crate) fn receiver(&self) -> CallReceiver {
        self.receiver
    }

    pub(crate) fn invocation(&self) -> &ResolvedInvocation {
        &self.invocation
    }

    pub(crate) fn argument_conversions(&self) -> &[ValueConversion] {
        &self.argument_conversions
    }
}

impl MethodInfo {
    pub(crate) fn var_resolution(&self, span: Span) -> ResolvedVar {
        *self
            .resolutions
            .get(&span)
            .unwrap_or_else(|| panic!("sema did not resolve variable occurrence at {span:?}"))
    }

    pub fn local_id(&self, name: &Name) -> LocalId {
        match self.var_resolution(name.span) {
            ResolvedVar::Local(id) => id,
            ResolvedVar::Field { .. } => {
                panic!(
                    "occurrence `{}` at {:?} resolved to a field, not a local",
                    name.text, name.span
                )
            }
        }
    }

    pub fn local(&self, name: &Name) -> &LocalInfo {
        &self.locals[self.local_id(name).0]
    }

    pub(crate) fn local_by_id(&self, id: LocalId) -> &LocalInfo {
        &self.locals[id.0]
    }

    pub fn slot(&self, name: &Name) -> u16 {
        self.local(name).slot
    }

    pub fn declared_type(&self, name: &Name) -> Type {
        self.local(name).ty
    }

    pub(crate) fn init_conversion(&self, name: &Name) -> ValueConversion {
        self.local(name).init_conversion.unwrap_or_else(|| {
            panic!(
                "local `{}` at {:?} has no initializer conversion",
                name.text, name.span
            )
        })
    }

    pub(crate) fn return_conversion(&self, stmt_span: Span) -> ValueConversion {
        *self
            .return_conversions
            .get(&stmt_span)
            .unwrap_or_else(|| panic!("sema did not record return conversion at {stmt_span:?}"))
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

/// Analysis result for one constructor. Frames of `body` hold uninitialized
/// `this` until the called constructor returns.
pub(crate) struct ConstructorInfo {
    pub(crate) header: MethodHeader,
    pub(crate) body: MethodInfo,
    pub(crate) call: ConstructorCall,
}

/// The constructor that a constructor calls first.
pub(crate) enum ConstructorCall {
    /// The superclass constructor. The instance initializers run after it.
    Super {
        /// Verifier locals right after the superclass constructor returns.
        initialized_frame: FrameLocalsId,
    },
    /// Another constructor of the same class.
    This(ResolvedCall),
}

/// Analysis of a compilation unit: the validated source basename, the class
/// table, the superclass constructor, the facts of all expressions, the fields of
/// all classes, and one analysis per class.
pub struct Analysis {
    arena_identity: (usize, usize),
    source_file: String,
    classes: ClassTable,
    super_constructor: ResolvedInvocation,
    expr_facts: ExprFacts,
    fields: Vec<FieldInfo>,
    /// One analysis per class in textual order.
    class_analyses: Vec<ClassAnalysis>,
}

/// Semantic facts of one class.
pub(crate) struct ClassAnalysis {
    pub(crate) id: ClassId,
    /// The positions of its fields among those of the compilation unit.
    fields: Range<usize>,
    /// The declared constructors in textual order, or the implicit one.
    pub(crate) constructors: Vec<ConstructorInfo>,
    /// The instance field initializers and initializer blocks, analyzed with
    /// `this` as their only local on entry.
    pub(crate) instance_init: MethodInfo,
    pub(crate) method_headers: Vec<MethodHeader>,
    pub(crate) methods: Vec<MethodInfo>,
    pub(crate) clinit: Option<MethodInfo>,
}

/// Extract the filename component after the last `/` or `\` separator.
fn source_basename(source_file: &str) -> &str {
    match source_file.rfind(['/', '\\']) {
        Some(idx) => &source_file[idx + 1..],
        None => source_file,
    }
}

/// Analyze a parsed compilation unit: the class names (JLS 25 §7.6), the member
/// headers of every class, the constant fields, then the bodies of every class.
pub fn analyze(unit: &CompilationUnit, source_file: &str) -> CompileResult<Analysis> {
    let basename = source_basename(source_file);
    let classes = declare_classes(unit, basename)?;
    let mut fields = Vec::new();
    let mut all_members = Vec::with_capacity(unit.classes.len());
    for class in &unit.classes {
        all_members.push(collect_class_headers(class, &classes, &mut fields)?);
    }

    // Pre-resolve acyclic constant expressions on NonBlankFinal fields.
    resolve_constant_values(unit, &classes, &all_members, &mut fields);

    let mut expr_facts = ExprFacts::new(unit.exprs.len(), unit.array_inits.len());
    let mut field_init_conversions = vec![None; fields.len()];
    let mut class_bodies = Vec::with_capacity(unit.classes.len());
    for (class, members) in unit.classes.iter().zip(&all_members) {
        class_bodies.push(analyze_class_bodies(
            class,
            &ClassContext {
                classes: &classes,
                members,
                all_members: &all_members,
                array_inits: &unit.array_inits,
                fields: &fields,
            },
            &unit.exprs,
            &mut expr_facts,
            &mut field_init_conversions,
        )?);
    }
    for (field, conv) in fields.iter_mut().zip(field_init_conversions) {
        field.init_conversion = conv;
    }
    let class_analyses = all_members
        .into_iter()
        .zip(class_bodies)
        .map(|(members, bodies)| ClassAnalysis {
            id: members.id,
            fields: members.fields,
            constructors: members
                .constructor_headers
                .into_iter()
                .zip(bodies.constructors)
                .map(|(header, analyzed)| analyzed.into_info(header))
                .collect(),
            instance_init: bodies.instance_init.into_body(),
            method_headers: members.method_headers,
            methods: bodies.methods,
            clinit: bodies.clinit,
        })
        .collect();

    Ok(Analysis {
        arena_identity: unit.exprs.identity(),
        source_file: basename.to_owned(),
        super_constructor: ResolvedInvocation::object_constructor(&classes),
        classes,
        expr_facts,
        fields,
        class_analyses,
    })
}

/// Declare the classes of a file named `file_name`. Only a `public` class must
/// have the name of the file.
fn declare_classes(unit: &CompilationUnit, file_name: &str) -> CompileResult<ClassTable> {
    let Some(expected_name) = file_name.strip_suffix(".java") else {
        let first = unit.classes.first().expect("compilation unit has a class");
        return Err(Diagnostic::semantic(
            first.name_span,
            format!("the name of source file `{file_name}` does not end in `.java`"),
        ));
    };
    let mut classes = ClassTable::default();
    for class in &unit.classes {
        classes.declare(&class.name).map_err(|error| match error {
            ClassTableError::Full => Diagnostic::unsupported_semantic(
                class.name_span,
                "more than 65536 classes in one file are unsupported",
            ),
            ClassTableError::Duplicate => {
                Diagnostic::semantic(class.name_span, format!("duplicate class `{}`", class.name))
            }
        })?;
        if class.is_public && class.name != expected_name {
            return Err(Diagnostic::semantic(
                class.name_span,
                format!(
                    "class `{}` is public, should be declared in a file named `{}.java`",
                    class.name, class.name
                ),
            ));
        }
    }
    Ok(classes)
}

struct ClassBodies {
    clinit: Option<MethodInfo>,
    instance_init: analyzer::InstanceInit,
    /// The declared constructors in textual order, or the implicit one.
    constructors: Vec<analyzer::AnalyzedConstructor>,
    methods: Vec<MethodInfo>,
}

fn analyze_class_bodies(
    class: &Class,
    context: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
    field_init_conversions: &mut [Option<ValueConversion>],
) -> CompileResult<ClassBodies> {
    let members = context.members;
    let needs_clinit_analysis = context
        .own_fields()
        .iter()
        .any(|f| f.is_static && (f.init.is_some() || f.finality == Finality::BlankFinal))
        || class
            .members
            .iter()
            .any(|member| matches!(member, ClassMember::StaticInit(_)));
    let clinit = if needs_clinit_analysis {
        Some(analyzer::analyze_clinit(
            class,
            context,
            exprs,
            expr_facts,
            field_init_conversions,
        )?)
    } else {
        None
    };
    let instance_init =
        analyzer::analyze_instance_init(class, context, exprs, expr_facts, field_init_conversions)?;

    let mut constructors = Vec::with_capacity(members.constructor_headers.len());
    let mut methods = Vec::with_capacity(members.method_headers.len());
    for member in &class.members {
        match member {
            ClassMember::Constructor(constructor) => {
                let header = &members.constructor_headers[constructors.len()];
                constructors.push(analyzer::analyze_constructor(
                    Some(constructor),
                    header,
                    context,
                    &instance_init,
                    exprs,
                    expr_facts,
                )?);
            }
            ClassMember::Method(method) => {
                let header = &members.method_headers[methods.len()];
                methods.push(analyzer::analyze_method(
                    method, header, context, exprs, expr_facts,
                )?);
            }
            ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }
    if constructors.is_empty() {
        constructors.push(analyzer::analyze_constructor(
            None,
            &members.constructor_headers[0],
            context,
            &instance_init,
            exprs,
            expr_facts,
        )?);
    }
    analyzer::check_constructor_cycles(&constructors)?;
    Ok(ClassBodies {
        clinit,
        instance_init,
        constructors,
        methods,
    })
}

/// What the analysis of the bodies of one class can refer to.
pub(super) struct ClassContext<'a> {
    pub(super) classes: &'a ClassTable,
    /// The members of the analyzed class.
    pub(super) members: &'a ClassMembers<'a>,
    all_members: &'a [ClassMembers<'a>],
    pub(super) array_inits: &'a ArrayInitArena,
    /// The fields of every class.
    pub(super) fields: &'a [FieldInfo],
}

impl<'a> ClassContext<'a> {
    fn this_class(&self) -> ClassId {
        self.members.id
    }

    fn class_name(&self) -> &'a str {
        self.classes.name(self.this_class())
    }

    fn members_of(&self, class: ClassId) -> &'a ClassMembers<'a> {
        &self.all_members[class.index()]
    }

    fn own_fields(&self) -> &'a [FieldInfo] {
        &self.fields[self.members.fields.clone()]
    }

    /// Whether the analyzed class can use a member of `owner` (JLS 25 §6.6.1).
    fn is_accessible(&self, owner: ClassId, visibility: Visibility) -> bool {
        visibility != Visibility::Private || owner == self.this_class()
    }
}

/// The resolved headers of the members that one class declares.
pub(super) struct ClassMembers<'a> {
    id: ClassId,
    /// The positions of its fields among those of the compilation unit.
    fields: Range<usize>,
    field_by_name: FxHashMap<&'a str, FieldId>,
    /// The declared constructors, or the implicit one.
    constructor_headers: Vec<MethodHeader>,
    method_headers: Vec<MethodHeader>,
    methods_by_name: FxHashMap<&'a str, Vec<MethodId>>,
    /// The order of each initializer block, static or not.
    initializer_block_orders: Vec<MemberOrder>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum ParamSigBase<'a> {
    Primitive(PrimitiveType),
    Named(&'a str),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ParamSigKey<'a> {
    base: ParamSigBase<'a>,
    dims: usize,
}

fn param_sig_key(ty: &TypeSyntax) -> ParamSigKey<'_> {
    let base = match &ty.base {
        TypeBase::Primitive(p) => ParamSigBase::Primitive(*p),
        TypeBase::Named(name) => ParamSigBase::Named(name.text.as_str()),
    };
    ParamSigKey {
        base,
        dims: ty.dims,
    }
}

fn param_signature(params: &[Param]) -> Vec<ParamSigKey<'_>> {
    params
        .iter()
        .map(|param| param_sig_key(&param.ty))
        .collect()
}

fn check_duplicate_params(params: &[Param]) -> CompileResult<()> {
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    for param in params {
        if !seen.insert(param.name.text.as_str()) {
            return Err(Diagnostic::semantic(
                param.name.span,
                format!("duplicate parameter `{}`", param.name.text),
            ));
        }
    }
    Ok(())
}

/// Enforce the JVMS 25 §4.3.3 limit of 255 parameter slots, of which `this` takes
/// one.
fn check_parameter_slots(params: &[Param], has_this: bool, span: Span) -> CompileResult<()> {
    let mut slots = usize::from(has_this);
    for param in params {
        slots = slots.saturating_add(match (&param.ty.base, param.ty.dims) {
            (TypeBase::Primitive(PrimitiveType::Long | PrimitiveType::Double), 0) => 2,
            _ => 1,
        });
    }
    if slots > 255 {
        return Err(Diagnostic::codegen(
            span,
            "method requires more than 255 parameter slots",
        ));
    }
    Ok(())
}

fn resolve_params(params: &[Param], classes: &ClassTable) -> CompileResult<Vec<Type>> {
    params
        .iter()
        .map(|param| resolve_declared_type(&param.ty, 0, classes))
        .collect()
}

fn method_descriptor(classes: &ClassTable, params: &[Type], return_type: Type) -> String {
    let mut descriptor = String::from("(");
    for param in params {
        param.write_descriptor(classes, &mut descriptor);
    }
    descriptor.push(')');
    return_type.write_descriptor(classes, &mut descriptor);
    descriptor
}

fn constructor_header(
    classes: &ClassTable,
    visibility: Visibility,
    params: Vec<Type>,
) -> MethodHeader {
    MethodHeader {
        name: CONSTRUCTOR_NAME.to_owned(),
        visibility,
        is_static: false,
        is_final: false,
        descriptor: method_descriptor(classes, &params, Type::Void),
        params,
        return_type: Type::Void,
    }
}

#[cfg(test)]
impl ClassMembers<'_> {
    /// A class without members, not even a constructor.
    fn empty(id: ClassId) -> Self {
        Self {
            id,
            fields: 0..0,
            field_by_name: FxHashMap::default(),
            constructor_headers: Vec::new(),
            method_headers: Vec::new(),
            methods_by_name: FxHashMap::default(),
            initializer_block_orders: Vec::new(),
        }
    }
}

/// Check the member headers of `class` and resolve them, adding its fields to
/// those of the compilation unit.
fn collect_class_headers<'a>(
    class: &'a Class,
    classes: &ClassTable,
    fields: &mut Vec<FieldInfo>,
) -> CompileResult<ClassMembers<'a>> {
    let class_id = classes.find(&class.name).expect("class is declared");
    let first_field = fields.len();

    // Whole-class semantic header checks (NJS0001): duplicate fields, duplicate
    // parameters, java.lang.Object hiding/override rules, duplicate signatures.
    let mut seen_fields: FxHashSet<&str> = FxHashSet::default();
    let mut seen_signatures: FxHashSet<(&str, Vec<ParamSigKey<'_>>)> = FxHashSet::default();
    let mut seen_constructors: FxHashSet<Vec<ParamSigKey<'_>>> = FxHashSet::default();

    for member in &class.members {
        match member {
            ClassMember::Field(field) => {
                for decl in &field.declarators {
                    if !seen_fields.insert(decl.name.text.as_str()) {
                        return Err(Diagnostic::semantic(
                            decl.name.span,
                            format!("duplicate field `{}`", decl.name.text),
                        ));
                    }
                }
            }
            ClassMember::Constructor(constructor) => {
                check_duplicate_params(&constructor.params)?;
                if !seen_constructors.insert(param_signature(&constructor.params)) {
                    return Err(Diagnostic::semantic(
                        constructor.name_span,
                        "duplicate constructor signature",
                    ));
                }
            }
            ClassMember::Method(method) => {
                check_duplicate_params(&method.params)?;
                validate_object_method_rules(method, classes)?;

                let sig_key = (method.name.text.as_str(), param_signature(&method.params));
                if !seen_signatures.insert(sig_key) {
                    return Err(Diagnostic::semantic(
                        method.name.span,
                        format!("duplicate method signature `{}`", method.name.text),
                    ));
                }
            }
            ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }

    // Parameter-slot hard-limit check (JVMS 25 §4.3.3, NJC0001) before unsupported-feature checks.
    for member in &class.members {
        match member {
            ClassMember::Constructor(constructor) => {
                check_parameter_slots(&constructor.params, true, constructor.name_span)?;
            }
            ClassMember::Method(method) => check_parameter_slots(
                &method.params,
                !method.modifiers.is_static(),
                method.name.span,
            )?,
            ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }

    // Unsupported-feature checks (NJS1001), type resolution, and member collection.
    let mut field_by_name: FxHashMap<&str, FieldId> = FxHashMap::default();
    let mut constructor_headers = Vec::new();
    let mut method_headers = Vec::new();
    let mut methods_by_name: FxHashMap<&str, Vec<MethodId>> = FxHashMap::default();
    let mut initializer_block_orders = Vec::new();
    let mut next_order = 0usize;

    for member in &class.members {
        match member {
            ClassMember::Field(field) => {
                if field.modifiers.is_transient() || field.modifiers.is_volatile() {
                    return Err(Diagnostic::unsupported_semantic(
                        field.span,
                        "transient and volatile field modifiers are unsupported",
                    ));
                }
                for decl in &field.declarators {
                    let ty = resolve_declared_type(&field.ty, decl.extra_dims, classes)?;
                    let id = FieldId(fields.len());
                    let member_order = MemberOrder(next_order);
                    next_order += 1;
                    let finality = match (field.modifiers.is_final(), decl.init.is_some()) {
                        (true, true) => Finality::NonBlankFinal,
                        (true, false) => Finality::BlankFinal,
                        (false, _) => Finality::Mutable,
                    };
                    fields.push(FieldInfo {
                        id,
                        owner: class_id,
                        is_static: field.modifiers.is_static(),
                        name: decl.name.text.clone(),
                        declaration: decl.name.span,
                        visibility: field.modifiers.visibility(),
                        finality,
                        ty,
                        member_order,
                        init: decl.init,
                        constant_value: None,
                        init_conversion: None,
                    });
                    field_by_name.insert(decl.name.text.as_str(), id);
                }
            }
            ClassMember::Constructor(constructor) => {
                let params = resolve_params(&constructor.params, classes)?;
                constructor_headers.push(constructor_header(
                    classes,
                    constructor.visibility,
                    params,
                ));
            }
            ClassMember::Method(method) => {
                if method.modifiers.is_synchronized() {
                    return Err(Diagnostic::unsupported_semantic(
                        method.span,
                        "synchronized methods are unsupported",
                    ));
                }
                match &method.body {
                    MethodBody::Native => {
                        return Err(Diagnostic::unsupported_semantic(
                            method.span,
                            "native methods are unsupported",
                        ));
                    }
                    MethodBody::Block {
                        is_strictfp: true, ..
                    } => {
                        return Err(Diagnostic::unsupported_semantic(
                            method.span,
                            "strictfp methods are unsupported",
                        ));
                    }
                    MethodBody::Block {
                        is_strictfp: false, ..
                    } => {}
                }

                let return_type = match &method.return_type {
                    ReturnTypeSyntax::Void(_) => Type::Void,
                    ReturnTypeSyntax::Type(ty) => resolve_declared_type(ty, 0, classes)?,
                };

                if method.name.text == "clone"
                    && method.params.is_empty()
                    && !return_type.is_object()
                {
                    return Err(Diagnostic::unsupported_semantic(
                        method.name.span,
                        "`clone` with a return type other than `Object` is unsupported",
                    ));
                }

                let params = resolve_params(&method.params, classes)?;
                let descriptor = method_descriptor(classes, &params, return_type);

                let id = MethodId(method_headers.len());
                method_headers.push(MethodHeader {
                    name: method.name.text.clone(),
                    visibility: method.modifiers.visibility(),
                    is_static: method.modifiers.is_static(),
                    is_final: method.modifiers.is_final(),
                    params,
                    return_type,
                    descriptor,
                });
                methods_by_name
                    .entry(method.name.text.as_str())
                    .or_default()
                    .push(id);
            }
            ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {
                initializer_block_orders.push(MemberOrder(next_order));
                next_order += 1;
            }
        }
    }

    if constructor_headers.is_empty() {
        // JLS 25 §8.8.9.
        constructor_headers.push(constructor_header(classes, class.visibility(), Vec::new()));
    }

    Ok(ClassMembers {
        id: class_id,
        fields: first_field..fields.len(),
        field_by_name,
        constructor_headers,
        method_headers,
        methods_by_name,
        initializer_block_orders,
    })
}

/// Resolve a declaration's type together with the bracket pairs after its name.
fn resolve_declared_type(
    ty: &TypeSyntax,
    extra_dims: u32,
    classes: &ClassTable,
) -> CompileResult<Type> {
    let dims = ty.dims.saturating_add(extra_dims as usize);
    resolve_type(&ty.base, dims, ty.span, classes)
}

/// Resolve the simple name of a class.
fn resolve_class(name: &str, span: Span, classes: &ClassTable) -> CompileResult<ClassType> {
    match (classes.find(name), name) {
        (None, "Object") => Ok(ClassType::Object),
        (None, "String") => Ok(ClassType::String),
        (Some(_), "Object" | "String") => Err(Diagnostic::unsupported_semantic(
            span,
            format!("source class `{name}` hides `java.lang.{name}`, which is unsupported"),
        )),
        (Some(id), _) => Ok(ClassType::Source(id)),
        (None, _) => Err(Diagnostic::unsupported_semantic(
            span,
            format!("reference type `{name}` is unsupported here"),
        )),
    }
}

/// Resolve a base type with `dims` array dimensions. An unsupported base is
/// reported before the JVMS 25 §4.3.2 limit of 255 dimensions.
fn resolve_type(
    base: &TypeBase,
    dims: usize,
    span: Span,
    classes: &ClassTable,
) -> CompileResult<Type> {
    let element = match base {
        TypeBase::Primitive(ty) => ArrayElement::from(*ty),
        TypeBase::Named(name) => resolve_class(&name.text, span, classes)?.into(),
    };
    let dims = u8::try_from(dims)
        .map_err(|_| Diagnostic::codegen(span, "array type exceeds JVM 255-dimension limit"))?;
    Ok(NonZeroU8::new(dims).map_or_else(|| element.into(), |dims| Type::array(element, dims)))
}

#[derive(Clone, Copy)]
enum ObjectMethodKind {
    FinalMethod,
    ToString,
    HashCode,
    Equals,
    Clone,
    Finalize,
}

fn match_object_method(method: &MethodDecl, classes: &ClassTable) -> Option<ObjectMethodKind> {
    let is_prim = |ty: &TypeSyntax, p: PrimitiveType| {
        ty.dims == 0 && matches!(ty.base, TypeBase::Primitive(actual) if actual == p)
    };
    match (method.name.text.as_str(), method.params.as_slice()) {
        ("toString", []) => Some(ObjectMethodKind::ToString),
        ("hashCode", []) => Some(ObjectMethodKind::HashCode),
        ("clone", []) => Some(ObjectMethodKind::Clone),
        ("finalize", []) => Some(ObjectMethodKind::Finalize),
        ("getClass", []) | ("notify", []) | ("notifyAll", []) | ("wait", []) => {
            Some(ObjectMethodKind::FinalMethod)
        }
        ("wait", [p0]) if is_prim(&p0.ty, PrimitiveType::Long) => {
            Some(ObjectMethodKind::FinalMethod)
        }
        ("wait", [p0, p1])
            if is_prim(&p0.ty, PrimitiveType::Long) && is_prim(&p1.ty, PrimitiveType::Int) =>
        {
            Some(ObjectMethodKind::FinalMethod)
        }
        ("equals", [p0])
            if classes.find("Object").is_none()
                && p0.ty.dims == 0
                && matches!(&p0.ty.base, TypeBase::Named(n) if n.text == "Object") =>
        {
            Some(ObjectMethodKind::Equals)
        }
        _ => None,
    }
}

fn validate_object_method_rules(method: &MethodDecl, classes: &ClassTable) -> CompileResult<()> {
    let Some(kind) = match_object_method(method, classes) else {
        return Ok(());
    };
    if method.modifiers.is_static() {
        return Err(Diagnostic::semantic(
            method.name.span,
            format!(
                "static method `{}` cannot hide instance method in java.lang.Object",
                method.name.text
            ),
        ));
    }

    let vis = method.modifiers.visibility();
    match kind {
        ObjectMethodKind::FinalMethod => Err(Diagnostic::semantic(
            method.name.span,
            format!(
                "cannot override final method `{}` in java.lang.Object",
                method.name.text
            ),
        )),
        ObjectMethodKind::ToString => {
            if vis != Visibility::Public {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "attempting to assign weaker access privileges for `toString`",
                ));
            }
            let valid_return = classes.find("String").is_none()
                && matches!(
                    &method.return_type,
                    ReturnTypeSyntax::Type(TypeSyntax {
                        base: TypeBase::Named(n),
                        dims: 0,
                        ..
                    }) if n.text == "String"
                );
            if !valid_return {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "return type is not compatible with `java.lang.Object.toString()`",
                ));
            }
            Ok(())
        }
        ObjectMethodKind::HashCode => {
            if vis != Visibility::Public {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "attempting to assign weaker access privileges for `hashCode`",
                ));
            }
            let valid_return = matches!(
                &method.return_type,
                ReturnTypeSyntax::Type(TypeSyntax {
                    base: TypeBase::Primitive(PrimitiveType::Int),
                    dims: 0,
                    ..
                })
            );
            if !valid_return {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "return type is not compatible with `java.lang.Object.hashCode()`",
                ));
            }
            Ok(())
        }
        ObjectMethodKind::Equals => {
            if vis != Visibility::Public {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "attempting to assign weaker access privileges for `equals`",
                ));
            }
            let valid_return = matches!(
                &method.return_type,
                ReturnTypeSyntax::Type(TypeSyntax {
                    base: TypeBase::Primitive(PrimitiveType::Boolean),
                    dims: 0,
                    ..
                })
            );
            if !valid_return {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "return type is not compatible with `java.lang.Object.equals(Object)`",
                ));
            }
            Ok(())
        }
        ObjectMethodKind::Finalize => {
            if !matches!(vis, Visibility::Public | Visibility::Protected) {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "attempting to assign weaker access privileges for `finalize`",
                ));
            }
            if !matches!(&method.return_type, ReturnTypeSyntax::Void(_)) {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "return type is not compatible with `java.lang.Object.finalize()`",
                ));
            }
            Ok(())
        }
        ObjectMethodKind::Clone => {
            if !matches!(vis, Visibility::Public | Visibility::Protected) {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "attempting to assign weaker access privileges for `clone`",
                ));
            }
            let invalid_return = matches!(
                &method.return_type,
                ReturnTypeSyntax::Void(_)
                    | ReturnTypeSyntax::Type(TypeSyntax {
                        base: TypeBase::Primitive(_),
                        dims: 0,
                        ..
                    })
            );
            if invalid_return {
                return Err(Diagnostic::semantic(
                    method.name.span,
                    "return type is not compatible with `java.lang.Object.clone()`",
                ));
            }
            Ok(())
        }
    }
}

#[derive(Clone)]
enum ConstResolveState {
    Unresolved,
    Evaluating,
    Resolved(Option<CompileConstant>),
}

/// Typed, acyclic three-state constant pre-resolver for `NonBlankFinal` fields
/// (JLS 25 §4.12.4, §15.29). Never mutates `ExprFacts` and defers all error
/// diagnostics to initializer and method body analysis.
fn resolve_constant_values(
    unit: &CompilationUnit,
    classes: &ClassTable,
    all_members: &[ClassMembers<'_>],
    fields: &mut [FieldInfo],
) {
    struct Resolver<'a> {
        classes: &'a ClassTable,
        all_members: &'a [ClassMembers<'a>],
        exprs: &'a ExprArena,
        fields: &'a [FieldInfo],
        states: Vec<ConstResolveState>,
    }

    impl Resolver<'_> {
        fn find_field(&self, class: ClassId, name: &str) -> Option<FieldId> {
            let members = &self.all_members[class.index()];
            members.field_by_name.get(name).copied()
        }

        fn eval_binary_chain(
            &mut self,
            root: ExprId,
            user: FieldId,
        ) -> Option<(Type, ConstantFact)> {
            enum Work {
                Eval(ExprId),
                FinishParen,
                EvalRight { op: BinOp, right: ExprId },
                CombineBinary(BinOp),
            }

            let mut work = vec![Work::Eval(root)];
            let mut values: Vec<(Type, ConcatFact)> = Vec::new();

            while let Some(step) = work.pop() {
                match step {
                    Work::Eval(expr) => match &self.exprs[expr] {
                        ExprKind::Paren(inner) => {
                            work.push(Work::FinishParen);
                            work.push(Work::Eval(*inner));
                        }
                        ExprKind::Binary { op, left, right } => {
                            work.push(Work::EvalRight {
                                op: *op,
                                right: *right,
                            });
                            work.push(Work::Eval(*left));
                        }
                        _ => {
                            let (ty, fact) = self.eval_expr(expr, user)?;
                            values.push((ty, ConcatFact::Fact(fact)));
                        }
                    },
                    Work::FinishParen => {
                        let (ty, val) = values.pop().expect("missing parenthesized operand");
                        values.push((ty, val.fold_paren()));
                    }
                    Work::EvalRight { op, right } => {
                        work.push(Work::CombineBinary(op));
                        work.push(Work::Eval(right));
                    }
                    Work::CombineBinary(op) => {
                        // Both operands are already evaluated unconditionally so cycles poison.
                        let (rt_ty, rf) = values.pop().expect("missing right binary operand");
                        let (lt_ty, lf) = values.pop().expect("missing left binary operand");
                        if op == BinOp::Add && (lt_ty.is_string() || rt_ty.is_string()) {
                            values.push((Type::string(), ConcatFact::combine(lf, rf)));
                        } else {
                            let (lt, rt) = (lt_ty.as_primitive()?, rt_ty.as_primitive()?);
                            let (ConcatFact::Fact(lf), ConcatFact::Fact(rf)) = (lf, rf) else {
                                unreachable!("primitive operand cannot be pending string")
                            };
                            let out_prim = if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor)
                                && lt == PrimitiveType::Boolean
                                && rt == PrimitiveType::Boolean
                            {
                                PrimitiveType::Boolean
                            } else if op.is_shift() {
                                if !lt.is_integral() || !rt.is_integral() {
                                    return None;
                                }
                                unary_promote(lt)
                            } else if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
                                if !lt.is_integral() || !rt.is_integral() {
                                    return None;
                                }
                                binary_promote(lt, rt)
                            } else {
                                if !lt.is_numeric() || !rt.is_numeric() {
                                    return None;
                                }
                                binary_promote(lt, rt)
                            };
                            values.push((
                                out_prim.into(),
                                ConcatFact::Fact(fold_binary(op, &lf, &rf)),
                            ));
                        }
                    }
                }
            }

            debug_assert_eq!(values.len(), 1);
            let (ty, val) = values.pop().expect("missing binary root");
            Some((ty, val.into_fact()))
        }

        fn resolve_field(&mut self, id: FieldId) -> Option<CompileConstant> {
            match &self.states[id.0] {
                ConstResolveState::Resolved(val) => return val.clone(),
                ConstResolveState::Evaluating => return None,
                ConstResolveState::Unresolved => {}
            }
            let field = &self.fields[id.0];
            if field.finality != Finality::NonBlankFinal || !field.ty.is_primitive_or_string() {
                self.states[id.0] = ConstResolveState::Resolved(None);
                return None;
            }
            // An array initializer never denotes a constant.
            let Some(VarInit::Expr(init)) = field.init else {
                self.states[id.0] = ConstResolveState::Resolved(None);
                return None;
            };
            self.states[id.0] = ConstResolveState::Evaluating;
            let resolved = match self.eval_expr(init, id) {
                Some((expr_ty, ConstantFact::Value(c))) => match (field.ty, c) {
                    (Type::Primitive(target_prim), CompileConstant::Primitive(prim_val)) => {
                        if is_assignment_convertible(field.ty, expr_ty)
                            || is_implicit_constant_narrowing(field.ty, expr_ty, Some(prim_val))
                        {
                            Some(CompileConstant::Primitive(prim_val.convert(target_prim)))
                        } else {
                            None
                        }
                    }
                    (target, CompileConstant::String(s))
                        if target.is_string() && expr_ty.is_string() =>
                    {
                        Some(CompileConstant::String(s))
                    }
                    _ => None,
                },
                _ => None,
            };
            self.states[id.0] = ConstResolveState::Resolved(resolved.clone());
            resolved
        }

        fn eval_expr(&mut self, expr: ExprId, user: FieldId) -> Option<(Type, ConstantFact)> {
            use ConstantFact::{NonConstant, Value};
            match &self.exprs[expr] {
                ExprKind::IntLit(v) => Some((
                    PrimitiveType::Int.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Int(*v))),
                )),
                ExprKind::LongLit(v) => Some((
                    PrimitiveType::Long.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Long(*v))),
                )),
                ExprKind::FloatLit(v) => Some((
                    PrimitiveType::Float.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Float(
                        v.to_bits(),
                    ))),
                )),
                ExprKind::DoubleLit(v) => Some((
                    PrimitiveType::Double.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Double(
                        v.to_bits(),
                    ))),
                )),
                ExprKind::BoolLit(v) => Some((
                    PrimitiveType::Boolean.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(*v))),
                )),
                ExprKind::NullLit => Some((Type::Null, NonConstant)),
                ExprKind::CharLit(v) => Some((
                    PrimitiveType::Char.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Char(*v))),
                )),
                ExprKind::StringLit(s) => {
                    Some((Type::string(), Value(CompileConstant::String(s.clone()))))
                }
                ExprKind::Name(name) => {
                    let user_field = &self.fields[user.0];
                    let fid = self.find_field(user_field.owner, &name.text)?;
                    let target = &self.fields[fid.0];
                    if target.is_static == user_field.is_static
                        && target.member_order >= user_field.member_order
                    {
                        return Some((target.ty, NonConstant));
                    }
                    let fact = self.resolve_field(fid).map_or(NonConstant, Value);
                    Some((target.ty, fact))
                }
                ExprKind::Select { qualifier, name } => {
                    let ExprKind::Name(cls) = &self.exprs[*qualifier] else {
                        return None;
                    };
                    let user_class = self.fields[user.0].owner;
                    if self.find_field(user_class, &cls.text).is_some() {
                        // The field hides the class.
                        return None;
                    }
                    let fid = self.find_field(self.classes.find(&cls.text)?, &name.text)?;
                    let ty = self.fields[fid.0].ty;
                    let fact = self.resolve_field(fid).map_or(NonConstant, Value);
                    Some((ty, fact))
                }
                ExprKind::Paren(inner) => {
                    let (ty, fact) = self.eval_expr(*inner, user)?;
                    Some((ty, fold_paren(&fact)))
                }
                ExprKind::Unary { op, expr: inner } => {
                    let (inner_ty, inner_fact) = self.eval_expr(*inner, user)?;
                    let inner_prim = inner_ty.as_primitive()?;
                    let out_prim = match op {
                        UnaryOp::Not => {
                            if inner_prim != PrimitiveType::Boolean {
                                return None;
                            }
                            PrimitiveType::Boolean
                        }
                        UnaryOp::Plus | UnaryOp::Neg => {
                            if !inner_prim.is_numeric() {
                                return None;
                            }
                            unary_promote(inner_prim)
                        }
                        UnaryOp::BitNot => {
                            if !inner_prim.is_integral() {
                                return None;
                            }
                            unary_promote(inner_prim)
                        }
                    };
                    Some((out_prim.into(), fold_unary(*op, &inner_fact)))
                }
                ExprKind::Cast { ty, expr: inner } => {
                    let target = ty.as_primitive()?;
                    let (source_ty, inner_fact) = self.eval_expr(*inner, user)?;
                    let source = source_ty.as_primitive()?;
                    let valid = (source.is_numeric() && target.is_numeric())
                        || (source == PrimitiveType::Boolean && target == PrimitiveType::Boolean);
                    if !valid {
                        return None;
                    }
                    Some((target.into(), fold_cast(Some(target), &inner_fact)))
                }
                ExprKind::Binary { .. } => self.eval_binary_chain(expr, user),
                ExprKind::Compare { op, left, right } => {
                    let (lt, lf) = self.eval_expr(*left, user)?;
                    let (rt, rf) = self.eval_expr(*right, user)?;
                    let valid = if matches!(op, CmpOp::Eq | CmpOp::Ne) {
                        (lt.is_boolean() && rt.is_boolean())
                            || (is_numeric(lt) && is_numeric(rt))
                            || (lt.is_reference_or_null()
                                && rt.is_reference_or_null()
                                && is_reference_comparable(lt, rt))
                    } else {
                        is_numeric(lt) && is_numeric(rt)
                    };
                    if !valid {
                        return None;
                    }
                    Some((PrimitiveType::Boolean.into(), fold_compare(*op, &lf, &rf)))
                }
                ExprKind::Logical { op, left, right } => {
                    // Traverse both operands unconditionally so cycles in
                    // unevaluated arms still poison to NonConstant.
                    let (lt, lf) = self.eval_expr(*left, user)?;
                    let (rt, rf) = self.eval_expr(*right, user)?;
                    if !lt.is_boolean() || !rt.is_boolean() {
                        return None;
                    }
                    Some((PrimitiveType::Boolean.into(), fold_logical(*op, &lf, &rf)))
                }
                ExprKind::Conditional {
                    cond,
                    then_expr,
                    else_expr,
                } => {
                    // Traverse all three subexpressions unconditionally so cycles
                    // in unevaluated arms poison to NonConstant.
                    let (ct, cf) = self.eval_expr(*cond, user)?;
                    let (tt, tf) = self.eval_expr(*then_expr, user)?;
                    let (et, ef) = self.eval_expr(*else_expr, user)?;
                    if !ct.is_boolean() {
                        return None;
                    }
                    let result_ty = if tt.is_boolean() && et.is_boolean() {
                        PrimitiveType::Boolean.into()
                    } else if is_numeric(tt) && is_numeric(et) {
                        conditional_numeric_type(
                            tt.primitive(),
                            et.primitive(),
                            tf.primitive(),
                            ef.primitive(),
                        )
                        .into()
                    } else if tt.is_reference_or_null() && et.is_reference_or_null() {
                        lub_reference(tt, et)
                    } else {
                        return None;
                    };
                    let folded = fold_conditional(result_ty, &cf, &tf, &ef);
                    Some((result_ty, folded))
                }
                ExprKind::This
                | ExprKind::NewObject(_)
                | ExprKind::Index { .. }
                | ExprKind::NewArray(_)
                | ExprKind::Assign { .. }
                | ExprKind::CompoundAssign { .. }
                | ExprKind::Update { .. }
                | ExprKind::Call { .. } => None,
            }
        }
    }

    let mut resolver = Resolver {
        classes,
        all_members,
        exprs: &unit.exprs,
        fields,
        states: vec![ConstResolveState::Unresolved; fields.len()],
    };

    for (idx, field) in fields.iter().enumerate() {
        if field.finality == Finality::NonBlankFinal {
            let _ = resolver.resolve_field(FieldId(idx));
        }
    }
    let states = resolver.states;
    for (field, state) in fields.iter_mut().zip(states) {
        if let ConstResolveState::Resolved(val) = state {
            field.constant_value = val;
        }
    }
}

impl Analysis {
    pub(crate) fn arena_identity(&self) -> (usize, usize) {
        self.arena_identity
    }

    pub fn source_file(&self) -> &str {
        &self.source_file
    }

    pub fn field(&self, id: FieldId) -> &FieldInfo {
        &self.fields[id.0]
    }

    pub(crate) fn classes(&self) -> &ClassTable {
        &self.classes
    }

    pub(crate) fn class_analyses(&self) -> &[ClassAnalysis] {
        &self.class_analyses
    }

    /// The fields of `class` in textual order.
    pub(crate) fn class_fields(&self, class: &ClassAnalysis) -> &[FieldInfo] {
        &self.fields[class.fields.clone()]
    }

    /// The constructor that `super()` invokes.
    pub(crate) fn super_constructor(&self) -> &ResolvedInvocation {
        &self.super_constructor
    }

    pub fn expr_type(&self, expr: ExprId) -> Type {
        self.expr_facts.expr_type(expr)
    }

    pub(crate) fn operand_conversion(&self, expr: ExprId) -> Conversion {
        self.expr_facts.operand_conversion(expr)
    }

    pub(crate) fn assign_conversion(&self, expr: ExprId) -> ValueConversion {
        self.expr_facts.assign_conversion(expr)
    }

    pub(crate) fn binary(&self, expr: ExprId) -> BinaryExpressionFacts {
        self.expr_facts.binary(expr)
    }

    pub(crate) fn is_string_concat(&self, expr: ExprId) -> bool {
        self.expr_facts.is_string_concat(expr)
    }

    pub(crate) fn is_ref_compare(&self, expr: ExprId) -> bool {
        self.expr_facts.is_ref_compare(expr)
    }

    pub(crate) fn compound(&self, expr: ExprId) -> CompoundAssignmentFacts {
        self.expr_facts.compound(expr)
    }

    pub(crate) fn conditional(&self, expr: ExprId) -> ConditionalFacts {
        self.expr_facts.conditional(expr)
    }

    pub(crate) fn is_ref_conditional(&self, expr: ExprId) -> bool {
        self.expr_facts.is_ref_conditional(expr)
    }

    pub(crate) fn is_array_length(&self, expr: ExprId) -> bool {
        self.expr_facts.is_array_length(expr)
    }

    pub(crate) fn is_array_clone(&self, expr: ExprId) -> bool {
        self.expr_facts.is_array_clone(expr)
    }

    pub(crate) fn array_init(&self, id: ArrayInitId) -> &ArrayInitFacts {
        self.expr_facts.array_init(id)
    }

    pub(crate) fn call(&self, expr: ExprId) -> &ResolvedCall {
        self.expr_facts.call(expr)
    }

    pub(crate) fn expr_constant(&self, expr: ExprId) -> Option<&CompileConstant> {
        self.expr_facts.expr_constant(expr)
    }

    pub(crate) fn expr_primitive_constant(&self, expr: ExprId) -> Option<PrimitiveConstant> {
        self.expr_facts.expr_primitive_constant(expr)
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

/// Whether `source` widens to or equals `target` under JLS 25 §5.1.1 / §5.1.2.
fn primitive_widens_to(source: PrimitiveType, target: PrimitiveType) -> bool {
    use PrimitiveType::*;
    source == target
        || matches!(
            (source, target),
            (Byte, Short | Int | Long | Float | Double)
                | (Short, Int | Long | Float | Double)
                | (Char, Int | Long | Float | Double)
                | (Int, Long | Float | Double)
                | (Long, Float | Double)
                | (Float, Double)
        )
}

fn is_class_subtype(sub: ClassType, sup: ClassType) -> bool {
    sub == sup
        || sup == ClassType::Object
        || (sup == ClassType::Serializable
            && matches!(sub, ClassType::String | ClassType::CloneableSerializable))
}

/// Whether every array is a subtype of `sup`: it is an `Object`, `Cloneable`,
/// and `Serializable`.
fn is_array_supertype(sup: ClassType) -> bool {
    match sup {
        ClassType::Object | ClassType::Serializable | ClassType::CloneableSerializable => true,
        ClassType::String | ClassType::Source(_) => false,
    }
}

/// Reference subtyping (JLS 25 §4.10.2, §4.10.3) over `null`, the supported
/// classes, and their arrays.
fn is_reference_subtype(sub: Type, sup: Type) -> bool {
    match (sub, sup) {
        (Type::Null, _) => sup.is_reference_or_null(),
        (Type::Class(sub), Type::Class(sup)) => is_class_subtype(sub, sup),
        (Type::Array(_), Type::Class(sup)) => is_array_supertype(sup),
        (Type::Array(sub_array), Type::Array(sup_array)) => {
            if sub_array == sup_array {
                return true;
            }
            let ArrayElement::Class(sup_class) = sup_array.element() else {
                return false;
            };
            match sub_array.dims().cmp(&sup_array.dims()) {
                Ordering::Less => false,
                Ordering::Equal => matches!(sub_array.element(),
                    ArrayElement::Class(sub_class) if is_class_subtype(sub_class, sup_class)),
                Ordering::Greater => is_array_supertype(sup_class),
            }
        }
        _ => false,
    }
}

/// Whether `==` accepts two reference or `null` operands (JLS 25 §15.21.3): one
/// type must convert to the other by casting.
fn is_reference_comparable(a: Type, b: Type) -> bool {
    if is_reference_subtype(a, b) || is_reference_subtype(b, a) {
        return true;
    }
    match (a, b) {
        (Type::Array(a), Type::Array(b)) => {
            is_reference_comparable(a.component_type(), b.component_type())
        }
        // A subclass of a class that is not final could implement the interfaces.
        (
            Type::Class(ClassType::Source(_)),
            Type::Class(ClassType::Serializable | ClassType::CloneableSerializable),
        )
        | (
            Type::Class(ClassType::Serializable | ClassType::CloneableSerializable),
            Type::Class(ClassType::Source(_)),
        ) => true,
        _ => false,
    }
}

/// JLS 25 §15.12.2 strict invocation applicability / parameter specificity.
fn is_strict_applicable(arg: Type, param: Type) -> bool {
    match (arg, param) {
        (Type::Primitive(a), Type::Primitive(p)) => primitive_widens_to(a, p),
        (a, p) if a.is_reference_or_null() && p.is_reference_or_null() => {
            is_reference_subtype(a, p)
        }
        _ => false,
    }
}

/// Type of a reference conditional (JLS 25 §15.25.3). Array operands merge one
/// dimension at a time, so `int[][]` and `long[][]` yield an array whose
/// component is `Object & Cloneable & Serializable`.
pub(crate) fn lub_reference(a: Type, b: Type) -> Type {
    if a == Type::Null {
        return b;
    }
    if b == Type::Null {
        return a;
    }
    let (mut x, mut y) = (a, b);
    let mut shared_dims = 0u8;
    let merged = loop {
        if is_reference_subtype(x, y) {
            break y;
        }
        if is_reference_subtype(y, x) {
            break x;
        }
        match (x, y) {
            (Type::Array(ax), Type::Array(ay)) => {
                (x, y) = (ax.component_type(), ay.component_type());
                if x.as_primitive().is_some() || y.as_primitive().is_some() {
                    break Type::cloneable_serializable();
                }
                shared_dims += 1;
            }
            // A source class implements no interface.
            (Type::Class(ClassType::Source(_)), _) | (_, Type::Class(ClassType::Source(_))) => {
                break Type::object();
            }
            // `String` against an array or another array's common supertype.
            _ => break Type::serializable(),
        }
    };
    wrap_dims(merged, shared_dims)
}

/// Add `extra` array dimensions around a reference type.
fn wrap_dims(ty: Type, extra: u8) -> Type {
    let (element, dims) = match ty {
        Type::Class(class) => (class.into(), 0),
        Type::Array(array) => (array.element(), array.dims()),
        Type::Void | Type::Null | Type::Primitive(_) => {
            panic!("cannot add array dimensions to {ty:?}")
        }
    };
    let total = dims
        .checked_add(extra)
        .expect("merged array type exceeds the dimensions of its operands");
    NonZeroU8::new(total).map_or(ty, |dims| Type::array(element, dims))
}

fn is_numeric(ty: Type) -> bool {
    ty.as_primitive().is_some_and(PrimitiveType::is_numeric)
}

fn is_integral(ty: Type) -> bool {
    ty.as_primitive().is_some_and(PrimitiveType::is_integral)
}

fn is_assignment_convertible(target: Type, source: Type) -> bool {
    match (target, source) {
        (Type::Primitive(t), Type::Primitive(s)) => primitive_widens_to(s, t),
        (t, s) if t.is_reference() && s.is_reference_or_null() => is_reference_subtype(s, t),
        _ => false,
    }
}

/// Accept Java's implicit constant narrowing only when attribution can evaluate
/// an int-family constant and its value fits the target.
fn is_implicit_constant_narrowing(
    target: Type,
    source: Type,
    constant: Option<PrimitiveConstant>,
) -> bool {
    let Some(target) = target.as_primitive() else {
        return false;
    };
    if !matches!(
        source.as_primitive(),
        Some(PrimitiveType::Int | PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char)
    ) {
        return false;
    }
    let Some(value) = constant.and_then(PrimitiveConstant::as_int_value) else {
        return false;
    };
    matches!(
        target,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
    ) && fits_integral_target(target, value)
}

/// JLS 25 §15.25.2 numeric conditional result type.
fn conditional_numeric_type(
    t: PrimitiveType,
    e: PrimitiveType,
    then_const: Option<PrimitiveConstant>,
    else_const: Option<PrimitiveConstant>,
) -> PrimitiveType {
    if t == e {
        t
    } else if matches!(
        (t, e),
        (PrimitiveType::Byte, PrimitiveType::Short) | (PrimitiveType::Short, PrimitiveType::Byte)
    ) {
        PrimitiveType::Short
    } else if matches!(
        t,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
    ) && e == PrimitiveType::Int
        && is_implicit_constant_narrowing(t.into(), e.into(), else_const)
    {
        t
    } else if matches!(
        e,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
    ) && t == PrimitiveType::Int
        && is_implicit_constant_narrowing(e.into(), t.into(), then_const)
    {
        e
    } else {
        binary_promote(t, e)
    }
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
    use std::num::NonZeroU8;

    use crate::ast::{
        ArrayElement, ArrayType, ClassMember, ClassTable, ClassType, ExprKind, LocalDeclarator,
        MethodBody, MethodDecl, MethodModifiers, PrimitiveType, ReturnTypeSyntax, Stmt, StmtKind,
        Type, VarInit,
    };

    use super::{
        BoolFrames, ClassMembers, Conversion, ExprFrames, ExpressionAttribution, FrameLocal,
        FrameLocalsId, MethodHeader, PrimitiveConstant, analyze, collect_class_headers,
        is_reference_subtype, lub_reference, resolve_constant_values,
    };
    use crate::{lexer, parser};

    fn primitive_conversion(
        conversion: super::ValueConversion,
        source: PrimitiveType,
        target: PrimitiveType,
    ) {
        match conversion {
            super::ValueConversion::Primitive(conversion) => {
                assert_eq!(conversion.source(), source);
                assert_eq!(conversion.target(), target);
            }
            super::ValueConversion::Reference => {
                panic!("expected primitive conversion, found Reference")
            }
        }
    }

    fn prim_conv(conversion: Conversion, source: PrimitiveType, target: PrimitiveType) {
        assert_eq!(conversion.source(), source);
        assert_eq!(conversion.target(), target);
    }

    fn main_body(unit: &crate::ast::CompilationUnit) -> &[Stmt] {
        unit.classes[0]
            .members
            .iter()
            .find_map(|m| match m {
                ClassMember::Method(MethodDecl {
                    body: MethodBody::Block { stmts, .. },
                    ..
                }) => Some(stmts.as_slice()),
                _ => None,
            })
            .expect("expected method with block body")
    }

    fn analyze_main(body: &str) -> (crate::ast::CompilationUnit, super::Analysis) {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        let tokens = crate::lexer::lex(&source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit, "X.java").unwrap();
        (unit, analysis)
    }

    fn expr_init(init: Option<VarInit>) -> crate::ast::ExprId {
        match init {
            Some(VarInit::Expr(expr)) => expr,
            other => panic!("expected an expression initializer, got {other:?}"),
        }
    }

    fn args_frame() -> FrameLocal {
        FrameLocal::Array(ArrayType::new(ClassType::String.into(), NonZeroU8::MIN))
    }

    fn source_class() -> ClassType {
        ClassType::Source(ClassTable::default().declare("C").unwrap())
    }

    #[test]
    fn reference_subtyping_covers_the_closed_type_universe() {
        let [object, string, serializable, cloneable] = [
            Type::object(),
            Type::string(),
            Type::serializable(),
            Type::cloneable_serializable(),
        ];
        let source = Type::Class(source_class());
        let array =
            |element: ArrayElement, dims: u8| Type::array(element, NonZeroU8::new(dims).unwrap());
        let classes = [
            ClassType::Object,
            ClassType::String,
            ClassType::Serializable,
            ClassType::CloneableSerializable,
            source_class(),
        ];
        let int = Type::Primitive(PrimitiveType::Int);

        for (sub, supertypes) in [
            (object, &[object][..]),
            (string, &[object, string, serializable]),
            (serializable, &[object, serializable]),
            (cloneable, &[object, serializable, cloneable]),
            (source, &[object, source]),
        ] {
            for sup in [object, string, serializable, cloneable, source] {
                assert_eq!(
                    is_reference_subtype(sub, sup),
                    supertypes.contains(&sup),
                    "{sub:?} <: {sup:?}"
                );
            }
            assert!(is_reference_subtype(Type::Null, sub));
            assert!(!is_reference_subtype(sub, Type::Null));
            assert!(!is_reference_subtype(sub, int));
            assert!(!is_reference_subtype(int, sub));
            assert!(!is_reference_subtype(
                sub,
                array(PrimitiveType::Int.into(), 1)
            ));
        }
        assert!(is_reference_subtype(Type::Null, Type::Null));
        assert!(!is_reference_subtype(Type::Null, int));

        let mut elements: Vec<ArrayElement> = classes.map(ArrayElement::Class).into();
        elements.extend([PrimitiveType::Int, PrimitiveType::Short].map(ArrayElement::Primitive));
        // Class elements that every array, or every element class, converts to.
        let array_supertypes = [
            ArrayElement::Class(ClassType::Object),
            ArrayElement::Class(ClassType::Serializable),
            ArrayElement::Class(ClassType::CloneableSerializable),
        ];
        for &sub in &elements {
            for sub_dims in 1..=3 {
                let sub_ty = array(sub, sub_dims);
                assert!(is_reference_subtype(Type::Null, sub_ty));
                assert!(!is_reference_subtype(sub_ty, Type::Null));
                for (class, expected) in [
                    (object, true),
                    (string, false),
                    (serializable, true),
                    (cloneable, true),
                    (source, false),
                ] {
                    assert_eq!(is_reference_subtype(sub_ty, class), expected, "{sub_ty:?}");
                }
                for &sup in &elements {
                    for sup_dims in 1..=3 {
                        use ArrayElement::Class;
                        use ClassType::{
                            CloneableSerializable, Object, Serializable, Source, String,
                        };
                        let expected = if sub_dims == sup_dims {
                            sub == sup
                                || matches!(
                                    (sub, sup),
                                    (
                                        Class(
                                            String
                                                | Serializable
                                                | CloneableSerializable
                                                | Source(_)
                                        ),
                                        Class(Object)
                                    ) | (
                                        Class(String | CloneableSerializable),
                                        Class(Serializable)
                                    )
                                )
                        } else {
                            sub_dims > sup_dims && array_supertypes.contains(&sup)
                        };
                        let sup_ty = array(sup, sup_dims);
                        assert_eq!(
                            is_reference_subtype(sub_ty, sup_ty),
                            expected,
                            "{sub_ty:?} <: {sup_ty:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn conditional_types_of_reference_operands_match_hand_written_results() {
        let array =
            |element: ArrayElement, dims: u8| Type::array(element, NonZeroU8::new(dims).unwrap());
        let ints = |dims| array(PrimitiveType::Int.into(), dims);
        let longs = |dims| array(PrimitiveType::Long.into(), dims);
        let strings = |dims| array(ClassType::String.into(), dims);
        let objects = |dims| array(ClassType::Object.into(), dims);
        let serializables = |dims| array(ClassType::Serializable.into(), dims);
        let cloneables = |dims| array(ClassType::CloneableSerializable.into(), dims);
        let sources = |dims| array(source_class().into(), dims);
        let source = Type::Class(source_class());
        let [object, string, serializable, cloneable] = [
            Type::object(),
            Type::string(),
            Type::serializable(),
            Type::cloneable_serializable(),
        ];
        for (a, b, expected) in [
            (Type::Null, Type::Null, Type::Null),
            (Type::Null, string, string),
            (Type::Null, ints(2), ints(2)),
            (string, string, string),
            (string, object, object),
            (string, serializable, serializable),
            (string, cloneable, serializable),
            (serializable, cloneable, serializable),
            (cloneable, object, object),
            (string, ints(1), serializable),
            (string, strings(1), serializable),
            (serializable, ints(1), serializable),
            (cloneable, ints(1), cloneable),
            (ints(1), object, object),
            (ints(1), ints(1), ints(1)),
            (ints(1), longs(1), cloneable),
            (ints(1), strings(1), cloneable),
            (ints(1), objects(1), cloneable),
            (ints(1), ints(2), cloneable),
            (ints(2), longs(2), cloneables(1)),
            (ints(2), strings(2), cloneables(1)),
            (ints(3), longs(2), cloneables(1)),
            (ints(3), longs(3), cloneables(2)),
            (ints(2), strings(1), serializables(1)),
            (ints(3), strings(2), serializables(2)),
            (strings(1), strings(2), serializables(1)),
            (strings(1), objects(1), objects(1)),
            (strings(1), serializables(1), serializables(1)),
            (strings(1), cloneables(1), serializables(1)),
            (ints(2), objects(1), objects(1)),
            (ints(2), cloneables(1), cloneables(1)),
            (ints(255), longs(255), cloneables(254)),
            (ints(255), strings(254), serializables(254)),
            (Type::Null, source, source),
            (source, source, source),
            (source, object, object),
            (source, string, object),
            (source, serializable, object),
            (source, cloneable, object),
            (source, ints(1), object),
            (source, sources(1), object),
            (sources(1), sources(1), sources(1)),
            (sources(1), objects(1), objects(1)),
            (sources(1), strings(1), objects(1)),
            (sources(1), string, serializable),
            (sources(1), serializables(1), objects(1)),
            (sources(1), ints(1), cloneable),
            (sources(1), ints(2), objects(1)),
            (sources(1), sources(2), objects(1)),
            (sources(2), ints(2), cloneables(1)),
            (sources(3), strings(2), serializables(2)),
        ] {
            assert_eq!(lub_reference(a, b), expected, "{a:?} with {b:?}");
            assert_eq!(lub_reference(b, a), expected, "{b:?} with {a:?}");
        }
    }

    #[test]
    fn equality_accepts_only_operands_that_a_cast_could_relate() {
        let array =
            |element: ArrayElement, dims: u8| Type::array(element, NonZeroU8::new(dims).unwrap());
        let source = Type::Class(source_class());
        let sources = |dims| array(source_class().into(), dims);
        let ints = |dims| array(PrimitiveType::Int.into(), dims);
        let strings = |dims| array(ClassType::String.into(), dims);
        let cloneables = |dims| array(ClassType::CloneableSerializable.into(), dims);
        for (a, b, expected) in [
            (source, source, true),
            (source, Type::Null, true),
            (source, Type::object(), true),
            (source, Type::serializable(), true),
            (source, Type::cloneable_serializable(), true),
            (source, Type::string(), false),
            (source, ints(1), false),
            (source, sources(1), false),
            (sources(1), Type::Null, true),
            (sources(1), Type::object(), true),
            (sources(1), Type::serializable(), true),
            (sources(1), cloneables(1), true),
            (sources(2), cloneables(1), true),
            (sources(2), cloneables(2), true),
            (sources(1), sources(2), false),
            (sources(1), strings(1), false),
            (sources(1), ints(1), false),
            (sources(1), ints(2), false),
            (sources(2), ints(2), false),
            (strings(1), cloneables(1), false),
            (ints(1), array(PrimitiveType::Long.into(), 1), false),
            (Type::string(), Type::cloneable_serializable(), false),
        ] {
            assert_eq!(
                super::is_reference_comparable(a, b),
                expected,
                "{a:?} == {b:?}"
            );
            assert_eq!(
                super::is_reference_comparable(b, a),
                expected,
                "{b:?} == {a:?}"
            );
        }
    }

    #[test]
    fn dense_fact_layouts_stay_compact() {
        assert!(std::mem::size_of::<Type>() <= 4);
        assert!(std::mem::size_of::<Option<Type>>() <= 4);
        assert_eq!(std::mem::size_of::<ExprKind>(), 48);
        assert_eq!(std::mem::size_of::<ExpressionAttribution>(), 8);
        assert_eq!(std::mem::size_of::<ExprFrames>(), 8);
        assert_eq!(std::mem::size_of::<BoolFrames>(), 12);
    }

    #[test]
    fn attribution_records_complete_lowering_facts() {
        let source = "public class X { public static void main(String[] args) { byte b = 1; long l = 2L; double d = b + l; b += l; l <<= l; if (b < d) {} System.out.println(b); System.out.println(\"text\"); } }";
        let tokens = crate::lexer::lex(source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit, "X.java").unwrap();
        let info = &analysis.class_analyses[0].methods[0];
        let body = main_body(&unit);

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
        let sum = expr_init(decl.declarators[0].init);
        assert!(matches!(unit.exprs[sum], ExprKind::Binary { .. }));
        let sum_facts = analysis.binary(sum);
        assert_eq!(sum_facts.promoted_type(), PrimitiveType::Long);
        prim_conv(sum_facts.left(), PrimitiveType::Byte, PrimitiveType::Long);
        prim_conv(sum_facts.right(), PrimitiveType::Long, PrimitiveType::Long);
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
        prim_conv(compound.left(), PrimitiveType::Byte, PrimitiveType::Long);
        prim_conv(compound.right(), PrimitiveType::Long, PrimitiveType::Long);
        prim_conv(compound.result(), PrimitiveType::Long, PrimitiveType::Byte);

        let StmtKind::Expr(shift_expr) = body[4].kind else {
            panic!("expected shift compound assign statement");
        };
        let shift = analysis.compound(shift_expr);
        assert_eq!(shift.promoted_type(), PrimitiveType::Long);
        prim_conv(shift.left(), PrimitiveType::Long, PrimitiveType::Long);
        prim_conv(shift.right(), PrimitiveType::Long, PrimitiveType::Long);
        prim_conv(shift.result(), PrimitiveType::Long, PrimitiveType::Long);

        let StmtKind::If { cond, .. } = &body[5].kind else {
            panic!("expected if statement");
        };
        let comparison = analysis.binary(*cond);
        assert_eq!(comparison.promoted_type(), PrimitiveType::Double);
        prim_conv(
            comparison.left(),
            PrimitiveType::Byte,
            PrimitiveType::Double,
        );
        prim_conv(
            comparison.right(),
            PrimitiveType::Double,
            PrimitiveType::Double,
        );

        let StmtKind::Expr(call_expr) = &body[6].kind else {
            panic!("expected call statement");
        };
        let call = analysis.call(*call_expr);
        assert_eq!(call.receiver(), super::CallReceiver::SystemOut);
        let invocation = call.invocation();
        assert_eq!(invocation.owner(), super::InvocationOwner::PrintStream);
        assert_eq!(invocation.member(), "println");
        assert_eq!(invocation.descriptor(), "(I)V");
        assert_eq!(
            invocation.parameter_types(),
            &[Type::Primitive(PrimitiveType::Int)]
        );
        assert_eq!(invocation.return_type(), Type::Void);
        primitive_conversion(
            call.argument_conversions()[0],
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
            string_call.argument_conversions(),
            &[super::ValueConversion::Reference]
        );

        let super_constructor = analysis.super_constructor();
        assert_eq!(
            super_constructor.owner(),
            super::InvocationOwner::Class(ClassType::Object)
        );
        assert_eq!(super_constructor.member(), "<init>");
        assert_eq!(super_constructor.descriptor(), "()V");
        assert!(super_constructor.parameter_types().is_empty());
        assert_eq!(super_constructor.return_type(), Type::Void);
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
        let info = &analysis.class_analyses[0].methods[0];
        let stmts = main_body(&unit);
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
        let info = &analysis.class_analyses[0].methods[0];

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
        let StmtKind::If { cond, .. } = main_body(&unit)[1].kind else {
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
        let StmtKind::If { cond, .. } = main_body(&unit)[1].kind else {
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
        let StmtKind::If { cond, .. } = main_body(&unit)[1].kind else {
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
        let StmtKind::If { cond, .. } = main_body(&unit)[1].kind else {
            panic!("expected if");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Same(_)
        ));
        assert!(analysis.expr_facts.bool_frames.is_empty());
        assert_eq!(analysis.expr_when_true(cond), analysis.expr_after(cond));
        assert_eq!(analysis.expr_when_false(cond), analysis.expr_after(cond));
        assert_eq!(
            analysis.class_analyses[0].methods[0]
                .frame_locals_table()
                .len(),
            2
        );

        // Unmaterialized strict-intersection equal-da ternary compresses to ExprFrames::Same
        // with exactly five pairwise distinct entries in frame_locals_table.
        let (unit, analysis) = analyze_main(
            "boolean c = true; int x, y, z; if (c ? (((x = 1) + (y = 2)) == 3) : (((x = 3) + (z = 4)) == 7)) {}",
        );
        let StmtKind::If { cond, .. } = main_body(&unit)[2].kind else {
            panic!("expected if");
        };
        assert!(matches!(
            analysis.expr_facts.frames[cond.index()],
            ExprFrames::Same(_)
        ));
        assert!(analysis.expr_facts.bool_frames.is_empty());
        assert_eq!(analysis.expr_when_true(cond), analysis.expr_after(cond));
        assert_eq!(analysis.expr_when_false(cond), analysis.expr_after(cond));
        let table = analysis.class_analyses[0].methods[0].frame_locals_table();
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
        let StmtKind::If { cond, .. } = main_body(&unit)[2].kind else {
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
        let StmtKind::If { cond, .. } = main_body(&unit)[2].kind else {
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
        assert_eq!(
            analysis.class_analyses[0].methods[0]
                .frame_locals_table()
                .len(),
            4
        );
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
        let info = &analysis.class_analyses[0].methods[0];
        let StmtKind::If { cond, .. } = main_body(&unit).last().unwrap().kind else {
            panic!("expected if");
        };
        let cond_id = analysis.expr_after(cond);
        assert_eq!(info.frame_locals_table()[cond_id.index()], expected);
    }

    #[test]
    fn shared_multi_method_expr_facts_handles_out_of_order_and_interleaved_expr_ids() {
        use crate::ast::{ExprArena, Name, Visibility};
        use crate::span::Span;

        let alloc_println = |arena: &mut ExprArena, arg: crate::ast::ExprId, base: usize| {
            let sys = arena.alloc(
                ExprKind::Name(Name {
                    text: "System".into(),
                    span: Span::new(base, base + 6),
                }),
                1,
            );
            let out = arena.alloc(
                ExprKind::Select {
                    qualifier: sys,
                    name: Name {
                        text: "out".into(),
                        span: Span::new(base + 7, base + 10),
                    },
                },
                1,
            );
            let prn = arena.alloc(
                ExprKind::Select {
                    qualifier: out,
                    name: Name {
                        text: "println".into(),
                        span: Span::new(base + 11, base + 18),
                    },
                },
                1,
            );
            arena.alloc(
                ExprKind::Call {
                    target: prn,
                    args: vec![arg],
                },
                1,
            )
        };

        let mk_method = |name: &str, e1, t1: PrimitiveType, call_expr| {
            let decl = MethodDecl {
                span: Span::new(0, 80),
                modifiers: MethodModifiers::public_static(),
                return_type: ReturnTypeSyntax::Void(Span::new(0, 4)),
                name: Name {
                    text: name.into(),
                    span: Span::new(1, 5),
                },
                params: Vec::new(),
                body: MethodBody::Block {
                    is_strictfp: false,
                    stmts: vec![
                        Stmt {
                            span: Span::new(20, 30),
                            line: 2,
                            kind: StmtKind::LocalDecl(crate::ast::LocalDecl {
                                is_final: false,
                                ty: crate::ast::TypeSyntax {
                                    base: crate::ast::TypeBase::Primitive(t1),
                                    dims: 0,
                                    span: Span::new(20, 23),
                                },
                                declarators: vec![LocalDeclarator {
                                    span: Span::new(24, 30),
                                    line: 2,
                                    name: Name {
                                        text: "a".into(),
                                        span: Span::new(24, 25),
                                    },
                                    extra_dims: 0,
                                    init: Some(VarInit::Expr(e1)),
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
                },
            };
            let header = MethodHeader {
                name: name.into(),
                visibility: Visibility::Public,
                is_static: true,
                is_final: false,
                params: Vec::new(),
                return_type: Type::Void,
                descriptor: "()V".into(),
            };
            (decl, header)
        };

        let mut shared_exprs = ExprArena::default();
        let m1_call_arg = shared_exprs.alloc(ExprKind::BoolLit(true), 1);
        let m1_call = alloc_println(&mut shared_exprs, m1_call_arg, 200);
        let m2_first = shared_exprs.alloc(ExprKind::IntLit(10), 1);
        let m1_first = shared_exprs.alloc(ExprKind::LongLit(20), 1);
        let m2_call_arg = shared_exprs.alloc(ExprKind::DoubleLit(3.5), 1);
        let m2_call = alloc_println(&mut shared_exprs, m2_call_arg, 100);
        assert!(m1_call.index() < m1_first.index());
        assert!(m2_first.index() < m1_first.index());

        let (method_one, header_one) = mk_method("m1", m1_first, PrimitiveType::Long, m1_call);
        let (method_two, header_two) = mk_method("m2", m2_first, PrimitiveType::Int, m2_call);
        let headers = vec![header_one, header_two];
        let mut classes = ClassTable::default();
        let this_class = classes.declare("X").unwrap();
        let members = [ClassMembers {
            method_headers: headers,
            ..ClassMembers::empty(this_class)
        }];
        let headers = &members[0].method_headers;
        let class_ctx = super::ClassContext {
            classes: &classes,
            members: &members[0],
            all_members: &members,
            fields: &[],
            array_inits: &crate::ast::ArrayInitArena::default(),
        };

        let mut shared_facts = super::ExprFacts::new(shared_exprs.len(), 0);
        let _ = super::analyzer::analyze_method(
            &method_one,
            &headers[0],
            &class_ctx,
            &shared_exprs,
            &mut shared_facts,
        )
        .unwrap();
        let _ = super::analyzer::analyze_method(
            &method_two,
            &headers[1],
            &class_ctx,
            &shared_exprs,
            &mut shared_facts,
        )
        .unwrap();
        assert_eq!(
            shared_facts.expr_type(m1_first),
            Type::Primitive(PrimitiveType::Long)
        );
        assert_eq!(
            shared_facts.expr_type(m2_first),
            Type::Primitive(PrimitiveType::Int)
        );
        assert_eq!(shared_facts.calls.len(), 2);
        assert_eq!(shared_facts.call(m1_call).invocation().descriptor(), "(Z)V");
        assert_eq!(shared_facts.call(m2_call).invocation().descriptor(), "(D)V");
    }

    fn revisit_fixture() -> (crate::ast::ExprId, super::ExprFacts) {
        let mut exprs = crate::ast::ExprArena::default();
        let expr = exprs.alloc(ExprKind::IntLit(0), 1);
        (expr, super::ExprFacts::new(exprs.len(), 0))
    }

    #[test]
    fn expr_facts_revisit_deduplicates_identical_entries() {
        let mut exprs = crate::ast::ExprArena::default();
        let call_expr = exprs.alloc(ExprKind::IntLit(0), 1);
        let leaf_expr = exprs.alloc(ExprKind::IntLit(1), 1);
        let mut facts = super::ExprFacts::new(exprs.len(), 0);
        let int_call = || {
            super::ResolvedCall::print_stream(
                &ClassTable::default(),
                "println",
                Some((PrimitiveType::Int.into(), PrimitiveType::Int.into())),
            )
        };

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
                super::ConstantFact::Value(super::CompileConstant::Primitive(
                    super::PrimitiveConstant::Int(1),
                )),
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
        assert_eq!(facts.expr_type(leaf_expr), PrimitiveType::Int.into());
        assert_eq!(
            facts.expr_primitive_constant(leaf_expr),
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
            super::ResolvedCall::print_stream(
                &ClassTable::default(),
                "println",
                Some((PrimitiveType::Int.into(), PrimitiveType::Int.into())),
            ),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_call(
            expr,
            Type::Void,
            super::ResolvedCall::print_stream(
                &ClassTable::default(),
                "println",
                Some((PrimitiveType::Long.into(), PrimitiveType::Long.into())),
            ),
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
            super::ResolvedCall::print_stream(
                &ClassTable::default(),
                "println",
                Some((PrimitiveType::Int.into(), PrimitiveType::Int.into())),
            ),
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
            super::ResolvedCall::print_stream(
                &ClassTable::default(),
                "println",
                Some((PrimitiveType::Int.into(), PrimitiveType::Int.into())),
            ),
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
            super::ConstantFact::Value(super::CompileConstant::Primitive(
                super::PrimitiveConstant::Int(1),
            )),
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            PrimitiveType::Int.into(),
            super::DirectAttribution::Leaf,
            super::ConstantFact::Value(super::CompileConstant::Primitive(
                super::PrimitiveConstant::Int(2),
            )),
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
            let info = &analysis.class_analyses[0].methods[0];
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
        let info = &analysis.class_analyses[0].methods[0];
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
            let info = &analysis.class_analyses[0].methods[0];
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
                base_analysis.class_analyses[0].methods[0]
                    .frame_locals_table()
                    .len(),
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
            dead_upd_for.class_analyses[0].methods[0]
                .frame_locals_table()
                .len(),
            base_for.class_analyses[0].methods[0]
                .frame_locals_table()
                .len()
        );
        let (_, base_do) = analyze_main("int u; boolean p = true; do { break; } while (false);");
        let (_, dead_cond_do) =
            analyze_main("int u; boolean p = true; do { break; } while (p && (u = 2) > 0);");
        assert_eq!(
            dead_cond_do.class_analyses[0].methods[0]
                .frame_locals_table()
                .len(),
            base_do.class_analyses[0].methods[0]
                .frame_locals_table()
                .len()
        );
        assert!(dead_cond_do.expr_facts.bool_frames.is_empty());

        // Always(false) while and for loops allocate no stmt_frames entry.
        for body in [
            "int i0 = 1; int i1 = 2; while ((i0 < i1) && false) {}",
            "int i0 = 1; int i1 = 2; for (; (i0 < i1) && false; ) {}",
        ] {
            let (_, analysis) = analyze_main(body);
            assert!(
                analysis.class_analyses[0].methods[0].stmt_frames.is_empty(),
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
            let loop_stmt = main_body(&unit)
                .iter()
                .find(|s| s.kind.is_loop())
                .expect("expected loop statement");
            let frames = analysis.class_analyses[0].methods[0].loop_frames(loop_stmt.span);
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
                analysis.class_analyses[0].methods[0]
                    .frame_locals_table()
                    .len(),
                expected_table_len,
                "unexpected snapshot count for `{body}`"
            );
        }

        // Empty and default-only String switches without break allocate zero extra snapshots.
        for body in [
            "String s = \"a\"; switch (s) {}",
            "String s = \"a\"; switch (s) { default: }",
            "String s = \"a\"; switch (s) { default: System.out.println(1); }",
        ] {
            let (unit, analysis) = analyze_main(body);
            let sw_stmt = main_body(&unit)
                .iter()
                .find(|s| matches!(s.kind, StmtKind::Switch { .. }))
                .expect("expected switch statement");
            let plan = analysis.class_analyses[0].methods[0].switch_plan(sw_stmt.span);
            assert!(
                matches!(plan.dispatch, super::SwitchDispatch::StringEmpty),
                "expected StringEmpty dispatch for `{body}`"
            );
            assert!(
                plan.exit_frame.is_none(),
                "unexpected exit_frame for `{body}`"
            );
            assert_eq!(
                analysis.class_analyses[0].methods[0]
                    .frame_locals_table()
                    .len(),
                1,
                "unexpected snapshot count for `{body}`"
            );
        }
    }

    #[test]
    fn constant_string_concat_chains_preserve_order_and_drop_intermediates() {
        use super::{CompileConstant, ConstantFact};
        use crate::java_string::JavaString;

        let mut long_terms = Vec::with_capacity(2_000);
        long_terms.push("\"H\"");
        long_terms.extend(std::iter::repeat_n("\"a\"", 1_998));
        long_terms.push("\"T\"");
        let terms = long_terms.join(" + ");
        let long_src = format!(
            "public class Main {{ \
                static final String S = {terms}; \
                static final String R = \"a\" + (\"b\" + \"c\"); \
                static final String B = (\"a\" + \"b\") + (\"c\" + \"d\"); \
                static final String U = (\"a\" + \"b\") + (\"c\" + \"d\" + \"e\"); \
                public static void main(String[] args) {{ \
                    String r = {terms}; \
                    String t1 = \"a\" + (\"b\" + \"c\"); \
                    String t2 = (\"a\" + \"b\") + (\"c\" + \"d\"); \
                    String t3 = (\"a\" + \"b\") + (\"c\" + \"d\" + \"e\"); \
                    String d = args + (\"x\" + \"y\"); \
                    System.out.println(r); \
                    System.out.println(t1); \
                    System.out.println(t2); \
                    System.out.println(t3); \
                    System.out.println(d); \
                }} \
            }}"
        );
        let tokens = crate::lexer::lex(&long_src).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = analyze(&unit, "Main.java").unwrap();
        let expected_long = format!("H{}T", "a".repeat(1_998));
        assert_eq!(
            analysis.fields[0].constant_value,
            Some(CompileConstant::String(JavaString::from(
                expected_long.as_str()
            )))
        );
        assert_eq!(
            analysis.fields[1].constant_value,
            Some(CompileConstant::String(JavaString::from("abc")))
        );
        assert_eq!(
            analysis.fields[2].constant_value,
            Some(CompileConstant::String(JavaString::from("abcd")))
        );
        assert_eq!(
            analysis.fields[3].constant_value,
            Some(CompileConstant::String(JavaString::from("abcde")))
        );
        let mut retained: Vec<String> = analysis
            .expr_facts
            .constants
            .iter()
            .filter_map(|c| match c {
                Some(ConstantFact::Value(CompileConstant::String(s))) if s.units().len() > 1 => {
                    Some(String::from_utf16(s.units()).unwrap())
                }
                _ => None,
            })
            .collect();
        retained.sort();
        let mut expected_retained = vec![
            expected_long.clone(),
            expected_long,
            "abc".to_string(),
            "abc".to_string(),
            "abcd".to_string(),
            "abcd".to_string(),
            "abcde".to_string(),
            "abcde".to_string(),
            "xy".to_string(),
        ];
        expected_retained.sort();
        assert_eq!(
            retained, expected_retained,
            "only maximal constant chain roots and runtime-RHS boundary subtrees should retain folded JavaString constants"
        );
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
            args.first().copied().map(|arg| analysis.expr_after(arg))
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
            let info = &analysis.class_analyses[0].methods[0];
            let if_stmt = main_body(&unit)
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
        assert_eq!(
            analysis.class_analyses[0].methods[0]
                .frame_locals_table()
                .len(),
            1
        );
        assert!(analysis.class_analyses[0].methods[0].stmt_frames.is_empty());

        // Always(true) and Always(false) materialize cond, omit stmt_frames, and propagate taken-arm locals.
        for body in [
            "int x = 1; int y; if ((x < 2) || true) { y = 1; } System.out.println(x < 3);",
            "int x = 1; int y; if ((x < 2) && false) {} else { y = 1; } System.out.println(x < 3);",
        ] {
            let (unit, analysis) = analyze_main(body);
            let info = &analysis.class_analyses[0].methods[0];
            let stmts = main_body(&unit);
            let StmtKind::If { cond, .. } = stmts[2].kind else {
                panic!("expected if");
            };
            let StmtKind::Expr(call_expr) = stmts[3].kind else {
                panic!("expected call");
            };
            let ExprKind::Call { args, .. } = &unit.exprs[call_expr] else {
                panic!("expected call");
            };
            let post_cmp = args[0];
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
        let stmts = main_body(&unit);
        let StmtKind::Expr(first_call) = stmts[1].kind else {
            panic!("expected first println");
        };
        let ExprKind::Call { args, .. } = &unit.exprs[first_call] else {
            panic!("expected call");
        };
        let first_cmp = args[0];
        let StmtKind::If {
            cond: paren_cond, ..
        } = stmts[5].kind
        else {
            panic!("expected if");
        };
        let ExprKind::Paren(inner_cmp) = unit.exprs[paren_cond] else {
            panic!("expected parenthesized comparison");
        };
        let first_id = analysis.expr_after(first_cmp);
        assert_eq!(analysis.expr_after(inner_cmp), first_id);
        assert_eq!(analysis.expr_after(paren_cond), first_id);
        assert_eq!(
            analysis.class_analyses[0].methods[0]
                .frame_locals_table()
                .len(),
            2
        );
        assert!(analysis.expr_facts.bool_frames.is_empty());

        // Untargeted default switch fallthrough allocates no unused exit_frame (even when DA
        // changes inside default) and leaves the unchanged-DA cache reusable by a later branch.
        let (unit, analysis) =
            analyze_main("int y = 1; int x; switch (y) { default: x = 1; } System.out.println(x);");
        let info = &analysis.class_analyses[0].methods[0];
        let switch_stmt = &main_body(&unit)[2];
        assert_eq!(info.switch_plan(switch_stmt.span).exit_frame, None);
        assert_eq!(info.frame_locals_table().len(), 2);

        let (unit, analysis) =
            analyze_main("int x = 1; switch (x) { default: int tmp = 2; } if (x < 2) {}");
        let info = &analysis.class_analyses[0].methods[0];
        let stmts = main_body(&unit);
        let switch_stmt = &stmts[1];
        let if_stmt = &stmts[2];
        let plan = info.switch_plan(switch_stmt.span);
        assert_eq!(plan.exit_frame, None);
        let super::SwitchDispatch::Integral { entry_frame, .. } = plan.dispatch else {
            panic!("expected integral switch dispatch");
        };
        assert_eq!(info.exit_frame(if_stmt.span), entry_frame);
        assert_eq!(info.frame_locals_table().len(), 2);

        // Missing default, trailing empty group, and emitted break all materialize switch exit_frame.
        for body in [
            "int x = 1; switch (x) { case 1: x = 2; }",
            "int x = 1; switch (x) { case 1: x = 2; break; default: }",
            "int x = 1; switch (x) { default: x = 2; break; }",
        ] {
            let (unit, analysis) = analyze_main(body);
            let switch_stmt = &main_body(&unit)[1];
            assert!(
                analysis.class_analyses[0].methods[0]
                    .switch_plan(switch_stmt.span)
                    .exit_frame
                    .is_some(),
                "expected switch exit_frame for `{body}`"
            );
        }
    }

    #[test]
    fn constant_value_pre_resolver_skips_qualified_reads_when_field_shadows_enclosing_class() {
        let tokens = lexer::lex(
            "public class Shadow { static final int A = Shadow.B; static final int B = 1; static int Shadow = 0; }",
        )
        .unwrap();
        let unit = parser::parse(tokens).unwrap();
        let classes = super::declare_classes(&unit, "Shadow.java").unwrap();
        let mut fields = Vec::new();
        let members = collect_class_headers(&unit.classes[0], &classes, &mut fields).unwrap();
        resolve_constant_values(&unit, &classes, &[members], &mut fields);
        assert_eq!(fields[0].name, "A");
        assert_eq!(fields[0].constant_value(), None);
        assert_eq!(fields[1].name, "B");
        assert_eq!(
            fields[1].constant_value(),
            Some(&super::CompileConstant::Primitive(PrimitiveConstant::Int(
                1
            )))
        );
    }
}
