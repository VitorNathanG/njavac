use super::{is_primitive_type, is_valid_type_ident};
use crate::lexer::{Token, TokenKind};

/// Linear-time, zero-allocation single-pass lookahead cursor shared by the detection of
/// enhanced `for` headers, `switch` pattern labels, and casts.
pub(super) struct TypeLookahead<'a> {
    tokens: &'a [Token],
    pos: usize,
    /// Remaining virtual `>` tokens split out of `>>` or `>>>` while closing
    /// nested generic `TypeArguments`. While non-zero, `peek()` returns `None`
    /// so over-closing shifts fail immediately when a non-`>` token is expected.
    pending_gt: u8,
}

impl<'a> TypeLookahead<'a> {
    pub(super) fn new(tokens: &'a [Token], pos: usize) -> Self {
        Self {
            tokens,
            pos,
            pending_gt: 0,
        }
    }

    fn peek(&self) -> Option<&'a TokenKind> {
        if self.pending_gt > 0 {
            return None;
        }
        self.tokens.get(self.pos).map(|t| &t.kind)
    }

    fn peek_next_raw(&self) -> Option<&'a TokenKind> {
        debug_assert_eq!(self.pending_gt, 0);
        self.tokens.get(self.pos + 1).map(|t| &t.kind)
    }

    fn bump(&mut self) {
        debug_assert_eq!(self.pending_gt, 0);
        if self.pos < self.tokens.len() && !matches!(self.tokens[self.pos].kind, TokenKind::Eof) {
            self.pos += 1;
        }
    }

    fn consume_gt(&mut self) -> bool {
        if self.pending_gt > 0 {
            self.pending_gt -= 1;
            return true;
        }
        match self.tokens.get(self.pos).map(|t| &t.kind) {
            Some(TokenKind::Gt) => {
                self.pos += 1;
                true
            }
            Some(TokenKind::Shr) => {
                self.pos += 1;
                self.pending_gt = 1;
                true
            }
            Some(TokenKind::UShr) => {
                self.pos += 1;
                self.pending_gt = 2;
                true
            }
            _ => false,
        }
    }

    fn match_array_dims(&mut self) -> Option<usize> {
        let mut dims = 0;
        while matches!(self.peek(), Some(TokenKind::LBracket)) {
            self.bump();
            if !matches!(self.peek(), Some(TokenKind::RBracket)) {
                return None;
            }
            self.bump();
            dims += 1;
        }
        Some(dims)
    }

    fn match_class_type(&mut self) -> bool {
        let mut saw_type_args = false;
        let mut last_seg_valid_type;
        loop {
            let Some(TokenKind::Ident(seg)) = self.peek() else {
                return false;
            };
            let valid_type = is_valid_type_ident(seg);
            if saw_type_args && !valid_type {
                return false;
            }
            self.bump();
            if matches!(self.peek(), Some(TokenKind::Lt)) {
                if !valid_type || !self.match_type_arguments() {
                    return false;
                }
                saw_type_args = true;
            }
            last_seg_valid_type = valid_type;
            if matches!(self.peek(), Some(TokenKind::Dot)) {
                self.bump();
            } else {
                break;
            }
        }
        last_seg_valid_type
    }

    fn match_type_arguments(&mut self) -> bool {
        debug_assert!(matches!(self.peek(), Some(TokenKind::Lt)));
        self.bump();
        if !self.match_type_argument() {
            return false;
        }
        while matches!(self.peek(), Some(TokenKind::Comma)) {
            self.bump();
            if !self.match_type_argument() {
                return false;
            }
        }
        self.consume_gt()
    }

    fn match_type_argument(&mut self) -> bool {
        if matches!(self.peek(), Some(TokenKind::Question)) {
            self.bump();
            if matches!(self.peek(), Some(TokenKind::Extends | TokenKind::Super)) {
                self.bump();
                return self.match_reference_type();
            }
            return true;
        }
        self.match_reference_type()
    }

    fn match_reference_type(&mut self) -> bool {
        if self.peek().is_some_and(is_primitive_type) {
            self.bump();
            return self.match_array_dims().is_some_and(|dims| dims >= 1);
        }
        if !self.match_class_type() {
            return false;
        }
        self.match_array_dims().is_some()
    }

    /// Match the type and the `)` of a cast to a class, interface, or array type, and
    /// the start of its operand (JLS 25 §15.16). Only the operand tells a name in
    /// parentheses from an expression.
    pub(super) fn match_reference_cast(&mut self) -> bool {
        if !self.match_reference_type() || !matches!(self.peek(), Some(TokenKind::RParen)) {
            return false;
        }
        self.bump();
        self.peek().is_some_and(|token| match token {
            TokenKind::Plus | TokenKind::Minus | TokenKind::PlusPlus | TokenKind::MinusMinus => {
                false
            }
            // An operand too, whose own error is that it has no `-`.
            TokenKind::IntMinMag | TokenKind::LongMinMag => true,
            _ => can_start_java_expr(token),
        })
    }

    fn consume_var_ident(&mut self) -> Option<bool> {
        let is_unnamed = match self.peek()? {
            TokenKind::Ident(_) => false,
            TokenKind::Underscore => true,
            _ => return None,
        };
        self.bump();
        Some(is_unnamed)
    }

    pub(super) fn match_enhanced_for_header(&mut self) -> bool {
        if matches!(self.peek(), Some(TokenKind::Final)) {
            self.bump();
        }
        if matches!(self.peek(), Some(TokenKind::Ident(s)) if s == "var")
            && !matches!(self.peek_next_raw(), Some(TokenKind::Dot))
        {
            self.bump();
            return self.consume_var_ident().is_some()
                && matches!(self.peek(), Some(TokenKind::Colon));
        }
        if self.peek().is_some_and(is_primitive_type) {
            self.bump();
        } else if !self.match_class_type() {
            return false;
        }
        if self.match_array_dims().is_none() {
            return false;
        }
        let Some(is_unnamed) = self.consume_var_ident() else {
            return false;
        };
        let Some(trailing_dims) = self.match_array_dims() else {
            return false;
        };
        if is_unnamed && trailing_dims > 0 {
            return false;
        }
        matches!(self.peek(), Some(TokenKind::Colon))
    }

    pub(super) fn match_switch_pattern_label(&mut self) -> bool {
        if !self.match_pattern(PatternContext::Case) {
            return false;
        }
        while matches!(self.peek(), Some(TokenKind::Comma)) {
            self.bump();
            if !self.match_pattern(PatternContext::Case) {
                return false;
            }
        }
        match self.peek() {
            Some(TokenKind::Colon | TokenKind::Arrow) => true,
            Some(TokenKind::Ident(s)) if s == "when" => {
                self.bump();
                self.peek().is_some_and(can_start_java_expr)
            }
            _ => false,
        }
    }

    fn match_record_pattern_args(&mut self) -> bool {
        debug_assert!(matches!(self.peek(), Some(TokenKind::LParen)));
        self.bump();
        if matches!(self.peek(), Some(TokenKind::RParen)) {
            self.bump();
            return true;
        }
        if !self.match_pattern(PatternContext::Component) {
            return false;
        }
        while matches!(self.peek(), Some(TokenKind::Comma)) {
            self.bump();
            if !self.match_pattern(PatternContext::Component) {
                return false;
            }
        }
        if !matches!(self.peek(), Some(TokenKind::RParen)) {
            return false;
        }
        self.bump();
        true
    }

    fn match_pattern(&mut self, context: PatternContext) -> bool {
        if context == PatternContext::Component
            && matches!(self.peek(), Some(TokenKind::Underscore))
        {
            self.bump();
            return true;
        }
        let has_final = if matches!(self.peek(), Some(TokenKind::Final)) {
            self.bump();
            true
        } else {
            false
        };
        if context == PatternContext::Component
            && matches!(self.peek(), Some(TokenKind::Ident(s)) if s == "var")
            && !matches!(self.peek_next_raw(), Some(TokenKind::Dot))
        {
            self.bump();
            return self.consume_var_ident().is_some();
        }
        if self.peek().is_some_and(is_primitive_type) {
            self.bump();
            let min_dims = usize::from(context == PatternContext::Case);
            return self.match_array_dims().is_some_and(|dims| dims >= min_dims)
                && self.consume_var_ident().is_some();
        }
        if !self.match_class_type() {
            return false;
        }
        if !has_final && matches!(self.peek(), Some(TokenKind::LParen)) {
            return self.match_record_pattern_args();
        }
        self.match_array_dims().is_some() && self.consume_var_ident().is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PatternContext {
    Case,
    Component,
}

/// Closed JLS 25 expression first-set used to confirm that a plausible expression
/// follows a guarded `when` prefix or the parentheses of a cast.
fn can_start_java_expr(tok: &TokenKind) -> bool {
    matches!(
        tok,
        TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::IntLit(_)
            | TokenKind::LongLit(_)
            | TokenKind::FloatLit(_)
            | TokenKind::DoubleLit(_)
            | TokenKind::CharLit(_)
            | TokenKind::StringLit(_)
            | TokenKind::LParen
            | TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Tilde
            | TokenKind::Bang
            | TokenKind::PlusPlus
            | TokenKind::MinusMinus
            | TokenKind::Switch
            | TokenKind::New
            | TokenKind::Void
            | TokenKind::This
            | TokenKind::Super
            | TokenKind::Ident(_)
    ) || is_primitive_type(tok)
}
