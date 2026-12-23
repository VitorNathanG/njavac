//! Class files in a JAR file or another ZIP archive.

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use super::class_path::is_identifier;
use super::inflate::{checksum, inflate};
use super::manifest::{self, Manifest};

const MANIFEST: &str = "META-INF/MANIFEST.MF";
const VERSIONS: &str = "META-INF/versions/";
/// The versions of a multi-release archive that the class loader of a JDK 25 uses.
const USED_VERSIONS: std::ops::RangeInclusive<u8> = 8..=25;

const END_SIGNATURE: &[u8] = b"PK\x05\x06";
const END_LEN: usize = 22;
const MAX_COMMENT_LEN: usize = 0xffff;
/// The records that an archive with 64-bit fields has before the end record.
const LARGE_END_SIGNATURE: &[u8] = b"PK\x06\x06";
const LARGE_END_LEN: usize = 56;
const LOCATOR_SIGNATURE: &[u8] = b"PK\x06\x07";
const LOCATOR_LEN: usize = 20;
const RECORD_SIGNATURE: &[u8] = b"PK\x01\x02";
const RECORD_LEN: usize = 46;
const MAX_RECORD_LEN: usize = 0xffff;
const LOCAL_SIGNATURE: &[u8] = b"PK\x03\x04";
const LOCAL_LEN: usize = 30;
/// The kind of extra field with the 64-bit values of an entry.
const LARGE_FIELDS: u16 = 1;

const ENCRYPTED: u16 = 1;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// More than a class file or a manifest needs.
const MAX_CONTENT_LEN: u64 = 64 << 20;

/// The directory of an archive. The file is not kept open, since a class path can have
/// more archives than a process can have open files.
#[derive(Debug)]
pub(super) struct Archive {
    path: PathBuf,
    file_len: u64,
    /// The bytes before the archive, to which its offsets do not refer.
    start: u64,
    directory_start: u64,
    directory: Vec<u8>,
    packages: HashMap<String, Vec<ClassEntry>>,
    pub manifest: Manifest,
}

/// A class file in a package.
#[derive(Clone, Copy, Debug)]
struct ClassEntry {
    /// The version directory that has it, or zero.
    version: u8,
    /// The position of its record in the directory.
    record: usize,
}

#[derive(Debug)]
pub(super) enum OpenError {
    NotAnArchive,
    Failed(String),
}

impl From<String> for OpenError {
    fn from(reason: String) -> Self {
        Self::Failed(reason)
    }
}

/// The record of an entry in the directory.
struct Record<'a> {
    bytes: &'a [u8],
    name: &'a [u8],
    extra: &'a [u8],
    comment: &'a [u8],
}

impl Archive {
    /// Read the directory of the archive at `path`, which must be a regular file.
    pub(super) fn open(path: PathBuf) -> Result<Self, OpenError> {
        let file = File::open(&path).map_err(|error| error.to_string())?;
        let file_len = file.metadata().map_err(|error| error.to_string())?.len();
        let (start, directory_start, directory) = read_directory(&file, file_len)?;
        let mut archive = Self {
            path,
            file_len,
            start,
            directory_start,
            directory,
            packages: HashMap::new(),
            manifest: Manifest::default(),
        };
        if let Some(record) = archive.list()? {
            let content = archive.content(&file, record)?;
            archive.manifest = manifest::read(&content)?;
        }
        Ok(archive)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Collect the class files, and give the position of the record of the manifest.
    fn list(&mut self) -> Result<Option<usize>, String> {
        let mut manifest = None;
        let mut has_exact_manifest = false;
        let mut position = 0;
        while position < self.directory.len() {
            let record = record(&self.directory, position)?;
            let entry_position = position;
            position += record.bytes.len();
            // The class loader does not use an archive with such an entry at all.
            if u16_at(record.bytes, 8) & ENCRYPTED != 0 {
                return Err("the archive has an encrypted entry".into());
            }
            let method = u16_at(record.bytes, 10);
            if !matches!(method, STORED | DEFLATED) {
                return Err(format!("the compression method {method} is unsupported"));
            }
            let name = std::str::from_utf8(record.name);
            let name = name.map_err(|_| "the archive has a malformed name")?;
            if std::str::from_utf8(record.comment).is_err() {
                return Err("the archive has a malformed comment".into());
            }
            if extra_fields(record.extra).any(|field| field.is_none()) {
                return Err("the archive has a malformed extra field".into());
            }
            if name.eq_ignore_ascii_case(MANIFEST) {
                let is_exact = name == MANIFEST;
                if is_exact || !has_exact_manifest {
                    manifest = Some(entry_position);
                }
                has_exact_manifest |= is_exact;
            }
            let Some((version, class)) = versioned(name) else {
                continue;
            };
            let Some((parent, _)) = split_class(class) else {
                continue;
            };
            let entry = ClassEntry {
                version,
                record: entry_position,
            };
            match self.packages.get_mut(parent) {
                Some(entries) => entries.push(entry),
                None => {
                    self.packages.insert(parent.to_owned(), vec![entry]);
                }
            }
        }
        Ok(manifest)
    }

    /// The names of the classes in `package`, which can repeat.
    pub(super) fn classes(&self, package: &str) -> impl Iterator<Item = &str> {
        self.entries(package).map(|(_, name)| name)
    }

    fn entries(&self, package: &str) -> impl Iterator<Item = (ClassEntry, &str)> {
        let entries = self.packages.get(package).into_iter().flatten();
        entries
            .filter(|entry| entry.version == 0 || self.manifest.is_multi_release)
            .map(|&entry| (entry, self.class_name(entry)))
    }

    fn class_name(&self, entry: ClassEntry) -> &str {
        let record = record(&self.directory, entry.record).ok();
        let name = record.and_then(|record| std::str::from_utf8(record.name).ok());
        let class = name
            .and_then(versioned)
            .and_then(|(_, name)| split_class(name));
        class.expect("the entry was checked when it was listed").1
    }

    /// The class file of the class `name`, which `package` has, for the highest version. The last
    /// one of several entries with equal names counts.
    pub(super) fn read(&self, package: &str, name: &str) -> Result<Vec<u8>, String> {
        let entries = self.entries(package).filter(|&(_, it)| it == name);
        let entry = entries.max_by_key(|(entry, _)| entry.version);
        let (entry, _) = entry.expect("the package has the class");
        let file = File::open(&self.path).map_err(|error| error.to_string())?;
        let file_len = file.metadata().map_err(|error| error.to_string())?.len();
        if file_len != self.file_len {
            return Err("the archive was changed".into());
        }
        self.content(&file, entry.record)
    }

    fn content(&self, file: &File, position: usize) -> Result<Vec<u8>, String> {
        let record = record(&self.directory, position)?;
        let mut large = large_fields(record.extra);
        let mut size_or_offset = |at| match u32_at(record.bytes, at) {
            u32::MAX => large.next().ok_or("the entry has no 64-bit size or offset"),
            value => Ok(u64::from(value)),
        };
        let len = size_or_offset(24)?;
        let compressed_len = size_or_offset(20)?;
        let offset = size_or_offset(42)?;
        if len.max(compressed_len) > MAX_CONTENT_LEN {
            return Err("the entry is too large".into());
        }
        // The names and extra fields here and in the directory can differ in length.
        let header = self.start.checked_add(offset);
        let header = header.filter(|&at| at < self.directory_start);
        let header = header.ok_or("the entry has a wrong offset")?;
        let local = read_at(file, header, LOCAL_LEN)?;
        if !local.starts_with(LOCAL_SIGNATURE) {
            return Err("the entry has a malformed header".into());
        }
        let names = u64::from(u16_at(&local, 26)) + u64::from(u16_at(&local, 28));
        let content = header + LOCAL_LEN as u64 + names;
        if content + compressed_len > self.directory_start {
            return Err("the entry is cut off".into());
        }
        let content = read_at(file, content, compressed_len as usize)?;
        let content = if u16_at(record.bytes, 10) == DEFLATED {
            inflate(&content, len as usize)?
        } else if len == compressed_len {
            content
        } else {
            return Err("the entry has two different sizes".into());
        };
        if checksum(&content) != u32_at(record.bytes, 16) {
            return Err("the entry has a wrong checksum".into());
        }
        Ok(content)
    }
}

/// The version of an entry and its name without the version directory, or `None` for a
/// version that is not used.
fn versioned(name: &str) -> Option<(u8, &str)> {
    let Some(rest) = name.strip_prefix(VERSIONS) else {
        return Some((0, name));
    };
    let (digits, rest) = rest.split_once('/')?;
    let version = digits.parse().ok()?;
    let is_used = USED_VERSIONS.contains(&version) && !digits.starts_with(['0', '+']);
    is_used.then_some((version, rest))
}

/// The package and the name of the class in the file `name`.
fn split_class(name: &str) -> Option<(&str, &str)> {
    let name = name.strip_suffix(".class")?;
    let (package, class) = name.rsplit_once('/').unwrap_or(("", name));
    is_identifier(class).then_some((package, class))
}

/// Find the directory, and give the start of the archive, that of the directory, and its
/// content.
fn read_directory(file: &File, file_len: u64) -> Result<(u64, u64, Vec<u8>), OpenError> {
    let tail_len = file_len.min((LOCATOR_LEN + END_LEN + MAX_COMMENT_LEN) as u64);
    let tail_start = file_len - tail_len;
    let tail = read_at(file, tail_start, tail_len as usize)?;
    let ends = (0..(tail.len() + 1).saturating_sub(END_LEN)).rev();
    let mut ends = ends.take(MAX_COMMENT_LEN + 1);
    let end = ends.find(|&at| {
        let comment_len = tail.len() - at - END_LEN;
        tail[at..].starts_with(END_SIGNATURE) && usize::from(u16_at(&tail[at..], 20)) == comment_len
    });
    let Some(end) = end else {
        // The class loader accepts other bytes after some archives.
        let has_end = tail
            .windows(END_LEN)
            .any(|it| it.starts_with(END_SIGNATURE));
        return Err(match has_end {
            true => "the archive has other data after it".to_owned().into(),
            false => OpenError::NotAnArchive,
        });
    };
    let mut directory_end = tail_start + end as u64;
    let mut len = u64::from(u32_at(&tail[end..], 12));
    let mut offset = u64::from(u32_at(&tail[end..], 16));
    if let Some(locator) = end.checked_sub(LOCATOR_LEN)
        && tail[locator..].starts_with(LOCATOR_SIGNATURE)
    {
        // This offset is the only one from the start of the file.
        directory_end = u64_at(&tail[locator..], 8);
        let is_inside = directory_end < tail_start + locator as u64;
        let large = is_inside.then(|| read_at(file, directory_end, LARGE_END_LEN));
        let large = large.transpose()?.unwrap_or_default();
        if !large.starts_with(LARGE_END_SIGNATURE) {
            return Err("the archive has a malformed end".to_owned().into());
        }
        len = u64_at(&large, 40);
        offset = u64_at(&large, 48);
    }
    let directory_start = directory_end.checked_sub(len);
    let bounds = directory_start.and_then(|at| Some((at.checked_sub(offset)?, at)));
    let (start, directory_start) =
        bounds.ok_or_else(|| "the directory of the archive is cut off".to_owned())?;
    let len = usize::try_from(len).map_err(|_| "the archive is too large".to_owned())?;
    let directory = read_at(file, directory_start, len)?;
    Ok((start, directory_start, directory))
}

/// The record at `position` of a directory.
fn record(directory: &[u8], position: usize) -> Result<Record<'_>, String> {
    let malformed = || "the directory of the archive is malformed".to_owned();
    let bytes = directory.get(position..).unwrap_or_default();
    if bytes.len() < RECORD_LEN || !bytes.starts_with(RECORD_SIGNATURE) {
        return Err(malformed());
    }
    let extra = RECORD_LEN + usize::from(u16_at(bytes, 28));
    let comment = extra + usize::from(u16_at(bytes, 30));
    let len = comment + usize::from(u16_at(bytes, 32));
    if len > bytes.len().min(MAX_RECORD_LEN) {
        return Err(malformed());
    }
    Ok(Record {
        bytes: &bytes[..len],
        name: &bytes[RECORD_LEN..extra],
        extra: &bytes[extra..comment],
        comment: &bytes[comment..len],
    })
}

/// The kind and content of each extra field, or `None` for one that is cut off.
fn extra_fields(mut extra: &[u8]) -> impl Iterator<Item = Option<(u16, &[u8])>> {
    std::iter::from_fn(move || {
        let (header, rest) = extra.split_at_checked(4)?;
        let field = rest.split_at_checked(u16_at(header, 2).into());
        extra = field.map_or(&[], |(_, rest)| rest);
        Some(field.map(|(content, _)| (u16_at(header, 0), content)))
    })
}

/// The 64-bit values of an entry, in the order size, compressed size, and offset, each
/// only if it does not fit in the record.
fn large_fields(extra: &[u8]) -> impl Iterator<Item = u64> {
    let field = extra_fields(extra)
        .flatten()
        .find(|it| it.0 == LARGE_FIELDS);
    let (values, _) = field.map_or(&[][..], |(_, content)| content).as_chunks();
    values.iter().map(|&value| u64::from_le_bytes(value))
}

fn read_at(file: &File, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let reserved = bytes.try_reserve_exact(len);
    reserved.map_err(|_| "the archive is too large")?;
    bytes.resize(len, 0);
    let read = file.read_exact_at(&mut bytes, offset);
    read.map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// The bytes of a field, which the caller knows to be there.
fn field<const LEN: usize>(bytes: &[u8], at: usize) -> [u8; LEN] {
    *bytes[at..].first_chunk().expect("the record has the field")
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(field(bytes, at))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(field(bytes, at))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(field(bytes, at))
}
