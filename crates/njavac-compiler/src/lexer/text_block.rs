//! Text blocks (JLS 25 §3.10.6).

use super::{Lexer, TokenKind, ascii_byte};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::java_string::JavaString;

const QUOTE: u16 = b'"' as u16;
const LINE_FEED: u16 = b'\n' as u16;

/// The content of a text block, with its escapes decoded. A character from an escape is text
/// even if it is white space, because the indentation is removed before escapes are interpreted.
struct Content {
    units: Vec<u16>,
    lines: Vec<Line>,
    /// The smallest indentation of the lines with text.
    indentation: usize,
}

struct Line {
    /// Where the line starts in the units of the content.
    start: usize,
    /// Where its text ends, before the white space at its end. A blank line has no text.
    text_end: Option<usize>,
    /// Whether a backslash joins it to the next line.
    is_joined: bool,
}

impl Lexer<'_> {
    pub(super) fn is_at_text_block_delimiter(&self) -> bool {
        (self.pos..self.pos + 3).all(|it| self.buf.unit(it) == Some(QUOTE))
    }

    pub(super) fn text_block(&mut self) -> CompileResult<TokenKind> {
        let start = self.pos;
        self.text_block_delimiter();
        while matches!(
            self.peek().and_then(ascii_byte),
            Some(b' ' | b'\t' | b'\x0c')
        ) {
            self.bump();
        }
        if !self.line_terminator() {
            if self.peek().is_some() {
                self.bump();
            }
            return Err(Diagnostic::lexical(
                self.span_from(start),
                "text block without a line terminator after the opening quotes",
            ));
        }
        let mut content = Content::new();
        loop {
            if self.is_at_text_block_delimiter() {
                self.text_block_delimiter();
                return Ok(TokenKind::StringLit(content.value()));
            }
            if self.line_terminator() {
                content.start_line();
                continue;
            }
            if self.peek().is_none() {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "unterminated text block",
                ));
            }
            let unit = self.bump();
            if unit != u16::from(b'\\') {
                if is_white_space(unit) {
                    content.units.push(unit);
                } else {
                    content.push_text(Some(unit));
                }
            } else if self.line_terminator() {
                content.push_text(None);
                content.line().is_joined = true;
                content.start_line();
            } else {
                let unit = self.decode_escape()?;
                content.push_text(Some(unit));
            }
        }
    }

    fn text_block_delimiter(&mut self) {
        for _ in 0..3 {
            self.bump();
        }
    }

    /// Consume a line terminator (JLS 25 §3.4), if there is one.
    fn line_terminator(&mut self) -> bool {
        let first = self.peek().and_then(ascii_byte);
        if !matches!(first, Some(b'\r' | b'\n')) {
            return false;
        }
        self.bump();
        if first == Some(b'\r') && self.peek() == Some(LINE_FEED) {
            self.bump();
        }
        true
    }
}

impl Content {
    fn new() -> Self {
        let mut content = Self {
            units: Vec::new(),
            lines: Vec::new(),
            indentation: usize::MAX,
        };
        content.start_line();
        content
    }

    fn line(&mut self) -> &mut Line {
        self.lines.last_mut().expect("the content has a line")
    }

    /// Start another line.
    fn start_line(&mut self) {
        self.lines.push(Line {
            start: self.units.len(),
            text_end: None,
            is_joined: false,
        });
    }

    /// Add text to the line. A backslash that joins lines is text without a character.
    fn push_text(&mut self, unit: Option<u16>) {
        let before = self.units.len();
        self.units.extend(unit);
        let end = self.units.len();
        let line = self.line();
        let indentation = before - line.start;
        if line.text_end.replace(end).is_none() {
            self.indentation = self.indentation.min(indentation);
        }
    }

    /// The string of the text block. The last line counts for the indentation even if it is
    /// blank.
    fn value(mut self) -> JavaString {
        let end = self.units.len();
        let last = self.line();
        if last.text_end.is_none() {
            let indentation = end - last.start;
            self.indentation = self.indentation.min(indentation);
        }
        let mut value = Vec::with_capacity(self.units.len() + self.lines.len());
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 && !self.lines[index - 1].is_joined {
                value.push(LINE_FEED);
            }
            if let Some(end) = line.text_end {
                value.extend_from_slice(&self.units[line.start + self.indentation..end]);
            }
        }
        JavaString::from_units(value)
    }
}

/// Whether `java.lang.Character.isWhitespace` accepts the character. No supplementary character
/// is white space.
fn is_white_space(unit: u16) -> bool {
    matches!(
        unit,
        0x0009..=0x000D
            | 0x001C..=0x0020
            | 0x1680
            | 0x2000..=0x2006
            | 0x2008..=0x200A
            | 0x2028
            | 0x2029
            | 0x205F
            | 0x3000
    )
}
