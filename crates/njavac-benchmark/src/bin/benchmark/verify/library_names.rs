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

/// Statements that are refused with the code.
const REFUSED: [(&str, DiagnosticCode); 5] = [
    ("StableValue s = null;", DiagnosticCode::UnsupportedSemantic),
    ("Thread$State s = null;", DiagnosticCode::SemanticError),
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
    let unit = SourceUnit {
        source: &source,
        source_file: "Probe.java",
    };
    match njavac::compile(unit.source, unit.source_file, library) {
        Err(CompileError::Source(error)) if error.diagnostic.code == expected => Ok(()),
        Err(error) => Err(format!(
            "expected {expected} for `{body}`: {}",
            error.render(&[unit])
        )),
        Ok(_) => Err(format!("`{body}` was accepted")),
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
    for (body, expected) in REFUSED {
        check_refusal(library, body, expected)?;
    }
    match reject_library_names(library, ["Mathematics", "Math"]) {
        Err(message) if message.starts_with("class Math hides java.lang.Math ") => Ok(()),
        answer => Err(format!("a class named Math: {answer:?}")),
    }
}
