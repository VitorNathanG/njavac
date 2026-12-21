---
trigger: glob
globs: "**/crates/**"
---
# Compiler Rules (`crates/`)

- Enforce the workspace crate DAG and one-way compiler pipeline (`lexer -> parser -> ast -> sema -> codegen -> classfile`), including under `#[cfg(test)]`; place cross-stage tests in the downstream stage or `lib.rs`. Keep semantic decisions out of `classfile`, and keep lowering direct from typed AST to symbolic JVM instructions to class bytes with no SSA or generic optimizing IR.
- Preserve JLS/JVMS behavioral equivalence and JVM verification validity without targeting `javac` byte identity. Never add special cases, compaction heuristics, or quirk preservation solely to mimic `javac` class-file bytes.
- Keep output deterministic: never iterate `HashMap` or `HashSet` when determining constant-pool order, instruction layout, branch offsets, attributes, stack-map frames, line tables, or emitted bytes. Use append-only vectors, typed indices, `BTreeMap`/`BTreeSet`, or canonically sorted slices.
- Never compile unsupported input into invalid or behaviorally wrong bytecode. Return a structured `Diagnostic` for source errors, permanent JVMS class-file/codegen hard limits, and deliberate unsupported boundaries; reserve panics for internal compiler invariant failures.
- Enforce `[workspace.lints]` across the workspace: `njavac-compiler`, `njavac-observe`, and `njavac` forbid `unsafe` (`unsafe_code = "forbid"` plus `#![forbid(unsafe_code)]`), while `njavac-benchmark` denies `unsafe` with scoped `#[allow(unsafe_code)]` and explicit safety invariants restricted to its allocator and `getrusage` boundaries. Do not add `#[allow(clippy::...)]` suppressions inside `crates/njavac-compiler/`; fix the underlying signature or design instead.
- Prefer strong domain types, closed enums, arenas, and typed indices (`ExprId`, `LocalId`, `Label`) over weakly typed primitives, wrapper-only abstractions, duplicated production or test logic, or speculative hooks.
- Keep comments local to nearby code and current behavior; update stale comments across touched files and never include numbered items (for example `// 1.`, `// 2.`), past profiling notes, Rust-internal names in `fixtures/`, or references to other files, external docs, catalog reproducer names, commits, tasks, earlier versions, or invented labels.
