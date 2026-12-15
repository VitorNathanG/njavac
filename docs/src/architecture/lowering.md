# Lowering

Lowering turns an attributed current-subset AST into exact physical JVM
instruction choices and an ordered class-file model. It is deliberately
driven by pinned black-box output rather than acting as a generic optimization
layer.

The facade `crates/njavac-compiler/src/codegen.rs` owns class planning. The
implementation is split between reusable policy modules and
`crates/njavac-compiler/src/codegen/lowering/`:

| Source | Responsibility |
| --- | --- |
| `crates/njavac-compiler/src/codegen/preflight.rs` | Reject attributed frontend shapes the backend cannot represent safely |
| `crates/njavac-compiler/src/codegen/constant.rs` | Primitive folding queries and constant conversions reconstructed from pinned output |
| `crates/njavac-compiler/src/codegen/condition.rs` | Pure `CondItem` state used by boolean lowering |
| `crates/njavac-compiler/src/codegen/ops.rs` | Opcode-family and conversion selection helpers |
| `crates/njavac-compiler/src/codegen/stack.rs` | Java type to JVM computational operand-stack value projection |
| `crates/njavac-compiler/src/codegen/lowering.rs` | Method context, implicit constructor, descriptors, frame-local projection |
| `crates/njavac-compiler/src/codegen/lowering/body.rs` | Statements, values, calls, assignments, and compound forms |
| `crates/njavac-compiler/src/codegen/lowering/condition.rs` | Conditions, short-circuit chains, `if`, and boolean materialization |
| `crates/njavac-compiler/src/codegen/lowering/emit.rs` | Constant/load/store/conversion physical-form emission |

## Planning sequence

`codegen::plan` verifies that the `Analysis` belongs to the unit's expression
arena and method list. It then performs this sequence:

```mermaid
flowchart TD
    Inputs["CompilationUnit + Analysis + source_file"]

    subgraph CodegenPlan["codegen::plan"]
        Identity["arena and method identity checks"]
        Preflight["preflight_codegen"]
        CP["ConstantPool::new"]
        Init["gen_init"]
        InitAsm["Emitter::finish"]
        Methods["gen_method for each method"]
        MethodAsm["Emitter::finish for each method"]
        CF["ClassFile::new"]
        Plan["ClassPlan { ClassFile, ConstantPool }"]
        Return["return ClassPlan"]
        Identity --> Preflight --> CP --> Init --> InitAsm --> Methods --> MethodAsm --> CF --> Plan --> Return
    end
    Inputs --> Identity
```

`ClassPlan::to_bytes` runs only after `codegen::plan` returns; it is not nested in
planning. Each constructor or source method is fully assembled by its own
`Emitter::finish` before `ClassFile::new` builds the ordered class model.

Preflight runs before constant interning or instruction recording. A returned
`NJC1001` therefore cannot leave a partially observable plan. The one current
preflight refusal retains the staged language boundary for branch-valued boolean
materialization while another operand-stack value is live; typed assembly is now
capable of preserving that base stack, but enabling the source behavior belongs
to its separate language rung. Examples and the public boundary are documented in
[language support](../reference/language-support.md#conditions-and-boolean-values).

## Class and method shape

Current planning always emits:

- A public class with `ACC_SUPER`, parsed `this_class`, and implicit
  `java/lang/Object` superclass.
- A generated public `<init>()V` first.
- The accepted public static `main` after the constructor.
- No fields or interfaces.
- One `SourceFile` class attribute using the library's `source_file` argument.

`gen_init` emits `aload_0`, consumes sema's resolved superclass invocation, and
returns. `gen_method` builds its descriptor from parsed parameter and return
`Type`s, lowers statements in order, and appends a `return` carrying the method
closing-brace line.

The plan is not yet a compilation-level artifact graph. `ClassPlan` is an opaque
pair of `ClassFile` and the phase-1 `ConstantPool`, sufficient for one class.

## Value lowering

`Gen` holds the phase-1 constant pool, one `MethodInfo`, the expression arena, an
`Emitter`, and the currently selected sema-owned verifier-local snapshot. Every
physical instruction goes through a typed emitter entry point. Lowering can hold
an opaque stack snapshot while emitting mutually exclusive paths, but it cannot
construct frame operand-stack vectors.

Value lowering distinguishes:

- Constants that can be loaded directly in the target or promoted type.
- Local and compound expressions emitted structurally.
- String literals, which are only values at resolved `println` call sites.
- Branch-valued booleans, which require condition lowering and possible 0/1
  materialization.

Assignments consume the statement's attributed conversion, folding a constant
directly to the selected target type or emitting its runtime physical form.
Binary operations consume attributed operand conversions and promoted type, then
emit the left operand and its widening before the right operand. This preserves
the pinned output's instruction and pool encounter order. Shift distance lowering
is separate because the JVM consumes an `int` distance even when attribution
retains a `long` right operand.

Compound assignment has a selected `iinc`, `wide iinc`, or general
load/operate/narrow/store form. The exact delta boundaries and int-family
normalization rules live in the doc comments on
`constant::int_additive_const_delta`, `constant::int_delta_magnitude`, and
`Gen::gen_compound`; this guide does not duplicate their truth tables.

## Constant folding

There are two related lowering queries in
`crates/njavac-compiler/src/codegen/constant.rs`:

- `fold` evaluates a maximal primitive constant subtree for Java constant-value
  and short-circuit-aware policy decisions.
- `lowering_const` requires the complete logical subtree to be available as a
  lowering immediate. Value generation, operand conversion, condition-item
  construction, and codegen preflight use it when deciding whether an expression
  can become one direct constant load.
- `code_free_cond` recognizes a condition whose shortcut verdict requires no
  instructions even though its dead operand prevents complete-subtree folding.
  `branchless_bool_value` extends that decision through non-deciding logical
  prefixes to final reusable linear values. Preflight and boolean value lowering
  share it to allow a final `0`/`1` over a live stack without admitting a branch,
  target, frame, or materialization diamond.

Keeping these concepts separate preserves observable history for grouped,
negated, or cast logical expressions even when runtime semantics are statically
known. Folding uses attributed promoted types and conversion targets with wrapping
integer behavior, IEEE-754 operations, primitive casts, and Java shift masking.
Pool insertion later canonicalizes NaN payloads; folding itself keeps ordinary
Rust floating values.

The precise exceptional and boolean cases are documented beside `fold_impl`.
They should be changed only with a complete black-box corpus, not summarized into
a second algorithm here.

## Condition lowering

`Gen::gen_cond` lowers a boolean expression to `CondItem` rather than immediately
materializing an integer. A condition item carries a deciding operation or static
verdict, pending true and false chains, whether an existing stack value can be
reused, origin/materialization state, and code-free source-position provenance.

```mermaid
flowchart LR
    Expr["boolean ExprId"] --> Cond["gen_cond"]
    Cond --> Item["CondItem"]
    Item --> If["gen_if<br/>resolve to arms/join"]
    Item --> Value["gen_bool_value<br/>reuse, constant, or diamond"]
    If --> Labels["symbolic labels + frame requests"]
    Value --> Labels
```

Comparisons evaluate promoted operands and leave a pending true-polarity branch
test. `&&` and `||` resolve only the chain that must enter the right operand and
merge the other chain. Dead right operands contribute no code or metadata.
Parentheses, negation, and boolean casts transform explicit `CondItem` state where
black-box comparisons show their history changes materialization or source
positions.

`gen_if` consumes a condition item as control flow. A code-free static verdict
emits only the live arm and generally restores the previous pending line.
`gen_bool_value` consumes it as a value, either reusing a plain 0/1, loading a
static 0/1 after residual chains, or emitting the true-first materialization
diamond.

The detailed provenance transitions belong to doc comments in
`crates/njavac-compiler/src/codegen/condition.rs` and the consumers in
`crates/njavac-compiler/src/codegen/lowering/condition.rs`. They are intentionally not reproduced as a
state table here.

## Semantic facts consumed

Lowering consumes these semantic authorities:

- Local occurrence to `LocalId`, declared primitive type, and physical slot.
- `max_locals`.
- Expression result `Type`, operand conversions, and promoted operation type.
- Assignment and compound-assignment conversions.
- Statement entry and exit verifier-local snapshots.
- Complete receiver-field and invocation facts, including descriptors, parameter
  and return types, and argument conversions.
- The implicit superclass-constructor invocation.

Lowering maps semantic conversions to exact JVM instruction sequences and applies
the pinned compiler's folding policy. It evaluates constant subtrees for that
policy but does not select Java operand promotion, assignment conversion, or
library signatures.

## Handoff to assembly and class writing

Lowering selects exact instruction forms such as short local opcodes, `ldc`
width, branch polarity, and `iinc` form, and it drives label placement, pending
source-line updates, and frame requests. The assembler must not replace a chosen
instruction or topology with an equivalent encoding. It owns symbolic storage and
stable anchors, pending-line consumption, typed stack transitions and
frame-stack snapshots, supported goto compaction, final layout,
metadata resolution, and byte encoding. See
[assembler and metadata](assembler-and-metadata.md).

Pool operands are interned while lowering encounters their instructions. That is
phase 1 of pool ordering. Structural constants are added later by the
[class-file writer](classfile.md#two-phase-constant-pool-ordering).

## Target direction

Lowering receives attributed syntax and emits ordered class/method plans plus
symbolic instructions. It does not resolve names, infer result types, or
reconstruct invocation descriptors. Feature-specific
lowering files appear only when a real language feature gives them a substantial
responsibility; there is no planned generic SSA or optimizer layer.
