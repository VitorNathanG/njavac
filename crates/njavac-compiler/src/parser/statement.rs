use super::{Parser, is_primitive_type};
use crate::ast::{LocalDeclarator, Stmt, StmtKind};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::TokenKind;

impl Parser {
    /// A statement inside a method body or `{ ... }` block (allows local declarations).
    pub(super) fn block_statement(&mut self) -> CompileResult<Stmt> {
        self.statement_inner(true)
    }

    /// A single statement inside an unbraced `if`/`else` arm (forbids local declarations).
    fn sub_statement(&mut self) -> CompileResult<Stmt> {
        self.statement_inner(false)
    }

    fn statement_inner(&mut self, allow_local_decl: bool) -> CompileResult<Stmt> {
        let line = self.line();
        let start = self.span();
        let kind = match self.peek() {
            TokenKind::Semicolon => {
                self.bump();
                StmtKind::Empty
            }
            TokenKind::LBrace => self.block()?,
            TokenKind::If => self.if_statement()?,
            kind if matches!(kind, TokenKind::Final) || is_primitive_type(kind) => {
                if !allow_local_decl {
                    return Err(Diagnostic::parse(
                        self.span(),
                        "a local declaration requires a braced if/else body",
                    ));
                }
                self.local_decl()?
            }
            _ => {
                if let TokenKind::Ident(name) = self.peek() {
                    if is_unsupported_statement_keyword(name) {
                        return Err(Diagnostic::unsupported_syntax(
                            self.span(),
                            format!("unsupported Java statement: {name}"),
                        ));
                    }
                    if matches!(self.peek_kind(1), TokenKind::Colon)
                        && !matches!(self.peek_kind(2), TokenKind::Colon)
                    {
                        return Err(Diagnostic::unsupported_syntax(
                            self.span(),
                            "unsupported Java statement: labeled statement",
                        ));
                    }
                }
                let expr = self.expression()?;
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::Expr(expr)
            }
        };
        let span = start.join(self.previous_span());
        Ok(Stmt { span, line, kind })
    }

    fn block(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::LBrace)?;
        let mut stmts = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace) {
            stmts.push(self.block_statement()?);
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(StmtKind::Block(stmts))
    }

    // `if (cond) <then> [else <else>]`. `else if` nests as an `If` sub-statement.
    fn if_statement(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::If)?;
        self.expect(&TokenKind::LParen)?;
        let cond = self.expression()?;
        self.expect(&TokenKind::RParen)?;
        let then_branch = Box::new(self.sub_statement()?);
        let else_branch = if matches!(self.peek(), TokenKind::Else) {
            self.bump();
            Some(Box::new(self.sub_statement()?))
        } else {
            None
        };
        Ok(StmtKind::If {
            cond,
            then_branch,
            else_branch,
        })
    }

    // `[final] <ty> name [= init], ...;`
    fn local_decl(&mut self) -> CompileResult<StmtKind> {
        let is_final = if matches!(self.peek(), TokenKind::Final) {
            self.bump();
            true
        } else {
            false
        };
        let ty = self.primitive_type()?;
        let mut declarators = Vec::new();
        loop {
            let line = self.line();
            let name = self.expect_name()?;
            let init = if matches!(self.peek(), TokenKind::Assign) {
                self.bump();
                Some(self.expression()?)
            } else {
                None
            };
            let span = if init.is_some() {
                name.span.join(self.previous_span())
            } else {
                name.span
            };
            declarators.push(LocalDeclarator {
                span,
                line,
                name,
                init,
            });
            if matches!(self.peek(), TokenKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::Semicolon)?;
        Ok(StmtKind::LocalDecl {
            is_final,
            ty,
            declarators,
        })
    }
}

fn is_unsupported_statement_keyword(name: &str) -> bool {
    matches!(
        name,
        "while"
            | "for"
            | "do"
            | "switch"
            | "return"
            | "throw"
            | "try"
            | "synchronized"
            | "assert"
            | "break"
            | "continue"
    )
}
