# Fuzzing

The differential fuzzer generates random programs inside its modeled subset and
runs stable scheduled programs for structural boundaries that random generation
cannot reach routinely. Generator verification also appends a deterministic
semantic-interaction schedule after its fixed random corpus. The fuzzer compiles
each program with both compilers, compares exact class bytes, and invokes an
execution observer only when those bytes differ. It complements fixtures by
searching unanticipated combinations and proving the accepted semantic cells that
ordinary random selection cannot guarantee.

## Oracle

```mermaid
flowchart TD
    Program[Seeded typed program] --> Validate[Independent model validation]
    Validate --> Policy[Closed CasePolicy]
    Program --> Javac[Persistent in-memory javac worker]
    Program --> Njavac[njavac in process]
    Javac --> Accepted{Named class present?}
    Accepted --> Decide{Apply policy}
    Policy --> Decide
    Njavac --> Decide
    Decide -->|CurrentAcceptance mismatch| CurrentFail[Hard current-acceptance finding]
    Decide -->|ExpectedUnsupported exact code| UnsupportedPass[Expected-unsupported pass]
    Decide -->|ReferenceNegative exact code| NegativePass[Reference-negative pass]
    Decide -->|Exact policy mismatch| PolicyFail[Hard policy finding]
    Decide -->|CurrentAcceptance plus class bytes| Candidate{njavac outcome}
    Njavac --> Candidate
    Candidate -->|Class bytes| Bytes{Bytes identical?}
    Bytes -->|Yes| Exact[Exact pass]
    Bytes -->|No| Observer[Persistent execution observer]
    Observer --> Same{Observations equal?}
    Same -->|Yes| Drift[Byte-drift telemetry]
    Same -->|No| Behavior[Hard behavioral finding]
```

Every case owns one `CasePolicy`, derived unambiguously from its scenario:

| Policy | Reference requirement | Candidate requirement |
| --- | --- | --- |
| `CurrentAcceptance` | Javac must emit the named class. | Njavac must emit a class. Identical bytes pass immediately; divergent bytes enter observation. |
| `ExpectedUnsupported { code }` | Javac must emit the named class. | Njavac must return the exact unsupported `DiagnosticCode`. |
| `ReferenceNegative { code }` | Javac must reject and omit the named class. | Njavac must return the exact `DiagnosticCode`. |

There is no ordinary random telemetry exception. Every random case, rare random
boundary, and the first six scheduled cases use strict `CurrentAcceptance` in normal,
generator-verification, and census runs. Javac rejection, candidate `Unsupported`
or `SyntaxError`, candidate panic, and a missing class are hard. Exact diagnostic
matching does not use the message or span. Expected-unsupported and
reference-negative outcomes never enter byte diffing or observation.

The complete policy-aware outcomes are classified as follows:

| Outcome | Operational treatment | Product meaning |
| --- | --- | --- |
| Both emit identical bytes | Exact pass | Exact fuzzer pass against the worker; worker verification separately checks sampled CLI equivalence. |
| Bytes differ, observations match | Telemetry; normal `make fuzz` can exit zero | The current generated behavior check passes; the physical difference remains byte-retention telemetry. |
| Bytes and observations differ | Hard finding and nonzero exit | Behavioral compiler bug. |
| A `CurrentAcceptance` case is rejected by javac or refused by njavac | Hard compiler finding and nonzero exit | The generated current-contract case violated its policy. |
| An `ExpectedUnsupported` case has javac acceptance and the exact njavac code | Dedicated expected-unsupported pass | A deliberate javac-accepted support boundary was retained. |
| A `ReferenceNegative` case has javac rejection and the exact njavac code | Dedicated reference-negative pass | The declared negative reference boundary was retained. |
| Either exact-diagnostic policy has any other outcome | Hard policy finding and nonzero exit | Reference polarity, candidate bytes, wrong code, or panic violated the declaration. |
| Javac accepts, njavac returns a syntax diagnostic | Hard compiler finding | Invalid rejection of reference-accepted input. |
| Javac accepts, njavac panics | Hard compiler finding | Internal invariant failure. |

The observer supplies empirical semantic evidence, not universal proof. Equal
stdout, stderr, and termination cannot reveal unobserved state, but they are the
sanctioned behavioral oracle for the current generated subset, which prints its
modeled mutations and branch choices. Exact bytes remain the preferred fast path
and the strict oracle for fixtures that claim reference-byte retention. A
persistent nonidentical representation under the optimization exception needs a
sanctioned durable regression oracle covering any behavior the changed physical
surface can affect before it becomes a support claim; terminal byte-drift telemetry
is not that oracle.

## Reproduction and control

A bare `make fuzz` chooses a fresh seed and prints it before compiling. The seed
recreates the generator stream only when the generator code and relevant mode are
unchanged. Reproducing the full run also requires the same commit and
self-contained fuzz image, `COUNT`, `BATCH`, forwarded flags, and output/stop mode.
That image binds the fuzzer binary, reference JDK, worker, and observer sources to
one build context.
`COUNT` determines how much of the stream is visited. `BATCH` sets the outer
generation and progress unit without changing generation order. Within each outer
batch, the source model groups `CurrentAcceptance` and `ExpectedUnsupported` cases
into javac tasks. `ReferenceNegative` cases are singleton tasks so their required
rejection cannot suppress accepted neighbors. Rare random boundaries retain their
Stage 1 singleton isolation, and generator verification isolates every case.
Record the image identity, complete printed header, and invocation, not only
`SEED`.

`COUNT` and `BATCH` must be positive decimal integers. Missing, malformed, and
zero values are usage errors. Fuzzer operation modes are mutually exclusive.

The generator creates every program in a batch before either compiler runs, so a
compiler failure cannot perturb the seed-determined generation order. Each
scheduled index first consumes and discards the random program for that index.
Adding stable scheduled coverage therefore does not perturb the random stream at
later indices.

Completed programs pass independent model validation before source rendering or
compiler invocation. A validation failure is a fuzzer generator/infrastructure
defect and exits 2; it is not published as a compiler finding. The pass re-infers
expression types from the legality catalog, checks local and declaration identity,
statement and conversion legality, policy-scoped exceptions, and reachable
definite assignment through current `if`, `&&`, and `||` shapes. Type and name
checks still visit unreachable arms and dead operands, while definite-assignment
reads there are vacuous. The minimizer validates each candidate before compiling
it.

`make fuzz-census` is the permanent deterministic census included once by
`make test-full`. The `Makefile` fixes four seeds at 25,000 cases each. A Make-level
preflight rejects overlapping case-RNG windows. The coordinator then starts one
disposable container per seed, preserves each shard's terminal output, and runs
every later shard after an earlier nonzero result. Each fuzzer process uses
keep-going within its shard. Hard-finding bundles persist in the host-mounted
`fuzz-out/census/seed-<seed>/` shard directory even though the container is
removed. The coordinator exits 2 if any shard reports infrastructure failure;
otherwise it exits 1 after all shards when any shard reports a hard finding.

## Generator validity and coverage

`make fuzz-generator-verify` is the strict gate for random-generator quality. Its
seed and count are fixed, non-overridable `Makefile` inputs. It still runs the
normal njavac byte and observation policy, but it additionally:

- Places every generated case in a singleton javac task, so one invalid source
  cannot suppress another source's class.
- Continues through the complete corpus.
- Requires zero `CurrentAcceptance` javac rejections and zero candidate unsupported
  outcomes, as every run does.
- Requires every committed generated feature to occur at least twice.

The ordered feature census counts final emitted model occurrences, not random menu
possibilities. The first ten scheduled replacements contribute no random
features even though their hidden random cases consume the normal master RNG draw.
The committed requirements cover:

| Group | Required distinctions |
| --- | --- |
| Method and control flow | Empty, tiny, and regular methods; empty and unbraced arms; `else if`; runtime both-arm definite assignment with an interior `Top` frame hole. |
| Narrowing | Every binary integral operator, negation, complement, casts, and recursively nested casts inside valid implicit narrowing expressions. |
| Literals and strings | Integral radix and separator forms, long suffixes, floating lexical forms and special values, character spelling families, booleans, empty/plain/grouped strings, and simple, octal, Unicode BMP, NUL, quote, and backslash escapes. String escape counts require the corresponding emitted token syntax. |
| Names and layout | Every generated class, parameter, and local-prefix shape; line ending, indentation, brace, leading-trivia, token-separator, multiline-assignment, and statement-packing choices. |
| Rare boundaries | All five random boundary families and every primitive type as the local beginning at JVM slot 256. |

The terminal summary prints every feature in enum order with its actual occurrence
count, followed by missing requirements and the strict result. The fixed sample
was selected with headroom over the minimum; changing generation, the feature
inventory, seed, or count requires rerunning the gate and reviewing the complete
count table rather than lowering a requirement to admit an accidental gap.

### Accepted semantic core

`make fuzz-semantic-verify` is the separate deterministic gate for the complete
accepted primitive interaction matrix. It runs no random-index cases. Separating
it from `make fuzz-generator-verify` lets maintainers validate generator
distribution changes without also paying for the semantic matrix, and vice versa.

`crates/njavac-fuzz/src/bin/fuzz/obligation.rs::interaction_keys` projects the
applicable cells from the typed legality catalogs into one stable order. It does
not maintain a second legality table. The current projection is:

| Interaction family | Keys |
| --- | ---: |
| Exact binary operator, left type, right type, and result type | 398 |
| Comparison operator and operand types | 296 |
| Short-circuit logical operator | 2 |
| Unary operator and operand type | 13 |
| Assignment conversion at declaration and assignment sites | 54 |
| Primitive cast | 50 |
| Compound assignment | 398 |
| Prefix/postfix increment/decrement | 28 |
| Primitive or string print source | 9 |
| **Total** | **1,248** |

Each key has a `minimal` and `noisy` witness, for 2,496 compiler cases.
Both use the typed source model, pass the independent whole-program validator,
observe the requested result, and use nonzero integral divisors. Comparison and
logical roots materialize into a boolean local before printing so they do not
enter the unsupported live-stack boolean shape. The noisy variant adds bounded
declarations, mutation, control flow, and observations from a domain-separated
per-key seed; the requested root is constructed directly and never depends on a
random draw. Class names and semantic IDs are stable and unique by key ordinal and
variant.

`InteractionCoverage` keeps four separate facts for each key and variant:

- Requested by the deterministic schedule.
- Independently modeled by traversing the typed expression root or statement
  site and reconstructing its key from the legality classifiers.
- Accepted by the pinned javac worker with the named class present.
- Emitted by njavac with bytes exactly equal to the reference class.

The request metadata alone awards no modeled credit. A row passes only when each
variant occurs once in every layer. Missing, duplicate, forbidden, or substituted
keys fail focused set checks and the semantic gate. The stable ordered key
fingerprint is
`f6a9f50ac885845dada88b780abce54ae69cf71c64045681a8f142b55ff6fc94`;
`legacy-obligations.json`, the Rust assertion, and fixed `Makefile` controls pin
the schedule name, counts, and fingerprint without removing legacy requirements.

`make fuzz-generator-verify` reports exactly 25,000 random-index cases.
`make fuzz-semantic-verify` reports exactly 2,496 semantic witnesses. Normal
`make fuzz`, worker verification, and the four census shards do not run the
semantic schedule. Their random streams and case indices are unchanged.

Use `FUZZFLAGS` for additional options such as continuing after findings, changing
the output directory, or dumping generated sources without compiling. The binary
help is authoritative for exact flags. Make appends `FUZZFLAGS` as raw tokens only
for `make fuzz`; shell quoting and arbitrary host environment forwarding are not
provided. Parallel jobs beyond one are not implemented; requesting them is
rejected.

With keep-going enabled, the summary groups byte divergences by normalized
structural path. Only decimal indices inside path brackets normalize; semantic
numeric names and values remain. Behavioral signatures retain the readable set of
differing fields and hash both normalized observations, including termination,
detail, output lengths, full-stream digests, and truncation. This is useful for a
census, but a broad unexpected census is evidence that the model or change
boundary is wrong, not an invitation to patch signatures individually.
Expected-unsupported and reference-negative passes and failures have distinct
terminal counters. A failure also counts as one scheduled coverage failure and
writes exactly one compiler-finding bundle.

## Reference worker

`tools/FuzzJavac.java` is source-launched once by the configured Java runtime. It
keeps one JVM hot, receives framed source strings over a pipe, and returns class
bytes from an in-memory file manager. It writes neither source nor class files to
disk. Each request is one model-selected javac task. Rare random boundaries and
reference-negative scheduled cases are isolated in normal fuzzing. Generator
verification isolates every case. Expected-unsupported cases may batch with
`CurrentAcceptance` because javac must accept both. The implicit narrowing range
case and the fixed self-test each exercise a singleton reference-negative case
between accepted tasks.

The class name, virtual `<Class>.java` filename, and njavac `source_file` argument
come from one generator naming chokepoint. That invariant matters because the
filename is visible in `SourceFile` and line metadata. The harness also rejects
unexpected emitted classes so a future generator cannot silently compare only one
part of a multi-class program; a missing expected class is treated as javac
rejection for that program.

The worker is an optimization, not an independent authority. `make fuzz-verify`
generates `COUNT` programs from one seed, derives one ordered task partition, and
passes the same ranges to the worker and configured `javac` CLI collectors. CLI
task status is mapped to every case in that range. Reference-accepted policies are
governed by class presence and bytes. A reference-negative policy agrees only when
its singleton CLI task exits nonzero and neither path emits its class; a successful
CLI task with no class is a divergence. A pass
supports equivalence only over that generated sample, not every input or task
shape. Worker verification cannot check njavac's diagnostic code. Run it after any
JDK bump or edit to the worker, naming, options, file manager, protocol, or task
partitioning, and record the sample controls.

`FuzzJavac.java` suppresses compiler diagnostics and converts a caught
`RuntimeException` into whatever partial class set had already been emitted. The
parent can therefore classify a worker infrastructure failure as rejection for
missing classes. Unexpected rejection counts require investigation even when the
protocol stays alive; use worker verification and direct CLI probes to separate
generator rejection from worker failure.

The root Dockerfile copies both Java worker sources into the dedicated `fuzz`
target and sets `FUZZ_WORKER` and `FUZZ_OBSERVER` to absolute in-image paths. A
worker edit therefore invalidates that image target and cannot be paired silently
with an older fuzzer binary or reference JDK. Fuzzer commands do not require a
repository source mount.

## Execution observer

`tools/FuzzObserve.java` is started lazily at the first byte divergence and then
kept alive. For each reference/candidate pair it:

- Runs with JVM class verification enabled.
- Defines each class through a fresh class loader.
- Invokes static `main` with an empty argument array.
- Captures bounded stdout and stderr separately.
- Computes each complete output stream's byte length and SHA-256 while retaining
  its bounded prefix and whether that prefix was truncated.
- Normalizes return, thrown exception, class-load failure, and timeout state plus
  exception detail.
- Supplies an empty `System.in` stream.
- Times out one class after two seconds and restarts the worker after a timeout.

Each captured output prefix is capped at one MiB, and the Rust protocol reader
rejects response frames over 16 MiB. Rust also rejects a digest of the wrong size,
a total shorter than its prefix, inconsistent truncation metadata, or an
untruncated stream whose digest does not match its prefix. Prefix equality is
never sufficient: lengths and full-stream digests must also match. Any truncation
is currently a hard inconclusive finding even when both observations otherwise
match. A reference timeout prevents the candidate from running in that process;
the Rust driver restarts and reverses the request so both sides can still be
observed.

This in-process isolation is valid only for the current generator, which cannot
read input, call `System.exit`, create threads, or deliberately mutate persistent
JVM-global state. A language rung that enables any of those capabilities must
strengthen or replace the execution boundary before enabling generation.

`make fuzz-observe-verify` compiles controlled probes with the reference worker and
checks return, stdout difference, invalid class loading, throws, reference and
candidate timeouts, successful post-timeout restart, and two truncated streams
with identical prefixes but distinct complete digests.

The Rust fuzzer installs a process-wide no-op panic hook so candidate compiler
panics captured by `catch_unwind` do not print twice. The same hook also suppresses
the normal panic message for uncaught harness and infrastructure panics. An exit
status such as 101 with little or no diagnostic output can therefore be a harness,
worker, path, or filesystem failure rather than a classified compiler finding.

## Generator boundary

The current model has explicitly typed expression nodes for the eight primitive
types. Closed constructors derive literal, local, unary, grouping, cast, binary,
comparison, and logical result types from the fuzzer legality catalog. A local
expression retains both its semantic local index and the declared primitive type;
whole-program validation checks that type against `Prog.locals`. The model covers
numeric and bitwise expressions, casts, comparisons, boolean operations,
assignments, compound assignments, increment/decrement statements, printing, and
`if`/`else` shapes.
Plain assignment generation includes legal primitive widening and valid folded
implicit narrowing. Numeric generation varies sub-int unary promotion, mixed
operand direction, and constant versus local integral divisors. Ordinary random
methods include empty, tiny, and regular profiles. Branches can use empty blocks,
unbraced statements, and safe `else if` chains. Declarations remain at method-body
top level; branch-local declarations are disabled. Ternary expressions and loops
are disabled.

Primitive literals retain random valid source spellings across integral radices,
underscores, long suffixes, decimal floating forms, and direct or escaped
characters. Print-only strings retain their source token and decoded value while
varying grouping, simple and octal escapes, Unicode BMP escapes, NUL, quotes, and
backslashes. Class, parameter, and local-prefix identifiers vary among closed safe
ASCII forms. The ordinary renderer independently varies line endings,
indentation, braces, comments and token separators, multiline assignment layout,
and statement packing.

Random program shape is tuned for interaction coverage rather than for small
reproductions. Bodies nest `if` statements several levels deep, expression budgets
are bimodal so a minority of trees stack many promotions and casts at once, and the
statements generated per branch arm taper as nesting deepens. The taper is
load-bearing: a constant arm width would make one top-level branch grow like
`width^depth`, and `push_observed` adds a `println` per live local at every nested
`if`, so an untapered generator would manufacture the assembler's 65,535-byte
`Code` panic instead of finding divergences. `MAX_IF_DEPTH` and `branch_width` in
`crates/njavac-fuzz/src/bin/fuzz/generate/statement.rs` are the executable
authority for that shape, and a unit test there pins the resulting size and depth
contract in both directions.

Validation imposes hard expression ceilings of 4,096 nodes and depth 256. Both are
above the observed fixed generator corpus and protect traversal from malformed or
mutated models; they do not describe random generation budgets and do not replace
the current probabilistic recursion.

Boolean generation distinguishes branch booleans from value booleans so it does
not manufacture unsupported nonempty-stack materialization. A branch-valued
comparison or shortcut may be generated as the first operand of boolean bitwise or
equality syntax, where evaluation begins with an empty stack; the later operand
remains a plain value. Deliberate grouping is represented explicitly because
grouping can change javac's bytecode. Generated mutations and branch choices are
printed to maximize the observer's visible trace.
The generator also creates bounded uninitialized-local scenarios: assignment on
the sole reachable constant-condition arm, reads in impossible arms, and boolean
reads confined to dead `&&`/`||` operands. These scenarios are appended after
ordinary random statements and leave every new local assigned after its final
observed read. One runtime-condition scenario assigns an uninitialized local in
both arms while a later initialized local preserves an interior verifier `Top`.

Rare random selection adds five strict `CurrentAcceptance` boundary families
without perturbing later cases: a primitive local beginning at slot 256, `ldc`/`ldc_w`
pool width, near-limit modified UTF-8 payloads, near-limit executable source lines,
and near-limit method code lengths. Wide-local generation selects each of the
eight primitive target types. Each boundary case has its own case-local RNG and is
isolated as one javac task.

The first ten random indices are a stable scheduled prefix:

| Index | Scenario | Policy | Durable authority |
| --- | --- | --- | --- |
| `0` | Largest compacted narrow conditional offset, `+32767` | `CurrentAcceptance` | `fixtures/branches/LongBranchBoundary.java` |
| `1` | Conditional overflow at `+32768` and global fat-code behavior | `CurrentAcceptance` | `fixtures/branches/LongBranchFat.java` |
| `2` | Unconditional overflow at `+32768` and global fat-code behavior | `CurrentAcceptance` | `fixtures/branches/LongGotoFat.java` |
| `3` | LF, bare CR, and CRLF source lines plus `//` termination | `CurrentAcceptance` | `fixtures/basics/MixedLineTerminators.java` |
| `4` | Literal integral division by zero remains a runtime operation | `CurrentAcceptance` | `fixtures/operators/IntegralZeroLiteral.java` |
| `5` | Local-left integral remainder by a folded zero remains a runtime operation | `CurrentAcceptance` | `fixtures/operators/IntegralZeroLocal.java` |
| `6` | Folded implicit narrowing outside the `byte` range | `ReferenceNegative { NJS0001 }` | Regression `implicit_constant_narrowing_checks_folded_range` |
| `7` | Recognized `while` statement, rendered as `while (true) {}` | `ExpectedUnsupported { NJP1001 }` | Language support statement boundary |
| `8` | Braced branch-local `int` declaration | `ExpectedUnsupported { NJS1001 }` | Language support declaration boundary |
| `9` | Runtime `int` comparison printed with a live `println` receiver | `ExpectedUnsupported { NJC1001 }` | Language support live-stack boolean boundary |

Nine cases use the typed expression model. The unsupported `while` case uses a handwritten
renderer whose class, filename, source argument, empty locals, and empty body are
still checked by validation against its exact policy shape. The reference-negative
narrowing mutation and the branch-local declaration are permitted only for their
exact scheduled policy shapes; the live-stack boolean case remains semantically
valid and is checked normally before its expected code-generation refusal. The
first three cases use the normal renderer and
intentionally exceed the random generator's usual method size and local count;
their source shape and byte-count arithmetic live in
`crates/njavac-fuzz/src/bin/fuzz/generate/long_branch.rs`. The fourth uses the
explicit source-layout renderer selected by
`crates/njavac-fuzz/src/bin/fuzz/generate/line_terminators.rs`. The fifth and sixth
use the normal renderer and are defined in `generate/zero_divisor.rs`. The seventh
is the reference-negative case in `generate/narrowing.rs`. The three deliberate
refusals live in `generate/unsupported.rs`. `CaseKind` in `model.rs` derives one
closed `CasePolicy` through the run oracle and worker verifier. Fixtures remain the
exact regression authority for accepted output; the compiler rejection test pins
every narrow target boundary.
Scheduled cases routinely exercise the corresponding compiler decisions. Unit
tests pin branch arithmetic, exact mixed-terminator rendering, source hashes for
all ten scheduled cases and fixed random representatives, and preservation of the
later random stream. The fixed fuzz census exercises all scheduled cases
through pinned javac and njavac, while `make correctness` enforces the accepted
fixtures' exact bytes.

This is a generator coverage boundary, not the authoritative language-support
ledger. A feature is not proven merely because the fuzzer can generate it, and a
feature absent from the generator is not necessarily unsupported by the compiler.

## Artifacts

The fuzzer Make targets mount only the required repository-root artifact
directory. Interactive targets use `fuzz-out/` at `/work/fuzz-out`; census shards
use `fuzz-out/census/` at `/work/fuzz-census`. They run as the host UID/GID so
persistent bundles remain host-owned without exposing the rest of the checkout to
the container.

| Outcome | Artifact |
| --- | --- |
| Behavioral finding | One complete immutable bundle for every occurrence under `findings/v1/behavioral-finding/`, even when signatures repeat. |
| Syntax rejection or panic | One complete bundle under `findings/v1/syntax-error/` or `findings/v1/internal-panic/`. |
| `CurrentAcceptance` javac rejection or candidate unsupported result | One complete bundle under the corresponding `findings/v1/current-acceptance-*/` directory. |
| Expected-unsupported mismatch | One complete bundle under the corresponding `findings/v1/scheduled-expected-unsupported-*/` directory. |
| Reference-negative mismatch | One complete bundle under the corresponding `findings/v1/scheduled-reference-negative-*/` directory. |
| Worker/CLI mismatch | Up to the first 20 sources and available `.cli.class` and `.worker.class` files under `worker-mismatch/`. |
| Self-test | The minimizer subcheck writes a synthetic minimized Java source and structural diff at the output root. The task-isolation subcheck leaves no artifact. |
| Byte-only drift | The first conclusive observation-equivalent example for each structural signature in the current run gets a complete bundle under `findings/v1/byte-drift/`; all counts remain in terminal telemetry. |

Each finding bundle contains `manifest.json` and `source.java`, plus
`reference.class`, `candidate.class`, `structural.diff`, and observer files when
those values exist. Schema version 1 records source identity; seed, count, batch,
mode, invocation, and controls; case index, policy, expected diagnostic, and
scenario; structured reference and candidate outcomes; source and class SHA-256
values; structural and behavioral signatures; and complete observer metadata.
Observer prefixes are separate binary files linked by `observer.json`, which also
records complete lengths, full-stream SHA-256 values, truncation, termination, and
detail.

Publication writes and syncs a temporary sibling directory, then atomically
renames it with no replacement. An exact existing bundle is reused only after all
expected files match. A different collision gets the first available deterministic
`-collision-NNN` suffix. Creation, writing, verification, hashing, syncing, or
renaming failure is infrastructure failure and exits 2; a temporary directory
created by the failed attempt is removed when possible.

Only `/work/fuzz-out` is bind-mounted by the interactive Make targets. A custom `--out-dir`
supplied through `FUZZFLAGS` must remain below `fuzz-out/` to persist on the host;
another container path disappears with `--rm`. Repository-root `fuzz-out/` is
ignored by Git. The self-test Make target does not forward `FUZZFLAGS`, `SEED`, or
a custom output directory. Bundles are immutable and accumulate until a maintainer
removes the ignored output directory deliberately.

Behavioral findings intentionally remain raw because the current minimizer does
not have an observation-aware predicate. Byte-only reduction could preserve a
different harmless byte drift while erasing the behavior bug. Hand-reduce the
case while repeatedly checking the same observations, then create the minimal
documented fixture described in [Fixtures and Goldens](fixtures-and-goldens.md).

## Which fuzzer gate to run

| Change | Gate |
| --- | --- |
| Compiler behavior or language rung | `make fuzz` with a recorded seed on failure |
| Random generator, renderer, source model, or coverage accounting | `make fuzz-generator-verify` |
| Primitive legality catalog, typed interaction keys, or semantic witnesses | `make fuzz-semantic-verify` |
| Complete deterministic repository validation | `make fuzz-census` directly, or `make test-full` as the aggregate |
| JDK, javac worker, worker protocol, or virtual source naming | `make fuzz-verify` |
| Javac task isolation, finding capture, minimization, or report writing | `make fuzz-selftest` |
| Observer, timeout, output capture, or execution isolation | `make fuzz-observe-verify` |

`make fuzz-selftest` always runs two independent checks. The live check sends a
fixed accepted/reference-negative/accepted sequence through the production task
partition, CLI and worker collectors, status mapper, and worker decision policy; its owned
temporary sources and classes are removed on exit. The existing synthetic check
captures candidate outcomes, selects a compilable generated program, minimizes
with an acceptance-only predicate, and writes a Java source plus structural diff.
It recompiles the emitted source and verifies that the emitted diff describes
that minimized candidate rather than the pre-minimization compilation. The target
still does not exercise a normal behavioral finding, observer capture, keep-going
aggregation, or every artifact kind. Its minimizer corpus uses random-only
generation because the large stable scheduled programs are coverage probes rather
than useful reduction-pass inputs.

The final summary reports total rendered lines and Unicode scalar values, average
lines per program, characters per line, characters per program, and njavac
throughput in lines and characters per second. Character counts include source
line terminators. These compile-time statistics are useful operational feedback
for comparing recorded runs whose generator and source distribution are known,
but they are not a controlled benchmark. Use
[Benchmarking and Profiling](profiling.md) or `make benchmark` for performance
claims.
