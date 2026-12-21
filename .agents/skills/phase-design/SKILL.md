---
name: phase-design
description: Architectural alignment workflow before starting a language rung, refactor, crate or API change, or dependency addition in njavac. Use to resolve design choices via ask_question or question, record decisions in commit messages, and hand off to contract-design.
---
# Phase Design (`phase-design`)

Invoke before `contract-design` when starting a new language rung, restructuring a compiler layer, changing crate or CLI boundaries, or adding `Cargo.toml` dependencies.

## Procedure
- Define scope: state what the change solves, its inputs and outputs, crate and layer ownership (`lexer -> parser -> ast -> sema -> codegen -> classfile`), and what stays out of scope. Prefer small data-driven representations and minimal dependencies over boilerplate or speculative traits.
- Resolve open choices with the user via the question tool (`ask_question` / `question`) in concise rounds with concrete trade-offs and a `(Recommended)` option: semantic boundary, diagnostic codes, lowering and metadata layout, and exit criteria.
- Record ratified decisions and open risks in plain prose in the commit body (do not maintain a separate notes file). When changing supported syntax, crate boundaries, commands, or lints, update `.agents/`, `docs/`, and `README.md` in the same change and grep for retired terms, deleted AST or enum variant names, and scrubbed internal names across touched files before review.
- List the semantic, verification, determinism, and diagnostic invariants to formalize and hand off to `contract-design`.
- If a design or implementation fails twice on the same assumption, stop, report the root cause in at most three lines, and revisit the decision.
