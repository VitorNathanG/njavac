# Command Surface

Run repository operations through `make` from the repository root. The
`Makefile` is the sanctioned command surface because it selects the configured
containers, mounts, volumes, entrypoints, and resource controls that make each
operation meaningful.

Use this page to choose a command. Use `make help` and the relevant binary's
`--help` output for the exact current syntax and flags.

## Gate hierarchy

```mermaid
flowchart TD
    Edit[Edit repository] --> Test[make test]
    Test --> Focused[Applicable focused gates]
    Focused --> Full[make test-full]
    Full --> Kind{Performance evidence needed?}
    Kind -->|Yes| Benchmark[make benchmark]
    Kind -->|No| Complete[Required gate complete]
    Benchmark --> Complete
```

`make test` is the usual fast validation tier: formatting, workspace tests, and
cached exact-fixture verification. Its golden cache can be stale, so it is not
completion evidence. The target is designed for a local warm-cache budget of 30
seconds, but elapsed time never decides its result.

`make test-full` is the complete deterministic pass/fail repository gate,
including fresh fixtures, the applicable infrastructure checks, the fixed
`make fuzz-generator-verify` and `make fuzz-semantic-verify` gates, and the
permanent multi-seed `make fuzz-census` differential gate. Focused targets remain
useful while developing, but they do not replace this aggregate.
`make benchmark` is deliberately outside the full gate: it collects only performance
and resource evidence and never establishes correctness. Timing must not decide a
test result, and deterministic correctness assertions must not be added to the
benchmark path. Wall-clock results remain non-deterministic and non-portable.

## Target catalog

### Discovery and images

| Target | Purpose | Gate semantics |
| --- | --- | --- |
| `help` | Print the current Make target catalog. | Informational. It is the authority for target invocation syntax. |
| `image` | Build the explicit `acceptance` target containing the reference JDK, compiler, fixture harness, and differ. | Acceptance-image prerequisite only. A successful image build does not compare compiler output. |
| `docs-image` | Build the separate pinned mdBook and Mermaid image. | Documentation-tool prerequisite only. |
| `benchmark-help` | Build the acceptance image, print effective Make controls and fixed Docker controls, then print the in-image benchmark binary help. | Informational sanctioned discovery route. |

### Testing and timing

| Target | Purpose | Gate semantics |
| --- | --- | --- |
| `fmt` | Format the complete Rust workspace through the repository-pinned Docker toolchain and committed rustfmt policy. | Mutates Rust sources in the checkout as the host UID/GID. Review the diff; this is not a correctness gate. |
| `fmt-check` | Run rustfmt in check mode through the pinned Docker toolchain. | Non-mutating focused formatting gate. Every Docker-backed njavac workspace build inherits the same stage, so both test tiers enforce it without a separate prerequisite build. |
| `verify` | Compile with njavac in Docker and compare against the persisted golden volume. It auto-records only when that volume has no class files. | Fast cached inner-loop gate. A nonempty cache is not freshness-checked and can be stale. |
| `correctness` | Compile with both njavac and the configured in-image `javac`, then byte-compare fresh outputs. | Authoritative focused exact-byte fixture gate with no timing pass. The complete pre-commit gate is `make test-full`. |
| `record` | Rebuild the golden cache from the configured in-image `javac`, then run an offline verification. | Cache-maintenance operation followed by a cached check. With `FILE`, recording still covers the whole suite; only the second verification is filtered. |
| `test` | Run formatting, workspace tests, and exact fixture verification against the persisted golden cache. | Usual fast validation tier. The cache can be stale, so this target does not replace fresh focused evidence or `make test-full`. Its 30-second local warm-cache budget is not a pass/fail assertion. |
| `test-full` | Run `make test` plus fresh exact-byte fixtures, instrumentation equivalence, strict generator validity and coverage, semantic-matrix verification, fuzzer self-test, observer lifecycle, fixed-seed worker verification, the permanent multi-seed fuzz census, and documentation checks. | Complete deterministic repository gate for CI and change completion. It makes no performance assertion and does not invoke `make benchmark`. |
| `benchmark` | Run uninstrumented process and compiler-core measurements, phase attribution, allocation attribution, and one unified report under Docker controls. | Performance/resource evidence only. It rejects `FILE`, performs no reference byte comparison, and fails only when measurement or publication cannot complete. |

See [Fixtures and Goldens](fixtures-and-goldens.md) for cache lifecycle and
[Benchmarking and Profiling](profiling.md) for pass isolation, metrics, artifacts,
and the distinction between uninstrumented and profiled measurements.

### Differential debugging

| Target | Purpose | Gate semantics |
| --- | --- | --- |
| `probe` | Compile one source with the configured in-image `javac` and print `javap -v -p` output. | Black-box reference inspection, not a comparison or gate. |
| `src-diff` | Compile one source with both compilers, byte-compare it, and print `classdiff` plus a `javap -c` diff on divergence. | Diagnostic command, not a gate. It intentionally returns success when both compilers accept but their bytes differ, and it suppresses `classdiff` and text-diff failures while printing diagnostics. |
| `diff` | Run the structural `classdiff` tool on two existing class files inside Docker. | Focused comparison. Zero means identical. Nonzero can mean either different bytes or a read/parse/usage failure, so read stderr and stdout; this does not exercise the corpus or compilers. |

The success status of `src-diff` means the shell recipe reached its end, not that
the classes matched or every diagnostic tool succeeded. Read `IDENTICAL`,
`bytes differ`, and every diagnostic error. GNU Make also reports a recipe failure
with its own status, so the inner reference-rejected and candidate-rejected exit
codes are not a stable public status API. Use `correctness` for a status-bearing
exact-byte fixture gate. See [Differential Debugging](differential-debugging.md).

### Fuzzing

| Target | Purpose | Gate semantics |
| --- | --- | --- |
| `fuzz` | Generate source-faithful random in-scope Java, rare random boundary cases, and stable scheduled compiler-peculiarity cases in outer batches; partition each batch by closed case policies, compare exact bytes, and execute byte-divergent pairs through the observer. | Strictly fails any `CurrentAcceptance` javac rejection, candidate diagnostic, panic, or missing class, and any exact-diagnostic policy mismatch. Observation-equivalent byte drift remains byte-retention telemetry. |
| `fuzz-generator-verify` | Run the repository-fixed 25,000 random-index corpus unchanged with every case isolated as one javac task, perform the differential checks, and report ordered random-feature coverage. | Strict deterministic random-generator gate included by `make test-full`. It permits no `CurrentAcceptance` javac rejection or candidate unsupported result and requires the committed minimum for every legacy feature. Its seed and count are committed controls; findings remain under `fuzz-out/generator-verify/`. |
| `fuzz-semantic-verify` | Run the 2,496 accepted-semantic-core witnesses without random-index cases and report ordered semantic-interaction coverage. | Strict deterministic semantic-matrix gate included by `make test-full`. It requires requested, independently modeled, reference-accepted, exact-candidate evidence for both variants of all 1,248 keys. Its schedule count and fingerprint are committed controls; findings remain under `fuzz-out/semantic-verify/`. |
| `fuzz-census` | Verify that four repository-fixed 25,000-case PRNG windows are disjoint, then run each differential shard through a separate disposable container, continue after a failing shard, and retain finding bundles in a host-mounted per-seed directory. | Permanent deterministic 100,000-case gate included once by `make test-full`. It fails before compilation if seed windows overlap, exits 2 after all shards for infrastructure failure, or exits 1 if any shard reports a hard fuzzer finding. The normal strict case policy applies to every shard. |
| `fuzz-verify` | Compare matching policy-partitioned tasks from the persistent javac worker and configured `javac` CLI over a generated sample. | Sampled worker-oracle gate. `CurrentAcceptance` and `ExpectedUnsupported` require class presence and matching bytes. `ReferenceNegative` agrees only when its singleton CLI task fails and neither path emits the class. A pass is not exhaustive proof. |
| `fuzz-selftest` | Run fixed live javac task isolation and the synthetic candidate-outcome/minimizer pipeline; only the minimizer check writes source and structural-diff artifacts. | Focused harness check covering the production worker protocol and task collectors. It does not exercise the normal observer, behavioral-finding report, keep-going census, or a real compiler bug. |
| `fuzz-observe-verify` | Exercise observer return, output difference, load failure, throw, timeout, restart, complete-output digest, and truncation behavior. | Observer lifecycle and protocol gate. Run after observer or execution-isolation changes. |

The fuzzer is not CPU-pinned because it is a differential search tool, not a
timing benchmark. Its dedicated image contains the worker source files and pins
their absolute paths. Make mounts only repository-root `fuzz-out/` for durable
artifacts and runs fuzzer containers as the host UID/GID. See [Fuzzing](fuzzing.md).

### Documentation

| Target | Purpose | Gate semantics |
| --- | --- | --- |
| `docs` | Serve the mdBook through the documentation container on a loopback port. | Interactive preview, not a complete documentation gate. |
| `docs-build` | Build the mdBook through the pinned documentation image. | Validates mdBook parsing, preprocessing, and rendering for pages included by `SUMMARY.md`. |
| `docs-check` | Build the book, inventory recursive Markdown sources, validate inline repository and mapped Rust API references, then run the pinned link checker against rendered output in offline mode. | Documentation source-inclusion, code-reference, build, and internal-link gate. |

See [Documentation Tooling](documentation.md) for generated artifacts, Mermaid,
and link-check behavior.

## Make controls

`make help` owns target names and the short invocation hints attached to targets;
it is not a generated variable catalog. The assignments in `Makefile` are the
executable authority for defaults and forwarding. The table here explains the
maintainer-facing controls but must not be used to infer controls that a recipe
does not pass.

| Variable | Used by | Meaning |
| --- | --- | --- |
| `FILE` | `probe`, `src-diff`, `verify`, `correctness`, `record` | Select one source or fixture where supported. `probe` and `src-diff` require it. `record FILE=...` records the whole suite before filtering verification. `benchmark` rejects `FILE`; use `correctness FILE=...`. |
| `A`, `B` | `diff` | Paths to the two class files, visible through the repository bind mount. |
| `BENCH_CPU`, `BENCH_MEM` | `benchmark` | Select the Docker-visible CPU index and container memory limit for every benchmark pass. |
| `SAMPLES`, `WARMUP`, `ROUNDS`, `ALLOCATION_ROUNDS` | `benchmark` | Control measured samples, untimed warm-ups, hot/phase corpus repetitions per sample, and allocation corpus repetitions. Positive-value validation belongs to the benchmark binary; `WARMUP` may be zero. |
| `BENCH_POWER_MODE` | `benchmark` | Record the maintainer-supplied host power-mode label in the report. It does not change host power settings. |
| `RESULTS`, `RESULT_FILE` | `benchmark` | Select the repository-relative host directory and generated JSON filename. The default directory is ignored, and the default filename includes revision, UTC run time, and a run-process identifier so reports accumulate rather than overwrite one another. A custom directory is not automatically ignored. |
| `SEED`, `COUNT`, `BATCH` | `fuzz`, `fuzz-verify` | Select the generator seed, case count, and outer generated batch size. Case policies partition each outer batch into javac tasks. `COUNT` and `BATCH` must be positive decimal integers. Omitting `SEED` chooses and prints a fresh seed in these two modes. The deterministic verification and census targets deliberately ignore these controls and use non-overridable committed configurations. |
| `FUZZ_GENERATOR_SEED`, `FUZZ_GENERATOR_COUNT` | `fuzz-generator-verify` | Committed controls for the unchanged random corpus. They are ledger evidence, not maintainer overrides. |
| `FUZZ_SEMANTIC_SCHEDULE`, `FUZZ_SEMANTIC_KEY_COUNT`, `FUZZ_SEMANTIC_WITNESS_COUNT`, `FUZZ_SEMANTIC_FINGERPRINT` | `fuzz-semantic-verify` | Committed controls for the accepted-semantic-core matrix. They are ledger evidence, not maintainer overrides. |
| `FUZZFLAGS` | `fuzz` only | Append raw fuzzer command-line tokens. Consult `fuzz --help`; this value is not shell-safe quoting and is not forwarded by the other fuzzer targets. |
| `DOCS_PORT` | `docs` | Change the host loopback port used by the documentation server. |
| `DOCS_IMAGE` | documentation targets | Override the local tag used for the pinned documentation image. |
| `IMAGE` | acceptance targets | Override the local acceptance-image tag. |
| `REFERENCE_IMAGE` | `probe` | Override the local reference-image tag. |
| `FUZZ_IMAGE` | fuzzer targets | Override the local self-contained fuzzer-image tag. |
| `VOLUME`, `GOLDENS` | `verify`, `record` | Override the Docker golden-volume name and its in-container path. These are normally implementation details. |

The Makefile computes documentation and benchmark UID/GID values from the host so
their mounted output is not owned by root. It also captures the current revision
and host CPU label for benchmark metadata. Do not treat those computed values as a
public configuration surface.

The fuzzer rejects missing, malformed, or zero `count` and `batch` values and
rejects conflicting operation modes. It also rejects jobs other than one.

## Environment and paths

Direct `benchmark` execution reads `JAVAC`, `JAVAP`,
`NJAVAC_BENCHMARK_ALLOW_HOST`, and the container marker
`NJAVAC_IN_CONTAINER`. The Make target also supplies revision, host CPU, power,
and container-control metadata. Direct `fuzz` execution reads `JAVAC`, `JAVA`,
`FUZZ_WORKER`, and `FUZZ_OBSERVER`. Semantic verification also reads the fixed
`FUZZ_SEMANTIC_*` controls supplied explicitly by its Make target. These are
binary-level debugging controls, not all Make controls. The fuzz target sets
worker paths inside its image. Docker
recipes do not pass arbitrary host environment variables with `docker run -e`;
use the Make variables and flags that each recipe explicitly forwards. In
particular, `FUZZFLAGS` reaches only `make fuzz`.

Use repository-relative paths for `FILE`, `A`, and `B`. The relevant recipes
interpolate some values into shell commands or expand them as unquoted argument
lists, so whitespace, quotes, shell metacharacters, and leading option-like path
components are unsupported. Keep ad hoc inputs under a simple ignored repository
path such as `scratch-fuzz/`. Fuzzer worker paths are fixed inside `FUZZ_IMAGE`,
and only output below container path `fuzz-out/` persists through Make's narrow
host mount.

## Artifact map

| Operation | Durable artifact |
| --- | --- |
| `make image` | Local acceptance image under `IMAGE`; BuildKit may retain shared JDK, Cargo registry, and Rust target caches outside Git. |
| `make docs-image` | Local Docker image under `DOCS_IMAGE`; downloaded mdBook and Mermaid archives are verified during the build. |
| `make probe` | Local reference image under `REFERENCE_IMAGE`; probe classes remain inside the disposable container. |
| `make record` or first empty-cache `make verify` | Class files in the named Docker golden volume; never committed. BuildKit cache removal does not remove this volume. |
| `make fuzz` and interactive fuzzer verification modes | Local fuzz image under `FUZZ_IMAGE` plus immutable versioned finding bundles under the bind-mounted host `fuzz-out/`. `fuzz-generator-verify` uses `fuzz-out/generator-verify/`; `fuzz-semantic-verify` uses `fuzz-out/semantic-verify/`. Containers run as the host UID/GID. |
| `make docs-build`, `make docs-check`, or `make docs` | Rendered host `docs/book/`; the directory is ignored. |
| `make src-diff` | Terminal output only; temporary classes disappear with the container. |
| `make correctness` | Terminal result only; class outputs remain inside the disposable container. |
| `make benchmark` | Terminal performance/resource report plus one full-revision- and time-named JSON file under host `RESULTS`. Temporary class outputs remain inside the disposable container. |
| `make test` | Terminal pass/fail output, Docker build caches, and the persisted golden volume used by `make verify`. |
| `make test-full` | Terminal pass/fail output, Docker build caches, generated ignored `docs/book/`, focused verification output under `fuzz-out/generator-verify/` and `fuzz-out/semantic-verify/`, and any census finding bundles under `fuzz-out/census/seed-<seed>/`. |

A custom fuzzer `--out-dir` must remain below `fuzz-out/` to use Make's host mount.
Output elsewhere in the container disappears with `--rm`.

For environment failures and misleading success states, see
[Troubleshooting](../start/troubleshooting.md).
