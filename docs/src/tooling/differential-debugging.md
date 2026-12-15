# Differential Debugging

Differential debugging compares njavac with the configured in-image `javac` and
JVM. The JLS, JVMS, and OpenJDK sources and documentation are valid references;
the configured reference is the acceptance and behavioral oracle. Byte-level
disassembly and structural diffs are diagnostic tools, not compatibility goals.

## Tool selection

```mermaid
flowchart TD
    Question{What do you have?}
    Question -->|Java source, reference inspection| Probe[make probe]
    Question -->|Java source, compare both compilers| Src[make src-diff]
    Question -->|Two existing class files| Diff[make diff]
    Question -->|Committed fixture| Gate[make correctness FILE=...]
    Src --> Result{Behavioral result}
    Result -->|PASS| Verify[Verifier and observations match]
    Result -->|FAIL| Detail[Observed behavior or classdiff diagnostics]
    Gate -->|Mismatch| Detail
```

Use ad hoc cases to understand behavior. Use fixtures to preserve supported
behavior after it is understood. Use a fresh fixture gate, not an ad hoc
diagnostic, to establish compatibility for a fixture.

## `make probe`

`make probe FILE=...` bind-mounts the repository, compiles the source only with
the configured `javac` into a temporary directory, then prints private and verbose
`javap` output. It is useful for inspecting the reference compiler's constant-pool
order, attributes, stack maps, line tables, descriptors, flags, and instruction
layout.

The source must be visible below the repository mount and should follow the normal
public-class/filename rule. Pass a repository-relative path with no whitespace,
quotes, shell metacharacters, or leading option-like component because the Make
recipe interpolates `FILE` into an in-container shell command. Put throwaway cases
under an ignored repository path such as `scratch-fuzz/`, not outside the mount.
The temporary class files are deleted with the container.

`probe` answers "what did the reference emit?" It does not run njavac and is not a
gate. Reference byte layout is not required in njavac output.

## `make src-diff`

`make src-diff FILE=...` runs the acceptance benchmark's live behavioral mode on
one source:

1. Compile with the configured `javac`.
2. Compile with njavac.
3. Compile again with njavac and require deterministic bytes.
4. Strictly inspect the candidate class structure.
5. Load and execute both classes through the observer with `-Xverify:all`.
6. Require conclusive equal observations and print a pass or failure.

On failure the command prints the observed difference or validity/determinism
error and a structural `classdiff` when both classes exist. It exits nonzero on a
behavioral, verification, determinism, or compilation failure. Temporary class
outputs stay inside the disposable container.

## `make diff` and `classdiff`

`make diff A=... B=...` bind-mounts the repository and invokes `classdiff` in the
acceptance image. The first path is conventionally the reference class and the
second the candidate.

The structural differ parses class files into ordered fields and reports the first
substantive divergent path with its byte offset and readable values. Count and
length fields that merely reflect later content are demoted so the report points
at the likely cause rather than a derived symptom. It remains useful when `javap`
renders both files identically.

The `classdiff` binary also supports a one-file structural dump when run directly.
For two files it exits zero only on identity. Exit 1 is ambiguous: it represents
both byte divergence and read or parse failure; usage errors use another nonzero
status. `make diff` therefore supports a zero-is-identical diagnostic check, but a
nonzero result must be interpreted with its output. It compares only the supplied
files and does not prove how they were produced. `A` and `B` have the same
repository-relative, shell-safe path constraint as other diagnostic paths.

## Fixture mismatch diagnostics

`make correctness` reports every failing basename and expands the first failure:

- A behavioral failure prints the reference and candidate observations, including
  termination, exception detail, and output lengths/truncation, plus a structural
  divergence when both classes exist.
- A non-deterministic failure prints a `classdiff` between the first and repeated
  njavac outputs.
- An invalid-class failure prints the strict inspection error and class path.
- A missing-output or compiler failure prints the command and compiler stderr.

Offline snapshot verification (`make verify`) prints a structural divergence and a
`javap -v -p` diff between the cached snapshot and the candidate on mismatch.

## Investigation workflow

1. Reproduce with `make correctness FILE=...` for a fixture, `make src-diff` for
   an ad hoc source, or `make fuzz SEED=...` for a generated case.
2. Classify the failure: compilation, verifier/structure, determinism, or observed
   behavior.
3. Read the first behavioral difference or structural path before studying a
   larger disassembly.
4. Reduce the source while preserving the relevant predicate: the same acceptance,
   validity failure, determinism mismatch, or observation difference.
5. Build a matrix around all relevant operand types, constants, source positions,
   control-flow shapes, and boundary values.
6. Check the JLS/JVMS/OpenJDK rule and use `make probe` to collect reference
   observations for cases njavac does not yet compile.
7. State a falsifiable rule and test predictions outside the examples that
   suggested it.
8. Implement one model change.
9. Add or reduce the durable behavioral fixture and a deterministic fuzzer
   scenario when the case establishes compiler behavior.
10. Refresh njavac snapshots with `make record`, then run `make correctness` and
    the applicable full-suite gates.

Stop if a supposedly behavior-preserving change creates broad new failures or a
case contradicts the model. Return to the last verified boundary rather than
stacking exceptions. See [Research Method](../contributing/research-method.md) and
[Fixtures and Snapshots](fixtures-and-snapshots.md).
