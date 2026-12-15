---
name: behavioral-rung
description: >-
  Workflow adapter for implementing a language rung or fixing a behavioral
  divergence under njavac's behavioral compatibility contract. Use for new
  operators, literals, statements, types, control flow, class-file structures,
  fixture mismatches, and fuzz findings.
---

# Behavioral Compatibility Work

This skill orchestrates the authoritative human workflow. It does not duplicate
compiler mechanics.

Before editing, read:

1. [`docs/src/reference/compatibility-contract.md`](../../../docs/src/reference/compatibility-contract.md)
2. [`docs/src/reference/language-support.md`](../../../docs/src/reference/language-support.md)
3. [`docs/src/contributing/research-method.md`](../../../docs/src/contributing/research-method.md)
4. [`docs/src/contributing/implementing-a-rung.md`](../../../docs/src/contributing/implementing-a-rung.md) for a feature, or [`docs/src/contributing/fixing-a-divergence.md`](../../../docs/src/contributing/fixing-a-divergence.md) for a bug
5. [`docs/src/direction/active-work.md`](../../../docs/src/direction/active-work.md)

Then follow that workflow end to end:

- Establish the supported or proposed boundary from the JLS, JVMS, OpenJDK
  references, and the configured reference compiler's observable behavior.
- Keep the lowering direct and deterministic; emitted bytecode must pass JVM
  verification and match observable reference behavior. Identical class-file
  bytes with `javac` are not a goal.
- Keep structural preparation separate from behavior changes when both are
  needed.
- Add edge-focused behavioral fixtures with globally unique matching basenames.
  Fixtures that guard runtime behavior must expose observable effects; njavac
  snapshots guard deterministic regressions.
- Add a deterministic fuzzer scenario for every newly established compiler
  behavior or boundary. If random generation cannot reliably reach the required
  shape or scale, schedule a stable typed-model case, preserve the later RNG
  stream, and declare one closed policy: `CurrentAcceptance`,
  `ExpectedUnsupported { code }`, or `ReferenceNegative { code }`. Link the case
  to its fixture; the fixture remains the authoritative regression oracle.
- Use `make help` and the [command guide](../../../docs/src/tooling/command-surface.md) to select cached, fresh, fuzz, worker, observer, and timing gates correctly.
- Update the authoritative support, architecture, research, and planning pages in
  the same change; delete completed planning entries.
- Run `make docs-check` and every behavior gate required by the workflow.
- Present the end-of-cycle reflection to the user and record only accepted,
  non-active improvements in [deferred work](../../../docs/src/direction/deferred-work.md).

Never accept invalid or behaviorally divergent bytecode, silently narrow a rung
to avoid a reachable case, or rely on byte equality with `javac` as proof of
correctness.
