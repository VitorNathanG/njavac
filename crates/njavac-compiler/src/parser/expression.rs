use super::type_lookahead::TypeLookahead;
use super::{Parser, check_type_name, is_primitive_type, name_of, primitive_type_of};
use crate::ast::{
    BinOp, ClassTypeSyntax, CmpOp, ExprId, ExprKind, LogOp, Name, NewArrayExpr, NewArrayKind,
    NewObjectExpr, QualifiedName, ReturnTypeSyntax, TypeBase, TypeSyntax, UnaryOp, UpdateForm,
    UpdateOp,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::{ContextualKeyword, TokenKind};
use crate::span::{Anchor, Span};

impl Parser {
    pub(super) fn expression(&mut self) -> CompileResult<ExprId> {
        self.assignment()
    }

    // assignment -> conditional ( ('=' | op=) assignment )?
    fn assignment(&mut self) -> CompileResult<ExprId> {
        let target = self.conditional()?;
        let anchor = self.anchor();
        if matches!(self.peek(), TokenKind::Assign) {
            self.bump();
            let value = self.assignment()?;
            return Ok(self.expr(ExprKind::Assign { target, value }, anchor));
        }
        if let Some(op) = compound_op(self.peek()) {
            self.bump();
            let value = self.assignment()?;
            return Ok(self.expr(ExprKind::CompoundAssign { op, target, value }, anchor));
        }
        Ok(target)
    }

    // conditional -> expression_bp(0) ( '?' expression ':' conditional )?
    pub(super) fn conditional(&mut self) -> CompileResult<ExprId> {
        let cond = self.expression_bp(0)?;
        let anchor = self.anchor();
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
                anchor,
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
            let anchor = self.bump().anchor();
            let InfixOp::Value(op) = op else {
                left = self.instance_of(left, anchor)?;
                continue;
            };
            let right = self.expression_bp(right_bp)?;
            let kind = op.apply(left, right);
            left = self.expr(kind, anchor);
        }
        Ok(left)
    }

    // instance_of -> expression 'instanceof' type
    // Kept apart from `expression_bp` so other operators do not pay for its frame.
    #[inline(never)]
    fn instance_of(&mut self, expr: ExprId, anchor: Anchor) -> CompileResult<ExprId> {
        let pattern = |span| {
            let message = "a pattern after `instanceof` is unsupported";
            Err(Diagnostic::unsupported_syntax(span, message))
        };
        if matches!(self.peek(), TokenKind::Final) {
            return pattern(self.span());
        }
        let ty = self.type_with_arguments()?;
        match self.peek() {
            TokenKind::LParen => return pattern(self.span()),
            TokenKind::Ident(_) | TokenKind::Underscore => return pattern(self.span()),
            _ => {}
        }
        if ty.dims == 0 && matches!(ty.base, TypeBase::Primitive(_)) {
            return Err(Diagnostic::parse(
                ty.span,
                "the type after `instanceof` must be a class, interface, or array type",
            ));
        }
        let ty = Box::new(ty);
        Ok(self.expr(ExprKind::InstanceOf { expr, ty }, anchor))
    }

    // unary -> '+' unary | '-' (MinMag | unary) | '~' unary | '!' unary
    //        | '++' unary | '--' unary | '(' type ')' unary | postfix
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
        let anchor = self.bump().anchor();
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
                return Ok(self.expr(minimum, anchor));
            }
        }
        let expr = self.unary()?;
        Ok(self.expr(ExprKind::Unary { op, expr }, anchor))
    }

    fn prefix_update(&mut self, op: UpdateOp) -> CompileResult<ExprId> {
        let anchor = self.bump().anchor();
        let target = self.unary()?;
        let form = UpdateForm::Prefix;
        Ok(self.expr(ExprKind::Update { op, form, target }, anchor))
    }

    fn cast(&mut self) -> CompileResult<ExprId> {
        let anchor = self.bump().anchor();
        if matches!(self.peek_kind(1), TokenKind::RParen) && is_primitive_type(self.peek()) {
            let ty = self.primitive_type()?;
            self.expect(&TokenKind::RParen)?;
            let expr = self.unary()?;
            return Ok(self.expr(ExprKind::Cast { ty, expr }, anchor));
        }
        let ty = self.reference_cast_type()?;
        let expr = self.unary()?;
        Ok(self.expr(ExprKind::ReferenceCast { ty, expr }, anchor))
    }

    // Kept apart from `cast`, whose frame repeats for nested casts.
    #[inline(never)]
    fn reference_cast_type(&mut self) -> CompileResult<Box<TypeSyntax>> {
        let ty = self.type_with_arguments()?;
        self.expect(&TokenKind::RParen)?;
        Ok(Box::new(ty))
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
            let anchor = self.bump().anchor();
            expr = self.expr(
                ExprKind::Update {
                    op,
                    form: UpdateForm::Postfix,
                    target: expr,
                },
                anchor,
            );
        }
        Ok(expr)
    }

    /// Whether the `(` at the current position begins a cast.
    fn is_cast(&self) -> bool {
        TypeLookahead::new(&self.tokens, self.pos + 1).match_cast()
    }

    // primary -> literal | '(' expression ')' | name [args] | 'this' | 'super' | creation
    //          | primitive_type ('[' ']')* '.' 'class' | 'void' '.' 'class'
    // where '.' follows 'super'
    fn primary(&mut self) -> CompileResult<ExprId> {
        let token = self.bump();
        let anchor = token.anchor();
        let expr = match token.kind {
            TokenKind::IntLit(v) => self.expr(ExprKind::IntLit(v), anchor),
            TokenKind::LongLit(v) => self.expr(ExprKind::LongLit(v), anchor),
            TokenKind::IntMinMag => {
                return Err(Diagnostic::lexical(token.span, "integer number too large"));
            }
            TokenKind::LongMinMag => {
                return Err(Diagnostic::lexical(token.span, "long number too large"));
            }
            TokenKind::FloatLit(v) => self.expr(ExprKind::FloatLit(v), anchor),
            TokenKind::DoubleLit(v) => self.expr(ExprKind::DoubleLit(v), anchor),
            TokenKind::CharLit(v) => self.expr(ExprKind::CharLit(v), anchor),
            TokenKind::True => self.expr(ExprKind::BoolLit(true), anchor),
            TokenKind::False => self.expr(ExprKind::BoolLit(false), anchor),
            TokenKind::Null => self.expr(ExprKind::NullLit, anchor),
            TokenKind::StringLit(s) => self.expr(ExprKind::StringLit(s), anchor),
            TokenKind::LParen => {
                let inner = self.expression()?;
                self.expect(&TokenKind::RParen)?;
                self.expr(ExprKind::Paren(inner), anchor)
            }
            TokenKind::Switch if matches!(self.peek(), TokenKind::LParen) => {
                return Err(Diagnostic::unsupported_syntax(
                    token.span,
                    "switch expression is unsupported",
                ));
            }
            TokenKind::This => self.expr(ExprKind::This(None), anchor),
            TokenKind::Super if matches!(self.peek(), TokenKind::Dot) => {
                self.expr(ExprKind::Super(None), anchor)
            }
            TokenKind::Ident(name) => {
                self.named_primary(name_of(name, token.span, token.keyword), anchor)?
            }
            TokenKind::New => self.creation(anchor)?,
            TokenKind::Void => {
                let ty = ReturnTypeSyntax::Void(token.span);
                self.class_literal(ty, anchor)?
            }
            other => {
                if let Some(ty) = primitive_type_of(&other)
                    && matches!(self.peek(), TokenKind::Dot | TokenKind::LBracket)
                {
                    let base = TypeBase::Primitive(ty);
                    return self.class_literal_of_type(base, token.span, anchor);
                }
                return Err(Diagnostic::parse(
                    token.span,
                    format!("expected an expression, found {other}"),
                ));
            }
        };
        Ok(expr)
    }

    // named_primary -> name [args]
    // Kept apart from `primary` so other operands do not pay for its frame.
    #[inline(never)]
    fn named_primary(&mut self, name: Name, anchor: Anchor) -> CompileResult<ExprId> {
        if self.previous_keyword() == Some(ContextualKeyword::Yield)
            && matches!(self.peek(), TokenKind::LParen)
        {
            // JLS 25 §3.8, §15.12
            return Err(Diagnostic::parse(
                name.span,
                "a method `yield` can be called only with a qualifier",
            ));
        }
        let target = self.expr(ExprKind::Name(name), anchor);
        self.optional_call(target)
    }

    /// Parse `[index]`, `.name`, and `.name(args)` suffixes, and the rest of the class
    /// literal of a named type, without resolving any component. Sema owns name, target,
    /// and overload resolution. Kept apart from `postfix` so operands without a suffix do
    /// not pay for its frame.
    #[inline(never)]
    fn access_suffixes(&mut self, mut expr: ExprId) -> CompileResult<ExprId> {
        loop {
            let anchor = self.anchor();
            match self.peek() {
                TokenKind::LBracket if matches!(self.peek_kind(1), TokenKind::RBracket) => {
                    expr = self.named_class_literal(expr, anchor)?;
                }
                TokenKind::Dot if matches!(self.peek_kind(1), TokenKind::Class) => {
                    expr = self.named_class_literal(expr, anchor)?;
                }
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.expression()?;
                    self.expect(&TokenKind::RBracket)?;
                    expr = self.expr(ExprKind::Index { array: expr, index }, anchor);
                }
                TokenKind::Dot if self.is_super_at(1, &TokenKind::LParen) => return Ok(expr),
                TokenKind::Dot => {
                    self.bump();
                    if matches!(self.peek(), TokenKind::New) {
                        expr = self.qualified_creation(expr)?;
                        continue;
                    }
                    if matches!(self.peek(), TokenKind::This | TokenKind::Super) {
                        expr = self.qualified_keyword(expr, anchor)?;
                        continue;
                    }
                    let name = self.expect_name()?;
                    let target = self.expr(
                        ExprKind::Select {
                            qualifier: expr,
                            name,
                        },
                        anchor,
                    );
                    expr = self.optional_call(target)?;
                }
                _ => return Ok(expr),
            }
        }
    }

    /// Parse what follows the name of the class or interface in a class literal, which was
    /// parsed as the expression `name`.
    fn named_class_literal(&mut self, name: ExprId, anchor: Anchor) -> CompileResult<ExprId> {
        let Some(name) = self.dotted_name(name) else {
            return Err(Diagnostic::parse(
                self.span(),
                "only the name of a type can precede `[]` or `.class`",
            ));
        };
        check_type_name(&name.name)?;
        let first = name.qualifier.first().unwrap_or(&name.name);
        let span = first.span.join(name.name.span);
        self.class_literal_of_type(
            TypeBase::Class(ClassTypeSyntax {
                outer: Vec::new(),
                name,
                arguments: Vec::new(),
            }),
            span,
            anchor,
        )
    }

    #[inline(never)]
    fn class_literal_of_type(
        &mut self,
        base: TypeBase,
        span: Span,
        anchor: Anchor,
    ) -> CompileResult<ExprId> {
        let mut ty = TypeSyntax {
            base,
            dims: 0,
            span,
        };
        let dims = self.parse_array_dims()?;
        ty.add_dims(dims, self.previous_span());
        self.class_literal(ReturnTypeSyntax::Type(ty), anchor)
    }

    fn class_literal(&mut self, ty: ReturnTypeSyntax, anchor: Anchor) -> CompileResult<ExprId> {
        self.expect(&TokenKind::Dot)?;
        self.expect(&TokenKind::Class)?;
        Ok(self.expr(ExprKind::ClassLiteral(Box::new(ty)), anchor))
    }

    /// Whether `super` and then `next` follow after `skipped` tokens.
    fn is_super_at(&self, skipped: usize, next: &TokenKind) -> bool {
        matches!(self.peek_kind(skipped), TokenKind::Super) && self.peek_kind(skipped + 1) == next
    }

    /// Whether `expr` is a name or primary, to which a `.` after it belongs.
    pub(super) fn is_primary(&self, expr: ExprId) -> bool {
        matches!(
            self.exprs[expr],
            ExprKind::Name(_)
                | ExprKind::Select { .. }
                | ExprKind::Index { .. }
                | ExprKind::Call { .. }
                | ExprKind::NewObject(_)
                | ExprKind::This(_)
                | ExprKind::Paren(_)
                | ExprKind::StringLit(_)
                | ExprKind::ClassLiteral(_)
        )
    }

    /// Parse `this` of `C.this`, or `super` of `I.super.m()`, where `qualifier` is the name.
    #[inline(never)]
    fn qualified_keyword(&mut self, qualifier: ExprId, anchor: Anchor) -> CompileResult<ExprId> {
        if self.is_super_at(0, &TokenKind::ColonColon) {
            return Err(Diagnostic::unsupported_syntax(
                self.span(),
                "qualified `super` is unsupported",
            ));
        }
        let Some(name) = self.dotted_name(qualifier) else {
            return Err(Diagnostic::parse(
                self.span(),
                "only the name of a type can precede `.this` or `.super`",
            ));
        };
        let name = Some(Box::new(name));
        let is_this = matches!(self.peek(), TokenKind::This);
        self.bump();
        if is_this {
            return Ok(self.expr(ExprKind::This(name), anchor));
        }
        if !matches!(self.peek(), TokenKind::Dot) {
            return Err(self.missing(&TokenKind::Dot));
        }
        Ok(self.expr(ExprKind::Super(name), anchor))
    }

    /// Parse `new In(args)` of `qualifier.new In(args)`, and the body if there is one.
    #[inline(never)]
    fn qualified_creation(&mut self, qualifier: ExprId) -> CompileResult<ExprId> {
        if matches!(self.exprs[qualifier], ExprKind::Super(_)) {
            return Err(Diagnostic::parse(
                self.span(),
                "`super` cannot precede `.new`",
            ));
        }
        let anchor = self.anchor();
        self.bump();
        self.refuse_annotation()?;
        let name = self.expect_name()?;
        check_type_name(&name)?;
        let arguments = self.created_arguments(name.span)?;
        let class = ClassTypeSyntax {
            outer: Vec::new(),
            name: QualifiedName {
                qualifier: Vec::new(),
                name,
            },
            arguments,
        };
        self.new_object(Some(qualifier), class, anchor)
    }

    /// Parse the arguments of an object creation expression, and the body if there is one.
    fn new_object(
        &mut self,
        qualifier: Option<ExprId>,
        class: ClassTypeSyntax,
        anchor: Anchor,
    ) -> CompileResult<ExprId> {
        let args = self.arguments()?;
        let body = match self.peek() {
            TokenKind::LBrace if !class.arguments.is_empty() => {
                return Err(Diagnostic::unsupported_syntax(
                    class.span(),
                    "an anonymous class whose supertype has type arguments is unsupported",
                ));
            }
            TokenKind::LBrace => Some(self.anonymous_class(&class, qualifier.is_some())?),
            _ => None,
        };
        let new_object = Box::new(NewObjectExpr {
            qualifier,
            class,
            args,
            body,
        });
        Ok(self.expr(ExprKind::NewObject(new_object), anchor))
    }

    /// `expr` as a name of one or more identifiers, or `None` if it is something else.
    fn dotted_name(&self, mut expr: ExprId) -> Option<QualifiedName> {
        let mut names = Vec::new();
        let first = loop {
            match &self.exprs[expr] {
                ExprKind::Name(name) => break name,
                ExprKind::Select { qualifier, name } => {
                    names.push(name.clone());
                    expr = *qualifier;
                }
                _ => return None,
            }
        };
        names.push(first.clone());
        names.reverse();
        let name = names.pop()?;
        Some(QualifiedName {
            qualifier: names,
            name,
        })
    }

    /// Wrap `target` in a call if an argument list follows.
    fn optional_call(&mut self, target: ExprId) -> CompileResult<ExprId> {
        if !matches!(self.peek(), TokenKind::LParen) {
            return Ok(target);
        }
        let anchor = self.anchor();
        let args = self.arguments()?;
        Ok(self.expr(ExprKind::Call { target, args }, anchor))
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

    // creation -> 'new' created_type arguments [class_body] | array_creation
    // array_creation -> 'new' created_type
    //     ( ('[' expression ']')+ ('[' ']')* | ('[' ']')+ array_initializer )
    // Kept apart from `primary` so other operands do not pay for its frame.
    #[inline(never)]
    fn creation(&mut self, anchor: Anchor) -> CompileResult<ExprId> {
        let start = self.span();
        let base = self.created_type()?;
        let base_span = start.join(self.previous_span());
        let base = match base {
            TypeBase::Class(class) if matches!(self.peek(), TokenKind::LParen) => {
                if let Some(outer) = class.outer.first() {
                    return Err(Diagnostic::parse(
                        outer.name.span(),
                        "only the last name of a created class can have type arguments",
                    ));
                }
                return self.new_object(None, class, anchor);
            }
            base => base,
        };
        self.refuse_annotated_brackets()?;
        if !matches!(self.peek(), TokenKind::LBracket) {
            return Err(self.missing(&TokenKind::LBracket));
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
            anchor,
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
    /// An operator between two expressions.
    Value(ValueOp),
    InstanceOf,
}

#[derive(Clone, Copy)]
enum ValueOp {
    Binary(BinOp),
    Compare(CmpOp),
    Logical(LogOp),
}

impl ValueOp {
    fn apply(self, left: ExprId, right: ExprId) -> ExprKind {
        match self {
            ValueOp::Binary(op) => ExprKind::Binary { op, left, right },
            ValueOp::Compare(op) => ExprKind::Compare { op, left, right },
            ValueOp::Logical(op) => ExprKind::Logical { op, left, right },
        }
    }
}

fn infix_binding_power(kind: &TokenKind) -> Option<(InfixOp, u8, u8)> {
    let (op, precedence) = match kind {
        TokenKind::PipePipe => (ValueOp::Logical(LogOp::Or), 1),
        TokenKind::AmpAmp => (ValueOp::Logical(LogOp::And), 2),
        TokenKind::Pipe => (ValueOp::Binary(BinOp::Or), 3),
        TokenKind::Caret => (ValueOp::Binary(BinOp::Xor), 4),
        TokenKind::Amp => (ValueOp::Binary(BinOp::And), 5),
        TokenKind::EqEq => (ValueOp::Compare(CmpOp::Eq), 6),
        TokenKind::NotEq => (ValueOp::Compare(CmpOp::Ne), 6),
        TokenKind::Lt => (ValueOp::Compare(CmpOp::Lt), 7),
        TokenKind::Le => (ValueOp::Compare(CmpOp::Le), 7),
        TokenKind::Gt => (ValueOp::Compare(CmpOp::Gt), 7),
        TokenKind::Ge => (ValueOp::Compare(CmpOp::Ge), 7),
        TokenKind::Shl => (ValueOp::Binary(BinOp::Shl), 8),
        TokenKind::Shr => (ValueOp::Binary(BinOp::Shr), 8),
        TokenKind::UShr => (ValueOp::Binary(BinOp::UShr), 8),
        TokenKind::Plus => (ValueOp::Binary(BinOp::Add), 9),
        TokenKind::Minus => (ValueOp::Binary(BinOp::Sub), 9),
        TokenKind::Star => (ValueOp::Binary(BinOp::Mul), 10),
        TokenKind::Slash => (ValueOp::Binary(BinOp::Div), 10),
        TokenKind::Percent => (ValueOp::Binary(BinOp::Rem), 10),
        TokenKind::InstanceOf => return Some((InfixOp::InstanceOf, 7, 8)),
        _ => return None,
    };
    Some((InfixOp::Value(op), precedence, precedence + 1))
}
