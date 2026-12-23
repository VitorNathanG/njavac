#![forbid(unsafe_code)]

//! Fixed facade boundary for the njavac Java 25 compiler.

pub mod diagnostic {
    pub use njavac_compiler::diagnostic::{
        CompileResult, Diagnostic, DiagnosticCode, ErrorKind, Severity,
    };
}

pub mod span {
    pub use njavac_compiler::span::Span;
}

pub use njavac_compiler::CompiledClass;

/// Compile one Java source file to the class files of its classes, at least one,
/// in textual order.
///
/// The file name in `source_file`, after any leading path, must end in `.java`, and
/// a `public` class must have that name without the suffix.
///
/// Compiler implementation modules and repository instrumentation belong to
/// unpublished workspace crates.
pub fn compile(source: &str, source_file: &str) -> diagnostic::CompileResult<Vec<CompiledClass>> {
    njavac_compiler::compile(source, source_file)
}
