//! Class files in directories.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::class_file::{self, ClassFileRecord, Origin};
use super::{Known, LibraryError};

/// Directories that have a subdirectory for each part of a package name. A class is
/// taken from the first one that has it. Each package is listed at most once, so later
/// changes of the directories have no effect.
#[derive(Debug, Default)]
pub(super) struct ClassPath {
    directories: Vec<PathBuf>,
    packages: Known<Arc<Package>, LibraryError>,
}

/// The classes of a package with the position of the directory that has the file. The
/// names are compared exactly also if the file system ignores case.
type Package = HashMap<String, usize>;

impl ClassPath {
    pub(super) fn new(directories: Vec<PathBuf>) -> Self {
        Self {
            directories,
            packages: Known::default(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.directories.is_empty()
    }

    /// Whether `package`, whose name has slashes, has a class file.
    pub(super) fn has_package(&self, package: &str) -> Result<bool, LibraryError> {
        Ok(!self.is_empty() && !self.package(package)?.is_empty())
    }

    /// The path of the class file for the class `name` of `package`.
    pub(super) fn file(&self, package: &str, name: &str) -> Result<Option<PathBuf>, LibraryError> {
        if self.is_empty() {
            return Ok(None);
        }
        let position = self.package(package)?.get(name).copied();
        Ok(position.map(|position| {
            let directory = self.package_directory(position, package);
            directory.join(format!("{name}.class"))
        }))
    }

    fn package(&self, package: &str) -> Result<Arc<Package>, LibraryError> {
        self.packages.get(package, || {
            let mut found = Package::new();
            for position in 0..self.directories.len() {
                let directory = self.package_directory(position, package);
                list(&directory, position, &mut found)
                    .map_err(|error| failure(&directory, &error))?;
            }
            Ok(Arc::new(found))
        })
    }

    fn package_directory(&self, position: usize, package: &str) -> PathBuf {
        let directory = &self.directories[position];
        // Joining an empty name would add a slash to the path.
        match package {
            "" => directory.clone(),
            _ => directory.join(package),
        }
    }
}

fn failure(path: &Path, error: &std::io::Error) -> LibraryError {
    LibraryError {
        path: Some(path.to_path_buf()),
        reason: error.to_string(),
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
fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && !name.contains(['-', '.'])
}

/// Read the class file at `path`, which has to declare the class `name`.
pub(super) fn read(path: &Path, name: &str) -> Result<ClassFileRecord, LibraryError> {
    let bytes = std::fs::read(path).map_err(|error| failure(path, &error))?;
    let class = class_file::read_class(&bytes, Origin::ClassPath).and_then(|class| {
        if class.name == name {
            Ok(class)
        } else {
            Err(format!("the class file declares {}", class.name))
        }
    });
    class.map_err(|reason| LibraryError {
        path: Some(path.to_path_buf()),
        reason,
    })
}
