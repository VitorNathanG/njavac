# Known Active Limitations

These are current active compiler, diagnostic, and verification limitations accepted within the stated bounds. Reassess any entry when its trigger, effect, mitigation, or governing requirement changes, and remove it once fixed and verified.

## Unbounded native recursion depth across compiler stages

Affected scope and observable limit: recursive descent in `parser` (including `TypeLookahead` generic arguments and record patterns), `sema`, `codegen`, and boxed AST drop (`ast`) relies on the host thread stack without an explicit nesting cap. Valid or invalid inputs nested thousands of levels deep (such as deeply nested `do ... while (false);`, long flat additive chains in runtime arithmetic, source classes that each extend a member class qualified by the next one, member classes inside each other, or nested generic/record lookahead prefixes), and class files with such a chain of sealed types in a cast, can abort the compiler process with a Rust stack overflow instead of returning a structured `Diagnostic`. Because one command compiles its files as one program, the abort leaves no class file for any of them.

Evidence: static inspection across `crates/njavac-compiler/src/{ast.rs,parser/,sema/,codegen/}`, plus the smallest aborting sizes measured in the pinned Linux container with an 8 MiB main-thread stack (to about 1% in release and 20 levels in debug):

| Shape | Release | Debug |
| --- | --- | --- |
| Chain `e.new In() { }.self().new In() { }` | 1,690 | 280 |
| Concatenation in nested call arguments `q(q("s" + 1) + 1)` | 1,800 | 240 |
| Plain nested calls `q(q(s))` | 2,200 | 340 |
| Nested anonymous classes `new X(new X(null) { }) { }` | 2,290 | 370 |
| Nested object creations `new X(new X(null))` | 2,800 | 590 |
| Nested `try` statements with `catch` and `finally` | 4,230 | 260 |
| Nested blocks | 4,250 | 540 |
| Nested `synchronized` statements | 4,250 | 540 |
| Nested `try` statements with `catch`, `finally`, or a resource; each resource of a list counts | 4,250 | 430 |
| Flat `a.clone().clone()` chain | 4,530 | 680 |
| Nested array creations `new int[]{new int[]{1}[0]}[0]` | 4,690 | 430 |
| `else if` chain | 6,140 | 520 |
| Nested parenthesized `(a - (a - ...))` | 6,540 | 880 |
| Flat `&&` chain | 8,150 | 1,210 |
| Chained assignments to a field `i = i = 1` | 8,150 | 1,040 |
| Nested indexing `a[a[0]]` | 9,340 | 680 |
| Chained `?:` | 9,670 | 1,110 |
| Flat `a + a + ...` | 24,890 | 4,640 |
| Flat chain of field selections `n.n.n` | 21,800 | 3,360 |
| Nested array initializer braces `{{...}}` | 37,300 | 4,860 |

A `finally` block whose jump runs the next outer `finally` block adds up the depth of all of them. `try` statements whose `finally` blocks hold a `return` in 20 nested blocks abort from about 950 nested statements on in a release build, and from about 105 in a debug build.

The binary names of member classes inside each other grow with the depth: 1,500 of them ran out of memory, and 400 took 155 ms. File systems with names of up to 255 bytes cannot hold the class files of such depths.

Impact 9: compiler process aborts instead of emitting a diagnostic or compiling valid deep source. Frequency 1 (estimate over supported compilations): reachable today only on synthetically extreme nesting depths.

Mitigation: normal Java inputs and all current fixtures stay well below host stack limits. Revisit after full Java 25 language completeness when hardening frontend resource limits. Remove when deep nesting either runs iteratively or enforces an explicit checked nesting-depth boundary verified in an isolated subprocess test.

## Quadratic memory for verifier locals of many distinct branch targets

Affected scope and observable limit: `codegen` keeps the types of all local slots once for each distinct state that a branch, a `switch`, or a label needs, and converts each state that a frame needs to its own list of verification types. A method whose branch targets each see one more local, such as thousands of `int vN = 0; if (c) { }` pairs, therefore uses memory proportional to the number of states times the number of locals.

Evidence: executed measurement of one method with 7,200 such pairs: 1.2 GB peak. Impact 7: high memory consumption or out-of-memory failure on extreme valid methods. Frequency 1 (estimate over supported compilations): requires thousands of branch targets with different locals in one method.

Mitigation: equal states are stored once, and locals without a value at the end of a state take no space. Revisit after language completeness when refactoring verifier-frame representation. Remove when states that extend each other share their common part, verified by a scaled entry-count test.

## Quadratic memory for operand stacks live across many branches

Affected scope and observable limit: `verification_stack` in `crates/njavac-compiler/src/codegen/assembler.rs` converts every distinct operand stack to its own `Vec<VerificationType>`, and each entry owns a copy of its class name or array descriptor. A method that branches at thousands of different stack depths therefore uses memory proportional to branches times depth times descriptor length.

Evidence: executed measurement of one method with 6,500 conditionals evaluated over live operands: 6.6 GB peak and 16 s with 255-dimension arrays, and 1.9 GB with `int[]`. Impact 7: high memory use or an out-of-memory failure on an extreme valid method. Frequency 1 (estimate over supported compilations): requires thousands of conditionals nested in one expression.

Mitigation: identical stacks are stored once, so branches over an unchanged stack add no entries. Revisit after language completeness when refactoring verifier-frame representation. Remove when stack entries share their names and prefixes, verified by a scaled entry-count test.

## Repeated visits of nested loops that assign outer variables

Affected scope and observable limit: the check of definite assignment visits the body of a loop twice if the loop can assign again a variable that is definitely unassigned before it, and once more for each such loop around it, so that `D` such loops take `D + 1` visits of the innermost body.

Evidence: executed measurement of a method with 1,200 such loops, which compiles in 147 ms; 300 of them take 9 ms. Impact 2: longer compile time only. Frequency 1 (estimate over supported compilations): requires hundreds of nested loops.

Mitigation: what a loop assigns is kept after its first visits, so the number of visits does not double with each loop. Remove when the number of visits does not depend on the nesting depth.

## Simultaneous branch widening rejecting methods fitting below 65,535 bytes across switch padding

Affected scope and observable limit: `relax_branches` in `crates/njavac-compiler/src/codegen/assembler.rs` marks all out-of-range narrow branches on the same pass before recomputing switch alignment padding. When an outer branch widens ahead of a switch whose padding shrinks, a second borderline branch initially at `+32,768` shrinks to `+32,767` and would fit narrow, yet simultaneous widening widens both (+4 bytes for forward branches alone, or up to +10 bytes when the widened pair shifts switch padding from 0 to 3 bytes and forces a dependent backward `GOTO` from `-32,765` to `-32,773`). Methods whose single-widened layout fits in `65,526..=65,535` bytes can therefore be refused with `NJC0001` (`CodeTooLarge`). Never emits invalid bytecode or wrong runtime behavior.

Evidence: static layout derivations on `relax_branches` in `crates/njavac-compiler/src/codegen/assembler.rs` (65,535 -> 65,539 forward-only witness and 65,527 -> 65,537 cascading back-edge witness). Impact 5: avoidable compile-time refusal with structured `NJC0001` diagnostic. Frequency 1 (estimate over supported compilations): requires simultaneous borderline branches spanning alignment-sensitive switch padding within 10 bytes of the 65,535-byte JVMS method ceiling.

Mitigation: deterministic refusal via `NJC0001`; all accepted layouts remain strictly valid and verified. Revisit after language completeness when refining branch relaxation. Remove when borderline switch-spanning displacements are re-evaluated after forced preceding widenings and both exact-limit witnesses pass Docker boundary verification.

## Limits that count jumps without code

Affected scope and observable limit: a jump to the code that follows it has no code, but this is known only when the method is complete. Two checks before that count such jumps: `gen_cleanup` refuses a copy of a `finally` block behind more than 65,535 instructions, and `add_handler_rows` counts rows whose range has only such jumps. A method with 65,536 statements `L: { break L; }` before a `return` in a `try` statement with a `finally` block is refused with `NJC0001`, although its code is small.

Evidence: execution trace of both checks. Impact 4: a valid method is refused. Frequency 1 (estimate over supported compilations): requires tens of thousands of jumps to the next statement in one method.

Mitigation: the refusal is a structured diagnostic. The check in `gen_cleanup` also limits the work for nested `finally` blocks, whose copies multiply, so it cannot go. Remove when both checks count only instructions with code.

## Bare-CR line and column displacement in rendered diagnostics

Affected scope and observable limit: `lexer.rs` tracks CR, LF, and CRLF line terminators for `LineNumberTable`, whereas diagnostic rendering in `crates/njavac-compiler/src/diagnostic.rs` splits and counts source lines only on LF. Source files using standalone CR (`\r`) report diagnostic line numbers on an earlier line with inflated columns. Emitted bytecode and `LineNumberTable` are unaffected.

Evidence: static inspection of `crates/njavac-compiler/src/lexer.rs` versus `crates/njavac-compiler/src/diagnostic.rs`. Impact 3: misreported line and column in error output. Frequency 2 (estimate over supported compilations): affects only standalone-CR source files that trigger diagnostics.

Mitigation: LF and CRLF files render accurate line numbers; `LineNumberTable` already handles CR, LF, and CRLF uniformly. Revisit after language completeness when unifying source line-map utilities. Remove when diagnostic rendering handles CR, LF, and CRLF identically and a bare-CR negative test verifies exact line and column output.

## Stack-trace lines around folded and rewritten expressions

Affected scope and observable limit: the reference compiler folds and rewrites some expressions before it assigns lines, while `njavac` uses the line of the source operator or token. When a statement, declarator, loop condition with its parentheses, `for` update, or `switch` header contains one of these forms and spans several lines, a stack-trace frame can name another of its lines:
- `&&` or `||` whose left operand is folded by either compiler, or `?:` whose condition is. In `while (CHECK` / `&& a[i] > 0)` with a constant `CHECK`, the reference trace names the second line and `njavac` names the first;
- `!` over a folded operand that is not a constant expression, as in `(!(true || c)) ? a : b`;
- a constant `long >>> long`, which only `njavac` folds, as in `(1L >>> 1L == 0) ? a : b`, or a condition that uses a constant variable initialized with one;
- `==` or `!=` with one operand of the null type and the other of the null type or a constant `String`, as in `null == null ? a : b`;
- a `+` chain with adjacent string literals or text blocks. In `c ? "none" : "first " +` / `"second " +` / `a[i]`, the reference trace names the third line and `njavac` names the second;
- a compound assignment to a local variable or field whose right side applies a unary operator, `++`, `--`, or another compound assignment to the same variable, or to the same field of any object, as in `c ? (x /= -x) : 0`;
- a condition that is a constant field selected through an expression, as in `this.K ? a : b`, which only the reference compiler folds after it evaluates the qualifier;
- a condition or `switch` selector of a wrapper class that starts on another line than the `(` before it, and a field or array element in parentheses as the variable of `++`, `--`, or a compound assignment. For a null `flag` in `if (` / `flag)`, the reference trace names the first line and `njavac` names the second;
- an empty `switch` on a `String`. For `switch` / `(s) { }`, the reference trace names the line of the `(` and `njavac` names the line of `switch`.

Separately, a method with code both at or below and above line 65,535 can differ without any of these forms. Class files cannot record a higher line, so instructions above it keep the last recorded one, or none. The two compilers can differ in that line, for example for a constant local variable, for which only `njavac` emits code.

The JVM can throw a `StackOverflowError` on entry to a method, and the innermost frame then names the line of the method's first instruction. The two compilers can differ in that line, even with one statement per line, when only one of them emits code for the first statement. For a constant local variable, or an `if` that compares `null` with `null` or with a constant `String`, `njavac` names the line of that statement and the reference compiler names the next line that emits code. For an `if` whose condition only `njavac` folds, such as `1L >>> 1L == 5`, it is the reverse.

Exception class and method names are unaffected, and so are program results, unless the program catches the exception and reads the line from its stack trace. The text that the JVM generates for a `NullPointerException` can differ for a condition or a compound assignment in this list, because it describes how the bytecode obtained the null value.

Evidence: differential runs over 29,941 generated programs with random line breaks. In the 21,999 programs without these forms, no line differed. In the others, every difference in line belonged to a clause that contains one. In 24 methods `njavac` also emits unreachable instructions that the reference compiler drops after folding a comparison with `null`; the lines of the remaining instructions were compared as well. In another 6,400 generated programs that use constructors, instance members, and `new`, 37 traces differed, each in a clause with one of these forms. Executed reproducers cover what the generator does not produce: line 65,535, `StackOverflowError` on method entry, folded loop conditions, and an empty `switch`. Impact 5: a frame names the wrong line of the right method. Frequency 1 (estimate over supported programs): needs an exception and one of these forms with a line break inside the statement or clause that contains it, a method that crosses line 65,535, or a stack overflow on method entry.

Mitigation: apart from a `StackOverflowError` on method entry, a statement or clause written on one line, at or below line 65,535, reports its exact line. Remove an item, or the paragraph on line 65,535 or `StackOverflowError`, when `njavac` reports the reference line for that case and a unit row or fixture covers it.

## Forward compound assignment in an initializer refused as in `javac`

Affected scope and observable limit: `static int x = (y += 1); static int y;` returns `NJS0001`, and so does the same form with instance fields and in initializer blocks. JLS 25 §8.3.3 exempts a simple name on the left-hand side of an assignment expression, and §15.26 counts compound assignment as one. The reference compiler exempts only simple assignment and also refuses the program.

Evidence: executed differential reproducers for static fields, instance fields, and an instance initializer block; `check_unqualified_field_order` in `crates/njavac-compiler/src/sema/analyzer.rs` applies to every target that is also read. Impact 4: a program that a literal reading permits is refused by both compilers. Frequency 1 (estimate over supported compilations): requires a compound assignment to a field declared later.

Mitigation: `ClassName.y += 1` and `this.y += 1` compile. `njavac` deliberately follows the reference compiler. Remove when the reference compiler accepts the form and `njavac` does too.

## Blank `final` instance fields checked at `return` as in `javac`

Affected scope and observable limit: JLS 25 §8.3.1.2 requires a blank `final` instance field to be definitely assigned and not definitely unassigned at the end of every constructor, and chapter 16 counts every variable as both assigned and unassigned after a `return`. Read literally, `final int x; C(boolean b) { if (b) return; x = 1; }` is legal and `C() { x = 1; return; }` is not. `njavac` and the reference compiler require the assignment before each `return`, or in a `finally` block that runs after it, so they refuse the first with `NJS0001` and accept the second. They do not check that the field is not definitely unassigned. They therefore also accept a constructor whose end is unreachable, such as `C() { while (true) {} }`, and one that follows a loop whose condition is never false, as in `static boolean f() { return true; } { while (f() || true) {} } C() {}`.

Evidence: executed differential reproducers; `visit_return` in `crates/njavac-compiler/src/sema/assignment/statements.rs` runs for each `return`, and `require_fields_assigned` at the end of the constructor. Impact 4: both compilers refuse a program that a literal reading permits. Frequency 1 (estimate over supported compilations): the refusal requires a constructor that returns early and leaves a blank `final` field unassigned, which is usually a mistake.

Mitigation: assigning the field before the `return` or in such a `finally` block compiles. `njavac` deliberately follows the reference compiler, so a constructor that returns has assigned the field. Remove when both compilers follow the literal rule for all four forms, or when JLS adopts the rule of the reference compiler.

## Assignment through `this` to an initialized or inherited field in constructor call arguments refused as in `javac`

Affected scope and observable limit: `int x = 1; C(int a) {} C() { this(this.x = 5); }` returns `NJS0001`, and so does `super(this.y = 5)` with a field `y` of the superclass. JLS 25 §6.5.6.1 forbids the simple names there because `x` has an initializer and `y` is inherited, but §15.8.3 states no such condition for `this.x` and `this.y`. The reference compiler refuses all these forms. For `y`, the JVM would refuse the class (JVMS 25 §4.10.1.9).

Evidence: executed differential reproducers; `check_early_assignment` in `crates/njavac-compiler/src/sema/analyzer.rs` applies to both forms. Impact 4: a program that a literal reading permits is refused by both compilers. Frequency 1 (estimate over supported compilations): requires an assignment in the arguments of `this(...)` or `super(...)` to a field that also has an initializer or is inherited.

Mitigation: the initializer overwrites the field, so the assignment could affect only code that reads the field before its initializer runs. `njavac` deliberately follows the reference compiler. Remove when the reference compiler accepts the form and `njavac` does too.

## Private field of an enclosing superclass in constructor call arguments accepted as in `javac`

Affected scope and observable limit: `class A { private int x; class In extends A { In(int i) {} In() { this(x); } } }` is accepted and reads `x` of the enclosing instance. JLS 25 §6.5.6.1 forbids a simple name of a field of `A` in the early construction context of any subclass of `A`, although `In` does not inherit this one. The reference compiler accepts it too (Impact 2, Frequency 1).

Evidence: executed reproducer with both compilers. The frequency is an estimate over supported compilations.

Mitigation: the instance exists, and `A.this.x` in its place is valid. Remove when both compilers follow the literal rule, or when JLS adopts the behavior.

## `NullPointerException` text for a `String` `switch` on `null`

Affected scope and observable limit: when the selector is `null`, the JVM's message names the value on which `hashCode()` was called. For a `switch` with at least one label, the reference compiler copies the selector into a temporary local and calls `hashCode()` on the copy, while `njavac` calls it on the selector value, so the messages name different sources (`"<local5>" is null` against `"<local4>" is null`, or against `"<local4>[0]" is null` for an array element). The exception class is the same, and so is the failing call when the `switch` has a `case`. For a `switch` with only a `default` label, `njavac` calls `Objects.requireNonNull` instead: the message is missing and the trace has one more JDK frame, which displaces the outermost frame in a trace that reaches the JVM limit of 1,024.

Evidence: executed differential reproducer; `String` `switch` lowering in `crates/njavac-compiler/src/codegen/lowering/`. Impact 2: different message text on standard error. Frequency 2 (estimate over supported programs): requires a `null` `String` selector, and an exception that is not caught or whose message is printed.

Mitigation: none needed for program results. Whether JVM-generated messages that depend on local layout belong to the compatibility contract is undecided. Remove when a `switch` with only a `default` label no longer adds a frame and that question is decided, either by calling `hashCode()` on a copy or by excluding such text from the contract.

## Source paths that are not UTF-8 refused

Affected scope and observable limit: a source path that is not valid UTF-8 is reported like a file that cannot be read, so nothing is compiled. The reference compiler accepts such a path. The values of `-d`, `--system`, and `JAVA_HOME` can have any bytes.

Evidence: a CLI test covers the refusal; `read_inputs` in `crates/njavac/src/main.rs` needs a UTF-8 path because `SourceUnit::source_file` is a string. Impact 4: valid files on the same command line are not compiled either. Frequency 1 (estimate over supported compilations): requires a non-UTF-8 path.

Mitigation: a relative path from inside the affected directory works when the file name itself is valid UTF-8. Revisit when completing `javac` CLI support. Remove when such a path compiles.

## Imprecise diagnostic positions

Affected scope and observable limit: accept and reject decisions are correct, but the reported position is not always at the error:
- A class that depends on itself can be reported at a member class that is not on the cycle, if another class imports that member class and extends it (Impact 2, Frequency 1).
- A missing operand or type is reported at the next token, which can be on a later line (Impact 2, Frequency 1).
- A limit of the class file is reported at the statement or declarator, not at the expression that exceeds it (Impact 2, Frequency 1).
- The caret line counts each character as one column, so it is misaligned after wide and combining characters (Impact 1, Frequency 1).
- A source file that is not valid UTF-8 is refused without a line or column (Impact 2, Frequency 1).

Evidence: executed reproducers comparing both compilers' output. Frequencies are estimates over compilations of supported programs, including failed ones.

Mitigation: the message names the class or the file. Revisit when adding multi-error recovery. Remove each item once a negative test pins the exact position.

## Internal names and misleading codes in diagnostics

Affected scope and observable limit: some refusals are correct but describe the problem in the wrong terms:
- `switch (null) { default: ... }` returns `NJS0001` although the reference compiler accepts it (Impact 2, Frequency 1).
- ``cannot assign `String` to `String` `` names both types alike if one is a source class `String` of the unnamed package (Impact 1, Frequency 1).
- `var x =` and `int _ =` return `NJP1001` before the parser reads what follows, also if that is not valid Java, as in `var x = 1, y = 2;`, `int _ = 1, _;` and `try (Q _ = a, r = b) { }` (Impact 1, Frequency 1).
- Errors of `this(...)`, `super(...)`, and implicit constructor calls name the class with its package, and those of `new` as the source does (Impact 1, Frequency 1).
- A library class whose own name contains `$` is written with `.` in its place in some messages, such as `q.A.B` for a top-level class `q.A$B` (Impact 1, Frequency 1).
- Some refusals with `NJS1001` name a cause that need not be there, or none: ``an assignment to field `f` ``, ``overriding the generic method `m` `` and ``inheriting the generic method `m` ``, both also if no method is generic, ``implementing `m` of `I` with another generic result``, ``inheriting `m` with different generic results``, `several methods with equivalent signatures`, `this comparison of library types`, and `a conditional expression that perhaps is an array as the argument of a signature polymorphic method`. A refused call, and the refusal of a result, a field, or a class whose inherited methods are not known, name a kind of cause, but not the type or the file. They can name a lower bound or a type argument if a limit, a missing class file, class files that disagree, or a type that is not known completely are behind it, a missing or damaged class file if class files disagree or the program uses too many classes, and a mismatch in the class files if only one class file has a signature with fewer parameters than the descriptor, which JVMS 25 §4.7.9.1 permits, or does not fit a class of the source. They name a type argument if the value is a class literal, can have a raw type, or belongs to an inner class of a generic class, although the source shows the type argument or has none (Impact 1, Frequency 2).

Evidence: executed reproducers. Frequencies are estimates over compilations of supported programs, including failed ones.

Mitigation: every case is refused before class-file emission. Revisit when adding multi-error recovery. Remove when each class is named as the source names it and unsupported forms return `NJS1001` or `NJP1001` with the name of the missing feature.

## Array types above 255 dimensions and calls above 255 slots refused in unreachable code

Affected scope and observable limit: a local declaration or array creation whose type has more than 255 dimensions returns `NJC0001` even in code the reference compiler does not emit, for example inside `if (false)`, after `if (true) return;`, in an unselected constant `?:` arm, or in an operand skipped by `false &&`. The reference compiler accepts those programs, because no class-file descriptor is written. The same holds for a call of a signature polymorphic method with more than 255 parameter slots.

Evidence: executed differential reproducers for the listed positions; `resolve_type` in `crates/njavac-compiler/src/sema.rs` checks the limit when it resolves a type. Impact 5: avoidable structured refusal. Frequency 1 (estimate over supported compilations): requires more than 255 bracket pairs, or a call with more than 255 parameter slots, in dead code.

Mitigation: deterministic refusal via `NJC0001`; the reference compiler also refuses such types in reachable code. Revisit when refining dead-code emission. Remove when the limit is checked only where a descriptor or instruction is emitted and each listed position passes boundary verification.

## Operands unboxed as early as in `javac`

Affected scope and observable limit: an operand of a wrapper class is unboxed right after its own evaluation. With a null `Integer n`, `n + f()`, `n += f()`, `a[n] = f()`, and `m(n, f())` with an `int` parameter throw `NullPointerException` before `f()` runs, and `a[9] = n` does so before the check of the index. JLS 25 §15.7.2, §15.12.4.5, and §15.26 evaluate the operands first, and name the conversion after that. The cast of a value that a lower bound outside the bound of its type parameter permits stands at the same place. So on a `Num<? super String>` with `class Num<T extends Number>`, `num.two("x", f())` throws its `ClassCastException` before `f()` runs, and `num.set("x")` and `num.value = "x"` throw it for a null `num`, for which §15.12.4.4 and §15.26.1 require the `NullPointerException`. With `class Of<T extends Integer>`, `ints[9] = of` for an `int[]` and an `Of<? super Object>` throws it before the check of the index.

Evidence: executed reproducers; both compilers behave alike for the unboxing, and the reference compiler has that cast for a value from a variable, a field or a call that goes to a type variable, but not for a literal, a boxed value or a new object. Impact 2: the order of a side effect and an exception can differ from a literal reading. Frequency 1 (estimate over supported compilations): needs a null wrapper object, or a value that only a lower bound outside the bound permits, and a side effect or a second failure in the same expression.

Mitigation: results match the reference compiler, except for that cast. Remove when the order is confirmed or changed.

## Operands of a concatenation converted as early as in `javac`

Affected scope and observable limit: an operand of a string concatenation is converted to a string right after its own evaluation. With `StringBuilder b = new StringBuilder("a")`, `b + ("" + b.append("b"))` gives `aab`. JLS 25 §15.7.2 evaluates the operands before any part of the operation, and read literally that gives `abab`. §15.18.1 does not name the time of the conversion.

Evidence: executed reproducer; both compilers behave alike. Impact 2: the text of a changed object can differ from a literal reading. Frequency 1 (estimate over supported compilations): a later operand must change an object that an earlier one gives.

Mitigation: results match the reference compiler. Remove when the order is confirmed or changed.

## Assigned variables after `?:` with operands of type `Boolean`

Affected scope and observable limit: JLS 25 §16.1.5 has separate rules for the states when true and when false if the operands are "boolean-valued", and does not define that for the type `Boolean`. `njavac` applies them if one operand has the type `boolean` and the other `Boolean`, but not if an operand is a `?:` with a `null` operand. So `if (c ? r && (x = 1) > 0 : (b = (x = 2) > 0))` with a `Boolean b` assigns `x` for the first branch, although the reference compiler refuses a read of `x` there, and `if (c ? r && (x = 1) > 0 : ((x = 2) > 0 ? true : null))` does not, as under the reference compiler.

Evidence: executed reproducers. Impact 1: `x` has a value on every path of the program that only `njavac` accepts. Frequency 1 (estimate over supported compilations): needs an assignment inside such a condition.

Mitigation: use operands of type `boolean`. Remove when the meaning of the term is confirmed.

## `byte` constants converted to `char`, `Short` and `Character` as in `javac`

Affected scope and observable limit: `char c = (byte) 1;`, `Short s = (byte) 1;` and `Character c = (byte) 1;` compile, and so does the label `case (byte) 1` over a `char`. For a constant, JLS 25 §5.2 also permits a narrowing conversion, and one before boxing, but the conversion from `byte` to `short` is a widening one, and the one from `byte` to `char` is both (§5.1.4).

Evidence: executed reproducers; both compilers accept the programs. Impact 1: a program that a literal reading forbids compiles, with the value of the constant. Frequency 1 (estimate over supported compilations): needs a constant cast to `byte` as the value of such a variable or as such a label.

Mitigation: results match the reference compiler. Remove when the programs are refused or the rule is confirmed.

## `?:` over unrelated array types accepted as in `javac`

Affected scope and observable limit: `c ? new int[1][] : new long[1][]` compiles, with an array of `Object & Cloneable & Serializable` as its type. The same holds for one-dimensional arrays whose components share several interfaces, such as `Integer[]` and `String[]`. Read literally, JLS 25 §4.10.4 and §4.9 require a compile-time error, because the candidate bounds are `Cloneable[]` and `Serializable[]` and neither is a subtype of the other. [Known `javac` Bugs](JAVAC-BUGS.md) records the specification gap.

Evidence: executed differential reproducer; `least_upper_bound` in `crates/njavac-compiler/src/sema/subtyping.rs` peels shared dimensions as the reference compiler does. Impact 2: a program that a literal reading forbids compiles, with the same behavior as under the reference compiler. Frequency 1 (estimate over supported compilations): requires arrays of unrelated component types in one `?:`.

Mitigation: results match the reference compiler. Whether to keep this or to return `NJS0001` is undecided; refusing would reject programs the reference compiler accepts. Remove when the choice is ratified.

## Dead code behind null comparisons counted toward the method size limit

Affected scope and observable limit: comparisons of `null` with `null` or with a `String` literal are not JLS 25 §15.29 constant expressions, so `njavac` emits both branches of `if (null != null) { ... }` and `if (null == "a") { ... }`. A method that exceeds 65,535 bytes only because of such a branch is refused with `NJC0001`, while the reference compiler drops the branch and accepts it.

Evidence: executed differential reproducers with 66,006-byte and 66,415-byte methods. Impact 5: avoidable structured refusal. Frequency 1 (estimate over supported compilations): requires such a comparison guarding code near the method size limit.

Mitigation: methods that fit behave identically, except for the stack-trace lines described in [Stack-trace lines around folded and rewritten expressions](#stack-trace-lines-around-folded-and-rewritten-expressions). Revisit when refining dead-code emission. Remove when branches decided by null literals are omitted without treating the comparison as a constant expression.

## Unread constant locals emitted into bytecode

Affected scope and observable limit: every `final` local with a constant initializer is loaded and stored, even when all its uses are folded. Two valid shapes are refused with `NJC0001` while the reference compiler accepts them: a method that exceeds 65,535 bytes only because of those stores, and a constant `String` local above 65,535 Modified UTF-8 bytes but below 65,535 characters that is used only in folded comparisons.

Evidence: executed differential reproducers with 13,000 `final int` locals and with a 22,000-character CJK constant; `gen_local_decl` in `crates/njavac-compiler/src/codegen/lowering/body.rs` always emits the store. Impact 5: avoidable structured refusal. Frequency 1 (estimate over supported compilations): requires a method near the size limit or an oversized non-ASCII constant.

Mitigation: programs within the limits behave identically, except for the line that a `StackOverflowError` on method entry can name. Revisit when refining dead-code emission. Remove when unread constant locals emit no code, verifier frames treat their slots as unset, and both shapes pass boundary verification.

## Unbounded memory in constant `String` folding

Affected scope and observable limit: constant concatenations are built in full before the 65,535-byte limit is checked. Repeated doubling (`S1 = S0 + S0; S2 = S1 + S1; ...`) of a 2-character constant exhausts a 1.5 GB container at 28 doublings, so the operating system kills the process instead of `njavac` returning `NJC0001`. No class file is written for any file of the command. The source is already invalid from the 15th doubling, except inside dead or comparison-folded contexts.

Evidence: executed reproducer; `PendingStringConcat::materialize` in `crates/njavac-compiler/src/sema/constants.rs` has no length bound. Impact 9: the compiler process is killed without a diagnostic. Frequency 1 (estimate over supported compilations): requires deliberately exponential constants.

Mitigation: linear constant chains stay cheap. Revisit when hardening frontend resource limits. Remove when the combined length is checked before allocation and an oversized constant returns `NJC0001` in an isolated subprocess test.

## Reference `javac` divergences missing from the bug catalog

Affected scope and observable limit: `njavac` follows JLS 25 in the cases below or refuses the program, but [Known `javac` Bugs](JAVAC-BUGS.md) has no entry for them, so a differential run reports a false `njavac` failure:
- `over(make())` with the methods `over(Two<? extends N<? super Deep<Deep<String>>>, String>)` and `over(Object)`, the result type `Two<Deep<String>, Integer>`, and `class Deep<X> implements N<N<? super Deep<Deep<X>>>>`: `javac` ends with a `StackOverflowError`. `Integer` is not `String` (§4.5.1), so only the second method applies. With the type arguments of `Two` in the other order `javac` selects it (Impact 2, Frequency 1).
- `double d = b ? i : f;` with `int i` (or `long`) and `float f`: `javac` widens the chosen arm directly to `double` and skips the `float` conversion required by §15.25.2. For `i = 16777217` it prints `1.6777217E7`; the correct value is `1.6777216E7`. Parenthesizing the conditional hides the bug (Impact 3, Frequency 2).
- `if ((hit() ? null : null) == null)`: `javac` never calls `hit()` when the comparison is a condition, although §15.7 and §15.25 require evaluating it (Impact 2, Frequency 1).
- `int u; if (!(null == null || true)) { System.out.println(u); }`: `javac` emits a class that fails with `VerifyError` (Impact 1, Frequency 1).
- `switch (a) { case 1: int v; break; default: p(c ? (v = 3) : 1); }`, where no other local is live: `javac` emits a class that fails with `VerifyError` (Impact 1, Frequency 1).
- `"\u005c\\u002f"`: `javac` accepts the literal, although under §3.3 the last backslash follows one raw backslash and cannot start a Unicode escape (Impact 2, Frequency 1).
- `i + A + i + B` with a runtime `i` and constants `A` and `B` of 33,000 characters each: `javac` merges the literals into one recipe and refuses it as too long, although each constant fits JVMS 25 §4.4.7 (Impact 2, Frequency 1).
- `((false ? s : "") + t) == ((false ? s : "") + t)` with a runtime `boolean t = true`: `javac` prints `true`, although §15.18.1 requires newly created strings (Impact 2, Frequency 1).
- A `SUB` character (`0x1A`) that is not the last input character and not inside an identifier, where §3.8 permits it: `javac` accepts it, although §3.5 ignores it only in last position (Impact 2, Frequency 1).
- `while (b && false) { y = 3; } y = 7;` with a blank `final int y`: `javac` accepts the second assignment. The catalog entry on dead-branch assignments in loops records only the `if (false)` form (Impact 2, Frequency 1).
- A class that inherits a method with type parameters and a `default` method of an interface with the same erasure: `javac` accepts it if only the bounds of the type parameters differ (§8.4.8.3). It also accepts it if only the inherited method has type parameters, whether that method is `static` or not (§8.4.8.3, §8.4.8.4). `njavac` finds both only among methods of class files, because source methods have no type parameters (Impact 2, Frequency 1).
- A class file `D` that inherits `m(List<Integer>[])` from a superclass and gets the `default` method `m(List...)` in an interface that was compiled later: `javac` accepts `d.m(a, a)`, selects the `default` method, and the method of the superclass runs. `njavac` returns `NJS1001` (Impact 2, Frequency 1).
- `class P<T> extends K<Outer.Nested.Q>`, where `Nested` is a `static` class of `Outer<T>` that extends an inner class `Base` of `Outer` with the member class `Q`: the class file names the argument `Outer<T>.Base.Q` and does not tell that this `T` is not that of `P`. `javac` takes it for that of `P`, so it can select another method than when it compiles the classes together. The same holds for `class Hides<T> extends Base` in `Outer<T>`: the class file names `Outer<T>.Base` with the `T` of `Outer`, which `javac` takes for that of `Hides`. It also holds without a shadowed name: `class Free extends K<Leak.Nested3.Q>` in `D<T>` has the argument `D<T>.Q` with the `T` of `Leak`, if `Nested3` is a `static` class in `Leak<T>` below an inner class that extends `D<T>`, and `Q` is an inner class of `D`. `javac` takes this `T` for that of `D`. `njavac` returns `NJS1001` where this matters (Impact 2, Frequency 1).

Evidence: each case reproduced against pinned GraalVM CE `25.0.2`. Frequencies are estimates over supported programs.

Mitigation: no case gives a wrong result. Revisit when a differential run reports one of these shapes. Remove each item once the catalog records it with its reproducer.

## Long chains of type parameters as bounds

Affected scope and observable limit: the erasure of each type parameter of a class file follows its bounds from one type parameter to the next and searches each by its name. For a chain such as `class Chain<T0, T1 extends T0, T2 extends T1, ...>` the work grows with the third power of its length. A use of a class with 1,000 of them takes about 0.2 s, and one with 2,000 about 1.2 s (Impact 5, Frequency 1).

Evidence: measured with class files of the reference compiler, which takes about 0.15 s for each length. The frequency is an estimate over supported compilations.

Mitigation: the work always ends, and a chain of 250 takes 4 ms. Revisit if a library has such a class, or when the names in bounds are resolved only once.

## Member classes named like a method or an inaccessible field

Affected scope and observable limit: for a class `A` with a member class `S` and a method `S`, or, in a class file, a field `S` that is not accessible, `A.S.k` selects `k` from the member class. By the text of JLS 25 §6.5.2 the method or field makes `A.S` an expression name, which is an error. The reference compiler selects the member class too (Impact 2, Frequency 1).

Evidence: executed reproducers with both compilers. The frequency is an estimate over supported compilations: a member class must have the exact name of such a member.

Mitigation: the program behaves as with the reference compiler. Remove when such a name returns `NJS0001`, or when the text of §6.5.2 is clarified.

## Name clashes with the JDK, and packages without classes

Affected scope and observable limit: four programs on the edge of the package rules of JLS 25 §7 compile:
- A source class whose full name is that of a JDK package, such as a class `util` in a package `java`, although §7.1 forbids it. The reference compiler accepts it too (Impact 2, Frequency 1).
- A source package whose full name is that of a JDK class, such as `package java.lang.String;`, although §7.1 forbids it. The reference compiler refuses it (Impact 2, Frequency 1).
- An import `p.A.*` if the class path has a class and a package `p.A`, although §7.1 forbids it. It gives the classes of the package, but the name `p.A.X` gives a member class (Impact 2, Frequency 1).
- An import on demand of a package that only files without classes declare. The package is observable under §7.4.3, but the reference compiler refuses the import (Impact 2, Frequency 1).

Evidence: executed reproducers with both compilers. Frequencies are estimates over supported compilations.

Mitigation: the class files are valid, and a name that both can mean denotes the source class. The JVM loads no application class of a package below `java`, so such a program cannot run in any case. Remove when both clashes return `NJS0001` and the import is decided.

## Quadratic memory for dotted names

Affected scope and observable limit: for a name such as `a.b.c.d` that starts with no class or variable, every prefix is looked up as a package, and the answer is kept with the prefix. A name of 20,000 segments needs about 400 MB.

Evidence: static trace of `find_by_package` in `crates/njavac-compiler/src/sema/scope.rs`; the size is an estimate. Impact 7: excessive memory in one compilation. Frequency 1 (estimate over supported compilations): only a crafted source has such a name.

Mitigation: names of ordinary length cost one table lookup per segment. Remove when packages that do not exist are no longer kept.

## Damaged or crafted class files

Affected scope and observable limit: the reader in `crates/njavac-compiler/src/library/` detects cut and malformed files, but does not check every rule on the relation between valid parts of an image or class file. It accepts a `Signature` whose supertypes or number of parameters do not match the class file, so a diagnostic can name the source instead of the file (Impact 3, Frequency 1). A `Signature` that breaks the grammar, or that has other types than a descriptor with the same number of parameters, makes the class unusable, although the JVM ignores it (Impact 5, Frequency 1). So does a member class whose own file does not list it in `InnerClasses`, as JVMS 25 §4.7.6 requires (Impact 4, Frequency 1). A method whose exceptions or result type have the binary name of a local or anonymous source class, such as `A$1`, is not refused, and neither is a value with a type argument of that name for an exception. The source class is used instead, so the exception can be reported as unhandled or not, depending on the order of the methods (Impact 4, Frequency 1). If that class is the one in `e.new In() { }` or in its body, the compilation ends with an error of the library when its supertypes are needed before the analysis reaches the expression, except that a type argument for an exception then counts as one that is not known. After it, the program is accepted (Impact 4, Frequency 1). An `AssertionError` that is no subclass of `Throwable` makes the compiler abort at an `assert` statement (Impact 8, Frequency 1). A JDK without `String`, or whose classes lack a method or field that only generated code uses, such as `Objects.requireNonNull` or `Integer.TYPE`, is not refused, and the program fails with a linkage error when it runs (Impact 5, Frequency 1). A crafted file can also cost much time or memory: many methods with one name are compared in pairs, the time for a class grows with the cube of the length of a chain of type parameters that are the bounds of each other, and long lists of type parameters or type arguments expand to many times their size, up to about a thousand types for each argument (Impact 7, Frequency 1).

Evidence: static trace; time and memory are estimates. Frequencies are estimates over supported compilations. All classes of `java.base` in the pinned JDK are read correctly, except `jdk/internal/module/SystemModulesMap`, whose class file has another major version and is refused.

Mitigation: the user chooses the JDK and the class path, and none of these cases is known in the output of a compiler. Remove when signatures are checked against the class file and the work per class is bounded.

## `throw` in a static initializer of an anonymous class

Affected scope and observable limit: a `throw` statement that sends a checked exception out of a static initializer of an anonymous class is accepted if the class is in a `try` block. JLS 25 §14.18 permits this only if the `try` statement cannot throw the exception. The creation of the object does not throw it (§11.2.1), but other code in the statement can. Such code goes without a handler only in a static initializer of another anonymous class around it (Impact 3, Frequency 1). A class in a `catch` block of a statement with a `finally` clause counts as one in the `try` block (Impact 3, Frequency 1). A `throw` statement whose exception a `catch` clause in the initializer catches is accepted, too, if a call in that clause or in the `finally` block throws the same class (static trace; Impact 3, Frequency 1).

Evidence: both compilers on one program for each of the first two cases. A program that the specification refuses is accepted. Frequencies are estimates over supported compilations: few programs have such an initializer.

Mitigation: the reference compiler refuses the programs of the first two cases. Remove when the check decides at the end of each `try` statement whether it can throw the exception.

## `throws` with a type parameter read as its bound

Affected scope and observable limit: for `class A<X extends Exception> { void m() throws X }`, the type that `X` stands for is not known for some values and members. Such a call `a.m()` compiles with a handler for `Exception`, and a handler for the thrown class alone is not enough (JLS 25 §8.2, §11.2.1). Without the handler, which only a static initializer of an anonymous class does not need, it returns `NJS1001`, or `NJS0001` where the call counts as throwing `Exception`. It also returns `NJS1001` in an instance initializer of an anonymous class, whose constructor declares the exception, and in a `try` block with a `catch` clause for a checked subclass of `Exception` that nothing else in the block throws, and a class that inherits `m()` for a method of an interface that does not permit `Exception`. A `catch` clause for the bound is refused, too, unless that is `Exception` or `Throwable`, if another inherited method throws a type variable or a type that is not known, or if an inner `try` statement has a clause for a subclass. If the declaration has a bound below `Exception`, all this holds for that class. The values and members are:
- a value with a wildcard whose bounds give no type for a value, as described [below](#values-whose-type-is-a-type-variable-of-a-capture);
- a value that can have a raw type, and one whose type arguments are not known, such as a `?:` over `A<RuntimeException>` and a subclass of it;
- a method or constructor of an inner class that throws a type parameter of the enclosing class, and a member that the inner class inherits from a class such as `A<RuntimeException>`;
- a member of a class that reaches `A` in two ways, of which one goes through an inner class of a generic class or whose class files come from different versions;
- a call with an unchecked argument on a value whose wildcard has a wider bound than `X`, as an `A<? extends Throwable>`. The erasure of the type variable is that of its leftmost bound (§4.6, §5.1.10), so the call throws `Throwable`, but it counts as throwing `Exception`, also in the reference compiler (Impact 2, Frequency 1);
- a method of a class with a type parameter of its own, as in `<E extends X> void m() throws E`. A class that inherits it from `A<RuntimeException>` for a method of an interface without a `throws` clause is refused (§8.4.8.3).

If a call inherits several `throws` clauses, the type of an exception in one of them is not known and the type of the receiver can hide a lower bound outside the bound of its type parameter, the call counts as possibly throwing each such exception, because the lower bound can make the type of one clause a subtype of that in another one. The call returns `NJS1001` without a handler for each, and so does a `catch` clause for the class of only one of them (compiler test; Impact 4, Frequency 1). The type is also not known for a type variable whose value has no type for one of the reasons in [the section on such values](#values-whose-type-is-a-type-variable-of-a-capture). For a method that throws the type variable `T extends IOException & Comparable<T> & List<?>` of a `One<? extends MyIo>`, a handler for `IOException` or `Exception` is refused with `NJS1001` if the method declares a wider type, as in `void m() throws X` in an `interface W<X extends Throwable>`: only a handler for the declared bound is enough (execution; Impact 4, Frequency 1). A value whose type is an intersection of two or more library interfaces counts as one that can hide a lower bound, also without any. So for a `Val<?>` with `class Val<T extends P<? extends Marker> & Q>`, where `P<X extends IOException>` declares `void m() throws X` and `Q` declares `void m() throws TimeoutException`, a call of `m()` without a handler is refused (execution; Impact 4, Frequency 1). A `catch` clause for a class that is not above the bound of a thrown type variable returns `NJS1001` if the lower bound is not known, because its class file is missing (compiler test) or it is a type variable of another capture, as for `throws X` on an `A<? super T>` that a member of a `Box<? super IOException>` returns (static trace; Impact 4, Frequency 1). A call that inherits several clauses returns `NJS1001` without a handler if a lower bound of the receiver is not known and could make a type of one clause a subtype of one in another clause (compiler test; Impact 4, Frequency 1). A path from a thrown type variable to a class beside its bound, through the lower bound of another type variable, is not used either: for `class Two<A extends IOException, B extends TimeoutException>` with a method that throws `A`, `catch (TimeoutException e)` is refused on a `Two<?, ? super IOException>`, and a handler for `IOException` is needed (static trace; Impact 4, Frequency 1). The same holds for a thrown class that such a path makes a subtype of the class of a `catch` clause (compiler test). A `catch` clause does not use the captures of later selections: for a `Chain<?, IOException>` with `Pair<A, ? super S> low` and `class Pair<A extends Exception, B extends A>`, whose field `runner` has a method that throws `A`, `catch (IOException e)` around `chain.low.runner.run()` returns `NJS0001`, although `IOException` is below `A` (execution; Impact 4, Frequency 1). The lower bounds in the types of the arguments of a call are not used for its exceptions (static trace; Impact 4, Frequency 1).

If class files of different versions give a type parameter with an unchecked bound a checked class, the exception counts as unchecked (static trace; Impact 2, Frequency 1).

Evidence: a compiler test for the wildcard, an execution with both compilers for the unchecked argument, and static traces for the others. Impact 4: a valid program is refused. Frequency 1 (estimate over supported compilations): few classes have a type parameter for an exception.

Mitigation: no wrong class file is written, and a call outside such an initializer is accepted with only a handler for the declared bound of the thrown type parameter. Remove the wildcards when each capture gives a type, the values when their type arguments are known, the inner classes when they have the type arguments of their enclosing instance, the type parameter of a method when its bounds are those of the class that inherits it, and the paragraph on lower bounds when each thrown type is known and the class of a `catch` clause is compared through the paths of all captures of the call.

## Checks of values that do not have their declared type

Affected scope and observable limit: a value from a class file can have another class than its type says, after an unchecked cast in the class that stores it (heap pollution, JLS 25 §4.12.2). The specification permits a `ClassCastException` where such a value is used, but does not say at which uses. `njavac` throws it where the reference compiler does, with these differences. An array that a class creates as `(T[]) new Object[2]` is accepted by `length`, an enhanced `for`, an index and `clone()` if the type variable is captured and its leftmost bound is an interface or `Object` beside a class, and, apart from `clone()`, if it is an operand of a `?:` of which no operand is `null` and another bound than the leftmost one gives a value its type; the reference compiler casts it to an array of the class that gives a value its type. An operand of a `?:` whose type is an intersection is checked, unless the type of the `?:` is a type variable, against the class of its own type, which is `Object` if it has only interfaces, or against the type of the `?:` or the cast around it, and by the reference compiler against the first part of the intersection. Where a `?:` with `null` is an operand of a `?:` with two values, its value is checked against the class of its own type, and by the reference compiler only against the leftmost bound: with `T extends Object & Runnable`, `(c ? (b ? task.item : null) : "x").toString()` throws a `ClassCastException` for an object that is no `Runnable` (Impact 5, Frequency 1). An operand of a wrapper class beside `null`, as in `Object o = c ? box.v : null` for a `Box<Integer>`, is checked against the type to which the `?:` is assigned, and by the reference compiler against the wrapper class, because it takes the `?:` as a numeric or boolean one. A field that is a resource, as in `try (this.value)`, is checked against its own type, and by the reference compiler only against `AutoCloseable`. If `AutoCloseable` is only an interface among several bounds, `njavac` checks the resource only against the class of its type: the block runs, and the call of `close()` throws an `IncompatibleClassChangeError`. A value whose type is a type variable with several bounds, such as `get()` for a `Num<? extends Comparable<Integer>>` with `class Num<T extends Number>`, has the cast to the bound that a use needs, or to the leftmost one if all are interfaces. The reference compiler casts it to the first bound, too, also in a string concatenation, for `instanceof` on a `?:`, and where a lower bound outside the bound permits an object without that class. `njavac` writes no such cast for the operands of a `?:` whose type is an intersection and no type variable, on which a method of an interface among the bounds is called, which throws an `IncompatibleClassChangeError`, unless a lower bound outside the bound permits other objects: the operand is then cast to the interface. A value stored in an element of an array of such a type is not checked against the first bound, as with the reference compiler, but only by the array, which throws an `ArrayStoreException`, or not at all if it is an array of a type that permits the value. In an enhanced `for` over any array whose elements have several bounds, `njavac` checks each element against the interface of the variable if the class file does not give the elements that interface. The reference compiler checks at most the array against the first bound, so that for another bound the variable can hold an object without the interface. A value that a lower bound outside the bound of its type parameter can give another class is not checked where a use takes or discards each object, as a call of a `public` method that `Object` declares, a `static` member, a string concatenation, `synchronized`, the message of `assert`, and an access to an element, `length` and an enhanced `for` for an array. For the enhanced `for`, §14.14.2 assigns the array to a variable of its type `T[]`, for which §5.2 names a `ClassCastException` if the object is no instance of the erased type, which only heap pollution can cause (§4.12.2). `njavac` throws none, because the text says only that the exception may arise. The reference compiler checks it at most of these. For `"a" + (String) word.get()` and `"a" + (c ? word.get() : "b")`, whose operands have the type `String`, the specification does not say that the object is converted to a text: §5.4 names only an operand that is not a `String`, and §5.1.5 and §5.5 say that such a cast needs no check. The text of the object is used there, too.

Evidence: executed comparisons for the operands of `?:`, the type variables, the arrays, and a resource whose bounds are interfaces, and a static trace for other resources. Impact 2: an exception for a value that is wrong already. Frequency 1 (estimate over supported compilations).

Mitigation: programs without unchecked casts are not affected, except by a value that only a lower bound outside the bound of its type parameter permits, and by an array that a call with variable arity creates. Remove an item when the class files check the same type.

## Inner classes that a subclass of a generic class names

Affected scope and observable limit: if `Sub` extends `Outer<String>`, the name `Sub.Inner` of an inner class of `Outer<T>` is the type `Outer<String>.Inner` (JLS 25 §4.8, §8.5). The compiler has no types with type arguments in the source, so these valid programs return `NJS1001`:

- Each use of such a name as a type, also as `Inner` in a subclass of `Sub` or after `import p.Sub.*;`, even beside `import p.Outer.*;`, and before a dot, as in `Sub.Inner.make()` (Impact 4, Frequency 1). `Outer.Inner` names the raw type instead, unless only `Sub` is accessible.
- `new Inner()` in a subclass of `Sub`, and `e.new Inner(x)` for an `e` of the type `Sub` or `Outer<String>` if a constructor that could be selected has a parameter whose type is a type parameter of `Outer` or has type arguments other than `?` (Impact 4, Frequency 1).
- `e.new Inner(x)` for such an `e` if one constructor has the parameter `List<?>`, another one the raw `List`, and a third one is the most specific (Impact 4, Frequency 1). Without a third one the call is ambiguous, and returns `NJS1001` instead of `NJS0001` (Impact 1, Frequency 1).

These invalid programs are accepted (Impact 2, Frequency 1):

- `Sub.Gen` for an inner class `Gen<S>` with type parameters of its own. The type would need type arguments for `S`. The reference compiler takes it as a raw type too.
- `e.new Gen(x)` without type arguments for an `e` of the type `Outer<String>`. The reference compiler refuses it.
- A name such as `Sub.Inner.Nested` in `extends` or `implements`, where `Nested` is a `static` class or an interface. A type with type arguments cannot stand before it (§4.5.2, §6.5.5.2).

Evidence: executed reproducers with both compilers, and a static trace for `implements`. Frequencies are estimates over supported compilations.

Mitigation: no wrong class file is written. Remove the items on `e.new` when an inner class has the type arguments of its enclosing instance, and the others when the source types have type arguments.

## Values that can have a raw type

Affected scope and observable limit: a value can have a raw type or one with type arguments, without the compiler knowing which. That is a `?:` with one raw operand, and the result of a call to which such a value is passed for a parameter with type arguments (JLS 25 §15.12.2.6). So is an object that `e.new In()` creates if `e` has type arguments for the enclosing class of `In`, and a value of the type `Outer<String>.In` can be in the same state when it is seen as a supertype. So can the result of a call for which several `abstract` or `default` methods have one signature, if it is not certain which result is a subtype of all others (§15.12.2.5), as for `List<T>`, the raw `List`, and `List<String>` where the type arguments of the value do not tell what `T` is. For such values, these valid programs return `NJS1001`:
- A member whose type depends on the answer, such as `(c ? map : System.getenv()).get("a")` with a raw `map` (Impact 4, Frequency 2).
- A field, result, or parameter whose type is a type parameter of a generic supertype, such as `get()` for a value of the class `D<T> extends Base<String>`. A call is refused if one of its candidates has such a parameter, or one such as `List<String>` (Impact 4, Frequency 1).
- `e.new In(x)` if one constructor has the parameter `List<?>` and another one the raw `List` (Impact 4, Frequency 1). The reference compiler reports an ambiguity there.
- A call with candidates of different classes that have parameters such as `List<?>`, also where the raw type and the other one select the same method (Impact 4, Frequency 1).
- A call on an intersection type for which it is open whether an interface method and one of the class have the same signature. That is so for `toArray()` on a raw and a typed subclass of `ArrayList` that share another interface, and for two methods of the name with as many parameters that differ only where a type argument stands, whatever the number of arguments, if that type argument is not known, as for a `?:` over two different classes (Impact 4, Frequency 1).

Evidence: executed reproducers with both compilers for the first three items and for one call of the fourth, a test for `toArray()`, and a static trace for the other call of the last. Frequencies are estimates over supported compilations.

Mitigation: no wrong class file is written, and a variable for the value gives it the raw type. Remove `?:` and the results of calls with such arguments when a `?:` has the type of JLS 25 §15.25.3, those of methods with one signature when the type arguments of each value are known, and the inner classes when they have the type arguments of their enclosing instance.

## Calls whose type arguments are not compared to the end

Affected scope and observable limit: these valid calls return `NJS1001`:
- The file of a class that the comparison needs is missing or damaged, and the types are not equal. That is the class of a type argument, one of its supertypes, or, for a value with a wildcard, a bound of the type parameter or a supertype of the class of the value. With an argument `? super L`, there is no answer either where it is certainly no, except against a type argument that is a type (Impact 4, Frequency 1).
- A wildcard with a lower bound, or one in an argument whose class is a subclass, is compared with a type argument that is not known. The answer is certainly no, because a new capture has other type variables (§5.1.10), but the compiler leaves it open. That is so for `over(list)` with `over(List<T>)` beside `over(Object)` on a `?:` over a `Holder<String>` and a `Holder<Integer>`, with a `List<? super Integer>`. A `List<?>` selects `over(Object)`. Remove when a `?:` has the type of JLS 25 §15.25.3 (Impact 4, Frequency 1).
- The comparison visits more than 4,096 types, as for some recursive type arguments or bounds with `? super`, or a type has more than 1,024 types as arguments, or more than 255 dimensions after types take the place of its type variables. A part of it with more than 50 supertypes inside each other has no answer either, and the call is refused if no other part decides. The 4,096 types can come first, as when each such supertype leads to two more or the types grow fast. Then the order of the type arguments can decide whether the call is refused (Impact 4, Frequency 1).
- A path reaches a declared bound with a wildcard, or one that is a type variable whose own bound has a wildcard, and a wildcard in a type argument of the lower bound or of one of its supertypes decides whether the lower bound is a subtype of the declared bound without the type variable, too. That is so for `over(key)` with a `NumKey` on a `Box<? super NumKey>`, with `class NumKey implements Comparable<NumKey>, Tag<Num<? super Object>, NumKey>`, `interface Tag<F, E extends Comparable>`, `class Box<T extends Tag<? extends Number, ? super NumKey>>`, and `class Num<T extends Number>`. It is also so if the declared bound has a wildcard and names its own type variable, as for `over(foo)` with `over(String)` beside `over(Object)`, a `Foo` and a `Sorter<? super Foo>` with `class Sorter<T extends Order<? super T>>`, `interface Order<E extends Runnable>` and `class Foo implements Runnable, Order<Foo>`, or if the lower bound is a type variable whose own bound can be below the lower bound of a type variable. Remove when this comparison follows paths (Impact 4, Frequency 1).
- A path needs the answer that it is to give. That is certainly "no" if the types are the same and only copies of types that counted before count since then. The answer stays open if each round has the type variables of new captures (§5.1.10), as for `over(Runnable)` beside `over(Object)`, a `Nest<? super Mark>` and a `Marked<? super Nest<?>>`, with `class Nest<T extends Holds<? super List<? extends Nest<T>>>> implements List<Nest<? super Mark>>`, `interface Holds<U extends Runnable>`, `interface Mark` and `class Marked<A extends Mark>`. It also stays open if the question comes a third time and each round has added another type with a lower bound, as for `ext(List<? extends Number>)` beside `ext(Object)`, a `Num<? super List<? extends List<? extends Number>>>` and a `List<K>`, with `class Num<T extends Number>`, `class W<T extends Number> implements List<K>`, `interface Coll<E>` and `class K implements Runnable, List<W<? super Coll<? extends List<? extends Number>>>>, Coll<W<? super Runnable>>`. Remove when questions are compared up to the names of these type variables, and asked again as long as such types are added (Impact 4, Frequency 1).
- The call selects a `default` method, the class has an `abstract` one with equal erased parameters, and the class files do not tell whether both have one signature, as for a parameter `Outer<T>.In` (Impact 4, Frequency 1).
- The argument is an array of a type with type arguments, and the parameter has an array type with others, as a `List<Integer>[]` for `over(List<String>[])` beside `over(Object)`. By §4.5 an array is no parameterized type, so `List[]` can be between them (§4.10.3, §5.1.9). Remove when the compiler decides each chain through arrays (Impact 4, Frequency 1).

Evidence: compiler tests, but an execution for the order of the type arguments, and a static trace for a damaged file and for the `default` method. Frequencies are estimates over supported compilations.

Mitigation: no wrong class file is written. Except for the limit on types as arguments and for the `default` method, an argument of the raw type is accepted. A variable of the raw type for the value of the call is accepted, too. Remove the item on missing files when a class without a readable file can be compared, and those on the limits when these are gone. The item on the `default` method stays for an argument with a type variable, because a class file does not tell to which declaration it belongs.

## Conversions of raw types that JLS 25 leaves out

Affected scope and observable limit: `njavac` follows the reference compiler where the text of JLS 25 is narrower:
- `class Mid<T> extends ArrayList`: a `Mid<Integer>` converts to `List<String>`, although §5.3 excludes a chain with two parameterized types of which neither is a subtype of the other. A call that needs the lower bound of a wildcard for it returns `NJS1001`.
- The raw `Outer.In`, and a class that has it as a supertype, converts to `Outer<String>.In`, although §5.1.9 speaks only of generic classes. A method with the result `Outer.In` also overrides one with the result `Outer<String>.In`.
- `interface Rows<E> extends Coll<List<E>>`: among methods with one signature, the raw result `Rows` can take the place of `Coll<String>`, although it converts to no subtype of it (§8.4.5).
- `class Names extends HashSet`: among methods with one signature, the result `Names` can take the place of `Set<Object>`, although `Names` has no type parameters and so is no raw type (§8.4.5).

A method with such a parameter can be selected instead of one with a wider parameter, and its result is erased. Both compilers run the same method.

Evidence: executed reproducers with the reference compiler, and compiler tests. Impact 2: a call that the text of JLS 25 refuses or decides otherwise is accepted. Frequency 1 (estimate over supported compilations): needs a generic class with a raw supertype, or an inner class of a raw one.

Mitigation: both compilers select the same method. Remove when the specification permits these conversions, or when both compilers refuse them.

## Concrete method beside an abstract one with its signature

Affected scope and observable limit: if exactly one of several methods with the selected signature is neither `abstract` nor `default`, a call has only the result and the exceptions of that method (JLS 25 §15.12.2.5). Class files that were compiled against different versions of each other can have such methods with equal erased parameters. A call that needs the result of the `abstract` one is then refused.

Evidence: static trace. Impact 4: a program is refused. Frequency 1 (estimate over supported compilations): one version of the sources gives such class files only for a class that inherits both methods, which JLS 25 §8.4.8.4 forbids and the reference compiler accepts.

Mitigation: no wrong class file is written. Remove when the behavior of the reference compiler for such class files is compared.

## Member calls refused on intersection types

Affected scope and observable limit: a `?:`, the parameter of a `catch` clause, or a value whose type is a type variable with several bounds can have an intersection type (JLS 25 §4.9). These valid uses of such a value are refused:
- A method of an interface whose descriptor a class above the operands has too, if the code cannot use that one because it has package access in another package, or is `protected` and `abstract`. The call returns `NJS1001`, as for a value of a single `abstract` class. A `protected` method with a body replaces that of the interface, so such a call is invalid (see [Known `javac` Bugs](JAVAC-BUGS.md)).
- A method that an inaccessible interface declares as `default` and an accessible one as `abstract` or `default`. The call returns `NJS1001`, because the inaccessible one is no candidate, but the JVM takes both into account.
- A `public` method of a class with package access in another package, also if an accessible interface declares it or it overrides one of `Object`, such as `toString()`. The call returns `NJS0001`, because the class of the intersection, which has the method, is not accessible. The class file of the reference compiler names this class, and the call throws an `IllegalAccessError`.
- A `default` method of an interface with a type argument, if the class has a concrete method with its name and descriptor that does not replace it, as `Object name(T)` of `Named<String>` beside `Object name(Object)`. The JVM would run the method of the class, and the call returns `NJS1001`. No class can have both types by JLS 25 §8.4.8.3, but the reference compiler accepts one.
- A `default` method that the class of the intersection inherits beside a `private` method of a superclass with its descriptor, although another part has it too. The reference names the class, in which the JVM finds the `private` one, and the call returns `NJS1001`.
- `(c ? a : b).new In()`, and `(c ? a : b).super()` with the enclosing instance of a superclass, return `NJS1001`. The reference compiler refuses the first one, too, although the class of the intersection can have the member class `In`.

Evidence: compiler tests for each item, except for the `protected` method, two `default` methods, and the methods that the class shares with an interface or `Object`, which are static traces. Impact 4: avoidable refusal. Frequency 1 (estimate over supported compilations): each needs an unusual pair of supertypes, or an unassigned conditional or a type variable with several bounds as an enclosing instance.

Mitigation: no wrong class file is written, and a variable of the interface type, or of the class for the item on enclosing instances, accepts the value. Remove an item when the program compiles.

## Length and `clone()` of arrays with an inaccessible common superclass

Affected scope and observable limit: for two public classes of a package that share a superclass and an interface, of which the superclass is not public, `(c ? new A[1] : new B[1]).length` returns `NJS0001` in another package. The same holds for `clone()`, and for an array of a type variable that has such classes as its bounds. For the latter, an index on a `?:` with `null`, as in `(c ? box.all() : null)[0]`, returns `NJS1001` if a lower bound outside the bound permits other arrays, although `box.all()[0]` is accepted. The reference compiler accepts the length and the index.

Evidence: executed reproducers for the length and the index; `is_accessible_type` in `crates/njavac-compiler/src/sema.rs` asks for the class of the intersection. Impact 4: avoidable refusal with the code for an invalid program. Frequency 1 (estimate over supported compilations): needs such a superclass and a member of the array of an unassigned conditional or of a type variable.

Mitigation: assign the array to a variable of an array type first. Remove when an array can be used if a part of the intersection type of its elements is accessible.

## Values whose type is a type variable of a capture

Affected scope and observable limit: a member of a value with wildcards can have a type variable as its type (JLS 25 §5.1.10), such as `get()` for a `Box<? extends Number>`, or an array of one, such as `array()` with `T[] array()`. The value, or an element of the array, has the members of the bounds. These valid programs return `NJS1001`:
- The value of a member, if two of the bounds have one generic supertype whose type arguments are not certainly equal. That is so for a `Self<? extends Near<?>>` with `class Self<T extends Far<T>>`, where `Near<T>` and `Far<T>` extend `Cmp<T>`, for a `Rec<? extends Comparable<Integer>>` with `class Rec<T extends Comparable<T>>`, for a `Pair<?, ? extends Named>` with `class Pair<A, T extends Comparable<A>>` and `class Named implements Comparable<Named>`, and if one of the bounds gives the supertype as raw. A `Rec<? extends Integer>` is supported, because `Comparable<T>` names its own variable where `Integer` has itself. A `Rec` whose wildcard has a class with a wildcard as the bound, as `? extends Gen<?>` with `class Gen<X> implements Comparable<Gen<X>>` or `? extends ChronoLocalDateTime<?>`, is refused. So is each such type if a further bound is raw or has a wildcard, as for a `Wild<? extends Own>` with `class Wild<T extends Comparable<T> & List<?>>` and a class `Own` that implements `Comparable<Own>` and `List<Integer>`: the value, and the result `T` of a method that it inherits, can then be converted to a `List<String>` (§5.1.9, §5.3), and an `Own` cannot. The bounds of another type variable that is a bound count, too. A bound for which this is not known, because a class file is missing, is treated in the same way. The class is not taken for all bounds either if another type variable of the same capture, of a capture that the type arguments mention, or of one that a later selection of the expression made and that mentions this one, has a lower bound outside its own bound, below a bound that is raw or has a wildcard, or for which this is not known. This is so for each such lower bound, also one that is not related to the class. An example is a `Duo<? extends Own, ? super Own>` with `class Duo<T extends Comparable<T>, U extends Runnable>`: `T` is a subtype of `Own`, of `U` and of `Runnable` (§4.10.2), and an `Own` alone is no `Runnable` (compiler tests). A type with a third bound of which the class is no subtype, or with a wildcard as another type argument of the bound, is refused, too (Impact 4, Frequency 1).
- The value of a member, if a bound is an array and another one is an interface that is no supertype of it, as for the bounds `Text` and `Comparable<String>[]` with `interface Text extends Comparable<String>`, if a bound is an array of another type variable, as for the member `Box<? extends T[]> arrays()` of another value with wildcards, if a bound is an inaccessible class of the JDK, or an array of an inaccessible class, or if several bounds give the value its type and one is a wrapper class, or if they cannot be compared because a class file is missing or the types are too large, as described [above](#calls-whose-type-arguments-are-not-compared-to-the-end) (Impact 4, Frequency 1).
- A call for which an accessible candidate has a parameter with the type `T`, or an array of it, if a value of the type variable has no type for one of the reasons above, or if the lower bound is itself a type variable, or an array of one, as in `? super T` or `? super T[]` in the type of a member. Such a call is `add(null)` with the parameter `T` for a `Rec<? extends Comparable<Integer>>` with `class Rec<T extends Comparable<T>>` (Impact 4, Frequency 1).
- An assignment to a field or an array element with the type `T`, or an array of it, if a value of the type variable has no type for one of the reasons above. Also if the lower bound is itself a type variable, or an array of one, or if it is not known whether the value is a subtype of it, as described [above](#calls-whose-type-arguments-are-not-compared-to-the-end), but then not for `null` (Impact 4, Frequency 1).
- An addition `variable += string` to a field or an array element with the type `T`, if a bound that gives the value its type has type arguments that name a type variable, such as `sorted.v += "a"` for a `Sorted<?>` with `class Sorted<T extends Comparable<T>>`. The cast of the result is legal if the type arguments are not provably distinct (§4.5, §5.1.6.1, §15.26.2), which is not decided unless `String` is a subtype of the lower bound (Impact 4, Frequency 1).
- An assignment to a field with the type `T`, or an array of it, if the bound is a class that the code cannot access and the descriptor of the field has a wider type, also of `null` (Impact 4, Frequency 1).
- A `?:` without a target of which one operand has a type variable with a wrapper class as its bound, and the other one such a type variable, too, a primitive type, or a wrapper class, as in `(c ? ints.get() : 1).toString()`. It is a reference `?:` (§5.1.8, §15.25), but the reference compiler refuses this example, per `CondTVar` in [Known `javac` Bugs](JAVAC-BUGS.md) (Impact 4, Frequency 1).
- A member of a value with several bounds, if its type names a type parameter for which one of the bounds has a wildcard, and it is not decided which bound of the type variable is the leftmost. That is so for `? extends B` if `B` is not known to be a subtype of each bound of the type parameter, such as `one()` for a `Num<? extends Of<? extends Runnable>>` with `class Num<T extends Number>` and `interface Of<T extends Number>`, and for each wildcard if the bound of the type parameter is another one, such as `second()` for a `Num<? extends Par<?, ?>>` with `interface Par<A, B extends A>`. A wildcard whose bound is a type variable of another capture has this effect, too, as that of `Hold<? extends Of<? extends T>> of()` for a `Box<? extends Number>`. So does a type argument that is such a type variable, as that of `Hold<? extends Of<T>> of()`, if the name also belongs to a method of another bound. An exception with such a type is [not known](#throws-with-a-type-parameter-read-as-its-bound). The specification takes the bound of the wildcard as the leftmost (JLS 25 §4.6, §5.1.10), but the reference compiler can take another one and call another method (Impact 4, Frequency 1).
- A `switch` without constants over such a value, as in `switch (strs.get()) { default: }` for a `Box<? extends String>` (§14.11) (Impact 2, Frequency 1).
- An argument whose type is a type variable, or an array of one, for a signature polymorphic method such as `VarHandle.set` (Impact 4, Frequency 1).
- A call whose result is a type variable, or an array of one, if an argument needs an unchecked conversion (Impact 4, Frequency 1).
- A call for which several inherited methods have override-equivalent signatures, if the signatures differ and only some of the results are type variables or arrays of one, and none is a subtype of all others, as for `U same(T)` and `Object same(Object)` and a value with `<? super Object, ?>`, or if the results are different type variables, arrays of them, or intersection types and it is not known whether one is a subtype of the others (Impact 4, Frequency 1). An ambiguous call returns `NJS1001` instead of `NJS0001` if the results are arrays whose classes have a common supertype with different type arguments, as `Names[]` and `List<Integer>[]` with `class Names implements List<String>` (Impact 1, Frequency 1).
- A member of a `?:` if neither operand is `null` and the type of one has `? super` or mentions a type variable, such as `(c ? sup : sup).get()` for a `Box<? super Integer>`. Its type arguments are not known (Impact 4, Frequency 1).
- A method, field, or inner class that is selected from such a value, if the bound is a class of the source with a `private` member of the name. The type variable does not have that member (§4.4), so only a call of another method with the name is valid (Impact 4, Frequency 1).

Two kinds of ambiguous calls (JLS 25 §15.12.2.5) are accepted if several methods with override-equivalent signatures fit best. The class file is valid, and the call runs the method that the object has for the descriptor (Impact 2, Frequency 1 each):
- Two of the methods are concrete, which needs class files of different versions.
- For no method is it certain that its result can take the place of the others, but for one it is not known, because type arguments of the results are not known.

The lower bound of a wildcard need not be within the bound of the type parameter, as for a `Num<? super String>` with `class Num<T extends Number>`, per `LowerBoundOutsideBound` in [Known `javac` Bugs](JAVAC-BUGS.md). `String` is then a subtype of `Number` in a call with such a value (JLS 25 §4.10.2). The compiler follows such paths of subtypes from an argument to a parameter, from one parameter to another one in the choice of the most specific method, from one result of several methods with one signature to another one in a call and in a class that overrides or inherits them, from a value or the result of `+=` with a `String` to a field or an array element of the type `T`, or an array of it, from a value to any other variable or the result of a method, from the operand of a cast or `instanceof` to its type, from one operand of `==` or `!=` to the other, from a type in one `throws` clause of several inherited methods to one in another clause, from the class of a `catch` clause to a thrown type variable, from the value of a `throw` statement to `Throwable`, and from the result of `+=` with a `String` to a field or an array element of another reference type. These uses are left out:
- A value returns `NJS1001` if only such a path permits it and it must be cast to a class that the code cannot access, as `set("x")` with `class Num<T extends Hidden>`, or an assignment to a field of the type `Hidden`. So does each such assignment to an array element, because its own value has that type, although not each use needs a cast. The assigned value can also have such a type variable as its type, as in `h.array[0] = h.value` (Impact 4, Frequency 1).
- `variable += string`, a cast, `instanceof`, `==` and `!=` return `NJS0001` if such a path leads only to or from the upper bound of a type variable, as for `(String) num.get()` with the type `T` on a `Num<? super String>`, or from the class at the end of a cast to that of the operand, as for `(Integer) node` on a `Node<? super Object>` with `class Node<T extends Node<?>>`, or for `+=` to a field of the type `B` of a `Two<? super String, ?>` with `class Two<A extends Number, B extends Number>`. The cast is then a narrowing conversion that §5.1.6.1 permits (Impact 4, Frequency 1).
- A value can lack the class of its type if it has the type `T` or `T[]` and a path leads there from a lower bound outside the bound, or if it is a cast that only a path permits, an element or a clone of an array that can lack its class, a `?:` or a cast that widens with such an operand, or an assignment to an element, or to a field with the type `T` or `T[]`, that stores such a value or one that only a path permits there. A use that needs the class casts the value, if its declaration has a wider type. Such a use is one that gives the value to a variable, a parameter or a result of such a class, an unboxing, an access to an instance field, and a call of an instance method, unless the method is `public` and `Object` declares it. A method that a class between the bound and `Object` declares, as `Integer.toString()`, and one that an interface as the only bound declares implicitly (§9.2), as in `task.get().toString()` with `T extends Runnable`, need the class. With `T extends Object & Runnable` the call names `Object`, the leftmost bound (§4.6), and needs none. If one of the bounds is a class, a member of it is named in the class that gives the value its type, as `Sub` for a method or field of `Base` on a `Subs<? extends Base>` with `class Subs<T extends Sub>`, and not in the leftmost bound `Base` (§4.6, §13.1). If a later bound declares a method of the leftmost one again, a call names the later one. The reference compiler does the same in both cases. A method of an interface beside such a class is named in the interface that gives the value its type, as `SubRight` for a method of `Right` on a `Two<? extends Thing>` with `class Two<T extends Right & SubRight>`, and by the reference compiler in `Right` (Impact 2, Frequency 1). If the code cannot access the leftmost bound, a value or an array is cast to the bound that gives it its type also where the class file declares the leftmost one and the reference compiler writes no cast, as for `length` of a `T[]`: an object of only the leftmost bound throws a `ClassCastException` there (Impact 5, Frequency 1). An array is used as an `Object[]` instead if the leftmost bound is an interface and another one a class. The cast for a call stands before the arguments are evaluated (§15.5). For a declaration that already has the interface, §15.12.4.3 can also be read as requiring an `IncompatibleClassChangeError` after them (Impact 4, Frequency 1). With several interfaces as bounds, a call of such a method names `Object` and needs no class, although §13.1 names an interface there (Impact 3, Frequency 1). `clone()` casts the array, too, unless the leftmost bound is `Object`, or an interface beside a class, because §13.1 names the class of its type there. Beside a class it names `Object[]` and not the array of the interface, which no program can observe. For `clone()` on a `?:` of which no operand is `null`, that is the type of the `?:`. Remove these casts when the specification names another class for the `clone()` of an array. A cast of a value to a type that only a path permits checks nothing, but the selector of a `switch` with such a cast, as `(String) word.get()` on a `Word<? super Object>` with `class Word<T extends String>`, is cast to that type, also if the selector is an element of an array behind such a cast or an assignment to one (Impact 5, Frequency 1). The specification can also be read as requiring a `ClassCastException` for an object without the class that a parameter has in the call (§5.3), or a field for the object (§4.5.2, §5.2). The compiler casts an argument that can lack the class of its type to the type in the declaration of the method, which §15.12.3 and §15.12.4.5 name, and does the same for a field whose type is a type variable of a capture, so that such an object is stored without the exception. If the code cannot access the type in the declaration, the cast is to the type in the call, as for `takes.set((Pub) of.get())` on a `Takes<Pub>` with `class Takes<T extends Hidden>` (Impact 4, Frequency 1). Remove the reading when the specification decides it (Impact 1, Frequency 1). A value whose declaration has an interface is cast only where it is assigned, passed on or returned, where a method that needs the class is called on it, where it is an array on which `clone()` is called and whose leftmost bound is not `Object` and no interface beside a class, and as an operand of a `?:` that is none of these and whose use needs the interface or is a call that does not name `Object`, as in `(b ? task.value : null).toString()`, also if that is an operand of another `?:`. If the code cannot access the class among the parts of an intersection type, an operand of a `?:` keeps the cast to the class of its own type where a `protected` method of `Object` is called, so that another object causes a `ClassCastException` that the use does not need (static trace; Impact 5, Frequency 1). If the interface is inaccessible, no cast is written, and the object is stored. `instanceof` and a cast check the class of each other value, as the reference compiler does, although an unchecked conversion, or an argument or a value of a field that only a lower bound permits for a parameter or field with a wider declaration, can give it another class: `list.get(0) instanceof Integer` is `false` for a `String` that a raw type put into a `List<Integer>`. With `class Base<T> { T[] items; }` and `class Nums<T extends Number> extends Base<T>`, `nums.items.clone()` on a `Nums<? super String>` throws a `ClassCastException` for a `String[]`, although this is a subtype of `T[]`, as with the reference compiler (Impact 5, Frequency 1).
- An array that a call with variable arity creates has the erased type variable as its element type, which need not fit the descriptor if the method is inherited. With `class Named<T extends CharSequence & Runnable> extends Task<T>` and `all(T...)` in `class Task<T extends Runnable>`, `named.all("a")` passes a `CharSequence[]` for the `Runnable[]` without the `ClassCastException` of JLS 25 §5.3, as in the reference compiler (Impact 3, Frequency 1).
- A call returns `NJS1001` if a path through lower bounds could change the selection, but the compiler does not know whether it exists or what it permits. That is so if a path leads to arrays of ever more dimensions, as for `over(Integer)` beside `over(Object)`, a `String` and a `C<Number[], ? super Object, ? super Runnable>` with `class C<A, B extends A, D extends Integer>`, also if no path can end at the parameter, and for a parameter with type arguments if an array is an argument, the parameter or a bound, as for `over(List<String>)` beside `over(Object)`, a `String[]` and a `C<? super String[]>` with `class C<T extends List<Integer>>`. It is also so if a raw type is on the way to a parameter with type arguments, and the compiler does not find a chain of conversions that §5.3 certainly permits. For `over(List<String>)` beside `over(Object)`, on a `Raws<? super List<Integer>>` with `class Raws<T extends ArrayList>`, `over` with a `List<Integer>` is refused, although only `over(Object)` applies. It is also refused if the types of the call only seem to leave a way for such a chain: the parameter type is a subtype of a lower bound, but no bound leads back to its class, as for `over(Comparable<Integer>)` beside `over(Object)`, a `String` and a `Num<? super Object>` with `class Num<T extends Number>`; the parameter type itself has a wildcard with a lower bound, as `Sorted<? super Integer>` for a `Sorted<String>` with `class Sorted<T extends Comparable<T>>`; the class of the parameter type has no type parameters of its own, as `Outer<String>.In` for a value with the bound `Outer<?>.In`; or a declared bound has a wildcard and a class whose own bound names its type parameter, as for `over(Order<? extends Runnable>)` beside `over(Object)`, a subclass `Ord5` of `Order<Integer>` and a `C<? super Ord5>` with `class C<T extends Order<? super Integer>>` and `class Order<T extends Comparable<T>>`. The same holds if the class file of the class with the wildcard or of one of its supertypes is missing, or if the class file of a bound, of one of its supertypes or of the lower bound is missing and the bound is not `Object` (Impact 4, Frequency 1). A lower bound that the compiler does not know counts as one outside the bound, and so does one within a raw bound, or a bound with a wildcard, where the type of a `?:` hides it. So `take((c ? a : b).getUI())` with a `JLayer<JPanel>` and a `JLayer<JButton>` is refused for `take(Component)` beside `take(Object)`, and so is `over("x")` after the third `next()` of a `Node<Integer>` with `class Node<T extends Number>` and `Node<? super T> next()` (Impact 4, Frequency 1).
- The capture of a type is a compile-time error if two classes among the bounds of one variable are not related (§5.1.10). The compiler does not report it, as for a `Two<? extends String, ? super Integer>` with `class Two<A extends Number, B extends Runnable>`, where `over(5)` selects `over(Runnable)`. Source code cannot write this type, because its capture is that error (§4.5), but the member of a library class can have it if a type parameter stands for `String` there (static trace; Impact 2, Frequency 1). The same holds for two arrays of which none is a subtype of the other, and for an array and an unrelated class (§4.9), as for a `Near<Number[], ? extends Comparable<?>[]>` with `class Near<A, T extends A>`, which the reference compiler accepts. `get()` returns `NJS1001` there instead of `NJS0001` (Impact 1, Frequency 1).
- The search for a path takes at most 4,096 steps, those for its type arguments included, and a call that needs more returns `NJS1001`. Each capture in the expression that is connected with the types of the question takes one, so thousands of selections on one type variable can refuse a call. Then the order of the type parameters can decide whether a call is refused: a path through 120 type variables is found if they are declared in the order of the path, and not in the reverse order. The bounds of a type parameter are read before the bound of its wildcard is compared, so very large ones can refuse a call that the wildcard alone decides (Impact 4, Frequency 1).
- A `?:` that is the only argument of a signature polymorphic method returns `NJS1001` if it is not known whether a path makes an operand an `Object[]`, because a type is not known completely, a class file is missing, a path needs its own answer again, or a comparison with a bound is open (Impact 4, Frequency 1).
- If a raw value is passed for a parameter with type arguments, and it is not decided whether a lower bound makes its type a subtype of that of the parameter, the result of the call can be raw. A use of its type arguments returns `NJS1001`. That is so if a type is not known completely, a class file is missing, the path could lead to ever larger arrays, a path needs its own answer again, or a comparison with a bound is open (Impact 4, Frequency 1).
- A type that the compiler does not know completely can hide such a bound. A call returns `NJS1001` if one of its values has such a type and the call could then select another method, also where no such bound is behind it (Impact 4, Frequency 1). That is so for a member of a value whose type arguments are not known, if the type of the value has a `? super L` that need not be within the bound. It is so for each value of a type such as `Outer<T>.In`, as in `System.out.println(x)` for such a value `x`, also if the parameter that converts is selected but another one is not told apart, as in `x.add("s")` for `add(String)` beside `add(Object)`, and for a use of the result after an unchecked conversion, as in `x.pass(raw).get(0)`. It is so for a type with more than 1,024 types as arguments, the result of several inherited methods or of a call with an argument that can be raw, if that result can hide such a bound, a member of a value with several bounds whose leftmost bound is not decided, and a member of a value that has a supertype in two ways whose type arguments are not known to be equal, such as `ys()` on a `Both<String>` that inherits `Ys<Outer<U>.In, T>` and `Ys<Outer<String>.In, T>`. An invalid call with such a value returns `NJS1001` instead of `NJS0001`, as in `"a".concat(x)` (Impact 1, Frequency 1).
- An anonymous class as an argument beside a value with a lower bound that has a declared bound returns `NJS1001` if an overload has a parameter with type arguments for it: `two(new Object() { }, pair)` with `two(List<? super Integer>, Object)` and `two(Object, Object)`, for a `Pair<A, ? super Integer>` with `class Pair<A extends Number, B extends A>`. The same holds if a later selection makes the capture, as in `two(new Object() { }, has.pair.firsts())` with a method `List<A> firsts()`. The calls with `new Object()` are accepted. Remove this when the supertypes of an anonymous class are known in the selection (execution; Impact 4, Frequency 1).
- A `?:` outside an assignment or argument returns `NJS1001` if neither operand is `null` and one could be a subtype of a lower bound that counts for either operand and is outside the bound of its type parameter, or below another type variable, also if a later selection has made its capture, as in `(c ? has.pair.box.value : five).toString()` with an `Integer` `five`, a field `Pair<A, ? super Integer> pair` in the class of `has` and a field `Box<A> box` in `Pair<A, B extends A>`, because the type of the `?:` need then not be that of the classes (JLS 25 §4.10.4, §15.25.3). With `class Shape implements Tk`, `class Cell implements Tk` and `class NumS<T extends Shape>`, that is so for `(c ? cells.get() : cell).over(1)` on a `NumS<? super Cell>`. It is also refused if the use of the `?:` does not depend on its type, as in `(c ? cells : cell).toString()`, an operand of `+`, `==`, `instanceof` or a cast, `throw`, `synchronized`, an enhanced `for`, or an array access, and if the type of an operand is not known completely and could hide a lower bound (Impact 4, Frequency 1).
- A thrown value that only such a path makes a `Throwable` counts as any `Throwable`, so the `throw` returns `NJS0001` without a handler for `Throwable`, also if the bound of the type variable is a subclass that is handled (§14.18). The same holds for a rethrow of it by the parameter of a `catch` clause (Impact 4, Frequency 1). Each `catch` clause is accepted for it, also one that the types do not permit (§11.2.3, §14.22; Impact 2, Frequency 1). A handler or a `throws` clause for `Throwable`, or a cast of the value to the bound, avoids the refusals. A value that is a `Throwable` by its class needs a handler for that class, also if such a path makes it a subtype of another class that is handled, as for `throw p.first()` with the type `T` on a `Pair<?, ? super Object>` with `class Pair<T extends Exception, U extends IOException>` and `throws IOException` (static trace; Impact 4, Frequency 1). A resource returns `NJS1001` if its own type is an `AutoCloseable` only by such a path, and the expression of an enhanced `for` if it is an `Iterable` only by one. `+=` with a `String` to a variable of a primitive type, and a numeric compound assignment to a variable of a wrapper class, return `NJS0001`, although a cast could use such a path. An assignment, a `return`, a `throw`, a cast, `==`, `!=`, `instanceof`, a resource and an enhanced `for` return `NJS1001` if it is not known whether there is such a path. That is so also for invalid ones, for a value whose type is not known completely, and for a `List<String>` and a `Raws<? super Object>` with `class Raws<T extends ArrayList>`. It is also so for a narrowing cast or `instanceof` that the classes alone permit, because the path decides whether it checks the object (§5.1.6.1); a cast to `Object` first avoids it. And it is so for a loop over an array of such a type, which would be an `Iterable`, too (§14.14.2); a variable of the array type without type arguments avoids it. A call of several inherited methods with one signature returns `NJS1001` if it is not known whether a lower bound decides which result takes the place of the others, if several results of different classes can, as `ArrayList` and `List` beside `Collection<String>` on an `R<? super List>` with `R<T extends ArrayList>`, or if only a lower bound leads from a result to a raw type that converts. It returns `NJS0001` if a raw result becomes a subtype of another one only through a lower bound with type arguments, as `ArrayList` of `Runnable` on an `R<? super ArrayList<String>>` with `R<T extends Runnable>` (§8.4.5) (Impact 4, Frequency 1).

If no bound is raw or has a wildcard as a type argument, no other type variable has a lower bound as described in the first item, one bound is a class or interface that has itself as the type argument of its supertypes, and each other bound is such a supertype with the type variable in that place, a value has the members of the first one only. So `get()` for a `Rec<? extends Integer>` has the type `Integer`. JLS 25 §4.4 forbids a type variable that is a subtype of two parameterizations of one interface, and by the letter of §4.9 and §8.1.5 no class can have both bounds as supertypes, but §5.1.10 permits the capture. The compiler does not report such a type variable, as the reference compiler does not for a capture; otherwise no value could have the type `Rec<? extends Integer>`. The specification does not say which members such a value has in each case. These uses could be ambiguous, but take what the first bound alone gives: a call with `null` or a raw argument of an inherited method with a parameter such as `List<T>`, or of one with the parameter `T` that the first bound overloads, the result of a method such as `List<T> peers()`, and a constant of the interface that the first bound hides (Impact 2, Frequency 1). For `null` as the argument of an inherited method such as `List<T> of(T)` of an interface, also if the class overrides it, or for a call without arguments of one such as `List<T> all(T...)`, the parameter `T` is more specific than the class (§15.12.2.5), so the result is a `List<T>` and no `List<Own>`. The compiler takes `List<Own>`, as the reference compiler does, and can select another overload with it (Impact 10, Frequency 1). Review this paragraph when bounds with different type arguments have an answer.

A call with variable arity creates an array of the leftmost bound of the type variable (JLS 25 §4.6, §15.12.4.2), but not if the descriptor has an array of a class of which that bound is no subtype, as for `? extends Comparable<?>` and `T extends Number`. The virtual machine takes only an array of a subclass there, so the next bound that is one counts, as in the reference compiler. If that class is not accessible, the call returns `NJS0001` in both compilers, although the leftmost bound can be accessible (Impact 2, Frequency 1). A method can return this array as a `T[]`. For a `Near<Integer, ? extends Number>` with `class Near<A, T extends A>` and `T[] all(T... items)`, `near.all()` gives a `Number[]`:

- `near.all().length`, a loop, an index, and each other use that needs no class of the elements accept it. They cast it to an array of the leftmost bound, or use it as an `Object[]` if that bound is an interface or `Object` beside a class, because the array can then have either. As an operand of a `?:` of which no operand is `null`, it is an `Object[]`, too.
- `clone()` on such a `?:` casts the array to the type of the `?:`, so that `(b ? near.all() : new Integer[1]).clone()` throws a `ClassCastException`. If the code cannot access the class of the `?:`, an index, a loop, `synchronized` and a comparison cast the array to the class that gives its elements their type, and throw in the same way. The class file of the reference compiler names the inaccessible class there and throws an `IllegalAccessError` (Impact 5, Frequency 1).
- `Integer[] items = near.all();` throws a `ClassCastException`, as does each other use that needs the class. The cast `(Integer[]) near.all()` does so, too, which follows §15.5, although §5.1.5 and §5.5 can be read as requiring no check there. `near.all() instanceof Integer[]` is `false`, and §15.20.2 depends on the same reading. The reference compiler creates an `Integer[]`, so that its program continues and the test is `true` (Impact 5, Frequency 1). It also throws an `ArrayStoreException` where the program stores another `Number` in the array, and `njavac` a `ClassCastException` only where an element is used as an `Integer` (Impact 2, Frequency 1).
- With a field `T[] items` in `Near`, which a method `put(T... values)` sets, an array can be created through one type and used through another one. After `put` through a `Near<Integer, ? extends Comparable<Integer>>`, `items.length` through a `Near<Integer, ? extends Number>` of the same object throws a `ClassCastException`, because a `Comparable[]` is no `Number[]` (Impact 8, Frequency 1).
- A method of `Near` itself that calls `all(item, item)` creates an array of the erasure of `T`, here an `Object[]`. If it returns this as a `T[]`, a use of it throws a `ClassCastException` as in the reference compiler, but not where it takes an `Object[]` (Impact 5, Frequency 1).
- If a method of `Near` declares the array as an `A[]`, as `A[] up(T... items)`, `near.up(null, null).length` and each other use throws a `ClassCastException`, because the type `Integer[]` does not tell that the call created the array (Impact 8, Frequency 1).
- The rows of a `T[][]` that is an operand of such a `?:` are cast to the class in the type of the `?:` (static trace; Impact 5, Frequency 1).

Remove the limits on `clone()`, on the assignment and the cast when the specification names another class for the created array, and the others when each use of a `T[]` that needs no class of the elements takes an `Object[]`.

An addition such as `strs.get() + 1`, `strs.v += 1`, a `switch` with constants over such a value, and an addition of a `String` to a field or an array element whose bound has provably distinct type arguments, as `? extends Comparable<Integer>`, are errors (§14.11.1, §15.18, §15.26.2). They return `NJS1001` instead of `NJS0001` (Impact 1, Frequency 2).

A numeric, equality, or logical operator, an index, an array dimension, and a condition accept such a value if the bound is a wrapper class, as in `ints.get() + 1`. So do `++`, `--`, and compound assignments to a field or an array element with such a type, if the boxed result is a subtype of the type variable. JLS 25 §5.6 and §15 name only unboxing there, which a type variable does not have (§5.1.8). The reference compiler accepts them, too, except `v++` and `v--` on a field of a class that declares it with such a bound, per `CapturedIncrement` in [Known `javac` Bugs](JAVAC-BUGS.md) (Impact 2, Frequency 2). An enhanced `for` accepts a value whose bound is an array, as `for (int i : arrays.get())` for a `Box<? extends int[]>`, as the reference compiler does. §14.14.2 names only an array type there, which a type variable is not (Impact 2, Frequency 1); remove this when the specification names the type variable there, or when both compilers refuse it.

The specification does not say which captures exist for a question about subtypes whose types name no type variable of them. JLS 25 §5.1.10 describes the scope of a capture as the top level expression around it, but only in a discussion ("can be thought of"). The compiler takes the captures of the types of the receiver and the arguments, or of the object and the assigned value, those that these types or that of an array with the assigned element name, with all type variables of each such capture, and those of a type whose supertypes a comparison needs (§4.10.2). A cast and `instanceof` take those of the operand, and `==` and `!=` those of both operands. So `num.number += "x"` compiles for a field of the type `Number` on a `Num<? super String>`, but `num.number = (Number) (num.number + "x")` returns `NJS0001`. The type of the assigned variable is not captured: §6.5.6.2, §15.10.3 and §15.11.1 describe the type of such an expression after capture conversion, but §15.26 compares the value with the type of the variable, and applies the conversion only to the type of the assignment. A wildcard in the bound of a type parameter counts for a question once a path of that question has reached the bound. A question about a type argument takes over the wildcards that count for the question around it, but what it reaches itself does not count there. Each question captures a bound that it reaches again, also if the question around it has reached the same bound. So `over("x")` selects `over(Object)` beside `over(List<? super String>)` on an `OfLoopy<? super String>` with `class OfLoopy<T extends Loopy<? super Integer>>` and `class Loopy<X> implements List<Loopy<X>>`. So `over(5)` selects `over(Number)` beside `over(Object)` on an `Inner<? super String>` with `class Inner<T extends Num<? super Object>>`, and is not ambiguous. If the lower bound is a subtype of the declared bound without the type variable, too, the wildcards in that bound do not count, because the same step then exists in a call without any wildcard: `over(key)` selects `over(Object)` beside `over(Comparable<Integer>)` on a `Box<? super Key>` with `class Box<T extends Tag<? super Key>>`, `interface Tag<E extends Comparable>` and `class Key implements Comparable<Key>, Tag<Key>`, although `Key` would be below raw `Comparable` through the capture of `Tag<? super Key>`. If the receiver is a type variable, the wildcards in its bounds count, but not those in the bounds of a type variable that is another argument: `both(cell.get(), "x")` on a `Cell<String, ?>` with `class Cell<A, T extends Num<? super A>>` selects `both(Object, Object)` and not `both(Object, Number)`. The compiler does not take the captures of a call around this one: with a `Num<? super String>` `ws`, the selection of `f` in `ws.over(f("x"))` does not depend on `ws`, because §15.12.2 selects a method from its candidates and arguments. In an assignment to a type variable, the captures of all operands of a `?:` count for each of them, but in one to another type only those of the operand itself, because §15.25.3 converts each operand on its own: for a `Num<? super String>` `num`, `Number n = c ? "x" : num` is refused, and `keep.v = c ? "x" : num` is accepted on a `Keep<? super Number>` with a field `T v`, where the value is checked like any other (Impact 4, Frequency 1). A capture that a `?:` drops from its type does not count, unless it names a type variable that this type still has. A capture that names a type variable of the value counts if a selection on the value of that variable's expression has made it before the comparison, also if the type of the value does not name it, and so do those that name one of its variables in turn: for a `Foo<?>` with `Par<T, ? super Integer> par()` and `class Par<A, B extends A>`, the `List<A>` that `foo.par().firsts()` returns is a `List<? super Integer>`. A selection on the result of a call does not count for that call: that of `put` in `step.put(5).pair`, with a field `Pair<A, ? super Integer> pair` in the class of the result, does not depend on the capture of `pair`, because §15.12.2 selects a method from the types of the receiver and the arguments. A capture that is connected with such a variable only through a class is not found, and another method is selected without a message: `chain.root.slot.self().put(5)` on a `Chain<Integer>` with `class Chain<S> { Root<? super S> root; }`, `class Root<T extends Runnable> { Slot<? super Runnable> slot; }` and `class Slot<T> { Slot<T> self(); void put(T t); void put(Object... o); }` selects `put(Object...)`. `Integer` is below the variable of `? super Integer`, this one below its bound `Runnable`, and `Runnable` below the variable of `? super Runnable`, so §4.10.2 requires `put(T)` (execution; Impact 10, Frequency 1). The assignment `chain.root.slot.self().value = 5` returns `NJS0001` for the same reason (execution; Impact 4, Frequency 1). The roadmap has an entry on captures that a class connects. A capture that nothing connects with a type variable of the question does not count: `plain(num.toString())` selects `plain(Object)` beside `plain(Number)` for a `Num<? super String>` `num` with `class Num<T extends Number>` (compiler test). By the discussion in §5.1.10, `String` could be a subtype of `Number` in the whole expression. That reading would select `plain(Number)`, and the call would throw a `ClassCastException` for a text (Impact 10, Frequency 1, if the discussion decides).

Evidence: executed comparisons with both compilers, and compiler tests, but only a static trace for the two kinds of ambiguous calls, for several inherited results of different classes on a value with a lower bound, for the uses with a path to or from an upper bound, for a selector with a cast, an element or an assignment, for the operators on variables of a primitive type or a wrapper class, for `(Integer) node`, for `num.number = (Number) (num.number + "x")`, and for bounds that are inaccessible classes of the JDK, too large, or without a class file. The frequencies are estimates over supported compilations.

Mitigation: except for the calls with `null` or without arguments above, for which `of((Own) null)` or an empty `Own[]` as the argument gives the result `List<Own>` by the specification, too, and for a capture that only a class connects, no wrong class file is written. For such a capture a variable of the raw type helps: `Slot s = chain.root.slot.self(); s.put(5);` selects `put(T)` (execution). Remove the text on it when these captures count. A cast to the class, as in `(Integer) ints.get()`, gives the value a type without a type variable where its member is accepted. A variable of a raw type gives a value a type without the wildcard, also one whose type is not known completely. If the receiver and each argument whose type has the wildcard are such variables, their types do not cause a refusal, and the call selects the method that JLS 25 requires for the types of the variables, which can be another one than for the values. A class without type parameters keeps the wildcards inside the type arguments of its supertypes; a variable of the raw supertype helps there. Remove the first four items when the bounds of a capture are complete, that on `variable += string` and a bound with type arguments when casts compare them, that on a bound that the code cannot access when a value of an inaccessible class can be passed on without a cast, that on a member of a value with several bounds when the leftmost bound is decided in these cases, that on a member of a `?:` when a `?:` has the type of JLS 25 §15.25.3, the `switch` without constants when a `switch` over any reference is supported, and the others when the rules of the JLS for type variables apply to values of library types. Of the items on a lower bound outside the bound, remove the sentences on several inherited methods when an unchecked conversion of a result starts only from a raw type and a path can follow it, and no answer on a lower bound stays open, that on the upper bound of a type variable and on the class of an operand when casts and comparisons use the paths to and from them, the sentence on compound assignments when they use a path to the wrapper class, the refusal of a loop when an enhanced `for` over an `Iterable` is supported, that of a resource when `close()` is selected for it, the sentences on a thrown value when the check of a `throw` follows the paths from the type of the value to each handled type, that on an inaccessible class when the `ClassCastException` can be thrown without a cast that names the class, and for an assignment to an array element when only a use that casts its value is refused, that on types that are not known completely when each value has its type of JLS 25, that on a `?:` with such an operand when a `?:` has the type of JLS 25 §15.25.3, and the others when subtyping uses the lower bounds. Remove the selector from the item on the casts of a value when a `switch` over any reference is supported. Remove that on the array of a call with variable arity when such an array is cast to the type in the descriptor, or the specification permits it, that on unrelated classes in a capture when the greatest lower bound is computed in one place, and that on the 4,096 steps when this limit is gone. Remove the paragraph on operators when the specification permits unboxing there, or when both compilers refuse it.

## Conversions and comparisons between parameterizations not refused

Affected scope and observable limit: the compiler keeps the type arguments of a library value, but does not compare them in casts, `instanceof`, `==`, and assignments, except to a field or an array element whose type is a type variable of a capture, or an array of one, and if only a path through a lower bound permits the value. JLS 25 §5.5 and §15.21.3 refuse a cast, `instanceof`, or `==` between types with provably distinct parameterizations of one generic class, such as from a value of the type `Comparable<String>` to `Integer`, or `==` of a `List<String>` and a `Set<Integer>`. They are accepted, and the program behaves as after a cast through `Object` (Impact 2, Frequency 1). Also a value can be assigned to another parameterization, such as `Integer.class` to a library field of the type `Class<String>`, or an element of the type `List<Integer>` to a field of the type `List<String>` (§5.2; Impact 2, Frequency 1). An addition `field += string` to a library field of the type `Comparable<Integer>` is accepted, too, although the cast of the result is not legal (§15.26.2; Impact 2, Frequency 1). `==` is also accepted if one operand has the wider type as a raw type, but type arguments of a common supertype above it are distinct (Impact 2, Frequency 1). `==` with an intersection type is accepted if one operand is a subtype of the other after erasure (Impact 2, Frequency 1). `==` of other types stays refused if one type is a subtype of a generic one that neither operand has as a raw type.

Evidence: `is_castable` and the subtype test in `crates/njavac-compiler/src/sema/subtyping.rs` compare erased types. The frequencies are estimates over supported programs.

Mitigation: apart from the refusals of `==`, valid programs are not affected. The JVM checks each narrowing cast, but no assignment. Revisit with generics. Remove when casts, comparisons, and assignments compare type arguments.

## Unusual JAR files and manifest URLs

Affected scope and observable limit: four kinds of JAR files and URLs are read differently than by the class loader of the JDK:
- If a manifest names an archive both directly and through a link in another directory, only the first counts, so the URLs of its own manifest are resolved only once (Impact 6, Frequency 1).
- In `Class-Path`, `a//../b.jar` is read as `b.jar` instead of `a/b.jar`, the URLs of an archive that is named with an escaped slash start in another directory, and the host `localhost` counts only in lower case (Impact 6, Frequency 1).
- An archive with other data after it, which the class loader accepts and the reference compiler refuses if its name ends in `.jar`, is refused with any name (Impact 5, Frequency 1).
- An archive with a wrong checksum is refused, although neither the reference compiler nor the class loader compares it (Impact 5, Frequency 1).

Evidence: executed reproducers for the last two, and static traces for the others. Frequencies are estimates over supported compilations; no tool that builds archives is known to give one of these.

Mitigation: the last two end the compilation with the reason, and the first two usually end it with a missing class. Remove each item when it is read like by the class loader.

## Rare class paths

Affected scope and observable limit: two uses of a class path differ from the reference compiler or the specification:
- On a file system that ignores case, the directory `p` also answers for a package `P`, so `import P.*;` is accepted. A class found there is refused, because its file declares another name (Impact 3, Frequency 1). A source class `a.Order` is refused as a clash if the class path has a package `a.order` (Impact 5, Frequency 2). A file system that ignores normalization treats names that differ only in it, such as `\u00e1` and `a\u0301`, in the same way (Impact 5, Frequency 1).
- If a class has a superclass whose own superclass is missing, a field that the first superclass declares is refused with the missing class as the reason (Impact 4, Frequency 1). So is a method with the first class as its result, if it overrides one whose erased result is another type; the reference compiler ends with an internal error there (Impact 4, Frequency 1). If a class with type parameters has a missing superclass, so are its own fields and methods whose types have type arguments, such as `List<String> names`, on a value that has type arguments itself (Impact 4, Frequency 1). So is every simple name after an import of the member classes on demand of such a class, unless a class of the package or an import by name gives it (Impact 4, Frequency 1). In the opposite direction, a string concatenation, a `?:` whose operands have one type or classes without type parameters, and an unused static import on demand are accepted although a superclass is missing (Impact 1, Frequency 1).

Evidence: executed reproducers for the missing superclasses, and static traces for the others. Frequencies are estimates over supported compilations.

Mitigation: no wrong class file is written in any of these cases. Remove each item when it is decided like by the reference compiler.

## Rare supertypes

Affected scope and observable limit: the following uses of `extends` and `implements` differ from the reference compiler or the specification, or are slow:
- A bridge method that overrides several methods with different `throws` clauses can name the exceptions of another one of them than with the reference compiler. Only reflection shows it (Impact 2, Frequency 1).
- An `abstract` class that inherits an `abstract` method of a superclass and a `default` method with another result type has no bridge method, unlike with the reference compiler. Each class that implements the method has it, so only reflection shows the difference (Impact 1, Frequency 1).
- If the `extends` and `implements` clauses of classes need imports from each other so that none can be resolved first, the program can return `NJS1001`, or `NJS0001` for a name that is not found or for a cycle that does not exist, also if the clauses have a consistent result. The reference compiler can give such classes other supertypes in another order of the source files (Impact 4, Frequency 1).
- If a clause names an unsupported type and one that is an error, as in `implements Comparable, String`, the first one gives the error code (Impact 1, Frequency 1).
- A cycle through the class that qualifies the name of a supertype is not found if a class file contains that name: `b.B` can extend `p.L` from a class file, which extends `q.Own.In`, although `q.Own` extends `b.B`. The same applies if only the import of another class whose clause is resolved later gives the class that qualifies the name, or if a class file with the binary name of a local class qualifies it (Impact 2, Frequency 1).
- The time to resolve the supertypes grows with the cube of the number of classes if all of them import static members on demand from each other: 30 such classes compile in 0.03 s and 100 in 1 s (Impact 4, Frequency 1).
- A public class with a superclass that is not public is refused if the signature of an inherited public method names a class that is not on the class path. The reference compiler crashes on this program (Impact 4, Frequency 1).
- An `abstract` class that no subclass can implement is accepted, as by the reference compiler, although JLS 25 §8.1.1.1 forbids it: `q.B` declares `public abstract int m()` and extends `p.A`, which declares `abstract void m()` with package access (Impact 2, Frequency 1).
- An abstract method is not reported if a class file between its class and the subclass is not `abstract`, because it was compiled against another version of that class, also if the subclass has a `default` method with the signature. The reference compiler accepts the case without the `default` method too, and the call throws `AbstractMethodError` (Impact 8, Frequency 1).
- An abstract method of an interface or superclass is not reported if a class file between that type and the class declares a `private` method, or the class file of a superclass a `static` one, with its signature, because it was compiled against another version of that type. A call through that type throws `AbstractMethodError` (Impact 8, Frequency 1).
- A class that inherits two methods with equal type parameters, of which one has a type parameter as its result and the other a type with other arguments than the bound, is accepted, although no result replaces the other (JLS 25 §8.4.5; Impact 2, Frequency 1).
- A class is accepted if its superclass inherits two methods with one signature from a class file, such as `put(T)` with `T` as `String` and `put(String)`, although JLS 25 §8.4.8.4 forbids both classes. If the source class also implements an interface with `put(T)`, so that its bridge makes the method of one class run in place of that of another, it returns `NJS1001`. The reference compiler accepts both, and does not write such a superclass from one version of its sources: a class above it must have got the second method later. A class is also accepted if it inherits a concrete `m(T)` with `T` as `List<String>` beside a `default` `m(List)`; each call runs the method that it names (Impact 2, Frequency 1).
- Six kinds of invalid types are accepted, without a wrong call except where noted: a class that extends the raw type `B` and declares `m(Object)`, where `B<U> extends A<String>` overrides `A.m(T)` with `m(String)`; an `abstract` class whose interface method has the erased parameters of a method with package access that it does not inherit but can access, also if a superclass implements the interface method and the other one is `abstract` (JLS 25 §8.4.8.3); a class that inherits the implementation of an interface method beside a method with package access and the same erased parameters, if it is unknown whether the first overrides the second, and it does not, so that a call of the second runs the first (§8.4.8.3); an `abstract` class with two methods of interfaces with one signature that are both `default` or have incompatible results, if its superclass has both and an `abstract` method that the class does not inherit from it (§8.4.8.4); an `abstract` class with a `protected` `abstract` method of its superclass beside a `public` one of an interface with the same signature (§8.4.8.3); and a class or interface with a method whose erased parameters are those of a `static` method of a superinterface (§8.4.8.3; Impact 2, Frequency 1).
- Creating an instance of a class initializes a superinterface that has a `private` instance method or a bridge method and no `default` one, as with the reference compiler. An interface gets a bridge if a method narrows an inherited result. The JVM does so for every method that is neither `abstract` nor `static` (JVMS 25 §5.5), but JLS 25 §12.4.1 names only `default` methods. Only initializers and static methods of the interface can use such a `private` method (Impact 4, Frequency 1).
- A call through a class or interface of the class path does not check the class file of the object. If its class inherits a method with package access beside a `default` one, the call fails with `IllegalAccessError`, as in `q.I i = new q.X(); i.m();`, although the program is valid. The reference compiler writes such a class file from one version of its sources (Impact 8, Frequency 1). If the class file is older than its supertypes and lacks a bridge, the call runs the method of the supertype instead of the one that overrides it (Impact 5, Frequency 1). In both cases the call is the one that JLS 25 §13.1 requires, and the reference compiler accepts the program too.
- A method whose result can take the place of that of an overridden or a second inherited method returns `NJS1001` where the comparison has no answer (JLS 25 §8.4.5): a raw result whose class has a bounded type parameter, as the raw `Bound` for `L<Thread>` with `class Bound<T extends Runnable> implements L<T>`, or one that gives its supertype a type with a type parameter inside, as the raw `Rows` for `L<String[]>` with `class Rows<T> implements L<T[]>`; a repeated type parameter beside a wildcard, as the raw `Same` for `M<? extends CharSequence, String>` with `class Same<A, B> implements M<A, A>`; a type parameter of the method below or above another type, as in `<T extends Number> L<? super T> m()` and a result `Numbers` with `class Numbers implements L<Number>`; a result that is itself a type parameter, or has another bound of one than the first; a raw inner class of a generic class, as the raw `Outer.Two` for `L<String>` with `class Two<T> implements L<T>` in `Outer<X>`; a class that reaches the supertype in different ways; a result with `? super L` if it stays open whether a path through this lower bound leads to the other result; and a missing class file or a comparison beyond the limits (Impact 4, Frequency 1). A raw result that converts to a type with `? super L`, and is a subtype of the other result only through this bound, returns `NJS0001`, as the raw `Box` for `Number` with `class Box<T extends Number>`, because it converts to `Box<? super Box<?>>` (static trace; Impact 4, Frequency 1).
- A class returns `NJS1001` where it needs the methods with a name of which it cannot be decided whether a class file inherits them. The cause can be a type parameter in an argument of an enclosing class, as in `Outer<T>.Base`. Every class inside `Outer<T>` that extends its inner class `Base` has this supertype. Other causes are a `Signature` that leaves out parameters, a missing class file of an enclosing class, a number of type arguments that the supertype does not have, a raw supertype that reaches one interface with different types, or a malformed or very large signature. A subclass of such a class file needs the answer if the two methods have different erased parameters, because the JVM could run the wrong one (Impact 4, Frequency 1).
- The methods with a name are decided again for each class from the top of its hierarchy down. In a program of 1,000 classes in chains of 20 that all override one method, each class repeats the decisions of up to 19 others (Impact 1, Frequency 1).
- A source class below class files that lack a bridge, or have an old one, because they were compiled against another version of their supertypes, returns `NJS1001`, unless a bridge that it gets for an interface leads to the right method. The reference compiler writes some of the missing bridges into the source class, and accepts the old ones. It also leaves out the bridge for a method with package access if a class of another package is between the two classes. The class files of such a program are refused, too (Impact 4, Frequency 1).
- A call returns `NJS1001` if it selects a `default` method `m(X...)` of an interface beside an `abstract` method `m(X[])` of a superclass, and the class file has a bridge between them that calls another descriptor, although each implementation overrides both (Impact 4, Frequency 1). So does a call that selects a method of one interface of the class path if the JVM finds the bridge of another one there, which calls a method with an equivalent signature, as `c.m()` for `abstract class C implements B, AS` with `interface AS extends A<String>`, `T m()` in `A<T>`, `String m()` in `B` and `Object m()` in its superinterface (executed with both compilers; Impact 4, Frequency 1).
- A synthetic method in a class file is followed without a check of its access to the method that it calls. If a changed class file took that access away, the call throws `IllegalAccessError` (Impact 8, Frequency 1).
- Reading a synthetic method uses up some of the text that a class file can repeat. A class file that has almost only such methods with one very long descriptor is refused as one that repeats its strings too often (Impact 5, Frequency 1).
- A synthetic method in a class file that does more than cast its parameters and its result and call a method with its name is not followed, for example one that boxes or unboxes a value. A source class returns `NJS1001` if the JVM finds such a method for one that the class has (Impact 4, Frequency 2).
- A source class with the full name of a JDK class in a package that is not exported can be taken for that class if a JDK class extends the latter, as `jdk.jfr.Event` extends `jdk.internal.event.Event`: a valid program is refused, or an invalid assignment accepted (Impact 4, Frequency 1). By a static trace, the same holds for a `?:` over two JDK types that share such a supertype, whose type then names the source class (Impact 2, Frequency 1).
- A class is accepted although it does not load if a superclass from a class file overrides a method that became `final` after that class file was compiled. The JVM throws `IncompatibleClassChangeError`, also with the reference compiler (Impact 8, Frequency 1).
- The time grows faster than the square of the depth of a hierarchy: 1,000 classes that each extend the previous one take 2.2 s, and 3,000 take more than 30 s (Impact 7, Frequency 1).

Evidence: executed comparisons with the reference compiler, and timed release builds. Frequencies are estimates over supported compilations.

Mitigation: hierarchies in practice are far below 100 classes deep. For the imports, a single-type import of the supertype helps. Remove the order of the errors when generic interfaces are supported. Remove the entry on initialization when the two specifications agree. Remove the first item, or the second, when a program needs that bridge, the `abstract` class that nobody can implement and the six kinds of invalid types with the first real program that needs the check, the abstract methods when the check passes class files that were compiled against other versions of their supertypes, the two methods with one signature when classes are compared for two inherited concrete methods with one signature, the calls when creating an object checks its class file, the results and the undecided names with a program that needs them, the raw result with `? super L` when a path can follow an unchecked conversion, the repeated decisions when the answer for a class is computed from those kept for its supertypes, the bridges that class files lack when a source class gets them, the call beside an `abstract` method and the synthetic methods with other code or a very long descriptor when a program needs such a class, their access when the search checks it, the result with a type parameter when a program needs the check, the JDK class when classes are compared with their origin, the imports when the specification decides such programs, the cycle when the dependencies of class files include such qualifiers, the time when an undecided clause is not searched again in the same round, the missing class when a bridge uses the descriptor alone, the `final` method when each superclass is compared with those above it, and the last when supertypes are found without comparing all pairs of names.

## Classes inside inaccessible classes

Affected scope and observable limit: a member class counts as accessible by its own access modifier, also if a class that encloses it is not accessible. So `p.A.x().v` is accepted in another package if `x()` returns a `public` member class of a class with package access in `A`. By the text of JLS 25 §6.6.1 the inner class is not accessible either. The reference compiler accepts the program too (Impact 2, Frequency 1).

Evidence: executed reproducer with both compilers. The frequency is an estimate over supported compilations.

Mitigation: the program behaves as with the reference compiler. Remove when such a use returns `NJS0001`, or when the text of §6.6.1 is clarified.

## Members with a class that the code cannot access or a protected class of the JDK

Affected scope and observable limit: a field, result or parameter whose type is a `protected` member class of the JDK returns `NJS1001` also in a subclass that can access the class. So `createFilterComboBoxModel().getSize()` is refused in a subclass of `javax.swing.plaf.metal.MetalFileChooserUI`. The support of a type is decided for code outside every class (Impact 4, Frequency 1).

The value of a member whose type is a class that the code cannot access returns `NJS1001`, too, if the descriptor has a wider type, also where a use takes each object. So `Object o = hidden.get()` and `hidden.get() == null` are refused if the class of `hidden` extends `Box<Hidden>`. A call that is a statement compiles, but an assignment such as `hidden.v = null;` does not (Impact 4, Frequency 1).

A value whose type has several bounds returns `NJS1001` where a use needs an inaccessible interface that its class file does not tell. So `Sink.take(both.v)` for a parameter of the type `Hidden` is refused with `class Both<T extends Hidden & Comparable<String>> extends Open<T>` and the field `v` of the type `T` in `Open<T>`, also if the interface is that of an assigned variable or of the elements of an array. The same holds for `both.v` as an operand of a `?:` outside an assignment or argument whose type is that interface, or for an array of it, also where the use takes each object, as in `(c ? both.v : hidden()) == null`. An element of a `?:` with an array returns `NJS1001`, too, if its type is a type variable with an inaccessible interface as its bound and a lower bound outside it, also where the use takes each object. A cast to the interface would fail, and without it a variable could hold an object that lacks the interface. An accessible bound that extends the interface could take its place, but is not used. The reference compiler refuses most of these programs, too, and writes a class that throws an `IllegalAccessError` for others, such as those with an array, unless the value is `null` (Impact 4, Frequency 1).

Evidence: executed reproducers with both compilers for the protected class and the values with several bounds, and compiler tests. The frequency is an estimate over supported compilations.

Mitigation: no wrong class file is written. Remove when members with classes that the code cannot access are accepted.

## Order of member classes in reflection

Affected scope and observable limit: `InnerClasses` and `NestMembers` name the member classes in the order of the source. The reference compiler uses another order, so `Class.getDeclaredClasses()` and `Class.getNestMembers()` return the same classes in another order (Impact 2, Frequency 1). The documentation of both methods leaves the order open.

Evidence: compared with pinned GraalVM CE `25.0.2`. The harness compares the entries without their order.

Mitigation: the order is deterministic and does not depend on the order of the files. Remove when a program needs the order of the reference compiler.

## Assignments that never run in a `catch` clause before a `finally` clause

Affected scope and observable limit: `final int x; try { f(); } catch (RuntimeException e) { if (false) { x = 1; return; } } finally { x = 2; }` returns `NJS0001`, also with `throw e`, a `break` out of the statement, or an `assert` before a loop without an end in place of the `return`. JLS 25 §16.2.15 asks only for the state after each clause, which permits the program (Impact 4, Frequency 1).

Evidence: compared with pinned GraalVM CE `25.0.2`, which accepts the program. The frequency is an estimate over supported programs.

Mitigation: the refusal is deterministic, and no program that runs both assignments is accepted. The same literal rule would permit `x = 1; return;` without the `if`, where both run. Remove when the exits of a clause no longer count for an assignment that never runs.

## Fields behind a synthetic field of a class file

Affected scope and observable limit: if the JVM finds a synthetic field of a class file before the selected field, which has the same name and type, the selection returns `NJS1001` (Impact 4, Frequency 1). The synthetic field can be in the class that qualifies the selection, or in a superclass or superinterface of it. A constant is not concerned.

Evidence: a unit test refuses five such selections. The reference compiler writes such class files for an inherited field `$assertionsDisabled` of an interface. The frequency is an estimate over supported programs.

Mitigation: select the field through the class that declares it, or, if the source of the class file is available, compile that again with `njavac`, which gives the synthetic field another name. The refusal is permanent: JLS 25 §13.1 has the reference name the class that qualifies the selection.

## Field that a supertype gets after a class with an added field was compiled

Affected scope and observable limit: the names `$assertionsDisabled`, `this$n` and `val$x` avoid the fields that the supertypes declare when the class is compiled. A supertype can later get a field with the same name and type while the class is not compiled again. A class file that selects the new field through the class, or through a class below it, then finds the synthetic field. A read can give the wrong value without an error (Impact 10, Frequency 1); a write, a read from another package, or a field that is `static` where the other is not can give a linkage error. JLS 25 §13.4.8 permits this: a field that is added to a class may break class files that are not compiled again.

Evidence: executed with `-ea` for `K extends A extends Base`, where `Base` gets a field `$assertionsDisabled` and `A` stays the old class file. `K` prints `false` instead of `true`, as with pinned GraalVM CE `25.0.2`. If the old class file of `A` is on the class path when `K` is compiled, the selection returns `NJS1001`. The frequency is an estimate over supported programs.

Mitigation: compile the class with the added field again. A name that Java source cannot declare would avoid this, but change the default `serialVersionUID` of `Serializable` classes with such a field. Remove when these names need not be those of the reference compiler.

## Default serial version of a class beside a declared assertion field

Affected scope and observable limit: a `Serializable` class with an assertion that inherits a `boolean` field `$assertionsDisabled` from an interface has the synthetic field `$assertionsDisabled$1`. The reference compiler names it `$assertionsDisabled`, so the default `serialVersionUID` differs, and an object that the classes of one compiler serialized cannot be read with those of the other (Impact 3, Frequency 1).

Evidence: the default value depends on the names of the fields, except those that are `private` and also `static` or `transient`. The frequency is an estimate over supported programs.

Mitigation: declare a `serialVersionUID`. The difference is permanent, because the name of the reference compiler hides the declared field.

## Assertions that never run in interfaces

Affected scope and observable limit: an assertion that never runs but that the class file has, as behind `if (true) return;` or in `if (f() && false) { }`, in an instance method of an interface with a field whose value is not constant returns `NJS1001`, as one that runs does (Impact 5, Frequency 1).

Evidence: static trace of `live_assertion` in `crates/njavac-compiler/src/sema/analyzer.rs`, which counts each assertion that the class file can have. The frequency is an estimate over supported programs.

Mitigation: the refusal is deterministic. Remove when an interface reads the status without a field of its own.

## Hidden parameters of local and anonymous classes

Affected scope and observable limit: the constructors of a local or anonymous class, and of the classes in it, take the captured variables in the order of their declarations, each class has its own copy of each variable that it or a class inside it uses, up to a `static` class, and a use in code that never runs counts. The reference compiler uses the order of the first uses, and reads some variables from the class around instead of copying them. So `Constructor.getParameterTypes()`, `Class.getDeclaredFields()`, and the default `serialVersionUID` of such a `Serializable` class can differ (Impact 3, Frequency 2). An object that the classes of one compiler serialized cannot be read with those of the other.

Evidence: compared generated programs with pinned GraalVM CE `25.0.2`. The harness compares the types of these parameters without their order, and refuses a program in which only one compiler copies a variable. The frequency is an estimate over supported programs: only reflection on constructors, or serialization of local classes without a declared `serialVersionUID`.

Mitigation: the order is deterministic, and JLS 25 §13.1 leaves it open. Remove when a program needs the order of the reference compiler.

## Accessors visible in reflection and stack traces

Affected scope and observable limit: the synthetic methods that the reference compiler names `access$000` and so on have the names `access-0`, `access-1` and so on in `njavac`, and those for instance members are `private` instance methods instead of `static` ones. `Class.getDeclaredMethods()` differs, and so does the default `serialVersionUID` of a `Serializable` class that has one, so an object that the classes of one compiler serialized cannot be read with those of the other (Impact 3, Frequency 1).

A stack trace differs in these cases (Impact 3, Frequency 1):
- the name of the method;
- a null object, for which `njavac` has no frame of the method, and the text of the `NullPointerException` names it;
- an operator that throws in a compound assignment, such as a division by zero, and `C.super.m()` in `C` itself or for a `static` method, where only the reference compiler calls such a method.

No Java source can declare a method with the name of an accessor, but a class file of another language can. If a class below the one with the accessor inherits a `default` method with the same name and descriptor from such an interface, a call that names the class finds the `private` accessor and throws an `IllegalAccessError` (Impact 5, Frequency 1), as executed with class files whose method was renamed.

Evidence: compared about 120 programs and the traces of the cases above with pinned GraalVM CE `25.0.2`. The harness does not compare these methods, and ignores what follows `access` in the name of a frame. The frequencies are estimates over supported programs.

Mitigation: JLS 25 §13.1 leaves synthetic methods open, and the other frames and lines are the same. Remove when a program needs the methods of the reference compiler.

## Protected `static` members used during the initialization of an enclosing class

Affected scope and observable limit: code of a nested class that uses a `protected static` member of another package through its enclosing class `C` calls a `static` method of `C`. JLS 25 §12.4.1 does not involve `C` there. If another thread initializes `C`, the call waits for it, which is a deadlock if that initialization waits for the thread of the call. This holds for a `C` without an initializer too, if its superclass has one (Impact 9, Frequency 1). After an initialization of `C` that failed, the call throws `NoClassDefFoundError` (Impact 8, Frequency 1).

Some uses that are safe return `NJS1001`: in the arguments of `super(...)`, in code that never runs, in a local class without an instance of `C`, with an empty `static { }` or an `assert` in `C` that the class file does not have, such as one below `if (false)` or in a `catch` clause of a `try` statement with an empty block, and with a supertype of `C` from the class path that is no supertype of the declaring class, because it can get an initializer later (JLS 25 §13.4.25; Impact 4, Frequency 1).

The check sees the classes of the compilation. If only some of them are replaced later, the call can run an initializer early: a superclass of `C` from another source file gets one and only that file is compiled again, the member moves to a superclass of the class that declared it, or a superclass of the nested class from the class path becomes `Serializable` and an object of the nested class is read from a stream (Impact 5, Frequency 1).

Evidence: JVMS 25 §5.5 and the class files. The reference compiler has the same defects for all its accessors. The frequencies are estimates over supported programs.

Mitigation: a program for which the early initialization itself is visible with the classes of the compilation returns `NJS1001`, and instance members are not affected. Remove when an access keeps the order of initialization and cannot deadlock. A synthetic subclass of the declaring class is not enough: its initialization waits for the superclass, while the thread that initializes the superclass can wait for it (JVMS 25 §5.5).

## `C.super` in constructor call arguments accepted as in `javac`

Affected scope and observable limit: `class C { class In extends B { In() { super(C.super.hashCode()); } } }` is accepted and uses the enclosing instance. JLS 25 §15.11.2 and §15.12.3, read literally, forbid each form of `super` in an early construction context, although §15.8.4 permits `C.this` there. The reference compiler accepts it too (Impact 2, Frequency 1).

Evidence: executed reproducer with both compilers. The frequency is an estimate over supported compilations.

Mitigation: the instance exists. Remove when both compilers follow the literal rule, or when JLS adopts the behavior.

## Numbers of anonymous classes in the arguments of another one

Affected scope and observable limit: `njavac` numbers anonymous classes in the order of the text, but those in the arguments of `new T(...) { }` before the class itself. The reference compiler does the same unless the argument is a method call, as in `new T(new U() { }.m()) { }`. Then the class itself gets the lower number, so `Class.getName()` differs (Impact 2, Frequency 1).

Evidence: compared eight programs with pinned GraalVM CE `25.0.2`. The frequency is an estimate over supported programs.

Mitigation: the numbers are deterministic, and JLS 25 §13.1 leaves them open. Remove when a program needs the numbers of the reference compiler.

## Class files of classes in code that is left out

Affected scope and observable limit: `njavac` writes the class file of an anonymous or local class in the right operand of `false && ...` or `true || ...`, in the message of `assert true`, and in a `catch` clause of a `try` statement without resources and with an empty block. The reference compiler writes none, but keeps the number, so the files and `Class.getNestMembers()` differ. A field `this$n` of a class around that only such a class reads differs too (Impact 2, Frequency 1). Both write the class in an excluded operand of `?:` and in `if (false)`. If such an operand or arm declares a class, the reference compiler also keeps the fields `this$n` and `$assertionsDisabled` for uses beside the class, as for `x` in `if (false) { class L { } s = x; }`. `njavac` omits them, so reflection and the default `serialVersionUID` of a `Serializable` class differ (Impact 3, Frequency 1).

Evidence: compared the class files and synthetic fields of 228 programs with pinned GraalVM CE `25.0.2`, for uses in and beside classes in code that does not run or does not always run. The frequency is an estimate over supported programs.

Mitigation: no code loads the class. Remove when `sema` leaves out the classes in this code.

## Harness checks for anonymous classes

Affected scope and observable limit: no self-test of the harness shows that it refuses a wrong exception or a wrong `InnerClasses` entry of an anonymous class, and it compares the constructor that `EnclosingMethod` names without the order of its parameters. A later change of the harness, or a wrong descriptor there, could stay unnoticed (Impact 4, Frequency 0).

Evidence: static trace of `declarationFlags` in `tools/Observe.java` and of `verify_nests` in `crates/njavac-benchmark/src/bin/benchmark/verify/class_sets.rs`. The compiler takes the descriptor from the header of the constructor itself.

Mitigation: unit tests check the attributes of anonymous classes in the class file. Remove when the harness compares the name with the constructors of the enclosing class of the same side, and has a self-test for each rule.

## Anonymous classes that the harness does not match

Affected scope and observable limit: the harness refuses a right program in which anonymous classes have other numbers than under the reference compiler in three cases. The numbers of two classes with equal declarations are exchanged, as in `new Object() {}`, and one is in the trace of an exception (Impact 4, Frequency 1). Or an anonymous class contains an interface with an assertion, whose status the reference compiler keeps in another class (Impact 4, Frequency 1). Or a message of the JVM names an anonymous class, such as that of a failed cast (Impact 4, Frequency 1). The frequencies are estimates over fixtures.

Evidence: static trace of `correspondingNames` in `tools/Observe.java`.

Mitigation: a member in one of the classes tells them apart, the interface can be outside, or the program does not print the message. Remove when a fixture needs one of these programs.

## `final` parameters of an anonymous constructor

Affected scope and observable limit: if a parameter of the superclass constructor is declared `final`, the reference compiler marks the parameter of the anonymous constructor as `final` too, if the class has an enclosing instance. `njavac` does not, so `Parameter.getModifiers()` differs (Impact 1, Frequency 1).

Evidence: compared the class files of one program with pinned GraalVM CE `25.0.2`. The frequency is an estimate over supported programs.

Mitigation: JLS 25 §15.9.5.1 gives these parameters no modifier. Remove when a program needs the flag.

## Parameter for the qualifier not marked as mandated

Affected scope and observable limit: the constructor of the class of `e.new In() { }` has a parameter for `e`. Outside a static context JLS 25 §13.1 asks for the flag `mandated`. `njavac` writes the parameter without flags, and in a static context no `MethodParameters`, both as the reference compiler does. So `Parameter.isImplicit()` returns `false` (Impact 1, Frequency 1).

Evidence: compared class files with pinned GraalVM CE `25.0.2`. The frequency is an estimate over supported programs, which must inspect that constructor by reflection.

Mitigation: the result is that of the reference compiler. Remove when the parameter is marked.

## Hidden parameters missing in reflection

Affected scope and observable limit: for `new T() { }` with an inner class `T` as the superclass, JLS 25 §15.9.5.1 declares a first parameter of the anonymous constructor for the enclosing instance of `T`. `njavac` has only the parameter for the instance around the anonymous class, from which the constructor gets that of `T`, so `Constructor.getParameterTypes()` can differ from the specification. The constructor of a local or anonymous class in a static context has no `MethodParameters`, so `Parameter.isSynthetic()` returns `false` for captured variables, which §13.1 asks to mark (Impact 1, Frequency 1).

Evidence: compared class files with pinned GraalVM CE `25.0.2`, which has the same parameters and no attribute either. The frequency is an estimate over supported programs, which must inspect such a constructor by reflection.

Mitigation: the result is that of the reference compiler. Remove when both constructors are as the specification says.

## Enclosing instance of a local class marked as mandated

Affected scope and observable limit: the constructor of a local or anonymous class has a parameter for the enclosing instance with the flag `mandated`. JLS 25 §13.1 asks for that flag only for an inner member class that is not `private`. An anonymous class whose superclass is an inner class declares only the instance for that superclass (§15.9.5.1). The parameter for the enclosing instance of a local or anonymous class should therefore be `synthetic`. `Parameter.isImplicit()` returns `true` (Impact 1, Frequency 1).

Evidence: executed program with a local class; pinned GraalVM CE `25.0.2` gives the same answer. The frequency is an estimate over supported programs, which must inspect that constructor by reflection.

Mitigation: the result is that of the reference compiler. Remove when the parameter is marked as synthetic.

## Captured value that the code does not have

Affected scope and observable limit: a local class that uses a variable of a method cannot be created in a default method of a local interface in that method, nor can a `static` member there create a `static` class that needs the value: `static void f(int p) { class X { int g() { return p; } } interface I { default X x() { return new X(); } } }`. JLS 25 §15.9.2 permits both, and the program returns `NJS1001` (Impact 4, Frequency 1).

`static` code also cannot create an inner class of another local class, as in `x.new In()` or `x.new In() { }`, if `In` uses the variable: `void f(int p) { class X { class In { int g() { return p; } } } class Y { static int h(X x) { return x.new In().g(); } } }`. The program is valid and returns `NJS1001`. Here the object `x` has the value. The cause is that each class inside `X` gets its own copy of the value from the code that creates the object (Impact 4, Frequency 1).

Evidence: static trace, and executed programs with pinned GraalVM CE `25.0.2`, which writes wrong class files for them, for `x.new In()` one that fails with `VerifyError`. The frequencies are estimates over supported programs.

Mitigation: a parameter or field of the program can carry the value, and a method of `X` can create the `In`. Remove the second case when the value is read from the qualifier, and the first when the specification says which value counts there.

## Captured value of an object created in an object of another iteration

Affected scope and observable limit: an inner class of a local class takes the value of a captured variable from the code that creates the object, not from its enclosing instance. The two differ if the enclosing instance comes from another iteration of a loop or another call, as in `((A) previous).new M()` or `e.super()`. Then the new object has the current value, and its enclosing instance the earlier one (Impact 2, Frequency 1). JLS 25 §8.1.3 does not say which value counts.

Evidence: two programs printed the same with pinned GraalVM CE `25.0.2`. The frequency is an estimate over supported programs: such code must cast an object of a local class from an earlier iteration or call.

Mitigation: both compilers agree, except for such code in a `static` class, for which the reference compiler writes wrong class files. Remove when the specification settles the case.

## Assignment in constructor call arguments not counted for the instance initializers

Affected scope and observable limit: `final int x; int y = x; C() { super(x = 1); }` returns `NJS0001` for the read of `x`, because the initializers are checked once for all constructors, before any of them. JLS 25 §16.9 takes the state after the constructor call, so the program is valid, and the reference compiler accepts it (Impact 4, Frequency 1).

Evidence: executed with both compilers. The frequency is an estimate over supported programs.

Mitigation: an assignment in the arguments of `super(...)` is refused in any case, then as unsupported. Remove when each constructor is checked up to its call before the initializers.

## Local variables declared in code that never runs

Affected scope and observable limit: `if (false) { int v; System.out.println(v); }` is refused, because a declaration without an initializer leaves its variable unassigned. JLS 25 §16.2.4 carries the state before the declaration through it, and before a statement that never runs every variable is assigned. A name in a `case` label is likewise checked against the state after the selector, so `case 1: final int K = 2; break; case K:` is refused, where §16.2.9 has no rule for the label. The reference compiler refuses both programs too (Impact 2, Frequency 1).

Evidence: executed with both compilers. The frequency is an estimate over supported programs.

Mitigation: an initializer, or a declaration before the statement, avoids the refusal. Remove when the specification settles both cases.

## Blank `final` field read in a local or anonymous class before its assignment

Affected scope and observable limit: a local or anonymous class in a constructor or initializer can read a blank `final` field of the enclosing class by its simple name before the field is assigned: `class A { final int x; A() { class L { int g() { return x; } } x = 1; } }`. JLS 25 §16.9 asks for a definite assignment before the class only for the fields of the class itself, and §16.2.2 calls such a field definitely assigned before each class in its scope, but the general text of §16 can be read as a refusal. `njavac` accepts the program like the reference compiler, and `g()` returns `0` if it runs before the assignment (Impact 2, Frequency 1).

Evidence: executed with both compilers. The frequency is an estimate over supported programs.

Mitigation: both compilers agree. Remove when the text of §16 settles the case.

## Quadratic work for many local or anonymous classes

Affected scope and observable limit: four steps repeat work for each local or anonymous class. The search for the number in the binary name tries all smaller numbers, the search for a name walks the local classes in scope, each local class copies the names of the variables in scope, and the search for the captured variables visits all object creations again for each step in a chain of classes (Impact 2, Frequency 1).

Evidence: 4,000 local classes with one name in one class take 420 ms, and 1,000 take 35 ms. The other steps are a static trace of `find_local` in `crates/njavac-compiler/src/types/class_table.rs`, and of `sema/analyzer/local_class.rs` and `sema/capture.rs`. The frequency is an estimate over supported programs: only generated classes have thousands of local classes.

Mitigation: each visit is one lookup or comparison. Remove when each step visits a local class once.

## Rare differences for local and anonymous classes

- A class whose name has a `$`, such as `A$1X$M`, can have the binary name of a member class `M` of a local class `X`. Such a program returns `NJS0001` as with the reference compiler, although another number for `X` would avoid the clash (Impact 4, Frequency 1).
- The number of a local or anonymous class can give it the binary name of a member class that follows it, if both are inside another local or anonymous class: `new Object() { class M { Object p = new Object() {}; } class M$1 {} }`. The program returns `NJS0001`, while the reference compiler takes the next number (Impact 4, Frequency 1).
- If two files have names with `$` that look like generated ones, such as a local class `B$1` in `A` and a class `A$1B` around an anonymous one, the order of the files decides the numbers (Impact 2, Frequency 1).
- A local or anonymous class of a sealed library class returns `NJS1001` instead of `NJS0001` if that class permits its binary name (Impact 1, Frequency 1).
- If a sealed type of a class file permits a class file with the binary name of a local class, such as `A$1B`, a cast from the sealed type to an interface that no permitted class implements is accepted instead of refused with `NJS0001` (Impact 2, Frequency 1). Remove this when one lookup finds the class that a name in a class file means, which is never a local class.
- `a.new In<>()` and `a.new In<String>()` return `NJP0001` instead of `NJP1001` (Impact 1, Frequency 1).

Evidence: executed reproducers. The frequencies are estimates over supported programs.

Mitigation: the refusals are deterministic. Remove each entry when the case is handled.

## Rare refusals of valid class files and large compilations

- A class whose method overrides, only for the JVM, a `final` method of a superclass returns `NJS1001` (Impact 2, Frequency 1).
- More than 65,536 classes in one compilation return `NJS1001` (Impact 2, Frequency 1).
- A program ends with the error "the program uses too many classes" if it needs the names of more than 65,535 classes of the library (Impact 4, Frequency 1). The generic supertypes of the used classes, the generic classes around them, the classes that these name in type parameters, type arguments and types of members, and those in the `throws` clauses of overridden and implemented methods can count, also if the program does not use them.
- A program that uses more than 16,777,216 different lists of type arguments, or as many type variables, ends with the error "the program uses too many type arguments" (Impact 4, Frequency 1). The lists of all parameters of the methods that it names count, those inside other lists, and those that the comparison of types makes. A list with a type variable of a capture counts for each position that the capture has among those of its statement. By calculation, a list takes about 150 bytes, so a program near the limit needs more than 2 GB of memory, and without it the compiler ends before this error (Impact 8, Frequency 1).

Evidence: compiler tests for the names of classes and for the lists of type arguments, and a static trace of `check_final_methods` in `sema/overriding.rs` and of `declare_class` in `sema.rs`. The frequencies are estimates over supported programs.

Mitigation: the refusals are deterministic. Remove each entry when the case is accepted.

## Parameters of bridge methods not marked as synthetic

Affected scope and observable limit: the reference compiler writes `MethodParameters` for a bridge method, with the flag `synthetic` and the `final` of the method that it calls. `njavac` marks only the method, so `Parameter.isSynthetic()` and `getModifiers()` differ for the parameters of bridge methods (Impact 2, Frequency 1).

Evidence: executed reproducer with pinned GraalVM CE `25.0.2`. The frequency is an estimate over supported programs, which must inspect the parameters of a bridge method by reflection.

Mitigation: the harness ignores the parameters of bridge methods. Remove when they have the attribute.

## Assertion status in a public field of an interface

Affected scope and observable limit: the reference compiler keeps the assertion status of an interface in a helper class such as `I$1`, and `njavac` in a `public` synthetic field of the interface. Reflection shows the field in the interface and as an inherited one in its subtypes (Impact 2, Frequency 1). Its name `$assertions-disabled` is no identifier of the Java language, so it hides no field that Java source declares.

Evidence: executed with `-ea` for a class file `K extends Base implements I`, where only `I` is compiled again with an assertion: `K` still reads the field `$assertionsDisabled` of `Base`. `fixtures/exceptions/InterfaceAssertions.java` covers the behavior with assertions enabled and disabled, and a unit test the flags of the field. The frequencies are estimates over supported programs.

A read of the field initializes the interface, which the helper class avoids. An assertion in an instance method, which can run before that initialization, is therefore refused if the interface has a field whose value is not constant (Impact 5, Frequency 1).

Mitigation: classes and interfaces share the code for the field and the statement. Remove when `desugar` can emit classes of its own, and the status moves to one.

## Assertion status that changes between two classes

Affected scope and observable limit: each class with an assertion asks for the status of its top-level class when it is initialized. If the program calls `setClassAssertionStatus` in between, two classes nested in one top-level class can have different statuses. JLS 25 §14.10 says that the status is determined no later than the first initialization of the top-level class or of a class nested in it, and cannot change after that. An assertion can so run or not against the text of the JLS, as with the reference compiler (Impact 2, Frequency 1).

Evidence: executed program; both compilers behave alike. The frequency is an estimate over supported programs, which must change the status at run time.

Mitigation: results match the reference compiler. Remove when one class holds the status for a top-level class.

## Unix systems only

Affected scope and observable limit: `njavac` does not build on Windows. It reads the image of the JDK and archives with positional reads of Unix systems, and takes the bytes of file names from them.

Evidence: `std::os::unix` in `image.rs`, `archive.rs` and `class_path.rs` below `crates/njavac-compiler/src/library`, and in `crates/njavac/src/main.rs`. Impact 7: no use at all on that system. Frequency 3 (estimate over the developers who could use a Java compiler).

Mitigation: use a Linux container or the Windows Subsystem for Linux; neither was tried on Windows. The limit is accepted for now. Revisit when Windows is to be supported.

## Java 25 only

Affected scope and observable limit: `njavac` compiles the language of Java 25 against the library of a JDK 25 and writes class files of major version 69, which older virtual machines refuse. It has no `--release`, `-source` or `-target` for other releases, so a project that sets 17 or 21 cannot be compiled without a change of its settings.

Evidence: class files always have major version 69. Impact 7: such a project is not compiled at all. Frequency 5 (estimate over builds of existing projects, many of which set an older release).

Mitigation: set the release of the project to 25, if it runs on a virtual machine of that version. The limit is permanent: other releases need their own rules of the language, their own library and other forms of the class file.

## Unnamed hanging program and dot files in the harness

Affected scope and observable limit: if `njavac` does not end on a fixture or corpus program, the harness ends after 300 seconds with exit status 124 and names neither the program nor the time limit (Impact 3, Frequency 1). A regular file such as `._A.java` below `fixtures/` or `corpus/` counts as a program, and stops the run if it is not UTF-8 (Impact 2, Frequency 1).

Evidence: static audit of the harness. Frequency 1 over verification runs: only a compiler that hangs, or a file that macOS adds on a foreign file system.

Mitigation: both fail the gate. `FILE=...` narrows the search for the program. Revisit when a program gets a process of its own with a deadline.

## State of the JVM that both runs of a program share

Affected scope and observable limit: one JVM runs the program of the reference compiler and then that of `njavac`, and a run ends when `main` ends. A program that prints the default name of a thread gives different output on the two sides, such as `Thread-0` and `Thread-1`. A thread that outlives `main` can write into the output of a later program, and if it calls `System.exit`, the harness can stop without the name of the fixture (Impact 6, Frequency 1).

The observer refuses a candidate that calls a known method with a lasting effect, but not through a subclass, as in `SimpleTimeZone.setDefault` (Impact 10, Frequency 0). The refusal comes after the run of the reference, so `Runtime.halt` ends the whole verification with a read error, and a shutdown hook that never ends blocks it until its limit of 300 seconds. A program that exits just when its time is over can also end the verification (Impact 6, Frequency 1).

The harness sees only the low eight bits of an exit status, so it does not tell `System.exit(-56)` from `System.exit(200)` (Impact 10, Frequency 0).

Evidence: static trace of `tools/Observe.java`. No fixture does so. The frequency is an estimate over verification runs.

Mitigation: a fixture must name its threads, wait for their end, and use an exit status between 0 and 255. Remove when each side runs in a process of its own.

## Corpus cases without the name of their catalog entry

Affected scope and observable limit: `SuperOfAbstract`, `OverriddenByAbstract`, `PackageAccessOverride`, `AbstractPackageAccess`, `InaccessibleStatic`, and `SuperclassOrder` below `corpus/divergences` have names that do not occur in [Known `javac` Bugs](JAVAC-BUGS.md), so a reader must search for the bug that a failing case shows (Impact 2, Frequency 2).

Evidence: comparison of the names with the catalog. Frequency 2 over maintenance tasks: only changes of the reference compiler or of these rules.

Mitigation: each program is a few lines long and shows one rule. Remove when the catalog entries use the names of the cases.

## Deferred test and harness guards (Frequency 0 today)

Affected scope and observable limit: the following targeted test and harness guards are deferred until post-completeness hardening because the current compiler and harness implementations behave correctly today and only a future regression could trigger them:
- Mixed fallthrough-plus-continue branching `for` update reachability in `fixtures/control-flow/ForLoops.java` (Impact 7, Frequency 0).
- Non-`when` identifier rejection (`case String s where flag:`), and prefix-stop (`case String s when !:`) probes in `crates/njavac-compiler/src/lib.rs` (Impact 4, Frequency 0).
- Additional negative and boundary guards: `static void x;`, standalone `...` expression, and `<clinit>`/`f` presence assertions on `OverMembers` in `crates/njavac-compiler/src/lib.rs`, plus `WIDE` (`0xc4`) inspection on `MaxParamSlots` in `crates/njavac-benchmark/src/bin/benchmark/verify/bytecode.rs` (Impact 2 to 3, Frequency 0).
- Direct unit tests for `Emission::invoke_dynamic` (`Null`/`UninitializedThis`/`Uninitialized` assertions and zero-arg `MaxStackOverflow`) in `crates/njavac-compiler/src/codegen/assembler.rs` and `ClassLowering::intern_bootstrap_method` 65,535/65,536 table bounds in `crates/njavac-compiler/src/codegen/lowering.rs` (Impact 2, Frequency 0).
- Constructor and initializer rows in `crates/njavac-compiler/src/tests/objects.rs`: accept `final int x; C() { x = 1; return; }`, accept `this(o.f())` for an instance method of another object, accept `this(1); if (false) x = 2;` for a blank `final` field, and refuse the forward references `final int A = B; final int B = 1;` and `final int A = A + 1;` (Impact 4, Frequency 0).
- Error position of a class-file limit exceeded inside `this(...)` arguments, which must be the call statement, in `crates/njavac-compiler/src/tests/objects.rs` (Impact 2, Frequency 0).
- Refusals and constants of library classes in `crates/njavac-compiler/src/tests/library_rules.rs`: `s -= i` with a `StringBuilder` and an `Integer`, a `protected` superclass method that removes an interface method, and `byte` and `short` constants outside the range of their type (Impact 2 to 3, Frequency 0).
- Methods of class files in `crates/njavac-compiler/src/tests/`: a bridge with an exception handler that only passes a call on, code of a bridge that ends within an instruction, a damaged class file of an enclosing class, a cycle of bounds of class type parameters, a parameter with another erasure than its descriptor, two ways with different types that give one answer, a `static` method that a class inherits from a raw supertype, and whether a supertype with a wrong number of type arguments is raw (Impact 2 to 3, Frequency 0).
- Damaged class files in `crates/njavac-compiler/src/tests/library_reader.rs`: surplus bytes in an attribute, a `long` in the last constant-pool slot, malformed Modified UTF-8, and a module descriptor with members or another module name (Impact 2 to 4, Frequency 0).
- Accessors in `crates/njavac-compiler/src/tests/accessors.rs`: the line of a field access behind an accessor and of an accessor in an anonymous class, and for the refusal of `static` members a declaring class from source, a local host with a constant field, and an interface that another one or a superclass adds (Impact 3 to 5, Frequency 0).
- The class file path of a class in a package in the performance report and `make speed`, in `crates/njavac-benchmark/src/bin/benchmark/measurement.rs`, which no gate reaches (Impact 2, Frequency 0).
- A failure of the new process that `make speed` starts for the speed in memory, in `crates/njavac-benchmark/src/bin/benchmark/measurement.rs` (Impact 2, Frequency 0).
- No check runs the reference compiler on the string constants of 65,535 bytes in [Known `javac` Bugs](JAVAC-BUGS.md), which it refuses, because the corpus has no form for generated sources (Impact 2, Frequency 0).
- A library in `class-path` whose sources give no class, such as only a `package-info.java`, ends the whole run with "empty class set" instead of failing its own program (Impact 2, Frequency 0). No program has such a library.
- A program below `corpus/divergences` also passes if the checks of the observer, which are stricter than the JVM in some rules, refuse the classes of the reference compiler. The result line shows the reason (Impact 4, Frequency 0).
- A reference compilation with a warning before its first error, whose position must be that of the error, in `crates/njavac-benchmark/src/bin/benchmark/verify/class_sets.rs` (Impact 4, Frequency 0).
- The observer accepts the variable arity flag if any parameter, not only the last one, is an array, because constructors with captured variables need it (Impact 3, Frequency 0). The comparison of flags with the class of the reference compiler finds such a flag.
- Probes with a changed exception table, such as a start inside an instruction or another class, in `crates/njavac-benchmark/src/bin/benchmark/verify/observer.rs`. The observer also does not compare the tables of the two compilers, so a range that is wrong where no fixture throws is found only by unit tests (Impact 4, Frequency 0).
- Standard output and exit status of `njavac --help` in `crates/njavac/tests/cli.rs` (Impact 1, Frequency 0).

Evidence: static audit across compiler, fixture, and benchmark test suites. Impact 2 to 7 depending on the future regression class. Frequency 0 (over current verification runs): all corresponding production paths currently pass and match their contracts.

Mitigation: all corresponding production implementations were independently verified sound by static audit and Docker gates (`make ci`). Revisit during post-completeness hardening or whenever touching the corresponding `for` reachability, switch lookahead, static-field branch lowering, `String` `switch` lowering, `invokedynamic` assembly, constructor or initializer analysis, boundary decoder, or benchmark harness code. Remove each item once its focused test is added.
