# Language Support

This document specifies the currently implemented Java 25 subset of `njavac` on the path to a complete Java 25 compiler (excluding JSR 269 annotation processing and `--enable-preview` preview features). A program is within contract when it is valid Java 25 under JLS 25, satisfies every structural, statement, expression, literal, and size limit below, and is accepted by the Docker-pinned reference `javac` except for confirmed reference `javac` bugs and JLS-first divergences recorded in [Known `javac` Bugs](JAVAC-BUGS.md). See [Manifesto and Architecture](MANIFESTO.md) for the compatibility contract.

Acceptance by `njavac` alone does not establish support. Known overly broad acceptances outside contract include a public class whose name differs from the source basename, shadowed `String` or `System` names that do not denote `java.lang.String` or `java.lang.System`, raw non-ASCII bytes and surrogate `\uD800`..`\uDFFF` escapes in string literals silently corrupted instead of refused, and malformed literal details beyond JLS 25 §3.10.1 decimal minimum-magnitude bounds (which are enforced).

## Compilation-Unit Shape

A supported source file has one `public class` and one `main` method:

```java
public class Example {
    public static void main(String[] args) {
        // supported statements
    }
}
```

- One source file produces one class with no explicit `extends`, `implements`, type parameters, annotations, packages, imports, modules, fields, constructors, initializers, nested types, or extra modifiers.
- The public class name must match the source filename without `.java`.
- The sole method must be `public static void main([final] String[] name)`. The parameter name is arbitrary and may not be read or assigned (`final` parameter reassignment returns `NJS0001`; non-`final` `args = args;` returns `NJS1001` and `args = 1;` returns `NJS0001`); `String` must be spelled unqualified and denote `java.lang.String`.
- `njavac` emits the implicit no-argument constructor, `SourceFile`, `LineNumberTable` (for methods with at least one emitted instruction on source lines `1..=65,535`), and `StackMapTable` for methods with reachable branch or switch targets.

## Local Declarations, Scoping, `final`, Definite Assignment, and Reachability

All eight primitive types are supported as locals: `boolean`, `byte`, `short`, `char`, `int`, `long`, `float`, and `double`. `long` and `double` occupy two local slots and two operand-stack words; all other primitives occupy one. Wide local loads and stores use the JVM `wide` prefix above one-byte slot indices.

- Declarations support single and multiple declarators (`[final] type name [= expr], ...;`) inside the `main` method body, standalone `{ ... }` blocks, braced control-flow bodies, basic `for` headers (`for ([final] type name ...; ...; ...)`), and `switch` blocks (one shared lexical scope across all switch groups). Unbraced declarations directly in `if`, `else`, `while`, `for`, `do`, or labeled statement bodies are syntax errors (`NJP0001`, JLS 25 §14.7, §14.9, §14.12–§14.14).
- Lexical blocks, `for` headers, and `switch` blocks enforce enclosing-scope no-shadowing (JLS 25 §6.4) and reclaim physical local slots across sibling scopes while retaining `max_locals` as the high-water mark.
- `final` locals support initialized `final` locals, blank `final` locals with full JLS 25 Chapter 16 definite-unassignment (DU) checking across branches, loops (§16.2.10–§16.2.12, rejecting reassignment across iterations and clearing post-loop DU on dead-branch loop assignments), `switch` fallthrough (§16.2.9), labeled statements, short-circuit operators, conditional expressions, dead arms, and non-constant `(boolean)` casts, and JLS 25 §4.12.4 compile-time constant variables (only initialized `final` locals whose initializer is a JLS 25 §15.29 constant expression fold as constant variables).
- `var`, arrays, reference locals, unnamed locals (`_`), and local types are not supported.
- Local reads and assignments enforce full JLS 25 Chapter 16 definite assignment (DA) and definite unassignment (DU) across blocks, `if`/`else` joins, loops, labeled statements, `break`/`continue`, `switch` groups, assignments, updates, constant or short-circuit conditions, and conditional expressions: non-constant `(boolean)` casts collapse when-true/when-false DA/DU per JLS 25 §16.1.7, while constant boolean casts fold per JLS 25 §15.29. Reads and declarations in unreachable arms or dead `&&`/`||`/`?:` operands remain subject to name resolution, type checking, and JLS 25 Chapter 16 rules.
- Reachability follows JLS 25 §14.22: `while (false)`, `for (; false; )`, and statements after `while (true)`, `for (;;)`, or `do ... while (true)` when no reachable `break` exits the loop (as well as after `break`, `continue`, exhaustive non-completing `switch`, or both-arms-diverging `if`/`else`) return `NJS0001`. JLS reachability is tracked separately from bytecode emission, preserving the JLS 25 §14.22 `if (false)` exemption and validating unreachable `for` `update` and `do` `cond` clauses under vacuous DA/DU while omitting unreachable bytecode.
- Identifiers are ASCII letters, `_`, `$`, and ASCII digits after the first character, excluding Java reserved keywords, `null`, and standalone `_` (`NJP0001`); class names additionally reject contextual restricted type identifiers (`var`, `record`, `sealed`, `permits`, `yield`) with `NJP0001`.

## Statements

Supported statements in the method body, nested blocks, control-flow bodies, and `switch` groups:

- Empty statements (`;`) and lexical blocks (`{ ... }`).
- Primitive local declarations (optionally `final`, single or multiple declarators, inside blocks, `for` headers, and `switch` blocks).
- Statement expressions (JLS 25 §14.8): `System.out.println(expr);` (one argument), plain assignment (`target = expr;`), compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`, `>>>=`), and prefix or postfix `++`/`--` (including parenthesized variable targets per JLS 25 §15.8.5). Non-statement expressions (such as `(x = 1);`, `(x++);`, `(System.out.println(1));`, and `c ? 1 : 2;`) are rejected with `NJS0001` (including in `for` `init` and `update` clauses).
- `if`, `else if`, and `else`, nested or unnested, with braced blocks or a single supported non-declaration statement.
- Loops: `while (cond) stmt`, `do stmt while (cond);`, and C-style basic `for ([init]; [cond]; [update]) stmt` (multi-declarator or comma-separated statement expressions in `init`, optional boolean `cond`, comma-separated statement expressions in `update`).
- Labeled statements (`label: stmt` in a label namespace separate from local variables, JLS 25 §14.7) and unlabeled or labeled `break` and `continue` (JLS 25 §14.15, §14.16).
- Classic integral `switch (expr)` over `byte`, `short`, `char`, and `int` with colon-terminated `case <const>:` and `default:` labels, fallthrough, shared switch-block lexical scope, JLS 25 §15.29 constant-expression case validation with target-type range and duplicate checks, and `TABLESWITCH` / `LOOKUPSWITCH` lowering.

Statements starting with `return`, `throw`, `try`, `synchronized`, or `assert` are refused with `NJP1001`.

## Literals and Text Limits

- Integers: decimal, hexadecimal (`0x`/`0X`), octal (leading `0`), and binary (`0b`/`0B`) with valid underscores and optional `L`/`l`. Decimal minimum-magnitude literals (`2147483648` and `9223372036854775808L`) follow JLS 25 §3.10.1 and are accepted only as the immediate unparenthesized operand of unary `-` (not followed by postfix `++`/`--`), returning `NJL0001` elsewhere; unsigned bit patterns above signed maximum apply only to hexadecimal, octal, and binary integer literals (such as `0xFFFFFFFF`).
- Floating point: decimal literals with optional `.`, exponent (`e`/`E` with optional sign), `f`/`F`/`d`/`D` suffix (default `double`), and valid underscores. Hexadecimal floating literals are unsupported. Special IEEE-754 values (`NaN`, infinities, `-0.0`, `+0.0`) are reachable through folding; `NaN` values are canonicalized in the constant pool while `-0.0` remains distinct from `+0.0`.
- Booleans: `true` and `false`. `null`, class literals, and text blocks are unsupported.
- Characters and strings: simple escapes (`\t`, `\n`, `\r`, `\"`, `\'`, `\\`, `\b`, `\f`, `\s`), octal escapes (`\0`..`\377`), and limited BMP non-surrogate `\uXXXX` escapes inside literal bodies that do not alter surrounding delimiters or line structure. There is no pre-lex Unicode translation pass, direct non-ASCII source text is unsupported, and surrogate escapes in strings are outside support (known defect: raw non-ASCII bytes and surrogate `\uD800`..`\uDFFF` escapes inside string literals are currently accepted and silently corrupted into Latin-1 mojibake or `U+FFFD` rather than returning a diagnostic; tracked in [Roadmap](ROADMAP.md)).
- Strings are supported only as literals (optionally parenthesized) passed directly to `System.out.println`, encoded in JVM modified UTF-8.

## Expressions and Constant Folding

Parentheses and primitive casts `(primitiveType) expr` are supported (`boolean` casts only from `boolean`). `void` method calls cannot appear in any value context (`NJS0001`). Supported operators from lowest to highest precedence (assignment and conditional are right-associative; all binary levels are left-associative):

| Family | Operators | Operand rules |
| --- | --- | --- |
| Assignment | `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `\|=`, `^=`, `<<=`, `>>=`, `>>>=` | right-associative; variable target (optionally parenthesized) |
| Conditional | `?:` | right-associative; `boolean` condition, matching `boolean` or numeric arms (JLS 25 §15.25.1, §15.25.2) |
| Short-circuit OR | `\|\|` | `boolean` only |
| Short-circuit AND | `&&` | `boolean` only |
| Bitwise / logical OR | `\|` | both integral or both `boolean` |
| Bitwise / logical XOR | `^` | both integral or both `boolean` |
| Bitwise / logical AND | `&` | both integral or both `boolean` |
| Equality | `==`, `!=` | both numeric or both `boolean`; no references |
| Relational | `<`, `<=`, `>`, `>=` | numeric only |
| Shift | `<<`, `>>`, `>>>` | integral only; result follows unary promotion of left operand |
| Additive | `+`, `-` | numeric only (no string concatenation) |
| Multiplicative | `*`, `/`, `%` | numeric only |
| Unary | `+`, `-`, `~`, `!`, prefix `++`/`--`, `(primitiveType)` | numeric (`+`, `-`, `++`/`--`), integral (`~`), `boolean` (`!`), primitive cast |
| Postfix | `++`, `--` | tighter than unary (`-x++` parses as `-(x++)`); numeric variable target |

Java binary numeric promotion applies across `int`, `long`, `float`, and `double` (`byte`, `short`, `char` promote to `int`). Unary `+` promotes `byte`/`short`/`char` to `int` and preserves `-0.0f`/`-0.0`. Numeric conditional expressions follow JLS 25 §15.25.2 (same type, `{byte, short} -> short`, constant-`int` narrowing into `byte`/`short`/`char`, and binary numeric promotion otherwise). Shift distances consume `int` (narrowing runtime `long` distances). Assignment supports widening and Java constant-expression narrowing into `byte`, `short`, and `char`. Compound assignment evaluates the left-hand target before the right-hand operand (JLS 25 §15.26.2) and narrows the promoted result back to the target type.

Constant primitive subtrees — including JLS 25 §4.12.4 `final` constant variables, unary `+`, and conditional `?:` — fold with wrapping integer arithmetic, IEEE-754 floating arithmetic (including floating-point `/ 0.0` and `% 0.0` yielding infinities and `NaN`), Java shift masking (including `long >>> long`), comparisons, casts, and boolean logic per JLS 25 §15.29. Evaluated integral `/` and `%` by zero do not fold and raise `ArithmeticException` at runtime. Short-circuit `&&`, `||`, and `?:` expressions whose unevaluated arm contains a parenthesized abrupt subexpression (such as `true || (1 / 0 == 0)` or `true ? 1 : (1 / 0)`) or a runtime operand (such as `true || r` or `true ? 1 : x`) are not JLS 25 §15.29 constant expressions, while still short-circuiting without throwing at runtime and preserving JLS 25 §16.1.2/§16.1.3/§16.1.5 definite-assignment flow when uncast. Short-circuit expressions whose unevaluated arm uses only permitted JLS 25 §15.29 constructs without parenthesizing an abrupt subexpression (such as `true || 1 / 0 == 0`, `false && 1L % 0L == 0L`, or `true ? 1 : 1 / 0`) fold as JLS 25 §15.29 constant expressions.

## Printing

`System.out.println` must use that exact unqualified dotted target (textual check without shadowing detection) with one argument, resolving to:

- `(I)V` for `int`, `byte`, `short`
- `(J)V`, `(F)V`, `(D)V` for `long`, `float`, `double`
- `(C)V`, `(Z)V` for `char`, `boolean`
- `(Ljava/lang/String;)V` for a string literal only

## Conditions and Boolean Materialization

Comparisons, `!`, `&&`, `||`, and boolean `?:` work directly as `if`, `while`, `for`, `do`, and `?:` conditions and materialize into `boolean` values both on an empty operand stack (such as local assignments) and over a live operand stack (such as `System.out.println(a < b)`, `b & (a < b)`, or `System.out.println(c ? a < b : b < d)`), including mid-condition assignments. Numeric `?:` also evaluates over empty and live operand stacks (such as `10 + (c ? 1 : 2)`).

## Comments, Line Numbers, and Size Limits

Space, tab, `LF`, `CR`, `CRLF`, `//` comments, and non-nesting `/* ... */` comments are supported. Source files may exceed 65,535 lines (`u32` line tracking with saturating increment): `LineNumberTable` entries are emitted for lines `1..=65,535`, entries above 65,535 are omitted, and the `LineNumberTable` attribute is omitted when empty. Permanent JVMS 25 class-file and codegen limits are enforced with structured `NJC0001` diagnostics: local slots (`max_locals`), operand-stack depth (`max_stack`), method bytecode length (`code_length`), Modified UTF-8 constant-pool payloads (accepting exact 65,535-byte ASCII constant string literals per JVMS 25 §4.4.7), and table counts are capped at 65,535; the constant pool holds at most 65,534 usable slots (`constant_pool_count <= 65,535`, max 2-slot entry at index 65,533); and serialized attribute body lengths fit in `u32`.

## Deliberate Refusals and Excluded Areas

Deliberate subset refusals use `NJP1001` (unimplemented statement keywords `return`, `throw`, `try`, `synchronized`, `assert`; unnamed local variable declarations `int _ = ...;`; enhanced `for`; `switch` arrow rules `->`, comma-separated `case` constants, `case null` / `case null, default`, and Java 25 `switch` type/record/guarded pattern labels; expression-position `switch (...)`; and `@`; standalone `?`, `:`, `->`, and `::` return `NJP0001`) and `NJS1001` (unsupported class shape, `String[]` reads and non-`final` `args = args;` self-assignment, `String` or `String[]` `switch` selectors, `String` concatenation or equality, reference or mixed boolean/numeric `?:` arms, and unsupported call targets/arity/arguments including in `case` expressions); `NJC1001` is currently unused (reserved for unsupported backend shapes). Permanent JVMS hard limits return `NJC0001`, and other out-of-subset inputs may fail earlier with `NJL0001`, `NJP0001`, or `NJS0001`.

Java 25 language features beyond the surface above are not yet implemented and are planned in [Roadmap](ROADMAP.md): enhanced `for`, `String` `switch`, `switch` expressions, exceptions, `return`, synchronization, assertions, arrays, objects, fields, general methods, constructors, packages, imports, generics, annotation syntax and bytecode metadata, lambdas, records, enums, interfaces, sealed hierarchies, pattern matching, unnamed `_`, modules, and finalized Java 25 JEPs.

Permanently excluded from scope: JSR 269 annotation processing (`javax.annotation.processing`, `-processor`) and `--enable-preview` preview features.
