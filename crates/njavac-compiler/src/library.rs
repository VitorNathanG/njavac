//! The compiled classes that a program can use: those of the JDK, read from its image,
//! and those in the directories and archives of the class path.

mod access;
mod archive;
mod class_file;
mod class_path;
mod dispatch;
mod field_search;
mod generic;
mod hierarchy;
mod image;
mod inflate;
mod manifest;
mod members;
mod signature;
mod used;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use class_path::{ClassPath, FoundClass};
use image::Image;

use crate::fxhash::FxHashMap;
use crate::source_type::{JAVA_LANG_OBJECT, TypeTable};

pub(crate) use access::{Access, Body, MemberClass, Selection};
pub(crate) use class_file::{
    ACC_ABSTRACT, ACC_BRIDGE, ACC_FINAL, ACC_INTERFACE, ACC_MANDATED, ACC_NATIVE, ACC_PRIVATE,
    ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ACC_SYNCHRONIZED, ACC_SYNTHETIC, ACC_TRANSIENT,
    ACC_VARARGS, ACC_VOLATILE, BridgeCall, ClassFileRecord, ConstantRecord, DeclaredException,
    FieldRecord, InnerClassRecord, MethodRecord, Nesting, Origin, SearchStart,
};
pub(crate) use dispatch::JvmMethod;
pub(crate) use field_search::is_behind_synthetic;
pub(crate) use generic::{GenericElement, GenericType, ParsedLevelArguments, ParsedTypeArgument};
pub(crate) use hierarchy::{
    CapturedParameter, InducedPart, InducedTypes, NestedClass, SeenSupertype, SourceClasses,
    Supertype, View, Way, arguments_in_scope, bounds_of_parameter, bounds_with_types,
    can_lead_to_raw_type, conflicting_supertype, direct_supertypes, has_raw_chain, is_inherited,
    is_overridable, is_supertype, own_bounds_with_types, types_in_supertype, types_of_parameters,
    unknown_types,
};
#[cfg(test)]
pub(crate) use inflate::{checksum, inflate};
pub(crate) use members::{
    FieldPlace, Hierarchy, Member, MemberPosition, MethodPlace, NamedMethods, SeenType, methods,
};
pub(crate) use signature::{Element, ErasedType, MethodSignature, TypeParameter, TypeUse};
pub(crate) use used::UsedClasses;

pub(crate) const JAVA_LANG_CLASS: &str = "java/lang/Class";
pub(crate) const JAVA_LANG_VOID: &str = "java/lang/Void";
pub(crate) const JAVA_LANG_ASSERTION_ERROR: &str = "java/lang/AssertionError";
pub(crate) const JAVA_LANG_AUTO_CLOSEABLE: &str = "java/lang/AutoCloseable";
pub(crate) const JAVA_LANG_ITERABLE: &str = "java/lang/Iterable";
pub(crate) const JAVA_LANG_THROWABLE: &str = "java/lang/Throwable";
/// The interfaces of arrays (JLS 25 §4.10.3).
pub(crate) const CLONEABLE: &str = "java/lang/Cloneable";
pub(crate) const SERIALIZABLE: &str = "java/io/Serializable";
/// The module that declares `java.lang`.
const BASE_MODULE: &str = "java.base";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Class,
    Interface,
}

/// Why the library could not give an answer. It has no position in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryError {
    /// The image, class file, archive, or directory, or `None` if the failure is not in one.
    pub path: Option<PathBuf>,
    pub reason: String,
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(path) = &self.path {
            write!(f, "{}: ", path.display())?;
        }
        f.write_str(&self.reason)
    }
}

/// The classes of a JDK 25 and of a class path. Compilations, also in different threads,
/// can share one value, which keeps what it has decoded.
#[derive(Debug)]
pub struct Library {
    source: Source,
    opened: OnceLock<Result<Opened, String>>,
    class_path: ClassPath,
    classes: Known<Option<Arc<ClassFileRecord>>, LibraryError>,
    object: OnceLock<Arc<ClassFileRecord>>,
    object_of_interfaces: OnceLock<Arc<ClassFileRecord>>,
}

type Lookup<T, E = String> = Result<T, E>;

/// The answers that were already found, by name.
#[derive(Debug)]
struct Known<T, E = String>(Mutex<FxHashMap<String, Lookup<T, E>>>);

impl<T, E> Default for Known<T, E> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone, E: Clone> Known<T, E> {
    /// The answer for `name`, which `find` gives the first time. Threads that ask for
    /// one name at the same time get equal answers.
    fn get(&self, name: &str, find: impl FnOnce() -> Lookup<T, E>) -> Lookup<T, E> {
        let known = self.lock().get(name).cloned();
        known.unwrap_or_else(|| {
            let found = find();
            self.lock().entry(name.to_owned()).or_insert(found).clone()
        })
    }

    fn lock(&self) -> MutexGuard<'_, FxHashMap<String, Lookup<T, E>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug)]
enum Source {
    Image(PathBuf),
    Missing(String),
}

#[derive(Debug)]
struct Opened {
    image: Image,
    modules: Known<Arc<Module>>,
    /// The module that has classes in each package.
    packages: Known<Option<Arc<Module>>>,
}

#[derive(Debug)]
struct Module {
    name: String,
    /// The packages that code outside any module can use, or `None` if the module is
    /// only resolved on request.
    visible: Option<Vec<String>>,
}

impl Opened {
    fn module(&self, name: &str) -> Lookup<Arc<Module>> {
        self.modules.get(name, || {
            let descriptor = self
                .image
                .class_file(name, "", "module-info")?
                .ok_or_else(|| format!("the image has no module {name}"))?;
            let visible = class_file::read_visible_packages(&descriptor, name)
                .map_err(|reason| format!("module {name}: {reason}"))?;
            Ok(Arc::new(Module {
                name: name.to_owned(),
                visible,
            }))
        })
    }

    /// The module with classes in `package`, whose name has slashes.
    fn module_of(&self, package: &str) -> Lookup<Option<Arc<Module>>> {
        self.packages.get(package, || {
            let module = self
                .image
                .module_of(&package.replace('/', "."))
                .map_err(|reason| format!("package {package}: {reason}"))?;
            module.map(|module| self.module(&module)).transpose()
        })
    }

    fn read(&self, name: &str) -> Lookup<Option<Arc<ClassFileRecord>>> {
        let Some((package, base)) = name.rsplit_once('/') else {
            return Ok(None);
        };
        // A program has the classes of the modules that are resolved without a request.
        let Some(module) = self.module_of(package)?.filter(|it| it.visible.is_some()) else {
            return Ok(None);
        };
        let Some(bytes) = self.image.class_file(&module.name, package, base)? else {
            return Ok(None);
        };
        let class = class_file::read_class(&bytes, Origin::Jdk)?;
        if class.name != name {
            return Err(format!("the class file declares {}", class.name));
        }
        Ok(Some(Arc::new(class)))
    }
}

impl Library {
    /// The image at `path`, which is opened when a class is first needed.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::from_source(Source::Image(path.into()))
    }

    /// A library that fails with `reason` when a class is needed.
    pub fn missing(reason: impl Into<String>) -> Self {
        Self::from_source(Source::Missing(reason.into()))
    }

    fn from_source(source: Source) -> Self {
        Self {
            source,
            opened: OnceLock::new(),
            class_path: ClassPath::default(),
            classes: Known::default(),
            object: OnceLock::new(),
            object_of_interfaces: OnceLock::new(),
        }
    }

    /// Add the classes in the directories and JAR files at `paths`, of which the first
    /// one that has a class counts. Nothing is read before a name is looked up.
    #[must_use]
    pub fn with_class_path(self, paths: Vec<PathBuf>) -> Self {
        Self {
            class_path: ClassPath::new(paths),
            classes: Known::default(),
            ..self
        }
    }

    fn opened(&self) -> Result<&Opened, LibraryError> {
        self.opened
            .get_or_init(|| match &self.source {
                Source::Image(path) => open(path),
                Source::Missing(reason) => Err(reason.clone()),
            })
            .as_ref()
            .map_err(|reason| self.error(reason.clone()))
    }

    pub(crate) fn error(&self, reason: String) -> LibraryError {
        let path = match &self.source {
            Source::Image(path) => Some(path.clone()),
            Source::Missing(_) => None,
        };
        LibraryError { path, reason }
    }

    /// A failure that the class file of `class` causes.
    pub(crate) fn error_of(&self, class: &str, reason: String) -> LibraryError {
        match self.on_class_path(class) {
            Ok(Some(found)) => LibraryError {
                path: Some(found.path()),
                reason,
            },
            _ => self.error(reason),
        }
    }

    /// The class with the binary name `name`, with slashes, or `None` if the library has no such
    /// class, for a compilation that has the classes in `types`.
    ///
    /// A name in a class file never means a local or anonymous class of the source, or one in it,
    /// whose scope is a block (JLS 25 §6.3). A class file that has such a name in a declaration is
    /// an error, so that each other function can take a name from a class file for the source class
    /// that has it.
    pub(crate) fn find_beside(
        &self,
        types: &TypeTable,
        name: &str,
    ) -> Result<Option<Arc<ClassFileRecord>>, LibraryError> {
        let found = self.find(name)?;
        let mut names = found.iter().flat_map(|it| &it.local_names);
        match names.find(|it| types.is_named_in_local(it)) {
            Some(local) => {
                let reason =
                    format!("{name}: the class file names {local}, a local class of the source");
                Err(self.error_of(name, reason))
            }
            None => Ok(found),
        }
    }

    /// `find_beside` for a class that another class names, so that its absence is a failure.
    pub(crate) fn require_beside(
        &self,
        types: &TypeTable,
        name: &str,
    ) -> Result<Arc<ClassFileRecord>, LibraryError> {
        self.find_beside(types, name)?
            .ok_or_else(|| self.missing_class(name))
    }

    /// The class with the binary name `name`, whatever a compilation declares.
    pub(crate) fn find(&self, name: &str) -> Result<Option<Arc<ClassFileRecord>>, LibraryError> {
        self.classes.get(name, || {
            if let Some(found) = self.on_class_path(name)? {
                return Ok(Some(Arc::new(found.read()?)));
            }
            let found = self.opened()?.read(name);
            found.map_err(|reason| self.error(format!("{name}: {reason}")))
        })
    }

    pub(crate) fn has_class_path(&self) -> bool {
        !self.class_path.is_empty()
    }

    /// The class file on the class path for the class with the binary name `name`. The
    /// loader of an application takes the classes in a package of the JDK from the JDK
    /// alone, so the class path has none there. This asks the JDK only if there is a file.
    fn on_class_path<'a>(&'a self, name: &'a str) -> Result<Option<FoundClass<'a>>, LibraryError> {
        // A damaged class file can have such a name. It would find a class of the unnamed package,
        // or lead out of the directories.
        if name.starts_with('/') {
            return Ok(None);
        }
        let (package, base) = name.rsplit_once('/').unwrap_or(("", name));
        let found = self.class_path.find(package, base)?;
        Ok(match found {
            Some(_) if self.is_jdk_package(package)? => None,
            found => found,
        })
    }

    /// Whether the class with the binary name `name` is taken from the class path.
    pub(crate) fn is_on_class_path(&self, name: &str) -> Result<bool, LibraryError> {
        Ok(self.on_class_path(name)?.is_some())
    }

    /// Whether the JDK alone has the classes of `package`.
    pub(crate) fn is_jdk_package(&self, package: &str) -> Result<bool, LibraryError> {
        let has_classes = |module: Arc<Module>| module.visible.is_some();
        Ok(!package.is_empty() && self.module_of(package)?.is_some_and(has_classes))
    }

    fn module_of(&self, package: &str) -> Result<Option<Arc<Module>>, LibraryError> {
        let module = self.opened()?.module_of(package);
        module.map_err(|reason| self.error(reason))
    }

    /// Whether code outside any module can use the classes that the JDK has in `package`,
    /// whose name has slashes (JLS 25 §7.4.3).
    pub(crate) fn is_visible_jdk_package(&self, package: &str) -> Result<bool, LibraryError> {
        let module = self.module_of(package)?;
        let visible = module.as_ref().and_then(|module| module.visible.as_ref());
        Ok(visible.is_some_and(|visible| visible.iter().any(|it| it == package)))
    }

    /// Whether the class path has classes in `package`, whose name has slashes.
    pub(crate) fn is_class_path_package(&self, package: &str) -> Result<bool, LibraryError> {
        Ok(self.class_path.has_package(package)? && !self.is_jdk_package(package)?)
    }

    /// Whether `java.lang` has a public top-level class with the simple name `name`
    /// (JLS 25 §7.3).
    pub fn has_implicit_import(&self, name: &str) -> Result<bool, LibraryError> {
        let class = self.find(&format!("java/lang/{name}"))?;
        Ok(class.is_some_and(|class| class.is_public_top_level()))
    }

    /// The class `Object`, which every class has as a supertype.
    pub(crate) fn object(&self) -> Result<&Arc<ClassFileRecord>, LibraryError> {
        if let Some(known) = self.object.get() {
            return Ok(known);
        }
        let found = self.require(JAVA_LANG_OBJECT)?;
        Ok(self.object.get_or_init(|| found))
    }

    /// The members of `Object` that an interface without direct superinterfaces has.
    fn object_of_interfaces(&self) -> Result<&Arc<ClassFileRecord>, LibraryError> {
        let object = self.object()?;
        let of_interfaces = &self.object_of_interfaces;
        Ok(of_interfaces.get_or_init(|| Arc::new(object.members_of_interfaces())))
    }

    /// The class and its supertypes, of which `Object` is the last one.
    pub(crate) fn supertypes(
        &self,
        class: &Arc<ClassFileRecord>,
        source: SourceClasses<'_>,
    ) -> Result<Vec<Supertype>, LibraryError> {
        hierarchy::supertypes(self, class, source, None)
    }

    /// The class that an intersection type induces, and its supertypes, which it names as `induced`
    /// tells: first the superclass and then the interfaces.
    pub(crate) fn supertypes_of_induced(
        &self,
        class: &Arc<ClassFileRecord>,
        source: SourceClasses<'_>,
        induced: &InducedTypes,
    ) -> Result<Vec<Supertype>, LibraryError> {
        hierarchy::supertypes(self, class, source, Some(induced))
    }

    /// How a type of `class` without type arguments sees its class (JLS 25 §4.8): as raw if the
    /// class or one of its enclosing instances has type parameters. It is not decided if none is
    /// known to have some and the class file of one is missing.
    pub(crate) fn view_without_arguments(
        &self,
        class: NestedClass<'_>,
        source: SourceClasses<'_>,
    ) -> Result<View, LibraryError> {
        hierarchy::view_without_arguments(self, class, source)
    }

    /// Whether each type with type arguments in `ty`, which a class file names, has as many as its
    /// class and the enclosing instances of it have type parameters. Missing classes count
    /// as fitting.
    pub(crate) fn has_fitting_arguments(
        &self,
        ty: &GenericType,
        source: SourceClasses<'_>,
    ) -> Result<bool, LibraryError> {
        hierarchy::has_fitting_arguments(self, source, ty)
    }

    /// Whether an inner class is a member of a class with type parameters, directly or through
    /// other inner classes.
    pub(crate) fn is_in_generic_class(
        &self,
        class: NestedClass<'_>,
        source: SourceClasses<'_>,
    ) -> Result<bool, LibraryError> {
        hierarchy::is_in_generic_class(self, class, source)
    }

    pub(crate) fn too_many_classes(&self) -> LibraryError {
        self.error("the program uses too many classes".to_owned())
    }

    pub(crate) fn too_many_type_arguments(&self) -> LibraryError {
        self.error("the program uses too many type arguments".to_owned())
    }

    /// A class that another class names, so that its absence is a failure.
    pub(crate) fn require(&self, name: &str) -> Result<Arc<ClassFileRecord>, LibraryError> {
        self.find(name)?.ok_or_else(|| self.missing_class(name))
    }

    /// Check that a direct supertype of `subtype` is a class or an interface as `kind` says. The
    /// class that an intersection type induces can extend a `final` class (JLS 25 §4.9).
    fn check_kind(
        &self,
        subtype: &ClassFileRecord,
        class: &ClassFileRecord,
        kind: Kind,
    ) -> Result<(), LibraryError> {
        let what = match (kind, class.is_interface()) {
            (Kind::Class, true) => "a class extends the interface",
            (Kind::Class, false)
                if class.flags & ACC_FINAL != 0 && subtype.origin != Origin::Induced =>
            {
                "a class extends the final class"
            }
            (Kind::Interface, false) => "a class is used as an interface",
            _ => return Ok(()),
        };
        Err(self.error_of(&class.name, format!("{}: {what}", class.name)))
    }

    fn missing_class(&self, name: &str) -> LibraryError {
        let reason = format!("{name}: the class is missing");
        if self.has_class_path() {
            LibraryError { path: None, reason }
        } else {
            self.error(reason)
        }
    }

    /// Whether code outside any module can use the members of a value of `class`, for which
    /// the code has `access` (JLS 25 §6.6.1). The JDK must export its package.
    pub(crate) fn is_accessible(
        &self,
        class: &str,
        access: Access<'_>,
    ) -> Result<bool, LibraryError> {
        let record = self.require(class)?;
        let is_permitted = match record.own_inner_class() {
            Some(own) => {
                let own = record.member_class(own);
                own.is_some_and(|it| access.permits_member_class(it))
            }
            None => access.permits(&record, record.flags),
        };
        Ok(is_permitted
            && (record.origin == Origin::ClassPath
                || self.is_visible_jdk_package(record.package())?))
    }
}

fn open(path: &Path) -> Result<Opened, String> {
    let opened = Opened {
        image: Image::open(path)?,
        modules: Known::default(),
        packages: Known::default(),
    };
    opened.module(BASE_MODULE)?;
    Ok(opened)
}
