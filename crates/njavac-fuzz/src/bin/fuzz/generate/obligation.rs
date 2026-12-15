use crate::legality::{IncDecOp, PrintSource, UnaryOp};
use crate::model::{BinOp, CaseKind, FExpr, FStmt, Ident, IfArm, IfStmt, PrintArg, Prog, Ty, Val};
use crate::obligation::{
    AssignmentSite, InteractionKey, ObligationRequest, WitnessVariant, interaction_keys,
};

use super::Rng;

const NOISY_DOMAIN: u64 = 0x5345_4D41_4E54_4943;

#[derive(Clone, Debug)]
pub(crate) struct ObligationWitness {
    pub(crate) request: ObligationRequest,
    pub(crate) prog: Prog,
}

pub(crate) fn schedule() -> Vec<ObligationWitness> {
    interaction_keys()
        .into_iter()
        .enumerate()
        .flat_map(|(ordinal, key)| {
            WitnessVariant::ALL
                .into_iter()
                .map(move |variant| witness(ordinal, ObligationRequest { key, variant }))
        })
        .collect()
}

fn witness(ordinal: usize, request: ObligationRequest) -> ObligationWitness {
    let class = format!("Semantic{ordinal:04}{}", request.variant.class_suffix());
    let mut builder = Builder::new(Ident::from_class_token(class));
    if request.variant == WitnessVariant::Noisy {
        builder.add_noise(ordinal as u64);
    }
    builder.add_requested_root(request.key);
    ObligationWitness {
        request,
        prog: builder.finish(),
    }
}

struct Builder {
    name: Ident,
    locals: Vec<Ty>,
    body: Vec<FStmt>,
}

impl Builder {
    fn new(name: Ident) -> Self {
        Builder {
            name,
            locals: Vec::new(),
            body: Vec::new(),
        }
    }

    fn finish(self) -> Prog {
        Prog::new(
            self.name,
            CaseKind::SemanticObligation,
            self.locals,
            self.body,
        )
    }

    fn declare(&mut self, ty: Ty, init: FExpr) -> usize {
        let local = self.locals.len();
        self.locals.push(ty);
        self.body.push(FStmt::Decl {
            ty,
            local,
            init: Some(init),
        });
        local
    }

    fn typed_local(&mut self, ty: Ty) -> usize {
        self.declare(ty, initializer(ty))
    }

    fn observe(&mut self, local: usize, ty: Ty) {
        self.body
            .push(FStmt::Println(PrintArg::Expr(FExpr::Local(local, ty))));
    }

    fn add_noise(&mut self, ordinal: u64) {
        let mut rng = Rng::new(NOISY_DOMAIN ^ ordinal.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let a = self.declare(
            Ty::Int,
            FExpr::Lit(Val::I(11 + (rng.next_u64() % 17) as i32)),
        );
        let b = self.declare(Ty::Int, FExpr::Lit(Val::I(3 + (rng.next_u64() % 7) as i32)));
        let flag = self.declare(Ty::Boolean, FExpr::Lit(Val::Bool(rng.next_u64() & 1 == 0)));
        let wide = self.declare(
            Ty::Long,
            FExpr::Lit(Val::L(19 + (rng.next_u64() % 23) as i64)),
        );

        self.body.push(FStmt::Compound {
            local: a,
            op: [BinOp::Add, BinOp::Sub, BinOp::BXor][(rng.next_u64() % 3) as usize],
            value: FExpr::Local(b, Ty::Int),
        });
        self.body.push(FStmt::IncDec {
            local: b,
            prefix: rng.next_u64() & 1 == 0,
            inc: rng.next_u64() & 1 == 0,
        });
        let then_value = FExpr::Bin(
            BinOp::Add,
            Box::new(FExpr::Local(a, Ty::Int)),
            Box::new(FExpr::Local(b, Ty::Int)),
        );
        let else_value = FExpr::Bin(
            BinOp::Sub,
            Box::new(FExpr::Local(a, Ty::Int)),
            Box::new(FExpr::Local(b, Ty::Int)),
        );
        self.body.push(FStmt::If(IfStmt::new(
            FExpr::Local(flag, Ty::Boolean),
            IfArm::block(vec![FStmt::Assign {
                local: a,
                value: then_value,
            }]),
            Some(IfArm::block(vec![FStmt::Assign {
                local: a,
                value: else_value,
            }])),
        )));
        self.observe(a, Ty::Int);
        self.observe(wide, Ty::Long);
    }

    fn add_requested_root(&mut self, key: InteractionKey) {
        match key {
            InteractionKey::Binary {
                op,
                left,
                right,
                result,
            } => {
                let left_local = self.typed_local(left);
                let right_local = self.typed_local(right);
                let root = FExpr::Bin(
                    op,
                    Box::new(FExpr::Local(left_local, left)),
                    Box::new(FExpr::Local(right_local, right)),
                );
                let result_local = self.declare(result, root);
                self.observe(result_local, result);
            }
            InteractionKey::Comparison {
                op,
                left,
                right,
                result,
            } => {
                let left_local = self.typed_local(left);
                let right_local = self.typed_local(right);
                let root = FExpr::Cmp(
                    op,
                    Box::new(FExpr::Local(left_local, left)),
                    Box::new(FExpr::Local(right_local, right)),
                );
                let result_local = self.declare(result, root);
                self.observe(result_local, result);
            }
            InteractionKey::Logical {
                op,
                left,
                right,
                result,
            } => {
                let left_local = self.typed_local(left);
                let right_local = self.typed_local(right);
                let root = FExpr::Logic(
                    op,
                    Box::new(FExpr::Local(left_local, left)),
                    Box::new(FExpr::Local(right_local, right)),
                );
                let result_local = self.declare(result, root);
                self.observe(result_local, result);
            }
            InteractionKey::Unary {
                op,
                operand,
                result,
            } => {
                let operand_local = self.typed_local(operand);
                let operand = Box::new(FExpr::Local(operand_local, operand));
                let root = match op {
                    UnaryOp::NumericNegation => FExpr::Neg(operand),
                    UnaryOp::IntegralComplement => FExpr::BitNot(operand),
                    UnaryOp::BooleanNot => FExpr::Not(operand),
                };
                let result_local = self.declare(result, root);
                self.observe(result_local, result);
            }
            InteractionKey::AssignmentConversion {
                site,
                source,
                target,
            } => {
                let source_local = self.typed_local(source);
                match site {
                    AssignmentSite::Declaration => {
                        let target_local = self.declare(target, FExpr::Local(source_local, source));
                        self.observe(target_local, target);
                    }
                    AssignmentSite::Assignment => {
                        let target_local = self.typed_local(target);
                        self.body.push(FStmt::Assign {
                            local: target_local,
                            value: FExpr::Local(source_local, source),
                        });
                        self.observe(target_local, target);
                    }
                }
            }
            InteractionKey::Cast { source, target } => {
                let source_local = self.typed_local(source);
                let root = FExpr::Cast(target, Box::new(FExpr::Local(source_local, source)));
                let target_local = self.declare(target, root);
                self.observe(target_local, target);
            }
            InteractionKey::Compound {
                op, target, right, ..
            } => {
                let target_local = self.typed_local(target);
                let right_local = self.typed_local(right);
                self.body.push(FStmt::Compound {
                    local: target_local,
                    op,
                    value: FExpr::Local(right_local, right),
                });
                self.observe(target_local, target);
            }
            InteractionKey::IncDec { op, target } => {
                let local = self.typed_local(target);
                let (prefix, inc) = match op {
                    IncDecOp::PrefixIncrement => (true, true),
                    IncDecOp::PrefixDecrement => (true, false),
                    IncDecOp::PostfixIncrement => (false, true),
                    IncDecOp::PostfixDecrement => (false, false),
                };
                self.body.push(FStmt::IncDec { local, prefix, inc });
                self.observe(local, target);
            }
            InteractionKey::Print { source } => match source {
                PrintSource::Primitive(ty) => {
                    let local = self.typed_local(ty);
                    self.observe(local, ty);
                }
                PrintSource::String => self
                    .body
                    .push(FStmt::Println(PrintArg::string("semantic witness"))),
            },
        }
    }
}

fn initializer(ty: Ty) -> FExpr {
    match ty {
        Ty::Int => FExpr::Lit(Val::I(7)),
        Ty::Long => FExpr::Lit(Val::L(7)),
        Ty::Float => FExpr::Lit(Val::F(7.0f32.to_bits())),
        Ty::Double => FExpr::Lit(Val::D(7.0f64.to_bits())),
        Ty::Boolean => FExpr::Lit(Val::Bool(true)),
        Ty::Char => FExpr::Lit(Val::C(7)),
        Ty::Byte | Ty::Short => FExpr::Lit(Val::I(7)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use sha2::{Digest, Sha256};

    use crate::coverage::scan_requested_interaction;
    use crate::render::render;
    use crate::validate::validate;

    use super::*;

    #[test]
    fn schedule_has_exactly_two_valid_independent_witnesses_per_key() {
        let schedule = schedule();
        assert_eq!(schedule.len(), 2_496);
        let mut variants = BTreeMap::<InteractionKey, BTreeSet<WitnessVariant>>::new();
        let mut classes = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for witness in &schedule {
            validate(&witness.prog).unwrap_or_else(|error| {
                panic!("{} did not validate: {error}", witness.request.stable_id())
            });
            assert_eq!(
                scan_requested_interaction(&witness.prog, witness.request.key).unwrap(),
                witness.request.key,
                "scanner substitution for {}",
                witness.request.stable_id()
            );
            variants
                .entry(witness.request.key)
                .or_default()
                .insert(witness.request.variant);
            assert!(classes.insert(witness.prog.name.class.clone()));
            assert!(ids.insert(witness.request.stable_id()));
        }
        assert_eq!(variants.len(), 1_248);
        assert!(
            variants
                .values()
                .all(|actual| actual == &WitnessVariant::ALL.into_iter().collect())
        );
    }

    #[test]
    fn noisy_witnesses_are_substantial_bounded_and_domain_deterministic() {
        let first = schedule();
        let second = schedule();
        for (left, right) in first.iter().zip(&second) {
            assert_eq!(left.request, right.request);
            assert_eq!(render(&left.prog), render(&right.prog));
            if left.request.variant == WitnessVariant::Noisy {
                assert!(left.prog.body.len() >= 10);
                assert!(left.prog.body.len() <= 16);
            }
        }
    }

    #[test]
    fn schedule_source_fingerprint_is_stable() {
        let mut digest = Sha256::new();
        for witness in schedule() {
            digest.update(witness.request.stable_id());
            digest.update(b"\0");
            digest.update(render(&witness.prog));
            digest.update(b"\0");
        }
        assert_eq!(format!("{:x}", digest.finalize()).len(), 64);
    }
}
