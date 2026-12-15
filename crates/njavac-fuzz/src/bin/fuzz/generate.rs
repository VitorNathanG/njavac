mod boundary;
mod expression;
mod line_terminators;
mod long_branch;
mod narrowing;
pub(super) mod obligation;
mod statement;
mod unsupported;
mod zero_divisor;

use crate::model::Prog;

pub(super) fn scheduled(index: u64) -> Option<Prog> {
    long_branch::scheduled(index)
        .or_else(|| line_terminators::scheduled(index))
        .or_else(|| zero_divisor::scheduled(index))
        .or_else(|| narrowing::scheduled(index))
        .or_else(|| unsupported::scheduled(index))
}

// SplitMix64 is deterministic, seeded, dependency-free, and rung-invariant.
pub(super) struct Rng {
    state: u64,
}

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n > 0).
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    fn boolean(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    /// True with probability `num/den`.
    fn ratio(&mut self, num: u32, den: u32) -> bool {
        (self.below(den as usize) as u32) < num
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// The materialization mode a boolean expression is generated in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BoolMode {
    Branch,
    Value,
}

/// Every boundary decision in the generator reads this, so the supported surface
/// is one reviewable structure rather than scattered `if`s.
struct ScopeCaps {
    decls_in_branches: bool,
    boolean_boundaries: bool,
    definite_assignment_paths: bool,
    #[allow(dead_code)]
    has_ternary: bool,
    #[allow(dead_code)]
    has_loops: bool,
}

const CAPS: ScopeCaps = ScopeCaps {
    decls_in_branches: false,
    boolean_boundaries: true,
    definite_assignment_paths: true,
    has_ternary: false,
    has_loops: false,
};

pub(super) struct Gen {
    pub(super) rng: Rng,
}

impl Gen {
    fn case(&mut self) -> Gen {
        Gen {
            rng: Rng::new(self.rng.next_u64()),
        }
    }
}

pub(super) fn verify_seed_windows(seeds: &[u64], count: u64) -> Result<(), String> {
    // SplitMix's odd increment is invertible modulo 2^64. Convert each seed
    // difference to an exact stream offset and compare the two circular windows
    // without allocating or iterating through every case seed.
    const STEP_INVERSE: u64 = 0xF1DE_83E1_9937_733D;
    for (first_index, &first) in seeds.iter().enumerate() {
        for &second in &seeds[first_index + 1..] {
            let offset = second.wrapping_sub(first).wrapping_mul(STEP_INVERSE);
            if offset < count {
                return Err(format!(
                    "seed {second} case 0 overlaps seed {first} case {offset}"
                ));
            }
            let reverse = offset.wrapping_neg();
            if reverse < count {
                return Err(format!(
                    "seed {first} case 0 overlaps seed {second} case {reverse}"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::model::{CaseKind, CasePolicy};
    use crate::render::render;

    #[test]
    fn census_seed_validation_rejects_overlapping_splitmix_windows() {
        const STEP: u64 = 0x9E37_79B9_7F4A_7C15;
        assert!(verify_seed_windows(&[0, 17], 100).is_ok());
        assert!(verify_seed_windows(&[0, STEP], 100).is_err());
        assert!(verify_seed_windows(&[7, 7], 1).is_err());
        assert!(verify_seed_windows(&[0, 17], u64::MAX).is_err());
    }

    #[test]
    fn schedules_the_complete_compiler_peculiarity_prefix() {
        assert_eq!(
            scheduled(0).unwrap().kind,
            CaseKind::LongConditionalBoundary
        );
        assert_eq!(scheduled(1).unwrap().kind, CaseKind::LongConditionalFat);
        assert_eq!(scheduled(2).unwrap().kind, CaseKind::LongGotoFat);
        assert_eq!(scheduled(3).unwrap().kind, CaseKind::MixedLineTerminators);
        assert_eq!(scheduled(4).unwrap().kind, CaseKind::IntegralZeroLiteral);
        assert_eq!(scheduled(5).unwrap().kind, CaseKind::IntegralZeroLocal);
        assert_eq!(scheduled(6).unwrap().kind, CaseKind::ImplicitNarrowingRange);
        assert_eq!(scheduled(7).unwrap().kind, CaseKind::UnsupportedWhile);
        assert_eq!(
            scheduled(8).unwrap().kind,
            CaseKind::UnsupportedBranchLocalDeclaration
        );
        assert_eq!(
            scheduled(9).unwrap().kind,
            CaseKind::UnsupportedLiveStackBoolean
        );
        assert!(scheduled(10).is_none());
        for index in 0..6 {
            assert_eq!(
                scheduled(index).unwrap().policy(),
                CasePolicy::CurrentAcceptance
            );
        }
        assert_eq!(
            scheduled(6).unwrap().policy(),
            CasePolicy::ReferenceNegative {
                code: njavac::diagnostic::DiagnosticCode::SemanticError
            }
        );
        assert_eq!(
            scheduled(7).unwrap().policy(),
            CasePolicy::ExpectedUnsupported {
                code: njavac::diagnostic::DiagnosticCode::UnsupportedSyntax
            }
        );
        assert_eq!(
            scheduled(8).unwrap().policy(),
            CasePolicy::ExpectedUnsupported {
                code: njavac::diagnostic::DiagnosticCode::UnsupportedSemantic
            }
        );
        assert_eq!(
            scheduled(9).unwrap().policy(),
            CasePolicy::ExpectedUnsupported {
                code: njavac::diagnostic::DiagnosticCode::UnsupportedCodegen
            }
        );
        assert_eq!(CaseKind::Random.policy(), CasePolicy::CurrentAcceptance);
    }

    #[test]
    fn every_case_consumes_one_master_draw_before_scheduled_replacement() {
        let seed = 0x6A09_E667_F3BC_C909;
        let mut mixed = Gen {
            rng: Rng::new(seed),
        };
        let mut random = Gen {
            rng: Rng::new(seed),
        };

        for index in 0..13 {
            let actual = mixed.gen_prog(index);
            let expected = random.gen_random_prog(index);
            if scheduled(index).is_none() {
                assert_eq!(render(&actual), render(&expected));
            }
            assert_eq!(mixed.rng.state, random.rng.state);
        }
    }

    #[test]
    fn scheduled_case_size_cannot_perturb_later_random_cases() {
        let seed = 0xBB67_AE85_84CA_A73B;
        let mut with_replacement = Gen {
            rng: Rng::new(seed),
        };
        let mut random_only = Gen {
            rng: Rng::new(seed),
        };

        for index in 0..10 {
            let _ = with_replacement.gen_prog(index);
            let _ = random_only.gen_random_prog(index);
        }
        assert_eq!(with_replacement.rng.state, random_only.rng.state);
        assert_eq!(
            render(&with_replacement.gen_prog(10)),
            render(&random_only.gen_random_prog(10))
        );
    }

    #[test]
    fn boundary_case_size_cannot_perturb_later_random_cases() {
        let seed = 0x3C6E_F372_FE94_F82B;
        let mut generated = Gen {
            rng: Rng::new(seed),
        };
        let mut skipped = Gen {
            rng: Rng::new(seed),
        };

        let mut boundary_case = generated.case();
        let _ = boundary::generate(boundary::BoundaryKind::WideLocal, &mut boundary_case.rng, 0);
        let _ = skipped.case();
        assert_eq!(generated.rng.state, skipped.rng.state);
        assert_eq!(
            render(&generated.gen_ordinary_prog(1)),
            render(&skipped.gen_ordinary_prog(1))
        );
    }

    #[test]
    fn semantic_schedule_leaves_existing_random_source_hashes_unchanged() {
        let seed = 9741;
        let mut baseline = Gen {
            rng: Rng::new(seed),
        };
        let mut scheduled = Gen {
            rng: Rng::new(seed),
        };
        let _semantic = obligation::schedule();

        for index in 0..64 {
            let baseline_hash = Sha256::digest(render(&baseline.gen_prog(index)));
            let scheduled_hash = Sha256::digest(render(&scheduled.gen_prog(index)));
            assert_eq!(
                baseline_hash, scheduled_hash,
                "random source {index} changed"
            );
        }
        assert_eq!(baseline.rng.state, scheduled.rng.state);
    }
}
