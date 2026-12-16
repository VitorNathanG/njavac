# njavac Manifesto and Architecture

`njavac` compiles a bounded Java 25 subset into JVM class files (major version 69). This document defines its compatibility contract, workspace boundaries, pipeline contracts, entry points, diagnostic model, and verification authority.

## Compatibility Contract

For every valid Java program inside [Language Support](LANGUAGE-SUPPORT.md) accepted by the configured reference compiler, `njavac` must emit a valid class file with equivalent observable behavior and deterministic bytes.

- Reference boundary: the GraalVM CE `25.0.2-graalce` Java 25 compiler and JVM pinned in `Dockerfile` (class-file major version 69). The JLS, JVMS, and OpenJDK sources define semantics and structural validity; the pinned `javac` and JVM serve as the differential oracle. Direct host JDK or Rust runs are not acceptance evidence.
- Behavioral equivalence: under the same supported source, filename, options, and environment, the emitted class must load, pass JVM verification, and produce the same termination, exception class and message, standard output, standard error, and reflection-visible structure when exposed by the supported subset.
- No byte-parity requirement: `njavac` chooses its own deterministic constant-pool order, instruction selection, branch layout, `LineNumberTable`, `StackMapTable` encoding, and attribute order. Different bytes with equivalent verified behavior pass.
- Determinism: repeated compilation of the same source set, compiler build, options, and environment must emit identical bytes. `HashMap` and `HashSet` iteration must never influence emitted bytes.
- Validity: every accepted program must emit structurally valid, verifier-clean bytecode even on unexecuted paths. Unsupported inputs must return a structured `Diagnostic` before class-file emission rather than silently producing invalid or wrong output; internal invariant failures remain panics.

## Workspace DAG and Pipeline

The workspace keeps an acyclic crate graph under `crates/`:

- `njavac-compiler`: self-contained compiler library (`lexer -> parser -> ast -> sema -> codegen -> classfile`).
- `njavac-observe`: persistent JVM execution observer protocol and worker driver (`tools/FuzzObserve.java`), including JDK 25 `java.lang.classfile` structural verification on candidate classes.
- `njavac`: stable library facade and CLI binary (`njavac-compiler`).
- `njavac-fuzz`: differential fuzzer and semantic obligation runner (`njavac`, `njavac-observe`).
- `njavac-benchmark`: fixture correctness runner and isolated performance/allocation harness (`njavac`, `njavac-compiler`, `njavac-observe`).

Inside `njavac-compiler`, lowering is direct and predictable from typed AST to symbolic JVM instructions to class bytes, with no SSA or generic optimizing IR:

- `lexer`: tokenizes UTF-8 source text, tracks byte spans and 1-based line numbers, and decodes supported literals.
- `parser`: builds one `CompilationUnit` and an append-only `ExprArena` preserving syntax needed downstream.
- `sema`: validates the supported class shape, resolves locals and `System.out.println` overloads, assigns types and local slots, folds compile-time constants, tracks definite assignment, and records verifier-local snapshots.
- `codegen`: lowers attributed methods to symbolic instructions, resolves labels and branch widths, tracks typed operand stacks and high water, assembles `LineNumberTable` and `StackMapTable` metadata, and plans the `ClassFile` (`CompilePhase::CodegenPlan`).
- `classfile`: manages deterministic constant-pool interning and serializes class bytes (`CompilePhase::ClassfileEmit`) without making Java semantic decisions.

## Library and CLI Entry Points

The facade entry point in `crates/njavac/src/lib.rs` is:

```rust
pub fn compile(source: &str, source_file: &str) -> diagnostic::CompileResult<Vec<u8>>
```

`source_file` supplies `SourceFile` attribute metadata only; `this_class` comes from the parsed `public class` declaration.

The CLI binary accepts:

```text
njavac [-d <directory>] <file.java> [<file.java> ...]
```

Each input file is compiled independently with no cross-file resolution. Output `.class` filenames are derived from the input basename (stripping `.java`) and placed in `-d` or beside the source. Exit status is `0` when every file succeeds, `1` if any file has an I/O error or returned diagnostic (continuing to later inputs after per-file failures), and `2` on invalid CLI syntax.

## Diagnostics Versus Panics

`crates/njavac-compiler/src/diagnostic.rs` defines `Diagnostic` with a half-open byte `Span`, `Severity`, `DiagnosticCode`, and message. The compiler stops at the first returned failure:

| Code | `DiagnosticCode` | `ErrorKind` | Role |
| --- | --- | --- | --- |
| `NJL0001` | `LexicalError` | `SyntaxError` | Lexical, comment, escape, or literal error |
| `NJP0001` | `ParseError` | `SyntaxError` | Grammar or token error |
| `NJS0001` | `SemanticError` | `SyntaxError` | Invalid type, name, assignment, or definite-assignment use |
| `NJP1001` | `UnsupportedSyntax` | `Unsupported` | Recognized out-of-subset statement or syntax form |
| `NJS1001` | `UnsupportedSemantic` | `Unsupported` | Parsed Java shape not modeled by semantic analysis |
| `NJC1001` | `UnsupportedCodegen` | `Unsupported` | Attributed shape refused by the current backend |

Diagnostics are rendered with byte-based column and caret positions. Internal contradictions and checked class-file limits (`code_length`, modified UTF-8) panic; unchecked `u16` counters (constant-pool slots and source lines) currently wrap in release builds or panic in debug builds rather than returning a structured diagnostic.

## Verification Model

All authoritative verification runs in Docker through `Makefile` (`make help`):

- `make fmt-check`, `make clippy`, and `make test`: pinned Rust formatting, workspace lints (`unsafe_code = "forbid"` on pure crates, `warnings = "deny"`, `clippy::all`, `todo`, `unimplemented`), workspace unit/integration tests, and fresh behavioral fixture correctness.
- `make correctness`: fresh behavioral check compiling fixtures with `javac` and twice with `njavac` (checking determinism) and executing both classes under JDK 25 `java.lang.classfile` structural verification and JVM verification through the persistent observer (supports `FILE=...` for one source).
- `make inspect FILE=...` and `make probe FILE=...`: disassemble one source compiled by `njavac` or reference `javac` via `javap -v -p`.
- `make test-full`: full deterministic repository gate combining workspace tests, fresh fixture correctness, benchmark instrumentation check, generator validity/coverage gate, exhaustive primitive semantic obligation gate, fixed multi-seed differential census, observer self-check, worker parity check, and fuzzer self-test.
- `make benchmark`: controlled single-core performance and allocation reporting kept separate from correctness gates.
