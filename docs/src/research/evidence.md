# Evidence and Confidence

The research pages preserve the project's broad Java 25 survey and behavior leads
for language that njavac does not yet support. They are a research queue, not a
promise of syntax acceptance and not an exhaustive account of Java 25.

Current accepted behavior is authoritative only in
[Language Support](../reference/language-support.md). The reference compiler and
behavioral compatibility boundary is defined by the
[Compatibility Contract](../reference/compatibility-contract.md).

## Confidence labels

Every research claim uses one of these labels:

| Label | Meaning |
| --- | --- |
| **[S] Specification-backed** | The JLS, JVMS, or another authoritative Java specification defines the stated rule. |
| **[O] Observed reference** | A retained minimal source and replay command show the configured reference compiler or JVM producing the stated acceptance or observable behavior. |
| **[T] Tested behavior** | A checked-in fixture, unit test, or fuzzer scenario verifies njavac's emitted class validity, behavior, or determinism for the stated case. |
| **[I] Inferred** | One explicit rule explains a complete documented observation matrix. |
| **[P] Predicted** | An inferred rule predicts the result, but that result has not been independently tested or observed. |
| **[U] Unverified** | A useful report, hypothesis, or concern lacks durable evidence and must be verified before implementation. |

An isolated manual experiment is not promoted to **[O]** unless its input and
relevant observations are retained. Specifications establish Java semantics and
legal class-file forms; the configured reference establishes its own acceptance
and observable behavior. Byte-level disassembly can describe physical form, but it
does not by itself prove behavioral equivalence.

## Status of the migrated survey

The **[U]** leads came from the former root `README.md` coverage survey introduced
by the git-history entry titled
`Document the Java 25 language surface still to implement`. That survey reported
manual checks with throwaway programs against the then-configured compiler. Neither
the source cases nor their output records were retained. The maintainer-guide
migration preserved the leads but lowered their confidence to **[U]**. This
records provenance without treating a commit hash, unretained terminal work, or
the former page as current evidence.

Research pages may contain many **[U]** rows and no **[O]** row for a distant
feature. That accurately distinguishes a survey lead from evidence ready to drive
implementation.

## Research map

| Topic | Page | Scope |
| --- | --- | --- |
| Structural consequences | [Class-file impact](classfile-impact.md) | Frames, pool kinds, attributes, bootstrap methods, and cross-cutting byte hazards |
| Values and operations | [Values and expressions](values-and-expressions.md) | Literals, references, arrays, calls, operators, lambdas, and concatenation |
| Statements | [Control flow](control-flow.md) | Loops, switch families, abrupt completion, exceptions, synchronization, and scopes |
| Program declarations | [Declarations and types](declarations-and-types.md) | Members, inheritance, nested types, interfaces, enums, records, annotations, and generics |
| Source-set structure | [Compilation units](compilation-units.md) | Packages, imports, multiple outputs, local types, package info, and modules |
| Recent language | [Modern Java](modern-java.md) | Java 8 through Java 25 headline features and preview stamping |

The map is intentionally broad but not exhaustive. Missing Java grammar or
class-file behavior must not be interpreted as cheap, without a dedicated class-file trace, or covered.

## Evidence registry

The registry currently contains fixtures and njavac snapshots. There is no
checked-in reference corpus, so no future-language claim on the research pages is
currently **[O]**, **[I]**, or **[P]**.

| Evidence ID | Kind | Location | Canonical replay |
| --- | --- | --- | --- |
| `fixtures/current-support` | Behavioral regression fixtures and njavac determinism snapshots | `fixtures/` | `make correctness` and `make verify` |

The fixture suite is durable **[T]** evidence for supported behavior and njavac
determinism. `make correctness` compiles each fixture with the configured `javac`
and njavac, checks njavac determinism, inspects the candidate class structure, and
compares verified execution observations. Its topical areas are:

- `basics/`
- `branches/`
- `compound-assign/`
- `conversions/`
- `folding/`
- `literals/`
- `operators/`
- `println/`
- `scopes/`
- `types/`

Fixtures guard support; focused tests and scheduled fuzzer cases justify a
lowering model. A boundary case can belong in both, but the prose conclusion should
have one home and link to the evidence rather than duplicating a disassembly.

## Evidence record

A durable behavioral fixture or test should record:

- The question and competing hypotheses.
- Java specification or reference behavior that decides the case.
- Minimal source inputs and the repository command surface used.
- Observable behavior, verifier result, or deterministic snapshot expectation.
- Dimensions covered and intentionally omitted.
- Observations, inferred rule, risky predictions, and independent checks.
- Fixture links for supported boundary cases.

Useful dimensions include operand/result types, constants versus locals, encoding
boundaries, branch polarity, grouping, nesting, empty versus non-empty stack,
attribute presence/order, constant-pool order, and generated-artifact order.

Apply the canonical [behavioral research loop](../contributing/research-method.md#research-loop)
when creating or revising a fixture or model. If an observation contradicts the
current model, stop and rebuild the model from the complete case set rather than
stacking local exceptions onto a disproven explanation.

## Reference evidence boundary

Allowed evidence includes JLS/JVMS rules, OpenJDK sources and documentation,
minimal cases compiled by the configured reference environment, structural
inspection and disassembly diagnostics, fixture behavioral checks, and differential
fuzzer observations. Host Java output, intuition, or one unretained example are not
authorities for acceptance or compatibility. Identical class-file bytes with `javac` are
not an evidence requirement or a supported-behavior goal.
