use super::is_primitive_type;
use crate::lexer::{ContextualKeyword, Token, TokenKind};

/// Cursor that reads types without a syntax tree, in one pass, to tell a declaration, a pattern
/// or a cast from an expression, and the creation of an array from that of an object.
pub(super) struct TypeLookahead<'a> {
    tokens: &'a [Token],
    pos: usize,
    /// Remaining virtual `>` tokens split out of `>>` or `>>>` while closing
    /// nested generic `TypeArguments`. While non-zero, `peek()` returns `None`
    /// so over-closing shifts fail immediately when a non-`>` token is expected.
    pending_gt: u8,
}

/// The properties of a type that decide which places in a program can have it.
struct TypeShape {
    is_primitive: bool,
    /// Whether each identifier for a class or interface can name one (JLS 25 §3.8).
    has_valid_names: bool,
    dims: usize,
}

impl TypeShape {
    fn is_reference(&self) -> bool {
        !self.is_primitive || self.dims > 0
    }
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

    fn is_at_keyword(&self, keyword: ContextualKeyword) -> bool {
        self.pending_gt == 0 && self.tokens[self.pos].keyword == Some(keyword)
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

    /// Skip the annotations that start here. Return whether there is one.
    fn skip_annotations(&mut self) -> bool {
        let start = self.pos;
        while matches!(self.peek(), Some(TokenKind::At))
            && matches!(self.peek_next_raw(), Some(TokenKind::Ident(_)))
        {
            self.bump();
            self.bump();
            while matches!(self.peek(), Some(TokenKind::Dot))
                && matches!(self.peek_next_raw(), Some(TokenKind::Ident(_)))
            {
                self.bump();
                self.bump();
            }
            if matches!(self.peek(), Some(TokenKind::LParen)) {
                self.skip_parentheses();
            }
        }
        self.pos > start
    }

    /// Skip a `(` and all tokens up to its `)`.
    fn skip_parentheses(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Some(TokenKind::LParen) => depth += 1,
                Some(TokenKind::RParen) => depth -= 1,
                None | Some(TokenKind::Eof) => return,
                _ => {}
            }
            self.bump();
            if depth == 0 {
                return;
            }
        }
    }

    /// Skip `final` and annotations before the type of a variable. Return whether there is one.
    fn skip_variable_modifiers(&mut self) -> bool {
        let start = self.pos;
        self.skip_annotations();
        if matches!(self.peek(), Some(TokenKind::Final)) {
            self.bump();
            self.skip_annotations();
        }
        self.pos > start
    }

    /// Match annotations and the `[` or `...` that they belong to.
    pub(super) fn match_annotated_brackets(&mut self) -> bool {
        self.skip_annotations()
            && matches!(self.peek(), Some(TokenKind::LBracket | TokenKind::Ellipsis))
    }

    /// Match a type (JLS 25 §4.1).
    fn match_type(&mut self) -> Option<TypeShape> {
        self.skip_annotations();
        let is_primitive = self.peek().is_some_and(is_primitive_type);
        let has_valid_names = if is_primitive {
            self.bump();
            true
        } else {
            self.match_class_type()?
        };
        Some(TypeShape {
            is_primitive,
            has_valid_names,
            dims: self.match_array_dims(),
        })
    }

    /// Match `[]` pairs and return their number.
    fn match_array_dims(&mut self) -> usize {
        let mut dims = 0;
        loop {
            let start = self.pos;
            self.skip_annotations();
            if !matches!(self.peek(), Some(TokenKind::LBracket))
                || !matches!(self.peek_next_raw(), Some(TokenKind::RBracket))
            {
                self.pos = start;
                return dims;
            }
            self.bump();
            self.bump();
            dims += 1;
        }
    }

    /// Match a class or interface type. Return whether its identifiers can name types.
    fn match_class_type(&mut self) -> Option<bool> {
        let mut has_valid_names = true;
        let mut has_arguments = false;
        loop {
            self.skip_annotations();
            if !matches!(self.peek(), Some(TokenKind::Ident(_))) {
                return None;
            }
            let can_name_type = self.tokens[self.pos].can_name_type();
            self.bump();
            let can_be_package = !has_arguments && matches!(self.peek(), Some(TokenKind::Dot));
            has_valid_names &= can_be_package || can_name_type;
            if matches!(self.peek(), Some(TokenKind::Lt)) {
                if !self.match_type_arguments() {
                    return None;
                }
                has_arguments = true;
            }
            if !matches!(self.peek(), Some(TokenKind::Dot)) {
                return Some(has_valid_names);
            }
            self.bump();
        }
    }

    /// Match a class or interface type and the `[` after it, which can have annotations.
    pub(super) fn match_element_of_array(&mut self) -> bool {
        if self.match_class_type().is_none() {
            return false;
        }
        self.skip_annotations();
        matches!(self.peek(), Some(TokenKind::LBracket))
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
        self.skip_annotations();
        if matches!(self.peek(), Some(TokenKind::Question)) {
            self.bump();
            if matches!(self.peek(), Some(TokenKind::Extends | TokenKind::Super)) {
                self.bump();
            } else {
                return true;
            }
        }
        self.match_type()
            .is_some_and(|it| it.is_reference() && it.has_valid_names)
    }

    /// Whether a local variable declaration starts here. Its type can have a name that is not
    /// valid, which is an error of the declaration.
    pub(super) fn match_local_declaration(&mut self) -> bool {
        if self.skip_variable_modifiers() {
            return true;
        }
        let Some(ty) = self.match_type() else {
            return false;
        };
        let next = self.peek();
        if ty.is_primitive {
            // Only a class literal has a `.` there.
            !matches!(next, Some(TokenKind::Dot))
        } else {
            matches!(next, Some(TokenKind::Ident(_) | TokenKind::Underscore))
        }
    }

    /// Match the type and the `)` of a cast. Only an operand without a sign after them tells a
    /// name in parentheses from an expression (JLS 25 §15.16).
    pub(super) fn match_cast(&mut self) -> bool {
        let Some(ty) = self.match_type() else {
            return false;
        };
        if !ty.has_valid_names || !matches!(self.peek(), Some(TokenKind::RParen)) {
            return false;
        }
        self.bump();
        !ty.is_reference()
            || self.peek().is_some_and(|token| match token {
                TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::PlusPlus
                | TokenKind::MinusMinus => false,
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
        self.skip_variable_modifiers();
        if self.is_at_keyword(ContextualKeyword::Var)
            && !matches!(self.peek_next_raw(), Some(TokenKind::Dot))
        {
            self.bump();
            return self.consume_var_ident().is_some()
                && matches!(self.peek(), Some(TokenKind::Colon));
        }
        if !self.match_type().is_some_and(|it| it.has_valid_names) {
            return false;
        }
        let Some(is_unnamed) = self.consume_var_ident() else {
            return false;
        };
        let trailing_dims = self.match_array_dims();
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
            Some(_) if self.is_at_keyword(ContextualKeyword::When) => {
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
        let has_modifier = self.skip_variable_modifiers();
        if context == PatternContext::Component
            && self.is_at_keyword(ContextualKeyword::Var)
            && !matches!(self.peek_next_raw(), Some(TokenKind::Dot))
        {
            self.bump();
            return self.consume_var_ident().is_some();
        }
        let Some(ty) = self.match_type().filter(|it| it.has_valid_names) else {
            return false;
        };
        if !has_modifier
            && !ty.is_primitive
            && ty.dims == 0
            && matches!(self.peek(), Some(TokenKind::LParen))
        {
            return self.match_record_pattern_args();
        }
        (context == PatternContext::Component || ty.is_reference())
            && self.consume_var_ident().is_some()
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
