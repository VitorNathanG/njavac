# Language Support

This document specifies the currently implemented Java 25 subset of `njavac` on the path to a complete Java 25 compiler (excluding JSR 269 annotation processing and `--enable-preview` preview features). A program is within contract when it is valid Java 25 under JLS 25, satisfies every structural, statement, expression, literal, and size limit below, and is accepted by the Docker-pinned reference `javac` except for confirmed reference `javac` bugs and JLS-first divergences recorded in [Known `javac` Bugs](JAVAC-BUGS.md). See [Manifesto and Architecture](MANIFESTO.md) for the compatibility contract.

Acceptance by `njavac` alone does not establish support. Known overly broad acceptances outside contract include raw non-ASCII bytes and surrogate `\uD800`..`\uDFFF` escapes in string literals silently corrupted instead of refused, and malformed literal details beyond JLS 25 §3.10.1 decimal minimum-magnitude bounds (which are enforced).

## Compilation-Unit Shape and Static Members

A supported source file declares one `public class` containing zero or more bare `;` empty member declarations (JLS 25 §8.1.6), `static` fields, `static` methods, and `static { ... }` initializer blocks in any textual order:

```java
public class Example {
    static final int LIMIT = 10;
    static int counter;

    static {
        counter = LIMIT;
    }

    static int add(int a, int b) {
        return a + b;
    }

    public static void main(String[] args) {
        System.out.println(add(counter, 1));
    }
}
```

- One source file produces one class with no explicit `extends`, `implements`, type parameters, annotations, packages, imports, modules, instance fields, instance methods, constructors, instance initializers, nested types, or extra class modifiers.
- JLS 25 §7.6 filename matching is enforced during semantic analysis: after stripping any leading `/` or `\` path prefix from `source_file`, the basename must equal `<ClassName>.java` (`NJS0001` on mismatch), and that basename is emitted in `SourceFile`.
- `main` is optional (empty classes and utility classes compile cleanly) and may be overloaded with primitive signatures (`static int main(int x)` alongside `public static void main(String[] args)`).
- `String[]` is supported solely as the single parameter of `public static [final] void main([final] String[] name)` when the enclosing class is not named `String` (`public class String` shadows `java.lang.String` and returns `NJS1001`). The `String[]` parameter may not be read into unsupported positions or assigned (`final` reassignment returns `NJS0001`; non-`final` `args = args;` returns `NJS1001`; incompatible assignments like `args = 1;` or `args = "a";` return `NJS0001`).
- Static methods support `public`, `private`, `protected`, package-private, and `final` modifiers (`NJP0001` on duplicate/conflicting/illegal modifiers), `0..N` primitive parameters (within the JVMS 25 §4.3.3 255 parameter-slot limit, returning `NJC0001` above 255 slots), `void` and all eight primitive return types, direct and mutual recursion, and unqualified `m(...)` or qualified `ClassName.m(...)` invocations.
- Intra-class header validation enforces duplicate field names, duplicate parameter names, JLS 25 §8.4.2 duplicate method signatures, and all eleven `java.lang.Object` static-hiding and instance-override rules (`NJS0001`).
- Overload selection implements JLS 25 §15.12.2 strict invocation (exact match and JLS 25 §5.1.2 primitive widening, excluding implicit constant narrowing, selecting the unique most-specific candidate or returning `NJS0001` on zero matches or ambiguity).
- Static fields support `public`, `private`, `protected`, package-private, and `final` modifiers across all eight primitive types, single or multiple declarators, unqualified reads/writes and qualified `ClassName.field` reads/writes (including parenthesized targets per JLS 25 §15.8.5), default zero/`false` values, and shadowing by locals and parameters (JLS 25 §6.4.1, §6.5.2).
- `static final` constant fields whose initializer is a well-typed acyclic JLS 25 §15.29 constant expression emit a JVMS 25 §4.7.2 `ConstantValue` attribute and are never initialized in `<clinit>`. Cyclic `static final` fields (including cycles through unevaluated `&&`/`||`/`?:` arms) and non-constant `static final` fields omit `ConstantValue` and initialize at runtime in `<clinit>`.
- Static field initializers (non-`ConstantValue`) and `static { ... }` blocks execute in exact textual order inside a synthesized `<clinit>()V` method (`ACC_STATIC`), which is omitted completely when no runtime initialization instructions are emitted. Each `static {}` block runs in its own lexical scope (reclaiming local slots across sibling blocks), must be able to complete normally (JLS 25 §14.22, forbidding `return` and non-terminating loops with `NJS0001`), enforces JLS 25 §8.3.3 illegal unqualified forward references (exempting direct optionally parenthesized simple-assignment LHS), and tracks JLS 25 §16.8 blank `static final` definite assignment and definite unassignment across initializers, `static {}` blocks, branches, loops, and switches without consuming physical JVM local slots.
- `njavac` emits the implicit `public` no-argument constructor `<init>()V`, declared `field_info` entries in textual order, declared static methods with their JVM `access_flags` in textual order, optional `<clinit>()V`, `SourceFile`, `LineNumberTable` (for methods with at least one emitted instruction on source lines `1..=65,535`), and `StackMapTable` for methods with reachable branch or switch targets.

## Local Declarations, Scoping, `final`, Definite Assignment, and Reachability

All eight primitive types are supported as locals: `boolean`, `byte`, `short`, `char`, `int`, `long`, `float`, and `double`. `long` and `double` occupy two local slots and two operand-stack words; all other primitives occupy one. Wide local loads and stores use the JVM `wide` prefix above one-byte slot indices.

- Declarations support single and multiple declarators (`[final] type name [= expr], ...;`) inside method bodies, `static {}` blocks, standalone `{ ... }` blocks, braced control-flow bodies, basic `for` headers (`for ([final] type name ...; ...; ...)`), and `switch` blocks (one shared lexical scope across all switch groups). Unbraced declarations directly in `if`, `else`, `while`, `for`, `do`, or labeled statement bodies are syntax errors (`NJP0001`, JLS 25 §14.7, §14.9, §14.12–§14.14).
- Lexical blocks, `for` headers, and `switch` blocks enforce enclosing-scope no-shadowing among locals/parameters (JLS 25 §6.4), allow shadowing static fields, and reclaim physical local slots across sibling scopes while retaining `max_locals` as the high-water mark.
- `final` locals support initialized `final` locals, blank `final` locals with full JLS 25 Chapter 16 definite-unassignment (DU) checking across branches, loops (§16.2.10–§16.2.12, rejecting reassignment across iterations and clearing post-loop DU on dead-branch loop assignments), `switch` fallthrough (§16.2.9), labeled statements, short-circuit operators, conditional expressions, dead arms, and non-constant `(boolean)` casts, and JLS 25 §4.12.4 compile-time constant variables (only initialized `final` locals and acyclic `static final` fields whose initializer is a JLS 25 §15.29 constant expression fold as constant variables).
- `var`, arrays, reference locals, unnamed locals (`_`), and local types are not supported.
- Variable reads and assignments enforce full JLS 25 Chapter 16 definite assignment (DA) and definite unassignment (DU) across blocks, `if`/`else` joins, loops, labeled statements, `break`/`continue`, `return`, `switch` groups, assignments, updates, constant or short-circuit conditions, and conditional expressions: non-constant `(boolean)` casts collapse when-true/when-false DA/DU per JLS 25 §16.1.7, while constant boolean casts fold per JLS 25 §15.29. Reads and declarations in unreachable arms or dead `&&`/`||`/`?:` operands remain subject to name resolution, type checking, and JLS 25 Chapter 16 rules.
- Reachability follows JLS 25 §14.22: `while (false)`, `for (; false; )`, non-`void` methods that can complete normally without returning, `static {}` blocks that cannot complete normally, and statements after `return`, `while (true)`, `for (;;)`, or `do ... while (true)` when no reachable `break` exits the loop (as well as after `break`, `continue`, exhaustive non-completing `switch`, or both-arms-diverging `if`/`else`) return `NJS0001`. JLS reachability is tracked separately from bytecode emission, preserving the JLS 25 §14.22 `if (false)` exemption and validating unreachable `for` `update` and `do` `cond` clauses under vacuous DA/DU while omitting unreachable bytecode.
- Identifiers are ASCII letters, `_`, `$`, and ASCII digits after the first character, excluding Java reserved keywords, `null`, and standalone `_` (`NJP0001`); type and class names additionally reject contextual restricted type identifiers (`var`, `record`, `sealed`, `permits`, `yield`) with `NJP0001`.

## Statements

Supported statements in method bodies, `static {}` blocks, nested blocks, control-flow bodies, and `switch` groups:

- Empty statements (`;`) and lexical blocks (`{ ... }`).
- Primitive local declarations (optionally `final`, single or multiple declarators, inside blocks, `for` headers, and `switch` blocks).
- Statement expressions (JLS 25 §14.8): same-class static method invocations (both `void` and discarded non-`void` calls emitting `POP`/`POP2`), `System.out.println(expr);` (one argument), plain assignment (`target = expr;`), compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`, `>>>=`), and prefix or postfix `++`/`--` (including parenthesized variable or qualified static-field targets per JLS 25 §15.8.5). Non-statement expressions (such as `(x = 1);`, `(x++);`, `(System.out.println(1));`, field reads, and `c ? 1 : 2;`) are rejected with `NJS0001` (including in `for` `init` and `update` clauses).
- `return;` (in `void` methods) and `return expr;` (in primitive-returning methods, supporting JLS 25 §5.2 widening and implicit constant narrowing).
- `if`, `else if`, and `else`, nested or unnested, with braced blocks or a single supported non-declaration statement.
- Loops: `while (cond) stmt`, `do stmt while (cond);`, and C-style basic `for ([init]; [cond]; [update]) stmt` (multi-declarator or comma-separated statement expressions in `init`, optional boolean `cond`, comma-separated statement expressions in `update`).
- Labeled statements (`label: stmt` in a label namespace separate from variables and methods, JLS 25 §14.7) and unlabeled or labeled `break` and `continue` (JLS 25 §14.15, §14.16).
- Classic integral `switch (expr)` over `byte`, `short`, `char`, and `int` with colon-terminated `case <const>:` and `default:` labels, fallthrough, shared switch-block lexical scope, JLS 25 §15.29 constant-expression case validation with target-type range and duplicate checks, and `TABLESWITCH` / `LOOKUPSWITCH` lowering.

Statements starting with `throw`, `try`, `synchronized`, or `assert` are refused with `NJP1001`.

## Literals and Text Limits

- Integers: decimal, hexadecimal (`0x`/`0X`), octal (leading `0`), and binary (`0b`/`0B`) with valid underscores and optional `L`/`l`. Decimal minimum-magnitude literals (`2147483648` and `9223372036854775808L`) follow JLS 25 §3.10.1 and are accepted only as the immediate unparenthesized operand of unary `-` (not followed by postfix `++`/`--`), returning `NJL0001` elsewhere; unsigned bit patterns above signed maximum apply only to hexadecimal, octal, and binary integer literals (such as `0xFFFFFFFF`).
- Floating point: decimal literals with optional `.`, exponent (`e`/`E` with optional sign), `f`/`F`/`d`/`D` suffix (default `double`), and valid underscores. Hexadecimal floating literals are unsupported. Special IEEE-754 values (`NaN`, infinities, `-0.0`, `+0.0`) are reachable through folding; `NaN` values are canonicalized in the constant pool while `-0.0` remains distinct from `+0.0`.
- Booleans: `true` and `false`. `null`, class literals, and text blocks are unsupported.
- Characters and strings: simple escapes (`\t`, `\n`, `\r`, `\"`, `\'`, `\\`, `\b`, `\f`, `\s`), octal escapes (`\0`..`\377`), and limited BMP non-surrogate `\uXXXX` escapes inside literal bodies that do not alter surrounding delimiters or line structure. There is no pre-lex Unicode translation pass, direct non-ASCII source text is unsupported, and surrogate escapes in strings are outside support (known defect: raw non-ASCII bytes and surrogate `\uD800`..`\uDFFF` escapes inside string literals are currently accepted and silently corrupted into Latin-1 mojibake or `U+FFFD` rather than returning a diagnostic; tracked in [Roadmap](ROADMAP.md)).
- Strings are supported only as literals (optionally parenthesized) passed directly to `System.out.println`, encoded in JVM modified UTF-8.

## Expressions and Constant Folding

Parentheses, primitive casts `(primitiveType) expr` (`boolean` casts only from `boolean`), static field accesses (`field` and `ClassName.field`), and same-class static method invocations (`m(...)` and `ClassName.m(...)`) are supported. `void` method calls cannot appear in any value context (`NJS0001`). Supported operators from lowest to highest precedence (assignment and conditional are right-associative; all binary levels are left-associative):

| Family | Operators | Operand rules |
| --- | --- | --- |
| Assignment | `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `\|=`, `^=`, `<<=`, `>>=`, `>>>=` | right-associative; local or static-field target (optionally parenthesized) |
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

Java binary numeric promotion applies across `int`, `long`, `float`, and `double` (`byte`, `short`, `char` promote to `int`). Unary `+` promotes `byte`/`short`/`char` to `int` and preserves `-0.0f`/`-0.0`. Numeric conditional expressions follow JLS 25 §15.25.2 (same type, `{byte, short} -> short`, constant-`int` narrowing into `byte`/`short`/`char`, and binary numeric promotion otherwise). Shift distances consume `int` (narrowing runtime `long` distances). Assignment and `return` support widening and Java constant-expression narrowing into `byte`, `short`, and `char`. Compound assignment evaluates the left-hand target before the right-hand operand (JLS 25 §15.26.2) and narrows the promoted result back to the target type.

Constant primitive subtrees — including JLS 25 §4.12.4 `final` constant locals, acyclic `static final` `ConstantValue` fields (`CONST` and unshadowed `ClassName.CONST`), unary `+`, and conditional `?:` — fold with wrapping integer arithmetic, IEEE-754 floating arithmetic (including floating-point `/ 0.0` and `% 0.0` yielding infinities and `NaN`), Java shift masking (including `long >>> long`), comparisons, casts, and boolean logic per JLS 25 §15.29. Evaluated integral `/` and `%` by zero do not fold and raise `ArithmeticException` at runtime. Short-circuit `&&`, `||`, and `?:` expressions whose unevaluated arm contains a parenthesized abrupt subexpression (such as `true || (1 / 0 == 0)` or `true ? 1 : (1 / 0)`) or a runtime operand (such as `true || r` or `true ? 1 : x`) are not JLS 25 §15.29 constant expressions, while still short-circuiting without throwing at runtime and preserving JLS 25 §16.1.2/§16.1.3/§16.1.5 definite-assignment flow when uncast. Short-circuit expressions whose unevaluated arm uses only permitted JLS 25 §15.29 constructs without parenthesizing an abrupt subexpression (such as `true || 1 / 0 == 0`, `false && 1L % 0L == 0L`, or `true ? 1 : 1 / 0`) fold as JLS 25 §15.29 constant expressions (including in `static final` `ConstantValue` fields).

## Printing

`System.out.println` resolves to `java.lang.System.out` and `java.io.PrintStream.println` when `"System"` is not shadowed under JLS 25 §6.5.2 by an in-scope local variable, parameter (including `main(String[] System)`), static field, or `public class System` (`NJS0001` when shadowed; statement labels and static methods named `System` do not shadow `java.lang.System`). Passing more than one argument or using `System.out.println` in any value context returns `NJS0001`; 0-arg `System.out.println()` in statement position returns `NJS1001`. One-argument calls resolve to:

- `(I)V` for `int`, `byte`, `short`
- `(J)V`, `(F)V`, `(D)V` for `long`, `float`, `double`
- `(C)V`, `(Z)V` for `char`, `boolean`
- `(Ljava/lang/String;)V` for a string literal only

## Conditions and Boolean Materialization

Comparisons, `!`, `&&`, `||`, boolean `?:`, boolean static field reads, and boolean-returning static method calls work directly as `if`, `while`, `for`, `do`, and `?:` conditions and materialize into `boolean` values both on an empty operand stack (such as local assignments and `return`) and over a live operand stack (such as `System.out.println(a < b)`, `b & (a < b)`, nested method arguments, or `System.out.println(c ? a < b : b < d)`), including mid-condition assignments. Numeric `?:` also evaluates over empty and live operand stacks (such as `10 + (c ? 1 : 2)`).

## Comments, Line Numbers, and Size Limits

Space, tab, `LF`, `CR`, `CRLF`, `//` comments, and non-nesting `/* ... */` comments are supported. Source files may exceed 65,535 lines (`u32` line tracking with saturating increment): `LineNumberTable` entries are emitted for lines `1..=65,535`, entries above 65,535 are omitted, and the `LineNumberTable` attribute is omitted when empty. Permanent JVMS 25 class-file and codegen limits are enforced with structured `NJC0001` diagnostics: method parameter slots are capped at 255 (JVMS 25 §4.3.3, counting `long`/`double` as 2 slots and implicit `this` on non-`static` methods as 1 slot); local slots (`max_locals`), operand-stack depth (`max_stack`), method bytecode length (`code_length`), Modified UTF-8 constant-pool payloads (accepting exact 65,535-byte ASCII constant string literals per JVMS 25 §4.4.7), and table counts (`fields`, `methods`, and attribute tables) are capped at 65,535; the constant pool holds at most 65,534 usable slots (`constant_pool_count <= 65,535`, max 2-slot entry at index 65,533); and serialized attribute body lengths fit in `u32`.

## Deliberate Refusals and Excluded Areas

Deliberate subset refusals use `NJP1001` (unimplemented statement keywords `throw`, `try`, `synchronized`, `assert`; constructors, instance initializers `{}`, nested `class`/`interface`/`enum`/`record`, generic member declarations, qualified or parameterized member types, `throws` clauses, varargs `...`, C-style array brackets on fields/parameters/methods; unnamed local variable declarations `int _ = ...;`; enhanced `for`; `switch` arrow rules `->`, comma-separated `case` constants, `case null` / `case null, default`, and Java 25 `switch` type/record/guarded pattern labels; expression-position `switch (...)`; and `@`; standalone `?`, `:`, `->`, `::`, and `...` return `NJP0001`) and `NJS1001` (instance fields and instance methods, `transient`/`volatile`/`synchronized`/`strictfp`/`native` members, unsupported reference/array types and `public class String` shadowing `String[]`, `args.length` reads, valid 0/1-arg non-checked-exception `Object`/array calls on `String[]`, non-`final` `args = args;` self-assignment, passing `args` to `main(args)` or `System.out.println(args)`, `String` and exhaustive `default`-only `String[]` `switch` selectors, `String` concatenation, matching reference `==`/`!=`, reference or mixed boolean/numeric `?:` arms, external qualified field reads/writes, 0-arg `System.out.println()`, and external method calls); `NJC1001` is currently unused (reserved for unsupported backend shapes). Permanent JVMS hard limits return `NJC0001`, and other out-of-subset inputs fail closed with a deterministic `NJL0001`, `NJP0001`, or `NJS0001`.

Java 25 language features beyond the surface above are not yet implemented and are planned in [Roadmap](ROADMAP.md): enhanced `for`, `String` `switch`, `switch` expressions, exceptions, synchronization, assertions, arrays, objects, instance fields, instance methods, constructors, packages, imports, generics, annotation syntax and bytecode metadata, lambdas, records, enums, interfaces, sealed hierarchies, pattern matching, unnamed `_`, modules, and finalized Java 25 JEPs.

Permanently excluded from scope: JSR 269 annotation processing (`javax.annotation.processing`, `-processor`) and `--enable-preview` preview features.
