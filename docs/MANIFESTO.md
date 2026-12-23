# njavac Manifesto and Architecture

`njavac` targets a complete Java 25 to JVM bytecode compiler in Rust emitting verified, deterministic class files (major version 69), excluding JSR 269 annotation processing (`javax.annotation.processing` / `-processor`) and `--enable-preview` preview features. It is developed incrementally from the currently implemented subset in [Language Support](LANGUAGE-SUPPORT.md). This document defines its compatibility contract, workspace boundaries, pipeline contracts, entry points, diagnostic model, and verification authority.

## Compatibility Contract

For every valid Java 25 program inside [Language Support](LANGUAGE-SUPPORT.md), `njavac` must emit a valid class file with JLS/JVMS-compliant observable behavior and deterministic bytes.

- Normative specification and reference oracle: JLS 25 and JVMS 25 define semantics and structural validity. The GraalVM CE `25.0.2` Java 25 compiler and JVM pinned in `Dockerfile` (class-file major version 69) serve as the differential oracle. Whenever a confirmed reference `javac` bug violates JLS 25 or JVMS 25, `njavac` follows JLS/JVMS 25 and records the divergence in [Known `javac` Bugs](JAVAC-BUGS.md). Direct host JDK or Rust runs are not acceptance evidence.
- Behavioral equivalence: under the same supported source, filename, options, and environment, the emitted class must load, pass JVM verification, and produce the same termination, exception class and message, standard output, standard error, and reflection-visible structure as the reference JVM (modulo documented reference `javac` bugs in [Known `javac` Bugs](JAVAC-BUGS.md)). The differential observer disables JEP 358 bytecode-decompiled `NullPointerException` messages via `-XX:-ShowCodeDetailsInExceptionMessages` so equivalence depends on JLS/JVMS semantics rather than synthetic local slot numbers, while explicit exception messages and other JVM-generated messages remain compared verbatim.
- Permanent scope exclusions: JSR 269 annotation processing (`javax.annotation.processing`, `-processor`) and `--enable-preview` preview features are outside scope. Java annotation syntax, compile-time annotation checks, and bytecode annotation metadata remain in scope.
- No byte-parity requirement: `njavac` chooses its own deterministic constant-pool order, instruction selection, branch layout, `LineNumberTable`, `StackMapTable` encoding, and attribute order. Different bytes with equivalent verified behavior pass. The one constraint on `LineNumberTable` is observable: every stack-trace frame of an uncaught exception must name the same class, method, file, and source line as under the reference compiler, except for the differences listed in [Known Issues](KNOWN-ISSUES.md). The frames of a `VirtualMachineError`, such as `StackOverflowError`, are outside this constraint and are not compared, because they can vary between runs of the same class.
- Determinism: repeated compilation of the same source set, compiler build, options, and environment must emit identical bytes. `HashMap` and `HashSet` iteration must never influence emitted bytes.
- Validity: every accepted program must emit structurally valid, verifier-clean bytecode even on unexecuted paths. Unsupported inputs must return a structured `Diagnostic` before class-file emission rather than silently producing invalid or wrong output; internal invariant failures remain panics.

## Workspace DAG and Pipeline

The workspace keeps an acyclic crate graph under `crates/`:

- `njavac-compiler`: self-contained compiler library (`lexer -> parser -> ast -> sema -> codegen -> classfile`).
- `njavac-observe`: persistent JVM execution observer protocol and worker driver (`tools/Observe.java`). It compiles reference programs with the compiler of its own JDK, and runs programs of one or more classes. Each candidate class undergoes JDK 25 `java.lang.classfile` structural verification, and its access flags, supertypes, and the name, descriptor, and access flags of every field, constructor, and method must equal those of the reference class (except `<clinit>`, which reflection cannot see). Both sides link every class before `main` runs.
- `njavac`: stable library facade and CLI binary (`njavac-compiler`).
- `njavac-benchmark`: fixture correctness runner, observer and boundary verification modes, and isolated performance/allocation harness (`njavac`, `njavac-compiler`, `njavac-observe`).

Inside `njavac-compiler`, lowering is direct and predictable from typed AST to symbolic JVM instructions to class bytes, with no SSA or generic optimizing IR:

- `lexer`: tokenizes supported source text, tracks byte spans and 1-based line numbers, and decodes supported literals.
- `parser`: builds one `CompilationUnit` and an append-only `ExprArena` preserving syntax needed downstream.
- `sema`: checks the class names and the name of a `public` class (JLS 25 §7.6), builds the class table that gives each source class an identifier, collects the field, method, and constructor headers of all classes before it analyzes any body, pre-resolves constant `final` fields, validates field initialization (JLS 25 §8.3.3 forward references and §16.8 and §16.9 blank `final` DA/DU), analyzes the instance field initializers and initializer blocks once for all constructors, resolves locals, fields, method and constructor overloads (including the inherited `Object` methods), and `System.out.println`/`print` overloads (with JLS 25 §6.5.2 shadowing), assigns types and local slots, folds compile-time constants, tracks definite assignment, and records verifier-local snapshots.
- `codegen`: lowers attributed fields, constructors (each one that calls the superclass constructor gets its own copy of the instance initializers, with their local slots after its parameters), methods, and optional `<clinit>()V` to symbolic instructions, resolves labels and branch widths, tracks typed operand stacks and high water, including objects whose constructor has not run yet, writes class names from the class table, assembles `LineNumberTable` and `StackMapTable` metadata, and plans the `ClassFile` (`CompilePhase::CodegenPlan`).
- `classfile`: manages deterministic constant-pool interning and serializes class bytes (`CompilePhase::ClassfileEmit`) without making Java semantic decisions.

## Library and CLI Entry Points

The facade entry point in `crates/njavac/src/lib.rs` is:

```rust
pub fn compile(source: &str, source_file: &str) -> diagnostic::CompileResult<Vec<CompiledClass>>
```

The result has one `CompiledClass { binary_name, bytes }` for each class of the source, at least one, in textual order. After any leading `/` or `\` path prefix, `source_file` must end in `.java`, and a `public` class must have that name without the suffix (JLS 25 §7.6; `NJS0001` otherwise). The basename populates the emitted `SourceFile` attributes.

The CLI binary accepts:

```text
njavac [-d <directory>] <file.java> [<file.java> ...]
```

Each input file is currently compiled independently with no cross-file resolution (multi-file compilation and classpath resolution are planned in [Roadmap](ROADMAP.md)). An input with the real directory and the file name of an earlier one is skipped. Every class is written to `<ClassName>.class` in `-d` or beside the source, after all inputs are compiled. The class files of earlier runs with these names are removed first, and a run never replaces a class file that it wrote: an input whose class would do so fails there, and keeps the files that it has already written. Exit status is `0` when every file succeeds, `1` if any file has an I/O error, a returned diagnostic, or a refused class file (continuing with the other inputs), and `2` on invalid CLI syntax.

## Diagnostics Versus Panics

`crates/njavac-compiler/src/diagnostic.rs` defines `Diagnostic` with a half-open byte `Span`, `Severity`, `DiagnosticCode`, and message. The compiler stops at the first returned failure:

| Code | `DiagnosticCode` | `ErrorKind` | Role |
| --- | --- | --- | --- |
| `NJL0001` | `LexicalError` | `SyntaxError` | Lexical, comment, escape, or literal error |
| `NJP0001` | `ParseError` | `SyntaxError` | Grammar or token error |
| `NJS0001` | `SemanticError` | `SyntaxError` | Invalid type, name, assignment, or definite-assignment use |
| `NJC0001` | `CodegenError` | `SyntaxError` | Permanent JVMS class-file or code-generation hard limit exceeded |
| `NJP1001` | `UnsupportedSyntax` | `Unsupported` | Recognized out-of-subset statement or syntax form |
| `NJS1001` | `UnsupportedSemantic` | `Unsupported` | Parsed Java shape not modeled by semantic analysis |
| `NJC1001` | `UnsupportedCodegen` | `Unsupported` | Attributed shape refused by the current backend |

Diagnostics are rendered with byte-based column and caret positions. Crossing permanent JVMS hard limits (`code_length`, `constant_pool_count`, Modified UTF-8 length, `max_stack`, `max_locals`, table counts, and attribute lengths) returns a structured `NJC0001` diagnostic rather than panicking, wrapping, or truncating silently; internal compiler contradictions remain panics.

## Verification Model

All authoritative verification runs in Docker through `Makefile` (`make help`):

- `make test`: full local compiler validation in the pinned Rust 1.95.0 and GraalVM CE 25.0.2 dev container, running Rust formatting checks, workspace clippy lints (`unsafe_code = "forbid"` on pure crates, `warnings = "deny"`, `clippy::all`, `todo`, `unimplemented`), workspace unit/integration tests, and `--verify-all` (fresh fixture correctness, with each fixture compiled on its own, against `javac` and JVM `-Xverify:all` with two-run determinism and `java.lang.classfile` structural verification, observer self-verification, generated boundary-program verification, and instrumentation verification). Supports `FILE=...` for one fixture and `TEST=...` for filtered Rust tests.
- `make fmt`: formats all Rust code through the pinned Docker toolchain.
- `make ci`: hermetic release build and full `--verify-all` verification matching GitHub Actions without reusing local dev cache volumes.
- `make inspect FILE=...` and `make probe FILE=...`: disassemble one source compiled by `njavac` or reference `javac` via `javap -v -p`.
- `make benchmark`: controlled single-core release performance and allocation reporting in the isolated `acceptance` image, kept separate from correctness gates.
