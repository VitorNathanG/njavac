use super::{Parser, is_disallowed_ident, is_primitive_type};
use crate::ast::{
    BinOp, CallArgs, CmpOp, ExprId, ExprKind, LogOp, Name, UnaryOp, UpdateForm, UpdateOp,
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
                    TokenKind::PlusPlus | TokenKind::MinusMinus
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
                let ty = self.primitive_type()?;
                self.expect(&TokenKind::RParen)?;
                let inner = self.unary()?;
                self.expr(ExprKind::Cast { ty, expr: inner })
            }
            _ => return self.postfix(),
        };
        Ok(expr)
    }

    // postfix -> primary ('++' | '--')*
    fn postfix(&mut self) -> CompileResult<ExprId> {
        let mut expr = self.primary()?;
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

    // primary -> literal | '(' expression ')' | qualified-call | name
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
                self.name_or_call(Name {
                    text: name,
                    span: token.span,
                })?
            }
            other => {
                return Err(Diagnostic::parse(
                    token.span,
                    format!("unexpected token in expression: {:?}", other),
                ));
            }
        };
        Ok(expr)
    }

    /// Parse a local name or a dotted method invocation without resolving any
    /// component. Sema owns the supported-target and overload decisions.
    fn name_or_call(&mut self, first: Name) -> CompileResult<ExprId> {
        let mut target = self.expr(ExprKind::Name(first));
        let mut qualified = false;
        while matches!(self.peek(), TokenKind::Dot) {
            self.bump();
            let name = self.expect_name()?;
            target = self.expr(ExprKind::Select {
                qualifier: target,
                name,
            });
            qualified = true;
        }
        if !matches!(self.peek(), TokenKind::LParen) {
            if !qualified {
                return Ok(target);
            }
            return Err(Diagnostic::parse(
                self.previous_span(),
                "a qualified name is only supported as a method-call target",
            ));
        }

        self.bump();
        let mut first = None;
        let mut rest = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            first = Some(self.expression()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                rest.push(self.expression()?);
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(self.expr(ExprKind::Call {
            target,
            args: CallArgs { first, rest },
        }))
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
