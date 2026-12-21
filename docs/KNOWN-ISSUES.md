# Known Active Limitations

These are current active compiler, diagnostic, and verification limitations accepted within the stated bounds. Reassess any entry when its trigger, effect, mitigation, or governing requirement changes, and remove it once fixed and verified.

## Unicode escape and raw non-ASCII handling in string and character literals

Affected scope and observable limit: `crates/njavac-compiler/src/lexer/literal.rs` lacks a JLS 25 §3.3 pre-lex Unicode translation pass and decodes `\uXXXX` inside literal bodies after delimiter scanning:
- `\u005c` followed by another escape character (such as `"\u005ct"` or `'\u005ct'`) appends a literal backslash followed by `t` instead of translating `\u005c` before string or char escape processing (`"\u005ct"` silently emits `5C 74` instead of tab `09`, and `'\u005ct'` fails to compile).
- Raw non-ASCII source bytes and surrogate `\uD800`..`\uDFFF` escapes inside string literals are accepted and silently corrupted into Latin-1 mojibake or `U+FFFD` rather than returning a diagnostic.

Evidence: static inspection of `crates/njavac-compiler/src/lexer/literal.rs` (`read_escape`, `read_string`, `read_char`). Impact 10: valid ASCII source with `\u005c` escape sequences or non-ASCII/surrogate string literals can silently produce wrong runtime bytes. Frequency 1 (estimate over supported compilations): requires `\u005c` immediately preceding another escape component, raw non-ASCII bytes, or surrogate escapes inside literals.

Mitigation: ordinary ASCII literals and BMP non-backslash `\uXXXX` escapes compile and verify normally; `docs/LANGUAGE-SUPPORT.md` documents the missing pre-lex Unicode pass. Revisit when implementing full JLS 25 §3.3 Unicode translation and lexical literal hardening. Remove when pre-lex Unicode translation (or explicit lexical rejection) matches GraalVM CE `25.0.2` on differential fixtures covering `"\u005ct"`, `'\u005ct'`, raw UTF-8, and surrogate pairs.

## Unbounded native recursion depth across compiler stages

Affected scope and observable limit: recursive descent in `parser` (including `TypeLookahead` generic arguments and record patterns), `sema`, `codegen`, and boxed AST drop (`ast`) relies on the host thread stack without an explicit nesting cap. Valid or invalid inputs nested thousands of levels deep (such as deeply nested `do ... while (false);`, long flat additive chains in `case` expressions, or nested generic/record lookahead prefixes) can abort the compiler process with a Rust stack overflow instead of returning a structured `Diagnostic`.

Evidence: static inspection across `crates/njavac-compiler/src/{ast.rs,parser/,sema/,codegen/}`. Impact 9: compiler process aborts instead of emitting a diagnostic or compiling valid deep source. Frequency 1 (estimate over supported compilations): reachable today only on synthetically extreme nesting depths.

Mitigation: normal Java inputs and all current fixtures stay well below host stack limits. Revisit after full Java 25 language completeness when hardening frontend resource limits. Remove when deep nesting either runs iteratively or enforces an explicit checked nesting-depth boundary verified in an isolated subprocess test.

## Quadratic verifier-frame retention across sparse sibling loops and distinct label prefixes

Affected scope and observable limit: `sema` materializes a dense physical-slot `FrameLocal` vector per uncached verifier snapshot and retains all vectors in `MethodInfo`, while `codegen/assembler.rs` stores another owned `Vec<VerificationType>` in both `locals_map` and `locals_table` per unique state. Two valid flat shapes trigger multi-gigabyte peak allocation:
- Tens of thousands of uninitialized locals followed by thousands of sibling `{ int k = 0; while (b) {} }` blocks retain hundreds of millions of equivalent entries before assembly interning.
- Thousands of distinct sequential `int vN = 0; L: { break L; }` pairs retain quadratic prefixes even after interning (for 8,200 pairs, ~33.6M `FrameLocal` entries in `sema` plus ~67.3M `VerificationType` entries across `locals_map` and `locals_table`, ~2.42 GB estimated).

Evidence: static complexity trace of `crates/njavac-compiler/src/sema/analyzer.rs` (`materialize_state`, `push_loop`, `finalize_loop`), `crates/njavac-compiler/src/sema.rs`, and `crates/njavac-compiler/src/codegen/assembler.rs`. Impact 7: high memory consumption or out-of-memory failure on extreme valid methods. Frequency 1 (estimate over supported compilations): requires tens of thousands of sparse locals with thousands of sibling loops, or thousands of distinct prefix-extending branch targets in one method.

Mitigation: unchanged DA states reuse cached `FrameLocalsId` within scopes; ordinary methods stay compact. Revisit after language completeness when refactoring verifier-frame representation. Remove when equivalent states are shared before dense expansion, assembler stops duplicating unique vectors, and monotone append prefixes avoid quadratic retention, verified by a scaled entry-count test.

## Unused `if` exit frame retained when `then` diverges and `else` is non-empty

Affected scope and observable limit: `sema/analyzer.rs` materializes a `StmtFrames::Exit` snapshot for a dynamic `if` whenever either arm falls through, whereas `codegen/lowering/condition.rs` allocates an `if` end label for a non-empty `else` only when the `then` arm falls through. Repeated sibling blocks of the form `{ int x; if (b) break exit; else x = 1; }` after tens of thousands of uninitialized locals retain dense snapshots that no branch target reads (for 40,000 uninitialized locals and 2,000 blocks, ~80M unused `FrameLocal` entries).

Evidence: static trace of `StmtKind::If` in `crates/njavac-compiler/src/sema/analyzer.rs` and `gen_if` in `crates/njavac-compiler/src/codegen/lowering/condition.rs`. Impact 7: avoidable peak memory allocation on extreme sparse asymmetric branches. Frequency 1 (estimate over supported compilations): requires tens of thousands of uninitialized locals paired with thousands of diverging-`then` / assigning-`else` blocks.

Mitigation: ordinary methods have small slot counts and few diverging-`then` branches; emitted bytecode and `StackMapTable` remain valid. Revisit after language completeness alongside verifier-frame optimization. Remove when `sema` requests `if` exit frames only when lowering requires a join target from `then` and a regression test verifies zero unused high-slot snapshots.

## Cubic target scanning for deeply nested multi-label outer transfers

Affected scope and observable limit: `outer_transfers` in `sema/analyzer.rs` merges pending loop-escaping transfers by linear scan over the pending target list on every enclosing loop close, and label resolution scans `control_stack` linearly. A method with `T` distinct chained outer labels wrapping `D` nested loops whose innermost body transfers to all `T` labels performs `O(D * T^2)` target comparisons.

Evidence: static trace of `merge_outer_transfer` and `finalize_loop` in `crates/njavac-compiler/src/sema/analyzer.rs`. Impact 7: superlinear semantic-analysis time on deeply nested multi-label fan-out shapes. Frequency 1 (estimate over supported compilations): requires large simultaneous label count and loop nesting depth.

Mitigation: normal methods have small loop nesting and few distinct outer jump targets. Revisit after language completeness when optimizing flow tables. Remove when `outer_transfers` merges use target-indexed lookup or deferred closure verified with a bounded work-counter test.

## Simultaneous branch widening rejecting methods fitting below 65,535 bytes across switch padding

Affected scope and observable limit: `relax_branches` in `crates/njavac-compiler/src/codegen/assembler.rs` marks all out-of-range narrow branches on the same pass before recomputing switch alignment padding. When an outer branch widens ahead of a switch whose padding shrinks, a second borderline branch initially at `+32,768` shrinks to `+32,767` and would fit narrow, yet simultaneous widening widens both (+4 bytes for forward branches alone, or up to +10 bytes when the widened pair shifts switch padding from 0 to 3 bytes and forces a dependent backward `GOTO` from `-32,765` to `-32,773`). Methods whose single-widened layout fits in `65,526..=65,535` bytes can therefore be refused with `NJC0001` (`CodeTooLarge`). Never emits invalid bytecode or wrong runtime behavior.

Evidence: static layout derivations on `relax_branches` in `crates/njavac-compiler/src/codegen/assembler.rs` (65,535 -> 65,539 forward-only witness and 65,527 -> 65,537 cascading back-edge witness). Impact 5: avoidable compile-time refusal with structured `NJC0001` diagnostic. Frequency 1 (estimate over supported compilations): requires simultaneous borderline branches spanning alignment-sensitive switch padding within 10 bytes of the 65,535-byte JVMS method ceiling.

Mitigation: deterministic refusal via `NJC0001`; all accepted layouts remain strictly valid and verified. Revisit after language completeness when refining branch relaxation. Remove when borderline switch-spanning displacements are re-evaluated after forced preceding widenings and both exact-limit witnesses pass Docker boundary verification.

## Local variables shadowing `System` in `System.out.println` calls

Affected scope and observable limit: `sema/analyzer/attribution.rs` matches `System.out.println` by qualifier spelling without checking whether an in-scope local variable or parameter named `System` shadows the `java.lang.System` type name (for example `for (int System = 0; System < 1; System++) System.out.println(System);` compiles as a call to `java.lang.System.out.println` instead of failing with a semantic error).

Evidence: static inspection of `validate_call` in `crates/njavac-compiler/src/sema/analyzer/attribution.rs` and `docs/LANGUAGE-SUPPORT.md`. Impact 5: invalid negative input shadowing `System` compiles instead of returning `NJS0001`. Frequency 1 (estimate over supported compilations): affects only negative programs declaring a local or parameter named `System` alongside `System.out.println`.

Mitigation: documented boundary in `docs/LANGUAGE-SUPPORT.md`; real classes and name resolution are planned in `docs/ROADMAP.md`. Revisit when implementing general type and expression name resolution. Remove when in-scope locals and parameters shadow `System` per JLS 25 §6.5 and negative tests reject `System.out.println` under a local `System` while allowing a label named `System`.

## Bare-CR line and column displacement in rendered diagnostics

Affected scope and observable limit: `lexer.rs` tracks CR, LF, and CRLF line terminators for `LineNumberTable`, whereas diagnostic rendering in `crates/njavac-compiler/src/diagnostic.rs` splits and counts source lines only on LF. Source files using standalone CR (`\r`) report diagnostic line numbers on an earlier line with inflated byte columns. Emitted bytecode and `LineNumberTable` are unaffected.

Evidence: static inspection of `crates/njavac-compiler/src/lexer.rs` versus `crates/njavac-compiler/src/diagnostic.rs`. Impact 3: misreported line and column in error output. Frequency 2 (estimate over supported compilations): affects only standalone-CR source files that trigger diagnostics.

Mitigation: LF and CRLF files render accurate positions; `LineNumberTable` already handles CR, LF, and CRLF uniformly. Revisit after language completeness when unifying source line-map utilities. Remove when diagnostic rendering handles CR, LF, and CRLF identically and a bare-CR negative test verifies exact line and column output.

## Observer candidate shape check does not enforce public constructor or `main` return type

Affected scope and observable limit: `tools/Observe.java` validates class-file framing, raw bytecode and switch structure, `ClassFile::verify`, `-Xverify:all`, and reflective invocation of `main(String[])`, but reflection resolves `main` without checking its `void` return descriptor or verifying the presence and `public` access flag of the implicit no-argument constructor. Currently emitted `njavac` classes satisfy both invariants; only a future codegen regression altering constructor visibility or `main`'s return type could slip past observation.

Evidence: static inspection of `tools/Observe.java`, `crates/njavac-compiler/src/codegen/lowering.rs`, and `crates/njavac-compiler/src/lib.rs`. Impact 6: future regression in emitted class shape could pass differential execution undetected. Frequency 0 (over current verification runs): requires a future codegen change breaking constructor visibility or `main` descriptor.

Mitigation: `crates/njavac-compiler/src/lib.rs` unit tests decode `main` descriptors and constructor metadata (though not constructor access flags). Revisit when extending `njavac` to multiple methods, constructors, or class-shape checks in `Observe.java`. Remove when candidate shape verification asserts the public no-argument constructor and `public static void main(String[])` descriptor with negative probes in `--verify-observer`.

## Deferred mutation and harness guards (Frequency 0 today)

Affected scope and observable limit: five targeted test and harness guards are deferred until post-completeness hardening because the current compiler and harness implementations behave correctly today and only a future regression could trigger them:
- Mixed fallthrough-plus-continue branching `for` update reachability in `fixtures/control-flow/ForLoops.java` (Impact 7, Frequency 0).
- Mixed-block guarded-pattern precedence (`case 1: break; case String s when flag -> {}`), non-`when` identifier rejection (`case String s where flag:`), and prefix-stop (`case String s when !:`) probes in `crates/njavac-compiler/src/lib.rs` (Impact 4, Frequency 0).
- Outer-transfer propagation trap for `do` loops and final accumulator check for `switch` in `crates/njavac-compiler/src/fixture_sensitivity.rs` (Impact 4, Frequency 0).
- Stale-candidate deletion check in `crates/njavac-benchmark/tests/benchmark_cli.rs` (Impact 6, Frequency 0).
- Boundary case-name uniqueness assertion in `crates/njavac-benchmark/src/bin/benchmark/verify/boundaries.rs` (Impact 5, Frequency 0).

Evidence: static mutation audit across compiler and benchmark test suites. Impact 4 to 7 depending on the future regression class. Frequency 0 (over current verification runs): all five production paths currently pass and match their contracts.

Mitigation: all five production implementations were independently verified sound by static audit and Docker gates (`make test-full`). Revisit during post-completeness hardening or whenever touching the corresponding `for` reachability, switch lookahead, fixture validator, or benchmark harness code. Remove each item once its focused mutation test is added and verified to fail against the corresponding mutant.
