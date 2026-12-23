//! How programs name the classes of the real JDK.

use njavac::diagnostic::{CompileError, DiagnosticCode};
use njavac::{Library, SourceUnit};

use crate::correctness::reject_library_names;

/// Names that `java.lang` does not declare. Some are classes of other packages, some
/// are nested classes, some are not `public`, and some are misspelled.
const UNKNOWN_NAMES: [&str; 50] = [
    "List",
    "Map",
    "Set",
    "ArrayList",
    "HashMap",
    "Collection",
    "Collections",
    "Arrays",
    "Objects",
    "Optional",
    "Iterator",
    "Scanner",
    "Random",
    "Date",
    "Locale",
    "UUID",
    "File",
    "Path",
    "Files",
    "InputStream",
    "OutputStream",
    "PrintStream",
    "Reader",
    "Writer",
    "IOException",
    "Serializable",
    "Externalizable",
    "Function",
    "Supplier",
    "Consumer",
    "Predicate",
    "Stream",
    "BigInteger",
    "BigDecimal",
    "Pattern",
    "Method",
    "Field",
    "Annotation",
    "Retention",
    "Instant",
    "Duration",
    "Charset",
    "ByteBuffer",
    "State",
    "Entry",
    "AbstractStringBuilder",
    "StringLatin1",
    "Shutdown",
    "math",
    "Strin",
];

/// Files that are accepted, or refused with the code. They read packages whose names have
/// no dot, one, and several, and packages of several modules.
const FILES: [(&str, Option<DiagnosticCode>); 29] = [
    ("import java.util.*; import java.sql.*;", None),
    ("import java.util.logging.Level;", None),
    ("import java.util.concurrent.atomic.*;", None),
    ("import java.net.http.HttpClient;", None),
    ("import java.sql.Date;", None),
    ("import org.w3c.dom.Node;", None),
    ("package java;", None),
    ("package java.none;", None),
    ("package jdk.internal.misc;", None),
    ("package jdk.incubator.vector;", None),
    ("import java.*;", Some(DiagnosticCode::SemanticError)),
    ("import java.util;", Some(DiagnosticCode::SemanticError)),
    (
        "import java.util.None;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import java.util.concurrent.none.*;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import java.util.Map$Entry;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import java.util.JumboEnumSet;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import jdk.internal.misc.*;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import jdk.internal.misc.Unsafe;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import jdk.incubator.vector.*;",
        Some(DiagnosticCode::SemanticError),
    ),
    ("import sun.net.www.*;", Some(DiagnosticCode::SemanticError)),
    ("package java.util;", Some(DiagnosticCode::SemanticError)),
    ("package java.sql;", Some(DiagnosticCode::SemanticError)),
    ("import java.util.Map.Entry;", None),
    ("import java.util.TreeMap.*;", None),
    (
        "import java.util.TreeMap.Entry;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import java.util.HashMap.Entry;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import static java.util.Map.Entry; import static java.lang.Thread.State; import java.util.Map.Entry;",
        None,
    ),
    (
        "import static java.util.ResourceBundle.Control; import java.util.logging.Level; import static java.lang.System.Logger.Level;",
        Some(DiagnosticCode::SemanticError),
    ),
    (
        "import java.lang.StableValue;",
        Some(DiagnosticCode::UnsupportedSemantic),
    ),
];

/// Statements that are refused with the code.
const REFUSED: [(&str, DiagnosticCode); 7] = [
    ("StableValue s = null;", DiagnosticCode::UnsupportedSemantic),
    ("Thread$State s = null;", DiagnosticCode::SemanticError),
    ("Object s = Thread.State;", DiagnosticCode::SemanticError),
    (
        "java.util.TreeMap.Entry e = null;",
        DiagnosticCode::SemanticError,
    ),
    (
        "switch (Thread.currentThread().getState()) {}",
        DiagnosticCode::UnsupportedSemantic,
    ),
    (
        "switch (Thread.currentThread().getState()) { case NEW: break; default: }",
        DiagnosticCode::UnsupportedSemantic,
    ),
    (
        "switch (args.length > 0 ? \"a\" : new int[1]) { case Thread.State.NEW: }",
        DiagnosticCode::UnsupportedSemantic,
    ),
];

fn check_refusal(library: &Library, body: &str, expected: DiagnosticCode) -> Result<(), String> {
    let source = format!("class Probe {{ public static void main(String[] args) {{ {body} }} }}\n");
    check_file(library, &source, Some(expected))
}

fn check_file(
    library: &Library,
    source: &str,
    expected: Option<DiagnosticCode>,
) -> Result<(), String> {
    let unit = SourceUnit {
        source,
        source_file: "Probe.java",
    };
    match njavac::compile(unit.source, unit.source_file, library) {
        Ok(_) if expected.is_none() => Ok(()),
        Ok(_) => Err(format!("`{source}` was accepted")),
        Err(CompileError::Source(error)) if Some(error.diagnostic.code) == expected => Ok(()),
        Err(error) => Err(format!(
            "expected {expected:?} for `{source}`: {}",
            error.render(&[unit])
        )),
    }
}

/// Check the refusals, and that the compiler knows the methods of `Object`.
pub(super) fn verify_library_names(library: &Library) -> Result<(), String> {
    if let Some(difference) =
        njavac_compiler::sema::object_difference(library).map_err(|error| error.to_string())?
    {
        return Err(format!("java.lang.Object: {difference}"));
    }
    for name in UNKNOWN_NAMES {
        let body = format!("{name} v = null;");
        check_refusal(library, &body, DiagnosticCode::SemanticError)?;
    }
    for (source, expected) in FILES {
        check_file(library, source, expected)?;
    }
    for (body, expected) in REFUSED {
        check_refusal(library, body, expected)?;
    }
    match reject_library_names(library, ["Mathematics", "Math"]) {
        Err(message) if message.starts_with("class Math hides java.lang.Math ") => Ok(()),
        answer => Err(format!("a class named Math: {answer:?}")),
    }
}
