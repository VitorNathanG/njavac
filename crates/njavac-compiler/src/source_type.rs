//! The identifiers of classes, the types of the source language over them, and what is known about
//! these types.

mod arguments;

use std::cell::{Cell, OnceCell, Ref, RefCell};
use std::num::NonZeroU8;
use std::sync::Arc;

use self::arguments::Facts;
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::primitive::PrimitiveType;

pub(crate) use self::arguments::{
    Capture, CaptureId, LevelArguments, MAX_PRODUCED, Substitution, TypeArgument, TypeParameterId,
    Variable, arguments_of, paired,
};

pub(crate) const JAVA_LANG_OBJECT: &str = "java/lang/Object";
pub(crate) const JAVA_LANG_STRING: &str = "java/lang/String";

/// Index of a class declared in source, valid in the `TypeTable` that issued it.
/// Stored as bytes so that it does not raise the alignment of `Type`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClassId([u8; 2]);

impl ClassId {
    fn new(index: u16) -> Self {
        Self(index.to_ne_bytes())
    }

    pub(crate) fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
    }
}

/// A class of the library, valid in the `TypeTable` that issued it. Stored as
/// bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LibraryClassId([u8; 2]);

impl LibraryClassId {
    /// That of all names for which the table has no place. No class has it.
    pub(crate) const WITHOUT_PLACE: Self = Self(u16::MAX.to_ne_bytes());

    fn new(index: u16) -> Self {
        Self(index.to_ne_bytes())
    }

    pub(crate) fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
    }
}

/// A reference class type of the supported subset.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClassType {
    Object,
    String,
    /// A class declared in source.
    Source(ClassId),
    /// A class or interface of the library other than `Object` and `String`, or one that an
    /// intersection type induces.
    Library(LibraryClassId),
}

impl ClassType {
    pub fn as_source(self) -> Option<ClassId> {
        match self {
            ClassType::Source(id) => Some(id),
            _ => None,
        }
    }
}

/// What is certain about the type arguments of a type (JLS 25 §4.5). A class for which
/// `ClassTable::has_raw_type` does not hold has none, unless an intersection type induces it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeArguments {
    /// The type is raw (JLS 25 §4.8) or an erasure (§4.6), or neither the class nor one of its
    /// enclosing instances has type parameters. If the class file of one is missing, it is not
    /// known which.
    None,
    /// The type has type arguments, which are not known. For the class that an intersection type
    /// induces, those of its supertypes.
    Given(Hidden),
    /// The type has these type arguments, of which parts can be unknown.
    Known(ArgumentsId),
    /// The type is raw or has type arguments.
    Perhaps(Hidden),
}

impl TypeArguments {
    /// What the types of the type parameters can hide if the type arguments do not give them.
    pub(crate) fn hidden(self) -> Hidden {
        match self {
            Self::Given(hidden) | Self::Perhaps(hidden) => hidden,
            Self::None | Self::Known(_) => Hidden::LowerBound,
        }
    }
}

/// What can be behind a type or type arguments that are not known.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Hidden {
    /// No type variable with a lower bound that could change an answer.
    Nothing,
    /// Inside the type arguments, a type argument of an enclosing class that a class file does not
    /// tell completely. It can mention the type variables of the value from which the member with
    /// this type was selected, whose own capture the statement has, but brings no other ones.
    Enclosing,
    /// Perhaps the type variable of a capture with a lower bound (JLS 25 §5.1.10), which decides
    /// what is a subtype of the type (§4.10.2).
    LowerBound,
}

/// A class or interface with the type arguments of the type that names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ClassUse {
    pub(crate) class: ClassType,
    pub(crate) arguments: TypeArguments,
}

impl ClassUse {
    /// The class without type arguments: the erasure of its types (JLS 25 §4.6), the only type of a
    /// class without type parameters, or a class of which only the declaration matters.
    pub(crate) fn erased(class: ClassType) -> Self {
        Self {
            class,
            arguments: TypeArguments::None,
        }
    }
}

/// An intersection type (JLS 25 §4.9) of a class and interfaces, of which none is a supertype of
/// another one, except that `Object` stands for a missing class.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Intersection {
    pub(crate) class: ClassUse,
    /// In the order of the binary names.
    pub(crate) interfaces: Vec<ClassUse>,
}

impl Intersection {
    /// The class and the interfaces.
    pub(crate) fn parts(&self) -> impl Iterator<Item = ClassUse> {
        std::iter::once(self.class).chain(self.interfaces.iter().copied())
    }
}

/// The different values of one kind in a compilation, in the order of their first use. Their
/// identifiers have `BYTES` bytes.
#[derive(Debug)]
pub(crate) struct Interned<T, const BYTES: usize> {
    values: Vec<Arc<T>>,
    ids: FxHashMap<Arc<T>, InternedId<BYTES>>,
}

impl<T, const BYTES: usize> Default for Interned<T, BYTES> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            ids: FxHashMap::default(),
        }
    }
}

impl<T: Eq + std::hash::Hash, const BYTES: usize> Interned<T, BYTES> {
    pub(crate) fn get(&self, id: InternedId<BYTES>) -> Arc<T> {
        Arc::clone(&self.values[id.index()])
    }

    /// The identifier of `value`, which is the same for equal ones. Nothing for a new value if
    /// there are too many.
    pub(crate) fn add(&mut self, value: T) -> Option<InternedId<BYTES>> {
        if let Some(&id) = self.ids.get(&value) {
            return Some(id);
        }
        let id = InternedId::new(self.values.len())?;
        let value = Arc::new(value);
        self.values.push(Arc::clone(&value));
        self.ids.insert(value, id);
        Some(id)
    }
}

/// Stored as bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct InternedId<const BYTES: usize>([u8; BYTES]);

impl<const BYTES: usize> InternedId<BYTES> {
    /// Nothing if the index needs more bytes.
    fn new(index: usize) -> Option<Self> {
        let bytes = index.to_le_bytes();
        let (low, high) = bytes.split_at(BYTES);
        let id = Self(low.try_into().expect("an index has more bytes"));
        high.iter().all(|&it| it == 0).then_some(id)
    }

    fn index(self) -> usize {
        let bytes = self.0.iter().rev();
        bytes.fold(0, |index, &byte| index << 8 | usize::from(byte))
    }
}

/// Identity of an intersection type in the `TypeTable` that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct IntersectionId(InternedId<2>);

/// Identity of a list of type arguments in the `TypeTable` that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ArgumentsId(InternedId<3>);

/// Identity of a type variable in the `TypeTable` that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct TypeVariableId(InternedId<3>);

const FIRST_BLOCK_BITS: u32 = 3;
/// Blocks of 8, 16, 32, and so on hold every index of 16 bits.
const BLOCK_COUNT: usize = (u16::BITS - FIRST_BLOCK_BITS + 1) as usize;

/// Values that have an index of 16 bits. A value never moves, so that it can be borrowed while more
/// are added.
#[derive(Debug)]
pub(crate) struct Blocks<T>([OnceCell<Box<[OnceCell<T>]>>; BLOCK_COUNT]);

impl<T> Default for Blocks<T> {
    fn default() -> Self {
        Self(Default::default())
    }
}

/// The block of an index, and the position in it.
fn locate(index: usize) -> (usize, usize) {
    let shifted = index + (1 << FIRST_BLOCK_BITS);
    let bits = shifted.ilog2();
    ((bits - FIRST_BLOCK_BITS) as usize, shifted - (1 << bits))
}

impl<T> Blocks<T> {
    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        let (block, position) = locate(index);
        self.0[block].get()?[position].get()
    }

    /// Give an index that has no value yet the value `value`.
    pub(crate) fn set(&self, index: usize, value: T) {
        let (block, position) = locate(index);
        let values = self.0[block].get_or_init(|| {
            (0..1usize << (block as u32 + FIRST_BLOCK_BITS))
                .map(|_| OnceCell::new())
                .collect()
        });
        let is_new = values[position].set(value).is_ok();
        assert!(is_new, "each index is used once");
    }
}

/// Issues the identifiers of classes, intersection types, type variables and lists of type
/// arguments in one analysis, and holds the number of the next capture. Binary names, which have
/// slashes, find all classes but those that intersection types induce. No function reads a class
/// file.
#[derive(Debug, Default)]
pub(crate) struct TypeTable {
    source_names: Vec<Arc<str>>,
    source_classes: FxHashMap<Arc<str>, ClassId>,
    /// The local and anonymous classes of the source, and those in them.
    classes_in_local: FxHashSet<ClassId>,
    library_names: Blocks<Arc<str>>,
    library_classes: RefCell<FxHashMap<Arc<str>, LibraryClassId>>,
    library_count: Cell<u16>,
    /// Whether a name of the library had no place.
    lacks_place: Cell<bool>,
    intersections: RefCell<Interned<Intersection, 2>>,
    arguments: RefCell<Interned<Vec<LevelArguments>, 3>>,
    /// What is known about each list of type arguments, by the indices of their identifiers.
    facts: RefCell<Vec<Facts>>,
    variables: RefCell<Interned<Variable, 3>>,
    /// The types of the upper bounds of the type variables that expressions and parameters have.
    upper_types: RefCell<FxHashMap<TypeVariableId, SourceType>>,
    /// The known lower bounds of the type variables to which values convert, `None` for the null
    /// type.
    lower_types: RefCell<FxHashMap<TypeVariableId, Option<SourceType>>>,
    /// Whether a list of type arguments or a type variable had no place.
    lacks_arguments: Cell<bool>,
    /// The number of the next capture of an expression.
    next_capture: Cell<u32>,
    /// For a capture, those of the statement and of those around it whose type arguments mention
    /// one of its type variables. They have wildcards, and can give this variable more subtypes
    /// and supertypes (JLS 25 §4.10.2).
    later_captures: RefCell<FxHashMap<Capture, Vec<Capture>>>,
    /// Where the innermost expression that is analyzed began.
    start_of_expression: Cell<ExpressionStart>,
    /// The captures of the statement and of those around it that have, or can hide, a lower bound,
    /// by number.
    lower_captures: RefCell<Vec<LowerCapture>>,
    /// The number of the first capture of the statement.
    first_of_statement: Cell<u32>,
}

/// A capture whose type variables have a lower bound, or can have one that is not known.
#[derive(Debug)]
pub(crate) struct LowerCapture {
    /// The number of the capture after it.
    number: u32,
    /// Where the last expression that brings it began.
    start: ExpressionStart,
    /// What its type arguments hide if they are not known, or not all parts of them.
    pub(crate) known: Result<Capture, Hidden>,
}

/// The number of the next capture when the analysis of an expression began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ExpressionStart(u32);

/// The place among the captures of an answer about subtypes, which takes a number of theirs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AnswerPlace(u32);

/// The captures that an answer about subtypes sees.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Seen {
    All,
    /// Those that the answer at this place has seen, and those of the expressions after it.
    Again(AnswerPlace),
}

impl AnswerPlace {
    /// Whether the expression with this `start` began after the answer.
    pub(crate) fn precedes(self, start: ExpressionStart) -> bool {
        start.0 > self.0
    }
}

impl LowerCapture {
    /// The start that decides which answers it follows. Unknown type arguments of an enclosing
    /// class follow none. A value with a lower bound of its own records that, too.
    fn effective_start(&self) -> Option<ExpressionStart> {
        (!matches!(self.known, Err(Hidden::Enclosing))).then_some(self.start)
    }

    pub(crate) fn is_seen(&self, seen: Seen) -> bool {
        match seen {
            Seen::All => true,
            Seen::Again(place) => {
                let start = self.effective_start();
                self.number <= place.0 || start.is_some_and(|it| place.precedes(it))
            }
        }
    }
}

/// What the code around a statement needs again after it.
pub(crate) struct StatementCaptures {
    /// The number of the first capture of the statement around it.
    first_around: u32,
}

fn is_selection_before(capture: &Capture, number: u32) -> bool {
    matches!(capture.id, CaptureId::Selection(own) if own < number)
}

impl TypeTable {
    /// The identifier of a new source class, of which there can be 65,536.
    /// `is_in_local` tells whether it is a local or anonymous class, or in one.
    pub(crate) fn add_source_class(&mut self, name: &str, is_in_local: bool) -> ClassId {
        let index = u16::try_from(self.source_names.len());
        let id = ClassId::new(index.expect("the table has a place for the class"));
        let name: Arc<str> = name.into();
        self.source_names.push(Arc::clone(&name));
        let known = self.source_classes.insert(name, id);
        assert!(known.is_none(), "each source class is added once");
        if is_in_local {
            self.classes_in_local.insert(id);
        }
        id
    }

    /// The source class with the name `name`.
    pub(crate) fn source_class(&self, name: &str) -> Option<ClassId> {
        self.source_classes.get(name).copied()
    }

    /// Whether the source class is a local or anonymous one, or in one.
    pub(crate) fn is_in_local(&self, class: ClassId) -> bool {
        self.classes_in_local.contains(&class)
    }

    /// Whether `name` is the name of such a class.
    pub(crate) fn is_named_in_local(&self, name: &str) -> bool {
        self.source_class(name)
            .is_some_and(|it| self.is_in_local(it))
    }

    /// The source class that was added as the one at `position`.
    pub(crate) fn source_class_at(&self, position: usize) -> ClassId {
        assert!(position < self.source_names.len(), "the class is declared");
        ClassId::new(u16::try_from(position).expect("the table has no more classes"))
    }

    pub(crate) fn source_class_name(&self, id: ClassId) -> &str {
        &self.source_names[id.index()]
    }

    /// The class that the name `name` means in a class file: a source class takes the place of one
    /// of the library.
    pub(crate) fn class_named(&self, name: &str) -> ClassType {
        match name {
            JAVA_LANG_OBJECT => ClassType::Object,
            JAVA_LANG_STRING => ClassType::String,
            _ => match self.source_class(name) {
                Some(class) => ClassType::Source(class),
                None => ClassType::Library(self.library_class(name)),
            },
        }
    }

    /// The class of the library with the name `name`, if it has an identifier. The source can have
    /// one with the same name.
    pub(crate) fn known_library_class(&self, name: &str) -> Option<LibraryClassId> {
        self.library_classes.borrow().get(name).copied()
    }

    /// The class of the library with the name `name`, which need not exist.
    pub(crate) fn library_class(&self, name: &str) -> LibraryClassId {
        if let Some(known) = self.known_library_class(name) {
            return known;
        }
        let name: Arc<str> = name.into();
        let id = self.next_library_class(Arc::clone(&name));
        if id != LibraryClassId::WITHOUT_PLACE {
            self.library_classes.borrow_mut().insert(name, id);
        }
        id
    }

    /// The identifier of a new class that `library_class` does not find by its name `name`.
    pub(crate) fn add_unnamed_class(&self, name: &str) -> LibraryClassId {
        self.next_library_class(name.into())
    }

    fn next_library_class(&self, name: Arc<str>) -> LibraryClassId {
        let index = self.library_count.get();
        let Some(next) = index.checked_add(1) else {
            self.lacks_place.set(true);
            return LibraryClassId::WITHOUT_PLACE;
        };
        self.library_count.set(next);
        let id = LibraryClassId::new(index);
        self.library_names.set(id.index(), name);
        id
    }

    /// Whether a name had no place. The analysis can then have a wrong result.
    pub(crate) fn lacks_place(&self) -> bool {
        self.lacks_place.get()
    }

    pub(crate) fn library_class_name(&self, id: LibraryClassId) -> &str {
        if id == LibraryClassId::WITHOUT_PLACE {
            return "?";
        }
        let name = self.library_names.get(id.index());
        name.expect("the table has issued the identifier")
    }

    pub(crate) fn intersection(&self, id: IntersectionId) -> Arc<Intersection> {
        self.intersections.borrow().get(id.0)
    }

    /// The identifier of an intersection type, which is the same for equal ones. Nothing for a new
    /// one if there are too many.
    pub(crate) fn add_intersection(&self, intersection: Intersection) -> Option<IntersectionId> {
        let id = self.intersections.borrow_mut().add(intersection);
        id.map(IntersectionId)
    }

    pub(crate) fn arguments(&self, id: ArgumentsId) -> Arc<Vec<LevelArguments>> {
        self.arguments.borrow().get(id.0)
    }

    /// The type arguments of all levels. A type without type arguments has no level.
    pub(crate) fn levels_of(
        &self,
        arguments: TypeArguments,
    ) -> Result<Arc<Vec<LevelArguments>>, Unknown> {
        match arguments {
            TypeArguments::None => Ok(Arc::default()),
            TypeArguments::Known(id) => Ok(self.arguments(id)),
            TypeArguments::Given(_) | TypeArguments::Perhaps(_) => Err(Unknown::TypeArguments),
        }
    }

    /// The identifier `id` of a list of type arguments or of a type variable, if it has a place.
    fn placed<T>(&self, id: Option<T>) -> Option<T> {
        if id.is_none() {
            self.lacks_arguments.set(true);
        }
        id
    }

    /// The type arguments `levels`, which have the same identifier as equal ones. There are none
    /// without a level. They are not known if there are too many different ones.
    pub(crate) fn type_arguments(&self, levels: Vec<LevelArguments>) -> TypeArguments {
        if levels.is_empty() {
            return TypeArguments::None;
        }
        let id = self.arguments.borrow_mut().add(levels);
        let Some(id) = self.placed(id).map(ArgumentsId) else {
            return TypeArguments::Given(Hidden::LowerBound);
        };
        let is_new = id.0.index() == self.facts.borrow().len();
        if is_new {
            let facts = self.facts_of_levels(&self.arguments(id));
            self.facts.borrow_mut().push(facts);
        }
        TypeArguments::Known(id)
    }

    #[cfg(test)]
    pub(crate) fn count_of_arguments(&self) -> usize {
        self.facts.borrow().len()
    }

    /// Leave places for only `places` lists of type arguments.
    #[cfg(test)]
    pub(crate) fn fill_arguments(&self, places: usize) {
        let count = (1 << 24) - places;
        let list = Arc::new(Vec::new());
        self.arguments.borrow_mut().values.resize(count, list);
        self.facts.borrow_mut().resize(count, Facts::NONE);
    }

    fn facts_of_arguments(&self, id: ArgumentsId) -> Facts {
        self.facts.borrow()[id.0.index()]
    }

    pub(crate) fn variable(&self, id: TypeVariableId) -> Arc<Variable> {
        self.variables.borrow().get(id.0)
    }

    /// The type that `variable` is, which is the same for equal ones. It is not known if there are
    /// too many different ones.
    pub(crate) fn type_variable(&self, variable: Variable) -> SourceType {
        let id = self.variables.borrow_mut().add(variable);
        self.placed(id)
            .map_or(SourceType::Unknown(Hidden::LowerBound), |id| {
                SourceType::Variable(TypeVariableId(id))
            })
    }

    /// Record `upper` as the type of the upper bounds of the type variable that `ty` is or has as
    /// array element.
    pub(crate) fn set_upper_type(&self, ty: SourceType, upper: UpperType) {
        let mut types = self.upper_types.borrow_mut();
        let known = types.insert(ty.type_variable(), upper.ty());
        assert!(
            known.is_none_or(|it| it == upper.ty()),
            "a type variable has the same bounds each time"
        );
    }

    /// The type of the upper bounds of `ty`, a type variable or an array of one.
    #[cold]
    pub(crate) fn upper_type(&self, ty: SourceType) -> UpperType {
        let known = self.upper_types.borrow().get(&ty.type_variable()).copied();
        let upper = UpperType(known.expect("an expression or a parameter has the type"));
        let array = upper.array(ty.dims());
        array.expect("the array has as many dimensions as that of the type variable")
    }

    /// Record `lower` as the lower bound of the type variable that `ty` is or has as array element,
    /// or nothing as that of the null type.
    pub(crate) fn set_lower_type(&self, ty: SourceType, lower: Option<SourceType>) {
        let mut types = self.lower_types.borrow_mut();
        let known = types.insert(ty.type_variable(), lower);
        assert!(
            known.is_none_or(|it| it == lower),
            "a type variable has the same lower bound each time"
        );
    }

    /// The lower bound of `ty`, a type variable or an array of one: nothing for the null type. There
    /// is no answer if the bound is not known or was not looked for.
    pub(crate) fn lower_type(&self, ty: SourceType) -> Result<Option<SourceType>, Unknown> {
        let known = self.lower_types.borrow().get(&ty.type_variable()).copied();
        let lower = known.ok_or(Unknown::LowerBound)?;
        lower.map(|it| it.array(ty.dims())).transpose()
    }

    /// Whether a list of type arguments or a type variable had no place. The analysis can then have
    /// a wrong result.
    pub(crate) fn lacks_arguments(&self) -> bool {
        self.lacks_arguments.get()
    }

    pub(crate) fn next_capture(&self) -> u32 {
        self.next_capture.get()
    }

    /// The number of a new capture. The next one has the number after it.
    pub(crate) fn take_capture_number(&self) -> u32 {
        let number = self.next_capture.get();
        self.next_capture.set(number + 1);
        number
    }

    /// Remember `capture`, which an expression has made, for the captures that it mentions.
    /// Without a wildcard it has no type variables.
    pub(crate) fn record_capture(&self, capture: Capture) {
        let levels = self.arguments(capture.arguments);
        if arguments_of(&levels).all(|it| matches!(it, TypeArgument::Exact(_))) {
            return;
        }
        if arguments_of(&levels).any(|it| matches!(it, TypeArgument::Super(_))) {
            self.push_lower_capture(Ok(capture));
        }
        for mentioned in self.captures_in(capture.arguments) {
            let mut recorded = self.later_captures.borrow_mut();
            recorded.entry(mentioned).or_default().push(capture);
        }
    }

    /// Remember the capture of a value with these type arguments if it has a lower bound, and
    /// also if they can hide one.
    pub(crate) fn record_value(&self, class: ClassType, arguments: ArgumentsId) {
        self.record_hidden(self.hidden_in_arguments(arguments));
        let levels = self.arguments(arguments);
        let is_same = |it: &Capture| (it.class, it.arguments) == (class, arguments);
        let is_recorded = |it: &LowerCapture| it.known.as_ref().is_ok_and(is_same);
        if arguments_of(&levels).any(|it| matches!(it, TypeArgument::Super(_)))
            && !self.record_again(is_recorded)
        {
            self.push_lower_capture(Ok(Capture {
                id: CaptureId::Selection(self.take_capture_number()),
                class,
                arguments,
            }));
        }
    }

    /// Remember that a value of the statement can hide a type variable with a lower bound.
    pub(crate) fn record_hidden(&self, hidden: Hidden) {
        let is_recorded = |it: &LowerCapture| it.known.is_err_and(|it| it == hidden);
        if hidden != Hidden::Nothing && !self.record_again(is_recorded) {
            self.take_capture_number();
            self.push_lower_capture(Err(hidden));
        }
    }

    /// Record the capture again if the statement has it already. It then counts for the uses
    /// before this expression, too. Returns whether the statement has it.
    fn record_again(&self, is_same: impl Fn(&LowerCapture) -> bool) -> bool {
        let first = self.first_of_statement.get();
        let mut recorded = self.lower_captures.borrow_mut();
        let own = recorded.partition_point(|it| it.number <= first);
        let Some(found) = recorded[own..].iter_mut().find(|it| is_same(it)) else {
            return false;
        };
        found.start = found.start.max(self.start_of_expression.get());
        true
    }

    /// The place of an answer that is given now.
    pub(crate) fn answer_place(&self) -> AnswerPlace {
        AnswerPlace(self.take_capture_number())
    }

    /// Start the analysis of an expression. `end_expression` needs the result.
    pub(crate) fn start_expression(&self) -> ExpressionStart {
        let start = ExpressionStart(self.next_capture.get());
        self.start_of_expression.replace(start)
    }

    pub(crate) fn end_expression(&self, around: ExpressionStart) {
        self.start_of_expression.set(around);
    }

    fn push_lower_capture(&self, known: Result<Capture, Hidden>) {
        let number = self.next_capture.get();
        let recorded = LowerCapture {
            number,
            start: self.start_of_expression.get(),
            known,
        };
        self.lower_captures.borrow_mut().push(recorded);
    }

    /// The start of the last expression of the statement whose capture can change an answer.
    pub(crate) fn last_start(&self) -> Option<ExpressionStart> {
        let recorded = self.captures_with_lower_bound();
        recorded
            .iter()
            .filter_map(LowerCapture::effective_start)
            .max()
    }

    /// The captures of the statement whose type variables have or hide a lower bound. Those of the
    /// code around it are not among them.
    pub(crate) fn captures_with_lower_bound(&self) -> Ref<'_, [LowerCapture]> {
        let first = self.first_of_statement.get();
        Ref::map(self.lower_captures.borrow(), |recorded| {
            &recorded[recorded.partition_point(|it| it.number <= first)..]
        })
    }

    /// The captures of the statement and of those around it that mention a type variable of
    /// `capture`. An expression after the one that made it cannot do so.
    pub(crate) fn captures_that_mention(&self, capture: &Capture, seen: Seen) -> Vec<Capture> {
        let recorded = self.later_captures.borrow();
        let mentioning = recorded.get(capture).into_iter().flatten().copied();
        match seen {
            Seen::All => mentioning.collect(),
            Seen::Again(place) => mentioning
                .filter(|it| is_selection_before(it, place.0))
                .collect(),
        }
    }

    /// Start a statement, or an expression outside of one. The captures of the code around it do
    /// not count inside. They count again after it, as in the update of a `for`, which is analyzed
    /// after the body. Return what `end_statement` needs for that.
    pub(crate) fn start_statement(&self) -> StatementCaptures {
        let first = self.next_capture.get();
        StatementCaptures {
            first_around: self.first_of_statement.replace(first),
        }
    }

    /// Forget the captures of the statement. The next one uses their numbers again, so that the
    /// types with a number stay few. Only the types that it throws get into another statement,
    /// where they are compared without the captures of later selections.
    pub(crate) fn end_statement(&self, around: StatementCaptures) {
        let first = self.first_of_statement.replace(around.first_around);
        self.forget_captures_from(first);
        self.next_capture.set(first);
    }

    fn forget_captures_from(&self, number: u32) {
        let is_before = |it: &Capture| is_selection_before(it, number);
        let mut lower = self.lower_captures.borrow_mut();
        let kept = lower.partition_point(|it| it.number <= number);
        lower.truncate(kept);
        self.later_captures.borrow_mut().retain(|_, later| {
            later.retain(is_before);
            !later.is_empty()
        });
    }
}

/// The type of a variable, member, or expression (JLS 25 §4.1), and a type in type arguments,
/// bounds, and signatures. Descriptors, frames, and instructions use its erasure.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SourceType {
    Void,
    Null,
    Primitive(PrimitiveType),
    Class(ClassType, TypeArguments),
    Intersection(IntersectionId),
    /// A type variable of a capture, or a type parameter in a signature. Expressions, parameters and
    /// targets have only the first.
    Variable(TypeVariableId),
    Array(SourceArray),
    /// A type that is not known. No expression has it, and it can be an array.
    Unknown(Hidden),
}

/// The type of the innermost components of an array.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SourceElement {
    Primitive(PrimitiveType),
    Class(ClassUse),
    Intersection(IntersectionId),
    Variable(TypeVariableId),
    Unknown(Hidden),
}

/// An array type with `1..=255` dimensions.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct SourceArray {
    element: SourceElement,
    dims: NonZeroU8,
}

impl SourceArray {
    pub(crate) fn element(self) -> SourceElement {
        self.element
    }

    pub(crate) fn dims(self) -> NonZeroU8 {
        self.dims
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub(crate) fn component_type(self) -> SourceType {
        SourceType::with_dims(self.element, self.dims.get() - 1)
    }
}

impl SourceType {
    /// The type of the innermost components and the dimensions of an array, or the type itself
    /// without any. The type has values.
    pub(crate) fn element(self) -> (SourceElement, u8) {
        match self {
            SourceType::Primitive(ty) => (ty.into(), 0),
            SourceType::Class(class, arguments) => (ClassUse { class, arguments }.into(), 0),
            SourceType::Intersection(id) => (SourceElement::Intersection(id), 0),
            SourceType::Variable(id) => (SourceElement::Variable(id), 0),
            SourceType::Unknown(hidden) => (SourceElement::Unknown(hidden), 0),
            SourceType::Array(array) => (array.element, array.dims.get()),
            SourceType::Void | SourceType::Null => unreachable!("the type has no values"),
        }
    }

    /// The type of a class without type arguments, as [`ClassUse::erased`] gives it.
    pub(crate) const fn erased(class: ClassType) -> Self {
        SourceType::Class(class, TypeArguments::None)
    }

    /// The type with other type arguments of its class or element.
    pub(crate) fn with_arguments(self, arguments: TypeArguments) -> Self {
        match self {
            SourceType::Class(class, _) => SourceType::Class(class, arguments),
            SourceType::Array(SourceArray {
                element: SourceElement::Class(ClassUse { class, .. }),
                dims,
            }) => SourceType::with_dims(ClassUse { class, arguments }.into(), dims.get()),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_)
            | SourceType::Variable(_)
            | SourceType::Unknown(_)
            | SourceType::Array(_) => self,
        }
    }

    /// The type arguments of the class or of the element of the array.
    pub(crate) fn arguments(self) -> TypeArguments {
        match self {
            SourceType::Class(_, arguments) => arguments,
            SourceType::Array(SourceArray {
                element: SourceElement::Class(class),
                ..
            }) => class.arguments,
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_)
            | SourceType::Variable(_)
            | SourceType::Unknown(_)
            | SourceType::Array(_) => TypeArguments::None,
        }
    }

    pub(crate) fn object() -> Self {
        SourceType::erased(ClassType::Object)
    }

    pub(crate) fn string() -> Self {
        SourceType::erased(ClassType::String)
    }

    /// `element` if `dims` is zero, or an array of it.
    pub(crate) fn with_dims(element: SourceElement, dims: u8) -> Self {
        match (NonZeroU8::new(dims), element) {
            (Some(dims), _) => SourceType::Array(SourceArray { element, dims }),
            (None, SourceElement::Primitive(ty)) => SourceType::Primitive(ty),
            (None, SourceElement::Class(class)) => class.into(),
            (None, SourceElement::Intersection(id)) => SourceType::Intersection(id),
            (None, SourceElement::Variable(id)) => SourceType::Variable(id),
            (None, SourceElement::Unknown(hidden)) => SourceType::Unknown(hidden),
        }
    }

    pub(crate) fn dims(self) -> u8 {
        self.as_array().map_or(0, |it| it.dims.get())
    }

    /// The array of the type with `more` dimensions more.
    pub(crate) fn array(self, more: u8) -> Result<Self, Unknown> {
        let (element, dims) = self.element();
        let dims = dims.checked_add(more).ok_or(Unknown::Limit)?;
        Ok(SourceType::with_dims(element, dims))
    }

    /// The type of the components after `dims` dimensions, if the type has as many.
    pub(crate) fn component(self, dims: u8) -> Option<Self> {
        let (element, own_dims) = self.element();
        Some(SourceType::with_dims(element, own_dims.checked_sub(dims)?))
    }

    /// The type as it is known if its type arguments are beyond a limit.
    pub(crate) fn without_known_arguments(self) -> Self {
        match self.element().0 {
            SourceElement::Class(_) => {
                self.with_arguments(TypeArguments::Given(Hidden::LowerBound))
            }
            _ => SourceType::Unknown(Hidden::LowerBound),
        }
    }

    /// Whether the type has type arguments or could have some.
    pub(crate) fn has_arguments(self) -> bool {
        matches!(self.element().0, SourceElement::Unknown(_))
            || self.arguments() != TypeArguments::None
    }

    /// The type variable that the type is or has as array element.
    fn type_variable(self) -> TypeVariableId {
        match self.element().0 {
            SourceElement::Variable(id) => id,
            _ => unreachable!("the type is a type variable or an array of one"),
        }
    }

    /// Whether the type is a type variable or an array of one.
    pub(crate) fn is_of_type_variable(self) -> bool {
        matches!(
            self,
            SourceType::Variable(_)
                | SourceType::Array(SourceArray {
                    element: SourceElement::Variable(_),
                    ..
                })
        )
    }

    /// Whether the type is a type variable. An expression has only one of a capture.
    pub(crate) fn is_type_variable(self) -> bool {
        matches!(self, SourceType::Variable(_))
    }

    /// Whether the members of a value of the type are those of its bounds or parts.
    pub(crate) fn has_members_of_bounds(self) -> bool {
        self.is_type_variable() || matches!(self, SourceType::Intersection(_))
    }

    /// The class or interface that the type itself names, which is not the bound of a type
    /// variable.
    pub(crate) fn own_class(self) -> Option<ClassUse> {
        match self {
            SourceType::Class(class, arguments) => Some(ClassUse { class, arguments }),
            _ => None,
        }
    }

    pub(crate) fn as_primitive(self) -> Option<PrimitiveType> {
        match self {
            SourceType::Primitive(ty) => Some(ty),
            SourceType::Void
            | SourceType::Class(_, _)
            | SourceType::Intersection(_)
            | SourceType::Array(_)
            | SourceType::Variable(_)
            | SourceType::Unknown(_)
            | SourceType::Null => None,
        }
    }

    pub(crate) fn as_array(self) -> Option<SourceArray> {
        match self {
            SourceType::Array(array) => Some(array),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _)
            | SourceType::Variable(_)
            | SourceType::Unknown(_)
            | SourceType::Intersection(_) => None,
        }
    }

    pub(crate) fn is_void(self) -> bool {
        self == SourceType::Void
    }

    pub(crate) fn primitive(self) -> PrimitiveType {
        self.as_primitive()
            .expect("reference type used as a primitive")
    }

    pub(crate) fn is_boolean(self) -> bool {
        self == SourceType::Primitive(PrimitiveType::Boolean)
    }

    pub(crate) fn is_array(self) -> bool {
        self.as_array().is_some()
    }

    pub(crate) fn is_reference(self) -> bool {
        match self {
            SourceType::Class(_, _)
            | SourceType::Intersection(_)
            | SourceType::Variable(_)
            | SourceType::Unknown(_)
            | SourceType::Array(_) => true,
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => false,
        }
    }

    pub(crate) fn is_reference_or_null(self) -> bool {
        self.is_reference() || self == SourceType::Null
    }

    pub(crate) fn is_primitive_or_string(self) -> bool {
        self.as_primitive().is_some() || self == SourceType::string()
    }
}

/// A type whose class and members are known: no type variable, no array of one, and no unknown type.
/// For the value of a type variable it is that of the upper bounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct UpperType(SourceType);

impl UpperType {
    pub(crate) const NULL: Self = Self(SourceType::Null);

    /// `ty`, or nothing if it is or has as array element a type variable or an unknown type.
    #[inline]
    pub(crate) fn of(ty: SourceType) -> Option<Self> {
        let is_open = match ty {
            SourceType::Variable(_) | SourceType::Unknown(_) => true,
            SourceType::Array(array) => matches!(
                array.element,
                SourceElement::Variable(_) | SourceElement::Unknown(_)
            ),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _)
            | SourceType::Intersection(_) => false,
        };
        (!is_open).then_some(Self(ty))
    }

    /// The type `ty` to which a value converts. That to a type variable has rules of its own, which
    /// come first.
    #[inline]
    pub(crate) fn of_target(ty: SourceType) -> Self {
        Self::of(ty).expect("the rules for a type variable come first")
    }

    /// The type of a class without type arguments.
    pub(crate) const fn erased(class: ClassType) -> Self {
        Self(SourceType::erased(class))
    }

    pub(crate) fn object() -> Self {
        Self::erased(ClassType::Object)
    }

    pub(crate) fn ty(self) -> SourceType {
        self.0
    }

    pub(crate) fn arguments(self) -> TypeArguments {
        self.0.arguments()
    }

    pub(crate) fn with_arguments(self, arguments: TypeArguments) -> Self {
        Self(self.0.with_arguments(arguments))
    }

    pub(crate) fn dims(self) -> u8 {
        self.0.dims()
    }

    /// The array of the type with `more` dimensions more.
    pub(crate) fn array(self, more: u8) -> Result<Self, Unknown> {
        self.0.array(more).map(Self)
    }

    /// The type of the components, if the type is an array.
    pub(crate) fn component_type(self) -> Option<Self> {
        Some(Self(self.0.as_array()?.component_type()))
    }

    pub(crate) fn as_primitive(self) -> Option<PrimitiveType> {
        self.0.as_primitive()
    }

    pub(crate) fn is_array(self) -> bool {
        self.0.is_array()
    }

    pub(crate) fn is_string(self) -> bool {
        self.0 == SourceType::string()
    }

    /// The intersection type that this type is or has as array element, and the dimensions of the
    /// array.
    #[inline]
    pub(crate) fn intersection(self) -> Option<(IntersectionId, u8)> {
        match self.0 {
            SourceType::Intersection(id) => Some((id, 0)),
            SourceType::Array(SourceArray {
                element: SourceElement::Intersection(id),
                dims,
            }) => Some((id, dims.get())),
            _ => None,
        }
    }

    /// The intersection type that this type is itself.
    pub(crate) fn as_intersection(self) -> Option<IntersectionId> {
        match self.0 {
            SourceType::Intersection(id) => Some(id),
            _ => None,
        }
    }

    /// Whether the members of the type are those of a class or interface.
    pub(crate) fn is_class_or_intersection(self) -> bool {
        matches!(self.0, SourceType::Class(..) | SourceType::Intersection(_))
    }

    /// The class or interface that the type names, with its type arguments.
    pub(crate) fn as_class(self) -> Option<ClassUse> {
        self.0.own_class()
    }
}

impl From<ClassUse> for UpperType {
    fn from(ty: ClassUse) -> Self {
        Self(ty.into())
    }
}

impl From<IntersectionId> for UpperType {
    fn from(id: IntersectionId) -> Self {
        Self(SourceType::Intersection(id))
    }
}

impl From<PrimitiveType> for SourceElement {
    fn from(value: PrimitiveType) -> Self {
        SourceElement::Primitive(value)
    }
}

impl From<ClassUse> for SourceElement {
    fn from(value: ClassUse) -> Self {
        SourceElement::Class(value)
    }
}

/// The class without type arguments.
impl From<ClassType> for SourceElement {
    fn from(value: ClassType) -> Self {
        ClassUse::erased(value).into()
    }
}

impl From<ClassUse> for SourceType {
    fn from(ty: ClassUse) -> Self {
        SourceType::Class(ty.class, ty.arguments)
    }
}

impl From<PrimitiveType> for SourceType {
    fn from(value: PrimitiveType) -> Self {
        SourceType::Primitive(value)
    }
}

/// Why there is no answer. If there are several reasons, the first one in this order counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unknown {
    /// The class files do not fit each other, because they come from different versions. A missing
    /// class file would not change this, so it counts first.
    Mismatch,
    /// A class file is missing or damaged.
    ClassFile,
    /// The question is beyond a limit of the compiler.
    Limit,
    /// The lower bound of a type variable can change the answer.
    LowerBound,
    /// Type arguments leave the answer open. This also stands for each reason without a name.
    TypeArguments,
}

/// Whether something holds, or why this is not known.
pub(crate) type Certain = Result<bool, Unknown>;

/// `answer` if it `is_known`, where nothing else has the reason.
pub(crate) fn known_if(is_known: bool, answer: bool) -> Certain {
    is_known.then_some(answer).ok_or(Unknown::TypeArguments)
}

/// Take one from the work that is `left`.
pub(crate) fn take_work(left: &mut usize) -> Result<(), Unknown> {
    *left = left.checked_sub(1).ok_or(Unknown::Limit)?;
    Ok(())
}

/// Whether all parts hold, where a part without an answer matters only if no part fails.
pub(crate) fn all_hold(answers: impl IntoIterator<Item = Certain>) -> Certain {
    let mut known = Ok(true);
    for answer in answers {
        match (answer, known) {
            (Ok(true), _) => {}
            (Ok(false), _) => return answer,
            (Err(reason), Err(other)) => known = Err(reason.min(other)),
            (Err(_), Ok(_)) => known = answer,
        }
    }
    known
}

/// Whether one of the parts holds, where a part without an answer matters only if none does.
pub(crate) fn any_holds(answers: impl IntoIterator<Item = Certain>) -> Certain {
    all_hold(answers.into_iter().map(|it| it.map(|it| !it))).map(|it| !it)
}

/// Both values, unless one is not known.
pub(crate) fn both<A, B>(a: Result<A, Unknown>, b: Result<B, Unknown>) -> Result<(A, B), Unknown> {
    match (a, b) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Err(a), Err(b)) => Err(a.min(b)),
        (Err(reason), Ok(_)) | (Ok(_), Err(reason)) => Err(reason),
    }
}

/// Whether the elements of two lists are equal in pairs.
pub(crate) fn all_equal<T>(a: &[T], b: &[T], is_equal: impl Fn(&T, &T) -> Certain) -> Certain {
    if a.len() != b.len() {
        return Ok(false);
    }
    all_hold(a.iter().zip(b).map(|(a, b)| is_equal(a, b)))
}

#[cfg(test)]
mod tests {
    use super::Unknown::{ClassFile, Limit, LowerBound, Mismatch, TypeArguments};
    use super::{Interned, InternedId, all_hold, any_holds, both};

    #[test]
    fn an_answer_that_decides_wins_and_then_the_first_reason() {
        for (a, b, all, any) in [
            (Ok(true), Ok(false), Ok(false), Ok(true)),
            (Ok(true), Err(Limit), Err(Limit), Ok(true)),
            (Ok(false), Err(Limit), Ok(false), Err(Limit)),
            (Err(Mismatch), Err(ClassFile), Err(Mismatch), Err(Mismatch)),
            (Err(ClassFile), Err(Limit), Err(ClassFile), Err(ClassFile)),
            (Err(Limit), Err(LowerBound), Err(Limit), Err(Limit)),
            (
                Err(LowerBound),
                Err(TypeArguments),
                Err(LowerBound),
                Err(LowerBound),
            ),
        ] {
            for answers in [[a, b], [b, a]] {
                assert_eq!(
                    (all_hold(answers), any_holds(answers)),
                    (all, any),
                    "{answers:?}"
                );
            }
        }
        assert_eq!((all_hold([]), any_holds([])), (Ok(true), Ok(false)));
        for (a, b, expected) in [
            (Ok(1), Ok(2), Ok((1, 2))),
            (Ok(1), Err(Limit), Err(Limit)),
            (Err(Limit), Ok(2), Err(Limit)),
            (Err(Mismatch), Err(ClassFile), Err(Mismatch)),
            (Err(ClassFile), Err(Mismatch), Err(Mismatch)),
        ] {
            assert_eq!(both(a, b), expected);
        }
    }

    #[test]
    fn equal_values_have_one_identifier_also_in_a_full_table() {
        let mut table = Interned::<_, 2>::default();
        let ids: Vec<_> = (0..=65_535).map(|it| table.add(it)).collect();
        assert!(ids.iter().all(Option::is_some));
        assert_eq!(table.add(65_536), None);
        assert_eq!(table.add(7), ids[7]);
        assert_eq!(*table.get(ids[7].unwrap()), 7);
        assert_ne!(ids[7], ids[8]);
        assert!(InternedId::<3>::new((1 << 24) - 1).is_some());
        assert!(InternedId::<3>::new(1 << 24).is_none());
    }
}
