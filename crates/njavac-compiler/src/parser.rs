//! Recursive-descent parser: tokens -> AST.
//!
//! Parses the supported subset: package and import declarations, and classes and
//! interfaces holding constructors, methods, fields, initializer blocks, member
//! classes, member interfaces, and empty `;` declarations. Method and initializer
//! bodies contain blocks, empty statements, local classes and interfaces,
//! multi-declarator primitive, reference, and array local declarations (optionally
//! `final`), `if`/`else`,
//! `while`, `do-while`, basic `for`, labeled statements, `break`/`continue`,
//! `return`, `throw`, `try` with `catch` and `finally`, `switch`, `this()` and `super()`
//! calls, and statement expressions (method calls, object creation, assignments,
//! compound assignments, and `++`/`--`). Annotations without elements can stand among the
//! modifiers of a method.
//!
//! Expression precedence (loosest to tightest):
//!
//!   `= op=` (right-assoc) < `?:` (right-assoc) < `||` < `&&` < `|` < `^` < `&`
//!   < `== !=` < `< <= > >= instanceof` < `<< >> >>>` < `+ -` < `* / %`
//!   < unary (`+`, `-`, `~`, `!`, prefix `++`/`--`, cast) < postfix (`++`/`--`)
//!   < access and call suffixes (`[index]`, `.name`, `.name(args)`)
mod expression;
mod statement;
mod type_lookahead;

use crate::ast::{
    Annotation, ArrayInit, ArrayInitArena, ArrayInitId, Class, ClassKind, ClassMember,
    ClassModifiers, ClassPlace, ClassTypeSyntax, ConstructorDecl, ExprArena, ExprId, ExprKind,
    FieldDecl, FieldDeclarator, FieldModifiers, Import, InitializerBlock, LocalKind, LocalPlace,
    MethodBody, MethodDecl, MethodKind, MethodModifiers, Modifier, ModifierKind, Name,
    OuterTypeSyntax, Param, Program, QualifiedName, ReturnTypeSyntax, Stmt, StmtKind,
    TypeArgumentKind, TypeArgumentSyntax, TypeBase, TypeSyntax, Unit, VarInit, Visibility,
    validate_constructor_modifiers, validate_no_duplicate_or_conflicting_access,
};
use crate::diagnostic::{CompileResult, Diagnostic, UnitDiagnostic};
use crate::lexer::{ContextualKeyword, Token, TokenKind};
use crate::primitive::PrimitiveType;
use crate::span::{Anchor, Span};
use type_lookahead::TypeLookahead;

const UNSUPPORTED_MODIFIER: &str = "`sealed`, `non-sealed`, and `strictfp` types are unsupported";
const UNSUPPORTED_ANNOTATION: &str = "an annotation is supported only on a method";

/// Parse the token streams of source units (as produced by `lexer::lex`).
pub fn parse(units: Vec<Vec<Token>>) -> Result<Program, UnitDiagnostic> {
    let mut parser = Parser {
        unit: 0,
        tokens: Vec::new(),
        pos: 0,
        divided: None,
        exprs: ExprArena::default(),
        array_inits: ArrayInitArena::default(),
        local_decl_count: 0,
        statement_count: 0,
        classes: Vec::new(),
        member: None,
    };
    let mut parsed_units = Vec::with_capacity(units.len());
    for (unit, tokens) in units.into_iter().enumerate() {
        parser.unit = unit;
        parser.tokens = tokens;
        parser.pos = 0;
        parser.divided = None;
        let parsed = parser.compilation_unit();
        parsed_units.push(parsed.map_err(|diagnostic| diagnostic.in_unit(unit))?);
    }
    Ok(Program {
        units: parsed_units,
        classes: parser.classes,
        exprs: parser.exprs,
        array_inits: parser.array_inits,
        local_decl_count: parser.local_decl_count,
    })
}

struct Parser {
    /// The position of the source unit that `tokens` belong to.
    unit: usize,
    tokens: Vec<Token>,
    pos: usize,
    /// The position of the last operator of which a `>` has closed type arguments, and the
    /// span of that part. What is left of it is the token there.
    divided: Option<(usize, Span)>,
    exprs: ExprArena,
    array_inits: ArrayInitArena,
    local_decl_count: u32,
    /// The number of `break`, `continue`, and `try`-`finally` statements so far.
    statement_count: u32,
    classes: Vec<Class>,
    /// The class member that is being parsed.
    member: Option<MemberPlace>,
}

/// The keywords and the annotations before a declaration, each in the order of the text.
struct Modifiers {
    keywords: Vec<Modifier>,
    annotations: Vec<Annotation>,
}

impl Modifiers {
    /// Refuse annotations on a declaration that is no method.
    fn refuse_annotations(&self) -> CompileResult<()> {
        match self.annotations.first() {
            Some(annotation) => Err(Diagnostic::unsupported_syntax(
                annotation.span,
                UNSUPPORTED_ANNOTATION,
            )),
            None => Ok(()),
        }
    }
}

/// The place of a class member, whose body can declare local classes.
#[derive(Clone, Copy)]
struct MemberPlace {
    /// The position of the class in the program.
    class: usize,
    /// The position among the members of the class.
    position: usize,
    /// The last local class in scope that the member declares.
    last_local: Option<usize>,
}

impl Parser {
    fn expr(&mut self, kind: ExprKind, anchor: Anchor) -> ExprId {
        self.exprs.alloc(kind, anchor)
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

    /// The current token as the anchor of an expression.
    fn anchor(&self) -> Anchor {
        self.tokens[self.pos].anchor()
    }

    fn previous_span(&self) -> Span {
        match self.divided {
            Some((pos, span)) if pos == self.pos => span,
            _ => self.tokens[self.pos - 1].span,
        }
    }

    fn previous_keyword(&self) -> Option<ContextualKeyword> {
        self.tokens[self.pos - 1].keyword
    }

    fn bump(&mut self) -> Token {
        let token = &mut self.tokens[self.pos];
        let t = Token {
            kind: std::mem::replace(&mut token.kind, TokenKind::Eof),
            line: token.line,
            span: token.span,
            keyword: token.keyword,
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
            Err(self.missing(expected))
        }
    }

    /// The error for something that is not there. It belongs after the previous token, which can
    /// be on an earlier line than the next one.
    fn missing(&self, expected: impl std::fmt::Display) -> Diagnostic {
        let span = Span::empty(self.previous_span().end);
        Diagnostic::parse(span, format!("expected {expected}, found {}", self.peek()))
    }

    /// Refuse an annotation at a place where Java permits one.
    fn refuse_annotation(&self) -> CompileResult<()> {
        if matches!(self.peek(), TokenKind::At) && matches!(self.peek_kind(1), TokenKind::Ident(_))
        {
            return Err(self.unsupported_annotation());
        }
        Ok(())
    }

    /// Refuse annotations before `[` or `...`. Others can belong to the next member of a class
    /// after a missing `;`.
    fn refuse_annotated_brackets(&self) -> CompileResult<()> {
        if TypeLookahead::new(&self.tokens, self.pos).match_annotated_brackets() {
            return Err(self.unsupported_annotation());
        }
        Ok(())
    }

    fn unsupported_annotation(&self) -> Diagnostic {
        Diagnostic::unsupported_syntax(self.span(), UNSUPPORTED_ANNOTATION)
    }

    /// Consume an identifier as a source-level name occurrence.
    fn expect_name(&mut self) -> CompileResult<Name> {
        if !matches!(self.peek(), TokenKind::Ident(_)) {
            return Err(self.missing("identifier"));
        }
        let token = self.bump();
        let TokenKind::Ident(text) = token.kind else {
            unreachable!()
        };
        Ok(name_of(text, token.span, token.keyword))
    }

    // compilation unit -> [ `package` name `;` ] { import } { class | `;` }
    fn compilation_unit(&mut self) -> CompileResult<Unit> {
        let package = if matches!(self.peek(), TokenKind::Package) {
            self.bump();
            let first = self.expect_name()?;
            let name = self.qualified_name(first)?;
            self.expect(&TokenKind::Semicolon)?;
            Some(name)
        } else {
            None
        };
        let mut imports = Vec::new();
        while matches!(self.peek(), TokenKind::Import) {
            imports.push(self.import()?);
        }
        let first_class = self.classes.len();
        self.skip_semicolons();
        while !matches!(self.peek(), TokenKind::Eof) {
            self.top_level_class()?;
            self.skip_semicolons();
        }
        Ok(Unit {
            package,
            imports,
            classes: first_class..self.classes.len(),
        })
    }

    /// The contextual keyword that the token `n` tokens after the current one can be.
    fn keyword(&self, n: usize) -> Option<ContextualKeyword> {
        self.tokens.get(self.pos + n)?.keyword
    }

    fn is_at_keyword(&self, keyword: ContextualKeyword) -> bool {
        self.keyword(0) == Some(keyword)
    }

    // import -> `import` [ `static` ] name `.` ( name | `*` ) `;`
    fn import(&mut self) -> CompileResult<Import> {
        self.bump();
        let is_static = matches!(self.peek(), TokenKind::Static);
        if is_static {
            self.bump();
        } else if self.is_at_keyword(ContextualKeyword::Module)
            && matches!(self.peek_kind(1), TokenKind::Ident(_))
        {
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

    /// The rest of a name that starts with `first`.
    fn qualified_name(&mut self, first: Name) -> CompileResult<QualifiedName> {
        let mut qualifier = Vec::new();
        let mut name = first;
        while matches!(self.peek(), TokenKind::Dot) {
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

    fn top_level_class(&mut self) -> CompileResult<()> {
        let start = self.span();
        let modifiers = self.modifiers()?;
        modifiers.refuse_annotations()?;
        self.refuse_sealed_class()?;
        self.class(start, &modifiers.keywords, ClassPlace::TopLevel)?;
        Ok(())
    }

    /// Refuse the modifiers `sealed` and `non-sealed`. Their words are names elsewhere.
    fn refuse_sealed_class(&self) -> CompileResult<()> {
        let next = self.peek_kind(1);
        let is_declaration = matches!(
            next,
            TokenKind::Class | TokenKind::Interface | TokenKind::At
        ) || member_modifier_kind(next).is_some();
        let is_sealed = self.is_at_keyword(ContextualKeyword::Sealed) && is_declaration
            || self.is_at_keyword(ContextualKeyword::Non)
                && matches!(next, TokenKind::Minus)
                && self.keyword(2) == Some(ContextualKeyword::Sealed);
        if is_sealed {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                UNSUPPORTED_MODIFIER,
            ));
        }
        Ok(())
    }

    // class -> modifiers `class` Name [ `extends` class_type ] [ `implements` class_types ] body
    //        | modifiers `interface` Name [ `extends` class_types ] body
    // class_types -> class_type { `,` class_type }
    // body -> `{` { member | class | `;` } `}`
    /// The declaration after `modifiers`, which start at `start`. Return its position in the
    /// program.
    fn class(
        &mut self,
        start: Span,
        modifiers: &[Modifier],
        place: ClassPlace,
    ) -> CompileResult<usize> {
        let is_strictfp = |it: &&Modifier| it.kind == ModifierKind::Strictfp;
        if let Some(modifier) = modifiers.iter().find(is_strictfp) {
            return Err(Diagnostic::unsupported_syntax(
                modifier.span,
                UNSUPPORTED_MODIFIER,
            ));
        }
        let line = self.line();
        let is_interface = matches!(self.peek(), TokenKind::Interface);
        if !is_interface && !matches!(self.peek(), TokenKind::Class) {
            // Another word can stand in the place of `class`, perhaps as the first of the file.
            return Err(Diagnostic::parse(
                self.span(),
                format!("expected `class`, found {}", self.peek()),
            ));
        }
        self.bump();
        let ClassModifiers {
            visibility,
            is_static,
            kind,
        } = ClassModifiers::validate(modifiers, place, is_interface)
            .map_err(|(s, m)| Diagnostic::parse(s, m))?;
        let name = self.expect_name()?;
        if !name.can_name_type {
            return Err(Diagnostic::parse(
                name.span,
                format!("`{}` cannot be used as a class name", name.text),
            ));
        }
        if matches!(self.peek(), TokenKind::Lt) {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "type parameters are unsupported",
            ));
        }
        let superclass = if !is_interface && matches!(self.peek(), TokenKind::Extends) {
            self.bump();
            Some(self.class_type()?)
        } else {
            None
        };
        let mut interfaces = Vec::new();
        let has_interfaces = match self.peek() {
            TokenKind::Extends => is_interface,
            TokenKind::Implements => !is_interface,
            _ => false,
        };
        if has_interfaces {
            self.bump();
            interfaces.push(self.class_type()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                interfaces.push(self.class_type()?);
            }
        }
        let is_local = place == ClassPlace::InBlock;
        self.class_body(Class {
            unit: self.unit,
            outer: self.member.map(|it| it.class),
            local: is_local.then(|| self.local_place(LocalKind::Named)),
            span: start,
            is_static,
            visibility,
            kind,
            name: name.text.into_string(),
            name_span: name.span,
            superclass,
            has_qualifier: false,
            interfaces,
            line,
            members: Vec::new(),
            has_assertion: false,
        })
    }

    /// The current place in a class member.
    fn local_place(&self, kind: LocalKind) -> LocalPlace {
        let member = self.member.expect("the code is in a member");
        LocalPlace {
            member: member.position,
            previous: member.last_local,
            kind,
        }
    }

    /// The anonymous class whose body follows `new name(args)` or `e.new name(args)`.
    #[inline(never)]
    fn anonymous_class(
        &mut self,
        superclass: &ClassTypeSyntax,
        has_qualifier: bool,
    ) -> CompileResult<usize> {
        self.class_body(Class {
            unit: self.unit,
            outer: self.member.map(|it| it.class),
            local: Some(self.local_place(LocalKind::Anonymous)),
            span: superclass.span(),
            is_static: false,
            visibility: Visibility::PackagePrivate,
            kind: ClassKind::Open,
            name: format!("<anonymous {}>", superclass.simple_name().text),
            name_span: superclass.span(),
            superclass: Some(superclass.clone()),
            has_qualifier,
            interfaces: Vec::new(),
            line: self.line(),
            members: Vec::new(),
            has_assertion: false,
        })
    }

    /// Parse the body of `class`, whose span is that of its header. Add it and then the classes
    /// in it to those of the program, and return its position.
    fn class_body(&mut self, class: Class) -> CompileResult<usize> {
        self.expect(&TokenKind::LBrace)?;

        // The classes in the body follow the class, which gets its members at the end.
        let position = self.classes.len();
        let enclosing = self.member;
        let start = class.span;
        self.classes.push(class);
        let mut members = Vec::new();
        self.skip_semicolons();
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            self.member = Some(MemberPlace {
                class: position,
                position: members.len(),
                last_local: None,
            });
            members.extend(self.class_member(position)?);
            self.skip_semicolons();
        }
        self.expect(&TokenKind::RBrace)?;
        self.member = enclosing;

        let span = start.join(self.previous_span());
        let class = &mut self.classes[position];
        class.span = span;
        class.members = members;
        Ok(position)
    }

    // modifiers -> { keyword | annotation }
    fn modifiers(&mut self) -> CompileResult<Modifiers> {
        let mut keywords = Vec::new();
        let mut annotations = Vec::new();
        loop {
            if let Some(kind) = member_modifier_kind(self.peek()) {
                let span = self.span();
                self.bump();
                keywords.push(Modifier { kind, span });
            } else if matches!(self.peek(), TokenKind::At) {
                if matches!(self.peek_kind(1), TokenKind::Interface) {
                    return Err(Diagnostic::unsupported_syntax(
                        self.span(),
                        "annotation interfaces are unsupported",
                    ));
                }
                annotations.push(self.annotation()?);
            } else {
                break;
            }
        }
        validate_no_duplicate_or_conflicting_access(&keywords)
            .map_err(|(s, m)| Diagnostic::parse(s, m))?;
        Ok(Modifiers {
            keywords,
            annotations,
        })
    }

    // annotation -> `@` name [ `(` `)` ]
    fn annotation(&mut self) -> CompileResult<Annotation> {
        let start = self.span();
        self.bump();
        if !matches!(self.peek(), TokenKind::Ident(_)) {
            let message = format!("expected a name after `@`, found {}", self.peek());
            return Err(Diagnostic::parse(start, message));
        }
        let first = self.expect_name()?;
        let name = self.qualified_name(first)?;
        check_type_name(&name.name)?;
        if matches!(self.peek(), TokenKind::LParen) {
            if !matches!(self.peek_kind(1), TokenKind::RParen) {
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    "the elements of an annotation are unsupported",
                ));
            }
            self.bump();
            self.bump();
        }
        let span = start.join(self.previous_span());
        Ok(Annotation { span, name })
    }

    /// Whether a block and not a `;` follows the header of a method.
    fn has_method_body(&self) -> CompileResult<bool> {
        match self.peek() {
            TokenKind::LBrace => Ok(true),
            TokenKind::Semicolon => Ok(false),
            _ => Err(self.missing("`{` or `;`")),
        }
    }

    /// The next member of the class at `position` of the program, or nothing if it is a class,
    /// which is added to the program.
    fn class_member(&mut self, position: usize) -> CompileResult<Option<ClassMember>> {
        let start = self.span();
        let line = self.line();
        let modifiers = self.modifiers()?;
        self.refuse_sealed_class()?;
        if matches!(self.peek(), TokenKind::Class | TokenKind::Interface) {
            let place = if self.classes[position].is_interface() {
                ClassPlace::InInterface
            } else {
                ClassPlace::InClass
            };
            modifiers.refuse_annotations()?;
            self.class(start, &modifiers.keywords, place)?;
            return Ok(None);
        }
        self.simple_member(position, start, line, modifiers)
            .map(Some)
    }

    /// The member after `modifiers`, which start at `start` and `line`, that is no class. The
    /// class at `position` of the program declares it.
    fn simple_member(
        &mut self,
        position: usize,
        start: Span,
        line: u32,
        modifiers: Modifiers,
    ) -> CompileResult<ClassMember> {
        let class = self.classes[position].kind;
        let keywords = modifiers.keywords.as_slice();
        match self.peek() {
            TokenKind::LBrace if class == ClassKind::Interface => {
                return Err(Diagnostic::parse(
                    self.span(),
                    "an interface cannot have initializer blocks",
                ));
            }
            TokenKind::LBrace => {
                modifiers.refuse_annotations()?;
                let member = match keywords {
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
            TokenKind::Enum => {
                return Err(Diagnostic::unsupported_syntax(
                    self.span(),
                    "nested enum declaration is unsupported",
                ));
            }
            _ if self.is_at_keyword(ContextualKeyword::Record)
                && !matches!(self.peek_kind(1), TokenKind::Dot) =>
            {
                if self.tokens[self.pos + 1].can_name_type()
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
                    && *ident == self.classes[position].name
                    && self.tokens[self.pos].can_name_type()
                    && matches!(self.peek_kind(1), TokenKind::LParen) =>
            {
                modifiers.refuse_annotations()?;
                let visibility = validate_constructor_modifiers(keywords)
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

            self.refuse_annotated_brackets()?;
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
            let throws = self.throws_clause()?;
            let (method_mods, kind) = if class == ClassKind::Interface {
                MethodModifiers::of_interface(keywords)
            } else {
                let has_body = self.has_method_body()?;
                MethodModifiers::validate(keywords, has_body, class, name.span)
            }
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
            if !matches!(body, MethodBody::Block { .. }) {
                self.expect(&TokenKind::Semicolon)?;
            }
            let span = start.join(self.previous_span());
            return Ok(ClassMember::Method(MethodDecl {
                span,
                annotations: modifiers.annotations,
                modifiers: method_mods,
                return_type,
                name,
                params,
                throws,
                body,
            }));
        }

        modifiers.refuse_annotations()?;
        let ty = match return_type {
            ReturnTypeSyntax::Void(span) => {
                return Err(Diagnostic::parse(span, "field cannot have type `void`"));
            }
            ReturnTypeSyntax::Type(ty) => ty,
        };
        let field_mods = if class == ClassKind::Interface {
            FieldModifiers::of_interface(keywords)
        } else {
            FieldModifiers::validate(keywords)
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

    // constructor -> Name '(' params ')' throws_clause '{' block_statement* '}'
    fn constructor(&mut self, visibility: Visibility) -> CompileResult<ConstructorDecl> {
        let name_span = self.span();
        self.bump();
        self.expect(&TokenKind::LParen)?;
        let params = self.params()?;
        self.expect(&TokenKind::RParen)?;
        let throws = self.throws_clause()?;
        let open_line = self.line();
        let (body, close_line) = self.parse_braced_body()?;
        let is_call = |it: &Stmt| matches!(it.kind, StmtKind::ConstructorCall { .. });
        Ok(ConstructorDecl {
            call: body.iter().position(is_call),
            visibility,
            name_span,
            params,
            throws,
            open_line,
            body,
            close_line,
        })
    }

    // throws_clause -> [ 'throws' class_type_with_arguments (',' class_type_with_arguments)* ]
    fn throws_clause(&mut self) -> CompileResult<Vec<ClassTypeSyntax>> {
        let mut classes = Vec::new();
        if matches!(self.peek(), TokenKind::Throws) {
            self.bump();
            classes.push(self.class_type_with_arguments()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.bump();
                classes.push(self.class_type_with_arguments()?);
            }
        }
        Ok(classes)
    }

    fn parse_braced_body(&mut self) -> CompileResult<(Vec<crate::ast::Stmt>, u32)> {
        self.expect(&TokenKind::LBrace)?;
        let stmts = self.local_scope(|it| matches!(it, TokenKind::RBrace | TokenKind::Eof))?;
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
        Ok(ReturnTypeSyntax::Type(self.type_with_arguments()?))
    }

    /// Parse a type in which each name of a class can have type arguments.
    fn type_with_arguments(&mut self) -> CompileResult<TypeSyntax> {
        let start = self.span();
        let base = if is_primitive_type(self.peek()) {
            TypeBase::Primitive(self.primitive_type()?)
        } else {
            TypeBase::Class(self.class_type_with_arguments()?)
        };
        self.array_type(start, base)
    }

    /// Parse the `[]` pairs after `base`, which begins at `start`.
    fn array_type(&mut self, start: Span, base: TypeBase) -> CompileResult<TypeSyntax> {
        let mut ty = TypeSyntax {
            base,
            dims: 0,
            span: start.join(self.previous_span()),
        };
        let dims = self.parse_array_dims()?;
        ty.add_dims(dims, self.previous_span());
        Ok(ty)
    }

    /// Parse the type after `new`.
    fn created_type(&mut self) -> CompileResult<TypeBase> {
        if is_primitive_type(self.peek()) {
            return Ok(TypeBase::Primitive(self.primitive_type()?));
        }
        let class = self.dotted_class_type(Self::created_arguments)?;
        Ok(TypeBase::Class(class))
    }

    /// Parse the type arguments of a created class, whose name begins at `start`.
    fn created_arguments(&mut self, start: Span) -> CompileResult<Vec<TypeArgumentSyntax>> {
        if matches!(self.peek_kind(1), TokenKind::Gt) {
            self.refuse_type_arguments(start)?;
        }
        self.type_arguments()
    }

    /// Parse a type in an `extends` or `implements` clause, and refuse type arguments.
    fn class_type(&mut self) -> CompileResult<ClassTypeSyntax> {
        let start = self.span();
        let name = self.class_type_name()?;
        self.refuse_type_arguments(start)?;
        Ok(ClassTypeSyntax {
            outer: Vec::new(),
            name,
            arguments: Vec::new(),
        })
    }

    /// Refuse type arguments after the name of a class that begins at `start`.
    fn refuse_type_arguments(&self, start: Span) -> CompileResult<()> {
        if matches!(self.peek(), TokenKind::Lt) {
            return Err(Diagnostic::unsupported_syntax(
                start.join(self.span()),
                "parameterized type is unsupported",
            ));
        }
        Ok(())
    }

    fn class_type_with_arguments(&mut self) -> CompileResult<ClassTypeSyntax> {
        self.dotted_class_type(|parser, _| parser.type_arguments())
    }

    /// Parse a class type whose names can have the type arguments that `arguments` parses. It gets
    /// the start of the names before them.
    fn dotted_class_type(
        &mut self,
        arguments: impl Fn(&mut Self, Span) -> CompileResult<Vec<TypeArgumentSyntax>>,
    ) -> CompileResult<ClassTypeSyntax> {
        let mut outer = Vec::new();
        loop {
            let start = self.span();
            let name = self.class_type_name()?;
            // No package can follow type arguments.
            if !outer.is_empty() {
                name.qualifier.iter().try_for_each(check_type_name)?;
            }
            let arguments = arguments(self, start)?;
            if arguments.is_empty() || !matches!(self.peek(), TokenKind::Dot) {
                return Ok(ClassTypeSyntax {
                    outer,
                    name,
                    arguments,
                });
            }
            self.bump();
            outer.push(OuterTypeSyntax { name, arguments });
        }
    }

    /// Parse the type arguments after the name of a class, if there are any.
    fn type_arguments(&mut self) -> CompileResult<Vec<TypeArgumentSyntax>> {
        let mut arguments = Vec::new();
        if matches!(self.peek(), TokenKind::Lt) {
            self.bump();
            loop {
                arguments.push(self.type_argument()?);
                if !matches!(self.peek(), TokenKind::Comma) {
                    break;
                }
                self.bump();
            }
            self.end_type_arguments()?;
        }
        Ok(arguments)
    }

    fn type_argument(&mut self) -> CompileResult<TypeArgumentSyntax> {
        self.refuse_annotation()?;
        let start = self.span();
        let kind = if matches!(self.peek(), TokenKind::Question) {
            self.bump();
            match self.peek() {
                TokenKind::Extends => {
                    self.bump();
                    TypeArgumentKind::Extends(self.reference_type()?)
                }
                TokenKind::Super => {
                    self.bump();
                    TypeArgumentKind::Super(self.reference_type()?)
                }
                _ => TypeArgumentKind::Unbounded,
            }
        } else {
            TypeArgumentKind::Type(self.reference_type()?)
        };
        let span = start.join(self.previous_span());
        Ok(TypeArgumentSyntax { kind, span })
    }

    /// Parse a type argument or the bound of a wildcard.
    fn reference_type(&mut self) -> CompileResult<TypeSyntax> {
        let ty = self.type_with_arguments()?;
        if matches!(ty.base, TypeBase::Primitive(_)) && ty.dims == 0 {
            return Err(Diagnostic::parse(
                ty.span,
                "a primitive type cannot be a type argument or its bound",
            ));
        }
        Ok(ty)
    }

    /// Consume the `>` after type arguments. Each `>` is a token of its own there (JLS 25 §3.5), so
    /// one at the start of a longer operator leaves the rest of it as the next token.
    fn end_type_arguments(&mut self) -> CompileResult<()> {
        let rest = match self.peek() {
            TokenKind::Shr => TokenKind::Gt,
            TokenKind::UShr => TokenKind::Shr,
            TokenKind::ShrEq => TokenKind::Ge,
            TokenKind::UShrEq => TokenKind::ShrEq,
            TokenKind::Ge => return self.divide_greater_or_equal(),
            _ => return self.expect(&TokenKind::Gt),
        };
        let token = &mut self.tokens[self.pos];
        let Span { start, end } = token.span;
        token.kind = rest;
        token.span = Span::new(start + 1, end);
        self.divided = Some((self.pos, Span::new(start, start + 1)));
        Ok(())
    }

    /// Consume the `>` at the start of a `>=`. The `=` forms a `==` with one that follows it.
    fn divide_greater_or_equal(&mut self) -> CompileResult<()> {
        let Span { start, end } = self.span();
        let mut rest = Span::new(start + 1, end);
        let mut kind = TokenKind::Assign;
        let next = &self.tokens[self.pos + 1];
        if matches!(next.kind, TokenKind::Assign) && next.span.start == end {
            rest = Span::new(start + 1, next.span.end);
            kind = TokenKind::EqEq;
            self.bump();
        }
        let token = &mut self.tokens[self.pos];
        token.kind = kind;
        token.span = rest;
        self.divided = Some((self.pos, Span::new(start, start + 1)));
        Ok(())
    }

    /// Parse the name of a class or interface where a type is expected.
    fn class_type_name(&mut self) -> CompileResult<QualifiedName> {
        self.refuse_annotation()?;
        if !matches!(self.peek(), TokenKind::Ident(_)) {
            return Err(Diagnostic::parse(
                self.span(),
                format!("expected a type, found {}", self.peek()),
            ));
        }
        let mut qualifier = Vec::new();
        let mut name = self.expect_name()?;
        while matches!(self.peek(), TokenKind::Dot) {
            self.bump();
            self.refuse_annotation()?;
            qualifier.push(std::mem::replace(&mut name, self.expect_name()?));
        }
        check_type_name(&name)?;
        Ok(QualifiedName { qualifier, name })
    }

    /// Consume zero or more `[]` pairs and return their count, which saturates
    /// far above the JVM dimension limit.
    fn parse_array_dims(&mut self) -> CompileResult<u32> {
        let mut dims = 0u32;
        self.refuse_annotated_brackets()?;
        while matches!(self.peek(), TokenKind::LBracket) {
            self.bump();
            self.expect(&TokenKind::RBracket)?;
            dims = dims.saturating_add(1);
            self.refuse_annotated_brackets()?;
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
            while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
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
            let is_final = self.final_modifier();
            let mut ty = self.type_with_arguments()?;
            let is_variable_arity = matches!(self.peek(), TokenKind::Ellipsis);
            if is_variable_arity {
                ty.add_dims(1, self.span());
                self.bump();
            }
            let name = self.expect_name()?;
            if is_variable_arity && !matches!(self.peek(), TokenKind::RParen) {
                return Err(Diagnostic::parse(
                    self.span(),
                    format!(
                        "expected `)` after a variable arity parameter, found {}",
                        self.peek()
                    ),
                ));
            }
            let extra_dims = self.parse_array_dims()?;
            ty.add_dims(extra_dims, self.previous_span());
            let span = start.join(self.previous_span());
            params.push(Param {
                span,
                is_final,
                is_variable_arity,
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

    /// Consume `final` before the type of a variable, if present.
    fn final_modifier(&mut self) -> bool {
        let is_final = matches!(self.peek(), TokenKind::Final);
        if is_final {
            self.bump();
        }
        is_final
    }

    /// Consume a primitive type keyword.
    fn primitive_type(&mut self) -> CompileResult<PrimitiveType> {
        let Some(ty) = primitive_type_of(self.peek()) else {
            return Err(Diagnostic::parse(
                self.span(),
                format!("expected a type, found {}", self.peek()),
            ));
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

/// The name of an identifier token.
fn name_of(text: String, span: Span, keyword: Option<ContextualKeyword>) -> Name {
    Name {
        text: text.into_boxed_str(),
        span,
        can_name_type: keyword.is_none_or(ContextualKeyword::can_name_type),
    }
}

fn check_type_name(name: &Name) -> CompileResult<()> {
    if name.can_name_type {
        return Ok(());
    }
    Err(Diagnostic::parse(
        name.span,
        format!("`{}` cannot be used as a type name", name.text),
    ))
}

fn primitive_type_of(kind: &TokenKind) -> Option<PrimitiveType> {
    Some(match kind {
        TokenKind::Int => PrimitiveType::Int,
        TokenKind::Long => PrimitiveType::Long,
        TokenKind::Float => PrimitiveType::Float,
        TokenKind::Double => PrimitiveType::Double,
        TokenKind::Boolean => PrimitiveType::Boolean,
        TokenKind::Char => PrimitiveType::Char,
        TokenKind::Byte => PrimitiveType::Byte,
        TokenKind::Short => PrimitiveType::Short,
        _ => return None,
    })
}

fn is_primitive_type(kind: &TokenKind) -> bool {
    primitive_type_of(kind).is_some()
}

fn member_modifier_kind(k: &TokenKind) -> Option<ModifierKind> {
    match k {
        TokenKind::Public => Some(ModifierKind::Public),
        TokenKind::Private => Some(ModifierKind::Private),
        TokenKind::Protected => Some(ModifierKind::Protected),
        TokenKind::Static => Some(ModifierKind::Static),
        TokenKind::Final => Some(ModifierKind::Final),
        TokenKind::Default => Some(ModifierKind::Default),
        TokenKind::Abstract => Some(ModifierKind::Abstract),
        TokenKind::Native => Some(ModifierKind::Native),
        TokenKind::Synchronized => Some(ModifierKind::Synchronized),
        TokenKind::Strictfp => Some(ModifierKind::Strictfp),
        TokenKind::Transient => Some(ModifierKind::Transient),
        TokenKind::Volatile => Some(ModifierKind::Volatile),
        _ => None,
    }
}
