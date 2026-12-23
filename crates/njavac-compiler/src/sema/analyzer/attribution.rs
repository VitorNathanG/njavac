use crate::ast::{
    BinOp, ClassId, ClassTable, ClassType, CmpOp, ExprArena, ExprId, ExprKind, LogOp, Name,
    NewArrayExpr, NewArrayKind, NewObjectExpr, PrimitiveType, Type, TypeSyntax, UnaryOp,
};
use std::borrow::Cow;
use std::fmt;

use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::library::{ACC_STATIC, JAVA_LANG_STRING, LibraryError, MethodRecord};
use crate::span::Span;

use super::super::constants::{
    BooleanFlow, CompileConstant, ConcatFact, ConstantFact, PrimitiveConstant, eval_boolean_flow,
    eval_constant,
};
use super::super::library_member::{
    find_constructors, find_field, find_methods, is_abstract, parameter_types, result_type,
    throws_checked,
};
use super::super::subtyping::{
    Support, conditional_reference_type, could_box, is_castable, is_interface,
    is_reference_subtype, is_strict_applicable, is_wrapper, reference_comparison, uses_library,
};
use super::super::{
    BinaryExpressionFacts, CONSTRUCTOR_NAME, CallReceiver, CompoundAssignmentFacts,
    ConditionalFacts, ConstructorId, Conversion, DirectAttribution, ExprFacts, FieldAccess,
    FieldId, LibraryFieldId, MethodHeader, ResolvedCall, ResolvedInvocation, ResolvedVar,
    ValueConversion, binary_promote, conditional_numeric_type, is_implicit_constant_narrowing,
    is_integral, is_numeric, resolve_type, select_chain_root, unary_promote,
};
use super::{ActiveTarget, BoolFlowState, DaDuState, MethodAnalyzer, intersect};

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    fn eval_expr_facts(
        &self,
        exprs: &ExprArena,
        expr: ExprId,
        ty: Type,
    ) -> (ConstantFact, BooleanFlow) {
        let constant = eval_constant(
            exprs,
            expr,
            ty,
            &|child| self.expr_facts.constant_fact(child),
            &|span| match self.resolutions.get(&span) {
                Some(ResolvedVar::Local(id)) => self.locals[id.0].constant.clone(),
                Some(ResolvedVar::Field {
                    id,
                    access: FieldAccess::Direct,
                    ..
                }) => self.class.fields[id.index()].constant_value.clone(),
                Some(&ResolvedVar::LibraryField {
                    id,
                    access: FieldAccess::Direct,
                }) => self.expr_facts.library_field(id).constant.clone(),
                // JLS 25 §15.29 admits only simple names and `TypeName.Identifier`.
                Some(
                    ResolvedVar::Field {
                        access: FieldAccess::Expression,
                        ..
                    }
                    | ResolvedVar::LibraryField {
                        access: FieldAccess::Expression,
                        ..
                    },
                )
                | None => None,
            },
        );
        let flow = eval_boolean_flow(exprs, expr, ty, constant.primitive(), &|child| {
            self.expr_facts.boolean_flow(child)
        });
        (constant, flow)
    }

    fn record_expr_facts(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
        ty: Type,
        attribution: DirectAttribution,
    ) -> (ConstantFact, BooleanFlow) {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts
            .record_expr(expr, ty, attribution, constant.clone(), flow);
        (constant, flow)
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
    ) -> SemaResult<Type> {
        let (ty, _) = self.validate_expr(expr, span, exprs, false)?;
        Ok(ty)
    }

    /// Record a call whose expression has type `ty`.
    fn record_call(&mut self, expr: ExprId, ty: Type, call: ResolvedCall, exprs: &ExprArena) {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts.record_call(expr, ty, call, constant, flow);
    }

    fn record_method_call(&mut self, expr: ExprId, call: ResolvedCall, exprs: &ExprArena) -> Type {
        let return_type = call.invocation().return_type();
        self.record_call(expr, return_type, call, exprs);
        return_type
    }

    fn resolve_target(
        &mut self,
        target: ExprId,
        span: Span,
        exprs: &ExprArena,
        is_simple_assign: bool,
    ) -> SemaResult<ActiveTarget> {
        let inner = exprs.unwrap_parens(target);
        match &exprs[inner] {
            ExprKind::Name(name) => {
                if let Some(local) = self.lookup_local(&name.text) {
                    self.record_var_resolution(name.span, ResolvedVar::Local(local.id));
                    return Ok(ActiveTarget::Local(local));
                }
                if let Some(fid) = self.lookup_field(&name.text) {
                    self.check_unqualified_field_context(fid, name.span, is_simple_assign)?;
                    if !is_simple_assign {
                        self.check_unqualified_field_order(fid, name.span)?;
                    }
                    self.record_var_resolution(
                        name.span,
                        ResolvedVar::Field {
                            id: fid,
                            owner: self.class.this_class(),
                            access: FieldAccess::Direct,
                        },
                    );
                    return Ok(ActiveTarget::Field {
                        id: fid,
                        qualified: false,
                    });
                }
                self.resolve_imported_field(name)
            }
            ExprKind::Select { qualifier, name } => {
                self.resolve_select_target(*qualifier, name, span, exprs, is_simple_assign)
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
        qualifier: ExprId,
        name: &Name,
        span: Span,
        exprs: &ExprArena,
        is_simple_assign: bool,
    ) -> SemaResult<ActiveTarget> {
        if let Some((class, part)) = self.resolve_qualifier_class(qualifier, exprs)?
            && part == qualifier
        {
            return match class {
                ClassType::Source(class) => {
                    let id = self.resolve_class_field(class, name)?;
                    Ok(ActiveTarget::Field {
                        id,
                        qualified: true,
                    })
                }
                _ => self
                    .resolve_library_field(class, name, FieldAccess::Direct)
                    .map(ActiveTarget::LibraryField),
            };
        }
        let is_this = is_this(exprs, qualifier);
        let early_construction = self.early_construction;
        // The target of a simple assignment may name `this` before the
        // constructor call returns. No frame is recorded for such a qualifier.
        self.early_construction &= !(is_this && is_simple_assign);
        let receiver = self.validate_expr_value(qualifier, span, exprs);
        self.early_construction = early_construction;
        let receiver = receiver?;
        self.require_accessible_type(receiver, name)?;
        if let Type::Class(ClassType::Source(class)) = receiver {
            let id = self.resolve_member_field(class, name, FieldAccess::Expression)?;
            if is_this {
                self.check_early_assignment(id, name.span)?;
            }
            return Ok(ActiveTarget::Field {
                id,
                qualified: !is_this,
            });
        }
        if let Type::Class(class @ (ClassType::String | ClassType::Library(_))) = receiver {
            return self
                .resolve_library_field(class, name, FieldAccess::Expression)
                .map(ActiveTarget::LibraryField);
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
                self.class.scope.resolve_qualifier(exprs, chain).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Check that members of a value of type `ty` can be used (JLS 25 §6.6.1).
    fn require_accessible_type(&self, ty: Type, name: &Name) -> SemaResult<()> {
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

    /// Resolve `name` as a field of a class that is not declared in source.
    fn resolve_library_field(
        &mut self,
        class: ClassType,
        name: &Name,
        access: FieldAccess,
    ) -> SemaResult<LibraryFieldId> {
        let Some(id) = self.class.scope.library_class(class)? else {
            return Err(Diagnostic::semantic(
                name.span,
                format!("cannot find symbol `{}`", name.text),
            )
            .into());
        };
        let from = self.class.scope.unit.package();
        let field = find_field(self.class.classes, class, id, &name.text, from, name.span)?;
        if access == FieldAccess::Direct && !field.is_static {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "non-static field `{}` cannot be referenced through the class name",
                    name.text
                ),
            )
            .into());
        }
        let id = self.expr_facts.library_field_id(field);
        self.record_var_resolution(name.span, ResolvedVar::LibraryField { id, access });
        Ok(id)
    }

    /// Resolve `name` as a field selected through the name of `class`.
    fn resolve_class_field(&mut self, class: ClassId, name: &Name) -> SemaResult<FieldId> {
        let id = self.resolve_member_field(class, name, FieldAccess::Direct)?;
        if !self.class.fields[id.index()].is_static {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "non-static field `{}` cannot be referenced through the class name",
                    name.text
                ),
            )
            .into());
        }
        Ok(id)
    }

    /// Resolve `name` as a member of `class`.
    fn resolve_member_field(
        &mut self,
        class: ClassId,
        name: &Name,
        access: FieldAccess,
    ) -> SemaResult<FieldId> {
        let members = self.class.members_of(class);
        let Some(&id) = members.field_by_name.get(name.text.as_str()) else {
            return Err(Diagnostic::semantic(
                name.span,
                format!("cannot find symbol `{}`", name.text),
            )
            .into());
        };
        let visibility = self.class.fields[id.index()].visibility;
        if let Some(access) = self.class.denied_access(class, visibility) {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "field `{}` has {access} access in `{}`",
                    name.text,
                    self.class.classes.source_name(class)
                ),
            )
            .into());
        }
        let owner = class;
        self.record_var_resolution(name.span, ResolvedVar::Field { id, owner, access });
        Ok(id)
    }

    pub(super) fn validate_expr(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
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
                    ExprKind::NullLit => Type::Null,
                    ExprKind::CharLit(_) => PrimitiveType::Char.into(),
                    ExprKind::StringLit(_) => Type::string(),
                    _ => unreachable!(),
                };
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::BoolLit(value) => {
                let ty: Type = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                let bool_state = self.const_bool_flow(*value, self.flow.clone());
                Ok((ty, Some(bool_state)))
            }
            ExprKind::Name(name) => {
                let ty = self.read_name(name)?;
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::This => {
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
            ExprKind::Select { .. } | ExprKind::Index { .. } => {
                self.validate_postfix_chain(expr, span, exprs, in_branch_ctx)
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
                let (ty, inner_bool) = self.validate_expr(*inner, span, exprs, in_branch_ctx)?;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                if !ty.is_boolean() {
                    return Ok((ty, None));
                }
                if self.bytecode_reachable && in_branch_ctx {
                    self.expr_facts.copy_frames(expr, *inner);
                }
                Ok((ty, inner_bool))
            }
            ExprKind::Cast { ty, expr: inner } => {
                let source = self.validate_expr_value(*inner, span, exprs)?;
                let target = (*ty).into();
                if could_box(self.class.classes, source, target) {
                    return Err(boxing_unsupported(span));
                }
                if !((is_numeric(source) && is_numeric(target))
                    || (source.is_boolean() && target.is_boolean()))
                {
                    return Err(Diagnostic::semantic(span, "invalid primitive cast").into());
                }
                let attribution = DirectAttribution::Operand(Conversion::new(
                    source.primitive(),
                    target.primitive(),
                ));
                let (constant, flow) = self.record_expr_facts(expr, exprs, target, attribution);
                self.finish_leaf_expr(expr, target, constant, flow, in_branch_ctx, false)
            }
            ExprKind::ReferenceCast { ty, expr: inner } => {
                let ty = self.validate_reference_cast(expr, ty, *inner, span, exprs)?;
                Ok((ty, None))
            }
            ExprKind::InstanceOf { expr: inner, ty } => {
                let attribution = self.validate_instance_of(ty, *inner, span, exprs)?;
                let ty: Type = PrimitiveType::Boolean.into();
                let (constant, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Binary { .. } => self.validate_binary_chain(expr, span, exprs, in_branch_ctx),
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, span, exprs)?;
                let right_ty = self.validate_expr_value(*right, span, exprs)?;
                let attribution = self.validate_compare(*op, left_ty, right_ty, span)?;
                let ty: Type = PrimitiveType::Boolean.into();
                let (constant, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, true)
            }
            ExprKind::Logical { .. } => self.validate_logical(expr, span, exprs, in_branch_ctx),
            ExprKind::Conditional { .. } => {
                self.validate_conditional(expr, span, exprs, in_branch_ctx)
            }
            ExprKind::Assign { .. } => self.validate_assign(expr, span, exprs, in_branch_ctx),
            ExprKind::CompoundAssign { .. } => {
                self.validate_compound_assign(expr, span, exprs, in_branch_ctx)
            }
            ExprKind::Update { target, .. } => self.validate_update(expr, *target, span, exprs),
            ExprKind::Call { target, args } => {
                let return_type = self.validate_call(expr, *target, args, span, exprs, true)?;
                if return_type.is_void() {
                    return Err(Diagnostic::semantic(
                        span,
                        "void expression cannot be used as a value",
                    )
                    .into());
                }
                let constant = self.expr_facts.constant_fact(expr).clone();
                let flow = self.expr_facts.boolean_flow(expr);
                self.finish_leaf_expr(expr, return_type, constant, flow, in_branch_ctx, false)
            }
        }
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
    ) -> SemaResult<Type> {
        let target = resolve_type(&ty.base, ty.dims, ty.span, self.class.scope)?;
        let source = self.validate_expr_value(inner, span, exprs)?;
        if could_box(self.class.classes, source, target) {
            return Err(boxing_unsupported(span));
        }
        self.require_castable(source, target, span)?;
        // The verifier gives `null` no class, so its cast is kept.
        let is_checked =
            source == Type::Null || !is_reference_subtype(self.class.classes, source, target)?;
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
        let target = resolve_type(&ty.base, ty.dims, ty.span, self.class.scope)?;
        self.require_castable(source, target, span)?;
        Ok(DirectAttribution::InstanceOf(target))
    }

    fn require_castable(&self, source: Type, target: Type, span: Span) -> SemaResult<()> {
        let classes = self.class.classes;
        if source.is_reference_or_null() && is_castable(classes, source, target)? {
            return Ok(());
        }
        Err(Diagnostic::semantic(
            span,
            format!(
                "incompatible types: `{}` cannot be converted to `{}`",
                source.source_name(classes),
                target.source_name(classes)
            ),
        )
        .into())
    }

    /// Validate consecutive member selections and array accesses iteratively, so
    /// chain length never adds native recursion.
    fn validate_postfix_chain(
        &mut self,
        root: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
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
        let mut ty = if let Some((class, part)) = class {
            while base != part {
                base = steps.pop().expect("the class name is a part of the chain");
            }
            let step = steps.pop().expect("a field is selected from the class");
            let ExprKind::Select { name, .. } = &exprs[step] else {
                unreachable!("the chain of names has only selections")
            };
            let ty = match class {
                ClassType::Source(class) => {
                    let id = self.resolve_class_field(class, name)?;
                    self.class.fields[id.index()].ty
                }
                _ => {
                    let id = self.resolve_library_field(class, name, FieldAccess::Direct)?;
                    self.expr_facts.library_field(id).ty
                }
            };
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
                (ExprKind::Select { qualifier, name }, Type::Class(ClassType::Source(class))) => {
                    let id = self.resolve_member_field(class, name, FieldAccess::Expression)?;
                    if is_this(exprs, *qualifier) {
                        self.require_field_assigned(id, name.span)?;
                    }
                    let field_ty = self.class.fields[id.index()].ty;
                    self.record_expr_facts(step, exprs, field_ty, DirectAttribution::Leaf);
                    field_ty
                }
                (
                    ExprKind::Select { name, .. },
                    Type::Class(class @ (ClassType::String | ClassType::Library(_))),
                ) => {
                    let id = self.resolve_library_field(class, name, FieldAccess::Expression)?;
                    let field_ty = self.expr_facts.library_field(id).ty;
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
        let flow = self.expr_facts.boolean_flow(root);
        self.finish_leaf_expr(root, ty, constant, flow, in_branch_ctx, false)
    }

    /// Validate `index` against an already attributed array and record the type
    /// of the array access `expr`.
    fn apply_index(
        &mut self,
        expr: ExprId,
        array_ty: Type,
        index: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<Type> {
        let Some(array) = array_ty.as_array() else {
            return Err(Diagnostic::semantic(span, "array required for indexing").into());
        };
        let index_ty = self.validate_expr_value(index, span, exprs)?;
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
    ) -> SemaResult<Type> {
        let dims = match &new_array.kind {
            NewArrayKind::Dims {
                dim_exprs,
                empty_dims,
            } => dim_exprs.len().saturating_add(*empty_dims as usize),
            NewArrayKind::Init { dims, .. } => *dims as usize,
        };
        let ty = resolve_type(&new_array.base, dims, new_array.base_span, self.class.scope)?;
        match &new_array.kind {
            NewArrayKind::Dims { dim_exprs, .. } => {
                for &dim in dim_exprs {
                    let dim_ty = self.validate_expr_value(dim, span, exprs)?;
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
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let (inner_ty, inner_bool) = self.validate_expr(inner, span, exprs, true)?;
        self.require_boolean(inner_ty, span, "unary `!`")?;
        let inner_bool = inner_bool.expect("boolean operand must yield BoolFlowState");
        let ty: Type = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Operand(Conversion::new(
            PrimitiveType::Boolean,
            PrimitiveType::Boolean,
        ));
        let (_, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
        let mut bool_state = BoolFlowState {
            when_true: inner_bool.when_false,
            when_false: inner_bool.when_true,
        };
        if self.bytecode_reachable && flow.code_free().is_none() {
            self.record_bool_frames(expr, flow, &mut bool_state);
        }
        Ok((ty, Some(bool_state)))
    }

    fn validate_unary_non_not(
        &mut self,
        expr: ExprId,
        op: UnaryOp,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let inner_ty = self.validate_expr_value(inner, span, exprs)?;
        match op {
            UnaryOp::Plus => self.require_numeric(inner_ty, span, "unary `+`")?,
            UnaryOp::Neg => self.require_numeric(inner_ty, span, "unary `-`")?,
            UnaryOp::BitNot => self.require_integral(inner_ty, span, "unary `~`")?,
            UnaryOp::Not => unreachable!("handled above"),
        }
        let promoted: Type = unary_promote(inner_ty.primitive()).into();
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
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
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
                    Type::string(),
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
                    Type::string(),
                    attr,
                    fact.clone(),
                    BooleanFlow::Dynamic,
                );
            }
            fact
        }

        let mut work = vec![Work::Eval(root)];
        let mut stack: Vec<(ExprId, Type, ConcatFact, Option<DirectAttribution>)> = Vec::new();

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
                        let (fact, _) =
                            self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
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
                    let (ty, attribution) = self.validate_binary(op, left_ty, right_ty, span)?;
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
                        let (fact, _) = self.record_expr_facts(expr, exprs, ty, attribution);
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                }
            }
        }

        debug_assert_eq!(stack.len(), 1);
        let (root_expr, ty, root_val, root_attr) = stack.pop().expect("missing binary root");
        debug_assert_eq!(root_expr, root);
        let flow = if root_attr.is_some() {
            BooleanFlow::Dynamic
        } else {
            self.expr_facts.boolean_flow(root)
        };
        let constant = flush_pending(self.expr_facts, root, root_val, root_attr);
        self.finish_leaf_expr(root, ty, constant, flow, in_branch_ctx, false)
    }

    fn validate_logical(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::Logical { op, left, right } = exprs[expr] else {
            unreachable!()
        };
        let incoming_reachable = self.bytecode_reachable;
        let (left_ty, left_bool) = self.validate_expr(left, span, exprs, true)?;
        self.require_boolean(left_ty, span, "logical operator")?;
        let left_bool = left_bool.expect("boolean left operand must yield BoolFlowState");
        let left_flow = self.expr_facts.boolean_flow(left);
        let post_left = self.flow.clone();
        let right_in_branch = in_branch_ctx || left_flow.code_free() != Some(op == LogOp::And);

        let BoolFlowState {
            when_true: left_wt,
            when_false: left_wf,
        } = left_bool;
        let (right_entry, right_reachable, short_state) = match op {
            LogOp::And => (
                left_wt,
                incoming_reachable && left_flow.when_true(),
                left_wf,
            ),
            LogOp::Or => (
                left_wf,
                incoming_reachable && left_flow.when_false(),
                left_wt,
            ),
        };
        self.flow = right_entry;
        self.bytecode_reachable = right_reachable;
        let right_res = self.validate_expr(right, span, exprs, right_in_branch);
        self.bytecode_reachable = incoming_reachable;
        let (right_ty, right_bool) = right_res?;
        self.require_boolean(right_ty, span, "logical operator")?;
        let right_bool = right_bool.expect("boolean right operand must yield BoolFlowState");
        let (when_true, when_false) = match op {
            LogOp::And => (
                right_bool.when_true,
                intersect(short_state, &right_bool.when_false, Some(&post_left)),
            ),
            LogOp::Or => (
                intersect(short_state, &right_bool.when_true, Some(&post_left)),
                right_bool.when_false,
            ),
        };

        let ty: Type = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Binary(BinaryExpressionFacts {
            left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            promoted_type: PrimitiveType::Boolean,
        });
        let (constant, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
        let mut bool_state = self.finalize_bool_flow(
            post_left,
            constant,
            BoolFlowState {
                when_true,
                when_false,
            },
        );
        if self.bytecode_reachable && flow.code_free().is_none() && right_in_branch {
            self.record_bool_frames(expr, flow, &mut bool_state);
        }
        Ok((ty, Some(bool_state)))
    }

    fn validate_conditional(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } = exprs[expr]
        else {
            unreachable!()
        };
        let incoming_reachable = self.bytecode_reachable;
        let (cond_ty, cond_bool) = self.validate_expr(cond, span, exprs, true)?;
        self.require_boolean(cond_ty, span, "conditional condition")?;
        let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
        let cond_flow = self.expr_facts.boolean_flow(cond);
        let post_cond = self.flow.clone();

        self.flow = cond_bool.when_true;
        self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
        let then_res = self.validate_expr(then_expr, span, exprs, in_branch_ctx);
        self.bytecode_reachable = incoming_reachable;
        let (then_ty, then_bool) = then_res?;
        let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

        self.bytecode_reachable = incoming_reachable && cond_flow.when_false();
        let else_res = self.validate_expr(else_expr, span, exprs, in_branch_ctx);
        self.bytecode_reachable = incoming_reachable;
        let (else_ty, else_bool) = else_res?;
        let else_after = std::mem::replace(&mut self.flow, DaDuState::entry());

        if then_ty.is_boolean() && else_ty.is_boolean() {
            let then_bool = then_bool.expect("boolean then arm must yield BoolFlowState");
            let else_bool = else_bool.expect("boolean else arm must yield BoolFlowState");
            let when_true = intersect(then_bool.when_true, &else_bool.when_true, Some(&post_cond));
            let when_false = intersect(
                then_bool.when_false,
                &else_bool.when_false,
                Some(&post_cond),
            );
            let ty: Type = PrimitiveType::Boolean.into();
            let facts = ConditionalFacts {
                then_conv: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                else_conv: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            };
            let (constant, flow) =
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Conditional(facts));
            let mut bool_state = self.finalize_bool_flow(
                post_cond,
                constant,
                BoolFlowState {
                    when_true,
                    when_false,
                },
            );
            if self.bytecode_reachable
                && flow.code_free().is_none()
                && (in_branch_ctx || cond_flow == BooleanFlow::Dynamic)
            {
                self.record_bool_frames(expr, flow, &mut bool_state);
            }
            return Ok((ty, Some(bool_state)));
        }

        if is_numeric(then_ty) && is_numeric(else_ty) {
            let t = then_ty.primitive();
            let e = else_ty.primitive();
            let result_prim = conditional_numeric_type(
                t,
                e,
                self.expr_facts.expr_primitive_constant(then_expr),
                self.expr_facts.expr_primitive_constant(else_expr),
            );
            let ty: Type = result_prim.into();
            let facts = ConditionalFacts {
                then_conv: Conversion::new(t, result_prim),
                else_conv: Conversion::new(e, result_prim),
            };
            self.flow = intersect(then_after, &else_after, Some(&post_cond));
            self.record_expr_facts(expr, exprs, ty, DirectAttribution::Conditional(facts));
            if self.bytecode_reachable && cond_flow == BooleanFlow::Dynamic {
                let after_id = self.materialize_frame_locals();
                self.expr_facts.record_same_frame(expr, after_id);
            }
            return Ok((ty, None));
        }

        if then_ty.is_reference_or_null() && else_ty.is_reference_or_null() {
            let ty = conditional_reference_type(self.class.classes, then_ty, else_ty)?;
            let Some(ty) = ty else {
                return Err(Diagnostic::unsupported_semantic(
                    span,
                    "a conditional expression over unrelated library types is unsupported",
                )
                .into());
            };
            self.flow = intersect(then_after, &else_after, Some(&post_cond));
            self.record_expr_facts(expr, exprs, ty, DirectAttribution::RefConditional);
            if self.bytecode_reachable && cond_flow == BooleanFlow::Dynamic {
                let after_id = self.materialize_frame_locals();
                self.expr_facts.record_same_frame(expr, after_id);
            }
            return Ok((ty, None));
        }

        Err(Diagnostic::unsupported_semantic(
            span,
            "conditional expression requires matching boolean, numeric, or reference arms",
        )
        .into())
    }

    fn validate_assign(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::Assign { target, value } = exprs[expr] else {
            unreachable!()
        };
        let var = self.resolve_target(target, span, exprs, true)?;
        self.require_target_writable(var, span)?;
        let target_ty = self.target_type(var);
        let source_ty = self.validate_expr_value(value, span, exprs)?;
        let conversion = self.require_assignable(target_ty, source_ty, value, span)?;
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        let (constant, flow) = self.record_expr_facts(
            expr,
            exprs,
            target_ty,
            DirectAttribution::Assign(conversion),
        );
        self.finish_leaf_expr(expr, target_ty, constant, flow, in_branch_ctx, false)
    }

    fn validate_compound_assign(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::CompoundAssign { op, target, value } = exprs[expr] else {
            unreachable!()
        };
        let var = self.resolve_target(target, span, exprs, false)?;
        self.require_target_writable(var, span)?;
        self.require_target_assigned(var, span)?;
        let target_ty = self.target_type(var);
        let source_ty = self.validate_expr_value(value, span, exprs)?;
        let attribution = if target_ty.as_primitive().is_none() {
            let classes = self.class.classes;
            let is_unsupported = if op == BinOp::Add && uses_library(target_ty) {
                is_wrapper(classes, target_ty) || is_interface(classes, target_ty)
            } else {
                is_wrapper(classes, target_ty) || is_wrapper(classes, source_ty)
            };
            if op == BinOp::Add
                && (target_ty.is_string()
                    || (source_ty.is_string()
                        && !uses_library(target_ty)
                        && is_strict_applicable(classes, source_ty, target_ty)?))
            {
                DirectAttribution::StringConcat
            } else if is_unsupported {
                return Err(Diagnostic::unsupported_semantic(
                    span,
                    "this compound assignment to a library type is unsupported",
                )
                .into());
            } else {
                return Err(
                    Diagnostic::semantic(span, "invalid compound assignment operands").into(),
                );
            }
        } else {
            DirectAttribution::Compound(self.require_compound(op, target_ty, source_ty, span)?)
        };
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        let (constant, flow) = self.record_expr_facts(expr, exprs, target_ty, attribution);
        self.finish_leaf_expr(expr, target_ty, constant, flow, in_branch_ctx, false)
    }

    fn validate_update(
        &mut self,
        expr: ExprId,
        target: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        let var = self.resolve_target(target, span, exprs, false)?;
        self.require_target_writable(var, span)?;
        self.require_target_assigned(var, span)?;
        let target_ty = self.target_type(var);
        self.require_numeric(target_ty, span, "increment/decrement operator")?;
        self.require_target_blank_final_unassigned(var, span)?;
        let target_prim = target_ty.primitive();
        let conversion = Conversion::new(unary_promote(target_prim), target_prim);
        self.record_blank_final_assign(var, span);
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
            self.flow = intersect(
                structural.when_true.clone(),
                &structural.when_false,
                Some(&incoming),
            );
            structural
        }
    }

    fn finish_leaf_expr(
        &mut self,
        expr: ExprId,
        ty: Type,
        constant: ConstantFact,
        flow: BooleanFlow,
        in_branch_ctx: bool,
        always_materialize: bool,
    ) -> SemaResult<(Type, Option<BoolFlowState>)> {
        if !ty.is_boolean() {
            return Ok((ty, None));
        }
        if let ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(v))) =
            constant
        {
            let bool_state = self.const_bool_flow(v, self.flow.clone());
            return Ok((ty, Some(bool_state)));
        }
        if self.bytecode_reachable
            && flow.code_free().is_none()
            && (in_branch_ctx || always_materialize)
        {
            let id = self.materialize_frame_locals();
            self.expr_facts.record_same_frame(expr, id);
        }
        let after = self.flow.clone();
        Ok((
            ty,
            Some(BoolFlowState {
                when_true: after.clone(),
                when_false: after,
            }),
        ))
    }

    /// The methods named `name` that a call with `argument_count` arguments on
    /// `class` can select (JLS 25 §15.12.2.1), apart from their accessibility.
    fn method_candidates(
        &self,
        class: ClassType,
        name: &Name,
        argument_count: usize,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        let mut candidates = Vec::new();
        if let ClassType::Source(class) = class {
            let members = self.class.members_of(class);
            let declared = members.methods_by_name.get(name.text.as_str());
            candidates.extend(
                declared
                    .into_iter()
                    .flatten()
                    .map(|id| MethodCandidate::Declared {
                        owner: class,
                        header: &members.method_headers[id.index()],
                    }),
            );
        } else if let Some(id) = self.class.scope.library_class(class)? {
            let from = self.class.scope.unit.package();
            let methods = find_methods(self.class.classes, id, &name.text, argument_count, from)?;
            candidates = self.library_candidates(class, methods)?;
        }
        let declared_count = candidates.len();
        for method in OBJECT_METHODS.iter() {
            let is_overridden = candidates[..declared_count]
                .iter()
                .any(|it| !it.is_undecidable() && it.params() == method.params);
            if method.name == name.text && method.params.len() == argument_count && !is_overridden {
                candidates.push(MethodCandidate::Inherited(method));
            }
        }
        Ok(candidates)
    }

    /// Whether the analyzed class has a method `name`, which shadows the imported ones
    /// (JLS 25 §15.12.1).
    fn has_own_method(&self, name: &str) -> bool {
        self.class.members.methods_by_name.contains_key(name)
            || OBJECT_METHODS.iter().any(|method| method.name == name)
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
        let mut candidates: Vec<MethodCandidate<'c>> = Vec::new();
        for is_by_name in [true, false] {
            let by_name = candidates.len();
            for import in self.class.scope.unit.static_imports(&name.text, is_by_name) {
                for method in self.static_methods(import.class, name, argument_count)? {
                    let is_repeated = candidates.iter().any(|known| known.is_same(&method));
                    let is_shadowed = candidates[..by_name].iter().any(|known| {
                        !known.is_undecidable()
                            && !method.is_undecidable()
                            && known.params() == method.params()
                    });
                    if !is_repeated && !is_shadowed {
                        candidates.push(method);
                    }
                }
            }
        }
        Ok(candidates)
    }

    /// The static methods `name` of `owner` that the unit can import.
    fn static_methods(
        &self,
        owner: ClassType,
        name: &Name,
        argument_count: usize,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        let scope = self.class.scope;
        if let ClassType::Source(class) = owner {
            let members = self.class.members_of(class);
            let declared = members.methods_by_name.get(name.text.as_str());
            return Ok(declared
                .into_iter()
                .flatten()
                .map(|id| &members.method_headers[id.index()])
                .filter(|header| {
                    header.is_static
                        && header.params.len() == argument_count
                        && scope.can_import(class, header.visibility)
                })
                .map(|header| MethodCandidate::Declared {
                    owner: class,
                    header,
                })
                .collect());
        }
        let Some(class) = scope.library_class(owner)? else {
            return Ok(Vec::new());
        };
        let mut methods = find_methods(
            self.class.classes,
            class,
            &name.text,
            argument_count,
            scope.unit.package(),
        )?;
        methods.retain(|method| method.is_static());
        self.library_candidates(owner, methods)
    }

    fn library_candidates(
        &self,
        owner: ClassType,
        methods: Vec<&'c MethodRecord>,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        let candidates = methods.into_iter().map(|method| {
            Ok(MethodCandidate::Library {
                owner,
                method,
                params: parameter_types(self.class.classes, method)?,
            })
        });
        candidates.collect()
    }

    /// The access that keeps the analyzed class from selecting `candidate`
    /// through a value of `class`, with the class that restricts it.
    fn denied_access(
        &self,
        candidate: &MethodCandidate<'_>,
        class: Option<ClassId>,
    ) -> Option<(&'static str, String)> {
        match candidate {
            MethodCandidate::Library { .. } => None,
            MethodCandidate::Declared { owner, header } => {
                let access = self.class.denied_access(*owner, header.visibility)?;
                Some((access, self.class.classes.source_name(*owner)))
            }
            MethodCandidate::Inherited(method) => (method.is_protected
                && class != Some(self.class.this_class()))
            .then(|| ("protected", "java.lang.Object".to_owned())),
        }
    }

    /// Validate the arguments and select the most specific applicable candidate
    /// that is accessible.
    fn select_candidate(
        &mut self,
        candidates: Vec<MethodCandidate<'c>>,
        callee: Callee<'_>,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> SemaResult<(MethodCandidate<'c>, Vec<Type>)> {
        let candidates = self.accessible_candidates(candidates, callee, args.len())?;
        if in_value_context && candidates.iter().all(MethodCandidate::is_void) {
            return Err(
                Diagnostic::semantic(span, "void expression cannot be used as a value").into(),
            );
        }
        let mut arg_types = Vec::with_capacity(args.len());
        for &arg in args {
            arg_types.push(self.validate_expr_value(arg, span, exprs)?);
        }
        let chosen = self.select_overload(candidates, callee, &arg_types)?;
        Ok((chosen, arg_types))
    }

    /// Outside `select_candidate`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn accessible_candidates(
        &self,
        mut candidates: Vec<MethodCandidate<'c>>,
        callee: Callee<'_>,
        argument_count: usize,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        candidates.retain(|candidate| candidate.accepts(argument_count));
        let mut denied = None;
        candidates.retain(|candidate| {
            let access = self.denied_access(candidate, callee.class);
            let is_accessible = access.is_none();
            denied = denied.take().or(access);
            is_accessible
        });
        if candidates.is_empty() {
            let message = match denied {
                Some((access, owner)) => format!("{callee} has {access} access in `{owner}`"),
                None => format!("cannot find {callee} with {argument_count} argument(s)"),
            };
            return Err(Diagnostic::semantic(callee.name.span, message).into());
        }
        Ok(candidates)
    }

    /// Outside `select_candidate`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn select_overload(
        &self,
        mut candidates: Vec<MethodCandidate<'c>>,
        callee: Callee<'_>,
        arg_types: &[Type],
    ) -> SemaResult<MethodCandidate<'c>> {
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
        match select_strict_overload(classes, &candidates, arg_types)? {
            Ok(chosen) => Ok(candidates.swap_remove(chosen)),
            Err(OverloadError::NoneApplicable) => {
                for candidate in &candidates {
                    if candidate.is_loosely_applicable(classes, arg_types)? {
                        return Err(unsupported("boxing or variable arity").into());
                    }
                }
                Err(Diagnostic::semantic(
                    callee.name.span,
                    format!("no suitable overload found for {callee}"),
                )
                .into())
            }
            // Imports can give equal signatures of different classes.
            Err(OverloadError::SameParameters(first, second))
                if candidates[first].owner() == candidates[second].owner() =>
            {
                Err(unsupported("a repeated declaration").into())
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

    fn resolve_method_call(
        &mut self,
        qualifier: MethodQualifier,
        name: &Name,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> SemaResult<ResolvedCall> {
        let class = match qualifier {
            MethodQualifier::None => ClassType::Source(self.class.this_class()),
            MethodQualifier::ClassName(class) | MethodQualifier::Expression(Type::Class(class)) => {
                class
            }
            // The members of an array are those of `Object`, apart from its own.
            MethodQualifier::Expression(_) => ClassType::Object,
        };
        let is_imported = matches!(qualifier, MethodQualifier::None)
            && self.class.scope.unit.has_static_imports()
            && !self.has_own_method(&name.text);
        let candidates = if is_imported {
            self.imported_candidates(name, args.len())?
        } else {
            self.method_candidates(class, name, args.len())?
        };
        let callee = Callee {
            kind: "method",
            class: match class {
                ClassType::Source(class) => Some(class),
                _ => None,
            },
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, in_value_context)?;

        let library_result = match &chosen {
            MethodCandidate::Library { method, .. } => {
                let result = result_type(self.class.classes, method)?;
                Some(result.ok_or_else(|| {
                    Diagnostic::unsupported_semantic(
                        name.span,
                        format!("the result or declaration of {callee} is unsupported"),
                    )
                })?)
            }
            _ => None,
        };
        let receiver = match (qualifier, chosen.is_static()) {
            (MethodQualifier::None | MethodQualifier::ClassName(_), true) => CallReceiver::None,
            // JLS 25 §15.12.3
            (MethodQualifier::Expression(ty), true) if is_interface(self.class.classes, ty) => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("static {callee} of an interface can be called only through its name"),
                )
                .into());
            }
            (MethodQualifier::Expression(_), true) => CallReceiver::DiscardedQualifier,
            (MethodQualifier::Expression(_), false) => CallReceiver::Qualifier,
            (MethodQualifier::None, false) if self.early_construction => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("{callee} cannot be called before the constructor call returns"),
                )
                .into());
            }
            (MethodQualifier::None, false) if self.has_this => CallReceiver::This,
            (MethodQualifier::None | MethodQualifier::ClassName(_), false) => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("non-static {callee} cannot be referenced from a static context"),
                )
                .into());
            }
        };
        let classes = self.class.classes;
        let (owner, member, params, return_type) = match chosen {
            MethodCandidate::Declared { owner, header } => {
                return Ok(ResolvedCall::declared(
                    classes, owner, receiver, header, &arg_types,
                ));
            }
            MethodCandidate::Library {
                owner,
                method,
                params,
            } => {
                if throws_checked(classes, method)? {
                    return Err(unreported_exception(callee).into());
                }
                let result = library_result.expect("the result of a library method is known");
                let params = params.expect("a chosen method has known parameters");
                (owner, Cow::Owned(method.name.clone()), params, result)
            }
            MethodCandidate::Inherited(method) => match method.call {
                ObjectMethodCall::Supported { return_type } => {
                    let params = method.params.to_vec();
                    let member = Cow::Borrowed(method.name);
                    // Each interface has the public methods of `Object` (JLS 25 §9.2).
                    let owner = if is_interface(classes, Type::Class(class)) {
                        class
                    } else {
                        ClassType::Object
                    };
                    (owner, member, params, return_type)
                }
                ObjectMethodCall::Unsupported => {
                    return Err(Diagnostic::unsupported_semantic(
                        name.span,
                        format!("`java.lang.Object` {callee} is unsupported"),
                    )
                    .into());
                }
                ObjectMethodCall::Throws => return Err(unreported_exception(callee).into()),
            },
        };
        let invocation = ResolvedInvocation::new(classes, owner, member, params, return_type);
        Ok(ResolvedCall::new(receiver, invocation, &arg_types))
    }

    /// Select a constructor of a library class.
    /// Outside `validate_new_object`, whose stack frame repeats for nested creations.
    #[inline(never)]
    fn select_library_constructor(
        &mut self,
        class: ClassType,
        name: &Name,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ResolvedCall> {
        let classes = self.class.classes;
        let id = match class {
            ClassType::Library(id) => id,
            _ => classes.library().require(JAVA_LANG_STRING)?,
        };
        let record = classes.library().record(id);
        let own_entry = record.own_inner_class();
        if own_entry.is_some_and(|it| it.flags & ACC_STATIC == 0) {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "`{}` is an inner class, which needs an enclosing instance",
                    name.text
                ),
            )
            .into());
        }
        if is_abstract(record) {
            return Err(Diagnostic::semantic(
                name.span,
                format!("`{}` is abstract and cannot be instantiated", name.text),
            )
            .into());
        }
        let constructors =
            find_constructors(classes, id, args.len(), self.class.scope.unit.package());
        let candidates = self.library_candidates(class, constructors)?;
        let callee = Callee {
            kind: "constructor",
            class: None,
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, false)?;
        let MethodCandidate::Library { method, params, .. } = chosen else {
            unreachable!("the candidates are constructors of a library class")
        };
        if method.preview {
            return Err(Diagnostic::unsupported_semantic(
                name.span,
                format!("the preview {callee} is unsupported"),
            )
            .into());
        }
        if throws_checked(classes, method)? {
            return Err(unreported_exception(callee).into());
        }
        let params = params.expect("a chosen constructor has known parameters");
        let invocation =
            ResolvedInvocation::new(classes, class, CONSTRUCTOR_NAME, params, Type::Void);
        Ok(ResolvedCall::new(
            CallReceiver::NewObject,
            invocation,
            &arg_types,
        ))
    }

    /// Validate the arguments and select a constructor of `class`. Return its
    /// identifier and the call.
    pub(super) fn select_constructor(
        &mut self,
        class: ClassId,
        name: &Name,
        args: &[ExprId],
        receiver: CallReceiver,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(ConstructorId, ResolvedCall)> {
        let headers = &self.class.members_of(class).constructor_headers;
        let candidates = headers.iter().map(|header| MethodCandidate::Declared {
            owner: class,
            header,
        });
        let callee = Callee {
            kind: "constructor",
            class: Some(class),
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates.collect(), callee, args, span, exprs, false)?;
        let index = headers
            .iter()
            .position(|header| header.params == chosen.params())
            .expect("selected constructor is declared");
        let call = ResolvedCall::declared(
            self.class.classes,
            class,
            receiver,
            &headers[index],
            &arg_types,
        );
        Ok((ConstructorId(index), call))
    }

    fn validate_new_object(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<Type> {
        let class = &new_object.class;
        let class_type = self.class.scope.resolve_class(class, class.span())?;
        let name = &class.name;
        let (call, class_type) = match class_type {
            ClassType::Source(class) => {
                let (_, call) = self.select_constructor(
                    class,
                    name,
                    &new_object.args,
                    CallReceiver::NewObject,
                    span,
                    exprs,
                )?;
                (call, class_type)
            }
            ClassType::Object if new_object.args.is_empty() => {
                let invocation = ResolvedInvocation::object_constructor(self.class.classes);
                let call = ResolvedCall::new(CallReceiver::NewObject, invocation, &[]);
                (call, class_type)
            }
            ClassType::Object => {
                return Err(Diagnostic::semantic(
                    name.span,
                    "the constructor of `java.lang.Object` takes no arguments",
                )
                .into());
            }
            ClassType::String | ClassType::Library(_) => {
                let args = &new_object.args;
                let call = self.select_library_constructor(class_type, name, args, span, exprs)?;
                (call, class_type)
            }
            ClassType::Serializable | ClassType::CloneableSerializable => {
                unreachable!("no name denotes a conditional result type")
            }
        };
        let ty = Type::Class(class_type);
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    pub(super) fn validate_call(
        &mut self,
        expr: ExprId,
        target: ExprId,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> SemaResult<Type> {
        let (qualifier, method_name) = match &exprs[target] {
            ExprKind::Name(method_name) => {
                let call = self.resolve_method_call(
                    MethodQualifier::None,
                    method_name,
                    args,
                    span,
                    exprs,
                    in_value_context,
                )?;
                return Ok(self.record_method_call(expr, call, exprs));
            }
            ExprKind::Select { qualifier, name } => (*qualifier, name),
            other => panic!("parser produced an invalid call target: {other:?}"),
        };

        if let Some((class, part)) = self.resolve_qualifier_class(qualifier, exprs)?
            && part == qualifier
        {
            let call = self.resolve_method_call(
                MethodQualifier::ClassName(class),
                method_name,
                args,
                span,
                exprs,
                in_value_context,
            )?;
            return Ok(self.record_method_call(expr, call, exprs));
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
        let call = self.resolve_method_call(
            MethodQualifier::Expression(receiver),
            method_name,
            args,
            span,
            exprs,
            in_value_context,
        )?;
        Ok(self.record_method_call(expr, call, exprs))
    }

    fn validate_binary(
        &self,
        op: BinOp,
        left: Type,
        right: Type,
        span: Span,
    ) -> SemaResult<(Type, DirectAttribution)> {
        if op == BinOp::Add && (left.is_string() || right.is_string()) {
            return Ok((Type::string(), DirectAttribution::StringConcat));
        }
        self.reject_wrapper(left, span)?;
        self.reject_wrapper(right, span)?;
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

    fn validate_compare(
        &self,
        op: CmpOp,
        left: Type,
        right: Type,
        span: Span,
    ) -> SemaResult<DirectAttribution> {
        if matches!(op, CmpOp::Eq | CmpOp::Ne) {
            if left.is_reference_or_null() && right.is_reference_or_null() {
                match reference_comparison(self.class.classes, left, right)? {
                    Support::Valid => return Ok(DirectAttribution::RefCompare),
                    Support::Unsupported => {
                        return Err(Diagnostic::unsupported_semantic(
                            span,
                            "this comparison of library types is unsupported",
                        )
                        .into());
                    }
                    Support::Invalid => {}
                }
                return Err(Diagnostic::semantic(
                    span,
                    format!(
                        "incomparable types: `{}` and `{}`",
                        left.source_name(self.class.classes),
                        right.source_name(self.class.classes)
                    ),
                )
                .into());
            }
            self.reject_wrapper(left, span)?;
            self.reject_wrapper(right, span)?;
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
            self.reject_wrapper(left, span)?;
            self.reject_wrapper(right, span)?;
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

    pub(super) fn require_assignable(
        &self,
        target: Type,
        source: Type,
        expr: ExprId,
        span: Span,
    ) -> SemaResult<ValueConversion> {
        if is_strict_applicable(self.class.classes, source, target)? {
            return Ok(ValueConversion::from_convertible(source, target));
        }
        if is_implicit_constant_narrowing(
            target,
            source,
            self.expr_facts.expr_primitive_constant(expr),
        ) {
            return Ok(ValueConversion::Primitive(Conversion::new(
                source.primitive(),
                target.primitive(),
            )));
        }
        if could_box(self.class.classes, source, target) {
            return Err(boxing_unsupported(span));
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

    pub(super) fn require_compound(
        &self,
        op: BinOp,
        target: Type,
        source: Type,
        span: Span,
    ) -> SemaResult<CompoundAssignmentFacts> {
        self.reject_wrapper(source, span)?;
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

    /// Refuse an operand that only unboxing could make a primitive value.
    fn reject_wrapper(&self, ty: Type, span: Span) -> SemaResult<()> {
        if is_wrapper(self.class.classes, ty) {
            Err(boxing_unsupported(span))
        } else {
            Ok(())
        }
    }

    fn require_numeric(&self, ty: Type, span: Span, context: &str) -> SemaResult<()> {
        self.reject_wrapper(ty, span)?;
        if is_numeric(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(span, format!("{context} requires numeric operands")).into())
        }
    }

    fn require_integral(&self, ty: Type, span: Span, context: &str) -> SemaResult<()> {
        self.reject_wrapper(ty, span)?;
        if is_integral(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(span, format!("{context} requires integral operands")).into())
        }
    }

    /// Require a type that unary numeric promotion turns into `int`.
    fn require_int_promotable(&self, ty: Type, span: Span, context: &str) -> SemaResult<()> {
        self.reject_wrapper(ty, span)?;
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

    pub(super) fn require_boolean(&self, ty: Type, span: Span, context: &str) -> SemaResult<()> {
        self.reject_wrapper(ty, span)?;
        if ty.is_boolean() {
            Ok(())
        } else {
            Err(Diagnostic::semantic(span, format!("{context} requires boolean operands")).into())
        }
    }
}

fn boxing_unsupported(span: Span) -> SemaError {
    Diagnostic::unsupported_semantic(span, "boxing and unboxing are unsupported").into()
}

/// The invoked member as diagnostics name it.
#[derive(Clone, Copy)]
struct Callee<'n> {
    kind: &'static str,
    /// The source class whose member is called.
    class: Option<ClassId>,
    name: &'n Name,
}

impl fmt::Display for Callee<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} `{}`", self.kind, self.name.text)
    }
}

/// How a call names the method's class or object.
#[derive(Clone, Copy)]
enum MethodQualifier {
    /// A simple method name.
    None,
    /// The name of a class.
    ClassName(ClassType),
    /// An expression of this type.
    Expression(Type),
}

/// A method that overload resolution can select.
enum MethodCandidate<'c> {
    Declared {
        owner: ClassId,
        header: &'c MethodHeader,
    },
    /// A method of a class file, selected from the type `owner`.
    Library {
        owner: ClassType,
        method: &'c MethodRecord,
        /// Nothing if a parameter is generic or inaccessible.
        params: Option<Vec<Type>>,
    },
    Inherited(&'static ObjectMethod),
}

impl MethodCandidate<'_> {
    /// The parameter types, or none if they are undecidable.
    fn params(&self) -> &[Type] {
        match self {
            MethodCandidate::Declared { header, .. } => &header.params,
            MethodCandidate::Library { params, .. } => params.as_deref().unwrap_or_default(),
            MethodCandidate::Inherited(method) => method.params,
        }
    }

    fn owner(&self) -> ClassType {
        match self {
            MethodCandidate::Declared { owner, .. } => ClassType::Source(*owner),
            MethodCandidate::Library { owner, .. } => *owner,
            MethodCandidate::Inherited(_) => ClassType::Object,
        }
    }

    /// Whether both are one method, perhaps selected from different classes. Each class
    /// file has one record.
    fn is_same(&self, other: &Self) -> bool {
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

    fn is_undecidable(&self) -> bool {
        matches!(self, MethodCandidate::Library { params: None, .. })
    }

    fn is_variable_arity(&self) -> bool {
        matches!(self, MethodCandidate::Library { method, .. } if method.is_variable_arity())
    }

    /// Whether a call can have this number of arguments. The candidates of the
    /// library were found by it.
    fn accepts(&self, argument_count: usize) -> bool {
        matches!(self, MethodCandidate::Library { .. }) || self.params().len() == argument_count
    }

    fn is_void(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.return_type.is_void(),
            MethodCandidate::Library { method, .. } => method.signature.result.is_none(),
            MethodCandidate::Inherited(method) => method.is_void,
        }
    }

    fn is_static(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.is_static,
            MethodCandidate::Library { method, .. } => method.is_static(),
            MethodCandidate::Inherited(_) => false,
        }
    }

    /// Whether boxing or variable arity could make this candidate applicable (JLS 25
    /// §15.12.2.3, §15.12.2.4).
    fn is_loosely_applicable(
        &self,
        classes: &ClassTable<'_>,
        args: &[Type],
    ) -> Result<bool, LibraryError> {
        let converts = |params: &mut dyn Iterator<Item = Type>| {
            for (&arg, param) in args.iter().zip(params) {
                if !could_box(classes, arg, param) && !is_strict_applicable(classes, arg, param)? {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let params = self.params();
        if params.len() == args.len() && converts(&mut params.iter().copied())? {
            return Ok(true);
        }
        let Some((Type::Array(last), fixed)) =
            params.split_last().filter(|_| self.is_variable_arity())
        else {
            return Ok(false);
        };
        let repeated = std::iter::repeat(last.component_type());
        converts(&mut fixed.iter().copied().chain(repeated))
    }
}

/// An instance method of `java.lang.Object`.
pub(in crate::sema) struct ObjectMethod {
    pub(in crate::sema) name: &'static str,
    pub(in crate::sema) params: &'static [Type],
    pub(in crate::sema) is_void: bool,
    /// Whether the method is `protected`. Then a class can call it only through
    /// its own type.
    pub(in crate::sema) is_protected: bool,
    pub(in crate::sema) call: ObjectMethodCall,
}

pub(in crate::sema) enum ObjectMethodCall {
    Supported {
        return_type: Type,
    },
    Unsupported,
    /// The method declares a checked exception, which the subset can neither
    /// catch nor declare.
    Throws,
}

impl ObjectMethod {
    const fn supported(name: &'static str, params: &'static [Type], return_type: Type) -> Self {
        Self {
            name,
            params,
            is_void: false,
            is_protected: false,
            call: ObjectMethodCall::Supported { return_type },
        }
    }

    const fn unsupported(name: &'static str, is_void: bool) -> Self {
        Self {
            name,
            params: &[],
            is_void,
            is_protected: false,
            call: ObjectMethodCall::Unsupported,
        }
    }

    const fn wait(params: &'static [Type]) -> Self {
        Self {
            name: "wait",
            params,
            is_void: true,
            is_protected: false,
            call: ObjectMethodCall::Throws,
        }
    }

    const fn protected(name: &'static str, is_void: bool) -> Self {
        Self {
            name,
            params: &[],
            is_void,
            is_protected: true,
            call: ObjectMethodCall::Throws,
        }
    }
}

pub(in crate::sema) static OBJECT_METHODS: [ObjectMethod; 11] = [
    ObjectMethod::supported("toString", &[], Type::Class(ClassType::String)),
    ObjectMethod::supported(
        "equals",
        &[Type::Class(ClassType::Object)],
        Type::Primitive(PrimitiveType::Boolean),
    ),
    ObjectMethod::supported("hashCode", &[], Type::Primitive(PrimitiveType::Int)),
    ObjectMethod::unsupported("getClass", false),
    ObjectMethod::unsupported("notify", true),
    ObjectMethod::unsupported("notifyAll", true),
    ObjectMethod::wait(&[]),
    ObjectMethod::wait(&[Type::Primitive(PrimitiveType::Long)]),
    ObjectMethod::wait(&[
        Type::Primitive(PrimitiveType::Long),
        Type::Primitive(PrimitiveType::Int),
    ]),
    ObjectMethod::protected("clone", false),
    ObjectMethod::protected("finalize", true),
];

enum OverloadError {
    NoneApplicable,
    /// The candidates at these positions are the most specific ones and have the same
    /// parameter types.
    SameParameters(usize, usize),
    Ambiguous,
}

/// The position of the most specific candidate that is applicable by strict
/// invocation (JLS 25 §15.12.2.2, §15.12.2.5).
fn select_strict_overload(
    classes: &ClassTable<'_>,
    candidates: &[MethodCandidate<'_>],
    args: &[Type],
) -> Result<Result<usize, OverloadError>, LibraryError> {
    let converts = |from: &[Type], to: &[Type]| {
        for (&from, &to) in from.iter().zip(to) {
            if !is_strict_applicable(classes, from, to)? {
                return Ok::<_, LibraryError>(false);
            }
        }
        Ok(from.len() == to.len())
    };
    let mut applicable = Vec::new();
    for (position, candidate) in candidates.iter().enumerate() {
        if converts(args, candidate.params())? {
            applicable.push(position);
        }
    }
    if applicable.is_empty() {
        return Ok(Err(OverloadError::NoneApplicable));
    }
    let mut most_specific = None;
    for &position in &applicable {
        let mut is_most_specific = true;
        for &other in &applicable {
            is_most_specific &=
                converts(candidates[position].params(), candidates[other].params())?;
        }
        if is_most_specific && let Some(first) = most_specific.replace(position) {
            return Ok(Err(OverloadError::SameParameters(first, position)));
        }
    }
    Ok(most_specific.ok_or(OverloadError::Ambiguous))
}

fn unreported_exception(callee: Callee<'_>) -> Diagnostic {
    Diagnostic::semantic(
        callee.name.span,
        format!("unreported checked exception thrown by {callee}"),
    )
}

/// Whether an expression is `this`, parenthesized or not.
fn is_this(exprs: &ExprArena, expr: ExprId) -> bool {
    matches!(exprs[exprs.unwrap_parens(expr)], ExprKind::This)
}
