use super::{Parser, is_disallowed_ident, is_primitive_type};
use crate::ast::{
    BinOp, CmpOp, ExprId, ExprKind, LogOp, Name, NewArrayExpr, NewArrayKind, NewObjectExpr,
    TypeBase, UnaryOp, UpdateForm, UpdateOp,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::TokenKind;

impl Parser {
    pub(super) fn expression(&mut self) -> CompileResult<ExprId> {
        self.assignment()
    }

    // assignment -> conditional ( ('=' | op=) assignment )?
    fn assignment(&mut self) -> CompileResult<ExprId> {
        let target = self.conditional()?;
        let line = self.line();
        if matches!(self.peek(), TokenKind::Assign) {
            self.bump();
            let value = self.assignment()?;
            return Ok(self.expr(ExprKind::Assign { target, value }, line));
        }
        if let Some(op) = compound_op(self.peek()) {
            self.bump();
            let value = self.assignment()?;
            return Ok(self.expr(ExprKind::CompoundAssign { op, target, value }, line));
        }
        Ok(target)
    }

    // conditional -> expression_bp(0) ( '?' expression ':' conditional )?
    pub(super) fn conditional(&mut self) -> CompileResult<ExprId> {
        let cond = self.expression_bp(0)?;
        let line = self.line();
        if matches!(self.peek(), TokenKind::Question) {
            self.bump();
            let then_expr = self.expression()?;
            self.expect(&TokenKind::Colon)?;
            let else_expr = self.conditional()?;
            return Ok(self.expr(
                ExprKind::Conditional {
                    cond,
                    then_expr,
                    else_expr,
                },
                line,
            ));
        }
        Ok(cond)
    }

    /// Parse every left-associative binary/logical level from one binding-power
    /// table (`right_bp = left_bp + 1`).
    fn expression_bp(&mut self, min_bp: u8) -> CompileResult<ExprId> {
        let mut left = self.unary()?;
        while let Some((op, left_bp, right_bp)) = infix_binding_power(self.peek()) {
            if left_bp < min_bp {
                break;
            }
            let line = self.bump().line;
            let right = self.expression_bp(right_bp)?;
            let kind = op.apply(left, right);
            left = self.expr(kind, line);
        }
        Ok(left)
    }

    // unary -> '+' unary | '-' (MinMag | unary) | '~' unary | '!' unary
    //        | '++' unary | '--' unary | '(' primitive ')' unary | postfix
    fn unary(&mut self) -> CompileResult<ExprId> {
        let op = match self.peek() {
            TokenKind::Plus => UnaryOp::Plus,
            TokenKind::Minus => UnaryOp::Neg,
            TokenKind::Tilde => UnaryOp::BitNot,
            TokenKind::Bang => UnaryOp::Not,
            TokenKind::PlusPlus => return self.prefix_update(UpdateOp::Inc),
            TokenKind::MinusMinus => return self.prefix_update(UpdateOp::Dec),
            TokenKind::LParen if self.is_cast() => return self.cast(),
            _ => return self.postfix(),
        };
        let line = self.bump().line;
        if matches!(op, UnaryOp::Neg)
            && !matches!(
                self.peek_kind(1),
                TokenKind::PlusPlus | TokenKind::MinusMinus | TokenKind::LBracket | TokenKind::Dot
            )
        {
            let minimum = match self.peek() {
                TokenKind::IntMinMag => Some(ExprKind::IntLit(i32::MIN)),
                TokenKind::LongMinMag => Some(ExprKind::LongLit(i64::MIN)),
                _ => None,
            };
            if let Some(minimum) = minimum {
                self.bump();
                return Ok(self.expr(minimum, line));
            }
        }
        let expr = self.unary()?;
        Ok(self.expr(ExprKind::Unary { op, expr }, line))
    }

    fn prefix_update(&mut self, op: UpdateOp) -> CompileResult<ExprId> {
        let line = self.bump().line;
        let target = self.unary()?;
        let form = UpdateForm::Prefix;
        Ok(self.expr(ExprKind::Update { op, form, target }, line))
    }

    fn cast(&mut self) -> CompileResult<ExprId> {
        let line = self.bump().line;
        let ty = self.primitive_type()?.into();
        self.expect(&TokenKind::RParen)?;
        let expr = self.unary()?;
        Ok(self.expr(ExprKind::Cast { ty, expr }, line))
    }

    // postfix -> primary access_suffix* ('++' | '--')*
    fn postfix(&mut self) -> CompileResult<ExprId> {
        let mut expr = self.primary()?;
        if matches!(self.peek(), TokenKind::LBracket | TokenKind::Dot) {
            expr = self.access_suffixes(expr)?;
        }
        loop {
            let op = match self.peek() {
                TokenKind::PlusPlus => UpdateOp::Inc,
                TokenKind::MinusMinus => UpdateOp::Dec,
                _ => break,
            };
            let line = self.bump().line;
            expr = self.expr(
                ExprKind::Update {
                    op,
                    form: UpdateForm::Postfix,
                    target: expr,
                },
                line,
            );
        }
        Ok(expr)
    }

    /// A `(` begins a cast iff it is immediately followed by a primitive type
    /// keyword and a `)` — reference casts are out of the subset, so this is
    /// unambiguous against a parenthesized expression.
    fn is_cast(&self) -> bool {
        is_primitive_type(self.peek_kind(1)) && matches!(self.peek_kind(2), TokenKind::RParen)
    }

    // primary -> literal | '(' expression ')' | name [args] | 'this' | creation
    fn primary(&mut self) -> CompileResult<ExprId> {
        let token = self.bump();
        let expr = match token.kind {
            TokenKind::IntLit(v) => self.expr(ExprKind::IntLit(v), token.line),
            TokenKind::LongLit(v) => self.expr(ExprKind::LongLit(v), token.line),
            TokenKind::IntMinMag => {
                return Err(Diagnostic::lexical(token.span, "integer number too large"));
            }
            TokenKind::LongMinMag => {
                return Err(Diagnostic::lexical(token.span, "long number too large"));
            }
            TokenKind::FloatLit(v) => self.expr(ExprKind::FloatLit(v), token.line),
            TokenKind::DoubleLit(v) => self.expr(ExprKind::DoubleLit(v), token.line),
            TokenKind::CharLit(v) => self.expr(ExprKind::CharLit(v), token.line),
            TokenKind::True => self.expr(ExprKind::BoolLit(true), token.line),
            TokenKind::False => self.expr(ExprKind::BoolLit(false), token.line),
            TokenKind::Null => self.expr(ExprKind::NullLit, token.line),
            TokenKind::StringLit(s) => self.expr(ExprKind::StringLit(s), token.line),
            TokenKind::LParen => {
                let inner = self.expression()?;
                self.expect(&TokenKind::RParen)?;
                self.expr(ExprKind::Paren(inner), token.line)
            }
            TokenKind::Switch if matches!(self.peek(), TokenKind::LParen) => {
                return Err(Diagnostic::unsupported_syntax(
                    token.span,
                    "switch expression is unsupported",
                ));
            }
            TokenKind::Ident(name) => self.named_primary(
                Name {
                    text: name,
                    span: token.span,
                },
                token.line,
            )?,
            TokenKind::New => self.creation(token.line)?,
            other => {
                return Err(Diagnostic::parse(
                    token.span,
                    format!("unexpected token in expression: {:?}", other),
                ));
            }
        };
        Ok(expr)
    }

    // named_primary -> 'this' | name [args]
    // Kept apart from `primary` so other operands do not pay for its frame.
    #[inline(never)]
    fn named_primary(&mut self, name: Name, line: u32) -> CompileResult<ExprId> {
        if name.text == "this" {
            return Ok(self.expr(ExprKind::This, line));
        }
        if name.text == "super" && matches!(self.peek(), TokenKind::Dot) {
            return Err(Diagnostic::unsupported_syntax(
                name.span,
                "member access through `super` is unsupported",
            ));
        }
        if is_disallowed_ident(&name.text) {
            return Err(Diagnostic::parse(
                name.span,
                format!("unexpected keyword in expression: `{}`", name.text),
            ));
        }
        if name.text == "yield" && matches!(self.peek(), TokenKind::LParen) {
            // JLS 25 §3.8, §15.12
            return Err(Diagnostic::parse(
                name.span,
                "a method `yield` can be called only with a qualifier",
            ));
        }
        let target = self.expr(ExprKind::Name(name), line);
        self.optional_call(target)
    }

    /// Parse `[index]`, `.name`, and `.name(args)` suffixes without resolving any
    /// component. Sema owns name, target, and overload resolution. Kept apart
    /// from `postfix` so operands without a suffix do not pay for its frame.
    #[inline(never)]
    fn access_suffixes(&mut self, mut expr: ExprId) -> CompileResult<ExprId> {
        loop {
            let line = self.line();
            match self.peek() {
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.expression()?;
                    self.expect(&TokenKind::RBracket)?;
                    expr = self.expr(ExprKind::Index { array: expr, index }, line);
                }
                TokenKind::Dot => {
                    self.bump();
                    self.refuse_qualified_keyword()?;
                    let name = self.expect_name()?;
                    let target = self.expr(
                        ExprKind::Select {
                            qualifier: expr,
                            name,
                        },
                        line,
                    );
                    expr = self.optional_call(target)?;
                }
                _ => return Ok(expr),
            }
        }
    }

    /// Refuse the Java forms `C.this`, `C.super`, and `outer.new Inner()`.
    fn refuse_qualified_keyword(&self) -> CompileResult<()> {
        let message = match self.peek() {
            TokenKind::New => "qualified object creation is unsupported",
            TokenKind::Ident(name) if name == "this" => "qualified `this` is unsupported",
            TokenKind::Ident(name) if name == "super" => "qualified `super` is unsupported",
            _ => return Ok(()),
        };
        Err(Diagnostic::unsupported_syntax(self.span(), message))
    }

    /// Wrap `target` in a call if an argument list follows.
    fn optional_call(&mut self, target: ExprId) -> CompileResult<ExprId> {
        if !matches!(self.peek(), TokenKind::LParen) {
            return Ok(target);
        }
        let line = self.line();
        let args = self.arguments()?;
        Ok(self.expr(ExprKind::Call { target, args }, line))
    }

    // arguments -> '(' [ expression (',' expression)* ] ')'
    pub(super) fn arguments(&mut self) -> CompileResult<Vec<ExprId>> {
        self.expect(&TokenKind::LParen)?;
        let mut args = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            args.push(self.expression()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                args.push(self.expression()?);
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(args)
    }

    // creation -> 'new' Name arguments | array_creation
    // array_creation -> 'new' type ( ('[' expression ']')+ ('[' ']')* | ('[' ']')+ array_initializer )
    // Kept apart from `primary` so other operands do not pay for its frame.
    #[inline(never)]
    fn creation(&mut self, line: u32) -> CompileResult<ExprId> {
        let start = self.span();
        let base = self.parse_type_base()?;
        let base_span = start.join(self.previous_span());
        let base = match base {
            TypeBase::Named(class) if matches!(self.peek(), TokenKind::LParen) => {
                let args = self.arguments()?;
                if matches!(self.peek(), TokenKind::LBrace) {
                    return Err(Diagnostic::unsupported_syntax(
                        self.span(),
                        "anonymous class body is unsupported",
                    ));
                }
                let new_object = Box::new(NewObjectExpr { class, args });
                return Ok(self.expr(ExprKind::NewObject(new_object), line));
            }
            base => base,
        };
        if !matches!(self.peek(), TokenKind::LBracket) {
            return Err(Diagnostic::parse(
                self.span(),
                format!("expected LBracket, found {:?}", self.peek()),
            ));
        }

        let kind = if matches!(self.peek_kind(1), TokenKind::RBracket) {
            let dims = self.parse_array_dims()?;
            let init = self.array_initializer()?;
            NewArrayKind::Init { dims, init }
        } else {
            let mut dim_exprs = Vec::new();
            while matches!(self.peek(), TokenKind::LBracket)
                && !matches!(self.peek_kind(1), TokenKind::RBracket)
            {
                self.bump();
                dim_exprs.push(self.expression()?);
                self.expect(&TokenKind::RBracket)?;
            }
            let empty_dims = self.parse_array_dims()?;
            if matches!(self.peek(), TokenKind::LBrace) {
                return Err(Diagnostic::parse(
                    self.span(),
                    "array creation with dimension expressions cannot have an initializer",
                ));
            }
            NewArrayKind::Dims {
                dim_exprs,
                empty_dims,
            }
        };
        Ok(self.expr(
            ExprKind::NewArray(Box::new(NewArrayExpr {
                base,
                base_span,
                kind,
            })),
            line,
        ))
    }
}

/// The compound-assignment operator a token denotes, if any.
fn compound_op(k: &TokenKind) -> Option<BinOp> {
    Some(match k {
        TokenKind::PlusEq => BinOp::Add,
        TokenKind::MinusEq => BinOp::Sub,
        TokenKind::StarEq => BinOp::Mul,
        TokenKind::SlashEq => BinOp::Div,
        TokenKind::PercentEq => BinOp::Rem,
        TokenKind::AmpEq => BinOp::And,
        TokenKind::PipeEq => BinOp::Or,
        TokenKind::CaretEq => BinOp::Xor,
        TokenKind::ShlEq => BinOp::Shl,
        TokenKind::ShrEq => BinOp::Shr,
        TokenKind::UShrEq => BinOp::UShr,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum InfixOp {
    Binary(BinOp),
    Compare(CmpOp),
    Logical(LogOp),
}

impl InfixOp {
    fn apply(self, left: ExprId, right: ExprId) -> ExprKind {
        match self {
            InfixOp::Binary(op) => ExprKind::Binary { op, left, right },
            InfixOp::Compare(op) => ExprKind::Compare { op, left, right },
            InfixOp::Logical(op) => ExprKind::Logical { op, left, right },
        }
    }
}

fn infix_binding_power(kind: &TokenKind) -> Option<(InfixOp, u8, u8)> {
    let (op, precedence) = match kind {
        TokenKind::PipePipe => (InfixOp::Logical(LogOp::Or), 1),
        TokenKind::AmpAmp => (InfixOp::Logical(LogOp::And), 2),
        TokenKind::Pipe => (InfixOp::Binary(BinOp::Or), 3),
        TokenKind::Caret => (InfixOp::Binary(BinOp::Xor), 4),
        TokenKind::Amp => (InfixOp::Binary(BinOp::And), 5),
        TokenKind::EqEq => (InfixOp::Compare(CmpOp::Eq), 6),
        TokenKind::NotEq => (InfixOp::Compare(CmpOp::Ne), 6),
        TokenKind::Lt => (InfixOp::Compare(CmpOp::Lt), 7),
        TokenKind::Le => (InfixOp::Compare(CmpOp::Le), 7),
        TokenKind::Gt => (InfixOp::Compare(CmpOp::Gt), 7),
        TokenKind::Ge => (InfixOp::Compare(CmpOp::Ge), 7),
        TokenKind::Shl => (InfixOp::Binary(BinOp::Shl), 8),
        TokenKind::Shr => (InfixOp::Binary(BinOp::Shr), 8),
        TokenKind::UShr => (InfixOp::Binary(BinOp::UShr), 8),
        TokenKind::Plus => (InfixOp::Binary(BinOp::Add), 9),
        TokenKind::Minus => (InfixOp::Binary(BinOp::Sub), 9),
        TokenKind::Star => (InfixOp::Binary(BinOp::Mul), 10),
        TokenKind::Slash => (InfixOp::Binary(BinOp::Div), 10),
        TokenKind::Percent => (InfixOp::Binary(BinOp::Rem), 10),
        _ => return None,
    };
    Some((op, precedence, precedence + 1))
}
