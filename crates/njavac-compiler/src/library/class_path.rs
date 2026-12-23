//! Class files in directories and archives.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::archive::{Archive, OpenError};
use super::class_file::{self, ClassFileRecord, Origin};
use super::{Known, LibraryError};

/// Directories that have a subdirectory for each part of a package name, and archives
/// with such directories. A class is taken from the first entry that has it. Each package
/// is listed at most once, so files that are added or removed later are not seen.
#[derive(Debug, Default)]
pub(super) struct ClassPath {
    paths: Vec<PathBuf>,
    entries: OnceLock<Result<Vec<Entry>, LibraryError>>,
    packages: Known<Arc<Package>, LibraryError>,
}

/// The classes of a package with the position of the entry that has the file. The names
/// are compared exactly also if the file system ignores case.
type Package = HashMap<String, usize>;

#[derive(Debug)]
enum Entry {
    Directory(PathBuf),
    Archive(Archive),
}

/// A class file on the class path.
pub(super) struct FoundClass<'a> {
    entry: &'a Entry,
    package: &'a str,
    name: &'a str,
}

impl ClassPath {
    pub(super) fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            ..Self::default()
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Whether `package`, whose name has slashes, has a class file.
    pub(super) fn has_package(&self, package: &str) -> Result<bool, LibraryError> {
        Ok(!self.is_empty() && !self.package(package)?.is_empty())
    }

    /// The class file for the class `name` of `package`.
    pub(super) fn find<'a>(
        &'a self,
        package: &'a str,
        name: &'a str,
    ) -> Result<Option<FoundClass<'a>>, LibraryError> {
        if self.is_empty() {
            return Ok(None);
        }
        let position = self.package(package)?.get(name).copied();
        let entries = self.entries()?;
        Ok(position.map(|position| FoundClass {
            entry: &entries[position],
            package,
            name,
        }))
    }

    fn package(&self, package: &str) -> Result<Arc<Package>, LibraryError> {
        self.packages.get(package, || {
            let mut found = Package::new();
            for (position, entry) in self.entries()?.iter().enumerate() {
                match entry {
                    Entry::Directory(directory) => {
                        let directory = package_directory(directory, package);
                        list(&directory, position, &mut found)
                            .map_err(|error| failure(&directory, error.to_string()))?;
                    }
                    Entry::Archive(archive) => {
                        for name in archive.classes(package) {
                            found.entry(name.to_owned()).or_insert(position);
                        }
                    }
                }
            }
            Ok(Arc::new(found))
        })
    }

    fn entries(&self) -> Result<&[Entry], LibraryError> {
        let entries = self.entries.get_or_init(|| open(&self.paths));
        entries.as_deref().map_err(Clone::clone)
    }
}

impl FoundClass<'_> {
    /// The path of the class file or of the archive that has it.
    pub(super) fn path(&self) -> PathBuf {
        match self.entry {
            Entry::Directory(directory) => {
                let directory = package_directory(directory, self.package);
                directory.join(format!("{}.class", self.name))
            }
            Entry::Archive(archive) => archive.path().to_path_buf(),
        }
    }

    /// Read the class file, which has to declare the class that was looked up.
    pub(super) fn read(&self) -> Result<ClassFileRecord, LibraryError> {
        let name = match self.package {
            "" => self.name.to_owned(),
            package => format!("{package}/{}", self.name),
        };
        let bytes = match self.entry {
            Entry::Directory(_) => std::fs::read(self.path()).map_err(|error| error.to_string()),
            Entry::Archive(archive) => archive.read(self.package, self.name),
        };
        let class = bytes.and_then(|bytes| {
            let class = class_file::read_class(&bytes, Origin::ClassPath)?;
            if class.name == name {
                Ok(class)
            } else {
                Err(format!("the class file declares {}", class.name))
            }
        });
        class.map_err(|reason| match self.entry {
            Entry::Directory(_) => failure(&self.path(), reason),
            Entry::Archive(_) => failure(&self.path(), format!("{name}: {reason}")),
        })
    }
}

/// The directories and archives at `paths`. Each archive is followed by the entries that
/// its manifest names. Paths where nothing exists are ignored, and so are other files
/// unless their names promise an archive.
fn open(paths: &[PathBuf]) -> Result<Vec<Entry>, LibraryError> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let given = paths.iter().rev();
    let mut waiting: Vec<_> = given.map(|path| (path.clone(), false)).collect();
    while let Some((path, is_named)) = waiting.pop() {
        let (Ok(metadata), Ok(identity)) = (std::fs::metadata(&path), path.canonicalize()) else {
            continue;
        };
        if !seen.insert(identity.clone()) {
            continue;
        }
        if metadata.is_dir() {
            entries.push(Entry::Directory(path));
        } else if metadata.is_file() {
            let archive = match Archive::open(path.clone()) {
                Ok(archive) => archive,
                Err(OpenError::NotAnArchive) if !is_archive_name(&path) => continue,
                Err(OpenError::NotAnArchive) => {
                    return Err(failure(&path, "the file is not a JAR file".into()));
                }
                Err(OpenError::Failed(reason)) => return Err(failure(&path, reason)),
            };
            // The class loader resolves the links of a path that is given to it, but not
            // those of one that a manifest names.
            let base = if is_named { &path } else { &identity };
            for url in archive.manifest.class_path.iter().rev() {
                let named = resolve(base, url).map_err(|reason| failure(&path, reason))?;
                // The class loader does not look which of the two exists.
                let named = named.filter(|(named, is_directory)| *is_directory == named.is_dir());
                waiting.extend(named.map(|(named, _)| (named, true)));
            }
            entries.push(Entry::Archive(archive));
        }
    }
    Ok(entries)
}

fn is_archive_name(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default();
    extension.eq_ignore_ascii_case("jar") || extension.eq_ignore_ascii_case("zip")
}

/// The schemes that the JDK knows besides `file`. An archive that names a URL with another
/// one is not used at all.
const SCHEMES: [&str; 7] = ["http", "https", "ftp", "jar", "jrt", "jmod", "mailto"];

/// The path to which a URL in the manifest of the archive `base` refers, and whether it
/// has the form of a directory, or `None` if it is not that of a file. The segment `..`
/// removes the one before it, also that of a link.
fn resolve(base: &Path, url: &str) -> Result<Option<(PathBuf, bool)>, String> {
    let malformed = || format!("the manifest has the malformed URL {url}");
    let is_scheme = |text: &str| {
        text.starts_with(|first: char| first.is_ascii_alphabetic())
            && text
                .bytes()
                .all(|it| it.is_ascii_alphanumeric() || b"+-.".contains(&it))
    };
    let path = match url.split_once(':') {
        Some((scheme, path)) if scheme.eq_ignore_ascii_case("file") => path,
        Some((scheme, _)) if is_scheme(scheme) => {
            let is_known = SCHEMES.iter().any(|it| scheme.eq_ignore_ascii_case(it));
            return is_known.then_some(None).ok_or_else(malformed);
        }
        _ => url,
    };
    let path = match path.strip_prefix("//") {
        Some(rest) => match rest.find('/') {
            Some(end) if matches!(&rest[..end], "" | "localhost") => &rest[end..],
            _ => return Ok(None),
        },
        None => path,
    };
    let path = path.split_once('#').map_or(path, |(path, _)| path);
    if path.is_empty() {
        return Ok(None);
    }
    let mut resolved = match path.starts_with('/') {
        true => PathBuf::from("/"),
        false => base.parent().unwrap_or(base).to_path_buf(),
    };
    let mut is_directory = false;
    for segment in path.split('/') {
        is_directory = matches!(segment, "" | "." | "..");
        match segment {
            "" | "." => {}
            ".." => {
                resolved.pop();
            }
            _ => {
                let name = unescape(segment);
                let name = name.ok_or_else(malformed)?;
                let name = Path::new(OsStr::from_bytes(&name));
                // An escaped slash or dot is part of a path to the file system.
                resolved.extend(name.components().filter(|it| *it != Component::RootDir));
            }
        }
    }
    Ok(Some((resolved, is_directory)))
}

/// Replace the percent escapes of a URL, or give `None` if one is malformed.
fn unescape(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let mut digit = || (rest.next()? as char).to_digit(16);
                (digit()? << 4 | digit()?) as u8
            }
            _ => byte,
        });
    }
    Some(bytes)
}

fn package_directory(directory: &Path, package: &str) -> PathBuf {
    // Joining an empty name would add a slash to the path.
    match package {
        "" => directory.to_path_buf(),
        _ => directory.join(package),
    }
}

fn failure(path: &Path, reason: String) -> LibraryError {
    LibraryError {
        path: Some(path.to_path_buf()),
        reason,
    }
}

/// Add the classes with a file in a directory, which can be absent, to those found.
fn list(directory: &Path, position: usize, found: &mut Package) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(directory) {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(());
        }
        entries => entries?,
    };
    for entry in entries {
        let file = entry?.file_name();
        if let Some(name) = file.to_str().and_then(|file| file.strip_suffix(".class"))
            && is_identifier(name)
        {
            found.entry(name.to_owned()).or_insert(position);
        }
    }
    Ok(())
}

/// Whether a class can have this name, unlike `package-info`.
pub(super) fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && !name.contains(['-', '.'])
}
