use crate::ast::{
    ArrayElement, BinOp, ClassId, ClassTable, ClassType, CmpOp, ExprArena, ExprId, ExprKind, LogOp,
    Name, NewArrayExpr, NewArrayKind, NewObjectExpr, PrimitiveType, QualifiedName,
    ReturnTypeSyntax, Type, TypeSyntax, UnaryOp, Visibility,
};
use std::fmt;

use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, Access, ClassFileRecord, JAVA_LANG_CLASS,
    JAVA_LANG_OBJECT, JAVA_LANG_THROWABLE, JvmMethod, LibraryError, Member, MethodRecord,
    NamedMethods, Origin, Selection, Supertype, is_inherited, is_supertype,
};
use crate::span::Span;

use super::super::accessor::FieldUse;
use super::super::constants::{
    BooleanFlow, CompileConstant, ConcatFact, ConstantFact, PrimitiveConstant, eval_boolean_flow,
    eval_constant,
};
use super::super::library_member::{
    erased_parameters, is_abstract, is_permitted, is_signature_polymorphic, parameter_types,
    result_type,
};
use super::super::member::{Denied, Found, FoundMethod, undecided_methods};
use super::super::overriding::invocation;
use super::super::subtyping::{
    Support, conditional_reference_type, is_castable, is_interface, is_loosely_applicable,
    is_perhaps_raw, is_reference_subtype, is_strict_applicable, is_subtype, reference_comparison,
    unboxed_type,
};
use super::super::{
    Arguments, BinaryExpressionFacts, BoxConversion, CONSTRUCTOR_NAME, CallReceiver, ClassUse,
    CompoundAssignmentFacts, ConditionalFacts, ConditionalKind, ConstructorId, Conversion,
    DirectAttribution, EnclosingInstance, ExprFacts, FieldAccess, MethodHeader, ResolvedCall,
    ResolvedInvocation, ResolvedVar, SourceType, TypeArguments, ValueConversion, binary_promote,
    conditional_numeric_type, erasures, is_implicit_constant_narrowing, is_integral, is_numeric,
    primitive_widens_to, resolve_type, select_chain_root, unary_promote,
};
use super::{
    ActiveTarget, BoolFlowState, ConstructorCaller, DaDuState, MethodAnalyzer, NamedVariable,
    OuterTarget, intersect, object_takes_no_arguments, unknown_symbol,
};

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    fn eval_expr_facts(
        &self,
        exprs: &ExprArena,
        expr: ExprId,
        ty: SourceType,
    ) -> (ConstantFact, BooleanFlow) {
        let constant = eval_constant(
            exprs,
            expr,
            ty,
            &|child| self.expr_facts.constant_fact(child),
            &|variable| match self.expr_facts.variables[variable.index()] {
                Some(ResolvedVar::Local(id)) => self.locals[id.0].constant.clone(),
                Some(ResolvedVar::Outer(id)) => {
                    self.expr_facts.captures.variable(id).constant.clone()
                }
                Some(ResolvedVar::Field {
                    id,
                    access: FieldAccess::Direct | FieldAccess::Enclosing(_),
                    ..
                }) => self.class.fields[id.index()].constant_value().cloned(),
                Some(ResolvedVar::LibraryField {
                    id,
                    access: FieldAccess::Direct | FieldAccess::Enclosing(_),
                }) => self.expr_facts.library_field(id).constant.clone(),
                // JLS 25 §15.29 admits only simple names and `TypeName.Identifier`.
                Some(
                    ResolvedVar::Field {
                        access:
                            FieldAccess::Expression
                            | FieldAccess::Super
                            | FieldAccess::EnclosingSuper(_),
                        ..
                    }
                    | ResolvedVar::LibraryField {
                        access:
                            FieldAccess::Expression
                            | FieldAccess::Super
                            | FieldAccess::EnclosingSuper(_),
                        ..
                    },
                )
                // No constant variable needs an accessor.
                | Some(ResolvedVar::Accessed(_))
                | None => None,
            },
        );
        let flow = eval_boolean_flow(exprs, expr, ty, constant.primitive(), &|child| {
            self.expr_facts.boolean_flow(child)
        });
        (constant, flow)
    }

    pub(super) fn record_expr_facts(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
        ty: SourceType,
        attribution: DirectAttribution,
    ) -> ConstantFact {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts
            .record_expr(expr, ty, attribution, constant.clone(), flow);
        constant
    }

    fn const_bool_flow(&self, value: bool, after: super::DaDuState) -> BoolFlowState {
        if value {
            BoolFlowState {
                when_true: after,
                when_false: self.vacuous(),
            }
        } else {
            BoolFlowState {
                when_true: self.vacuous(),
                when_false: after,
            }
        }
    }

    pub(super) fn validate_expr_value(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let (ty, _) = self.validate_expr(expr, span, exprs)?;
        Ok(ty)
    }

    /// Record a call whose expression has type `ty`.
    pub(super) fn record_call(
        &mut self,
        expr: ExprId,
        ty: SourceType,
        call: ResolvedCall,
        exprs: &ExprArena,
    ) {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts.record_call(expr, ty, call, constant, flow);
    }

    fn resolve_target(
        &mut self,
        target: ExprId,
        span: Span,
        exprs: &ExprArena,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        let inner = exprs.unwrap_parens(target);
        match &exprs[inner] {
            ExprKind::Name(name) => {
                if let Some(local) = self.lookup_local(&name.text) {
                    self.expr_facts
                        .record_variable(inner, ResolvedVar::Local(local.id));
                    return Ok(ActiveTarget::Local(local));
                }
                match self.resolve_outer_name(inner, name, usage)? {
                    OuterTarget::Field(target) => Ok(target),
                    OuterTarget::Variable(..) => {
                        let message = format!(
                            "cannot assign a value to local `{}` in a class in its scope",
                            name.text
                        );
                        Err(Diagnostic::semantic(name.span, message).into())
                    }
                }
            }
            ExprKind::Select { qualifier, name } => {
                self.resolve_select_target(inner, *qualifier, name, span, exprs, usage)
            }
            ExprKind::Index { array, index } => {
                let array_ty = self.validate_expr_value(*array, span, exprs)?;
                let element = self.apply_index(inner, array_ty, *index, span, exprs)?;
                Ok(ActiveTarget::ArrayElement(element))
            }
            _ => Err(Diagnostic::semantic(span, "left-hand side must be a variable").into()),
        }
    }

    fn resolve_select_target(
        &mut self,
        expr: ExprId,
        qualifier: ExprId,
        name: &Name,
        span: Span,
        exprs: &ExprArena,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        if let Some((class, part)) = self.resolve_qualifier_class(qualifier, exprs)?
            && part == qualifier
        {
            let access = FieldAccess::Direct;
            let class = ClassUse::named(class);
            return self.resolve_member_field(expr, class, name, access, true, usage);
        }
        if let ExprKind::Super(interface) = &exprs[qualifier] {
            return self.resolve_super_field(expr, interface.as_deref(), name, span, usage);
        }
        let is_this = is_this(exprs, qualifier);
        let early_construction = self.early_construction;
        // The target of a simple assignment may name `this` before the
        // constructor call returns.
        let is_own = is_this || self.names_own_instance(qualifier, exprs)?;
        self.early_construction &= !(is_own && usage == FieldUse::Assign);
        let receiver = self.validate_expr_value(qualifier, span, exprs);
        self.early_construction = early_construction;
        let receiver = receiver?;
        self.require_accessible_type(receiver, name)?;
        if let SourceType::Class(class, arguments) = receiver {
            let class = ClassUse { class, arguments };
            let access = FieldAccess::Expression;
            let target = self.resolve_member_field(expr, class, name, access, !is_this, usage)?;
            if is_own
                && self.early_construction
                && let Some(NamedVariable::Field(_, field)) = self.class.variable_in_scope(name)?
            {
                self.check_early_assignment(field, name)?;
            }
            return Ok(target);
        }
        let message = if receiver.is_array() && name.text == "length" {
            "cannot assign a value to final variable `length`".to_owned()
        } else {
            format!("cannot assign to member `{}`", name.text)
        };
        Err(Diagnostic::semantic(name.span, message).into())
    }

    /// The class that the start of the dotted name `chain` names, and the expression that
    /// is this start, or `None` if `chain` is no name or starts with a variable (JLS 25
    /// §6.5.2).
    fn resolve_qualifier_class(
        &self,
        chain: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<(ClassType, ExprId)>> {
        match select_chain_root(exprs, chain) {
            Some(root) if !self.is_variable_in_scope(root)? => {
                self.scope.resolve_qualifier(exprs, chain).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Check that members of a value of type `ty` can be used (JLS 25 §6.6.1).
    pub(super) fn require_accessible_type(&self, ty: SourceType, name: &Name) -> SemaResult<()> {
        if self.class.is_accessible_type(ty)? {
            return Ok(());
        }
        Err(Diagnostic::semantic(
            name.span,
            format!(
                "cannot select `{}` from a value of type `{}`, which is not public in its package",
                name.text,
                ty.source_name(self.class.classes)
            ),
        )
        .into())
    }

    /// Resolve `name` in `expr` as a field of `class`, which `access` selects.
    /// `is_qualified` tells whether anything but `this` qualifies the name.
    fn resolve_member_field(
        &mut self,
        expr: ExprId,
        searched: ClassUse,
        name: &Name,
        access: FieldAccess,
        is_qualified: bool,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        let class = searched.class;
        let permission = self.field_permission(class, access)?;
        let field = self.class.all.find_field(searched, name, permission)?;
        let field = field.ok_or_else(|| unknown_symbol(name))?;
        if access == FieldAccess::Direct && !self.class.all.is_static(field) {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "non-static field `{}` cannot be referenced through the class name",
                    name.text
                ),
            )
            .into());
        }
        let host = self.field_host(class, field, name, access, permission)?;
        let target = self.record_field(expr, field, class, access, name, is_qualified)?;
        if let Some(host) = host {
            self.use_field_accessors(host, expr, usage)?;
        }
        Ok(target)
    }

    /// Resolve `name` in `expr`, which is `super.name` or `qualifier.super.name`, as a field of
    /// the superclass.
    fn resolve_super_field(
        &mut self,
        expr: ExprId,
        qualifier: Option<&QualifiedName>,
        name: &Name,
        span: Span,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        let object = match qualifier.map(|it| self.resolve_super(it)).transpose()? {
            None => self.class.this_class(),
            Some(QualifiedSuper::Class(class)) => class,
            Some(QualifiedSuper::Interface(_)) => {
                let message = "a field of an interface cannot be selected through `super`";
                return Err(Diagnostic::semantic(name.span, message).into());
            }
        };
        let (class, access) = if object == self.class.this_class() {
            (self.require_super(span)?, FieldAccess::Super)
        } else {
            let superclass = self.class.classes.superclass(object);
            (superclass, FieldAccess::EnclosingSuper(object))
        };
        self.resolve_member_field(expr, ClassUse::named(class), name, access, true, usage)
    }

    /// What `name` denotes in `name.super`: a class around the code, of which it has an instance,
    /// or a direct superinterface (JLS 25 §15.11.2, §15.12.1).
    #[inline(never)]
    fn resolve_super(&mut self, name: &QualifiedName) -> SemaResult<QualifiedSuper> {
        let span = name.span();
        let class = self.scope.resolve_class(name, span)?;
        let classes = self.class.classes;
        let refuse = |problem: &str| {
            let message = format!("`{}` {problem}", name.name.text);
            Err(Diagnostic::semantic(span, message).into())
        };
        let this_class = ClassType::Source(self.class.this_class());
        if !is_interface(classes, class) {
            let mut enclosing = self.scope.enclosing_classes();
            let Some(object) = enclosing.find(|&it| ClassType::Source(it) == class) else {
                return refuse("is neither a superinterface nor a class around the code");
            };
            if !self.has_instance(object) {
                let problem = self.why_unreachable(object);
                return refuse(&format!("has no instance for `super` {problem}"));
            }
            // Also a static member or a constant makes the class keep the instance, as with
            // `C.this`.
            self.use_instance(object);
            return Ok(QualifiedSuper::Class(object));
        }
        let types = classes.supertypes(this_class)?;
        let direct = &types[0].parents;
        let Some(interface) = position_of(classes, types, class)?.filter(|it| direct.contains(it))
        else {
            return refuse("is not a direct superinterface");
        };
        if direct.iter().any(|&it| is_supertype(types, interface, it)) {
            return refuse("is also a superinterface of another direct supertype");
        }
        Ok(QualifiedSuper::Interface(class))
    }

    /// Check that a call through `interface.super` can select `chosen` (JLS 25 §15.12.3).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn check_super_interface_call(
        &self,
        interface: ClassType,
        name: &Name,
        chosen: &Chosen<'_>,
    ) -> SemaResult<()> {
        let callee = Callee {
            kind: "method",
            name,
        };
        if chosen.method.is_static() {
            let message = format!("a call of the static {callee} through `super` is unsupported");
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        if chosen.is_abstract() {
            return Err(abstract_super_call(callee).into());
        }
        // No other supertype can override it.
        if chosen.method.is_private() {
            return Ok(());
        }
        let Some(descriptor) = chosen.method.descriptor() else {
            // An interface has the public methods of `Object` as abstract ones (§9.2).
            return Err(abstract_super_call(callee).into());
        };
        let classes = self.class.classes;
        let types = classes.supertypes(ClassType::Source(self.class.this_class()))?;
        let position = position_of(classes, types, interface)?;
        let position = position.expect("the interface is a direct supertype");
        let member = types.iter().enumerate().find_map(|(owner, ty)| {
            let mut methods = ty.record.methods.iter().enumerate();
            let (position, method) = methods.find(|(_, it)| {
                it.name == name.text
                    && it.descriptor == descriptor
                    && self.is_method(&chosen.method, &ty.record, it)
            })?;
            Some(Member {
                owner,
                position,
                method,
            })
        });
        let member = member.expect("the interface has the chosen method");
        let named = NamedMethods::new(types, &name.text);
        for &direct in types[0].parents.iter().filter(|it| **it != position) {
            match named.is_replaced_in(direct, &member) {
                Some(false) => {}
                Some(true) => {
                    let message = format!("another direct supertype overrides {callee}");
                    return Err(Diagnostic::semantic(name.span, message).into());
                }
                None => return Err(undecided_methods(&name.text, name.span)),
            }
        }
        Ok(())
    }

    /// Check that `super` is where `this` is an initialized object.
    fn require_initialized_this(&self, span: Span) -> SemaResult<()> {
        let problem = if !self.has_this {
            "from a static context"
        } else if self.early_construction {
            "before the constructor call returns"
        } else {
            return Ok(());
        };
        let message = format!("`super` cannot be referenced {problem}");
        Err(Diagnostic::semantic(span, message).into())
    }

    /// The superclass, for `super` where it needs an initialized object (JLS 25 §15.11.2,
    /// §15.12.3).
    fn require_super(&self, span: Span) -> SemaResult<ClassType> {
        let class = self.class.this_class();
        if self.class.classes.is_interface(class) {
            let message = "`super` needs the name of a superinterface in an interface";
            return Err(Diagnostic::semantic(span, message).into());
        }
        self.require_initialized_this(span)?;
        Ok(self.class.classes.superclass(class))
    }

    pub(super) fn validate_expr(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        match &exprs[expr] {
            ExprKind::IntLit(_)
            | ExprKind::LongLit(_)
            | ExprKind::FloatLit(_)
            | ExprKind::DoubleLit(_)
            | ExprKind::NullLit
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_) => {
                let ty = match &exprs[expr] {
                    ExprKind::IntLit(_) => PrimitiveType::Int.into(),
                    ExprKind::LongLit(_) => PrimitiveType::Long.into(),
                    ExprKind::FloatLit(_) => PrimitiveType::Float.into(),
                    ExprKind::DoubleLit(_) => PrimitiveType::Double.into(),
                    ExprKind::NullLit => SourceType::Null,
                    ExprKind::CharLit(_) => PrimitiveType::Char.into(),
                    ExprKind::StringLit(_) => SourceType::string(),
                    _ => unreachable!(),
                };
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::BoolLit(value) => {
                let ty: SourceType = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                let bool_state = self.const_bool_flow(*value, self.flow.clone());
                Ok((ty, Some(bool_state)))
            }
            ExprKind::ClassLiteral(ty) => {
                let ty = self.validate_class_literal(expr, ty, exprs)?;
                Ok((ty, None))
            }
            ExprKind::Name(name) => {
                let ty = self.read_name(expr, name)?;
                let constant = self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok(self.finish_leaf_expr(ty, constant))
            }
            ExprKind::This(Some(name)) => {
                let ty = self.validate_qualified_this(name)?;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::This(None) => {
                if !self.has_this {
                    return Err(Diagnostic::semantic(
                        span,
                        "`this` cannot be referenced from a static context",
                    )
                    .into());
                }
                if self.early_construction {
                    return Err(Diagnostic::semantic(
                        span,
                        "`this` cannot be referenced before the constructor call returns",
                    )
                    .into());
                }
                let ty = self.this_type();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::Super(_) => unreachable!("`super` is only a qualifier"),
            ExprKind::Select { .. } | ExprKind::Index { .. } => {
                self.validate_postfix_chain(expr, span, exprs)
            }
            ExprKind::NewObject(new_object) => {
                let ty = self.validate_new_object(expr, new_object, span, exprs)?;
                Ok((ty, None))
            }
            ExprKind::NewArray(new_array) => {
                let ty = self.validate_new_array(expr, new_array, span, exprs)?;
                Ok((ty, None))
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => self.validate_not(expr, *inner, span, exprs),
            ExprKind::Unary { op, expr: inner } => {
                self.validate_unary_non_not(expr, *op, *inner, span, exprs)
            }
            ExprKind::Paren(inner) => {
                let (ty, inner_bool) = self.validate_expr(*inner, span, exprs)?;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                if !ty.is_boolean() {
                    return Ok((ty, None));
                }
                Ok((ty, inner_bool))
            }
            ExprKind::Cast { ty, expr: inner } => {
                let target = (*ty).into();
                let operand = self.validate_cast_operand(*inner, target, span, exprs)?;
                let source = self.unboxed_for_cast(*inner, operand, *ty, span)?;
                if !((is_numeric(source) && is_numeric(target))
                    || (source.is_boolean() && target.is_boolean()))
                {
                    return Err(Diagnostic::semantic(span, "invalid primitive cast").into());
                }
                let attribution = DirectAttribution::Operand(Conversion::new(
                    source.primitive(),
                    target.primitive(),
                ));
                let constant = self.record_expr_facts(expr, exprs, target, attribution);
                Ok(self.finish_leaf_expr(target, constant))
            }
            ExprKind::ReferenceCast { ty, expr: inner } => {
                let ty = self.validate_reference_cast(expr, ty, *inner, span, exprs)?;
                Ok((ty, None))
            }
            ExprKind::InstanceOf { expr: inner, ty } => {
                let attribution = self.validate_instance_of(ty, *inner, span, exprs)?;
                let ty: SourceType = PrimitiveType::Boolean.into();
                let constant = self.record_expr_facts(expr, exprs, ty, attribution);
                Ok(self.finish_leaf_expr(ty, constant))
            }
            ExprKind::Binary { .. } => self.validate_binary_chain(expr, span, exprs),
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, span, exprs)?;
                let right_ty = self.validate_expr_value(*right, span, exprs)?;
                let is_reference = matches!(op, CmpOp::Eq | CmpOp::Ne)
                    && left_ty.is_reference_or_null()
                    && right_ty.is_reference_or_null();
                let attribution = if is_reference {
                    self.validate_reference_equality(left_ty, right_ty, span)?
                } else {
                    let left_ty = self.unboxed(*left, left_ty);
                    let right_ty = self.unboxed(*right, right_ty);
                    self.validate_compare(*op, left_ty, right_ty, span)?
                };
                let ty: SourceType = PrimitiveType::Boolean.into();
                let constant = self.record_expr_facts(expr, exprs, ty, attribution);
                Ok(self.finish_leaf_expr(ty, constant))
            }
            ExprKind::Logical { .. } => self.validate_logical(expr, span, exprs),
            ExprKind::Conditional { .. } => self.validate_conditional(expr, span, exprs),
            ExprKind::Assign { .. } => self.validate_assign(expr, span, exprs),
            ExprKind::CompoundAssign { .. } => self.validate_compound_assign(expr, span, exprs),
            ExprKind::Update { target, .. } => self.validate_update(expr, *target, span, exprs),
            ExprKind::Call { target, args } => {
                let result = match self.cast_operand {
                    Some((operand, target)) if operand == expr => ResultUse::Cast(target),
                    _ => ResultUse::Value,
                };
                let return_type = self.validate_call(expr, *target, args, span, exprs, result)?;
                if return_type.is_void() {
                    return Err(Diagnostic::semantic(
                        span,
                        "void expression cannot be used as a value",
                    )
                    .into());
                }
                let constant = self.expr_facts.constant_fact(expr).clone();
                Ok(self.finish_leaf_expr(return_type, constant))
            }
        }
    }

    /// Validate a class literal (JLS 25 §15.8.2). Its type is `Class` with an argument.
    #[inline(never)]
    fn validate_class_literal(
        &mut self,
        expr: ExprId,
        ty: &ReturnTypeSyntax,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let named = match ty {
            ReturnTypeSyntax::Void(_) => SourceType::Void,
            ReturnTypeSyntax::Type(ty) => resolve_type(&ty.base, ty.dims, ty.span, self.scope)?,
        };
        let class = self.class.classes.class_type(JAVA_LANG_CLASS)?;
        let class = SourceType::Class(class, TypeArguments::Unknown);
        self.record_expr_facts(
            expr,
            exprs,
            class,
            DirectAttribution::ClassLiteral(named.erasure()),
        );
        Ok(class)
    }

    fn validate_cast_operand(
        &mut self,
        operand: ExprId,
        target: SourceType,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        self.cast_operand = Some((exprs.unwrap_parens(operand), target));
        self.validate_expr_value(operand, span, exprs)
    }

    /// Validate a cast to a class, interface, or array type (JLS 25 §15.16).
    #[inline(never)]
    fn validate_reference_cast(
        &mut self,
        expr: ExprId,
        ty: &TypeSyntax,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let target = resolve_type(&ty.base, ty.dims, ty.span, self.scope)?;
        let source = self.validate_cast_operand(inner, target, span, exprs)?;
        let source = match source {
            SourceType::Primitive(primitive) => {
                let boxed = SourceType::class(self.wrapper(primitive)?);
                if !is_reference_subtype(self.class.classes, boxed, target)? {
                    return Err(self.incompatible(source, target, span).into());
                }
                self.box_value(inner, primitive, primitive)?
            }
            _ => source,
        };
        self.require_castable(source, target, span)?;
        // The verifier gives `null` no class, so its cast is kept.
        let is_checked = source == SourceType::Null
            || !is_reference_subtype(self.class.classes, source, target)?;
        let attribution = if is_checked {
            DirectAttribution::CheckCast
        } else {
            DirectAttribution::Leaf
        };
        self.record_expr_facts(expr, exprs, target, attribution);
        Ok(target)
    }

    /// Validate `inner instanceof ty` (JLS 25 §15.20.2).
    #[inline(never)]
    fn validate_instance_of(
        &mut self,
        ty: &TypeSyntax,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<DirectAttribution> {
        let source = self.validate_expr_value(inner, span, exprs)?;
        let target = resolve_type(&ty.base, ty.dims, ty.span, self.scope)?;
        self.require_castable(source, target, span)?;
        Ok(DirectAttribution::InstanceOf(target.erasure()))
    }

    fn require_castable(
        &self,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        if source.is_reference_or_null() && is_castable(classes, source, target)? {
            return Ok(());
        }
        Err(self.incompatible(source, target, span).into())
    }

    fn incompatible(&self, source: SourceType, target: SourceType, span: Span) -> Diagnostic {
        let classes = self.class.classes;
        let message = format!(
            "incompatible types: `{}` cannot be converted to `{}`",
            source.source_name(classes),
            target.source_name(classes)
        );
        Diagnostic::semantic(span, message)
    }

    fn wrapper(&self, primitive: PrimitiveType) -> Result<ClassType, LibraryError> {
        self.class.classes.class_type(primitive.wrapper_name())
    }

    /// Convert `expr`, of the type `source`, to `primitive`, and box it (JLS 25 §5.1.7).
    /// Returns the wrapper class.
    fn box_value(
        &mut self,
        expr: ExprId,
        source: PrimitiveType,
        primitive: PrimitiveType,
    ) -> Result<SourceType, LibraryError> {
        let wrapper = self.wrapper(primitive)?;
        let value = Conversion::new(source, primitive);
        let conversion = BoxConversion::Boxing { value, wrapper };
        self.expr_facts.record_box_conversion(expr, conversion);
        Ok(SourceType::class(wrapper))
    }

    /// Unbox `expr` if its type `ty` is a wrapper class (JLS 25 §5.1.8). Returns the type of
    /// the converted value.
    pub(super) fn unboxed(&mut self, expr: ExprId, ty: SourceType) -> SourceType {
        let (SourceType::Class(wrapper, _), Some(value)) =
            (ty, unboxed_type(self.class.classes, ty))
        else {
            return ty;
        };
        let conversion = BoxConversion::Unboxing {
            wrapper,
            value,
            is_checked: false,
        };
        self.expr_facts.record_box_conversion(expr, conversion);
        value.into()
    }

    /// Validate an operand of which the context needs a primitive value.
    fn validate_operand(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let ty = self.validate_expr_value(expr, span, exprs)?;
        Ok(self.unboxed(expr, ty))
    }

    /// Unbox the operand of a cast to `target` (JLS 25 §5.5). Only a wrapper class permits a
    /// widening conversion after that. Returns the type of the converted value.
    fn unboxed_for_cast(
        &mut self,
        operand: ExprId,
        source: SourceType,
        target: PrimitiveType,
        span: Span,
    ) -> SemaResult<SourceType> {
        if source.as_primitive().is_some() {
            return Ok(source);
        }
        if let Some(value) = unboxed_type(self.class.classes, source) {
            if !primitive_widens_to(value, target) {
                return Err(self.incompatible(source, target.into(), span).into());
            }
            return Ok(self.unboxed(operand, source));
        }
        let wrapper = self.wrapper(target)?;
        if source == SourceType::Null
            || !is_castable(self.class.classes, source, SourceType::class(wrapper))?
        {
            return Err(self.incompatible(source, target.into(), span).into());
        }
        let conversion = BoxConversion::Unboxing {
            wrapper,
            value: target,
            is_checked: true,
        };
        self.expr_facts.record_box_conversion(operand, conversion);
        Ok(target.into())
    }

    /// Validate a condition, which has the type `boolean` or `Boolean`. The latter has one
    /// state of the variables for both results (JLS 25 §16.1.10).
    pub(super) fn validate_condition(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        context: &str,
    ) -> SemaResult<BoolFlowState> {
        let (ty, state) = self.validate_expr(expr, span, exprs)?;
        if !self.unboxed(expr, ty).is_boolean() {
            let message = format!("{context} requires boolean operands");
            return Err(Diagnostic::semantic(span, message).into());
        }
        Ok(state.unwrap_or_else(|| BoolFlowState {
            when_true: self.flow.clone(),
            when_false: self.flow.clone(),
        }))
    }

    /// Validate a value in an assignment context with the type `target` (JLS 25 §5.2).
    pub(super) fn validate_assigned(
        &mut self,
        expr: ExprId,
        target: SourceType,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ValueConversion> {
        let context = PolyContext::Assignment(target);
        self.poly_expr = Some((exprs.unwrap_parens(expr), context));
        let source = self.validate_expr_value(expr, span, exprs)?;
        self.convert_assigned(target, source, expr, span)
    }

    /// Validate an argument of a call.
    pub(super) fn validate_argument(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        self.poly_expr = Some((exprs.unwrap_parens(expr), PolyContext::Argument));
        self.validate_expr_value(expr, span, exprs)
    }

    /// Validate consecutive member selections and array accesses iteratively, so
    /// chain length never adds native recursion.
    fn validate_postfix_chain(
        &mut self,
        root: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let mut steps = Vec::new();
        let mut base = root;
        while let ExprKind::Select {
            qualifier: inner, ..
        }
        | ExprKind::Index { array: inner, .. } = &exprs[base]
        {
            steps.push(base);
            base = *inner;
        }

        // The last selection of the dotted name at the start is that of a field.
        let selections = steps.iter().rev().map_while(|&step| match &exprs[step] {
            ExprKind::Select { qualifier, .. } => Some(*qualifier),
            _ => None,
        });
        let class = match selections.last() {
            Some(qualifier) => self.resolve_qualifier_class(qualifier, exprs)?,
            None => None,
        };
        let mut ty = if class.is_some() || matches!(exprs[base], ExprKind::Super(_)) {
            if let Some((_, part)) = class {
                while base != part {
                    base = steps.pop().expect("the class name is a part of the chain");
                }
            }
            let step = steps.pop().expect("a field is selected from the class");
            let ExprKind::Select { name, .. } = &exprs[step] else {
                unreachable!("a name or `super` is followed by a selection")
            };
            let target = match (class, &exprs[base]) {
                (Some((class, _)), _) => self.resolve_member_field(
                    step,
                    ClassUse::named(class),
                    name,
                    FieldAccess::Direct,
                    true,
                    FieldUse::Read,
                )?,
                (None, ExprKind::Super(interface)) => self.resolve_super_field(
                    step,
                    interface.as_deref(),
                    name,
                    span,
                    FieldUse::Read,
                )?,
                (None, _) => unreachable!("only `super` is no value"),
            };
            let ty = self.target_type(target);
            self.record_expr_facts(step, exprs, ty, DirectAttribution::Leaf);
            ty
        } else {
            self.validate_expr_value(base, span, exprs)?
        };
        for &step in steps.iter().rev() {
            if let ExprKind::Select { name, .. } = &exprs[step] {
                self.require_accessible_type(ty, name)?;
            }
            ty = match (&exprs[step], ty) {
                (ExprKind::Select { qualifier, name }, SourceType::Class(class, arguments)) => {
                    let class = ClassUse { class, arguments };
                    let is_this = is_this(exprs, *qualifier);
                    let access = FieldAccess::Expression;
                    let usage = FieldUse::Read;
                    let target =
                        self.resolve_member_field(step, class, name, access, !is_this, usage)?;
                    self.require_target_assigned(target, name.span)?;
                    let field_ty = self.target_type(target);
                    self.record_expr_facts(step, exprs, field_ty, DirectAttribution::Leaf);
                    field_ty
                }
                (ExprKind::Select { name, .. }, _) => {
                    if !ty.is_array() || name.text != "length" {
                        return Err(Diagnostic::semantic(
                            name.span,
                            format!("cannot access member `{}`", name.text),
                        )
                        .into());
                    }
                    let length = PrimitiveType::Int.into();
                    self.record_expr_facts(step, exprs, length, DirectAttribution::ArrayLength);
                    length
                }
                (ExprKind::Index { index, .. }, _) => {
                    self.apply_index(step, ty, *index, span, exprs)?
                }
                _ => unreachable!("chain steps are selections and array accesses"),
            };
        }

        let constant = self.expr_facts.constant_fact(root).clone();
        Ok(self.finish_leaf_expr(ty, constant))
    }

    /// Validate `index` against an already attributed array and record the type
    /// of the array access `expr`.
    fn apply_index(
        &mut self,
        expr: ExprId,
        array_ty: SourceType,
        index: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let Some(array) = array_ty.as_array() else {
            return Err(Diagnostic::semantic(span, "array required for indexing").into());
        };
        let index_ty = self.validate_operand(index, span, exprs)?;
        self.require_int_promotable(index_ty, span, "array index")?;
        let component = array.component_type();
        self.record_expr_facts(expr, exprs, component, DirectAttribution::Leaf);
        Ok(component)
    }

    fn validate_new_array(
        &mut self,
        expr: ExprId,
        new_array: &NewArrayExpr,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let dims = match &new_array.kind {
            NewArrayKind::Dims {
                dim_exprs,
                empty_dims,
            } => dim_exprs.len().saturating_add(*empty_dims as usize),
            NewArrayKind::Init { dims, .. } => *dims as usize,
        };
        let ty = resolve_type(&new_array.base, dims, new_array.base_span, self.scope)?;
        match &new_array.kind {
            NewArrayKind::Dims { dim_exprs, .. } => {
                for &dim in dim_exprs {
                    let dim_ty = self.validate_operand(dim, span, exprs)?;
                    self.require_int_promotable(dim_ty, span, "array dimension")?;
                }
            }
            NewArrayKind::Init { init, .. } => self.validate_array_init(*init, ty, exprs)?,
        }
        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
        Ok(ty)
    }

    fn validate_not(
        &mut self,
        expr: ExprId,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let inner_bool = self.validate_condition(inner, span, exprs, "unary `!`")?;
        let ty: SourceType = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Operand(Conversion::new(
            PrimitiveType::Boolean,
            PrimitiveType::Boolean,
        ));
        self.record_expr_facts(expr, exprs, ty, attribution);
        let bool_state = BoolFlowState {
            when_true: inner_bool.when_false,
            when_false: inner_bool.when_true,
        };
        Ok((ty, Some(bool_state)))
    }

    fn validate_unary_non_not(
        &mut self,
        expr: ExprId,
        op: UnaryOp,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let inner_ty = self.validate_operand(inner, span, exprs)?;
        match op {
            UnaryOp::Plus => self.require_numeric(inner_ty, span, "unary `+`")?,
            UnaryOp::Neg => self.require_numeric(inner_ty, span, "unary `-`")?,
            UnaryOp::BitNot => self.require_integral(inner_ty, span, "unary `~`")?,
            UnaryOp::Not => unreachable!("handled above"),
        }
        let promoted: SourceType = unary_promote(inner_ty.primitive()).into();
        let attribution =
            DirectAttribution::Operand(Conversion::new(inner_ty.primitive(), promoted.primitive()));
        self.record_expr_facts(expr, exprs, promoted, attribution);
        Ok((promoted, None))
    }

    /// Validate any binary/parenthesized expression tree iteratively so deep
    /// left- or right-associated `+` chains stay O(1) in Rust call-stack depth
    /// and O(total UTF-16 units) in time and memory while preserving strict
    /// left-to-right attribution order.
    fn validate_binary_chain(
        &mut self,
        root: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        enum Work {
            Eval(ExprId),
            FinishParen(ExprId),
            EvalRight {
                expr: ExprId,
                op: BinOp,
                right: ExprId,
            },
            CombineBinary {
                expr: ExprId,
                op: BinOp,
            },
        }

        fn absorb_pending(
            expr_facts: &mut ExprFacts,
            expr: ExprId,
            pending_attr: Option<DirectAttribution>,
        ) {
            if let Some(attr) = pending_attr {
                expr_facts.record_expr(
                    expr,
                    SourceType::string(),
                    attr,
                    ConstantFact::NonConstant,
                    BooleanFlow::Dynamic,
                );
            }
        }

        fn flush_pending(
            expr_facts: &mut ExprFacts,
            expr: ExprId,
            val: ConcatFact,
            pending_attr: Option<DirectAttribution>,
        ) -> ConstantFact {
            let fact = val.into_fact();
            if let Some(attr) = pending_attr {
                expr_facts.record_expr(
                    expr,
                    SourceType::string(),
                    attr,
                    fact.clone(),
                    BooleanFlow::Dynamic,
                );
            }
            fact
        }

        let mut work = vec![Work::Eval(root)];
        let mut stack: Vec<(ExprId, SourceType, ConcatFact, Option<DirectAttribution>)> =
            Vec::new();

        while let Some(step) = work.pop() {
            match step {
                Work::Eval(expr) => match &exprs[expr] {
                    ExprKind::Paren(inner) => {
                        work.push(Work::FinishParen(expr));
                        work.push(Work::Eval(*inner));
                    }
                    ExprKind::Binary { op, left, right } => {
                        work.push(Work::EvalRight {
                            expr,
                            op: *op,
                            right: *right,
                        });
                        work.push(Work::Eval(*left));
                    }
                    _ => {
                        let ty = self.validate_expr_value(expr, span, exprs)?;
                        let fact = self.expr_facts.constant_fact(expr).clone();
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                },
                Work::FinishParen(expr) => {
                    let (inner_expr, ty, inner_val, inner_attr) =
                        stack.pop().expect("missing parenthesized operand");
                    if inner_attr.is_some() {
                        absorb_pending(self.expr_facts, inner_expr, inner_attr);
                        stack.push((
                            expr,
                            ty,
                            inner_val.fold_paren(),
                            Some(DirectAttribution::Leaf),
                        ));
                    } else {
                        let fact = self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                }
                Work::EvalRight { expr, op, right } => {
                    work.push(Work::CombineBinary { expr, op });
                    work.push(Work::Eval(right));
                }
                Work::CombineBinary { expr, op } => {
                    let (right_expr, right_ty, right_val, right_attr) =
                        stack.pop().expect("missing right binary operand");
                    let (left_expr, left_ty, left_val, left_attr) =
                        stack.pop().expect("missing left binary operand");
                    let is_concat =
                        op == BinOp::Add && (left_ty.is_string() || right_ty.is_string());
                    let (ty, attribution) = if is_concat {
                        (SourceType::string(), DirectAttribution::StringConcat)
                    } else {
                        let left_ty = self.unboxed(left_expr, left_ty);
                        let right_ty = self.unboxed(right_expr, right_ty);
                        self.validate_binary(op, left_ty, right_ty, span)?
                    };
                    if matches!(attribution, DirectAttribution::StringConcat) {
                        if left_val.is_constant_value() && right_val.is_constant_value() {
                            absorb_pending(self.expr_facts, left_expr, left_attr);
                            absorb_pending(self.expr_facts, right_expr, right_attr);
                            stack.push((
                                expr,
                                ty,
                                ConcatFact::combine(left_val, right_val),
                                Some(DirectAttribution::StringConcat),
                            ));
                        } else {
                            let lf = flush_pending(self.expr_facts, left_expr, left_val, left_attr);
                            let rf =
                                flush_pending(self.expr_facts, right_expr, right_val, right_attr);
                            let fact =
                                ConcatFact::combine(ConcatFact::Fact(lf), ConcatFact::Fact(rf))
                                    .into_fact();
                            self.expr_facts.record_expr(
                                expr,
                                ty,
                                DirectAttribution::StringConcat,
                                fact.clone(),
                                BooleanFlow::Dynamic,
                            );
                            stack.push((expr, ty, ConcatFact::Fact(fact), None));
                        }
                    } else {
                        debug_assert!(left_attr.is_none() && right_attr.is_none());
                        let fact = self.record_expr_facts(expr, exprs, ty, attribution);
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                }
            }
        }

        debug_assert_eq!(stack.len(), 1);
        let (root_expr, ty, root_val, root_attr) = stack.pop().expect("missing binary root");
        debug_assert_eq!(root_expr, root);
        let constant = flush_pending(self.expr_facts, root, root_val, root_attr);
        Ok(self.finish_leaf_expr(ty, constant))
    }

    fn validate_logical(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let ExprKind::Logical { op, left, right } = exprs[expr] else {
            unreachable!()
        };
        let left_bool = self.validate_condition(left, span, exprs, "logical operator")?;
        let post_left = self.flow.clone();

        let BoolFlowState {
            when_true: left_wt,
            when_false: left_wf,
        } = left_bool;
        let (right_entry, short_state) = match op {
            LogOp::And => (left_wt, left_wf),
            LogOp::Or => (left_wf, left_wt),
        };
        self.flow = right_entry;
        let is_omitted = self.is_omitted;
        let decided = self.expr_facts.boolean_flow(left).code_free();
        self.is_omitted = is_omitted || decided == Some(op == LogOp::Or);
        let right_bool = self.validate_condition(right, span, exprs, "logical operator")?;
        self.is_omitted = is_omitted;
        let (when_true, when_false) = match op {
            LogOp::And => (
                right_bool.when_true,
                intersect(short_state, &right_bool.when_false),
            ),
            LogOp::Or => (
                intersect(short_state, &right_bool.when_true),
                right_bool.when_false,
            ),
        };

        let ty: SourceType = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Binary(BinaryExpressionFacts {
            left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            promoted_type: PrimitiveType::Boolean,
        });
        let constant = self.record_expr_facts(expr, exprs, ty, attribution);
        let bool_state = self.finalize_bool_flow(
            post_left,
            constant,
            BoolFlowState {
                when_true,
                when_false,
            },
        );
        Ok((ty, Some(bool_state)))
    }

    fn validate_conditional(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } = exprs[expr]
        else {
            unreachable!()
        };
        let context = self.poly_expr.take().filter(|&(it, _)| it == expr);
        let context = context.map(|(_, context)| context);
        let cond_bool = self.validate_condition(cond, span, exprs, "conditional condition")?;
        let post_cond = self.flow.clone();

        let is_omitted = self.is_omitted;
        let taken = self.expr_facts.boolean_flow(cond).code_free();
        self.flow = cond_bool.when_true;
        self.is_omitted = is_omitted || taken == Some(false);
        let arm = |arm: ExprId| context.map(|context| (exprs.unwrap_parens(arm), context));
        self.poly_expr = arm(then_expr);
        let (then_ty, then_bool) = self.validate_expr(then_expr, span, exprs)?;
        let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

        self.is_omitted = is_omitted || taken == Some(true);
        self.poly_expr = arm(else_expr);
        let (else_ty, else_bool) = self.validate_expr(else_expr, span, exprs)?;
        self.is_omitted = is_omitted;
        let else_after = std::mem::replace(&mut self.flow, DaDuState::entry());

        let values = (
            self.primitive_value(then_expr, then_ty, exprs),
            self.primitive_value(else_expr, else_ty, exprs),
        );
        let (then_prim, else_prim) = match values {
            (Some(t), Some(e)) if t.is_numeric() == e.is_numeric() => (t, e),
            _ => {
                self.flow = intersect(then_after, &else_after);
                let arms = [(then_expr, then_ty), (else_expr, else_ty)];
                let ty = self.reference_conditional_type(arms, context, span)?;
                let kind = ConditionalKind::Reference;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::RefConditional(kind));
                return Ok((ty, None));
            }
        };
        if then_ty == else_ty && then_ty.is_reference() {
            self.flow = intersect(then_after, &else_after);
            let attribution = DirectAttribution::RefConditional(ConditionalKind::Unboxable);
            self.record_expr_facts(expr, exprs, then_ty, attribution);
            return Ok((then_ty, None));
        }
        self.unboxed(then_expr, then_ty);
        self.unboxed(else_expr, else_ty);

        if !then_prim.is_numeric() {
            let split = |state: Option<BoolFlowState>, after: DaDuState| {
                state.unwrap_or_else(|| BoolFlowState {
                    when_true: after.clone(),
                    when_false: after,
                })
            };
            let then_bool = split(then_bool, then_after);
            let else_bool = split(else_bool, else_after);
            let when_true = intersect(then_bool.when_true, &else_bool.when_true);
            let when_false = intersect(then_bool.when_false, &else_bool.when_false);
            let ty: SourceType = PrimitiveType::Boolean.into();
            let facts = ConditionalFacts {
                then_conv: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                else_conv: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            };
            let constant =
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Conditional(facts));
            let bool_state = self.finalize_bool_flow(
                post_cond,
                constant,
                BoolFlowState {
                    when_true,
                    when_false,
                },
            );
            return Ok((ty, Some(bool_state)));
        }

        let result_prim = conditional_numeric_type(
            then_prim,
            else_prim,
            self.expr_facts.expr_primitive_constant(then_expr),
            self.expr_facts.expr_primitive_constant(else_expr),
        );
        let ty: SourceType = result_prim.into();
        let facts = ConditionalFacts {
            then_conv: Conversion::new(then_prim, result_prim),
            else_conv: Conversion::new(else_prim, result_prim),
        };
        self.flow = intersect(then_after, &else_after);
        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Conditional(facts));
        Ok((ty, None))
    }

    /// The type of the primitive value of a boolean or numeric expression, which can have a
    /// wrapper class as its type `ty` (JLS 25 §15.25).
    fn primitive_value(
        &self,
        expr: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> Option<PrimitiveType> {
        if let SourceType::Primitive(primitive) = ty {
            return Some(primitive);
        }
        let value = unboxed_type(self.class.classes, ty)?;
        let is_reference = self.expr_facts.is_reference_kind(exprs.unwrap_parens(expr));
        (!is_reference).then_some(value)
    }

    /// The type of a reference conditional expression with these operands (JLS 25 §15.25.3).
    /// Converts the operands to it, except in an argument, whose type is not known yet.
    /// Outside `validate_conditional`, whose stack frame repeats for nested conditionals.
    #[inline(never)]
    fn reference_conditional_type(
        &mut self,
        arms: [(ExprId, SourceType); 2],
        context: Option<PolyContext>,
        span: Span,
    ) -> SemaResult<SourceType> {
        match context {
            Some(PolyContext::Assignment(target)) => {
                for (arm, ty) in arms {
                    self.convert_assigned(target, ty, arm, span)?;
                }
                return Ok(target);
            }
            // The parameter gives the type when the method is known.
            Some(PolyContext::Argument) => return Ok(SourceType::object()),
            None => {}
        }
        let mut types = [SourceType::Null; 2];
        for (boxed, (_, ty)) in types.iter_mut().zip(arms) {
            *boxed = match ty {
                SourceType::Primitive(primitive) => SourceType::class(self.wrapper(primitive)?),
                _ => ty,
            };
        }
        let ty = conditional_reference_type(self.class.classes, types[0], types[1])?;
        let Some(ty) = ty else {
            let message = "a conditional expression over unrelated types is unsupported";
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        };
        for (arm, ty) in arms {
            if let SourceType::Primitive(primitive) = ty {
                self.box_value(arm, primitive, primitive)?;
            }
        }
        Ok(ty)
    }

    fn validate_assign(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let ExprKind::Assign { target, value } = exprs[expr] else {
            unreachable!()
        };
        let var = self.resolve_target(target, span, exprs, FieldUse::Assign)?;
        self.require_target_writable(var, span)?;
        let target_ty = self.target_type(var);
        let conversion = self.validate_assigned(value, target_ty, span, exprs)?;
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_assignment(var, span);
        self.mark_target_assigned(var);
        let constant = self.record_expr_facts(
            expr,
            exprs,
            target_ty,
            DirectAttribution::Assign(conversion),
        );
        Ok(self.finish_leaf_expr(target_ty, constant))
    }

    fn validate_compound_assign(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let ExprKind::CompoundAssign { op, target, value } = exprs[expr] else {
            unreachable!()
        };
        let var = self.resolve_target(target, span, exprs, FieldUse::Update)?;
        self.require_target_writable(var, span)?;
        self.require_target_assigned(var, span)?;
        let target_ty = self.target_type(var);
        let source_ty = self.validate_expr_value(value, span, exprs)?;
        let is_concat = op == BinOp::Add
            && (target_ty.is_string()
                || source_ty.is_string()
                    && is_strict_applicable(self.class.classes, source_ty, target_ty)?);
        let attribution = if is_concat {
            DirectAttribution::StringConcat
        } else {
            let variable = self.unboxed(exprs.unwrap_parens(target), target_ty);
            let source = self.unboxed(value, source_ty);
            let facts = self.require_compound(op, variable, source, span)?;
            // The cast of the result to a wrapper class only boxes (JLS 25 §15.26.2, §5.5).
            let result = facts.promoted_type.into();
            if target_ty.is_reference() && result != variable {
                return Err(self.incompatible(result, target_ty, span).into());
            }
            DirectAttribution::Compound(facts)
        };
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_assignment(var, span);
        self.mark_target_assigned(var);
        let constant = self.record_expr_facts(expr, exprs, target_ty, attribution);
        Ok(self.finish_leaf_expr(target_ty, constant))
    }

    fn validate_update(
        &mut self,
        expr: ExprId,
        target: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, Option<BoolFlowState>)> {
        let var = self.resolve_target(target, span, exprs, FieldUse::Update)?;
        self.require_target_writable(var, span)?;
        self.require_target_assigned(var, span)?;
        let target_ty = self.target_type(var);
        let value_ty = self.unboxed(exprs.unwrap_parens(target), target_ty);
        self.require_numeric(value_ty, span, "increment/decrement operator")?;
        self.require_target_blank_final_unassigned(var, span)?;
        let target_prim = value_ty.primitive();
        let conversion = Conversion::new(unary_promote(target_prim), target_prim);
        self.record_assignment(var, span);
        self.mark_target_assigned(var);
        self.record_expr_facts(
            expr,
            exprs,
            target_ty,
            DirectAttribution::Operand(conversion),
        );
        Ok((target_ty, None))
    }

    fn finalize_bool_flow(
        &mut self,
        incoming: super::DaDuState,
        constant: ConstantFact,
        structural: BoolFlowState,
    ) -> BoolFlowState {
        if let ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(v))) =
            constant
        {
            self.flow = incoming.clone();
            self.const_bool_flow(v, incoming)
        } else {
            self.flow = intersect(structural.when_true.clone(), &structural.when_false);
            structural
        }
    }

    fn finish_leaf_expr(
        &self,
        ty: SourceType,
        constant: ConstantFact,
    ) -> (SourceType, Option<BoolFlowState>) {
        if !ty.is_boolean() {
            return (ty, None);
        }
        let after = self.flow.clone();
        let state = if let ConstantFact::Value(CompileConstant::Primitive(
            PrimitiveConstant::Boolean(value),
        )) = constant
        {
            self.const_bool_flow(value, after)
        } else {
            BoolFlowState {
                when_true: after.clone(),
                when_false: after,
            }
        };
        (ty, Some(state))
    }

    /// The methods named `name` that a call with `argument_count` arguments on
    /// `class` can select (JLS 25 §15.12.2.1), if `access` permits them.
    fn method_candidates(
        &self,
        searched: ClassUse,
        name: &Name,
        argument_count: usize,
        access: Access<'_>,
    ) -> SemaResult<Candidates<'c>> {
        let class = searched.class;
        let found =
            self.class
                .all
                .find_methods(searched, &name.text, Some(argument_count), access)?;
        if found.is_undecided {
            return Err(undecided_methods(&name.text, name.span));
        }
        let mut candidates = Candidates {
            usable: self.candidates_of(class, found.usable)?,
            denied: found.denied,
        };
        // An interface has only the public methods of `Object` (JLS 25 §9.2).
        let has_protected =
            access.permits_protected_of_object() && !is_interface(self.class.classes, class);
        let declared_count = candidates.usable.len();
        for method in OBJECT_METHODS.iter() {
            let is_overridden = candidates.usable[..declared_count]
                .iter()
                .any(|it| !it.is_undecidable() && it.params() == method.params);
            if method.name != name.text || method.params.len() != argument_count || is_overridden {
                continue;
            }
            if method.is_protected && !has_protected {
                candidates.denied.get_or_insert_with(|| Denied {
                    access: "protected",
                    class: "java.lang.Object".to_owned(),
                });
            } else {
                candidates.usable.push(MethodCandidate::Inherited(method));
            }
        }
        Ok(candidates)
    }

    /// `methods` as members of `owner`.
    pub(super) fn candidates_of(
        &self,
        owner: ClassType,
        methods: Vec<FoundMethod<'c>>,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        let mut candidates = Vec::with_capacity(methods.len());
        for method in methods {
            candidates.push(match method {
                FoundMethod::Source(header) => MethodCandidate::Declared { owner, header },
                FoundMethod::Library { method, is_erased } => MethodCandidate::Library {
                    owner,
                    method,
                    is_erased,
                    params: parameter_types(self.class.classes, method, is_erased)?,
                },
            });
        }
        Ok(candidates)
    }

    /// The class that a call of the simple name `name` searches: the innermost one around the
    /// code that has a method with this name (JLS 25 §15.12.1). Without one, the imported
    /// methods are in scope.
    #[inline(never)]
    fn class_with_method(&self, name: &str) -> SemaResult<Option<ClassId>> {
        for class in self.scope.enclosing_classes() {
            if self.has_method(class, name)? {
                return Ok(Some(class));
            }
        }
        Ok(None)
    }

    /// Whether `class`, whose body contains the code, has a method `name`. An interface has
    /// only the public methods of `Object` (JLS 25 §9.2).
    fn has_method(&self, id: ClassId, name: &str) -> SemaResult<bool> {
        let class = ClassType::Source(id);
        let is_interface = is_interface(self.class.classes, class);
        if self.class.all.of(id).methods_by_name.contains_key(name)
            || OBJECT_METHODS
                .iter()
                .any(|method| method.name == name && !(is_interface && method.is_protected))
        {
            return Ok(true);
        }
        let access = self.scope.access;
        let class = ClassUse::named(class);
        let found = self.class.all.find_methods(class, name, None, access)?;
        Ok(found.is_undecided || !found.usable.is_empty())
    }

    /// The imported static methods that a call of `name` with `argument_count` arguments
    /// can select (JLS 25 §15.12.2.1). One that is imported by name shadows those on
    /// demand with its signature (§6.4.1). Outside `resolve_method_call`, whose stack
    /// frame repeats for nested calls.
    #[inline(never)]
    fn imported_candidates(
        &self,
        name: &Name,
        argument_count: usize,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        let mut found = Vec::new();
        for is_by_name in [true, false] {
            for import in self.scope.unit.static_imports(&name.text, is_by_name) {
                let methods = self.static_methods(import.class, name)?;
                found.push((is_by_name, import.class, methods));
            }
        }
        // Other methods can neither be selected nor shadow one that can. Their parameter
        // types can be missing.
        let on_demand = found.iter().filter(|(is_by_name, ..)| !is_by_name);
        let shadowable: Vec<_> = on_demand
            .flat_map(|(.., methods)| methods)
            .filter(|it| it.accepts(argument_count))
            .map(|it| it.parameter_count())
            .collect();
        let mut candidates: Vec<MethodCandidate<'c>> = Vec::new();
        let mut by_name = 0;
        for (is_by_name, owner, mut methods) in found {
            methods.retain(|it| {
                it.accepts(argument_count)
                    || is_by_name && shadowable.contains(&it.parameter_count())
            });
            let methods = self.candidates_of(owner, methods)?;
            for method in methods {
                if candidates.iter().any(|known| known.is_same(&method)) {
                    continue;
                }
                let is_in_class_file =
                    |it: &MethodCandidate<'_>| matches!(it, MethodCandidate::Library { .. });
                let shadowing = candidates[..by_name].iter().filter(|known| {
                    !is_by_name
                        && !known.is_undecidable()
                        && !method.is_undecidable()
                        && known.params() == method.params()
                });
                let shadowing: Vec<_> = shadowing.map(is_in_class_file).collect();
                if shadowing.is_empty() {
                    candidates.push(method);
                    continue;
                }
                // Class files tell the type arguments, so that two such methods with equal
                // parameters have one signature.
                if is_in_class_file(&method) && shadowing.contains(&true) {
                    continue;
                }
                for &parameter in method.params() {
                    if is_perhaps_raw(self.class.classes, parameter)? {
                        let message = format!(
                            "imported methods `{}` whose parameters can differ in the type arguments of an enclosing class are unsupported",
                            name.text
                        );
                        return Err(Diagnostic::unsupported_semantic(name.span, message).into());
                    }
                }
            }
            if is_by_name {
                by_name = candidates.len();
            }
        }
        candidates.retain(|it| it.is_potentially_applicable(argument_count));
        Ok(candidates)
    }

    /// The static methods `name` of `owner` that the unit can import.
    fn static_methods(&self, owner: ClassType, name: &Name) -> SemaResult<Vec<FoundMethod<'c>>> {
        let access = Access::outside(self.scope.unit.package());
        let all = self.class.all;
        let found = all.find_methods(ClassUse::named(owner), &name.text, None, access)?;
        if found.is_undecided {
            return Err(undecided_methods(&name.text, name.span));
        }
        let mut methods = found.usable;
        methods.retain(|method| method.is_static());
        Ok(methods)
    }

    /// Validate the arguments, select the most specific applicable candidate that is
    /// accessible, and convert the arguments for it.
    fn select_candidate(
        &mut self,
        candidates: Candidates<'c>,
        callee: Callee<'_>,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> SemaResult<(Chosen<'c>, ArgumentTypes)> {
        let candidates = usable_candidates(candidates, callee, args.len())?;
        if in_value_context && candidates.iter().all(MethodCandidate::is_void) {
            return Err(
                Diagnostic::semantic(span, "void expression cannot be used as a value").into(),
            );
        }
        let mut arg_types = Vec::with_capacity(args.len());
        for &arg in args {
            arg_types.push(self.validate_argument(arg, span, exprs)?);
        }
        let mut operands = Vec::with_capacity(args.len());
        for (position, &arg) in args.iter().enumerate() {
            self.add_operands(position, arg, exprs, &mut operands);
        }
        let chosen = self.select_overload(candidates, callee, &operands)?;
        self.convert_arguments(&chosen, args, &operands, &mut arg_types, exprs)?;
        let arg_types = ArgumentTypes {
            types: arg_types,
            is_variable_arity: chosen.phase == Phase::VariableArity,
        };
        Ok((chosen, arg_types))
    }

    /// Add the operands of the argument `expr` at `position`: those of a reference conditional
    /// expression, or else the argument.
    fn add_operands(
        &self,
        position: usize,
        expr: ExprId,
        exprs: &ExprArena,
        operands: &mut Vec<Operand>,
    ) {
        let inner = exprs.unwrap_parens(expr);
        if let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[inner]
            && self.expr_facts.is_reference_kind(inner)
        {
            self.add_operands(position, then_expr, exprs, operands);
            self.add_operands(position, else_expr, exprs, operands);
            return;
        }
        let ty = self.expr_facts.expr_type(expr);
        operands.push(Operand { position, expr, ty });
    }

    /// Convert the arguments for the chosen method, and set `types` to their types after
    /// boxing and unboxing.
    /// Outside `select_candidate`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn convert_arguments(
        &mut self,
        chosen: &Chosen<'_>,
        args: &[ExprId],
        operands: &[Operand],
        types: &mut [SourceType],
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let is_polymorphic = chosen.method.is_signature_polymorphic(classes)?;
        for operands in operands.chunk_by(|a, b| a.position == b.position) {
            let position = operands[0].position;
            let arg = args[position];
            let is_conditional = operands.len() > 1;
            let param = match (is_polymorphic, is_conditional) {
                (false, _) => chosen.method.parameter_type(position, chosen.phase),
                // The parameter has the type of the argument (JLS 25 §15.12.3).
                (true, false) => continue,
                // The type of a poly expression is its target type (§15.25.3): that of the
                // parameter, or of its components in an invocation with variable arity.
                (true, true) => {
                    let objects = SourceType::with_dims(ClassType::Object.into(), 1);
                    let mut is_array = args.len() == 1;
                    for operand in operands {
                        is_array = is_array && is_strict_applicable(classes, operand.ty, objects)?;
                    }
                    if is_array {
                        objects
                    } else {
                        SourceType::object()
                    }
                }
            };
            for operand in operands {
                let converted = self.convert_loosely(param, operand.ty, operand.expr)?;
                types[position] = converted.expect("the argument converts to the parameter");
            }
            if is_conditional {
                self.set_conditional_type(arg, param, exprs);
                types[position] = param;
            }
        }
        Ok(())
    }

    /// Give a reference conditional expression, the parentheses around it, and those among its
    /// operands the type `ty`.
    fn set_conditional_type(&mut self, mut expr: ExprId, ty: SourceType, exprs: &ExprArena) {
        if !self.expr_facts.is_reference_kind(exprs.unwrap_parens(expr)) {
            return;
        }
        while let ExprKind::Paren(inner) = exprs[expr] {
            self.expr_facts.set_argument_type(expr, ty);
            expr = inner;
        }
        self.expr_facts.set_argument_type(expr, ty);
        let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[expr]
        else {
            unreachable!("the expression is a conditional one")
        };
        self.set_conditional_type(then_expr, ty, exprs);
        self.set_conditional_type(else_expr, ty, exprs);
    }

    /// Outside `select_candidate`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn select_overload(
        &self,
        mut candidates: Vec<MethodCandidate<'c>>,
        callee: Callee<'_>,
        operands: &[Operand],
    ) -> SemaResult<Chosen<'c>> {
        let unsupported = |reason: &str| {
            Diagnostic::unsupported_semantic(
                callee.name.span,
                format!("{reason} in a call of {callee} is unsupported"),
            )
        };
        if candidates.iter().any(MethodCandidate::is_undecidable) {
            return Err(unsupported("a generic or inaccessible type").into());
        }
        let classes = self.class.classes;
        // The parameter `Object...` accepts all arguments, and no other method has the name.
        if let [candidate] = &candidates[..]
            && candidate.is_signature_polymorphic(classes)?
        {
            return Ok(Chosen {
                method: candidates.swap_remove(0),
                others: Vec::new(),
                phase: Phase::Strict,
                result: None,
            });
        }
        let mut phase = Phase::Strict;
        let mut selected = most_specific(classes, &candidates, operands, phase)?;
        for next in [Phase::Loose, Phase::VariableArity] {
            if !matches!(selected, Err(OverloadError::NoneApplicable)) {
                break;
            }
            phase = next;
            selected = most_specific(classes, &candidates, operands, phase)?;
        }
        match selected {
            Ok(chosen) => {
                let method = candidates.swap_remove(chosen);
                self.require_accessible_component(&method, phase, callee)?;
                Ok(Chosen {
                    method,
                    others: Vec::new(),
                    phase,
                    result: None,
                })
            }
            Err(OverloadError::NoneApplicable) => Err(Diagnostic::semantic(
                callee.name.span,
                format!("no suitable overload found for {callee}"),
            )
            .into()),
            // Imports can give equal signatures of different classes.
            Err(OverloadError::SameParameters(first, second))
                if candidates[first].owner() == candidates[second].owner() =>
            {
                let parameters = candidates[first].params().to_vec();
                candidates.retain(|it| {
                    it.params() == parameters
                        && (phase != Phase::VariableArity || it.is_variable_arity())
                });
                match preferred_candidate(classes, &candidates)? {
                    Some((preferred, result)) => {
                        let method = candidates.swap_remove(preferred);
                        self.require_accessible_component(&method, phase, callee)?;
                        Ok(Chosen {
                            method,
                            others: candidates,
                            phase,
                            result: Some(result),
                        })
                    }
                    None => Err(unsupported("several declarations with one signature").into()),
                }
            }
            Err(OverloadError::Undecided) => {
                Err(unsupported("a generic or inaccessible type").into())
            }
            Err(OverloadError::SameParameters(..) | OverloadError::Ambiguous) => {
                Err(Diagnostic::semantic(
                    callee.name.span,
                    format!("reference to {callee} is ambiguous"),
                )
                .into())
            }
        }
    }

    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn find_candidates(
        &self,
        qualifier: MethodQualifier,
        class: ClassType,
        name: &Name,
        argument_count: usize,
    ) -> SemaResult<Candidates<'c>> {
        let access = self.method_access(qualifier)?;
        let class = qualifier.searched(class);
        self.method_candidates(class, name, argument_count, access)
    }

    fn method_access(&self, qualifier: MethodQualifier) -> SemaResult<Access<'c>> {
        Ok(match qualifier {
            MethodQualifier::ClassName(class) => {
                self.class.access_through(SourceType::class(class))?
            }
            MethodQualifier::Expression(ty) => self.class.access_through(ty)?,
            MethodQualifier::None
            | MethodQualifier::Super
            | MethodQualifier::EnclosingSuper(_)
            | MethodQualifier::SuperOf(_) => self.scope.access,
        })
    }

    /// Whether `candidate` is the method `found` of `record`, which has its name and descriptor.
    fn is_method(
        &self,
        candidate: &MethodCandidate<'_>,
        record: &ClassFileRecord,
        found: &MethodRecord,
    ) -> bool {
        match candidate {
            MethodCandidate::Library { method, .. } => std::ptr::eq(*method, found),
            MethodCandidate::Declared { header, .. } => {
                let class = self.class.all.source_class(record);
                let headers = class.map(|it| &self.class.all.of(it).method_headers);
                let mut headers = headers.into_iter().flatten();
                headers.any(|it| std::ptr::eq(it, *header))
            }
            MethodCandidate::Inherited(_) => false,
        }
    }

    /// Check that the JVM runs the method that the call selects. In class files that were
    /// compiled against other versions of each other, it can find another one with the
    /// descriptor, also one that the class does not inherit or the code cannot use.
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn check_resolution(
        &self,
        qualifier: MethodQualifier,
        name: &Name,
        chosen: &Chosen<'_>,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let Some(descriptor) = chosen.method.descriptor() else {
            return Ok(());
        };
        let class = chosen.method.owner();
        if let ClassType::Source(id) = class
            && !classes.has_supertypes(id)
        {
            return Ok(());
        }
        // The classes of the JDK are of one version.
        let Some(record) = classes.record(class)?.filter(|it| it.origin != Origin::Jdk) else {
            return Ok(());
        };
        let types = classes.supertypes(class)?;
        let is_interface = |owner: usize| types[owner].record.is_interface();
        let is_chosen =
            |it: JvmMethod<'_>| self.is_method(&chosen.method, &types[it.owner].record, it.method);
        let found = JvmMethod::find(types, &name.text, descriptor);
        let is_usable = if record.is_interface() {
            true
        } else if let Some(it) = found.filter(|it| !is_interface(it.owner)) {
            let (class, flags) = (&types[it.owner].record, it.method.flags);
            // An accessor is chosen for the selected method, so the code calls another one itself.
            let access = self.method_access(qualifier)?;
            let innermost = access.bodies.len().checked_sub(1);
            let access = innermost.map_or(access, |it| access.of_body(it));
            is_chosen(it) || is_inherited(types, it.owner, flags) && access.permits(class, flags)
        } else {
            // A method of `Object` comes before those of interfaces.
            let object = classes.library().library().require(JAVA_LANG_OBJECT)?;
            !object.methods.iter().any(|it| {
                let is_public = it.flags & ACC_PUBLIC != 0;
                !is_public && it.name == name.text && it.descriptor == descriptor
            })
        };
        let is_abstract = chosen.method.is_abstract();
        // The class can have several methods with one signature, of which the call selects one
        // (JLS 25 §15.12.2.5).
        let is_alternative = |it: JvmMethod<'_>| {
            let mut others = chosen.others.iter();
            others.any(|other| self.is_method(other, &types[it.owner].record, it.method))
        };
        let runs_chosen = |it: JvmMethod<'_>| {
            is_chosen(it)
                || it.method.flags & (ACC_PRIVATE | ACC_STATIC) == 0
                    && (is_abstract && it.method.is_abstract() || is_alternative(it))
        };
        let is_same = is_usable
            && match found {
                _ if chosen.method.is_static() => found.is_some_and(is_chosen),
                None => is_abstract,
                // A bridge can pass the call on.
                Some(it) => {
                    let path = it.path(types);
                    path.take_while(|it| it.method.descriptor == descriptor)
                        .any(runs_chosen)
                }
            };
        // A call through `super` does not run the method that the object has.
        let is_through_super = matches!(
            qualifier,
            MethodQualifier::Super
                | MethodQualifier::EnclosingSuper(_)
                | MethodQualifier::SuperOf(_)
        );
        if is_same
            || is_usable
                && !is_through_super
                && self.is_implemented_with(
                    chosen,
                    qualifier.searched(class),
                    types,
                    name,
                    found,
                )?
        {
            return Ok(());
        }
        let is_of_interface = types.iter().any(|ty| {
            let mut methods = ty.record.methods.iter();
            ty.record.is_interface()
                && methods.any(|it| {
                    it.name == name.text
                        && it.descriptor == descriptor
                        && self.is_method(&chosen.method, &ty.record, it)
                })
        });
        let message = if !is_usable && is_of_interface {
            format!(
                "a call of method `{}` of an interface beside one of a superclass that is not inherited or accessible is unsupported",
                name.text
            )
        } else {
            format!(
                "a call of method `{}` for which the JVM finds another method with its descriptor is unsupported",
                name.text
            )
        };
        Err(Diagnostic::unsupported_semantic(name.span, message).into())
    }

    /// Whether `found` is an abstract method of the class with the signature of the selected
    /// default method, although it does not accept the arguments. The method that an object has
    /// for it overrides both.
    fn is_implemented_with(
        &self,
        chosen: &Chosen<'_>,
        class: ClassUse,
        types: &[Supertype],
        name: &Name,
        found: Option<JvmMethod<'_>>,
    ) -> SemaResult<bool> {
        let Some(found) = found.filter(|it| it.method.is_abstract()) else {
            return Ok(false);
        };
        if chosen.method.is_static() {
            return Ok(false);
        }
        let access = self.scope.access;
        let members = self
            .class
            .all
            .find_methods(class, &name.text, None, access)?;
        let members = self.candidates_of(class.class, members.usable)?;
        let params = erasures(chosen.method.params());
        Ok(members.iter().any(|it| {
            erasures(it.params()) == params
                && self.is_method(it, &types[found.owner].record, found.method)
        }))
    }

    /// The call of a method and the type of its expression.
    pub(super) fn resolve_method_call(
        &mut self,
        qualifier: MethodQualifier,
        name: &Name,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        result_use: ResultUse,
    ) -> SemaResult<(ResolvedCall, SourceType)> {
        let this_class = self.class.this_class();
        let mut is_imported = false;
        let class = match qualifier {
            MethodQualifier::None => {
                let has_other_scopes = self.scope.unit.has_static_imports()
                    || self.class.classes.outer(this_class).is_some();
                let class = if has_other_scopes {
                    self.class_with_method(&name.text)?
                } else {
                    Some(this_class)
                };
                is_imported = class.is_none() && self.scope.unit.has_static_imports();
                ClassType::Source(class.unwrap_or(this_class))
            }
            MethodQualifier::Super => self.require_super(span)?,
            MethodQualifier::EnclosingSuper(object) => self.class.classes.superclass(object),
            MethodQualifier::SuperOf(interface) => {
                self.require_initialized_this(span)?;
                interface
            }
            MethodQualifier::ClassName(class)
            | MethodQualifier::Expression(SourceType::Class(class, _)) => class,
            // The members of an array are those of `Object`, apart from its own.
            MethodQualifier::Expression(_) => ClassType::Object,
        };
        let candidates = if is_imported {
            Candidates {
                usable: self.imported_candidates(name, args.len())?,
                denied: None,
            }
        } else {
            self.find_candidates(qualifier, class, name, args.len())?
        };
        let callee = Callee {
            kind: "method",
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, result_use.is_value())?;

        let enclosing = match (qualifier, class) {
            (MethodQualifier::None, ClassType::Source(class))
                if !is_imported && !chosen.method.is_static() && class != this_class =>
            {
                Some(class)
            }
            (MethodQualifier::EnclosingSuper(object), _) if !chosen.method.is_static() => {
                Some(object)
            }
            _ => None,
        };
        if let (MethodQualifier::None, Some(class)) = (qualifier, enclosing) {
            if !self.reaches_instance(class) {
                let problem = self.why_unreachable(class);
                return Err(missing_instance(callee, problem).into());
            }
            self.use_instance(class);
        }
        let is_static = chosen.method.is_static();
        let is_super = matches!(qualifier, MethodQualifier::EnclosingSuper(_)) && !is_static;
        let host = if is_super {
            enclosing
        } else if is_imported {
            None
        } else {
            let access = self.method_access(qualifier)?;
            self.method_host(class, callee, &chosen.method, enclosing, access)?
        };
        if let MethodQualifier::SuperOf(interface) = qualifier {
            self.check_super_interface_call(interface, name, &chosen)?;
        }
        let library_result = match &chosen.method {
            MethodCandidate::Library {
                method, is_erased, ..
            } => {
                let result = result_type(self.class.classes, method, *is_erased)?;
                let result = result.ok_or_else(|| {
                    Diagnostic::unsupported_semantic(
                        name.span,
                        format!("the result or declaration of {callee} is unsupported"),
                    )
                })?;
                Some(result)
            }
            _ => None,
        };
        let receiver = match (qualifier, is_static) {
            (
                MethodQualifier::None
                | MethodQualifier::ClassName(_)
                | MethodQualifier::Super
                | MethodQualifier::EnclosingSuper(_),
                true,
            ) => CallReceiver::None,
            (MethodQualifier::Super | MethodQualifier::EnclosingSuper(_), false)
                if chosen.is_abstract() =>
            {
                return Err(abstract_super_call(callee).into());
            }
            (MethodQualifier::Super | MethodQualifier::SuperOf(_), false) => CallReceiver::Super,
            (MethodQualifier::SuperOf(_), true) => {
                unreachable!("a call of a static method through `I.super` is refused")
            }
            // JLS 25 §15.12.3
            (MethodQualifier::Expression(_), true) if is_interface(self.class.classes, class) => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("static {callee} of an interface can be called only through its name"),
                )
                .into());
            }
            (MethodQualifier::Expression(_), true) => CallReceiver::DiscardedQualifier,
            (MethodQualifier::Expression(_), false) => CallReceiver::Qualifier,
            (MethodQualifier::None | MethodQualifier::EnclosingSuper(_), false)
                if let Some(class) = enclosing =>
            {
                CallReceiver::Enclosing(class)
            }
            (MethodQualifier::EnclosingSuper(_), false) => {
                unreachable!("the object is the enclosing instance")
            }
            (MethodQualifier::None, false) if self.early_construction => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("{callee} cannot be called before the constructor call returns"),
                )
                .into());
            }
            (MethodQualifier::None, false) if self.has_this => CallReceiver::This,
            (MethodQualifier::None | MethodQualifier::ClassName(_), false) => {
                return Err(missing_instance(callee, "from a static context").into());
            }
        };
        let classes = self.class.classes;
        self.check_resolution(qualifier, name, &chosen)?;
        self.check_exceptions(&chosen, callee)?;
        let is_polymorphic = chosen.method.is_signature_polymorphic(classes)?;
        let call_type = chosen.result;
        let (invocation, arguments, result) = match chosen.method {
            MethodCandidate::Declared { owner, header } => {
                let call = ResolvedCall::declared(
                    classes,
                    owner,
                    receiver,
                    header,
                    arg_types.passed_to(&header.source_params),
                );
                let call = self.through_accessor(host, call, is_static, is_super)?;
                return Ok((call, call_type.unwrap_or(header.source_return_type)));
            }
            MethodCandidate::Library {
                owner,
                method,
                params,
                ..
            } => {
                let result = library_result.expect("the result of a library method is known");
                let result = call_type.unwrap_or(result);
                if is_polymorphic {
                    let params = self.polymorphic_parameters(callee, &arg_types.types)?;
                    let result = result_use.of_polymorphic(result);
                    let name = method.name.clone();
                    let erased = erasures(&params);
                    let invocation =
                        ResolvedInvocation::new(classes, owner, name, erased, result.erasure());
                    (invocation, arg_types.passed_to(&params), result)
                } else {
                    let params = params.expect("a chosen method has known parameters");
                    let invocation = invocation(classes, owner, method)?;
                    (invocation, arg_types.passed_to(&params), result)
                }
            }
            MethodCandidate::Inherited(method) => match method.call {
                ObjectMethodCall::Supported { return_type } => {
                    // Each interface has the public methods of `Object` (JLS 25 §9.2).
                    let owner = if is_interface(classes, class) {
                        class
                    } else {
                        ClassType::Object
                    };
                    let invocation = ResolvedInvocation::new(
                        classes,
                        owner,
                        method.name,
                        erasures(method.params),
                        return_type.erasure(),
                    );
                    (invocation, arg_types.passed_to(method.params), return_type)
                }
                ObjectMethodCall::Unsupported => {
                    return Err(Diagnostic::unsupported_semantic(
                        name.span,
                        format!("`java.lang.Object` {callee} is unsupported"),
                    )
                    .into());
                }
            },
        };
        let call = ResolvedCall::new(receiver, invocation, arguments);
        let call = self.through_accessor(host, call, is_static, is_super)?;
        Ok((call, result))
    }

    /// The parameter types of a call of a signature polymorphic method, which are those of
    /// the arguments (JLS 25 §15.12.3).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn polymorphic_parameters(
        &self,
        callee: Callee<'_>,
        arg_types: &[SourceType],
    ) -> SemaResult<Vec<SourceType>> {
        let classes = self.class.classes;
        let mut slots = 1;
        let mut params = Vec::with_capacity(arg_types.len());
        for &ty in arg_types {
            let param = if ty == SourceType::Null {
                SourceType::class(classes.class_type("java/lang/Void")?)
            } else {
                named_type(classes, ty)?
            };
            slots += match param {
                SourceType::Primitive(PrimitiveType::Long | PrimitiveType::Double) => 2,
                _ => 1,
            };
            params.push(param);
        }
        if slots > 255 {
            let message = format!("a call of {callee} requires more than 255 parameter slots");
            return Err(Diagnostic::codegen(callee.name.span, message).into());
        }
        Ok(params)
    }

    /// Check that the class of the array that a call creates for `method` is accessible
    /// (JLS 25 §15.9.3, §15.12.3).
    fn require_accessible_component(
        &self,
        method: &MethodCandidate<'_>,
        phase: Phase,
        callee: Callee<'_>,
    ) -> SemaResult<()> {
        if phase != Phase::VariableArity {
            return Ok(());
        }
        let component = variable_arity_type(method.params(), method.params().len() - 1);
        if self.class.is_accessible_type(component)? {
            return Ok(());
        }
        let component = component.source_name(self.class.classes);
        let message = format!("the element type `{component}` for {callee} is not accessible");
        Err(Diagnostic::semantic(callee.name.span, message).into())
    }

    /// Select a constructor of a library class for `new` or `super(args)`.
    /// Outside `validate_new_object`, whose stack frame repeats for nested creations.
    #[inline(never)]
    pub(super) fn select_library_constructor(
        &mut self,
        class: ClassType,
        name: &Name,
        args: &[ExprId],
        caller: ConstructorCaller,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ResolvedCall> {
        let classes = self.class.classes;
        let record = classes.record(class)?;
        let record = record.expect("a class of the library has a class file");
        require_instantiable(record, name, caller)?;
        let constructors = record
            .methods
            .iter()
            .filter(|it| it.name == CONSTRUCTOR_NAME && it.is_potentially_applicable(args.len()));
        let mut found = Found::nothing();
        let access = self.constructor_access(caller);
        for constructor in constructors {
            let method = self
                .class
                .all
                .library_method(ClassUse::named(class), 0, constructor)?;
            found.add(record, constructor.flags, method, access);
        }
        let outer = classes.enclosing_instance(class)?;
        let mut usable = self.candidates_of(class, found.usable)?;
        for candidate in &mut usable {
            // The parameters of a constructor of an inner class without the enclosing instance
            // are not understood.
            if let MethodCandidate::Library { method, params, .. } = candidate
                && outer.is_some()
                && !method.takes_enclosing
            {
                *params = None;
            }
        }
        let candidates = Candidates {
            usable,
            denied: found.denied,
        };
        let callee = Callee {
            kind: "constructor",
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, false)?;
        self.check_exceptions(&chosen, callee)?;
        let MethodCandidate::Library { method, params, .. } = chosen.method else {
            unreachable!("the candidates are constructors of a library class")
        };
        if method.preview {
            return Err(Diagnostic::unsupported_semantic(
                name.span,
                format!("the preview {callee} is unsupported"),
            )
            .into());
        }
        let params = params.expect("a chosen constructor has known parameters");
        let arguments = arg_types.passed_to(&params);
        let invocation = ResolvedInvocation::with_outer(
            classes,
            class,
            CONSTRUCTOR_NAME,
            outer,
            erased_parameters(classes, method)?,
            Type::Void,
        );
        Ok(ResolvedCall::new(caller.receiver(), invocation, arguments))
    }

    /// Check that the analyzed code may throw the exceptions of a call (JLS 25 §11.2.1).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn check_exceptions(&mut self, chosen: &Chosen<'_>, callee: Callee<'_>) -> SemaResult<()> {
        for exception in chosen.exceptions(self.class.classes)? {
            self.check_exception(exception, callee.name.span, &callee)?;
        }
        Ok(())
    }

    /// A `protected` constructor of another package can be called only with `super(...)`, or
    /// for an anonymous class (JLS 25 §6.6.2.2).
    fn constructor_access(&self, caller: ConstructorCaller) -> Access<'c> {
        match caller {
            ConstructorCaller::Creation => self.scope.access.with(Selection::New),
            ConstructorCaller::Constructor => self.scope.access,
            ConstructorCaller::AnonymousClass(class) => self.class.scopes[class.index()].access,
        }
    }

    /// Validate the arguments and select a constructor of `class`. Return its identifier and the
    /// call, still without the enclosing instance that one of an inner class takes.
    pub(super) fn select_constructor(
        &mut self,
        class: ClassId,
        name: &Name,
        args: &[ExprId],
        caller: ConstructorCaller,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(ConstructorId, ResolvedCall)> {
        let headers = &self.class.all.of(class).constructor_headers;
        let owner = ClassType::Source(class);
        let record = self.class.classes.record(owner)?;
        let record = record.expect("a source class has a record");
        require_instantiable(record, name, caller)?;
        let mut found = Found::nothing();
        let access = self.constructor_access(caller);
        for header in headers
            .iter()
            .filter(|it| it.is_potentially_applicable(args.len()))
        {
            found.add(record, header.flags(), FoundMethod::Source(header), access);
        }
        let candidates = Candidates {
            usable: self.candidates_of(owner, found.usable)?,
            denied: found.denied,
        };
        let callee = Callee {
            kind: "constructor",
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, false)?;
        self.check_exceptions(&chosen, callee)?;
        let user = match caller {
            ConstructorCaller::AnonymousClass(class) => (class, false),
            _ => (self.class.this_class(), !self.has_this),
        };
        let captures = &mut self.expr_facts.captures;
        captures.add_creation(self.class.classes, user, class, span);
        let index = headers
            .iter()
            .position(|header| header.source_params == chosen.method.params())
            .expect("selected constructor is declared");
        let call = ResolvedCall::declared(
            self.class.classes,
            owner,
            caller.receiver(),
            &headers[index],
            arg_types.passed_to(&headers[index].source_params),
        );
        Ok((ConstructorId(index), call))
    }

    fn validate_new_object(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        if let Some(position) = new_object.body {
            return self.validate_anonymous_class(expr, new_object, position, span, exprs);
        }
        let class = &new_object.class;
        let name = &class.name;
        let class_type = match new_object.qualifier {
            Some(qualifier) => self.resolve_inner_class(qualifier, name, span, exprs)?,
            None => self.scope.resolve_class(class, class.span())?,
        };
        let enclosing = match new_object.qualifier {
            Some(_) => Some(EnclosingInstance::Qualifier),
            None => {
                let innermost = Some(self.class.this_class());
                self.implicit_instance(class_type, innermost, name)?
            }
        };
        let call = match class_type {
            ClassType::Source(class) => {
                let (_, call) = self.select_constructor(
                    class,
                    name,
                    &new_object.args,
                    ConstructorCaller::Creation,
                    span,
                    exprs,
                )?;
                call
            }
            ClassType::Object if new_object.args.is_empty() => {
                let invocation = ResolvedInvocation::object_constructor(self.class.classes);
                ResolvedCall::new(
                    CallReceiver::NewObject,
                    invocation,
                    Arguments::fixed(&[], &[]),
                )
            }
            ClassType::Object => return Err(object_takes_no_arguments(name.span).into()),
            ClassType::String | ClassType::Library(_) => {
                let args = &new_object.args;
                let caller = ConstructorCaller::Creation;
                self.select_library_constructor(class_type, name, args, caller, span, exprs)?
            }
            ClassType::Serializable | ClassType::CloneableSerializable => {
                unreachable!("no name denotes a conditional result type")
            }
        };
        let ty = SourceType::class(class_type);
        self.record_call(expr, ty, call.with_enclosing(enclosing), exprs);
        Ok(ty)
    }

    pub(super) fn validate_call(
        &mut self,
        expr: ExprId,
        target: ExprId,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        result: ResultUse,
    ) -> SemaResult<SourceType> {
        let (qualifier, method_name) = match &exprs[target] {
            ExprKind::Name(method_name) => {
                let (call, ty) = self.resolve_method_call(
                    MethodQualifier::None,
                    method_name,
                    args,
                    span,
                    exprs,
                    result,
                )?;
                self.record_call(expr, ty, call, exprs);
                return Ok(ty);
            }
            ExprKind::Select { qualifier, name } => (*qualifier, name),
            other => panic!("parser produced an invalid call target: {other:?}"),
        };

        let method_qualifier = match &exprs[qualifier] {
            ExprKind::Super(None) => Some(MethodQualifier::Super),
            ExprKind::Super(Some(name)) => Some(match self.resolve_super(name)? {
                QualifiedSuper::Class(class) if class == self.class.this_class() => {
                    MethodQualifier::Super
                }
                QualifiedSuper::Class(class) => MethodQualifier::EnclosingSuper(class),
                QualifiedSuper::Interface(interface) => MethodQualifier::SuperOf(interface),
            }),
            _ => self
                .resolve_qualifier_class(qualifier, exprs)?
                .filter(|&(_, part)| part == qualifier)
                .map(|(class, _)| MethodQualifier::ClassName(class)),
        };
        if let Some(method_qualifier) = method_qualifier {
            let (call, ty) =
                self.resolve_method_call(method_qualifier, method_name, args, span, exprs, result)?;
            self.record_call(expr, ty, call, exprs);
            return Ok(ty);
        }

        let receiver = self.validate_expr_value(qualifier, span, exprs)?;
        self.require_accessible_type(receiver, method_name)?;
        if receiver.is_array() && method_name.text == "clone" && args.is_empty() {
            self.record_expr_facts(expr, exprs, receiver, DirectAttribution::ArrayClone);
            return Ok(receiver);
        }
        if !receiver.is_reference() {
            return Err(Diagnostic::semantic(
                method_name.span,
                format!(
                    "cannot invoke `{}` on a value of type `{}`",
                    method_name.text,
                    receiver.source_name(self.class.classes)
                ),
            )
            .into());
        }
        let (call, ty) = self.resolve_method_call(
            MethodQualifier::Expression(receiver),
            method_name,
            args,
            span,
            exprs,
            result,
        )?;
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    /// Validate an operator other than string concatenation, whose operands are unboxed.
    fn validate_binary(
        &self,
        op: BinOp,
        left: SourceType,
        right: SourceType,
        span: Span,
    ) -> SemaResult<(SourceType, DirectAttribution)> {
        if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor)
            && left.is_boolean()
            && right.is_boolean()
        {
            return Ok((
                PrimitiveType::Boolean.into(),
                DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                }),
            ));
        }
        if op.is_shift() {
            self.require_integral(left, span, "shift operator")?;
            self.require_integral(right, span, "shift operator")?;
            let promoted = unary_promote(left.primitive());
            let right_promoted = unary_promote(right.primitive());
            return Ok((
                promoted.into(),
                DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(left.primitive(), promoted),
                    right: Conversion::new(right.primitive(), right_promoted),
                    promoted_type: promoted,
                }),
            ));
        }
        if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
            self.require_integral(left, span, "bitwise operator")?;
            self.require_integral(right, span, "bitwise operator")?;
        } else {
            self.require_numeric(left, span, "arithmetic operator")?;
            self.require_numeric(right, span, "arithmetic operator")?;
        }
        let result = binary_promote(left.primitive(), right.primitive());
        Ok((
            result.into(),
            DirectAttribution::Binary(BinaryExpressionFacts {
                left: Conversion::new(left.primitive(), result),
                right: Conversion::new(right.primitive(), result),
                promoted_type: result,
            }),
        ))
    }

    fn validate_reference_equality(
        &self,
        left: SourceType,
        right: SourceType,
        span: Span,
    ) -> SemaResult<DirectAttribution> {
        let classes = self.class.classes;
        match reference_comparison(classes, left, right)? {
            Support::Valid => Ok(DirectAttribution::RefCompare),
            Support::Unsupported => Err(Diagnostic::unsupported_semantic(
                span,
                "this comparison of library types is unsupported",
            )
            .into()),
            Support::Invalid => Err(Diagnostic::semantic(
                span,
                format!(
                    "incomparable types: `{}` and `{}`",
                    left.source_name(classes),
                    right.source_name(classes)
                ),
            )
            .into()),
        }
    }

    /// Validate a comparison of primitive values, whose operands are unboxed.
    fn validate_compare(
        &self,
        op: CmpOp,
        left: SourceType,
        right: SourceType,
        span: Span,
    ) -> SemaResult<DirectAttribution> {
        if matches!(op, CmpOp::Eq | CmpOp::Ne) {
            if left.is_boolean() && right.is_boolean() {
                return Ok(DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                }));
            }
            if !(is_numeric(left) && is_numeric(right)) {
                return Err(Diagnostic::semantic(span, "invalid equality operands").into());
            }
        } else {
            self.require_numeric(left, span, "relational operator")?;
            self.require_numeric(right, span, "relational operator")?;
        }
        let promoted = binary_promote(left.primitive(), right.primitive());
        Ok(DirectAttribution::Binary(BinaryExpressionFacts {
            left: Conversion::new(left.primitive(), promoted),
            right: Conversion::new(right.primitive(), promoted),
            promoted_type: promoted,
        }))
    }

    /// Convert `expr`, of the type `source`, in an assignment context (JLS 25 §5.2).
    fn convert_assigned(
        &mut self,
        target: SourceType,
        source: SourceType,
        expr: ExprId,
        span: Span,
    ) -> SemaResult<ValueConversion> {
        if let Some(converted) = self.convert_loosely(target, source, expr)? {
            return Ok(ValueConversion::from_convertible(converted, target));
        }
        // Only a constant can be narrowed, also before it is boxed.
        let narrowed = match target {
            SourceType::Class(_, _) => unboxed_type(self.class.classes, target),
            _ => target.as_primitive(),
        };
        let constant = self.expr_facts.expr_primitive_constant(expr);
        if let Some(narrowed) =
            narrowed.filter(|&it| is_implicit_constant_narrowing(it.into(), source, constant))
        {
            let value = source.primitive();
            if target.is_reference() {
                self.box_value(expr, value, narrowed)?;
                return Ok(ValueConversion::Reference);
            }
            let conversion = Conversion::new(value, narrowed);
            return Ok(ValueConversion::Primitive(conversion));
        }
        Err(Diagnostic::semantic(
            span,
            format!(
                "cannot assign `{}` to `{}`",
                source.source_name(self.class.classes),
                target.source_name(self.class.classes)
            ),
        )
        .into())
    }

    /// Convert `expr`, of the type `source`, as in a loose invocation context if the types
    /// permit it (JLS 25 §5.3). Returns the type after boxing or unboxing, which widens to
    /// `target`.
    fn convert_loosely(
        &mut self,
        target: SourceType,
        source: SourceType,
        expr: ExprId,
    ) -> Result<Option<SourceType>, LibraryError> {
        if !is_loosely_applicable(self.class.classes, source, target)? {
            return Ok(None);
        }
        Ok(Some(match (source, target) {
            (SourceType::Primitive(value), SourceType::Class(_, _)) => {
                self.box_value(expr, value, value)?
            }
            (SourceType::Class(_, _), SourceType::Primitive(_)) => self.unboxed(expr, source),
            _ => source,
        }))
    }

    pub(super) fn require_compound(
        &self,
        op: BinOp,
        target: SourceType,
        source: SourceType,
        span: Span,
    ) -> SemaResult<CompoundAssignmentFacts> {
        let valid = if op.is_shift() {
            is_integral(target) && is_integral(source)
        } else if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
            (is_integral(target) && is_integral(source))
                || (target.is_boolean() && source.is_boolean())
        } else {
            is_numeric(target) && is_numeric(source)
        };
        if valid {
            let promoted = if op.is_shift() {
                unary_promote(target.primitive())
            } else if target.is_boolean() {
                PrimitiveType::Boolean
            } else {
                binary_promote(target.primitive(), source.primitive())
            };
            let right_target = if op.is_shift() {
                unary_promote(source.primitive())
            } else {
                promoted
            };
            Ok(CompoundAssignmentFacts {
                left: Conversion::new(target.primitive(), promoted),
                right: Conversion::new(source.primitive(), right_target),
                result: Conversion::new(promoted, target.primitive()),
                promoted_type: promoted,
            })
        } else {
            Err(Diagnostic::semantic(span, "invalid compound assignment operands").into())
        }
    }

    fn require_numeric(&self, ty: SourceType, span: Span, context: &str) -> SemaResult<()> {
        if is_numeric(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(span, format!("{context} requires numeric operands")).into())
        }
    }

    fn require_integral(&self, ty: SourceType, span: Span, context: &str) -> SemaResult<()> {
        if is_integral(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(span, format!("{context} requires integral operands")).into())
        }
    }

    /// Require a type that unary numeric promotion turns into `int`.
    fn require_int_promotable(&self, ty: SourceType, span: Span, context: &str) -> SemaResult<()> {
        if is_integral(ty) && unary_promote(ty.primitive()) == PrimitiveType::Int {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} must have type byte, short, char, or int"),
            )
            .into())
        }
    }
}

/// The invoked member as diagnostics name it.
#[derive(Clone, Copy)]
pub(super) struct Callee<'n> {
    pub(super) kind: &'static str,
    pub(super) name: &'n Name,
}

impl fmt::Display for Callee<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} `{}`", self.kind, self.name.text)
    }
}

/// The position of `class` among the supertypes `types`.
fn position_of(
    classes: &ClassTable<'_>,
    types: &[Supertype],
    class: ClassType,
) -> Result<Option<usize>, LibraryError> {
    let record = classes.record(class)?;
    Ok(record.and_then(|record| types.iter().position(|it| it.record.name == record.name)))
}

fn missing_instance(callee: Callee<'_>, problem: &str) -> Diagnostic {
    let message = format!("non-static {callee} cannot be referenced {problem}");
    Diagnostic::semantic(callee.name.span, message)
}

fn abstract_super_call(callee: Callee<'_>) -> Diagnostic {
    let message = format!("abstract {callee} cannot be called through `super`");
    Diagnostic::semantic(callee.name.span, message)
}

/// What `name.super` stands for.
enum QualifiedSuper {
    /// The object of this class, which is that of the code or encloses it, as one of the
    /// superclass.
    Class(ClassId),
    /// The current object as one of this direct superinterface.
    Interface(ClassType),
}

/// The context of an expression that takes its type from it if it is a reference conditional
/// expression (JLS 25 §15.25.3).
#[derive(Clone, Copy)]
pub(super) enum PolyContext {
    /// An assignment context with this type.
    Assignment(SourceType),
    Argument,
}

/// How a call names the method's class or object.
#[derive(Clone, Copy)]
pub(super) enum MethodQualifier {
    /// A simple method name.
    None,
    /// `super`.
    Super,
    /// `C.super` with this class, which encloses that of the code.
    EnclosingSuper(ClassId),
    /// `I.super` with this direct superinterface.
    SuperOf(ClassType),
    /// The name of a class.
    ClassName(ClassType),
    /// An expression of this type.
    Expression(SourceType),
}

impl MethodQualifier {
    /// `class`, in which the call searches the method, as the qualifier names it.
    fn searched(self, class: ClassType) -> ClassUse {
        match self {
            MethodQualifier::Expression(SourceType::Class(_, arguments)) => {
                ClassUse { class, arguments }
            }
            _ => ClassUse::named(class),
        }
    }
}

/// The methods or constructors that a call can select, whatever the types are.
struct Candidates<'c> {
    usable: Vec<MethodCandidate<'c>>,
    /// If there is none, a method or constructor that the code cannot use.
    denied: Option<Denied>,
}

/// Outside `select_candidate`, whose stack frame repeats for nested calls.
#[inline(never)]
fn usable_candidates<'c>(
    candidates: Candidates<'c>,
    callee: Callee<'_>,
    argument_count: usize,
) -> SemaResult<Vec<MethodCandidate<'c>>> {
    if !candidates.usable.is_empty() {
        return Ok(candidates.usable);
    }
    let message = match candidates.denied {
        Some(Denied { access, class }) => format!("{callee} has {access} access in `{class}`"),
        None => format!("cannot find {callee} with {argument_count} argument(s)"),
    };
    Err(Diagnostic::semantic(callee.name.span, message).into())
}

/// A method that overload resolution can select.
pub(super) enum MethodCandidate<'c> {
    /// A method that the source declares, selected from the type `owner`.
    Declared {
        owner: ClassType,
        header: &'c MethodHeader,
    },
    /// A method of a class file, selected from the type `owner`.
    Library {
        owner: ClassType,
        method: &'c MethodRecord,
        /// Whether it has erased types, as a member of a raw type (JLS 25 §4.8).
        is_erased: bool,
        /// Nothing if a parameter is inaccessible, or generic and not erased.
        params: Option<Vec<SourceType>>,
    },
    Inherited(&'static ObjectMethod),
}

impl MethodCandidate<'_> {
    /// The parameter types, or none if they are undecidable.
    fn params(&self) -> &[SourceType] {
        match self {
            MethodCandidate::Declared { header, .. } => &header.source_params,
            MethodCandidate::Library { params, .. } => params.as_deref().unwrap_or_default(),
            MethodCandidate::Inherited(method) => method.params,
        }
    }

    fn owner(&self) -> ClassType {
        match self {
            MethodCandidate::Declared { owner, .. } | MethodCandidate::Library { owner, .. } => {
                *owner
            }
            MethodCandidate::Inherited(_) => ClassType::Object,
        }
    }

    /// The descriptor of a method that a class other than `Object` declares.
    fn descriptor(&self) -> Option<&str> {
        match self {
            MethodCandidate::Declared { header, .. } => Some(&header.descriptor),
            MethodCandidate::Library { method, .. } => Some(&method.descriptor),
            MethodCandidate::Inherited(_) => None,
        }
    }

    /// Whether both are one method, perhaps selected from different classes. Each class
    /// file has one record.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                MethodCandidate::Declared { header, .. },
                MethodCandidate::Declared { header: other, .. },
            ) => std::ptr::eq(*header, *other),
            (
                MethodCandidate::Library { method, .. },
                MethodCandidate::Library { method: other, .. },
            ) => std::ptr::eq(*method, *other),
            _ => false,
        }
    }

    pub(super) fn is_protected(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.visibility == Visibility::Protected,
            MethodCandidate::Library { method, .. } => method.flags & ACC_PROTECTED != 0,
            MethodCandidate::Inherited(method) => method.is_protected,
        }
    }

    fn is_undecidable(&self) -> bool {
        matches!(self, MethodCandidate::Library { params: None, .. })
    }

    fn is_variable_arity(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.is_variable_arity,
            MethodCandidate::Library { method, .. } => method.is_variable_arity(),
            MethodCandidate::Inherited(_) => false,
        }
    }

    fn is_potentially_applicable(&self, argument_count: usize) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => {
                header.is_potentially_applicable(argument_count)
            }
            MethodCandidate::Library { method, .. } => {
                method.is_potentially_applicable(argument_count)
            }
            MethodCandidate::Inherited(method) => method.params.len() == argument_count,
        }
    }

    /// The type of the parameter for the argument at `position`.
    fn parameter_type(&self, position: usize, phase: Phase) -> SourceType {
        match phase {
            Phase::Strict | Phase::Loose => self.params()[position],
            Phase::VariableArity => variable_arity_type(self.params(), position),
        }
    }

    /// Whether this candidate is applicable to the arguments in `phase`.
    fn is_applicable(
        &self,
        classes: &ClassTable<'_>,
        operands: &[Operand],
        phase: Phase,
    ) -> Result<bool, LibraryError> {
        let count = argument_count(operands);
        let fits = match phase {
            Phase::Strict | Phase::Loose => count == self.params().len(),
            Phase::VariableArity => {
                self.is_variable_arity() && self.is_potentially_applicable(count)
            }
        };
        if !fits {
            return Ok(false);
        }
        for operand in operands {
            let param = self.parameter_type(operand.position, phase);
            let converts = match phase {
                Phase::Strict => is_strict_applicable(classes, operand.ty, param)?,
                Phase::Loose | Phase::VariableArity => {
                    is_loosely_applicable(classes, operand.ty, param)?
                }
            };
            if !converts {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether this candidate is more specific than `other`, or as specific, for `count`
    /// arguments (JLS 25 §15.12.2.5). Both are applicable in `phase`. Nothing if the class
    /// files leave it open.
    fn is_more_specific(
        &self,
        classes: &ClassTable<'_>,
        other: &Self,
        mut count: usize,
        phase: Phase,
    ) -> Result<Option<bool>, LibraryError> {
        if phase == Phase::VariableArity && other.params().len() == count + 1 {
            count += 1;
        }
        let mut is_decided = true;
        for position in 0..count {
            let from = self.parameter_type(position, phase);
            let to = other.parameter_type(position, phase);
            let is_as_specific = if from.is_reference() && to.is_reference() {
                is_subtype(classes, from, to)?
            } else {
                Some(is_strict_applicable(classes, from, to)?)
            };
            match is_as_specific {
                Some(true) => {}
                Some(false) => return Ok(Some(false)),
                None => is_decided = false,
            }
        }
        Ok(is_decided.then_some(true))
    }

    fn is_abstract(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.is_abstract,
            MethodCandidate::Library { method, .. } => method.is_abstract(),
            MethodCandidate::Inherited(_) => false,
        }
    }

    /// The binary names of the exceptions that the method declares.
    fn exceptions(&self) -> Vec<&str> {
        match self {
            MethodCandidate::Declared { header, .. } => as_strs(&header.exceptions),
            MethodCandidate::Library { method, .. } => as_strs(&method.exceptions),
            MethodCandidate::Inherited(method) => method.exceptions.to_vec(),
        }
    }

    fn is_void(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.return_type.is_void(),
            MethodCandidate::Library { method, .. } => method.signature.result.is_none(),
            MethodCandidate::Inherited(method) => method.is_void,
        }
    }

    fn is_private(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.visibility == Visibility::Private,
            MethodCandidate::Library { method, .. } => method.flags & ACC_PRIVATE != 0,
            MethodCandidate::Inherited(_) => false,
        }
    }

    fn is_static(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.is_static,
            MethodCandidate::Library { method, .. } => method.is_static(),
            MethodCandidate::Inherited(_) => false,
        }
    }

    fn is_signature_polymorphic(&self, classes: &ClassTable<'_>) -> Result<bool, LibraryError> {
        let MethodCandidate::Library { owner, method, .. } = self else {
            return Ok(false);
        };
        let owner = classes.record(*owner)?;
        Ok(owner.is_some_and(|it| is_signature_polymorphic(it, method)))
    }
}

/// An expression whose value an argument can have.
struct Operand {
    /// The position of the argument.
    position: usize,
    /// The operand, with parentheses around it.
    expr: ExprId,
    ty: SourceType,
}

/// The number of the arguments that have these operands. Each has at least one.
fn argument_count(operands: &[Operand]) -> usize {
    operands.last().map_or(0, |it| it.position + 1)
}

/// The type that a descriptor names for `ty`, with `Serializable` in place of the types
/// that only a conditional expression has.
fn named_type(classes: &ClassTable<'_>, ty: SourceType) -> Result<SourceType, LibraryError> {
    let named = |class: ClassType| match class {
        ClassType::Serializable | ClassType::CloneableSerializable => {
            classes.class_type("java/io/Serializable")
        }
        class => Ok(class),
    };
    Ok(match ty {
        SourceType::Class(class, _) => SourceType::class(named(class)?),
        SourceType::Array(array) => match array.element() {
            ArrayElement::Class(class) => SourceType::Array(array.with_element(named(class)?)),
            ArrayElement::Primitive(_) => ty,
        },
        SourceType::Void | SourceType::Null | SourceType::Primitive(_) => ty,
    })
}

/// The context of a call, which gives a signature polymorphic method its result type.
#[derive(Clone, Copy)]
pub(super) enum ResultUse {
    /// The call is a statement, or in the initializer or update of a `for`.
    Discarded,
    /// The call is the operand of a cast to this type.
    Cast(SourceType),
    Value,
}

impl ResultUse {
    fn is_value(self) -> bool {
        !matches!(self, ResultUse::Discarded)
    }

    /// The result type of a call of a method that declares `result` (JLS 25 §15.12.3).
    fn of_polymorphic(self, result: SourceType) -> SourceType {
        match self {
            _ if result != SourceType::object() => result,
            ResultUse::Discarded => SourceType::Void,
            ResultUse::Cast(target) => target,
            ResultUse::Value => result,
        }
    }
}

/// The method that a call selects.
struct Chosen<'c> {
    method: MethodCandidate<'c>,
    /// The other abstract and default methods with its signature that the class inherits.
    others: Vec<MethodCandidate<'c>>,
    phase: Phase,
    /// The type of the call, if the results of `others` have a part in it.
    result: Option<SourceType>,
}

/// How the arguments of a call are matched with the parameters of a method.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// One to one, without boxing and unboxing (JLS 25 §15.12.2.2).
    Strict,
    /// One to one (§15.12.2.3).
    Loose,
    /// The last parameter takes any number of arguments (§15.12.2.4).
    VariableArity,
}

/// The types of the arguments of a call after boxing and unboxing.
struct ArgumentTypes {
    types: Vec<SourceType>,
    is_variable_arity: bool,
}

impl ArgumentTypes {
    /// The arguments for these parameters.
    fn passed_to(self, parameters: &[SourceType]) -> Arguments {
        if !self.is_variable_arity {
            return Arguments::fixed(&self.types, parameters);
        }
        let types = self.types.iter().enumerate();
        Arguments {
            conversions: types
                .map(|(position, &ty)| {
                    let parameter = variable_arity_type(parameters, position);
                    ValueConversion::from_convertible(ty, parameter)
                })
                .collect(),
            is_variable_arity: true,
        }
    }
}

/// The type of the variable arity parameter for the argument at `position` (JLS 25 §15.12.2.4).
fn variable_arity_type(parameters: &[SourceType], position: usize) -> SourceType {
    match parameters.split_last() {
        Some((_, fixed)) if position < fixed.len() => fixed[position],
        Some((SourceType::Array(last), _)) => last.component_type(),
        _ => unreachable!("a variable arity parameter is an array"),
    }
}

impl Chosen<'_> {
    /// One of several inherited methods counts as abstract (JLS 25 §15.12.2.5).
    fn is_abstract(&self) -> bool {
        self.method.is_abstract() || !self.others.is_empty()
    }

    /// The exceptions that the call can throw. One of several inherited methods throws what
    /// each of them permits (JLS 25 §15.12.2.5).
    fn exceptions(&self, classes: &ClassTable<'_>) -> Result<Vec<ClassType>, LibraryError> {
        let mut thrown = Vec::new();
        if self.method.exceptions().is_empty() {
            return Ok(thrown);
        }
        let clauses: Vec<_> = std::iter::once(&self.method)
            .chain(&self.others)
            .map(MethodCandidate::exceptions)
            .collect();
        for (position, clause) in clauses.iter().enumerate() {
            'exceptions: for name in clause {
                let exception = classes.class_type(name)?;
                for (other, clause) in clauses.iter().enumerate() {
                    if other != position && !is_permitted(classes, exception, clause)? {
                        continue 'exceptions;
                    }
                }
                thrown.push(exception);
            }
        }
        Ok(thrown)
    }
}

fn as_strs(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

/// The position of the candidate whose result can take the place of those of all others,
/// which have its parameters, and the type of the call (JLS 25 §15.12.2.5).
fn preferred_candidate(
    classes: &ClassTable<'_>,
    candidates: &[MethodCandidate<'_>],
) -> Result<Option<(usize, SourceType)>, LibraryError> {
    let mut results = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let result = match candidate {
            MethodCandidate::Declared { header, .. } => Some(header.source_return_type),
            MethodCandidate::Library {
                method, is_erased, ..
            } => result_type(classes, method, *is_erased)?,
            MethodCandidate::Inherited(_) => None,
        };
        let Some(result) = result.filter(|_| !candidate.is_static()) else {
            return Ok(None);
        };
        results.push(result);
    }
    match substitutable_result(&results, |a, b| is_subtype(classes, a, b))? {
        Substitutable::At(position) => return Ok(Some((position, results[position]))),
        Substitutable::None => {}
        Substitutable::Undecided => return Ok(None),
    }
    // An unchecked conversion makes a raw result substitutable for one with type arguments
    // (§8.4.5). The arguments can then remain in the type of the call.
    let erased = |a, b| is_reference_subtype(classes, a, b).map(Some);
    Ok(match substitutable_result(&results, erased)? {
        Substitutable::At(position) => {
            let result = results[position].with_arguments(TypeArguments::Unknown);
            Some((position, result))
        }
        Substitutable::None | Substitutable::Undecided => None,
    })
}

/// The first result that can take the place of all others.
enum Substitutable {
    At(usize),
    None,
    /// The class files leave it open.
    Undecided,
}

fn substitutable_result(
    results: &[SourceType],
    is_subtype: impl Fn(SourceType, SourceType) -> Result<Option<bool>, LibraryError>,
) -> Result<Substitutable, LibraryError> {
    let mut found = Substitutable::None;
    'results: for (position, &result) in results.iter().enumerate() {
        let mut is_decided = true;
        for &other in results {
            let is_substitutable = if other.is_reference() {
                is_subtype(result, other)?
            } else {
                Some(result == other)
            };
            match is_substitutable {
                Some(true) => {}
                Some(false) => continue 'results,
                None => is_decided = false,
            }
        }
        if is_decided {
            return Ok(Substitutable::At(position));
        }
        found = Substitutable::Undecided;
    }
    Ok(found)
}

/// An instance method of `java.lang.Object`.
pub(in crate::sema) struct ObjectMethod {
    pub(in crate::sema) name: &'static str,
    pub(in crate::sema) params: &'static [SourceType],
    pub(in crate::sema) is_void: bool,
    /// Whether the method is `protected`. Then a class can call it only through
    /// its own type.
    pub(in crate::sema) is_protected: bool,
    /// The binary names of the exceptions that the method declares.
    pub(in crate::sema) exceptions: &'static [&'static str],
    pub(in crate::sema) call: ObjectMethodCall,
}

pub(in crate::sema) enum ObjectMethodCall {
    Supported { return_type: SourceType },
    Unsupported,
}

impl ObjectMethod {
    const fn supported(
        name: &'static str,
        params: &'static [SourceType],
        return_type: SourceType,
    ) -> Self {
        Self {
            name,
            params,
            is_void: false,
            is_protected: false,
            exceptions: &[],
            call: ObjectMethodCall::Supported { return_type },
        }
    }

    const fn unsupported(name: &'static str, is_void: bool) -> Self {
        Self {
            name,
            params: &[],
            is_void,
            is_protected: false,
            exceptions: &[],
            call: ObjectMethodCall::Unsupported,
        }
    }

    const fn wait(params: &'static [SourceType]) -> Self {
        Self {
            name: "wait",
            params,
            is_void: true,
            is_protected: false,
            exceptions: &["java/lang/InterruptedException"],
            call: ObjectMethodCall::Supported {
                return_type: SourceType::Void,
            },
        }
    }

    const fn protected(
        name: &'static str,
        return_type: SourceType,
        exceptions: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            params: &[],
            is_void: matches!(return_type, SourceType::Void),
            is_protected: true,
            exceptions,
            call: ObjectMethodCall::Supported { return_type },
        }
    }
}

pub(in crate::sema) static OBJECT_METHODS: [ObjectMethod; 11] = [
    ObjectMethod::supported("toString", &[], SourceType::class(ClassType::String)),
    ObjectMethod::supported(
        "equals",
        &[SourceType::class(ClassType::Object)],
        SourceType::Primitive(PrimitiveType::Boolean),
    ),
    ObjectMethod::supported("hashCode", &[], SourceType::Primitive(PrimitiveType::Int)),
    ObjectMethod::unsupported("getClass", false),
    ObjectMethod::unsupported("notify", true),
    ObjectMethod::unsupported("notifyAll", true),
    ObjectMethod::wait(&[]),
    ObjectMethod::wait(&[SourceType::Primitive(PrimitiveType::Long)]),
    ObjectMethod::wait(&[
        SourceType::Primitive(PrimitiveType::Long),
        SourceType::Primitive(PrimitiveType::Int),
    ]),
    ObjectMethod::protected(
        "clone",
        SourceType::class(ClassType::Object),
        &["java/lang/CloneNotSupportedException"],
    ),
    ObjectMethod::protected("finalize", SourceType::Void, &[JAVA_LANG_THROWABLE]),
];

enum OverloadError {
    NoneApplicable,
    /// The candidates at these positions are the most specific ones and have the same
    /// parameter types.
    SameParameters(usize, usize),
    Ambiguous,
    /// The class files leave open which candidate is the most specific one.
    Undecided,
}

/// The position of the most specific candidate that is applicable in `phase`, the only one
/// than which no other is strictly more specific (JLS 25 §15.12.2.5). It need not be more
/// specific than all others, as the relation is not transitive for variable arity.
fn most_specific(
    classes: &ClassTable<'_>,
    candidates: &[MethodCandidate<'_>],
    operands: &[Operand],
    phase: Phase,
) -> Result<Result<usize, OverloadError>, LibraryError> {
    let mut applicable = Vec::new();
    for (position, candidate) in candidates.iter().enumerate() {
        if candidate.is_applicable(classes, operands, phase)? {
            applicable.push(position);
        }
    }
    match applicable[..] {
        [] => return Ok(Err(OverloadError::NoneApplicable)),
        [only] => return Ok(Ok(only)),
        _ => {}
    }
    let count = argument_count(operands);
    let mut best = Vec::new();
    for &position in &applicable {
        let candidate = &candidates[position];
        let mut is_maximal = true;
        for &other in &applicable {
            let other = &candidates[other];
            let is_as_specific = candidate.is_more_specific(classes, other, count, phase)?;
            if is_as_specific == Some(true) {
                continue;
            }
            match other.is_more_specific(classes, candidate, count, phase)? {
                Some(false) => {}
                Some(true) if is_as_specific.is_some() => is_maximal = false,
                _ => return Ok(Err(OverloadError::Undecided)),
            }
        }
        if is_maximal {
            best.push(position);
        }
    }
    let params = |position: usize| candidates[position].params();
    Ok(match best[..] {
        [position] => Ok(position),
        [first, second, ..] if best.iter().all(|&it| params(it) == params(first)) => {
            Err(OverloadError::SameParameters(first, second))
        }
        _ => Err(OverloadError::Ambiguous),
    })
}

/// Whether an expression is `this` without a class name, parenthesized or not.
fn is_this(exprs: &ExprArena, expr: ExprId) -> bool {
    matches!(exprs[exprs.unwrap_parens(expr)], ExprKind::This(None))
}

/// Check that `new` does not create an instance of an abstract class (JLS 25 §15.9.1).
fn require_instantiable(
    class: &ClassFileRecord,
    name: &Name,
    caller: ConstructorCaller,
) -> SemaResult<()> {
    if caller == ConstructorCaller::Creation && is_abstract(class) {
        let message = format!("`{}` is abstract and cannot be instantiated", name.text);
        return Err(Diagnostic::semantic(name.span, message).into());
    }
    Ok(())
}
