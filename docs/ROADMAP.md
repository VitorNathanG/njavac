# Roadmap

This document tracks active cleanup work, queued compiler and tooling bugfixes, ordered language rungs, and non-active deferred improvements. Delete completed items instead of keeping historical checklists; git history is the record of completed work.

## Active Cleanup Queue

Remove `javac` byte-parity complexity and obsolete tooling before opening new bugfixes or language rungs:

- Structural validation and snapshot removal: add JDK 25 `java.lang.classfile` structural verification to `tools/FuzzObserve.java` and `crates/njavac-observe`, retire `crates/njavac-classdump`, `classdiff`, snapshot modes (`--record`, `--offline`, `--snapshot-dir`, `--javap`, `make verify`, `make record`, `make src-diff`, `make diff`), add `/out` to `.gitignore`, add `make inspect FILE=...`, and guard `make test` and `make test-full` against inherited `FILE`.
- Fuzz dead code, `unsafe` removal, and workspace lints: remove unused minimizer, `--jobs`, unsafe FFI renames in `evidence.rs`, dead model/capability items, and stale `#[allow(dead_code)]`; fix all workspace clippy issues; enable `[workspace.lints]` (`unsafe_code = "forbid"` on pure crates, `unsafe_code = "deny"` with scoped allows on `njavac-benchmark`, `warnings = "deny"`, `clippy::all`, `todo`, `unimplemented`); wire `clippy` into `rust-toolchain.toml`, `Dockerfile`, and `Makefile`.
- Compiler byte-parity removal: unify constant folding on `sema/constants.rs`, delete `preflight.rs`, `codegen/constant.rs`, `codegen/condition.rs`, `compact_gotos`/tombstones, `Class.close_line`, and dead helpers; enable live-stack boolean materialization (`NJC1001` removal); separate label-bound frame requests from fallthrough requests with deduplicated frame-local tables and physical category-2 slot meets; replace BFS `ConstantPool` with direct first-occurrence interning and unify `classfile/writer.rs` into single-pass emission preserving all five JVMS `StackMapTable` frame forms.
- Fixture and fuzzer decoupling: migrate distinct semantic combinations from `javac`-quirk fixtures and delete the pure byte-parity quirk fixtures; add observable `println` output to silent kept fixtures; decouple `njavac-fuzz` length-prediction and line-layout heuristics.

## Queued Compiler and Tooling Bugfixes

Address these confirmed pre-existing defects one at a time after the active cleanup queue lands:

### Compiler and Semantics

- Definite assignment on non-constant `(boolean)` casts (JLS 16.1.7) and aligned fuzzer generation/validation (`generate/statement.rs` and `validate.rs`), resolving the inherited `VerifyError` on `fuzz-generator-verify` and `fuzz-census`.
- Constant folding for `long >>> long` (`sema/constants.rs`) and JLS 15.29 short-circuit constants containing unevaluated division or remainder by zero (such as `true || 1 / 0 == 0` and `false && 1 / 0 == 0`, contrasted with non-short-circuit `true | 1 / 0 == 0`).
- Structured diagnostics instead of panics or wrapping for oversized `Code`, constant-pool, modified-UTF-8, and source-line limits.
- Lexer and literal edge cases: surrogate escapes, non-ASCII source handling, general pre-lex Unicode escape translation, out-of-range decimal literals, and invalid underscore placement.
- Real `System` and `String` name resolution and validation that a public class name matches its source filename.
- Diagnostic line and column rendering for bare `CR` and `CRLF` line endings.
- Quadratic statement-snapshot memory growth in `sema/analyzer.rs`.

### Codegen Layout Improvements (Measured)

- Constant-pool frequency prioritization for narrow `ldc` indices when backed by measured code-size or runtime evidence.
- Branch-aware layout fallback and localized branch relaxation (`relax_branches`) for large methods approaching the 64 KB `Code` limit.

### Fuzzer, Observer, and Benchmark Reliability

- `tools/FuzzJavac.java`: inspect `JavacTaskImpl.doCall()` exit status and diagnostic keys instead of relying solely on `call()`.
- `njavac-fuzz` CLI `javac` path: pass `-XDrawDiagnostics` and separate I/O or tool exit-1 failures from Java language diagnostics.
- `njavac-fuzz` grouped-batch rejection isolation in `javac_tasks` and `run.rs`, explicit `ReferenceSnapshot` status tracking, and rejecting `worker_decision` accepting `Rejected` alongside partial `.class` files.
- `verify/observer.rs`: return structured verification failures instead of panicking via `assert!` (exit 101).
- `run.rs`: stop printing a `PASS` summary banner when exiting nonzero.
- `Makefile` `fuzz-census`: treat Docker infrastructure exit codes (`125`, `126`, `127`) distinctly from fuzz findings.
- `verify/worker.rs`: isolate per-case scratch directories, run `validate`, and avoid sharing `worker-mismatch/` output across cases.
- `njavac-benchmark`: isolate per-fixture compilation directories and enforce single-class emission checks.
- `evidence.rs`: strengthen durability across arbitrary `--out-dir` ancestor creation and host bind-mount sync.
- `Val::Spelled*`: validate that spelled tokens match decoded values at construction.
- `generate/obligation.rs`: avoid hard-coded `7`/`true` constant operands where runtime operands are required, and strengthen semantic fingerprint tests.
- Deep mutation-hardening of existing printing fixtures (`ByteArith`, `ByteToShort`, `RtCast5`, `IntBit`, `RtBit8`, `WideCompare`, `MixedCmp`, `DefiniteTopHole`, `AndOrIf`, `CmpAllOps`, `ZeroCompare`, `ElseIfChain`, `NestedThenElse`, `RtCmp1..16`, `IntegralZero*`, and sibling arithmetic/branch fixtures) so every branch and arithmetic edge produces distinct observable output.

## Ordered Language Rungs

Execute one rung per cycle after the cleanup queue and blocking defects are resolved:

- Conditional expression (`?:`) with boolean condition and primitive-valued arms in supported expression contexts.
- `while` statement (ordinary pre-test form).
- C-style `for` statement (initializer, condition, update clauses; keep `do`/`while` and enhanced `for` as later separate rungs).
- String concatenation for compile-time constant string segments.
- String concatenation with runtime operands (`invokedynamic` / bootstrap methods).
- Static methods: multiple `public static void` no-arg declarations.
- Static methods: primitive parameter declarations.
- Static methods: same-class `invokestatic` calls with supported primitive arguments.
- Static methods: primitive non-`void` return types and `return` statements.
- Static fields: primitive and string-constant declarations.
- Static fields: same-class `getstatic` and `putstatic` access.
- Static initialization: field initializers and explicit `static { ... }` blocks.
- Constructors: explicit no-argument constructor declarations.
- Constructors: primitive parameters and overloads.
- Constructors: explicit `this(...)` and `super(...)` invocations.
- Later families (ordered after focused JLS/JVMS research): instance methods, `this`, instance fields, object creation, and instance initialization.

Opportunistic syntax (`var`, unnamed `_` variables/patterns, text blocks, flexible constructor bodies) follows only after its underlying semantic machinery lands.

## Deferred Infrastructure Ideas

Unordered non-active improvements to promote only on concrete demand:

- Automated baseline versus current benchmark comparison with interleaved subject runs and per-metric deltas.
- Hardened Docker capability-image runtime boundaries (read-only diagnostic mounts, disabled networking, dropped capabilities, `no-new-privileges`, tmpfs scratch, non-root execution).
- Hardened Docker build inputs and BuildKit cache keys (arch-qualified cache IDs, frontend digest pinning, OCI labels, `docker-bake.hcl` only if duplication justifies it).
- CI BuildKit cache export/restore, commit-pinned GitHub Actions, and multi-arch build checks keeping performance measurements on native hardware.
- Narrower distribution or diagnostic runtime images only when measured demand justifies another target.
- Observation-aware fuzzer shrinking that recompiles and re-observes candidates toward minimal fixtures.
- Compositional grouped `String` expression generation in `njavac-fuzz`.
- Single-case seed replay in `njavac-fuzz` without compiling preceding cases.
- Cross-shard census observational signature aggregation with one reproducer seed per signature.
- Disposable execution processes with parent-enforced timeouts before generated programs reach JVM-global effects (`System.in`, `System.exit`, threads, mutable globals).
