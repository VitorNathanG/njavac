//! Semantic analysis: validation, name resolution, DA/DU, constant
//! pre-resolution, overload selection, and expression typing.
//!
//! Declares the classes in the order of the program (JLS 25 §7.6), resolves the package
//! and the imports of each unit (JLS 25 §7.4, §7.5), then the superclasses and
//! superinterfaces (JLS 25 §8.1.4, §8.1.5, §9.1.3), collects the field, constructor, and
//! method headers of all classes in that order (validating duplicate members and
//! the JVMS 25 §4.3.3 255 parameter-slot limit), checks them
//! against the inherited members (JLS 25 §8.4.8), pre-resolves acyclic `final`
//! `ConstantValue` expressions, validates field initialization (JLS 25 §8.3.3 forward
//! references and §16.8 and §16.9 blank `final` DA/DU), analyzes the instance field
//! initializers and initializer blocks once for all constructors, and analyzes each
//! constructor and method body.
//!
//! The constants and bodies of a local or anonymous class are analyzed where the code around
//! declares it, because they can use its variables (JLS 25 §6.3). This analysis also gives the
//! constructor header of an anonymous class (JLS 25 §15.9.5.1). The variables that each of
//! these classes captures are known after all bodies. The superclass, the member headers and
//! the overriding of the class in `e.new In() { }`, and of the classes in its body, are
//! resolved in this analysis too, because they follow from the type of `e`.
//!
//! Attribution records each expression's static type, selected operand
//! conversions and promoted types, constant values, boolean flows, and resolved
//! invocation facts. Lowering consumes those decisions while retaining ownership
//! of physical JVM forms.

mod accessor;
mod analyzer;
mod capture;
mod completion;
mod constants;
mod conversion;
mod fields;
mod header;
mod inheritance;
mod library_member;
mod member;
mod overriding;
mod relation;
mod schubfach;
mod scope;
mod static_import;
pub(crate) mod subtyping;
mod throws;

pub(crate) use accessor::{
    AccessedField, AccessedFieldId, Accessor, AccessorId, AccessorOperation,
};
pub(crate) use constants::{
    BooleanFlow, CompileConstant, PrimitiveConstant, compile_constant_to_utf16,
};
pub(crate) use overriding::Bridge;
pub(crate) use throws::exception_name;

use constants::{
    ConcatFact, ConstantFact, fold_binary, fold_cast, fold_compare, fold_conditional, fold_logical,
    fold_paren, fold_reference_cast, fold_unary,
};

use std::borrow::Cow;
use std::cell::OnceCell;
use std::ops::Range;
use std::sync::Arc;

use crate::ast::{
    Annotation, ArrayInitArena, ArrayInitId, BinOp, Class, ClassMember, CmpOp, ExprArena, ExprId,
    ExprKind, LocalDeclId, MethodBody, Name, Param, Program, ReturnTypeSyntax, TypeBase,
    TypeSyntax, UnaryOp, Unit, VarInit, Visibility,
};
use crate::diagnostic::{CompileError, Diagnostic, SemaError, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_STATIC, ACC_SYNCHRONIZED, ACC_TRANSIENT, ACC_VARARGS,
    ACC_VOLATILE, Access, Body, DeclaredException, FieldRecord, JAVA_LANG_CLASS, Library,
    LibraryError, MethodRecord, SERIALIZABLE, Selection, Supertype,
};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    ClassId, ClassType, ClassUse, IntersectionId, SourceElement, SourceType, UpperType,
};
use crate::span::Span;
use crate::types::{
    ArrayType, ClassTable, ClassTableError, CodeContext, InducedClass, LocalScope,
    SurroundingClass, Type, erased_type, join_package,
};
use accessor::{Accessors, NAME_PREFIX};
use analyzer::AnalyzedConstructor;
use capture::{AnonymousCreation, Captures, Environment, OuterVariable};
pub(crate) use capture::{CapturedVariable, VariableId};
use completion::{Bodies, Completion, Group, Sources, error_in_group, member_places};
use fields::Fields;
use library_member::{LibraryField, Parameter, erased_signature, field_type};
use member::{FoundField, Members, NamedVariable};
use relation::is_known_subtype;
use scope::{Scope, UnitScope};
use static_import::ImportedField;
use subtyping::{Support, is_interface, least_upper_bound, reference_comparison};
use throws::resolve_clause;

/// Internal name of every constructor.
const CONSTRUCTOR_NAME: &str = "<init>";

/// Stable identity of one local declaration within one analyzed body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalId(usize);

impl LocalId {
    pub(crate) fn index(self) -> usize {
        self.0
    }
}

/// Stable identity of one field declared in the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(u32);

impl FieldId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("a program has fewer fields"))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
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
    /// A local variable of the code around a local or anonymous class.
    Outer(VariableId),
    Field {
        field: DeclaredField,
        /// The class that the reference in the class file names (JLS 25 §13.1).
        owner: ClassType,
        access: FieldAccess,
    },
    /// A field that the code uses through accessors.
    Accessed(AccessedFieldId),
}

/// The declaration of a field that an expression selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclaredField {
    Source(FieldId),
    Library(LibraryFieldId),
}

impl DeclaredField {
    /// `fields` are those of all source classes, and `library_fields` the selected ones of class
    /// files.
    fn facts<'a>(self, fields: &'a Fields, library_fields: &'a [LibraryField]) -> FieldFacts<'a> {
        match self {
            Self::Source(id) => {
                let field = &fields[id];
                FieldFacts {
                    name: &field.name,
                    ty: field.ty,
                    is_static: field.is_static,
                    is_final: field.is_final(),
                }
            }
            Self::Library(id) => {
                let field = &library_fields[id.0 as usize];
                FieldFacts {
                    name: &field.name,
                    ty: field.ty,
                    is_static: field.is_static,
                    is_final: field.is_final,
                }
            }
        }
    }

    /// The value of the field if it is a constant variable (JLS 25 §4.12.4).
    fn constant<'a>(
        self,
        fields: &'a Fields,
        library_fields: &'a [LibraryField],
    ) -> Option<&'a CompileConstant> {
        match self {
            Self::Source(id) => fields[id].constant_value(),
            Self::Library(id) => library_fields[id.0 as usize].constant.as_ref(),
        }
    }
}

/// What the uses of a field need to know about its declaration, apart from its constant.
#[derive(Clone, Copy)]
pub(crate) struct FieldFacts<'a> {
    pub(crate) name: &'a str,
    /// The erasure of the declared type, which the descriptor has.
    pub(crate) ty: Type,
    pub(crate) is_static: bool,
    pub(crate) is_final: bool,
}

/// Index of a selection of a library field in [`ExprFacts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LibraryFieldId(u32);

/// How source code selects a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldAccess {
    /// By simple name, or through the class name. Evaluates no qualifier.
    Direct,
    /// By the simple name of an instance field of this class, which encloses the code.
    Enclosing(ClassId),
    /// Through a qualifier expression, which is evaluated even if the field is
    /// static.
    Expression,
    /// Through `super`. Evaluates no qualifier.
    Super,
    /// Through `C.super`, where this class is `C` and encloses the code.
    EnclosingSuper(ClassId),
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
    is_transient: bool,
    is_volatile: bool,
    /// The erasure of the declared type.
    pub(crate) ty: Type,
    source_type: SourceType,
    pub(crate) member_order: MemberOrder,
    pub(crate) init: Option<VarInit>,
    /// Set before the bodies are analyzed that can use the field.
    constant_value: OnceCell<Option<CompileConstant>>,
}

impl FieldInfo {
    pub fn is_final(&self) -> bool {
        self.finality != Finality::Mutable
    }

    /// The access flags in the class file.
    pub(crate) fn flags(&self) -> u16 {
        let transient_flag = if self.is_transient { ACC_TRANSIENT } else { 0 };
        let volatile_flag = if self.is_volatile { ACC_VOLATILE } else { 0 };
        member_flags(self.visibility, self.is_static, self.is_final())
            | transient_flag
            | volatile_flag
    }

    pub(crate) fn constant_value(&self) -> Option<&CompileConstant> {
        let constant = self.constant_value.get();
        constant.expect("the fields are evaluated").as_ref()
    }
}

fn member_flags(visibility: Visibility, is_static: bool, is_final: bool) -> u16 {
    let static_flag = if is_static { ACC_STATIC } else { 0 };
    let final_flag = if is_final { ACC_FINAL } else { 0 };
    visibility.flags() | static_flag | final_flag
}

/// How a method is implemented, if it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Implementation {
    /// The code of its body.
    Code,
    Native,
    Abstract,
}

/// Resolved header for one method or constructor. A constructor is named
/// `<init>`, returns `void`, has code, and is neither static nor final.
pub struct MethodHeader {
    pub(crate) name: String,
    pub(crate) visibility: Visibility,
    pub(crate) is_static: bool,
    pub(crate) is_final: bool,
    pub(crate) is_synchronized: bool,
    pub(crate) implementation: Implementation,
    pub(crate) is_variable_arity: bool,
    /// The class of the enclosing instance that a constructor of an inner class takes before
    /// its declared parameters (JLS 25 §13.1).
    pub(crate) outer: Option<ClassId>,
    /// The erasures of the declared parameters.
    pub(crate) params: Vec<Type>,
    /// The declared parameters.
    source_params: Vec<Parameter>,
    /// The parameters of a constructor for the captured variables of its class, which follow the
    /// declared ones. They are known after the bodies.
    pub(crate) captured: Vec<Type>,
    /// The erasure of the declared result.
    pub(crate) return_type: Type,
    source_return_type: SourceType,
    pub(crate) descriptor: String,
    /// The types of the `throws` clause.
    pub(crate) exceptions: Vec<SourceType>,
    /// The place of `@Override`.
    override_annotation: Option<Span>,
}

impl MethodHeader {
    /// Add the parameters for the captured variables of the class of a constructor.
    fn add_captured(&mut self, classes: &ClassTable<'_>, captured: &[CapturedVariable]) {
        self.captured = captured.iter().map(|it| it.ty).collect();
        let (outer, declared) = (self.outer.map(ClassType::Source), &self.params);
        self.descriptor =
            method_descriptor(classes, outer, declared, &self.captured, self.return_type);
    }

    /// The access flags in the class file.
    pub(crate) fn flags(&self) -> u16 {
        let implementation_flag = match self.implementation {
            Implementation::Code => 0,
            Implementation::Native => ACC_NATIVE,
            Implementation::Abstract => ACC_ABSTRACT,
        };
        let synchronized_flag = if self.is_synchronized {
            ACC_SYNCHRONIZED
        } else {
            0
        };
        let variable_arity_flag = if self.is_variable_arity {
            ACC_VARARGS
        } else {
            0
        };
        member_flags(self.visibility, self.is_static, self.is_final)
            | synchronized_flag
            | variable_arity_flag
            | implementation_flag
    }
}

/// Semantic information recorded for one parameter or local declaration.
pub struct LocalInfo {
    pub name: String,
    pub declaration: Span,
    /// The erasure of the declared type.
    pub ty: Type,
    source_type: SourceType,
    pub(crate) finality: Finality,
    pub(crate) constant: Option<CompileConstant>,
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

    pub(crate) fn identity(ty: PrimitiveType) -> Self {
        Self::new(ty, ty)
    }

    pub(crate) fn source(&self) -> PrimitiveType {
        self.source
    }

    pub(crate) fn target(&self) -> PrimitiveType {
        self.target
    }
}

/// How the language classifies a conditional expression (JLS 25 §15.25).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ConditionalKind {
    /// Boolean or numeric. Then both operands have the same wrapper class.
    Unboxable,
    Reference,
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

/// The conversion of a value that its use requires (JLS 25 §5). An expression keeps its own
/// type; the facts of its parent are about the converted value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UseConversion {
    /// Cast the reference, which is checked at run time.
    Cast(Type),
    Primitive(Conversion),
    /// Convert the primitive value, and box the result as `wrapper`.
    Boxing {
        value: Conversion,
        wrapper: ClassType,
        /// The type to which the object is cast, if the use accepts no `wrapper`.
        cast: Option<Type>,
    },
    /// Unbox a `wrapper`, and convert its value.
    Unboxing {
        wrapper: ClassType,
        value: Conversion,
        /// Whether the reference has another type and is cast to `wrapper` first.
        is_checked: bool,
    },
}

impl UseConversion {
    /// Whether the value stays as it is.
    fn is_identity(self) -> bool {
        match self {
            UseConversion::Primitive(value) => value.source == value.target,
            UseConversion::Cast(_)
            | UseConversion::Boxing { .. }
            | UseConversion::Unboxing { .. } => false,
        }
    }

    /// Whether the conversion begins with a cast of the reference. It then takes any object, and
    /// an earlier cast to another type could fail.
    fn begins_with_cast(self) -> bool {
        match self {
            UseConversion::Cast(_) => true,
            UseConversion::Unboxing { is_checked, .. } => is_checked,
            UseConversion::Primitive(_) | UseConversion::Boxing { .. } => false,
        }
    }

    /// The type to which the reference is cast, unless that is a wrapper class to unbox.
    fn cast(self) -> Option<Type> {
        match self {
            UseConversion::Cast(ty) => Some(ty),
            UseConversion::Boxing { cast, .. } => cast,
            UseConversion::Primitive(_) | UseConversion::Unboxing { .. } => None,
        }
    }

    /// The type of the converted value if it is primitive.
    pub(crate) fn primitive(self) -> Option<PrimitiveType> {
        match self {
            UseConversion::Primitive(value) | UseConversion::Unboxing { value, .. } => {
                Some(value.target)
            }
            UseConversion::Cast(_) | UseConversion::Boxing { .. } => None,
        }
    }
}

/// The reference that a call, a field, an array element or an assignment with a type variable in its
/// declaration gives (JLS 25 §15.5), an assignment of a value with a wider type to an array
/// element, the clone of such an array, or a cast that checks nothing.
#[derive(Clone, Copy)]
struct MemberValue {
    /// The erased type that it certainly has: that in the descriptor, or of the assigned
    /// value, the cloned array or the operand of the cast.
    declared: Type,
    /// The type to which it is cast, unless it has that: the type of the expression, that of a
    /// conditional expression around it, or the one that the use takes.
    cast: Option<Type>,
    /// The type of which the use takes each object, if it stated one. It is kept to find a second,
    /// different statement.
    taken: Option<Type>,
    /// Whether the object need not have the class `declared`, an interface or an array of one,
    /// which the virtual machine does not check.
    is_unchecked: bool,
    /// Whether the object need not have the class of the type of the expression because of the
    /// expression that gives it: a cast that checks nothing, an access to an element of an array
    /// without that class, a clone of one, or an assignment that stores such a value or one that
    /// only a lower bound permits.
    can_lack_class: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExpressionAttribution {
    Missing,
    Leaf,
    /// A binary operator or comparison whose operands are converted to this type. The distance
    /// of a shift is an `int`.
    Binary(PrimitiveType),
    StringConcat,
    RefCompare,
    /// A compound assignment, `++`, or `--` that computes in this type.
    Compound(PrimitiveType),
    RefConditional(ConditionalKind),
    ArrayLength,
    ArrayClone,
    InstanceOf(Type),
    ClassLiteral(Type),
    Call(CallId),
}

enum DirectAttribution {
    Leaf,
    /// A binary operator or comparison whose operands are converted to this type. The distance
    /// of a shift is an `int`.
    Binary(PrimitiveType),
    StringConcat,
    RefCompare,
    /// A compound assignment, `++`, or `--` that computes in this type.
    Compound(PrimitiveType),
    /// A conditional expression whose value is a reference.
    RefConditional(ConditionalKind),
    ArrayLength,
    ArrayClone,
    /// `instanceof` with this type.
    InstanceOf(Type),
    /// The class literal of this type, which can be `void`.
    ClassLiteral(Type),
}

/// Expression facts of a program indexed directly by `ExprId`, paired with a dense
/// append-only side table for calls, array initializer types indexed by `ArrayInitId`,
/// declared locals and exception parameters indexed by `LocalDeclId`, and what the analysis
/// of the bodies tells about fields and classes.
struct ExprFacts {
    /// Empty for an expression that is not analyzed yet or waits for the type from its context.
    types: Vec<Option<SourceType>>,
    attributions: Vec<ExpressionAttribution>,
    constants: Vec<Option<ConstantFact>>,
    boolean_flows: Vec<Option<BooleanFlow>>,
    /// The values of members whose type is not that of the descriptor, has several bounds, or is an
    /// interface that the object need not have, of assignments that store a value with a wider type
    /// in an array element, of clones of arrays with such a type, and of casts that check nothing,
    /// by the expression without parentheses. Their cast comes before the conversion of the use.
    /// The virtual machine guarantees the class of a value that is not here, except that of a
    /// conditional expression.
    member_values: FxHashMap<ExprId, MemberValue>,
    /// The erased type that a reference conditional expression gives, by the expression without
    /// parentheses, if that is not its type: an operand need not have the class, or the operands
    /// are cast for the expression around it.
    merged_types: FxHashMap<ExprId, Type>,
    /// The conversion of each value that does not stay as it is, by the expression.
    use_conversions: FxHashMap<ExprId, UseConversion>,
    /// That of the result which a compound assignment, `++`, or `--` stores, by the assignment.
    store_conversions: FxHashMap<ExprId, UseConversion>,
    /// The variable that each name or member selection denotes.
    variables: Vec<Option<ResolvedVar>>,
    declared_locals: Vec<Option<LocalId>>,
    calls: Vec<ResolvedCall>,
    array_inits: Vec<Option<ArrayType>>,
    library_fields: Vec<LibraryField>,
    /// By the class that the reference names and the name of the field.
    library_field_ids: FxHashMap<ClassType, FxHashMap<String, LibraryFieldId>>,
    accessors: Accessors,
    /// For each class, whether code reads the field with its enclosing instance.
    reads_outer_field: Vec<bool>,
    captures: Captures,
    /// The analyzed bodies of each class.
    class_bodies: Vec<Option<ClassBodies>>,
    /// The bridges of each class whose methods are checked.
    bridges: Vec<Option<Vec<Bridge>>>,
}

impl ExprFacts {
    fn new(
        expr_count: usize,
        array_init_count: usize,
        local_decl_count: u32,
        class_count: usize,
    ) -> Self {
        Self {
            types: vec![None; expr_count],
            attributions: vec![ExpressionAttribution::Missing; expr_count],
            constants: vec![None; expr_count],
            boolean_flows: vec![None; expr_count],
            member_values: FxHashMap::default(),
            merged_types: FxHashMap::default(),
            use_conversions: FxHashMap::default(),
            store_conversions: FxHashMap::default(),
            variables: vec![None; expr_count],
            declared_locals: vec![None; local_decl_count as usize],
            calls: Vec::new(),
            array_inits: std::iter::repeat_with(|| None)
                .take(array_init_count)
                .collect(),
            library_fields: Vec::new(),
            library_field_ids: FxHashMap::default(),
            accessors: Accessors::default(),
            reads_outer_field: vec![false; class_count],
            captures: Captures::default(),
            class_bodies: std::iter::repeat_with(|| None).take(class_count).collect(),
            bridges: std::iter::repeat_with(|| None).take(class_count).collect(),
        }
    }

    fn len(&self) -> usize {
        self.types.len()
    }

    fn record_variable(&mut self, expr: ExprId, variable: ResolvedVar) {
        let previous = self.variables[expr.index()].replace(variable);
        assert!(previous.is_none(), "variable {expr:?} resolved twice");
    }

    /// The variable that `expr` denotes, however the code uses it.
    fn denoted_variable(&self, expr: ExprId) -> Option<ResolvedVar> {
        match self.variables[expr.index()] {
            Some(ResolvedVar::Accessed(id)) => Some(self.accessors.field(id).variable),
            variable => variable,
        }
    }

    fn record_local(&mut self, declaration: LocalDeclId, local: LocalId) {
        let previous = self.declared_locals[declaration.0 as usize].replace(local);
        assert!(previous.is_none(), "{declaration:?} analyzed twice");
    }

    fn record_common(
        &mut self,
        index: usize,
        ty: Option<SourceType>,
        constant: ConstantFact,
        boolean_flow: BooleanFlow,
    ) {
        match self.types[index] {
            Some(_) => assert_eq!(
                self.types[index], ty,
                "expression type changed between visits"
            ),
            None => self.types[index] = ty,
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
        ty: Option<SourceType>,
        attribution: DirectAttribution,
        constant: ConstantFact,
        boolean_flow: BooleanFlow,
    ) {
        let index = expr.index();
        self.record_common(index, ty, constant, boolean_flow);
        let expected = match attribution {
            DirectAttribution::Leaf => ExpressionAttribution::Leaf,
            DirectAttribution::Binary(ty) => ExpressionAttribution::Binary(ty),
            DirectAttribution::StringConcat => ExpressionAttribution::StringConcat,
            DirectAttribution::RefCompare => ExpressionAttribution::RefCompare,
            DirectAttribution::Compound(ty) => ExpressionAttribution::Compound(ty),
            DirectAttribution::RefConditional(kind) => ExpressionAttribution::RefConditional(kind),
            DirectAttribution::ArrayLength => ExpressionAttribution::ArrayLength,
            DirectAttribution::ArrayClone => ExpressionAttribution::ArrayClone,
            DirectAttribution::InstanceOf(ty) => ExpressionAttribution::InstanceOf(ty),
            DirectAttribution::ClassLiteral(ty) => ExpressionAttribution::ClassLiteral(ty),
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
        ty: SourceType,
        call: ResolvedCall,
        constant: ConstantFact,
        boolean_flow: BooleanFlow,
    ) {
        let index = expr.index();
        self.record_common(index, Some(ty), constant, boolean_flow);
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

    /// The identifier of `field`, the same for each selection as a member of `owner`. Its value has
    /// the type `value`.
    fn library_field_id(
        &mut self,
        classes: &ClassTable<'_>,
        owner: ClassType,
        field: &FieldRecord,
        value: SourceType,
    ) -> Result<LibraryFieldId, LibraryError> {
        let ids = self.library_field_ids.entry(owner).or_default();
        if let Some(&id) = ids.get(&field.name) {
            return Ok(id);
        }
        let index = u32::try_from(self.library_fields.len());
        let id = LibraryFieldId(index.expect("a program has fewer selections"));
        let selected = LibraryField::new(classes, field, value)?;
        self.library_fields.push(selected);
        ids.insert(field.name.clone(), id);
        Ok(id)
    }

    fn record_use_conversion(&mut self, expr: ExprId, conversion: UseConversion) {
        record_conversion(&mut self.use_conversions, expr, conversion);
    }

    fn record_store_conversion(&mut self, assignment: ExprId, conversion: UseConversion) {
        record_conversion(&mut self.store_conversions, assignment, conversion);
    }

    fn record_array_init(&mut self, id: ArrayInitId, ty: ArrayType) {
        let previous = self.array_inits[id.0 as usize].replace(ty);
        assert!(
            previous.is_none(),
            "array initializer {id:?} attributed twice"
        );
    }

    fn array_init(&self, id: ArrayInitId) -> ArrayType {
        self.array_inits[id.0 as usize]
            .unwrap_or_else(|| panic!("sema did not attribute array initializer {id:?}"))
    }

    fn set_anonymous_constructor(&mut self, class: ClassId, header: MethodHeader) {
        let bodies = self.class_bodies[class.index()].as_mut();
        bodies.expect("the class is analyzed").anonymous_header = Some(header);
    }

    /// Give `expr`, which was recorded without a type, the type `ty`.
    fn set_type(&mut self, expr: ExprId, ty: SourceType) {
        let previous = self.types[expr.index()].replace(ty);
        assert_eq!(previous, None, "the expression has a type already");
    }

    /// The type of the value that `expr`, which has no parentheses around it, gives before the
    /// conversion of its use. An object need not have the class of the type of `expr`.
    fn given_type(&self, expr: ExprId, classes: &ClassTable<'_>) -> Type {
        if let Some(value) = self.member_values.get(&expr) {
            return match value.cast {
                Some(cast) => cast,
                None if value.is_unchecked => Type::object(),
                None => value.declared,
            };
        }
        let merged = self.merged_types.get(&expr).copied();
        merged.unwrap_or_else(|| self.expr_type(expr).erasure(classes))
    }

    /// Record that the object that `expr` gives need not have the class of its type, if it is among
    /// the values of members. Each other expression gives an object with that class, except a
    /// conditional expression, whose operands tell it.
    fn mark_without_class(&mut self, expr: ExprId) {
        if let Some(value) = self.member_values.get_mut(&expr) {
            value.can_lack_class = true;
        }
    }

    /// The type of the array that `expr`, which has no parentheses around it, gives to its use. The
    /// virtual machine does not check it for an array of an interface.
    fn given_array(&self, expr: ExprId, classes: &ClassTable<'_>) -> ArrayType {
        let given = match self.member_values.get(&expr) {
            Some(value) => value.cast.unwrap_or(value.declared),
            None => self.given_type(expr, classes),
        };
        given.as_array().expect("the use takes an array")
    }

    fn expr_type(&self, expr: ExprId) -> SourceType {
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

    fn binary_type(&self, expr: ExprId) -> PrimitiveType {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Binary(ty) => ty,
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

    fn compound_type(&self, expr: ExprId) -> PrimitiveType {
        match self.expression_attribution(expr) {
            ExpressionAttribution::Compound(ty) => ty,
            _ => panic!("expression {expr:?} has no attributed compound assignment"),
        }
    }

    fn is_ref_conditional(&self, expr: ExprId) -> bool {
        matches!(
            self.expression_attribution(expr),
            ExpressionAttribution::RefConditional(_)
        )
    }

    /// Whether `expr`, which has no parentheses around it, is a reference conditional
    /// expression.
    fn is_reference_kind(&self, expr: ExprId) -> bool {
        self.expression_attribution(expr)
            == ExpressionAttribution::RefConditional(ConditionalKind::Reference)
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

    fn tested_type(&self, expr: ExprId) -> Type {
        match self.expression_attribution(expr) {
            ExpressionAttribution::InstanceOf(ty) => ty,
            other => panic!("expected the facts of `instanceof`, found {other:?}"),
        }
    }

    fn class_literal_type(&self, expr: ExprId) -> Type {
        match self.expression_attribution(expr) {
            ExpressionAttribution::ClassLiteral(ty) => ty,
            other => panic!("expected the facts of a class literal, found {other:?}"),
        }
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

    fn assertion_has_code(&self, condition: ExprId) -> bool {
        self.boolean_flow(condition).code_free() != Some(true)
    }
}

/// Record the conversion of one use of a value. An identity conversion has no entry.
fn record_conversion(
    conversions: &mut FxHashMap<ExprId, UseConversion>,
    expr: ExprId,
    conversion: UseConversion,
) {
    let previous = if conversion.is_identity() {
        conversions.get(&expr).copied()
    } else {
        conversions.insert(expr, conversion)
    };
    assert!(
        previous.is_none_or(|it| it == conversion),
        "conversion of {expr:?} changed between visits"
    );
}

/// Dispatch shape for one `switch` statement.
pub(crate) enum SwitchDispatch {
    /// Integral `switch` with sorted unique `(key, group_index)` pairs in
    /// strictly ascending `i32` order.
    Integral { cases: Vec<(i32, usize)> },
    /// Empty or `default`-only `String` `switch`, which only checks for null.
    StringEmpty,
    /// Non-empty `String` `switch` grouped by ascending signed `i32` UTF-16
    /// `hashCode`, with deterministic source-ordered collision buckets.
    String {
        buckets: Vec<(i32, Vec<(JavaString, usize)>)>,
    },
}

/// Resolved dispatch table for one `switch`.
pub(crate) struct SwitchPlan {
    pub(crate) dispatch: SwitchDispatch,
    /// Index of the `SwitchGroup` carrying `default`, if present.
    pub(crate) default_group: Option<usize>,
}

/// Java `String.hashCode()` over UTF-16 code units.
pub(super) fn java_string_hash(value: &JavaString) -> i32 {
    value
        .units()
        .iter()
        .fold(0i32, |h, &u| h.wrapping_mul(31).wrapping_add(i32::from(u)))
}

/// Analysis result for one body (a method, a constructor, the instance
/// initializers, or `<clinit>`): ordered locals and the cases of each `switch`.
#[derive(Default)]
pub struct MethodInfo {
    /// Parameters followed by locals in declaration order.
    pub locals: Vec<LocalInfo>,
    /// By the selector.
    switch_plans: FxHashMap<ExprId, SwitchPlan>,
    /// The classes that each `catch` clause catches, by its parameter.
    caught_classes: FxHashMap<LocalDeclId, Vec<ClassType>>,
    closed_resources: FxHashMap<LocalDeclId, ClosedResource>,
    /// How the elements of the array of an enhanced `for` become values of its variable, if
    /// they change.
    element_conversions: FxHashMap<LocalDeclId, UseConversion>,
    /// The locals that are in scope at a local class, in the order of their declarations.
    outer_variables: Vec<(VariableId, LocalId)>,
    /// The constructor that each `assert` statement calls, by its condition.
    assertion_errors: FxHashMap<ExprId, ResolvedInvocation>,
    /// The first `assert` statement that can have code: its condition is not `true`, and no
    /// `if` statement excludes it.
    live_assertion: Option<Span>,
}

/// The synthetic field that is true if the assertions of its class are disabled.
pub(crate) const ASSERTIONS_DISABLED: &str = "$assertionsDisabled";

/// How a `try` statement closes its resource.
pub(crate) struct ClosedResource {
    pub(crate) ty: Type,
    /// The call of `close()`.
    pub(crate) call: ResolvedCall,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ResolvedInvocation {
    owner: ClassType,
    member: Cow<'static, str>,
    descriptor: String,
    /// The class of the enclosing instance that a constructor takes before `parameter_types`.
    outer: Option<ClassType>,
    parameter_types: Vec<Type>,
    /// The parameters of a constructor for captured variables, after `parameter_types`.
    captured: Vec<Type>,
    return_type: Type,
    /// Whether the owner is an interface, which the class file states for each method.
    has_interface_owner: bool,
}

impl ResolvedInvocation {
    pub(crate) fn new(
        classes: &ClassTable<'_>,
        owner: ClassType,
        member: impl Into<Cow<'static, str>>,
        parameter_types: Vec<Type>,
        return_type: Type,
    ) -> Self {
        Self::with_outer(classes, owner, member, None, parameter_types, return_type)
    }

    fn with_outer(
        classes: &ClassTable<'_>,
        owner: ClassType,
        member: impl Into<Cow<'static, str>>,
        outer: Option<ClassType>,
        parameter_types: Vec<Type>,
        return_type: Type,
    ) -> Self {
        Self {
            owner,
            member: member.into(),
            descriptor: method_descriptor(classes, outer, &parameter_types, &[], return_type),
            outer,
            parameter_types,
            captured: Vec::new(),
            return_type,
            has_interface_owner: is_interface(classes, owner),
        }
    }

    /// Add the parameters for the captured variables of the class of a constructor.
    fn add_captured(&mut self, classes: &ClassTable<'_>, captured: &[CapturedVariable]) {
        assert_eq!(self.member, CONSTRUCTOR_NAME);
        self.captured = captured.iter().map(|it| it.ty).collect();
        let (outer, declared) = (self.outer, &self.parameter_types);
        self.descriptor =
            method_descriptor(classes, outer, declared, &self.captured, self.return_type);
    }

    /// The constructor of `java.lang.Object`.
    fn object_constructor(classes: &ClassTable<'_>) -> Self {
        Self::new(
            classes,
            ClassType::Object,
            CONSTRUCTOR_NAME,
            Vec::new(),
            Type::Void,
        )
    }

    pub(crate) fn owner(&self) -> ClassType {
        self.owner
    }

    pub(crate) fn has_interface_owner(&self) -> bool {
        self.has_interface_owner
    }

    pub(crate) fn member(&self) -> &str {
        &self.member
    }

    pub(crate) fn descriptor(&self) -> &str {
        &self.descriptor
    }

    /// The declared parameters, which the arguments in the source match.
    pub(crate) fn parameter_types(&self) -> &[Type] {
        &self.parameter_types
    }

    /// The parameters of the descriptor.
    pub(crate) fn all_parameter_types(&self) -> impl Iterator<Item = Type> {
        all_parameter_types(self.outer, &self.parameter_types, &self.captured)
    }

    pub(crate) fn return_type(&self) -> Type {
        self.return_type
    }
}

/// The parameters of a method or constructor in its descriptor: that for the enclosing
/// instance, which has the class `outer`, the declared ones, and those for captured variables.
pub(crate) fn all_parameter_types<'a>(
    outer: Option<ClassType>,
    declared: &'a [Type],
    captured: &'a [Type],
) -> impl Iterator<Item = Type> + 'a {
    let outer = outer.map(Type::Class);
    let others = declared.iter().chain(captured).copied();
    outer.into_iter().chain(others)
}

/// The enclosing instance that an invocation of a constructor passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum EnclosingInstance {
    /// The instance of this class that the code has, which is that of its own class or of one
    /// that encloses it.
    Current(ClassId),
    /// The value of the qualifier expression, which must not be null.
    Qualifier,
    /// The first parameter of the constructor of an anonymous class, which passes it to that of
    /// the superclass (JLS 25 §15.9.5.1).
    Parameter,
}

/// What an invocation puts on the stack below its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CallReceiver {
    /// Nothing: a static method selected without a qualifier expression.
    None,
    /// The current object.
    This,
    /// The current instance of this class, which encloses the code.
    Enclosing(ClassId),
    /// The current object, whose class does not choose the method.
    Super,
    /// The value of the qualifier expression.
    Qualifier,
    /// The value of the qualifier expression, which can be each object: `Object` declares the
    /// method, and it is `public`.
    AnyObject,
    /// Nothing, after evaluating the qualifier expression for its effects.
    DiscardedQualifier,
    /// The object that a creation expression allocates.
    NewObject,
}

/// How a call passes the values of its argument expressions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Arguments {
    /// The number of the expressions.
    count: usize,
    /// The type of the array of the values that the other parameters do not take, if the last
    /// parameter takes one (JLS 25 §15.12.4.2).
    array: Option<ArrayType>,
}

impl Arguments {
    /// One argument for each of `count` parameters.
    fn fixed(count: usize) -> Self {
        Self { count, array: None }
    }

    pub(crate) fn array(&self) -> Option<ArrayType> {
        self.array
    }
}

/// Complete classfile-independent selection for one source invocation. The
/// receiver and method facts are resolved once; source spelling never reaches
/// lowering.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct ResolvedCall {
    receiver: CallReceiver,
    invocation: ResolvedInvocation,
    /// Present for each constructor of an inner class.
    enclosing: Option<EnclosingInstance>,
    /// The accessor that performs the call.
    accessor: Option<AccessorId>,
    arguments: Arguments,
}

impl ResolvedCall {
    fn new(receiver: CallReceiver, invocation: ResolvedInvocation, arguments: Arguments) -> Self {
        let parameter_count = invocation.parameter_types.len();
        if arguments.array.is_some() {
            assert!(arguments.count + 1 >= parameter_count);
        } else {
            assert_eq!(arguments.count, parameter_count);
        }
        Self {
            receiver,
            invocation,
            enclosing: None,
            accessor: None,
            arguments,
        }
    }

    /// The call of a constructor that passes `enclosing`, which an inner class needs.
    fn with_enclosing(self, enclosing: Option<EnclosingInstance>) -> Self {
        assert_eq!(self.invocation.outer.is_some(), enclosing.is_some());
        Self { enclosing, ..self }
    }

    pub(crate) fn receiver(&self) -> CallReceiver {
        self.receiver
    }

    pub(crate) fn invocation(&self) -> &ResolvedInvocation {
        &self.invocation
    }

    pub(crate) fn enclosing(&self) -> Option<EnclosingInstance> {
        self.enclosing
    }

    pub(crate) fn accessor(&self) -> Option<AccessorId> {
        self.accessor
    }

    pub(crate) fn arguments(&self) -> Arguments {
        self.arguments
    }
}

impl MethodInfo {
    pub(crate) fn local_by_id(&self, id: LocalId) -> &LocalInfo {
        &self.locals[id.0]
    }

    /// The classes that the `catch` clause with `parameter` catches.
    pub(crate) fn caught_classes(&self, parameter: LocalDeclId) -> &[ClassType] {
        &self.caught_classes[&parameter]
    }

    pub(crate) fn element_conversion(&self, variable: LocalDeclId) -> Option<UseConversion> {
        self.element_conversions.get(&variable).copied()
    }

    pub(crate) fn closed_resource(&self, resource: LocalDeclId) -> &ClosedResource {
        &self.closed_resources[&resource]
    }

    /// The local of the body that code of local classes knows as `id`.
    pub(crate) fn outer_variable(&self, id: VariableId) -> Option<LocalId> {
        let found = self.outer_variables.binary_search_by_key(&id, |it| it.0);
        found.ok().map(|position| self.outer_variables[position].1)
    }

    pub(crate) fn assertion_error(&self, condition: ExprId) -> &ResolvedInvocation {
        &self.assertion_errors[&condition]
    }

    pub(crate) fn switch_plan(&self, selector: ExprId) -> &SwitchPlan {
        self.switch_plans
            .get(&selector)
            .unwrap_or_else(|| panic!("sema did not record the switch plan of {selector:?}"))
    }
}

/// Analysis result for one constructor.
pub(crate) struct ConstructorInfo {
    pub(crate) header: MethodHeader,
    pub(crate) body: MethodInfo,
    pub(crate) call: ConstructorCall,
}

/// The constructor that a constructor calls first.
pub(crate) enum ConstructorCall {
    /// The superclass constructor. The instance initializers run after it.
    Super(ResolvedCall),
    /// Another constructor of the same class.
    This(ResolvedCall),
}

impl ConstructorCall {
    pub(crate) fn resolved(&self) -> &ResolvedCall {
        let (Self::Super(call) | Self::This(call)) = self;
        call
    }
}

/// Analysis of a program: the validated basename of each source unit, the class
/// table, the facts of all expressions, the fields of all classes, and one analysis per
/// class.
pub struct Analysis<'l> {
    arena_identity: (usize, usize),
    source_files: Vec<String>,
    classes: ClassTable<'l>,
    expr_facts: ExprFacts,
    fields: Fields,
    /// One analysis per class in the order of the program.
    class_analyses: Vec<ClassAnalysis>,
}

/// Semantic facts of one class.
pub(crate) struct ClassAnalysis {
    pub(crate) id: ClassId,
    /// The positions of its fields among those of the program.
    fields: Range<usize>,
    /// The declared constructors in textual order, or the implicit one.
    pub(crate) constructors: Vec<ConstructorInfo>,
    /// The instance field initializers and initializer blocks, analyzed once for
    /// all constructors.
    pub(crate) instance_init: MethodInfo,
    pub(crate) method_headers: Vec<MethodHeader>,
    pub(crate) methods: Vec<MethodInfo>,
    pub(crate) bridges: Vec<Bridge>,
    /// The accessors that the class hosts, in the order of their names.
    pub(crate) accessors: Vec<AccessorId>,
    /// The name of the synthetic field with the enclosing instance, if the class file has it.
    pub(crate) outer_field: Option<String>,
    /// The captured variables in the order of the constructor parameters.
    pub(crate) captured: Vec<CapturedVariable>,
    pub(crate) clinit: Option<MethodInfo>,
    /// `Class.desiredAssertionStatus`, if an `assert` statement of the class can have code.
    pub(crate) assertion_status: Option<ResolvedInvocation>,
}

/// Name the accessors, and return those of each class. No source class has or inherits a method
/// with the name of one.
fn name_accessors(
    classes: &ClassTable<'_>,
    members: Members<'_>,
    accessors: &mut Accessors,
) -> Result<Vec<Vec<AccessorId>>, LibraryError> {
    let mut taken = FxHashSet::default();
    if !accessors.is_empty() {
        for position in 0..members.declared.len() {
            for ty in classes.supertypes(ClassType::Source(classes.at(position)))? {
                let methods = ty.record.methods().iter().chain(&ty.record.synthetic);
                let names = methods.map(|it| &it.name);
                taken.extend(names.filter(|it| it.starts_with(NAME_PREFIX)).cloned());
            }
        }
    }
    Ok(accessors.name_methods(members.declared.len(), &taken))
}

/// The leftmost name of a purely dotted chain such as `a.b.c`.
fn select_chain_root(exprs: &ExprArena, mut expr: ExprId) -> Option<&Name> {
    loop {
        match &exprs[expr] {
            ExprKind::Name(name) => return Some(name),
            ExprKind::Select { qualifier, .. } => expr = *qualifier,
            _ => return None,
        }
    }
}

/// Extract the filename component after the last `/` or `\` separator.
fn source_basename(source_file: &str) -> &str {
    match source_file.rfind(['/', '\\']) {
        Some(idx) => &source_file[idx + 1..],
        None => source_file,
    }
}

/// Analyze a parsed program, given the path of each source unit: the packages and
/// classes (JLS 25 §7.1, §7.6), the imports of every unit, the superclasses and
/// superinterfaces, the member headers of every class, the constant fields, then the bodies of
/// every class. What follows from the type of `e` in `e.new In() { }` is found where the
/// expression is analyzed.
pub fn analyze<'l>(
    program: &Program,
    source_files: &[&str],
    library: &'l Library,
) -> Result<Analysis<'l>, CompileError> {
    let source_files: Vec<String> = source_files
        .iter()
        .map(|path| source_basename(path).to_owned())
        .collect();
    let classes = declare_classes(program, &source_files, library)?;
    let (classes, analyzed) = analyze_declared(program, classes)?;
    Ok(Analysis {
        arena_identity: program.exprs.identity(),
        source_files,
        classes,
        expr_facts: analyzed.expr_facts,
        fields: analyzed.fields,
        class_analyses: analyzed.class_analyses,
    })
}

/// What an analysis finds beside the classes.
struct Analyzed {
    expr_facts: ExprFacts,
    fields: Fields,
    class_analyses: Vec<ClassAnalysis>,
}

/// Analyze the program whose classes `classes` has.
fn analyze_declared<'l>(
    program: &Program,
    classes: ClassTable<'l>,
) -> Result<(ClassTable<'l>, Analyzed), CompileError> {
    let analyzed = analyze_classes(program, &classes);
    // An error of the analysis can follow from this.
    let library = classes.library().library();
    if classes.types().lacks_place() {
        return Err(library.too_many_classes().into());
    }
    if classes.types().lacks_arguments() {
        return Err(library.too_many_type_arguments().into());
    }
    Ok((classes, analyzed?))
}

fn analyze_classes(program: &Program, classes: &ClassTable<'_>) -> Result<Analyzed, CompileError> {
    let mut scopes = Vec::with_capacity(program.units.len());
    for (position, unit) in program.units.iter().enumerate() {
        let scope = UnitScope::new(unit, &program.classes, classes);
        scopes.push(scope.map_err(|error| error.in_unit(position))?);
    }
    let class_count = program.classes.len();
    let early = Completion::early(class_count);
    header::resolve_headers(&program.classes, &scopes, classes, &early)?;
    for (position, unit) in program.units.iter().enumerate() {
        let own_classes = &program.classes[unit.classes.clone()];
        let imported = scopes[position].import_static_classes(unit, own_classes, classes);
        imported.map_err(|error| error.in_unit(position))?;
    }
    let fields = Fields::of_classes(&program.classes);
    let mut all_members = member_places(class_count);
    let lists = early.bodies(classes)?;
    let bodies = Bodies {
        start: 0,
        lists: &lists,
    };
    let members = Members {
        classes,
        declared: &all_members,
        fields: &fields,
    };
    let sources = Sources {
        declarations: &program.classes,
        units: &scopes,
        members,
        bodies,
    };
    sources.collect_members(&early)?;
    for (position, unit) in program.units.iter().enumerate() {
        let checked = scopes[position].check_static_imports(unit, members);
        checked.map_err(|error| error.in_unit(position))?;
    }
    let mut facts = ExprFacts::new(
        program.exprs.len(),
        program.array_inits.len(),
        program.local_decl_count,
        class_count,
    );
    sources.check_overriding(&early, &mut facts.bridges)?;
    let ids = (0..class_count).map(|position| classes.at(position));
    let is_top_level = |&class: &ClassId| classes.outer(class).is_none();
    let contexts: Vec<ClassContext<'_>> = ids
        .filter(is_top_level)
        .map(|class| ClassContext {
            scope: sources.scope(class),
            classes,
            members: members.of(class),
            array_inits: &program.array_inits,
            fields: &fields,
            sources,
            environment: None,
        })
        .collect();
    // Each body can use the constant fields of all of them.
    for context in &contexts {
        resolve_constant_values(&program.exprs, context, &facts.captures)?;
    }
    for context in &contexts {
        let analyzed = context.analyze_bodies(&program.exprs, &mut facts);
        analyzed.map_err(|error| error.in_unit(context.source_class().unit))?;
    }

    for (members, bodies) in all_members.iter_mut().zip(&mut facts.class_bodies) {
        let members = members.get_mut().expect("each class has its members");
        let bodies = bodies.as_mut().expect("the analysis reaches each class");
        members
            .headers
            .add_constructor(bodies.anonymous_header.take());
    }
    let members = Members {
        classes,
        declared: &all_members,
        fields: &fields,
    };
    let captured = captured_variables(&program.classes, classes, members, &facts.captures)?;
    let mut outer_fields = Vec::with_capacity(all_members.len());
    for (position, &is_read) in facts.reads_outer_field.iter().enumerate() {
        let members = members.of(classes.at(position));
        let own_fields = fields.at(members.fields.clone());
        outer_fields.push(outer_field(classes, members.id, own_fields, is_read)?);
    }
    let accessors = name_accessors(classes, members, &mut facts.accessors)?;
    let add_captured = |call: &mut ResolvedCall| {
        if let ClassType::Source(class) = call.invocation.owner
            && !captured[class.index()].is_empty()
            && call.invocation.member == CONSTRUCTOR_NAME
        {
            let captured = &captured[class.index()];
            call.invocation.add_captured(classes, captured);
        }
    };
    facts.calls.iter_mut().for_each(add_captured);
    let known = |it: OnceCell<ClassMembers>| it.into_inner().expect("each class has its members");
    let mut all_members: Vec<ClassMembers> = all_members.into_iter().map(known).collect();
    let mut all_bodies = Vec::with_capacity(all_members.len());
    for (position, bodies) in std::mem::take(&mut facts.class_bodies)
        .into_iter()
        .enumerate()
    {
        let mut bodies = bodies.expect("the analysis reaches each class");
        for constructor in &mut bodies.constructors {
            add_captured(constructor.call_mut());
        }
        let captured = &captured[position];
        if !captured.is_empty() {
            for header in all_members[position].headers.constructors_mut() {
                header.add_captured(classes, captured);
            }
        }
        all_bodies.push(bodies);
    }
    let bridges = std::mem::take(&mut facts.bridges).into_iter();
    let bridges = bridges.map(|it| it.expect("the methods of each class are checked"));
    let class_analyses = all_members
        .into_iter()
        .zip(all_bodies)
        .zip(bridges)
        .zip(outer_fields)
        .zip(captured)
        .zip(accessors)
        .map(
            |(((((members, bodies), bridges), outer_field), captured), accessors)| {
                let (method_headers, constructor_headers) = members.headers.into_parts();
                ClassAnalysis {
                    id: members.id,
                    fields: members.fields,
                    constructors: constructor_headers
                        .into_iter()
                        .zip(bodies.constructors)
                        .map(|(header, analyzed)| analyzed.into_info(header))
                        .collect(),
                    instance_init: bodies.instance_init.into_body(),
                    method_headers,
                    methods: bodies.methods,
                    bridges,
                    accessors,
                    outer_field,
                    captured,
                    clinit: bodies.clinit,
                    assertion_status: bodies.assertion_status,
                }
            },
        )
        .collect();

    Ok(Analyzed {
        expr_facts: facts,
        fields,
        class_analyses,
    })
}

/// The name of the field with the enclosing instance of `class`, if `class` is an inner class
/// and has the field. The number is that of the classes around the enclosing instance without a
/// static context between.
fn outer_field<'f>(
    classes: &ClassTable<'_>,
    class: ClassId,
    own_fields: impl Iterator<Item = &'f FieldInfo> + Clone,
    is_read: bool,
) -> Result<Option<String>, LibraryError> {
    let Some(outer) = classes.instance_outer(class) else {
        return Ok(None);
    };
    let supertypes = if classes.has_supertypes(class) {
        classes.supertypes(ClassType::Source(class))?
    } else {
        &[]
    };
    // The serialized form of an object contains the field.
    if !is_read && !supertypes.iter().any(|it| it.record.name == SERIALIZABLE) {
        return Ok(None);
    }
    let around = classes.around(SurroundingClass::new(outer, CodeContext::Instance));
    let around = around.take_while(|it| it.context != CodeContext::Static);
    let mut name = format!("this${}", around.count() - 1);
    let ty = Type::Class(ClassType::Source(outer));
    while has_field(classes, own_fields.clone(), supertypes, &name, ty) {
        name.push('$');
    }
    Ok(Some(name))
}

/// Whether a class with the fields `own_fields` declares a field `name`, or inherits one with
/// the type `ty`. The class file names an inherited field as a member of the class that selects
/// it.
fn has_field<'f>(
    classes: &ClassTable<'_>,
    mut own_fields: impl Iterator<Item = &'f FieldInfo>,
    supertypes: &[Supertype],
    name: &str,
    ty: Type,
) -> bool {
    let mut inherited = supertypes.iter().flat_map(|it| it.record.fields());
    own_fields.any(|it| it.name == name)
        || inherited.any(|it| {
            let mut descriptor = String::new();
            it.name == name && {
                ty.write_descriptor(classes, &mut descriptor);
                it.descriptor == descriptor
            }
        })
}

/// The captured variables of each class, with the fields for them.
fn captured_variables(
    source_classes: &[Class],
    classes: &ClassTable<'_>,
    members: Members<'_>,
    captures: &Captures,
) -> Result<Vec<Vec<CapturedVariable>>, CompileError> {
    let mut all = Vec::with_capacity(source_classes.len());
    for (position, ids) in captures
        .captured(classes, source_classes)?
        .iter()
        .enumerate()
    {
        let own = members.of(classes.at(position));
        let mut captured: Vec<CapturedVariable> = Vec::with_capacity(ids.len());
        if !ids.is_empty() {
            let fields = members.fields.at(own.fields.clone());
            let supertypes = classes.supertypes(ClassType::Source(own.id))?;
            for &id in ids {
                let variable = captures.variable(id);
                let is_taken = |name: &str| {
                    captured.iter().any(|it| it.field == name)
                        || has_field(
                            classes,
                            fields.clone(),
                            supertypes,
                            name,
                            variable.ty.erasure(classes),
                        )
                };
                let name = format!("val${}", variable.name);
                let names = (1..).map(|number: usize| format!("{name}${number}"));
                let mut names = std::iter::once(name.clone()).chain(names);
                let field = names.find(|it| !is_taken(it));
                captured.push(CapturedVariable {
                    id,
                    ty: variable.ty.erasure(classes),
                    field: field.expect("there are more numbers than fields"),
                });
            }
        }
        let class = &source_classes[position];
        if !captured.is_empty() || class.is_anonymous() {
            check_hidden_slots(class, own, &captured)?;
        }
        all.push(captured);
    }
    Ok(all)
}

/// Enforce the JVMS 25 §4.3.3 limit for the constructors of an anonymous class, or of one with
/// captured variables.
fn check_hidden_slots(
    class: &Class,
    members: &ClassMembers,
    captured: &[CapturedVariable],
) -> Result<(), CompileError> {
    let declared = class.members.iter().filter_map(|member| match member {
        ClassMember::Constructor(constructor) => Some(constructor.name_span),
        _ => None,
    });
    let spans = declared.chain([class.name_span]);
    for (header, span) in members.headers.constructors().iter().zip(spans) {
        let captured = captured.iter().map(|it| it.ty);
        let types = all_parameter_types(header.outer.map(ClassType::Source), &header.params, &[])
            .chain(captured);
        if 1 + types.map(|it| usize::from(it.width())).sum::<usize>() > MAX_PARAMETER_SLOTS {
            return Err(SemaError::from(too_many_parameters(span)).in_unit(class.unit));
        }
    }
    Ok(())
}

/// Give the record of the class of `members` its fields, methods and constructors.
fn record_members(classes: &ClassTable<'_>, members: &ClassMembers, fields: &Fields) {
    let fields = fields.at(members.fields.clone()).map(|field| {
        let mut descriptor = String::new();
        field.ty.write_descriptor(classes, &mut descriptor);
        let ty = erased_type(classes, field.ty);
        FieldRecord::declared(field.flags(), field.name.clone(), descriptor, ty)
    });
    let methods = members.headers.all().iter().map(|header| {
        let (name, descriptor) = (header.name.clone(), header.descriptor.clone());
        let signature = erased_signature(classes, &header.params, header.return_type);
        let names = header
            .exceptions
            .iter()
            .map(|&it| exception_name(classes, it));
        let exceptions = names.map(|it| DeclaredException::of_class(it.to_owned()));
        let exceptions = exceptions.collect();
        MethodRecord {
            takes_enclosing: header.outer.is_some(),
            ..MethodRecord::declared(header.flags(), name, descriptor, signature, exceptions)
        }
    });
    let record = classes.source_record(members.id);
    record.set_members(fields.collect(), methods.collect());
}

/// Declare the packages and classes of source units with the names `source_files`.
/// Only a `public` class must have the name of its unit.
fn declare_classes<'l>(
    program: &Program,
    source_files: &[String],
    library: &'l Library,
) -> Result<ClassTable<'l>, CompileError> {
    let mut classes = ClassTable::new(library);
    let taken = fixed_binary_names(program);
    for (position, unit) in program.units.iter().enumerate() {
        declare_unit(
            unit,
            &program.classes,
            &source_files[position],
            &taken,
            &mut classes,
        )
        .map_err(|error| error.in_unit(position))?;
    }
    Ok(classes)
}

fn declare_unit(
    unit: &Unit,
    program_classes: &[Class],
    source_file: &str,
    taken: &FxHashSet<String>,
    classes: &mut ClassTable<'_>,
) -> SemaResult<()> {
    let unit_classes = &program_classes[unit.classes.clone()];
    let Some(expected_name) = source_file.strip_suffix(".java") else {
        let span = unit_classes
            .first()
            .map_or(Span::new(0, 0), |class| class.name_span);
        return Err(Diagnostic::semantic(
            span,
            format!("the name of source file `{source_file}` does not end in `.java`"),
        )
        .into());
    };
    let mut package = String::new();
    if let Some(name) = &unit.package {
        package = scope::package_name(name.segments());
        classes.declare_package(&package).map_err(|class| {
            Diagnostic::semantic(
                name.span(),
                format!(
                    "a package has the name of class `{}`",
                    classes.source_name(class)
                ),
            )
        })?;
    }
    for position in unit.classes.clone() {
        declare_class(
            position,
            program_classes,
            &package,
            expected_name,
            taken,
            classes,
        )?;
    }
    Ok(())
}

/// The binary names of the classes in source that are not in a local class and could be like
/// that of a local class, if there is one.
fn fixed_binary_names(program: &Program) -> FxHashSet<String> {
    let mut taken = FxHashSet::default();
    let is_like_local = |class: &Class| class.name.contains('$');
    if !program.classes.iter().any(|it| it.local.is_some())
        || !program.classes.iter().any(is_like_local)
    {
        return taken;
    }
    for unit in &program.units {
        let package = unit.package.as_ref();
        let package = package.map(|it| scope::package_name(it.segments()));
        let package = package.unwrap_or_default();
        for class in &program.classes[unit.classes.clone()] {
            let mut enclosing = vec![class];
            while let Some(outer) = enclosing[enclosing.len() - 1].outer {
                enclosing.push(&program.classes[outer]);
            }
            let is_fixed = enclosing.iter().all(|it| it.local.is_none());
            if is_fixed && enclosing.iter().any(|it| is_like_local(it)) {
                let names: Vec<&str> = enclosing.iter().rev().map(|it| &*it.name).collect();
                taken.insert(join_package(&package, &names.join("$")));
            }
        }
    }
    taken
}

/// Declare the class at `position` of `program_classes`.
fn declare_class(
    position: usize,
    program_classes: &[Class],
    package: &str,
    expected_name: &str,
    taken: &FxHashSet<String>,
    classes: &mut ClassTable<'_>,
) -> SemaResult<()> {
    let class = &program_classes[position];
    let outer = class.outer.map(|position| classes.at(position));
    let flags = class.declared_flags();
    let declared = match (outer, class.local) {
        (Some(outer), Some(place)) => {
            let declaring = &program_classes[outer.index()];
            let context = if declaring.is_static_member(place.member) {
                CodeContext::Static
            } else if declaring.is_in_constructor_call(place.member, position) {
                CodeContext::EarlyConstruction
            } else {
                CodeContext::Instance
            };
            let scope = LocalScope {
                previous: place.previous.map(|position| classes.at(position)),
                context,
            };
            let simple_name = (!class.is_anonymous()).then_some(&*class.name);
            classes.declare_local(outer, simple_name, &class.name, flags, scope, taken)
        }
        (Some(outer), None) => classes.declare_member(outer, &class.name, flags),
        (None, _) => classes.declare(package, &class.name, flags),
    };
    let id = declared.map_err(|error| {
        let name = match outer {
            Some(_) if class.local.is_some() => class.name.clone(),
            Some(outer) => format!("{}.{}", classes.source_name(outer), class.name),
            None => join_package(package, &class.name).replace('/', "."),
        };
        match error {
            ClassTableError::Full => Diagnostic::unsupported_semantic(
                class.name_span,
                "more than 65536 classes in one compilation are unsupported",
            ),
            ClassTableError::Duplicate => {
                Diagnostic::semantic(class.name_span, format!("duplicate class `{name}`"))
            }
            ClassTableError::Package => Diagnostic::semantic(
                class.name_span,
                format!("class `{name}` has the name of a package"),
            ),
        }
    })?;
    if class.has_qualifier {
        classes.set_group(id);
    }
    let must_match_file = outer.is_none() && class.visibility == Visibility::Public;
    if must_match_file && class.name != expected_name {
        return Err(Diagnostic::semantic(
            class.name_span,
            format!(
                "{} `{}` is public, should be declared in a file named `{}.java`",
                class.noun(),
                class.name,
                class.name
            ),
        )
        .into());
    }
    Ok(())
}

struct ClassBodies {
    clinit: Option<MethodInfo>,
    instance_init: analyzer::InstanceInit,
    /// The header of the constructor of an anonymous class, which depends on the expression
    /// that declares the class.
    anonymous_header: Option<MethodHeader>,
    /// The declared constructors in textual order, or the implicit one.
    constructors: Vec<AnalyzedConstructor>,
    methods: Vec<MethodInfo>,
    assertion_status: Option<ResolvedInvocation>,
}

/// Refuse an assertion in an instance method of an interface with initializers. The method can
/// run before the interface is initialized, and to read the assertion status initializes it,
/// which JLS 25 §12.4.1 does not permit there.
fn check_interface_assertions(
    context: &ClassContext<'_>,
    methods: &[MethodInfo],
) -> SemaResult<()> {
    let has_initializer = |it: &FieldInfo| it.init.is_some() && it.constant_value().is_none();
    if !context.own_fields().any(has_initializer) {
        return Ok(());
    }
    let headers = context.members.headers.methods();
    let instance_methods = headers.iter().zip(methods).filter(|(it, _)| !it.is_static);
    match instance_methods
        .filter_map(|(_, it)| it.live_assertion)
        .next()
    {
        Some(span) => Err(Diagnostic::unsupported_semantic(
            span,
            "an assertion in an instance method of an interface with initializers is unsupported",
        )
        .into()),
        None => Ok(()),
    }
}

fn analyze_class_bodies(
    class: &Class,
    context: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<ClassBodies> {
    let members = context.members;
    let needs_clinit_analysis = context
        .own_fields()
        .any(|f| f.is_static && (f.init.is_some() || f.finality == Finality::BlankFinal))
        || class
            .members
            .iter()
            .any(|member| matches!(member, ClassMember::StaticInit(_)));
    let clinit = if needs_clinit_analysis {
        Some(analyzer::analyze_clinit(class, context, exprs, expr_facts)?)
    } else {
        None
    };
    let instance_init = analyzer::analyze_instance_init(class, context, exprs, expr_facts)?;

    let (method_headers, constructor_headers) =
        (members.headers.methods(), members.headers.constructors());
    let mut constructors = Vec::with_capacity(constructor_headers.len());
    let mut methods = Vec::with_capacity(method_headers.len());
    for member in &class.members {
        match member {
            ClassMember::Constructor(constructor) => {
                let header = &constructor_headers[constructors.len()];
                constructors.push(analyzer::analyze_constructor(
                    Some(constructor),
                    constructor.name_span,
                    header,
                    context,
                    &instance_init,
                    exprs,
                    expr_facts,
                )?);
            }
            ClassMember::Method(method) => {
                let header = &method_headers[methods.len()];
                methods.push(analyzer::analyze_method(
                    method, header, context, exprs, expr_facts,
                )?);
            }
            ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }
    if let Some(creation) = context.anonymous_creation() {
        constructors.push(analyzer::analyze_anonymous_constructor(
            creation,
            context,
            &instance_init,
            expr_facts,
        )?);
    } else if constructors.is_empty() && !class.is_interface() {
        constructors.push(analyzer::analyze_constructor(
            None,
            class.name_span,
            &constructor_headers[0],
            context,
            &instance_init,
            exprs,
            expr_facts,
        )?);
    }
    analyzer::check_constructor_cycles(&constructors)?;
    if class.is_interface() {
        check_interface_assertions(context, &methods)?;
    }
    let initializers = clinit.iter().chain([instance_init.body()]);
    let has_assertions = initializers
        .chain(constructors.iter().map(AnalyzedConstructor::body))
        .chain(&methods)
        .any(|body| body.live_assertion.is_some());
    let assertion_status = if has_assertions {
        let classes = context.classes;
        Some(ResolvedInvocation::new(
            classes,
            classes.class_type(JAVA_LANG_CLASS)?,
            "desiredAssertionStatus",
            Vec::new(),
            PrimitiveType::Boolean.into(),
        ))
    } else {
        None
    };
    Ok(ClassBodies {
        assertion_status,
        clinit,
        instance_init,
        anonymous_header: None,
        constructors,
        methods,
    })
}

/// What the analysis of the bodies of one class can refer to.
#[derive(Clone, Copy)]
pub(super) struct ClassContext<'a> {
    scope: Scope<'a>,
    pub(super) classes: &'a ClassTable<'a>,
    /// The members of the analyzed class.
    pub(super) members: &'a ClassMembers,
    pub(super) array_inits: &'a ArrayInitArena,
    /// The fields of every class.
    pub(super) fields: &'a Fields,
    sources: Sources<'a>,
    /// The variables around the innermost local or anonymous class, if the analyzed class is one
    /// or is in one.
    environment: Option<&'a Environment<'a>>,
}

impl<'a> ClassContext<'a> {
    /// The context of `class`, which is in no local or anonymous class outside `environment`.
    fn of_class(self, class: ClassId, environment: Option<&'a Environment<'a>>) -> Self {
        Self {
            scope: self.sources.scope(class),
            members: self.sources.members.of(class),
            environment,
            ..self
        }
    }

    /// The expression that declares the class, if it is anonymous.
    fn anonymous_creation(&self) -> Option<&'a AnonymousCreation<'a>> {
        let own = self.environment.filter(|it| it.class == self.this_class());
        own?.creation
    }

    fn source_class(&self) -> &'a Class {
        &self.sources.declarations[self.this_class().index()]
    }

    /// Analyze the bodies of the class, which is no member class, and of its member classes.
    fn analyze_bodies(&self, exprs: &ExprArena, facts: &mut ExprFacts) -> SemaResult<()> {
        for class in self.classes.with_member_classes(self.this_class()) {
            let context = self.of_class(class, self.environment);
            let bodies = analyze_class_bodies(context.source_class(), &context, exprs, facts)?;
            let known = facts.class_bodies[class.index()].replace(bodies);
            assert!(known.is_none(), "each class is analyzed once");
        }
        Ok(())
    }

    /// Complete the classes of `group`. Return the bodies for its code.
    // Its local variables would add to the stack of each nested expression.
    #[inline(never)]
    fn complete_group(
        &self,
        group: Group,
        facts: &mut ExprFacts,
    ) -> SemaResult<Vec<Vec<Body<'a>>>> {
        let (classes, sources) = (self.classes, self.sources);
        let completion = Completion::of_group(classes, group);
        classes.begin_group(group.class);
        header::resolve_headers(sources.declarations, sources.units, classes, &completion)
            .map_err(error_in_group)?;
        let lists = completion.bodies(classes)?;
        let sources = Sources {
            bodies: Bodies {
                start: completion.positions.start,
                lists: &lists,
            },
            ..sources
        };
        sources
            .collect_members(&completion)
            .map_err(error_in_group)?;
        let checked = sources.check_overriding(&completion, &mut facts.bridges);
        checked.map_err(error_in_group)?;
        Ok(lists)
    }

    /// Analyze the local or anonymous class of `environment`, which the code of this class
    /// declares. `bodies` has those of its code.
    fn analyze_local_class(
        &self,
        environment: &Environment<'_>,
        bodies: Bodies<'_>,
        exprs: &ExprArena,
        facts: &mut ExprFacts,
    ) -> SemaResult<()> {
        let mut context: ClassContext<'_> = *self;
        context.sources.bodies = bodies;
        let context = context.of_class(environment.class, Some(environment));
        resolve_constant_values(exprs, &context, &facts.captures)?;
        context.analyze_bodies(exprs, facts)
    }

    fn this_class(&self) -> ClassId {
        self.members.id
    }

    fn own_fields(&self) -> impl Iterator<Item = &'a FieldInfo> + Clone + use<'a> {
        self.fields.at(self.members.fields.clone())
    }

    /// The identity of the field if the analyzed class declares it itself.
    fn own_field(&self, field: FoundField<'_>) -> Option<FieldId> {
        let id = self.sources.members.source_field(field)?;
        self.members.fields.contains(&id.index()).then_some(id)
    }

    /// What the simple name `name`, which is not that of a variable of the analyzed code itself,
    /// denotes in the analyzed class or around it.
    fn variable_in_scope(&self, name: &Name) -> SemaResult<Option<NamedVariable<'a>>> {
        if let Some(field) = self
            .sources
            .members
            .declared_field(self.this_class(), &name.text)
        {
            return Ok(Some(NamedVariable::Field(self.this_class(), field)));
        }
        self.sources
            .members
            .variable_in_scope(self.scope, self.environment, name)
    }

    /// The field that an import gives the simple name `name`, which is not that of a
    /// local variable or of a field of the analyzed class or one that encloses it.
    fn imported_field(&self, name: &Name) -> SemaResult<Option<ImportedField<'a>>> {
        self.sources.members.imported_field(self.scope, name)
    }

    /// The class in which a member of a value of type `ty` is searched, if it can have members
    /// that a class declares: for an intersection the one that it induces. Its type arguments come
    /// from a new capture each time.
    fn searched_class(&self, ty: UpperType) -> Result<Option<ClassUse>, LibraryError> {
        match ty.as_intersection() {
            Some(id) => {
                let induced = self.induced_class(id)?;
                self.classes.induced_type(id, &induced).map(Some)
            }
            None => Ok(ty.as_class()),
        }
    }

    /// The class or interface that an intersection type induces in the package of the code.
    fn induced_class(&self, id: IntersectionId) -> Result<Arc<InducedClass>, LibraryError> {
        let classes = self.classes;
        let package = self.scope.access.package;
        classes.induced_class(id, package, &|a, b| is_known_subtype(classes, a, b))
    }

    /// How a value of type `ty` selects a member (JLS 25 §6.6.2.1).
    fn access_through(&self, ty: UpperType) -> Result<Access<'a>, LibraryError> {
        let class = match ty.as_intersection() {
            Some(id) => Some(self.induced_class(id)?.class),
            None => ty.as_class().map(|it| it.class),
        };
        let types = match class {
            Some(class) => self.classes.supertypes(class)?,
            None => &[],
        };
        Ok(self.scope.access.with(Selection::Through(types)))
    }

    /// Whether the analyzed class can use the members of a value of type `ty`.
    fn is_accessible_type(&self, ty: SourceType) -> Result<bool, LibraryError> {
        self.is_accessible_erasure(ty.erasure(self.classes))
    }

    /// Whether the analyzed class can use the class `ty`, or that of the elements of an array.
    fn is_accessible_erasure(&self, ty: Type) -> Result<bool, LibraryError> {
        self.classes.is_accessible_erasure(ty, self.scope.access)
    }
}

/// The resolved headers of the members that one class declares.
pub(super) struct ClassMembers {
    id: ClassId,
    /// The positions of its fields among those of the program.
    fields: Range<usize>,
    /// The identities of its fields, sorted by name.
    fields_by_name: Vec<FieldId>,
    headers: Headers,
    /// The order of each initializer block, static or not.
    initializer_block_orders: Vec<MemberOrder>,
}

/// The headers of the methods of a class and then those of its constructors, each in textual order.
/// The record of the class has the same order.
#[derive(Default)]
struct Headers {
    all: Vec<MethodHeader>,
    method_count: usize,
}

impl Headers {
    /// `constructors` has the declared ones or the implicit one, and none for an anonymous class.
    fn new(methods: Vec<MethodHeader>, constructors: Vec<MethodHeader>) -> Self {
        let method_count = methods.len();
        let mut all = methods;
        all.extend(constructors);
        Self { all, method_count }
    }

    fn all(&self) -> &[MethodHeader] {
        &self.all
    }

    fn methods(&self) -> &[MethodHeader] {
        &self.all[..self.method_count]
    }

    fn constructors(&self) -> &[MethodHeader] {
        &self.all[self.method_count..]
    }

    fn constructors_mut(&mut self) -> &mut [MethodHeader] {
        &mut self.all[self.method_count..]
    }

    /// The method or constructor at `position` in the record of the class.
    fn at(&self, position: usize) -> &MethodHeader {
        &self.all[position]
    }

    /// The constructor at `position` in the record of the class.
    fn constructor_id(&self, position: usize) -> ConstructorId {
        ConstructorId(position - self.method_count)
    }

    /// Add the constructor of an anonymous class, which is known after the analysis of the bodies.
    /// The record of the class lacks it.
    fn add_constructor(&mut self, header: Option<MethodHeader>) {
        self.all.extend(header);
    }

    fn into_parts(mut self) -> (Vec<MethodHeader>, Vec<MethodHeader>) {
        let constructors = self.all.split_off(self.method_count);
        (self.all, constructors)
    }
}

impl ClassMembers {
    /// The field at `position` among those of the class.
    fn field_at(&self, position: usize) -> FieldId {
        FieldId::new(self.fields.start + position)
    }

    /// The position among the fields of the class of the one that it declares as `name`. `fields`
    /// are those of the program.
    #[inline]
    fn position_of_field(&self, fields: &Fields, name: &str) -> Option<usize> {
        let by_name = &self.fields_by_name;
        let found = by_name.binary_search_by(|&it| fields[it].name.as_str().cmp(name));
        Some(by_name[found.ok()?].index() - self.fields.start)
    }
}

fn check_duplicate_params(params: &[Param]) -> SemaResult<()> {
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    for param in params {
        if !seen.insert(param.name.text.as_str()) {
            return Err(Diagnostic::semantic(
                param.name.span,
                format!("duplicate parameter `{}`", param.name.text),
            )
            .into());
        }
    }
    Ok(())
}

/// Enforce the JVMS 25 §4.3.3 limit of 255 parameter slots, of which `this` and the enclosing
/// instance take the first `hidden` ones.
fn check_parameter_slots(params: &[Param], hidden: usize, span: Span) -> SemaResult<()> {
    let mut slots = hidden;
    for param in params {
        slots = slots.saturating_add(match (&param.ty.base, param.ty.dims) {
            (TypeBase::Primitive(PrimitiveType::Long | PrimitiveType::Double), 0) => 2,
            _ => 1,
        });
    }
    if slots > MAX_PARAMETER_SLOTS {
        return Err(too_many_parameters(span).into());
    }
    Ok(())
}

const MAX_PARAMETER_SLOTS: usize = 255;

fn too_many_parameters(span: Span) -> Diagnostic {
    Diagnostic::codegen(span, "method requires more than 255 parameter slots")
}

fn has_variable_arity(params: &[Param]) -> bool {
    params.last().is_some_and(|it| it.is_variable_arity)
}

fn resolve_params(params: &[Param], scope: Scope<'_>) -> SemaResult<Vec<SourceType>> {
    params
        .iter()
        .map(|param| resolve_declared_type(&param.ty, 0, scope))
        .collect()
}

/// The place of `@Override` among the annotations of a method. Others are unsupported.
fn find_override(annotations: &[Annotation], scope: Scope<'_>) -> SemaResult<Option<Span>> {
    let mut place = None;
    for Annotation { span, name } in annotations {
        let class = scope.resolve_class(name, name.span())?;
        let record = scope.classes.record(class)?;
        if !record.is_annotation_interface() {
            let message = format!("`{}` is not an annotation interface", record.source_name());
            return Err(Diagnostic::semantic(*span, message).into());
        }
        if *record.name != *"java/lang/Override" {
            let message = format!("the annotation `{}` is unsupported", record.source_name());
            return Err(Diagnostic::unsupported_semantic(*span, message).into());
        }
        if place.replace(*span).is_some() {
            return Err(Diagnostic::semantic(*span, "repeated annotation `Override`").into());
        }
    }
    Ok(place)
}

/// The types that a descriptor has for `types`.
fn erasures(classes: &ClassTable<'_>, types: &[SourceType]) -> Vec<Type> {
    types.iter().map(|it| it.erasure(classes)).collect()
}

fn method_descriptor(
    classes: &ClassTable<'_>,
    outer: Option<ClassType>,
    params: &[Type],
    captured: &[Type],
    return_type: Type,
) -> String {
    // Long enough for most descriptors.
    let mut descriptor = String::with_capacity(48);
    descriptor.push('(');
    for param in all_parameter_types(outer, params, captured) {
        param.write_descriptor(classes, &mut descriptor);
    }
    descriptor.push(')');
    return_type.write_descriptor(classes, &mut descriptor);
    descriptor
}

fn constructor_header(
    classes: &ClassTable<'_>,
    visibility: Visibility,
    outer: Option<ClassId>,
    params: Vec<SourceType>,
    is_variable_arity: bool,
    exceptions: Vec<SourceType>,
) -> MethodHeader {
    let erased = erasures(classes, &params);
    MethodHeader {
        name: CONSTRUCTOR_NAME.to_owned(),
        visibility,
        is_static: false,
        is_final: false,
        is_synchronized: false,
        implementation: Implementation::Code,
        is_variable_arity,
        descriptor: method_descriptor(
            classes,
            outer.map(ClassType::Source),
            &erased,
            &[],
            Type::Void,
        ),
        outer,
        params: erased,
        source_params: params.into_iter().map(Parameter::from).collect(),
        captured: Vec::new(),
        return_type: Type::Void,
        source_return_type: SourceType::Void,
        exceptions,
        override_annotation: None,
    }
}

#[cfg(test)]
impl ClassMembers {
    /// A class without members, not even a constructor.
    fn empty(id: ClassId) -> Self {
        Self {
            id,
            fields: 0..0,
            fields_by_name: Vec::new(),
            headers: Headers::default(),
            initializer_block_orders: Vec::new(),
        }
    }
}

/// Check the member headers of `class` and resolve them, adding its fields to
/// those of the program.
fn collect_class_headers(
    class: &Class,
    scope: Scope<'_>,
    fields: &Fields,
) -> SemaResult<ClassMembers> {
    let classes = scope.classes;
    let class_id = scope.innermost().class;
    let outer = classes.instance_outer(class_id);
    let first_field = fields.start(class_id);
    let mut next_field = first_field;

    // Duplicate names (NJS0001), which need no types.
    let mut seen_fields: FxHashSet<&str> = FxHashSet::default();

    for member in &class.members {
        match member {
            ClassMember::Field(field) => {
                for decl in &field.declarators {
                    if !seen_fields.insert(decl.name.text.as_str()) {
                        return Err(Diagnostic::semantic(
                            decl.name.span,
                            format!("duplicate field `{}`", decl.name.text),
                        )
                        .into());
                    }
                }
            }
            ClassMember::Constructor(constructor) => {
                check_duplicate_params(&constructor.params)?;
            }
            ClassMember::Method(method) => check_duplicate_params(&method.params)?,
            ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }

    // Parameter-slot hard-limit check (JVMS 25 §4.3.3, NJC0001) before unsupported-feature checks.
    for member in &class.members {
        match member {
            ClassMember::Constructor(constructor) => {
                let hidden = 1 + usize::from(outer.is_some());
                check_parameter_slots(&constructor.params, hidden, constructor.name_span)?;
            }
            ClassMember::Method(method) => check_parameter_slots(
                &method.params,
                usize::from(!method.modifiers.is_static()),
                method.name.span,
            )?,
            ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }

    // Unsupported-feature checks (NJS1001), type resolution, and member collection.
    let mut constructor_headers = Vec::new();
    let mut method_headers = Vec::new();
    let mut initializer_block_orders = Vec::new();
    let mut next_order = 0usize;

    for member in &class.members {
        match member {
            ClassMember::Field(field) => {
                for decl in &field.declarators {
                    let ty = resolve_declared_type(&field.ty, decl.extra_dims, scope)?;
                    let id = FieldId::new(next_field);
                    next_field += 1;
                    let member_order = MemberOrder(next_order);
                    next_order += 1;
                    let finality = match (field.modifiers.is_final(), decl.init.is_some()) {
                        (true, true) => Finality::NonBlankFinal,
                        (true, false) => Finality::BlankFinal,
                        (false, _) => Finality::Mutable,
                    };
                    fields.set(FieldInfo {
                        id,
                        owner: class_id,
                        is_static: field.modifiers.is_static(),
                        name: decl.name.text.clone(),
                        declaration: decl.name.span,
                        visibility: field.modifiers.visibility(),
                        finality,
                        is_transient: field.modifiers.is_transient(),
                        is_volatile: field.modifiers.is_volatile(),
                        ty: ty.erasure(classes),
                        source_type: ty,
                        member_order,
                        init: decl.init,
                        constant_value: OnceCell::new(),
                    });
                }
            }
            ClassMember::Constructor(constructor) => {
                let params = resolve_params(&constructor.params, scope)?;
                constructor_headers.push(constructor_header(
                    classes,
                    constructor.visibility,
                    outer,
                    params,
                    has_variable_arity(&constructor.params),
                    resolve_clause(&constructor.throws, scope)?,
                ));
            }
            ClassMember::Method(method) => {
                let implementation = match &method.body {
                    MethodBody::Block {
                        is_strictfp: true, ..
                    } => {
                        return Err(Diagnostic::unsupported_semantic(
                            method.span,
                            "strictfp methods are unsupported",
                        )
                        .into());
                    }
                    MethodBody::Block {
                        is_strictfp: false, ..
                    } => Implementation::Code,
                    MethodBody::Native => Implementation::Native,
                    MethodBody::Abstract => Implementation::Abstract,
                };

                let override_annotation = find_override(&method.annotations, scope)?;
                let return_type = match &method.return_type {
                    ReturnTypeSyntax::Void(_) => SourceType::Void,
                    ReturnTypeSyntax::Type(ty) => resolve_declared_type(ty, 0, scope)?,
                };

                let params = resolve_params(&method.params, scope)?;
                let erased = erasures(classes, &params);
                let result = return_type.erasure(classes);
                let descriptor = method_descriptor(classes, None, &erased, &[], result);

                method_headers.push(MethodHeader {
                    name: method.name.text.clone(),
                    visibility: method.modifiers.visibility(),
                    is_static: method.modifiers.is_static(),
                    is_final: method.modifiers.is_final(),
                    is_synchronized: method.modifiers.is_synchronized(),
                    implementation,
                    is_variable_arity: has_variable_arity(&method.params),
                    outer: None,
                    params: erased,
                    source_params: params.into_iter().map(Parameter::from).collect(),
                    captured: Vec::new(),
                    return_type: result,
                    source_return_type: return_type,
                    descriptor,
                    exceptions: resolve_clause(&method.throws, scope)?,
                    override_annotation,
                });
            }
            ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {
                initializer_block_orders.push(MemberOrder(next_order));
                next_order += 1;
            }
        }
    }

    check_signatures(class, &constructor_headers, &method_headers)?;

    if constructor_headers.is_empty() && !class.is_interface() && !class.is_anonymous() {
        // JLS 25 §8.8.9.
        constructor_headers.push(constructor_header(
            classes,
            class.visibility,
            outer,
            Vec::new(),
            false,
            Vec::new(),
        ));
    }

    let mut fields_by_name: Vec<_> = (first_field..next_field).map(FieldId::new).collect();
    fields_by_name.sort_unstable_by(|&a, &b| fields[a].name.cmp(&fields[b].name));
    Ok(ClassMembers {
        id: class_id,
        fields: first_field..next_field,
        fields_by_name,
        headers: Headers::new(method_headers, constructor_headers),
        initializer_block_orders,
    })
}

/// Check that no two constructors or methods have equal signatures (JLS 25 §8.4.2,
/// §8.8.2). The headers are in the order of their declarations.
fn check_signatures(
    class: &Class,
    constructors: &[MethodHeader],
    methods: &[MethodHeader],
) -> SemaResult<()> {
    let mut constructors = constructors.iter();
    let mut methods = methods.iter();
    let mut seen_constructors: FxHashSet<&[Type]> = FxHashSet::default();
    let mut seen_methods: FxHashSet<(&str, &[Type])> = FxHashSet::default();
    for member in &class.members {
        match member {
            ClassMember::Constructor(constructor) => {
                let header = constructors.next().expect("each constructor has a header");
                if !seen_constructors.insert(&header.params) {
                    return Err(Diagnostic::semantic(
                        constructor.name_span,
                        "duplicate constructor signature",
                    )
                    .into());
                }
            }
            ClassMember::Method(method) => {
                let header = methods.next().expect("each method has a header");
                if !seen_methods.insert((&header.name, &header.params)) {
                    return Err(Diagnostic::semantic(
                        method.name.span,
                        format!("duplicate method signature `{}`", header.name),
                    )
                    .into());
                }
            }
            ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }
    Ok(())
}

/// Resolve a declaration's type together with the bracket pairs after its name.
fn resolve_declared_type(
    ty: &TypeSyntax,
    extra_dims: u32,
    scope: Scope<'_>,
) -> SemaResult<SourceType> {
    let dims = ty.dims.saturating_add(extra_dims as usize);
    resolve_type(&ty.base, dims, ty.span, scope)
}

/// Resolve a base type with `dims` array dimensions. An unsupported base is
/// reported before the JVMS 25 §4.3.2 limit of 255 dimensions.
fn resolve_type(
    base: &TypeBase,
    dims: usize,
    span: Span,
    scope: Scope<'_>,
) -> SemaResult<SourceType> {
    let element: SourceElement = match base {
        TypeBase::Primitive(ty) => (*ty).into(),
        TypeBase::Named(name) => scope.resolve_class_type(name, span)?.into(),
    };
    let dims = u8::try_from(dims)
        .map_err(|_| Diagnostic::codegen(span, "array type exceeds JVM 255-dimension limit"))?;
    Ok(SourceType::with_dims(element, dims))
}

/// Typed, acyclic constant resolver for the `NonBlankFinal` fields of the class of `context`,
/// which is no member class, and of its member classes (JLS 25 §4.12.4, §15.29). Defers all
/// error diagnostics to initializer and method body analysis.
fn resolve_constant_values(
    exprs: &ExprArena,
    context: &ClassContext<'_>,
    captures: &Captures,
) -> Result<(), LibraryError> {
    struct Resolver<'a> {
        classes: &'a ClassTable<'a>,
        sources: Sources<'a>,
        members: Members<'a>,
        environment: Option<&'a Environment<'a>>,
        captures: &'a Captures,
        exprs: &'a ExprArena,
        fields: &'a Fields,
        /// The fields whose initializers are being evaluated.
        evaluating: Vec<FieldId>,
        /// The first failure of the library. It ends the compilation.
        failure: Option<LibraryError>,
    }

    enum Variable<'a> {
        Field(FoundField<'a>),
        /// A local variable around a local class.
        Outer(VariableId),
    }

    impl<'a> Resolver<'a> {
        /// The answer of the library, or `None` after a failure.
        fn answer<T>(&mut self, answer: Result<T, LibraryError>) -> Option<T> {
            answer
                .map_err(|error| self.failure.get_or_insert(error))
                .ok()
        }

        fn is_comparable(&mut self, a: SourceType, b: SourceType) -> bool {
            let (a, b) = (self.classes.upper(a), self.classes.upper(b));
            let comparison = reference_comparison(self.classes, a, b);
            self.answer(comparison) == Some(Support::Valid)
        }

        /// The result, or `None` after an error. Errors of the source are left to the
        /// analysis of the initializer.
        fn found<T>(&mut self, result: SemaResult<T>) -> Option<T> {
            match result {
                Ok(found) => Some(found),
                Err(SemaError::Source(_)) => None,
                Err(SemaError::Library(error)) => self.answer(Err(*error)),
            }
        }

        /// The class that the dotted name `qualifier` denotes in a field initializer of
        /// `user`.
        fn qualifier_class(&mut self, qualifier: ExprId, user: ClassId) -> Option<ClassType> {
            let root = select_chain_root(self.exprs, qualifier)?;
            if self.simple_name(root, user)?.is_some() {
                // The variable obscures the class or package.
                return None;
            }
            let scope = self.sources.scope(user);
            let (class, part) = self.found(scope.resolve_qualifier(self.exprs, qualifier))?;
            (part == qualifier).then_some(class)
        }

        /// The variable that the simple name `name` denotes in a field initializer of `user`,
        /// or `None` after an error.
        fn simple_name(&mut self, name: &Name, user: ClassId) -> Option<Option<Variable<'a>>> {
            let scope = self.sources.scope(user);
            let variable = self
                .members
                .variable_in_scope(scope, self.environment, name);
            Some(match self.found(variable)? {
                Some(NamedVariable::Field(_, field)) => Some(Variable::Field(field)),
                Some(NamedVariable::Outer(_, variable)) => Some(Variable::Outer(variable.id)),
                None => {
                    let imported = self.found(self.members.imported_field(scope, name))?;
                    imported.map(|it| Variable::Field(it.field))
                }
            })
        }

        /// The type and the value of `field`.
        fn field_fact(
            &mut self,
            field: FoundField<'a>,
            span: Span,
        ) -> Option<(SourceType, ConstantFact)> {
            let (ty, constant) = match self.members.source_field(field) {
                Some(id) => (self.fields[id].source_type, self.resolve_field(id)),
                None => {
                    let record = field.record();
                    let ty = self.found(field_type(self.classes, record, field.view(), span))?;
                    let field = self.answer(LibraryField::new(self.classes, record, ty))?;
                    (ty, field.constant)
                }
            };
            Some((
                ty,
                constant.map_or(ConstantFact::NonConstant, ConstantFact::Value),
            ))
        }

        fn eval_binary_chain(
            &mut self,
            root: ExprId,
            user: FieldId,
        ) -> Option<(SourceType, ConstantFact)> {
            enum Work {
                Eval(ExprId),
                FinishParen,
                EvalRight { op: BinOp, right: ExprId },
                CombineBinary(BinOp),
            }

            let mut work = vec![Work::Eval(root)];
            let mut values: Vec<(SourceType, ConcatFact)> = Vec::new();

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
                        if op == BinOp::Add && [lt_ty, rt_ty].contains(&SourceType::string()) {
                            values.push((SourceType::string(), ConcatFact::combine(lf, rf)));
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
            let field = &self.fields[id];
            if let Some(known) = field.constant_value.get() {
                return known.clone();
            }
            if self.evaluating.contains(&id) {
                return None;
            }
            self.evaluating.push(id);
            let resolved = self.eval_field(field);
            self.evaluating.pop();
            field.constant_value.get_or_init(|| resolved).clone()
        }

        fn eval_field(&mut self, field: &FieldInfo) -> Option<CompileConstant> {
            // An array initializer never denotes a constant.
            let Some(VarInit::Expr(init)) = field.init else {
                return None;
            };
            if field.finality != Finality::NonBlankFinal
                || !field.source_type.is_primitive_or_string()
            {
                return None;
            }
            match self.eval_expr(init, field.id) {
                Some((expr_ty, ConstantFact::Value(c))) => match (field.source_type, c) {
                    (SourceType::Primitive(target_prim), CompileConstant::Primitive(prim_val)) => {
                        let source = expr_ty.as_primitive()?;
                        conversion::primitive_conversion(source, target_prim, Some(prim_val))?;
                        Some(CompileConstant::Primitive(prim_val.convert(target_prim)))
                    }
                    (target, CompileConstant::String(s))
                        if [target, expr_ty] == [SourceType::string(); 2] =>
                    {
                        Some(CompileConstant::String(s))
                    }
                    _ => None,
                },
                _ => None,
            }
        }

        fn eval_expr(&mut self, expr: ExprId, user: FieldId) -> Option<(SourceType, ConstantFact)> {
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
                ExprKind::NullLit => Some((SourceType::Null, NonConstant)),
                ExprKind::CharLit(v) => Some((
                    PrimitiveType::Char.into(),
                    Value(CompileConstant::Primitive(PrimitiveConstant::Char(*v))),
                )),
                ExprKind::StringLit(s) => Some((
                    SourceType::string(),
                    Value(CompileConstant::String(s.clone())),
                )),
                ExprKind::Name(name) => {
                    let user_field = &self.fields[user];
                    let field = match self.simple_name(name, user_field.owner)?? {
                        Variable::Field(field) => field,
                        Variable::Outer(id) => {
                            let OuterVariable { ty, constant, .. } = self.captures.variable(id);
                            let fact = constant.clone();
                            return Some((*ty, fact.map_or(NonConstant, Value)));
                        }
                    };
                    if let Some(id) = self.members.source_field(field) {
                        let target = &self.fields[id];
                        if target.owner == user_field.owner
                            && target.is_static == user_field.is_static
                            && target.member_order >= user_field.member_order
                        {
                            return Some((target.source_type, NonConstant));
                        }
                    }
                    self.field_fact(field, name.span)
                }
                ExprKind::Select { qualifier, name } => {
                    let user = self.fields[user].owner;
                    let owner = self.qualifier_class(*qualifier, user)?;
                    let access = self.sources.scope(user).access;
                    let field = self.found(self.members.find_field(
                        ClassUse::erased(owner),
                        name,
                        access,
                    ))??;
                    let (ty, fact) = self.field_fact(field, name.span)?;
                    Some((ty, if field.is_static() { fact } else { NonConstant }))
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
                    let target = *ty;
                    let (source_ty, inner_fact) = self.eval_expr(*inner, user)?;
                    let source = source_ty.as_primitive()?;
                    conversion::primitive_cast(source, target)?;
                    Some((target.into(), fold_cast(target, &inner_fact)))
                }
                ExprKind::ReferenceCast { ty, expr: inner } => {
                    let scope = self.sources.scope(self.fields[user].owner);
                    let target = self.found(resolve_type(&ty.base, ty.dims, ty.span, scope))?;
                    let (_, fact) = self.eval_expr(*inner, user)?;
                    Some((target, fold_reference_cast(target, &fact)))
                }
                ExprKind::InstanceOf { .. } => Some((PrimitiveType::Boolean.into(), NonConstant)),
                ExprKind::Binary { .. } => self.eval_binary_chain(expr, user),
                ExprKind::Compare { op, left, right } => {
                    let (lt, lf) = self.eval_expr(*left, user)?;
                    let (rt, rf) = self.eval_expr(*right, user)?;
                    let valid = if matches!(op, CmpOp::Eq | CmpOp::Ne) {
                        (lt.is_boolean() && rt.is_boolean())
                            || (is_numeric(lt) && is_numeric(rt))
                            || (lt.is_reference_or_null()
                                && rt.is_reference_or_null()
                                && self.is_comparable(lt, rt))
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
                        let types = [tt, et].map(|it| self.classes.upper(it));
                        let ty = least_upper_bound(self.classes, &types);
                        self.answer(ty)??.ty()
                    } else {
                        return None;
                    };
                    let folded = fold_conditional(result_ty, &cf, &tf, &ef);
                    Some((result_ty, folded))
                }
                ExprKind::ClassLiteral(_)
                | ExprKind::This(_)
                | ExprKind::Super(_)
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
        classes: context.classes,
        sources: context.sources,
        members: context.sources.members,
        environment: context.environment,
        captures,
        exprs,
        fields: context.fields,
        evaluating: Vec::new(),
        failure: None,
    };
    for class in context.classes.with_member_classes(context.this_class()) {
        for position in context.sources.members.of(class).fields.clone() {
            resolver.resolve_field(FieldId::new(position));
        }
    }
    match resolver.failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl<'l> Analysis<'l> {
    pub(crate) fn arena_identity(&self) -> (usize, usize) {
        self.arena_identity
    }

    /// The basename of the source unit that declares `class`.
    pub(crate) fn source_file(&self, class: &Class) -> &str {
        &self.source_files[class.unit]
    }

    pub fn field(&self, id: FieldId) -> &FieldInfo {
        &self.fields[id]
    }

    pub(crate) fn field_facts(&self, field: DeclaredField) -> FieldFacts<'_> {
        field.facts(&self.fields, &self.expr_facts.library_fields)
    }

    /// The value of a field that is a constant variable.
    pub(crate) fn field_constant(&self, field: DeclaredField) -> Option<&CompileConstant> {
        field.constant(&self.fields, &self.expr_facts.library_fields)
    }

    pub(crate) fn classes(&self) -> &ClassTable<'l> {
        &self.classes
    }

    pub(crate) fn class_analyses(&self) -> &[ClassAnalysis] {
        &self.class_analyses
    }

    /// The fields of `class` in textual order.
    pub(crate) fn class_fields(
        &self,
        class: &ClassAnalysis,
    ) -> impl ExactSizeIterator<Item = &FieldInfo> {
        self.fields.at(class.fields.clone())
    }

    pub(crate) fn accessor(&self, id: AccessorId) -> &Accessor {
        self.expr_facts.accessors.accessor(id)
    }

    pub(crate) fn accessed_field(&self, id: AccessedFieldId) -> &AccessedField {
        self.expr_facts.accessors.field(id)
    }

    pub(crate) fn variable(&self, expr: ExprId) -> ResolvedVar {
        self.expr_facts.variables[expr.index()]
            .unwrap_or_else(|| panic!("sema did not resolve the variable {expr:?}"))
    }

    /// The value of a variable around a local class, if it is constant.
    pub(crate) fn outer_constant(&self, id: VariableId) -> Option<&CompileConstant> {
        self.expr_facts.captures.variable(id).constant.as_ref()
    }

    /// The variables whose values the called constructor takes after the declared arguments.
    pub(crate) fn captured_arguments(&self, call: &ResolvedInvocation) -> &[CapturedVariable] {
        match call.owner {
            ClassType::Source(class) if !call.captured.is_empty() => {
                &self.class_analyses[class.index()].captured
            }
            _ => &[],
        }
    }

    pub(crate) fn declared_local(&self, declaration: LocalDeclId) -> LocalId {
        self.expr_facts.declared_locals[declaration.0 as usize]
            .unwrap_or_else(|| panic!("sema did not analyze {declaration:?}"))
    }

    pub fn expr_type(&self, expr: ExprId) -> Type {
        self.expr_facts.expr_type(expr).erasure(self.classes())
    }

    /// The type of the value that `expr`, which has no parentheses around it, gives before the
    /// conversion of its use. An object need not have the class of the type of `expr`.
    pub(crate) fn given_type(&self, expr: ExprId) -> Type {
        self.expr_facts.given_type(expr, self.classes())
    }

    /// The type of the array that `expr`, which has no parentheses around it, gives to its use.
    pub(crate) fn given_array(&self, expr: ExprId) -> ArrayType {
        self.expr_facts.given_array(expr, self.classes())
    }

    /// The type to which the reference that the call, field or cast `expr` gives is cast.
    pub(crate) fn member_cast(&self, expr: ExprId) -> Option<Type> {
        self.expr_facts.member_values.get(&expr)?.cast
    }

    /// The conversion that the use of `expr` requires, if its value does not stay as it is.
    pub(crate) fn use_conversion(&self, expr: ExprId) -> Option<UseConversion> {
        self.expr_facts.use_conversions.get(&expr).copied()
    }

    /// The conversion of the result that the compound assignment, `++`, or `--` stores.
    pub(crate) fn store_conversion(&self, assignment: ExprId) -> Option<UseConversion> {
        self.expr_facts.store_conversions.get(&assignment).copied()
    }

    pub(crate) fn is_unboxed(&self, expr: ExprId) -> bool {
        let conversion = self.use_conversion(expr);
        matches!(conversion, Some(UseConversion::Unboxing { .. }))
    }

    /// The type to which a binary operator or comparison converts its operands.
    pub(crate) fn binary_type(&self, expr: ExprId) -> PrimitiveType {
        self.expr_facts.binary_type(expr)
    }

    pub(crate) fn is_string_concat(&self, expr: ExprId) -> bool {
        self.expr_facts.is_string_concat(expr)
    }

    pub(crate) fn is_ref_compare(&self, expr: ExprId) -> bool {
        self.expr_facts.is_ref_compare(expr)
    }

    /// The type in which a compound assignment, `++`, or `--` computes.
    pub(crate) fn compound_type(&self, expr: ExprId) -> PrimitiveType {
        self.expr_facts.compound_type(expr)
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

    /// The type that the instruction of the `instanceof` expression `expr` tests.
    pub(crate) fn tested_type(&self, expr: ExprId) -> Type {
        self.expr_facts.tested_type(expr)
    }

    /// The type in a class literal, which can be `void`.
    pub(crate) fn class_literal_type(&self, expr: ExprId) -> Type {
        self.expr_facts.class_literal_type(expr)
    }

    /// The type of the array that an initializer creates.
    pub(crate) fn array_init(&self, id: ArrayInitId) -> ArrayType {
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

    /// Whether an `assert` statement with this condition has code where it can run.
    pub(crate) fn assertion_has_code(&self, condition: ExprId) -> bool {
        self.expr_facts.assertion_has_code(condition)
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

fn is_numeric(ty: SourceType) -> bool {
    ty.as_primitive().is_some_and(PrimitiveType::is_numeric)
}

fn is_integral(ty: SourceType) -> bool {
    ty.as_primitive().is_some_and(PrimitiveType::is_integral)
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
    } else if e == PrimitiveType::Int && conversion::narrows_constant(e, t, else_const) {
        t
    } else if t == PrimitiveType::Int && conversion::narrows_constant(t, e, then_const) {
        e
    } else {
        binary_promote(t, e)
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
    use crate::ast::{
        ClassMember, ExprId, ExprKind, LocalDeclId, LocalDeclarator, MethodBody, MethodDecl,
        MethodModifiers, ReturnTypeSyntax, Stmt, StmtKind, VarInit,
    };
    use std::cell::OnceCell;

    use crate::primitive::PrimitiveType;
    use crate::source_type::TypeTable;
    use crate::source_type::{ClassType, SourceElement, SourceType};
    use crate::types::{ClassTable, Type};

    use super::subtyping::{self, Support};
    use super::{
        ClassMembers, Conversion, ExpressionAttribution, FieldId, Implementation, MethodHeader,
        UseConversion, analyze, analyze_declared, declare_classes,
    };
    use crate::diagnostic::CompileError;
    use crate::span::Anchor;
    use crate::test_library::class_files::class_path;
    use crate::test_library::standard;

    /// The conversion of the primitive value of `expr`.
    fn conversion(analysis: &super::Analysis<'_>, expr: ExprId) -> Conversion {
        match analysis.use_conversion(expr) {
            Some(UseConversion::Primitive(conversion)) => conversion,
            other => panic!("expected a primitive conversion, found {other:?}"),
        }
    }

    fn main_body(program: &crate::ast::Program) -> &[Stmt] {
        program.classes[0]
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

    fn analyze_main(body: &str) -> (crate::ast::Program, super::Analysis<'static>) {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        let tokens = crate::lexer::lex(&source).unwrap();
        let program = crate::parser::parse(vec![tokens]).unwrap();
        let analysis = analyze(&program, &["X.java"], standard()).unwrap();
        (program, analysis)
    }

    fn expr_init(init: Option<VarInit>) -> crate::ast::ExprId {
        match init {
            Some(VarInit::Expr(expr)) => expr,
            other => panic!("expected an expression initializer, got {other:?}"),
        }
    }

    #[test]
    fn a_name_without_a_place_ends_the_analysis() {
        let (_root, library) = class_path(
            "class p/Lib = <T:Lp/Named;>{O}
               get()V
               get(Lp/Other;)V",
        );
        let analyzed = |source: &str, places: u16| {
            let fill = |types: &TypeTable| {
                (places..u16::MAX).for_each(|_| {
                    types.add_unnamed_class("A");
                });
            };
            analyze_with(&library, source, fill).map(|_| ())
        };
        let valid = "class X { void f(p.Lib a) { a.get(); } }";
        let invalid = "class X { void f(p.Lib a) { a.get(); int b = true; } }";
        // `p.Named` has no class file, and needs a place beside `p.Lib`.
        for source in [valid, invalid] {
            let error = analyzed(source, 1).unwrap_err();
            let expected = "the program uses too many classes";
            assert!(matches!(error, CompileError::Library(it) if it.reason == expected));
        }
        assert_eq!(analyzed(valid, 2), Ok(()));
        assert!(matches!(analyzed(invalid, 2), Err(CompileError::Source(_))));
    }

    /// Analyze `source` with the table of types that `prepare` changes first.
    fn analyze_with<'l>(
        library: &'l crate::library::Library,
        source: &str,
        prepare: impl Fn(&TypeTable),
    ) -> Result<ClassTable<'l>, CompileError> {
        let program = crate::parser::parse(vec![crate::lexer::lex(source).unwrap()]).unwrap();
        let classes = declare_classes(&program, &["X.java".to_owned()], library).unwrap();
        prepare(classes.types());
        let analyzed = analyze_declared(&program, classes);
        analyzed.map(|(classes, _)| classes)
    }

    #[test]
    fn a_list_of_type_arguments_without_a_place_ends_the_analysis() {
        let (_root, library) = class_path(
            "class p/Box = <T:{O}>{O}
             interface p/Of = <T:{O}>{O}
             interface p/Texts : - p/Of = {O}Lp/Of<Lp/Box<{S}>;>;
             interface p/Boxes : - p/Of = {O}Lp/Of<Lp/Box<{I}>;>;
             class p/Lib
               all()Lp/Box; = ()Lp/Box<{S}>;",
        );
        let valid = "class X { void f(p.Lib a) { a.all(); } }";
        let invalid = "class X { void f(p.Lib a) { a.all(); int b = true; } }";
        let contradictory = "class X implements p.Texts, p.Boxes { }";
        let with_places = |source: &str, places| {
            let classes = analyze_with(&library, source, |types| types.fill_arguments(places))?;
            Ok(classes.types().count_of_arguments())
        };
        for source in [valid, invalid, contradictory] {
            let error = with_places(source, 0).unwrap_err();
            let expected = "the program uses too many type arguments";
            let CompileError::Library(error) = error else {
                panic!("{source}: {error:?}");
            };
            assert_eq!(error.reason, expected, "{source}");
        }
        assert_eq!(with_places(valid, 1), Ok(1 << 24));
        for source in [invalid, contradictory] {
            let error = analyze_with(&library, source, |_| {}).unwrap_err();
            assert!(matches!(error, CompileError::Source(_)), "{source}");
        }
    }

    #[test]
    fn the_captures_of_a_statement_do_not_count_for_the_next_one() {
        let (_root, library) = class_path(
            "interface Pair = <A:{O}B:{O}>{O}
             class Wide = <T:{O}>{O}
               static of()LWide; = ()LWide<*>;
               m(LPair;)I = (LPair<TT;{S}>;)I
             class Base
               <init>(I)V",
        );
        let count = |source: &str| {
            let classes = analyze_with(&library, source, |_| {}).unwrap();
            classes.types().count_of_arguments()
        };
        let call = "Wide.of().m(null)";
        let one = count(&format!("class X {{ int f = {call}; }}"));
        let two = count(&format!("class X {{ int f = {call} + {call}; }}"));
        assert!(one < two);
        for class in [
            "class X# { void f() { CALL; CALL; } } ",
            "class X# { int f = CALL; } ",
            "class X# extends Base { X#() { super(CALL); } } ",
            "class X# { X#(int a) { } X#() { this(CALL); } } ",
        ] {
            let copy = |number: &str| class.replace('#', number).replace("CALL", call);
            let counts = [copy("1"), copy("1") + &copy("2")].map(|it| count(&it));
            assert_eq!(counts, [one, one], "{class}");
        }
    }

    fn least_upper_bound(table: &ClassTable<'_>, types: [SourceType; 2]) -> Option<SourceType> {
        let types = types.map(|it| table.upper(it));
        let bound = subtyping::least_upper_bound(table, &types).unwrap();
        bound.map(|it| it.ty())
    }

    /// A table with one source class.
    fn table_with_class() -> (ClassTable<'static>, ClassType) {
        let mut table = ClassTable::new(standard());
        let class = table.declare("", "C", 0).unwrap();
        (table, ClassType::Source(class))
    }

    /// `java.io.Serializable`, and the intersection type that all arrays have as a supertype.
    fn array_supertypes(table: &ClassTable<'_>) -> [SourceElement; 2] {
        let arrays =
            [PrimitiveType::Int, PrimitiveType::Long].map(|ty| SourceType::with_dims(ty.into(), 1));
        let Some(SourceType::Intersection(common)) = least_upper_bound(table, arrays) else {
            panic!("the bound of two arrays is an intersection");
        };
        let serializable = table.class_type("java/io/Serializable").unwrap();
        [serializable.into(), SourceElement::Intersection(common)]
    }

    #[test]
    fn reference_subtyping_covers_the_closed_type_universe() {
        let (table, source_class) = table_with_class();
        let is_subtype = |sub, sup| {
            let (sub, sup) = (table.upper(sub), table.upper(sup));
            subtyping::is_reference_subtype(&table, sub, sup).unwrap()
        };
        let [serializable_element, common_element] = array_supertypes(&table);
        let [object, string, serializable, cloneable] = [
            SourceType::object(),
            SourceType::string(),
            SourceType::with_dims(serializable_element, 0),
            SourceType::with_dims(common_element, 0),
        ];
        let source = SourceType::erased(source_class);
        let array = SourceType::with_dims;
        let int = SourceType::Primitive(PrimitiveType::Int);

        for (sub, supertypes) in [
            (object, &[object][..]),
            (string, &[object, string, serializable]),
            (serializable, &[object, serializable]),
            (cloneable, &[object, serializable, cloneable]),
            (source, &[object, source]),
        ] {
            for sup in [object, string, serializable, cloneable, source] {
                assert_eq!(
                    is_subtype(sub, sup),
                    supertypes.contains(&sup),
                    "{sub:?} <: {sup:?}"
                );
            }
            assert!(is_subtype(SourceType::Null, sub));
            assert!(!is_subtype(sub, SourceType::Null));
            assert!(!is_subtype(sub, int));
            assert!(!is_subtype(int, sub));
            assert!(!is_subtype(sub, array(PrimitiveType::Int.into(), 1)));
        }
        assert!(is_subtype(SourceType::Null, SourceType::Null));
        assert!(!is_subtype(SourceType::Null, int));

        // Class elements that every array, or every element class, converts to.
        let array_supertypes = [
            ClassType::Object.into(),
            serializable_element,
            common_element,
        ];
        let elements = [
            ClassType::Object.into(),
            ClassType::String.into(),
            serializable_element,
            common_element,
            source_class.into(),
            PrimitiveType::Int.into(),
            PrimitiveType::Short.into(),
        ];
        for &sub in &elements {
            for sub_dims in 1..=3 {
                let sub_ty = array(sub, sub_dims);
                assert!(is_subtype(SourceType::Null, sub_ty));
                assert!(!is_subtype(sub_ty, SourceType::Null));
                for (class, expected) in [
                    (object, true),
                    (string, false),
                    (serializable, true),
                    (cloneable, true),
                    (source, false),
                ] {
                    assert_eq!(is_subtype(sub_ty, class), expected, "{sub_ty:?}");
                }
                for &sup in &elements {
                    for sup_dims in 1..=3 {
                        let is_primitive = matches!(sub, SourceElement::Primitive(_));
                        let expected = if sub_dims == sup_dims {
                            sub == sup
                                || !is_primitive && sup == ClassType::Object.into()
                                || sup == serializable_element
                                    && (sub == ClassType::String.into() || sub == common_element)
                        } else {
                            sub_dims > sup_dims && array_supertypes.contains(&sup)
                        };
                        let sup_ty = array(sup, sup_dims);
                        assert_eq!(
                            is_subtype(sub_ty, sup_ty),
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
        let (table, source_class) = table_with_class();
        let array = SourceType::with_dims;
        let ints = |dims| array(PrimitiveType::Int.into(), dims);
        let longs = |dims| array(PrimitiveType::Long.into(), dims);
        let strings = |dims| array(ClassType::String.into(), dims);
        let objects = |dims| array(ClassType::Object.into(), dims);
        let [serializable_element, common_element] = array_supertypes(&table);
        let serializables = |dims| array(serializable_element, dims);
        let cloneables = |dims| array(common_element, dims);
        let sources = |dims| array(source_class.into(), dims);
        let source = SourceType::erased(source_class);
        let [object, string, serializable, cloneable] = [
            SourceType::object(),
            SourceType::string(),
            SourceType::with_dims(serializable_element, 0),
            SourceType::with_dims(common_element, 0),
        ];
        for (a, b, expected) in [
            (SourceType::Null, SourceType::Null, SourceType::Null),
            (SourceType::Null, string, string),
            (SourceType::Null, ints(2), ints(2)),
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
            (SourceType::Null, source, source),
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
            for (x, y) in [(a, b), (b, a)] {
                let found = least_upper_bound(&table, [x, y]);
                assert_eq!(found, Some(expected), "{x:?} with {y:?}");
            }
        }
    }

    #[test]
    fn equality_accepts_only_operands_that_a_cast_could_relate() {
        let (table, source_class) = table_with_class();
        let array = SourceType::with_dims;
        let source = SourceType::erased(source_class);
        let sources = |dims| array(source_class.into(), dims);
        let strings = |dims| array(ClassType::String.into(), dims);
        let [serializable, common] = array_supertypes(&table);
        let cloneables = |dims| array(common, dims);
        for (a, b, expected) in [
            (source, source, true),
            (source, array(serializable, 0), true),
            (source, cloneables(0), true),
            (sources(1), array(serializable, 0), true),
            (sources(1), cloneables(1), true),
            (sources(2), cloneables(1), true),
            (sources(2), cloneables(2), true),
            (strings(1), cloneables(1), false),
            (SourceType::string(), cloneables(0), false),
        ] {
            let expected = if expected {
                Support::Valid
            } else {
                Support::Invalid
            };
            for (x, y) in [(a, b), (b, a)] {
                let (left, right) = (table.upper(x), table.upper(y));
                let found = subtyping::reference_comparison(&table, left, right).unwrap();
                assert_eq!(found, expected, "{x:?} == {y:?}");
            }
        }
    }

    #[test]
    fn dense_fact_layouts_stay_compact() {
        assert!(std::mem::size_of::<SourceType>() <= 8);
        assert!(std::mem::size_of::<Option<super::ResolvedVar>>() <= 16);
        assert!(std::mem::size_of::<Option<SourceType>>() <= 8);
        assert!(std::mem::size_of::<crate::source_type::TypeArgument>() <= 9);
        assert_eq!(std::mem::size_of::<ExprKind>(), 48);
        assert_eq!(std::mem::size_of::<ExpressionAttribution>(), 8);
    }

    #[test]
    fn attribution_records_complete_lowering_facts() {
        let source = "public class X { public static void main(String[] args) { byte b = 1; long l = 2L; double d = b + l; b += l; l <<= l; if (b < d) {} System.out.println(b); System.out.println(\"text\"); } }";
        let tokens = crate::lexer::lex(source).unwrap();
        let program = crate::parser::parse(vec![tokens]).unwrap();
        let analysis = analyze(&program, &["X.java"], standard()).unwrap();
        let body = main_body(&program);

        let StmtKind::LocalDecl(decl) = &body[0].kind else {
            panic!("expected byte local decl");
        };
        let (byte, int) = (PrimitiveType::Byte, PrimitiveType::Int);
        let (long, double) = (PrimitiveType::Long, PrimitiveType::Double);
        let constant = expr_init(decl.declarators[0].init);
        assert_eq!(conversion(&analysis, constant), Conversion::new(int, byte));

        let StmtKind::LocalDecl(decl) = &body[2].kind else {
            panic!("expected double local decl");
        };
        let sum = expr_init(decl.declarators[0].init);
        let ExprKind::Binary { left, right, .. } = program.exprs[sum] else {
            panic!("expected a sum");
        };
        assert_eq!(analysis.binary_type(sum), long);
        assert_eq!(conversion(&analysis, left), Conversion::new(byte, long));
        assert_eq!(analysis.use_conversion(right), None);
        assert_eq!(conversion(&analysis, sum), Conversion::new(long, double));

        let StmtKind::Expr(compound) = body[3].kind else {
            panic!("expected compound assign statement");
        };
        let ExprKind::CompoundAssign { target, value, .. } = program.exprs[compound] else {
            panic!("expected a compound assignment");
        };
        assert_eq!(analysis.compound_type(compound), long);
        assert_eq!(conversion(&analysis, target), Conversion::new(byte, long));
        assert_eq!(analysis.use_conversion(value), None);
        assert_eq!(
            analysis.store_conversion(compound),
            Some(UseConversion::Primitive(Conversion::new(long, byte)))
        );

        let StmtKind::Expr(shift) = body[4].kind else {
            panic!("expected shift compound assign statement");
        };
        let ExprKind::CompoundAssign { target, value, .. } = program.exprs[shift] else {
            panic!("expected a compound assignment");
        };
        assert_eq!(analysis.compound_type(shift), long);
        assert_eq!(analysis.use_conversion(target), None);
        assert_eq!(conversion(&analysis, value), Conversion::new(long, int));
        assert_eq!(analysis.store_conversion(shift), None);

        let StmtKind::If { cond, .. } = &body[5].kind else {
            panic!("expected if statement");
        };
        let ExprKind::Compare { left, right, .. } = program.exprs[*cond] else {
            panic!("expected a comparison");
        };
        assert_eq!(analysis.binary_type(*cond), double);
        assert_eq!(conversion(&analysis, left), Conversion::new(byte, double));
        assert_eq!(analysis.use_conversion(right), None);

        let StmtKind::Expr(call_expr) = &body[6].kind else {
            panic!("expected call statement");
        };
        let call = analysis.call(*call_expr);
        assert_eq!(call.receiver(), super::CallReceiver::Qualifier);
        let invocation = call.invocation();
        assert_eq!(
            invocation.owner().internal_name(analysis.classes()),
            "java/io/PrintStream"
        );
        assert_eq!(invocation.member(), "println");
        assert_eq!(invocation.descriptor(), "(I)V");
        assert_eq!(
            invocation.parameter_types(),
            &[Type::Primitive(PrimitiveType::Int)]
        );
        assert_eq!(invocation.return_type(), Type::Void);
        let ExprKind::Call { args, .. } = &program.exprs[*call_expr] else {
            panic!("expected a call");
        };
        assert_eq!(conversion(&analysis, args[0]), Conversion::new(byte, int));

        let StmtKind::Expr(string_call_expr) = &body[7].kind else {
            panic!("expected string call statement");
        };
        let string_call = analysis.call(*string_call_expr);
        assert_eq!(
            string_call.invocation().descriptor(),
            "(Ljava/lang/String;)V"
        );
        let ExprKind::Call { args, .. } = &program.exprs[*string_call_expr] else {
            panic!("expected a call");
        };
        assert_eq!(analysis.use_conversion(args[0]), None);

        let constructor = &analysis.class_analyses[0].constructors[0];
        let super::ConstructorCall::Super(call) = &constructor.call else {
            panic!("expected a superclass constructor call");
        };
        let super_constructor = call.invocation();
        assert_eq!(super_constructor.owner(), ClassType::Object);
        assert_eq!(super_constructor.member(), "<init>");
        assert_eq!(super_constructor.descriptor(), "()V");
        assert!(super_constructor.parameter_types().is_empty());
        assert_eq!(super_constructor.return_type(), Type::Void);
    }

    #[test]
    fn many_calls_get_dense_ids_in_source_order() {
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

        let (program, analysis) = analyze_main(&body);
        let stmts = main_body(&program);
        assert_eq!(stmts.len(), 1_000);
        assert_eq!(analysis.expr_facts.calls.len(), 500);
        for (i, stmt) in stmts[500..].iter().enumerate() {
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
    fn shared_multi_method_expr_facts_handles_out_of_order_and_interleaved_expr_ids() {
        use crate::ast::{ExprArena, Name, Visibility};
        use crate::span::Span;

        let alloc_println = |arena: &mut ExprArena, arg: crate::ast::ExprId, base: usize| {
            let sys = arena.alloc(
                ExprKind::Name(Name {
                    text: "System".into(),
                    span: Span::new(base, base + 6),
                }),
                Anchor::NONE,
            );
            let out = arena.alloc(
                ExprKind::Select {
                    qualifier: sys,
                    name: Name {
                        text: "out".into(),
                        span: Span::new(base + 7, base + 10),
                    },
                },
                Anchor::NONE,
            );
            let prn = arena.alloc(
                ExprKind::Select {
                    qualifier: out,
                    name: Name {
                        text: "println".into(),
                        span: Span::new(base + 11, base + 18),
                    },
                },
                Anchor::NONE,
            );
            arena.alloc(
                ExprKind::Call {
                    target: prn,
                    args: vec![arg],
                },
                Anchor::NONE,
            )
        };

        let mk_method = |name: &str, local, e1, t1: PrimitiveType, call_expr| {
            let decl = MethodDecl {
                span: Span::new(0, 80),
                annotations: Vec::new(),
                modifiers: MethodModifiers::public_static(),
                return_type: ReturnTypeSyntax::Void(Span::new(0, 4)),
                name: Name {
                    text: name.into(),
                    span: Span::new(1, 5),
                },
                params: Vec::new(),
                throws: Vec::new(),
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
                                    id: LocalDeclId(local),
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
                is_synchronized: false,
                implementation: Implementation::Code,
                is_variable_arity: false,
                outer: None,
                params: Vec::new(),
                source_params: Vec::new(),
                captured: Vec::new(),
                return_type: Type::Void,
                source_return_type: SourceType::Void,
                descriptor: "()V".into(),
                exceptions: Vec::new(),
                override_annotation: None,
            };
            (decl, header)
        };

        let mut shared_exprs = ExprArena::default();
        let m1_call_arg = shared_exprs.alloc(ExprKind::BoolLit(true), Anchor::NONE);
        let m1_call = alloc_println(&mut shared_exprs, m1_call_arg, 200);
        let m2_first = shared_exprs.alloc(ExprKind::IntLit(10), Anchor::NONE);
        let m1_first = shared_exprs.alloc(ExprKind::LongLit(20), Anchor::NONE);
        let m2_call_arg = shared_exprs.alloc(ExprKind::DoubleLit(3.5), Anchor::NONE);
        let m2_call = alloc_println(&mut shared_exprs, m2_call_arg, 100);
        assert!(m1_call.index() < m1_first.index());
        assert!(m2_first.index() < m1_first.index());

        let (method_one, header_one) = mk_method("m1", 0, m1_first, PrimitiveType::Long, m1_call);
        let (method_two, header_two) = mk_method("m2", 1, m2_first, PrimitiveType::Int, m2_call);
        let headers = vec![header_one, header_two];
        let mut classes = ClassTable::new(standard());
        let this_class = classes.declare("", "X", 0).unwrap();
        let members = [OnceCell::from(ClassMembers {
            headers: super::Headers::new(headers, Vec::new()),
            ..ClassMembers::empty(this_class)
        })];
        let fields = super::Fields::default();
        let headers = members[0].get().unwrap().headers.methods();
        let unit = super::UnitScope::unnamed();
        let all = super::Members {
            classes: &classes,
            declared: &members,
            fields: &fields,
        };
        let class_ctx = super::ClassContext {
            scope: super::Scope::body(&classes, &unit, this_class, &[]),
            classes: &classes,
            members: members[0].get().unwrap(),
            fields: &fields,
            array_inits: &crate::ast::ArrayInitArena::default(),
            sources: super::Sources {
                declarations: &[],
                units: &[],
                members: all,
                bodies: super::Bodies {
                    start: 0,
                    lists: &[],
                },
            },
            environment: None,
        };

        let mut shared_facts = super::ExprFacts::new(shared_exprs.len(), 0, 2, 1);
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
            SourceType::Primitive(PrimitiveType::Long)
        );
        assert_eq!(
            shared_facts.expr_type(m2_first),
            SourceType::Primitive(PrimitiveType::Int)
        );
        assert_eq!(shared_facts.calls.len(), 2);
        assert_eq!(shared_facts.call(m1_call).invocation().descriptor(), "(Z)V");
        assert_eq!(shared_facts.call(m2_call).invocation().descriptor(), "(D)V");
    }

    /// A call with one argument that needs no conversion.
    fn call_with(argument: PrimitiveType) -> super::ResolvedCall {
        let argument = SourceType::Primitive(argument);
        let invocation = super::ResolvedInvocation::new(
            &ClassTable::default(),
            ClassType::Object,
            "println",
            vec![argument.erasure(&ClassTable::default())],
            Type::Void,
        );
        let arguments = super::Arguments::fixed(1);
        super::ResolvedCall::new(super::CallReceiver::None, invocation, arguments)
    }

    fn revisit_fixture() -> (crate::ast::ExprId, super::ExprFacts) {
        let mut exprs = crate::ast::ExprArena::default();
        let expr = exprs.alloc(ExprKind::IntLit(0), Anchor::NONE);
        (expr, super::ExprFacts::new(exprs.len(), 0, 0, 1))
    }

    #[test]
    fn expr_facts_revisit_deduplicates_identical_entries() {
        let mut exprs = crate::ast::ExprArena::default();
        let call_expr = exprs.alloc(ExprKind::IntLit(0), Anchor::NONE);
        let leaf_expr = exprs.alloc(ExprKind::IntLit(1), Anchor::NONE);
        let mut facts = super::ExprFacts::new(exprs.len(), 0, 0, 1);
        let int_call = || call_with(PrimitiveType::Int);

        for _ in 0..2 {
            facts.record_call(
                call_expr,
                SourceType::Void,
                int_call(),
                super::ConstantFact::NonConstant,
                super::BooleanFlow::Dynamic,
            );
            facts.record_expr(
                leaf_expr,
                Some(PrimitiveType::Int.into()),
                super::DirectAttribution::Leaf,
                super::ConstantFact::Value(super::CompileConstant::Primitive(
                    super::PrimitiveConstant::Int(1),
                )),
                super::BooleanFlow::Dynamic,
            );
        }
        assert_eq!(facts.calls.len(), 1);
        assert_eq!(facts.call(call_expr).invocation().descriptor(), "(I)V");
        assert_eq!(facts.expr_type(leaf_expr), PrimitiveType::Int.into());
        assert_eq!(
            facts.expr_primitive_constant(leaf_expr),
            Some(super::PrimitiveConstant::Int(1))
        );
    }

    #[test]
    #[should_panic(expected = "call resolution changed between visits")]
    fn expr_facts_call_revisit_panics_on_mismatched_call() {
        let (expr, mut facts) = revisit_fixture();
        facts.record_call(
            expr,
            SourceType::Void,
            call_with(PrimitiveType::Int),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_call(
            expr,
            SourceType::Void,
            call_with(PrimitiveType::Long),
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
            SourceType::Void,
            call_with(PrimitiveType::Int),
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            Some(SourceType::Void),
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
            Some(SourceType::Void),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_call(
            expr,
            SourceType::Void,
            call_with(PrimitiveType::Int),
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
            Some(PrimitiveType::Int.into()),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            Some(PrimitiveType::Long.into()),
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
            Some(PrimitiveType::Int.into()),
            super::DirectAttribution::Leaf,
            super::ConstantFact::Value(super::CompileConstant::Primitive(
                super::PrimitiveConstant::Int(1),
            )),
            super::BooleanFlow::Dynamic,
        );
        facts.record_expr(
            expr,
            Some(PrimitiveType::Int.into()),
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
            Some(PrimitiveType::Boolean.into()),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Always(true),
        );
        facts.record_expr(
            expr,
            Some(PrimitiveType::Boolean.into()),
            super::DirectAttribution::Leaf,
            super::ConstantFact::NonConstant,
            super::BooleanFlow::Always(false),
        );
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
        let program = crate::parser::parse(vec![tokens]).unwrap();
        let analysis = analyze(&program, &["Main.java"], standard()).unwrap();
        let expected_long = format!("H{}T", "a".repeat(1_998));
        assert_eq!(
            analysis.fields[FieldId::new(0)].constant_value().cloned(),
            Some(CompileConstant::String(JavaString::from(
                expected_long.as_str()
            )))
        );
        assert_eq!(
            analysis.fields[FieldId::new(1)].constant_value().cloned(),
            Some(CompileConstant::String(JavaString::from("abc")))
        );
        assert_eq!(
            analysis.fields[FieldId::new(2)].constant_value().cloned(),
            Some(CompileConstant::String(JavaString::from("abcd")))
        );
        assert_eq!(
            analysis.fields[FieldId::new(3)].constant_value().cloned(),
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
}
