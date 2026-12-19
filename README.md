# njavac

`njavac` is a Java 25 to JVM bytecode compiler written in Rust. Its goal is a complete, functional Java 25 compiler emitting verified, deterministic class files (major version 69), excluding JSR 269 annotation processing and preview features.

JLS 25 and JVMS 25 are normative; the Docker-pinned GraalVM CE `25.0.2` compiler and JVM serve as the differential oracle, with confirmed reference `javac` bugs documented in [Known `javac` Bugs](docs/JAVAC-BUGS.md). Matching `javac` class-file bytes is not a requirement. The implementation is grown incrementally from the current subset in [Language Support](docs/LANGUAGE-SUPPORT.md) and is not yet a drop-in replacement for `javac`.

## Quickstart

All authoritative checks build and run through Docker so every comparison uses the pinned Rust toolchain and GraalVM 25 reference environment:

```bash
make clippy        # workspace clippy lints through the pinned Docker toolchain
make test          # workspace tests and fresh behavioral fixture checks
make correctness   # fresh behavioral verification against javac and JVM (supports FILE=...)
make inspect       # compile one source with njavac and inspect via javap (FILE=...)
make test-full     # full deterministic repository gate including differential fuzzing
make help          # list all Docker-backed targets
```

## Documentation

- [Manifesto and Architecture](docs/MANIFESTO.md): compatibility contract, compiler pipeline, workspace DAG, CLI/library entry points, diagnostics, and verification model.
- [Language Support](docs/LANGUAGE-SUPPORT.md): currently implemented Java 25 subset, limits, deliberate refusals, and permanent exclusions.
- [Known `javac` Bugs](docs/JAVAC-BUGS.md): JLS-first divergence policy and confirmed GraalVM CE `25.0.2` reference `javac` bugs with reproducers.
- [Roadmap](docs/ROADMAP.md): immediate foundational queue, ordered near-horizon language rungs, macro milestones to complete Java 25, and deferred ideas.

## License

[MIT](LICENSE)
