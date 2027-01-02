//! Lexer: source text -> flat token stream.
//!
//! Runs JLS 25 §3.3 pre-lex Unicode escape translation across the full source
//! text (with a zero-allocation fast path when the input is pure ASCII with no
//! `\u` escape marker), then performs JLS 25 §3.4–§3.10 line-terminator,
//! whitespace, comment, trailing ASCII `SUB` (`0x1A`), keyword, identifier, and
//! literal scanning.
//!
//! Every token carries its 1-based physical source line for `LineNumberTable`
//! and a byte `Span` aligned to valid UTF-8 boundaries in the original source.
//! Character literals decode to a single UTF-16 code unit; string literals and
//! text blocks decode to lossless UTF-16 `JavaString` payloads. Decimal minimum-magnitude
//! integer literals (`IntMinMag`/`LongMinMag`) remain distinct so the parser
//! accepts them only as the immediate operand of unary `-`.

use crate::diagnostic::{CompileResult, Diagnostic};
use crate::span::Span;
use std::borrow::Cow;

mod floating_point;
mod identifier;
mod literal;
mod punctuator;
mod text_block;
mod token;

pub use token::{ContextualKeyword, Token, TokenKind};

/// It is ignored as the last character of a source (JLS 25 §3.5).
const SUB: char = '\x1a';

/// Tokenize `source` into a flat token stream terminated by a single `Eof`.
pub fn lex(source: &str) -> CompileResult<Vec<Token>> {
    let buf = if needs_translation(source.as_bytes()) {
        translate_unicode(source)?
    } else {
        SourceBuf::Ascii(source.as_bytes())
    };
    Lexer {
        buf,
        pos: 0,
        ascii_line: 1,
    }
    .run()
}

fn needs_translation(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b >= 0x80 || (b == b'\\' && bytes.get(i + 1) == Some(&b'u')) {
            return true;
        }
        i += 1;
    }
    false
}

fn hex_val(b: u8) -> u16 {
    match b {
        b'0'..=b'9' => u16::from(b - b'0'),
        b'a'..=b'f' => u16::from(b - b'a' + 10),
        b'A'..=b'F' => u16::from(b - b'A' + 10),
        _ => unreachable!("checked ASCII hex digit"),
    }
}

fn next_char_boundary(source: &str, byte_idx: usize) -> usize {
    source[byte_idx..]
        .chars()
        .next()
        .map_or(source.len(), |ch| byte_idx + ch.len_utf8())
}

/// JLS 25 §3.3 pre-lex Unicode escape translation from raw UTF-8 source text to
/// UTF-16 code units with monotonic UTF-8-aligned byte offsets and physical line
/// numbers.
fn translate_unicode(source: &str) -> CompileResult<SourceBuf<'_>> {
    let bytes = source.as_bytes();
    let mut units = Vec::with_capacity(bytes.len());
    let mut starts = Vec::with_capacity(bytes.len() + 1);
    let mut lines = Vec::with_capacity(bytes.len() + 1);

    let mut i = 0usize;
    // The backslashes at the end of the result so far, also those from escapes, and whether its
    // last character comes from an escape.
    let mut backslashes = 0usize;
    let mut follows_escape = false;
    let mut raw_line = 1u32;

    while i < bytes.len() {
        let b = bytes[i];
        let is_eligible = follows_escape || backslashes.is_multiple_of(2);
        if b == b'\\' && is_eligible && bytes.get(i + 1) == Some(&b'u') {
            let esc_start = i;
            i += 2; // consume `\` and first `u`
            while bytes.get(i) == Some(&b'u') {
                i += 1;
            }
            let mut val = 0u16;
            for _ in 0..4 {
                match bytes.get(i) {
                    Some(&h) if h.is_ascii_hexdigit() => {
                        val = val * 16 + hex_val(h);
                        i += 1;
                    }
                    Some(_) => {
                        let err_end = next_char_boundary(source, i);
                        return Err(Diagnostic::lexical(
                            Span::new(esc_start, err_end),
                            "illegal unicode escape",
                        ));
                    }
                    None => {
                        return Err(Diagnostic::lexical(
                            Span::new(esc_start, bytes.len()),
                            "illegal unicode escape",
                        ));
                    }
                }
            }
            units.push(val);
            starts.push(esc_start);
            lines.push(raw_line);
            backslashes = if val == u16::from(b'\\') {
                backslashes + 1
            } else {
                0
            };
            follows_escape = true;
        } else if b == b'\\' {
            units.push(u16::from(b'\\'));
            starts.push(i);
            lines.push(raw_line);
            backslashes += 1;
            follows_escape = false;
            i += 1;
        } else {
            backslashes = 0;
            follows_escape = false;
            let ch = source[i..].chars().next().expect("valid UTF-8 char");
            let ch_len = ch.len_utf8();
            let mut utf16 = [0u16; 2];
            let encoded = ch.encode_utf16(&mut utf16);
            if encoded.len() == 1 {
                units.push(encoded[0]);
                starts.push(i);
                lines.push(raw_line);
            } else {
                units.push(encoded[0]);
                starts.push(i);
                lines.push(raw_line);
                units.push(encoded[1]);
                starts.push(i + ch_len);
                lines.push(raw_line);
            }
            if b == b'\r' || (b == b'\n' && !(i > 0 && bytes[i - 1] == b'\r')) {
                raw_line = raw_line.saturating_add(1);
            }
            i += ch_len;
        }
    }

    starts.push(bytes.len());
    lines.push(raw_line);
    Ok(SourceBuf::Translated {
        units,
        starts,
        lines,
    })
}

enum SourceBuf<'a> {
    Ascii(&'a [u8]),
    Translated {
        units: Vec<u16>,
        starts: Vec<usize>,
        lines: Vec<u32>,
    },
}

impl SourceBuf<'_> {
    #[inline(always)]
    fn len(&self) -> usize {
        match self {
            SourceBuf::Ascii(bytes) => bytes.len(),
            SourceBuf::Translated { units, .. } => units.len(),
        }
    }

    #[inline(always)]
    fn unit(&self, pos: usize) -> Option<u16> {
        match self {
            SourceBuf::Ascii(bytes) => bytes.get(pos).map(|&b| u16::from(b)),
            SourceBuf::Translated { units, .. } => units.get(pos).copied(),
        }
    }

    #[inline(always)]
    fn byte_offset(&self, pos: usize) -> usize {
        match self {
            SourceBuf::Ascii(_) => pos,
            SourceBuf::Translated { starts, .. } => starts[pos],
        }
    }
}

struct Lexer<'a> {
    buf: SourceBuf<'a>,
    pos: usize,
    ascii_line: u32,
}

impl Lexer<'_> {
    #[inline(always)]
    fn peek(&self) -> Option<u16> {
        self.buf.unit(self.pos)
    }

    #[inline(always)]
    fn peek2(&self) -> Option<u16> {
        self.buf.unit(self.pos + 1)
    }

    /// The character here, if it is not a surrogate without its pair.
    #[inline(always)]
    fn peek_char(&self) -> Option<char> {
        let unit = self.peek()?;
        match ascii_byte(unit) {
            Some(byte) => Some(char::from(byte)),
            None => self.wide_char(unit),
        }
    }

    #[inline(never)]
    fn wide_char(&self, unit: u16) -> Option<char> {
        let units = [Some(unit), self.peek2()].into_iter().flatten();
        char::decode_utf16(units).next()?.ok()
    }

    #[inline(always)]
    fn current_line(&self) -> u32 {
        match &self.buf {
            SourceBuf::Ascii(_) => self.ascii_line,
            SourceBuf::Translated { lines, .. } => lines[self.pos],
        }
    }

    #[inline(always)]
    fn byte_offset(&self, pos: usize) -> usize {
        self.buf.byte_offset(pos)
    }

    #[inline(always)]
    fn span_from(&self, start_pos: usize) -> Span {
        Span::new(self.byte_offset(start_pos), self.byte_offset(self.pos))
    }

    /// Advance one UTF-16 code unit. On the pure-ASCII fast path, track raw
    /// line terminators directly (bare CR and LF advance one line; LF after CR
    /// does not advance a second time). On the translated path, physical lines
    /// are precomputed in `SourceBuf::Translated::lines`.
    #[inline(always)]
    fn bump(&mut self) -> u16 {
        let u = self.buf.unit(self.pos).expect("bump past end of input");
        if let SourceBuf::Ascii(bytes) = self.buf {
            let preceded_by_cr = self.pos > 0 && bytes[self.pos - 1] == b'\r';
            if u == u16::from(b'\r') || (u == u16::from(b'\n') && !preceded_by_cr) {
                self.ascii_line = self.ascii_line.saturating_add(1);
            }
        }
        self.pos += 1;
        u
    }

    /// Skip the units from here on that `is_skipped` accepts. It must not accept a line terminator,
    /// because the lines are not counted here.
    #[inline(always)]
    fn skip_while(&mut self, is_skipped: impl Fn(u16) -> bool) {
        self.pos += match &self.buf {
            SourceBuf::Ascii(bytes) => {
                let rest = bytes[self.pos..].iter();
                rest.take_while(|&&it| is_skipped(u16::from(it))).count()
            }
            SourceBuf::Translated { units, .. } => {
                let rest = units[self.pos..].iter();
                rest.take_while(|&&it| is_skipped(it)).count()
            }
        };
    }

    fn run(mut self) -> CompileResult<Vec<Token>> {
        // Presize at roughly one token per 3 units to avoid repeated Vec reallocations.
        let mut tokens = Vec::with_capacity(self.buf.len() / 3 + 8);
        loop {
            self.skip_trivia()?;
            let line = self.current_line();
            let start = self.pos;
            let u = match self.peek() {
                None => {
                    tokens.push(Token {
                        kind: TokenKind::Eof,
                        line,
                        span: Span::empty(self.byte_offset(start)),
                        keyword: None,
                    });
                    return Ok(tokens);
                }
                // JLS 25 §3.5: ignore one optional trailing ASCII SUB (0x1A) at EOF.
                Some(u) if u == SUB as u16 && self.peek2().is_none() => {
                    self.bump();
                    tokens.push(Token {
                        kind: TokenKind::Eof,
                        line: self.current_line(),
                        span: Span::empty(self.byte_offset(self.pos)),
                        keyword: None,
                    });
                    return Ok(tokens);
                }
                Some(u) => u,
            };

            let mut keyword = None;
            let kind = if self.is_at_text_block_delimiter() {
                self.text_block()?
            } else if u == u16::from(b'"') {
                self.string_literal()?
            } else if u == u16::from(b'\'') {
                self.char_literal()?
            } else if is_ascii_digit(u)
                || (u == u16::from(b'.') && self.peek2().is_some_and(is_ascii_digit))
            {
                self.number()?
            } else if self.peek_char().is_some_and(identifier::is_start) {
                let kind;
                (kind, keyword) = self.ident_or_keyword();
                kind
            } else {
                self.punct()?
            };
            tokens.push(Token {
                kind,
                line,
                span: self.span_from(start),
                keyword,
            });
        }
    }

    /// Skip JLS 25 §3.6 whitespace (SP, HT, FF, CR, LF) and `//` / `/* */` comments.
    fn skip_trivia(&mut self) -> CompileResult<()> {
        loop {
            self.skip_while(|unit| unit == u16::from(b' '));
            match self.peek().and_then(ascii_byte) {
                Some(b'\t' | b'\x0c' | b'\r' | b'\n') => {
                    self.bump();
                }
                Some(b'/') if self.peek2() == Some(u16::from(b'/')) => {
                    self.bump();
                    self.bump();
                    self.skip_while(|unit| !matches!(ascii_byte(unit), Some(b'\r' | b'\n')));
                }
                Some(b'/') if self.peek2() == Some(u16::from(b'*')) => {
                    let start = self.pos;
                    self.bump();
                    self.bump();
                    loop {
                        match self.peek() {
                            None => {
                                return Err(Diagnostic::lexical(
                                    self.span_from(start),
                                    "unterminated block comment",
                                ));
                            }
                            Some(u)
                                if u == u16::from(b'*')
                                    && self.peek2() == Some(u16::from(b'/')) =>
                            {
                                self.bump();
                                self.bump();
                                break;
                            }
                            _ => {
                                self.bump();
                            }
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn ident_or_keyword(&mut self) -> (TokenKind, Option<ContextualKeyword>) {
        let start = self.pos;
        let mut has_ignored = false;
        self.skip_while(|unit| {
            ascii_byte(unit)
                .is_some_and(|it| it.is_ascii_alphanumeric() || matches!(it, b'_' | b'$'))
        });
        while let Some(c) = self.peek_char() {
            let ends_source = c == SUB && self.peek2().is_none();
            if ends_source || !identifier::is_part(c) {
                break;
            }
            has_ignored |= identifier::is_ignored(c);
            for _ in 0..c.len_utf16() {
                self.bump();
            }
        }
        let text = match &self.buf {
            SourceBuf::Ascii(bytes) => {
                Cow::Borrowed(std::str::from_utf8(&bytes[start..self.pos]).unwrap())
            }
            SourceBuf::Translated { units, .. } => {
                Cow::Owned(String::from_utf16(&units[start..self.pos]).unwrap())
            }
        };
        // A word is a keyword only if it is written without ignored characters (JLS 25 §3.9).
        if let Some(kind) = keyword_kind(&text) {
            return (kind, None);
        }
        let keyword = contextual_keyword(&text);
        let mut name = text.into_owned();
        if has_ignored {
            name.retain(|c| !identifier::is_ignored(c));
        }
        (TokenKind::Ident(name), keyword)
    }
}

fn contextual_keyword(text: &str) -> Option<ContextualKeyword> {
    Some(match text {
        "module" => ContextualKeyword::Module,
        "non" => ContextualKeyword::Non,
        "permits" => ContextualKeyword::Permits,
        "record" => ContextualKeyword::Record,
        "sealed" => ContextualKeyword::Sealed,
        "var" => ContextualKeyword::Var,
        "when" => ContextualKeyword::When,
        "yield" => ContextualKeyword::Yield,
        _ => return None,
    })
}

fn keyword_kind(text: &str) -> Option<TokenKind> {
    Some(match text {
        "public" => TokenKind::Public,
        "private" => TokenKind::Private,
        "protected" => TokenKind::Protected,
        "class" => TokenKind::Class,
        "static" => TokenKind::Static,
        "void" => TokenKind::Void,
        "int" => TokenKind::Int,
        "long" => TokenKind::Long,
        "float" => TokenKind::Float,
        "double" => TokenKind::Double,
        "boolean" => TokenKind::Boolean,
        "char" => TokenKind::Char,
        "byte" => TokenKind::Byte,
        "short" => TokenKind::Short,
        "true" => TokenKind::True,
        "false" => TokenKind::False,
        "null" => TokenKind::Null,
        "if" => TokenKind::If,
        "else" => TokenKind::Else,
        "final" => TokenKind::Final,
        "while" => TokenKind::While,
        "for" => TokenKind::For,
        "do" => TokenKind::Do,
        "break" => TokenKind::Break,
        "continue" => TokenKind::Continue,
        "switch" => TokenKind::Switch,
        "case" => TokenKind::Case,
        "default" => TokenKind::Default,
        "return" => TokenKind::Return,
        "new" => TokenKind::New,
        "abstract" => TokenKind::Abstract,
        "assert" => TokenKind::Assert,
        "catch" => TokenKind::Catch,
        "const" => TokenKind::Const,
        "enum" => TokenKind::Enum,
        "extends" => TokenKind::Extends,
        "finally" => TokenKind::Finally,
        "goto" => TokenKind::Goto,
        "implements" => TokenKind::Implements,
        "import" => TokenKind::Import,
        "instanceof" => TokenKind::InstanceOf,
        "interface" => TokenKind::Interface,
        "native" => TokenKind::Native,
        "package" => TokenKind::Package,
        "strictfp" => TokenKind::Strictfp,
        "super" => TokenKind::Super,
        "synchronized" => TokenKind::Synchronized,
        "this" => TokenKind::This,
        "throw" => TokenKind::Throw,
        "throws" => TokenKind::Throws,
        "transient" => TokenKind::Transient,
        "try" => TokenKind::Try,
        "volatile" => TokenKind::Volatile,
        "_" => TokenKind::Underscore,
        _ => return None,
    })
}

#[inline(always)]
pub(super) fn ascii_byte(u: u16) -> Option<u8> {
    (u <= 0x7F).then_some(u as u8)
}

fn is_ascii_digit(u: u16) -> bool {
    ascii_byte(u).is_some_and(|b| b.is_ascii_digit())
}

/// Format a UTF-16 code unit safely for diagnostics without panicking on
/// unpaired surrogates.
pub(super) fn format_unit(u: u16) -> String {
    match char::from_u32(u32::from(u)) {
        Some(ch) => format!("{ch:?}"),
        None => format!("U+{u:04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::DiagnosticCode;
    use crate::java_string::JavaString;

    #[test]
    fn a_token_is_displayed_as_in_source() {
        let source = "public private protected class static void int long float double \
                      boolean char byte short true false null if else final while for do \
                      break continue switch case default return new abstract assert catch \
                      const enum extends finally goto implements import instanceof \
                      interface native package strictfp super synchronized this throw \
                      throws transient try volatile _ name { } ( ) [ ] ; , . ... ? : :: -> \
                      = + - * / % & | ^ ~ ! && || << >> >>> < > <= >= == != ++ -- += -= *= \
                      /= %= &= |= ^= <<= >>= >>>=";
        let tokens = lex(source).unwrap();
        let displayed: Vec<_> = tokens.iter().map(|it| it.kind.to_string()).collect();
        let expected = source.split_whitespace().map(|it| format!("`{it}`"));
        let expected: Vec<_> = expected.chain(["the end of the file".to_owned()]).collect();
        assert_eq!(displayed, expected);
    }

    /// The kinds of the tokens before the end, and their texts in the source.
    fn words(source: &str) -> Vec<(TokenKind, &str)> {
        let mut tokens = lex(source).unwrap_or_else(|it| panic!("{source:?}: {it:?}"));
        assert_eq!(tokens.pop().unwrap().kind, TokenKind::Eof);
        let text = |span: Span| &source[span.start..span.end];
        let word = |it: Token| (it.kind, text(it.span));
        tokens.into_iter().map(word).collect()
    }

    #[test]
    fn a_contextual_keyword_has_no_ignored_character() {
        let keywords = |source: &str| {
            let tokens = lex(source).unwrap_or_else(|it| panic!("{source:?}: {it:?}"));
            tokens.into_iter().map(|it| it.keyword).collect::<Vec<_>>()
        };
        for (word, keyword) in [
            ("module", ContextualKeyword::Module),
            ("non", ContextualKeyword::Non),
            ("permits", ContextualKeyword::Permits),
            ("record", ContextualKeyword::Record),
            ("sealed", ContextualKeyword::Sealed),
            ("var", ContextualKeyword::Var),
            ("when", ContextualKeyword::When),
            ("yield", ContextualKeyword::Yield),
        ] {
            assert_eq!(keywords(word), [Some(keyword), None], "{word}");
            let (first, rest) = word.split_at(1);
            let escaped = format!("\\u{:04x}{rest}", u32::from(first.as_bytes()[0]));
            assert_eq!(keywords(&escaped), [Some(keyword), None], "{escaped}");
            for other in [
                format!("{first}\u{200b}{rest}"),
                format!("{word}\x7f"),
                format!("{first}\\u0000{rest}"),
            ] {
                assert_eq!(keywords(&other), [None, None], "{other:?}");
            }
        }
    }

    #[test]
    fn a_word_goes_on_with_each_character_of_an_identifier() {
        for (word, name) in [
            // The source has ASCII characters only.
            ("i\x01f", "if"),
            ("_\x7f", "_"),
            ("a\x1ab", "ab"),
            // An ignored character makes a name of a reserved word.
            ("cl\u{200b}ass", "class"),
            ("_\u{200b}", "_"),
            ("tr\\u200bue", "true"),
            // Only those up to U+FFFF are left out.
            ("a\u{200b}\\uDB40\\uDC01b", "a\u{e0001}b"),
            ("cl\u{e0001}ass", "cl\u{e0001}ass"),
            // No character is cut to a byte or to one of its surrogates.
            ("int\\u0120x", "int\u{120}x"),
            ("\u{1d49c}b\u{1d49c}", "\u{1d49c}b\u{1d49c}"),
            ("\\uD835\\uDC9Cb\\uD835\\uuDC9C", "\u{1d49c}b\u{1d49c}"),
        ] {
            let source = format!("int {word}=if");
            let expected = [
                (TokenKind::Int, "int"),
                (TokenKind::Ident(name.to_owned()), word),
                (TokenKind::Assign, "="),
                (TokenKind::If, "if"),
            ];
            assert_eq!(words(&source), expected, "{source:?}");
        }
        for end in ["\x1a", "\\u001a"] {
            assert_eq!(words(&format!("int{end}")), [(TokenKind::Int, "int")]);
        }
    }

    #[test]
    fn a_character_that_starts_no_token_is_an_error() {
        for (before, found, shown) in [
            ("", "\u{200b}", r"'\u{200b}'"),
            ("", "\u{661}", "'\u{661}'"),
            ("a", "\u{b2}", "'\u{b2}'"),
            ("a", r"\uD835", "U+D835"),
            ("", r"\uDC9C", "U+DC9C"),
            ("", "\u{1f600}", "'\u{1f600}'"),
            ("a", r"\uD83D\uDE00", "'\u{1f600}'"),
        ] {
            let source = format!("{before}{found}x");
            let error = lex(&source).unwrap_err();
            assert_eq!(error.code, DiagnosticCode::LexicalError);
            assert_eq!(error.message, format!("unexpected character: {shown}"));
            let place = Span::new(before.len(), before.len() + found.len());
            assert_eq!(error.span, place, "{source:?}");
        }
    }

    #[test]
    fn a_backslash_from_an_escape_counts_for_the_next_one() {
        for (source, expected) in [
            // The last backslash follows three others.
            (r#""\u005c\\\u006e""#, r"\\u006e"),
            (r#""\u005c\u005c\\u006e""#, r"\\u006e"),
            // It follows two or four others, or an escape.
            (r#""\u005c\\u002f""#, r"\/"),
            (r#""\u005c\\\\u006e""#, r"\\n"),
            (r#""\\\u005c\u006e""#, "\\\n"),
            // An escape for another character ends the row.
            (r#""\u005c\u006e\\u006e""#, "\n\\u006e"),
        ] {
            let tokens = lex(source).expect(source);
            let literal = TokenKind::StringLit(JavaString::from(expected));
            assert_eq!(tokens[0].kind, literal, "{source}");
        }
    }

    #[test]
    fn prelex_sub_form_feed_physical_lines_and_fast_path_equivalence() {
        // Trailing raw SUB (0x1A) and escaped \u001a are consumed cleanly as EOF.
        for src in ["int x = 1;\x1a", "int x = 1;\\u001a"] {
            let tokens = lex(src).expect("trailing SUB should lex");
            assert_eq!(tokens.last().map(|t| &t.kind), Some(&TokenKind::Eof));
            assert_eq!(tokens.len(), 6);
        }

        // SUB inside comments, string literals, and char literals is preserved as data.
        let sub_data = "// \x1a\n/* \x1a */ \"\x1a\" '\\u001a' '\x1a'";
        let tokens = lex(sub_data).expect("SUB inside comments/literals should lex");
        assert_eq!(
            tokens[0].kind,
            TokenKind::StringLit(JavaString::from_units(vec![0x001A]))
        );
        assert_eq!(tokens[1].kind, TokenKind::CharLit(0x001A));
        assert_eq!(tokens[2].kind, TokenKind::CharLit(0x001A));

        // Escaped form feed (\u000c) acts as whitespace.
        let ff_tokens = lex("int\\u000ca\\u000c=\\u000c1;").expect("form feed should lex");
        assert_eq!(ff_tokens[0].kind, TokenKind::Int);
        assert_eq!(ff_tokens[1].kind, TokenKind::Ident("a".into()));
        assert_eq!(ff_tokens[2].kind, TokenKind::Assign);
        assert_eq!(ff_tokens[3].kind, TokenKind::IntLit(1));

        // Physical line numbers track raw newlines, not escaped \u000d\u000a.
        let esc_nl = lex("// comment\\u000d\\u000a int x = 1;").unwrap();
        assert_eq!(esc_nl[0].kind, TokenKind::Int);
        assert_eq!(esc_nl[0].line, 1);
        let raw_nl = lex("// comment\r\n int x = 1;").unwrap();
        assert_eq!(raw_nl[0].kind, TokenKind::Int);
        assert_eq!(raw_nl[0].line, 2);

        // SourceBuf::Ascii fast path and SourceBuf::Translated match token-for-token
        // across LF, CRLF, bare CR, repeated CR, and form feed.
        let ascii_src = "public class X {\r\n    String\x0cs = \"hi\";\r    Object o = null;\r\r    int k = 1;\n    \
                         String i\x01f = \"\"\" \t\x0c\r\n  a\r   b \\\r\n  c\n  \\\r  d\"\"\"; int l;}\n// End";
        let translated_src = format!("{ascii_src}/* \\u0041 */");
        let ascii_toks = lex(ascii_src).unwrap();
        let trans_toks = lex(&translated_src).unwrap();
        assert_eq!(ascii_toks.len(), trans_toks.len());
        for (a, t) in ascii_toks[..ascii_toks.len() - 1]
            .iter()
            .zip(&trans_toks[..trans_toks.len() - 1])
        {
            assert_eq!(a.kind, t.kind);
            assert_eq!(a.span, t.span);
            assert_eq!(a.line, t.line);
        }

        // A text block has the line of its opening quotes, and its line terminators count.
        let block = ascii_toks
            .iter()
            .position(|it| it.kind == TokenKind::StringLit(JavaString::from("a\n b c\nd")));
        let block = block.expect("the text block is decoded");
        assert_eq!(ascii_toks[block].line, 6);
        assert_eq!(ascii_toks[block + 1].line, 11);
    }
}
