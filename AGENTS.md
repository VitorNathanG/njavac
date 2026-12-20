# AGENTS - njavac

`njavac` targets a complete Java 25 to JVM bytecode compiler in Rust (excluding JSR 269 annotation processing and `--enable-preview` preview features) emitting verified, deterministic class files. See `docs/MANIFESTO.md` for architecture, `docs/LANGUAGE-SUPPORT.md` for the currently implemented subset, `docs/JAVAC-BUGS.md` for confirmed reference `javac` bugs, and `docs/ROADMAP.md` for planned work.

## Boundaries
- Behavioral equivalence and determinism: JLS 25 and JVMS 25 are normative; emitted classes must load, pass JVM verification, and match observable behavior under the Docker-pinned GraalVM CE `25.0.2` reference compiler and JVM (class-file major version 69), except for confirmed reference `javac` bugs recorded in `docs/JAVAC-BUGS.md`. Matching `javac` class-file bytes is not a requirement.
- Acyclic workspace DAG (`crates/`): `njavac-compiler` and `njavac-observe` are leaf crates; `njavac` depends on `njavac-compiler`; `njavac-benchmark` depends on `njavac`, `njavac-compiler`, and `njavac-observe`. Inside `njavac-compiler`, enforce one-way layers: `lexer -> parser -> ast -> sema -> codegen -> classfile`.
- Compiler rules: when reading or editing anything under `crates/`, read `.agents/rules/compiler.md` first (applies in every agent runtime, including runtimes without glob-triggered rule loading).
- Direct lowering: lower typed AST directly to symbolic JVM instructions and then class bytes, with no SSA or generic optimizing IR, and keep semantic decisions out of `classfile`.
- Determinism: never let `HashMap` or `HashSet` iteration affect constant-pool order, instruction layout, branch offsets, attributes, stack-map frames, line tables, or emitted bytes.
- Diagnostics versus panics: return structured `Diagnostic` values (`NJL0001`, `NJP0001`, `NJS0001`, `NJC0001`, `NJP1001`, `NJS1001`, `NJC1001`) for source errors, permanent JVMS class-file/codegen hard limits, and deliberate unsupported boundaries; reserve panics for internal compiler invariant failures.
- Docker authority: run compiler acceptance, formatting, and differential checks through the Docker-backed `Makefile` targets (`make help`). Direct host JDK or Rust runs are not acceptance evidence.

## Workflow
- After compaction, resume from the user's latest goal and the next unfinished task. Reload only the evidence that task needs. Before pursuing a side issue, identify which agreed requirement it blocks. If your approach created the obstacle, simplify it first. Defer non-blocking findings and continue.
- Align first (`phase-design`): before starting a new language rung or refactor, adding `Cargo.toml` deps, changing governance, or running `git commit`/`git push`, present concise options via the user question tool (`ask_question` / `question`) and wait for approval. Do not treat edit or commit authorization as push authorization, and never create branches without approval.
- Stop after two failed attempts on the same hypothesis: state the root cause in at most three lines and change strategy or consult the user.
- Design contracts first (`contract-design`): before implementing a language rung, bug fix, or compiler subsystem, specify exact JLS/JVMS semantics, diagnostic boundaries, verifier invariants, and differential/negative/mutation checks, run fresh multi-focus reviews, and ratify the contract before editing production code.
- Keep code, fixtures, and docs ruthlessly clean: avoid duplication, boilerplate, unnecessary abstractions, `javac` byte-parity quirks, arbitrary numbering or invented codes, and comments referencing external files or past history. Invoke the `goalkeeper` subagent frequently (and always alongside independent reviews at the end of an activity).
- Verify before claiming: report exact commands and measured numbers. Run `repo-gate` checks before concluding, plus fresh `goalkeeper`, `critical-reviewer`, and `adversarial-audit` reviews on non-trivial changes.
- Escalate repeated failures (two or more occurrences or audit misses): add a workspace or compiler lint, a focused negative or mutation test, or an observable fixture or boundary check instead of fragile regex scripts.
