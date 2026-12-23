#![forbid(unsafe_code)]

//! Fixed facade boundary for the njavac Java 25 compiler. Compiler implementation
//! modules and repository instrumentation belong to unpublished workspace crates.

use std::ffi::OsString;
use std::path::Path;

pub mod diagnostic {
    pub use njavac_compiler::diagnostic::{
        CompileError, Diagnostic, DiagnosticCode, ErrorKind, Severity, UnitDiagnostic,
    };
}

pub mod span {
    pub use njavac_compiler::span::Span;
}

pub use njavac_compiler::library::{Library, LibraryError};
pub use njavac_compiler::{CompiledClass, CompiledUnit, SourceUnit};

use diagnostic::CompileError;

/// The classes of the JDK in the directory `home`. Without one, a program that needs
/// such a class fails with the reason `missing`.
pub fn library_of(home: Option<OsString>, missing: &str) -> Library {
    match home.filter(|home| !home.is_empty()) {
        Some(home) => Library::new(Path::new(&home).join("lib/modules")),
        None => Library::missing(missing),
    }
}

/// Compile one Java source file to the class files of its classes, at least one,
/// in textual order. `source_file` is the name described in [`SourceUnit`].
pub fn compile(
    source: &str,
    source_file: &str,
    library: &Library,
) -> Result<Vec<CompiledClass>, CompileError> {
    njavac_compiler::compile(source, source_file, library)
}

/// Compile Java source files together, so that their classes can use each other in
/// any order. The result has one entry per file, in the order given.
pub fn compile_units(
    units: &[SourceUnit<'_>],
    library: &Library,
) -> Result<Vec<CompiledUnit>, CompileError> {
    njavac_compiler::compile_units(units, library)
}
