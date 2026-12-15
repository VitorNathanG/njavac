use std::fmt;

use crate::coverage::eval_int_constant;
use crate::legality::{
    BinaryInput, CellStatus, ComparisonInput, CompoundInput, ConversionInput, IncDecInput,
    IncDecOp, LogicalInput, PrintSource, UnaryInput, UnaryOp, classify_assignment, classify_binary,
    classify_cast, classify_comparison, classify_compound, classify_constant_narrowing,
    classify_inc_dec, classify_logical, classify_unary, literal_result, local_result, paren_result,
    print_catalog,
};
use crate::model::{
    BinOp, CaseKind, CasePolicy, CmpOp, FExpr, FExprKind, FStmt, IfArm, LogOp, PrintArg, Prog, Ty,
    Val, is_safe_java_ident,
};

pub(super) const MAX_EXPRESSION_NODES: usize = 4096;
pub(super) const MAX_EXPRESSION_DEPTH: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValidationErrorKind {
    Identity,
    PolicyShape,
    Declaration,
    Local,
    ExpressionType,
    IllegalExpression,
    Conversion,
    Statement,
    DefiniteAssignment,
    ExpressionLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ValidationError {
    pub(super) kind: ValidationErrorKind,
    pub(super) path: String,
    pub(super) detail: String,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} at {}: {}", self.kind, self.path, self.detail)
    }
}

fn error(
    kind: ValidationErrorKind,
    path: impl Into<String>,
    detail: impl Into<String>,
) -> ValidationError {
    ValidationError {
        kind,
        path: path.into(),
        detail: detail.into(),
    }
}

#[derive(Clone)]
struct Flow {
    in_scope: Vec<bool>,
    assigned: Vec<bool>,
    reachable: bool,
}

struct Validator<'a> {
    prog: &'a Prog,
    declaration_sites: Vec<bool>,
}

pub(super) fn validate(prog: &Prog) -> Result<(), ValidationError> {
    validate_identity(prog)?;
    validate_policy_shape(prog)?;
    if prog.kind == CaseKind::UnsupportedWhile {
        return Ok(());
    }

    let mut validator = Validator {
        prog,
        declaration_sites: vec![false; prog.locals.len()],
    };
    let flow = Flow {
        in_scope: vec![false; prog.locals.len()],
        assigned: vec![false; prog.locals.len()],
        reachable: true,
    };
    validator.validate_statements(&prog.body, flow, true, "body")?;
    if let Some(local) = validator.declaration_sites.iter().position(|seen| !seen) {
        return Err(error(
            ValidationErrorKind::Declaration,
            "body",
            format!("Prog.locals[{local}] has no declaration"),
        ));
    }
    Ok(())
}

fn validate_identity(prog: &Prog) -> Result<(), ValidationError> {
    if !is_safe_java_ident(&prog.name.class) {
        return Err(error(
            ValidationErrorKind::Identity,
            "name.class",
            "class token is not a safe Java identifier",
        ));
    }
    let expected_file = format!("{}.java", prog.name.class);
    if prog.name.java_file != expected_file || prog.name.source_arg != expected_file {
        return Err(error(
            ValidationErrorKind::Identity,
            "name",
            format!(
                "class/file/source identity differs: class={}, java_file={}, source_arg={}",
                prog.name.class, prog.name.java_file, prog.name.source_arg
            ),
        ));
    }
    for (path, token) in [
        ("parameter_name", prog.parameter_name.token()),
        ("local_prefix", prog.local_prefix.token()),
    ] {
        if !is_safe_java_ident(token) {
            return Err(error(
                ValidationErrorKind::Identity,
                path,
                format!("{token:?} is not a safe Java identifier"),
            ));
        }
    }
    if matches!(prog.name.class.as_str(), "String" | "System") {
        return Err(error(
            ValidationErrorKind::Identity,
            "name.class",
            "class shadows a modeled library name",
        ));
    }
    for local in 0..prog.locals.len() {
        let token = format!("{}{local}", prog.local_prefix.token());
        if !is_safe_java_ident(&token) || token == prog.parameter_name.token() {
            return Err(error(
                ValidationErrorKind::Identity,
                format!("locals[{local}]"),
                format!("rendered local name {token:?} is unsafe or collides with the parameter"),
            ));
        }
    }
    Ok(())
}

fn validate_policy_shape(prog: &Prog) -> Result<(), ValidationError> {
    match prog.kind {
        CaseKind::UnsupportedWhile => {
            if prog.policy()
                != (CasePolicy::ExpectedUnsupported {
                    code: njavac::diagnostic::DiagnosticCode::UnsupportedSyntax,
                })
                || !prog.locals.is_empty()
                || !prog.body.is_empty()
                || prog.parameter_name.token() != "args"
            {
                return Err(policy_shape("unsupported while scenario is not exact"));
            }
        }
        CaseKind::UnsupportedBranchLocalDeclaration => {
            let exact = prog.locals == [Ty::Int]
                && matches!(prog.body.as_slice(), [FStmt::If(if_stmt)]
                    if if_stmt.else_arm().is_none()
                    && is_bool_literal(if_stmt.cond(), true)
                    && matches!(if_stmt.then_arm().block_body(), Some([FStmt::Decl {
                        ty: Ty::Int,
                        local: 0,
                        init: Some(init),
                    }]) if is_int_literal(init, 1)));
            if !exact {
                return Err(policy_shape(
                    "branch-local declaration exception is not the scheduled exact shape",
                ));
            }
        }
        CaseKind::UnsupportedLiveStackBoolean => {
            let exact = prog.locals == [Ty::Int, Ty::Int]
                && matches!(prog.body.as_slice(), [
                    FStmt::Decl { ty: Ty::Int, local: 0, init: Some(first) },
                    FStmt::Decl { ty: Ty::Int, local: 1, init: Some(second) },
                    FStmt::Println(PrintArg::Expr(comparison)),
                ] if is_int_literal(first, 1)
                    && is_int_literal(second, 2)
                    && matches!(comparison.kind(), FExprKind::Cmp(CmpOp::Lt, left, right)
                        if is_local(left, 0, Ty::Int) && is_local(right, 1, Ty::Int)));
            if !exact {
                return Err(policy_shape(
                    "live-stack boolean exception is not the scheduled exact shape",
                ));
            }
        }
        CaseKind::ImplicitNarrowingRange => {
            let exact = prog.locals == [Ty::Byte]
                && matches!(prog.body.as_slice(), [FStmt::Decl {
                    ty: Ty::Byte,
                    local: 0,
                    init: Some(expr),
                }] if matches!(expr.kind(), FExprKind::Bin(BinOp::Add, left, right)
                    if is_int_literal(left, 64) && is_int_literal(right, 64)));
            if !exact {
                return Err(policy_shape(
                    "reference-negative narrowing exception is not the scheduled exact shape",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

fn policy_shape(detail: &str) -> ValidationError {
    error(ValidationErrorKind::PolicyShape, "body", detail)
}

fn is_int_literal(expr: &FExpr, expected: i32) -> bool {
    matches!(expr.kind(), FExprKind::Lit(Val::I(value)) if *value == expected)
}

fn is_bool_literal(expr: &FExpr, expected: bool) -> bool {
    matches!(expr.kind(), FExprKind::Lit(Val::Bool(value)) if *value == expected)
}

fn is_local(expr: &FExpr, expected: usize, ty: Ty) -> bool {
    matches!(expr.kind(), FExprKind::Local(local, declared) if *local == expected && *declared == ty)
}

impl Validator<'_> {
    fn validate_statements(
        &mut self,
        statements: &[FStmt],
        mut flow: Flow,
        method_top: bool,
        path: &str,
    ) -> Result<Flow, ValidationError> {
        for (index, statement) in statements.iter().enumerate() {
            let statement_path = format!("{path}[{index}]");
            flow = self.validate_statement(statement, flow, method_top, &statement_path)?;
        }
        Ok(flow)
    }

    fn validate_statement(
        &mut self,
        statement: &FStmt,
        mut flow: Flow,
        method_top: bool,
        path: &str,
    ) -> Result<Flow, ValidationError> {
        match statement {
            FStmt::Decl { ty, local, init } => {
                if !method_top && self.prog.kind != CaseKind::UnsupportedBranchLocalDeclaration {
                    return Err(error(
                        ValidationErrorKind::Declaration,
                        path,
                        "declaration is not a direct method-body child",
                    ));
                }
                self.declare(*local, *ty, &mut flow, path)?;
                if let Some(init) = init {
                    self.validate_expression(init, &flow, &format!("{path}.init"))?;
                    self.validate_reads(init, &flow, &format!("{path}.init"))?;
                    self.validate_conversion(*ty, init, path)?;
                    flow.assigned[*local] = flow.reachable;
                }
            }
            FStmt::Assign { local, value } => {
                let target = self.local_type(*local, &flow, path)?;
                self.validate_expression(value, &flow, &format!("{path}.value"))?;
                self.validate_reads(value, &flow, &format!("{path}.value"))?;
                self.validate_conversion(target, value, path)?;
                if flow.reachable {
                    flow.assigned[*local] = true;
                }
            }
            FStmt::Compound { local, op, value } => {
                let target = self.local_type(*local, &flow, path)?;
                self.require_assigned(*local, &flow, path)?;
                self.validate_expression(value, &flow, &format!("{path}.value"))?;
                self.validate_reads(value, &flow, &format!("{path}.value"))?;
                if let CellStatus::Forbidden(reason) = classify_compound(CompoundInput {
                    op: *op,
                    target,
                    right: value.ty(),
                }) {
                    return Err(error(
                        ValidationErrorKind::Statement,
                        path,
                        format!("illegal compound assignment: {reason:?}"),
                    ));
                }
            }
            FStmt::IncDec { local, prefix, inc } => {
                let target = self.local_type(*local, &flow, path)?;
                self.require_assigned(*local, &flow, path)?;
                let op = match (*prefix, *inc) {
                    (true, true) => IncDecOp::PrefixIncrement,
                    (true, false) => IncDecOp::PrefixDecrement,
                    (false, true) => IncDecOp::PostfixIncrement,
                    (false, false) => IncDecOp::PostfixDecrement,
                };
                if let CellStatus::Forbidden(reason) = classify_inc_dec(IncDecInput { op, target })
                {
                    return Err(error(
                        ValidationErrorKind::Statement,
                        path,
                        format!("illegal increment/decrement: {reason:?}"),
                    ));
                }
            }
            FStmt::Println(arg) => match arg {
                PrintArg::Str(_) => self.validate_print(PrintSource::String, path)?,
                PrintArg::Expr(expr) => {
                    self.validate_expression(expr, &flow, &format!("{path}.arg"))?;
                    self.validate_reads(expr, &flow, &format!("{path}.arg"))?;
                    self.validate_print(PrintSource::Primitive(expr.ty()), path)?;
                }
            },
            FStmt::If(if_stmt) => {
                if if_stmt.else_arm().is_some()
                    && matches!(
                        if_stmt.then_arm().unbraced_stmt(),
                        Some(FStmt::If(inner)) if inner.else_arm().is_none()
                    )
                {
                    return Err(error(
                        ValidationErrorKind::Statement,
                        path,
                        "outer else would bind to the unbraced nested if",
                    ));
                }
                self.validate_expression(if_stmt.cond(), &flow, &format!("{path}.cond"))?;
                if if_stmt.cond().ty() != Ty::Boolean {
                    return Err(error(
                        ValidationErrorKind::Statement,
                        format!("{path}.cond"),
                        format!(
                            "if condition has type {:?}, expected Boolean",
                            if_stmt.cond().ty()
                        ),
                    ));
                }
                self.validate_reads(if_stmt.cond(), &flow, &format!("{path}.cond"))?;
                let truth = truth(if_stmt.cond());
                let mut then_flow = flow.clone();
                then_flow.reachable &= truth.can_true;
                then_flow =
                    self.validate_arm(if_stmt.then_arm(), then_flow, &format!("{path}.then"))?;

                let mut else_flow = flow.clone();
                else_flow.reachable &= truth.can_false;
                if let Some(else_arm) = if_stmt.else_arm() {
                    else_flow = self.validate_arm(else_arm, else_flow, &format!("{path}.else"))?;
                }
                flow = join(flow, then_flow, else_flow, truth);
            }
        }
        Ok(flow)
    }

    fn validate_arm(
        &mut self,
        arm: &IfArm,
        flow: Flow,
        path: &str,
    ) -> Result<Flow, ValidationError> {
        self.validate_statements(arm.statements(), flow, false, path)
    }

    fn declare(
        &mut self,
        local: usize,
        ty: Ty,
        flow: &mut Flow,
        path: &str,
    ) -> Result<(), ValidationError> {
        let expected = self
            .declaration_sites
            .iter()
            .position(|declared| !declared)
            .unwrap_or(self.declaration_sites.len());
        if local != expected {
            return Err(error(
                ValidationErrorKind::Declaration,
                path,
                format!("declaration local {local} is out of order; expected {expected}"),
            ));
        }
        let Some(actual) = self.prog.locals.get(local).copied() else {
            return Err(error(
                ValidationErrorKind::Declaration,
                path,
                format!("declaration local {local} is outside Prog.locals"),
            ));
        };
        if actual != ty {
            return Err(error(
                ValidationErrorKind::Declaration,
                path,
                format!("declaration type {ty:?} differs from Prog.locals type {actual:?}"),
            ));
        }
        self.declaration_sites[local] = true;
        flow.in_scope[local] = true;
        flow.assigned[local] = false;
        Ok(())
    }

    fn local_type(&self, local: usize, flow: &Flow, path: &str) -> Result<Ty, ValidationError> {
        let Some(ty) = self.prog.locals.get(local).copied() else {
            return Err(error(
                ValidationErrorKind::Local,
                path,
                format!("local {local} is outside Prog.locals"),
            ));
        };
        if !flow.in_scope[local] {
            return Err(error(
                ValidationErrorKind::Local,
                path,
                format!("local {local} is used before declaration or outside its scope"),
            ));
        }
        Ok(ty)
    }

    fn require_assigned(
        &self,
        local: usize,
        flow: &Flow,
        path: &str,
    ) -> Result<(), ValidationError> {
        if flow.reachable && !flow.assigned[local] {
            return Err(error(
                ValidationErrorKind::DefiniteAssignment,
                path,
                format!("reachable read of unassigned local {local}"),
            ));
        }
        Ok(())
    }

    fn validate_expression(
        &self,
        expr: &FExpr,
        flow: &Flow,
        path: &str,
    ) -> Result<(), ValidationError> {
        let mut nodes = 0;
        self.infer_expression(expr, flow, path, 1, &mut nodes)?;
        Ok(())
    }

    fn infer_expression(
        &self,
        expr: &FExpr,
        flow: &Flow,
        path: &str,
        depth: usize,
        nodes: &mut usize,
    ) -> Result<Ty, ValidationError> {
        *nodes += 1;
        if *nodes > MAX_EXPRESSION_NODES || depth > MAX_EXPRESSION_DEPTH {
            return Err(error(
                ValidationErrorKind::ExpressionLimit,
                path,
                format!(
                    "expression exceeds nodes/depth ceilings {MAX_EXPRESSION_NODES}/{MAX_EXPRESSION_DEPTH}"
                ),
            ));
        }
        let child = |validator: &Self,
                     child: &FExpr,
                     suffix: &str,
                     nodes: &mut usize|
         -> Result<Ty, ValidationError> {
            validator.infer_expression(child, flow, &format!("{path}.{suffix}"), depth + 1, nodes)
        };
        let inferred = match expr.kind() {
            FExprKind::Lit(value) => literal_result(value),
            FExprKind::Local(local, declared_ty) => {
                let actual = self.local_type(*local, flow, path)?;
                if actual != *declared_ty {
                    return Err(error(
                        ValidationErrorKind::Local,
                        path,
                        format!(
                            "Local({local}) carries {declared_ty:?}, but Prog.locals declares {actual:?}"
                        ),
                    ));
                }
                local_result(*declared_ty)
            }
            FExprKind::Neg(operand) => {
                let operand = child(self, operand, "operand", nodes)?;
                unary_result(UnaryOp::NumericNegation, operand, path)?
            }
            FExprKind::BitNot(operand) => {
                let operand = child(self, operand, "operand", nodes)?;
                unary_result(UnaryOp::IntegralComplement, operand, path)?
            }
            FExprKind::Not(operand) => {
                let operand = child(self, operand, "operand", nodes)?;
                unary_result(UnaryOp::BooleanNot, operand, path)?
            }
            FExprKind::Paren(operand) => paren_result(child(self, operand, "operand", nodes)?),
            FExprKind::Cast(target, operand) => {
                let source = child(self, operand, "operand", nodes)?;
                match classify_cast(ConversionInput {
                    source,
                    target: *target,
                }) {
                    CellStatus::Applicable(facts) => facts.result,
                    CellStatus::Forbidden(reason) => {
                        return Err(illegal_expression(path, "cast", reason));
                    }
                }
            }
            FExprKind::Bin(op, left, right) => {
                let left = child(self, left, "left", nodes)?;
                let right = child(self, right, "right", nodes)?;
                match classify_binary(BinaryInput {
                    op: *op,
                    left,
                    right,
                }) {
                    CellStatus::Applicable(facts) => facts.result,
                    CellStatus::Forbidden(reason) => {
                        return Err(illegal_expression(path, "binary", reason));
                    }
                }
            }
            FExprKind::Cmp(op, left, right) => {
                let left = child(self, left, "left", nodes)?;
                let right = child(self, right, "right", nodes)?;
                match classify_comparison(ComparisonInput {
                    op: *op,
                    left,
                    right,
                }) {
                    CellStatus::Applicable(facts) => facts.result,
                    CellStatus::Forbidden(reason) => {
                        return Err(illegal_expression(path, "comparison", reason));
                    }
                }
            }
            FExprKind::Logic(op, left, right) => {
                let left = child(self, left, "left", nodes)?;
                let right = child(self, right, "right", nodes)?;
                match classify_logical(LogicalInput {
                    op: *op,
                    left,
                    right,
                }) {
                    CellStatus::Applicable(facts) => facts.result,
                    CellStatus::Forbidden(reason) => {
                        return Err(illegal_expression(path, "logical", reason));
                    }
                }
            }
        };
        if expr.ty() != inferred {
            return Err(error(
                ValidationErrorKind::ExpressionType,
                path,
                format!(
                    "stored type {:?} differs from inferred type {inferred:?}",
                    expr.ty()
                ),
            ));
        }
        Ok(inferred)
    }

    fn validate_reads(&self, expr: &FExpr, flow: &Flow, path: &str) -> Result<(), ValidationError> {
        if !flow.reachable {
            return Ok(());
        }
        match expr.kind() {
            FExprKind::Local(local, _) => self.require_assigned(*local, flow, path),
            FExprKind::Logic(LogOp::And, left, right) => {
                self.validate_reads(left, flow, &format!("{path}.left"))?;
                let mut right_flow = flow.clone();
                right_flow.reachable = truth(left).can_true;
                self.validate_reads(right, &right_flow, &format!("{path}.right"))
            }
            FExprKind::Logic(LogOp::Or, left, right) => {
                self.validate_reads(left, flow, &format!("{path}.left"))?;
                let mut right_flow = flow.clone();
                right_flow.reachable = truth(left).can_false;
                self.validate_reads(right, &right_flow, &format!("{path}.right"))
            }
            FExprKind::Neg(inner)
            | FExprKind::BitNot(inner)
            | FExprKind::Not(inner)
            | FExprKind::Paren(inner)
            | FExprKind::Cast(_, inner) => {
                self.validate_reads(inner, flow, &format!("{path}.operand"))
            }
            FExprKind::Bin(_, left, right) | FExprKind::Cmp(_, left, right) => {
                self.validate_reads(left, flow, &format!("{path}.left"))?;
                self.validate_reads(right, flow, &format!("{path}.right"))
            }
            FExprKind::Lit(_) => Ok(()),
        }
    }

    fn validate_conversion(
        &self,
        target: Ty,
        value: &FExpr,
        path: &str,
    ) -> Result<(), ValidationError> {
        let input = ConversionInput {
            source: value.ty(),
            target,
        };
        if matches!(classify_assignment(input), CellStatus::Applicable(_)) {
            return Ok(());
        }
        if matches!(
            classify_constant_narrowing(input),
            CellStatus::Applicable(_)
        ) && eval_int_constant(value).is_some_and(|value| in_narrow_range(target, value))
        {
            return Ok(());
        }
        if self.prog.kind == CaseKind::ImplicitNarrowingRange
            && path == "body[0]"
            && input
                == (ConversionInput {
                    source: Ty::Int,
                    target: Ty::Byte,
                })
            && eval_int_constant(value) == Some(128)
        {
            return Ok(());
        }
        Err(error(
            ValidationErrorKind::Conversion,
            path,
            format!(
                "no legal assignment conversion from {:?} to {target:?}",
                value.ty()
            ),
        ))
    }

    fn validate_print(&self, source: PrintSource, path: &str) -> Result<(), ValidationError> {
        if print_catalog()
            .applicable()
            .any(|(candidate, _)| candidate == source)
        {
            Ok(())
        } else {
            Err(error(
                ValidationErrorKind::Statement,
                path,
                format!("no legal println overload for {source:?}"),
            ))
        }
    }
}

fn unary_result(op: UnaryOp, operand: Ty, path: &str) -> Result<Ty, ValidationError> {
    match classify_unary(UnaryInput { op, operand }) {
        CellStatus::Applicable(facts) => Ok(facts.result),
        CellStatus::Forbidden(reason) => Err(illegal_expression(path, "unary", reason)),
    }
}

fn illegal_expression(
    path: &str,
    operation: &str,
    reason: crate::legality::IllegalReason,
) -> ValidationError {
    error(
        ValidationErrorKind::IllegalExpression,
        path,
        format!("illegal {operation} expression: {reason:?}"),
    )
}

fn in_narrow_range(target: Ty, value: i32) -> bool {
    match target {
        Ty::Byte => i32::from(i8::MIN) <= value && value <= i32::from(i8::MAX),
        Ty::Short => i32::from(i16::MIN) <= value && value <= i32::from(i16::MAX),
        Ty::Char => 0 <= value && value <= i32::from(u16::MAX),
        _ => false,
    }
}

#[derive(Clone, Copy)]
struct Truth {
    can_true: bool,
    can_false: bool,
}

impl Truth {
    const BOTH: Truth = Truth {
        can_true: true,
        can_false: true,
    };

    fn exact(value: bool) -> Truth {
        Truth {
            can_true: value,
            can_false: !value,
        }
    }
}

fn truth(expr: &FExpr) -> Truth {
    match expr.kind() {
        FExprKind::Lit(Val::Bool(value) | Val::SpelledBool { value, .. }) => Truth::exact(*value),
        FExprKind::Not(inner) => {
            let inner = truth(inner);
            Truth {
                can_true: inner.can_false,
                can_false: inner.can_true,
            }
        }
        FExprKind::Paren(inner) | FExprKind::Cast(Ty::Boolean, inner) => truth(inner),
        FExprKind::Logic(LogOp::And, left, right) => {
            let left = truth(left);
            let right = truth(right);
            Truth {
                can_true: left.can_true && right.can_true,
                can_false: left.can_false || (left.can_true && right.can_false),
            }
        }
        FExprKind::Logic(LogOp::Or, left, right) => {
            let left = truth(left);
            let right = truth(right);
            Truth {
                can_true: left.can_true || (left.can_false && right.can_true),
                can_false: left.can_false && right.can_false,
            }
        }
        FExprKind::Bin(op @ (BinOp::BAnd | BinOp::BOr | BinOp::BXor), left, right)
            if left.ty() == Ty::Boolean =>
        {
            combine_boolean(*op, truth(left), truth(right))
        }
        FExprKind::Cmp(op, left, right) => constant_comparison(*op, left, right)
            .map(Truth::exact)
            .unwrap_or(Truth::BOTH),
        _ => Truth::BOTH,
    }
}

fn combine_boolean(op: BinOp, left: Truth, right: Truth) -> Truth {
    let mut result = Truth {
        can_true: false,
        can_false: false,
    };
    for (left_value, possible_left) in [(true, left.can_true), (false, left.can_false)] {
        for (right_value, possible_right) in [(true, right.can_true), (false, right.can_false)] {
            if possible_left && possible_right {
                let value = match op {
                    BinOp::BAnd => left_value & right_value,
                    BinOp::BOr => left_value | right_value,
                    BinOp::BXor => left_value ^ right_value,
                    _ => unreachable!(),
                };
                result.can_true |= value;
                result.can_false |= !value;
            }
        }
    }
    result
}

fn constant_comparison(op: CmpOp, left: &FExpr, right: &FExpr) -> Option<bool> {
    if left.ty() == Ty::Boolean && right.ty() == Ty::Boolean {
        let left = exact_boolean(left)?;
        let right = exact_boolean(right)?;
        return Some(match op {
            CmpOp::Eq => left == right,
            CmpOp::Ne => left != right,
            _ => return None,
        });
    }
    let left = eval_int_constant(left)?;
    let right = eval_int_constant(right)?;
    Some(match op {
        CmpOp::Lt => left < right,
        CmpOp::Le => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Ge => left >= right,
        CmpOp::Eq => left == right,
        CmpOp::Ne => left != right,
    })
}

fn exact_boolean(expr: &FExpr) -> Option<bool> {
    let value = truth(expr);
    match (value.can_true, value.can_false) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

fn join(before: Flow, then_flow: Flow, else_flow: Flow, truth: Truth) -> Flow {
    let reachable = then_flow.reachable || else_flow.reachable;
    let mut assigned = before.assigned;
    for (local, value) in assigned.iter_mut().enumerate() {
        *value = match (truth.can_true, truth.can_false) {
            (true, true) => then_flow.assigned[local] && else_flow.assigned[local],
            (true, false) => then_flow.assigned[local],
            (false, true) => else_flow.assigned[local],
            (false, false) => *value,
        };
    }
    Flow {
        in_scope: before.in_scope,
        assigned,
        reachable,
    }
}

#[cfg(test)]
pub(super) fn expression_high_water(prog: &Prog) -> (usize, usize) {
    fn expression(expr: &FExpr, depth: usize, high: &mut (usize, usize)) -> usize {
        let children = match expr.kind() {
            FExprKind::Lit(_) | FExprKind::Local(..) => Vec::new(),
            FExprKind::Neg(inner)
            | FExprKind::BitNot(inner)
            | FExprKind::Not(inner)
            | FExprKind::Paren(inner)
            | FExprKind::Cast(_, inner) => vec![inner.as_ref()],
            FExprKind::Bin(_, left, right)
            | FExprKind::Cmp(_, left, right)
            | FExprKind::Logic(_, left, right) => vec![left.as_ref(), right.as_ref()],
        };
        high.1 = high.1.max(depth);
        1 + children
            .into_iter()
            .map(|child| expression(child, depth + 1, high))
            .sum::<usize>()
    }

    fn statements(stmts: &[FStmt], high: &mut (usize, usize)) {
        for statement in stmts {
            let mut record = |expr: &FExpr| {
                let nodes = expression(expr, 1, high);
                high.0 = high.0.max(nodes);
            };
            match statement {
                FStmt::Decl {
                    init: Some(expr), ..
                } => record(expr),
                FStmt::Assign { value, .. } | FStmt::Compound { value, .. } => record(value),
                FStmt::Println(PrintArg::Expr(expr)) => record(expr),
                FStmt::If(if_stmt) => {
                    record(if_stmt.cond());
                    statements(if_stmt.then_arm().statements(), high);
                    if let Some(else_arm) = if_stmt.else_arm() {
                        statements(else_arm.statements(), high);
                    }
                }
                FStmt::Decl { init: None, .. }
                | FStmt::IncDec { .. }
                | FStmt::Println(PrintArg::Str(_)) => {}
            }
        }
    }

    let mut high = (0, 0);
    statements(&prog.body, &mut high);
    high
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FExprKind, Ident, IfStmt};

    fn program(locals: Vec<Ty>, body: Vec<FStmt>) -> Prog {
        Prog::new(
            Ident::from_class_token("ValidationCase"),
            CaseKind::Random,
            locals,
            body,
        )
    }

    fn declaration(ty: Ty, local: usize, init: Option<FExpr>) -> FStmt {
        FStmt::Decl { ty, local, init }
    }

    fn assert_kind(prog: &Prog, expected: ValidationErrorKind) {
        assert_eq!(validate(prog).unwrap_err().kind, expected);
    }

    #[test]
    fn scheduled_policy_exceptions_are_exact_and_validated() {
        for index in 0..10 {
            validate(&crate::generate::scheduled(index).unwrap()).unwrap();
        }

        let mut branch = crate::generate::scheduled(8).unwrap();
        branch.locals[0] = Ty::Long;
        assert_kind(&branch, ValidationErrorKind::PolicyShape);

        let mut negative = crate::generate::scheduled(6).unwrap();
        negative
            .body
            .push(FStmt::Println(PrintArg::string("extra")));
        assert_kind(&negative, ValidationErrorKind::PolicyShape);
    }

    #[test]
    fn validator_rejects_independent_model_mutations() {
        let mut identity = program(Vec::new(), Vec::new());
        identity.name.source_arg = "Other.java".to_string();
        assert_kind(&identity, ValidationErrorKind::Identity);

        let stored_type = FExpr::Lit(Val::L(1)).with_stored_ty_for_test(Ty::Int);
        assert_kind(
            &program(
                vec![Ty::Long],
                vec![declaration(Ty::Long, 0, Some(stored_type))],
            ),
            ValidationErrorKind::ExpressionType,
        );

        let wrong_local_type = program(
            vec![Ty::Int],
            vec![
                declaration(Ty::Int, 0, Some(FExpr::Lit(Val::I(1)))),
                FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Long))),
            ],
        );
        assert_kind(&wrong_local_type, ValidationErrorKind::Local);

        let out_of_range = program(
            vec![Ty::Int],
            vec![declaration(Ty::Int, 1, Some(FExpr::Lit(Val::I(1))))],
        );
        assert_kind(&out_of_range, ValidationErrorKind::Declaration);

        let invalid_binary = FExpr::Lit(Val::I(0)).with_kind_for_test(FExprKind::Bin(
            BinOp::Add,
            Box::new(FExpr::Lit(Val::Bool(false))),
            Box::new(FExpr::Lit(Val::Bool(true))),
        ));
        assert_kind(
            &program(
                vec![Ty::Int],
                vec![declaration(Ty::Int, 0, Some(invalid_binary))],
            ),
            ValidationErrorKind::IllegalExpression,
        );

        assert_kind(
            &program(
                Vec::new(),
                vec![FStmt::braced_if(FExpr::Lit(Val::I(1)), Vec::new(), None)],
            ),
            ValidationErrorKind::Statement,
        );
        assert_kind(
            &program(
                vec![Ty::Int],
                vec![declaration(Ty::Int, 0, Some(FExpr::Lit(Val::Bool(true))))],
            ),
            ValidationErrorKind::Conversion,
        );
        assert_kind(
            &program(
                vec![Ty::Boolean],
                vec![
                    declaration(Ty::Boolean, 0, Some(FExpr::Lit(Val::Bool(true)))),
                    FStmt::Compound {
                        local: 0,
                        op: BinOp::Add,
                        value: FExpr::Lit(Val::Bool(false)),
                    },
                ],
            ),
            ValidationErrorKind::Statement,
        );
        assert_kind(
            &program(
                vec![Ty::Boolean],
                vec![
                    declaration(Ty::Boolean, 0, Some(FExpr::Lit(Val::Bool(true)))),
                    FStmt::IncDec {
                        local: 0,
                        prefix: true,
                        inc: true,
                    },
                ],
            ),
            ValidationErrorKind::Statement,
        );
        assert_kind(
            &program(
                vec![Ty::Int],
                vec![FStmt::braced_if(
                    FExpr::Lit(Val::Bool(true)),
                    vec![declaration(Ty::Int, 0, Some(FExpr::Lit(Val::I(1))))],
                    None,
                )],
            ),
            ValidationErrorKind::Declaration,
        );

        let mut too_deep = FExpr::Lit(Val::I(1));
        for _ in 0..MAX_EXPRESSION_DEPTH {
            too_deep = FExpr::Paren(Box::new(too_deep));
        }
        assert_kind(
            &program(vec![Ty::Int], vec![declaration(Ty::Int, 0, Some(too_deep))]),
            ValidationErrorKind::ExpressionLimit,
        );
    }

    #[test]
    fn dead_reads_and_definite_assignment_joins_match_current_shapes() {
        let dead_shortcuts = program(
            vec![Ty::Boolean],
            vec![
                declaration(Ty::Boolean, 0, None),
                FStmt::braced_if(
                    FExpr::Logic(
                        LogOp::And,
                        Box::new(FExpr::Lit(Val::Bool(false))),
                        Box::new(FExpr::Local(0, Ty::Boolean)),
                    ),
                    Vec::new(),
                    Some(Vec::new()),
                ),
                FStmt::braced_if(
                    FExpr::Logic(
                        LogOp::Or,
                        Box::new(FExpr::Lit(Val::Bool(true))),
                        Box::new(FExpr::Local(0, Ty::Boolean)),
                    ),
                    Vec::new(),
                    Some(Vec::new()),
                ),
            ],
        );
        validate(&dead_shortcuts).unwrap();

        let impossible_arm = program(
            vec![Ty::Int],
            vec![
                declaration(Ty::Int, 0, None),
                FStmt::braced_if(
                    FExpr::Lit(Val::Bool(true)),
                    vec![FStmt::Assign {
                        local: 0,
                        value: FExpr::Lit(Val::I(1)),
                    }],
                    Some(vec![FStmt::Println(PrintArg::Expr(FExpr::Local(
                        0,
                        Ty::Int,
                    )))]),
                ),
                FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Int))),
            ],
        );
        validate(&impossible_arm).unwrap();

        let runtime = FExpr::Local(0, Ty::Boolean);
        let assignment = |value| FStmt::Assign {
            local: 1,
            value: FExpr::Lit(Val::I(value)),
        };
        let both_arms = program(
            vec![Ty::Boolean, Ty::Int],
            vec![
                declaration(Ty::Boolean, 0, Some(FExpr::Lit(Val::Bool(true)))),
                declaration(Ty::Int, 1, None),
                FStmt::braced_if(
                    runtime.clone(),
                    vec![assignment(1)],
                    Some(vec![assignment(2)]),
                ),
                FStmt::Println(PrintArg::Expr(FExpr::Local(1, Ty::Int))),
            ],
        );
        validate(&both_arms).unwrap();

        let one_arm = program(
            vec![Ty::Boolean, Ty::Int],
            vec![
                declaration(Ty::Boolean, 0, Some(FExpr::Lit(Val::Bool(true)))),
                declaration(Ty::Int, 1, None),
                FStmt::If(IfStmt::new(
                    runtime,
                    IfArm::block(vec![assignment(1)]),
                    None,
                )),
                FStmt::Println(PrintArg::Expr(FExpr::Local(1, Ty::Int))),
            ],
        );
        assert_kind(&one_arm, ValidationErrorKind::DefiniteAssignment);
    }
}
