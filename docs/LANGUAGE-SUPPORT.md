# Language Support

This document specifies the currently implemented Java 25 subset of `njavac` on the path to a complete Java 25 compiler (excluding JSR 269 annotation processing and `--enable-preview` preview features). A program is within contract when it is valid Java 25 under JLS 25, satisfies every structural, statement, expression, literal, and size limit below, and is accepted by the Docker-pinned reference `javac` except for confirmed reference `javac` bugs and JLS-first divergences recorded in [Known `javac` Bugs](JAVAC-BUGS.md). See [Manifesto and Architecture](MANIFESTO.md) for the compatibility contract.

Acceptance by `njavac` alone does not establish support. Known overly broad acceptances outside contract include a public class whose name differs from the source basename, shadowed `String` or `System` names that do not denote `java.lang.String` or `java.lang.System`, unimplemented Java reserved keywords (such as `final`, `new`, `while`, `return`, `const`, `goto`, and `_`) and `null` lexed as identifiers outside statement-start checks, raw non-ASCII bytes and surrogate `\uD800`..`\uDFFF` escapes in string literals silently corrupted instead of refused, and malformed literal details rejected by JLS 25 and the reference compiler.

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
- The sole method must be `public static void main(String[] name)`. The parameter name is arbitrary and may not be read or assigned; `String` must be spelled unqualified and denote `java.lang.String`.
- `njavac` emits the implicit no-argument constructor, `SourceFile`, `LineNumberTable` (for methods with at least one emitted instruction on source lines `1..=65,535`), and `StackMapTable` for methods with reachable branch targets.

## Local Declarations and Definite Assignment

All eight primitive types are supported as locals: `boolean`, `byte`, `short`, `char`, `int`, `long`, `float`, and `double`. `long` and `double` occupy two local slots and two operand-stack words; all other primitives occupy one. Wide local loads and stores use the JVM `wide` prefix above one-byte slot indices.

- Declarations use a single declarator (`type name;` or `type name = expr;`) directly inside the `main` method body. Braced declarations inside `if` or `else` arms are refused with `NJS1001`; unbraced declarations in branch arms are syntax errors (`NJP0001`).
- Standalone nested blocks, multiple declarators, `final`, `var`, arrays, reference locals, and local types are not supported.
- Local reads require definite assignment following JLS 25 rules across `if`/`else` joins and constant or short-circuit conditions: non-constant `(boolean)` casts collapse when-true/when-false definite assignment per JLS 25 §16.1.7, while constant boolean casts fold per JLS 25 §15.29. Reads in unreachable arms or dead `&&`/`||` operands remain subject to name resolution and type checking.
- Identifiers are ASCII letters, `_`, `$`, and ASCII digits after the first character.

## Statements

Supported statements in the method body and branch arms:

- Primitive local declarations (method body top level only).
- Plain assignment (`name = expr;`) and compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`, `>>>=`).
- Prefix and postfix `++` and `--` in statement position only.
- `System.out.println(expr);` with exactly one argument.
- `if`, `else if`, and `else`, nested or unnested, with braced arms or a single supported non-declaration statement.

Assignment and increment/decrement are statements only, not value-producing expressions. Statements starting with `while`, `for`, `do`, `switch`, `return`, `throw`, `try`, `synchronized`, `assert`, `break`, or `continue` are refused with `NJP1001`.

## Literals and Text Limits

- Integers: decimal, hexadecimal (`0x`/`0X`), octal (leading `0`), and binary (`0b`/`0B`) with valid underscores, optional `L`/`l`, and unsigned negative bit patterns (such as `0xFFFFFFFF`). Unary `-` combines with literals for signed minimum values; unary `+` is unsupported.
- Floating point: decimal literals with optional `.`, exponent (`e`/`E` with optional sign), `f`/`F`/`d`/`D` suffix (default `double`), and valid underscores. Hexadecimal floating literals are unsupported. Special IEEE-754 values (`NaN`, infinities, `-0.0`, `+0.0`) are reachable through folding; `NaN` values are canonicalized in the constant pool while `-0.0` remains distinct from `+0.0`.
- Booleans: `true` and `false`. `null`, class literals, and text blocks are unsupported.
- Characters and strings: simple escapes (`\t`, `\n`, `\r`, `\"`, `\'`, `\\`, `\b`, `\f`, `\s`), octal escapes (`\0`..`\377`), and limited BMP non-surrogate `\uXXXX` escapes inside literal bodies that do not alter surrounding delimiters or line structure. There is no pre-lex Unicode translation pass, direct non-ASCII source text is unsupported, and surrogate escapes in strings are outside support (known defect: raw non-ASCII bytes and surrogate `\uD800`..`\uDFFF` escapes inside string literals are currently accepted and silently corrupted into Latin-1 mojibake or `U+FFFD` rather than returning a diagnostic; tracked in [Roadmap](ROADMAP.md)).
- Strings are supported only as literals (optionally parenthesized) passed directly to `System.out.println`, encoded in JVM modified UTF-8.

## Expressions and Constant Folding

Parentheses and primitive casts `(primitiveType) expr` are supported (`boolean` casts only from `boolean`). Supported operators from lowest to highest precedence (all binary levels left-associative):

| Family | Operators | Operand rules |
| --- | --- | --- |
| Short-circuit OR | `||` | `boolean` only |
| Short-circuit AND | `&&` | `boolean` only |
| Bitwise / logical OR | `|` | both integral or both `boolean` |
| Bitwise / logical XOR | `^` | both integral or both `boolean` |
| Bitwise / logical AND | `&` | both integral or both `boolean` |
| Equality | `==`, `!=` | both numeric or both `boolean`; no references |
| Relational | `<`, `<=`, `>`, `>=` | numeric only |
| Shift | `<<`, `>>`, `>>>` | integral only; result follows unary promotion of left operand |
| Additive | `+`, `-` | numeric only (no string concatenation) |
| Multiplicative | `*`, `/`, `%` | numeric only |
| Unary | `-`, `~`, `!` | numeric, integral, and `boolean` respectively |

Java binary numeric promotion applies across `int`, `long`, `float`, and `double` (`byte`, `short`, `char` promote to `int`). Shift distances consume `int` (narrowing runtime `long` distances). Assignment supports widening and Java constant-expression narrowing into `byte`, `short`, and `char`. Compound assignment narrows the promoted result back to the target type.

Constant primitive subtrees fold with wrapping integer arithmetic, IEEE-754 floating arithmetic (including floating-point `/ 0.0` and `% 0.0` yielding infinities and `NaN`), Java shift masking (including `long >>> long`), comparisons, casts, and boolean logic per JLS 25 §15.29. Evaluated integral `/` and `%` by zero do not fold and raise `ArithmeticException` at runtime. Short-circuit expressions whose unevaluated arm contains a parenthesized abrupt subexpression (such as `true || (1 / 0 == 0)`) or a runtime operand (such as `true || r`) are not JLS 25 §15.29 constant expressions, while still short-circuiting without throwing at runtime and preserving JLS 25 §16.1.2/§16.1.3 definite-assignment flow when uncast. Short-circuit expressions whose unevaluated arm uses only permitted JLS 25 §15.29 constructs without parenthesizing an abrupt subexpression (such as `true || 1 / 0 == 0` or `false && 1L % 0L == 0L`) fold as JLS 25 §15.29 constant expressions.

## Printing

`System.out.println` must use that exact unqualified dotted target (textual check without shadowing detection) with one argument, resolving to:

- `(I)V` for `int`, `byte`, `short`
- `(J)V`, `(F)V`, `(D)V` for `long`, `float`, `double`
- `(C)V`, `(Z)V` for `char`, `boolean`
- `(Ljava/lang/String;)V` for a string literal only

## Conditions and Boolean Materialization

Comparisons, `!`, `&&`, and `||` work directly as `if` conditions and materialize into `boolean` values both on an empty operand stack (such as local assignments) and over a live operand stack (such as `System.out.println(a < b)` or `b & (a < b)`).

## Comments, Line Numbers, and Size Limits

Space, tab, `LF`, `CR`, `CRLF`, `//` comments, and non-nesting `/* ... */` comments are supported. Source files may exceed 65,535 lines (`u32` line tracking with saturating increment): `LineNumberTable` entries are emitted for lines `1..=65,535`, entries above 65,535 are omitted, and the `LineNumberTable` attribute is omitted when empty. Permanent JVMS 25 class-file and codegen limits are enforced with structured `NJC0001` diagnostics: local slots (`max_locals`), operand-stack depth (`max_stack`), method bytecode length (`code_length`), Modified UTF-8 constant-pool payloads (accepting exact 65,535-byte ASCII constant string literals per JVMS 25 §4.4.7), and table counts are capped at 65,535; the constant pool holds at most 65,534 usable slots (`constant_pool_count <= 65,535`, max 2-slot entry at index 65,533); and serialized attribute body lengths fit in `u32`.

## Deliberate Refusals and Excluded Areas

Deliberate subset refusals use `NJP1001` (unsupported statements and punctuators `?`, `:`, `@`) and `NJS1001` (unsupported class shape, `String[]` reads, `String` concatenation or equality, call targets/arity/arguments, and braced branch-local declarations); `NJC1001` is currently unused (reserved for unsupported backend shapes). Permanent JVMS hard limits return `NJC0001`, and other out-of-subset inputs may fail earlier with `NJL0001`, `NJP0001`, or `NJS0001`.

Java 25 language features beyond the surface above are not yet implemented and are planned in [Roadmap](ROADMAP.md): blocks, loops, `switch`, `?:`, exceptions, `return`, synchronization, assertions, arrays, objects, fields, general methods, constructors, packages, imports, generics, annotation syntax and bytecode metadata, lambdas, records, enums, interfaces, sealed hierarchies, pattern matching, modules, and finalized Java 25 JEPs.

Permanently excluded from scope: JSR 269 annotation processing (`javax.annotation.processing`, `-processor`) and `--enable-preview` preview features.
