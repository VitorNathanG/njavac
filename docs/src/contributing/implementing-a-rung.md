# Implementing a Language Rung

A rung brings one new Java construct under the compatibility contract. It is not
complete when the parser accepts the obvious example; it is complete when every
agreed reachable case emits verifier-valid deterministic bytecode with equivalent
behavior, deliberate subsystem boundaries are rejected honestly, and the behavior
is regression-backed and documented.

## Place the work

Start from these authorities:

- [Language support](../reference/language-support.md) for the current boundary.
- [Language rungs](../direction/language-rungs.md) for feature order.
- [Active work](../direction/active-work.md) for infrastructure prerequisites.
- Relevant pages under [research](../research/evidence.md) for existing leads.
- [Architecture overview](../architecture/overview.md) for current module
  ownership.

Define the rung in terms of source forms and reachable contexts. Do not silently
exclude a case because its class-file consequences are larger than expected. If a
case needs an unbuilt subsystem, identify that boundary before implementation and
record the agreed refusal explicitly.

## Research before code

Follow the [behavioral research method](research-method.md). Build the complete
truth table from Java specifications and reference behavior, retain focused cases,
choose one direct lowering model, and test its risky predictions before modifying
compiler behavior.

Inspect at least these behavior and validity surfaces where relevant:

- Instruction selection and operand order.
- Constant folding and numeric conversion placement.
- Constant-pool kinds, values, deduplication, and encounter order.
- Stack depth, local slots, and verifier states.
- Branch topology, target layout, and wide-form boundaries.
- Attribute presence, order, and encoding.
- Line-number placement and source-shape effects.
- Synthesized classes, members, names, and ordering.
- Observable output, termination, exception class/message, and metadata effects.

These surfaces must be deterministic and valid. They do not need to match
`javac`'s bytes.

## Separate preparation

If the rung needs a structural change, use the [tidy-first workflow](workflow.md#tidy-first):

1. Make the behavior-preserving preparation needed to establish correct ownership
   and invariants.
2. Run fresh correctness against the existing corpus.
3. Keep the tidy independently committable.
4. Only then add language behavior.

Do not build distant generic infrastructure. Add only the responsibility triggered
by the rung, consistent with [Architecture direction](../direction/architecture.md).

## Implement through the pipeline

Preserve layer ownership:

```mermaid
flowchart LR
    Surface[Tokens and source-faithful syntax] --> Meaning[Semantic meaning and conversions]
    Meaning --> Lowering[Direct deterministic lowering]
    Lowering --> Physical[Symbolic instructions and metadata]
    Physical --> Encoding[Ordered class-file encoding]
```

The frontend preserves source distinctions needed by later phases. Semantic
analysis resolves meaning once. Lowering consumes semantic facts and selects
straightforward verifier-friendly instructions and metadata. The assembler owns
symbolic layout and metadata. The class-file backend serializes a complete ordered
plan without discovering Java semantics.

Do not recompute semantic facts in lowering, make the writer synthesize language
artifacts, or let hash iteration determine emitted order. Document a specific
lowering decision at the function that makes it. Prefer simple, fast compilation
and straightforward bytecode; introduce optimizations only with measured evidence.

## Refuse unsupported edges honestly

When an agreed rung boundary requires unavailable backend capability:

- Reject it before partial class-file emission.
- Return an `Unsupported` diagnostic, not invalid or behaviorally incorrect output.
- Keep internal assertions for states that should be impossible after validation.
- Add a test or fixture for the refusal when it is a significant boundary.
- Describe the boundary in [Language support](../reference/language-support.md).
- Track the enabling infrastructure in [Active work](../direction/active-work.md)
  if it is selected next.

A boundary is a technical contract, not a way to avoid completing the reachable
truth table.

## Add fixtures

Turn behavior and validity boundaries into focused fixtures under the appropriate
topical directory. Follow
[Fixtures and Snapshots](../tooling/fixtures-and-snapshots.md):

- Use a globally unique basename matching the public class.
- Keep each fixture focused on a behavior or validity edge.
- Expose observable effects for runtime semantics.
- Cover presence and absence cases for new attributes or structures.
- Cover encoding transitions, not only representative middle values.
- Explain non-obvious regression intent at the top of the fixture.

After fixture changes, refresh njavac snapshots before relying on the fast gate:

```sh
make record
```

`make record` performs the offline verification after recording. Run
`make correctness` for the fresh behavioral gate.

## Verify the rung

Use focused comparisons while developing, then run the complete gates:

```sh
make src-diff FILE=Probe.java
make fuzz
make test-full
```

Run `make fuzz-verify` after a JDK or javac-worker change and whenever the rung
reaches class-generation territory not previously exercised by that worker gate.
The full aggregate already includes deterministic worker and observer checks; run
their focused targets while debugging those surfaces. Use `make benchmark` only
when the cycle includes an authoritative performance claim.

The fuzzer must grow with the supported surface. Update generation, rendering,
minimization, and scope capabilities coherently; the current extension points
belong in [Fuzzing](../tooling/fuzzing.md) and code comments.

## Update authorities

In the same change:

- Move the public construct into [Language support](../reference/language-support.md).
- Remove or narrow its unimplemented research entry.
- Record system-level mechanics in the relevant architecture page.
- Record local lowering rationale at the decision function.
- Remove completed infrastructure from [Active work](../direction/active-work.md).
- Advance [Language rungs](../direction/language-rungs.md) without copying
  implementation detail into it.

Apply [Documentation policy](documentation-policy.md): move facts; do not leave a
completed copy in research and add another in current architecture.

## Definition of done

A rung is done only when:

- Its complete agreed surface is implemented or explicitly refused at a principled
  subsystem boundary.
- The chosen model explains the complete case matrix.
- Behavioral fixtures protect reproducible behavior and validity boundaries.
- Fresh Docker behavioral correctness passes for the full fixture suite.
- Differential fuzzing exercises the new surface without behavioral findings or
  verifier failures.
- Worker-specific gates pass when their contracts changed or expanded.
- Authoritative docs and local decision comments are current.
- Active planning entries completed by the rung are deleted.
- The cycle reflection has been presented before starting another rung.

When commits are authorized, keep preparatory tidies and behavior in separate
commits. Commit and push authorization is governed solely by
[Maintainer Workflow](workflow.md#commit-and-push-authority); completing a rung
does not authorize either action.
