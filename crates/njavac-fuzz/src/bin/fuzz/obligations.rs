#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashSet};
    use std::path::{Path, PathBuf};

    use serde::Deserialize;
    use serde_json::{Value, json};

    use crate::coverage::Feature;
    use crate::model::{CaseKind, CasePolicy};

    const LEDGER_JSON: &str = include_str!("../../../legacy-obligations.json");

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ledger {
        schema_version: u32,
        scheduled_cases: Vec<ScheduledCase>,
        features: Vec<FeatureRequirement>,
        fixture_families: Vec<FixtureFamily>,
        self_tests: Vec<CheckRequirement>,
        observer_checks: Vec<CheckRequirement>,
        worker_checks: Vec<CheckRequirement>,
        generator_gate_controls: Vec<GeneratorControl>,
        semantic_gate_controls: Vec<GeneratorControl>,
        census: Census,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ScheduledCase {
        id: String,
        label: String,
        policy: String,
        diagnostic_code: Option<String>,
        evidence: Vec<Evidence>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FeatureRequirement {
        id: String,
        label: String,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FixtureFamily {
        id: String,
        path: String,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct CheckRequirement {
        id: String,
        check: String,
        evidence: Vec<Evidence>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct GeneratorControl {
        id: String,
        control: String,
        value: Value,
        evidence: Vec<Evidence>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Census {
        shards: Vec<CensusShard>,
        checks: Vec<CheckRequirement>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct CensusShard {
        id: String,
        seed: u64,
        case_count: u64,
        evidence: Vec<Evidence>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Evidence {
        kind: String,
        locator: String,
    }

    fn parse_ledger(source: &str) -> Result<Ledger, String> {
        serde_json::from_str(source).map_err(|error| error.to_string())
    }

    fn validate(ledger: &Ledger) -> Result<(), String> {
        if ledger.schema_version != 1 {
            return Err(format!(
                "unsupported schema version {}",
                ledger.schema_version
            ));
        }

        validate_unique_ids(ledger)?;
        validate_exact_set(
            "scheduled case labels",
            ledger
                .scheduled_cases
                .iter()
                .map(|requirement| requirement.label.as_str()),
            scheduled_labels(),
        )?;
        validate_scheduled_policies(ledger)?;
        validate_exact_set(
            "feature labels",
            ledger
                .features
                .iter()
                .map(|requirement| requirement.label.as_str()),
            Feature::ALL.into_iter().map(Feature::label),
        )?;
        validate_exact_set(
            "fixture family paths",
            ledger
                .fixture_families
                .iter()
                .map(|family| family.path.as_str()),
            [
                "fixtures/basics",
                "fixtures/branches",
                "fixtures/compound-assign",
                "fixtures/conversions",
                "fixtures/folding",
                "fixtures/literals",
                "fixtures/operators",
                "fixtures/println",
                "fixtures/scopes",
                "fixtures/types",
            ],
        )?;
        validate_exact_set(
            "self-test checks",
            ledger
                .self_tests
                .iter()
                .map(|requirement| requirement.check.as_str()),
            ["task-isolation", "outcome-minimizer"],
        )?;
        validate_exact_set(
            "observer checks",
            ledger
                .observer_checks
                .iter()
                .map(|requirement| requirement.check.as_str()),
            [
                "return",
                "difference",
                "load-failure",
                "throw",
                "reference-timeout",
                "candidate-timeout",
                "restart",
                "digest-truncation",
            ],
        )?;
        validate_exact_set(
            "worker checks",
            ledger
                .worker_checks
                .iter()
                .map(|requirement| requirement.check.as_str()),
            ["cli-byte-equivalence"],
        )?;
        validate_generator_controls(ledger)?;
        validate_semantic_controls(ledger)?;
        validate_census(ledger)?;
        validate_evidence(ledger)
    }

    fn scheduled_labels() -> impl Iterator<Item = &'static str> {
        [
            CaseKind::LongConditionalBoundary,
            CaseKind::LongConditionalFat,
            CaseKind::LongGotoFat,
            CaseKind::MixedLineTerminators,
            CaseKind::IntegralZeroLiteral,
            CaseKind::IntegralZeroLocal,
            CaseKind::ImplicitNarrowingRange,
            CaseKind::UnsupportedWhile,
            CaseKind::UnsupportedBranchLocalDeclaration,
            CaseKind::UnsupportedLiveStackBoolean,
        ]
        .into_iter()
        .map(CaseKind::label)
    }

    fn validate_scheduled_policies(ledger: &Ledger) -> Result<(), String> {
        let expected: BTreeMap<_, _> = [
            CaseKind::LongConditionalBoundary,
            CaseKind::LongConditionalFat,
            CaseKind::LongGotoFat,
            CaseKind::MixedLineTerminators,
            CaseKind::IntegralZeroLiteral,
            CaseKind::IntegralZeroLocal,
            CaseKind::ImplicitNarrowingRange,
            CaseKind::UnsupportedWhile,
            CaseKind::UnsupportedBranchLocalDeclaration,
            CaseKind::UnsupportedLiveStackBoolean,
        ]
        .into_iter()
        .map(|kind| {
            let (policy, code) = match kind.policy() {
                CasePolicy::CurrentAcceptance => ("current-acceptance", None),
                CasePolicy::ExpectedUnsupported { code } => {
                    ("expected-unsupported", Some(code.to_string()))
                }
                CasePolicy::ReferenceNegative { code } => {
                    ("reference-negative", Some(code.to_string()))
                }
            };
            (kind.label(), (policy.to_string(), code))
        })
        .collect();
        let actual: BTreeMap<_, _> = ledger
            .scheduled_cases
            .iter()
            .map(|case| {
                (
                    case.label.as_str(),
                    (case.policy.clone(), case.diagnostic_code.clone()),
                )
            })
            .collect();
        if actual != expected {
            return Err(format!(
                "scheduled case policies differ: expected={expected:?}, actual={actual:?}"
            ));
        }
        Ok(())
    }

    fn validate_unique_ids(ledger: &Ledger) -> Result<(), String> {
        let ids = ledger
            .scheduled_cases
            .iter()
            .map(|requirement| requirement.id.as_str())
            .chain(
                ledger
                    .features
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .fixture_families
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .self_tests
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .observer_checks
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .worker_checks
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .generator_gate_controls
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .semantic_gate_controls
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .census
                    .shards
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            )
            .chain(
                ledger
                    .census
                    .checks
                    .iter()
                    .map(|requirement| requirement.id.as_str()),
            );
        let mut seen = HashSet::new();
        for id in ids {
            if id.is_empty() {
                return Err("empty requirement ID".to_string());
            }
            if !seen.insert(id) {
                return Err(format!("duplicate requirement ID {id}"));
            }
        }
        Ok(())
    }

    fn validate_exact_set<'a, 'b>(
        name: &str,
        actual: impl IntoIterator<Item = &'a str>,
        expected: impl IntoIterator<Item = &'b str>,
    ) -> Result<(), String> {
        let actual: Vec<_> = actual.into_iter().collect();
        let actual_set: BTreeSet<_> = actual.iter().copied().collect();
        if actual.len() != actual_set.len() {
            return Err(format!("{name} contain a duplicate"));
        }
        let expected_set: BTreeSet<_> = expected.into_iter().collect();
        if actual_set == expected_set {
            return Ok(());
        }
        let missing: Vec<_> = expected_set.difference(&actual_set).copied().collect();
        let unexpected: Vec<_> = actual_set.difference(&expected_set).copied().collect();
        Err(format!(
            "{name} differ: missing={missing:?}, unexpected={unexpected:?}"
        ))
    }

    fn validate_generator_controls(ledger: &Ledger) -> Result<(), String> {
        let expected = BTreeMap::from([
            ("fixed-seed", json!(9741)),
            ("fixed-count", json!(25_000)),
            ("singleton-task-isolation", json!(true)),
            ("complete-corpus", json!(true)),
            ("maximum-current-acceptance-javac-rejections", json!(0)),
            ("maximum-current-acceptance-unsupported", json!(0)),
            ("minimum-feature-occurrences", json!(2)),
        ]);
        let actual: BTreeMap<_, _> = ledger
            .generator_gate_controls
            .iter()
            .map(|requirement| (requirement.control.as_str(), requirement.value.clone()))
            .collect();
        if actual.len() != ledger.generator_gate_controls.len() {
            return Err("generator gate controls contain a duplicate".to_string());
        }
        if actual != expected {
            return Err(format!(
                "generator gate controls differ: expected={expected:?}, actual={actual:?}"
            ));
        }
        Ok(())
    }

    fn validate_semantic_controls(ledger: &Ledger) -> Result<(), String> {
        let expected = BTreeMap::from([
            ("semantic-schedule", json!("accepted-semantic-core")),
            ("semantic-key-count", json!(1_248)),
            ("semantic-witness-count", json!(2_496)),
            (
                "semantic-fingerprint",
                json!(crate::obligation::EXPECTED_SCHEDULE_FINGERPRINT),
            ),
        ]);
        let actual: BTreeMap<_, _> = ledger
            .semantic_gate_controls
            .iter()
            .map(|requirement| (requirement.control.as_str(), requirement.value.clone()))
            .collect();
        if actual.len() != ledger.semantic_gate_controls.len() {
            return Err("semantic gate controls contain a duplicate".to_string());
        }
        if actual != expected {
            return Err(format!(
                "semantic gate controls differ: expected={expected:?}, actual={actual:?}"
            ));
        }
        Ok(())
    }

    fn validate_census(ledger: &Ledger) -> Result<(), String> {
        let expected = BTreeMap::from([
            (
                "FZ-LEGACY-CENSUS-SHARD-001",
                (12_826_305_803_857_784_721, 25_000),
            ),
            ("FZ-LEGACY-CENSUS-SHARD-002", (0, 25_000)),
            ("FZ-LEGACY-CENSUS-SHARD-003", (20_260_728, 25_000)),
            (
                "FZ-LEGACY-CENSUS-SHARD-004",
                (7_640_891_576_956_012_809, 25_000),
            ),
        ]);
        let actual: BTreeMap<_, _> = ledger
            .census
            .shards
            .iter()
            .map(|shard| (shard.id.as_str(), (shard.seed, shard.case_count)))
            .collect();
        if actual != expected {
            return Err(format!(
                "census shards differ: expected={expected:?}, actual={actual:?}"
            ));
        }
        validate_exact_set(
            "census checks",
            ledger
                .census
                .checks
                .iter()
                .map(|requirement| requirement.check.as_str()),
            ["seed-window-disjointness", "durable-hard-findings"],
        )
    }

    fn validate_evidence(ledger: &Ledger) -> Result<(), String> {
        for (id, evidence) in
            ledger
                .scheduled_cases
                .iter()
                .map(|requirement| (requirement.id.as_str(), requirement.evidence.as_slice()))
                .chain(
                    ledger.self_tests.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
                .chain(
                    ledger.observer_checks.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
                .chain(
                    ledger.worker_checks.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
                .chain(
                    ledger.generator_gate_controls.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
                .chain(
                    ledger.semantic_gate_controls.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
                .chain(
                    ledger.census.shards.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
                .chain(
                    ledger.census.checks.iter().map(|requirement| {
                        (requirement.id.as_str(), requirement.evidence.as_slice())
                    }),
                )
        {
            if evidence.is_empty() {
                return Err(format!("requirement {id} has no evidence"));
            }
            for item in evidence {
                if item.kind.is_empty() || item.locator.is_empty() {
                    return Err(format!("requirement {id} has incomplete evidence"));
                }
            }
        }
        Ok(())
    }

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("fuzz crate is below the workspace root")
            .to_path_buf()
    }

    #[test]
    fn committed_ledger_matches_current_legacy_obligations() {
        let ledger = parse_ledger(LEDGER_JSON).expect("deserialize legacy obligation ledger");
        validate(&ledger).expect("validate legacy obligation ledger");

        let root = workspace_root();
        for family in &ledger.fixture_families {
            assert!(
                root.join(&family.path).is_dir(),
                "fixture family does not exist: {}",
                family.path
            );
        }
        for requirement in &ledger.scheduled_cases {
            for evidence in &requirement.evidence {
                let source_path = evidence.locator.split("::").next().unwrap();
                assert!(
                    root.join(source_path).is_file(),
                    "scheduled evidence does not exist: {}",
                    evidence.locator
                );
            }
        }
    }

    #[test]
    fn validation_rejects_duplicate_requirement_ids() {
        let mut ledger = parse_ledger(LEDGER_JSON).unwrap();
        ledger.self_tests[1].id = ledger.self_tests[0].id.clone();
        assert!(
            validate(&ledger)
                .unwrap_err()
                .contains("duplicate requirement ID")
        );
    }

    #[test]
    fn validation_rejects_missing_entries() {
        let mut ledger = parse_ledger(LEDGER_JSON).unwrap();
        ledger.scheduled_cases.pop();
        let error = validate(&ledger).unwrap_err();
        assert!(error.contains("scheduled case labels differ"), "{error}");
        assert!(error.contains("unsupported-live-stack-boolean"), "{error}");
    }

    #[test]
    fn validation_rejects_substituted_entries() {
        let mut ledger = parse_ledger(LEDGER_JSON).unwrap();
        ledger.features[0].label = "method.substituted".to_string();
        let error = validate(&ledger).unwrap_err();
        assert!(error.contains("feature labels differ"), "{error}");
        assert!(error.contains("method.empty"), "{error}");
        assert!(error.contains("method.substituted"), "{error}");
    }
}
