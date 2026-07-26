# Active Work

This page is the ordered infrastructure and confirmed-defect queue. Work proceeds
top to bottom. Completed work is deleted rather than retained as history.

Language-feature ordering lives in [Language Rungs](language-rungs.md). Unordered,
non-active improvements live in [Deferred Work](deferred-work.md). Target
boundaries live in [Architecture Direction](architecture.md).

## Open fuzzer findings

- **Keep minimized self-test artifacts coherent.**
  `crates/njavac-fuzz/src/bin/fuzz/minimize.rs::selftest` captures candidate
  bytes before minimization, recompiles the minimized program without retaining
  its candidate bytes, and then mutates the stale pre-minimization bytes for the
  structural `.diff`. The emitted minimized `.java` and `.diff` can therefore
  describe different compilations. Fix `selftest` to produce the `.diff` from
  the minimized recompilation's candidate bytes, with a regression that verifies
  both emitted artifacts describe the same minimized compilation.

## 1. Implicit narrowing range validation

Validate the folded value before accepting implicit constant assignment narrowing
to `byte`, `short`, or `char`. Reject an out-of-range constant instead of allowing
lowering to truncate it. Keep this separate from explicit casts and compound
assignment, which have different narrowing rules.

## 2. Complete attribution facts

Record conversions and promoted types selected during semantic attribution so
lowering does not recompute semantic expression results. Expand resolved
invocation facts to carry:

- Selected owner and member.
- Invocation kind.
- Descriptor.
- Parameter types.
- Return type.

Lowering must consume these facts without reconstructing library signatures. Do
not create a generic type arena, resolver environment, or source-type hierarchy
until a language rung gives each one a concrete responsibility.

## 3. Model the typed operand stack

Replace word-depth-only tracking with typed symbolic operand-stack state. Derive
field and invocation effects from modeled types or descriptors. Frame requests
must snapshot the assembler's current stack instead of receiving a separately
maintained manual vector.

This is the byte-preserving prerequisite for non-empty-stack boolean
materialization and the conditional-expression rung. Land it before changing the
accepted language.

## 4. Resume language rungs

After the preceding defects and infrastructure items are green, continue with the
ordered [language rungs](language-rungs.md). If a rung exposes another structural
prerequisite, add the correct tidy-first infrastructure item here and land it
separately from the feature. Do not preserve a flawed boundary to minimize the
change.
