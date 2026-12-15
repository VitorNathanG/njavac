---
name: contract-design
description: Multi-agent specification and review loop for njavac language rungs, bug fixes, and compiler subsystems. Invoke before implementing compiler or oracle changes to ratify JLS/JVMS semantics, verification invariants, and differential test plans first.
---
# Contract Design (`contract-design`)

Never derive a specification by copying an implementation's branches. Draft contracts from the JLS, JVMS, OpenJDK references, and differential observation against the Docker-pinned reference `javac` and JVM, refine them through independent reviews, and ratify the contract before editing production code.

## Draft Contract and Verification Plan
- Specify exact JLS semantics for the scoped surface: grammar boundaries, name resolution, type promotion, conversions, constant folding, definite assignment, evaluation order, and abrupt completion.
- Specify JVMS and determinism invariants: operand stack depth and types, category-2 widths (`long`, `double`), `StackMapTable` frame merges, branch offset limits, constant-pool and UTF-8 encoding limits, and deterministic ordering.
- Specify explicit diagnostic boundaries: which inputs are accepted, which return `NJL0001`/`NJP0001`/`NJS0001`, which return deliberate unsupported codes (`NJP1001`/`NJS1001`/`NJC1001`), and why no unsupported input can silently emit invalid or wrong bytecode.
- Plan independent verification before coding: observable behavioral fixtures (printing outputs and exception edges rather than silent compilation), negative diagnostic tests, structural/verifier boundary checks, fuzzer semantic obligations where applicable, and plausible miscompilations (fail-open and wrong-value mutants) each check must catch through the real entry point.

## Independent Multi-Focus Review Loop
The coordinator assigns each track to a fresh independent read-only reviewer in parallel. Each reviewer saves the required verdict and all findings, then returns the report path and executive summary.

Never reuse reviewers across passes, never label a pass "final", never mention pass counts or urgency, and instruct each reviewer to assume defects remain:

- Semantic Fidelity and JLS/JVMS Soundness: probe boundary values (`MIN_VALUE`, `NaN`, `-0.0`, shift masks, sub-int narrowing), constant expressions, definite assignment, short-circuit side effects, and abrupt completion against JLS/JVMS and the reference oracle.
- Bytecode Verification and Metadata Validity: probe category-2 slot merges, non-empty operand stacks across branches, empty arms, wide locals and long branches, `LineNumberTable` and `StackMapTable` alignment, class-file size limits, and deterministic ordering without `HashMap` leakage.
- Diagnostic Boundaries, Oracle Strength, and Conciseness: verify unsupported shapes cannot slip through into miscompilation, verify every planned fixture and negative check would catch a realistic compiler bug, and reject byte-parity quirks, speculative abstractions, or crate/layer DAG violations.

- On `CONTRACT-DESIGN REJECT`, the author fixes all defects. The coordinator then starts a new pass with fresh reviewers.
- Exit only when all reviewers in the same pass independently return `CONTRACT-DESIGN PASS`.

## Implement and Verify
- Treat the ratified contract as fixed during implementation; if new evidence invalidates an assumption, return to contract alignment instead of silently weakening tests or invariants.
- Implement the code, observable fixtures, and negative/mutation checks, then run `repo-gate` and fresh `goalkeeper`, `critical-reviewer`, and `adversarial-audit` reviews.
