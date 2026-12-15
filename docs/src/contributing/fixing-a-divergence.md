# Fixing a Divergence

A behavioral divergence for an agreed supported program is a compatibility defect
when either class is invalid or relevant behavior differs. Byte differences
between `javac` and njavac are not defects by themselves. Work one independently
reproducible signature through completion before starting another.

## Classify the finding

Findings can originate from a fixture, `src-diff`, structural inspection, or the
differential fuzzer. Preserve the distinction between:

| Outcome | Maintainer interpretation |
| --- | --- |
| Both accept, observations differ | Observed-behavior defect. |
| Candidate class fails inspection or JVM verification | Validity defect. |
| Repeated njavac compilations differ | Determinism defect. |
| Both accept, observations match, bytes differ | Expected under the behavioral contract; no defect. |
| javac accepts, njavac returns `Unsupported` | Coverage finding when the input is inside the agreed support contract. |
| javac accepts, njavac returns a syntax diagnostic | Invalid candidate rejection. |
| javac accepts, njavac panics | Internal compiler defect. |
| javac rejects a `CurrentAcceptance` random case | Invalid input for compatibility purposes. |
| javac rejects a `CurrentAcceptance` scheduled case | Hard loss of guaranteed coverage. |
| javac accepts but njavac does not return the declared `ExpectedUnsupported` diagnostic | Hard policy finding for the deliberate support boundary. See [Fuzzing](../tooling/fuzzing.md). |
| javac rejects a `ReferenceNegative` scheduled case | The reference side satisfies the declared expectation; njavac must return the declared exact diagnostic code. See [Fuzzing](../tooling/fuzzing.md). |

Execution observation is evidence, not universal proof of semantic equivalence.
Use evidence appropriate to the surface that changed; the current fuzzer observer
is the sanctioned behavioral check only for its modeled generated subset. See
[Fuzzing](../tooling/fuzzing.md) for the oracle's process-exit and artifact policy.

## Reproduce from the configured environment

Record the source, seed if generated, command, and first behavioral or structural
signature. Reproduce with Docker-backed repository targets, not host compilers:

```sh
make src-diff FILE=Probe.java
make fuzz SEED=<seed>
```

Read the observed behavioral difference or classdiff's first substantive field
before following cascading `javap` differences. Confirm snapshot freshness when
the report came from `make verify`. The detailed tool interpretation belongs to
[Differential debugging](../tooling/differential-debugging.md).

## Minimize without changing the bug

Reduce the source to the smallest program that preserves the relevant predicate:

- Both compilers still accept when acceptance is part of the finding.
- The same observation difference remains for a behavioral finding.
- The same inspection or verifier failure remains for a validity finding.
- The same repeated-compilation mismatch remains for a determinism finding.
- The same diagnostic or panic category remains for a compiler finding.

Do not minimize using byte equality for a behavioral finding if it can drift to an
observation-equivalent change. Raw fuzzer output is evidence, not a ready-made
fixture. Hand-reduce incidental declarations, initializers, prints, and branches.

## Infer the rule

Apply the [behavioral research method](research-method.md) to the minimized case.
Test sibling cells and surrounding contexts before coding. A correct fix should
follow from one rule that explains the complete table, not from a predicate named
after the failing fixture.

Stop if the expanded case set contradicts the current model or causes broad new
failures. Return to the last verified boundary and redesign rather than adding
exceptions.

## Implement one fix

Keep the change as small as the inferred rule permits. If structural preparation
is necessary, land a behavior-preserving tidy separately under existing gates.

At the changed decision function, add or update a concise doc comment containing:

- The Java or reference rule.
- The non-obvious boundary or sibling case that makes the rule necessary.
- A stable name for the regression fixture or test.

Do not duplicate the same rule in general architecture prose. Architecture should
only explain which component owns the decision.

## Add the regression

Every bug fix lands with a regression test in the same change. A behavioral
fixture should:

- Be the smallest clear program that exercises the repaired edge.
- Have a globally unique filename matching its public class.
- Live in the topical fixture directory.
- State at the top which behavior or validity edge it protects and how njavac
  previously failed.
- Expose observable effects when runtime behavior is the regression.
- Avoid unrelated coverage that obscures the regression.

`fixtures/folding/NanCanon.java` is an established style for a focused regression.
Follow [Fixtures and Snapshots](../tooling/fixtures-and-snapshots.md) for the full
fixture contract.

Refresh njavac snapshots after adding a fixture:

```sh
make record
```

`make record` performs the offline verification after recording. Use a focused
`make verify FILE=...` later only when another edit needs the fast cached loop.

## Verify completion

The minimum completion sequence is:

1. The focused behavioral fixture passes through `make correctness`.
2. `make correctness` passes over the full suite against the configured `javac`
   and JVM.
3. The original case or seed no longer reproduces the behavioral or validity
   defect.
4. `make fuzz` no longer reports the target behavioral signature over the agreed
   verification run.
5. Worker or observer gates pass if those components changed.
6. The code decision comment and authoritative docs are current.

Only after this sequence should the finding be removed from
[Active work](../direction/active-work.md). Do not annotate it as fixed or preserve
a completed backlog story. The lasting record is the code comment, focused
regression, durable evidence, and git commit.

## Land one bug

Do not combine independent fuzzer signatures or opportunistic refactors in one fix.
Finish reproduction, model, fix, regression, authoritative verification, planning
deletion, and reflection for one signature before beginning the next.

Commit and push authorization is governed solely by
[Maintainer Workflow](workflow.md#commit-and-push-authority). Completing the fix
does not authorize either action.
