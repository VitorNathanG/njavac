#![forbid(unsafe_code)]

//! Fixed facade boundary for the njavac Java 25 compiler. Compiler implementation
//! modules and repository instrumentation belong to unpublished workspace crates.

pub mod diagnostic {
    pub use njavac_compiler::diagnostic::{
        CompileResult, Diagnostic, DiagnosticCode, ErrorKind, Severity, UnitDiagnostic,
    };
}

pub mod span {
    pub use njavac_compiler::span::Span;
}

pub use njavac_compiler::{CompiledClass, CompiledUnit, SourceUnit};

/// Compile one Java source file to the class files of its classes, at least one,
/// in textual order. `source_file` is the name described in [`SourceUnit`].
pub fn compile(source: &str, source_file: &str) -> diagnostic::CompileResult<Vec<CompiledClass>> {
    njavac_compiler::compile(source, source_file)
}

/// Compile Java source files together, so that their classes can use each other in
/// any order. The result has one entry per file, in the order given.
pub fn compile_units(
    units: &[SourceUnit<'_>],
) -> Result<Vec<CompiledUnit>, diagnostic::UnitDiagnostic> {
    njavac_compiler::compile_units(units)
}
