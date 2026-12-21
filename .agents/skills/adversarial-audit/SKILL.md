---
name: adversarial-audit
description: Post-implementation adversarial audit for njavac (semantics/verification, differential oracle/mutation strength, and architecture/conciseness). Invoke in independent read-only subagents after compiler, verifier, observer, or harness changes.
---
# Adversarial Compiler Audit (`adversarial-audit`)

The coordinator assigns each track to a fresh independent read-only reviewer in parallel. Each reviewer saves the required verdict and all findings, then returns the report path and executive summary.

Never audit in the context that authored the code. For non-trivial changes, launch all tracks together. After fixes, start a new round with fresh reviewers.

Never label an audit "final", "last check", or "quick", never mention pass counts or urgency, and instruct each auditor to assume defects still exist.

## Pre-Flight
Before review, the implementer runs `repo-gate` checks (`make fmt-check`, `make clippy`, `make test`, `make correctness`, and relevant observer/boundary gates) and supplies the diff, exact commands, and measured results to the reviewers. Include `goalkeeper` and `critical-reviewer` in the same round.

## Audit Tracks

### Soundness, Semantics, and Verification
Inspect `crates/njavac-compiler/`:
- Semantic fidelity: can boundary values (`MIN_VALUE`, `NaN`, `-0.0`, sub-int narrowing, shift masks), short-circuit side effects, constant folding, or definite assignment diverge from JLS or the configured GraalVM 25 reference `javac` and JVM?
- Verifier and metadata safety: can category-2 slot merges, non-empty stacks at join points, empty branch arms, wide locals, long branches, or oversized code/pool/UTF-8 payloads produce invalid bytecode, misaligned `LineNumberTable`/`StackMapTable` entries, or unchecked panics on user input?
- Determinism and complexity: can `HashMap`/`HashSet` iteration influence emitted bytes, or can nested AST shapes cause stack overflow or quadratic memory/time blowup?

### Differential Oracle, Fixtures, and Mutation Strength
Inspect `fixtures/`, `tools/`, `crates/njavac-observe/`, and `crates/njavac-benchmark/`:
- Observable coverage: do new or modified fixtures and generated `JavacMatch` boundary programs in `boundaries.rs` print observable outputs and exception paths rather than silently passing compilation, and would each test fail under plausible wrong-value or fail-open compiler mutations? Register every new behavioral fixture in `fixture_sensitivity.rs` (or document an explicit exception), self-test newly added validator AST paths, verify every mutating AST arm has an independent `NonBlankFinal` rejection check, check every negative test for a flow-collapsing construct (such as non-constant `(boolean)` casts) against its unwrapped control so removing the collapse compiles cleanly, and cover every polarity-specific frame-local lookup (`expr_when_true`, `expr_when_false`) with a live `-Xverify:all` read of a local present only on that polarity and absent from `expr_after`. Trace fixture and boundary-program arithmetic and print signatures directly: verify zero unread local initializers are overwritten before first read, every reassignment or compound mutation changes the target's prior value (including non-subset target-width bits on `|=`), `|dividend| > |divisor|` and non-zero results on `%`/`%=`, `|float| > ulp((float) long) / 2` on mixed `long`/`float` `+`/`-`, non-zero narrowed sub-int `<<=` and negative sign bits preserved into `>>`/`>>>`, `(int) c` instead of `println(char)` on `char` narrowing checks, surviving pre-statement local reads after value-position branches, and populated snapshots at merge points in lazy-cache or merge-invalidation tests rather than trailing assignments that clear them beforehand.
- Oracle integrity: can partial classes, silent timeouts, batch rejection conflation, or skipped structural/verification checks hide a miscompilation?

### Architecture, Boundaries, and Conciseness
- Layer DAG and boundaries: does any semantic decision leak into `classfile`, does any crate violate the workspace DAG, does any pure crate violate `#![forbid(unsafe_code)]` or `njavac-benchmark` add an unauthorized `#[allow(unsafe_code)]`, or does any unsupported language construct compile without returning a structured `Diagnostic`?
- Cleanliness and doc truth: reject `javac` byte-parity leftovers, dead code (including uncalled manual trait overrides), unnecessary abstractions, stale doc comments contradicting modified code, non-local comments across all lines of modified files (including Rust-internal symbol names inside `fixtures/`), arbitrary numbering or invented labels, and drift across `AGENTS.md`, `.agents/`, `docs/`, and `README.md`.

## Output
Start with `VERDICT: PASS` or `VERDICT: REJECT`, and list every `REJECT` finding with `file:line`, concrete failure mechanism, and minimal fix.

For every `REJECT` that bypassed `repo-gate` (or any failure seen two or more times), recommend an escalation:
- a workspace or compiler lint,
- a focused negative, mutation, or boundary test, or
- a skill/rule refinement (exact bullet to add plus redundant prose to prune).
