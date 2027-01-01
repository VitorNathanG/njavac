use crate::ast::{
    BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, Name, NewArrayExpr, NewArrayKind,
    NewObjectExpr, QualifiedName, ReturnTypeSyntax, TypeSyntax, UnaryOp,
};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    AnswerPlace, Capture, Certain, ClassId, ClassType, ClassUse, Hidden, IntersectionId,
    JAVA_LANG_OBJECT, LevelArguments, Seen, SourceArray, SourceType, TypeArgument, TypeArguments,
    Unknown, UpperType, all_hold, any_holds, known_if,
};
use crate::types::{ClassTable, CodeContext, Type};
use std::borrow::Cow;
use std::fmt;
use std::iter;

use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{
    ACC_PRIVATE, ACC_STATIC, Access, CLONEABLE, ClassFileRecord, JAVA_LANG_CLASS, JAVA_LANG_VOID,
    JvmMethod, LibraryError, MethodPlace, MethodRecord, NamedMethods, Origin, SERIALIZABLE,
    Selection, Supertype, is_inherited, is_supertype,
};
use crate::span::Span;

use super::super::accessor::FieldUse;
use super::super::constants::{ConcatFact, ConstantFact, decide_condition, eval_constant};
use super::super::conversion::{
    Context, Converted, Holder, Phase, argument_relation, conversion, fits_after, is_below_by_path,
    permits_cast, reference_comparison, step_of_permitted, unboxing_in_cast, with_cast,
};
use super::super::exceptions::Thrower;
use super::super::library_member::{
    NoType, Parameter, declared_type, erased_parameters, is_abstract, is_signature_polymorphic,
    record_lower_bound,
};
use super::super::member::{Denied, Found, FoundMethod, undecided_methods};
use super::super::relation::{
    CallTypes, Relation, can_be_below_lower_bound, conflict_in_capture, hidden_in,
    permits_other_classes, relation,
};
use super::super::subtyping::{
    boxed_value, is_castable, is_erased_subtype, is_interface, is_of_interface,
    is_reference_subtype, least_upper_bound, type_of_two_values, type_of_two_variables,
    unboxed_type,
};
use super::super::throws::{Thrown, exceptions_of_call};
use super::super::{
    Arguments, ArrayType, CONSTRUCTOR_NAME, CallReceiver, ConditionalKind, Conversion,
    DeclaredField, DirectAttribution, EnclosingInstance, ExprFacts, FieldAccess, InvocationMode,
    MemberValue, MethodOwner, Parameters, ResolvedCall, ResolvedInvocation, ResolvedVar,
    UseConversion, binary_promote, conditional_numeric_type, erasures, is_integral, is_numeric,
    resolve_type, select_chain_root, unary_promote,
};
use super::type_variables::{MemberKind, kind_of_variable, require_no_type_variable};
use super::{
    ActiveTarget, ConstructorCaller, MethodAnalyzer, NamedVariable, Variable,
    object_takes_no_arguments, unknown_symbol,
};

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    fn eval_expr_facts(
        &self,
        exprs: &ExprArena,
        expr: ExprId,
        ty: SourceType,
    ) -> (ConstantFact, Option<bool>) {
        let constant = eval_constant(
            exprs,
            expr,
            ty,
            &|child| self.expr_facts.constant_fact(child),
            &|variable| match self.expr_facts.variable(variable) {
                Some(ResolvedVar::Local(id)) => self.expr_facts.locals[id].constant.clone(),
                // JLS 25 §15.29 admits only simple names and `TypeName.Identifier`.
                Some(ResolvedVar::Field(it)) => match it.access {
                    FieldAccess::Direct | FieldAccess::Enclosing(_) => {
                        self.field_constant(it.field).cloned()
                    }
                    FieldAccess::Expression
                    | FieldAccess::Super
                    | FieldAccess::EnclosingSuper(_) => None,
                },
                None => None,
            },
        );
        let decided = decide_condition(exprs, expr, ty, constant.primitive(), &|child| {
            self.expr_facts.decided_condition(child)
        });
        (constant, decided)
    }

    pub(super) fn record_expr_facts(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
        ty: SourceType,
        attribution: DirectAttribution,
    ) -> ConstantFact {
        self.class.classes.record_value(ty);
        let (constant, decided) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts
            .record_expr(expr, Some(ty), attribution, constant.clone(), decided);
        constant
    }

    /// Record an expression that gets its type from its context, which `expected` describes.
    fn record_without_type(
        &mut self,
        expr: ExprId,
        expected: &Expected,
        exprs: &ExprArena,
        attribution: DirectAttribution,
    ) {
        let (constant, decided) = match *expected {
            Expected::Assignment(target, _) => self.eval_expr_facts(exprs, expr, target),
            Expected::Argument => (ConstantFact::NonConstant, None),
            Expected::Standalone | Expected::Cast(_) => {
                unreachable!("the context gives no type")
            }
        };
        self.expr_facts
            .record_expr(expr, None, attribution, constant, decided);
    }

    pub(super) fn validate_expr_value(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let ty = self.validate_expr(expr, &Expected::Standalone, exprs)?;
        Ok(own_type(ty))
    }

    /// Record a call whose expression has type `ty`.
    pub(super) fn record_call(
        &mut self,
        expr: ExprId,
        ty: SourceType,
        call: ResolvedCall,
        exprs: &ExprArena,
    ) {
        self.class.classes.record_value(ty);
        let (constant, decided) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts
            .record_call(expr, ty, call, constant, decided);
    }

    /// Record the call of a method, whose expression has the type `ty`. Returns that.
    fn record_method_call(
        &mut self,
        expr: ExprId,
        ty: SourceType,
        call: ResolvedCall,
        span: Span,
        result: ResultUse,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        self.check_capture(ty, span)?;
        if !matches!(result, ResultUse::Discarded) {
            self.record_read_value(expr, call.invocation().return_type(), ty, span)?;
        }
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    fn resolve_target(
        &mut self,
        target: ExprId,
        exprs: &ExprArena,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        let inner = exprs.unwrap_parens(target);
        match &exprs[inner] {
            ExprKind::Name(name) => {
                let variable = self.named_variable(name)?;
                match variable.ok_or_else(|| unknown_symbol(name))? {
                    Variable::Local(local) => {
                        self.expr_facts
                            .record_variable(inner, ResolvedVar::Local(local));
                        Ok(ActiveTarget::Local(local))
                    }
                    Variable::Outside(NamedVariable::Field(field)) => {
                        self.resolve_named_field(inner, name, field, usage)
                    }
                    Variable::Outside(NamedVariable::Outer(..)) => {
                        let message = format!(
                            "cannot assign a value to local `{}` in a class in its scope",
                            name.text
                        );
                        Err(Diagnostic::semantic(name.span, message).into())
                    }
                }
            }
            ExprKind::Select { qualifier, name } => {
                let target = self.resolve_select_target(inner, *qualifier, name, exprs, usage)?;
                // Unlike that of a simple name (JLS 25 §6.5.6.1), its type is captured.
                if let ActiveTarget::Field { ty, .. } = target {
                    self.class.classes.record_value(ty);
                }
                Ok(target)
            }
            ExprKind::Index { array, index } => {
                let array_ty = self.validate_expr_value(*array, exprs)?;
                let element = self.apply_index(inner, *array, array_ty, *index, exprs)?;
                self.find_lower_bound(element, usage)?;
                Ok(ActiveTarget::ArrayElement(element))
            }
            _ => Err(
                Diagnostic::semantic(exprs.span(inner), "left-hand side must be a variable").into(),
            ),
        }
    }

    fn resolve_select_target(
        &mut self,
        expr: ExprId,
        qualifier: ExprId,
        name: &Name,
        exprs: &ExprArena,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        if let Some((class, part)) = self.resolve_qualifier_class(qualifier, exprs)?
            && part == qualifier
        {
            let access = FieldAccess::Direct;
            let class = UpperType::erased(class);
            return self.resolve_member_field(expr, class, name, access, true, usage);
        }
        if let ExprKind::Super(interface) = &exprs[qualifier] {
            return self.resolve_super_field(
                expr,
                interface.as_deref(),
                name,
                exprs.span(qualifier),
                usage,
            );
        }
        let is_this = exprs.is_this(qualifier);
        let context = self.scope.innermost().context;
        // The target of a simple assignment may name `this` before the
        // constructor call returns.
        let is_own = is_this || self.names_own_instance(qualifier, exprs)?;
        if is_own && usage == FieldUse::Assign && self.is_early() {
            self.scope.innermost_mut().context = CodeContext::Instance;
        }
        let receiver = self.validate_expr_value(qualifier, exprs);
        self.scope.innermost_mut().context = context;
        let receiver = receiver?;
        let upper = self.class.classes.upper(receiver);
        self.require_accessible_type(upper, name)?;
        self.require_no_private_member(receiver, name, MemberKind::Field)?;
        self.require_known_class(receiver, name)?;
        if upper.is_class_or_intersection() {
            let access = FieldAccess::Expression;
            let mut target =
                self.resolve_member_field(expr, upper, name, access, !is_this, usage)?;
            if let ActiveTarget::Field { object, .. } = &mut target {
                *object = Some(receiver);
            }
            self.convert_object(qualifier, receiver, &target, exprs)?;
            if is_own
                && self.is_early()
                && let ActiveTarget::Field { field, .. } = target
                && !self.field_facts(field).is_static
            {
                let own = match field {
                    DeclaredField::Source(id) if self.class.declares(id) => Some(id),
                    _ => None,
                };
                self.check_early_assignment(own, name)?;
            }
            return Ok(target);
        }
        let message = if upper.is_array() && *name.text == *"length" {
            "cannot assign a value to final variable `length`".to_owned()
        } else {
            format!("cannot assign to member `{}`", name.text)
        };
        Err(Diagnostic::semantic(name.span, message).into())
    }

    /// Decide the cast of `object`, of the type `ty`, for the selection of `field`. If that is
    /// `static`, the value of `object` is discarded (JLS 25 §15.11.1).
    fn convert_object(
        &mut self,
        object: ExprId,
        ty: SourceType,
        field: &ActiveTarget,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        let classes = self.class.classes;
        if let ActiveTarget::Field { field, .. } = field
            && self.field_facts(*field).is_static
        {
            self.leave_unchecked(object, exprs)?;
        } else {
            // Of the parts of an intersection type, only the class has instance fields.
            self.convert_receiver(object, ty, ty.erasure(classes), exprs)?;
        }
        Ok(())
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
            Some(root) if self.named_variable(root)?.is_none() => {
                self.scope.resolve_qualifier(exprs, chain).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Check that members of a value of type `ty` can be used (JLS 25 §6.6.1). For an intersection
    /// that depends on the part that has the member.
    pub(super) fn require_accessible_type(&self, ty: UpperType, name: &Name) -> SemaResult<()> {
        if ty.as_intersection().is_some() || self.class.is_accessible_type(ty.ty())? {
            return Ok(());
        }
        Err(Diagnostic::semantic(
            name.span,
            format!(
                "cannot select `{}` from a value of type `{}`, which is not public in its package",
                name.text,
                ty.ty().source_name(self.class.classes)
            ),
        )
        .into())
    }

    /// Resolve `name` in `expr` as a field of the type `object`, which `access` selects.
    /// `is_qualified` tells whether anything but `this` qualifies the name.
    fn resolve_member_field(
        &mut self,
        expr: ExprId,
        object: UpperType,
        name: &Name,
        access: FieldAccess,
        is_qualified: bool,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        let searched = self.class.searched_class(object)?;
        let searched = searched.expect("a field is selected from a class");
        let permission = self.class.field_permission(object, access)?;
        let members = self.class.sources.members;
        let mut found = members.find_fields(searched, &name.text, permission)?;
        if let Some(id) = object.as_intersection() {
            self.retain_accessible_fields(id, &mut found, name, permission)?;
        }
        let field = found.only(name)?.ok_or_else(|| unknown_symbol(name))?;
        self.require_right_initializer(field)?;
        let class = match object.as_intersection() {
            Some(id) => self.part_for_field(id, field, name, permission)?,
            None => searched.class,
        };
        if access == FieldAccess::Direct && !field.is_static() {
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
        self.find_lower_bound(self.target_type(&target), usage)?;
        self.record_field_route(expr, host, usage)?;
        Ok(target)
    }

    /// Find the lower bound of the type `ty` of a variable, if that is a type variable or an array
    /// of one and `usage` depends on the bound.
    fn find_lower_bound(&self, ty: SourceType, usage: FieldUse) -> Result<(), LibraryError> {
        let is_needed = ty.is_of_type_variable()
            && match usage {
                FieldUse::Read => false,
                FieldUse::Assign => true,
                // A numeric or boolean result must be within the lower bound. For a concatenation,
                // the bound is only needed if the upper bounds do not permit the cast.
                FieldUse::Update => boxed_value(self.class.classes, ty).is_some(),
            };
        if is_needed {
            record_lower_bound(self.class.classes, ty)?;
        }
        Ok(())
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
        let class = self.class.classes.declared_supertype(object, class);
        self.resolve_member_field(expr, class.into(), name, access, true, usage)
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
            let mut around = self.scope.around();
            let Some(object) = around.find(|it| ClassType::Source(it.class) == class) else {
                return refuse("is neither a superinterface nor a class around the code");
            };
            if let Some(problem) = object.context.problem() {
                return refuse(&format!("has no instance for `super` {problem}"));
            }
            // Also a static member or a constant makes the class keep the instance, as with
            // `C.this`.
            self.use_instance(object.class);
            return Ok(QualifiedSuper::Class(object.class));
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
            kind: CalleeKind::Method,
            name,
        };
        if chosen.method.record().is_static() {
            let message = format!("a call of the static {callee} through `super` is unsupported");
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        if chosen.is_abstract() {
            return Err(abstract_super_call(callee).into());
        }
        // No other supertype can override it.
        if chosen.method.record().flags & ACC_PRIVATE != 0 {
            return Ok(());
        }
        let classes = self.class.classes;
        let types = classes.supertypes(ClassType::Source(self.class.this_class()))?;
        let position = position_of(classes, types, interface)?;
        let position = position.expect("the interface is a direct supertype");
        let member = chosen.method.place().member_of(types);
        let named = NamedMethods::new(classes.types(), types, &name.text);
        for &direct in types[0].parents.iter().filter(|it| **it != position) {
            match named.is_overridden(direct, &member) {
                Ok(false) => {}
                Ok(true) => {
                    let message = format!("another direct supertype overrides {callee}");
                    return Err(Diagnostic::semantic(name.span, message).into());
                }
                Err(reason) => return Err(undecided_methods(&name.text, reason, name.span)),
            }
        }
        Ok(())
    }

    /// Check that `super` is where `this` is an initialized object.
    fn require_initialized_this(&self, span: Span) -> SemaResult<()> {
        let Some(problem) = self.scope.innermost().context.problem() else {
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

    fn validate_expr(
        &mut self,
        expr: ExprId,
        expected: &Expected,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let around = self.class.classes.types().start_expression();
        let result = self.validate_expr_inside(expr, expected, exprs);
        self.class.classes.types().end_expression(around);
        result
    }

    /// Inside the stack frame of `validate_expr`, which repeats for nested expressions.
    #[inline(always)]
    fn validate_expr_inside(
        &mut self,
        expr: ExprId,
        expected: &Expected,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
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
                Ok(Some(ty))
            }
            ExprKind::BoolLit(_) => {
                let ty: SourceType = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok(Some(ty))
            }
            ExprKind::ClassLiteral(ty) => {
                let ty = self.validate_class_literal(expr, ty, exprs)?;
                Ok(Some(ty))
            }
            ExprKind::Name(name) => {
                let ty = self.read_name(expr, name)?;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok(Some(ty))
            }
            ExprKind::This(Some(name)) => {
                let ty = self.validate_qualified_this(name)?;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok(Some(ty))
            }
            ExprKind::This(None) => {
                if let Some(problem) = self.scope.innermost().context.problem() {
                    let message = format!("`this` cannot be referenced {problem}");
                    return Err(Diagnostic::semantic(exprs.span(expr), message).into());
                }
                let ty = self.this_type();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok(Some(ty))
            }
            ExprKind::Super(_) => unreachable!("`super` is only a qualifier"),
            ExprKind::Select { .. } | ExprKind::Index { .. } => {
                self.validate_postfix_chain(expr, exprs)
            }
            ExprKind::NewObject(new_object) => {
                let ty = self.validate_new_object(expr, new_object, exprs)?;
                Ok(Some(ty))
            }
            ExprKind::NewArray(new_array) => {
                let ty = self.validate_new_array(expr, new_array, exprs)?;
                Ok(Some(ty))
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => self.validate_not(expr, *inner, exprs),
            ExprKind::Unary { op, expr: inner } => {
                self.validate_unary_non_not(expr, *op, *inner, exprs)
            }
            ExprKind::Paren(inner) => {
                let ty = self.validate_expr(*inner, expected, exprs)?;
                match ty {
                    Some(ty) => {
                        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                    }
                    None => {
                        self.record_without_type(expr, expected, exprs, DirectAttribution::Leaf);
                    }
                }
                Ok(ty)
            }
            ExprKind::Cast { ty, expr: inner } => {
                let target = (*ty).into();
                let operand = self.validate_cast_operand(*inner, target, exprs)?;
                self.convert_cast(operand, target, *inner, exprs)?;
                let attribution = DirectAttribution::Leaf;
                self.record_expr_facts(expr, exprs, target, attribution);
                Ok(Some(target))
            }
            ExprKind::ReferenceCast { ty, expr: inner } => {
                let ty = self.validate_reference_cast(expr, ty, *inner, exprs)?;
                Ok(Some(ty))
            }
            ExprKind::InstanceOf { expr: inner, ty } => {
                let attribution = self.validate_instance_of(ty, *inner, exprs)?;
                let ty: SourceType = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, ty, attribution);
                Ok(Some(ty))
            }
            ExprKind::Binary { .. } => self.validate_binary_chain(expr, exprs),
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, exprs)?;
                let right_ty = self.validate_expr_value(*right, exprs)?;
                let is_reference = matches!(op, CmpOp::Eq | CmpOp::Ne)
                    && left_ty.is_reference_or_null()
                    && right_ty.is_reference_or_null();
                let operands = [(*left, left_ty), (*right, right_ty)];
                let attribution = if is_reference {
                    self.validate_reference_equality(operands, exprs.span(expr), exprs)?
                } else {
                    self.validate_compare(*op, operands, exprs.span(expr))?
                };
                let ty: SourceType = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, ty, attribution);
                Ok(Some(ty))
            }
            ExprKind::Logical { .. } => self.validate_logical(expr, exprs),
            ExprKind::Conditional { .. } => self.validate_conditional(expr, expected, exprs),
            ExprKind::Assign { .. } => self.validate_assign(expr, exprs),
            ExprKind::CompoundAssign { .. } => self.validate_compound_assign(expr, exprs),
            ExprKind::Update { target, .. } => self.validate_update(expr, *target, exprs),
            ExprKind::Call { target, args } => {
                let result = match *expected {
                    Expected::Cast(target) => ResultUse::Cast(target),
                    _ => ResultUse::Value,
                };
                let return_type = self.validate_call(expr, *target, args, exprs, result)?;
                if return_type.is_void() {
                    return Err(Diagnostic::semantic(
                        exprs.span(expr),
                        "void expression cannot be used as a value",
                    )
                    .into());
                }
                Ok(Some(return_type))
            }
        }
    }

    /// Validate a class literal (JLS 25 §15.8.2). Its type is `Class` with the type that it names,
    /// the class that boxes a primitive type, or `Void`.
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
        let classes = self.class.classes;
        // The class file of the type argument is not needed here.
        let boxed = |name| SourceType::erased(classes.types().class_named(name));
        let argument = match named {
            SourceType::Void => boxed(JAVA_LANG_VOID),
            SourceType::Primitive(ty) => boxed(ty.wrapper_name()),
            _ => named,
        };
        let class = self.type_class_of(TypeArgument::Exact(argument))?;
        self.record_expr_facts(
            expr,
            exprs,
            class,
            DirectAttribution::ClassLiteral(named.erasure(classes)),
        );
        Ok(class)
    }

    /// The type `Class` with this type argument.
    fn type_class_of(&self, argument: TypeArgument) -> Result<SourceType, LibraryError> {
        let classes = self.class.classes;
        let level = LevelArguments {
            name_length: JAVA_LANG_CLASS.len(),
            arguments: vec![argument],
        };
        let arguments = classes.types().type_arguments(vec![level]);
        Ok(SourceType::Class(
            classes.class_type(JAVA_LANG_CLASS)?,
            arguments,
        ))
    }

    /// The type of a call of `getClass()` of `Object`, which is found in `searched` (JLS 25
    /// §4.3.2).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn type_of_get_class(
        &self,
        qualifier: MethodQualifier,
        searched: ClassUse,
    ) -> Result<SourceType, LibraryError> {
        let erasure = match qualifier {
            MethodQualifier::Expression(ty) => self.erasure_of_searched(ty)?,
            _ => Some(SourceType::erased(searched.class)),
        };
        Ok(match erasure {
            Some(ty) => self.type_class_of(TypeArgument::extending(ty))?,
            // An erased type hides no lower bound.
            None => {
                let class = self.class.classes.class_type(JAVA_LANG_CLASS)?;
                SourceType::Class(class, TypeArguments::Given(Hidden::Nothing))
            }
        })
    }

    fn validate_cast_operand(
        &mut self,
        operand: ExprId,
        target: SourceType,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let ty = self.validate_expr(operand, &Expected::Cast(target), exprs)?;
        Ok(own_type(ty))
    }

    /// Validate a cast to a class, interface, or array type (JLS 25 §15.16).
    #[inline(never)]
    fn validate_reference_cast(
        &mut self,
        expr: ExprId,
        ty: &TypeSyntax,
        inner: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let target = resolve_type(&ty.base, ty.dims, ty.span, self.scope)?;
        let source = self.validate_cast_operand(inner, target, exprs)?;
        self.convert_reference_cast(expr, source, target, inner, exprs)?;
        self.record_expr_facts(expr, exprs, target, DirectAttribution::Leaf);
        Ok(target)
    }

    /// Convert `inner`, of the type `source`, the operand of the cast `expr` to the reference type
    /// `target`, and record the value of a cast that checks nothing.
    /// Outside `validate_reference_cast`, whose stack frame repeats for nested casts.
    #[inline(never)]
    fn convert_reference_cast(
        &mut self,
        expr: ExprId,
        source: SourceType,
        target: SourceType,
        inner: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        if self.convert_cast(source, target, inner, exprs)? {
            return Ok(());
        }
        let classes = self.class.classes;
        if !self.can_lack_class(inner, exprs) && self.is_below_by_class(source, target)? {
            let target = target.erasure(classes);
            self.take(inner, target, exprs)?;
            // The code can access the type, because the cast names it.
            self.set_cast_of_operands(inner, target, exprs)?;
            return Ok(());
        }
        // The cast checks nothing. It gives the value of the operand, and a use casts it.
        self.take(inner, Type::object(), exprs)?;
        let operand = exprs.unwrap_parens(inner);
        let given = self.expr_facts.given_type(operand, classes);
        self.record_member_value(expr, given, target, exprs.span(expr))?;
        self.expr_facts.mark_without_class(expr);
        Ok(())
    }

    /// Whether the classes alone make `source` a subtype of `target`.
    fn is_below_by_class(
        &self,
        source: SourceType,
        target: SourceType,
    ) -> Result<bool, LibraryError> {
        let classes = self.class.classes;
        is_reference_subtype(classes, classes.upper(source), UpperType::of_target(target))
    }

    /// Whether the value of `expr`, or of an operand of a reference conditional expression, need not
    /// have the class of its type: that of a cast that checked nothing, of an element of an array
    /// without the class, of a clone of such an array, of an assignment that stores such a value or
    /// one that only a lower bound permits, or of a type variable that permits other classes. Such
    /// a value is always among the values of members. For each other one, a test finds an object
    /// without the class.
    pub(super) fn can_lack_class(&self, expr: ExprId, exprs: &ExprArena) -> bool {
        if self.expr_facts.member_values.is_empty() {
            return false;
        }
        let inner = exprs.unwrap_parens(expr);
        if let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[inner]
            && self.expr_facts.is_ref_conditional(inner)
        {
            return self.can_lack_class(then_expr, exprs) || self.can_lack_class(else_expr, exprs);
        }
        let value = self.expr_facts.member_values.get(&inner);
        value.is_some_and(|it| {
            it.can_lack_class
                || permits_other_classes(self.class.classes, self.expr_facts.expr_type(inner))
        })
    }

    /// Remove the casts of the operands of `expr` that can lack the class of their type, for a use
    /// that takes each object. Returns whether there is one.
    pub(super) fn leave_unchecked(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        self.take_unchecked(expr, Type::object(), exprs)
    }

    /// Whether `expr`, without parentheses around it, is an array of a type variable that a call
    /// with variable arity can have created with only the class of the leftmost bound (JLS 25
    /// §15.12.4.2), and has a cast that needs another class.
    fn is_cast_created_array(&self, expr: ExprId) -> Result<bool, LibraryError> {
        let value = self.expr_facts.member_values.get(&expr);
        let ty = self.expr_facts.expr_type(expr);
        Ok(value.is_some_and(|it| it.cast.is_some())
            && ty.is_array()
            && self.leftmost_erasure(ty)?.is_some())
    }

    /// Decide the cast of `array`, of the type `ty`, for a use that needs no class of its elements. A
    /// value that can lack the class of its type is then used as any array of references, and one of
    /// a type variable as its erasure.
    pub(super) fn take_array(
        &mut self,
        array: ExprId,
        ty: SourceArray,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        if ty.component_type().is_reference()
            && !self.take_unchecked(array, Type::array_of_objects(), exprs)?
            && let Some(erasure) = self.leftmost_erasure(SourceType::Array(ty))?
        {
            self.take(array, erasure, exprs)?;
        }
        Ok(())
    }

    /// Decide the casts of the operands of `expr` that can lack the class of their type, for a use
    /// that takes each object of the type `target`, a supertype of that type. Returns whether there
    /// is one. A conditional expression around it then gives a `target`, but keeps its type.
    fn take_unchecked(
        &mut self,
        expr: ExprId,
        target: Type,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        if self.expr_facts.member_values.is_empty() {
            return Ok(false);
        }
        self.take_unchecked_operand(expr, target, None, exprs)
    }

    /// The function `take_unchecked` for `expr` or an operand in it. If `is_merged` is known, a
    /// conditional expression gives the operand a type that does not tell the leftmost bound of a
    /// type variable. An array with only the class of that bound can then lack the class of the
    /// type. An element is cast to that class where a use needs it, so `is_merged` is false if the
    /// code cannot access it.
    fn take_unchecked_operand(
        &mut self,
        expr: ExprId,
        target: Type,
        is_merged: Option<bool>,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        let inner = exprs.unwrap_parens(expr);
        if let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[inner]
            && self.expr_facts.is_ref_conditional(inner)
        {
            let is_merged = match is_merged {
                None if !self.gives_operand(inner) => {
                    let ty = self.expr_facts.expr_type(inner).erasure(self.class.classes);
                    Some(self.class.is_accessible_erasure(ty)?)
                }
                outer => outer,
            };
            let mut is_left = false;
            for arm in [then_expr, else_expr] {
                is_left |= self.take_unchecked_operand(arm, target, is_merged, exprs)?;
            }
            if is_left {
                self.expr_facts.merged_types.insert(inner, target);
            }
            return Ok(is_left);
        }
        let is_left = self.can_lack_class(inner, exprs)
            || is_merged == Some(true) && self.is_cast_created_array(inner)?;
        if is_left {
            self.take(inner, target, exprs)?;
        }
        Ok(is_left)
    }

    /// Decide the cast of `operand` of a string concatenation, which has the type `ty`. A
    /// `String` is used without a conversion, and each other reference is converted as an object.
    fn take_concatenated(
        &mut self,
        operand: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        if ty.erasure(self.class.classes).is_string() {
            self.leave_unchecked(operand, exprs)?;
        } else {
            self.take(operand, Type::object(), exprs)?;
        }
        Ok(())
    }

    /// Validate `inner instanceof ty` (JLS 25 §15.20.2).
    #[inline(never)]
    fn validate_instance_of(
        &mut self,
        ty: &TypeSyntax,
        inner: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<DirectAttribution> {
        let source = self.validate_expr_value(inner, exprs)?;
        let target = resolve_type(&ty.base, ty.dims, ty.span, self.scope)?;
        let span = exprs.span(inner);
        if !source.is_reference_or_null() {
            return Err(self.incompatible(source, target, span).into());
        }
        let classes = self.class.classes;
        let found = conversion(classes, source, target, Context::Cast)?;
        if !self.is_converted(found, source, target, span)? {
            return Err(self.incompatible(source, target, span).into());
        }
        self.record_cast(found.step, source, target, span);
        let can_lack_class = self.can_lack_class(inner, exprs);
        self.take(inner, Type::object(), exprs)?;
        // A cast that checks nothing succeeds for each object. Without such a value, the test of
        // the class finds an object that does not have it.
        let tests_class =
            found.step.is_some() || !can_lack_class && self.is_below_by_class(source, target)?;
        let tested = if tests_class {
            target.erasure(classes)
        } else {
            Type::object()
        };
        Ok(DirectAttribution::InstanceOf(tested))
    }

    /// Convert the operand `expr`, of the type `source`, of a cast to `target` (JLS 25 §5.5).
    /// Returns whether that changes the value. If not, the caller decides the cast of the operand.
    /// Outside `validate_expr`, whose stack frame repeats for nested expressions.
    #[inline(never)]
    fn convert_cast(
        &mut self,
        source: SourceType,
        target: SourceType,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        let Some(found) = self.convert(source, target, Context::Cast, expr, exprs)? else {
            return Err(self.incompatible(source, target, exprs.span(expr)).into());
        };
        self.record_cast(found.step, source, target, exprs.span(expr));
        if found.step.is_some_and(UseConversion::begins_with_cast) {
            self.take(expr, Type::object(), exprs)?;
        }
        Ok(found.step.is_some())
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

    /// Box `expr`, of the type `primitive` (JLS 25 §5.1.7).
    fn box_value(&mut self, expr: ExprId, primitive: PrimitiveType) -> Result<(), LibraryError> {
        let wrapper = self.wrapper(primitive)?;
        let value = Conversion::identity(primitive);
        let conversion = UseConversion::Boxing {
            value,
            wrapper,
            cast: None,
        };
        self.expr_facts.record_use_conversion(expr, conversion);
        Ok(())
    }

    /// The type of the value of an operand of type `ty`, which is unboxed if that is a wrapper
    /// class (JLS 25 §5.1.8).
    fn value_type(&self, ty: SourceType) -> SourceType {
        boxed_value(self.class.classes, ty).map_or(ty, |(_, value)| value.into())
    }

    /// Unbox `expr` if its type `ty` is a wrapper class. Returns the type of the value.
    pub(super) fn unboxed(&mut self, expr: ExprId, ty: SourceType) -> SourceType {
        let value = self.value_type(ty);
        if let Some(value) = value.as_primitive() {
            self.convert_operand(expr, ty, value);
        }
        value
    }

    /// Convert the value of `expr`, whose type `ty` is primitive or a wrapper class, to
    /// `target`.
    fn convert_operand(&mut self, expr: ExprId, ty: SourceType, target: PrimitiveType) {
        let conversion = match boxed_value(self.class.classes, ty) {
            None => UseConversion::Primitive(Conversion::new(ty.primitive(), target)),
            Some((wrapper, value)) => UseConversion::Unboxing {
                wrapper,
                value: Conversion::new(value, target),
                is_checked: false,
            },
        };
        self.expr_facts.record_use_conversion(expr, conversion);
    }

    /// Validate an operand of which the context needs a primitive value.
    fn validate_operand(&mut self, expr: ExprId, exprs: &ExprArena) -> SemaResult<SourceType> {
        let ty = self.validate_expr_value(expr, exprs)?;
        Ok(self.unboxed(expr, ty))
    }

    /// Validate a condition, which has the type `boolean` or `Boolean`.
    pub(super) fn validate_condition(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
        context: &str,
    ) -> SemaResult<()> {
        let ty = self.validate_expr(expr, &Expected::Standalone, exprs)?;
        if !self.unboxed(expr, own_type(ty)).is_boolean() {
            let message = format!("{context} requires boolean operands");
            return Err(Diagnostic::semantic(exprs.span(expr), message).into());
        }
        Ok(())
    }

    /// Validate a value in an assignment context with the type `target` (JLS 25 §5.2), that of a
    /// variable of `holder` or a field with the type `declared` in its descriptor. Returns the type of
    /// the converted value.
    pub(super) fn validate_assigned(
        &mut self,
        expr: ExprId,
        target: SourceType,
        holder: Holder,
        declared: Option<Type>,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let expected = Expected::Assignment(target, holder);
        if let Some(source) = self.validate_expr(expr, &expected, exprs)? {
            return self.convert_assigned(source, target, holder, declared, expr, exprs);
        }
        let inner = exprs.unwrap_parens(expr);
        let given = if self.expr_facts.merged_types.contains_key(&inner) {
            SourceType::object()
        } else {
            target
        };
        self.set_conditional_type(expr, target, given, exprs);
        Ok(given)
    }

    /// Validate an argument of a call. A reference conditional expression gets its type later, when
    /// its operands are converted.
    pub(super) fn validate_argument(&mut self, expr: ExprId, exprs: &ExprArena) -> SemaResult<()> {
        self.validate_expr(expr, &Expected::Argument, exprs)?;
        Ok(())
    }

    /// Validate consecutive member selections and array accesses iteratively, so
    /// chain length never adds native recursion. It shares the stack frame of
    /// `validate_expr`, because an index can have a further access in it.
    #[inline(always)]
    fn validate_postfix_chain(
        &mut self,
        root: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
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
                    UpperType::erased(class),
                    name,
                    FieldAccess::Direct,
                    true,
                    FieldUse::Read,
                )?,
                (None, ExprKind::Super(interface)) => self.resolve_super_field(
                    step,
                    interface.as_deref(),
                    name,
                    exprs.span(base),
                    FieldUse::Read,
                )?,
                (None, _) => unreachable!("only `super` is no value"),
            };
            self.record_field_value(step, &target, name.span)?;
            let ty = self.target_type(&target);
            self.record_expr_facts(step, exprs, ty, DirectAttribution::Leaf);
            ty
        } else {
            self.validate_expr_value(base, exprs)?
        };
        for &step in steps.iter().rev() {
            let upper = self.class.classes.upper(ty);
            if let ExprKind::Select { name, .. } = &exprs[step] {
                self.require_accessible_type(upper, name)?;
                self.require_no_private_member(ty, name, MemberKind::Field)?;
                self.require_known_class(ty, name)?;
            }
            ty = match &exprs[step] {
                ExprKind::Select { qualifier, name } if upper.is_class_or_intersection() => {
                    let is_this = exprs.is_this(*qualifier);
                    let access = FieldAccess::Expression;
                    let usage = FieldUse::Read;
                    let target =
                        self.resolve_member_field(step, upper, name, access, !is_this, usage)?;
                    self.convert_object(*qualifier, ty, &target, exprs)?;
                    self.record_field_value(step, &target, name.span)?;
                    let field_ty = self.target_type(&target);
                    self.record_expr_facts(step, exprs, field_ty, DirectAttribution::Leaf);
                    field_ty
                }
                ExprKind::Select { qualifier, name } => {
                    let array = self.array_with_members(ty);
                    let Some(array) = array.filter(|_| *name.text == *"length") else {
                        return Err(Diagnostic::semantic(
                            name.span,
                            format!("cannot access member `{}`", name.text),
                        )
                        .into());
                    };
                    self.take_array(*qualifier, array, exprs)?;
                    let length = PrimitiveType::Int.into();
                    self.record_expr_facts(step, exprs, length, DirectAttribution::ArrayLength);
                    length
                }
                ExprKind::Index { array, index } => {
                    let element = self.apply_index(step, *array, ty, *index, exprs)?;
                    self.record_element_value(step, *array, element, exprs)?;
                    element
                }
                _ => unreachable!("chain steps are selections and array accesses"),
            };
        }

        Ok(Some(ty))
    }

    /// Validate `index` against the already attributed `array_expr`, and record the type of the array
    /// access `expr`.
    fn apply_index(
        &mut self,
        expr: ExprId,
        array_expr: ExprId,
        array_ty: SourceType,
        index: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let Some(array) = array_ty.as_array() else {
            return Err(
                Diagnostic::semantic(exprs.span(expr), "array required for indexing").into(),
            );
        };
        let index_ty = self.validate_operand(index, exprs)?;
        self.require_int_promotable(index_ty, exprs.span(index), "array index")?;
        self.take_array(array_expr, array, exprs)?;
        let component = array.component_type();
        self.record_expr_facts(expr, exprs, component, DirectAttribution::Leaf);
        Ok(component)
    }

    fn validate_new_array(
        &mut self,
        expr: ExprId,
        new_array: &NewArrayExpr,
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
                    let dim_ty = self.validate_operand(dim, exprs)?;
                    self.require_int_promotable(dim_ty, exprs.span(dim), "array dimension")?;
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
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        self.validate_condition(inner, exprs, "unary `!`")?;
        let ty: SourceType = PrimitiveType::Boolean.into();
        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
        Ok(Some(ty))
    }

    fn validate_unary_non_not(
        &mut self,
        expr: ExprId,
        op: UnaryOp,
        inner: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let operand_ty = self.validate_expr_value(inner, exprs)?;
        let inner_ty = self.value_type(operand_ty);
        let span = exprs.span(expr);
        match op {
            UnaryOp::Plus => self.require_numeric(inner_ty, span, "unary `+`")?,
            UnaryOp::Neg => self.require_numeric(inner_ty, span, "unary `-`")?,
            UnaryOp::BitNot => self.require_integral(inner_ty, span, "unary `~`")?,
            UnaryOp::Not => unreachable!("handled above"),
        }
        let promoted = unary_promote(inner_ty.primitive());
        self.convert_operand(inner, operand_ty, promoted);
        self.record_expr_facts(expr, exprs, promoted.into(), DirectAttribution::Leaf);
        Ok(Some(promoted.into()))
    }

    /// Validate any binary/parenthesized expression tree iteratively so deep
    /// left- or right-associated `+` chains stay O(1) in Rust call-stack depth
    /// and O(total UTF-16 units) in time and memory while preserving strict
    /// left-to-right attribution order.
    fn validate_binary_chain(
        &mut self,
        root: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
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
                    Some(SourceType::string()),
                    attr,
                    ConstantFact::NonConstant,
                    None,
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
                expr_facts.record_expr(expr, Some(SourceType::string()), attr, fact.clone(), None);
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
                        let ty = self.validate_expr_value(expr, exprs)?;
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
                        op == BinOp::Add && [left_ty, right_ty].contains(&SourceType::string());
                    let (ty, attribution) = if is_concat {
                        (SourceType::string(), DirectAttribution::StringConcat)
                    } else {
                        let operands = [(left_expr, left_ty), (right_expr, right_ty)];
                        if op == BinOp::Add {
                            self.require_no_string_variable(operands, exprs)?;
                        }
                        let ty = self.validate_binary(op, operands, exprs.span(expr))?;
                        (ty.into(), DirectAttribution::Binary(ty))
                    };
                    if matches!(attribution, DirectAttribution::StringConcat) {
                        for (operand, ty) in [(left_expr, left_ty), (right_expr, right_ty)] {
                            self.take_concatenated(operand, ty, exprs)?;
                        }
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
                                Some(ty),
                                DirectAttribution::StringConcat,
                                fact.clone(),
                                None,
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
        flush_pending(self.expr_facts, root, root_val, root_attr);
        Ok(Some(ty))
    }

    fn validate_logical(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let ExprKind::Logical { op, left, right } = exprs[expr] else {
            unreachable!()
        };
        self.validate_condition(left, exprs, "logical operator")?;

        let decided = self.expr_facts.decided_condition(left);
        self.omit_if(decided == Some(op == LogOp::Or), |analyzer| {
            analyzer.validate_condition(right, exprs, "logical operator")
        })?;

        let ty: SourceType = PrimitiveType::Boolean.into();
        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
        Ok(Some(ty))
    }

    fn validate_conditional(
        &mut self,
        expr: ExprId,
        expected: &Expected,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } = exprs[expr]
        else {
            unreachable!()
        };
        // A cast gives a conditional expression no type (JLS 25 §15.25.3).
        let expected = match expected {
            Expected::Cast(_) => &Expected::Standalone,
            _ => expected,
        };
        self.validate_condition(cond, exprs, "conditional condition")?;

        let taken = self.expr_facts.decided_condition(cond);
        let then_ty = self.omit_if(taken == Some(false), |analyzer| {
            analyzer.validate_expr(then_expr, expected, exprs)
        })?;
        let else_ty = self.omit_if(taken == Some(true), |analyzer| {
            analyzer.validate_expr(else_expr, expected, exprs)
        })?;

        let value = |arm: ExprId, ty: Option<SourceType>| {
            let ty = ty?;
            Some((ty, self.primitive_value(arm, ty, exprs)?))
        };
        let values = (value(then_expr, then_ty), value(else_expr, else_ty));
        let ((then_ty, then_prim), (else_ty, else_prim)) = match values {
            (Some(t), Some(e)) if t.1.is_numeric() == e.1.is_numeric() => (t, e),
            _ => {
                let arms = [(then_expr, then_ty), (else_expr, else_ty)];
                let ty = self.reference_conditional_type(expr, arms, expected, exprs)?;
                let attribution = DirectAttribution::RefConditional(ConditionalKind::Reference);
                match ty {
                    Some(ty) => {
                        self.record_expr_facts(expr, exprs, ty, attribution);
                    }
                    None => self.record_without_type(expr, expected, exprs, attribution),
                }
                return Ok(ty);
            }
        };
        if then_ty == else_ty && then_ty.is_reference() {
            let attribution = DirectAttribution::RefConditional(ConditionalKind::Unboxable);
            self.record_expr_facts(expr, exprs, then_ty, attribution);
            return Ok(Some(then_ty));
        }
        if !then_prim.is_numeric() {
            self.unboxed(then_expr, then_ty);
            self.unboxed(else_expr, else_ty);
            let ty: SourceType = PrimitiveType::Boolean.into();
            self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
            return Ok(Some(ty));
        }

        let result_prim = conditional_numeric_type(
            then_prim,
            else_prim,
            self.expr_facts.expr_primitive_constant(then_expr),
            self.expr_facts.expr_primitive_constant(else_expr),
        );
        let ty: SourceType = result_prim.into();
        self.convert_operand(then_expr, then_ty, result_prim);
        self.convert_operand(else_expr, else_ty, result_prim);
        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
        Ok(Some(ty))
    }

    /// The type of the primitive value of a boolean or numeric expression, which can have a
    /// wrapper class as its type `ty`, but not a type variable with one as its bound (JLS 25
    /// §15.25).
    fn primitive_value(
        &self,
        expr: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> Option<PrimitiveType> {
        let value = match ty.as_primitive() {
            Some(primitive) => primitive,
            None => unboxed_type(self.class.classes, ty.own_class()?.into())?,
        };
        // A standalone one, such as one with `null`, can have a wrapper class as its type.
        let is_reference = self.expr_facts.is_reference_kind(exprs.unwrap_parens(expr));
        (!is_reference).then_some(value)
    }

    /// The type of a reference conditional expression with these operands (JLS 25 §15.25.3).
    /// Converts the operands to it, or in an assignment to the type of the target. Returns nothing
    /// if the context gives the type. The operands of an argument are converted when the method is
    /// known.
    /// Outside `validate_conditional`, whose stack frame repeats for nested conditionals.
    #[inline(never)]
    fn reference_conditional_type(
        &mut self,
        expr: ExprId,
        arms: [(ExprId, Option<SourceType>); 2],
        expected: &Expected,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        match *expected {
            Expected::Assignment(target, holder) => {
                for (arm, ty) in arms {
                    let is_left = match ty {
                        Some(ty) => {
                            self.convert_assigned(ty, target, holder, None, arm, exprs)? != target
                        }
                        None => {
                            let inner = exprs.unwrap_parens(arm);
                            self.expr_facts.merged_types.contains_key(&inner)
                        }
                    };
                    if is_left {
                        self.expr_facts.merged_types.insert(expr, Type::object());
                    }
                }
                return Ok(None);
            }
            // The parameter gives the type when the method is known.
            Expected::Argument => return Ok(None),
            Expected::Standalone | Expected::Cast(_) => {}
        }
        let arms = arms.map(|(arm, ty)| (arm, own_type(ty)));
        self.require_no_wrapper_variable(arms, exprs)?;
        let mut operands = arms.map(|(_, ty)| ty);
        for ty in &mut operands {
            if let SourceType::Primitive(primitive) = *ty {
                *ty = SourceType::erased(self.wrapper(primitive)?);
            }
        }
        let types = operands.map(|ty| self.class.classes.upper(ty));
        // With `null`, the type is that of the other operand.
        if !types.contains(&UpperType::NULL) {
            self.settle_and_record(RepeatableUse::CommonSupertype(operands, exprs.span(expr)))?;
        }
        let ty = least_upper_bound(self.class.classes, &types)?;
        let Some(ty) = ty else {
            let message = "a conditional expression whose operands have an inaccessible common superclass is unsupported";
            return Err(Diagnostic::unsupported_semantic(exprs.span(expr), message).into());
        };
        let ty = if types[0] == types[1] {
            if operands.iter().any(|it| it.is_of_type_variable()) {
                type_of_two_variables(self.class.classes, ty)?
            } else {
                type_of_two_values(self.class.classes, ty)?
            }
        } else {
            ty
        };
        for (arm, source) in arms {
            if let SourceType::Primitive(primitive) = source {
                self.box_value(arm, primitive)?;
            } else if ty.intersection().is_none() {
                // The class of an intersection does not have the members of its interfaces.
                let erased = ty.ty().erasure(self.class.classes);
                if !self.set_cast_of_operands(arm, erased, exprs)? {
                    return Err(self.inaccessible_cast(ty.ty(), exprs.span(arm)).into());
                }
            }
        }
        Ok(Some(match arms.map(|(_, ty)| ty) {
            [variable, SourceType::Null] | [SourceType::Null, variable]
                if variable.is_of_type_variable() =>
            {
                variable
            }
            _ => ty.ty(),
        }))
    }

    fn validate_assign(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let ExprKind::Assign { target, value } = exprs[expr] else {
            unreachable!()
        };
        let span = exprs.span(exprs.unwrap_parens(target));
        let var = &self.resolve_target(target, exprs, FieldUse::Assign)?;
        self.require_target_writable(var, span)?;
        let target_ty = self.target_type(var);
        let (given, can_lack_class) = if target_ty.is_of_type_variable() {
            self.validate_assigned_to_variable(value, var, exprs)?
        } else {
            let declared = self.declared_field_type(var);
            let holder = holder_of(var);
            let given = self.validate_assigned(value, target_ty, holder, declared, exprs)?;
            self.record_field_value(expr, var, span)?;
            (given, !self.is_told_by_class(given, target_ty))
        };
        self.record_assigned_value(expr, var, given, can_lack_class, span)?;
        self.record_expr_facts(expr, exprs, target_ty, DirectAttribution::Leaf);
        Ok(Some(target_ty))
    }

    /// Validate and convert `value`, which is assigned to `target`, whose type is a type variable
    /// or an array of one (JLS 25 §5.2). The conversions are those of an argument: constants are
    /// narrowed only for a primitive type or a wrapper class. Returns the type of the stored value,
    /// and whether the value of the assignment can lack the class of the type of `target`.
    #[inline(never)]
    fn validate_assigned_to_variable(
        &mut self,
        value: ExprId,
        target: &ActiveTarget,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, bool)> {
        let ty = self.target_type(target);
        self.validate_argument(value, exprs)?;
        let mut operands = Vec::new();
        self.add_operands(0, value, exprs, &mut operands);
        let values = operands.iter().map(|it| it.ty);
        let types = holder_of(target).types(self.class.classes, values);
        let mut is_decided = true;
        for operand in &operands {
            let found = argument_relation(&types, operand.ty, ty, Phase::Loose)?;
            match found.is_subtype() {
                Ok(true) => {}
                Ok(false) => {
                    let span = exprs.span(operand.expr);
                    return Err(self.not_within_variable(operand.ty, target, span).into());
                }
                Err(_) => is_decided = false,
            }
        }
        if !is_decided {
            return Err(self
                .unsupported_assignment(target, exprs.span(value))
                .into());
        }
        let place = self.place_of_variable(target, operands.len() > 1)?;
        let context = Context::Invocation(&types, Phase::Loose);
        let given = self.convert_to_place(value, &operands, ty, context, place, exprs)?;
        let mut can_lack_class = false;
        for operand in &operands {
            let source = match operand.ty {
                SourceType::Primitive(primitive) => SourceType::erased(self.wrapper(primitive)?),
                source => source,
            };
            can_lack_class |=
                self.can_lack_class(operand.expr, exprs) || !self.is_told_by_class(source, ty);
        }
        Ok((given, can_lack_class))
    }

    /// Whether a `String` can be cast to the reference type of `target`, also by a path through a
    /// lower bound (JLS 25 §5.5, §15.26.2).
    #[inline(never)]
    fn is_string_castable(&self, target: &ActiveTarget) -> Result<Certain, LibraryError> {
        let classes = self.class.classes;
        let ty = self.target_type(target);
        let string = SourceType::string();
        let upper = classes.upper(ty);
        let is_castable = permits_cast(classes, string, upper)?;
        // A subtype of the bound needs no narrowing conversion, which compares the type arguments.
        if is_castable == Ok(true)
            || relation(classes, classes.upper(string), upper)?.is_subtype() == Ok(true)
        {
            return Ok(Ok(true));
        }
        if ty.is_of_type_variable() {
            record_lower_bound(classes, ty)?;
        }
        let types = holder_of(target).types(classes, iter::once(string));
        let is_subtype = types.relation(string, ty)?.is_subtype();
        Ok(any_holds([is_castable, is_subtype]))
    }

    /// Cast the result of the concatenation `expr` where the type of `target` needs it (JLS 25
    /// §15.26.2).
    fn convert_concatenation(
        &mut self,
        expr: ExprId,
        target: &ActiveTarget,
        span: Span,
    ) -> SemaResult<()> {
        let place = self.place_of_variable(target, false)?;
        let fitted = self.fit(SourceType::string(), None, place, span)?;
        let given = match fitted.step {
            None => SourceType::string(),
            Some(cast) => {
                self.expr_facts.record_store_conversion(expr, cast);
                fitted.given
            }
        };
        let can_lack_class = !self.is_told_by_class(given, self.target_type(target));
        self.record_assigned_value(expr, target, given, can_lack_class, span)
    }

    /// Whether the classes tell that a value of the type `given` has each class of `ty`, also of
    /// the bounds of a type variable. They do not if one that is asked cannot be read.
    fn is_told_by_class(&self, given: SourceType, ty: SourceType) -> bool {
        let classes = self.class.classes;
        given == ty
            || is_reference_subtype(classes, classes.upper(given), classes.upper(ty)) == Ok(true)
    }

    /// Record the value of the assignment `expr` to `target`, which stores a value of the type
    /// `given` that `can_lack_class` of the type of `target`.
    fn record_assigned_value(
        &mut self,
        expr: ExprId,
        target: &ActiveTarget,
        given: SourceType,
        can_lack_class: bool,
        span: Span,
    ) -> SemaResult<()> {
        let ty = self.target_type(target);
        self.record_member_value(expr, given.erasure(self.class.classes), ty, span)?;
        if can_lack_class {
            self.expr_facts.mark_without_class(expr);
        }
        Ok(())
    }

    /// Where a value goes that is assigned to `target`.
    fn place_of_variable(
        &self,
        target: &ActiveTarget,
        is_conditional: bool,
    ) -> Result<Place, LibraryError> {
        let upper = self.class.classes.upper(self.target_type(target)).ty();
        let Some(declared) = self.declared_field_type(target) else {
            return Ok(Place::element(upper));
        };
        let required = if self.target_type(target).is_of_type_variable() {
            SourceType::from(declared)
        } else {
            upper
        };
        // The operands of a conditional expression keep its type, that of the field.
        let kept = if is_conditional { upper } else { required };
        self.place_of_declared(required, kept)
    }

    /// A parameter or field with the type `required` in its descriptor, whose values keep the type
    /// `kept` if its class tells that of the descriptor, which can be one of several bounds, and if
    /// the code can access it.
    fn place_of_declared(
        &self,
        required: SourceType,
        kept: SourceType,
    ) -> Result<Place, LibraryError> {
        if required == kept {
            return Ok(Place { required, kept });
        }
        let classes = self.class.classes;
        let class = kept.erasure(classes);
        let is_kept = !class.is_reference()
            || is_erased_subtype(classes, class, required.erasure(classes))?
                && self.class.is_accessible_erasure(class)?;
        let kept = if is_kept { kept } else { required };
        Ok(Place { required, kept })
    }

    /// Check that a numeric compound assignment to `target` or an increment or decrement
    /// of it, can store its boxed result (JLS 25 §5.5, §15.15.1). If the type of `target` is a type
    /// variable, the result has the wrapper class that bounds it.
    fn require_storable_result(&self, target: &ActiveTarget, span: Span) -> SemaResult<()> {
        let ty = self.target_type(target);
        if !ty.is_type_variable() {
            return Ok(());
        }
        let upper = self.class.classes.upper(ty).ty();
        let types = holder_of(target).types(self.class.classes, iter::once(upper));
        match types.relation(upper, ty)?.is_subtype() {
            Ok(true) => Ok(()),
            Ok(false) => Err(self.not_within_variable(upper, target, span).into()),
            Err(_) => Err(self.unsupported_assignment(target, span).into()),
        }
    }

    /// That a value of the type `ty` does not convert to the type of `target`, a type variable or
    /// an array of one.
    fn not_within_variable(&self, ty: SourceType, target: &ActiveTarget, span: Span) -> Diagnostic {
        let ty = ty.source_name(self.class.classes);
        let kind = kind_of_variable(self.target_type(target));
        let target = match *target {
            ActiveTarget::ArrayElement(_) => "an array element",
            _ => "a field",
        };
        let message =
            format!("cannot assign `{ty}` to {target} whose type is {kind} of a wildcard");
        Diagnostic::semantic(span, message)
    }

    fn unsupported_assignment(&self, target: &ActiveTarget, span: Span) -> Diagnostic {
        let target = if let ActiveTarget::Field { field, .. } = *target {
            format!("field `{}`", self.field_facts(field).name)
        } else {
            let ty = self.target_type(target);
            if ty.is_of_type_variable() {
                format!("an array element whose type is {}", kind_of_variable(ty))
            } else {
                let name = ty.source_name(self.class.classes);
                format!("an array element of the type `{name}`")
            }
        };
        let message = format!("an assignment to {target} is unsupported");
        Diagnostic::unsupported_semantic(span, message)
    }

    fn validate_compound_assign(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let ExprKind::CompoundAssign { op, target, value } = exprs[expr] else {
            unreachable!()
        };
        let span = exprs.span(exprs.unwrap_parens(target));
        let var = &self.resolve_target(target, exprs, FieldUse::Update)?;
        self.require_target_writable(var, span)?;
        let target_ty = self.target_type(var);
        let source_ty = self.validate_expr_value(value, exprs)?;
        let is_concat = if op != BinOp::Add {
            false
        } else if target_ty == SourceType::string() {
            true
        } else if source_ty == SourceType::string() && target_ty.is_reference() {
            match self.is_string_castable(var)? {
                Ok(false) if target_ty.is_of_type_variable() => {
                    let span = exprs.span(value);
                    return Err(self.incompatible(source_ty, target_ty, span).into());
                }
                Ok(is_castable) => is_castable,
                Err(_) => return Err(self.unsupported_assignment(var, span).into()),
            }
        } else {
            false
        };
        let attribution = if is_concat {
            self.take_concatenated(value, source_ty, exprs)?;
            self.convert_concatenation(expr, var, span)?;
            DirectAttribution::StringConcat
        } else {
            if op == BinOp::Add {
                self.require_no_string_variable([(target, target_ty), (value, source_ty)], exprs)?;
            }
            self.record_old_value(target, var, exprs)?;
            let variable = self.value_type(target_ty);
            let source = self.value_type(source_ty);
            let promoted = self.compound_type(op, variable, source, exprs.span(expr))?;
            // The cast of the result to a wrapper class only boxes (JLS 25 §15.26.2, §5.5).
            if target_ty.is_reference() && variable != promoted.into() {
                return Err(self
                    .incompatible(promoted.into(), target_ty, exprs.span(value))
                    .into());
            }
            self.require_storable_result(var, span)?;
            self.convert_operand(value, source_ty, right_operand_type(op, promoted));
            self.convert_updated(expr, exprs.unwrap_parens(target), target_ty, promoted);
            DirectAttribution::Compound(promoted)
        };
        self.record_expr_facts(expr, exprs, target_ty, attribution);
        Ok(Some(target_ty))
    }

    fn validate_update(
        &mut self,
        expr: ExprId,
        target: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<SourceType>> {
        let span = exprs.span(exprs.unwrap_parens(target));
        let var = &self.resolve_target(target, exprs, FieldUse::Update)?;
        self.require_target_writable(var, span)?;
        let target_ty = self.target_type(var);
        let value_ty = self.value_type(target_ty);
        self.require_numeric(value_ty, exprs.span(expr), "increment/decrement operator")?;
        self.require_storable_result(var, span)?;
        let promoted = unary_promote(value_ty.primitive());
        self.record_old_value(target, var, exprs)?;
        self.convert_updated(expr, exprs.unwrap_parens(target), target_ty, promoted);
        self.record_expr_facts(
            expr,
            exprs,
            target_ty,
            DirectAttribution::Compound(promoted),
        );
        Ok(Some(target_ty))
    }

    /// Convert the variable `target` of type `ty` to `promoted`, in which `assignment` computes,
    /// and the result back (JLS 25 §15.26.2).
    fn convert_updated(
        &mut self,
        assignment: ExprId,
        target: ExprId,
        ty: SourceType,
        promoted: PrimitiveType,
    ) {
        self.convert_operand(target, ty, promoted);
        let conversion = match boxed_value(self.class.classes, ty) {
            None => UseConversion::Primitive(Conversion::new(promoted, ty.primitive())),
            Some((wrapper, value)) => UseConversion::Boxing {
                value: Conversion::new(promoted, value),
                wrapper,
                cast: None,
            },
        };
        self.expr_facts
            .record_store_conversion(assignment, conversion);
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
        let found = self.class.sources.members.find_methods(
            searched,
            &name.text,
            Some(argument_count),
            access,
        )?;
        if let Some(reason) = found.undecided {
            return Err(undecided_methods(&name.text, reason, name.span));
        }
        Ok(Candidates {
            usable: self.candidates_of(class, found.usable)?,
            denied: found.denied,
        })
    }

    /// `methods` as members of `owner`.
    pub(super) fn candidates_of(
        &self,
        owner: ClassType,
        methods: Vec<FoundMethod<'c>>,
    ) -> SemaResult<Vec<MethodCandidate<'c>>> {
        let mut candidates = Vec::with_capacity(methods.len());
        for method in methods {
            let declaring = method.place().declaring();
            candidates.push(MethodCandidate {
                // JLS 25 §13.1
                owner: if declaring.name == JAVA_LANG_OBJECT && !declaring.is_interface() {
                    ClassType::Object
                } else {
                    owner
                },
                found: method,
                parameters: method.parameters(self.class.classes)?,
            });
        }
        Ok(candidates)
    }

    /// The class that a call of the simple name `name` searches: the innermost one around the
    /// code that has a method with this name (JLS 25 §15.12.1). Without one, the imported
    /// methods are in scope.
    #[inline(never)]
    fn class_with_method(&self, name: &str) -> SemaResult<Option<ClassId>> {
        for class in self.scope.around().map(|it| it.class) {
            if self.has_method(class, name)? {
                return Ok(Some(class));
            }
        }
        Ok(None)
    }

    /// Whether `class`, whose body contains the code, has a method `name`.
    fn has_method(&self, id: ClassId, name: &str) -> SemaResult<bool> {
        let class = ClassType::Source(id);
        let record = self.class.classes.record(class)?;
        if record.methods_named(name).next().is_some() {
            return Ok(true);
        }
        let access = self.scope.access;
        let class = ClassUse::erased(class);
        let found = self
            .class
            .sources
            .members
            .find_methods(class, name, None, access)?;
        Ok(found.undecided.is_some() || !found.usable.is_empty())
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
            .filter(|it| it.record().is_potentially_applicable(argument_count))
            .map(|it| it.record().signature.parameters.len())
            .collect();
        let mut candidates: Vec<MethodCandidate<'c>> = Vec::new();
        let mut by_name = 0;
        for (is_by_name, owner, mut methods) in found {
            methods.retain(|&it| {
                let is_known = candidates.iter().any(|known| known.is_same_method(it));
                let record = it.record();
                let is_shadowing =
                    is_by_name && shadowable.contains(&record.signature.parameters.len());
                !is_known && (record.is_potentially_applicable(argument_count) || is_shadowing)
            });
            let (methods, hiding): (Vec<_>, Vec<_>) = methods
                .into_iter()
                .partition(|it| it.record().is_potentially_applicable(argument_count));
            let mut methods = self.candidates_of(owner, methods)?;
            for method in hiding {
                // The call does not need the classes in the types of a method that can only hide
                // others. Without them it is not known whether it does.
                if let Ok(known) = self.candidates_of(owner, vec![method]) {
                    methods.extend(known);
                }
            }
            for method in methods {
                let is_shadowed = candidates[..by_name].iter().any(|known| {
                    !is_by_name
                        && known.missing_type().is_none()
                        && method.missing_type().is_none()
                        && known.has_parameters_of(&method)
                });
                if !is_shadowed {
                    candidates.push(method);
                }
            }
            if is_by_name {
                by_name = candidates.len();
            }
        }
        candidates.retain(|it| it.record().is_potentially_applicable(argument_count));
        Ok(candidates)
    }

    /// The static methods `name` of `owner` that the unit can import.
    fn static_methods(&self, owner: ClassType, name: &Name) -> SemaResult<Vec<FoundMethod<'c>>> {
        let access = Access::outside(self.scope.unit.package());
        let all = self.class.sources.members;
        let found = all.find_methods(ClassUse::erased(owner), &name.text, None, access)?;
        if let Some(reason) = found.undecided {
            return Err(undecided_methods(&name.text, reason, name.span));
        }
        let mut methods = found.usable;
        methods.retain(|method| method.record().is_static());
        Ok(methods)
    }

    /// Validate the arguments, select the most specific applicable candidate that is
    /// accessible, and convert the arguments for it. The value or qualifier on which the member is
    /// used has the type `receiver`.
    fn select_candidate(
        &mut self,
        candidates: Candidates<'c>,
        callee: Callee<'_>,
        receiver: Option<SourceType>,
        args: &[ExprId],
        exprs: &ExprArena,
    ) -> SemaResult<(Chosen<'c>, Arguments)> {
        let candidates = usable_candidates(candidates, callee, args.len())?;
        for &arg in args {
            self.validate_argument(arg, exprs)?;
        }
        let chosen = self.select_for(candidates, callee, receiver, args, exprs)?;
        let arguments = Arguments {
            count: args.len(),
            array: chosen.created_array(self.class.classes),
        };
        Ok((chosen, arguments))
    }

    /// Select the candidate for the validated arguments `args`, and convert them for it.
    /// Outside `select_candidate`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn select_for(
        &mut self,
        candidates: Vec<MethodCandidate<'c>>,
        callee: Callee<'_>,
        receiver: Option<SourceType>,
        args: &[ExprId],
        exprs: &ExprArena,
    ) -> SemaResult<Chosen<'c>> {
        if let Some(reason) = candidates.iter().find_map(MethodCandidate::missing_type) {
            let is_on_value = receiver.is_some() || callee.kind == CalleeKind::Constructor;
            if is_on_value || !self.are_evident(args, exprs) {
                return Err(undecided_call(callee, reason).into());
            }
        }
        if let (Some(ty), false) = (receiver, args.is_empty()) {
            // The captures of the arguments count, too. Without this, a call that no candidate fits
            // would be an error.
            self.refuse_other_class(ty, callee.name, Seen::All)?;
        }
        let mut operands = Vec::with_capacity(args.len());
        for (position, &arg) in args.iter().enumerate() {
            self.add_operands(position, arg, exprs, &mut operands);
        }
        let types_of_operands = operands.iter().map(|it| it.ty);
        let of_receiver = captures_of_receiver(&candidates);
        let classes = self.class.classes;
        let call = CallTypes::new(classes, receiver, of_receiver, types_of_operands);
        let chosen = self.select_overload(&candidates, callee, &call, &operands)?;
        let conditional = self.convert_arguments(&chosen, &call, args, &operands, exprs)?;
        // More subtypes do not change the selection of the only candidate if its arguments are
        // certainly subtypes.
        let is_certain = chosen.phase == Phase::Strict && chosen.conversion == Relation::SUBTYPE;
        if candidates.len() > 1 || !is_certain || conditional.is_some() {
            self.record_use(RepeatableUse::Selection(MethodSelection {
                candidates,
                operands,
                receiver,
                name: callee.name.clone(),
                kind: callee.kind,
                conditional,
                chosen: chosen.method.place(),
                phase: chosen.phase,
                result: chosen.result,
                conversion: chosen.conversion,
            }));
        }
        Ok(chosen)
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

    /// Convert the arguments for the chosen method. Reference conditional expressions among them
    /// get their type. Returns the place of one that is the only argument of a signature
    /// polymorphic method.
    fn convert_arguments(
        &mut self,
        chosen: &Chosen<'_>,
        call: &CallTypes<'_, '_>,
        args: &[ExprId],
        operands: &[Operand],
        exprs: &ExprArena,
    ) -> SemaResult<Option<Span>> {
        let classes = self.class.classes;
        let mut conditional = None;
        let is_polymorphic = chosen.method.is_signature_polymorphic(classes)?;
        for operands in operands.chunk_by(|a, b| a.position == b.position) {
            let position = operands[0].position;
            let arg = args[position];
            let is_conditional = operands.len() > 1;
            let param = match (is_polymorphic, is_conditional) {
                (false, _) => chosen.method.parameter_for(position, chosen.phase),
                // The parameter has the type of the argument (JLS 25 §15.12.3).
                (true, false) => continue,
                // The type of a poly expression is its target type (§15.25.3): that of the
                // parameter, or of its components in an invocation with variable arity.
                (true, true) => {
                    let objects = SourceType::with_dims(ClassType::Object.into(), 1);
                    let is_array = if args.len() == 1 {
                        conditional = Some(exprs.span(arg));
                        is_array_argument(call, operands)?
                    } else {
                        Ok(false)
                    };
                    match is_array {
                        Ok(true) => objects.into(),
                        Ok(false) => SourceType::object().into(),
                        Err(_) => {
                            return Err(perhaps_an_array(exprs.span(arg)).into());
                        }
                    }
                }
            };
            let place = if chosen.method.is_element(position, chosen.phase) {
                Place::element(param.target)
            } else {
                // An argument needs the type that the parameter has in the declaration, and not the
                // one in the call (JLS 25 §15.12.4.5).
                let required = if is_polymorphic {
                    param.target
                } else {
                    chosen.method.declared_parameter(classes, position)?
                };
                self.place_of_declared(required, param.target)?
            };
            let phase = if is_polymorphic {
                Phase::Loose
            } else {
                chosen.phase
            };
            let context = Context::Invocation(call, phase);
            self.convert_to_place(arg, operands, param.ty, context, place, exprs)?;
        }
        Ok(conditional)
    }

    /// Convert the `operands` of `value`, which can be assigned to the type `ty` in `context`, and
    /// store or pass them in `place`. Returns the type that the value has there, which a reference
    /// conditional expression gets.
    fn convert_to_place(
        &mut self,
        value: ExprId,
        operands: &[Operand],
        ty: SourceType,
        context: Context<'_, '_, '_>,
        place: Place,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let classes = self.class.classes;
        let mut given = place.kept;
        for operand in operands {
            let step = step_of_permitted(classes, operand.ty, ty, context)?;
            // A value that can lack the class of its type gets no other than the use needs.
            let kept = if self.can_lack_class(operand.expr, exprs)
                && self.can_have(operand.expr, place.required.erasure(classes), exprs)?
            {
                place.required
            } else {
                place.kept
            };
            let needed = Place { kept, ..place };
            let fitted = self.fit(operand.ty, step, needed, exprs.span(operand.expr))?;
            if fitted.given != place.kept {
                given = fitted.given;
            }
            if fitted.accepted.is_reference()
                && !self.take(operand.expr, fitted.accepted.erasure(classes), exprs)?
            {
                let span = exprs.span(operand.expr);
                return Err(self.inaccessible_cast(fitted.accepted, span).into());
            }
            if let Some(step) = fitted.step {
                self.expr_facts.record_use_conversion(operand.expr, step);
            }
        }
        if operands.len() > 1 {
            self.set_conditional_type(value, place.kept, given, exprs);
        }
        Ok(given)
    }

    /// Whether the value of `expr` has the type `required` by its declaration, or the code can
    /// access that type to cast the value to it.
    fn can_have(
        &self,
        expr: ExprId,
        required: Type,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        if self.class.is_accessible_erasure(required)? {
            return Ok(true);
        }
        let value = self
            .expr_facts
            .member_values
            .get(&exprs.unwrap_parens(expr));
        value.map_or(Ok(true), |it| {
            is_erased_subtype(self.class.classes, it.declared, required)
        })
    }

    /// Add a cast to `step`, the conversion of a value of the type `source`, if `place` needs one.
    fn fit(
        &self,
        source: SourceType,
        step: Option<UseConversion>,
        place: Place,
        span: Span,
    ) -> SemaResult<Fitted> {
        let classes = self.class.classes;
        if !fits_after(classes, step, source, place.required)? {
            let target = place.required.erasure(classes);
            if !self.class.is_accessible_erasure(target)? {
                return Err(self.inaccessible_cast(place.required, span).into());
            }
            return Ok(Fitted {
                step: Some(with_cast(step, target)),
                given: place.required,
                accepted: SourceType::object(),
            });
        }
        let is_kept =
            place.kept == place.required || fits_after(classes, step, source, place.kept)?;
        let given = if is_kept { place.kept } else { place.required };
        let accepted = if step.is_some_and(UseConversion::begins_with_cast) {
            SourceType::object()
        } else {
            given
        };
        Ok(Fitted {
            step,
            given,
            accepted,
        })
    }

    /// Give a reference conditional expression, the parentheses around it, and those among its
    /// operands the type `ty`. They give a value of the type `given`.
    fn set_conditional_type(
        &mut self,
        mut expr: ExprId,
        ty: SourceType,
        given: SourceType,
        exprs: &ExprArena,
    ) {
        if !self.expr_facts.is_reference_kind(exprs.unwrap_parens(expr)) {
            return;
        }
        while let ExprKind::Paren(inner) = exprs[expr] {
            self.expr_facts.set_type(expr, ty);
            expr = inner;
        }
        self.expr_facts.set_type(expr, ty);
        if given != ty {
            let given = given.erasure(self.class.classes);
            self.expr_facts.merged_types.insert(expr, given);
        }
        let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[expr]
        else {
            unreachable!("the expression is a conditional one")
        };
        self.set_conditional_type(then_expr, ty, given, exprs);
        self.set_conditional_type(else_expr, ty, given, exprs);
    }

    fn record_use(&mut self, of: RepeatableUse<'c>) {
        let place = self.class.classes.types().answer_place();
        self.recorded_uses.push(RecordedUse { place, of });
    }

    /// Refuse a use if the captures so far leave open what it means. Record it for those of later
    /// expressions.
    pub(super) fn settle_and_record(&mut self, of: RepeatableUse<'c>) -> SemaResult<()> {
        self.require_settled(&of, Seen::All)?;
        self.record_use(of);
        Ok(())
    }

    /// Record a cast or `instanceof` of a reference with `step` if a later capture could change the
    /// step. One of `null`, or of a wrapper class that is unboxed, is not checked again.
    /// Outside `validate_instance_of`, whose stack frame repeats for nested expressions.
    #[inline(never)]
    fn record_cast(
        &mut self,
        step: Option<UseConversion>,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) {
        let of = match step {
            Some(UseConversion::Cast(_)) if source != SourceType::Null => {
                RepeatableUse::Narrowing {
                    source,
                    target,
                    span,
                }
            }
            Some(step @ UseConversion::Unboxing { .. })
                if source.has_members_of_bounds()
                    || boxed_value(self.class.classes, source).is_none() =>
            {
                RepeatableUse::Unboxing {
                    step,
                    source,
                    target,
                    span,
                }
            }
            _ => return,
        };
        self.record_use(of);
    }

    /// End a part of the program whose first recorded use is at `first`. Check each use again that
    /// a later capture could change, and refuse it if this leaves open what it means.
    #[inline(never)]
    pub(super) fn settle_again(&mut self, first: usize) -> SemaResult<()> {
        let last = self.class.classes.types().last_start();
        let has_later = |it: &&RecordedUse<'_>| last.is_some_and(|last| it.place.precedes(last));
        for it in self.recorded_uses[first..].iter().take_while(has_later) {
            self.require_settled(&it.of, Seen::Again(it.place))?;
        }
        self.recorded_uses.truncate(first);
        Ok(())
    }

    /// Refuse a use if the captures that are `seen` leave open what it means, or change it.
    fn require_settled(&self, of: &RepeatableUse<'c>, seen: Seen) -> SemaResult<()> {
        let classes = self.class.classes;
        match *of {
            RepeatableUse::Selection(ref selection) => self.select_again(selection, seen),
            RepeatableUse::Narrowing {
                source,
                target,
                span,
            } => {
                let reason = match is_below_by_path(classes, source, target, seen)? {
                    Ok(false) => return Ok(()),
                    Ok(true) => Unknown::LowerBound,
                    Err(reason) => reason,
                };
                Err(self
                    .undecided_conversion(reason, source, target, span)
                    .into())
            }
            RepeatableUse::Unboxing {
                step,
                source,
                target,
                span,
            } => {
                let found = unboxing_in_cast(classes, source, target.primitive(), seen)?;
                let reason = match found.is_permitted() {
                    Ok(_) if found.step == Some(step) => return Ok(()),
                    Ok(_) => Unknown::LowerBound,
                    Err(reason) => reason,
                };
                Err(self
                    .undecided_conversion(reason, source, target, span)
                    .into())
            }
            RepeatableUse::Member(ty, ref name) => self.refuse_other_class(ty, name, seen),
            RepeatableUse::CommonSupertype(operands, span) => {
                if !can_be_below_lower_bound(classes, operands, seen) {
                    return Ok(());
                }
                let message = "a conditional expression whose type can depend on a lower bound is unsupported";
                Err(Diagnostic::unsupported_semantic(span, message).into())
            }
        }
    }

    fn select_again(&self, it: &MethodSelection<'c>, seen: Seen) -> SemaResult<()> {
        let classes = self.class.classes;
        let callee = Callee {
            kind: it.kind,
            name: &it.name,
        };
        let types = it.operands.iter().map(|it| it.ty);
        let of_receiver = captures_of_receiver(&it.candidates);
        let types = CallTypes::new(classes, it.receiver, of_receiver, types).seeing(seen);
        let again = self.select_overload(&it.candidates, callee, &types, &it.operands)?;
        // The type of the call depends only on whether the conversion is known to be unchecked.
        let is_subtype = |it: Relation| it.is_subtype().ok();
        let has_other_conversion = is_subtype(again.conversion) != is_subtype(it.conversion);
        if again.method.place() != it.chosen
            || again.phase != it.phase
            || again.result != it.result
            || (has_other_conversion && can_lose_arguments(&again, classes)?)
        {
            let reason = NoType::Unknown(Unknown::LowerBound);
            return Err(undecided_call(callee, reason).into());
        }
        if let Some(span) = it.conditional
            && is_array_argument(&types, &it.operands)?.is_err()
        {
            return Err(perhaps_an_array(span).into());
        }
        Ok(())
    }

    fn select_overload(
        &self,
        candidates: &[MethodCandidate<'c>],
        callee: Callee<'_>,
        call: &CallTypes<'_, '_>,
        operands: &[Operand],
    ) -> SemaResult<Chosen<'c>> {
        let ambiguous = || {
            let message = format!("reference to {callee} is ambiguous");
            Diagnostic::semantic(callee.name.span, message)
        };
        let classes = self.class.classes;
        // The parameter `Object...` accepts all arguments, and no other method has the name.
        if let [candidate] = candidates
            && candidate.is_signature_polymorphic(classes)?
        {
            let method = candidate.clone();
            return Ok(Chosen::only(method, Phase::Strict, Relation::SUBTYPE));
        }
        let mut phase = Phase::Strict;
        let mut selected = most_specific(classes, call, candidates, operands, phase)?;
        for next in [Phase::Loose, Phase::VariableArity] {
            if !matches!(selected, Err(OverloadError::NoneApplicable)) {
                break;
            }
            phase = next;
            selected = most_specific(classes, call, candidates, operands, phase)?;
        }
        match selected {
            Ok((chosen, conversion)) => {
                let method = candidates[chosen].clone();
                self.require_accessible_component(&method, phase, callee)?;
                Ok(Chosen::only(method, phase, conversion))
            }
            Err(OverloadError::NoneApplicable) => Err(Diagnostic::semantic(
                callee.name.span,
                format!("no suitable overload found for {callee}"),
            )
            .into()),
            Err(OverloadError::OverrideEquivalent(best)) => {
                let positions = best.iter().map(|&(position, _)| position);
                let mut candidates: Vec<_> = positions.map(|it| candidates[it].clone()).collect();
                // Type arguments can make different signatures equivalent. Without exactly one
                // concrete method, one is the most specific only if the declared parameters have
                // equal erasures (JLS 25 §15.12.2.5).
                if let Some(concrete) = only_concrete(&candidates) {
                    let method = candidates.swap_remove(concrete);
                    self.require_accessible_component(&method, phase, callee)?;
                    return Ok(Chosen::only(method, phase, best[concrete].1));
                }
                let erased = candidates[0].parameter_descriptors();
                if candidates
                    .iter()
                    .any(|it| it.parameter_descriptors() != erased)
                {
                    return Err(ambiguous().into());
                }
                match preferred_candidate(classes, call, &candidates)? {
                    Ok((preferred, result)) => {
                        let method = candidates.swap_remove(preferred);
                        self.require_accessible_component(&method, phase, callee)?;
                        Ok(Chosen {
                            method,
                            others: candidates,
                            phase,
                            result: Some(result),
                            conversion: best[preferred].1,
                        })
                    }
                    Err(NotPreferred::Undecided) => {
                        let reason = "several methods with equivalent signatures";
                        Err(unsupported_call(callee, reason).into())
                    }
                    Err(NotPreferred::Ambiguous) => Err(ambiguous().into()),
                }
            }
            Err(OverloadError::Undecided(reason)) => Err(undecided_call(callee, reason).into()),
            Err(OverloadError::Ambiguous) => Err(ambiguous().into()),
        }
    }

    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn find_candidates(
        &self,
        qualifier: MethodQualifier,
        searched: ClassUse,
        name: &Name,
        argument_count: usize,
    ) -> SemaResult<Candidates<'c>> {
        let access = self.method_access(qualifier)?;
        let mut candidates = self.method_candidates(searched, name, argument_count, access)?;
        if let MethodQualifier::Expression(ty) = qualifier {
            // This compares also the methods that the value does not inherit with other bounds.
            self.require_same_members(ty, searched, &candidates, name, argument_count)?;
            self.retain_inherited_methods(ty, searched, &mut candidates, name)?;
        }
        if let Some(id) = self.intersection_qualifier(qualifier) {
            self.retain_accessible_methods(id, &mut candidates, name, access)?;
        }
        Ok(candidates)
    }

    /// The intersection type of the expression that is `qualifier`, if it has one.
    fn intersection_qualifier(&self, qualifier: MethodQualifier) -> Option<IntersectionId> {
        match qualifier {
            MethodQualifier::Expression(ty) => self.class.classes.upper(ty).as_intersection(),
            _ => None,
        }
    }

    pub(super) fn method_access(&self, qualifier: MethodQualifier) -> SemaResult<Access<'c>> {
        Ok(match qualifier {
            MethodQualifier::ClassName(class) => {
                self.class.access_through(UpperType::erased(class))?
            }
            MethodQualifier::Expression(ty) => {
                self.class.access_through(self.class.classes.upper(ty))?
            }
            MethodQualifier::None
            | MethodQualifier::Super
            | MethodQualifier::EnclosingSuper(_)
            | MethodQualifier::SuperOf(_) => self.scope.access,
        })
    }

    /// Check that the JVM runs the method that the call selects. In class files that were
    /// compiled against other versions of each other, it can find another one with the
    /// descriptor, also one that the class does not inherit or the code cannot use. `part` is the
    /// class that the reference names if it is not the one in which the method was found.
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn check_resolution(
        &self,
        qualifier: MethodQualifier,
        name: &Name,
        chosen: &Chosen<'_>,
        part: Option<ClassType>,
    ) -> SemaResult<()> {
        let owner = chosen.method.owner();
        self.check_found_method(qualifier, name, chosen, part.unwrap_or(owner), None)?;
        match part {
            // The JVM selects the method in the class of the object (JVMS 25 §5.4.6).
            Some(part) if part != ClassType::Object => {
                self.check_found_method(qualifier, name, chosen, owner, Some(part))
            }
            _ => Ok(()),
        }
    }

    /// Check the method that the JVM finds in `class`, which a reference names. If `selected_from`
    /// is present, `class` is the one in which the method was found instead, and the JVM
    /// selects the method in it after it has resolved a reference to that part.
    fn check_found_method(
        &self,
        qualifier: MethodQualifier,
        name: &Name,
        chosen: &Chosen<'_>,
        class: ClassType,
        selected_from: Option<ClassType>,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let place = chosen.method.place();
        let descriptor = &chosen.method.record().descriptor;
        let record = classes.record(class)?;
        // The JVM finds a method of the class itself first.
        if place.declaring().is_same(record) {
            return Ok(());
        }
        // The classes of the JDK are of one version.
        if record.origin == Origin::Jdk {
            return Ok(());
        }
        let types = classes.supertypes(class)?;
        let is_of_interface = |owner: usize| types[owner].record.is_interface();
        let is_chosen = |it: JvmMethod<'_>| it.place(types) == Some(place);
        let found = match selected_from {
            // The selection leaves out the private and static methods of classes.
            Some(part) if is_interface(classes, part) => {
                JvmMethod::from(place.member_of(types)).selected(types)
            }
            _ => JvmMethod::find(types, &name.text, descriptor),
        };
        if found.is_some_and(is_chosen) {
            return Ok(());
        }
        let is_usable = if record.is_interface() {
            true
        } else if let Some(it) = found.filter(|it| !is_of_interface(it.owner)) {
            let (class, flags) = (&types[it.owner].record, it.method.flags);
            // An accessor is chosen for the selected method, so the code calls another one itself.
            let access = self.method_access(qualifier)?;
            let innermost = access.bodies.len().checked_sub(1);
            let access = innermost.map_or(access, |it| access.of_body(it));
            is_inherited(types, it.owner, flags) && access.permits(class, flags)
        } else {
            true
        };
        let is_abstract = chosen.method.record().is_abstract();
        // The class can have several methods with override-equivalent signatures, of which the
        // call selects one (JLS 25 §15.12.2.5).
        let is_alternative = |it: JvmMethod<'_>| {
            let mut others = chosen.others.iter();
            others.any(|other| {
                let place = other.place();
                match place.declaring().source_class() {
                    // A bridge passes the call to the method of its class.
                    Some(_) => place.declaring().is_same(&types[it.owner].record),
                    None => it.place(types) == Some(place),
                }
            })
        };
        let runs_chosen = |it: JvmMethod<'_>| {
            is_chosen(it)
                || it.method.flags & (ACC_PRIVATE | ACC_STATIC) == 0
                    && (is_abstract && it.method.is_abstract() || is_alternative(it))
        };
        let is_same = is_usable
            && match found {
                _ if chosen.method.record().is_static() => false,
                // Without one among several `default` methods, the class of the object has its own.
                None => is_abstract || selected_from.is_some() && !chosen.others.is_empty(),
                // A bridge can pass the call on.
                Some(it) => {
                    let path = it.path(types);
                    path.take_while(|it| it.method.descriptor == *descriptor)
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
                && self.is_implemented_with(&chosen.method, types, found)
        {
            return Ok(());
        }
        let message = if !is_usable && place.declaring().is_interface() {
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
    /// for it overrides both (JLS 25 §8.4.8.1). The type arguments of the receiver do not matter.
    fn is_implemented_with(
        &self,
        chosen: &MethodCandidate<'_>,
        types: &[Supertype],
        found: Option<JvmMethod<'_>>,
    ) -> bool {
        let Some(found) =
            found.filter(|it| it.method.is_abstract() && !chosen.record().is_static())
        else {
            return false;
        };
        // A synthetic method is none that the class declares.
        let Some(found) = found.as_member() else {
            return false;
        };
        let named = NamedMethods::new(self.class.classes.types(), types, &chosen.record().name);
        named.is_equivalent(&chosen.place().member_of(types), &found) == Ok(true)
    }

    /// The call of a method and the type of its expression.
    pub(super) fn resolve_method_call(
        &mut self,
        qualifier: MethodQualifier,
        name: &Name,
        args: &[ExprId],
        exprs: &ExprArena,
        result_use: ResultUse,
    ) -> SemaResult<(ResolvedCall, SourceType)> {
        let classes = self.class.classes;
        let this_class = self.class.this_class();
        let mut is_imported = false;
        // One capture of the type of a value serves the whole call.
        let searched = match qualifier {
            MethodQualifier::None => {
                let has_other_scopes = self.scope.unit.has_static_imports()
                    || self.class.classes.outer(this_class).is_some();
                let class = if has_other_scopes {
                    self.class_with_method(&name.text)?
                } else {
                    Some(this_class)
                };
                is_imported = class.is_none() && self.scope.unit.has_static_imports();
                classes.type_in_body(class.unwrap_or(this_class))
            }
            MethodQualifier::Super => {
                classes.declared_supertype(this_class, classes.superclass(this_class))
            }
            MethodQualifier::EnclosingSuper(object) => {
                classes.declared_supertype(object, classes.superclass(object))
            }
            MethodQualifier::SuperOf(interface) => {
                classes.declared_supertype(this_class, interface)
            }
            MethodQualifier::ClassName(class) => ClassUse::erased(class),
            // The members of an array are those of `Object`, apart from its own.
            MethodQualifier::Expression(ty) if classes.upper(ty).is_array() => {
                ClassUse::erased(ClassType::Object)
            }
            MethodQualifier::Expression(ty) => {
                let searched = self.class.searched_class(classes.upper(ty))?;
                searched.expect("a method is called on a class or array")
            }
        };
        let class = searched.class;
        let candidates = if is_imported {
            Candidates {
                usable: self.imported_candidates(name, args.len())?,
                denied: None,
            }
        } else {
            self.find_candidates(qualifier, searched, name, args.len())?
        };
        let receiver = match qualifier {
            MethodQualifier::Expression(ty) => Some(ty),
            _ => None,
        };
        let callee = Callee {
            kind: CalleeKind::Method,
            name,
        };
        let (chosen, arguments) =
            self.select_candidate(candidates, callee, receiver, args, exprs)?;
        let part = self.part_for_method(qualifier, &chosen.method, name)?;

        let enclosing = match (qualifier, class) {
            (MethodQualifier::None, ClassType::Source(class))
                if !is_imported && !chosen.method.record().is_static() && class != this_class =>
            {
                Some(class)
            }
            (MethodQualifier::EnclosingSuper(object), _) if !chosen.method.record().is_static() => {
                Some(object)
            }
            _ => None,
        };
        if let (MethodQualifier::None, Some(class)) = (qualifier, enclosing) {
            if let Some(problem) = self.why_unreachable(class) {
                return Err(missing_instance(callee, problem).into());
            }
            self.use_instance(class);
        }
        let is_static = chosen.method.record().is_static();
        let mode = match qualifier {
            _ if is_static => InvocationMode::Static,
            MethodQualifier::Super
            | MethodQualifier::SuperOf(_)
            | MethodQualifier::EnclosingSuper(_) => InvocationMode::Special,
            _ => InvocationMode::Virtual,
        };
        let host = if !is_static && matches!(qualifier, MethodQualifier::EnclosingSuper(_)) {
            enclosing
        } else if is_imported {
            None
        } else {
            let access = self.method_access(qualifier)?;
            let class = part.unwrap_or(class);
            self.method_host(class, callee, &chosen.method, enclosing, access)?
        };
        if let MethodQualifier::SuperOf(interface) = qualifier {
            self.check_super_interface_call(interface, name, &chosen)?;
        }
        let method = chosen.method.record();
        if method.preview {
            return Err(preview_member(callee).into());
        }
        let result = chosen.method.found.result(self.class.classes)?;
        let result = result.map_err(|reason| undecided_result(callee, reason))?;
        // The class that the call names (JLS 25 §13.1).
        let owner = part.unwrap_or(chosen.method.owner());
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
            (MethodQualifier::Super | MethodQualifier::SuperOf(_), false) => CallReceiver::This,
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
            // The receiver of a `protected` method has to be of the class of the code (JVMS 25
            // §4.10.1.8).
            (MethodQualifier::Expression(_), false)
                if owner == ClassType::Object && method.is_public() =>
            {
                CallReceiver::AnyObject
            }
            (MethodQualifier::Expression(_), false) => CallReceiver::Qualifier,
            (MethodQualifier::None | MethodQualifier::EnclosingSuper(_), false)
                if let Some(class) = enclosing =>
            {
                CallReceiver::Enclosing(class)
            }
            (MethodQualifier::EnclosingSuper(_), false) => {
                unreachable!("the object is the enclosing instance")
            }
            (MethodQualifier::None, false) if self.is_early() => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("{callee} cannot be called before the constructor call returns"),
                )
                .into());
            }
            (MethodQualifier::None, false) if !self.is_static() => CallReceiver::This,
            (MethodQualifier::None | MethodQualifier::ClassName(_), false) => {
                return Err(missing_instance(callee, "from a static context").into());
            }
        };
        let classes = self.class.classes;
        self.check_resolution(qualifier, name, &chosen, part)?;
        self.record_exceptions(&chosen, searched, callee)?;
        let is_polymorphic = chosen.method.is_signature_polymorphic(classes)?;
        let call_type = chosen.result;
        let conversion = chosen.conversion;
        let mut result = call_type.unwrap_or(result);
        if chosen.method.is_get_class() {
            result = self.type_of_get_class(qualifier, searched)?;
        }
        let is_erased = conversion.is_subtype() != Ok(true);
        if result.is_of_type_variable() && is_erased {
            return Err(Diagnostic::unsupported_semantic(
                name.span,
                format!("the result of an unchecked call of {callee} is unsupported"),
            )
            .into());
        }
        // An unchecked conversion erases the type of the call (JLS 25 §15.12.2.6).
        match conversion.is_subtype() {
            Ok(true) => {}
            Ok(false) => result = result.with_arguments(TypeArguments::None),
            Err(_) if result.arguments() == TypeArguments::None => {}
            Err(_) => {
                let hidden = hidden_in(classes, [result]);
                result = result.with_arguments(TypeArguments::Perhaps(hidden));
            }
        }
        let invocation = if is_polymorphic {
            // The descriptor has the erasure of the type variable, which is that of its first bound
            // and can differ from the type of the value (JLS 25 §15.12.3).
            for &arg in args {
                let ty = self.expr_facts.expr_type(arg);
                require_no_type_variable(ty, exprs.span(arg), "this call with")?;
            }
            let params = self.polymorphic_parameters(callee, args)?;
            result = result_use.of_polymorphic(result);
            ResolvedInvocation::new(
                classes,
                mode,
                owner,
                method.name.clone(),
                erasures(classes, &params),
                result.erasure(classes),
            )
        } else {
            chosen.method.found.invocation(classes, mode, owner)?
        };
        let call = ResolvedCall::new(receiver, invocation, arguments);
        let call = self.through_accessor(host, call)?;
        Ok((call, result))
    }

    /// The parameter types of a call of a signature polymorphic method, which are those of
    /// the arguments (JLS 25 §15.12.3).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn polymorphic_parameters(
        &self,
        callee: Callee<'_>,
        args: &[ExprId],
    ) -> SemaResult<Vec<SourceType>> {
        let classes = self.class.classes;
        let mut slots = 1;
        let mut params = Vec::with_capacity(args.len());
        for &arg in args {
            let ty = self.expr_facts.expr_type(arg);
            let param = if ty == SourceType::Null {
                SourceType::erased(classes.class_type(JAVA_LANG_VOID)?)
            } else {
                let named = named_type(classes, ty)?;
                named.ok_or_else(|| {
                    let ty = ty.source_name(classes);
                    let message =
                        format!("an argument of type `{ty}` in a call of {callee} is unsupported");
                    Diagnostic::unsupported_semantic(callee.name.span, message)
                })?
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
        let component = method.last_parameter().component().target;
        if self.class.is_accessible_type(component)? {
            return Ok(());
        }
        let component = component.source_name(self.class.classes);
        let message = format!("the element type `{component}` for {callee} is not accessible");
        Err(Diagnostic::semantic(callee.name.span, message).into())
    }

    /// Record the exceptions that a call can throw (JLS 25 §11.2.1).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn record_exceptions(
        &mut self,
        chosen: &Chosen<'_>,
        receiver: ClassUse,
        callee: Callee<'_>,
    ) -> SemaResult<()> {
        for exception in chosen.exceptions(self.class.classes, receiver)? {
            let thrower = || Thrower::Call(callee.to_string());
            self.record_throw(exception, callee.name.span, thrower)?;
        }
        Ok(())
    }

    /// A `protected` constructor of another package can be called only with `super(...)`, or
    /// for an anonymous class (JLS 25 §6.6.2.2).
    fn constructor_access<'e>(&self, caller: ConstructorCaller<'e>) -> Access<'e>
    where
        'c: 'e,
    {
        match caller {
            ConstructorCaller::Creation => self.scope.access.with(Selection::New),
            ConstructorCaller::Constructor => self.scope.access,
            ConstructorCaller::AnonymousClass(_, access) => access,
        }
    }

    /// Validate the arguments and select a constructor of the class of `ty`, which is not `Object`.
    /// Return the constructor and the call, still without the enclosing instance that one of an
    /// inner class takes. The expression that gives this instance has the type `qualifier`.
    /// Outside `validate_new_object`, whose stack frame repeats for nested creations.
    #[inline(never)]
    pub(super) fn select_constructor(
        &mut self,
        ty: ClassUse,
        name: &Name,
        args: &[ExprId],
        caller: ConstructorCaller<'_>,
        qualifier: Option<SourceType>,
        exprs: &ExprArena,
    ) -> SemaResult<(MethodCandidate<'c>, ResolvedCall)> {
        let candidates = self.constructors(ty, name, args.len(), caller)?;
        let callee = Callee {
            kind: CalleeKind::Constructor,
            name,
        };
        let (chosen, arguments) =
            self.select_candidate(candidates, callee, qualifier, args, exprs)?;
        self.record_exceptions(&chosen, ty, callee)?;
        let call = self.constructor_call(&chosen.method, callee, caller, arguments)?;
        Ok((chosen.method, call))
    }

    /// Make the call of the selected `constructor`, and record that the code creates an object of a
    /// source class, for which it needs the values that the class captures.
    /// Outside `select_constructor`, whose stack frame repeats for nested creations.
    #[inline(never)]
    fn constructor_call(
        &mut self,
        constructor: &MethodCandidate<'_>,
        callee: Callee<'_>,
        caller: ConstructorCaller<'_>,
        arguments: Arguments,
    ) -> SemaResult<ResolvedCall> {
        let classes = self.class.classes;
        let class = constructor.owner();
        let record = constructor.record();
        if record.preview {
            return Err(preview_member(callee).into());
        }
        let parameters = erased_parameters(classes, record)?;
        if let ClassType::Source(class) = class {
            let user = match caller {
                ConstructorCaller::AnonymousClass(class, _) => (class, false),
                _ => (self.class.this_class(), self.is_static()),
            };
            let captures = &mut self.expr_facts.captures;
            captures.add_creation(classes, user, class, callee.name.span);
        }
        let enclosing = classes.enclosing_instance(class)?.map(Type::Class);
        let parameters = Parameters::of_constructor(enclosing, None, parameters);
        let invocation = ResolvedInvocation::constructor(classes, class, parameters);
        Ok(ResolvedCall::new(caller.receiver(), invocation, arguments))
    }

    /// The constructors of the class of `ty` that `caller` can select with `argument_count`
    /// arguments.
    /// Outside `select_constructor`, whose stack frame repeats for nested creations.
    #[inline(never)]
    fn constructors(
        &self,
        ty: ClassUse,
        name: &Name,
        argument_count: usize,
        caller: ConstructorCaller<'_>,
    ) -> SemaResult<Candidates<'c>> {
        let classes = self.class.classes;
        let record = classes.record(ty.class)?;
        require_instantiable(record, name, caller)?;
        let mut found = Found::nothing();
        let access = self.constructor_access(caller);
        let capture = classes.new_capture(ty);
        for (position, constructor) in record.methods_named(CONSTRUCTOR_NAME) {
            if constructor.is_potentially_applicable(argument_count) {
                let place = MethodPlace::new(record, position);
                let method = self
                    .class
                    .sources
                    .members
                    .found_method(ty, capture, 0, place)?;
                found.add(record, constructor.flags, method, access);
            }
        }
        let has_outer = classes.enclosing_instance(ty.class)?.is_some();
        let mut usable = self.candidates_of(ty.class, found.usable)?;
        for candidate in &mut usable {
            // The parameters of a constructor of an inner class without the enclosing instance
            // are not understood.
            if has_outer && !candidate.record().takes_enclosing {
                candidate.parameters = Err(NoType::Unknown(Unknown::Mismatch));
            }
        }
        Ok(Candidates {
            usable,
            denied: found.denied,
        })
    }

    fn validate_new_object(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        if let Some(position) = new_object.body {
            return self.validate_anonymous_class(expr, new_object, position, exprs);
        }
        let class = &new_object.class;
        let name = class.simple_name();
        let (qualifier, created) = match new_object.qualifier {
            Some(qualifier) => {
                let (ty, created) = self.resolve_inner_class(qualifier, name, exprs)?;
                (Some(ty), created)
            }
            None => {
                let created = self.scope.resolve_class_type(class, class.span())?;
                (None, created)
            }
        };
        let class_type = created.class;
        let enclosing = match new_object.qualifier {
            Some(_) => Some(EnclosingInstance::Qualifier),
            None => self.implicit_instance(class_type, self.scope.around(), name)?,
        };
        let call = match class_type {
            ClassType::Object if new_object.args.is_empty() => {
                let invocation = ResolvedInvocation::object_constructor(self.class.classes);
                ResolvedCall::new(CallReceiver::NewObject, invocation, Arguments::fixed(0))
            }
            ClassType::Object => return Err(object_takes_no_arguments(name.span).into()),
            ClassType::Source(_) | ClassType::String | ClassType::Library(_) => {
                let args = &new_object.args;
                let caller = ConstructorCaller::Creation;
                let (_, call) =
                    self.select_constructor(created, name, args, caller, qualifier, exprs)?;
                call
            }
        };
        let ty = created.into();
        self.record_call(expr, ty, call.with_enclosing(enclosing), exprs);
        Ok(ty)
    }

    pub(super) fn validate_call(
        &mut self,
        expr: ExprId,
        target: ExprId,
        args: &[ExprId],
        exprs: &ExprArena,
        result: ResultUse,
    ) -> SemaResult<SourceType> {
        let (qualifier, method_name) = match &exprs[target] {
            ExprKind::Name(method_name) => {
                let (call, value) = self.resolve_method_call(
                    MethodQualifier::None,
                    method_name,
                    args,
                    exprs,
                    result,
                )?;
                return self.record_method_call(expr, value, call, method_name.span, result, exprs);
            }
            ExprKind::Select { qualifier, name } => (*qualifier, name),
            other => panic!("parser produced an invalid call target: {other:?}"),
        };

        let method_qualifier = match &exprs[qualifier] {
            ExprKind::Super(None) => {
                self.require_super(exprs.span(qualifier))?;
                Some(MethodQualifier::Super)
            }
            ExprKind::Super(Some(name)) => Some(match self.resolve_super(name)? {
                QualifiedSuper::Class(class) if class == self.class.this_class() => {
                    self.require_super(exprs.span(qualifier))?;
                    MethodQualifier::Super
                }
                QualifiedSuper::Class(class) => MethodQualifier::EnclosingSuper(class),
                QualifiedSuper::Interface(interface) => {
                    self.require_initialized_this(exprs.span(qualifier))?;
                    MethodQualifier::SuperOf(interface)
                }
            }),
            _ => self
                .resolve_qualifier_class(qualifier, exprs)?
                .filter(|&(_, part)| part == qualifier)
                .map(|(class, _)| MethodQualifier::ClassName(class)),
        };
        if let Some(method_qualifier) = method_qualifier {
            let (call, value) =
                self.resolve_method_call(method_qualifier, method_name, args, exprs, result)?;
            return self.record_method_call(expr, value, call, method_name.span, result, exprs);
        }

        let receiver = self.validate_expr_value(qualifier, exprs)?;
        self.require_accessible_type(self.class.classes.upper(receiver), method_name)?;
        self.require_no_private_member(receiver, method_name, MemberKind::Method)?;
        if !args.is_empty() || !self.is_object_method_without_parameters(method_name)? {
            self.require_known_class(receiver, method_name)?;
        }
        if *method_name.text == *"clone"
            && args.is_empty()
            && let Some(array) = self.array_with_members(receiver)
        {
            let clone = (receiver, SourceType::Array(array));
            return self.clone_array(expr, qualifier, clone, method_name.span, result, exprs);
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
        let (call, value) = self.resolve_method_call(
            MethodQualifier::Expression(receiver),
            method_name,
            args,
            exprs,
            result,
        )?;
        if matches!(
            call.receiver(),
            CallReceiver::AnyObject | CallReceiver::DiscardedQualifier
        ) {
            self.take_any_object(qualifier, receiver, exprs)?;
        } else {
            let owner = match call.invocation().owner() {
                // A `protected` method needs an object of the class of the code (JVMS 25
                // §4.10.1.8).
                MethodOwner::Class(ClassType::Object) => receiver.erasure(self.class.classes),
                owner => owner.into(),
            };
            self.take_receiver(qualifier, receiver, owner, exprs)?;
        }
        self.record_method_call(expr, value, call, method_name.span, result, exprs)
    }

    /// The array type whose members a value of the type `ty` has: that type, or the bound of a type
    /// variable (JLS 25 §4.4, §10.7).
    pub(super) fn array_with_members(&self, ty: SourceType) -> Option<SourceArray> {
        let bound = || self.class.classes.upper(ty).ty().as_array();
        ty.as_array().or_else(bound)
    }

    /// Record that `expr` calls `clone()` on the array `qualifier` of the type `ty`, which gives a
    /// value of the type `clone` (JLS 25 §10.7).
    /// Outside `validate_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    fn clone_array(
        &mut self,
        expr: ExprId,
        qualifier: ExprId,
        (ty, clone): (SourceType, SourceType),
        span: Span,
        result: ResultUse,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let classes = self.class.classes;
        let owner = if let Some(owner) = self.leftmost_erasure(ty)? {
            self.take(qualifier, owner, exprs)?;
            owner
        } else {
            let owner = ty.erasure(classes);
            self.convert_receiver(qualifier, ty, owner, exprs)?;
            owner
        };
        let array = owner.as_array().expect("the value is an array");
        let invocation = ResolvedInvocation::array_clone(classes, array);
        let call = ResolvedCall::new(CallReceiver::Qualifier, invocation, Arguments::fixed(0));
        self.record_method_call(expr, clone, call, span, result, exprs)?;
        if self.can_lack_class(qualifier, exprs) {
            self.expr_facts.mark_without_class(expr);
        }
        Ok(clone)
    }

    /// Validate an operator other than string concatenation, and convert its operands. Returns
    /// the type of the result.
    fn validate_binary(
        &mut self,
        op: BinOp,
        operands: [(ExprId, SourceType); 2],
        span: Span,
    ) -> SemaResult<PrimitiveType> {
        let [left, right] = operands.map(|(_, ty)| self.value_type(ty));
        let is_bitwise = matches!(op, BinOp::And | BinOp::Or | BinOp::Xor);
        let result = if is_bitwise && left.is_boolean() && right.is_boolean() {
            PrimitiveType::Boolean
        } else if op.is_shift() {
            self.require_integral(left, span, "shift operator")?;
            self.require_integral(right, span, "shift operator")?;
            unary_promote(left.primitive())
        } else {
            if is_bitwise {
                self.require_integral(left, span, "bitwise operator")?;
                self.require_integral(right, span, "bitwise operator")?;
            } else {
                self.require_numeric(left, span, "arithmetic operator")?;
                self.require_numeric(right, span, "arithmetic operator")?;
            }
            binary_promote(left.primitive(), right.primitive())
        };
        let [(left, left_ty), (right, right_ty)] = operands;
        self.convert_operand(left, left_ty, result);
        self.convert_operand(right, right_ty, right_operand_type(op, result));
        Ok(result)
    }

    /// Validate `==` or `!=` between references (JLS 25 §15.21.3).
    /// Outside `validate_expr`, whose stack frame repeats for nested expressions.
    #[inline(never)]
    fn validate_reference_equality(
        &mut self,
        operands: [(ExprId, SourceType); 2],
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<DirectAttribution> {
        for (operand, _) in operands {
            self.take(operand, Type::object(), exprs)?;
        }
        let [left, right] = operands.map(|(_, ty)| ty);
        let classes = self.class.classes;
        let mut found = reference_comparison(classes, classes.upper(left), classes.upper(right))?;
        if found != Ok(true) {
            for ty in [left, right] {
                if classes.types().captured_variable(ty).is_some() {
                    record_lower_bound(classes, ty)?;
                }
            }
            // The captures of both operands count.
            let types = CallTypes::new(classes, None, Vec::new(), [left, right].into_iter());
            let is_below = |ty, other: SourceType| -> Result<Certain, LibraryError> {
                let is_subtype = types.relation(ty, other)?.is_subtype();
                // A type that can be raw can have any type arguments.
                let is_known = !matches!(other.arguments(), TypeArguments::Perhaps(_));
                Ok(all_hold([is_subtype, known_if(is_known, true)]))
            };
            for (ty, other) in [(left, right), (right, left)] {
                if found != Ok(true) {
                    found = any_holds([found, is_below(ty, other)?]);
                }
            }
        }
        match found {
            Ok(true) => Ok(DirectAttribution::RefCompare),
            Err(_) => Err(Diagnostic::unsupported_semantic(
                span,
                "this comparison of library types is unsupported",
            )
            .into()),
            Ok(false) => {
                // The classes alone permit a cast, so the type arguments prevent it.
                let arguments = if is_castable(classes, classes.upper(left), classes.upper(right))?
                {
                    " with distinct type arguments"
                } else {
                    ""
                };
                let [left, right] = [left, right].map(|it| it.source_name(classes));
                let message = format!("incomparable types: `{left}` and `{right}`{arguments}");
                Err(Diagnostic::semantic(span, message).into())
            }
        }
    }

    /// Validate a comparison of primitive values, and convert its operands.
    fn validate_compare(
        &mut self,
        op: CmpOp,
        operands: [(ExprId, SourceType); 2],
        span: Span,
    ) -> SemaResult<DirectAttribution> {
        let [left, right] = operands.map(|(_, ty)| self.value_type(ty));
        let is_equality = matches!(op, CmpOp::Eq | CmpOp::Ne);
        let promoted = if is_equality && left.is_boolean() && right.is_boolean() {
            PrimitiveType::Boolean
        } else {
            if is_equality {
                if !(is_numeric(left) && is_numeric(right)) {
                    return Err(Diagnostic::semantic(span, "invalid equality operands").into());
                }
            } else {
                self.require_numeric(left, span, "relational operator")?;
                self.require_numeric(right, span, "relational operator")?;
            }
            binary_promote(left.primitive(), right.primitive())
        };
        for (operand, ty) in operands {
            self.convert_operand(operand, ty, promoted);
        }
        Ok(DirectAttribution::Binary(promoted))
    }

    /// Convert `expr`, of the type `source`, in an assignment context (JLS 25 §5.2), and decide its
    /// cast. Returns the type that the value then has: `target`, or `Object` if the store to an array
    /// checks its class. `declared` is the type of the field in its descriptor, if one is assigned.
    /// Outside `validate_assigned`, whose stack frame repeats for nested assignments.
    #[inline(never)]
    fn convert_assigned(
        &mut self,
        source: SourceType,
        target: SourceType,
        holder: Holder,
        declared: Option<Type>,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let constant = self.expr_facts.expr_primitive_constant(expr);
        let context = Context::Assignment(constant, holder);
        let Some(Converted { step, .. }) = self.convert(source, target, context, expr, exprs)?
        else {
            let span = exprs.span(expr);
            return Err(self.assignment_error(source, target, span)?.into());
        };
        let classes = self.class.classes;
        // The store to an array checks the class of the object.
        let is_left = matches!(holder, Holder::ArrayOf(_))
            && target.is_reference()
            && (self.can_lack_class(expr, exprs) || !fits_after(classes, step, source, target)?);
        if is_left || step.is_some_and(UseConversion::begins_with_cast) {
            self.take(expr, Type::object(), exprs)?;
        } else if source.is_reference_or_null() && target.is_reference() {
            let mut taken = target.erasure(classes);
            // The store to a field needs only the type in the descriptor. A value that can lack its
            // class is cast to the type of the field, which a later use relies on.
            if let Some(declared) = declared
                && !self.can_lack_class(expr, exprs)
            {
                // This cast stays if the code cannot access the type in the descriptor.
                self.set_cast(exprs.unwrap_parens(expr), taken)?;
                taken = declared;
            }
            if !self.take(expr, taken, exprs)? {
                return Err(self.inaccessible_cast(target, exprs.span(expr)).into());
            }
        }
        Ok(if is_left {
            SourceType::object()
        } else {
            target
        })
    }

    /// The error for an assignment that the classes of the types or their type arguments prevent.
    fn assignment_error(
        &self,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) -> Result<Diagnostic, LibraryError> {
        let mut error = self.not_assignable(source, target, span);
        if target.has_arguments() {
            let value = match source.as_primitive() {
                Some(primitive) => SourceType::erased(self.wrapper(primitive)?),
                None => source,
            };
            if self.is_below_by_class(value, target)? {
                error.message.push_str(" with other type arguments");
            }
        }
        Ok(error)
    }

    pub(super) fn not_assignable(
        &self,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) -> Diagnostic {
        let source = source.source_name(self.class.classes);
        let target = target.source_name(self.class.classes);
        Diagnostic::semantic(span, format!("cannot assign `{source}` to `{target}`"))
    }

    /// Convert `expr`, of the type `source`, to `target` if the context permits it. The caller
    /// decides the cast of the value.
    pub(super) fn convert(
        &mut self,
        source: SourceType,
        target: SourceType,
        context: Context<'_, '_, '_>,
        expr: ExprId,
        exprs: &ExprArena,
    ) -> SemaResult<Option<Converted>> {
        let found = conversion(self.class.classes, source, target, context)?;
        if !self.is_converted(found, source, target, exprs.span(expr))? {
            return Ok(None);
        }
        if let Some(step) = found.step {
            self.expr_facts.record_use_conversion(expr, step);
        }
        Ok(Some(found))
    }

    /// Whether a value of the type `source` converts to `target` as `found`. It is an error of this
    /// compiler if that is not known, or if a cast needs a class that the code cannot access.
    pub(super) fn is_converted(
        &self,
        found: Converted,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) -> SemaResult<bool> {
        let classes = self.class.classes;
        let refused = match found.is_permitted() {
            Ok(false) => return Ok(false),
            Ok(true) => match found.step.and_then(UseConversion::cast) {
                Some(ty) if !self.class.is_accessible_erasure(ty)? => {
                    let name = target.source_name(classes);
                    format!("a cast to the inaccessible type `{name}`")
                }
                _ => return Ok(true),
            },
            Err(reason) => {
                return Err(self
                    .undecided_conversion(reason, source, target, span)
                    .into());
            }
        };
        let message = format!("{refused} is unsupported");
        Err(Diagnostic::unsupported_semantic(span, message).into())
    }

    fn undecided_conversion(
        &self,
        reason: Unknown,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) -> Diagnostic {
        let classes = self.class.classes;
        let message = format!(
            "{} in a conversion of `{}` to `{}` is unsupported",
            NoType::Unknown(reason).cause(),
            source.source_name(classes),
            target.source_name(classes)
        );
        Diagnostic::unsupported_semantic(span, message)
    }

    /// Record the value of `expr`, which has the type of the field `target`.
    pub(super) fn record_field_value(
        &mut self,
        expr: ExprId,
        target: &ActiveTarget,
        span: Span,
    ) -> SemaResult<()> {
        let ty = self.target_type(target);
        self.check_capture(ty, span)?;
        if let Some(declared) = self.declared_field_type(target)
            // Most values have the type of the declaration, which leaves nothing to decide.
            && ty != SourceType::from(declared)
        {
            self.record_read_value(expr, declared, ty, span)?;
        }
        Ok(())
    }

    /// Check the capture of `ty`, the type of a field, a method result or an array element (JLS 25
    /// §6.5.6, §15.10.3, §15.11.1, §15.12.3, §15.26).
    #[inline]
    pub(super) fn check_capture(&self, ty: SourceType, span: Span) -> SemaResult<()> {
        match ty {
            SourceType::Class(class, arguments @ TypeArguments::Known(_)) => {
                self.check_captured_bounds(ClassUse { class, arguments }, span)
            }
            _ => Ok(()),
        }
    }

    /// Outside `check_capture`, which each value needs.
    #[inline(never)]
    fn check_captured_bounds(&self, ty: ClassUse, span: Span) -> SemaResult<()> {
        let classes = self.class.classes;
        let Some(conflict) = conflict_in_capture(classes, ty) else {
            return Ok(());
        };
        let [bound, other] = conflict.map(|it| it.ty().source_name(classes));
        let message = format!(
            "the bounds `{bound}` and `{other}` of a wildcard in the type `{}` are not related",
            SourceType::from(ty).source_name(classes)
        );
        Err(Diagnostic::semantic(span, message).into())
    }

    /// The type of the field `target` in its descriptor.
    fn declared_field_type(&self, target: &ActiveTarget) -> Option<Type> {
        match *target {
            ActiveTarget::Field { field, .. } => Some(self.field_facts(field).ty),
            ActiveTarget::Local(_) | ActiveTarget::ArrayElement(_) => None,
        }
    }

    /// Record the value that the variable `target` of an assignment has before it, which `var`
    /// describes.
    fn record_old_value(
        &mut self,
        target: ExprId,
        var: &ActiveTarget,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let expr = exprs.unwrap_parens(target);
        if let ExprKind::Index { array, .. } = exprs[expr] {
            return self.record_element_value(expr, array, self.target_type(var), exprs);
        }
        self.record_field_value(expr, var, exprs.span(expr))
    }

    /// Record the value of the element `expr` of `array`, unless the array gives each element the
    /// class of its type `ty`.
    fn record_element_value(
        &mut self,
        expr: ExprId,
        array: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        if !ty.is_reference() {
            return Ok(());
        }
        self.check_capture(ty, exprs.span(expr))?;
        let declared = self.declared_element(array, exprs);
        let own = ty.erasure(classes);
        let has_class = is_erased_subtype(classes, declared, own)?;
        if has_class
            && classes.upper(ty).intersection().is_none()
            && classes.types().captured_variable(ty).is_none()
        {
            return Ok(());
        }
        self.record_read_value(expr, declared, ty, exprs.span(expr))?;
        // An array that can lack its class can have elements without theirs. For another one, a use
        // of the element checks the class, also if the array itself was not cast.
        if self.can_lack_class(array, exprs) {
            self.expr_facts.mark_without_class(expr);
        }
        Ok(())
    }

    /// The erased type that the elements of `array` have by the class of the array. The virtual
    /// machine does not check it if it is an interface.
    pub(super) fn declared_element(&self, array: ExprId, exprs: &ExprArena) -> Type {
        let array = exprs.unwrap_parens(array);
        let array = self.expr_facts.given_array(array, self.class.classes);
        array.component_type()
    }

    /// Record the value that `expr`, of the type `ty`, reads from a member with the erased type
    /// `declared` in its descriptor. If that is an interface, the object need not have it, and is
    /// cast where a use needs it.
    fn record_read_value(
        &mut self,
        expr: ExprId,
        declared: Type,
        ty: SourceType,
        span: Span,
    ) -> SemaResult<()> {
        self.record_member_value(expr, declared, ty, span)?;
        let classes = self.class.classes;
        if is_of_interface(classes, declared) && permits_other_classes(classes, ty) {
            let value = MemberValue {
                declared,
                cast: None,
                taken: None,
                is_unchecked: true,
                can_lack_class: false,
            };
            let recorded = self.expr_facts.member_values.entry(expr).or_insert(value);
            recorded.is_unchecked = true;
        }
        Ok(())
    }

    /// Record that `expr` has the type `ty`, but gives a value of the erased type `declared`. It is
    /// cast to its type where no use accepts a wider one, so that each use can rely on the type.
    fn record_member_value(
        &mut self,
        expr: ExprId,
        declared: Type,
        ty: SourceType,
        span: Span,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let own = ty.erasure(classes);
        if !own.is_reference() {
            return Ok(());
        }
        let has_class = own == declared || is_erased_subtype(classes, declared, own)?;
        // A use can need another part of an intersection.
        if has_class && classes.upper(ty).intersection().is_none() {
            return Ok(());
        }
        if !has_class && !self.class.is_accessible_type(ty)? {
            let ty = ty.source_name(classes);
            let message = format!("a value of the inaccessible type `{ty}` is unsupported here");
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        }
        let cast = (!has_class).then_some(own);
        let value = MemberValue {
            declared,
            cast,
            taken: None,
            is_unchecked: false,
            can_lack_class: false,
        };
        self.expr_facts.member_values.insert(expr, value);
        Ok(())
    }

    fn inaccessible_cast(&self, target: SourceType, span: Span) -> Diagnostic {
        let name = target.source_name(self.class.classes);
        let message = format!("a cast to the inaccessible type `{name}` is unsupported");
        Diagnostic::unsupported_semantic(span, message)
    }

    /// Decide the cast of the value of `expr` for a use that takes each object of the type `target`.
    /// Returns whether the value has that type then, as `set_cast` does. The use takes the operand
    /// of a conditional expression beside `null`. The operands of another one keep their casts, but
    /// not those that can lack the class of their type.
    pub(super) fn take(
        &mut self,
        expr: ExprId,
        target: Type,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        if self.expr_facts.member_values.is_empty() {
            return Ok(true);
        }
        let expr = exprs.unwrap_parens(expr);
        if self.expr_facts.is_ref_conditional(expr) {
            if self.gives_operand(expr) {
                return self.take_operands(expr, target, exprs);
            }
            self.take_unchecked(expr, target, exprs)?;
            // The code can access the target: `Object`, a supertype of a wrapper class, or an erasure
            // for which that was checked.
            return Ok(true);
        }
        if let Some(value) = self.expr_facts.member_values.get_mut(&expr) {
            let previous = value.taken.replace(target);
            assert!(
                previous.is_none_or(|it| it == target),
                "a use takes two types"
            );
        }
        self.set_cast(expr, target)
    }

    /// Whether `expr`, without parentheses around it, is a conditional expression that has a type
    /// variable or an array of one as its type. Unless the target of an assignment or an argument
    /// gives it that type, the other operand is `null`.
    fn gives_operand(&self, expr: ExprId) -> bool {
        self.expr_facts.is_ref_conditional(expr)
            && self.expr_facts.expr_type(expr).is_of_type_variable()
    }

    /// Decide the casts of the operands of the conditional expression `expr` as `take` does.
    fn take_operands(
        &mut self,
        expr: ExprId,
        target: Type,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[expr]
        else {
            unreachable!("the expression is a conditional one")
        };
        let has_type =
            self.take(then_expr, target, exprs)? && self.take(else_expr, target, exprs)?;
        if has_type {
            // An operand without a cast can give the type of the expression, a more specific one.
            let classes = self.class.classes;
            let own = self.expr_facts.expr_type(expr).erasure(classes);
            let mut has_own = is_erased_subtype(classes, own, target)?;
            for arm in [then_expr, else_expr] {
                let arm = exprs.unwrap_parens(arm);
                let is_null = self.expr_facts.expr_type(arm) == SourceType::Null;
                let given = || self.expr_facts.given_type(arm, classes);
                has_own = has_own && (is_null || is_erased_subtype(classes, given(), own)?);
            }
            let given = if has_own { own } else { target };
            self.expr_facts.merged_types.insert(expr, given);
        }
        Ok(has_type)
    }

    /// Cast the value of `expr`, which has no parentheses around it, to `target` unless it has that
    /// type, or if that is an interface that the declaration only names. A cast to a class that the
    /// code cannot access would fail, so the value keeps its own.
    /// Returns whether the declared type of the value or its cast gives that type then, which holds
    /// for an expression that is no member value.
    fn set_cast(&mut self, expr: ExprId, target: Type) -> Result<bool, LibraryError> {
        let Some(value) = self.expr_facts.member_values.get_mut(&expr) else {
            return Ok(true);
        };
        let classes = self.class.classes;
        let has_class = is_erased_subtype(classes, value.declared, target)?;
        if has_class && !(value.is_unchecked && is_of_interface(classes, target)) {
            value.cast = None;
        } else if self.class.is_accessible_erasure(target)? {
            value.cast = Some(target);
        } else if !has_class {
            return match value.cast {
                Some(cast) => is_erased_subtype(classes, cast, target),
                None => Ok(false),
            };
        }
        Ok(true)
    }

    /// Cast each operand of the conditional expression `expr`, or the value of another expression,
    /// to `target` as `set_cast` does. The class of a conditional expression whose type has several
    /// bounds tells one of them, or none. Returns whether `expr` gives a value of the type then.
    fn set_cast_of_operands(
        &mut self,
        expr: ExprId,
        target: Type,
        exprs: &ExprArena,
    ) -> Result<bool, LibraryError> {
        let inner = exprs.unwrap_parens(expr);
        let ExprKind::Conditional {
            then_expr,
            else_expr,
            ..
        } = exprs[inner]
        else {
            return self.set_cast(inner, target);
        };
        if !self.expr_facts.is_ref_conditional(inner) {
            return Ok(true);
        }
        let given = self.expr_facts.given_type(inner, self.class.classes);
        if is_erased_subtype(self.class.classes, given, target)? {
            return Ok(true);
        }
        let has_type = self.set_cast_of_operands(then_expr, target, exprs)?
            && self.set_cast_of_operands(else_expr, target, exprs)?;
        if has_type {
            self.expr_facts.merged_types.insert(inner, target);
        }
        Ok(has_type)
    }

    /// Cast the value of `expr`, of the type `ty`, to `owner`, the class or interface that a use of
    /// its member needs. A value that can lack the class of its type gets no other cast. Another
    /// one keeps its own, and only for an intersection type can that not give `owner`.
    pub(super) fn convert_receiver(
        &mut self,
        expr: ExprId,
        ty: SourceType,
        owner: Type,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        if self.take_unchecked(expr, owner, exprs)? {
            return Ok(());
        }
        let classes = self.class.classes;
        let inner = exprs.unwrap_parens(expr);
        let declared = match self.expr_facts.member_values.get(&inner) {
            Some(value) => value.declared,
            None if self.gives_operand(inner) => ty.erasure(classes),
            None => return Ok(()),
        };
        if !is_erased_subtype(classes, ty.erasure(classes), owner)?
            && !is_erased_subtype(classes, declared, owner)?
        {
            let cast = UseConversion::Cast(owner);
            self.expr_facts.record_use_conversion(expr, cast);
        }
        Ok(())
    }

    /// The type in which a compound assignment computes.
    fn compound_type(
        &self,
        op: BinOp,
        target: SourceType,
        source: SourceType,
        span: Span,
    ) -> SemaResult<PrimitiveType> {
        let valid = if op.is_shift() {
            is_integral(target) && is_integral(source)
        } else if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
            (is_integral(target) && is_integral(source))
                || (target.is_boolean() && source.is_boolean())
        } else {
            is_numeric(target) && is_numeric(source)
        };
        if !valid {
            let message = "invalid compound assignment operands";
            return Err(Diagnostic::semantic(span, message).into());
        }
        Ok(if op.is_shift() {
            unary_promote(target.primitive())
        } else if target.is_boolean() {
            PrimitiveType::Boolean
        } else {
            binary_promote(target.primitive(), source.primitive())
        })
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CalleeKind {
    Method,
    Constructor,
    /// A field, which a use through an accessor calls.
    Field,
}

/// The invoked member as diagnostics name it.
#[derive(Clone, Copy)]
pub(super) struct Callee<'n> {
    pub(super) kind: CalleeKind,
    pub(super) name: &'n Name,
}

impl fmt::Display for Callee<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            CalleeKind::Method => "method",
            CalleeKind::Constructor => "constructor",
            CalleeKind::Field => "field",
        };
        write!(f, "{kind} `{}`", self.name.text)
    }
}

/// The position of `class` among the supertypes `types`.
fn position_of(
    classes: &ClassTable<'_>,
    types: &[Supertype],
    class: ClassType,
) -> Result<Option<usize>, LibraryError> {
    let record = classes.record(class)?;
    Ok(types.iter().position(|it| it.record.name == record.name))
}

/// The position of the only one of `candidates` that is neither `abstract` nor `default`, if there
/// is exactly one.
fn only_concrete(candidates: &[MethodCandidate<'_>]) -> Option<usize> {
    let mut concrete = candidates.iter().enumerate().filter(|(_, candidate)| {
        let is_default = candidate.place().declaring().is_interface()
            && candidate.record().flags & (ACC_STATIC | ACC_PRIVATE) == 0;
        !candidate.record().is_abstract() && !is_default
    });
    let (position, _) = concrete.next()?;
    concrete.next().is_none().then_some(position)
}

fn unsupported_call(callee: Callee<'_>, reason: &str) -> Diagnostic {
    let message = format!("{reason} in a call of {callee} is unsupported");
    Diagnostic::unsupported_semantic(callee.name.span, message)
}

/// The refusal of a call for which it is not known whether a candidate is applicable or more
/// specific than another one.
fn undecided_call(callee: Callee<'_>, reason: NoType) -> Diagnostic {
    unsupported_call(callee, reason.cause())
}

/// The refusal of a call whose result has no type.
fn undecided_result(callee: Callee<'_>, reason: NoType) -> Diagnostic {
    let cause = reason.cause();
    let message = format!("{cause} in the result of {callee} is unsupported");
    Diagnostic::unsupported_semantic(callee.name.span, message)
}

fn preview_member(callee: Callee<'_>) -> Diagnostic {
    let message = format!("the preview {callee} is unsupported");
    Diagnostic::unsupported_semantic(callee.name.span, message)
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

/// The type `ty` of an expression whose context does not give it.
fn own_type(ty: Option<SourceType>) -> SourceType {
    ty.expect("only an assignment or a parameter gives an expression its type")
}

/// What the place of an expression expects of it. An assignment and a parameter give a reference
/// conditional expression its type (JLS 25 §15.25.3).
#[derive(Clone, Copy)]
enum Expected {
    /// Nothing that changes the type of the expression.
    Standalone,
    /// The operand of a cast to this type.
    Cast(SourceType),
    /// A value for a variable of the holder, which has this type.
    Assignment(SourceType, Holder),
    /// An argument, whose parameter is known when the method is selected, or a value for a variable
    /// whose type is a type variable or an array of one.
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

/// The methods or constructors that a call can select, whatever the types are.
pub(super) struct Candidates<'c> {
    pub(super) usable: Vec<MethodCandidate<'c>>,
    /// If there is none, a method or constructor that the code cannot use.
    pub(super) denied: Option<Denied>,
}

/// What holds the variable `target`.
fn holder_of(target: &ActiveTarget) -> Holder {
    match *target {
        ActiveTarget::Field {
            object, capture, ..
        } => Holder::Object(object, capture),
        ActiveTarget::ArrayElement(ty) => Holder::ArrayOf(ty),
        ActiveTarget::Local(_) => Holder::None,
    }
}

/// The captures of the type in which the `candidates` were found, whose type variables their types
/// name.
#[inline(never)]
fn captures_of_receiver(candidates: &[MethodCandidate<'_>]) -> Vec<Capture> {
    let mut found = Vec::new();
    for candidate in candidates {
        if let Some(capture) = candidate.found.capture()
            && !found.contains(&capture)
        {
            found.push(capture);
        }
    }
    found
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
        Some(denied) => denied.message(callee),
        None => format!("cannot find {callee} with {argument_count} argument(s)"),
    };
    Err(Diagnostic::semantic(callee.name.span, message).into())
}

/// A method that overload resolution can select.
#[derive(Clone)]
pub(super) struct MethodCandidate<'c> {
    /// The type from which it is selected, or `Object` for a method that this class declares.
    owner: ClassType,
    found: FoundMethod<'c>,
    /// If the type of a parameter is missing, it can be known that the method is not applicable,
    /// but never that it is.
    parameters: Result<Cow<'c, [Parameter]>, NoType>,
}

impl<'c> MethodCandidate<'c> {
    pub(super) fn place(&self) -> MethodPlace<'c> {
        self.found.place()
    }

    pub(super) fn record(&self) -> &'c MethodRecord {
        self.found.record()
    }

    pub(super) fn found(&self) -> FoundMethod<'c> {
        self.found
    }

    /// The parameters, which are known.
    pub(super) fn known_parameters(&self) -> &[Parameter] {
        self.parameters.as_ref().expect("the parameters are known")
    }

    fn parameter_count(&self) -> usize {
        self.known_parameters().len()
    }

    /// The parameter at `position`, whose type is known.
    fn parameter(&self, position: usize) -> Parameter {
        self.known_parameters()[position]
    }

    fn last_parameter(&self) -> Parameter {
        self.parameter(self.parameter_count() - 1)
    }

    fn has_parameters_of(&self, other: &Self) -> bool {
        self.parameter_count() == other.parameter_count()
            && (0..self.parameter_count()).all(|it| self.parameter(it) == other.parameter(it))
    }

    /// Whether the call is the same with `other`: both have the same descriptor and exceptions,
    /// certainly the same types, and take the same numbers of arguments.
    pub(super) fn can_stand_for(
        &self,
        other: &Self,
        classes: &ClassTable<'_>,
    ) -> Result<bool, LibraryError> {
        let (own, hidden) = (self.record(), other.record());
        if own.descriptor != hidden.descriptor
            || own.is_variable_arity() != hidden.is_variable_arity()
            || own.exceptions != hidden.exceptions
            || own.throws_type_parameter()
        {
            return Ok(false);
        }
        let (Ok(parameters), Ok(others)) = (&self.parameters, &other.parameters) else {
            return Ok(false);
        };
        let results = (self.found.result(classes)?, other.found.result(classes)?);
        let (Ok(result), Ok(other_result)) = results else {
            return Ok(false);
        };
        let types = parameters.iter().map(|it| it.ty).chain([result]);
        let other_types = others.iter().map(|it| it.ty).chain([other_result]);
        let mut pairs = types.zip(other_types);
        // With equal descriptors both results are `void`, or none is.
        Ok(pairs.all(|(a, b)| a == SourceType::Void || classes.types().equals(a, b) == Ok(true)))
    }

    /// Whether one of the signatures is a subsignature of the other (JLS 25 §8.4.2). Both have one
    /// name and no type parameters.
    fn is_override_equivalent(&self, other: &Self) -> bool {
        self.is_subsignature_of(other) || other.is_subsignature_of(self)
    }

    /// Whether the signature is that of `other` or its erasure (JLS 25 §8.4.2).
    fn is_subsignature_of(&self, other: &Self) -> bool {
        let is_erased = |it| self.parameter(it).ty == other.parameter(it).erasure();
        self.has_parameters_of(other)
            || self.parameter_count() == other.parameter_count()
                && (0..self.parameter_count()).all(is_erased)
    }

    pub(super) fn owner(&self) -> ClassType {
        self.owner
    }

    /// The part of the descriptor with the parameters.
    fn parameter_descriptors(&self) -> &str {
        let descriptor = &self.record().descriptor;
        let end = descriptor.find(')').expect("a method descriptor");
        &descriptor[..end]
    }

    /// Whether this is the method `found`, perhaps selected from another class.
    pub(super) fn is_same_method(&self, found: FoundMethod<'_>) -> bool {
        self.place() == found.place()
    }

    /// Whether this is the method `getClass()` of `Object`. A class file can have another method
    /// of that name.
    fn is_get_class(&self) -> bool {
        self.record().name == "getClass" && self.place().declaring().name == JAVA_LANG_OBJECT
    }

    /// Why the type of a parameter is missing, if one is.
    fn missing_type(&self) -> Option<NoType> {
        self.parameters.as_ref().err().copied()
    }

    /// The type of the parameter at `position` in the declaration of the method, without type
    /// arguments. An argument has its erasure (JLS 25 §15.12.4.5).
    fn declared_parameter(
        &self,
        classes: &ClassTable<'_>,
        position: usize,
    ) -> Result<SourceType, LibraryError> {
        declared_type(
            classes,
            &self.record().signature.parameters[position].erased,
        )
    }

    /// Whether the argument at `position` is an element of the array that a call with variable
    /// arity creates, which takes any number of them (JLS 25 §15.12.2.4).
    fn is_element(&self, position: usize, phase: Phase) -> bool {
        phase == Phase::VariableArity && position + 1 >= self.parameter_count()
    }

    /// The parameter for the argument at `position`.
    fn parameter_for(&self, position: usize, phase: Phase) -> Parameter {
        if self.is_element(position, phase) {
            self.last_parameter().component()
        } else {
            self.parameter(position)
        }
    }

    /// How the arguments convert to the parameters of this candidate in `phase`, all together. The
    /// candidate is applicable if they convert. If the type of a parameter is missing, only the
    /// erased types can exclude it.
    fn applicability(
        &self,
        classes: &ClassTable<'_>,
        call: &CallTypes<'_, '_>,
        operands: &[Operand],
        phase: Phase,
    ) -> Result<Result<Relation, NoType>, LibraryError> {
        let method = self.record();
        if let Some(reason) = self.missing_type() {
            let is_excluded = is_excluded_by_erasure(classes, method, call, operands, phase);
            return Ok(if is_excluded {
                Ok(Relation::NO)
            } else {
                Err(reason)
            });
        }
        let count = argument_count(operands);
        let fits = match phase {
            Phase::Strict | Phase::Loose => count == self.parameter_count(),
            Phase::VariableArity => {
                method.is_variable_arity() && method.is_potentially_applicable(count)
            }
        };
        if !fits {
            return Ok(Ok(Relation::NO));
        }
        let mut all = Relation::SUBTYPE;
        for operand in operands {
            let param = self.parameter_for(operand.position, phase);
            let found = argument_relation(call, operand.ty, param.ty, phase)?;
            all = all.and(found);
            if all == Relation::NO {
                break;
            }
        }
        Ok(Ok(all))
    }

    /// Whether this candidate is more specific than `other`, or as specific, for `count`
    /// arguments (JLS 25 §15.12.2.5). Both are applicable in `phase`.
    fn is_more_specific(
        &self,
        call: &CallTypes<'_, '_>,
        other: &Self,
        mut count: usize,
        phase: Phase,
    ) -> Result<Certain, LibraryError> {
        if phase == Phase::VariableArity && other.parameter_count() == count + 1 {
            count += 1;
        }
        let mut found = Ok(true);
        for position in 0..count {
            let from = self.parameter_for(position, phase).ty;
            let to = other.parameter_for(position, phase).ty;
            let is_as_specific = self.is_type_as_specific(call, other, from, to)?;
            found = all_hold([found, is_as_specific]);
            if found == Ok(false) {
                break;
            }
        }
        Ok(found)
    }

    /// Whether the type `from` of a parameter of this method is a subtype of `to`, that of `other`.
    fn is_type_as_specific(
        &self,
        call: &CallTypes<'_, '_>,
        other: &Self,
        from: SourceType,
        to: SourceType,
    ) -> Result<Certain, LibraryError> {
        // Both parameters of one class are raw, or none is.
        let from = match (from.arguments(), to.arguments()) {
            (TypeArguments::Perhaps(hidden), TypeArguments::Perhaps(_))
                if self.is_declared_beside(other) =>
            {
                from.with_arguments(TypeArguments::Given(hidden))
            }
            _ => from,
        };
        Ok(argument_relation(call, from, to, Phase::Strict)?.is_subtype())
    }

    /// Whether one class declares this method and `other`, and both or none are `static`.
    fn is_declared_beside(&self, other: &Self) -> bool {
        self.record().is_static() == other.record().is_static()
            && self.place().declaring().is_same(other.place().declaring())
    }

    fn is_signature_polymorphic(&self, classes: &ClassTable<'_>) -> Result<bool, LibraryError> {
        let owner = classes.record(self.owner)?;
        Ok(is_signature_polymorphic(owner, self.record()))
    }
}

/// What type a converted value has where it goes.
#[derive(Clone, Copy)]
struct Place {
    /// The type that each value has. Another value is cast to it.
    required: SourceType,
    /// The type that a value keeps if it has it. One that can lack the class of its type does not,
    /// unless the code cannot access `required` and its declaration does not tell that type.
    kept: SourceType,
}

impl Place {
    /// An element of an array of the type `component`. One of a reference type takes any object,
    /// because the virtual machine checks it when it is stored.
    fn element(component: SourceType) -> Self {
        Self {
            required: if component.is_reference() {
                SourceType::object()
            } else {
                component
            },
            kept: component,
        }
    }
}

/// A value whose conversion fits its place.
struct Fitted {
    step: Option<UseConversion>,
    /// The type that the value has there.
    given: SourceType,
    /// What the conversion takes: the value needs no other cast before it.
    accepted: SourceType,
}

/// A use of which the captures of later expressions could change what it means.
pub(super) struct RecordedUse<'c> {
    place: AnswerPlace,
    of: RepeatableUse<'c>,
}

pub(super) enum RepeatableUse<'c> {
    /// The selection of a method or constructor.
    Selection(MethodSelection<'c>),
    /// A cast or `instanceof` of a reference that is not known to be a subtype of the target.
    Narrowing {
        source: SourceType,
        target: SourceType,
        span: Span,
    },
    /// A cast to a primitive type with this step, of a reference whose class does not tell the
    /// wrapper class.
    Unboxing {
        step: UseConversion,
        source: SourceType,
        target: SourceType,
        span: Span,
    },
    /// The selection of the member with this name from a value of the type, which no lower bound
    /// gives the members of another class.
    Member(SourceType, Name),
    /// A conditional expression whose operands have only the supertypes that their classes tell.
    CommonSupertype([SourceType; 2], Span),
}

pub(super) struct MethodSelection<'c> {
    candidates: Vec<MethodCandidate<'c>>,
    operands: Vec<Operand>,
    receiver: Option<SourceType>,
    name: Name,
    kind: CalleeKind,
    chosen: MethodPlace<'c>,
    phase: Phase,
    result: Option<SourceType>,
    /// The place of a `?:` that is the only argument of a signature polymorphic method.
    conditional: Option<Span>,
    conversion: Relation,
}

/// An expression whose value an argument can have.
struct Operand {
    /// The position of the argument.
    position: usize,
    /// The operand, with parentheses around it.
    expr: ExprId,
    ty: SourceType,
}

/// Whether the erased parameters tell that `method`, whose parameter types are not known, is not
/// applicable in `phase`. The operands have primitive types, or are arrays with primitive elements.
/// The supertypes of such a type and of its wrapper class are known, and erasure preserves that
/// they are supertypes (JLS 25 §4.6, §4.10). An argument for a type parameter is below its bounds
/// (§18.1.3), and a type parameter stands for no primitive component of an array (§18.2.3).
fn is_excluded_by_erasure(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    call: &CallTypes<'_, '_>,
    operands: &[Operand],
    phase: Phase,
) -> bool {
    let Some(parameters) = method.signature.known_erasures() else {
        return false;
    };
    let count = argument_count(operands);
    let fits = match phase {
        Phase::Strict | Phase::Loose => count == parameters.len(),
        Phase::VariableArity => method.is_variable_arity(),
    };
    if !fits {
        return true;
    }
    operands.iter().any(|operand| {
        let last = parameters.len() - 1;
        let is_component = phase == Phase::VariableArity && operand.position >= last;
        let Some(erased) = parameters[operand.position.min(last)] else {
            return false;
        };
        // Without the class files that the comparison needs, it has no answer.
        let relation = declared_type(classes, erased).and_then(|erased| {
            let param = Parameter::from(erased);
            let param = if is_component {
                param.component()
            } else {
                param
            };
            argument_relation(call, operand.ty, param.ty, phase)
        });
        relation.is_ok_and(|it| it.converts() == Ok(false))
    })
}

/// The number of the arguments that have these operands. Each has at least one.
fn argument_count(operands: &[Operand]) -> usize {
    operands.last().map_or(0, |it| it.position + 1)
}

/// The type that a descriptor names for `ty`, which is `Serializable` for the common type of two
/// arrays, and an array of it for an array of this type. Nothing for other intersections.
fn named_type(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<Option<SourceType>, LibraryError> {
    let Some((id, dims)) = classes.upper(ty).intersection() else {
        return Ok(Some(ty));
    };
    let intersection = classes.intersection(id);
    let names = intersection
        .parts()
        .map(|it| it.class.internal_name(classes));
    if !names.eq([JAVA_LANG_OBJECT, SERIALIZABLE, CLONEABLE]) {
        return Ok(None);
    }
    let class = classes.class_type(SERIALIZABLE)?;
    Ok(Some(SourceType::with_dims(class.into(), dims)))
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
    /// The other abstract and default methods of the class whose signatures are
    /// override-equivalent to its own.
    others: Vec<MethodCandidate<'c>>,
    phase: Phase,
    /// The type of the call, if the results of `others` have a part in it.
    result: Option<SourceType>,
    /// Whether an argument needs an unchecked conversion, or can need one.
    conversion: Relation,
}

/// The type of the right operand of `op`, which computes in the type `promoted`.
fn right_operand_type(op: BinOp, promoted: PrimitiveType) -> PrimitiveType {
    // A shift uses only the low bits of the distance, which an `int` has.
    if op.is_shift() {
        PrimitiveType::Int
    } else {
        promoted
    }
}

impl<'c> Chosen<'c> {
    fn only(method: MethodCandidate<'c>, phase: Phase, conversion: Relation) -> Self {
        Self {
            method,
            others: Vec::new(),
            phase,
            result: None,
            conversion,
        }
    }

    /// The type of the array that a call with variable arity creates (JLS 25 §15.12.4.2). The
    /// one in the descriptor can have wider elements.
    fn created_array(&self, classes: &ClassTable<'_>) -> Option<ArrayType> {
        if self.phase != Phase::VariableArity {
            return None;
        }
        let last = self.method.last_parameter().target;
        match last.erasure(classes) {
            Type::Array(array) => Some(array),
            _ => unreachable!("a variable arity parameter is an array"),
        }
    }

    /// One of several inherited methods counts as abstract (JLS 25 §15.12.2.5).
    fn is_abstract(&self) -> bool {
        self.method.record().is_abstract() || !self.others.is_empty()
    }

    /// The exceptions that the call on a value of the type `receiver` can throw.
    fn exceptions(
        &self,
        classes: &ClassTable<'_>,
        receiver: ClassUse,
    ) -> Result<Vec<Thrown>, LibraryError> {
        // Most methods have no `throws` clause.
        if self.method.record().exceptions.is_empty() {
            return Ok(Vec::new());
        }
        let methods = iter::once(&self.method).chain(&self.others);
        let methods: Vec<_> = methods.map(|it| (it.place(), it.found.way())).collect();
        exceptions_of_call(classes, receiver, &methods)
    }
}

/// The position of the candidate whose signature is a subsignature of those of all others and
/// whose result can take the place of theirs, and the type of the call (JLS 25 §15.12.2.5). If
/// several can be that one and their results have one erasure, the type covers them all. The call
/// is ambiguous if there is none. It is undecided if a candidate is `static` or a preview method,
/// or a result is not known. If no result is certainly a subtype of all others, it is undecided,
/// too, if a lower bound or the erasure of a type variable leaves this open, or if no type covers
/// those that can be it.
fn preferred_candidate(
    classes: &ClassTable<'_>,
    call: &CallTypes<'_, '_>,
    candidates: &[MethodCandidate<'_>],
) -> Result<Result<(usize, SourceType), NotPreferred>, LibraryError> {
    let mut results = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let record = candidate.record();
        let result = if record.preview {
            None
        } else {
            candidate.found.result(classes)?.ok()
        };
        let Some(result) = result.filter(|_| !record.is_static()) else {
            return Ok(Err(NotPreferred::Undecided));
        };
        if result.is_of_type_variable() {
            // A lower bound whose class file is missing stays without a record, so it is not known.
            record_lower_bound(classes, result).ok();
        }
        results.push(result);
    }
    let mut subtypes = Vec::new();
    let mut possible = Vec::new();
    let mut is_open = false;
    'results: for (position, &result) in results.iter().enumerate() {
        let mut to_all = Relation::SUBTYPE;
        let mut has_open = false;
        for (other_position, &other) in results.iter().enumerate() {
            if other_position == position {
                continue;
            }
            if !candidates[position].is_subsignature_of(&candidates[other_position]) {
                continue 'results;
            }
            let mut to_other = relation_of_results(call, result, other)?;
            if to_other == Relation::NO
                && result.is_reference()
                && !result.is_of_type_variable()
                && other.is_of_type_variable()
                && !candidates[other_position].is_subsignature_of(&candidates[position])
            {
                // The erasure of the declared result can take its place, too (§8.4.5).
                to_other = Relation::unknown(Unknown::LowerBound);
            }
            has_open |= to_other.converts() == Err(Unknown::LowerBound);
            to_all = to_all.and(to_other);
        }
        if to_all == Relation::SUBTYPE {
            subtypes.push(position);
        } else if to_all != Relation::NO {
            possible.push(position);
            is_open |= has_open;
        }
    }
    if let Some(chosen) = first_by_class(classes, &results, &subtypes)? {
        return Ok(Ok((chosen, results[chosen])));
    }
    if is_open {
        return Ok(Err(NotPreferred::Undecided));
    }
    let Some((&first, others)) = possible.split_first() else {
        return Ok(Err(NotPreferred::Ambiguous));
    };
    let result = results[first];
    if others.iter().all(|&it| results[it] == result) {
        return Ok(Ok((first, result)));
    }
    let erased = result.erasure(classes);
    if others
        .iter()
        .any(|&it| results[it].erasure(classes) != erased)
    {
        return Ok(Err(NotPreferred::Undecided));
    }
    // No type covers different type variables, or intersection types with different type arguments.
    let has_no_cover = |&it: &usize| {
        results[it].is_of_type_variable() || classes.upper(results[it]).intersection().is_some()
    };
    if possible.iter().any(has_no_cover) {
        return Ok(Err(NotPreferred::Undecided));
    }
    let has_arguments = |&it: &usize| {
        let arguments = results[it].arguments();
        matches!(arguments, TypeArguments::Given(_) | TypeArguments::Known(_))
    };
    let hidden = call.hidden_in(possible.iter().map(|&it| results[it]));
    let arguments = if possible.iter().all(has_arguments) {
        TypeArguments::Given(hidden)
    } else {
        TypeArguments::Perhaps(hidden)
    };
    Ok(Ok((first, result.with_arguments(arguments))))
}

/// The first one of `positions` whose result, or the bound of a type variable, is a subtype of all
/// others without a lower bound, or else the first one. The result of each is a subtype of all
/// others, so each of them is permitted (JLS 25 §15.12.2.5). The reference compiler takes the one
/// that the classes tell, and the choice gives the call its descriptor.
fn first_by_class(
    classes: &ClassTable<'_>,
    results: &[SourceType],
    positions: &[usize],
) -> Result<Option<usize>, LibraryError> {
    if positions.len() > 1 {
        'positions: for &position in positions {
            let from = classes.upper(results[position]);
            for &other in results {
                if other != results[position]
                    && relation(classes, from, classes.upper(other))? != Relation::SUBTYPE
                {
                    continue 'positions;
                }
            }
            return Ok(Some(position));
        }
    }
    Ok(positions.first().copied())
}

/// How `result` can take the place of `other`, the result of a method with an equivalent signature,
/// in `call`, where the lower bounds of type variables are recorded: as a subtype, or by an
/// unchecked conversion of a raw type (JLS 25 §8.4.5). The answer has the reason
/// `Unknown::LowerBound` if a type variable leaves it open, or if only a lower bound leads from
/// `result`, which can be raw, to a type that converts.
fn relation_of_results(
    call: &CallTypes<'_, '_>,
    result: SourceType,
    other: SourceType,
) -> Result<Relation, LibraryError> {
    if !result.is_reference() || !other.is_reference() {
        return Ok(if result == other {
            Relation::SUBTYPE
        } else {
            Relation::NO
        });
    }
    // Two types that are not known completely can be equal here without being one type.
    let found = call.relation(result, other)?;
    // A result that can be raw can have any type arguments.
    let is_known = !matches!(other.arguments(), TypeArguments::Perhaps(_));
    if found == Relation::SUBTYPE {
        return Ok(if is_known {
            found
        } else {
            Relation::converting(Unknown::TypeArguments)
        });
    }
    if result.is_of_type_variable() || other.is_of_type_variable() {
        // No unchecked conversion starts or ends there, and one before a path is not looked for.
        return Ok(match found.is_subtype() {
            Ok(_) => Relation::NO,
            Err(_) => Relation::unknown(Unknown::LowerBound),
        });
    }
    let classes = call.classes();
    let by_class = relation(classes, classes.upper(result), classes.upper(other))?;
    let has_arguments = matches!(
        result.arguments(),
        TypeArguments::Known(_) | TypeArguments::Given(_)
    );
    let found = if by_class != Relation::NO || found == Relation::NO {
        found
    } else if has_arguments && found.is_subtype() == Ok(false) {
        Relation::NO
    } else {
        Relation::unknown(Unknown::LowerBound)
    };
    call.with_own_conversion(found, result, other)
}

/// Whether an unchecked conversion changes the type of the call (JLS 25 §15.12.2.6).
fn can_lose_arguments(chosen: &Chosen<'_>, classes: &ClassTable<'_>) -> Result<bool, LibraryError> {
    let result = match chosen.result {
        Some(result) => Ok(result),
        None => chosen.method.found.result(classes)?,
    };
    Ok(result.map_or(true, |it| it.is_reference() && it.has_arguments()))
}

/// Whether a `?:` with these `operands` is the array of the arguments of a signature polymorphic
/// method.
fn is_array_argument(
    call: &CallTypes<'_, '_>,
    operands: &[Operand],
) -> Result<Certain, LibraryError> {
    let objects = SourceType::with_dims(ClassType::Object.into(), 1);
    let mut is_array = Ok(true);
    for operand in operands {
        if is_array == Ok(false) {
            break;
        }
        let found = argument_relation(call, operand.ty, objects, Phase::Loose)?;
        is_array = all_hold([is_array, found.converts()]);
    }
    Ok(is_array)
}

fn perhaps_an_array(span: Span) -> Diagnostic {
    let message = "a conditional expression that perhaps is an array as the argument of a signature \
                   polymorphic method is unsupported";
    Diagnostic::unsupported_semantic(span, message)
}

/// Why none of several methods with equivalent signatures is preferred.
enum NotPreferred {
    Ambiguous,
    /// It is not known which one is.
    Undecided,
}

enum OverloadError {
    NoneApplicable,
    /// The candidates at these positions, in ascending order, are the most specific ones, and the
    /// arguments convert to their parameters like this. One class has them, and their signatures
    /// are override-equivalent.
    OverrideEquivalent(Vec<(usize, Relation)>),
    Ambiguous,
    /// It is not known which candidate is the most specific one.
    Undecided(NoType),
}

/// The position of the most specific candidate that is applicable in `phase`, the only one
/// than which no other is strictly more specific (JLS 25 §15.12.2.5). It need not be more
/// specific than all others, as the relation is not transitive for variable arity. It comes with
/// how the arguments convert to its parameters.
fn most_specific(
    classes: &ClassTable<'_>,
    call: &CallTypes<'_, '_>,
    candidates: &[MethodCandidate<'_>],
    operands: &[Operand],
    phase: Phase,
) -> Result<Result<(usize, Relation), OverloadError>, LibraryError> {
    let mut applicable = Vec::new();
    for (position, candidate) in candidates.iter().enumerate() {
        let conversion = match candidate.applicability(classes, call, operands, phase)? {
            Ok(conversion) => conversion,
            Err(reason) => return Ok(Err(OverloadError::Undecided(reason))),
        };
        match conversion.converts() {
            Ok(true) => applicable.push((position, conversion)),
            Ok(false) => {}
            Err(reason) => return Ok(Err(OverloadError::Undecided(NoType::Unknown(reason)))),
        }
    }
    match applicable[..] {
        [] => return Ok(Err(OverloadError::NoneApplicable)),
        [only] => return Ok(Ok(only)),
        _ => {}
    }
    let count = argument_count(operands);
    let mut best = Vec::new();
    for &(position, conversion) in &applicable {
        let candidate = &candidates[position];
        let mut is_maximal = true;
        for &(other, _) in applicable.iter().filter(|it| it.0 != position) {
            let other = &candidates[other];
            let is_as_specific = candidate.is_more_specific(call, other, count, phase)?;
            if is_as_specific == Ok(true) {
                continue;
            }
            let is_less_specific = other.is_more_specific(call, candidate, count, phase)?;
            let reason = match (is_as_specific, is_less_specific) {
                (_, Ok(false)) => continue,
                (Ok(_), Ok(true)) => {
                    is_maximal = false;
                    continue;
                }
                (Err(a), Err(b)) => a.min(b),
                (Err(reason), Ok(true)) | (Ok(_), Err(reason)) => reason,
            };
            return Ok(Err(OverloadError::Undecided(NoType::Unknown(reason))));
        }
        if is_maximal {
            best.push((position, conversion));
        }
    }
    if let [only] = best[..] {
        return Ok(Ok(only));
    }
    let are_equivalent = !best.is_empty()
        && best.iter().enumerate().all(|(count, &(it, _))| {
            let candidate = &candidates[it];
            best[..count].iter().all(|&(other, _)| {
                let other = &candidates[other];
                // Imports can give equal signatures of different classes.
                candidate.owner() == other.owner() && candidate.is_override_equivalent(other)
            })
        });
    Ok(Err(if are_equivalent {
        OverloadError::OverrideEquivalent(best)
    } else {
        OverloadError::Ambiguous
    }))
}

/// Check that `new` does not create an instance of an abstract class (JLS 25 §15.9.1).
fn require_instantiable(
    class: &ClassFileRecord,
    name: &Name,
    caller: ConstructorCaller<'_>,
) -> SemaResult<()> {
    if matches!(caller, ConstructorCaller::Creation) && is_abstract(class) {
        let message = format!("`{}` is abstract and cannot be instantiated", name.text);
        return Err(Diagnostic::semantic(name.span, message).into());
    }
    Ok(())
}
