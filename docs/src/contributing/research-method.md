# Behavioral Research Method

njavac derives compatibility rules from Java specifications, valid reference
sources, and observable behavior of the configured `javac` and JVM. The JLS,
JVMS, and OpenJDK sources and documentation are valid authorities; the configured
reference compiler is the differential oracle for acceptance and behavior.

## Accepted evidence

Compatibility claims may be based on:

- JLS and JVMS rules for Java semantics and class-file validity.
- OpenJDK sources and documentation for Java/JVM behavior.
- Minimal source cases compiled by the configured Docker reference environment.
- Fixture behavioral checks through the observer with JVM verification enabled.
- Differential-fuzzer outputs and execution observations.
- Structural inspection and `javap` diagnostics, recognizing that they describe
  physical form rather than proving behavioral equivalence.

A host compiler, a different JDK build, intuition, or one isolated example is not
sufficient evidence for a reference-specific acceptance or behavior claim.

## Evidence labels

[Evidence and Confidence](../research/evidence.md) defines the canonical labels
and the registry convention. Apply those labels; do not redefine them here or
write an inferred or predicted claim as an unconditional fact.

## Complete the table first

One failing case identifies a symptom, not a rule. Before changing code, enumerate
the complete decision table reachable from the construct:

- Operand and result types.
- Constant and non-constant operands.
- Boundary values and encoded-width transitions.
- Both branch polarities and repeated negation.
- Grouped and ungrouped syntax where source shape can affect lowering.
- Top-level and nested contexts.
- Presence or absence of following arms, joins, and statements.
- Empty and non-empty operand-stack contexts when verifier state can differ.
- Attribute presence, absence, ordering, and constant-pool requirements.

The dimensions depend on the feature, but omission must be a reasoned conclusion,
not an accident. Boundary cells become fixtures; broader model evidence belongs in
tests or retained reference observations.

## Research loop

```mermaid
flowchart LR
    Question[State the behavior or validity question] --> Matrix[Enumerate dimensions]
    Matrix --> Reference[Check JLS/JVMS/OpenJDK and reference behavior]
    Reference --> Record[Record acceptance and observations]
    Record --> Model[Choose the smallest direct lowering rule]
    Model --> Predict[Write risky predictions and tests]
    Predict --> Verify[Run differential and verifier checks]
    Verify --> Fit{All observations explained?}
    Fit -->|No| Matrix
    Fit -->|Yes| Implement[Implement one rule]
```

Use repository targets rather than invoking `javac`, `javap`, or Docker manually:

```sh
make probe FILE=Probe.java
make src-diff FILE=Probe.java
make correctness FILE=fixtures/basics/Empty.java
```

`make probe` inspects the configured reference disassembly for diagnosis.
`make src-diff` compares both compilers' behavior, verification, and njavac
determinism on one source. See
[Differential debugging](../tooling/differential-debugging.md) for output
interpretation and `make help` for current syntax.

## Complex lowering models

Some rules are bounded opcode or conversion tables. Others involve interacting
state, such as condition chains, line-position propagation, verifier-frame
placement, synthetic naming, or generated-member ordering.

For a complex model:

1. Check in a focused fixture or test corpus rather than relying on terminal
   history.
2. Include sibling contexts that the first failure does not exercise.
3. Choose the smallest direct lowering state model that satisfies Java semantics
   and verifier validity.
4. Identify cases where competing models produce different behavior or validity.
5. Test those cases before implementation.
6. Document the final local rule at the decision function and link it to evidence.

If a new observation contradicts the model, stop the implementation cycle. Do not
add an exception until the complete corpus supports a revised model.

## Evidence durability

Fixtures and tests are the durable evidence for supported behavior. A regression
fixture should be minimal, named by the behavior it isolates, and safe to re-run
against the configured image. Record conclusions and relevant observations; avoid
committing huge incidental disassemblies when a small source and precise
observation are sufficient.

Fixtures and fuzzer scenarios have different jobs. A fixture guards a supported
behavior or deterministic regression. A scheduled fuzzer case exercises the same
compiler behavior routinely across the differential pipeline. Important edge cases
often belong in both, linked rather than explained twice. Raw files under
`fuzz-out/` are triage evidence, not durable tests.

## Reference sources and behavior

When JLS or JVMS rules determine behavior, implement the rule directly and cite the
relevant specification concept in local documentation. When the reference
compiler's acceptance or observable behavior is the deciding fact, retain a minimal
source and command that reproduces it. OpenJDK implementation sources may clarify
JVM or compiler behavior; they do not replace tests for njavac's own lowering and
verifier output.
