//! Lookup of resources in a JIMAGE file, the container of the class files of a JDK.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

const MAGIC: u32 = 0xcafe_dada;
const VERSION: u32 = 1 << 16;
const HEADER_LEN: u64 = 28;
/// The first seed of the name hash, and its multiplier.
const HASH_MULTIPLIER: u32 = 0x0100_0193;
/// The longest encoded location: seven attributes of one tag byte and at most
/// eight value bytes, and the end mark.
const MAX_LOCATION_LEN: u64 = 7 * 9 + 1;

/// Longer than every module name of a JDK.
const MAX_MODULE_NAME_LEN: usize = 255;

/// An open image. Only the entries that a lookup needs are read.
#[derive(Debug)]
pub(super) struct Image {
    file: File,
    file_len: u64,
    table_len: u32,
    offsets: u64,
    locations: Section,
    strings: Section,
    resources: u64,
}

#[derive(Clone, Copy, Debug)]
struct Section {
    start: u64,
    len: u64,
}

/// The attributes of a resource. The four strings are offsets.
#[derive(Default)]
struct Location {
    module: u64,
    parent: u64,
    base: u64,
    extension: u64,
    content: u64,
    compressed: u64,
    uncompressed: u64,
}

impl Image {
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        // Opening a named pipe would wait for a writer.
        let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
        if !metadata.is_file() {
            return Err("the image is not a regular file".into());
        }
        let file = File::open(path).map_err(|error| error.to_string())?;
        let file_len = file.metadata().map_err(|error| error.to_string())?.len();
        let mut header = [0; HEADER_LEN as usize];
        read_at(&file, file_len, 0, &mut header)?;
        let (words, _) = header.as_chunks::<4>();
        let [
            magic,
            version,
            _flags,
            _resources,
            table_len,
            locations,
            strings,
        ] = <[[u8; 4]; 7]>::try_from(words)
            .expect("the header has seven words")
            .map(u32::from_le_bytes);
        if magic.swap_bytes() == MAGIC {
            return Err("the image has an unsupported byte order".into());
        }
        if magic != MAGIC {
            return Err("the file is not a JDK image".into());
        }
        if version != VERSION {
            return Err(format!(
                "the image has the unsupported format version {}.{}",
                version >> 16,
                version & 0xffff
            ));
        }
        if table_len == 0 {
            return Err("the image has an empty index".into());
        }
        let offsets = HEADER_LEN + 4 * u64::from(table_len);
        let locations = Section {
            start: offsets + 4 * u64::from(table_len),
            len: u64::from(locations),
        };
        let strings = Section {
            start: locations.start + locations.len,
            len: u64::from(strings),
        };
        let resources = strings.start + strings.len;
        if resources > file_len {
            return Err("the image is cut off in its index".into());
        }
        Ok(Self {
            file,
            file_len,
            table_len,
            offsets,
            locations,
            strings,
            resources,
        })
    }

    /// The content of `/<module>/<parent>/<base>.class`, where `parent` can be
    /// empty.
    pub(super) fn class_file(
        &self,
        module: &str,
        parent: &str,
        base: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let separator = if parent.is_empty() { "" } else { "/" };
        let name = format!("/{module}/{parent}{separator}{base}.class");
        self.resource(&name, [module, parent, base, "class"])
    }

    /// The module that has classes in `package`, whose name has dots. The entry of a
    /// package also lists the modules that only have packages below it.
    pub(super) fn module_of(&self, package: &str) -> Result<Option<String>, String> {
        let name = format!("/packages/{package}");
        let Some(content) = self.resource(&name, ["packages", "", package, ""])? else {
            return Ok(None);
        };
        let (words, rest) = content.as_chunks::<4>();
        let (entries, odd) = words.as_chunks::<2>();
        if entries.is_empty() || !rest.is_empty() || !odd.is_empty() {
            return Err("the list of its modules is malformed".into());
        }
        let mut modules = entries
            .iter()
            .map(|entry| entry.map(u32::from_le_bytes))
            .filter(|&[is_empty, _]| is_empty == 0)
            .map(|[_, module]| module);
        let module = modules.next();
        if modules.next().is_some() {
            return Err("more than one module has classes in it".into());
        }
        module.map(|module| self.string(module.into())).transpose()
    }

    /// The content of the resource `name`, which the index stores as a module, parent,
    /// base, and extension. It maps many absent names to the location of another
    /// resource.
    fn resource(&self, name: &str, parts: [&str; 4]) -> Result<Option<Vec<u8>>, String> {
        let redirect = self.word(HEADER_LEN, self.hash(name, HASH_MULTIPLIER))? as i32;
        let index = match redirect {
            0 => return Ok(None),
            1.. => self.hash(name, redirect as u32),
            ..0 => !redirect as u32,
        };
        if index >= self.table_len {
            return Err("the image has a wrong index entry".into());
        }
        let location = self.location(self.word(self.offsets, index)?)?;
        let offsets = [
            location.module,
            location.parent,
            location.base,
            location.extension,
        ];
        for (offset, text) in offsets.into_iter().zip(parts) {
            if !self.string_equals(offset, text)? {
                return Ok(None);
            }
        }
        if location.compressed != 0 {
            return Err(format!("the resource {name} is compressed"));
        }
        let start = self.resources.checked_add(location.content);
        let fits = start
            .and_then(|start| start.checked_add(location.uncompressed))
            .is_some_and(|end| end <= self.file_len);
        let (Some(start), true) = (start, fits) else {
            return Err(format!("the resource {name} is cut off"));
        };
        let too_large = || format!("the resource {name} is too large");
        let len = usize::try_from(location.uncompressed).map_err(|_| too_large())?;
        let mut content = Vec::new();
        content.try_reserve_exact(len).map_err(|_| too_large())?;
        content.resize(len, 0);
        self.read(start, &mut content)?;
        Ok(Some(content))
    }

    fn hash(&self, name: &str, seed: u32) -> u32 {
        let hash = name.bytes().fold(seed, |hash, byte| {
            hash.wrapping_mul(HASH_MULTIPLIER) ^ u32::from(byte)
        });
        (hash & 0x7fff_ffff) % self.table_len
    }

    fn word(&self, table: u64, index: u32) -> Result<u32, String> {
        let mut word = [0; 4];
        self.read(table + 4 * u64::from(index), &mut word)?;
        Ok(u32::from_le_bytes(word))
    }

    /// Each attribute is a byte with its kind and the length of its value, and then
    /// the value with the most significant byte first.
    fn location(&self, offset: u32) -> Result<Location, String> {
        let malformed = || "the image has a malformed location".to_owned();
        let mut buffer = [0; MAX_LOCATION_LEN as usize];
        let mut bytes = self.section(self.locations, offset.into(), &mut buffer)?;
        let mut location = Location::default();
        loop {
            let (&tag, rest) = bytes.split_first().ok_or_else(malformed)?;
            let slot = match tag >> 3 {
                0 => return Ok(location),
                1 => &mut location.module,
                2 => &mut location.parent,
                3 => &mut location.base,
                4 => &mut location.extension,
                5 => &mut location.content,
                6 => &mut location.compressed,
                7 => &mut location.uncompressed,
                _ => return Err(malformed()),
            };
            let (value, rest) = rest
                .split_at_checked(usize::from(tag & 7) + 1)
                .ok_or_else(malformed)?;
            *slot = value
                .iter()
                .fold(0, |value, &byte| value << 8 | u64::from(byte));
            bytes = rest;
        }
    }

    /// Whether the string at `offset`, which ends with a zero byte, is `text`.
    fn string_equals(&self, offset: u64, text: &str) -> Result<bool, String> {
        let mut buffer = vec![0; text.len() + 1];
        let found = self.section(self.strings, offset, &mut buffer)?;
        if found.len() <= text.len() && !found.contains(&0) {
            return Err("the image has a string without an end".into());
        }
        Ok(found
            .strip_suffix(&[0])
            .is_some_and(|found| found == text.as_bytes()))
    }

    /// The string at `offset`, which ends with a zero byte.
    fn string(&self, offset: u64) -> Result<String, String> {
        let mut buffer = [0; MAX_MODULE_NAME_LEN + 1];
        let found = self.section(self.strings, offset, &mut buffer)?;
        let end = found.iter().position(|&byte| byte == 0);
        end.and_then(|end| std::str::from_utf8(&found[..end]).ok())
            .map(str::to_owned)
            .ok_or_else(|| "the image has a malformed module name".into())
    }

    /// Fill `buffer` from `offset` in `section`, or up to the end of the section.
    fn section<'b>(
        &self,
        section: Section,
        offset: u64,
        buffer: &'b mut [u8],
    ) -> Result<&'b [u8], String> {
        let available = section
            .len
            .checked_sub(offset)
            .ok_or("the image has a wrong offset in its index")?;
        let len = usize::try_from(available).map_or(buffer.len(), |len| len.min(buffer.len()));
        let part = &mut buffer[..len];
        self.read(section.start + offset, part)?;
        Ok(part)
    }

    fn read(&self, position: u64, buffer: &mut [u8]) -> Result<(), String> {
        read_at(&self.file, self.file_len, position, buffer)
    }
}

/// Read at a position without the cursor that the users of a file share.
fn read_at(file: &File, file_len: u64, position: u64, buffer: &mut [u8]) -> Result<(), String> {
    let end = position.checked_add(buffer.len() as u64);
    if end.is_none_or(|end| end > file_len) {
        return Err("the image is cut off".into());
    }
    file.read_exact_at(buffer, position)
        .map_err(|error| error.to_string())
}
