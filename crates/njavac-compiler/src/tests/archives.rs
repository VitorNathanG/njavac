use crate::test_library::class_files::Root;
use std::path::PathBuf;

use super::class_path::{compile, library_failure, references};
use crate::library::{checksum, inflate};
use crate::test_library::{ClassSpec, PUBLIC, STATIC};

const MANIFEST: &str = "META-INF/MANIFEST.MF";
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// Positions in a record of the directory.
const RECORD_EXTRA_LEN: usize = 30;
const RECORD_COMMENT_LEN: usize = 32;

/// The bits of DEFLATE data, the first one first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn number(mut self, value: usize, count: usize) -> Self {
        self.0.extend((0..count).map(|bit| value >> bit & 1 == 1));
        self
    }

    /// Add prefix codes, which are written as in RFC 1951 and can have spaces between them.
    fn code(mut self, code: &str) -> Self {
        let digits = code.bytes().filter(|&digit| digit != b' ');
        self.0.extend(digits.map(|digit| digit == b'1'));
        self
    }

    fn bytes(self) -> Vec<u8> {
        let byte = |bits: &[bool]| {
            let bits = bits.iter().rev();
            bits.fold(0, |byte, &bit| byte << 1 | u8::from(bit))
        };
        // The rest of the last byte is zero.
        let mut bits = self.0;
        bits.resize(bits.len().next_multiple_of(8), false);
        bits.chunks(8).map(byte).collect()
    }
}

/// The start of a last block with its own codes, up to the lengths of its codes. The code
/// for the lengths below 13 is their value in four bits.
fn dynamic(literals: usize, distances: usize) -> Bits {
    let header = Bits::default().number(1, 1).number(2, 2);
    let header = header.number(literals - 257, 5).number(distances - 1, 5);
    let order = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let len = |symbol: usize| if symbol < 13 { 4 } else { 5 };
    let header = header.number(order.len() - 4, 4);
    order
        .into_iter()
        .fold(header, |header, symbol| header.number(len(symbol), 3))
}

/// A last block with codes of the given lengths for some symbols, and its data as codes.
fn block(literals: &[(usize, usize)], distance: usize, data: &str) -> Vec<u8> {
    let count = 1 + literals.iter().map(|it| it.0).max().unwrap().max(256);
    let len_of = |symbol: usize| {
        let entry = literals.iter().find(|it| it.0 == symbol);
        entry.map_or(0, |it| it.1)
    };
    let lens = (0..count).map(len_of).chain([distance]);
    let codes = lens.map(|len| match len {
        ..13 => format!("{len:04b}"),
        _ => format!("{:05b}", len + 13),
    });
    let codes = codes.fold(dynamic(count, 1), |bits, code| bits.code(&code));
    codes.code(data).bytes()
}

/// A last block with the fixed codes.
fn fixed(data: &str) -> Vec<u8> {
    let bits = Bits::default().number(1, 1).number(1, 2);
    bits.code(data).bytes()
}

const A: usize = b'a' as usize;
const END: usize = 256;

#[test]
fn deflate_data_gives_its_content() {
    // Codes of every length: 0, 10, 110, and so on.
    let mut long: Vec<_> = (0..15).map(|at| (A + at, at + 1)).collect();
    long.push((END, 15));
    let mut long_codes: String = (0..15).map(|ones| "1".repeat(ones) + "0").collect();
    long_codes.push_str(&"1".repeat(15));
    // Codes for `a` and the end, after 97 and 158 zeros in each of the short forms.
    let repeated_lengths = dynamic(257, 1)
        .code("11111 0110101 0001 11111 1111111 11110 111 0000 11101 11 0000 0000 0000 0001")
        .code("0000 0 0 1")
        .bytes();
    let cases = [
        // One code for distances leaves the other bit unused, or there is none.
        (block(&[(A, 1), (END, 2), (257, 2)], 1, "0 11 0 10"), "aaaa"),
        (block(&[(A, 1), (END, 1)], 0, "0 0 1"), "aa"),
        (block(&[(END, 1)], 0, "0"), ""),
        (block(&long, 0, &long_codes), "abcdefghijklmno"),
        // A repetition can include bytes that it gives itself.
        (
            fixed("10010001 10010010 0001001 1 00001 0000000"),
            "ababababababab",
        ),
        // The longest repetition, and one with an extra bit for the distance.
        (fixed("10010001 11000101 00000 0000000"), &"a".repeat(259)),
        (
            fixed(
                "10010001 10010010 10010011 10010100 10010101 10010110 \
                 0000001 00100 1 0000000",
            ),
            "abcdefabc",
        ),
        (repeated_lengths, "aa"),
        (fixed("0000000"), ""),
        (b"\x01\x02\x00\xfd\xffab".to_vec(), "ab"),
        (
            [
                &b"\x00\x01\x00\xfe\xffa"[..],
                &fixed("0000001 00000 0000000"),
            ]
            .concat(),
            "aaaa",
        ),
    ];
    for (data, content) in cases {
        let len = content.len();
        assert_eq!(inflate(&data, len).as_deref(), Ok(content.as_bytes()));
        for cut in 0..data.len() {
            assert!(inflate(&data[..cut], len).is_err(), "{content}: {cut}");
        }
        assert!(inflate(&data, len + 1).is_err(), "{content}");
        assert!(len == 0 || inflate(&data, len - 1).is_err(), "{content}");
    }
    assert_eq!(checksum(b"123456789"), 0xcbf4_3926);
}

#[test]
fn malformed_deflate_data_is_refused() {
    let lengths = || dynamic(257, 1);
    for (data, reason) in [
        (
            block(&[(A, 1), (END, 2), (257, 2)], 1, "0 11 1 10"),
            "does not exist",
        ),
        (
            block(&[(A, 1), (END, 2), (257, 2)], 0, "0 11 0 10"),
            "does not exist",
        ),
        (block(&[(A, 1)], 0, "0"), "no end"),
        (block(&[(A, 1), (A + 1, 1), (END, 1)], 0, "0"), "too many"),
        (block(&[(A, 2), (END, 2)], 0, "00 01"), "incomplete"),
        (block(&[(END, 2)], 0, "00"), "incomplete"),
        (fixed("10010001 0000001 00001 0000000"), "before its start"),
        (fixed("10010001 11000110 00000 0000000"), "unknown length"),
        (fixed("10010001 0000001 11110 0000000"), "unknown distance"),
        (vec![0b111], "unknown kind"),
        (b"\x01\x02\x00\xfd\xfeab".to_vec(), "wrong length"),
        // The first length is a repetition, and one goes beyond the last code.
        (lengths().code("11101 00").bytes(), "before the first one"),
        (
            lengths().code("11111 1111111 11111 1111111").bytes(),
            "too many",
        ),
        (dynamic(287, 1).bytes(), "too many"),
        (dynamic(257, 31).bytes(), "too many"),
    ] {
        let error = inflate(&data, 4).unwrap_err();
        assert!(error.contains(reason), "{data:?}: {error}");
    }
}

/// An entry of an archive, with what its directory says about it.
struct Entry {
    name: String,
    method: u16,
    data: Vec<u8>,
    len: usize,
    checksum: u32,
    flags: u16,
}

fn entry(name: &str, content: &[u8]) -> Entry {
    Entry {
        name: name.to_owned(),
        method: STORED,
        data: content.to_vec(),
        len: content.len(),
        checksum: checksum(content),
        flags: 0,
    }
}

fn manifest(lines: &str) -> Entry {
    entry(
        MANIFEST,
        format!("Manifest-Version: 1.0\r\n{lines}").as_bytes(),
    )
}

/// The class `name` with a static method `method`, by which a call shows that it is used.
fn class(directory: &str, name: &str, method: &str) -> Entry {
    let class = ClassSpec::new(PUBLIC, name).method(PUBLIC | STATIC, method, "()V");
    entry(&format!("{directory}{name}.class"), &class.encode())
}

/// The bytes of the entries, those of the directory, and those of the end.
fn archive_parts(entries: &[Entry], is_large: bool) -> [Vec<u8>; 3] {
    let (mut content, mut directory) = (Vec::new(), Vec::new());
    for entry in entries {
        let offset = content.len();
        let common = [
            &entry.flags.to_le_bytes()[..],
            &entry.method.to_le_bytes(),
            &[0; 4],
            &entry.checksum.to_le_bytes(),
        ]
        .concat();
        let name_len = (entry.name.len() as u16).to_le_bytes();
        // The local header has an extra field that the directory does not have.
        content.extend(
            [
                b"PK\x03\x04\x14\x00",
                &common[..],
                &[0; 8],
                &name_len,
                &[3, 0],
            ]
            .concat(),
        );
        content.extend([entry.name.as_bytes(), b"abc", &entry.data].concat());
        let [len, data_len, offset] = [entry.len, entry.data.len(), offset];
        let field = |value: usize| if is_large { u32::MAX } else { value as u32 }.to_le_bytes();
        let extra = match is_large {
            true => [
                &[9, 0, 1, 0, 7, 1, 0, 24, 0][..],
                &len.to_le_bytes(),
                &data_len.to_le_bytes(),
                &offset.to_le_bytes(),
            ]
            .concat(),
            false => Vec::new(),
        };
        directory.extend([b"PK\x01\x02\x14\x00\x14\x00", &common[..]].concat());
        directory.extend([field(data_len), field(len)].concat());
        directory.extend([&name_len[..], &(extra.len() as u16).to_le_bytes(), &[0; 10]].concat());
        directory.extend([&field(offset)[..], entry.name.as_bytes(), &extra].concat());
    }
    let (offset, len) = (content.len(), directory.len());
    let mut end = Vec::new();
    if is_large {
        end.extend([&b"PK\x06\x06"[..], &44u64.to_le_bytes(), &[0; 28]].concat());
        end.extend([len.to_le_bytes(), offset.to_le_bytes()].concat());
        let position = (offset + len).to_le_bytes();
        end.extend([&b"PK\x06\x07"[..], &[0; 4], &position, &[0; 4]].concat());
        end.extend([&b"PK\x05\x06"[..], &[0; 4], &[0xff; 12], &[0; 2]].concat());
    } else {
        let count = (entries.len() as u16).to_le_bytes();
        end.extend([&b"PK\x05\x06"[..], &[0; 4], &count, &count].concat());
        end.extend([(len as u32).to_le_bytes(), (offset as u32).to_le_bytes()].concat());
        end.extend([0; 2]);
    }
    [content, directory, end]
}

fn archive(entries: &[Entry]) -> Vec<u8> {
    archive_parts(entries, false).concat()
}

/// Whether the class `p.A` that is used has the method `method`.
fn is_found(root: &Root, class_path: &[&str], method: &str) -> bool {
    let source = format!("class X {{ static void f() {{ p.A.{method}(); }} }}");
    compile(&root.library(class_path), &[&source]).is_ok()
}

fn failure_of(root: &Root, class_path: &[&str]) -> (Option<PathBuf>, String) {
    library_failure(
        &root.library(class_path),
        "class X { static void f() { p.A.one(); } }",
    )
}

#[test]
fn classes_are_read_from_archives_of_each_form() {
    let class_file = class("", "p/A", "one");
    let len = class_file.len as u16;
    let header = [&b"\x01"[..], &len.to_le_bytes(), &(!len).to_le_bytes()].concat();
    let entries = [
        entry("META-INF/", b""),
        Entry {
            method: DEFLATED,
            data: [header, class_file.data.clone()].concat(),
            ..class_file
        },
        class("", "p/B", "two"),
    ];
    let plain = archive(&entries);
    let mut comment = plain.clone();
    let at = comment.len() - 2;
    // The comment has the signature of an end record.
    comment[at] = 30;
    comment.extend([&b"PK\x05\x06"[..], &[b'x'; 26]].concat());
    let root = Root::new();
    for (name, bytes) in [
        ("plain.jar", plain.clone()),
        ("other", plain.clone()),
        ("prefix.jar", [b"#!/bin/sh\n", &plain[..]].concat()),
        ("comment.jar", comment),
        ("large.jar", archive_parts(&entries, true).concat()),
    ] {
        root.write(name, &bytes);
        let library = root.library(&[name]);
        let source = "class X { static void f() { p.A.one(); } }";
        assert_eq!(
            references(&library, source),
            ["static p/A.one:()V"],
            "{name}"
        );
        let source = "import p.*; class X { B b; }";
        assert!(compile(&library, &[source]).is_ok(), "{name}");
        assert!(!is_found(&root, &[name], "two"));
    }
}

#[test]
fn damaged_archives_are_refused() {
    let root = Root::new();
    let whole = archive(&[class("", "p/A", "one")]);
    let path = root.write("a.jar", &whole);
    for len in 0..whole.len() {
        std::fs::write(&path, &whole[..len]).unwrap();
        let expected = (Some(path.clone()), "the file is not a JAR file".to_owned());
        assert_eq!(failure_of(&root, &["a.jar"]), expected);
    }
    // A wrong byte anywhere gives an error or is one that does not matter.
    for at in 0..whole.len() {
        let mut bytes = whole.clone();
        bytes[at] ^= 0x41;
        std::fs::write(&path, bytes).unwrap();
        is_found(&root, &["a.jar"], "one");
    }

    let valid = || class("", "p/A", "one");
    for (entry, reason) in [
        (
            Entry {
                checksum: 1,
                ..valid()
            },
            "wrong checksum",
        ),
        (Entry { len: 9, ..valid() }, "two different sizes"),
        (
            Entry {
                len: 1 << 30,
                ..valid()
            },
            "too large",
        ),
        (
            Entry {
                method: DEFLATED,
                ..valid()
            },
            "stored block",
        ),
    ] {
        root.write("a.jar", &archive(&[entry]));
        let (found, message) = failure_of(&root, &["a.jar"]);
        assert_eq!(found.as_ref(), Some(&path));
        assert!(
            message.starts_with("p/A: ") && message.contains(reason),
            "{message}"
        );
    }
    // Such an entry makes the archive unusable even if it is another one.
    let other = || entry("other", b"");
    for (entry, reason) in [
        (
            Entry {
                flags: 1,
                ..other()
            },
            "encrypted entry",
        ),
        (
            Entry {
                method: 12,
                ..other()
            },
            "method 12",
        ),
    ] {
        root.write("a.jar", &archive(&[valid(), entry]));
        let (found, message) = failure_of(&root, &["a.jar"]);
        assert_eq!(found.as_ref(), Some(&path));
        assert!(message.contains(reason), "{message}");
    }
    root.write("text", &[&whole[..], b"more"].concat());
    let (_, message) = failure_of(&root, &["text"]);
    assert_eq!(message, "the archive has other data after it");
    // The last bytes of a record are its name, its extra fields, and its comment.
    for (field, end, reason) in [
        (
            RECORD_EXTRA_LEN,
            &[9, 0, 2, 0, 7][..],
            "malformed extra field",
        ),
        (RECORD_COMMENT_LEN, &[0xff], "malformed comment"),
        (0, &[0xff], "malformed name"),
    ] {
        let [content, mut directory, mut end_record] = archive_parts(&[valid(), other()], false);
        if field == 0 {
            directory.pop();
        } else {
            let record = directory.len() - "other".len() - 46;
            directory[record + field] = end.len() as u8;
            end_record[12] += end.len() as u8;
        }
        directory.extend(end);
        root.write("a.jar", &[content, directory, end_record].concat());
        let (_, message) = failure_of(&root, &["a.jar"]);
        assert!(message.contains(reason), "{message}");
    }
}

#[test]
fn the_last_entry_and_the_highest_version_count() {
    let version =
        |version: &str, method| class(&format!("META-INF/versions/{version}/"), "p/A", method);
    let multi = || manifest("Multi-Release: true\r\n\r\n");
    let base = || class("", "p/A", "base");
    let root = Root::new();
    for (entries, method) in [
        (vec![base(), class("", "p/A", "last")], "last"),
        (vec![multi(), version("9", "nine"), base()], "nine"),
        (vec![multi(), version("8", "eight"), base()], "eight"),
        (
            vec![multi(), version("21", "latest"), version("9", "nine")],
            "latest",
        ),
        (
            vec![
                multi(),
                version("25", "last"),
                version("26", "later"),
                base(),
            ],
            "last",
        ),
        (
            vec![multi(), version("7", "old"), version("09", "zero"), base()],
            "base",
        ),
        (
            vec![multi(), version("+9", "sign"), version("x", "text"), base()],
            "base",
        ),
        (vec![version("21", "latest"), base()], "base"),
        (
            vec![
                manifest("Multi-Release: false\n"),
                version("21", "latest"),
                base(),
            ],
            "base",
        ),
        (
            vec![
                manifest("multi-release: TRUE\n"),
                version("21", "latest"),
                base(),
            ],
            "latest",
        ),
        // The value has to be on one line that has an end and no other character.
        (
            vec![
                manifest("Multi-Release: tr\n ue\n"),
                version("21", "latest"),
                base(),
            ],
            "base",
        ),
        (
            vec![
                manifest("Multi-Release: true"),
                version("21", "latest"),
                base(),
            ],
            "base",
        ),
        (
            vec![
                manifest("Multi-Release: true \n"),
                version("21", "latest"),
                base(),
            ],
            "base",
        ),
        (
            vec![
                manifest("\nName: a\nMulti-Release: true\n"),
                version("21", "latest"),
                base(),
            ],
            "base",
        ),
    ] {
        let names: Vec<_> = entries.iter().map(|it| it.name.clone()).collect();
        root.write("a.jar", &archive(&entries));
        assert!(is_found(&root, &["a.jar"], method), "{method}: {names:?}");
    }
}

#[test]
fn a_manifest_adds_entries_after_its_archive() {
    let root = Root::new();
    for (path, method) in [
        ("lib/one.jar", "one"),
        ("lib/two.jar", "two"),
        ("lib/a b.jar", "space"),
        ("other.jar", "other"),
    ] {
        root.write(path, &archive(&[class("", "p/A", method)]));
    }
    let in_directory = class("", "p/A", "file");
    root.write(&format!("dir/{}", in_directory.name), &in_directory.data);
    let absolute = format!("Class-Path: {}\n", root.0.join("lib/two.jar").display());
    let url = format!(
        "Class-Path: file://{}\n",
        root.0.join("lib/two.jar").display()
    );
    for (lines, method) in [
        ("Class-Path: two.jar one.jar\n", "two"),
        (
            "class-path: none.jar http://x/one.jar a.jar\r\n  two.jar\r\n",
            "two",
        ),
        ("Class-Path: tw\n o.jar\n", "two"),
        ("Class-Path: one.jar\nClass-Path: two.jar\n", "two"),
        ("Class-Path: a%20b.jar\n", "space"),
        ("Class-Path: ../dir/\n", "file"),
        ("Class-Path: ../dir/.\n", "file"),
        ("Class-Path: ../dir/p/..\n", "file"),
        // The slash at the end has to tell whether it is a directory.
        ("Class-Path: ../dir\n", "other"),
        ("Class-Path: #part file:\n", "other"),
        ("Class-Path: two.jar/\n", "other"),
        ("Class-Path: two.jar#part\n", "two"),
        ("Class-Path: next.jar two.jar\n", "one"),
        (&absolute, "two"),
        (&url, "two"),
        // A last line without an end does not count, nor does the line it continues.
        ("Class-Path: one.jar\nX: y", "one"),
        ("Class-Path: one.jar\n  two.jar", "other"),
        // Only the main section counts, and this is not a pattern.
        ("\nName: a\nClass-Path: two.jar\n", "other"),
        ("Class-Path: *\n", "other"),
    ] {
        root.write("lib/a.jar", &archive(&[manifest(lines)]));
        let next = manifest("Class-Path: a.jar one.jar\n");
        root.write("lib/next.jar", &archive(&[next]));
        assert!(
            is_found(&root, &["lib/a.jar", "other.jar"], method),
            "{lines}"
        );
    }
    let own = class("", "p/A", "own");
    root.write(
        "lib/a.jar",
        &archive(&[manifest("Class-Path: two.jar\n"), own]),
    );
    assert!(is_found(&root, &["lib/a.jar"], "own"));
    // Another case of the name counts if there is no exact one.
    let lower = |lines| Entry {
        name: "meta-inf/manifest.mf".to_owned(),
        ..manifest(lines)
    };
    let two = "Class-Path: two.jar\n";
    root.write("lib/a.jar", &archive(&[lower(two)]));
    assert!(is_found(&root, &["lib/a.jar"], "two"));
    let one = lower("Class-Path: one.jar\n");
    root.write("lib/a.jar", &archive(&[manifest(two), one]));
    assert!(is_found(&root, &["lib/a.jar"], "two"));
    // Relative URLs start at the file to which a link on the class path refers, but at a
    // link that a manifest names. There is no `two.jar` beside that one.
    let link = |target: &str, name: &str| {
        std::os::unix::fs::symlink(target, root.0.join(name)).unwrap();
    };
    link("lib/a.jar", "link.jar");
    assert!(is_found(&root, &["link.jar", "other.jar"], "two"));
    let main = manifest("Class-Path: link.jar\n");
    root.write("main.jar", &archive(&[main]));
    assert!(is_found(&root, &["main.jar", "other.jar"], "other"));
    // A segment `..` is not that of the directory to which a link refers.
    root.write("deep/er/file", b"");
    root.write("deep/other.jar", &archive(&[class("", "p/A", "deep")]));
    link("deep/er", "er");
    let main = manifest("Class-Path: er/../other.jar\n");
    root.write("main.jar", &archive(&[main]));
    assert!(is_found(&root, &["main.jar"], "other"));

    // The line has 512 bytes with its end, and one more is too long.
    let longest = format!("X: {}\r\nClass-Path: two.jar\r\n", "x".repeat(507));
    root.write("lib/a.jar", &archive(&[manifest(&longest)]));
    assert!(is_found(&root, &["lib/a.jar"], "two"));
    let too_long = longest.replacen('x', "xx", 1);

    let path = root.0.join("lib/a.jar");
    for (lines, reason) in [
        ("Class-Path: a%2.jar\n", "malformed URL"),
        ("Class-Path: %+1\n", "malformed URL"),
        ("Class-Path: C:/two.jar\n", "malformed URL"),
        ("Class-Path:\n  two.jar\n", "malformed line"),
        ("Class-Path:two.jar\n", "malformed line"),
        ("text\n", "malformed line"),
        ("\nName: a\ntext\n", "malformed line"),
        ("\nFoo: a\n", "malformed line"),
        ("\n more\n", "malformed line"),
        ("Foo.Bar: a\n", "malformed line"),
        (&too_long, "malformed line"),
    ] {
        root.write("lib/a.jar", &archive(&[manifest(lines)]));
        let (found, message) = failure_of(&root, &["lib/a.jar"]);
        assert_eq!(found.as_ref(), Some(&path));
        assert!(message.contains(reason), "{lines}: {message}");
    }
}

#[test]
fn an_archive_that_changes_is_not_read() {
    let root = Root::new();
    let path = root.write(
        "a.jar",
        &archive(&[class("", "p/A", "one"), class("", "p/B", "one")]),
    );
    let library = root.library(&["a.jar"]);
    assert!(compile(&library, &["class X { p.A a; }"]).is_ok());
    std::fs::write(&path, b"other").unwrap();
    assert_eq!(
        library_failure(&library, "class X { p.B b; }"),
        (Some(path), "p/B: the archive was changed".to_owned())
    );
}
