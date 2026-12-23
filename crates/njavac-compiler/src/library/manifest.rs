//! The manifest of a JAR file.

/// The attributes of the main section that affect which classes a JAR file has.
#[derive(Debug, Default)]
pub(super) struct Manifest {
    pub is_multi_release: bool,
    /// The URLs of other entries of the class path.
    pub class_path: Vec<String>,
}

/// The most bytes of a line with its end, and of a name.
const MAX_LINE_LEN: usize = 512;
const MAX_NAME_LEN: usize = 70;

/// A line of the manifest with those that continue it.
struct Line {
    bytes: Vec<u8>,
    is_continued: bool,
    /// Whether it is the first one after an empty line.
    starts_section: bool,
}

/// Read the main section, which ends at the first empty line, like the class loader of
/// the JDK. The other sections are only checked, since a malformed one makes the class
/// loader ignore the archive. A last line without a line end does not count, and neither
/// does the attribute that it continues.
pub(super) fn read(bytes: &[u8]) -> Result<Manifest, String> {
    let malformed = || "the manifest has a malformed line".to_owned();
    let mut manifest = Manifest::default();
    let mut is_main = true;
    for line in lines(bytes).ok_or_else(malformed)? {
        let text = String::from_utf8_lossy(&line.bytes);
        let (name, value) = text.split_once(": ").ok_or_else(malformed)?;
        let is_name_byte = |it: u8| it.is_ascii_alphanumeric() || b"-_".contains(&it);
        let is_name = matches!(name.len(), 1..=MAX_NAME_LEN) && name.bytes().all(is_name_byte);
        if !is_name || line.starts_section && !name.eq_ignore_ascii_case("Name") {
            return Err(malformed());
        }
        is_main &= !line.starts_section;
        // The last one of equal names counts. The value of `Multi-Release`
        // must be on one line.
        if is_main && name.eq_ignore_ascii_case("Multi-Release") {
            manifest.is_multi_release = value.eq_ignore_ascii_case("true") && !line.is_continued;
        } else if is_main && name.eq_ignore_ascii_case("Class-Path") {
            let urls = value.split_ascii_whitespace();
            manifest.class_path = urls.map(str::to_owned).collect();
        }
    }
    Ok(manifest)
}

/// The lines that are not empty, or `None` if one is too long or has no name.
fn lines(mut bytes: &[u8]) -> Option<Vec<Line>> {
    let mut lines: Vec<Line> = Vec::new();
    let mut starts_section = false;
    while let Some(end) = bytes.iter().position(|byte| matches!(byte, b'\r' | b'\n')) {
        let (line, after) = bytes.split_at(end);
        let rest = after.strip_prefix(b"\r\n").unwrap_or(&after[1..]);
        if bytes.len() - rest.len() > MAX_LINE_LEN {
            return None;
        }
        bytes = rest;
        match (line, lines.last_mut()) {
            ([], _) => {
                starts_section = true;
                continue;
            }
            // A character can be split between two lines.
            ([b' ', more @ ..], Some(line)) if !starts_section => {
                line.bytes.extend_from_slice(more);
                line.is_continued = true;
            }
            // The name and the start of the value cannot be on a line that follows.
            _ if line.windows(2).any(|it| it == b": ") => lines.push(Line {
                bytes: line.to_vec(),
                is_continued: false,
                starts_section,
            }),
            _ => return None,
        }
        starts_section = false;
    }
    if bytes.starts_with(b" ") && !starts_section {
        lines.pop();
    }
    Some(lines)
}
