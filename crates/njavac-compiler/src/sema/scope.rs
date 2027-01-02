//! What the class names of a source unit refer to.

use super::header::Header;
use super::library_member::{member_classes, member_classes_among};
use super::member::{Members, has_recorded_field};
use super::relation::{IllFormed, check_type_arguments, hidden_in, known_class};
use super::resolve_type;
use super::static_import::StaticImport;
use crate::ast::{
    Class, ClassTypeSyntax, ExprArena, ExprId, ExprKind, Import, Name, OuterTypeSyntax,
    QualifiedName, TypeArgumentKind, TypeArgumentSyntax, TypeSyntax, Unit,
};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::FxHashMap;
use crate::library::{
    ACC_STATIC, Access, Body, InnerClassRecord, Library, Selection, View, types_of_parameters,
};
use crate::source_type::{
    CaptureId, ClassId, ClassType, ClassUse, Hidden, LevelArguments, SourceType, Substitution,
    TypeArgument, TypeArguments,
};
use crate::span::Span;
use crate::types::{ClassTable, CodeContext, SurroundingClass, join_package};

const JAVA_LANG: &str = "java/lang";

/// The package of a unit and its imports. Packages have slashes.
#[derive(Debug)]
pub(super) struct UnitScope {
    /// Empty for the unnamed package.
    package: String,
    /// The classes that are imported by name.
    single: FxHashMap<String, SingleImport>,
    /// The packages whose classes are imported on demand.
    on_demand: Vec<String>,
    /// The classes whose member classes are imported on demand, static or not.
    on_demand_classes: Vec<ClassType>,
    /// In textual order, each once.
    static_imports: Vec<StaticImport>,
}

/// What the imports of one simple name give.
#[derive(Debug)]
struct SingleImport {
    /// One static import can give several classes, of which the name is then ambiguous.
    classes: Vec<ClassType>,
    /// The name in the first import.
    span: Span,
}

/// The classes of a program as the names in one place of a unit denote them.
#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    pub(super) classes: &'a ClassTable<'a>,
    pub(super) unit: &'a UnitScope,
    /// What a member needs so that the place can use it. The selection is `Own`.
    pub(super) access: Access<'a>,
    /// The innermost class whose body has the place. The members of this class and of those
    /// around it are in scope, and the local classes before the place.
    innermost: Option<SurroundingClass>,
    /// The `extends` or `implements` clause that is the place, while the supertypes are
    /// resolved.
    header: Option<Header<'a>>,
}

const IN_BODY: &str = "the place is in the body of a class";

/// The class that the first identifiers of a name denote: one identifier for a class in scope, or
/// those of a package and one more.
struct FirstClass<'a> {
    class: ClassType,
    origin: Origin<'a>,
}

/// What a class is a member of when its simple name is in scope.
enum Origin<'a> {
    /// The class around the place that declares or inherits it, and its entry there.
    Around(ClassId, &'a InnerClassRecord),
    /// The classes whose members are imported on demand, each with its entry there.
    OnDemand(Vec<(ClassType, InnerClassRecord)>),
    /// Any other import or declaration, which gives only the class.
    Other,
}

impl From<ClassType> for FirstClass<'_> {
    fn from(class: ClassType) -> Self {
        Self {
            class,
            origin: Origin::Other,
        }
    }
}

/// The class with a given name in a given package.
#[derive(Clone, Copy)]
enum PackageMember {
    Missing,
    /// Not `public`, and in another package.
    Inaccessible,
    Preview,
    /// A class file that a nested class of the source replaces, because it has its binary
    /// name.
    Replaced,
    Class(ClassType),
}

/// The name of the package that `segments` form, with slashes.
pub(super) fn package_name<'n>(segments: impl Iterator<Item = &'n Name>) -> String {
    segments.fold(String::new(), |package, segment| {
        join_package(&package, &segment.text)
    })
}

fn dotted(segments: &[&Name]) -> String {
    let texts: Vec<_> = segments.iter().map(|segment| &*segment.text).collect();
    texts.join(".")
}

fn missing(span: Span, name: &str) -> Diagnostic {
    Diagnostic::semantic(span, format!("cannot find symbol `{name}`"))
}

impl UnitScope {
    /// A unit without a package and imports.
    pub(super) fn unnamed() -> Self {
        Self {
            package: String::new(),
            single: FxHashMap::default(),
            on_demand: vec![JAVA_LANG.to_owned()],
            on_demand_classes: Vec::new(),
            static_imports: Vec::new(),
        }
    }

    /// Check the package of `unit` and the names of classes in its imports (JLS 25 §7.4.3,
    /// §7.5).
    pub(super) fn new(
        unit: &Unit,
        program_classes: &[Class],
        classes: &ClassTable<'_>,
    ) -> SemaResult<Self> {
        let mut scope = Self::unnamed();
        if let Some(package) = &unit.package {
            scope.package = package_name(package.segments());
            let library = classes.library().library();
            check_package_name(package, library)?;
            if library.is_visible_jdk_package(&scope.package)? {
                return Err(Diagnostic::semantic(
                    package.span(),
                    format!(
                        "package `{}` is already a package of the JDK",
                        scope.package.replace('/', ".")
                    ),
                )
                .into());
            }
            // The class loader of an application does not look for such a class on the class path.
            // The class could also have the name of one of the JDK.
            if library.is_jdk_package(&scope.package)? {
                return Err(Diagnostic::unsupported_semantic(
                    package.span(),
                    format!(
                        "a class in the package `{}` of the JDK is unsupported",
                        scope.package.replace('/', ".")
                    ),
                )
                .into());
            }
        }
        let own_classes = &program_classes[unit.classes.clone()];
        check_class_names(&scope.package, own_classes, classes.library().library())?;
        for import in &unit.imports {
            match import {
                Import::Class(name) => scope.import_class(name, own_classes, classes)?,
                Import::OnDemand(name) => scope.import_on_demand(name, classes)?,
                Import::Member { class, name } => {
                    let class = Scope::outside(classes, &scope).imported_class(class)?;
                    scope.add_static_import(class, Some(name.text.clone().into_string()));
                }
                Import::MembersOnDemand(name) => {
                    let class = Scope::outside(classes, &scope).imported_class(name)?;
                    scope.add_static_import(class, None);
                }
            }
        }
        Ok(scope)
    }

    /// The package with slashes, empty for the unnamed one.
    pub(super) fn package(&self) -> &str {
        &self.package
    }

    pub(super) fn has_static_imports(&self) -> bool {
        !self.static_imports.is_empty()
    }

    /// The imports by name for the static member `name`, or those on demand.
    pub(super) fn static_imports(
        &self,
        name: &str,
        is_by_name: bool,
    ) -> impl Iterator<Item = &StaticImport> {
        let imports = self.static_imports.iter();
        imports.filter(move |import| import.is_for(name, is_by_name))
    }

    fn add_static_import(&mut self, class: ClassType, member: Option<String>) {
        let import = StaticImport { class, member };
        if !self.static_imports.contains(&import) {
            self.static_imports.push(import);
        }
    }

    /// Import the member classes that the static imports by name of `unit` give, once the
    /// supertypes are known.
    pub(super) fn import_static_classes(
        &mut self,
        unit: &Unit,
        own_classes: &[Class],
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        for import in &unit.imports {
            let Import::Member { class, name } = import else {
                continue;
            };
            let scope = Scope::outside(classes, self);
            let class = scope.imported_class(class)?;
            let mut imported = Vec::new();
            // The declaration has an `Identifier` here, not a `TypeIdentifier` (JLS 25 §7.5.3).
            for member in scope.static_member_classes(class, &name.text)? {
                imported.push(scope.member_type(&member, &name.text, name.span)?);
            }
            if !imported.is_empty() {
                self.add_single(name, imported, own_classes, classes)?;
            }
        }
        Ok(())
    }

    /// Check that each static import by name of `unit` gives a member (JLS 25 §7.5.3).
    pub(super) fn check_static_imports(&self, unit: &Unit, members: Members<'_>) -> SemaResult<()> {
        for import in &unit.imports {
            let Import::Member { class, name } = import else {
                continue;
            };
            let scope = Scope::outside(members.classes, self);
            let class = scope.imported_class(class)?;
            if scope.static_member_classes(class, &name.text)?.is_empty()
                && !members.has_static_member(class, &name.text, scope.access)?
            {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!(
                        "`{}` has no accessible static member `{}`",
                        class.source_name(members.classes),
                        name.text
                    ),
                )
                .into());
            }
        }
        Ok(())
    }

    fn import_class(
        &mut self,
        class_name: &QualifiedName,
        own_classes: &[Class],
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        let class = Scope::outside(classes, self).imported_class(class_name)?;
        self.add_single(&class_name.name, vec![class], own_classes, classes)
    }

    /// Import classes by the simple name `name` (JLS 25 §7.5.1, §7.5.3).
    fn add_single(
        &mut self,
        name: &Name,
        imported: Vec<ClassType>,
        own_classes: &[Class],
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        let is_declared = top_level(own_classes).any(|class| *class.name == *name.text);
        let declared = classes.find_in(&self.package, &name.text);
        if is_declared && imported.iter().any(|class| class.as_source() != declared) {
            return Err(Diagnostic::semantic(
                name.span,
                format!("this file declares another class `{}`", name.text),
            )
            .into());
        }
        let known = self.single.get(&*name.text);
        if let Some(SingleImport { classes, span }) = known {
            let is_same =
                classes.len() == imported.len() && imported.iter().all(|it| classes.contains(it));
            if is_same {
                return Ok(());
            }
            // Static imports are resolved after the others.
            let later = if span.start > name.span.start {
                *span
            } else {
                name.span
            };
            return Err(Diagnostic::semantic(
                later,
                format!("this file imports another class `{}`", name.text),
            )
            .into());
        }
        let import = SingleImport {
            classes: imported,
            span: name.span,
        };
        self.single.insert(name.text.clone().into_string(), import);
        Ok(())
    }

    fn import_on_demand(
        &mut self,
        name: &QualifiedName,
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        let scope = Scope::outside(classes, self);
        let segments: &[&Name] = &name.segments().collect::<Vec<_>>();
        let package = package_name(segments.iter().copied());
        if scope.is_package(&package)? {
            if !self.on_demand.contains(&package) {
                self.on_demand.push(package);
            }
            return Ok(());
        }
        let Some((class, len)) = scope.find_by_package(segments)? else {
            return Err(missing_package(name, &package).into());
        };
        let class = scope.declared_member(class, &segments[len..])?;
        if !self.on_demand_classes.contains(&class) {
            self.on_demand_classes.push(class);
        }
        Ok(())
    }
}

/// Refuse a named package if the class path has a class with the name of the package or of
/// one that contains it (JLS 25 §7.1). A class of the unnamed package can have such a name.
fn check_package_name(package: &QualifiedName, library: &Library) -> SemaResult<()> {
    let segments: Vec<&Name> = package.segments().collect();
    for len in 2..=segments.len() {
        let name = package_name(segments[..len].iter().copied());
        if library.is_on_class_path(&name)? {
            return Err(Diagnostic::semantic(
                package.span(),
                format!(
                    "package `{}` has the name of a class on the class path",
                    dotted(&segments[..len])
                ),
            )
            .into());
        }
    }
    Ok(())
}

/// The top-level classes among those of a unit.
fn top_level(own_classes: &[Class]) -> impl Iterator<Item = &Class> {
    own_classes.iter().filter(|class| class.outer.is_none())
}

/// Refuse classes of a named package if the class path has a package with the name of one.
fn check_class_names(package: &str, own_classes: &[Class], library: &Library) -> SemaResult<()> {
    if package.is_empty() {
        return Ok(());
    }
    for class in top_level(own_classes) {
        let name = join_package(package, &class.name);
        if library.is_class_path_package(&name)? {
            return Err(Diagnostic::semantic(
                class.name_span,
                format!(
                    "class `{}` has the name of a package on the class path",
                    name.replace('/', ".")
                ),
            )
            .into());
        }
    }
    Ok(())
}

fn ambiguous(span: Span, name: &str) -> SemaError {
    Diagnostic::semantic(span, format!("reference to `{name}` is ambiguous")).into()
}

fn missing_package(name: &QualifiedName, package: &str) -> Diagnostic {
    Diagnostic::semantic(
        name.span(),
        format!("package `{}` does not exist", package.replace('/', ".")),
    )
}

impl<'a> Scope<'a> {
    /// The place outside the bodies of the classes.
    pub(super) fn outside(classes: &'a ClassTable<'a>, unit: &'a UnitScope) -> Self {
        Self {
            classes,
            unit,
            access: Access::outside(&unit.package),
            innermost: None,
            header: None,
        }
    }

    /// The clauses of `class`, a class of `unit`. The place is in the body of the class that
    /// declares `class`, if there is one, and in all `bodies`. `header` is given while supertypes
    /// are resolved.
    pub(super) fn in_header(
        classes: &'a ClassTable<'a>,
        unit: &'a UnitScope,
        header: Option<Header<'a>>,
        class: ClassId,
        bodies: &'a [Body<'a>],
    ) -> Self {
        let mut scope = Self::outside(classes, unit);
        scope.header = header;
        scope.innermost = classes.next_around(&SurroundingClass::new(class, CodeContext::Instance));
        scope.access.bodies = bodies;
        scope
    }

    /// The body of `class`, which is the last one of `bodies`, outside of any static member.
    pub(super) fn body(
        classes: &'a ClassTable<'a>,
        unit: &'a UnitScope,
        class: ClassId,
        bodies: &'a [Body<'a>],
    ) -> Self {
        Self {
            classes,
            unit,
            access: Access {
                package: &unit.package,
                bodies,
                selection: Selection::Own,
            },
            innermost: Some(SurroundingClass::new(class, CodeContext::Instance)),
            header: None,
        }
    }

    /// The start of a member of the innermost class, where code has the context `context`.
    pub(super) fn in_member(mut self, context: CodeContext) -> Self {
        *self.innermost_mut() = SurroundingClass::new(self.innermost().class, context);
        self
    }

    /// The innermost class whose body has the place.
    pub(super) fn innermost(&self) -> &SurroundingClass {
        self.innermost.as_ref().expect(IN_BODY)
    }

    /// That class, to change what the place has of it as the code goes on.
    pub(super) fn innermost_mut(&mut self) -> &mut SurroundingClass {
        self.innermost.as_mut().expect(IN_BODY)
    }

    /// The classes whose bodies contain the place, the innermost one first.
    pub(super) fn around(self) -> impl Iterator<Item = SurroundingClass> {
        std::iter::successors(self.innermost, move |it| self.classes.next_around(it))
    }

    /// The class that an import names (JLS 25 §7.5.1).
    fn imported_class(self, name: &QualifiedName) -> SemaResult<ClassType> {
        let segments: Vec<&Name> = name.segments().collect();
        match self.find_by_package(&segments)? {
            Some((class, len)) => self.declared_member(class, &segments[len..]),
            None => {
                let package = package_name(name.qualifier.iter());
                // A class of the unnamed package cannot be imported.
                Err(if package.is_empty() || self.is_package(&package)? {
                    missing(name.name.span, &dotted(&segments))
                } else {
                    missing_package(name, &package)
                }
                .into())
            }
        }
    }

    /// The class to which `names` lead from `class`, if each is declared in the one before
    /// it, as in a canonical name (JLS 25 §6.7).
    fn declared_member(self, mut class: ClassType, names: &[&Name]) -> SemaResult<ClassType> {
        for name in names {
            let member = self.classes.declared_member_class(class, &name.text)?;
            let member =
                member.filter(|&it| name.can_name_type && self.access.permits_member_class(it));
            let member = member.ok_or_else(|| missing(name.span, &name.text))?;
            class = self.member_type(member.entry, &name.text, name.span)?;
        }
        Ok(class)
    }

    /// The member class `name` of `class` (JLS 25 §6.5.5.2), and the entry of the class file that
    /// describes it.
    pub(super) fn member_class(
        self,
        class: ClassType,
        name: &Name,
    ) -> SemaResult<Option<(ClassType, &'a InnerClassRecord)>> {
        if let Some(header) = self.header {
            header.require_qualifier(class)?;
        }
        if !name.can_name_type {
            return Ok(None);
        }
        match member_classes(self.classes, class, &name.text, self.access)?[..] {
            [] => Ok(None),
            [member] => {
                let class = self.member_type(member, &name.text, name.span)?;
                Ok(Some((class, member)))
            }
            _ => Err(ambiguous(name.span, &name.text)),
        }
    }

    /// The type of the inner class `class`, which `created` names with type arguments, as the
    /// member `member` of `owner`, if it is well-formed (JLS 25 §4.5, §4.8). Outside
    /// `resolve_inner_class`, whose stack frame repeats for nested qualifiers.
    #[inline(never)]
    pub(super) fn member_with_arguments(
        self,
        owner: ClassUse,
        member: &InnerClassRecord,
        class: ClassType,
        created: &ClassTypeSyntax,
    ) -> SemaResult<ClassUse> {
        let classes = self.classes;
        let name = created.simple_name();
        let around = if classes.is_in_generic_class(class)? {
            Some(self.arguments_around(owner, member, |it| classes.new_capture(it))?)
        } else {
            None
        };
        self.type_with_arguments(class, around, name, &created.arguments)
    }

    /// The type of `class`, whose name `name` has `arguments`, if it is well-formed (JLS 25 §4.5,
    /// §4.8). `around` has the type arguments of a generic class around it.
    fn type_with_arguments(
        self,
        class: ClassType,
        around: Option<TypeArguments>,
        name: &Name,
        arguments: &[TypeArgumentSyntax],
    ) -> SemaResult<ClassUse> {
        let classes = self.classes;
        let Some(around) = around else {
            return self.parameterized_type(class, Vec::new(), arguments, name.span);
        };
        let levels = match around {
            TypeArguments::Known(id) => classes.types().arguments(id).to_vec(),
            TypeArguments::None if !classes.is_generic(class)? => Vec::new(),
            TypeArguments::None => {
                let message = format!(
                    "`{}` cannot have type arguments as a member of a raw type",
                    name.text
                );
                return Err(Diagnostic::semantic(name.span, message).into());
            }
            TypeArguments::Given(_) | TypeArguments::Perhaps(_) => {
                let message = format!(
                    "`{}` with type arguments in a value whose own type arguments are not known \
                     is unsupported",
                    name.text
                );
                return Err(Diagnostic::unsupported_semantic(name.span, message).into());
            }
        };
        self.parameterized_type(class, levels, arguments, name.span)
    }

    /// The type that `class`, which `member` describes, has without type arguments of its own as a
    /// member of `owner`. An inner class has the type arguments that `owner` gives to its enclosing
    /// class (JLS 25 §4.5.2, §4.8, §8.5), unless its own are left out, which makes it raw.
    pub(super) fn member_use(
        self,
        owner: ClassUse,
        member: &InnerClassRecord,
        class: ClassType,
    ) -> SemaResult<ClassUse> {
        let classes = self.classes;
        if classes.is_generic(class)? || !classes.has_raw_type(class)? {
            return Ok(ClassUse::erased(class));
        }
        let arguments = self.arguments_around(owner, member, |it| classes.new_capture(it))?;
        Ok(ClassUse { class, arguments })
    }

    /// The type arguments that `owner` gives to the class that declares `member`, or `None` if it
    /// sees that class as raw (JLS 25 §4.8). `capture` gives the identity of the capture of
    /// `owner`, which counts for the expression only if it has a value of this type.
    fn arguments_around(
        self,
        owner: ClassUse,
        member: &InnerClassRecord,
        capture: impl FnOnce(ClassUse) -> CaptureId,
    ) -> SemaResult<TypeArguments> {
        let classes = self.classes;
        let outer = member.outer.as_deref();
        // The class files of the supertypes of a raw type can be missing.
        let is_own = outer == Some(owner.class.internal_name(classes));
        if is_own && classes.own_view(owner)? == View::Raw {
            return Ok(TypeArguments::None);
        }
        let types = classes.supertypes(owner.class)?;
        let mut names = types.iter().map(|it| it.record.name.as_str());
        let position = names.position(|it| outer == Some(it));
        let position = position.expect("a class around the member is a supertype");
        let (view, seen) = classes.seen(owner, position)?;
        let table = classes.types();
        let arguments = match view {
            View::Raw => return Ok(TypeArguments::None),
            View::NotRaw => {
                let own_types = match owner.arguments {
                    TypeArguments::None => Ok(Substitution::new()),
                    it => types_of_parameters(table, &types[0], it, capture(owner)),
                };
                own_types.and_then(|own_types| {
                    let given = seen.substitution.as_ref().map_err(|it| *it)?;
                    types[position].arguments_with(table, &given.replaced_by(table, &own_types))
                })
            }
            View::Undecided(reason) => Err(reason),
        };
        let unknown = |_| TypeArguments::Perhaps(hidden_in(classes, [owner.into()]));
        Ok(arguments.unwrap_or_else(unknown))
    }

    /// The member classes `name` that an import of the members of `class` gives.
    fn imported_member_classes(
        self,
        class: ClassType,
        name: &str,
    ) -> SemaResult<Vec<InnerClassRecord>> {
        // The names in an import are outside the body of each class.
        let access = Access::outside(self.unit.package());
        let known = match self.header {
            Some(header) => header.known_supertypes(class)?,
            None => None,
        };
        let found = match &known {
            Some(types) => member_classes_among(types, name, access),
            None => member_classes(self.classes, class, name, access)?,
        };
        Ok(found.into_iter().cloned().collect())
    }

    /// The static member classes `name` that an import of the members of `class` gives.
    fn static_member_classes(
        self,
        class: ClassType,
        name: &str,
    ) -> SemaResult<Vec<InnerClassRecord>> {
        let mut found = self.imported_member_classes(class, name)?;
        found.retain(|it| it.flags & ACC_STATIC != 0);
        Ok(found)
    }

    /// The class of an entry that the name `name` selects.
    fn member_type(
        self,
        member: &InnerClassRecord,
        name: &str,
        span: Span,
    ) -> SemaResult<ClassType> {
        if let Some(class) = self.classes.find(&member.class) {
            let outer = self.classes.outer(class);
            let outer = outer.map(|outer| self.classes.internal_name(outer));
            if outer.is_some() && outer == member.outer.as_deref() {
                return Ok(ClassType::Source(class));
            }
            let message = format!(
                "the source declares a class like the member class `{}`",
                name
            );
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        }
        let library = self.classes.library();
        let class = library.require(self.classes.types(), &member.class)?;
        let record = library.record(class);
        let own = record.own_inner_class();
        if !own.is_some_and(|own| own.outer == member.outer && own.name == member.name) {
            let reason = format!(
                "{}: the class is not declared like a member class",
                member.class
            );
            return Err(library.library().error_of(&member.class, reason).into());
        }
        // A class of the class path can inherit from a package that no module exports.
        let member_type = ClassType::Library(class);
        if !self.classes.is_accessible(member_type, self.access)? {
            return Err(missing(span, name).into());
        }
        if record.preview {
            return Err(preview(span, name).into());
        }
        Ok(member_type)
    }

    /// Whether an import can name `package`.
    fn is_package(self, package: &str) -> SemaResult<bool> {
        let library = self.classes.library().library();
        Ok(self.classes.is_source_package(package)
            || library.is_class_path_package(package)?
            || library.is_visible_jdk_package(package)?)
    }

    /// The class `name` of `package`, which is the unnamed package, one of the source or of
    /// the class path, or a visible one of the JDK. The JDK adds no class to a package of
    /// the source, nor to the unnamed one, so it is not asked for these.
    fn class_of(self, package: &str, name: &str) -> SemaResult<PackageMember> {
        let binary_name = join_package(package, name);
        let source_class = self.classes.find(&binary_name);
        if let Some(class) = source_class.filter(|&it| self.classes.outer(it).is_none()) {
            let class = ClassType::Source(class);
            return Ok(if self.classes.is_accessible(class, self.access)? {
                PackageMember::Class(class)
            } else {
                PackageMember::Inaccessible
            });
        }
        match (package, name) {
            (JAVA_LANG, "Object") => return Ok(PackageMember::Class(ClassType::Object)),
            (JAVA_LANG, "String") => return Ok(PackageMember::Class(ClassType::String)),
            _ => {}
        }
        let library = self.classes.library();
        // The package can also have classes in a module of the JDK that is not resolved.
        let is_class_path_only = package.is_empty()
            || self.classes.is_source_package(package)
            || library.library().is_class_path_package(package)?;
        // The source class is a member or local class, which no package has.
        let is_replaced = source_class.is_some();
        let found = if is_class_path_only {
            library.find_on_class_path(self.classes.types(), &binary_name)?
        } else {
            library.find(self.classes.types(), &binary_name)?
        };
        let Some(class) = found else {
            return Ok(PackageMember::Missing);
        };
        let record = library.record(class);
        let class = ClassType::Library(class);
        Ok(if record.own_inner_class().is_some() {
            PackageMember::Missing
        } else if is_replaced {
            PackageMember::Replaced
        } else if !self.classes.is_accessible(class, self.access)? {
            PackageMember::Inaccessible
        } else if record.preview {
            PackageMember::Preview
        } else {
            PackageMember::Class(class)
        })
    }

    /// The class in scope with the simple name `name` (JLS 25 §6.4.1).
    fn find_simple(self, name: &Name) -> SemaResult<Option<FirstClass<'a>>> {
        if !name.can_name_type {
            return Ok(None);
        }
        let span = name.span;
        let name = &*name.text;
        for around in self.around() {
            if let Some(found) = self.classes.find_local(around.local_class, name) {
                return Ok(Some(ClassType::Source(found).into()));
            }
            let class = ClassType::Source(around.class);
            match member_classes(self.classes, class, name, self.access)?[..] {
                [] => {}
                [member] => {
                    return Ok(Some(FirstClass {
                        class: self.member_type(member, name, span)?,
                        origin: Origin::Around(around.class, member),
                    }));
                }
                _ => return Err(ambiguous(span, name)),
            }
        }
        if let Some(header) = self.header
            && !self.unit.single.contains_key(name)
        {
            // The classes of static imports by name are not collected yet.
            let mut members = Vec::new();
            for import in self.unit.static_imports(name, true) {
                members.extend(self.static_member_classes(import.class, name)?);
            }
            if let Some(class) = self.only_member(&members, name, span)? {
                return Ok(Some(class.into()));
            }
            header.require_known_imports()?;
        }
        let single = self.unit.single.get(name);
        match single.map(|it| it.classes.as_slice()) {
            Some(&[class]) => return Ok(Some(class.into())),
            Some(_) => return Err(ambiguous(span, name)),
            None => {}
        }
        match self.class_of(&self.unit.package, name)? {
            PackageMember::Class(class) => return Ok(Some(class.into())),
            PackageMember::Replaced => return Err(replaced(span, name).into()),
            PackageMember::Missing | PackageMember::Inaccessible | PackageMember::Preview => {}
        }
        let mut found = PackageMember::Missing;
        for package in &self.unit.on_demand {
            match self.class_of(package, name)? {
                PackageMember::Missing | PackageMember::Inaccessible => {}
                class if matches!(found, PackageMember::Missing) => found = class,
                _ => return Err(ambiguous(span, name)),
            }
        }
        let mut members = Vec::new();
        let mut owners = Vec::new();
        for &class in &self.unit.on_demand_classes {
            members.extend(self.imported_member_classes(class, name)?);
            owners.resize(members.len(), class);
        }
        for import in self.unit.static_imports(name, false) {
            members.extend(self.static_member_classes(import.class, name)?);
        }
        if let Some(class) = self.only_member(&members, name, span)? {
            if !matches!(found, PackageMember::Missing) {
                return Err(ambiguous(span, name));
            }
            // The static imports after these give no inner class.
            let origin = Origin::OnDemand(owners.into_iter().zip(members).collect());
            return Ok(Some(FirstClass { class, origin }));
        }
        match found {
            PackageMember::Missing | PackageMember::Inaccessible => Ok(None),
            PackageMember::Preview => Err(preview(span, name).into()),
            PackageMember::Replaced => Err(replaced(span, name).into()),
            PackageMember::Class(class) => Ok(Some(class.into())),
        }
    }

    /// Whether none of `imports` declares its member `class`, and one of them inherits it from a
    /// type with type arguments. An import gives a class and not a member type (JLS 25 §6.5.5.1,
    /// §7.5.2), but the specification does not say that the name of such a class is raw.
    fn inherits_arguments(
        self,
        class: ClassType,
        imports: &[(ClassType, InnerClassRecord)],
    ) -> SemaResult<bool> {
        let classes = self.classes;
        let declares = |(owner, member): &(ClassType, InnerClassRecord)| {
            member.outer.as_deref() == Some(owner.internal_name(classes))
        };
        if imports.iter().any(declares) || !classes.is_in_generic_class(class)? {
            return Ok(false);
        }
        for (owner, member) in imports {
            let owner = ClassUse::erased(*owner);
            let arguments = self.arguments_around(owner, member, |it| classes.new_capture(it))?;
            if arguments != TypeArguments::None {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The class of `members`, which imports give for the name `name`.
    fn only_member(
        self,
        members: &[InnerClassRecord],
        name: &str,
        span: Span,
    ) -> SemaResult<Option<ClassType>> {
        let Some((member, others)) = members.split_first() else {
            return Ok(None);
        };
        if others.iter().any(|it| it.class != member.class) {
            return Err(ambiguous(span, name));
        }
        self.member_type(member, name, span).map(Some)
    }

    /// The class that the shortest possible part of `segments` names, whose first
    /// segment is a package, and the length of that part (JLS 25 §6.5.2, §6.5.4.2).
    fn find_by_package(self, segments: &[&Name]) -> SemaResult<Option<(ClassType, usize)>> {
        let (first, rest) = segments.split_first().expect("a name has an identifier");
        let mut package = first.text.clone().into_string();
        for (index, segment) in rest.iter().enumerate() {
            let len = index + 2;
            let found = if segment.can_name_type && self.is_package(&package)? {
                self.class_of(&package, &segment.text)?
            } else {
                PackageMember::Missing
            };
            match found {
                PackageMember::Missing => package = join_package(&package, &segment.text),
                PackageMember::Inaccessible => {
                    return Err(Diagnostic::semantic(
                        segment.span,
                        format!(
                            "class `{}` is not public in its package",
                            dotted(&segments[..len])
                        ),
                    )
                    .into());
                }
                PackageMember::Replaced => {
                    return Err(replaced(segment.span, &dotted(&segments[..len])).into());
                }
                PackageMember::Preview => {
                    return Err(preview(segment.span, &dotted(&segments[..len])).into());
                }
                PackageMember::Class(class) => return Ok(Some((class, len))),
            }
        }
        Ok(None)
    }

    /// Resolve the name of a class where no variable can occur. An error for an unknown class is
    /// reported at `span`, and one for an unknown member of a class at the name of that member.
    pub(super) fn resolve_class(self, name: &QualifiedName, span: Span) -> SemaResult<ClassType> {
        let (found, _, members) = self.find_first(name, span)?;
        let mut class = found.class;
        for name in members {
            let member = self.member_class(class, name)?;
            (class, _) = member.ok_or_else(|| missing(name.span, &name.text))?;
        }
        Ok(class)
    }

    /// The first class that `name` names, its own name, and those of member classes after it.
    fn find_first<'n>(
        self,
        name: &'n QualifiedName,
        span: Span,
    ) -> SemaResult<(FirstClass<'a>, &'n Name, impl Iterator<Item = &'n Name>)> {
        let first = name.qualifier.first().unwrap_or(&name.name);
        let (found, len) = match self.find_simple(first)? {
            Some(found) => (found, 1),
            None if name.qualifier.is_empty() => return Err(missing(span, &first.text).into()),
            None => {
                let segments: Vec<&Name> = name.segments().collect();
                let found = self.find_by_package(&segments)?;
                let found = found.ok_or_else(|| missing(span, &dotted(&segments)));
                let (class, len) = found?;
                (class.into(), len)
            }
        };
        let mut names = name.segments().skip(len - 1);
        let own = names.next().expect("the class has a name");
        Ok((found, own, names))
    }

    /// The type that `ty` denotes, once all supertypes are known: a raw type if it has no type
    /// arguments and the class is generic or an inner class of a raw type (JLS 25 §4.8). If no part
    /// of the name before the first type arguments denotes a class, the error is reported at
    /// `span`, or at this name if type arguments follow before a dot.
    pub(super) fn resolve_class_type(
        self,
        ty: &ClassTypeSyntax,
        span: Span,
    ) -> SemaResult<ClassUse> {
        let Some((first, others)) = ty.outer.split_first() else {
            return self.named_type(&ty.name, &ty.arguments, span);
        };
        self.member_of_parameterized_type(first, others, ty)
    }

    /// The type `first.others.ty`, where `others` and the names of `ty` follow type arguments.
    #[inline(never)]
    fn member_of_parameterized_type(
        self,
        first: &OuterTypeSyntax,
        others: &[OuterTypeSyntax],
        ty: &ClassTypeSyntax,
    ) -> SemaResult<ClassUse> {
        let mut owner = self.named_type(&first.name, &first.arguments, first.name.span())?;
        let others = others.iter().map(|it| (&it.name, &*it.arguments));
        for (names, arguments) in others.chain([(&ty.name, &*ty.arguments)]) {
            for name in &names.qualifier {
                owner = self.member_of_type(owner, name, &[])?;
            }
            owner = self.member_of_type(owner, &names.name, arguments)?;
        }
        Ok(owner)
    }

    /// The type `name<arguments>`. Each name after a class names a member of the type before it
    /// (JLS 25 §4.3).
    fn named_type(
        self,
        name: &QualifiedName,
        arguments: &[TypeArgumentSyntax],
        span: Span,
    ) -> SemaResult<ClassUse> {
        let (found, own_name, mut members) = self.find_first(name, span)?;
        let Some(mut next) = members.next() else {
            return self.type_in_scope(found, own_name, arguments);
        };
        // Whether an import gives the class type arguments does not matter for each member of it.
        let mut owner = if !self.classes.is_generic(found.class)? && self.is_undecided(&found)? {
            ClassUse {
                class: found.class,
                arguments: TypeArguments::Perhaps(Hidden::LowerBound),
            }
        } else {
            self.type_in_scope(found, own_name, &[])?
        };
        for after in members {
            owner = self.member_of_type(owner, next, &[])?;
            next = after;
        }
        self.member_of_type(owner, next, arguments)
    }

    /// The type of the class `found`, which the source calls `name`, with `arguments`. A member of
    /// a class around the place is one of the type that this class has in its body.
    fn type_in_scope(
        self,
        found: FirstClass<'_>,
        name: &Name,
        arguments: &[TypeArgumentSyntax],
    ) -> SemaResult<ClassUse> {
        let class = found.class;
        if let Origin::Around(around, member) = found.origin {
            let owner = self.classes.type_in_body(around);
            return self.type_of_member(owner, (class, member), name, arguments);
        }
        // A generic class without type arguments is raw.
        if !(arguments.is_empty() && self.classes.is_generic(class)?)
            && self.is_undecided(&found)?
        {
            let message = format!(
                "the type of `{}` through an import of a class that inherits it is unsupported",
                name.text
            );
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        if arguments.is_empty() {
            return Ok(ClassUse::erased(class));
        }
        let is_in_raw_type = self.classes.is_in_generic_class(class)?;
        let around = is_in_raw_type.then_some(TypeArguments::None);
        self.type_with_arguments(class, around, name, arguments)
    }

    /// Whether the type of `found` is open because only an import of a class that inherits it with
    /// type arguments gives it. The specification does not say if it then has these.
    fn is_undecided(self, found: &FirstClass<'_>) -> SemaResult<bool> {
        match &found.origin {
            Origin::OnDemand(imports) => self.inherits_arguments(found.class, imports),
            Origin::Around(..) | Origin::Other => Ok(false),
        }
    }

    /// The type `owner.name<arguments>` (JLS 25 §4.3, §4.5.2, §4.8).
    fn member_of_type(
        self,
        owner: ClassUse,
        name: &Name,
        arguments: &[TypeArgumentSyntax],
    ) -> SemaResult<ClassUse> {
        let member = self.member_class(owner.class, name)?;
        let (class, member) = member.ok_or_else(|| missing(name.span, &name.text))?;
        if self.classes.enclosing_instance(class)?.is_none() {
            self.check_static_member(owner, member, name)?;
        }
        if arguments.is_empty() && self.classes.is_generic(class)? {
            require_raw_member(owner, name)?;
        }
        self.type_of_member(owner, (class, member), name, arguments)
    }

    /// The type of `class`, the member `member` of `owner` with the name `name`, with `arguments`.
    fn type_of_member(
        self,
        owner: ClassUse,
        (class, member): (ClassType, &InnerClassRecord),
        name: &Name,
        arguments: &[TypeArgumentSyntax],
    ) -> SemaResult<ClassUse> {
        let classes = self.classes;
        if arguments.is_empty() && classes.is_generic(class)? {
            return Ok(ClassUse::erased(class));
        }
        let is_own = member.outer.as_deref() == Some(owner.class.internal_name(classes));
        let around = if !classes.is_in_generic_class(class)? {
            None
        } else if is_own {
            // Only the type of a value is captured, so wildcards stay.
            Some(owner.arguments)
        } else {
            Some(self.arguments_around(owner, member, |_| {
                CaptureId::Selection(classes.types().take_capture_number())
            })?)
        };
        let is_known = match around {
            None | Some(TypeArguments::None) => true,
            Some(TypeArguments::Known(id)) => {
                classes.types().can_be_declared(id) && classes.has_names_of_outer_classes(class)?
            }
            Some(TypeArguments::Given(_) | TypeArguments::Perhaps(_)) => false,
        };
        if !is_known {
            let message = format!(
                "the type arguments that `{}` gets from the class around it are unsupported",
                name.text
            );
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        if !arguments.is_empty() {
            return self.type_with_arguments(class, around, name, arguments);
        }
        let arguments = around.unwrap_or(TypeArguments::None);
        Ok(ClassUse { class, arguments })
    }

    /// Check that the type `owner` can stand before the name of the static class `member` (JLS 25
    /// §4.5.2).
    fn check_static_member(
        self,
        owner: ClassUse,
        member: &InnerClassRecord,
        name: &Name,
    ) -> SemaResult<()> {
        let classes = self.classes;
        let outer = member.outer.as_deref().expect("a member class has one");
        if owner.arguments == TypeArguments::None
            || !classes.is_generic(classes.class_type(outer)?)?
        {
            return Ok(());
        }
        if let TypeArguments::Perhaps(_) = owner.arguments {
            let message = format!(
                "the static class `{}` of a generic class in a type that can be raw is unsupported",
                name.text
            );
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        let message = format!(
            "the static class `{}` of a generic class cannot be selected from a type with type \
             arguments",
            name.text
        );
        Err(Diagnostic::semantic(name.span, message).into())
    }

    /// The type of `class` with `arguments`, if it is well-formed (JLS 25 §4.5). The classes around
    /// it have the type arguments `levels`. Outside `named_type`, which each type needs.
    #[inline(never)]
    fn parameterized_type(
        self,
        class: ClassType,
        mut levels: Vec<LevelArguments>,
        arguments: &[TypeArgumentSyntax],
        span: Span,
    ) -> SemaResult<ClassUse> {
        let classes = self.classes;
        let types = arguments.iter().map(|it| self.type_argument(it));
        let types: Vec<_> = types.collect::<SemaResult<_>>()?;
        let name = || SourceType::erased(class).source_name(classes);
        let Ok(declared) = known_class(classes, class) else {
            let message = format!(
                "type arguments for `{}`, of which a class file is missing, are unsupported",
                name()
            );
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        };
        let expected = declared.own_parameters().count();
        if types.len() != expected {
            let message = if expected == 0 {
                format!("`{}` has no type parameters", name())
            } else {
                let given = types.len();
                format!(
                    "`{}` has {expected} type parameters, but {given} type arguments are given",
                    name()
                )
            };
            return Err(Diagnostic::semantic(span, message).into());
        }
        let mut around = levels.iter().flat_map(|it| &it.arguments);
        let has_wildcard_around = around.any(|it| !matches!(it, TypeArgument::Exact(_)));
        levels.push(LevelArguments {
            name_length: declared.record.name.len(),
            arguments: types,
        });
        let ty = ClassUse {
            class,
            arguments: classes.types().type_arguments(levels),
        };
        check_type_arguments(classes, ty).map_err(|(position, reason)| {
            // The specification does not say what a type parameter of a class around means in a
            // bound if it has a wildcard as type argument.
            let reason = match reason {
                IllFormed::OutsideBound if has_wildcard_around => IllFormed::NotKnown,
                reason => reason,
            };
            let parameter = declared.own_parameters().nth(position);
            let parameter = &parameter.expect("each type argument has one").name;
            let span = arguments[position].span;
            self.ill_formed(reason, parameter, span)
        })?;
        Ok(ty)
    }

    /// The error for a type argument of the type parameter `parameter`. It names no bound with a
    /// captured type variable, which has no name in the source.
    fn ill_formed(self, reason: IllFormed, parameter: &str, span: Span) -> Diagnostic {
        match reason {
            IllFormed::OutsideBound => Diagnostic::semantic(
                span,
                format!(
                    "the type argument is not within the bound of the type parameter `{parameter}`"
                ),
            ),
            IllFormed::Unrelated(bounds) => {
                let [bound, other] = bounds.map(|it| it.ty().source_name(self.classes));
                let message =
                    format!("the bounds `{bound}` and `{other}` of the wildcard are not related");
                Diagnostic::semantic(span, message)
            }
            IllFormed::TwoParameterizations => Diagnostic::unsupported_semantic(
                span,
                "a wildcard whose bounds give one type different type arguments is unsupported",
            ),
            IllFormed::NotKnown => Diagnostic::unsupported_semantic(
                span,
                format!(
                    "it is not known whether the type argument is within the bound of the type \
                     parameter `{parameter}`"
                ),
            ),
        }
    }

    fn type_argument(self, argument: &TypeArgumentSyntax) -> SemaResult<TypeArgument> {
        let resolve = |ty: &TypeSyntax| resolve_type(&ty.base, ty.dims, ty.span, self);
        Ok(match &argument.kind {
            TypeArgumentKind::Type(ty) => TypeArgument::Exact(resolve(ty)?),
            TypeArgumentKind::Unbounded => TypeArgument::Unbounded,
            TypeArgumentKind::Extends(ty) => TypeArgument::extending(resolve(ty)?),
            TypeArgumentKind::Super(ty) => TypeArgument::Super(resolve(ty)?),
        })
    }

    /// The type of the class that the longest possible part of the dotted name `chain` names, whose
    /// first identifier is no variable, and the expression that is this part (JLS 25 §6.5.2). A
    /// field of a class obscures a member class. The name of a class can have no type arguments, so
    /// no error about missing ones applies.
    pub(super) fn resolve_qualifier(
        self,
        exprs: &ExprArena,
        chain: ExprId,
    ) -> SemaResult<(ClassUse, ExprId)> {
        let mut root = chain;
        while let ExprKind::Select { qualifier, .. } = &exprs[root] {
            root = *qualifier;
        }
        let ExprKind::Name(first) = &exprs[root] else {
            panic!("the chain has only names");
        };
        let mut parts = Vec::new();
        let mut part = chain;
        while let ExprKind::Select { qualifier, name } = &exprs[part] {
            parts.push((name, part));
            part = *qualifier;
        }
        parts.push((first, root));
        parts.reverse();
        let (found, mut len) = match self.find_simple(first)? {
            Some(found) => (found, 1),
            None => {
                let segments: Vec<&Name> = parts.iter().map(|&(name, _)| name).collect();
                let found = self.find_by_package(&segments)?;
                let found = found.ok_or_else(|| missing(first.span, &dotted(&segments)));
                let (class, len) = found?;
                (class.into(), len)
            }
        };
        let mut ty = self.type_in_scope(found, parts[len - 1].0, &[])?;
        while let Some(&(name, _)) = parts.get(len) {
            if has_recorded_field(self.classes, ty.class, &name.text, self.access)? {
                break;
            }
            let Some(member) = self.member_class(ty.class, name)? else {
                break;
            };
            ty = self.type_of_member(ty, member, name, &[])?;
            len += 1;
        }
        Ok((ty, parts[len - 1].1))
    }
}

fn replaced(span: Span, name: &str) -> Diagnostic {
    let message =
        format!("`{name}` is a class file with the binary name of a nested class of the source");
    Diagnostic::unsupported_semantic(span, message)
}

fn preview(span: Span, name: &str) -> Diagnostic {
    Diagnostic::unsupported_semantic(
        span,
        format!("`{name}` is a preview class, which is unsupported"),
    )
}

/// Check that the generic member class `name` of the type `owner` can be used without type
/// arguments, as one of a parameterized type cannot (JLS 25 §4.8).
pub(super) fn require_raw_member(owner: ClassUse, name: &Name) -> SemaResult<()> {
    let name_text = &name.text;
    match owner.arguments {
        TypeArguments::None => Ok(()),
        TypeArguments::Given(_) | TypeArguments::Known(_) => {
            let message =
                format!("`{name_text}` needs type arguments as a member of a parameterized type");
            Err(Diagnostic::semantic(name.span, message).into())
        }
        TypeArguments::Perhaps(_) => {
            let message = format!(
                "`{name_text}` without type arguments in a value that can have a raw type is \
                 unsupported"
            );
            Err(Diagnostic::unsupported_semantic(name.span, message).into())
        }
    }
}
