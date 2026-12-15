# Fixtures and Snapshots

The fixture corpus has two complementary roles: behavioral regression checks
compare verified execution against the configured reference compiler, while
njavac snapshots protect deterministic output and fast local iteration.

## Fixture contract

The harness recursively discovers every `*.java` file under `fixtures/` and sorts
the paths for stable reporting. Current topical directories include `basics/`,
`branches/`, `compound-assign/`, `conversions/`, `folding/`, `literals/`,
`operators/`, `println/`, `scopes/`, and `types/`.

Each fixture must satisfy these assumptions:

- The filename matches its one public class name.
- The source emits one expected `<basename>.class` file.
- Basenames are globally unique across all topical directories because benchmark
  output and snapshot directories are flat.
- Fixtures are independent and can be compiled together in one compiler
  invocation.
- The directory is organizational only. njavac uses the bare filename for the
  `SourceFile` attribute, so moving a fixture without renaming it does not change
  its identity.
- Packages, multiple source units per case, and auxiliary emitted classes are not
  represented by the current harness shape.

Choose the topical directory by the behavior or validity edge being protected,
not by which compiler module was edited. Prefer a small fixture that makes one
boundary obvious, such as an exception path, conversion boundary, verifier frame,
or line-metadata edge. Fixtures that guard runtime behavior should expose
observable effects through prints, exceptions, or termination; structural or
metadata fixtures may rely on verification and njavac snapshots.

## Regression fixtures

Every behavior bug fix needs a committed regression fixture. Hand-reduce a fuzzer
finding rather than copying a large generated program into the corpus. The
fixture should start with a short comment naming the behavioral edge and how
njavac used to diverge. Byte-level comments may describe the lowering or
diagnostic purpose, but must not promise binary parity with `javac`.

Raw files under `fuzz-out/` are evidence for triage, not durable tests. Once the
case is understood, create the applicable minimal regression, run its focused
check, then run the required full gates. The full bug-fix workflow is in
[Fixing a Divergence](../contributing/fixing-a-divergence.md).

## How the harness works

```mermaid
flowchart TD
    Fixtures[Recursive fixture list] --> Mode{Mode}
    Mode -->|Live behavioral| Javac[Configured javac]
    Mode -->|Live behavioral| Njavac[njavac]
    Mode -->|Live behavioral| Repeat[njavac repeated compile]
    Njavac --> Determinism[Same bytes?]
    Repeat --> Determinism
    Determinism -->|Yes| Inspect[Strict class inspection]
    Inspect -->|Valid| Observe[Observer with JVM verification]
    Javac --> Observe
    Observe --> Match[Conclusive observations equal?]
    Mode -->|Record| Njavac2[njavac] --> Snapshots[Njavac snapshot volume]
    Mode -->|Offline| Njavac3[njavac] --> Compare[Compare against njavac snapshots]
```

### Live behavioral correctness

`make correctness` and the benchmark `--no-performance` or positional `FILE.java`
mode run the complete behavioral check:

1. Remove stale outputs for the selected fixtures.
2. Compile the fixtures once with the configured reference `javac`.
3. Compile them with njavac.
4. Compile them a second time with njavac and require identical bytes.
5. Strictly inspect each candidate class structure with `njavac_classdump`.
6. Load and run both classes in the persistent observer with `-Xverify:all`.
7. Require conclusive equal observations: matching termination, exception detail,
   stdout, and stderr, with no truncated output and no verification/loading failure
   or timeout.

The observer compares exceptions by class and message; stack-trace text and line
numbers are not compared. A byte difference between `javac` and njavac is not a
failure. Invalid structure, non-deterministic njavac output, verification failure,
timeout, truncation, or differing observations fail the fixture.

On a behavioral failure the harness prints the observed difference and a
structural `classdiff` when both classes are available. Missing compiler outputs
and compiler failures are reported separately with the exact command.

### Recording njavac snapshots

`make record` runs njavac over the complete fixture corpus and stores
`<basename>.class` files in the Docker snapshot volume. It does not invoke
`javac`. The snapshot directory is flat and is refreshed for every current
fixture basename before recording.

### Offline snapshot comparison

`make verify` and the benchmark `--offline` mode compile the fixtures with njavac
and compare each class file with the snapshot cache. A mismatch prints a
structural `classdiff` and a noise-stripped `javap -v -p` comparison; `javap` is
invoked only for this diagnostic path. Offline mode cannot tell whether the cache
is current.

## Snapshot cache

Snapshots are deterministic copies of class files emitted by the configured njavac
build. They live in the Docker volume selected by `VOLUME`, mounted at `SNAPSHOTS`;
they are not source files, are not checked into Git, and must never be hand-edited.
The default volume name is `njavac-snapshots`, separate from any older cache
volume.

`make verify` follows this lifecycle:

1. Build the current acceptance image.
2. Check whether the snapshot volume contains any top-level class file.
3. If none exists, record the whole fixture suite with njavac.
4. Run njavac and compare the whole suite, or `FILE`, against the volume.

The emptiness check is not a freshness check. A nonempty volume can contain
snapshots from an older fixture corpus or njavac build, and `make verify` uses
them without warning. A cached mismatch can mean either a compiler regression or a
stale snapshot, while a cached pass can miss a changed compiler behavior.

Recording removes and rewrites the expected class for every current fixture, but it
does not clear the volume first. A snapshot whose fixture was renamed or removed
remains as an orphan. Comparisons ignore that unrelated basename, but its presence
can make the volume look nonempty and prevent `make verify` from auto-recording
when no current snapshot is usable. Remove the Docker volume explicitly when a
strictly clean cache is required, then use `make record`; never delete or edit
individual class bytes as a repair.

Run `make record` after changing the fixture corpus or njavac output. The Make
target records the whole current suite and then runs offline verification against
the refreshed entries. In particular:

```sh
make record FILE=fixtures/branches/IfElse.java
```

does not record only `IfElse.java`. The recording command intentionally refreshes
the whole suite; `FILE` applies only to the subsequent offline verification.

## Selecting a gate

| Need | Command | Reference |
| --- | --- | --- |
| Fast whole-suite edit loop | `make verify` | Cached njavac snapshots, possibly stale |
| Fast focused fixture loop | `make verify FILE=fixtures/.../Case.java` | Cached njavac snapshots, possibly stale |
| Fresh focused behavioral diagnosis | `make correctness FILE=fixtures/.../Case.java` | Live configured `javac` and JVM verification |
| Fresh pre-commit behavioral gate | `make correctness` | Live configured `javac` and JVM verification |
| Usual repository validation | `make test` | Cached snapshots plus formatting and workspace tests |
| Complete deterministic repository gate | `make test-full` | Live behavioral checks plus all other deterministic checks |
| Refresh snapshots after fixture or compiler change | `make record` | Rewrites njavac snapshots from the current build |

Passing one focused fixture is not evidence that the complete corpus still
passes. Finish compiler behavior changes with the whole-suite fresh gate.

## Adding a fixture

1. Pick the topical directory and a globally unique class basename.
2. Make the filename and public class name identical.
3. Keep the program inside the currently supported language and current
   one-class harness shape.
4. Expose observable behavior when the fixture guards runtime semantics, and add a
   concise edge comment especially for a regression.
5. Refresh snapshots and run their built-in offline verification with
   `make record`.
6. Run a focused fresh check if diagnosis is useful.
7. Run `make correctness` over the complete suite.

Use [Differential Debugging](differential-debugging.md) before adding a fixture
when the reference behavior or lowering rule still needs investigation.
