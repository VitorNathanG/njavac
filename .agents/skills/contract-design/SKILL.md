---
name: contract-design
description: Multi-agent specification and review loop for njavac language rungs, bug fixes, and compiler subsystems. Invoke before implementing compiler or oracle changes to ratify JLS/JVMS semantics, verification invariants, and differential test plans first.
---
# Contract Design (`contract-design`)

Never derive a specification by copying an implementation's branches. Draft contracts from the text of the JLS and JVMS alone, with the sentence that requires each condition. Then compare them with the Docker-pinned reference `javac` and JVM, which test a contract but add no condition to it. Refine them through independent reviews, and ratify the contract before editing production code.

## Draft Contract and Verification Plan
- Size each contract to one coherent vertical increment: large enough to deliver meaningful end-to-end language value, small enough for fast, incisive reviews.
- Specify exact JLS semantics for the in-scope surface: grammar, name resolution, type promotion, conversions, constant folding, definite assignment, evaluation order, and abrupt completion.
- Specify JVMS and determinism invariants: operand stack depth and types, category-2 widths (`long`, `double`), `StackMapTable` frame merges, branch offset limits, constant-pool and UTF-8 encoding limits, and deterministic ordering.
- Specify fail-closed diagnostic boundaries: exact error codes (`NJL0001`/`NJP0001`/`NJS0001`/`NJC0001`) for invalid inputs within the supported surface and permanent JVMS hard limits, plus simple deliberate refusals (`NJP1001`/`NJS1001`/`NJC1001`) where cheap and already modeled. For out-of-subset future Java 25 syntax or semantics, any deterministic structured refusal is valid; do not design speculative mini-parsers or multi-token lookahead tables for future features merely to split `NJP0001`/`NJS0001` from `NJP1001`/`NJS1001`.
- Plan independent verification before coding: observable behavioral fixtures (printing outputs and exception edges rather than silent compilation), negative diagnostic tests, structural/verifier boundary checks, and plausible miscompilations (fail-open and wrong values) each check must catch through the real entry point.

## Independent Multi-Focus Review Loop
The coordinator assigns each narrow track to a fresh independent read-only reviewer in parallel, supplying only the relevant contract section and the bounded list of files owned by that track (avoid making every reviewer re-read the entire repository). Each reviewer saves the required verdict and all findings, then returns the report path and executive summary.

Never reuse reviewers across passes, never label a pass "final", never mention pass counts or urgency, and instruct each reviewer to assume defects remain:

- Semantic Fidelity and JLS/JVMS Soundness: probe in-scope boundary values (`MIN_VALUE`, `NaN`, `-0.0`, shift masks, sub-int narrowing), constant expressions, definite assignment, short-circuit side effects, overload/name resolution, and abrupt completion against JLS/JVMS and the reference oracle.
- Bytecode Verification and Metadata Validity: probe category-2 slot merges, non-empty operand stacks across branches, empty arms, wide locals and long branches, `LineNumberTable` and `StackMapTable` alignment, class-file size limits, and deterministic ordering without `HashMap` leakage.
- Fail-Closed Boundaries, Oracle Strength, and Conciseness: verify no unsupported shape can silently compile into invalid or wrong bytecode, verify every planned fixture and negative check catches a realistic compiler bug, and reject byte-parity quirks, speculative mini-parsers for future features, unnecessary abstractions, or crate/layer DAG violations. Do not block on whether unimplemented future Java 25 syntax fails with `NJP0001`/`NJS0001` versus `NJP1001`/`NJS1001` unless the contract explicitly owns that refusal or an in-scope valid program is rejected.

- On `CONTRACT-DESIGN REJECT`, the author fixes all blocking defects. The coordinator then starts a fresh pass only for the tracks whose owned contract sections or cross-cutting invariants changed (preserving prior `CONTRACT-DESIGN PASS` verdicts on untouched tracks).
- Exit once every track holds a fresh `CONTRACT-DESIGN PASS` for the current contract revision.

## Implement and Verify
- Treat the ratified contract as fixed during implementation; if new evidence invalidates an assumption, return to contract alignment instead of silently weakening tests or invariants.
- Implement the code, observable fixtures, and negative checks, then run `repo-gate` and fresh `goalkeeper`, `critical-reviewer`, and `adversarial-audit` reviews.
