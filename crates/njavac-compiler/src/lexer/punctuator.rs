use super::{Lexer, TokenKind, ascii_byte, format_unit};
use crate::diagnostic::{CompileResult, Diagnostic};

impl Lexer<'_> {
    /// Punctuation and operators, longest-match first for the multi-char forms.
    pub(super) fn punct(&mut self) -> CompileResult<TokenKind> {
        let start = self.pos;
        let u = self.bump();
        let kind = match ascii_byte(u) {
            Some(b'{') => TokenKind::LBrace,
            Some(b'}') => TokenKind::RBrace,
            Some(b'(') => TokenKind::LParen,
            Some(b')') => TokenKind::RParen,
            Some(b'[') => TokenKind::LBracket,
            Some(b']') => TokenKind::RBracket,
            Some(b';') => TokenKind::Semicolon,
            Some(b',') => TokenKind::Comma,
            Some(b'.') => {
                let dot = Some(u16::from(b'.'));
                if self.peek() == dot && self.peek2() == dot {
                    self.bump();
                    self.bump();
                    TokenKind::Ellipsis
                } else {
                    TokenKind::Dot
                }
            }
            Some(b'?') => TokenKind::Question,
            Some(b':') => {
                if self.peek() == Some(u16::from(b':')) {
                    self.bump();
                    TokenKind::ColonColon
                } else {
                    TokenKind::Colon
                }
            }
            Some(b'~') => TokenKind::Tilde,
            Some(b'!') => self.if_eq(TokenKind::NotEq, TokenKind::Bang),
            Some(b'=') => self.if_eq(TokenKind::EqEq, TokenKind::Assign),
            Some(b'+') => self.if_eq2(
                b'+',
                TokenKind::PlusPlus,
                TokenKind::PlusEq,
                TokenKind::Plus,
            ),
            Some(b'-') => match self.peek().and_then(ascii_byte) {
                Some(b'-') => {
                    self.bump();
                    TokenKind::MinusMinus
                }
                Some(b'=') => {
                    self.bump();
                    TokenKind::MinusEq
                }
                Some(b'>') => {
                    self.bump();
                    TokenKind::Arrow
                }
                _ => TokenKind::Minus,
            },
            Some(b'*') => self.if_eq(TokenKind::StarEq, TokenKind::Star),
            Some(b'/') => self.if_eq(TokenKind::SlashEq, TokenKind::Slash),
            Some(b'%') => self.if_eq(TokenKind::PercentEq, TokenKind::Percent),
            Some(b'&') => self.if_eq2(b'&', TokenKind::AmpAmp, TokenKind::AmpEq, TokenKind::Amp),
            Some(b'|') => self.if_eq2(
                b'|',
                TokenKind::PipePipe,
                TokenKind::PipeEq,
                TokenKind::Pipe,
            ),
            Some(b'^') => self.if_eq(TokenKind::CaretEq, TokenKind::Caret),
            Some(b'<') => self.less(),
            Some(b'>') => self.greater(),
            Some(b'@') => {
                return Err(Diagnostic::unsupported_syntax(
                    self.span_from(start),
                    "unsupported Java punctuator: @",
                ));
            }
            _ => {
                self.pos = start;
                return Err(self.unexpected_character());
            }
        };
        Ok(kind)
    }

    fn unexpected_character(&mut self) -> Diagnostic {
        let start = self.pos;
        let found = self.peek_char();
        let unit = self.bump();
        let shown = match found {
            Some(c) => {
                if c.len_utf16() == 2 {
                    self.bump();
                }
                format!("{c:?}")
            }
            None => format_unit(unit),
        };
        Diagnostic::lexical(
            self.span_from(start),
            format!("unexpected character: {shown}"),
        )
    }

    /// `op=` if the next unit is `=`, else `op`.
    fn if_eq(&mut self, eq: TokenKind, single: TokenKind) -> TokenKind {
        if self.peek() == Some(u16::from(b'=')) {
            self.bump();
            eq
        } else {
            single
        }
    }

    /// For `+`/`&`/`|`: the doubled form (`++`/`&&`/`||`), the `op=`
    /// compound form, else the single operator. Longest-match: doubled first.
    fn if_eq2(
        &mut self,
        ch: u8,
        doubled: TokenKind,
        eq: TokenKind,
        single: TokenKind,
    ) -> TokenKind {
        match self.peek().and_then(ascii_byte) {
            Some(c) if c == ch => {
                self.bump();
                doubled
            }
            Some(b'=') => {
                self.bump();
                eq
            }
            _ => single,
        }
    }

    /// `<`, `<=`, `<<`, `<<=`.
    fn less(&mut self) -> TokenKind {
        if self.peek() == Some(u16::from(b'<')) {
            self.bump();
            if self.peek() == Some(u16::from(b'=')) {
                self.bump();
                TokenKind::ShlEq
            } else {
                TokenKind::Shl
            }
        } else if self.peek() == Some(u16::from(b'=')) {
            self.bump();
            TokenKind::Le
        } else {
            TokenKind::Lt
        }
    }

    /// `>`, `>=`, `>>`, `>>=`, `>>>`, `>>>=`.
    fn greater(&mut self) -> TokenKind {
        if self.peek() != Some(u16::from(b'>')) {
            return if self.peek() == Some(u16::from(b'=')) {
                self.bump();
                TokenKind::Ge
            } else {
                TokenKind::Gt
            };
        }
        self.bump(); // second >
        if self.peek() == Some(u16::from(b'>')) {
            self.bump(); // third >
            if self.peek() == Some(u16::from(b'=')) {
                self.bump();
                TokenKind::UShrEq
            } else {
                TokenKind::UShr
            }
        } else if self.peek() == Some(u16::from(b'=')) {
            self.bump();
            TokenKind::ShrEq
        } else {
            TokenKind::Shr
        }
    }
}
