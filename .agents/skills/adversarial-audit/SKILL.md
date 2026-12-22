---
name: adversarial-audit
description: Post-implementation adversarial audit for njavac (semantics/verification, differential oracle/test strength, and architecture/conciseness). Invoke in independent read-only subagents after compiler, verifier, observer, or harness changes.
---
# Adversarial Compiler Audit (`adversarial-audit`)

The coordinator assigns each track to a fresh independent read-only reviewer in parallel, supplying the exact diff, touched file list, and verification output so each auditor inspects only its bounded slice instead of re-reading unrelated subsystems. Each reviewer saves the required verdict and all findings, then returns the report path and executive summary.

Never audit in the context that authored the code. For non-trivial changes, launch all tracks together. After targeted fixes, re-run fresh reviewers only for the tracks whose owned files or cross-cutting invariants changed (preserving prior `PASS` verdicts on untouched tracks; re-run `goalkeeper` and `critical-reviewer` whenever production code or tests change materially).

Never label an audit "final", "last check", or "quick", never mention pass counts or urgency, and instruct each auditor to assume defects still exist.

For out-of-subset future Java 25 syntax or semantics, verify fail-closed refusal via any deterministic structured `Diagnostic`; do not reject solely to introduce speculative mini-parsers splitting `NJP0001`/`NJS0001` from `NJP1001`/`NJS1001` unless an explicitly contracted refusal or an in-scope valid program is mishandled.

## Pre-Flight
Before review, the implementer runs `repo-gate` checks (`make test` and `make ci`) and supplies the diff, exact commands, and measured results to the reviewers. Include `goalkeeper` and `critical-reviewer` in the same round.

## Audit Tracks

### Soundness, Semantics, and Verification
Inspect `crates/njavac-compiler/`:
- Semantic fidelity: can boundary values (`MIN_VALUE`, `NaN`, `-0.0`, sub-int narrowing, shift masks), short-circuit side effects, constant folding, or definite assignment diverge from JLS or the configured GraalVM 25 reference `javac` and JVM?
- Verifier and metadata safety: can category-2 slot merges, non-empty stacks at join points, empty branch arms, wide locals, long branches, or oversized code/pool/UTF-8 payloads produce invalid bytecode, misaligned `LineNumberTable`/`StackMapTable` entries, or unchecked panics on user input?
- Determinism and complexity: can `HashMap`/`HashSet` iteration influence emitted bytes, or can nested AST shapes cause stack overflow or quadratic memory/time blowup?

### Differential Oracle, Fixtures, and Test Strength
Judge strength by reading: name a plausible wrong implementation and the check that would fail.

Inspect `fixtures/`, `tools/`, `crates/njavac-observe/`, `crates/njavac-benchmark/`, and compiler test suites under `crates/njavac-compiler/`:
- Observable coverage: verify new or modified fixtures and generated `JavacMatch` boundary programs print observable outputs and exception paths rather than silently passing compilation, and would fail under plausible wrong-value or fail-open compiler defects (audit directly for unread initializers or counter resets, masking or net-zero effects, `char` wraparound masking at `0x10000` instead of `0 -> 65535`, float/double offsets below ULP at the tested magnitude, `println(char)` narrowing masks, redundant loop-condition polarities, early-`return` blank-`final` DU masked by trailing unconditional assignments or `break`, and branch-context execution of every leaf expression routed through `finish_leaf_expr` including qualified non-constant `boolean` field reads).
- Decoded frame and overload checks: never assert `StackMapTable` invariants inside a single `DecodedFrame` variant filter (such as `if let DecodedFrame::Full`) without proving that variant is emitted; reconstruct running locals or assert the exact frame sequence. For overload-resolution fixtures, separate exact-match tables from widening chains so every primitive widening edge and JVM argument-conversion opcode (`I2F`, `L2F`, `L2D`, `F2D`) executes at runtime.
- Switch and decoder checks: verify every non-diverging case label in multi-case `switch` fixtures (including boundary, constant-expression, and stacked-label switches) is dispatched at runtime, and verify non-truncation binary decoder negative tests use complete frames and match error substrings instead of bare `is_err()`.
- Flow, reachability, and parser test strength:
  - Flow and transfer joins: check that tests distinguish both argument orders (drop-left, drop-right) on every DA/DU join, keep-first and keep-last independently on every direct and forwarded multi-transfer merge (paired with assigned-on-all-paths controls), target-keyed multi-target transfers from one inner loop to two distinct enclosing targets with asymmetric DA and reachability in both orders, unlabeled `break;` and `continue;` target-kind exclusion and nested-loop innermost-target selection in both semantic analysis and runtime fixtures, nested identically-shaped labeled targets (and undefined labels inside enclosing labels), and inner-versus-outer blank-final closure boundaries inside diverging loops.
  - Reachability and lazy snapshots: cover all four `(left, right)` boolean combinations on every bytecode-reachability join (including a compiled non-breaking switch whose non-empty `default` falls through, distinct from an empty trailing `default`, plus a non-final completing `default:` group falling into a diverging final group for both JLS 14.22 and bytecode reachability), and verify DA via `break` on omitted-condition `for (;;)` alongside `while (true)` and `do ... while (true)`. Verify semantic reachability independently of codegen by placing a branching expression after every reachable exit, placing every control-flow form with a branching body (and nested label transfer) inside a bytecode-unreachable `if (false)` block ahead of a trailing branch, testing a JLS-legal trailing statement for every case where a JLS 14.22 completion or dead-transfer flag is true while its bytecode-reachability twin is false (labeled bodies, constant-`true`/omitted loops with dead `break`, `do` loops, non-constant code-free `true || r` loops, and intra-group and trailing `switch` fallthrough), and asserting zero extra semantic snapshots in dead bodies, unreachable loop tails, diverging exits, and single-pass breaking loop headers.
  - Parser lookahead and frame invariants: test every boolean conjunct of multi-clause `NJP0001`/`NJP1001` guards, every branch of recursive lookahead helpers and closed token first-sets, and reserved-word checks at every variable-binding site, placing malformed sub-constructs immediately before the next expected delimiter. Verify live `-Xverify:all` reads for every uninitialized condition/selector assignment and polarity-specific verifier-frame lookup, independent immutable-local rejections per mutating AST arm, compiling unwrapped controls for flow-collapsing negatives, and populated snapshots at merge points in cache-invalidation tests.
- Oracle integrity: can partial classes, silent timeouts, batch rejection conflation, skipped structural/verification checks, tight wall-clock timeouts under parallel JVM contention, BuildKit target cache mounts without `sharing=locked`, cross-checkout shared dev target volumes, non-atomic `mv` without `-T` into cache directories, or cache keys omitting toolchain version hide a miscompilation or cause flaky gates?

### Architecture, Boundaries, and Conciseness
- Layer DAG and boundaries: does any semantic decision leak into `classfile`, does any crate violate the workspace DAG, does any pure crate violate `#![forbid(unsafe_code)]` or `njavac-benchmark` add an unauthorized `#[allow(unsafe_code)]`, or does any unsupported language construct compile without returning a structured `Diagnostic`?
- Cleanliness and doc truth: reject `javac` byte-parity leftovers, dead code (including uncalled manual trait overrides), unnecessary abstractions, stale doc comments contradicting modified code, non-local comments across all lines of modified files (including Rust-internal symbol names inside `fixtures/`), arbitrary numbering or invented labels, broken GFM Markdown rendering (such as unescaped `|` inside table-cell code spans), and drift across `AGENTS.md`, `.agents/`, `docs/`, and `README.md`.

## Output
Start with `VERDICT: PASS` or `VERDICT: REJECT` and apply Review acceptance. For every finding (including on `PASS`), give `file:line`, failure mechanism, evidence, Impact and Frequency with short reasons, minimal fix, and whether it blocks the agreed milestone. Name the unmet criterion for every blocker and keep unchanged approved limitations separate from new findings.

For every `REJECT` that bypassed `repo-gate` (or any failure seen two or more times), recommend an escalation:
- a workspace or compiler lint,
- a focused negative or boundary test, or
- a skill/rule refinement (exact bullet to add plus redundant prose to prune).
