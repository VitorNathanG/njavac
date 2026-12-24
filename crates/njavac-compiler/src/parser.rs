//! Recursive-descent parser: tokens -> AST.
//!
//! Parses the supported subset: package and import declarations, and top-level
//! classes and interfaces holding constructors, methods, fields, initializer blocks,
//! and empty `;` declarations. Method and initializer
//! bodies contain blocks, empty statements, multi-declarator primitive,
//! reference, and array local declarations (optionally `final`), `if`/`else`,
//! `while`, `do-while`, basic `for`, labeled statements, `break`/`continue`,
//! `return`, classic `switch`, `this()` and `super()` calls, and statement
//! expressions (method calls, object creation, assignments, compound
//! assignments, and `++`/`--`).
//!
//! Expression precedence (loosest to tightest):
//!
//!   `= op=` (right-assoc) < `?:` (right-assoc) < `||` < `&&` < `|` < `^` < `&`
//!   < `== !=` < `< <= > >= instanceof` < `<< >> >>>` < `+ -` < `* / %`
//!   < unary (`+`, `-`, `~`, `!`, prefix `++`/`--`, cast) < postfix (`++`/`--`)
//!   < access and call suffixes (`[index]`, `.name`, `.name(args)`)
mod expression;
mod statement;

use crate::ast::{
    ArrayInit, ArrayInitArena, ArrayInitId, Class, ClassKind, ClassMember, ConstructorDecl,
    ExprArena, ExprId, ExprKind, FieldDecl, FieldDeclarator, FieldModifiers, Import,
    InitializerBlock, MethodBody, MethodDecl, MethodKind, MethodModifiers, Modifier, ModifierKind,
    Name, Param, PrimitiveType, Program, QualifiedName, ReturnTypeSyntax, TypeBase, TypeSyntax,
    Unit, VarInit, Visibility, validate_constructor_modifiers,
    validate_no_duplicate_or_conflicting_access,
};
use crate::diagnostic::{CompileResult, Diagnostic, UnitDiagnostic};
use crate::lexer::{Token, TokenKind};
use crate::span::Span;

/// Parse the token streams of source units (as produced by `lexer::lex`).
pub fn parse(units: Vec<Vec<Token>>) -> Result<Program, UnitDiagnostic> {
    let mut parser = Parser {
        unit: 0,
        tokens: Vec::new(),
        pos: 0,
        exprs: ExprArena::default(),
        array_inits: ArrayInitArena::default(),
    };
    let mut classes = Vec::new();
    let mut parsed_units = Vec::with_capacity(units.len());
    for (unit, tokens) in units.into_iter().enumerate() {
        parser.unit = unit;
        parser.tokens = tokens;
        parser.pos = 0;
        let parsed = parser.compilation_unit(&mut classes);
        parsed_units.push(parsed.map_err(|diagnostic| diagnostic.in_unit(unit))?);
    }
    Ok(Program {
        units: parsed_units,
        classes,
        exprs: parser.exprs,
        array_inits: parser.array_inits,
    })
}

struct Parser {
    /// The position of the source unit that `tokens` belong to.
    unit: usize,
    tokens: Vec<Token>,
    pos: usize,
    exprs: ExprArena,
    array_inits: ArrayInitArena,
}

impl Parser {
    fn expr(&mut self, kind: ExprKind, line: u32) -> ExprId {
        self.exprs.alloc(kind, line)
    }
    fn peek(&self) -> &TokenKind {
        &self.tokens[self.pos].kind
    }

    /// The 1-based source line of the current token.
    fn line(&self) -> u32 {
        self.tokens[self.pos].line
    }

    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }

    fn previous_span(&self) -> Span {
        self.tokens[self.pos - 1].span
    }

    fn bump(&mut self) -> Token {
        let token = &mut self.tokens[self.pos];
        let t = Token {
            kind: std::mem::replace(&mut token.kind, TokenKind::Eof),
            line: token.line,
            span: token.span,
        };
        // Never advance past the terminating Eof.
        if !matches!(t.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        t
    }

    /// Consume a token whose kind equals `expected`.
    fn expect(&mut self, expected: &TokenKind) -> CompileResult<()> {
        if self.peek() == expected {
            self.bump();
            Ok(())
        } else {
            Err(Diagnostic::parse(
                self.span(),
                format!("expected {:?}, found {:?}", expected, self.peek()),
            ))
        }
    }

    /// Consume an identifier as a source-level name occurrence.
    fn expect_name(&mut self) -> CompileResult<Name> {
        let (text, span) = self.expect_ident_spanned()?;
        Ok(Name { text, span })
    }

    /// Consume an identifier, returning its name and source span.
    fn expect_ident_spanned(&mut self) -> CompileResult<(String, Span)> {
        if let TokenKind::Ident(name) = self.peek() {
            if is_disallowed_ident(name) {
                return Err(Diagnostic::parse(
                    self.span(),
                    format!("`{name}` cannot be used as an identifier"),
                ));
            }
            let token = self.bump();
            let TokenKind::Ident(name) = token.kind else {
                unreachable!()
            };
            Ok((name, token.span))
        } else {
            Err(Diagnostic::parse(
                self.span(),
                format!("expected identifier, found {:?}", self.peek()),
            ))
        }
    }

    // compilation unit -> [ `package` name `;` ] { import } { class | `;` }
    fn compilation_unit(&mut self, classes: &mut Vec<Class>) -> CompileResult<Unit> {
        let package = if self.is_at_word("package") {
            self.bump();
            let first = self.expect_name()?;
            let name = self.qualified_name(first)?;
            self.expect(&TokenKind::Semicolon)?;
            Some(name)
        } else {
            None
        };
        let mut imports = Vec::new();
        while self.is_at_word("import") {
            imports.push(self.import()?);
        }
        let first_class = classes.len();
        self.skip_semicolons();
        while !matches!(self.peek(), TokenKind::Eof) {
            classes.push(self.class()?);
            self.skip_semicolons();
        }
        Ok(Unit {
            package,
            imports,
            classes: first_class..classes.len(),
        })
    }

    fn is_at_word(&self, word: &str) -> bool {
        matches!(self.peek(), TokenKind::Ident(name) if name == word)
    }

    // import -> `import` [ `static` ] name `.` ( name | `*` ) `;`
    fn import(&mut self) -> CompileResult<Import> {
        self.bump();
        let is_static = matches!(self.peek(), TokenKind::Static);
        if is_static {
            self.bump();
        } else if self.is_at_word("module") && matches!(self.peek_kind(1), TokenKind::Ident(_)) {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "`import module` is unsupported",
            ));
        }
        let mut names = vec![self.expect_name()?];
        self.expect(&TokenKind::Dot)?;
        while !matches!(self.peek(), TokenKind::Star) {
            names.push(self.expect_name()?);
            if !matches!(self.peek(), TokenKind::Dot) {
                break;
            }
            self.bump();
        }
        let is_on_demand = matches!(self.peek(), TokenKind::Star);
        if is_on_demand {
            self.bump();
        }
        let mut last_name = || names.pop().expect("the import has enough names");
        let member = (is_static && !is_on_demand).then(&mut last_name);
        let name = last_name();
        if is_static || !is_on_demand {
            check_type_name(&name)?;
        }
        self.expect(&TokenKind::Semicolon)?;
        let name = QualifiedName {
            qualifier: names,
            name,
        };
        Ok(match (member, is_static) {
            (Some(member), _) => Import::Member {
                class: name,
                name: member,
            },
            (None, true) => Import::MembersOnDemand(name),
            (None, false) if is_on_demand => Import::OnDemand(name),
            (None, false) => Import::Class(name),
        })
    }

    /// The rest of a name that starts with `first`. The dots of `C...` are no part
    /// of it.
    fn qualified_name(&mut self, first: Name) -> CompileResult<QualifiedName> {
        let mut qualifier = Vec::new();
        let mut name = first;
        while matches!(self.peek(), TokenKind::Dot) && !matches!(self.peek_kind(1), TokenKind::Dot)
        {
            self.bump();
            qualifier.push(std::mem::replace(&mut name, self.expect_name()?));
        }
        Ok(QualifiedName { qualifier, name })
    }

    fn skip_semicolons(&mut self) {
        while matches!(self.peek(), TokenKind::Semicolon) {
            self.bump();
        }
    }

    // class -> { `public` | `abstract` | `final` } `class` Name
    //          [ `extends` name ] [ `implements` names ] `{` member* `}`
    //        | { `public` | `abstract` } `interface` Name [ `extends` names ] `{` member* `}`
    // names -> name { `,` name }
    fn class(&mut self) -> CompileResult<Class> {
        let start = self.span();
        let (mut is_public, mut is_final, mut is_abstract) = (false, false, false);
        let mut final_span = start;
        loop {
            let flag = match self.peek() {
                TokenKind::Public => &mut is_public,
                TokenKind::Final => {
                    final_span = self.span();
                    &mut is_final
                }
                TokenKind::Ident(name) if name == "abstract" => &mut is_abstract,
                // `non` starts `non-sealed`.
                TokenKind::Ident(name) if matches!(&**name, "sealed" | "non" | "strictfp") => {
                    return Err(Diagnostic::unsupported_syntax(
                        self.span(),
                        "`sealed`, `non-sealed`, and `strictfp` types are unsupported",
                    ));
                }
                _ => break,
            };
            if std::mem::replace(flag, true) {
                return Err(Diagnostic::parse(self.span(), "repeated class modifier"));
            }
            if is_abstract && is_final {
                return Err(Diagnostic::parse(
                    self.span(),
                    "illegal combination of modifiers: `abstract` and `final`",
                ));
            }
            self.bump();
        }
        let line = self.line();
        let is_interface = self.is_at_word("interface");
        let kind = match (is_interface, is_abstract, is_final) {
            (true, _, true) => {
                return Err(Diagnostic::parse(
                    final_span,
                    "modifier `final` not allowed on interface",
                ));
            }
            (true, _, false) => ClassKind::Interface,
            (false, true, _) => ClassKind::Abstract,
            (false, false, true) => ClassKind::Final,
            (false, false, false) => ClassKind::Open,
        };
        if is_interface {
            self.bump();
        } else {
            self.expect(&TokenKind::Class)?;
        }
        let (name, name_span) = self.expect_ident_spanned()?;
        if !is_valid_type_ident(&name) {
            return Err(Diagnostic::parse(
                name_span,
                format!("`{name}` cannot be used as a class name"),
            ));
        }
        if matches!(self.peek(), TokenKind::Lt) {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "type parameters are unsupported",
            ));
        }
        let superclass = if !is_interface && self.is_at_word("extends") {
            self.bump();
            Some(self.type_name()?)
        } else {
            None
        };
        let mut interfaces = Vec::new();
        if self.is_at_word(if is_interface {
            "extends"
        } else {
            "implements"
        }) {
            self.bump();
            interfaces.push(self.type_name()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                interfaces.push(self.type_name()?);
            }
        }
        self.expect(&TokenKind::LBrace)?;

        let mut members = Vec::new();
        self.skip_semicolons();
        while !matches!(self.peek(), TokenKind::RBrace) {
            members.push(self.class_member(&name, kind)?);
            self.skip_semicolons();
        }
        self.expect(&TokenKind::RBrace)?;

        let span = start.join(self.previous_span());
        Ok(Class {
            unit: self.unit,
            span,
            is_public,
            kind,
            name,
            name_span,
            superclass,
            interfaces,
            line,
            members,
        })
    }

    fn scan_member_modifiers(&mut self) -> Vec<Modifier> {
        let mut modifiers = Vec::new();
        while let Some(kind) = member_modifier_kind(self.peek()) {
            let span = self.span();
            self.bump();
            modifiers.push(Modifier { kind, span });
        }
        modifiers
    }

    fn class_member(&mut self, class_name: &str, class: ClassKind) -> CompileResult<ClassMember> {
        let start = self.span();
        let line = self.line();
        let modifiers = self.scan_member_modifiers();
        validate_no_duplicate_or_conflicting_access(&modifiers)
            .map_err(|(s, m)| Diagnostic::parse(s, m))?;

        match self.peek() {
            TokenKind::LBrace if class == ClassKind::Interface => {
                return Err(Diagnostic::parse(
                    self.span(),
                    "an interface cannot have initializer blocks",
                ));
            }
            TokenKind::Default if class == ClassKind::Interface => {
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    "default methods are unsupported",
                ));
            }
            TokenKind::LBrace => {
                let member = match modifiers.as_slice() {
                    [] => ClassMember::InstanceInit,
                    [modifier] if modifier.kind == ModifierKind::Static => ClassMember::StaticInit,
                    [modifier, ..] => {
                        return Err(Diagnostic::parse(
                            modifier.span,
                            "invalid modifiers on initializer block",
                        ));
                    }
                };
                let (body, close_line) = self.parse_braced_body()?;
                let span = start.join(self.previous_span());
                return Ok(member(InitializerBlock {
                    span,
                    close_line,
                    body,
                }));
            }
            TokenKind::Class => {
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    "nested class declaration is unsupported",
                ));
            }
            TokenKind::Ident(kw) if matches!(kw.as_str(), "interface" | "enum") => {
                let kind = kw.clone();
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    format!("nested {kind} declaration is unsupported"),
                ));
            }
            TokenKind::Ident(kw)
                if kw == "record" && !matches!(self.peek_kind(1), TokenKind::Dot) =>
            {
                if matches!(self.peek_kind(1), TokenKind::Ident(n) if is_valid_type_ident(n))
                    && matches!(self.peek_kind(2), TokenKind::LParen | TokenKind::Lt)
                {
                    return Err(Diagnostic::unsupported_syntax(
                        self.span(),
                        "nested record declaration is unsupported",
                    ));
                }
                return Err(Diagnostic::parse(
                    self.span(),
                    "`record` cannot be used as a type name",
                ));
            }
            TokenKind::Lt => {
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    "generic member declaration is unsupported",
                ));
            }
            TokenKind::Ident(ident)
                if class != ClassKind::Interface
                    && ident == class_name
                    && matches!(self.peek_kind(1), TokenKind::LParen) =>
            {
                let visibility = validate_constructor_modifiers(&modifiers)
                    .map_err(|(s, m)| Diagnostic::parse(s, m))?;
                return self.constructor(visibility).map(ClassMember::Constructor);
            }
            _ => {}
        }

        let mut return_type = self.parse_return_type_syntax()?;
        let name = self.expect_name()?;

        if matches!(self.peek(), TokenKind::LParen) {
            self.bump();
            let params = self.params()?;
            self.expect(&TokenKind::RParen)?;

            if matches!(self.peek(), TokenKind::LBracket) {
                let ReturnTypeSyntax::Type(ty) = &mut return_type else {
                    return Err(Diagnostic::parse(
                        self.span(),
                        "void method cannot have array return brackets",
                    ));
                };
                let extra_dims = self.parse_array_dims()?;
                ty.add_dims(extra_dims, self.previous_span());
            }
            self.refuse_throws_clause()?;
            if class == ClassKind::Interface {
                let modifiers = interface_method_modifiers(&modifiers)?;
                self.expect(&TokenKind::Semicolon)?;
                return Ok(ClassMember::Method(MethodDecl {
                    span: start.join(self.previous_span()),
                    modifiers,
                    return_type,
                    name,
                    params,
                    body: MethodBody::Abstract,
                }));
            }

            let has_body = match self.peek() {
                TokenKind::LBrace => true,
                TokenKind::Semicolon => false,
                other => {
                    return Err(Diagnostic::parse(
                        self.span(),
                        format!("expected '{{' or ';', found {other:?}"),
                    ));
                }
            };
            let (method_mods, kind) =
                MethodModifiers::validate(&modifiers, has_body, class, name.span)
                    .map_err(|(s, m)| Diagnostic::parse(s, m))?;

            let body = match kind {
                MethodKind::Block { is_strictfp } => {
                    let (stmts, close_line) = self.parse_braced_body()?;
                    MethodBody::Block {
                        is_strictfp,
                        stmts,
                        close_line,
                    }
                }
                MethodKind::Native => MethodBody::Native,
                MethodKind::Abstract => MethodBody::Abstract,
            };
            if !has_body {
                self.bump();
            }
            let span = start.join(self.previous_span());
            return Ok(ClassMember::Method(MethodDecl {
                span,
                modifiers: method_mods,
                return_type,
                name,
                params,
                body,
            }));
        }

        let ty = match return_type {
            ReturnTypeSyntax::Void(span) => {
                return Err(Diagnostic::parse(span, "field cannot have type `void`"));
            }
            ReturnTypeSyntax::Type(ty) => ty,
        };
        let field_mods = if class == ClassKind::Interface {
            FieldModifiers::of_interface(&modifiers)
        } else {
            FieldModifiers::validate(&modifiers)
        };
        let field_mods = field_mods.map_err(|(s, m)| Diagnostic::parse(s, m))?;
        let mut declarators = Vec::new();
        let mut cur_name = name;
        let mut cur_line = self.tokens[self.pos - 1].line;
        loop {
            let extra_dims = self.parse_array_dims()?;
            let init = self.optional_declarator_init()?;
            if init.is_none() && class == ClassKind::Interface {
                return Err(Diagnostic::parse(
                    cur_name.span,
                    "a field of an interface needs an initializer",
                ));
            }
            declarators.push(FieldDeclarator {
                span: cur_name.span.join(self.previous_span()),
                line: cur_line,
                extra_dims,
                name: cur_name,
                init,
            });
            if matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                cur_line = self.line();
                cur_name = self.expect_name()?;
            } else {
                break;
            }
        }
        self.expect(&TokenKind::Semicolon)?;
        let span = start.join(self.previous_span());
        Ok(ClassMember::Field(FieldDecl {
            span,
            line,
            modifiers: field_mods,
            ty,
            declarators,
        }))
    }

    // constructor -> Name '(' params ')' '{' block_statement* '}'
    fn constructor(&mut self, visibility: Visibility) -> CompileResult<ConstructorDecl> {
        let name_span = self.span();
        self.bump();
        self.expect(&TokenKind::LParen)?;
        let params = self.params()?;
        self.expect(&TokenKind::RParen)?;
        self.refuse_throws_clause()?;
        let open_line = self.line();
        let (body, close_line) = self.parse_braced_body()?;
        Ok(ConstructorDecl {
            visibility,
            name_span,
            params,
            open_line,
            body,
            close_line,
        })
    }

    fn refuse_throws_clause(&self) -> CompileResult<()> {
        if matches!(self.peek(), TokenKind::Ident(s) if s == "throws") {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "throws clause is unsupported",
            ));
        }
        Ok(())
    }

    fn parse_braced_body(&mut self) -> CompileResult<(Vec<crate::ast::Stmt>, u32)> {
        self.expect(&TokenKind::LBrace)?;
        let mut stmts = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace) {
            stmts.push(self.block_statement()?);
        }
        let close_line = self.line();
        self.expect(&TokenKind::RBrace)?;
        Ok((stmts, close_line))
    }

    fn parse_return_type_syntax(&mut self) -> CompileResult<ReturnTypeSyntax> {
        if matches!(self.peek(), TokenKind::Void) {
            let span = self.span();
            self.bump();
            if matches!(self.peek(), TokenKind::LBracket) {
                return Err(Diagnostic::parse(
                    self.span(),
                    "`void` cannot be an array element type",
                ));
            }
            return Ok(ReturnTypeSyntax::Void(span));
        }
        Ok(ReturnTypeSyntax::Type(self.parse_type_syntax()?))
    }

    fn parse_type_syntax(&mut self) -> CompileResult<TypeSyntax> {
        let start = self.span();
        let base = self.parse_type_base()?;
        let mut ty = TypeSyntax {
            base,
            dims: 0,
            span: start.join(self.previous_span()),
        };
        let dims = self.parse_array_dims()?;
        ty.add_dims(dims, self.previous_span());
        Ok(ty)
    }

    /// Parse a primitive keyword or a type name.
    fn parse_type_base(&mut self) -> CompileResult<TypeBase> {
        if is_primitive_type(self.peek()) {
            return Ok(TypeBase::Primitive(self.primitive_type()?));
        }
        self.type_name().map(TypeBase::Named)
    }

    /// Parse the name of a class or interface.
    fn type_name(&mut self) -> CompileResult<QualifiedName> {
        let start = self.span();
        if !matches!(self.peek(), TokenKind::Ident(_)) {
            return Err(Diagnostic::parse(
                self.span(),
                format!("expected a type, found {:?}", self.peek()),
            ));
        }
        let first = self.expect_name()?;
        let name = self.qualified_name(first)?;
        check_type_name(&name.name)?;
        if matches!(self.peek(), TokenKind::Lt) {
            return Err(Diagnostic::unsupported_syntax(
                start.join(self.span()),
                "parameterized type is unsupported",
            ));
        }
        Ok(name)
    }

    /// Consume zero or more `[]` pairs and return their count, which saturates
    /// far above the JVM dimension limit.
    fn parse_array_dims(&mut self) -> CompileResult<u32> {
        let mut dims = 0u32;
        while matches!(self.peek(), TokenKind::LBracket) {
            self.bump();
            self.expect(&TokenKind::RBracket)?;
            dims = dims.saturating_add(1);
        }
        Ok(dims)
    }

    /// Parse `= <initializer>` after a declarator, if present.
    fn optional_declarator_init(&mut self) -> CompileResult<Option<VarInit>> {
        if !matches!(self.peek(), TokenKind::Assign) {
            return Ok(None);
        }
        self.bump();
        self.var_initializer().map(Some)
    }

    // var_initializer -> array_initializer | expression
    fn var_initializer(&mut self) -> CompileResult<VarInit> {
        if matches!(self.peek(), TokenKind::LBrace) {
            Ok(VarInit::ArrayInit(self.array_initializer()?))
        } else {
            Ok(VarInit::Expr(self.expression()?))
        }
    }

    // array_initializer -> '{' [ var_initializer (',' var_initializer)* ] [','] '}'
    fn array_initializer(&mut self) -> CompileResult<ArrayInitId> {
        let start = self.span();
        self.expect(&TokenKind::LBrace)?;
        let mut elements = Vec::new();
        if matches!(self.peek(), TokenKind::Comma) {
            self.bump();
        } else {
            while !matches!(self.peek(), TokenKind::RBrace) {
                elements.push(self.var_initializer()?);
                if !matches!(self.peek(), TokenKind::Comma) {
                    break;
                }
                self.bump();
            }
        }
        self.expect(&TokenKind::RBrace)?;
        let span = start.join(self.previous_span());
        Ok(self.array_inits.alloc(ArrayInit { span, elements }))
    }

    fn params(&mut self) -> CompileResult<Vec<Param>> {
        let mut params = Vec::new();
        if matches!(self.peek(), TokenKind::RParen) {
            return Ok(params);
        }
        loop {
            let start = self.span();
            let is_final = if matches!(self.peek(), TokenKind::Final) {
                self.bump();
                true
            } else {
                false
            };
            let mut ty = self.parse_type_syntax()?;
            if matches!(self.peek(), TokenKind::Dot)
                && matches!(self.peek_kind(1), TokenKind::Dot)
                && matches!(self.peek_kind(2), TokenKind::Dot)
            {
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    "variable-arity parameter is unsupported",
                ));
            }
            let name = self.expect_name()?;
            let extra_dims = self.parse_array_dims()?;
            ty.add_dims(extra_dims, self.previous_span());
            let span = start.join(self.previous_span());
            params.push(Param {
                span,
                is_final,
                name,
                ty,
            });
            if matches!(self.peek(), TokenKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        Ok(params)
    }

    /// Consume a primitive type keyword.
    fn primitive_type(&mut self) -> CompileResult<PrimitiveType> {
        let ty = match self.peek() {
            TokenKind::Int => PrimitiveType::Int,
            TokenKind::Long => PrimitiveType::Long,
            TokenKind::Float => PrimitiveType::Float,
            TokenKind::Double => PrimitiveType::Double,
            TokenKind::Boolean => PrimitiveType::Boolean,
            TokenKind::Char => PrimitiveType::Char,
            TokenKind::Byte => PrimitiveType::Byte,
            TokenKind::Short => PrimitiveType::Short,
            other => {
                return Err(Diagnostic::parse(
                    self.span(),
                    format!("expected a type, found {:?}", other),
                ));
            }
        };
        self.bump();
        Ok(ty)
    }

    /// Look ahead `n` tokens from the current position (saturating at Eof).
    fn peek_kind(&self, n: usize) -> &TokenKind {
        let i = (self.pos + n).min(self.tokens.len() - 1);
        &self.tokens[i].kind
    }
}

/// The modifiers of an `abstract` method of an interface. The other kinds of methods are
/// unsupported.
fn interface_method_modifiers(modifiers: &[Modifier]) -> CompileResult<MethodModifiers> {
    let unsupported = modifiers.iter().find(|it| {
        matches!(
            it.kind,
            ModifierKind::Static | ModifierKind::Private | ModifierKind::Strictfp
        )
    });
    if let Some(modifier) = unsupported {
        return Err(Diagnostic::unsupported_syntax(
            modifier.span,
            format!(
                "`{}` interface methods are unsupported",
                modifier.kind.as_str()
            ),
        ));
    }
    MethodModifiers::of_interface(modifiers).map_err(|(s, m)| Diagnostic::parse(s, m))
}

fn check_type_name(name: &Name) -> CompileResult<()> {
    if is_valid_type_ident(&name.text) {
        return Ok(());
    }
    Err(Diagnostic::parse(
        name.span,
        format!("`{}` cannot be used as a type name", name.text),
    ))
}

fn is_primitive_type(k: &TokenKind) -> bool {
    matches!(
        k,
        TokenKind::Int
            | TokenKind::Long
            | TokenKind::Float
            | TokenKind::Double
            | TokenKind::Boolean
            | TokenKind::Char
            | TokenKind::Byte
            | TokenKind::Short
    )
}

fn member_modifier_kind(k: &TokenKind) -> Option<ModifierKind> {
    match k {
        TokenKind::Public => Some(ModifierKind::Public),
        TokenKind::Private => Some(ModifierKind::Private),
        TokenKind::Protected => Some(ModifierKind::Protected),
        TokenKind::Static => Some(ModifierKind::Static),
        TokenKind::Final => Some(ModifierKind::Final),
        TokenKind::Ident(s) => match s.as_str() {
            "abstract" => Some(ModifierKind::Abstract),
            "native" => Some(ModifierKind::Native),
            "synchronized" => Some(ModifierKind::Synchronized),
            "strictfp" => Some(ModifierKind::Strictfp),
            "transient" => Some(ModifierKind::Transient),
            "volatile" => Some(ModifierKind::Volatile),
            _ => None,
        },
        _ => None,
    }
}

/// Unpromoted JLS 25 reserved keywords.
fn is_reserved_word(name: &str) -> bool {
    matches!(
        name,
        "abstract"
            | "assert"
            | "catch"
            | "const"
            | "enum"
            | "extends"
            | "finally"
            | "goto"
            | "implements"
            | "import"
            | "instanceof"
            | "interface"
            | "native"
            | "package"
            | "strictfp"
            | "super"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "try"
            | "volatile"
    )
}

/// Identifiers forbidden in general identifier positions (reserved words and `_`).
fn is_disallowed_ident(name: &str) -> bool {
    is_reserved_word(name) || name == "_"
}

/// JLS 25 `TypeIdentifier`: excludes disallowed identifiers and contextual
/// type-restricted keywords.
fn is_valid_type_ident(name: &str) -> bool {
    !is_disallowed_ident(name) && !matches!(name, "permits" | "record" | "sealed" | "var" | "yield")
}
