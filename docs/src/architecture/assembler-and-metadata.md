# Assembler and Metadata

`crates/njavac-compiler/src/codegen/assembler.rs` owns symbolic per-method storage,
recording, branch-mode selection, and final layout. Lowering chooses the
instruction sequence, non-branch forms, and branch polarity, places labels, marks
source lines, and requests frame states; the assembler records those decisions
without performing Java lowering.
`crates/njavac-compiler/src/codegen/instruction.rs` defines the currently
reachable opcodes, exact physical instruction forms, and their typed primitive
stack effects.

## Symbolic instruction model

`Instruction` records a form already selected by lowering:

| Variant family | Encoded role |
| --- | --- |
| `Simple` | Operand-free opcode |
| `U8`, `U16` | Opcode with a fixed one- or two-byte operand |
| `WideLocal` | `wide` primitive load and store forms |
| `Iinc`, `WideIinc` | Narrow and `wide iinc` forms |
| `Field` | Constant-pool field operand; typed emission receives the resolved field value |
| `Invoke` | Constant-pool method operand; typed emission receives the resolved receiver, parameter, and result values |
| `Branch` | Conditional or unconditional opcode with symbolic `Label` target; final layout chooses its physical form |

There is no generic instruction-selection pass after recording. For example,
`ldc` versus `ldc_w` and a slot-0 short load versus an operand-bearing load have
already been decided. Branch width is the layout-owned exception because the
selected form depends on final target distance.

The symbolic coordinate types are deliberately distinct:

- `InstructionAnchor` identifies one recorded instruction and remains stable if
  another instruction is tombstoned.
- `CodePosition` identifies a boundary between instructions, including method
  end.
- `Label` identifies a binding that eventually resolves to a `CodePosition`.

Line events attach to anchors. Labels and frame requests attach to boundaries.

## Emission chokepoint

`Emitter::emit` is the only storage path that appends an instruction selected by
lowering. It performs four jobs atomically:

- Creates a stable instruction anchor.
- Consumes the pending source line into a line event, suppressing consecutive
  duplicate line values.
- Clears the transient `at_control_entry` marker.
- Applies the instruction's typed transfer and updates word-count `max_stack`.

Underflow, type mismatch, word-count overflow, and a live value at a statement or
method boundary are internal panics. Mutually exclusive boolean-materialization
paths restore an opaque emitter snapshot before continuing. This is directed
symbolic emission, not verifier dataflow analysis over a control-flow graph.

## Finalization

`Emitter::finish` owns the narrow probe, optional global fat retry, and one final
layout:

```mermaid
flowchart TD
    Stream["instructions + labels<br/>line events + frame requests"]
    Save["save original stream"]
    Compact["narrow goto compaction"]
    Probe["layout narrow PCs"]
    Choice{"all offsets fit i16?"}
    Restore["restore original stream<br/>remove unreachable gotos"]
    Layout["layout final narrow/fat PCs"]
    Targets["collect live branch target PCs"]
    Lines["resolve surviving line anchors"]
    Frames["sort, filter, deduplicate frames"]
    Encode["encode instructions"]
    Out["AssembledCode"]

    Stream --> Save --> Compact --> Probe --> Choice
    Choice -->|yes| Layout
    Choice -->|no| Restore --> Layout
    Layout --> Targets --> Frames
    Layout --> Lines
    Layout --> Encode
    Lines --> Out
    Frames --> Out
    Encode --> Out
```

### Goto compaction

`compact_gotos` computes reachability over the symbolic stream, threads branch
targets through unconditional gotos, and tombstones selected unconditional gotos
to a fixpoint. Narrow mode removes both unreachable and goto-to-next instructions.
Fat mode starts again from the saved original stream and removes only unreachable
gotos, retaining redundant goto-to-next forms observed in pinned output.
Tombstones preserve all original anchor and boundary indices.

This is a narrow javac-compatibility transform, not a general optimizer. Exact
preconditions and target-threading behavior live in the doc comments on
`compact_gotos`, `thread_from_position`, and `thread_target`.

### PC layout and encoding

`layout` assigns a `u32` PC to every original instruction index, adding length
only for live entries. A compacted narrow layout first tests every offset. If one
does not fit `i16`, the assembler restores the original stream and selects global
fat mode: every goto becomes `goto_w`, and every conditional becomes its inverse
over a following `goto_w`. Final layout includes those longer forms before the
65,535-byte JVM `Code` ceiling is enforced and metadata is narrowed to `u16`.

Encoding walks the same final stream and asserts that output positions and lengths
agree with layout. Fat conditional fallthroughs are new physical branch targets;
latent verifier-local snapshots recorded at conditional emission become frames
only in fat mode.

## Line numbers

Lowering calls `set_pending_line`; it does not immediately create a table row.
The next `emit` consumes that line. A later source mark can replace a line before
any instruction exists, which is required for code-free constructs.

During finalization, a line event attached to a tombstoned instruction is dropped.
Remaining anchors resolve through the final PC table. Consecutive duplicate line
values are suppressed both while recording and while resolving. The resulting
`Vec<(pc, line)>` becomes the method's `LineNumberTable`.

The boolean condition model carries additional code-free position provenance so
`gen_if` can decide whether to restore or preserve a pending line. That policy is
owned by [lowering](lowering.md#condition-lowering); the assembler only records
and resolves the resulting event.

## Stack-map requests

A frame request contains a symbolic `CodePosition`, a full verifier-local vector,
and the emitter's current operand stack projected to verifier types. Lowering
supplies locals by projecting sema's selected `FrameLocal` snapshot; it cannot
supply a separate stack vector. Fat conditional fallthrough requests snapshot the
post-test fallthrough stack through the same projection.

Finalization keeps a requested frame only if its final PC is a live branch target.
Requests are sorted by PC. Duplicate requests at one PC must carry identical
states; conflicting states are unconditional invariant failures. The assembler
returns full `StackFrame` snapshots, while the class-file writer chooses their
compact encoded forms.

## Typed stack model

The emitter retains an ordered stack of `StackValue`s plus its current word count.
Primitive values carry one of the four JVM computational types; references carry
their verifier name. Category-2 `long` and `double` values are one stack entry
with width two, so `max_stack` remains a word count while frame stack lengths
remain value counts.

`Instruction::stack_effect` centralizes typed transfers for fixed primitive
opcodes. Pool loads whose opcode does not identify their type, resolved fields,
and resolved invocations use explicit typed emitter entry points. Invocation
emission checks the receiver and parameter in JVM pop order and pushes its modeled
result. The implicit constructor tracks `UninitializedThis` on its straight-line
path; current frame forms deliberately do not serialize uninitialized values.

The emitter does not yet perform whole-method verifier dataflow or infer merges
from branch edges. Lowering restores opaque snapshots where its linear emission
crosses mutually exclusive paths, and conflicting frame states at one final PC
are unconditional invariant failures.

## Current encoding scope

Current limits follow the supported language: there are no switches and
therefore no alignment-sensitive instructions, no exception ranges, no local
variable ranges, and no uninitialized-object verification values.

## Target direction

The current assembler tracks a typed symbolic operand stack, consumes field and
invocation values projected from resolved types, snapshots its own stack at frame
sites, and performs javac-compatible branch-form selection during layout. Future
control-flow features must extend this state with whole-method merge and
uninitialized-object handling. Every PC-bearing structure remains symbolic until
the final instruction layout, including future exception handlers, local ranges,
type annotations, and uninitialized-object offsets.

The current single emission chokepoint, stable anchors, and ordered finalization
are foundations for that target rather than temporary APIs to replace wholesale.
