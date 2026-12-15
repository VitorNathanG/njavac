# Language Support

`njavac` supports a deliberately small Java 25 subset. A program is within contract only when it is valid Java accepted by the Docker-pinned reference `javac` under the same filename, options, and environment, and satisfies every structural, statement, expression, literal, and size limit below. See [Manifesto and Architecture](MANIFESTO.md) for the compatibility contract.

Acceptance by `njavac` alone does not establish support. Known overly broad acceptances outside contract include a public class whose name differs from the source basename, shadowed `String` or `System` names that do not denote `java.lang.String` or `java.lang.System`, and malformed literal details rejected by the reference compiler.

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
- `njavac` emits the implicit no-argument constructor, `SourceFile`, `LineNumberTable`, and `StackMapTable` for methods with reachable branch targets.

## Local Declarations and Definite Assignment

All eight primitive types are supported as locals: `boolean`, `byte`, `short`, `char`, `int`, `long`, `float`, and `double`. `long` and `double` occupy two local slots and two operand-stack words; all other primitives occupy one. Wide local loads and stores use the JVM `wide` prefix above one-byte slot indices.

- Declarations use a single declarator (`type name;` or `type name = expr;`) directly inside the `main` method body. Braced declarations inside `if` or `else` arms are refused with `NJS1001`; unbraced declarations in branch arms are syntax errors (`NJP0001`).
- Standalone nested blocks, multiple declarators, `final`, `var`, arrays, reference locals, and local types are not supported.
- Local reads require definite assignment following JLS rules across `if`/`else` joins and constant or short-circuit conditions. Reads in unreachable arms or dead `&&`/`||` operands remain subject to name resolution and type checking.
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
- Characters and strings: simple escapes (`\t`, `\n`, `\r`, `\"`, `\'`, `\\`, `\b`, `\f`, `\s`), octal escapes (`\0`..`\377`), and limited BMP non-surrogate `\uXXXX` escapes inside literal bodies that do not alter surrounding delimiters or line structure. There is no pre-lex Unicode translation pass, direct non-ASCII source text is unsupported, and surrogate escapes in strings are outside support.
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

Constant primitive subtrees fold with wrapping integer arithmetic, IEEE-754 floating arithmetic, Java shift masking, comparisons, casts, and boolean logic. Integral `/` and `%` by zero are not folded so runtime evaluation raises `ArithmeticException`. Known defect: constant `long >>> long` is currently not folded as a constant expression (tracked in [Roadmap](ROADMAP.md)).

## Printing

`System.out.println` must use that exact unqualified dotted target (textual check without shadowing detection) with one argument, resolving to:

- `(I)V` for `int`, `byte`, `short`
- `(J)V`, `(F)V`, `(D)V` for `long`, `float`, `double`
- `(C)V`, `(Z)V` for `char`, `boolean`
- `(Ljava/lang/String;)V` for a string literal only

## Conditions and Boolean Materialization

Comparisons, `!`, `&&`, and `||` work directly as `if` conditions and can be materialized into a `boolean` local when evaluation starts with an empty operand stack. Materializing a branch-valued boolean while another value is live on the operand stack (for example `System.out.println(a < b)` or `b & (a < b)`) is currently refused with `NJC1001`; enabling live-stack boolean materialization is scheduled in the cleanup queue in [Roadmap](ROADMAP.md). Constant-folded and plain local/literal booleans remain printable.

## Comments, Line Numbers, and Size Limits

Space, tab, `LF`, `CR`, `CRLF`, `//` comments, and non-nesting `/* ... */` comments are supported. Line numbers use a 1-based `u16` counter (at most 65,534 line terminators). Each method bytecode array (`code_length`) and each modified-UTF-8 constant-pool entry must fit in 65,535 bytes, and the constant pool holds at most 65,534 usable slots. Crossing these limits currently panics or wraps rather than returning a structured diagnostic.

## Deliberate Refusals and Excluded Areas

Deliberate subset refusals use `NJP1001` (unsupported statements and punctuators `?`, `:`, `@`), `NJS1001` (unsupported class shape, `String[]` reads, `String` concatenation or equality, call targets/arity/arguments, braced branch-local declarations, and local-slot overflow), and `NJC1001` (live-stack boolean materialization). Other out-of-subset inputs may fail earlier with `NJL0001`, `NJP0001`, or `NJS0001`.

Everything beyond the surface above is currently unsupported: loops, `switch`, `?:`, exceptions, `return`, synchronization, assertions, arrays, objects, fields, general methods, constructors, packages, imports, generics, annotations, lambdas, records, enums, interfaces, modules, and preview features.
