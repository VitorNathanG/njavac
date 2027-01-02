//! The classes of one compilation.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

use super::{ArrayElement, InducedClass, Type, erased_type};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, Access, Body,
    ClassFileRecord, GenericType, Hierarchy, InducedPart, InducedTypes, InnerClassRecord, Library,
    LibraryError, MemberClass, NestedClass, Nesting, Origin, SeenSupertype, SourceClasses,
    Supertype, TypeParameter, UsedClasses, View,
};
use crate::source_type::{
    Capture, CaptureId, ClassId, ClassType, ClassUse, Intersection, IntersectionId,
    JAVA_LANG_STRING, LevelArguments, SourceType, TypeArgument, TypeArguments, TypeTable, Unknown,
    UpperType,
};

/// The classes of one compilation: those declared in source, in the order of the
/// program, and those it uses from the library.
#[derive(Debug)]
pub struct ClassTable<'l> {
    types: TypeTable,
    /// The source classes by the indices of their identifiers.
    entries: Vec<ClassEntry>,
    /// The packages of the source units, and those that contain them.
    packages: FxHashMap<String, PackageKind>,
    library: UsedClasses<'l>,
    /// The class `Object` alone.
    object: OnceCell<Hierarchy>,
    /// The class or interface that an intersection type induces in a package.
    induced: RefCell<FxHashMap<(IntersectionId, String), Arc<InducedClass>>>,
}

#[derive(Debug)]
struct ClassEntry {
    /// The name with the package and the enclosing classes, as in source.
    source_name: String,
    /// Those of the class file.
    flags: u16,
    place: DeclarationPlace,
    /// Whether the declaration is static, explicitly or implicitly.
    is_static: bool,
    /// The nested classes among those that enclose it, each after its own enclosing one, the
    /// class itself if it is nested, and its member classes.
    inner_classes: Vec<InnerClassRecord>,
    /// Nothing as long as the class is not resolved, and for one without clauses.
    parents: OnceCell<Parents>,
    /// The declarations, made when they are first needed.
    record: OnceCell<Arc<ClassFileRecord>>,
    hierarchy: OnceCell<Hierarchy>,
    /// The innermost anonymous class among the class itself and those around it whose superclass
    /// the qualifier of its creation decides (JLS 25 §15.9.1).
    group: Option<ClassId>,
    /// Whether the search for the supertypes of the group that the class names has begun.
    is_group_begun: Cell<bool>,
}

/// Where a class is declared.
#[derive(Clone, Copy, Debug)]
enum DeclarationPlace {
    TopLevel,
    /// Directly in the body of the class.
    Member(ClassId),
    /// In a member of the class, for a local or anonymous class.
    Local(ClassId, LocalScope),
}

/// The place of a local or anonymous class in a member of a class.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LocalScope {
    /// The next local class outwards that is in scope there in the same member.
    pub(crate) previous: Option<ClassId>,
    pub(crate) context: CodeContext,
}

impl DeclarationPlace {
    /// The class whose body declares the class.
    fn outer(self) -> Option<ClassId> {
        match self {
            Self::TopLevel => None,
            Self::Member(outer) | Self::Local(outer, _) => Some(outer),
        }
    }
}

/// Which instance of a class code in its body has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CodeContext {
    Instance,
    /// One whose constructor call has not returned (JLS 25 §8.8.7).
    EarlyConstruction,
    /// None (JLS 25 §8.1.3).
    Static,
}

impl CodeContext {
    /// The context of code in a member that is no constructor.
    pub(crate) fn of_member(is_static: bool) -> Self {
        if is_static {
            Self::Static
        } else {
            Self::Instance
        }
    }

    /// Where the code is, if it cannot use the instance.
    pub(crate) fn problem(self) -> Option<&'static str> {
        match self {
            Self::Instance => None,
            Self::EarlyConstruction => Some("before the constructor call returns"),
            Self::Static => Some("from a static context"),
        }
    }
}

/// A class whose body contains some code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SurroundingClass {
    pub(crate) class: ClassId,
    /// Which instance of the class the code has. It is `Static` for each class around a `static`
    /// member, a `static` class or an interface that contains the code.
    pub(crate) context: CodeContext,
    /// Whether a `static` method or initializer of the class contains the code. A `static` member
    /// class is none.
    pub(crate) is_in_static_member: bool,
    /// The innermost local class that this member declares and that is in scope in the code.
    pub(crate) local_class: Option<ClassId>,
}

impl SurroundingClass {
    /// The class `class` for code in its body, before any local class in the same member.
    pub(crate) fn new(class: ClassId, context: CodeContext) -> Self {
        Self {
            class,
            context,
            is_in_static_member: context == CodeContext::Static,
            local_class: None,
        }
    }
}

/// The direct supertypes of a source class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Parents {
    pub(crate) superclass: ClassType,
    /// The direct superinterfaces in textual order.
    pub(crate) interfaces: Vec<ClassType>,
}

impl Parents {
    /// Those of a class without clauses.
    pub(crate) const NONE: Self = Self {
        superclass: ClassType::Object,
        interfaces: Vec::new(),
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PackageKind {
    Declared,
    /// Only packages below it are declared.
    Enclosing,
}

/// The binary name with slashes of the class or package `name` in `package`.
pub fn join_package(package: &str, name: &str) -> String {
    if package.is_empty() {
        name.to_owned()
    } else {
        format!("{package}/{name}")
    }
}

#[cfg(test)]
impl Default for ClassTable<'static> {
    /// A table with the standard library of the tests.
    fn default() -> Self {
        Self::new(crate::test_library::standard())
    }
}

/// Why a class cannot be added to a [`ClassTable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassTableError {
    Full,
    Duplicate,
    /// A source package has the name of the class (JLS 25 §7.1).
    Package,
}

impl<'l> ClassTable<'l> {
    pub fn new(library: &'l Library) -> Self {
        Self {
            types: TypeTable::default(),
            entries: Vec::new(),
            packages: FxHashMap::default(),
            library: UsedClasses::new(library),
            object: OnceCell::new(),
            induced: RefCell::default(),
        }
    }

    pub(crate) fn types(&self) -> &TypeTable {
        &self.types
    }

    pub(crate) fn library(&self) -> &UsedClasses<'l> {
        &self.library
    }

    /// The type of the class and the members that a value of the type `ty` has.
    #[inline]
    pub(crate) fn upper(&self, ty: SourceType) -> UpperType {
        UpperType::of(ty).unwrap_or_else(|| self.types.upper_type(ty))
    }

    pub(crate) fn intersection(&self, id: IntersectionId) -> Arc<Intersection> {
        self.types.intersection(id)
    }

    /// The identifier of an intersection type, which is the same for equal ones.
    pub(crate) fn add_intersection(
        &self,
        intersection: Intersection,
    ) -> Result<IntersectionId, LibraryError> {
        let id = self.types.add_intersection(intersection);
        id.ok_or_else(|| {
            let reason = "the program uses too many intersection types";
            self.library.library().error(reason.to_owned())
        })
    }

    /// The class or interface that the intersection type induces in `package` (JLS 25 §4.9). It has
    /// the parts as its direct supertypes and declares nothing. No name finds it. `is_subtype`
    /// tells whether it is known that one erased type is a subtype of another one, and `erasure_of`
    /// the erasure of the type variable of a capture if it is known.
    pub(crate) fn induced_class(
        &self,
        id: IntersectionId,
        package: &str,
        is_subtype: &dyn Fn(SourceType, SourceType) -> bool,
        erasure_of: &dyn Fn(SourceType) -> Option<SourceType>,
    ) -> Result<Arc<InducedClass>, LibraryError> {
        let key = (id, package.to_owned());
        if let Some(known) = self.induced.borrow().get(&key) {
            return Ok(Arc::clone(known));
        }
        let intersection = self.intersection(id);
        let parts = intersection.parts().map(|it| self.induced_part(it));
        let parts = parts.collect::<Result<Vec<_>, _>>()?;
        // No class has such a name (JVMS 25 §4.2.2).
        let name = join_package(package, ";");
        let class = self.types.add_unnamed_class(&name);
        let induced = InducedTypes::of(class, &parts, &self.types, is_subtype, erasure_of);
        let parameters = induced.parameters.iter().map(|(name, erased)| {
            let bound = erased_type(self, erased.erasure(self));
            TypeParameter {
                name: Arc::clone(name),
                bounds: vec![GenericType::of_erased(&bound)],
            }
        });
        let name_of = |part: &ClassUse| part.class.internal_name(self).to_owned();
        let is_interface = intersection.class.class == ClassType::Object;
        let record = ClassFileRecord::declared(
            Origin::Induced,
            name.clone(),
            if is_interface { ACC_INTERFACE } else { 0 },
            name_of(&intersection.class),
            intersection.interfaces.iter().map(name_of).collect(),
            Nesting {
                top_level: name,
                inner_classes: Vec::new(),
            },
        );
        record.set_members(Vec::new(), Vec::new());
        let record = Arc::new(record.with_parameters(parameters.collect()));
        let library = self.library.library();
        let types = self.with_sources(|it| library.supertypes_of_induced(&record, it, &induced))?;
        self.library
            .add_unnamed(class, record, Hierarchy::new(types))?;
        let class = Arc::new(InducedClass {
            class: ClassType::Library(class),
            captured: induced.captured,
            hidden: induced.hidden,
        });
        self.induced.borrow_mut().insert(key, Arc::clone(&class));
        Ok(class)
    }

    /// The type in which an expression of the intersection type selects members: `induced`, the
    /// class that it induces, with the type variables of a new capture of each part, and those of
    /// other captures that are type arguments of the parts.
    pub(crate) fn induced_type(
        &self,
        id: IntersectionId,
        induced: &InducedClass,
    ) -> Result<ClassUse, LibraryError> {
        if induced.captured.is_empty() {
            // The class has no type parameters, but those of its supertypes can lack a type.
            return Ok(ClassUse {
                class: induced.class,
                arguments: TypeArguments::Given(induced.hidden),
            });
        }
        let capture = |part| {
            Ok(self
                .induced_part(part)?
                .types(&self.types, self.new_capture(part)))
        };
        let intersection = self.intersection(id);
        let types = intersection.parts().map(capture);
        let types = types.collect::<Result<Vec<_>, LibraryError>>()?;
        let captured = induced.captured.iter();
        let arguments = captured.map(|it| types[it.part].at(it.position));
        let level = LevelArguments {
            name_length: induced.class.internal_name(self).len(),
            arguments: arguments.map(TypeArgument::Exact).collect(),
        };
        Ok(ClassUse {
            class: induced.class,
            arguments: self.types.type_arguments(vec![level]),
        })
    }

    fn induced_part(&self, part: ClassUse) -> Result<InducedPart<'_>, LibraryError> {
        Ok(InducedPart {
            class: &self.supertypes(part.class)?[0],
            view: self.own_view(part)?,
            arguments: part.arguments,
        })
    }

    /// The identity of the capture of `ty`, a type in which an expression selects members. Without
    /// known type arguments it has no type variables, and any identity will do.
    pub(crate) fn new_capture(&self, ty: ClassUse) -> CaptureId {
        let TypeArguments::Known(arguments) = ty.arguments else {
            return CaptureId::Selection(self.types.next_capture());
        };
        let id = CaptureId::Selection(self.types.take_capture_number());
        self.types.record_capture(Capture {
            id,
            class: ty.class,
            arguments,
        });
        id
    }

    /// Remember that an expression has the type `ty`, which is captured also if nothing is selected
    /// on the value (JLS 25 §6.5.6.1, §15.11.1, §15.12.3).
    #[inline]
    pub(crate) fn record_value(&self, ty: SourceType) {
        match ty {
            SourceType::Class(class, TypeArguments::Known(arguments)) => {
                self.types.record_value(class, arguments);
            }
            SourceType::Class(_, TypeArguments::Given(hidden) | TypeArguments::Perhaps(hidden)) => {
                self.types.record_hidden(hidden);
            }
            _ => {}
        }
    }

    /// Whether a type of `class` can be raw or have type arguments (JLS 25 §4.8). Its supertypes
    /// are not needed.
    pub(crate) fn has_raw_type(&self, class: ClassType) -> Result<bool, LibraryError> {
        Ok(self.own_view(ClassUse::erased(class))? != View::NotRaw)
    }

    /// How the type `ty` sees its own class. The supertypes are not needed.
    pub(crate) fn own_view(&self, ty: ClassUse) -> Result<View, LibraryError> {
        Ok(match ty.arguments {
            TypeArguments::Given(_) | TypeArguments::Known(_) => View::NotRaw,
            TypeArguments::Perhaps(_) => View::Undecided(Unknown::TypeArguments),
            TypeArguments::None => {
                let library = self.library.library();
                let class = self.nested_class(ty.class)?;
                self.with_sources(|it| library.view_without_arguments(class, it))?
            }
        })
    }

    /// Whether each type with type arguments in `ty`, which a class file names, has as many as its
    /// class and the enclosing instances of it have type parameters. Missing classes count
    /// as fitting.
    pub(crate) fn has_fitting_arguments(&self, ty: &GenericType) -> Result<bool, LibraryError> {
        let library = self.library.library();
        self.with_sources(|it| library.has_fitting_arguments(ty, it))
    }

    /// Whether an inner class is a member of a class with type parameters, directly or through
    /// other inner classes.
    pub(crate) fn is_in_generic_class(&self, class: ClassType) -> Result<bool, LibraryError> {
        let library = self.library.library();
        let class = self.nested_class(class)?;
        self.with_sources(|it| library.is_in_generic_class(class, it))
    }

    /// How the type `ty` sees the one at `position` of the hierarchy of its class (JLS 25 §4.8,
    /// §4.10.2), and the types that it then gives the type parameters.
    pub(crate) fn seen(
        &self,
        ty: ClassUse,
        position: usize,
    ) -> Result<(View, &SeenSupertype), LibraryError> {
        let hierarchy = self.hierarchy(ty.class)?;
        let raw = || hierarchy.seen(&self.types, false, position);
        let with_arguments = || hierarchy.seen(&self.types, true, position);
        Ok(match ty.arguments {
            TypeArguments::None => (raw().view, raw()),
            TypeArguments::Given(_) | TypeArguments::Known(_) => {
                (with_arguments().view, with_arguments())
            }
            TypeArguments::Perhaps(_) => (raw().view.merge(with_arguments().view), raw()),
        })
    }

    /// The class itself and then each of its supertypes once, of which `Object` is the last one.
    pub(crate) fn supertypes(&self, class: ClassType) -> Result<&[Supertype], LibraryError> {
        Ok(&self.hierarchy(class)?.types)
    }

    /// What `search` gives for the source classes.
    fn with_sources<T>(&self, search: impl FnOnce(SourceClasses<'_>) -> T) -> T {
        let record_of = |name: &str| {
            let class = self.find(name)?;
            Some(Arc::clone(self.source_record(class)))
        };
        self.with_records(&record_of, search)
    }

    /// What `search` gives for the source classes with the records that `record_of` gives.
    pub(crate) fn with_records<T>(
        &self,
        record_of: &dyn Fn(&str) -> Option<Arc<ClassFileRecord>>,
        search: impl FnOnce(SourceClasses<'_>) -> T,
    ) -> T {
        search(SourceClasses {
            table: &self.types,
            record_of,
            nested: &|name| Some(self.nested_source_class(self.find(name)?)),
        })
    }

    /// The nesting and the type parameters of a class. Those of a source class are known before
    /// its supertypes.
    fn nested_class(&self, class: ClassType) -> Result<NestedClass<'_>, LibraryError> {
        Ok(match class {
            ClassType::Source(class) => self.nested_source_class(class),
            ClassType::Library(_) => self.record(class)?.into(),
            // Their class files need not be read.
            ClassType::Object | ClassType::String => NestedClass {
                name: class.internal_name(self),
                parameters: &[],
                enclosing_instance: None,
            },
        })
    }

    fn nested_source_class(&self, class: ClassId) -> NestedClass<'_> {
        // A local or anonymous class is no member of the class around it.
        let outer = self.instance_outer(class);
        let outer = outer.filter(|_| self.local_scope(class).is_none());
        NestedClass {
            name: self.internal_name(class),
            // No class of the source can declare some.
            parameters: &[],
            enclosing_instance: outer.map(|it| self.internal_name(it)),
        }
    }

    /// Whether the class itself has type parameters.
    pub(crate) fn is_generic(&self, class: ClassType) -> Result<bool, LibraryError> {
        Ok(!self.nested_class(class)?.parameters.is_empty())
    }

    /// The class with its supertypes, as `supertypes` gives them.
    pub(crate) fn hierarchy(&self, class: ClassType) -> Result<&Hierarchy, LibraryError> {
        match class {
            ClassType::Library(class) => self.with_sources(|it| self.library.hierarchy(class, it)),
            ClassType::String => {
                let class = self.library.require(&self.types, JAVA_LANG_STRING)?;
                self.with_sources(|it| self.library.hierarchy(class, it))
            }
            ClassType::Source(class) => {
                let entry = &self.entries[class.index()];
                if let Some(known) = entry.hierarchy.get() {
                    return Ok(known);
                }
                self.assert_begun(class);
                let library = self.library.library();
                let record = self.source_record(class);
                let found = self.with_sources(|it| library.supertypes(record, it))?;
                Ok(entry.hierarchy.get_or_init(|| Hierarchy::new(found)))
            }
            ClassType::Object => {
                if let Some(known) = self.object.get() {
                    return Ok(known);
                }
                let library = self.library.library();
                let object = library.object()?;
                let found = self.with_sources(|it| library.supertypes(object, it))?;
                Ok(self.object.get_or_init(|| Hierarchy::new(found)))
            }
        }
    }

    /// The declarations of a class.
    pub(crate) fn record(&self, class: ClassType) -> Result<&ClassFileRecord, LibraryError> {
        let library = &self.library;
        Ok(match class {
            ClassType::Library(class) => library.record(class),
            ClassType::String => library.record(library.require(&self.types, JAVA_LANG_STRING)?),
            ClassType::Source(class) => {
                self.assert_begun(class);
                self.source_record(class)
            }
            ClassType::Object => library.library().object()?,
        })
    }

    /// The class with a binary name that a class file or a record has.
    pub(crate) fn class_type(&self, name: &str) -> Result<ClassType, LibraryError> {
        let class = self.types.class_named(name);
        self.read(class)?;
        Ok(class)
    }

    /// Read the class `class` if it is one of the library, whose absence is then an error. `Object`
    /// and `String` are read at their first use.
    pub(crate) fn read(&self, class: ClassType) -> Result<(), LibraryError> {
        match class {
            ClassType::Library(id) => self.library.read(&self.types, id),
            ClassType::Source(_) | ClassType::Object | ClassType::String => Ok(()),
        }
    }

    /// The direct supertypes, which are those of a class without clauses until they are set.
    pub(crate) fn parents(&self, class: ClassId) -> &Parents {
        static NONE: Parents = Parents::NONE;
        self.assert_begun(class);
        let parents = self.entries[class.index()].parents.get();
        parents.unwrap_or(&NONE)
    }

    pub(crate) fn superclass(&self, class: ClassId) -> ClassType {
        self.parents(class).superclass
    }

    /// The type of `class` in its own body, and that of the creation of an anonymous class. Its
    /// type arguments are the type parameters of the class and of its enclosing instances, up to a
    /// class that is no member of another one (JLS 25 §4.8, §15.8.3). No class of the source can
    /// declare some.
    pub(crate) fn type_in_body(&self, class: ClassId) -> ClassUse {
        ClassUse::erased(ClassType::Source(class))
    }

    /// The type with which `class` names its direct superclass or superinterface `supertype`, or
    /// `Object` without a clause (JLS 25 §8.1.4, §8.1.5, §15.9.5). No clause can have type
    /// arguments.
    pub(crate) fn declared_supertype(&self, class: ClassId, supertype: ClassType) -> ClassUse {
        let parents = self.parents(class);
        assert!(
            parents.superclass == supertype || parents.interfaces.contains(&supertype),
            "the class has the direct supertype"
        );
        ClassUse::erased(supertype)
    }

    /// Set the direct supertypes of a class whose supertypes nobody has asked for.
    pub(crate) fn set_parents(&self, class: ClassId, parents: Parents) {
        let entry = &self.entries[class.index()];
        assert!(
            entry.record.get().is_none(),
            "the supertypes are used already"
        );
        let parents = entry.parents.set(parents);
        parents.expect("the supertypes are set once");
    }

    pub(crate) fn source_record(&self, class: ClassId) -> &Arc<ClassFileRecord> {
        let entry = &self.entries[class.index()];
        entry.record.get_or_init(|| {
            let name_of = |class: &ClassType| class.internal_name(self).to_owned();
            let parents = self.parents(class);
            Arc::new(ClassFileRecord::declared(
                Origin::Source(class),
                self.internal_name(class).to_owned(),
                entry.flags,
                name_of(&parents.superclass),
                parents.interfaces.iter().map(name_of).collect(),
                self.nesting(class),
            ))
        })
    }

    /// The top-level class of `class`, and the entries for the member and local classes in it.
    pub(crate) fn nesting(&self, class: ClassId) -> Nesting {
        Nesting {
            top_level: self.internal_name(self.outermost(class)).to_owned(),
            inner_classes: self.entries[class.index()].inner_classes.clone(),
        }
    }

    /// Whether the class has a supertype other than `Object`.
    pub(crate) fn has_supertypes(&self, class: ClassId) -> bool {
        *self.parents(class) != Parents::NONE
    }

    /// Record that the qualifier of its creation decides the superclass of the anonymous class
    /// `class`, which is the last one that was declared.
    pub(crate) fn set_group(&mut self, class: ClassId) {
        self.entries[class.index()].group = Some(class);
    }

    /// The innermost anonymous class among `class` and those around it whose superclass the
    /// qualifier of its creation decides.
    pub(crate) fn group(&self, class: ClassId) -> Option<ClassId> {
        self.entries[class.index()].group
    }

    /// Begin the search for the supertypes of the classes whose group is `class`.
    pub(crate) fn begin_group(&self, class: ClassId) {
        self.entries[class.index()].is_group_begun.set(true);
    }

    /// The analysis must have reached the expression that decides the supertypes of `class`.
    /// Nothing before it can name the class.
    fn assert_begun(&self, class: ClassId) {
        let group = self.group(class);
        let is_begun = group.is_none_or(|it| self.entries[it.index()].is_group_begun.get());
        assert!(is_begun, "the supertypes are not decided yet");
    }

    /// Declare a named package, whose name has slashes. Return the class that has the
    /// name of the package or of one that contains it, if there is one (JLS 25 §7.1).
    pub fn declare_package(&mut self, package: &str) -> Result<(), ClassId> {
        for (end, _) in package.match_indices('/') {
            let enclosing = &package[..end];
            self.check_package_name(enclosing)?;
            self.packages
                .entry(enclosing.to_owned())
                .or_insert(PackageKind::Enclosing);
        }
        self.check_package_name(package)?;
        self.packages
            .insert(package.to_owned(), PackageKind::Declared);
        Ok(())
    }

    /// A class of the unnamed package can have the name of a package.
    fn check_package_name(&self, package: &str) -> Result<(), ClassId> {
        match self.find_top_level(package) {
            Some(class) if package.contains('/') => Err(class),
            _ => Ok(()),
        }
    }

    /// Whether a source unit declares `package`, whose name has slashes.
    pub fn is_source_package(&self, package: &str) -> bool {
        self.packages.get(package) == Some(&PackageKind::Declared)
    }

    /// Declare a top-level class of `package`, whose name has slashes and can be empty.
    /// `flags` are those of the declaration.
    pub fn declare(
        &mut self,
        package: &str,
        name: &str,
        flags: u16,
    ) -> Result<ClassId, ClassTableError> {
        let name = join_package(package, name);
        if !package.is_empty() && self.packages.contains_key(&name) {
            return Err(ClassTableError::Package);
        }
        let source_name = name.replace('/', ".");
        self.add(&name, source_name, flags, false)
    }

    /// Declare a member class of `outer`. `flags` are those of the declaration.
    pub fn declare_member(
        &mut self,
        outer: ClassId,
        simple_name: &str,
        flags: u16,
    ) -> Result<ClassId, ClassTableError> {
        if self.is_enclosing_name(outer, simple_name) {
            return Err(ClassTableError::Duplicate);
        }
        let outer_name = self.internal_name(outer).to_owned();
        let name = format!("{outer_name}${simple_name}");
        let source_name = format!("{}.{simple_name}", self.entries[outer.index()].source_name);
        let entry = InnerClassRecord {
            class: name,
            outer: Some(outer_name),
            name: Some(simple_name.to_owned()),
            flags,
        };
        let class = self.add_nested(DeclarationPlace::Member(outer), source_name, entry.clone())?;
        self.entries[outer.index()].inner_classes.push(entry);
        Ok(class)
    }

    /// Declare a local class in a member of `outer`. `flags` are those of the declaration, and
    /// `taken` are the binary names of other classes of the source, which can be declared later.
    /// An anonymous class has no simple name.
    pub(crate) fn declare_local(
        &mut self,
        outer: ClassId,
        simple_name: Option<&str>,
        source_name: &str,
        flags: u16,
        scope: LocalScope,
        taken: &FxHashSet<String>,
    ) -> Result<ClassId, ClassTableError> {
        if simple_name.is_some_and(|name| {
            self.is_enclosing_name(outer, name) || self.find_local(scope.previous, name).is_some()
        }) {
            return Err(ClassTableError::Duplicate);
        }
        let outer_name = self.internal_name(outer);
        let suffix = simple_name.unwrap_or_default();
        // JLS 25 §13.1 leaves the number open.
        let mut names = (1..).map(|number: u32| format!("{outer_name}${number}{suffix}"));
        let name = names.find(|it| self.find(it).is_none() && !taken.contains(it));
        let entry = InnerClassRecord {
            class: name.expect("there are more numbers than classes"),
            outer: None,
            name: simple_name.map(str::to_owned),
            flags,
        };
        let place = DeclarationPlace::Local(outer, scope);
        self.add_nested(place, source_name.to_owned(), entry)
    }

    /// Whether `outer` or a class that encloses it has the name `simple_name` (JLS 25 §8.1).
    fn is_enclosing_name(&self, outer: ClassId, simple_name: &str) -> bool {
        let mut enclosing = std::iter::successors(Some(outer), |&class| self.outer(class));
        enclosing.any(|class| self.simple_name(class) == simple_name)
    }

    /// Add the class of `entry`, whose flags are those of the declaration.
    fn add_nested(
        &mut self,
        place: DeclarationPlace,
        source_name: String,
        entry: InnerClassRecord,
    ) -> Result<ClassId, ClassTableError> {
        let flags = entry.flags;
        let mut inner_classes = Vec::new();
        let mut group = None;
        if let Some(outer) = place.outer() {
            group = self.group(outer);
            if let Some((position, _)) = self.own_inner_class(outer) {
                let outer_classes = &self.entries[outer.index()].inner_classes;
                inner_classes.extend_from_slice(&outer_classes[..=position]);
            }
        }
        // The class file has no other access, and no flag for a static class (JVMS 25 §4.1).
        let access = if flags & (ACC_PUBLIC | ACC_PROTECTED) != 0 {
            ACC_PUBLIC
        } else {
            0
        };
        let access_flags = ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE | ACC_STATIC;
        let is_in_local = match place {
            DeclarationPlace::Local(..) => true,
            DeclarationPlace::TopLevel => false,
            DeclarationPlace::Member(outer) => self.types.is_in_local(outer),
        };
        let flags_of_file = flags & !access_flags | access;
        let class = self.add(&entry.class, source_name, flags_of_file, is_in_local)?;
        inner_classes.push(entry);
        let own = &mut self.entries[class.index()];
        own.place = place;
        own.is_static = flags & ACC_STATIC != 0;
        own.group = group;
        own.inner_classes = inner_classes;
        Ok(class)
    }

    fn add(
        &mut self,
        name: &str,
        source_name: String,
        flags: u16,
        is_in_local: bool,
    ) -> Result<ClassId, ClassTableError> {
        if self.entries.len() > usize::from(u16::MAX) {
            return Err(ClassTableError::Full);
        }
        if self.find(name).is_some() {
            return Err(ClassTableError::Duplicate);
        }
        let id = self.types.add_source_class(name, is_in_local);
        self.entries.push(ClassEntry {
            source_name,
            flags,
            place: DeclarationPlace::TopLevel,
            is_static: false,
            inner_classes: Vec::new(),
            parents: OnceCell::new(),
            record: OnceCell::new(),
            hierarchy: OnceCell::new(),
            group: None,
            is_group_begun: Cell::new(false),
        });
        Ok(id)
    }

    /// The source class with the binary name `name`, which has slashes.
    pub fn find(&self, name: &str) -> Option<ClassId> {
        self.types.source_class(name)
    }

    /// The top-level source class with the binary name `name`, which has slashes.
    fn find_top_level(&self, name: &str) -> Option<ClassId> {
        self.find(name).filter(|&class| self.outer(class).is_none())
    }

    /// The top-level source class `name` of `package`, whose name has slashes.
    pub fn find_in(&self, package: &str, name: &str) -> Option<ClassId> {
        if package.is_empty() {
            self.find_top_level(name)
        } else {
            self.find_top_level(&join_package(package, name))
        }
    }

    /// The class at `position` of the program, whose classes are declared in its order.
    pub(crate) fn at(&self, position: usize) -> ClassId {
        self.types.source_class_at(position)
    }

    /// The class whose body declares `class`, if it is a nested class.
    pub(crate) fn outer(&self, class: ClassId) -> Option<ClassId> {
        self.entries[class.index()].place.outer()
    }

    /// Whether the declaration of `class` is static, explicitly or implicitly.
    pub(crate) fn is_static(&self, class: ClassId) -> bool {
        self.entries[class.index()].is_static
    }

    /// The class of the immediately enclosing instance of `class`, if `class` is an inner
    /// class (JLS 25 §8.1.3).
    pub(crate) fn instance_outer(&self, class: ClassId) -> Option<ClassId> {
        let own = SurroundingClass::new(class, CodeContext::Instance);
        let outer = self
            .around(own)
            .skip(1)
            .find(|it| it.context == CodeContext::Instance);
        outer.map(|it| it.class)
    }

    /// The classes whose bodies contain some code, from `innermost` outwards.
    pub(crate) fn around(
        &self,
        innermost: SurroundingClass,
    ) -> impl Iterator<Item = SurroundingClass> {
        std::iter::successors(Some(innermost), |inner| self.next_around(inner))
    }

    /// The next class outwards from `inner`, for the same code.
    pub(crate) fn next_around(&self, inner: &SurroundingClass) -> Option<SurroundingClass> {
        let entry = &self.entries[inner.class.index()];
        let mut outer = match entry.place {
            DeclarationPlace::TopLevel => return None,
            DeclarationPlace::Member(outer) => SurroundingClass::new(outer, CodeContext::Instance),
            DeclarationPlace::Local(outer, scope) => SurroundingClass {
                // A local class is in scope in its own declaration (JLS 25 §6.3).
                local_class: Some(inner.class),
                ..SurroundingClass::new(outer, scope.context)
            },
        };
        if entry.is_static || inner.context == CodeContext::Static {
            outer.context = CodeContext::Static;
        }
        Some(outer)
    }

    /// The class of the immediately enclosing instance of an inner class of the source or of a
    /// class file (JLS 25 §8.1.3).
    pub(crate) fn enclosing_instance(
        &self,
        class: ClassType,
    ) -> Result<Option<ClassType>, LibraryError> {
        if let ClassType::Source(class) = class {
            return Ok(self.instance_outer(class).map(ClassType::Source));
        }
        let outer = self.record(class)?.enclosing_instance();
        outer.map(|it| self.class_type(it)).transpose()
    }

    /// Whether the binary name of `class` and of each inner class around it is that of the
    /// enclosing class, a `$` and a further name (JLS 25 §13.1). A signature can name no other
    /// ones.
    pub(crate) fn has_names_of_outer_classes(
        &self,
        mut class: ClassType,
    ) -> Result<bool, LibraryError> {
        while let Some(outer) = self.enclosing_instance(class)? {
            if !begins_with_class(class.internal_name(self), outer.internal_name(self)) {
                return Ok(false);
            }
            class = outer;
        }
        Ok(true)
    }

    /// The length of the binary name of the class whose instance encloses one of the class `name`,
    /// if that is known and `name` begins with it. The class file of a class that only another one
    /// names can be missing.
    pub(crate) fn outer_length(&self, name: &str) -> Option<usize> {
        let outer = self.enclosing_instance(self.class_type(name).ok()?);
        let outer = outer.ok()??.internal_name(self);
        begins_with_class(name, outer).then_some(outer.len())
    }

    /// The place of `class`, if it is a local or anonymous class.
    pub(crate) fn local_scope(&self, class: ClassId) -> Option<LocalScope> {
        match self.entries[class.index()].place {
            DeclarationPlace::TopLevel | DeclarationPlace::Member(_) => None,
            DeclarationPlace::Local(_, scope) => Some(scope),
        }
    }

    /// The class `name` among `innermost` and the local classes that are in scope before it in
    /// the same member.
    pub(crate) fn find_local(&self, innermost: Option<ClassId>, name: &str) -> Option<ClassId> {
        let previous = |&class: &ClassId| self.local_scope(class)?.previous;
        std::iter::successors(innermost, previous).find(|&it| self.simple_name(it) == name)
    }

    /// The innermost class around `class`, or `class` itself, that is no member class.
    pub(crate) fn unit_of_analysis(&self, mut class: ClassId) -> ClassId {
        while self.local_scope(class).is_none()
            && let Some(outer) = self.outer(class)
        {
            class = outer;
        }
        class
    }

    /// `class`, which is no member class, with its member classes and theirs, each after its
    /// enclosing one.
    pub(crate) fn with_member_classes(&self, class: ClassId) -> impl Iterator<Item = ClassId> {
        let inside = self.classes_inside(class);
        let members = inside.filter(move |&it| self.unit_of_analysis(it) == class);
        std::iter::once(class).chain(members)
    }

    /// The name of `class` without its package and the classes that enclose it.
    pub(crate) fn simple_name(&self, class: ClassId) -> &str {
        let name = &self.entries[class.index()].source_name;
        name.rsplit('.').next().expect("a class has a name")
    }

    /// The top-level class whose body contains `class`, or `class` itself.
    pub(crate) fn outermost(&self, class: ClassId) -> ClassId {
        let mut outermost = class;
        while let Some(outer) = self.outer(outermost) {
            outermost = outer;
        }
        outermost
    }

    /// The classes that the body of `class` contains, each after its enclosing one.
    pub(crate) fn classes_inside(&self, class: ClassId) -> impl Iterator<Item = ClassId> {
        // The program has them directly after the class.
        let following = class.index() + 1..self.entries.len();
        let following = following.map(|position| self.at(position));
        // The next class outside is declared by one before `class`, or by none.
        following
            .take_while(move |&it| self.outer(it).is_some_and(|it| it.index() >= class.index()))
    }

    /// The classes whose bodies contain the body of `class`, each inside the one before it,
    /// and `class` itself. The supertypes of all of them must be known.
    pub(crate) fn bodies(&self, class: ClassId) -> Result<Vec<Body<'_>>, LibraryError> {
        let mut bodies = Vec::with_capacity(1);
        let mut next = Some(class);
        while let Some(class) = next {
            bodies.push(Body {
                name: self.internal_name(class),
                is_interface: self.is_interface(class),
                supertypes: self.supertypes(ClassType::Source(class))?,
            });
            next = self.outer(class);
        }
        bodies.reverse();
        Ok(bodies)
    }

    /// The entry of each nested class of the source, each after the class that encloses it,
    /// and in an order that does not depend on the order of the files.
    pub(crate) fn nested_classes(&self) -> Vec<(&InnerClassRecord, ClassId)> {
        let entries = self.entries.iter().enumerate();
        let nested = entries.filter_map(|(position, entry)| {
            let class = self.at(position);
            let (_, own) = self.own_inner_class(class)?;
            Some((self.outermost(class), (own, entry.place.outer()?)))
        });
        let mut nested: Vec<_> = nested.collect();
        nested.sort_by_key(|(outermost, _)| self.internal_name(*outermost));
        nested.into_iter().map(|(_, own)| own).collect()
    }

    pub(crate) fn has_member_classes(&self, class: ClassId) -> bool {
        let last = self.entries[class.index()].inner_classes.last();
        last.is_some_and(|it| it.class != self.internal_name(class))
    }

    /// The member class `name` that `class` declares. That needs no supertypes of a source class.
    pub(crate) fn declared_member_class(
        &self,
        class: ClassType,
        name: &str,
    ) -> Result<Option<MemberClass<'_>>, LibraryError> {
        match class {
            ClassType::Source(class) => Ok(self.member_class_of_source(class, name)),
            _ => Ok(self.record(class)?.declared_member_class(name)),
        }
    }

    fn member_class_of_source(&self, class: ClassId, name: &str) -> Option<MemberClass<'_>> {
        if !self.has_member_classes(class) {
            return None;
        }
        let member = self.find(&format!("{}${name}", self.internal_name(class)))?;
        // A name can contain `$`, so another class can declare the one with the binary name.
        if self.outer(member) != Some(class) {
            return None;
        }
        self.as_member_class(member)
    }

    /// `class` as a member class, unless it is a top-level, local or anonymous class.
    fn as_member_class(&self, class: ClassId) -> Option<MemberClass<'_>> {
        let (_, own) = self.own_inner_class(class)?;
        let top_level = self.internal_name(self.outermost(class));
        MemberClass::new(own, Origin::Source(class), Some(top_level))
    }

    /// The entry for `class` itself and its position, if it is a nested class.
    fn own_inner_class(&self, class: ClassId) -> Option<(usize, &InnerClassRecord)> {
        self.outer(class)?;
        let mut entries = self.entries[class.index()].inner_classes.iter().enumerate();
        entries.find(|(_, it)| it.class == self.internal_name(class))
    }

    /// Whether code with `access` can use the members of a value of `class` (JLS 25 §6.6.1). The
    /// classes that enclose it need not be accessible, because a subclass of one of them can give
    /// the name (§8.5). The supertypes of a source class are not needed. No code asks for a class
    /// that an intersection type induces.
    pub(crate) fn is_accessible(
        &self,
        class: ClassType,
        access: Access<'_>,
    ) -> Result<bool, LibraryError> {
        let class = match class {
            ClassType::Object | ClassType::String => return Ok(true),
            ClassType::Source(class) => class,
            ClassType::Library(class) => {
                let name = self.types.library_class_name(class);
                return self.library.library().is_accessible(name, access);
            }
        };
        Ok(match self.as_member_class(class) {
            Some(member) => access.permits_member_class(member),
            None => {
                self.access_flags(class) & ACC_PUBLIC != 0 || self.package(class) == access.package
            }
        })
    }

    /// Whether code with `access` can use the class `ty`, or that of the elements of an array.
    pub(crate) fn is_accessible_erasure(
        &self,
        ty: Type,
        access: Access<'_>,
    ) -> Result<bool, LibraryError> {
        let class = match ty {
            Type::Class(class) => class,
            Type::Array(array) => match array.element() {
                ArrayElement::Class(class) => class,
                ArrayElement::Primitive(_) => return Ok(true),
            },
            Type::Void | Type::Null | Type::Primitive(_) => return Ok(true),
        };
        self.is_accessible(class, access)
    }

    /// The binary name with slashes.
    pub fn internal_name(&self, id: ClassId) -> &str {
        self.types.source_class_name(id)
    }

    /// The name with the package, as in source.
    pub fn source_name(&self, id: ClassId) -> String {
        self.entries[id.index()].source_name.clone()
    }

    /// The name of the package with slashes, empty for the unnamed one.
    pub fn package(&self, id: ClassId) -> &str {
        let name = self.internal_name(id);
        name.rsplit_once('/').map_or("", |(package, _)| package)
    }

    /// The flags of the class file.
    pub(crate) fn access_flags(&self, id: ClassId) -> u16 {
        self.entries[id.index()].flags
    }

    pub(crate) fn is_final(&self, id: ClassId) -> bool {
        self.entries[id.index()].flags & ACC_FINAL != 0
    }

    pub(crate) fn is_interface(&self, id: ClassId) -> bool {
        self.entries[id.index()].flags & ACC_INTERFACE != 0
    }
}

/// Whether the binary name `name` is that of the class `outer`, a `$` and a further name.
fn begins_with_class(name: &str, outer: &str) -> bool {
    let rest = name.strip_prefix(outer).and_then(|it| it.strip_prefix('$'));
    rest.is_some_and(|it| !it.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_type::Hidden;
    use crate::test_library::class_files::class_path;

    #[test]
    fn only_an_inner_member_class_names_the_class_around_it() {
        let mut classes = ClassTable::default();
        let outer = classes.declare("p", "Outer", ACC_PUBLIC).unwrap();
        classes.declare_member(outer, "In", 0).unwrap();
        classes.declare_member(outer, "Nested", ACC_STATIC).unwrap();
        // Its objects have an enclosing instance, but it is no member.
        let scope = LocalScope {
            previous: None,
            context: CodeContext::Instance,
        };
        let taken = FxHashSet::default();
        let local = classes.declare_local(outer, Some("Local"), "Local", 0, scope, &taken);
        classes.declare_member(local.unwrap(), "In", 0).unwrap();
        for (name, expected) in [
            ("p/Outer", None),
            ("p/Outer$In", Some("p/Outer")),
            ("p/Outer$Nested", None),
            ("p/Outer$1Local", None),
            ("p/Outer$1Local$In", Some("p/Outer$1Local")),
        ] {
            let class = classes.find(name).unwrap();
            classes.with_sources(|it| {
                let found = (it.nested)(name).unwrap();
                assert_eq!(found.enclosing_instance, expected, "{name}");
                assert_eq!(found, NestedClass::from(&**classes.source_record(class)));
            });
        }
    }

    #[test]
    fn induced_classes_of_one_package_have_different_type_parameters() {
        let (_root, library) = class_path(
            "abstract interface p/A = <T:{O}>{O}
             abstract interface p/B
             abstract interface p/C",
        );
        let classes = ClassTable::new(&library);
        let class = |name| classes.class_type(name).unwrap();
        let level = LevelArguments {
            name_length: "p/A".len(),
            arguments: vec![TypeArgument::Unbounded],
        };
        let captured = ClassUse {
            class: class("p/A"),
            arguments: classes.types().type_arguments(vec![level]),
        };
        let [first, second] = ["p/B", "p/C"].map(|other| {
            let intersection = classes.add_intersection(Intersection {
                class: ClassUse::erased(ClassType::Object),
                interfaces: vec![captured, ClassUse::erased(class(other))],
            });
            let induced =
                classes.induced_class(intersection.unwrap(), "p", &|a, b| a == b, &|_| None);
            let induced = induced.unwrap().class;
            assert_eq!(induced.internal_name(&classes), "p/;");
            let types = classes.supertypes(induced).unwrap();
            let position = types.iter().position(|it| it.record.name == "p/A");
            let given = ClassUse {
                class: induced,
                arguments: TypeArguments::Given(Hidden::Nothing),
            };
            let (_, seen) = classes.seen(given, position.unwrap()).unwrap();
            seen.substitution.as_ref().unwrap().at(0)
        });
        let is_variable = |ty| classes.types().type_parameter(ty).is_some();
        assert!(is_variable(first) && is_variable(second));
        assert_eq!(classes.types().equals(first, second), Ok(false));
    }
}
