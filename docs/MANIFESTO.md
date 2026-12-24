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

- `njavac-compiler`: self-contained compiler library (`lexer -> parser -> ast -> sema -> desugar -> codegen -> classfile`).
- `njavac-observe`: persistent JVM execution observer protocol and worker driver (`tools/Observe.java`). It compiles reference programs with the compiler of its own JDK, and runs programs of one or more classes. Each candidate class undergoes JDK 25 `java.lang.classfile` structural verification, and its access flags, supertypes, the name, descriptor, and access flags of every field, constructor, and method, and the exceptions that a method or constructor declares must equal those of the reference class (except `<clinit>`, which reflection cannot see). The same holds for its entries for nested and local classes, its nest, and its enclosing method. The order of the captured variables of a local class does not count. A class in which the reference compiler keeps the assertion status of an interface must have a field of the interface as its counterpart. Both sides link every class before `main` runs. A program ends when `main` returns or throws, or when it ends the JVM with an exit status. A candidate that calls a method whose effect outlives the program, such as `System.setProperty` or `Runtime.addShutdownHook`, is refused, because one JVM runs both sides.
- `njavac`: stable library facade and CLI binary (`njavac-compiler`).
- `njavac-benchmark`: fixture correctness runner, corpus runner, observer and boundary verification modes, and isolated performance/allocation harness (`njavac`, `njavac-compiler`, `njavac-observe`).

Inside `njavac-compiler`, lowering is direct and predictable from typed AST to symbolic JVM instructions to class bytes, with no SSA or generic optimizing IR:

- `lexer`: tokenizes supported source text, tracks byte spans and 1-based line numbers, and decodes supported literals.
- `parser`: builds one `Program` with the classes of all source units and an append-only `ExprArena`, preserving syntax needed downstream. A unit has its package, its imports, and its classes.
- `sema`: checks the class names and the name of a `public` class (JLS 25 §7.6), builds the class table that gives each source class an identifier, resolves the package and the imports of each unit to a scope for its class names and imported static members (JLS 25 §6.4.1, §7.5), resolves the superclass and the superinterfaces of each class on demand, collects the field, method, and constructor headers of all classes before it analyzes any body, checks overriding and plans bridge methods (JLS 25 §8.4.8), pre-resolves constant `final` fields, validates field initialization (JLS 25 §8.3.3 forward references and §16.8 and §16.9 blank `final` DA/DU), analyzes the instance field initializers and initializer blocks once for all constructors, resolves locals, fields, method and constructor overloads (including those of the classes that `library` reads and the inherited `Object` methods), assigns types, folds compile-time constants, tracks definite assignment, and collects the cases of each `switch`. The constants and bodies of a local class are analyzed where the code around declares it, and the variables that it captures are determined after all bodies. It knows no local slot, no verifier type, and no reachability of bytecode.
- `desugar`: decides the methods of each class file: the implicit constructor (JLS 25 §8.8.9), the declared constructors and methods, bridge methods, and `<clinit>()V` (`CompilePhase::Desugar`), and the synthetic field for assertions. It gives each body as steps over the syntax tree and its analysis, such as the storage of captured variables, a constructor call, the instance initializers behind the call of a superclass constructor (§12.5), and statements. When `codegen` reaches a string concatenation, it asks this stage how to split it into calls of `StringConcatFactory`: the operands, the recipe, and the constants of each call. Limits for the slots of the operands, the constants, and the bytes of the recipe determine where a new call starts. It reports no errors.
- `codegen`: emits the steps of each method as symbolic instructions, with a copy of the instance initializers in each constructor that runs them, whose local slots follow its parameters, and leaves out a `<clinit>()V` without code. It allocates local slots, resolves labels and branch widths, derives the reachability and the verifier types of locals and operand stacks from the instructions that it emits, including objects whose constructor has not run yet, writes class names from the class table, assembles `LineNumberTable` and `StackMapTable` metadata, and plans the `ClassFile` (`CompilePhase::CodegenPlan`).
- `classfile`: manages deterministic constant-pool interning and serializes class bytes (`CompilePhase::ClassfileEmit`) without making Java semantic decisions.
- `library`, beside the pipeline: reads the classes of every module from the image `lib/modules` of a JDK 25 and keeps what name resolution and type checking need. It finds the module of a package in the index of the image, and tells which packages a module exports to every other one. It also reads the class files in the directories and JAR files of a class path, with its own reader for ZIP archives and DEFLATE data. It lists each package of a directory and the entries of each JAR file once, and keeps no JAR file open. It imports no stage. `ast`, `sema`, `desugar`, and `codegen` use its records, and one walk gives the supertypes of its classes and of source classes, whose declarations `ast` keeps as the same records. `sema` finds the classes that a program names; `codegen` asks only for the supertypes of those. Each compilation numbers the classes it uses in the order of first use, so no output depends on the state of a shared `Library`.

## Library and CLI Entry Points

The facade entry points in `crates/njavac/src/lib.rs` are:

```rust
pub fn library_of(home: Option<OsString>, missing: &str) -> Library
pub fn compile(source: &str, source_file: &str, library: &Library) -> Result<Vec<CompiledClass>, CompileError>
pub fn compile_units(units: &[SourceUnit<'_>], library: &Library) -> Result<Vec<CompiledUnit>, CompileError>
```

`compile_units` compiles `SourceUnit { source, source_file }` values as one program and returns one `CompiledUnit { classes }` for each, in the order given; `compile` does the same for a single one. The classes are `CompiledClass { binary_name, bytes }` values in textual order, and none for a source without classes. A binary name has dots after its packages (JLS 25 §13.1). The bytes of a class do not depend on the order of the units. After any leading `/` or `\` path prefix, `source_file` must end in `.java`, and a `public` class must have that name without the suffix (JLS 25 §7.6; `NJS0001` otherwise). The basename populates the emitted `SourceFile` attributes. One error is returned, the first in this order of steps, each over all units in the order given: lexical analysis, syntax, class declarations, packages and imports, member headers, bodies, code generation, and class-file serialization; `CompileError::Source(UnitDiagnostic { unit, diagnostic })` names the unit that its spans refer to. `CompileError::Library` reports a JDK or a class file that is missing, one of these or a JAR file that is unreadable, malformed, or unsupported, and a class of the class path whose supertype the source files declare. It has no code and no position in the source.

`library_of` takes the directory of a JDK and opens no file. Without a directory, or with an empty one, a program that needs a JDK class fails with the reason `missing`. The image is opened when the first class or package of the JDK is needed, and a program that uses no library class, named package, or import compiles without a JDK. `Library::with_class_path` adds directories with class files and JAR files, which must not change while the `Library` is in use. A `Library` keeps the classes it has decoded and can be shared by compilations and threads. It reads files with positional reads, which are available on Unix systems only.

The CLI binary accepts:

```text
njavac [--system <jdk>] [-cp <path>] [-d <directory>] <file.java> [<file.java> ...]
```

The classes of the JDK are read from the directory given with `--system`, else from `JAVA_HOME`; an empty `JAVA_HOME` counts as unset. If a program needs such a class and no usable JDK 25 is given, the command fails with the reason, and with the path if one was given.

The class path is that of the last `-cp`, `-classpath`, or `--class-path` (also `--class-path=<path>`), else that of the variable `CLASSPATH`. Its entries are directories with class files and JAR files, separated by `:`. An entry `dir/*` or `*` stands for the files in that directory whose names end in `.jar` or `.JAR` and have no colon, in the order of their names. An empty entry stands for the current directory, and so does an empty or absent class path. Entries that do not exist are ignored, and so are other files unless their names end in `.jar` or `.zip`, in any case.

The files of one command are compiled together as one program. An input with the real directory and the file name of an earlier one is skipped. The `-d` directory is created first, and nothing else happens if that fails. If any file cannot be read, each such file is reported and nothing is compiled. After an error, no class file is written or removed. Otherwise the class files of earlier runs with the names of the new ones are removed, and every class is written. With `-d`, the class `a.b.C` goes to `a/b/C.class` below the directory, whose missing package directories are created; without it, to `C.class` beside its source. Two classes with one path are an error before a file is removed or written. A run never replaces a class file that it wrote. The first failure to remove or write a file ends the run; files already removed or written stay so, and a file whose writing failed can be incomplete. Exit status is `0` on success, `1` on any of these failures, and `2` on invalid CLI syntax.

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

- `make test`: full local compiler validation in the pinned Rust 1.95.0 and GraalVM CE 25.0.2 dev container, running Rust formatting checks, workspace clippy lints (`unsafe_code = "forbid"` on pure crates, `warnings = "deny"`, `clippy::all`, `todo`, `unimplemented`), workspace unit/integration tests, and `--verify-all` (fresh fixture correctness, with each fixture compiled on its own, against `javac` and JVM `-Xverify:all` with two-run determinism and `java.lang.classfile` structural verification, the corpus, observer self-verification, generated boundary-program verification, and instrumentation verification). A fixture is one source file, or a directory that contains a source file with its own name; the files below such a directory compile together, in path order in the first run and in reverse order in the second. Supports `FILE=...` for one fixture and `TEST=...` for filtered Rust tests.
- `make corpus`: only the programs below `corpus/` that the compilers refuse or treat differently; `FILE=...` selects one case or a directory of them. A case has the form of a fixture. Its directory states what each compiler must do, and a marker at the end of a line where a compiler reports its error. Every file must belong to a case:
  - `corpus/refused`: both compilers refuse the program. A marker such as `// error: NJS0001`, with any code that ends in `0001`, ends the line where `njavac` reports its only error, with this code, and the reference compiler its first one.
  - `corpus/unsupported`: a valid program outside the subset. `njavac` refuses it at such a marker with any code; the reference compiler accepts it.
  - `corpus/divergences`: a program for a bug of the reference compiler. Either `njavac` refuses it at an error marker and the reference compiler accepts it, or a file with the same name and the extension `.out` has the output that only `njavac` gives. `// javac: error` then ends the line where the reference compiler reports its first error, and `// javac: crash` ends a line of a program on which it crashes; without them, that compiler accepts the program, which must fail or print something else.
- `make fmt`: formats all Rust code through the pinned Docker toolchain.
- `make ci`: hermetic release build and full `--verify-all` verification matching GitHub Actions without reusing local dev cache volumes.
- `make inspect FILE=...` and `make probe FILE=...`: disassemble one source, or all sources below one directory, compiled by `njavac` or reference `javac` via `javap -v -p`.
- `make benchmark`: controlled single-core release performance and allocation reporting in the isolated `acceptance` image, kept separate from correctness gates.
