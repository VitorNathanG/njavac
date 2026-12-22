use super::{Parser, is_disallowed_ident, is_primitive_type};
use crate::ast::{
    BinOp, CmpOp, ExprId, ExprKind, LogOp, Name, NewArrayExpr, NewArrayKind, TypeBase, UnaryOp,
    UpdateForm, UpdateOp,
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
        if matches!(self.peek(), TokenKind::Assign) {
            self.bump();
            let value = self.assignment()?;
            return Ok(self.expr(ExprKind::Assign { target, value }));
        }
        if let Some(op) = compound_op(self.peek()) {
            self.bump();
            let value = self.assignment()?;
            return Ok(self.expr(ExprKind::CompoundAssign { op, target, value }));
        }
        Ok(target)
    }

    // conditional -> expression_bp(0) ( '?' expression ':' conditional )?
    pub(super) fn conditional(&mut self) -> CompileResult<ExprId> {
        let cond = self.expression_bp(0)?;
        if matches!(self.peek(), TokenKind::Question) {
            self.bump();
            let then_expr = self.expression()?;
            self.expect(&TokenKind::Colon)?;
            let else_expr = self.conditional()?;
            return Ok(self.expr(ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            }));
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
            self.bump();
            let right = self.expression_bp(right_bp)?;
            let kind = op.apply(left, right);
            left = self.expr(kind);
        }
        Ok(left)
    }

    // unary -> '+' unary | '-' (MinMag | unary) | '~' unary | '!' unary
    //        | '++' unary | '--' unary | '(' primitive ')' unary | postfix
    fn unary(&mut self) -> CompileResult<ExprId> {
        let expr = match self.peek() {
            TokenKind::Plus => {
                self.bump();
                let inner = self.unary()?;
                self.expr(ExprKind::Unary {
                    op: UnaryOp::Plus,
                    expr: inner,
                })
            }
            TokenKind::Minus => {
                self.bump();
                if !matches!(
                    self.peek_kind(1),
                    TokenKind::PlusPlus
                        | TokenKind::MinusMinus
                        | TokenKind::LBracket
                        | TokenKind::Dot
                ) {
                    match self.peek() {
                        TokenKind::IntMinMag => {
                            self.bump();
                            return Ok(self.expr(ExprKind::IntLit(i32::MIN)));
                        }
                        TokenKind::LongMinMag => {
                            self.bump();
                            return Ok(self.expr(ExprKind::LongLit(i64::MIN)));
                        }
                        _ => {}
                    }
                }
                let inner = self.unary()?;
                self.expr(ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr: inner,
                })
            }
            TokenKind::Tilde => {
                self.bump();
                let inner = self.unary()?;
                self.expr(ExprKind::Unary {
                    op: UnaryOp::BitNot,
                    expr: inner,
                })
            }
            TokenKind::Bang => {
                self.bump();
                let inner = self.unary()?;
                self.expr(ExprKind::Unary {
                    op: UnaryOp::Not,
                    expr: inner,
                })
            }
            TokenKind::PlusPlus => {
                self.bump();
                let target = self.unary()?;
                self.expr(ExprKind::Update {
                    op: UpdateOp::Inc,
                    form: UpdateForm::Prefix,
                    target,
                })
            }
            TokenKind::MinusMinus => {
                self.bump();
                let target = self.unary()?;
                self.expr(ExprKind::Update {
                    op: UpdateOp::Dec,
                    form: UpdateForm::Prefix,
                    target,
                })
            }
            TokenKind::LParen if self.is_cast() => {
                self.bump(); // (
                let ty = self.primitive_type()?.into();
                self.expect(&TokenKind::RParen)?;
                let inner = self.unary()?;
                self.expr(ExprKind::Cast { ty, expr: inner })
            }
            _ => return self.postfix(),
        };
        Ok(expr)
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
            self.bump();
            expr = self.expr(ExprKind::Update {
                op,
                form: UpdateForm::Postfix,
                target: expr,
            });
        }
        Ok(expr)
    }

    /// A `(` begins a cast iff it is immediately followed by a primitive type
    /// keyword and a `)` — reference casts are out of the subset, so this is
    /// unambiguous against a parenthesized expression.
    fn is_cast(&self) -> bool {
        is_primitive_type(self.peek_kind(1)) && matches!(self.peek_kind(2), TokenKind::RParen)
    }

    // primary -> literal | '(' expression ')' | name [args] | array creation
    fn primary(&mut self) -> CompileResult<ExprId> {
        let token = self.bump();
        let expr = match token.kind {
            TokenKind::IntLit(v) => self.expr(ExprKind::IntLit(v)),
            TokenKind::LongLit(v) => self.expr(ExprKind::LongLit(v)),
            TokenKind::IntMinMag => {
                return Err(Diagnostic::lexical(token.span, "integer number too large"));
            }
            TokenKind::LongMinMag => {
                return Err(Diagnostic::lexical(token.span, "long number too large"));
            }
            TokenKind::FloatLit(v) => self.expr(ExprKind::FloatLit(v)),
            TokenKind::DoubleLit(v) => self.expr(ExprKind::DoubleLit(v)),
            TokenKind::CharLit(v) => self.expr(ExprKind::CharLit(v)),
            TokenKind::True => self.expr(ExprKind::BoolLit(true)),
            TokenKind::False => self.expr(ExprKind::BoolLit(false)),
            TokenKind::Null => self.expr(ExprKind::NullLit),
            TokenKind::StringLit(s) => self.expr(ExprKind::StringLit(s)),
            TokenKind::LParen => {
                let inner = self.expression()?;
                self.expect(&TokenKind::RParen)?;
                self.expr(ExprKind::Paren(inner))
            }
            TokenKind::Switch if matches!(self.peek(), TokenKind::LParen) => {
                return Err(Diagnostic::unsupported_syntax(
                    token.span,
                    "switch expression is unsupported",
                ));
            }
            TokenKind::Ident(name) => {
                if is_disallowed_ident(&name) {
                    return Err(Diagnostic::parse(
                        token.span,
                        format!("unexpected keyword in expression: `{name}`"),
                    ));
                }
                let target = self.expr(ExprKind::Name(Name {
                    text: name,
                    span: token.span,
                }));
                self.optional_call(target)?
            }
            TokenKind::New => self.array_creation()?,
            other => {
                return Err(Diagnostic::parse(
                    token.span,
                    format!("unexpected token in expression: {:?}", other),
                ));
            }
        };
        Ok(expr)
    }

    /// Parse `[index]`, `.name`, and `.name(args)` suffixes without resolving any
    /// component. Sema owns name, target, and overload resolution. Kept apart
    /// from `postfix` so operands without a suffix do not pay for its frame.
    #[inline(never)]
    fn access_suffixes(&mut self, mut expr: ExprId) -> CompileResult<ExprId> {
        loop {
            match self.peek() {
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.expression()?;
                    self.expect(&TokenKind::RBracket)?;
                    expr = self.expr(ExprKind::Index { array: expr, index });
                }
                TokenKind::Dot => {
                    self.bump();
                    let name = self.expect_name()?;
                    let target = self.expr(ExprKind::Select {
                        qualifier: expr,
                        name,
                    });
                    expr = self.optional_call(target)?;
                }
                _ => return Ok(expr),
            }
        }
    }

    /// Wrap `target` in a call if an argument list follows.
    fn optional_call(&mut self, target: ExprId) -> CompileResult<ExprId> {
        if !matches!(self.peek(), TokenKind::LParen) {
            return Ok(target);
        }
        self.bump();
        let mut args = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            args.push(self.expression()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                args.push(self.expression()?);
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(self.expr(ExprKind::Call { target, args }))
    }

    // array_creation -> 'new' type ( ('[' expression ']')+ ('[' ']')* | ('[' ']')+ array_initializer )
    // Kept apart from `primary` so other operands do not pay for its frame.
    #[inline(never)]
    fn array_creation(&mut self) -> CompileResult<ExprId> {
        let start = self.span();
        let base = self.parse_type_base()?;
        let base_span = start.join(self.previous_span());
        if matches!(self.peek(), TokenKind::LParen) && matches!(base, TypeBase::Named(_)) {
            return Err(Diagnostic::unsupported_syntax(
                base_span,
                "object creation with `new` is unsupported",
            ));
        }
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
        Ok(self.expr(ExprKind::NewArray(Box::new(NewArrayExpr {
            base,
            base_span,
            kind,
        }))))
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
