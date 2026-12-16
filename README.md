# njavac

`njavac` is an experimental Java 25 to JVM bytecode compiler written in Rust. It compiles a deliberately small Java subset into verified, deterministic class files (major version 69) behaviorally equivalent to the Docker-pinned GraalVM CE `25.0.2-graalce` reference compiler and JVM. Matching `javac` class-file bytes is not a requirement.

It is a compiler research project, not a drop-in replacement for `javac`.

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
- [Language Support](docs/LANGUAGE-SUPPORT.md): exact supported Java 25 subset, limits, deliberate refusals, and excluded areas.
- [Roadmap](docs/ROADMAP.md): active cleanup queue, queued compiler and tooling bugfixes, ordered language rungs, and deferred ideas.

## License

[MIT](LICENSE)
