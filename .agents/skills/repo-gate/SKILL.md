---
name: repo-gate
description: Execute the Docker-backed njavac repository gates (formatting, workspace tests, behavioral fixture correctness, observer self-verification, and compiler boundary verification). Use before finishing a task or diagnosing gate failures.
---
# Repo Gate (`repo-gate`)

## Procedure
- Run Docker-backed gates from the repository root (direct host Rust or JDK runs are fast diagnostics only, never acceptance evidence):
  - Default local verification loop: `make test` (runs formatting check, workspace clippy, workspace tests, and `--verify-all` in parallel inside the pinned Rust + GraalVM dev container; supports `FILE=fixtures/...` for a single fixture and `TEST=pattern` for filtered Rust tests). Use `make fmt` to format Rust code.
  - Hermetic release gate (required before landing language rungs, compiler rewrites, or oracle/build changes): `make ci`, which runs the parallel hermetic `Dockerfile` release build, formatting check, clippy, workspace tests, and `--verify-all` in the clean `ci` image matching GitHub Actions.
- Measure every shell command with `/usr/bin/time -p` and an explicit timeout.
- Never weaken fixtures, boundary checks, or verifier checks to pass a gate.

## Escalating Recurring Failures
When an audit finds a defect that passed the gate, or the same failure recurs two or more times:
- Prefer a workspace or compiler lint, a focused negative or mutation test, or an observable fixture or boundary check over ad-hoc regex scripts.
- Prune redundant manual prose from `.agents/skills/` and `.agents/rules/`.

## Output
Report exact commands, pass/fail status, and measured timings, or list each failing check with file and symbol.
