//! What the class names of a source unit refer to.

use super::library_member::member_class;
use super::static_import::StaticImport;
use crate::ast::{
    Class, ClassId, ClassTable, ClassType, ExprArena, ExprId, ExprKind, Import, Name,
    QualifiedName, Type, Unit, join_package,
};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::FxHashMap;
use crate::library::{ACC_STATIC, InnerClassRecord, Library};
use crate::span::Span;

const JAVA_LANG: &str = "java/lang";

/// The package of a unit and its imports. Packages have slashes.
#[derive(Debug)]
pub(super) struct UnitScope {
    /// Empty for the unnamed package.
    package: String,
    single: FxHashMap<String, ClassType>,
    /// The packages whose classes are imported on demand.
    on_demand: Vec<String>,
    /// In textual order, each once.
    static_imports: Vec<StaticImport>,
}

/// The classes of a program as the names of one unit denote them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scope<'a> {
    pub(super) classes: &'a ClassTable<'a>,
    pub(super) unit: &'a UnitScope,
}

/// The class with a given name in a given package.
#[derive(Clone, Copy)]
enum PackageMember {
    Missing,
    /// Not `public`, and in another package.
    Inaccessible,
    Preview,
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
            static_imports: Vec::new(),
        }
    }

    /// Check the package and the imports of `unit` (JLS 25 §7.4.3, §7.5).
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
        }
        let own_classes = &program_classes[unit.classes.clone()];
        check_class_names(&scope.package, own_classes, classes.library().library())?;
        for import in &unit.imports {
            match import {
                Import::Class(name) => scope.import_class(name, own_classes, classes)?,
                Import::OnDemand(name) => scope.import_on_demand(name, classes)?,
                Import::Member { class, name } => {
                    scope.import_member(class, name, program_classes, classes)?;
                }
                Import::MembersOnDemand(name) => {
                    let class = scope.over(classes).imported_class(name)?;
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

    fn over<'a>(&'a self, classes: &'a ClassTable<'a>) -> Scope<'a> {
        Scope {
            classes,
            unit: self,
        }
    }

    fn add_static_import(&mut self, class: ClassType, member: Option<String>) {
        let import = StaticImport { class, member };
        if !self.static_imports.contains(&import) {
            self.static_imports.push(import);
        }
    }

    fn import_member(
        &mut self,
        class_name: &QualifiedName,
        name: &Name,
        program_classes: &[Class],
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        let scope = self.over(classes);
        let class = scope.imported_class(class_name)?;
        if scope.static_member_class(class, &name.text)?.is_some() {
            return Err(unsupported_member_class(&name.text, name.span).into());
        }
        if !scope.has_static_member(class, &name.text, program_classes)? {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "`{}` has no accessible static member `{}`",
                    Type::Class(class).source_name(classes),
                    name.text
                ),
            )
            .into());
        }
        self.add_static_import(class, Some(name.text.clone()));
        Ok(())
    }

    fn import_class(
        &mut self,
        class_name: &QualifiedName,
        own_classes: &[Class],
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        let class = self.over(classes).imported_class(class_name)?;
        let name = &class_name.name;
        let is_declared = own_classes.iter().any(|class| class.name == name.text);
        if is_declared && classes.find_in(&self.package, &name.text) != class.as_source() {
            return Err(Diagnostic::semantic(
                name.span,
                format!("this file declares another class `{}`", name.text),
            )
            .into());
        }
        let known = self.single.insert(name.text.clone(), class);
        if known.is_some_and(|known| known != class) {
            return Err(Diagnostic::semantic(
                name.span,
                format!("this file imports another class `{}`", name.text),
            )
            .into());
        }
        Ok(())
    }

    fn import_on_demand(
        &mut self,
        name: &QualifiedName,
        classes: &ClassTable<'_>,
    ) -> SemaResult<()> {
        let scope = self.over(classes);
        let segments: &[&Name] = &name.segments().collect::<Vec<_>>();
        let package = package_name(segments.iter().copied());
        if scope.is_package(&package)? {
            if !self.on_demand.contains(&package) {
                self.on_demand.push(package);
            }
            return Ok(());
        }
        match scope.find_by_package(segments)? {
            // A source class has no member classes to import.
            Some((ClassType::Source(_), len)) if len == segments.len() => Ok(()),
            Some((_, len)) if len == segments.len() => Err(Diagnostic::unsupported_semantic(
                name.span(),
                format!(
                    "the import of the member classes of `{}` is unsupported",
                    dotted(segments)
                ),
            )
            .into()),
            Some((class, len)) => Err(scope.member_class(class, segments[len], true)?),
            None => Err(missing_package(name, &package).into()),
        }
    }
}

/// Refuse a named package if the class path has a class with the name of the package or of
/// one that contains it (JLS 25 §7.1). A class of the unnamed package can have such a name.
fn check_package_name(package: &QualifiedName, library: &Library) -> SemaResult<()> {
    let segments: Vec<&Name> = package.segments().collect();
    for len in 2..=segments.len() {
        let name = package_name(segments[..len].iter().copied());
        if library.class_path_file(&name)?.is_some() {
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

/// Refuse classes of a named package if the class path has a package with the name of one.
fn check_class_names(package: &str, own_classes: &[Class], library: &Library) -> SemaResult<()> {
    if package.is_empty() {
        return Ok(());
    }
    for class in own_classes {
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

fn unsupported_member_class(name: &str, span: Span) -> Diagnostic {
    Diagnostic::unsupported_semantic(span, format!("member class `{name}` is unsupported"))
}

fn missing_package(name: &QualifiedName, package: &str) -> Diagnostic {
    Diagnostic::semantic(
        name.span(),
        format!("package `{}` does not exist", package.replace('/', ".")),
    )
}

impl<'a> Scope<'a> {
    /// The class that an import names (JLS 25 §7.5.1).
    fn imported_class(self, name: &QualifiedName) -> SemaResult<ClassType> {
        let segments: Vec<&Name> = name.segments().collect();
        match self.find_by_package(&segments)? {
            Some((class, len)) if len == segments.len() => Ok(class),
            Some((class, len)) => Err(self.member_class(class, segments[len], true)?),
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

    /// The static member class `name` of `class`, which only a library class has.
    fn static_member_class(
        self,
        class: ClassType,
        name: &str,
    ) -> SemaResult<Option<&'a InnerClassRecord>> {
        let Some(id) = self.library_class(class)? else {
            return Ok(None);
        };
        let types = self.classes.supertypes(id)?;
        Ok(member_class(types, name, self.unit.package()).filter(|it| it.flags & ACC_STATIC != 0))
    }

    /// A class that the unit declares.
    pub(super) fn own_class(self, name: &str) -> ClassId {
        let class = self.classes.find_in(&self.unit.package, name);
        class.expect("the class is declared")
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
        if let Some(class) = self.classes.find_in(package, name) {
            let is_accessible = self.classes.is_public(class) || package == self.unit.package;
            return Ok(if is_accessible {
                PackageMember::Class(ClassType::Source(class))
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
        let name = join_package(package, name);
        let found = if is_class_path_only {
            library.find_on_class_path(&name)?
        } else {
            library.find(&name)?
        };
        let Some(class) = found else {
            return Ok(PackageMember::Missing);
        };
        let record = library.record(class);
        Ok(if record.own_inner_class().is_some() {
            PackageMember::Missing
        } else if !record.permits(record.flags, &self.unit.package) {
            PackageMember::Inaccessible
        } else if record.preview {
            PackageMember::Preview
        } else {
            PackageMember::Class(ClassType::Library(class))
        })
    }

    /// The class in scope with the simple name `name` (JLS 25 §6.4.1).
    fn find_simple(self, name: &str, span: Span) -> SemaResult<Option<ClassType>> {
        if let Some(&class) = self.unit.single.get(name) {
            return Ok(Some(class));
        }
        if let PackageMember::Class(class) = self.class_of(&self.unit.package, name)? {
            return Ok(Some(class));
        }
        let ambiguous = || {
            let message = format!("reference to `{name}` is ambiguous");
            SemaError::from(Diagnostic::semantic(span, message))
        };
        let mut found = PackageMember::Missing;
        for package in &self.unit.on_demand {
            match self.class_of(package, name)? {
                PackageMember::Missing | PackageMember::Inaccessible => {}
                class if matches!(found, PackageMember::Missing) => found = class,
                _ => return Err(ambiguous()),
            }
        }
        let mut member: Option<&InnerClassRecord> = None;
        for import in self.unit.static_imports(name, false) {
            let Some(class) = self.static_member_class(import.class, name)? else {
                continue;
            };
            let is_other = member.is_some_and(|member| member.class != class.class);
            if is_other || !matches!(found, PackageMember::Missing) {
                return Err(ambiguous());
            }
            member = Some(class);
        }
        if member.is_some() {
            return Err(unsupported_member_class(name, span).into());
        }
        match found {
            PackageMember::Missing | PackageMember::Inaccessible => Ok(None),
            PackageMember::Preview => Err(preview(span, name).into()),
            PackageMember::Class(class) => Ok(Some(class)),
        }
    }

    /// The class that the shortest possible part of `segments` names, whose first
    /// segment is a package, and the length of that part (JLS 25 §6.5.2, §6.5.4.2).
    fn find_by_package(self, segments: &[&Name]) -> SemaResult<Option<(ClassType, usize)>> {
        let (first, rest) = segments.split_first().expect("a name has an identifier");
        let mut package = first.text.clone();
        for (index, segment) in rest.iter().enumerate() {
            let len = index + 2;
            let found = if self.is_package(&package)? {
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
                PackageMember::Preview => {
                    return Err(preview(segment.span, &dotted(&segments[..len])).into());
                }
                PackageMember::Class(class) => return Ok(Some((class, len))),
            }
        }
        Ok(None)
    }

    /// The error for `name` as a member class of `class`. An import needs the class
    /// that declares it, and other names can use a subclass.
    fn member_class(self, class: ClassType, name: &Name, is_import: bool) -> SemaResult<SemaError> {
        let library = self.classes.library();
        let exists = match class {
            ClassType::Library(id) => {
                let types = self.classes.supertypes(id)?;
                let found = member_class(types, &name.text, self.unit.package());
                let owner = &library.record(id).name;
                found.is_some_and(|it| !is_import || it.outer.as_ref() == Some(owner))
            }
            _ => false,
        };
        Ok(if exists {
            unsupported_member_class(&name.text, name.span)
        } else {
            missing(name.span, &name.text)
        }
        .into())
    }

    /// Resolve the name of a class where only a type can occur. The span is that of the
    /// whole type.
    pub(super) fn resolve_class(self, name: &QualifiedName, span: Span) -> SemaResult<ClassType> {
        let first = name.qualifier.first().unwrap_or(&name.name);
        let simple = self.find_simple(&first.text, first.span)?;
        if name.qualifier.is_empty() {
            return simple.ok_or_else(|| missing(span, &first.text).into());
        }
        let segments: Vec<&Name> = name.segments().collect();
        let found = match simple {
            Some(class) => Some((class, 1)),
            None => self.find_by_package(&segments)?,
        };
        match found {
            Some((class, len)) if len == segments.len() => Ok(class),
            Some((class, len)) => Err(self.member_class(class, segments[len], false)?),
            None => Err(missing(span, &dotted(&segments)).into()),
        }
    }

    /// The class that a part of the dotted name `chain` names, whose first identifier
    /// is no variable, and the expression that is this part (JLS 25 §6.5.2).
    pub(super) fn resolve_qualifier(
        self,
        exprs: &ExprArena,
        chain: ExprId,
    ) -> SemaResult<(ClassType, ExprId)> {
        let mut root = chain;
        while let ExprKind::Select { qualifier, .. } = &exprs[root] {
            root = *qualifier;
        }
        let ExprKind::Name(first) = &exprs[root] else {
            panic!("the chain has only names");
        };
        if let Some(class) = self.find_simple(&first.text, first.span)? {
            return Ok((class, root));
        }
        let mut parts = Vec::new();
        let mut part = chain;
        while let ExprKind::Select { qualifier, name } = &exprs[part] {
            parts.push((name, part));
            part = *qualifier;
        }
        parts.push((first, root));
        parts.reverse();
        let segments: Vec<&Name> = parts.iter().map(|&(name, _)| name).collect();
        match self.find_by_package(&segments)? {
            Some((class, len)) => Ok((class, parts[len - 1].1)),
            None => Err(missing(first.span, &dotted(&segments)).into()),
        }
    }
}

fn preview(span: Span, name: &str) -> Diagnostic {
    Diagnostic::unsupported_semantic(
        span,
        format!("`{name}` is a preview class, which is unsupported"),
    )
}
