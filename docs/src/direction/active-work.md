# Active Work

This page is the ordered infrastructure and confirmed-defect queue. Work proceeds
top to bottom. Completed work is deleted rather than retained as history.

Language-feature ordering lives in [Language Rungs](language-rungs.md). Unordered,
non-active improvements live in [Deferred Work](deferred-work.md). Target
boundaries live in [Architecture Direction](architecture.md).

## Confirmed compiler defects

These defects are known and outside the current cleanup scope. Address them as
separate approved cycles with focused behavioral regressions:

- `long >>> long` with constant operands is not treated as a constant expression;
  valid Java such as `byte b = (int)(1L >>> 1L);` is rejected or handled
  inconsistently with sibling shift forms.
- Debug builds panic on an `if` with an empty then arm and a short-circuit
  condition (frame handling in goto compaction).
- Oversized `Code`, constant-pool, modified-UTF-8, and source-line limits panic or
  wrap instead of returning a structured diagnostic.
- Lexer and literal handling has gaps around surrogates, non-ASCII text, Unicode
  escapes, out-of-range decimal literals, and invalid underscore placement.
- `System`/`String` resolution is textual and hard-coded; the compiler does not
  check that a public class filename matches its declaration.
- Diagnostic rendering assumes LF line endings and mishandles bare CR/CRLF.
- Condition preflight and code generation disagree on dead right operands in
  some short-circuit conditions.

## 1. Resume language rungs

Continue with the ordered [language rungs](language-rungs.md). If a rung exposes
another structural prerequisite, add the correct tidy-first infrastructure item
here and land it separately from the feature. Do not preserve a flawed boundary
to minimize the change.
