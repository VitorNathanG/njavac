//! The classes of the JDK that a program can use, read from its image.

mod class_file;
mod hierarchy;
mod image;
mod signature;
mod used;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use image::Image;

pub(crate) use class_file::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC,
    ClassFileRecord, ConstantRecord, FieldRecord, InnerClassRecord, MethodRecord,
};
pub(crate) use hierarchy::{Member, Supertype, methods};
pub(crate) use signature::{Element, ErasedType, Primitive, TypeParameter, TypeUse};
pub use used::LibraryClassId;
pub(crate) use used::UsedClasses;

pub(crate) const JAVA_LANG_OBJECT: &str = "java/lang/Object";
pub(crate) const JAVA_LANG_STRING: &str = "java/lang/String";
/// The interfaces of arrays (JLS 25 §4.10.3).
pub(crate) const CLONEABLE: &str = "java/lang/Cloneable";
pub(crate) const SERIALIZABLE: &str = "java/io/Serializable";
/// The module that declares `java.lang`.
const BASE_MODULE: &str = "java.base";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Class,
    Interface,
}

/// Why the library could not give an answer. This is no error of the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryError {
    /// The image, or `None` if none was given.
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

/// The classes of a JDK 25. Compilations, also in different threads, can share one
/// value, which keeps what it has decoded.
#[derive(Debug)]
pub struct Library {
    source: Source,
    opened: OnceLock<Result<Opened, String>>,
    classes: Known<Option<Arc<ClassFileRecord>>>,
}

type Lookup<T> = Result<T, String>;

/// The answers that were already found, by name.
#[derive(Debug)]
struct Known<T>(Mutex<HashMap<String, Lookup<T>>>);

impl<T> Default for Known<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> Known<T> {
    /// The answer for `name`, which `find` gives the first time. Threads that ask for
    /// one name at the same time get equal answers.
    fn get(&self, name: &str, find: impl FnOnce() -> Lookup<T>) -> Lookup<T> {
        let known = self.lock().get(name).cloned();
        known.unwrap_or_else(|| {
            let found = find();
            self.lock().entry(name.to_owned()).or_insert(found).clone()
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Lookup<T>>> {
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
    /// The packages that code outside any module can use.
    visible: Vec<String>,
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
        let Some(module) = self.module_of(package)? else {
            return Ok(None);
        };
        let Some(bytes) = self.image.class_file(&module.name, package, base)? else {
            return Ok(None);
        };
        let class = class_file::read_class(&bytes)?;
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
            classes: Known::default(),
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

    fn error(&self, reason: String) -> LibraryError {
        let path = match &self.source {
            Source::Image(path) => Some(path.clone()),
            Source::Missing(_) => None,
        };
        LibraryError { path, reason }
    }

    /// The class with the binary name `name`, with slashes, or `None` if the library
    /// has no such class.
    pub(crate) fn find(&self, name: &str) -> Result<Option<Arc<ClassFileRecord>>, LibraryError> {
        let opened = self.opened()?;
        self.classes
            .get(name, || opened.read(name))
            .map_err(|reason| self.error(format!("{name}: {reason}")))
    }

    /// Whether code outside any module can use the classes of `package`, whose name has
    /// slashes (JLS 25 §7.4.3).
    pub(crate) fn is_visible_package(&self, package: &str) -> Result<bool, LibraryError> {
        let module = self.opened()?.module_of(package);
        let module = module.map_err(|reason| self.error(reason))?;
        Ok(module.is_some_and(|module| module.visible.iter().any(|it| it == package)))
    }

    /// Whether `java.lang` has a public top-level class with the simple name `name`
    /// (JLS 25 §7.3).
    pub fn has_implicit_import(&self, name: &str) -> Result<bool, LibraryError> {
        let class = self.find(&format!("java/lang/{name}"))?;
        Ok(class.is_some_and(|class| class.is_public_top_level()))
    }

    /// A class that another class names, so that its absence is a failure.
    pub(crate) fn require(&self, name: &str) -> Result<Arc<ClassFileRecord>, LibraryError> {
        self.find(name)?.ok_or_else(|| self.missing_class(name))
    }

    /// A direct supertype, which must be a class or an interface as `kind` says.
    fn require_kind(&self, name: &str, kind: Kind) -> Result<Arc<ClassFileRecord>, LibraryError> {
        let class = self.require(name)?;
        match (kind, class.is_interface()) {
            (Kind::Class, true) => {
                Err(self.error(format!("{name}: a class extends the interface")))
            }
            (Kind::Class, false) if class.flags & ACC_FINAL != 0 => {
                Err(self.error(format!("{name}: a class extends the final class")))
            }
            (Kind::Interface, false) => {
                Err(self.error(format!("{name}: a class is used as an interface")))
            }
            _ => Ok(class),
        }
    }

    fn missing_class(&self, name: &str) -> LibraryError {
        self.error(format!("{name}: the class is missing"))
    }

    /// Whether code outside any module can use `class`: a `public` top-level class of a
    /// visible package, or a `public` member class of an accessible class (JLS 25
    /// §6.6.1).
    pub(crate) fn is_accessible(&self, class: &str) -> Result<bool, LibraryError> {
        let mut record = self.require(class)?;
        let mut inner = vec![record.name.clone()];
        while let Some(entry) = record.own_inner_class() {
            let Some(outer) = entry
                .outer
                .as_deref()
                .filter(|_| entry.flags & ACC_PUBLIC != 0)
            else {
                return Ok(false);
            };
            if inner.iter().any(|it| it == outer) {
                return Err(self.error(format!("{outer}: the class encloses itself")));
            }
            inner.push(outer.to_owned());
            record = self.require(outer)?;
        }
        Ok(record.flags & ACC_PUBLIC != 0 && self.is_visible_package(record.package())?)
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
