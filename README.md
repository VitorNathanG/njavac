# njavac

`njavac` is a Java 25 to JVM bytecode compiler written in Rust. Its goal is a complete, functional Java 25 compiler emitting verified, deterministic class files (major version 69), excluding JSR 269 annotation processing and preview features.

JLS 25 and JVMS 25 are normative; the Docker-pinned GraalVM CE `25.0.2` compiler and JVM serve as the differential oracle, with confirmed reference `javac` bugs documented in [Known `javac` Bugs](docs/JAVAC-BUGS.md). Matching `javac` class-file bytes is not a requirement. The implementation is grown incrementally from the current subset in [Language Support](docs/LANGUAGE-SUPPORT.md) and is not yet a drop-in replacement for `javac`.

## Quickstart

All authoritative checks build and run through Docker so every comparison uses the pinned Rust toolchain and GraalVM 25 reference environment:

```bash
make test                                  # full Docker-backed compiler validation (fmt, clippy, tests, correctness, corpus, observer, boundaries, instrumentation)
make test FILE=fixtures/basics/Arith.java  # focused behavioral check for one fixture (a file or a directory)
make test TEST=pattern                     # focused Rust unit/integration test filter
make corpus                                # programs that the compilers refuse or treat differently (or FILE=corpus/...)
make fmt                                   # format all Rust through the pinned Docker toolchain
make gate                                  # everything before a commit: make ci, then make speed
make compare BASE=HEAD                     # messages and class files against those of a commit
make ci                                    # hermetic release CI build and full verification
make inspect FILE=Probe.java               # compile one source, or a directory of sources, with njavac and inspect via javap
make help                                  # list all Docker-backed targets
```

## Documentation

- [Manifesto and Architecture](docs/MANIFESTO.md): compatibility contract, compiler pipeline, workspace DAG, CLI/library entry points, diagnostics, and verification model.
- [Language Support](docs/LANGUAGE-SUPPORT.md): currently implemented Java 25 subset, limits, deliberate refusals, and permanent exclusions.
- [Known `javac` Bugs](docs/JAVAC-BUGS.md): JLS-first divergence policy and confirmed GraalVM CE `25.0.2` reference `javac` bugs with reproducers.
- [Roadmap](docs/ROADMAP.md): ordered increments to complete Java 25, and deferred ideas.

## License

[MIT](LICENSE)
