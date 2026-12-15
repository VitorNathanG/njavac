use super::expression::{INTEGRAL, NUMERIC};
use super::{BoolMode, CAPS, Gen};
#[cfg(test)]
use crate::model::FExprKind;
use crate::model::{
    BinOp, BracePlacement, CaseKind, CmpOp, FExpr, FStmt, Ident, IfArm, IfStmt, Indentation,
    JavaIdent, LineEnding, LogOp, MultilineAssignment, PrintArg, Prog, RandomMethodProfile,
    SourceLayout, SpecialLayout, StatementLeadingTrivia, StatementsPerLine, StringPrintArg,
    TokenSeparator, Ty, Val,
};
use Ty::*;

const STRINGS: [(&str, &str); 12] = [
    ("\"\"", ""),
    ("\"plain ASCII\"", "plain ASCII"),
    ("\"\\t\\n\\r\\b\\f\\s\"", "\t\n\r\u{0008}\u{000c} "),
    ("\"\\141\"", "a"),
    ("\"\\1\\40\\377\"", "\u{0001} \u{00ff}"),
    ("\"\\uuuu0041\"", "A"),
    ("\"\\uuu00a9\"", "\u{00a9}"),
    ("\"\\uu03a9\"", "\u{03a9}"),
    ("\"\\u20ac\"", "\u{20ac}"),
    ("\"\\0\"", "\0"),
    ("\"\\\"\\\\\"", "\"\\"),
    ("\"A\\0\\u03a9\\377\\\"\\\\z\"", "A\0\u{03a9}\u{00ff}\"\\z"),
];

/// Deepest `if` nesting the random generator produces. Nesting is the coverage
/// axis worth spending on: goto-compaction fixpoints, frame merges, and
/// pending-line joins are decided by how many merge points interact, and each
/// added level creates another join the shallower shapes never reach.
const MAX_IF_DEPTH: u32 = 4;

/// Statements per branch arm, narrowing as nesting deepens. A constant width `w`
/// would make one top-level branch carry up to `w^MAX_IF_DEPTH` statements, and
/// `push_observed` then adds one `println` per live local at every nested `if`, so
/// the rendered program grows far faster than the width suggests. Tapering keeps a
/// deeply nested program close to the size of a shallow one, which is what lets
/// `MAX_IF_DEPTH` rise while every method stays well inside the 65,535-byte `Code`
/// limit that the assembler enforces with a panic.
fn branch_width(depth: u32) -> usize {
    5usize.saturating_sub(depth as usize).max(1)
}

impl Gen {
    fn push_observed(out: &mut Vec<FStmt>, stmt: FStmt, env: &[Ty]) {
        let observed = match &stmt {
            FStmt::Decl { local, .. }
            | FStmt::Assign { local, .. }
            | FStmt::Compound { local, .. }
            | FStmt::IncDec { local, .. } => *local..*local + 1,
            FStmt::If(_) => 0..env.len(),
            _ => 0..0,
        };
        out.push(stmt);
        out.extend(
            observed.map(|local| FStmt::Println(PrintArg::Expr(FExpr::Local(local, env[local])))),
        );
    }

    fn top_stmt(&mut self, env: &mut Vec<Ty>, depth: u32) -> FStmt {
        let has_local = !env.is_empty();
        let has_numeric = env.iter().any(|t| t.is_numeric());
        let mut menu: Vec<u8> = vec![0];
        if has_local {
            menu.push(1);
            menu.push(2);
        }
        if has_numeric {
            menu.push(3);
        }
        menu.push(4);
        menu.push(4);
        if depth < MAX_IF_DEPTH {
            menu.push(5);
        }
        match *self.rng.pick(&menu.clone()) {
            0 => self.gen_decl(env),
            1 => self.gen_assign(env),
            2 => self.gen_compound(env),
            3 => self.gen_incdec(env),
            4 => self.gen_println(env),
            _ => self.gen_if(env, depth),
        }
    }

    fn gen_decl(&mut self, env: &mut Vec<Ty>) -> FStmt {
        let ty = *self
            .rng
            .pick(&[Int, Long, Float, Double, Boolean, Char, Byte, Short]);
        let mut budget = self.fresh_budget();
        let mode = if ty == Boolean {
            BoolMode::Branch
        } else {
            BoolMode::Value
        };
        let init = if let Some(value) = self.implicit_narrowing_expr(ty) {
            value
        } else {
            let source = self.assignment_source(ty);
            self.expr(env, source, mode, &mut budget)
        };
        let local = env.len();
        env.push(ty);
        FStmt::Decl {
            ty,
            local,
            init: Some(init),
        }
    }

    fn gen_assign(&mut self, env: &[Ty]) -> FStmt {
        let local = self.rng.below(env.len());
        let ty = env[local];
        let mut budget = self.fresh_budget();
        let mode = if ty == Boolean {
            BoolMode::Branch
        } else {
            BoolMode::Value
        };
        let value = if let Some(value) = self.implicit_narrowing_expr(ty) {
            value
        } else {
            let source = self.assignment_source(ty);
            self.expr(env, source, mode, &mut budget)
        };
        FStmt::Assign { local, value }
    }

    fn gen_compound(&mut self, env: &[Ty]) -> FStmt {
        let local = self.rng.below(env.len());
        let ty = env[local];
        let mut budget = self.fresh_budget();
        let (op, value) = if ty == Boolean {
            let op = *self.rng.pick(&[BinOp::BAnd, BinOp::BOr, BinOp::BXor]);
            (op, self.expr(env, Boolean, BoolMode::Value, &mut budget))
        } else if ty == Float || ty == Double {
            let op = *self
                .rng
                .pick(&[BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div, BinOp::Rem]);
            let rhs = *self.rng.pick(&[Int, Long, Float, Double]);
            (op, self.expr(env, rhs, BoolMode::Value, &mut budget))
        } else {
            let op = *self.rng.pick(&[
                BinOp::Add,
                BinOp::Sub,
                BinOp::Mul,
                BinOp::Div,
                BinOp::Rem,
                BinOp::BAnd,
                BinOp::BOr,
                BinOp::BXor,
                BinOp::Shl,
                BinOp::Shr,
                BinOp::Ushr,
            ]);
            let integral_rhs =
                op.is_shift() || matches!(op, BinOp::BAnd | BinOp::BOr | BinOp::BXor);
            let rhs = if integral_rhs {
                *self.rng.pick(&INTEGRAL)
            } else {
                *self.rng.pick(&NUMERIC)
            };
            (op, self.expr(env, rhs, BoolMode::Value, &mut budget))
        };
        FStmt::Compound { local, op, value }
    }

    fn gen_incdec(&mut self, env: &[Ty]) -> FStmt {
        let idx = self.local_of(env, |t| t.is_numeric()).unwrap();
        FStmt::IncDec {
            local: idx,
            prefix: self.rng.boolean(),
            inc: self.rng.boolean(),
        }
    }

    fn gen_println(&mut self, env: &[Ty]) -> FStmt {
        let mut budget = self.fresh_budget();
        let arg = match self.rng.below(4) {
            0 => {
                let &(token, decoded) = self.rng.pick(&STRINGS);
                PrintArg::Str(StringPrintArg::spelled(token, decoded, self.rng.below(4)))
            }
            1 => PrintArg::Expr(self.expr(env, Boolean, BoolMode::Value, &mut budget)),
            _ => {
                let ty = *self.rng.pick(&[Int, Long, Float, Double, Char]);
                PrintArg::Expr(self.expr(env, ty, BoolMode::Value, &mut budget))
            }
        };
        FStmt::Println(arg)
    }

    fn gen_if(&mut self, env: &[Ty], depth: u32) -> FStmt {
        let mut budget = self.fresh_budget();
        let cond = self.expr(env, Boolean, BoolMode::Branch, &mut budget);
        let then_arm = self.branch_arm(env, depth + 1, "then");
        let can_chain = depth + 1 < MAX_IF_DEPTH;
        let else_arm = match self.rng.below(if can_chain { 5 } else { 4 }) {
            0 | 1 => None,
            2 if can_chain => Some(IfArm::unbraced(self.gen_if(env, depth + 1))),
            _ => Some(self.branch_arm(env, depth + 1, "else")),
        };
        FStmt::If(IfStmt::new(cond, then_arm, else_arm))
    }

    fn branch_arm(&mut self, env: &[Ty], depth: u32, marker: &str) -> IfArm {
        match self.rng.below(8) {
            0 => IfArm::block(Vec::new()),
            1 | 2 => IfArm::unbraced(self.non_decl_branch_stmt(env)),
            _ => {
                let mut body = self.branch_body(env, depth);
                body.insert(0, FStmt::Println(PrintArg::string(marker)));
                IfArm::block(body)
            }
        }
    }

    fn non_decl_branch_stmt(&mut self, env: &[Ty]) -> FStmt {
        let has_local = !env.is_empty();
        let has_numeric = env.iter().any(|ty| ty.is_numeric());
        let mut menu = vec![4, 4];
        if has_local {
            menu.extend([1, 2]);
        }
        if has_numeric {
            menu.push(3);
        }
        match *self.rng.pick(&menu) {
            1 => self.gen_assign(env),
            2 => self.gen_compound(env),
            3 => self.gen_incdec(env),
            _ => self.gen_println(env),
        }
    }

    fn branch_body(&mut self, env: &[Ty], depth: u32) -> Vec<FStmt> {
        debug_assert!(!CAPS.decls_in_branches);
        let n = 1 + self.rng.below(branch_width(depth));
        let mut out = Vec::new();
        for _ in 0..n {
            let has_local = !env.is_empty();
            let has_numeric = env.iter().any(|t| t.is_numeric());
            let mut menu: Vec<u8> = vec![4, 4];
            if has_local {
                menu.push(1);
                menu.push(2);
            }
            if has_numeric {
                menu.push(3);
            }
            if depth < MAX_IF_DEPTH {
                menu.push(5);
            }
            let choice = *self.rng.pick(&menu.clone());
            let stmt = match choice {
                1 => self.gen_assign(env),
                2 => self.gen_compound(env),
                3 => self.gen_incdec(env),
                5 => self.gen_if(env, depth),
                _ => self.gen_println(env),
            };
            Self::push_observed(&mut out, stmt, env);
        }
        out
    }

    fn definite_condition(&mut self, env: &[Ty], verdict: bool) -> FExpr {
        match self.rng.below(6) {
            0 => FExpr::Lit(Val::Bool(verdict)),
            1 => FExpr::Not(Box::new(FExpr::Lit(Val::Bool(!verdict)))),
            2 => FExpr::Paren(Box::new(FExpr::Lit(Val::Bool(verdict)))),
            3 => FExpr::Cast(Boolean, Box::new(FExpr::Lit(Val::Bool(verdict)))),
            4 => {
                let (left, right) = if verdict { (1, 2) } else { (2, 1) };
                FExpr::Cmp(
                    CmpOp::Lt,
                    Box::new(FExpr::Lit(Val::I(left))),
                    Box::new(FExpr::Lit(Val::I(right))),
                )
            }
            _ => {
                let left = self
                    .local_of(env, |ty| ty == Boolean)
                    .map(|local| FExpr::Local(local, Boolean))
                    .unwrap_or(FExpr::Lit(Val::Bool(self.rng.boolean())));
                if verdict {
                    FExpr::Logic(
                        LogOp::Or,
                        Box::new(left),
                        Box::new(FExpr::Lit(Val::Bool(true))),
                    )
                } else {
                    FExpr::Logic(
                        LogOp::And,
                        Box::new(left),
                        Box::new(FExpr::Lit(Val::Bool(false))),
                    )
                }
            }
        }
    }

    fn gen_definite_assignment_path(&mut self, env: &mut Vec<Ty>, out: &mut Vec<FStmt>) {
        match self.rng.below(3) {
            0 => {
                let ty = *self
                    .rng
                    .pick(&[Int, Long, Float, Double, Boolean, Char, Byte, Short]);
                let local = env.len();
                let prior_env = env.clone();
                env.push(ty);
                out.push(FStmt::Decl {
                    ty,
                    local,
                    init: None,
                });

                let verdict = self.rng.boolean();
                let cond = self.definite_condition(&prior_env, verdict);
                let mut budget = self.fresh_budget();
                let mode = if ty == Boolean {
                    BoolMode::Branch
                } else {
                    BoolMode::Value
                };
                let assign = FStmt::Assign {
                    local,
                    value: self.expr(&prior_env, ty, mode, &mut budget),
                };
                let dead_read = FStmt::Println(PrintArg::Expr(FExpr::Local(local, ty)));
                let (then_b, else_b) = if verdict {
                    (vec![assign], Some(vec![dead_read]))
                } else {
                    (vec![dead_read], Some(vec![assign]))
                };
                Self::push_observed(out, FStmt::braced_if(cond, then_b, else_b), env);
            }
            1 => {
                let local = env.len();
                let prior_env = env.clone();
                env.push(Boolean);
                out.push(FStmt::Decl {
                    ty: Boolean,
                    local,
                    init: None,
                });

                let verdict = self.rng.boolean();
                let runtime = self
                    .local_of(&prior_env, |ty| ty == Boolean)
                    .map(|runtime| FExpr::Local(runtime, Boolean))
                    .unwrap_or(FExpr::Lit(Val::Bool(self.rng.boolean())));
                let deciding = if verdict {
                    FExpr::Logic(
                        LogOp::Or,
                        Box::new(runtime),
                        Box::new(FExpr::Lit(Val::Bool(true))),
                    )
                } else {
                    FExpr::Logic(
                        LogOp::And,
                        Box::new(runtime),
                        Box::new(FExpr::Lit(Val::Bool(false))),
                    )
                };
                let deciding = match self.rng.below(3) {
                    0 => deciding,
                    1 => FExpr::Paren(Box::new(deciding)),
                    _ => FExpr::Cast(Boolean, Box::new(deciding)),
                };
                let cond = if verdict {
                    FExpr::Logic(
                        LogOp::Or,
                        Box::new(deciding),
                        Box::new(FExpr::Local(local, Boolean)),
                    )
                } else {
                    FExpr::Logic(
                        LogOp::And,
                        Box::new(deciding),
                        Box::new(FExpr::Local(local, Boolean)),
                    )
                };
                out.push(FStmt::braced_if(
                    cond,
                    vec![FStmt::Println(PrintArg::string("then"))],
                    Some(vec![FStmt::Println(PrintArg::string("else"))]),
                ));
                Self::push_observed(
                    out,
                    FStmt::Assign {
                        local,
                        value: FExpr::Lit(Val::Bool(self.rng.boolean())),
                    },
                    env,
                );
            }
            _ => self.gen_runtime_both_arm_assignment(env, out),
        }
    }

    fn gen_runtime_both_arm_assignment(&mut self, env: &mut Vec<Ty>, out: &mut Vec<FStmt>) {
        let prior_env = env.clone();
        debug_assert!(!prior_env.is_empty());
        let ty = *self
            .rng
            .pick(&[Int, Long, Float, Double, Boolean, Char, Byte, Short]);
        let local = env.len();
        env.push(ty);
        out.push(FStmt::Decl {
            ty,
            local,
            init: None,
        });

        // A later initialized local makes the unassigned slot an interior Top in
        // branch frames rather than a removable trailing Top.
        let trailing_ty = *self
            .rng
            .pick(&[Int, Long, Float, Double, Boolean, Char, Byte, Short]);
        let trailing = env.len();
        let mut trailing_budget = self.fresh_budget();
        let trailing_mode = if trailing_ty == Boolean {
            BoolMode::Branch
        } else {
            BoolMode::Value
        };
        let trailing_value =
            self.expr(&prior_env, trailing_ty, trailing_mode, &mut trailing_budget);
        env.push(trailing_ty);
        out.push(FStmt::Decl {
            ty: trailing_ty,
            local: trailing,
            init: Some(trailing_value),
        });

        let cond = self.runtime_condition(&prior_env);
        let assignment = |generator: &mut Gen| {
            let mut budget = generator.fresh_budget();
            let mode = if ty == Boolean {
                BoolMode::Branch
            } else {
                BoolMode::Value
            };
            FStmt::Assign {
                local,
                value: generator.expr(&prior_env, ty, mode, &mut budget),
            }
        };
        let then_assignment = assignment(self);
        let else_assignment = assignment(self);
        out.push(FStmt::braced_if(
            cond,
            vec![then_assignment],
            Some(vec![else_assignment]),
        ));
        out.push(FStmt::Println(PrintArg::Expr(FExpr::Local(local, ty))));
        out.push(FStmt::Println(PrintArg::Expr(FExpr::Local(
            trailing,
            trailing_ty,
        ))));
    }

    fn runtime_condition(&mut self, env: &[Ty]) -> FExpr {
        if let Some(local) = self.local_of(env, |ty| ty == Boolean) {
            return FExpr::Local(local, Boolean);
        }
        let local = self
            .local_of(env, Ty::is_numeric)
            .expect("regular profiles begin with assigned locals");
        FExpr::Cmp(
            if self.rng.boolean() {
                CmpOp::Eq
            } else {
                CmpOp::Ne
            },
            Box::new(FExpr::Local(local, env[local])),
            Box::new(FExpr::Local(local, env[local])),
        )
    }

    fn method_profile(&mut self) -> RandomMethodProfile {
        match self.rng.below(16) {
            0 => RandomMethodProfile::Empty,
            1..=3 => RandomMethodProfile::Tiny,
            _ => RandomMethodProfile::Regular,
        }
    }

    fn source_layout(&mut self) -> SourceLayout {
        SourceLayout {
            line_ending: *self
                .rng
                .pick(&[LineEnding::Lf, LineEnding::Cr, LineEnding::CrLf]),
            indentation: *self.rng.pick(&[
                Indentation::FourSpaces,
                Indentation::TwoSpaces,
                Indentation::Tabs,
            ]),
            brace_placement: *self
                .rng
                .pick(&[BracePlacement::SameLine, BracePlacement::NextLine]),
            statement_leading_trivia: *self.rng.pick(&[
                StatementLeadingTrivia::None,
                StatementLeadingTrivia::Space,
                StatementLeadingTrivia::BlockComment,
                StatementLeadingTrivia::LineComment,
            ]),
            token_separator: *self
                .rng
                .pick(&[TokenSeparator::Space, TokenSeparator::BlockComment]),
            multiline_assignment: *self.rng.pick(&[
                MultilineAssignment::SingleLine,
                MultilineAssignment::ValueOnNextLine,
            ]),
            statements_per_line: *self.rng.pick(&[
                StatementsPerLine::One,
                StatementsPerLine::Two,
                StatementsPerLine::Four,
            ]),
            special: SpecialLayout::Ordinary,
        }
    }

    fn random_ident(&mut self, n: u64) -> Ident {
        let token = match self.rng.below(5) {
            0 => format!("Fuzz{n:07}"),
            1 => format!("Fuzz_{n:07}"),
            2 => format!("Fuzz${n:07}"),
            3 => format!("_Fuzz{n:07}$"),
            _ => format!("$Fuzz_{n:07}"),
        };
        Ident::from_class_token(token)
    }

    fn random_parameter_name(&mut self) -> JavaIdent {
        JavaIdent::new(
            *self
                .rng
                .pick(&["args", "argv$", "_input2", "p2_", "$values"]),
        )
    }

    fn random_local_prefix(&mut self) -> JavaIdent {
        JavaIdent::new(*self.rng.pick(&["v", "_local$", "item_", "$slot", "n2_"]))
    }

    pub(crate) fn gen_random_prog(&mut self, n: u64) -> Prog {
        let mut case = self.case();
        case.gen_random_or_boundary_local(n)
    }

    pub(crate) fn gen_ordinary_prog(&mut self, n: u64) -> Prog {
        let mut case = self.case();
        case.gen_ordinary_prog_local(n, None)
    }

    pub(super) fn gen_ordinary_prog_local(
        &mut self,
        n: u64,
        forced_profile: Option<RandomMethodProfile>,
    ) -> Prog {
        let mut env: Vec<Ty> = Vec::new();
        // More top-level statements mean more live locals, which is what makes a
        // later branch merge a wide verifier-frame decision rather than a one- or
        // two-slot one.
        let profile = forced_profile.unwrap_or_else(|| self.method_profile());
        let nstmt = match profile {
            RandomMethodProfile::Empty => 0,
            RandomMethodProfile::Tiny => 1 + self.rng.below(4),
            RandomMethodProfile::Regular => 8 + self.rng.below(23),
        };
        let mut body = Vec::with_capacity(nstmt);
        for i in 0..nstmt {
            let stmt = if i < 2 {
                self.gen_decl(&mut env)
            } else if profile == RandomMethodProfile::Tiny {
                self.non_decl_branch_stmt(&env)
            } else {
                self.top_stmt(&mut env, 0)
            };
            Self::push_observed(&mut body, stmt, &env);
        }
        if profile == RandomMethodProfile::Regular
            && CAPS.definite_assignment_paths
            && self.rng.ratio(1, 3)
        {
            self.gen_definite_assignment_path(&mut env, &mut body);
        }
        let mut prog = Prog::new(self.random_ident(n), CaseKind::Random, env, body);
        prog.random_profile = Some(profile);
        prog.parameter_name = self.random_parameter_name();
        prog.local_prefix = self.random_local_prefix();
        prog.layout = self.source_layout();
        prog
    }

    pub(crate) fn gen_prog(&mut self, n: u64) -> Prog {
        let random = self.gen_random_prog(n);
        super::scheduled(n).unwrap_or(random)
    }

    #[cfg(test)]
    fn gen_profile(&mut self, n: u64, profile: RandomMethodProfile) -> Prog {
        let mut case = self.case();
        case.gen_ordinary_prog_local(n, Some(profile))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::Rng;
    use super::*;

    /// Deepest `if` nesting and total statement count in one body.
    fn shape(stmts: &[FStmt], depth: u32) -> (u32, usize) {
        let mut deepest = depth;
        let mut total = 0;
        for stmt in stmts {
            total += 1;
            if let FStmt::If(if_stmt) = stmt {
                for arm in [Some(if_stmt.then_arm()), if_stmt.else_arm()]
                    .into_iter()
                    .flatten()
                {
                    let (arm_depth, arm_total) = shape(arm.statements(), depth + 1);
                    deepest = deepest.max(arm_depth);
                    total += arm_total;
                }
            }
        }
        (deepest, total)
    }

    /// The generator's own size contract. The assembler enforces the JVM's
    /// 65,535-byte `Code` limit with a panic rather than a diagnostic, so an
    /// unbounded generator would manufacture that panic instead of finding
    /// divergences. Raising `MAX_IF_DEPTH` without a matching `branch_width` taper
    /// is exactly the change this test exists to reject; the lower bounds separately
    /// catch a taper that silences the generator's depth entirely.
    #[test]
    fn random_bodies_stay_inside_the_generator_size_contract() {
        let mut generator = Gen {
            rng: Rng::new(0xC0FF_EE12_3456_789A),
        };
        let mut deepest = 0;
        let mut largest = 0;
        for index in 7..600 {
            let prog = generator.gen_profile(index, RandomMethodProfile::Regular);
            let (depth, total) = shape(&prog.body, 0);
            assert!(
                depth <= MAX_IF_DEPTH,
                "program {index} nested {depth} deep, past MAX_IF_DEPTH {MAX_IF_DEPTH}"
            );
            assert!(
                total <= 4000,
                "program {index} produced {total} statements; the taper stopped bounding size"
            );
            deepest = deepest.max(depth);
            largest = largest.max(total);
        }
        assert_eq!(
            deepest, MAX_IF_DEPTH,
            "the sample never reached MAX_IF_DEPTH; nesting coverage regressed"
        );
        assert!(
            largest >= 80,
            "largest sampled body was only {largest} statements; size coverage regressed"
        );
    }

    #[test]
    fn method_profiles_cover_empty_tiny_and_substantial_regular_bodies() {
        let mut generator = Gen {
            rng: Rng::new(0x4528_21E6_38D0_1377),
        };
        let empty = generator.gen_profile(1000, RandomMethodProfile::Empty);
        assert!(empty.body.is_empty());

        for index in 1001..1100 {
            let tiny = generator.gen_profile(index, RandomMethodProfile::Tiny);
            assert!(!tiny.body.is_empty());
            assert!(shape(&tiny.body, 0).1 <= 8);
        }

        let mut regular_largest = 0;
        let mut regular_deepest = 0;
        for index in 1100..1500 {
            let regular = generator.gen_profile(index, RandomMethodProfile::Regular);
            let (depth, total) = shape(&regular.body, 0);
            regular_largest = regular_largest.max(total);
            regular_deepest = regular_deepest.max(depth);
        }
        assert!(regular_largest >= 80);
        assert_eq!(regular_deepest, MAX_IF_DEPTH);
    }

    #[test]
    fn ordinary_layout_and_safe_name_axes_all_occur() {
        let mut generator = Gen {
            rng: Rng::new(0xBE54_66CF_34E9_0C6C),
        };
        let mut line_endings = HashSet::new();
        let mut indentations = HashSet::new();
        let mut braces = HashSet::new();
        let mut trivia = HashSet::new();
        let mut separators = HashSet::new();
        let mut multiline = HashSet::new();
        let mut packing = HashSet::new();
        let mut classes = HashSet::new();
        let mut parameters = HashSet::new();
        let mut prefixes = HashSet::new();

        for index in 2000..3000 {
            let prog = generator.gen_ordinary_prog(index);
            assert_eq!(prog.name.java_file, format!("{}.java", prog.name.class));
            assert_eq!(prog.name.source_arg, prog.name.java_file);
            assert!(classes.insert(prog.name.class.clone()));
            assert!(!matches!(prog.name.class.as_str(), "String" | "System"));
            assert!(!matches!(prog.parameter_name.token(), "String" | "System"));
            assert!(!matches!(prog.local_prefix.token(), "String" | "System"));
            line_endings.insert(prog.layout.line_ending);
            indentations.insert(prog.layout.indentation);
            braces.insert(prog.layout.brace_placement);
            trivia.insert(prog.layout.statement_leading_trivia);
            separators.insert(prog.layout.token_separator);
            multiline.insert(prog.layout.multiline_assignment);
            packing.insert(prog.layout.statements_per_line);
            parameters.insert(prog.parameter_name.token().to_string());
            prefixes.insert(prog.local_prefix.token().to_string());
        }

        assert_eq!(line_endings.len(), 3);
        assert_eq!(indentations.len(), 3);
        assert_eq!(braces.len(), 2);
        assert_eq!(trivia.len(), 4);
        assert_eq!(separators.len(), 2);
        assert_eq!(multiline.len(), 2);
        assert_eq!(packing.len(), 3);
        assert_eq!(parameters.len(), 5);
        assert_eq!(prefixes.len(), 5);
    }

    #[derive(Default)]
    struct IfShapes {
        empty: bool,
        unbraced: bool,
        else_if: bool,
    }

    fn inspect_if_shapes(stmts: &[FStmt], shapes: &mut IfShapes) {
        for stmt in stmts {
            let FStmt::If(if_stmt) = stmt else {
                continue;
            };
            for arm in [Some(if_stmt.then_arm()), if_stmt.else_arm()]
                .into_iter()
                .flatten()
            {
                if let Some(body) = arm.block_body() {
                    shapes.empty |= body.is_empty();
                    inspect_if_shapes(body, shapes);
                } else if let Some(stmt) = arm.unbraced_stmt() {
                    shapes.unbraced = true;
                    if matches!(stmt, FStmt::If(_)) {
                        shapes.else_if = true;
                    }
                    inspect_if_shapes(std::slice::from_ref(stmt), shapes);
                }
            }
        }
    }

    #[test]
    fn random_if_generation_reaches_all_safe_arm_shapes() {
        let mut generator = Gen {
            rng: Rng::new(0xC0AC_29B7_C97C_50DD),
        };
        let mut shapes = IfShapes::default();
        for index in 3000..3800 {
            let prog = generator.gen_profile(index, RandomMethodProfile::Regular);
            let (depth, _) = shape(&prog.body, 0);
            assert!(depth <= MAX_IF_DEPTH);
            inspect_if_shapes(&prog.body, &mut shapes);
        }
        assert!(shapes.empty);
        assert!(shapes.unbraced);
        assert!(shapes.else_if);
    }

    #[test]
    fn random_string_tokens_match_decoded_values_and_cover_all_families() {
        let mut generator = Gen {
            rng: Rng::new(0x3F84_D5B5_B547_0917),
        };
        let mut seen = [false; 7];
        let mut parens = [false; 4];
        for _ in 0..8192 {
            let FStmt::Println(PrintArg::Str(string)) = generator.gen_println(&[]) else {
                continue;
            };
            let token = string.literal.token();
            let decoded = string.literal.decoded();
            assert!(
                STRINGS
                    .iter()
                    .any(|&(candidate, value)| candidate == token && value == decoded)
            );
            parens[string.parens] = true;
            seen[0] |= token.contains("\\t") || token.contains("\\n") || token.contains("\\s");
            seen[1] |= token.contains("\\141") || token.contains("\\377");
            seen[2] |= token.contains("\\uu");
            seen[3] |= decoded.contains('\0');
            seen[4] |= decoded.chars().any(|ch| ch as u32 > 0x7f);
            seen[5] |= decoded.contains('"');
            seen[6] |= decoded.contains('\\');
        }
        assert_eq!(seen, [true; 7]);
        assert_eq!(parens, [true; 4]);
    }

    fn assert_expr_uses_prior_env(expr: &FExpr, prior_len: usize) {
        match expr.kind() {
            FExprKind::Local(local, _) => assert!(*local < prior_len),
            FExprKind::Neg(inner)
            | FExprKind::BitNot(inner)
            | FExprKind::Not(inner)
            | FExprKind::Paren(inner)
            | FExprKind::Cast(_, inner) => assert_expr_uses_prior_env(inner, prior_len),
            FExprKind::Bin(_, left, right)
            | FExprKind::Cmp(_, left, right)
            | FExprKind::Logic(_, left, right) => {
                assert_expr_uses_prior_env(left, prior_len);
                assert_expr_uses_prior_env(right, prior_len);
            }
            FExprKind::Lit(_) => {}
        }
    }

    #[test]
    fn runtime_both_arm_da_keeps_an_interior_top_for_category_widths() {
        let mut generator = Gen {
            rng: Rng::new(0x9216_D5D9_8979_FB1B),
        };
        let prior = vec![Int, Long, Float, Double, Boolean, Char, Byte, Short];
        let mut category_1 = false;
        let mut category_2 = false;
        let mut target_types = HashSet::new();
        for _ in 0..1024 {
            let mut env = prior.clone();
            let mut body = Vec::new();
            generator.gen_runtime_both_arm_assignment(&mut env, &mut body);
            let FStmt::Decl {
                ty,
                local,
                init: None,
            } = &body[0]
            else {
                panic!("runtime DA lost its uninitialized target");
            };
            assert_eq!(*local, prior.len());
            target_types.insert(*ty);
            category_2 |= matches!(*ty, Long | Double);
            category_1 |= !matches!(*ty, Long | Double);
            assert!(
                matches!(body[1], FStmt::Decl { local, init: Some(_), .. } if local == prior.len() + 1)
            );
            let FStmt::If(if_stmt) = &body[2] else {
                panic!("runtime DA lost its branch");
            };
            assert_expr_uses_prior_env(if_stmt.cond(), prior.len());
            for arm in [if_stmt.then_arm(), if_stmt.else_arm().unwrap()] {
                let [
                    FStmt::Assign {
                        local: assigned,
                        value,
                    },
                ] = arm.statements()
                else {
                    panic!("runtime DA arm stopped assigning exactly once");
                };
                assert_eq!(*assigned, *local);
                assert_expr_uses_prior_env(value, prior.len());
            }
        }
        assert_eq!(target_types.len(), 8);
        assert!(category_1 && category_2);
    }
}
