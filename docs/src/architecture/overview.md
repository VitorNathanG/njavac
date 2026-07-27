# Architecture Overview

njavac is a Cargo workspace whose fixed facade compiles one supported Java source
to one Java 25 class file. Its defining contract is behavioral compatibility,
with exact reference output retained whenever practical. See the
[compatibility contract](../reference/compatibility-contract.md) for the promise
and [language support](../reference/language-support.md) for its input boundary.

This page describes the implementation that exists now. The
[architecture direction](../direction/architecture.md) describes the larger
destination; target responsibilities are not current modules unless this guide
says otherwise.

## Current pipeline

The stable library entry point is `crates/njavac/src/lib.rs::compile`:

```rust
pub fn compile(
    source: &str,
    source_file: &str,
) -> diagnostic::CompileResult<Vec<u8>>
```

It delegates to the fail-fast pipeline in
`crates/njavac-compiler/src/lib.rs::compile` and returns one class-file byte
vector. The [library API](../reference/library-api.md) owns the facade surface.
Public items inside unpublished workspace members are repository interfaces, not
stable external API.

```mermaid
flowchart LR
    Input["source: &str<br/>source_file: &str"]
    Lex["lexer::lex<br/>Vec&lt;Token&gt;"]
    Parse["parser::parse<br/>CompilationUnit + ExprArena"]
    Sema["sema::analyze<br/>Analysis"]
    subgraph Plan["codegen::plan"]
        direction TB
        Preflight["preflight"]
        Lower["lower constructor and methods"]
        Assemble["Emitter::finish per method"]
        Model["ClassPlan<br/>ClassFile + phase-1 ConstantPool"]
        Preflight --> Lower --> Assemble --> Model
    end
    Write["ClassFile::to_bytes<br/>phase-2 interning + serialization"]
    Bytes["Vec&lt;u8&gt;"]

    Input --> Lex --> Parse --> Sema --> Preflight
    Model --> Write --> Bytes
```

`codegen::generate` combines planning and serialization. `codegen::plan` exists
so the benchmark's phase observer can distinguish lowering from class-file
writing; it is not a general compilation IR.

## Contracts between stages

| Boundary | Producer guarantees | Consumer responsibility |
| --- | --- | --- |
| Source to lexer | UTF-8 Rust string and no source identity beyond the supplied text | Tokenize bytes, preserve token spans and starting lines, decode supported literals |
| Lexer to parser | Flat `Vec<Token>` ending in one `Eof` | Build source-faithful statement/class structure and stable expression IDs |
| Parser to sema | One `CompilationUnit`, an append-only `ExprArena`, declaration/name spans, statement lines | Validate the supported class shape, resolve locals and calls, assign result types and verifier-local snapshots |
| Sema to lowering | `Analysis` tied to the exact expression arena, one `MethodInfo` per accepted method | Consume local slots, attributed result and conversion facts, complete resolved invocations, and frame-local snapshots; choose physical lowering matching pinned output |
| Lowering to assembler | Chosen instruction sequence and forms, projected field/invocation stack values, label operations, source-line marks, and frame-local requests | Store symbolic records, allocate stable anchors, update the typed operand stack and word-count high water, snapshot frame stacks, consume pending lines, compact supported gotos, assign PCs once, resolve metadata, and encode instructions |
| Assembler to class-file writer | Final code bytes, `max_stack`, lines, and full frame snapshots | Select attribute encodings, complete ordered constant interning, and serialize the class |

The expression-arena identity check in
`crates/njavac-compiler/src/codegen.rs::plan` prevents an
`Analysis` from being paired accidentally with a different parsed unit. Method
counts are checked there as an internal invariant.

## Current ownership

| Area | Current authority | Detail |
| --- | --- | --- |
| Tokens and source syntax | `crates/njavac-compiler/src/lexer.rs`, `crates/njavac-compiler/src/parser.rs`, and `crates/njavac-compiler/src/ast.rs` | [Frontend](frontend.md) |
| Modeled subset checks, local identity, slots, and result types | `crates/njavac-compiler/src/sema.rs` and `crates/njavac-compiler/src/sema/` | [Semantics](semantics.md) |
| Expression and control-flow choices reconstructed from pinned output | `crates/njavac-compiler/src/codegen/lowering/` and `crates/njavac-compiler/src/codegen/condition.rs` | [Lowering](lowering.md) |
| Instruction layout and PC-bearing metadata | `crates/njavac-compiler/src/codegen/assembler.rs` | [Assembler and metadata](assembler-and-metadata.md) |
| Constant-pool order, attributes, and byte encoding | `crates/njavac-compiler/src/classfile.rs` and `crates/njavac-compiler/src/classfile/` | [Class file](classfile.md) |
| Independent structural inspection | `crates/njavac-classdump/src/` | [Class file](classfile.md#independent-class-reader) |
| Returned failures | `crates/njavac-compiler/src/diagnostic.rs` | [Diagnostics](../reference/diagnostics.md) |

The complete file-to-responsibility index is the
[repository map](../reference/repository-map.md).

## One class, two names

There are two independent naming paths in the current CLI:

```mermaid
flowchart TD
    Path["input path: dir/File.java"] --> Base["source basename: File.java"]
    Base --> Output["output path: File.class"]
    Base --> SourceFile["SourceFile: File.java"]

    Text["parsed source"] --> Decl["public class Declared"]
    Decl --> ThisClass["this_class: Declared"]
```

`crates/njavac/src/main.rs::compile_one` derives the destination filename from the
source basename, not from the parsed class declaration.
`crates/njavac-compiler/src/codegen.rs::plan` derives
`ClassFile::this_class` from `CompilationUnit.class.name`. The parser and sema do
not enforce that these names match. A mismatch can therefore write bytes whose
class identity is `Declared` into `File.class`; such input is outside the
supported contract.

The `source_file` library argument is metadata only. It supplies the
`SourceFile` attribute and does not choose `this_class` or an output path. See
the [library API](../reference/library-api.md).

## Byte-retention invariants

Reliable exact-byte retention depends on a few cross-layer rules:

- Syntax distinctions that affect javac output, especially parentheses and
  bracing, survive parsing until lowering has consumed them.
- Semantic local IDs and slots are reused downstream; lowering does not resolve
  a source name by text.
- Every emitted instruction passes through an `Emitter` typed emission entry
  point, which consumes a pending line and updates ordered stack state.
- Branches, labels, frame requests, and line events remain symbolic until the
  assembler's final layout.
- Constant-pool insertion order is append-only. Hash maps provide lookup and
  deduplication only; map iteration never determines bytes.
- Ordered attribute vectors drive both phase-2 interning and writing.
- Internal contradictions panic. Modeled source failures and deliberately
  unsupported input return one `Diagnostic`.

Exact local decision tables belong in the doc comments on functions such as
`constant::fold`, `ops::subint_narrow_op`, `CondItem::carry_prefix`,
`Emitter::compact_gotos`, and `writer::classify_frame`. They are intentionally
not copied into this guide.

## Known architectural gaps

The current boundaries are useful but incomplete:

- Most expression nodes have an `ExprId` but no expression span. Recursive
  semantic errors often use the enclosing statement span.
- Attribution records pinned semantic primitive constants for its own decisions,
  but `MethodInfo` does not yet retain them for lowering. Lowering
  evaluates the constant subtrees needed by its javac-shaped physical policies
  while using sema-selected types and conversions.
- `Emitter` tracks typed stack values during linear symbolic emission, but it does
  not yet compute full verifier state by control-flow dataflow.
- The class-file model is intentionally closed over the four attributes and
  constant kinds needed today.
- The compilation contract produces one byte vector and cannot represent
  multiple source inputs, generated classes, or several diagnostics.

The relevant pages document the exact impact of each gap. Active repair order
belongs to the project's active-work documentation, not to this current-state
overview.

## Target direction, not current behavior

The target architecture keeps the same one-way flow but strengthens each
boundary:

```mermaid
flowchart LR
    Sources["source set + source map"]
    Frontend["source-faithful syntax"]
    Attribution["symbols + types + conversions + flow"]
    JavaLower["javac-compatible Java lowering"]
    JVM["typed symbolic JVM assembly"]
    Plans["ordered class/artifact plans"]
    Serialize["class-file serialization"]

    Sources --> Frontend --> Attribution --> JavaLower --> JVM --> Plans --> Serialize
```

In that target, semantic attribution is the sole authority for Java meaning,
the assembler owns typed stack and verifier state, and the writer receives a
complete ordered plan without discovering semantic artifacts. A compilation
request returns an artifact set and diagnostics rather than one anonymous byte
vector. These are design goals from
[Architecture Direction](../direction/architecture.md), not promises made by the
current library.
