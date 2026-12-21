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
Inspect `fixtures/`, `tools/`, `crates/njavac-observe/`, `crates/njavac-benchmark/`, and compiler test and sensitivity suites under `crates/njavac-compiler/`:
- Observable coverage: verify new or modified fixtures and generated `JavacMatch` boundary programs print observable outputs and exception paths rather than silently passing compilation, and would fail under plausible wrong-value or fail-open compiler mutations.
- Sensitivity validator: register every terminating behavioral fixture in `fixture_sensitivity.rs` (or document an explicit exception), verify newly added validator AST paths reach their target arm directly in self-tests, and prune superseded manual prose from this skill whenever an invariant moves into `fixture_sensitivity.rs`. Audit unregistered diverging fixtures and generated `boundaries.rs` programs directly for unread initializers, no-op mutations, degenerate arithmetic, `println(char)` narrowing masks, and redundant loop-condition polarities.
- Switch and decoder checks: verify every non-diverging case label in multi-case `switch` fixtures (including boundary, constant-expression, and stacked-label switches) is dispatched at runtime, and verify non-truncation binary decoder negative tests use complete frames and match error substrings instead of bare `is_err()`.
- Flow, reachability, and parser mutation strength:
  - Flow and transfer joins: mutate both argument orders (drop-left, drop-right) on every DA/DU join, keep-first and keep-last independently on every direct and forwarded multi-transfer merge (paired with assigned-on-all-paths controls), target-keyed multi-target transfers from one inner loop to two distinct enclosing targets with asymmetric DA and reachability in both orders, unlabeled `break;` and `continue;` target-kind exclusion and nested-loop innermost-target selection in both semantic analysis and runtime fixtures, nested identically-shaped labeled targets (and undefined labels inside enclosing labels), and inner-versus-outer blank-final closure boundaries inside diverging loops.
  - Reachability and lazy snapshots: cover all four `(left, right)` boolean combinations on every bytecode-reachability join (including a compiled non-breaking switch whose non-empty `default` falls through, distinct from an empty trailing `default`, plus a non-final completing `default:` group falling into a diverging final group for both JLS 14.22 and bytecode reachability), and verify DA via `break` on omitted-condition `for (;;)` alongside `while (true)` and `do ... while (true)`. Verify semantic reachability independently of codegen by placing a branching expression after every reachable exit, placing every control-flow form with a branching body (and nested label transfer) inside a bytecode-unreachable `if (false)` block ahead of a trailing branch, testing a JLS-legal trailing statement for every case where a JLS 14.22 completion or dead-transfer flag is true while its bytecode-reachability twin is false (labeled bodies, constant-`true`/omitted loops with dead `break`, `do` loops, non-constant code-free `true || r` loops, and intra-group and trailing `switch` fallthrough), and asserting zero extra semantic snapshots in dead bodies, unreachable loop tails, diverging exits, and single-pass breaking loop headers.
  - Parser lookahead and frame invariants: test every boolean conjunct of multi-clause `NJP0001`/`NJP1001` guards, every branch of recursive lookahead helpers and closed token first-sets, and reserved-word checks at every variable-binding site, placing malformed sub-constructs immediately before the next expected delimiter. Verify live `-Xverify:all` reads for every uninitialized condition/selector assignment and polarity-specific verifier-frame lookup, independent immutable-local rejections per mutating AST arm, compiling unwrapped controls for flow-collapsing negatives, and populated snapshots at merge points in cache-invalidation tests.
- Oracle integrity: can partial classes, silent timeouts, batch rejection conflation, or skipped structural/verification checks hide a miscompilation?

### Architecture, Boundaries, and Conciseness
- Layer DAG and boundaries: does any semantic decision leak into `classfile`, does any crate violate the workspace DAG, does any pure crate violate `#![forbid(unsafe_code)]` or `njavac-benchmark` add an unauthorized `#[allow(unsafe_code)]`, or does any unsupported language construct compile without returning a structured `Diagnostic`?
- Cleanliness and doc truth: reject `javac` byte-parity leftovers, dead code (including uncalled manual trait overrides), unnecessary abstractions, stale doc comments contradicting modified code, non-local comments across all lines of modified files (including Rust-internal symbol names inside `fixtures/`), arbitrary numbering or invented labels, broken GFM Markdown rendering (such as unescaped `|` inside table-cell code spans), and drift across `AGENTS.md`, `.agents/`, `docs/`, and `README.md`.

## Output
Start with `VERDICT: PASS` or `VERDICT: REJECT` and apply Review acceptance. For every finding (including on `PASS`), give `file:line`, failure mechanism, evidence, Impact and Frequency with short reasons, minimal fix, and whether it blocks the agreed milestone. Name the unmet criterion for every blocker and keep unchanged approved limitations separate from new findings.

For every `REJECT` that bypassed `repo-gate` (or any failure seen two or more times), recommend an escalation:
- a workspace or compiler lint,
- a focused negative, mutation, or boundary test, or
- a skill/rule refinement (exact bullet to add plus redundant prose to prune).
