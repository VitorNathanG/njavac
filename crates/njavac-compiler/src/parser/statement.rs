use super::{
    Parser, is_disallowed_ident, is_primitive_type, is_reserved_word, is_valid_type_ident,
    member_modifier_kind,
};
use crate::ast::{
    CatchClause, ClassPlace, ConstructorCallee, ExprId, ExprKind, ForCond, ForExpr, ForInit,
    ForStmt, LocalDecl, LocalDeclId, LocalDeclarator, LocalKind, Name, Resource, Stmt, StmtKind,
    SwitchGroup, SwitchLabel, Synchronized, TryResource,
    validate_no_duplicate_or_conflicting_access,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::{Token, TokenKind};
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

    /// A single statement inside an unbraced `if`/`else`, loop, or labeled body
    /// (forbids local declarations).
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
            TokenKind::Ident(name) if name == "throw" => {
                self.bump();
                let expr = self.expression()?;
                self.expect(&TokenKind::Semicolon)?;
                StmtKind::Throw { expr }
            }
            TokenKind::Ident(name) if name == "try" => self.try_statement()?,
            TokenKind::Ident(name) if name == "assert" => {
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
            TokenKind::Ident(name) if name == "synchronized" => {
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
            TokenKind::Ident(name)
                if matches!(name.as_str(), "this" | "super")
                    && matches!(self.peek_kind(1), TokenKind::LParen) =>
            {
                let callee = if name == "this" {
                    ConstructorCallee::This
                } else {
                    ConstructorCallee::Super
                };
                self.bump();
                let paren_line = self.line();
                let args = self.arguments()?;
                self.expect(&TokenKind::Semicolon)?;
                self.enter_constructor_call(first_class);
                StmtKind::ConstructorCall {
                    callee,
                    qualifier: None,
                    args,
                    paren_line,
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

    /// Whether modifiers of any kind and then `class` or `interface` follow.
    fn starts_local_class(&self) -> bool {
        let mut offset = 0;
        while member_modifier_kind(self.peek_kind(offset)).is_some() {
            offset += 1;
        }
        match self.peek_kind(offset) {
            TokenKind::Class => true,
            TokenKind::Ident(word) => word == "interface",
            _ => false,
        }
    }

    #[inline(never)]
    fn local_class(&mut self) -> CompileResult<StmtKind> {
        let start = self.span();
        let modifiers = self.scan_member_modifiers();
        validate_no_duplicate_or_conflicting_access(&modifiers)
            .map_err(|(span, message)| Diagnostic::parse(span, message))?;
        let position = self.class(start, &modifiers, ClassPlace::InBlock)?;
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
        self.enter_constructor_call(first_class);
        Ok(StmtKind::ConstructorCall {
            callee: ConstructorCallee::Super,
            qualifier: Some(qualifier),
            args,
            paren_line,
        })
    }

    /// Record that the anonymous classes from `first` on are in a constructor call. Those in
    /// the bodies of others have their objects around them.
    fn enter_constructor_call(&mut self, first: usize) {
        let member = self.member.expect("a statement is in a member");
        for class in &mut self.classes[first..] {
            if class.outer == Some(member.class)
                && let Some(place) = &mut class.local
            {
                place.kind = LocalKind::InConstructorCall;
            }
        }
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
        while matches!(self.peek(), TokenKind::Ident(name) if name == "catch") {
            catches.push(self.catch_clause()?);
        }
        if matches!(self.peek(), TokenKind::Ident(name) if name == "finally") {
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
        if matches!(self.peek(), TokenKind::Ident(name) if name == "_") {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "unnamed exception parameter (_) is unsupported",
            ));
        }
        let name = self.expect_name()?;
        self.expect(&TokenKind::RParen)?;
        let id = self.next_local_decl_id();
        let (first_expr, first_class) = (self.exprs.len(), self.classes.len());
        let (block, _) = self.parse_braced_body()?;
        Ok(CatchClause {
            id,
            line,
            is_final,
            classes,
            name,
            block,
            block_exprs: self.exprs.ranges_from(
                first_expr,
                self.classes[first_class..].iter().map(|it| &it.exprs),
            ),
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

    // `for (<for_init>; [<cond>]; [<update>]) <body>`
    fn for_statement(&mut self) -> CompileResult<StmtKind> {
        let for_span = self.span();
        self.expect(&TokenKind::For)?;
        self.expect(&TokenKind::LParen)?;
        if self.is_enhanced_for_header() {
            return Err(Diagnostic::unsupported_syntax(
                for_span,
                "enhanced for statement is unsupported",
            ));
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

    // `switch (selector) { <switch_group>* }`
    fn switch_statement(&mut self) -> CompileResult<StmtKind> {
        self.expect(&TokenKind::Switch)?;
        self.expect(&TokenKind::LParen)?;
        let selector = self.expression()?;
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::LBrace)?;

        let mut groups = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            let mut labels = Vec::new();
            while matches!(self.peek(), TokenKind::Case | TokenKind::Default) {
                let allow_arrow = groups.is_empty() && labels.is_empty();
                let label_start = self.span();
                if matches!(self.peek(), TokenKind::Case) {
                    self.bump();
                    if self.is_switch_pattern_label(allow_arrow) {
                        return Err(Diagnostic::unsupported_syntax(
                            label_start,
                            "switch pattern label is unsupported",
                        ));
                    }
                    if self.is_switch_null_label(allow_arrow) {
                        return Err(Diagnostic::unsupported_syntax(
                            label_start,
                            "switch null label is unsupported",
                        ));
                    }
                    let expr = self.conditional()?;
                    match self.peek() {
                        TokenKind::Colon => {
                            self.bump();
                            let span = label_start.join(self.previous_span());
                            labels.push(SwitchLabel::Case { expr, span });
                        }
                        TokenKind::Arrow if allow_arrow => {
                            return Err(Diagnostic::unsupported_syntax(
                                self.span(),
                                "switch arrow rule is unsupported",
                            ));
                        }
                        TokenKind::Comma => {
                            if matches!(self.exprs[expr], ExprKind::NullLit) {
                                return Err(Diagnostic::parse(
                                    self.span(),
                                    "cannot combine `null` with constant case labels",
                                ));
                            }
                            let comma_span = self.span();
                            while matches!(self.peek(), TokenKind::Comma) {
                                self.bump();
                                let item = self.conditional()?;
                                if matches!(self.exprs[item], ExprKind::NullLit) {
                                    return Err(Diagnostic::parse(
                                        self.previous_span(),
                                        "cannot combine `null` with constant case labels",
                                    ));
                                }
                            }
                            if matches!(self.peek(), TokenKind::Colon)
                                || (allow_arrow && matches!(self.peek(), TokenKind::Arrow))
                            {
                                return Err(Diagnostic::unsupported_syntax(
                                    comma_span,
                                    "comma-separated switch case label is unsupported",
                                ));
                            }
                            return Err(Diagnostic::parse(
                                self.span(),
                                format!("expected Colon, found {:?}", self.peek()),
                            ));
                        }
                        other => {
                            return Err(Diagnostic::parse(
                                self.span(),
                                format!("expected Colon, found {:?}", other),
                            ));
                        }
                    }
                } else {
                    self.bump(); // default
                    match self.peek() {
                        TokenKind::Colon => {
                            self.bump();
                            let span = label_start.join(self.previous_span());
                            labels.push(SwitchLabel::Default { span });
                        }
                        TokenKind::Arrow if allow_arrow => {
                            return Err(Diagnostic::unsupported_syntax(
                                self.span(),
                                "switch arrow rule is unsupported",
                            ));
                        }
                        other => {
                            return Err(Diagnostic::parse(
                                self.span(),
                                format!("expected Colon, found {:?}", other),
                            ));
                        }
                    }
                }
            }
            if labels.is_empty() {
                return Err(Diagnostic::parse(
                    self.span(),
                    format!(
                        "expected 'case', 'default', or '}}', found {:?}",
                        self.peek()
                    ),
                ));
            }
            let stmts = self.local_scope(|it| {
                matches!(
                    it,
                    TokenKind::Case | TokenKind::Default | TokenKind::RBrace | TokenKind::Eof
                )
            })?;
            groups.push(SwitchGroup { labels, stmts });
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(StmtKind::Switch { selector, groups })
    }

    fn starts_local_decl(&self) -> bool {
        match self.peek() {
            TokenKind::Final => true,
            // Only a class literal has `.` after a primitive type or its brackets.
            kind if is_primitive_type(kind) => {
                !matches!(self.peek_kind(self.after_brackets(1)), TokenKind::Dot)
            }
            TokenKind::Ident(name) if !is_disallowed_ident(name) => {
                let mut offset = 1;
                while matches!(self.peek_kind(offset), TokenKind::Dot)
                    && matches!(self.peek_kind(offset + 1), TokenKind::Ident(_))
                {
                    offset += 2;
                }
                matches!(
                    self.peek_kind(self.after_brackets(offset)),
                    TokenKind::Ident(_)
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
            if matches!(self.peek(), TokenKind::Ident(s) if s == "_")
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

    fn is_switch_pattern_label(&self, allow_arrow: bool) -> bool {
        TypeLookahead::new(&self.tokens, self.pos).match_switch_pattern_label(allow_arrow)
    }

    fn is_switch_null_label(&self, allow_arrow: bool) -> bool {
        if !matches!(self.peek(), TokenKind::Null) {
            return false;
        }
        match self.peek_kind(1) {
            TokenKind::Colon => true,
            TokenKind::Arrow => allow_arrow,
            TokenKind::Comma => {
                matches!(self.peek_kind(2), TokenKind::Default)
                    && (matches!(self.peek_kind(3), TokenKind::Colon)
                        || (allow_arrow && matches!(self.peek_kind(3), TokenKind::Arrow)))
            }
            _ => false,
        }
    }
}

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
            if saw_type_args {
                if !valid_type {
                    return false;
                }
            } else if is_disallowed_ident(seg) {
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
            if matches!(self.peek(), Some(TokenKind::Ident(s)) if s == "extends" || s == "super") {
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
        self.peek().is_some_and(|token| {
            can_start_java_expr(token)
                && !matches!(
                    token,
                    TokenKind::Plus
                        | TokenKind::Minus
                        | TokenKind::PlusPlus
                        | TokenKind::MinusMinus
                )
        })
    }

    fn consume_var_ident(&mut self) -> Option<bool> {
        let TokenKind::Ident(var) = self.peek()? else {
            return None;
        };
        if is_reserved_word(var) {
            return None;
        }
        let is_unnamed = var == "_";
        self.bump();
        Some(is_unnamed)
    }

    fn match_enhanced_for_header(&mut self) -> bool {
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

    fn match_switch_pattern_label(&mut self, allow_arrow: bool) -> bool {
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
            Some(TokenKind::Colon) => true,
            Some(TokenKind::Arrow) => allow_arrow,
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
            && matches!(self.peek(), Some(TokenKind::Ident(s)) if s == "_")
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
    ) || is_primitive_type(tok)
        || matches!(tok, TokenKind::Ident(s) if !is_disallowed_ident(s) || matches!(s.as_str(), "this" | "super"))
}
