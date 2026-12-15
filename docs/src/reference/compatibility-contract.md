# Compatibility Contract

For every valid Java program inside the documented
[language subset](language-support.md) that the configured reference compiler
accepts, njavac must emit a valid class file with equivalent behavior. njavac
output must also be deterministic for the same source, compiler build, options,
and environment. Matching `javac` class-file bytes is not required.

## Reference boundary

The behavioral reference is the GraalVM CE `25.0.2-graalce` Java 25 compiler and
JVM pinned by the Docker image, emitting and verifying class-file major version
69. A different vendor, release, point release, option set, or classpath may
legitimately accept different inputs or produce different behavior. Executable
configuration remains the authority if the configured version changes.

The JLS and JVMS define Java meaning and valid class-file structure. OpenJDK
sources and documentation are valid references for Java semantics and JVM
behavior. The configured `javac` CLI and JVM are the differential oracle for
acceptance and observable behavior. Host Java output is not acceptance evidence;
sanctioned comparisons run inside Docker through `make help` targets.

## Behavioral requirement

Equivalent behavior means that, under the same supported inputs and configured
environment, the candidate class loads and verifies and has the same observable
Java and JVM effects as the reference output. Relevant effects include:

- Normal return or abrupt completion, including exception class and message.
- Standard output and standard error, including complete-stream equality and
  truncation handling.
- State changes and observable linkage effects within the supported program.
- Reflection-visible structure and metadata-mediated behavior when the emitted
  representation can expose them.

Evidence must cover the surface that differs. Running `main` once can establish
the generated program's modeled output trace, but it cannot establish equivalence
for an unobserved exception path, reflective consumer, verifier boundary, or
metadata-dependent tool. The observer supplies empirical evidence, not universal
proof.

## No byte-parity requirement

njavac chooses its own deterministic class-file representation. Constant-pool
order, instruction selection, branch layout, line-table entries, stack-map
encoding, attribute order, and similar physical choices do not have to match
`javac`. Different bytes with equivalent verified behavior are a pass, not a
compatibility defect.

Byte-level diagnostics remain useful for locating structural differences and
debugging verifier or behavioral failures. They are diagnostic tools, not the
contract.

## Determinism

njavac output is a deterministic function of:

```text
source set + njavac build + compiler options + classpath/environment
```

Repeated compilation of the same fixture with the same njavac build must emit
identical bytes. The behavioral gate checks this by compiling every fixture
twice and rejecting a mismatch. `make record` stores njavac snapshots in a Docker
volume and `make verify` compares cached bytes; these snapshots protect njavac
determinism and regressions, not compatibility with `javac` bytes.

Determinism has three qualifications:

- **Environment-coupled:** resolved library descriptors and attributes can contain
  JDK-specific facts. A toolchain change may change valid output.
- **Context-dependent:** name resolution, overload selection, generic erasure,
  annotations, enclosing declarations, and generated helpers can depend on other
  sources and classpath types. Full Java is not a pure function of one source file.
- **Implementation-defined but stable:** frame minimization, branch encoding,
  synthetic naming, and generated-member order are compiler policies rather than
  the only valid JVMS encodings. njavac chooses a deterministic policy; it does
  not need to reproduce `javac`'s policy.

Annotation processing is outside the project contract. It is a classic source of
externally supplied and potentially nondeterministic output.

## Validity requirement

Every accepted program must emit a class file that passes JVM verification and
structural inspection. Invalid bytecode, truncated attributes, inconsistent stack
maps, or missing classes are compiler defects even when a particular test does not
execute the failing path. Unsupported input must return a structured diagnostic
before class-file emission; internal invariant failures remain panics and are
compiler defects.

The direct lowering pipeline keeps this boundary tractable: semantic analysis
owns Java meaning, lowering selects explicit JVM instructions and verifier states,
the assembler owns layout and metadata, and the writer serializes an ordered plan
without synthesizing Java semantics.

## Current mechanics

The contract owns compatibility, validity, and determinism, while the architecture
guide owns how the current compiler achieves them. See
[Lowering](../architecture/lowering.md),
[Assembler and Metadata](../architecture/assembler-and-metadata.md), and
[Class File](../architecture/classfile.md). Exact local decision rules belong in
code doc comments and fixtures.

## Supported-program qualification

The contract applies only when all of these are true:

- The source satisfies [Language Support](language-support.md).
- The source is valid Java accepted by the configured reference compiler before
  njavac's result is considered.
- It does not reach any current defect or accidental-acceptance signature excluded
  by the language-support page.
- It stays within the documented source-line, method-code, and modified-UTF-8
  limits.
- Compilation uses the configured reference environment and corresponding njavac
  build.
- The same source filename is supplied to both compilers so `SourceFile` agrees.
- For CLI use, the public class name matches the source basename.

Outside that boundary, a diagnostic, panic, wrong class, or accidental acceptance
does not extend the supported language. Deliberate unsupported diagnostics,
accidental-acceptance exclusions, and known defects are listed on the support
page so the contract cannot hide them.

## Evidence and gates

The fixture corpus has two roles:

- `make correctness` is the fresh behavioral gate. It compiles every fixture with
  the configured `javac` and njavac, compiles with njavac a second time to require
  deterministic bytes, inspects the candidate class structure, and runs both
  classes through the persistent observer with JVM verification enabled. A
  fixture passes only when both classes verify, observations are conclusive, and
  termination, exception detail, stdout, and stderr match.
- `make record` and `make verify` manage deterministic njavac snapshots. Offline
  snapshot comparison is a fast inner-loop check and can be stale after fixture or
  compiler changes. It is not the behavioral authority.

Differential fuzzing applies the same behavioral oracle to every accepted pair.
For accepted classes, equal conclusive observations pass and differing observations
are a hard compiler finding. Invalid njavac rejections, internal panics, and
scheduled policy mismatches are hard findings. Byte differences between `javac`
and njavac are neither compared nor reported as findings.

The observer supplies empirical evidence for its generated subset; fixtures and
focused tests cover the supported surface. See
[Fuzzing](../tooling/fuzzing.md) and
[Fixtures and Snapshots](../tooling/fixtures-and-snapshots.md).
