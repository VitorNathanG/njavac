use super::type_lookahead::TypeLookahead;
use super::{Parser, is_primitive_type, member_modifier_kind};
use crate::ast::{
    CatchClause, ClassPlace, ConstructorCallee, EnhancedFor, ExprId, ExprKind, ForCond, ForExpr,
    ForInit, ForStmt, LocalDecl, LocalDeclId, LocalDeclarator, Name, Resource, Stmt, StmtKind,
    SwitchForm, SwitchGroup, SwitchLabel, Synchronized, TryResource,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::TokenKind;
use crate::span::Span;

impl Parser {
    /// A statement inside a method body, `{ ... }` block, or switch group (allows local declarations).
    pub(super) fn block_statement(&mut self) -> CompileResult<Stmt> {
        self.statement_inner(true)
    }

    /// The statements up to a token that `is_end` accepts. They are the scope of the local
    /// classes among them.
    pub(super) fn local_scope(
        &mut self,
        is_end: impl Fn(&TokenKind) -> bool,
    ) -> CompileResult<Vec<Stmt>> {
        let enclosing = self.member;
        let mut stmts = Vec::new();
        while !is_end(self.peek()) {
            stmts.push(self.block_statement()?);
        }
        self.member = enclosing;
        Ok(stmts)
    }

    /// A statement that is the body of an `if`, `else`, loop, or label, or the block or `throw`
    /// of a `switch` rule. It cannot be a local declaration.
    fn sub_statement(&mut self) -> CompileResult<Stmt> {
        self.statement_inner(false)
    }

    fn statement_inner(&mut self, allow_local_decl: bool) -> CompileResult<Stmt> {
        let line = self.line();
        let start = self.span();
        let first_class = self.classes.len();
        let kind = match self.peek() {
            TokenKind::Semicolon => {
                self.bump();
                StmtKind::Empty
            }
            TokenKind::LBrace => self.block()?,
            TokenKind::If => self.if_statement()?,
            TokenKind::While => self.while_statement()?,
            TokenKind::Do => self.do_statement()?,
            TokenKind::For => self.for_statement()?,
            TokenKind::Break => {
                self.bump();
                StmtKind::Break {
                    label: self.optional_jump_label()?,
                }
            }
            TokenKind::Continue => {
                self.bump();
                StmtKind::Continue {
                    label: self.optional_jump_label()?,
                }
            }
            TokenKind::Return => {
                self.bump();
                let expr = if matches!(self.peek(), TokenKind::Semicolon) {
                    None
                } else {
                    Some(self.expression()?)
                };
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::Return { expr }
            }
            TokenKind::Switch => self.switch_statement()?,
            TokenKind::Throw => {
                self.bump();
                let expr = self.expression()?;
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::Throw { expr }
            }
            TokenKind::Try => self.try_statement()?,
            TokenKind::Assert => {
                self.bump();
                let member = self.member.expect("the code is in a member");
                self.classes[member.class].has_assertion = true;
                let condition = self.expression()?;
                let message = if matches!(self.peek(), TokenKind::Colon) {
                    self.bump();
                    Some(self.expression()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::Assert { condition, message }
            }
            TokenKind::Synchronized => {
                self.bump();
                self.expect(&TokenKind::LParen)?;
                let object = self.expression()?;
                self.expect(&TokenKind::RParen)?;
                let (block, close_line) = self.parse_braced_body()?;
                StmtKind::Synchronized(Box::new(Synchronized {
                    object,
                    block,
                    close_line,
                }))
            }
            keyword @ (TokenKind::This | TokenKind::Super)
                if matches!(self.peek_kind(1), TokenKind::LParen) =>
            {
                let callee = if matches!(keyword, TokenKind::This) {
                    ConstructorCallee::This
                } else {
                    ConstructorCallee::Super
                };
                self.bump();
                let paren_line = self.line();
                let args = self.arguments()?;
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::ConstructorCall {
                    callee,
                    qualifier: None,
                    args,
                    paren_line,
                    classes: first_class..self.classes.len(),
                }
            }
            _ if self.starts_local_class() => {
                self.check_local_decl(allow_local_decl)?;
                self.local_class()?
            }
            _ if self.starts_local_decl() => {
                self.check_local_decl(allow_local_decl)?;
                let decl = self.local_decl_body(&[TokenKind::Semicolon])?;
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::LocalDecl(decl)
            }
            TokenKind::Ident(_) if matches!(self.peek_kind(1), TokenKind::Colon) => {
                let label = self.expect_name()?;
                self.expect(&TokenKind::Colon)?;
                let body = Box::new(self.sub_statement()?);
                StmtKind::Labeled { label, body }
            }
            _ => {
                let expr = self.expression()?;
                let kind = if matches!(self.peek(), TokenKind::Dot) && self.is_primary(expr) {
                    self.qualified_constructor_call(expr, first_class)?
                } else {
                    StmtKind::Expr(expr)
                };
                self.expect(&TokenKind::Semicolon)?;
                kind
            }
        };
        let span = start.join(self.previous_span());
        Ok(Stmt { span, line, kind })
    }

    fn check_local_decl(&self, is_allowed: bool) -> CompileResult<()> {
        if is_allowed {
            return Ok(());
        }
        Err(Diagnostic::parse(
            self.span(),
            "a local declaration is not allowed here",
        ))
    }

    /// Whether an annotation or a class follows, perhaps after keywords of any kind.
    fn starts_local_class(&self) -> bool {
        let mut offset = 0;
        while member_modifier_kind(self.peek_kind(offset)).is_some() {
            offset += 1;
        }
        match self.peek_kind(offset) {
            TokenKind::Class | TokenKind::Interface => true,
            TokenKind::At => matches!(self.peek_kind(offset + 1), TokenKind::Ident(_)),
            _ => false,
        }
    }

    #[inline(never)]
    fn local_class(&mut self) -> CompileResult<StmtKind> {
        let start = self.span();
        let modifiers = self.modifiers()?;
        modifiers.refuse_annotations()?;
        let position = self.class(start, &modifiers.keywords, ClassPlace::InBlock)?;
        let member = self.member.as_mut();
        member.expect("a statement is in a member").last_local = Some(position);
        Ok(StmtKind::LocalClass(position))
    }

    // `. super (<args>)` after `qualifier`, at which the expression ends
    /// `first_class` is the number of classes before the qualifier.
    #[inline(never)]
    fn qualified_constructor_call(
        &mut self,
        qualifier: ExprId,
        first_class: usize,
    ) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::Dot)?;
        self.bump();
        let paren_line = self.line();
        let args = self.arguments()?;
        Ok(StmtKind::ConstructorCall {
            callee: ConstructorCallee::Super,
            qualifier: Some(qualifier),
            args,
            paren_line,
            classes: first_class..self.classes.len(),
        })
    }

    fn block(&mut self) -> CompileResult<StmtKind> {
        let (stmts, _) = self.parse_braced_body()?;
        Ok(StmtKind::Block(stmts))
    }

    // `try <block> (<catch>+ [finally <block>] | finally <block>)`, or
    // `try (<resource> {; <resource>} [;]) <block> <catch>* [finally <block>]`
    fn try_statement(&mut self) -> CompileResult<StmtKind> {
        let start = self.span();
        let line = self.line();
        self.bump();
        let resources = if matches!(self.peek(), TokenKind::LParen) {
            self.resources()?
        } else {
            Vec::new()
        };
        let has_resources = !resources.is_empty();
        let (mut block, close_line) = self.parse_braced_body()?;
        for (id, resource, span) in resources.into_iter().rev() {
            block = vec![Stmt {
                kind: StmtKind::TryResource(Box::new(TryResource {
                    id,
                    resource,
                    span,
                    block,
                    close_line,
                })),
                span: start.join(self.previous_span()),
                line,
            }];
        }
        let mut catches = Vec::new();
        while matches!(self.peek(), TokenKind::Catch) {
            catches.push(self.catch_clause()?);
        }
        if matches!(self.peek(), TokenKind::Finally) {
            let block = if catches.is_empty() {
                block
            } else {
                vec![Stmt {
                    kind: StmtKind::Try { block, catches },
                    span: start.join(self.previous_span()),
                    line,
                }]
            };
            self.bump();
            let (finally, _) = self.parse_braced_body()?;
            return Ok(StmtKind::TryFinally { block, finally });
        }
        if catches.is_empty() {
            return match block.pop() {
                Some(statement) if has_resources => Ok(statement.kind),
                _ => Err(Diagnostic::parse(
                    start,
                    "`try` without `catch`, `finally`, or a resource",
                )),
            };
        }
        Ok(StmtKind::Try { block, catches })
    }

    // `(<resource> {; <resource>} [;])`, with the identity and position of each resource
    fn resources(&mut self) -> CompileResult<Vec<(LocalDeclId, Resource, Span)>> {
        self.expect(&TokenKind::LParen)?;
        let mut resources = Vec::new();
        loop {
            let start = self.span();
            let (id, resource) = self.resource()?;
            resources.push((id, resource, start.join(self.previous_span())));
            if !matches!(self.peek(), TokenKind::Semicolon) {
                break;
            }
            self.bump();
            if matches!(self.peek(), TokenKind::RParen) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(resources)
    }

    // `[final] <ty> name = <expr>`, a name, or a field access
    fn resource(&mut self) -> CompileResult<(LocalDeclId, Resource)> {
        let start = self.span();
        if self.starts_local_decl() {
            let mut decl = self.local_decl_body(&[TokenKind::Semicolon, TokenKind::RParen])?;
            decl.is_final = true;
            let [declarator] = &decl.declarators[..] else {
                return Err(Diagnostic::parse(
                    start.join(self.previous_span()),
                    "a resource declares only one variable",
                ));
            };
            if declarator.init.is_none() {
                return Err(Diagnostic::parse(
                    declarator.span,
                    "a resource must have an initializer",
                ));
            }
            return Ok((declarator.id, Resource::Declaration(decl)));
        }
        let expr = self.expression()?;
        if !matches!(
            self.exprs[expr],
            ExprKind::Name(_) | ExprKind::Select { .. }
        ) {
            return Err(Diagnostic::parse(
                start.join(self.previous_span()),
                "a resource must be a declaration, a variable, or a field",
            ));
        }
        Ok((self.next_local_decl_id(), Resource::Variable(expr)))
    }

    // `catch ([final] <type_name> {| <type_name>} name) <block>`
    fn catch_clause(&mut self) -> CompileResult<CatchClause> {
        let line = self.line();
        self.bump();
        self.expect(&TokenKind::LParen)?;
        let is_final = matches!(self.peek(), TokenKind::Final);
        if is_final {
            self.bump();
        }
        let mut classes = vec![self.type_name()?];
        while matches!(self.peek(), TokenKind::Pipe) {
            self.bump();
            classes.push(self.type_name()?);
        }
        if matches!(self.peek(), TokenKind::Underscore) {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "unnamed exception parameter (_) is unsupported",
            ));
        }
        let name = self.expect_name()?;
        self.expect(&TokenKind::RParen)?;
        let id = self.next_local_decl_id();
        let (block, _) = self.parse_braced_body()?;
        Ok(CatchClause {
            id,
            line,
            is_final,
            classes,
            name,
            block,
        })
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

    // `while (cond) <body>`
    fn while_statement(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::While)?;
        let cond_line = self.line();
        self.expect(&TokenKind::LParen)?;
        let cond = self.expression()?;
        self.expect(&TokenKind::RParen)?;
        let body = Box::new(self.sub_statement()?);
        Ok(StmtKind::While {
            cond,
            cond_line,
            body,
        })
    }

    // `do <body> while (cond);`
    fn do_statement(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::Do)?;
        let body = Box::new(self.sub_statement()?);
        self.expect(&TokenKind::While)?;
        let cond_line = self.line();
        self.expect(&TokenKind::LParen)?;
        let cond = self.expression()?;
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::Semicolon)?;
        Ok(StmtKind::Do {
            body,
            cond,
            cond_line,
        })
    }

    // `for (<for_init>; [<cond>]; [<update>]) <body>`, or an enhanced `for`
    fn for_statement(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::For)?;
        self.expect(&TokenKind::LParen)?;
        if self.is_enhanced_for_header() {
            return self.enhanced_for();
        }

        let init = match self.peek() {
            TokenKind::Semicolon => {
                self.bump();
                ForInit::None
            }
            _ if self.starts_local_decl() => {
                let decl = self.local_decl_body(&[TokenKind::Semicolon])?;
                self.expect(&TokenKind::Semicolon)?;
                ForInit::LocalDecl(decl)
            }
            _ => {
                let mut exprs = vec![self.for_expr()?];
                while matches!(self.peek(), TokenKind::Comma) {
                    self.bump();
                    exprs.push(self.for_expr()?);
                }
                self.expect(&TokenKind::Semicolon)?;
                ForInit::Exprs(exprs)
            }
        };

        let cond = if matches!(self.peek(), TokenKind::Semicolon) {
            self.bump();
            None
        } else {
            let start = self.span();
            let expr = self.expression()?;
            let span = start.join(self.previous_span());
            self.expect(&TokenKind::Semicolon)?;
            Some(ForCond { expr, span })
        };

        let mut update = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            update.push(self.for_expr()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                update.push(self.for_expr()?);
            }
        }
        self.expect(&TokenKind::RParen)?;
        let body = Box::new(self.sub_statement()?);
        Ok(StmtKind::For(Box::new(ForStmt {
            init,
            cond,
            update,
            body,
        })))
    }

    // `[final] <ty> name []* : <array>) <body>`
    fn enhanced_for(&mut self) -> CompileResult<StmtKind> {
        let is_final = matches!(self.peek(), TokenKind::Final);
        if is_final {
            self.bump();
        }
        if matches!(self.peek(), TokenKind::Ident(name) if name == "var")
            && !matches!(self.peek_kind(1), TokenKind::Dot)
        {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "`var` in an enhanced `for` is unsupported",
            ));
        }
        let mut ty = self.parse_type_syntax()?;
        if matches!(self.peek(), TokenKind::Underscore) {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "unnamed local variable (_) is unsupported",
            ));
        }
        let name = self.expect_name()?;
        let dims = self.parse_array_dims()?;
        ty.add_dims(dims, self.previous_span());
        self.expect(&TokenKind::Colon)?;
        let id = self.next_local_decl_id();
        let array = self.expression()?;
        self.expect(&TokenKind::RParen)?;
        let body = self.sub_statement()?;
        Ok(StmtKind::EnhancedFor(Box::new(EnhancedFor {
            id,
            is_final,
            ty,
            name,
            array,
            body,
        })))
    }

    fn for_expr(&mut self) -> CompileResult<ForExpr> {
        let line = self.line();
        let start = self.span();
        let expr = self.expression()?;
        let span = start.join(self.previous_span());
        Ok(ForExpr { expr, line, span })
    }

    // `[<label>];` after `break` or `continue`
    fn optional_jump_label(&mut self) -> CompileResult<Option<Name>> {
        let label = if matches!(self.peek(), TokenKind::Semicolon) {
            None
        } else {
            Some(self.expect_name()?)
        };
        self.expect(&TokenKind::Semicolon)?;
        Ok(label)
    }

    // `switch (selector) { <group>* }` or `switch (selector) { <rule>* }`
    fn switch_statement(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::Switch)?;
        self.expect(&TokenKind::LParen)?;
        let selector = self.expression()?;
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::LBrace)?;

        let mut form = None;
        let mut groups = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            let mut labels = Vec::new();
            while matches!(self.peek(), TokenKind::Case | TokenKind::Default) {
                self.switch_label(&mut labels)?;
                self.switch_separator(&mut form)?;
                if form == Some(SwitchForm::Rules) {
                    break;
                }
            }
            if labels.is_empty() {
                return Err(Diagnostic::parse(
                    self.span(),
                    format!("expected `case`, `default`, or `}}`, found {}", self.peek()),
                ));
            }
            let stmts = if form == Some(SwitchForm::Rules) {
                vec![self.switch_rule_body()?]
            } else {
                self.local_scope(|it| {
                    matches!(
                        it,
                        TokenKind::Case | TokenKind::Default | TokenKind::RBrace | TokenKind::Eof
                    )
                })?
            };
            groups.push(SwitchGroup { labels, stmts });
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(StmtKind::Switch {
            selector,
            form: form.unwrap_or(SwitchForm::Groups),
            groups,
        })
    }

    /// `default` or `case <const> {, <const>}`, which has a label for each constant.
    fn switch_label(&mut self, labels: &mut Vec<SwitchLabel>) -> CompileResult<()> {
        let start = self.span();
        if matches!(self.bump().kind, TokenKind::Default) {
            labels.push(SwitchLabel::Default(start));
            return Ok(());
        }
        let unsupported = if self.is_switch_pattern_label() {
            Some("switch pattern label is unsupported")
        } else if self.is_switch_null_label() {
            Some("switch null label is unsupported")
        } else {
            None
        };
        if let Some(message) = unsupported {
            return Err(Diagnostic::unsupported_syntax(start, message));
        }
        labels.push(SwitchLabel::Case(self.conditional()?));
        while matches!(self.peek(), TokenKind::Comma) {
            self.bump();
            labels.push(SwitchLabel::Case(self.conditional()?));
        }
        Ok(())
    }

    /// The `:` or `->` after a label. The first one gives the block its form.
    fn switch_separator(&mut self, form: &mut Option<SwitchForm>) -> CompileResult<()> {
        let found = match self.peek() {
            TokenKind::Colon => SwitchForm::Groups,
            TokenKind::Arrow => SwitchForm::Rules,
            _ if *form == Some(SwitchForm::Rules) => return Err(self.missing(&TokenKind::Arrow)),
            _ => return Err(self.missing(&TokenKind::Colon)),
        };
        if *form.get_or_insert(found) != found {
            return Err(Diagnostic::parse(
                self.span(),
                "a `switch` cannot have both `:` and `->` after its labels",
            ));
        }
        self.bump();
        Ok(())
    }

    /// `{ <stmt>* }`, `throw <expr>;`, or `<expr>;`
    fn switch_rule_body(&mut self) -> CompileResult<Stmt> {
        if matches!(self.peek(), TokenKind::LBrace | TokenKind::Throw) {
            return self.sub_statement();
        }
        self.check_local_decl(!self.starts_local_decl())?;
        let line = self.line();
        let start = self.span();
        let expr = self.expression()?;
        self.expect(&TokenKind::Semicolon)?;
        Ok(Stmt {
            span: start.join(self.previous_span()),
            line,
            kind: StmtKind::Expr(expr),
        })
    }

    fn starts_local_decl(&self) -> bool {
        match self.peek() {
            TokenKind::Final => true,
            // Only a class literal has `.` after a primitive type or its brackets.
            kind if is_primitive_type(kind) => {
                !matches!(self.peek_kind(self.after_brackets(1)), TokenKind::Dot)
            }
            TokenKind::Ident(_) => {
                let mut offset = 1;
                while matches!(self.peek_kind(offset), TokenKind::Dot)
                    && matches!(self.peek_kind(offset + 1), TokenKind::Ident(_))
                {
                    offset += 2;
                }
                matches!(
                    self.peek_kind(self.after_brackets(offset)),
                    TokenKind::Ident(_) | TokenKind::Underscore
                )
            }
            _ => false,
        }
    }

    /// The offset of the first token after the `[]` pairs at `offset`.
    fn after_brackets(&self, mut offset: usize) -> usize {
        while matches!(self.peek_kind(offset), TokenKind::LBracket)
            && matches!(self.peek_kind(offset + 1), TokenKind::RBracket)
        {
            offset += 2;
        }
        offset
    }

    fn next_local_decl_id(&mut self) -> LocalDeclId {
        let id = LocalDeclId(self.local_decl_count);
        self.local_decl_count += 1;
        id
    }

    // `[final] <ty> name []* [= init], ...` before one of the tokens `ends`
    fn local_decl_body(&mut self, ends: &[TokenKind]) -> CompileResult<LocalDecl> {
        let is_final = if matches!(self.peek(), TokenKind::Final) {
            self.bump();
            true
        } else {
            false
        };
        let ty = self.parse_type_syntax()?;
        let mut declarators = Vec::new();
        let mut unnamed_span: Option<Span> = None;
        loop {
            if matches!(self.peek(), TokenKind::Underscore)
                && matches!(self.peek_kind(1), TokenKind::Assign)
            {
                let span = self.span();
                unnamed_span.get_or_insert(span);
                self.bump(); // _
                self.bump(); // =
                let _ = self.var_initializer()?;
            } else {
                let line = self.line();
                let name = self.expect_name()?;
                let extra_dims = self.parse_array_dims()?;
                let init = self.optional_declarator_init()?;
                let id = self.next_local_decl_id();
                declarators.push(LocalDeclarator {
                    id,
                    span: name.span.join(self.previous_span()),
                    line,
                    extra_dims,
                    name,
                    init,
                });
            }
            if matches!(self.peek(), TokenKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        if let Some(span) = unnamed_span
            && ends.contains(self.peek())
        {
            return Err(Diagnostic::unsupported_syntax(
                span,
                "unnamed local variable (_) is unsupported",
            ));
        }
        Ok(LocalDecl {
            is_final,
            ty,
            declarators,
        })
    }

    fn is_enhanced_for_header(&self) -> bool {
        TypeLookahead::new(&self.tokens, self.pos).match_enhanced_for_header()
    }

    fn is_switch_pattern_label(&self) -> bool {
        let has_annotation =
            matches!(self.peek(), TokenKind::Final) && matches!(self.peek_kind(1), TokenKind::At);
        has_annotation || TypeLookahead::new(&self.tokens, self.pos).match_switch_pattern_label()
    }

    /// Whether `null` or `null, default` and a separator follow.
    fn is_switch_null_label(&self) -> bool {
        let is_separator =
            |offset| matches!(self.peek_kind(offset), TokenKind::Colon | TokenKind::Arrow);
        matches!(self.peek(), TokenKind::Null)
            && (is_separator(1)
                || matches!(self.peek_kind(1), TokenKind::Comma)
                    && matches!(self.peek_kind(2), TokenKind::Default)
                    && is_separator(3))
    }
}
