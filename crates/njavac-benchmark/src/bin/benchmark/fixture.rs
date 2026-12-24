use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use njavac::SourceUnit;

/// One program: a source file, or all source files below one directory. A directory
/// is a fixture if it directly contains a source file with its own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Fixture {
    pub path: PathBuf,
    /// The simple name of the main source file, and of the class that is run.
    pub name: String,
    /// The source files in the order of their paths.
    pub files: Vec<PathBuf>,
}

impl Fixture {
    /// The fixture at `path`, a source file or a directory.
    pub(super) fn at(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            return Self::directory(path, &read_directory(path)?)?.ok_or_else(|| {
                format!(
                    "{} is not a fixture: it contains no source file with its own name",
                    path.display()
                )
            });
        }
        if !path.is_file() || !is_java(path) {
            return Err(format!("no such fixture: {}", path.display()));
        }
        for directory in path.ancestors().skip(1) {
            let directory = match directory {
                empty if empty.as_os_str().is_empty() => Path::new("."),
                directory => directory,
            };
            if directory_name(directory, &read_directory(directory)?)?.is_some() {
                return Err(format!(
                    "{} belongs to the directory fixture {}",
                    path.display(),
                    directory.display()
                ));
            }
        }
        Self::file(path)
    }

    fn file(path: &Path) -> Result<Self, String> {
        let name = path
            .file_stem()
            .and_then(OsStr::to_str)
            .ok_or_else(|| format!("{} has no UTF-8 filename", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            name: name.to_owned(),
            files: vec![path.to_path_buf()],
        })
    }

    fn directory(path: &Path, entries: &Entries) -> Result<Option<Self>, String> {
        let Some(name) = directory_name(path, entries)? else {
            return Ok(None);
        };
        let mut files = Vec::new();
        collect_sources(entries, &mut files)?;
        files.sort();
        Ok(Some(Self {
            path: path.to_path_buf(),
            name,
            files,
        }))
    }
}

/// All fixtures under `root` in path order.
pub(super) fn discover(root: &Path) -> Result<Vec<Fixture>, String> {
    let mut fixtures = Vec::new();
    collect(root, &mut fixtures)?;
    fixtures.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(fixtures)
}

fn collect(directory: &Path, fixtures: &mut Vec<Fixture>) -> Result<(), String> {
    let entries = read_directory(directory)?;
    if let Some(fixture) = Fixture::directory(directory, &entries)? {
        fixtures.push(fixture);
        return Ok(());
    }
    for path in &entries.directories {
        collect(path, fixtures)?;
    }
    for path in &entries.sources {
        fixtures.push(Fixture::file(path)?);
    }
    Ok(())
}

fn collect_sources(entries: &Entries, files: &mut Vec<PathBuf>) -> Result<(), String> {
    files.extend_from_slice(&entries.sources);
    for directory in &entries.directories {
        collect_sources(&read_directory(directory)?, files)?;
    }
    Ok(())
}

/// The name of `directory` if one of its source files has the same name.
fn directory_name(directory: &Path, entries: &Entries) -> Result<Option<String>, String> {
    let real = std::fs::canonicalize(directory)
        .map_err(|error| format!("cannot resolve {}: {error}", directory.display()))?;
    Ok(real
        .file_name()
        .and_then(OsStr::to_str)
        .filter(|name| {
            entries
                .sources
                .iter()
                .any(|source| source.file_stem() == Some(OsStr::new(name)))
        })
        .map(str::to_owned))
}

struct Entries {
    directories: Vec<PathBuf>,
    sources: Vec<PathBuf>,
}

fn read_directory(directory: &Path) -> Result<Entries, String> {
    let context = |error| format!("cannot read {}: {error}", directory.display());
    let mut entries = Entries {
        directories: Vec::new(),
        sources: Vec::new(),
    };
    for entry in std::fs::read_dir(directory).map_err(context)? {
        let entry = entry.map_err(context)?;
        let file_type = entry.file_type().map_err(context)?;
        let path = entry.path();
        if file_type.is_dir() {
            entries.directories.push(path);
        } else if file_type.is_file() && is_java(&path) {
            entries.sources.push(path);
        }
    }
    entries.directories.sort();
    entries.sources.sort();
    Ok(entries)
}

fn is_java(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "java")
}

/// The loaded source files of one fixture.
pub(super) struct Sources(Vec<SourceFile>);

struct SourceFile {
    path: String,
    text: String,
}

impl Sources {
    pub(super) fn load(fixture: &Fixture) -> Result<Self, String> {
        let load = |path: &PathBuf| {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            Ok(SourceFile {
                path: path.display().to_string(),
                text,
            })
        };
        fixture
            .files
            .iter()
            .map(load)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub(super) fn units(&self) -> Vec<SourceUnit<'_>> {
        self.0
            .iter()
            .map(|file| SourceUnit {
                source: &file.text,
                source_file: &file.path,
            })
            .collect()
    }
}
