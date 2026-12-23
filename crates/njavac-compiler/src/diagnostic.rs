use std::fmt;

use crate::library::LibraryError;
use crate::span::Span;

pub type CompileResult<T> = Result<T, Diagnostic>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    SyntaxError,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticCode {
    LexicalError,
    ParseError,
    SemanticError,
    CodegenError,
    UnsupportedSyntax,
    UnsupportedSemantic,
    UnsupportedCodegen,
}

impl DiagnosticCode {
    pub const fn kind(self) -> ErrorKind {
        match self {
            Self::LexicalError | Self::ParseError | Self::SemanticError | Self::CodegenError => {
                ErrorKind::SyntaxError
            }
            Self::UnsupportedSyntax | Self::UnsupportedSemantic | Self::UnsupportedCodegen => {
                ErrorKind::Unsupported
            }
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LexicalError => "NJL0001",
            Self::ParseError => "NJP0001",
            Self::SemanticError => "NJS0001",
            Self::CodegenError => "NJC0001",
            Self::UnsupportedSyntax => "NJP1001",
            Self::UnsupportedSemantic => "NJS1001",
            Self::UnsupportedCodegen => "NJC1001",
        }
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub severity: Severity,
    pub code: DiagnosticCode,
    pub message: String,
}

/// A diagnostic about one of several source units, with spans in that unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitDiagnostic {
    /// The position of the source unit among those given to the compiler.
    pub unit: usize,
    pub diagnostic: Diagnostic,
}

/// Why a compilation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The source is wrong or uses something unsupported.
    Source(UnitDiagnostic),
    /// The library could not be read, or is unsupported. This has no position in the source.
    Library(LibraryError),
}

impl From<UnitDiagnostic> for CompileError {
    fn from(value: UnitDiagnostic) -> Self {
        Self::Source(value)
    }
}

impl From<LibraryError> for CompileError {
    fn from(value: LibraryError) -> Self {
        Self::Library(value)
    }
}

/// Why the analysis of one source unit failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SemaError {
    Source(Diagnostic),
    /// Boxed to keep the results of recursive functions small.
    Library(Box<LibraryError>),
}

pub(crate) type SemaResult<T> = Result<T, SemaError>;

impl SemaError {
    pub(crate) fn in_unit(self, unit: usize) -> CompileError {
        match self {
            Self::Source(diagnostic) => CompileError::Source(diagnostic.in_unit(unit)),
            Self::Library(error) => CompileError::Library(*error),
        }
    }
}

impl From<Diagnostic> for SemaError {
    fn from(value: Diagnostic) -> Self {
        Self::Source(value)
    }
}

impl From<LibraryError> for SemaError {
    fn from(value: LibraryError) -> Self {
        Self::Library(Box::new(value))
    }
}

/// The message for a method whose locals exceed the slots that the JVM has.
pub(crate) const TOO_MANY_LOCALS: &str = "method requires too many local slots";

impl Diagnostic {
    pub(crate) fn in_unit(self, unit: usize) -> UnitDiagnostic {
        UnitDiagnostic {
            unit,
            diagnostic: self,
        }
    }

    pub fn error(code: DiagnosticCode, span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            severity: Severity::Error,
            code,
            message: message.into(),
        }
    }

    pub fn lexical(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::LexicalError, span, message)
    }

    pub fn parse(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::ParseError, span, message)
    }

    pub fn semantic(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::SemanticError, span, message)
    }

    pub fn codegen(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::CodegenError, span, message)
    }

    pub fn unsupported_syntax(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::UnsupportedSyntax, span, message)
    }

    pub fn unsupported_semantic(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::UnsupportedSemantic, span, message)
    }

    pub fn unsupported_codegen(span: Span, message: impl Into<String>) -> Self {
        Self::error(DiagnosticCode::UnsupportedCodegen, span, message)
    }

    pub const fn kind(&self) -> ErrorKind {
        self.code.kind()
    }

    pub fn render(&self, file: &str, source: &str) -> String {
        let bytes = source.as_bytes();
        let start = self.span.start.min(bytes.len());
        let line_start = bytes[..start]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let line_end = bytes[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |i| start + i);
        let line = bytes[..start].iter().filter(|&&b| b == b'\n').count() + 1;
        let column = start - line_start + 1;
        let underline_end = self.span.end.max(start + 1).min(line_end.max(start + 1));
        let underline_len = underline_end - start;
        let source_line = String::from_utf8_lossy(&bytes[line_start..line_end]);

        format!(
            "{file}:{line}:{column}: {}[{}]: {}\n{source_line}\n{}{}",
            self.severity.as_str(),
            self.code,
            self.message,
            " ".repeat(column - 1),
            "^".repeat(underline_len),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_codes_pin_strings_and_error_kinds() {
        let cases = [
            (
                DiagnosticCode::LexicalError,
                "NJL0001",
                ErrorKind::SyntaxError,
            ),
            (
                DiagnosticCode::ParseError,
                "NJP0001",
                ErrorKind::SyntaxError,
            ),
            (
                DiagnosticCode::SemanticError,
                "NJS0001",
                ErrorKind::SyntaxError,
            ),
            (
                DiagnosticCode::CodegenError,
                "NJC0001",
                ErrorKind::SyntaxError,
            ),
            (
                DiagnosticCode::UnsupportedSyntax,
                "NJP1001",
                ErrorKind::Unsupported,
            ),
            (
                DiagnosticCode::UnsupportedSemantic,
                "NJS1001",
                ErrorKind::Unsupported,
            ),
            (
                DiagnosticCode::UnsupportedCodegen,
                "NJC1001",
                ErrorKind::Unsupported,
            ),
        ];
        for (code, expected_str, expected_kind) in cases {
            assert_eq!(code.as_str(), expected_str);
            assert_eq!(code.to_string(), expected_str);
            assert_eq!(code.kind(), expected_kind);
        }

        let span = Span::new(4, 12);
        let diag = Diagnostic::codegen(span, "method code length 65536 exceeds 65535 bytes");
        assert_eq!(diag.span, span);
        assert_eq!(diag.severity, Severity::Error);
        assert_eq!(diag.code, DiagnosticCode::CodegenError);
        assert_eq!(diag.kind(), ErrorKind::SyntaxError);
        assert_eq!(diag.message, "method code length 65536 exceeds 65535 bytes");
    }
}
