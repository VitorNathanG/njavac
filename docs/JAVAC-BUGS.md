# Known `javac` Bugs and JLS-First Divergences

JLS 25 and JVMS 25 are normative for `njavac`. The Docker-pinned GraalVM CE `25.0.2` (`javac 25.0.2`, build `25.0.2+10-jvmci-b01`) compiler and JVM serve as the differential oracle, except where a confirmed reference `javac` bug violates JLS 25 or JVMS 25.

Every entry in the first two sections below includes a minimal reproducer verified against the pinned Docker image. Differential test suites must consult this catalog instead of replicating `javac` bugs or failing on documented JLS-compliant behavior.

The first section lists confirmed `javac 25.0.2` violations of JLS 25, JVMS 25, or JDK linkage and serialization contracts, including unconditional internal compiler contradictions even where exact target polarity awaits direct confirmation against the published specification text. The second section lists literal-specification and provisional divergences, separated because they rest on a likely JLS drafting asymmetry, an unconfirmed OpenJDK JBS closure resolution, or a published specification clause needing direct verification. The third section summarizes paired JDK `25.0.2` reflection, runtime, CLI, and specification-gap divergences so compiler-legality rules are not conflated with library or wording issues. Entries without a confirmed OpenJDK JBS identifier state "None confirmed".

## Confirmed `javac 25.0.2` Bugs

### Lexical Translation, Identifiers, Keywords, and Constant Strings

#### Non-ASCII BMP Digits Accepted in `\uXXXX` Unicode Escapes (JLS 25 §3.3)

- OpenJDK JBS: `JDK-8394557` (reported fixed in JDK 28).
- Specification rule: JLS 25 §3.3 restricts `HexDigit` in `\uXXXX` escapes to ASCII `0`..`9`, `a`..`f`, and `A`..`F`.
- Minimal reproducer (`NonAsciiHex.java`, using UTF-8 fullwidth digits U+FF10, U+FF14, U+FF11):

```java
public class NonAsciiHex {
    public static void main(String[] args) {
        String s = "\u００４１";
        System.out.println(s + " len=" + s.length() + " hex=" + Integer.toHexString(s.charAt(0)));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and `java -Xverify:all NonAsciiHex` prints `A len=1 hex=41` (non-ASCII BMP digits are accepted in strings, identifiers, and comments across all 372 non-ASCII BMP characters with `Character.digit(ch, 16) >= 0`; supplementary digits are rejected).
- Required `njavac` behavior: reject non-ASCII digits in `\uXXXX` escapes with `NJL0001`.
- Current `njavac` status: implemented in `crates/njavac-compiler/src/lexer.rs` across full JLS 25 §3.3 pre-lex Unicode escape translation (rejecting non-ASCII hex digits everywhere in the source file with `NJL0001`), verified by compiler unit and negative tests.

#### High-Surrogate Unicode Escape Drops Following Raw Backslash From Parity Tracking (JLS 25 §3.3, §3.10.5, §3.10.6)

- OpenJDK JBS: `JDK-8394548` (reported fixed in JDK 28).
- Specification rule: JLS 25 §3.3 lets a backslash begin a Unicode escape only right after another escape or after an even number of contiguous backslashes in the result, which include those from escapes, so `\\uXXXX` represents literal characters rather than a Unicode escape.
- Minimal reproducer (`SurrBsStr.java`):

```java
public class SurrBsStr {
    public static void main(String[] args) {
        String s = "\uD800\\u006e";
        System.out.println("len=" + s.length() + " c0=" + Integer.toHexString(s.charAt(0)) + " c1=" + Integer.toHexString(s.charAt(1)));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and `java -Xverify:all SurrBsStr` prints `len=2 c0=d800 c1=a` instead of length `7`. The same parity shift corrupts text blocks, falsely rejects `"\uD800\\\u005c\u005c"` (`error: illegal escape character` and `unclosed string literal`) and `"\uD800\\\u006e"` (`error: illegal escape character`), and breaks line comments carrying trailing text such as `// \uD800\\u000a class Bad {` (leaking `class Bad {` onto a new line with `error: reached end of file while parsing`). Controls `"\uD7FF\\u006e"` and `"\uDC00\\u006e"` retain length `7`.
- Required `njavac` behavior: count the backslashes after an escape for a high surrogate like those after any other one (so `SurrBsStr` produces length `7`).
- Current `njavac` status: implemented in `crates/njavac-compiler/src/lexer.rs` across full JLS 25 §3.3 pre-lex Unicode escape translation (a backslash after any escape, also one for a high surrogate, can begin an escape, and a backslash from an escape counts for the later ones), verified by compiler tests and the live `-Xverify:all` `JlsFirstUnicodeSurrogateBackslash` boundary check. Text blocks go through the same pass.

#### BMP Ignorable Characters Accepted Inside and After Keywords, Literals, `var`, `_`, and Contextual Keywords While Rejecting `i\u200Bf` (JLS 25 §3.8, §3.9)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §3.8 applies ignorable-character stripping only when comparing two identifiers, never to keywords, boolean literals, `null`, `var`, `_`, or contextual keywords; `i\u200Bf` is therefore a valid identifier, while `cl\u200Bass` and `_\u200B` are not keywords or `_`. JLS 25 §3.9 further requires contextual keywords to match literal ASCII sequences not immediately preceded or followed by any `JavaLetterOrDigit` (including U+200B and U+00AD).
- Minimal reproducers (`IgnKw.java`, `IgnKwId.java`, and `IgnNonSealed.java`):

```java
cl\u200Bass IgnKw {
    i\u200Bnt m() {
        i\u200Bf (tr\u200Bue) {
            i\u200Bnt _\u200B = 1;
            i\u200Bnt _\u200B = 2;
            return 42;
        }
        return 0;
    }
    public static void main(String[] args) {
        System.out.println("IgnKw=" + new IgnKw().m());
    }
}
```

```java
class IgnKwId {
    int i\u200Bf = 1;
}
```

```java
sealed class IgnNonSealed permits IgnNonSealedSub {}
non\u200b-sealed class IgnNonSealedSub extends IgnNonSealed {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `IgnKw.java` compiles with exit `0` and prints `IgnKw=42`; `IgnKwId.java` fails with `error: <identifier> expected` (rejecting the valid identifier `i\u200Bf`); `IgnNonSealed.java` compiles with exit `0` and emits a non-`final`, non-`sealed` subclass (also reproduced with `non-seal\u200bed`, `non-sealed\u200b`, `nu\u0000ll`, `v\u200Bar`, and `wh\u200ben`, where the contextual-keyword cases represent a lower-impact literal §3.9 divergence alongside the unambiguous `IgnKw`/`IgnKwId` defect).
- Required `njavac` behavior: classify keywords, literals, `_`, and contextual keywords before ignorable-character normalization (reject `IgnKw.java` and `IgnNonSealed.java`; accept `IgnKwId.java`).
- Current `njavac` status: implemented for reserved words, `true`, `false`, `null`, `_`, and the contextual keywords that the parser knows (`module`, `non-sealed`, `permits`, `record`, `sealed`, `var`, `when`, and `yield`), verified by compiler tests and by `IgnKw.java`, `IgnKwId.java`, and `IgnContextual` in `corpus/divergences`. In the last one, types named `v\u200Bar` and `rec\u200Bord` and the unqualified call `yi\u200Beld()` compile, which `javac` refuses, and `var.X` names a class of the package `var`, not a member of the class `v\u200Bar` (§6.5.2). The entries in [Roadmap](ROADMAP.md) on modules add the other contextual keywords with their syntax.

#### Off-by-One Rejection of 65,535-Byte ASCII Constant Strings, Concatenations, and Text Blocks (JVMS 25 §4.4.7, JLS 25 §3.10.5, §3.10.6, §15.29)

- OpenJDK JBS: None confirmed.
- Specification rule: JVMS 25 §4.4.7 defines `CONSTANT_Utf8_info` `u2 length` as the byte count in `bytes`, permitting up to 65,535 Modified UTF-8 bytes; JLS 25 §3.10.5, §3.10.6, and §15.29 impose no 65,534-character limit.
- Minimal reproducers (`AsciiLit65535.java` and `Ascii65534Plus1.java`, where `/* REPEAT_A_65535 */` denotes 65,535 ASCII `a` characters and `/* REPEAT_A_65534 */` denotes 65,534):

```java
public class AsciiLit65535 {
    static final String S = "/* REPEAT_A_65535 */";
}
```

```java
public class Ascii65534Plus1 {
    static final String A = "/* REPEAT_A_65534 */";
    static final String S = A + "b";
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: both fail with `error: constant string too long` (exit `1`), as does a 65,535-`a` text block. Controls with 65,534 ASCII `a` characters and 65,535-byte multi-byte Modified UTF-8 strings (21,845 U+4E00 chars or 32,767 `\u0000` plus `"a"`) compile, emit `CONSTANT_Utf8_info` with `length = 65535`, and run cleanly; 65,536-byte Modified UTF-8 fails with `error: UTF8 representation for string ... is too long for the constant pool`.
- Required `njavac` behavior: enforce the exact 65,535 Modified UTF-8 byte boundary (accept 65,535-byte ASCII constant strings, concatenations, and text blocks; reject 65,536 bytes or more).
- Current `njavac` status: 65,535-byte ASCII constant string literals, constant string concatenations, and `static final String` `ConstantValue` fields are implemented and verified in `njavac` (accepting 65,535 Modified UTF-8 bytes and rejecting 65,536+ bytes with `NJC0001`, verified by classfile/compiler unit tests and live `-Xverify:all` boundary checks `AsciiString65535`, `AsciiConstantValue65535`, and `AsciiConcat65535`). A text block has the same limit, because it is a string literal after the lexer.

#### `==` After Type Arguments Refused (JLS 25 §3.2, §3.5, §15.20.2, §15.21)

- OpenJDK JBS: None confirmed.
- Specification rule: a `>` that is part of a type "is always reduced to the numerical comparison operator >" (JLS 25 §3.5), and §3.2 names §3.5 as an exception from the longest translation, although it speaks of "adjacent `>` characters". After `List<?>` the characters `==` are left, which are an operator of their own.
- Minimal reproducer (`InstanceofBeforeEquals.java`):

```java
import java.util.ArrayList;
import java.util.List;

public class InstanceofBeforeEquals {
    public static void main(String[] args) {
        Object value = new ArrayList<String>();
        System.out.println(value instanceof List<?>==true);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `illegal start of expression`. The same happens with `==` right after `>>` and `>>>`. A space before `==` avoids it.
- Required `njavac` behavior: accept the program, which prints `true`.
- Current `njavac` status: implemented, verified by compiler tests and by `InstanceofBeforeEquals` in `corpus/divergences/`.

#### `instanceof` Accepted as the Left Operand of `+` (JLS 25 §15.18, §15.20)

- OpenJDK JBS: None confirmed.
- Specification rule: the left operand of `+` is an *AdditiveExpression* (JLS 25 §15.18), and an `instanceof` expression is a *RelationalExpression* (§15.20), which needs parentheses there.
- Minimal reproducer (`InstanceofBeforePlus.java`):

```java
public class InstanceofBeforePlus {
    public static void main(String[] args) {
        Object value = "text";
        System.out.println(value instanceof String + "s");
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `trues`.
- Required `njavac` behavior: refuse the program with `NJP0001`.
- Current `njavac` status: follows `javac` (see [Known Issues](KNOWN-ISSUES.md#operators-after-instanceof)).

### Constant Expressions and Conversions

#### Constant Expression Folding for `long >>> long` (JLS 25 §15.29, §15.19)

- OpenJDK JBS: `JDK-8397726`.
- Specification rule: JLS 25 §15.29 includes shift operators (`<<`, `>>`, `>>>`) on primitive integral operands as compile-time constant expressions. Under JLS 25 §15.19, `1L >>> 1L` is a constant expression of value `0L`, so `(int)(1L >>> 1L)` is a constant `int` `0` eligible for JLS 25 §5.2 implicit narrowing to `byte`, `short`, or `char`.
- Minimal reproducer (`LongUshrConst.java`):

```java
public class LongUshrConst {
    public static void main(String[] args) {
        byte b = (int)(1L >>> 1L);
        System.out.println(b);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` rejects with `error: incompatible types: possible lossy conversion from int to byte` across implicit narrowing and rejects `long >>> long` in every other JLS 15.29 consumer (`switch` case labels `constant expression required`, annotation element `element value must be a constant expression`, definite assignment, `while ((1L >>> 1L) == 0L) {} System.out.println(1);` compiling and hanging at runtime instead of failing with `unreachable statement`, and omitted `ConstantValue` emitted in `<clinit>` via `lushr`). Across all 75 shift combinations of `byte`, `short`, `char`, `int`, and `long` with `<<`, `>>`, and `>>>`, only `long >>> long` fails.
- Required `njavac` behavior: fold `long >>> long` as a JLS 25 §15.29 constant expression and accept `LongUshrConst.java`.
- Current `njavac` status: implemented in `njavac` for all currently supported JLS 25 §15.29 consumers (implicit constant narrowing, definite assignment, `final` constant locals, `static final` `ConstantValue` fields, constant `String` `+`, ternary `?:`, `while`/`for`/`do` reachability and conditions, integral and `String` `switch` `case` labels, and constant expression folding), verified by compiler unit tests and live `-Xverify:all` boundary checks (`JlsFirstStaticConstantValue` and `JlsFirstSwitchAndLoopFolding`); remaining unimplemented JLS 25 §15.29 consumers (annotations) inherit `sema/constants.rs` folding when their roadmap rung lands.

#### Narrowing Reference Conversion Plus Unboxing Rejected on Captured, Parameterized, and Type-Variable `Comparable` (JLS 25 §5.5, §5.1.6.1, §4.5.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §5.5 permits a casting conversion from reference type to primitive type via a narrowing reference conversion (§5.1.6) followed by an unboxing conversion (§5.1.8). `Integer` implements `Comparable<Integer>`, whose type argument `Integer` is not provably distinct (§4.5.1) from the type argument of `Comparable<?>`, `Comparable<? extends Integer>`, `Comparable<? super Integer>`, or `Comparable<T>` (with `<T extends Comparable<T>>`).
- Minimal reproducer (`CapUnbox.java`):

```java
class CapUnbox {
    static int failWild(Comparable<?> c) { return (int) c; }
    static Integer okWildWrap(Comparable<?> c) { return (Integer) c; }
    static int okWildDouble(Comparable<?> c) { return (int) (Integer) c; }
    static int okRaw(Comparable c) { return (int) c; }
    static <T extends Comparable<?>> int okTypeVar(T t) { return (int) t; }
    static int okInter(Object o) { return (int) (java.io.Serializable & Comparable<?>) o; }
    static int failCastWild(Object o) { return (int) (Comparable<?>) o; }
    static int failExtInt(Comparable<? extends Integer> c) { return (int) c; }
    static int failSupInt(Comparable<? super Integer> c) { return (int) c; }
    static <T extends Comparable<T>> int failSelfBound(T t) { return (int) t; }
    static <T extends Number & Comparable<T>> int failInterSelf(T t) { return (int) t; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1`, rejecting all six `fail`-prefixed methods with `error: incompatible types: ... cannot be converted to int`, while accepting `okWildWrap`, `okWildDouble`, `okRaw`, `okTypeVar`, and `okInter` with zero unchecked warnings (same failure across all 8 primitive types on `Comparable<?>`).
- Required `njavac` behavior: allow narrowing reference conversion followed by unboxing whenever the source reference type has a narrowing reference conversion (§5.1.6.1) to the primitive's wrapper class (JLS 25 §5.5 restricts the `null` type separately to casts to reference types, keeping `(int) null` and `(boolean) null` as compile-time errors, while separately allowing unboxing (§5.1.8) optionally preceded by a widening reference conversion (§5.1.5) for wrapper-bounded type variables or intersections and optionally followed by a widening primitive conversion (§5.1.2), such as `(long) integerObj` or `(long) t` where `t` has type `T` with `<T extends Integer>`).
- Current `njavac` status: implemented for values of all these types, also of a type variable of a capture. Provably distinct type arguments are refused.

#### Lower Bounds and Nested Type Arguments Compared for Provably Distinct Types (JLS 25 §4.5.1, §5.1.6.1, §15.21.3, §15.26.2)

- OpenJDK JBS: None confirmed.
- Specification rule: if a type argument is a type variable or a wildcard, two type arguments are provably distinct only if neither erased type `|S|` nor `|T|` is a subtype of the other, where a type variable or wildcard stands for its upper bound (JLS 25 §4.5.1). The rule names neither lower bounds nor nested type arguments. The upper bound of `? super Number` is `Object`, so `Comparable<? super Number>` and `Comparable<Integer>` are not provably distinct.
- Minimal reproducer (`CastBesideLowerBound.java`):

```java
import java.util.List;

public class CastBesideLowerBound {
    interface Box<T> { }
    static class TextLists implements Box<List<String>> { }

    public static void main(String[] args) {
        Comparable<? super Number> number = (Comparable) 5;
        System.out.println((Integer) number);
        Box<? extends List<Integer>> lists = (Box) new TextLists();
        System.out.println((TextLists) lists != null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: incompatible types` for both casts. It also refuses `==` of a `Box<? super Integer>` and a `Box<String>`, and of a `Box<List<String>>` and a `Box<? extends List<Integer>>` (§15.21.3), and `+=` with a `String` to a field of the type `Comparable<? super Integer>` (§15.26.2), observed with library classes.
- Required `njavac` behavior: accept both casts, which print `5` and `true`, the comparisons, and the `+=`. Both casts can succeed only for an object that unchecked code has put there, because an `Integer` is a `Comparable<Integer>` and a `TextLists` a `Box<List<String>>`. The specification still gives no error.
- Current `njavac` status: implemented for values of library types, verified by compiler tests and by `CastBesideLowerBound`, `ComparisonBesideLowerBound` and `ConcatenationBesideLowerBound` in `corpus/divergences/`, which also verify that `javac` refuses the first cast, the comparison with the `Box<? super Integer>`, and the `+=`.

#### Provably Distinct Type Arguments Accepted in Casts and Comparisons (JLS 25 §4.5, §4.5.1, §4.8, §5.1.6.1, §15.21.3)

- OpenJDK JBS: None confirmed.
- Specification rule: a narrowing reference conversion needs that no parameterized supertypes of both types with the same erasure are provably distinct (JLS 25 §5.1.6.1). Two type arguments that are neither a type variable nor a wildcard are provably distinct if they are not the same type (§4.5.1). The supertypes of a `Foo<?>` are those of its capture (§4.10.2).
- Minimal reproducer (`CastToNestedArgument.java`):

```java
import java.util.List;

public class CastToNestedArgument {
    interface Bar<T> { }
    interface Foo<T> extends Bar<List<T>> { }
    static class TextFoo implements Foo<String> { }

    public static void main(String[] args) {
        Foo<?> foo = new TextFoo();
        System.out.println((TextFoo) foo != null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `true`. The supertypes `Bar<List<X>>`, where `X` is the captured type variable, and `Bar<List<String>>` are provably distinct, because neither `List<X>` nor `List<String>` is a type variable or wildcard.
- `instanceof` with these types is accepted, too, and so is a cast of a `Range<?>` to `IntRange` with `class Range<T> implements Comparable<Range<T>>` and `class IntRange extends Range<Integer>`. Other accepted casts with provably distinct type arguments, observed with library classes: the cast of a `Box<String>` to the raw type of `interface G<X> extends IntBox` with `interface IntBox extends Box<Integer>`, which keeps the type arguments of the supertypes of `IntBox` (§4.8), the cast of a `Comparable<B>` of a `Two<String, ?>` with `class Two<A, B extends A>` to `Integer`, where the bound of `B` is `String`, and the cast of the `Box<A>` of a `Hold<?>` with `class Hold<A extends Number & Comparable<A>>` to a class below `Box<Runnable>` or `Box<String>`. Without a library, `javac` accepts the cast of a `Stream<?>` to `Stream<String>`, whose supertypes `BaseStream<X, Stream<X>>` and `BaseStream<String, Stream<String>>` are distinct (`CastOfWildcardStream`), and that of a `List<? extends Number>` to `List<? extends Comparable<String>>`, because neither `Number` nor `Comparable` is a subtype of the other. `==` is also accepted for provably distinct type arguments (§15.21.3), observed with library classes: for the `entrySet()` of two values of the type `Map<?, ?>`, because each call has a capture of its own and the two types `Map.Entry<K, V>` in the sets are not the same, for a `Box<? extends Runnable>` and a `Box<? extends Comparable<String>>`, and for the `Box<A>` of a `Hold<?>` and a `Box<Runnable>` or `Box<String>`. It is accepted without a library for `task.getClass() == text.getClass()` with a `Runnable task` and a `CharSequence text`.
- Required `njavac` behavior: refuse these uses. The casts of a `Foo<?>`, a `Range<?>` and a `Stream<?>` can succeed when they run, and the comparison of two `entrySet()` can be `true`. A variable of the raw type, or a cast through `Object`, avoids the error, and for a comparison a cast of one operand to `Object`.
- Current `njavac` status: implemented for values of library types with `NJS0001`, verified by compiler tests and by `CastToNestedArgument`, `CastOfWildcardStream`, `ComparisonOfCaptures` and `CompareClassesOfInterfaces` in `corpus/divergences/`. `==` and `!=` of a `Foo<?>` and a `TextFoo`, and of a `Stream<?>` and a `Stream<String>`, are errors, too, but both compilers accept them (see [Known Issues](KNOWN-ISSUES.md#conversions-and-comparisons-between-parameterizations-not-refused)).

#### Type Arguments Taken as Distinct Although One Bound Is a Subtype (JLS 25 §4.5.1, §5.1.6.1, §15.21.3)

- OpenJDK JBS: None confirmed.
- Specification rule: a wildcard with the upper bound `S` and a type argument `T` that is neither a type variable nor a wildcard are provably distinct only if neither `|S|` nor `|T|` is a subtype of the other (JLS 25 §4.5.1). `Integer` is a subtype of `Number`, so `Class<? extends Integer>` and `Class<Number>` are not provably distinct, and `==` between them is valid (§15.21.3), although no type is in both.
- Minimal reproducer (`CompareClassWithSuperclass.java`):

```java
public class CompareClassWithSuperclass {
    static boolean isNumber(Integer value) {
        return value.getClass() == Number.class;
    }

    public static void main(String[] args) {
        System.out.println(isNumber(1));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `incomparable types: Class<CAP#1> and Class<Number>`. So it does for `getClass() == Base.class` in a subclass of `Base`, and for two library fields of the types `Comparable<? extends Integer>` and `Comparable<Number>`.
- Required `njavac` behavior: accept the comparison. The program prints `false`.
- Current `njavac` status: implemented (`corpus/divergences/CompareClassWithSuperclass.java`).

#### `instanceof` Compares Only the Last of Several Bounds (JLS 25 §4.4, §4.10.2, §5.5, §15.20.2)

- OpenJDK JBS: None confirmed.
- Specification rule: a type variable is a subtype of each of its bounds (JLS 25 §4.10.2), and `instanceof` permits each cast that widens (§5.5, §15.20.2). "The order of types in a bound is only significant in that the erasure of a type variable is determined by the first type in its bound, and that a class type or type variable may only appear in the first position" (§4.4). So the order cannot decide a test that narrows either.
- Minimal reproducer (`InstanceofFirstBound.java`):

```java
import java.util.List;

public class InstanceofFirstBound {
    static class Job<T extends List<String> & Runnable> {
        T list;
    }

    static boolean isList(Job<?> job) {
        return job.list instanceof List<String>;
    }

    public static void main(String[] args) {
        System.out.println(isList(new Job()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `CAP#1 cannot be safely cast to List<String>`. It accepts the test with the bounds `Runnable & List<String>`. The same holds for `ArrayList<String>`, for `Box<? extends Number>` and the bounds `Box & Runnable` with the raw type of `interface Box<T extends Number>`, and for `List<String>` and a `?:` over `new ArrayList<String>()` and `new LinkedList<String>()`, observed with library classes.
- Required `njavac` behavior: accept the test in each order of the bounds. The program prints `false`, because the field is `null`.
- Current `njavac` status: implemented, verified by compiler tests and by `InstanceofFirstBound` in `corpus/divergences/`. If only two bounds together tell the type arguments, `instanceof` returns `NJS1001`, and so it does for the `?:`, whose type arguments `njavac` does not know.

#### `instanceof` Accepted Although Nothing Tells a Type Argument (JLS 25 §5.1.6.2, §5.5, §15.20.2)

- OpenJDK JBS: None confirmed.
- Specification rule: a narrowing reference conversion that the Java Virtual Machine cannot validate is unchecked (JLS 25 §5.1.6.2), and `instanceof` permits none (§15.20.2). An object of the type `Entry<Integer, String>` can be a `Holder<Integer, Long>`: the two interfaces only have the supertype `Source<Integer>` in common.
- Minimal reproducer (`InstanceofFreeArgument.java`):

```java
public class InstanceofFreeArgument {
    interface Source<T> { }
    interface Entry<A, B> extends Source<A> { }
    interface Holder<A, B> extends Source<A> { B value(); }
    static class Both implements Entry<Integer, String>, Holder<Integer, Long> {
        public Long value() { return 1L; }
    }

    public static void main(String[] args) {
        Entry<Integer, String> entry = new Both();
        if (entry instanceof Holder<Integer, String>) {
            String value = ((Holder<Integer, String>) entry).value();
            System.out.println(value);
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:unchecked` exits `0` without a warning, and the program throws a `ClassCastException` for the assignment to `value`. A cast of `entry` gives no warning either. The same holds if the common interface is raw in both types or has no type parameters, as for a test of a `Plain` against `Tagged<Integer>` with `interface Plain extends Tag` and `interface Tagged<T extends Number> extends Tag`, observed with library classes.
- Required `njavac` behavior: refuse the test with `NJS0001`, also for arrays of these types. The cast is valid, with a warning.
- Current `njavac` status: implemented, verified by compiler tests and by `InstanceofFreeArgument` in `corpus/divergences/`. The warning follows with Diagnostics and warnings in [Roadmap](ROADMAP.md).

#### `instanceof` Refused Although the Class Tells the Type Arguments (JLS 25 §4.5, §5.1.6.2, §5.5, §15.20.2)

- OpenJDK JBS: None confirmed.
- Specification rule: each type of the class that an object of the type of the operand can have is a subtype of the tested type, so the conversion is checked (JLS 25 §5.1.6.2). A `RowOf<T>` that is a `Pair<? extends Object[], ? extends Number>` has a `T` below `Number`. A type whose arguments are not within the bounds of the type parameters is not well-formed (§4.5) and does not count. The tested type is a subtype of the type of the operand, and the type arguments of each other `RowOf` are contained in its own, so the list in §5.1.6.2 agrees.
- Minimal reproducer (`InstanceofArrayOfParameter.java`):

```java
public class InstanceofArrayOfParameter {
    interface Pair<A, B> { }
    static class RowOf<T> implements Pair<T[], T> { }

    static boolean isRow(Pair<? extends Object[], ? extends Number> pair) {
        return pair instanceof RowOf<? extends Number>;
    }

    public static void main(String[] args) {
        System.out.println(isRow(new RowOf<Integer>()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `cannot be safely cast to RowOf<? extends Number>`. The same happens with the two type arguments of `Pair` exchanged, for a `Pair<? extends Integer, ? extends Number>` and `Twin<? extends Integer>` with `class Twin<T> implements Pair<T, T>`, and where a bound names another type parameter: a `Source<Integer>` and `Two<? super Integer, Integer>` with `class Two<A, B extends A> implements Source<B>`, and a `Source<ArrayList<String>>` and `Repo<ArrayList<String>, String>` with `class Repo<E extends List<Q>, Q> implements Source<E>`, observed with library classes.
- Required `njavac` behavior: accept these tests. The program prints `true`.
- Current `njavac` status: implemented for the program, verified by compiler tests and by `InstanceofArrayOfParameter` in `corpus/divergences/`. The test with `Twin` is accepted, too. Those with `Two` and `Repo` return `NJS1001`, and so does that with `Twin` if the type arguments of `Pair` are exchanged (see [Known Issues](KNOWN-ISSUES.md#instanceof-with-type-arguments-not-decided)).

#### Two Type Arguments for One Type Parameter Taken as Distinct (JLS 25 §4.5.1, §5.1.6.1, §5.5)

- OpenJDK JBS: None confirmed.
- Specification rule: a cast exists unless supertypes of both types are provably distinct (JLS 25 §5.1.6.1). `Pair<Integer, ? extends Number>` and `Pair<Integer, Integer>` are not: the first type arguments are the same type, and `Number` is a supertype of `Integer` (§4.5.1).
- Minimal reproducer (`InstanceofRepeatedParameter.java`):

```java
public class InstanceofRepeatedParameter {
    interface Pair<A, B> { }
    static class Twin<T> implements Pair<T, T> { }

    static boolean isTwin(Pair<Integer, ? extends Number> pair) {
        return pair instanceof Twin<Integer>;
    }

    public static void main(String[] args) {
        System.out.println(isTwin(new Twin<Integer>()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `incompatible types`, also for a cast, with the two type arguments exchanged, and with a type variable of a capture in place of the wildcard, observed with library classes.
- Required `njavac` behavior: accept the test and the cast. The program prints `true`.
- Current `njavac` status: implemented, verified by compiler tests and by `InstanceofRepeatedParameter` in `corpus/divergences/`.

#### Cast Below the Bound of a Wildcard Refused (JLS 25 §4.5.1, §5.1.6.1, §5.5)

- OpenJDK JBS: None confirmed.
- Specification rule: a cast exists unless supertypes of both types are provably distinct (JLS 25 §5.1.6.1). `Source<? extends List<String>>` and the supertype `Source<List<String>>` of `Lists<String>` are not, because the bound of the wildcard and the other type argument are the same type (§4.5.1).
- Minimal reproducer (`CastBelowWildcardBound.java`):

```java
import java.util.List;

public class CastBelowWildcardBound {
    interface Source<T> { }
    static class Lists<T> implements Source<List<T>> { }

    static Lists<String> lists(Source<? extends List<String>> source) {
        return (Lists<String>) source;
    }

    public static void main(String[] args) {
        System.out.println(lists(new Lists<String>()) != null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `incompatible types`. The same happens for `instanceof`, for a `Source<? super List<String>>`, and for a `Source<? extends Number[]>` and `Arrays<? extends Number>` with `class Arrays<T> implements Source<T[]>`. It accepts the cast to a class that extends `Source<List<String>>` and does not use its type parameter, or has none. Observed with library classes.
- Required `njavac` behavior: accept the cast. The program prints `true`.
- Current `njavac` status: implemented, verified by compiler tests and by `CastBelowWildcardBound` in `corpus/divergences/`. `instanceof` returns `NJS1001` for the `Source<? super List<String>>`.

#### Cast to a Bound of a Type Variable Refused Beside a `final` Class (JLS 25 §4.10.2, §5.1.5, §5.5, §15.20.2, §15.21.3)

- OpenJDK JBS: None confirmed.
- Specification rule: a type variable is a subtype of each type in its bound (JLS 25 §4.10.2). A widening reference conversion leads from a subtype to its supertype (§5.1.5), and a casting context permits it (§5.5). A cast between the types makes `==` valid (§15.21.3), and one that is not unchecked makes `instanceof` valid (§15.20.2). That the bounds are a `final` class and an interface that this class does not implement changes none of these rules.
- Minimal reproducer (`FinalBound.java`):

```java
public class FinalBound {
    interface Named {}
    static final class Plain {}

    static <T extends Plain & Named> void use(T value, Plain plain) {
        Plain assigned = value;
        System.out.println((Plain) value);
        System.out.println(value instanceof Named);
        System.out.println(value == plain);
    }

    public static void main(String[] args) {
        use(null, null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `incompatible types: T cannot be converted to Plain` for the cast, with the same error for `instanceof` and `Named`, and with `incomparable types` for `==`. Each of the three forms fails for both bounds. It accepts the assignment, and all of them if `Plain` implements `Named`. The same holds for the captured type variable of a value of a class file.
- Required `njavac` behavior: accept the three expressions. The program then prints `null`, `false` and `true`.
- Current `njavac` status: implemented for values of library types, verified by `CastToFinalBound` in `corpus/divergences/`. Type variables of the source follow with Generic declarations in [Roadmap](ROADMAP.md).

#### Sign After a Cast to a Type With Type Arguments Accepted (JLS 25 §15.16)

- OpenJDK JBS: None confirmed.
- Specification rule: the operand of a cast to a reference type is a `UnaryExpressionNotPlusMinus` or a lambda expression, so no `+`, `-`, `++` or `--` can follow the parentheses (JLS 25 §15.16). Only a cast to a primitive type takes each unary expression.
- Minimal reproducer (`SignAfterReferenceCast.java`):

```java
public class SignAfterReferenceCast {
    public static void main(String[] args) {
        Object value = (Comparable<Integer>) -5;
        System.out.println(value);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `-5`. It also accepts `+n` and `++n` as the operand.
- Required `njavac` behavior: reject the expression with `NJP0001`.
- Current `njavac` status: implemented (`corpus/divergences/SignAfterReferenceCast.java`).

#### Cast Accepted From a Sealed Type That Reaches a Class on Two Paths (JLS 25 §5.1.6.1, §5.5, §15.20.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §5.1.6.1 makes a sealed interface disjoint from another interface if all of its permitted direct subclasses and subinterfaces are, and a `final` class disjoint from each interface that it does not implement. `Shape` below is therefore disjoint from `Runnable`, and no narrowing reference conversion exists that `instanceof` or a cast could use.
- Minimal reproducer (`SealedDiamond.java`):

```java
public class SealedDiamond {
    sealed interface Shape permits Round, Flat {}
    sealed interface Round extends Shape permits Disc {}
    sealed interface Flat extends Shape permits Disc {}
    static final class Disc implements Round, Flat {}

    public static void main(String[] args) {
        Shape shape = new Disc();
        System.out.println(shape instanceof Runnable);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and the program prints `false`. Without `Flat`, so that only one path leads to `Disc`, it fails with `error: incompatible types: Shape cannot be converted to Runnable`. Sealed interfaces of `java.lang.classfile`, such as `PseudoInstruction` and `Signature`, have the same form.
- Required `njavac` behavior: reject the conversion with `NJS0001` on any number of paths.
- Current `njavac` status: implemented for sealed library types in `crates/njavac-compiler/src/sema/subtyping.rs`; sealed source types are planned in [Roadmap](ROADMAP.md).

### Names, Imports, Access Control, Qualifying Types, and JPMS

#### Member Class Accepted by Its Binary Name (JLS 25 §6.3, §7.3, §7.5.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §7.3 imports the `public` top-level classes and interfaces of `java.lang`, and §6.3 gives a member class no scope outside its class. `Thread$State` is the binary name of the member `State` of `Thread` (§13.1), not the simple name of a class in scope.
- Minimal reproducer (`BinaryNameOfMember.java`):

```java
class BinaryNameOfMember {
    Thread$State state = Thread.currentThread().getState();
    public static void main(String[] args) {
        System.out.println(new BinaryNameOfMember().state);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all BinaryNameOfMember` prints `RUNNABLE`. It also accepts `A$S` for the member `S` of a class file `p.A` after `import p.*;`.
- Required `njavac` behavior: reject `Thread$State` with `NJS0001` (`cannot find symbol`).
- Current `njavac` status: rejects the program as required.

#### Two Unused Single-Static-Import Declarations for Distinct Types With the Same Simple Name Accepted (JLS 25 §7.5.3)

- OpenJDK JBS: `JDK-8398191`.
- Specification rule: JLS 25 §7.5.3 rejects two single-static-import declarations in the same compilation unit that import distinct classes or interfaces with the same simple name, even when unused.
- Minimal reproducer (`p1/A.java`, `p2/B.java`, `U.java`):

```java
// p1/A.java
package p1;
public class A { public static class Inner {} }
```

```java
// p2/B.java
package p2;
public class B { public static class Inner {} }
```

```java
// U.java
import static p1.A.Inner;
import static p2.B.Inner;
public class U {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` compiles all three files with exit `0` and zero warnings (mixing single-type and single-static imports or referencing `Inner` is rejected).
- Required `njavac` behavior: reject duplicate-simple-name single-static-import declarations referencing distinct types with `NJS0001`.
- Current `njavac` status: rejects the imports as required (`corpus/divergences/StaticImportsOfClasses`).

#### Type Import on Demand Omits Inherited Member Classes (JLS 25 §7.5.2, §8.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §7.5.2 imports all accessible classes and interfaces of the named class as needed, and the members of a class include those it inherits (§8.2). §7.5.2 also says that a static import on demand of the same class has the effect "as if the static member classes and interfaces of that class or interface (§8.5, §9.5) are imported only once", and the static form gives inherited ones.
- Minimal reproducer (`InheritedOnDemand.java`):

```java
import java.util.HashMap.*;
class InheritedOnDemand {
    public static void main(String[] args) {
        SimpleEntry entry = null;
        System.out.println(entry);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `cannot find symbol` for `SimpleEntry`, which `HashMap` inherits from `AbstractMap`. With `import static java.util.HashMap.*;` it exits `0`.
- Required `njavac` behavior: accept the program and print `null`. A name that an inherited member class and another import on demand give is ambiguous where it is used (`NJS0001`), such as `Double` with `import java.awt.Point.*;`.
- Current `njavac` status: implemented, except for an inner class that the named class inherits with type arguments for the class around it. Its type is an [open reading](#paired-jdk-2502-runtime-reflection-cli-and-spec-gap-divergences), and `njavac` returns `NJS1001`.

#### Inner Class Takes Type Arguments From a Superclass That Does Not Pass It On (JLS 25 §4.8, §8.2, §8.5)

- OpenJDK JBS: None confirmed.
- Specification rule: under JLS 25 §8.5 a class inherits only the member classes of its superclass that are accessible to its code. A class of another package does not inherit one with package access, and neither do its subclasses. The name `In` then comes from the import of `p.Outer.In`, and is the raw type (§4.8), because it is no inherited member of the class that uses it.
- Minimal reproducer (`p/Outer.java`, `q/D.java`, `p/ImportedInner.java`):

```java
// p/Outer.java
package p;
public class Outer<T> {
    class In {}
    static Outer<Integer>.In in() { return new Outer<Integer>().new In(); }
}
```

```java
// q/D.java
package q;
public class D extends p.Outer<String> {}
```

```java
// p/ImportedInner.java
package p;
import p.Outer.In;
public class ImportedInner extends q.D {
    static String t(In x) { return "raw"; }
    static String t(Object x) { return "typed"; }
    public static void main(String[] args) {
        System.out.println(t(Outer.in()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and the program prints `typed`, because `In` is taken as `Outer<String>.In`. Without `extends q.D` it prints `raw`.
- Required `njavac` behavior: `In` is the raw type, so the program prints `raw`.
- Same cause for a `private` inner class, which no subclass inherits (§8.2), observed in the same way. In `Sub` the name `Base` comes from the class around it, so it means `PrivateInner<T>.Base`, which is `PrivateInner<Integer>.Base` for a `PrivateInner<Integer>.Sub`. `javac` takes it for `PrivateInner<String>.Base`, prints `String` instead of `Integer`, and writes `LPrivateInner<Ljava/lang/String;>.Base;` as the signature of the field:

```java
public class PrivateInner<T> {
    private class Base {
        T value;
    }
    class Sub extends PrivateInner<String> {
        Base base;
    }
    static void over(String value) {
        System.out.println("String");
    }
    static void over(Integer value) {
        System.out.println("Integer");
    }
    public static void main(String[] args) {
        PrivateInner<Integer> outer = new PrivateInner<Integer>();
        PrivateInner<Integer>.Sub sub = outer.new Sub();
        ((PrivateInner.Sub) sub).base = outer.new Base();
        over(sub.base.value);
    }
}
```

- Current `njavac` status: implemented for an `Outer` from the class path; generic classes in the source are not supported yet. A class file with the wrong type argument of `PrivateInner` is used as written, because it does not show the mistake. Generic declarations in [Roadmap](ROADMAP.md) cover the source.

#### Applicable Method Imported by Name Hides Better Overloads Imported on Demand (JLS 25 §6.4.1, §15.12.1, §15.12.2.5)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §6.4.1 lets a single-static-import declaration that imports a method `n` with signature `s` shadow only the static methods `n` with the same signature that static-import-on-demand declarations import. The other methods `n` stay in scope, so §15.12.1 searches them and §15.12.2.5 chooses the most specific one.
- Minimal reproducer (`p/A.java`, `q/B.java`, `ImportedOverloads.java`):

```java
// p/A.java
package p;
public class A { public static String g(long value) { return "A.g(long)"; } }
```

```java
// q/B.java
package q;
public class B { public static String g(int value) { return "B.g(int)"; } }
```

```java
// ImportedOverloads.java
import static p.A.g;
import static q.B.*;
public class ImportedOverloads {
    public static void main(String[] args) {
        System.out.println(g(1));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0`, and `java -Xverify:all ImportedOverloads` prints `A.g(long)`. With two imports by name, or two on demand, it prints `B.g(int)`. If the method imported by name is not applicable, as with `g(1)` and an `A.g(String)`, `javac` rejects the call although `B.g(int)` is in scope.
- Required `njavac` behavior: select among all imported methods that no equal signature shadows, so that the program prints `B.g(int)`.
- Current `njavac` status: selects `B.g(int)`, verified by compiler tests.

#### Imports of a Static Method and of the One It Hides Not Ambiguous (JLS 25 §15.12.2.5)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §7.5.3 imports the accessible static members named `n` of each class, so `Timestamp.from(Instant)` and `Date.from(Instant)` are both in scope. The first hides the second only as a member of `Timestamp` (§8.4.8.2). Their signatures are equal and both have a body, so neither is preferred by §15.12.2.5 and the call is ambiguous.
- Minimal reproducer (`ImportedHidden.java`):

```java
import static java.sql.Timestamp.from;
import static java.util.Date.from;
public class ImportedHidden {
    public static void main(String[] args) {
        System.out.println(from(null) == null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0`, and the program calls `Timestamp.from`.
- Required `njavac` behavior: reject the call with `NJS0001`.
- Current `njavac` status: rejects the call as required, verified by compiler tests.

#### Order-Dependent Separate Compilation Allows Package and Class Name Clash (JLS 25 §7.1)

- OpenJDK JBS: None confirmed (historical closed entries `JDK-4027499`, `JDK-4101529`, `JDK-4243915`).
- Specification rule: JLS 25 §7.1 forbids a package from containing both a subpackage and a top-level class or interface with the same simple name.
- Minimal reproducer (`a/b/c.java` and `a/b.java`):

```java
// a/b/c.java
package a.b;
public class c { public static int Y = 2; }
```

```java
// a/b.java
package a;
public class b { public static int X = 1; }
```

- Observed pinned GraalVM CE `25.0.2` behavior: compiling `a/b/c.java` into `out` and then compiling `a/b.java` in a separate `javac -d out -cp out` invocation from separate source roots or subdirectory paths outside default `-sourcepath .` (so neither invocation resolves the other source file through `-sourcepath`) both exit `0` with zero warnings under `-Xlint:all`, leaving both `out/a/b.class` and `out/a/b/c.class` present (breaking downstream references to `a.b.c.Y` with `cannot find symbol`, `location: class b`). Reversing the order (`a/b.java` first, then `a/b/c.java`), compiling `a/b/c.java` from a shared source root containing `a/b.java` on default `-sourcepath .`, or compiling both files together fails with `error: package a.b clashes with class of same name` (and `error: class b clashes with package of same name` on simultaneous compilation).
- Required `njavac` behavior: reject package/class name clashes regardless of compilation order (`NJS0001`).
- Current `njavac` status: conforms for classes on the class path.

#### Inherited Static Member Referenced by Simple Name From a Nested Class Emits Declaring Class (JLS 25 §13.1)

- OpenJDK JBS: `JDK-8399231`.
- Specification rule: JLS 25 §13.1 requires a simple-name reference to a static field or method to use the qualifying class `Q` (the innermost lexically enclosing class or interface of which it is a member), not the superclass that declared it.
- Minimal reproducer (`d1/PkgBase.java`, `d1/PubMid.java`, `d2/Sub.java`):

```java
// d1/PkgBase.java
package d1;
class PkgBase {
    public static int SF = 10;
    public static int sm() { return 20; }
}
```

```java
// d1/PubMid.java
package d1;
public class PubMid extends PkgBase {}
```

```java
// d2/Sub.java
package d2;
import d1.PubMid;
public class Sub extends PubMid {
    static class StaticNested {
        static int g() { return SF + sm(); }
    }
    public static void main(String[] args) {
        System.out.println(StaticNested.g());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, emits `d1/PkgBase.SF` and `d1/PkgBase.sm` inside `d2/Sub$StaticNested.class` (instead of `d2/Sub`), and `java -Xverify:all d2.Sub` fails with `java.lang.IllegalAccessError: failed to access class d1.PkgBase from class d2.Sub$StaticNested`. Under separate recompilation when a public intermediate superclass hides `SF` or `sm()`, `StaticNested` silently accesses the wrong hidden member.
- Required `njavac` behavior: emit `d2/Sub` as the `Fieldref` / `Methodref` qualifying owner per JLS 25 §13.1.
- Current `njavac` status: implemented (`corpus/divergences/InheritedByEnclosing`).

#### `TypeName.super` Static Member Access Emits Declaring Class Instead of Superclass (JLS 25 §13.1)

- OpenJDK JBS: None confirmed (sibling of `JDK-8399231`).
- Specification rule: JLS 25 §13.1 requires `TypeName.super.f` and `TypeName.super.m()` (when `TypeName` denotes class `X`) to emit the direct superclass of `X` as the qualifying class.
- Minimal reproducer (`d1/PkgBase.java`, `d1/PubMid.java`, `d2/SubSuper.java`):

```java
// d1/PkgBase.java
package d1;
class PkgBase {
    public static int SF = 10;
    public static int sm() { return 20; }
}
```

```java
// d1/PubMid.java
package d1;
public class PubMid extends PkgBase {}
```

```java
// d2/SubSuper.java
package d2;
import d1.PubMid;
public class SubSuper extends PubMid {
    class Inner {
        int g() { return SubSuper.super.SF + SubSuper.super.sm(); }
    }
    public static void main(String[] args) {
        System.out.println(new SubSuper().new Inner().g());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, emits synthetic `access$001` / `access$101` referencing `d1/PkgBase.SF` and `d1/PkgBase.sm` instead of `d1/PubMid` (contrast instance `SubSuper.super.f` emitting `d1/PubMid.f`), and `java -Xverify:all d2.SubSuper` fails with `java.lang.IllegalAccessError: failed to access class d1.PkgBase`.
- Required `njavac` behavior: emit `d1/PubMid` as the qualifying owner in `TypeName.super` static member accesses and synthetic accessors.
- Current `njavac` status: implemented (`corpus/divergences/StaticOfQualifiedSuper`).

#### Method Reference `expr::m` on Class Implementing Interface Emits `REF_invokeInterface I.m` (JLS 25 §13.1)

- OpenJDK JBS: `JDK-8059632` (JDK 20 fix `JDK-8295975` was reverted by `JDK-8300623`; re-tracked as `JDK-8301046`).
- Specification rule: JLS 25 §13.1 sets the qualifying type of `ExpressionName::m` (when the receiver is not an intersection type and the method is not declared in `Object`) to the erasure of the compile-time type of `ExpressionName`.
- Minimal reproducer (`s1/I.java`, `s1/C.java`, `s2/MrefOwner.java`):

```java
// s1/I.java
package s1;
public interface I { void m(); }
```

```java
// s1/C.java
package s1;
public abstract class C implements I {}
```

```java
// s2/MrefOwner.java
package s2;
public class MrefOwner {
    public static Runnable r(s1.C c) { return c::m; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` emits `REF_invokeInterface s1/I.m:()V` (`InterfaceMethodref`) instead of `s1/C.m:()V`.
- Required `njavac` behavior: emit `REF_invokeVirtual` (`Methodref`) with qualifying owner `s1/C` per JLS 25 §13.1 (checking serializable enum method-reference compatibility, which triggered the `JDK-8300623` revert of `JDK-8295975`).
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Private Field Read Through an Intersection Type (JLS 25 §4.9, §8.2, §8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: the type of the `?:` is `Base & Second`, whose members are those of a class that extends `Base` and implements `Second` (JLS 25 §4.9). That class does not inherit the `private` field of `Base` (§8.2), but it inherits the field of `First` through `Second` (§8.3).
- Minimal reproducer (`HiddenFieldOfIntersection.java`):

```java
public class HiddenFieldOfIntersection {
    interface First {
        String NAME = "first".trim();
    }

    interface Second extends First {
    }

    static class Base implements First {
        private static String NAME = "base";
    }

    static class Left extends Base implements Second {
    }

    static class Right extends Base implements Second {
    }

    public static void main(String[] args) {
        System.out.println((args.length == 0 ? new Left() : new Right()).NAME);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits `getstatic` for `Base.NAME`. The JVM finds the `private` field, so the program prints `base`.
- Required `njavac` behavior: read the field through `Second`, so that the program prints `first`.
- Current `njavac` status: implemented (`corpus/divergences/HiddenFieldOfIntersection.java`).

#### `provides` Accepts an `enum` Class as the Service Type (JLS 25 §7.7.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §7.7.4 makes it a compile-time error if a `provides` directive specifies an `enum` class as the service.
- Minimal reproducer (`module-info.java`, `p/E.java`, `p/P.java`):

```java
// module-info.java
module m { exports p; provides p.E with p.P; }
```

```java
// p/E.java
package p;
public enum E { A; }
```

```java
// p/P.java
package p;
public class P { public static E provider() { return E.A; } }
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, emits a `provides` entry mapping `p/E` to `p/P` in `module-info.class`, and `ServiceLoader.load(p.E.class).findFirst()` returns `Optional[A]` from an unnamed module. Control `uses p.E;` fails with `error: the service definition is an enum: E`.
- Required `njavac` behavior: reject `enum` service types in `provides` directives (`NJS0001`).
- Current `njavac` status: affects Modules in [Roadmap](ROADMAP.md).

#### `provides` Accepts Non-Static Inner Class Provider With `public static provider()` (JLS 25 §7.7.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §7.7.4 requires every service provider to be a `public` class or interface that is either top-level or `static`, with no exemption for `provider()`.
- Minimal reproducer (`module-info.java`, `p/S.java`, `p/Outer.java`):

```java
// module-info.java
module m { exports p; uses p.S; provides p.S with p.Outer.Inner; }
```

```java
// p/S.java
package p;
public interface S { String id(); }
```

```java
// p/Outer.java
package p;
public class Outer {
    public class Inner {
        public static S provider() { return () -> "ns-inner"; }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits a `provides` entry mapping `p/S` to `p/Outer$Inner` in `module-info.class` (control without `provider()` fails with `error: the service implementation is an inner class: Outer.Inner`).
- Required `njavac` behavior: reject non-static inner classes in `provides ... with ...` even when they declare `public static provider()` (`NJS0001`).
- Current `njavac` status: affects Modules in [Roadmap](ROADMAP.md).

#### `provides` Skips Enclosing-Type Access Checks on Service Provider Type (JLS 25 §6.5.5.2, §6.6.1, §7.7.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §6.5.5.2, §6.6.1, and §7.7.4 require enclosing types of a referenced service provider member type to be accessible from `module-info.java`.
- Minimal reproducer (`module-info.java`, `p/Outer.java`):

```java
// module-info.java
module m { provides p.Outer.PubS with p.Outer.PrivMid.Impl; }
```

```java
// p/Outer.java
package p;
public class Outer {
    public interface PubS { String id(); }
    private static class PrivMid {
        public static class Impl implements PubS {
            public Impl() {}
            public String id() { return "priv-mid-impl"; }
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` with only a warning that the service interface is neither exported nor used (also accepts package-private enclosing types). Controls `uses p.Outer.PrivMid.PubS;` and `provides p.Outer.PrivMid.PubS with ...` (for a service interface nested inside `PrivMid`) fail with `error: PrivMid has private access in Outer`.
- Required `njavac` behavior: enforce enclosing-type accessibility on `provides` provider types (`NJS0001`).
- Current `njavac` status: affects Modules in [Roadmap](ROADMAP.md).

### Generics, Type Inference, Overloads, Conditionals, and Arrays

#### Unchecked Generic Invocation Skips Erasing `throws`-Variable Return and Thrown Types (JLS 25 §18.5.2, §15.12.2.6)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §18.5.2 and §15.12.2.6 state that when unchecked conversion is necessary for applicability, the return type and thrown types of the invocation type are the erasures of the declared return and thrown types. For `<E extends Exception>`, `|E|` is `Exception`, not `RuntimeException`.
- Minimal reproducer (`UncheckedThrowsErasure.java`):

```java
import java.io.IOException;
import java.util.List;
public class UncheckedThrowsErasure {
    static <E extends Exception> void f(List<E> l) throws E { throw l.get(0); }
    static <E extends Exception> E g(List<E> l) throws E { return l.get(0); }
    static void sneaky(List raw) { f(raw); }
    static RuntimeException badReturn(List raw) { return g(raw); }
    public static void main(String[] args) {
        List<IOException> list = List.of(new IOException("checked"));
        try { sneaky(list); } catch (Throwable t) { System.out.println("sneaky=" + t.getClass().getName()); }
        try { badReturn(list); } catch (Throwable t) { System.out.println("badReturn=" + t.getClass().getName()); }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:unchecked` exits `0` (emitting four `[unchecked]` warnings from `List` to `List<E>`: two unchecked conversion warnings and two unchecked method invocation warnings across `sneaky` and `badReturn`), `badReturn` emits `invokestatic g:(Ljava/util/List;)Ljava/lang/Exception;` followed by `checkcast java/lang/RuntimeException`, and `java -Xverify:all UncheckedThrowsErasure` prints `sneaky=java.io.IOException` and `badReturn=java.lang.ClassCastException`. Controls without `throws E` (or returning a distinct `T extends Number`) properly erase to `Exception` / `Number`.
- Required `njavac` behavior: erase both the return type and `throws` types on unchecked generic invocations (rejecting `badReturn` and requiring `Exception` handling in `sneaky`).
- Current `njavac` status: affects Invocation inference and local types in [Roadmap](ROADMAP.md).

#### Lambda or Method-Reference Parameter of Captured Wildcard Type Infers Upper Bound `Object` Instead of `CAP#1` (JLS 25 §18.2.1, §18.2.2, §5.1.10)

- OpenJDK JBS: `JDK-8394570` (reported open).
- Specification rule: JLS 25 §18.2.1 and §18.2.2 reduce a standalone expression `v` of captured type `CAP#1` passed to `T` to lower bound `CAP#1`, compatible with equality constraint `CAP#1 = T` from `Collection<CAP#1>` to `Collection<T>`. The upper bound `Object` of `CAP#1` must not become a lower bound on `T`.
- Minimal reproducer (`CaptureLambdaInfer.java`):

```java
import java.util.Collection;
import java.util.function.BiConsumer;
public class CaptureLambdaInfer {
    static <T> void genericMethod(T item, Collection<T> c) {}
    static <T> void withCapture(Collection<T> coll, BiConsumer<T, Collection<T>> consumer) {}
    static void testLambda(Collection<?> wc) { withCapture(wc, (v, c) -> genericMethod(v, c)); }
    static void testMethodRef(Collection<?> wc) { withCapture(wc, CaptureLambdaInfer::genericMethod); }
    static void testWildcardHelper(Collection<?> wc) { helper(wc); }
    static <T> void helper(Collection<T> wc) { withCapture(wc, (v, c) -> genericMethod(v, c)); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `testWildcardHelper` compiles cleanly, while `testLambda` and `testMethodRef` fail with `error: incompatible types: inference variable T has incompatible bounds` (`equality constraints: CAP#1`, `lower bounds: Object`).
- Required `njavac` behavior: accept `testLambda` and `testMethodRef` by keeping the captured type variable `CAP#1` intact during reduction.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Method Reference Omits Capture Conversion on Return Type (JLS 25 §15.13.2)

- OpenJDK JBS: `JDK-8369517` (release note `JDK-8371585`; reported fixed in JDK 26).
- Specification rule: JLS 25 §15.13.2 (and §18.2.1 during chained inference) requires congruence to apply capture conversion (§5.1.10) to the return type of the invocation type of the chosen compile-time declaration before checking assignment compatibility with the target return type.
- Minimal reproducer (`MrefReturnCapture.java`):

```java
import java.util.function.Supplier;
interface MrefReturnCapture {
    interface X<T> { X<T> self(); }
    static X<?> makeX() { return null; }
    static <R> X<R> create(Supplier<? extends R> supplier) { return null; }
    static X<X<?>> methodRef() { return create(MrefReturnCapture::makeX).self(); }
    static X<X<?>> lambda() { return create(() -> makeX()).self(); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `methodRef()` is accepted while equivalent `lambda()` fails with `error: incompatible types: X<X<CAP#1>> cannot be converted to X<X<?>>`.
- Required `njavac` behavior: apply capture conversion to method-reference return types (rejecting both `methodRef()` and `lambda()` with `NJS0001`).
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Inner Classes of Type Parameters Treated and Emitted as Raw Types (JLS 25 §4.4, §4.5, §4.8, JVMS 25 §4.7.9)

- OpenJDK JBS: `JDK-8357653` (reported fixed in JDK 26).
- Specification rule: JLS 25 §4.4, §4.5, and §4.8 preserve enclosing type arguments when a member inner class is selected through a type variable whose bound is a parameterized type (`T extends Outer<E>` gives `T.Inner` the enclosing parameterization `Outer<E>.Inner`, not raw `Outer.Inner`), and JVMS 25 §4.7.9 requires `Signature` attributes to reflect the parameterized enclosing type.
- Minimal reproducers (`RawInnerSigErr.java` and `RawInnerSigOk.java`):

```java
class RawInnerSigErr {
    static class Outer<T> {
        class Inner {
            T val;
        }
    }
    static class Use<E, T extends Outer<E>> {
        E read(T.Inner x) { return x.val; }
        T.Inner id(T.Inner x) { return x; }
    }
}
```

```java
class RawInnerSigOk {
    static class Outer<T> {
        class Inner {}
    }
    static class Use<E, T extends Outer<E>> {
        T.Inner id(T.Inner x) { return x; }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `RawInnerSigErr.java` fails with `error: incompatible types: Object cannot be converted to E` on `return x.val;` because `T.Inner` is treated as a raw type whose member `val` erases to `Object`; `RawInnerSigOk.java` compiles with exit `0` and emits the raw method signature `Signature: (LRawInnerSigOk$Outer$Inner;)LRawInnerSigOk$Outer$Inner;` on `RawInnerSigOk$Use.id` instead of parameterizing the enclosing `LRawInnerSigOk$Outer<TE;>.Inner;`.
- Required `njavac` behavior: resolve inner classes qualified by a bounded type variable using the bound's parameterization (accepting `RawInnerSigErr.java` and emitting a parameterized enclosing `Signature` on `RawInnerSigOk$Use.id`).
- Same cause for an object that `e.new Inner()` creates on a value `e` whose type is a type variable, observed in the same way: with `class Shelf<T>`, its inner class `Book` with `T title()`, and `S extends Shelf<String>`, the call `kind(shelf.new Book().title())` on a `shelf` of the type `S` selects `kind(Object)` instead of `kind(String)`. So it does with type arguments, as in `shelf.new Page<Integer>().title()`. If the bound is a raw type, as for `S extends Shelf`, `javac` accepts `shelf.new Page<Integer>()`, although §4.8 forbids type arguments for a member class of a raw type.
- Current `njavac` status: with classes from class files, `e.new Inner()` gives the object the type arguments of the bound, also with type arguments of its own. Type arguments on a raw bound return `NJS0001`. This is verified by compiler tests and by `CreatedThroughTypeVariable` in `corpus/divergences/`. The declarations affect Generic declarations in [Roadmap](ROADMAP.md).

#### Type Variables Written to Class Files by a Name That Means Another Declaration There (JLS 25 §6.3, §6.4.1, JVMS 25 §4.7.9.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JVMS 25 §4.7.9.1 says that signatures "support reflection and debugging, as well as compilation when only class files are available". A signature denotes a type variable by its name alone, "as generated by a Java compiler", and JVMS 25 has no rule for the declaration that the name means. JLS 25 §6.3 and §6.4.1 have the only rule for such names: a declaration of a type parameter shadows one with the same name around it, and its scope does not include a `static` class or method inside the class. This is an inference, but without a rule the class file does not encode the declaration, and a compilation against it cannot give the results of one with the sources. `javac` writes the name from the source also where the signature is not in the scope of that type parameter.
- Minimal reproducers (`Box.java` and `ShadowedName.java`, `Holder.java` and `NoDeclaration.java`, `Leak.java` and `ForeignName.java`):

```java
// Box.java
public class Box<T> {
    public class Item {
        public T value;
    }
    public class Other<T> {
        public Item item;
    }
    public static Box<String>.Other<Integer> make() {
        Box<String> box = new Box<String>();
        Box<String>.Other<Integer> other = box.new Other<Integer>();
        other.item = box.new Item();
        return other;
    }
}
```

```java
// ShadowedName.java
public class ShadowedName {
    static void over(String value) {
        System.out.println("String");
    }
    static void over(Integer value) {
        System.out.println("Integer");
    }
    public static void main(String[] args) {
        over(Box.make().item.value);
    }
}
```

```java
// Holder.java
public class Holder<T> {
    public class Base {
        public T value;
    }
    public static class Nested extends Base {
        public Nested() {
            new Holder().super();
        }
    }
}
```

```java
// NoDeclaration.java
public class NoDeclaration {
    public static void main(String[] args) {
        System.out.println(new Holder.Nested().value);
    }
}
```

```java
// Leak.java
public class Leak<T> {
    public static class Holder<X> {
        public X first;
    }
    public static class D<T> {
        public class Item {
            public T value;
        }
        public class Free extends Holder<Leak.Nested.Item> {
        }
        public static D<String>.Free make() {
            D<String> d = new D<String>();
            D<String>.Free free = d.new Free();
            ((Holder) free).first = d.new Item();
            return free;
        }
    }
    public class Mid extends D<T> {
    }
    public static class Nested extends Mid {
        public Nested() {
            new Leak().super();
        }
    }
}
```

```java
// ForeignName.java
public class ForeignName {
    static void over(String value) {
        System.out.println("String");
    }
    static void over(Object value) {
        System.out.println("Object");
    }
    public static void main(String[] args) {
        over(Leak.D.make().first.value);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: compiled together, the programs print `String`, `null` and `Object`. If the library is compiled first and the program against its class files:
  - `ShadowedName` prints `Integer`. The signature of `item` is `LBox<TT;>.Item;`, where `T` is the type parameter of `Box` in the source and that of `Other` by its place. The same happens in the signature of a supertype, a bound and a method, as with `class In<T extends Base>` in `class Outer<T>`, and if a `static` class with its own `T` extends an inner class of `Outer<T>`.
  - `NoDeclaration` is refused, because `Holder$Nested.class`, which `javac` has written itself, is a "bad class file" with an "undeclared type variable: T". Its supertype is `LHolder<TT;>.Base;`. The type parameters of `Holder` are not in scope in a `static` class.
  - `ForeignName` prints `String`. The supertype of `Free` is `LLeak$Holder<LLeak$D<TT;>.Item;>;`, where `T` is the type parameter of `Leak` in the source and that of `D` by its place.
- Required `njavac` behavior: write no signature in which a name means another declaration by its place. §4.7.9.1 has no form for the type parameter that the source means in `Other` and `Nested`, so the work on signatures has to choose one, such as another name for the type parameter of `Other`. Against class files of `javac`, take the innermost declaration in scope, as `javac` does, since the class file does not tell another one.
- Current `njavac` status: with class files of the reference compiler, `ShadowedName` and `ForeignName` print what they print with `javac`, and `NoDeclaration` returns `NJS1001`, as described in [Known Issues](KNOWN-ISSUES.md#type-variables-in-class-files-that-name-another-declaration). For the signatures that `njavac` writes, this affects Generic declarations in [Roadmap](ROADMAP.md).

#### Unchecked Conversion Allowed in Method Type-Argument Bound Checking (JLS 25 §15.12.2.2, §15.12.2.3, §18.2.2–§18.2.3, §18.3.1, §18.5.1)

- OpenJDK JBS: `JDK-8026527` (reported open).
- Specification rule: JLS 25 §15.12.2.2, §15.12.2.3, §18.2.2–§18.2.3, §18.3.1, and §18.5.1 require subtyping, not unchecked conversion, when verifying that explicit or inferred method type arguments conform to declared bounds. A raw type is not a subtype of a parameterization of that type.
- Minimal reproducer (`UncheckedMethodBound.java`):

```java
public class UncheckedMethodBound {
    <T extends Iterable<String>> void m(T arg) {}
    void testExplicit(Iterable rawIterable) { this.<Iterable>m(rawIterable); }
    static <T extends Comparable<T>> void m2(T arg) {}
    void testFbound(Comparable rawComp) { UncheckedMethodBound.<Comparable>m2(rawComp); }
    void testInferred(Iterable rawIterable) { m(rawIterable); }
    static <T extends Number> void m3(java.util.List<T> l) {}
    void testControl(java.util.List rawList) { UncheckedMethodBound.<Object>m3(rawList); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `testExplicit`, `testFbound`, and `testInferred` compile with only `[unchecked]` warnings; only `testControl` fails with `explicit type argument Object does not conform to declared bound(s) Number`.
- Required `njavac` behavior: enforce subtyping on method type-argument bounds (reject `testExplicit`, `testFbound`, and `testInferred` with `NJS0001`).
- Current `njavac` status: affects Generic declarations; Invocation inference and local types in [Roadmap](ROADMAP.md).

#### Standalone `?:` and `switch` Expression Least Upper Bound (`lub`) Treats Raw Types as Assignable to Parameterized Types (JLS 25 §15.25.3, §15.28.1, §4.10.4)

- OpenJDK JBS: `JDK-8385925` (release note `JDK-8391352`; reported fixed in JDK 28).
- Specification rule: JLS 25 §15.25.3 and §15.28.1 type standalone reference conditional and `switch` expressions via `capture(lub(...))` using subtyping (§4.10.4), not assignment compatibility. When any relevant supertype for a generic class `G` is raw, `lub` must be raw `G`.
- Minimal reproducers (`RawParamLub.java` and `RawParamRun.java`):

```java
import java.util.List;
class RawParamLub {
    Integer condParamFirst(boolean b, List raw, List<Integer> param) { return (b ? param : raw).get(0); }
    Integer condRawFirst(boolean b, List raw, List<Integer> param) { return (b ? raw : param).get(0); }
    Integer swParamFirst(int i, List raw, List<Integer> param) { return (switch (i) { case 0 -> param; default -> raw; }).get(0); }
    Integer swRawFirst(int i, List raw, List<Integer> param) { return (switch (i) { case 0 -> raw; default -> param; }).get(0); }
}
```

```java
import java.util.ArrayList;
import java.util.List;
public class RawParamRun {
    static Integer pick(boolean b, List<Integer> param, List raw) { return (b ? param : raw).get(0); }
    public static void main(String[] args) {
        List raw = new ArrayList();
        raw.add("boom");
        Integer x = pick(false, List.of(1), raw);
        System.out.println(x);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: in `RawParamLub.java`, only `condRawFirst` and `swRawFirst` fail (`error: incompatible types: Object cannot be converted to Integer`), while both param-first methods compile cleanly. In `RawParamRun.java`, `javac -Xlint:unchecked` emits only one `[unchecked]` warning on `raw.add("boom")` and zero `[unchecked]` warnings on `?:`, emits `checkcast java/lang/Integer`, and `java -Xverify:all RawParamRun` throws `java.lang.ClassCastException: class java.lang.String cannot be cast to class java.lang.Integer`. A raw subtype (`ArrayList` vs `List<String>`) throws `ClassCastException` in both operand orders. For the same reason `javac` accepts `(c ? typed : raw).new Gen<Integer>()` with an inner class `Gen<S>` of a generic class, although §4.8 forbids type arguments there, and refuses it in the other order.
- Required `njavac` behavior: compute `lub` symmetrically using subtyping so mixed raw/parameterized arms widen to the raw type (rejecting both orders of `RawParamLub.java`, and `RawParamRun.java`, with `NJS0001`).
- Current `njavac` status: selecting a generic member of such a `?:` returns `NJS1001` in both orders; the rest affects Captured type variables and least upper bounds; Invocation inference and local types; Switch expressions in [Roadmap](ROADMAP.md).

#### Unchecked Conversion of an Argument for `?` Keeps the Result Type (JLS 25 §15.12.2.6, §5.1.9)

- OpenJDK JBS: None confirmed.
- Specification rule: if an unchecked conversion was necessary for applicability, the return type of the invocation is the erasure of the declared one (JLS 25 §15.12.2.6). The raw `List` is no subtype of `List<?>` (§4.10.2), so it needs this conversion (§5.1.9). That it causes no unchecked warning does not change the result.
- Minimal reproducer (`UncheckedKeepsResult.java`):

```java
import java.util.*;

public class UncheckedKeepsResult {
    static List<String> pick(List<?> l) { return List.of("a"); }
    static String over(Object o) { return "Object"; }
    static String over(String s) { return "String"; }
    public static void main(String[] args) {
        System.out.println(over(pick(new ArrayList()).get(0)));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all UncheckedKeepsResult` prints `String`. With the parameter `List<String>`, it prints `Object`, as §15.12.2.6 requires.
- Same cause for a thrown type, observed with library classes: for `class A<E extends Exception>` with `void w(List<?> l) throws E`, the call `any.w(raw)` on an `A<?>` throws the erasure `Exception`, so that `catch (IOException e)` before `catch (Exception e)` is valid. `javac` refuses the clause, and accepts it for the parameter `List<String>`.
- Required `njavac` behavior: the call has the type `List`, and the program prints `Object`. The `catch` clause is accepted.
- Current `njavac` status: implemented, and verified by compiler tests.

#### `? super X` Taken as the Type `X` (JLS 25 §4.5.1, §4.10.2)

- OpenJDK JBS: None confirmed.
- Specification rule: only the type `X` itself is contained in the type argument `X` (JLS 25 §4.5.1). The type `Comparator<? super Object>` is therefore no subtype of `Comparator<Object>` (§4.10.2), although `Object` has no other supertype. The capture of `Bin<? super Number>` with `class Bin<T extends Number>` has a new type variable (§5.1.10), also if `Number` is both of its bounds.
- Minimal reproducer (`SuperObjectAsObject.java`):

```java
import java.util.*;

public class SuperObjectAsObject {
    static String over(Object o) { return "Object"; }
    static String over(Comparator<Object> c) { return "Comparator<Object>"; }
    static void nested(List<Comparator<Object>> l) { }
    static void test(Comparator<? super Object> c, List<Comparator<? super Object>> l) {
        System.out.println(over(c));
        nested(l);
    }
    public static void main(String[] args) { test(null, null); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all SuperObjectAsObject` prints `Comparator<Object>`. With the methods `items()` of the type `List<T>`, `put(List<T>)` and `put(Object)` in `Bin`, the call `bin.put(bin.items())` runs `put(List<T>)` (`CaptureAboveItsBound.java`).
- Required `njavac` behavior: select `over(Object)` and `put(Object)`, and reject the call of `nested` with `NJS0001`.
- Same cause, other effects, each observed with library classes: `javac` accepts a class that inherits `List<Comparator<Object>> v()` and `List<Comparator<? super Object>> v()` and a call of `v()`, which is ambiguous (§15.12.2.5), and a method with the result `Comparator<? super Object>` that overrides one with the result `Comparator<Object>` (§8.4.5). It selects `eat(List<T>)` and not `eat(Object)` for a `List<Object>` on a `Box<? super Object>`, selects `pick(List<? super Object>)` for a `List<Object>` where `pick(Collection<Object>)` makes the call ambiguous, and accepts `box.v = l` for a field of the type `T`, a `Box<? super List<Comparator<Object>>>` and a `List<Comparator<? super Object>>`. It accepts the cast and `instanceof` from a `List<Comparator<? super Object>>` to `ArrayList<Comparator<Object>>` (§5.1.6.1), and `instanceof` from a `List<? extends Comparator<? super Object>>` to `ArrayList<? extends Comparator<Object>>` and from `Object` to `Box<? extends List<Object>>` with `class Box<T extends List<? super Object>>` (§15.20.2): an `ArrayList<Comparator<? super Object>>` and a `Box<List<? super Object>>` have the first type and not the second. `njavac` returns `NJS0001` for the first and `NJS1001` for the other two.
- Current `njavac` status: implemented, verified by compiler tests and corpus programs. The compiler tests cover the invalid calls.

#### Capture With Unrelated Array Bounds Accepted (JLS 25 §4.9, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: capture conversion gives the type variable of `? extends Comparable<?>[]` for a type parameter with the bound `Number[]` the upper bound `Comparable<?>[] & Number[]` (JLS 25 §5.1.10). Among the most specific class or array types of the parts of an intersection type, one must be a subtype of all others, or a compile-time error occurs (§4.9). Neither array type is a subtype of the other. §5.1.10 names the error only for two classes, but the intersection type is an error for arrays, too.
- Minimal reproducer (`UnrelatedArrays.java`):

```java
public class UnrelatedArrays {
    static class Near<A, T extends A> {
        T get() { return null; }
    }
    static Near<Number[], ? extends Comparable<?>[]> numbers = new Near<Number[], Integer[]>();
    public static void main(String[] args) {
        System.out.println(numbers.get() == null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `true`. It also accepts `Comparable<?>[]` beside `Runnable[]`. It refuses a declaration with arrays of two unrelated classes, as `Number[]` and `String[]`, with an array beside an unrelated class, or with two unrelated classes.
- Required `njavac` behavior: reject each expression with such a type, also if no member of the value is used, and each assignment to a field or array element with it (§15.26). Type arguments do not count, as in §5.1.10, so `Base<?>[]` beside `Base<String>[]` is valid. For `Base<Integer>[]` beside `Base<String>[]`, the open question on two parameterizations of one class in [Spec-Gap Divergences](#paired-jdk-2502-runtime-reflection-cli-and-spec-gap-divergences) applies. Without the wildcard, as in `Near<Number[], Integer[]>`, the program is valid.
- Current `njavac` status: implemented for members of class files (`corpus/divergences/UnrelatedArrayBounds`), for the types of fields (`corpus/divergences/UnrelatedArraysInField`), parameters, results, local variables, created objects and arrays, casts, and `instanceof`. Compiler tests verify it for class files and local variables.

#### Argument Outside a Bound That Names an Argument With a Wildcard Accepted (JLS 25 §4.5, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: a parameterized type is well-formed only if "When subjected to capture conversion (§5.1.10) resulting in the type C<X1,...,Xn>, each type argument Xi is a subtype of S[F1:=X1,...,Fn:=Xn] for each bound type S in Bi", and "It is a compile-time error if a parameterized type is not well-formed" (JLS 25 §4.5). So a bound names the type variable of the capture, and not the wildcard that was written.
- Minimal reproducer (`BoundNamesWildcard.java`):

```java
import java.util.List;

public class BoundNamesWildcard {
    static class Table<A, B extends List<A>> { }
    public static void main(String[] args) {
        Table<?, List<String>> table = null;
        System.out.println(table);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all BoundNamesWildcard` prints `null`. It accepts `Table<?, List<?>>`, too. These answers fit a comparison with the bound `List<?>`, in which the written argument replaces `A`.
- Required `njavac` behavior: reject the type. The capture of `Table<?, List<String>>` is `Table<X, List<String>>` with a fresh type variable `X`, and `List<String>` is no subtype of `List<X>`.
- Current `njavac` status: implemented for fields, parameters, results, local variables, created objects and arrays, casts, and `instanceof` with `NJS0001`, verified for local variables by compiler tests and by `BoundWithCapture` in `corpus/divergences/`.

#### Wildcard Bound Refused Although No Two Classes Conflict (JLS 25 §4.5, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: for an argument `? extends B`, the type variable of the capture has the upper bound `glb(B, U)` with the declared bound `U`, so it is a subtype of `U`, as §4.5 requires. The only error that §5.1.10 names is: "It is a compile-time error if, for any two classes (not interfaces) Vi and Vj, Vi is not a subclass of Vj or vice versa." An interface beside a class is no such pair, whether or not the class is `final`.
- Minimal reproducer (`WildcardBoundBesideFinal.java`):

```java
public class WildcardBoundBesideFinal {
    static class Whole<T extends Integer> { }
    public static void main(String[] args) {
        Whole<? extends Runnable> whole = null;
        System.out.println(whole);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: type argument ? extends Runnable is not within bounds of type-variable T`. It gives this error also for `Seals<? extends Runnable>` with `class Seals<T extends Seal>` and a `sealed` interface `Seal` whose only permitted class is `final`, for `Runs<? extends String[]>` with `class Runs<T extends Runnable>`, and for `Two<?, ? extends Number>` with `class Two<A, B extends A>`. In each case but the last one, a cast between the two bounds is an error, too.
- Required `njavac` behavior: accept these types. No object can have the type `Integer & Runnable`, but the text makes that no error. The entry "Cast to a Bound of a Type Variable Refused Beside a `final` Class" has the use of such a type variable.
- Current `njavac` status: implemented for fields, parameters, results, local variables, created objects and arrays, casts, and `instanceof`, verified for local variables by compiler tests and by `WildcardBesideFinalBound` in `corpus/divergences/`.

#### Lower Bound of a Captured Type Variable Not Used With Its Bounds (JLS 25 §4.10.2, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: a type variable is a direct supertype of its lower bound, and a subtype of the types in its bound (JLS 25 §4.10.2). The capture of `Pair<?, ? super List<Integer>>` with `class Pair<A, B extends List<A>>` has a second type variable above `List<Integer>` and below `List<A>`, where `A` is the first type variable (§5.1.10). `List<Integer>` is therefore a subtype of `List<A>`.
- Minimal reproducer (`LowerBoundInCapture.java`):

```java
import java.util.ArrayList;
import java.util.List;

public class LowerBoundInCapture {
    static class Pair<A, B extends List<A>> {
        String take(List<A> list) { return "List"; }
        String take(Object object) { return "Object"; }
        void only(List<A> list) {}
    }
    static String call(Pair<?, ? super List<Integer>> pair) {
        return pair.take(new ArrayList<Integer>());
    }
    public static void main(String[] args) {
        System.out.println(call(new Pair<Integer, List<Integer>>()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all LowerBoundInCapture` prints `Object`. It rejects `pair.only(new ArrayList<Integer>())` with `error: incompatible types: ArrayList<Integer> cannot be converted to List<CAP#1>`.
- Same behavior with one type variable: for a `Sorted<? super String>` with `class Sorted<T extends Comparable<T>>`, `String` is a subtype of `T` and so of `Comparable<T>`, but `javac` selects `same(Object)` and not `same(Comparable<T>)` for `same("x")`.
- Same behavior if a later selection of the expression makes the second capture, observed with library classes: with `class Link<A extends Number, B extends A> { Slot<A> slot; }`, `class Slot<T> { T value; void put(T t); void put(Object... o); }` and a `Chain<? extends Number, Integer> chain` of `class Chain<A extends Number, S> { Link<A, ? super S> low; }`, `Integer` is below the variable of `? super Integer`, and this one below that of `? extends Number`. `javac` selects `put(Object...)` and not `put(T)` for `chain.low.slot.put(5)`, and rejects `chain.low.slot.value = 5`. Capture conversion gives each value new type variables, and §4.10.2 states their subtypes and supertypes without a condition on when a selection inside the expression has made them (§5.1.10).
- Same behavior if a class connects the two captures, observed with library classes: `chain.root.slot.self().put(5)` on a `Chain<Integer>` with `class Chain<S> { Root<? super S> root; }`, `class Root<T extends Runnable> { Slot<? super Runnable> slot; }` and `class Slot<T> { Slot<T> self(); void put(T t); void put(Object... o); }` selects `put(Object...)`, although `Integer` is below the first type variable, this one below `Runnable`, and `Runnable` below the second one: §4.10.2 has no condition that the types of the call name a type variable.
- Required `njavac` behavior: select `take(List<A>)`, `same(Comparable<T>)` and `put(T)`, and accept the call of `only` and the assignment.
- Current `njavac` status: implemented for classes from class files, except in `catch` clauses and where `njavac` refuses the use with `NJS1001`, for example where only a class connects the captures, verified by compiler tests and by `LowerBoundInCapture` and `LowerBoundInChain` in `corpus/divergences/`. Captures outside the expression of the use do not count, for which the text is open (see [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture)).

#### Lower Bound of a Capture That No Type Arguments Satisfy Not Used With Its Bounds (JLS 25 §4.10.2, §5.1.10, §5.3)

- OpenJDK JBS: None confirmed.
- Specification rule: the capture of `Lists<? super List<String>>` with `class Lists<T extends List<Integer>>` has a type variable with the lower bound `List<String>` and the upper bound `List<Integer>` (JLS 25 §5.1.10). A type variable is a direct supertype of its lower bound and a subtype of its bound (§4.10.2), so `List<String>` is a subtype of `List<Integer>` there. The text has no exception for bounds that no type arguments satisfy. An argument that is no instance of the erased parameter type causes a `ClassCastException` (§5.3).
- Minimal reproducer (`LowerBoundOutsideBound.java`):

```java
import java.util.*;

public class LowerBoundOutsideBound {
    static class Num<T extends Number> {
        void set(T t) { }
        String over(Number n) { return "Number"; }
        String over(Object o) { return "Object"; }
    }
    static class Lists<T extends List<Integer>> {
        String over(List<Integer> l) { return "List<Integer>"; }
        String over(Object o) { return "Object"; }
    }
    static class Hold<S> {
        Num<? super S> num() { return new Num(); }
        Lists<? super S> lists() { return new Lists(); }
    }
    static class Over {
        static void run() { System.out.println(new Hold<String>().num().over("x")); }
    }
    static class Set {
        static void run() { new Hold<String>().num().set("x"); }
    }
    public static void main(String[] args) {
        System.out.println(new Hold<List<String>>().lists().over(new ArrayList<String>()));
        try { Over.run(); } catch (ClassCastException e) { System.out.println("over"); }
        try { Set.run(); } catch (ClassCastException e) { System.out.println("set"); }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all LowerBoundOutsideBound` prints `Object` twice and then fails with a `VerifyError` in `Set.run`, because `set` takes a `Number` and gets a `String` without a cast.
- Same cause, other effects, each observed with library classes. A literal, a boxed value and a new object are not cast to the erased type of a parameter or a field (§5.2, §5.3), while the value of a variable, a field or a call is: `set("x")` on a `Task<? super String>` with `class Task<T extends Runnable>` runs the method, and `task.value = "x"` stores the `String`, because the virtual machine accepts each reference for an interface. `javac` accepts calls that are ambiguous (§15.12.2.5): `over(1)` for `over(Number)` and `over(Object)` on a `Num<? super Object>`, where `Object` and `Number` are subtypes of each other; `p(num)` for `p(Number)` and `p(Object)` with such a value `num`; and `two("x")` for `two(CharSequence)` and `two(Number)` on a `Num<? super String>`. `m(integer)` for `m(B)` and `m(Object)` on a `Two<? super Object, ? super Number>` with `class Two<A extends Number, B extends Number>` is ambiguous, too, but `javac` selects `m(B)`. For `null`, `javac` selects `m(T)` instead of `m(G<T, ? super S>)` on a `Loose<Object, ?>` with `class Loose<S, T extends Serializable>` and `interface G<A, B extends A>`. With `T extends Serializable & G<T, ? super S>`, that call is ambiguous. For `ArrayList w()` and `List<String> w()` in two superinterfaces of `R<T extends ArrayList<?>>`, a call of `w()` on an `R<? super List<String>>` has the type `ArrayList` instead of `List<String>`. For a `Q<String[], ? super Object>` with `class Q<A, B extends A>`, `h.invokeExact(c ? q : null)` has the parameter `Object` in its descriptor instead of `Object[]` (§15.12.3). `javac` refuses `all(1)` for `all(Runnable...)` on a `Tasks<? super Integer>` with `class Tasks<T extends Runnable>`, and `put(texts, builder)` for `put(Object, T)` on a `Holder<String>` and a `Texts<? super StringBuilder>` with `class Texts<T extends String>`. `javac` also selects `m(Object...)` instead of `m(int)` for `m("x")` on an `Of<? super String>` with `class Of<T extends Integer>`, although a widening reference conversion can come before an unboxing conversion (§5.3), refuses `Number n = num`, a `return` of `num`, `(Number) num`, `num == n` and `num instanceof Number` for a value `num` of the type `Num<? super Object>` (§5.2, §5.5, §14.17, §15.20.2, §15.21.3), and refuses `num.value += "x"` and `num.number += "x"`, with a field of the type `Number`, on a `Num<? super String>`, whose cast is a widening conversion (§5.5, §15.26.2). For a `task` of the type `Task<? super Object>` with `class Task<T extends Runnable>`, `javac` accepts `(Runnable) task` and `task instanceof Runnable`, but checks the object, although no narrowing conversion exists to a supertype (§5.1.6.1). `text.value instanceof Runnable` is `false` for a `String` that such an assignment stored in the field `value` of the type `T` of a `Task<? super String>`, although the cast to `Runnable` succeeds (§15.20.2). With `class Raws<T extends ArrayList>`, whose bound is a raw type, `javac` selects `over(Object)` instead of `over(List<String>)` for `over("x")` on a `Raws<? super String>`, although `String` is a subtype of `ArrayList` there and an unchecked conversion can follow (§5.3). The type of a `?:` (§4.10.4) can depend on the order of the operands: with `class NumS<T extends Shape>`, `class Shape implements Tk`, and the values `tks.get()` of a `NumS<? super Tk>` and `tk` of the type `Tk`, `javac` selects a method of `Shape` for `(c ? tks.get() : tk).over(1)` and one of `Tk` for `(c ? tk : tks.get()).over(1)`. A call of a method that a class inherits with the clauses `throws IOException` and `throws TimeoutException` can throw `IOException` if a type argument `? super IOException` belongs to a type parameter with the bound `TimeoutException` (§15.12.2.5). `javac` needs no handler for it and rejects a `catch` clause for it (§11.2.3). It also refuses `throw num` for a `num` of the type `Num<? super Object>` with `interface Num<T extends Throwable>`, although the value is assignable to `Throwable` (§14.18). For a value of the type `T` with `T extends Exception` that a lower bound permits to be an `Error`, it casts the thrown value to `Exception`, so a `ClassCastException` replaces the `Error`. §14.18 also says that the type of the expression is always a class type without type arguments, which overlooks such values.
- Same cause in the declaration of a type: `Amount<? super Runnable>` with `class Amount<T extends Number>` is refused with `error: type argument ? super Runnable is not within bounds of type-variable T`, although the type variable of the capture is a subtype of its bound `Number`, as §4.5 requires. `Order<? super Sub>` with `class Order<T extends Comparable<T>>` and a `Sub` whose superclass `Base` implements `Comparable<Base>` is accepted. **Required behavior:** accept both (`LowerBoundOfVariable` in `corpus/divergences/`).
- Same cause in a concatenation, observed with library classes and no unchecked warning: `"a" + (c ? num.get() : null)` for a `Num<? super String>` with `class Num<T extends Number> extends Box<T>`, where `get()` is a method of `Box`, casts the operand to `Number` and throws a `ClassCastException` for a `String`. The same holds for `"a" + (Number) num.get()`, whose cast widens and checks nothing (§5.5), and for `s += (c ? num.get() : null)`. A concatenation converts each reference to its text (§5.1.11, §15.18.1), as `"a" + num.get()` does. With `class Word<T extends String> extends Box<T>`, `"a" + word.get()` on a `Word<? super Integer>` casts to `String` and throws for an `Integer`.
- Same cause for a cast that widens, observed in the same way: `Object o = (Integer) whole.get()` on a `Whole<? super String>` with `class Whole<T extends Integer> extends Box<T>` throws for a `String`, also as an operand of a `?:` and as an argument for an `Object`, although a widening conversion checks nothing (§5.1.5, §5.5). So do uses of a member that do not need the class of an operand. With `class Items<T> { T[] items; }`, the classes `Sub` and `Twin` that extend `Base`, a `Subs<T extends Sub>` that extends `Items<T>`, and a `Base[]` in the field of a `Subs<? super Object>`, these throw for `Sub[]`: `(c ? (Sub[]) subs.items : new Twin[1]).clone()`, and a field or method of `Base` on `(c ? ((Sub[]) subs.items)[0] : new Twin())`. A value of the type `T extends Thing & Right` is cast to `Thing`, too, for a call of a method of `Right`. **Required behavior** for these: only the class or interface that the use names is needed (§13.1, §15.12.4).
- Same cause for a cast to a primitive type, observed with library classes: `(long) pair.first()` and `(double) pair.first()` are refused for a `Pair<? extends Comparable<Integer>, ? super Comparable<Integer>>` with `class Pair<A, B extends Integer>` and `A first()`, while `(int)` is accepted. The value is a subtype of `Integer` through the type variable of `B`, so it widens to `Integer`, unboxes and widens (§5.5). **Required behavior:** accept both. The result of both casts, and the refusal of `(long)`, are verified by `UnboxedThroughLowerBound` in `corpus/divergences/`.
- Same cause where a use needs no class of the receiver, observed in the same way: `num.get().toString()` on the `Num<? super String>` casts to `Number`, also in a `?:` and for `hashCode()` on an array, although `Object` declares the method and is the class that the call names (§13.1). The object before a `static` member is cast, too, as in `whole.get().parseInt("7")` and `whole.get().MAX_VALUE` for a `Whole<? super String>` with `class Whole<T extends Integer> extends Box<T>`, although it is evaluated and then discarded (§15.11.1, §15.12.4.1). `Integer.toString()` and a method of an interface as the bound need the class.
- Same cause for an array, observed in the same way: with `class Items<T> { T[] items; }` and `class Nums<T extends Number> extends Items<T>`, `nums.items.length`, `nums.items[0]`, a store to it, and `for (Object o : nums.items)` on a `Nums<? super String>` cast the array to `Number[]` and throw for a `String[]`, although this is a `T[]`. Each array has a length and elements (§10.7, §15.10.4). For the loop the text is not clear: it assigns the array to a variable of its type (§14.14.2), where §5.2 permits a `ClassCastException`, but names heap pollution (§4.12.2) as its only cause, which is absent here. An assignment to an element throws for the cast of the array, too, before the store, as in `"a" + (((Integer[]) whole.items)[0] = ((Integer[]) whole.items)[1])` on a `Whole<? super Object>` with `class Whole<T extends Integer> extends Items<T>`, although its value is that of the variable (§15.26) and only the store checks the object (§15.26.1). `instanceof` for the value of an assignment to a field with the type `T` is `false` for an object that only the lower bound permits (§15.20.2). `javac` also refuses to store a `Mixed<? super Object>` with `class Mixed<T extends Red & Blue>` in an element of the type `Red & Blue`, that of `(c ? apples : berries)[0]`.
- Required `njavac` behavior: select `over(List<Integer>)` and `over(Number)`, and accept the call of `set`. A concatenation gives the text of the object, a `public` method that `Object` declares runs for it, a `static` member selected through it is used without a check of the object, an array of another class has its length and elements, and the value of an assignment is the stored object. The calls of `over(Number)` and `set` throw a `ClassCastException`, so that the program prints `List<Integer>`, `over` and `set`.
- Current `njavac` status: a field, parameter, result, local variable, created object or array, cast, and `instanceof` can have such a type. With classes from class files, the call of `set` compiles and throws the `ClassCastException`, also for an interface as the bound and for an assignment to a field, verified by compiler tests and by `CastOutsideBound` and `CastToInterfaceBound` in `corpus/divergences/`. `throw num` compiles, and the value of a `throw` statement is cast only to `Throwable` if a lower bound permits objects without the class of its bound, verified by compiler tests and by `ThrowThroughLowerBound`. The call that throws `IOException` needs a handler, and the `catch` clause for it compiles, verified by compiler tests and by `ThrownThroughLowerBound`. Both calls of `over` select the required method, verified by compiler tests and by `SelectedThroughLowerBound` in `corpus/divergences/`. So do such calls on the object of `num.new In()`, verified by compiler tests. The concatenations give the text, verified by compiler tests and by `ConcatenationThroughLowerBound`. The object is not cast for these calls and `static` members, verified by compiler tests and by `CalledThroughLowerBound`. The array is not cast to the class of its type for its length, its elements, and the loop, but an element is where its use needs the class. The same holds for the value of an assignment to an element, or to a field with the type `T` or `T[]`. An operand of a `?:` that can lack the class of its type is cast only to the class that the use of a field or method of the `?:` needs. If the lower bound can change the type of the `?:`, as `? super Object` does for `subs.items` and `new Twin[1]`, it returns `NJS1001`. This is verified by compiler tests and by `ArrayThroughLowerBound`, `StoredThroughLowerBound`, and `UsesThroughLowerBound`. `h.invokeExact(c ? q : null)` has the parameter `Object[]`, and the value is cast to it. `all(1)` throws an `ArrayStoreException`, and `put(texts, builder)` passes the `StringBuilder`, because the parameter has the type `Object` in the declaration. `num.value += "x"` throws a `ClassCastException`. All four are verified by such cases in `CastToDeclaredParameter` there. `m("x")` selects `m(int)` and throws a `ClassCastException` before the unboxing, verified by compiler tests and by the calls of `count` in `SelectedThroughLowerBound`. `each(List<? extends Number>)` is selected before `each(Object)` for a `List<String>` on a `Num<? super String>`, verified by the call of `each` in `SelectedThroughLowerBound`; the reference compiler selects `each(Object)`. `over("x")` on the `Raws<? super String>` selects `over(List<String>)`, verified by compiler tests. `m(null)` selects `m(G<T, ? super S>)` with one bound and is ambiguous with both, verified by compiler tests. `w()` has the type `List<String>`, verified by compiler tests and by `ResultThroughLowerBound` in `corpus/divergences/`. A class that inherits a method with the result `Num<? super Num<?>>` implements one with the result `Number`, and the bridge casts the result, verified by compiler tests and by `InheritedThroughLowerBound` there; the reference compiler refuses the class (§8.4.5). `Number n = num` and the `return` compile and throw a `ClassCastException`, unless the object is an instance of the class or interface, and such a store to an array element throws an `ArrayStoreException`, verified by compiler tests and by `AssignedThroughLowerBound` in `corpus/divergences/`. The cast checks nothing, `==` compiles, `instanceof` is true for each object if the cast widens, and `num.number += "x"` throws a `ClassCastException`, verified by compiler tests and by `CastThroughLowerBound` and `InterfaceCastThroughLowerBound` there. The ambiguous calls `over(1)`, `p(num)`, `two("x")` and `m(integer)` return `NJS0001`. The other calls and conditionals named above return `NJS1001`, and so do calls with a value whose type is not known completely and could hide such a lower bound, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture). Parameterized types in source, Generic declarations, Captured type variables and least upper bounds, and Rare calls through lower bounds in [Roadmap](ROADMAP.md) replace the refusals by the required selections.

#### Raw Type Above a Bound of a Type Variable Not Used (JLS 25 §4.10.2, §5.1.10, §5.2, §5.3)

- OpenJDK JBS: None confirmed.
- Specification rule: the capture of `? extends String` for a type parameter with the raw bound `Comparable` is a type variable with the bound `String & Comparable` (JLS 25 §5.1.10). A type variable is a direct subtype of each type in its bound (§4.10.2), and so of raw `Comparable`. An unchecked conversion to `Comparable<Integer>` can follow (§5.3). The chain of these conversions has only one parameterized type. The class `String` has the supertype raw `Comparable` only through `Comparable<String>`, so that a chain from there has two that are not in the subtype relation, and `Comparable<Integer>` is not reached.
- Minimal reproducer (`RawBoundDropped.java`):

```java
public class RawBoundDropped {
    static class Sorter<T extends Comparable> {
        T first() { return null; }
    }
    static String over(Comparable<Integer> value) { return "Comparable<Integer>"; }
    static String over(Object value) { return "Object"; }
    static String call(Sorter<? extends String> sorter) {
        return over(sorter.first());
    }
    public static void main(String[] args) {
        System.out.println(call(new Sorter<String>()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all RawBoundDropped` prints `Object`. It drops the raw bound also for an array of the type variable. For `over(String)` beside `over(Comparable<Integer>)`, both methods apply to `sorter.first()` and neither is more specific (§15.12.2.5), so the call is ambiguous, but `javac` selects `over(String)`.
- Same rule with a lower bound: on a `Sorter<? super String>` with an instance method `over(Comparable<Integer>)` beside `over(Object)`, `over("x")` selects `over(Object)` in `javac`, although `String` is a subtype of the type variable and that of raw `Comparable`. With `class C<A extends List, B extends A>` and `class Ints extends ArrayList<Integer>`, the same holds for `over(List<String>)` with an `Ints` on a `C<? super List, ? super Ints>`, where the second type variable leads to the first one, and that to raw `List`.
- Same rule with a wildcard in the bound: raw `Comparable` is a direct supertype of `Comparable<?>`, too (§4.10.2). For a value of the type variable of a `Holder<?>` with `class Holder<T extends Comparable<?>>`, the chain has the parameterized types `Comparable<?>` and `Comparable<Integer>`, and the second one is a subtype of the first one, so that `over(Comparable<Integer>)` applies. `javac` selects `over(Object)`, also for `over("x")` on a `Holder<? super String>` that has both methods. It refuses the assignment of the first value to a field of the type `Comparable<Integer>` (§5.2).
- Required `njavac` behavior: select `over(Comparable<Integer>)`, or `over(List<String>)`, in these cases, accept the assignment, and return `NJS0001` for the ambiguous call.
- Current `njavac` status: with classes from class files, the first case selects the required method, verified by compiler tests and by `RawBoundBesideAnother` in `corpus/divergences/`, and so do the cases with a lower bound or a wildcard in the bound. The assignment is accepted, verified by compiler tests and by `AssignedThroughRawBound`. The ambiguous call returns `NJS0001`, verified by compiler tests.

#### Bound of a Wildcard Not Used Beside a Captured Type Variable (JLS 25 §4.10.2, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: the capture of `? extends B` for a type parameter with a bound `U` is a type variable whose bound is `glb(B, U)`, the intersection type `B & U` (JLS 25 §5.1.10). A type variable is a subtype of each type in its bound (§4.10.2), and so a subtype of `B`, also if `U` names another captured type variable.
- Minimal reproducer (`VariableHidesBound.java`):

```java
import java.util.function.Supplier;

public class VariableHidesBound {
    static class Pair<A extends Supplier<?>, B extends A> {
        B second() { return null; }
    }
    static String take(Supplier<String> supplier) { return "Supplier"; }
    static String take(Object object) { return "Object"; }
    static String call(Pair<?, ? extends Supplier<String>> pair) {
        return take(pair.second());
    }
    public static void main(String[] args) {
        System.out.println(call(new Pair<Supplier<String>, Supplier<String>>()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all VariableHidesBound` prints `Object`. It rejects `Supplier<String> supplier = pair.second();` with `error: incompatible types: CAP#1 cannot be converted to Supplier<String>`, although its message lists `Supplier<String>` in the bound of `CAP#1`.
- Required `njavac` behavior: select `take(Supplier<String>)`, and accept the assignment.
- Current `njavac` status: follows the specification for classes from class files, verified by compiler tests. As the type of a field, parameter, result, local variable or cast, after `instanceof`, or in that of a created object or array, `Pair<?, ? extends Supplier<String>>` returns `NJS1001` (see [Known Issues](KNOWN-ISSUES.md#types-with-two-parameterizations-of-one-class-in-a-capture)).

#### `?` Taken as the Type Argument `? extends B` With the Bound of the Type Parameter (JLS 25 §4.5.1, §4.10.2)

- OpenJDK JBS: None confirmed.
- Specification rule: with `class Q<T extends Number>`, `Q<?>` and `Q<? extends Number>` are subtypes of each other through capture (JLS 25 §4.10.2), but they are not the same type. Only the type `X` itself is contained in the type argument `X` (§4.5.1), so `List<Q<?>>` is no subtype of `List<Q<? extends Number>>`.
- Minimal reproducer (`BoundAsWildcard.java`):

```java
import java.util.*;

public class BoundAsWildcard {
    static class Q<T extends Number> { }
    static String over(Object o) { return "Object"; }
    static String over(List<Q<? extends Number>> l) { return "List<Q<? extends Number>>"; }
    static void only(List<Q<? extends Number>> l) { }
    static void test(List<Q<?>> l) {
        System.out.println(over(l));
        only(l);
    }
    public static void main(String[] args) { test(null); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all BoundAsWildcard` prints `List<Q<? extends Number>>`. It also takes the methods `m(Q<?>)` and `m(Q<? extends Number>)` of two interfaces as one signature, so that a class can inherit both and a call of `m` is accepted. `njavac` returns `NJS0001` for the call, because it is ambiguous (§15.12.2.5). `javac` also accepts a method with the result `List<Q<?>>` that overrides one with the result `List<Q<? extends Number>>` (§8.4.5), accepts a call of `v()` that inherits both results, and selects `m(List<Q<?>>)` before `m(Collection<Q<? extends Number>>)` for `null`. It accepts the assignment of a `List<Q<?>>` to a field of the type `List<Q<? extends Number>>` (§5.2), for which `njavac` returns `NJS0001`.
- Required `njavac` behavior: select `over(Object)`, and reject the call of `only` with `NJS0001`.
- Current `njavac` status: implemented for classes from class files, verified by compiler tests and a corpus program. The compiler tests cover the invalid call.

#### Members Above a Non-Generic Superclass of a Raw Type Erased (JLS 25 §4.8)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §4.8 gives a raw type the erasures of its supertypes. A class without type parameters is its own erasure, so its supertypes are the ones that it declares (§4.10.2) and the members keep their types, as Example 4.8-2 states for "members inherited from a non-generic supertype".
- Minimal reproducer (`RawThroughPlain.java`):

```java
class Base<T> { T value; T get() { return value; } }
class Mid extends Base<String> { }
class Low<T> extends Mid { }
public class RawThroughPlain {
    static void f(Object o) { System.out.println("object"); }
    static void f(String s) { System.out.println("string"); }
    public static void main(String[] args) {
        Low low = new Low();
        f(low.get());
        f(low.value);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `object` twice. With `Mid` as the type of the variable it prints `string` twice. It also refuses `names instanceof ArrayList<String>` for a raw `Names` with `interface Texts extends List<String>` and `interface Names<T> extends Texts`, which is valid, because the raw type is a `List<String>` (§15.20.2), observed with library classes. In the same way it refuses `low.new Part<Integer>(4)` for an inner class `Part<S>` of `Base<T>` with "improperly formed type, type arguments given on a raw type". §4.8 forbids type arguments only if `Base` is raw in `Low`, and it is a `Base<String>` there. It refuses the type `Low.Part<Integer>` for the same reason, and takes an inner class `In` of `Base<T>` in `Low.In` as raw without a message, so that `f(x.get())` can select another method.
- Same cause for the supertypes of a class: the raw `ScheduledFuture` is a `Comparable<Delayed>`, because `Delayed` has no type parameters. `javac` refuses a class that implements the raw `ScheduledFuture` and declares `compareTo(Delayed)`, and accepts one with `compareTo(Object)`, which has the erased parameter of a method that it does not override (§8.4.8.3). It accepts `abstract class X implements ScheduledFuture, Comparable` with raw types, although these are a parameterization and the raw type of one interface (§8.1.5). It accepts the assignment of a value of a class that implements only the raw `ScheduledFuture` to a `Comparable<String>`, although no chain of conversions leads there (§5.2). With `class Integers implements M<Integer>`, `class Plain<T> extends Integers` and a `default` method `m(T)` of `M<T>`, a class that extends the raw `Plain` and declares `m(Integer)` gets no bridge, so that a call through `M<Integer>` runs the method of `M`.
- Required `njavac` behavior: give the members of `Base<String>` their types with `String`, so that the program prints `string` twice.
- Current `njavac` status: members of class files have these types, verified by compiler tests and, in `corpus/divergences/`, by `ArgumentsBelowPlainClass` for the created object and `RawScheduledFuture` for a source class. The program itself needs Generic declarations in [Roadmap](ROADMAP.md).

#### `null` Operand of `?:` Classified as Numeric or Boolean (JLS 25 §15.25, §15.25.3, §5.2)

- OpenJDK JBS: None confirmed.
- Specification rule: under JLS 25 §15.25, a conditional is numeric (boolean) only if both operands are numeric (boolean) expressions. `null` is neither, since its type does not convert to a numeric type or to `boolean`, so `c ? i : null` with an `Integer i` is a reference conditional. In an assignment context, §15.25.3 converts each operand to the target type, and `null` does not convert to `int` (§5.2). A conditional with such an operand is not numeric either, so `c ? (d ? i : null) : 3` also is a reference conditional, whose operands convert to `Integer` one by one.
- Minimal reproducers (`UnboxedNullOperand.java` and `NestedNullOperand.java`):

```java
public class UnboxedNullOperand {
    public static void main(String[] args) {
        Integer i = 1;
        int x = args.length == 0 ? i : null;
        System.out.println(x);
    }
}
```

```java
public class NestedNullOperand {
    static Integer pick(int n) {
        return n == 0 ? 1 : n == 1 ? null : (Integer) 3;
    }

    public static void main(String[] args) {
        System.out.println(pick(0));
        System.out.println(pick(1));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts `UnboxedNullOperand.java`, which prints `1`, and throws `NullPointerException` at the assignment if the condition is false. `NestedNullOperand.java` compiles, prints `1`, and throws `NullPointerException` in `pick(1)`, because the inner conditional is unboxed.
- Required `njavac` behavior: reject `UnboxedNullOperand.java` with `NJS0001`, and print `1` and `null` for `NestedNullOperand.java`.
- The same classification changes the method that a call selects: `select(n == 0 ? 1 : n == 1 ? null : (Integer) 1)` with `select(int)` and `select(Integer)` selects `select(int)` under `javac`, although a reference conditional with a `null` operand does not convert to `int` (§15.12.2.2, §15.12.2.3).
- Current `njavac` status: implemented (`UnboxedNullOperand.java`, `NestedNullOperand.java`, and `NullOperandOfArgument.java` in `corpus/divergences/`).

#### Method Preferred by Its Result Without a Subsignature (JLS 25 §15.12.2.5, §8.4.2)

- OpenJDK JBS: None confirmed.
- Specification rule: if all maximally specific methods are `abstract` or `default` and have override-equivalent signatures, one can be selected only if its signature is a subsignature of that of each other one, and its result can take the place of theirs (JLS 25 §15.12.2.5). A signature is a subsignature of another one if both are equal, or if it is the erasure of the other one (§8.4.2). For a value with `? super Object`, `name(Object)` is a subsignature of `name(T)`, but not the other way round. The result `Object` cannot take the place of `String`: it is no subtype, and not the erasure (§8.4.5).
- Minimal reproducers (`ResultWithoutSubsignature.java` and `RawResultOfSubsignature.java`, with one library class):

```java
package preferred;

import java.util.ArrayList;
import java.util.List;

public class Named {
    public interface Typed<T> {
        String name(T item);

        List<String> names(T item);
    }

    public interface Plain {
        Object name(Object item);

        @SuppressWarnings("rawtypes")
        List names(Object item);
    }

    public interface Both<T> extends Typed<T>, Plain {}

    static class All implements Both<Object> {
        public String name(Object item) {
            return "name";
        }

        public List<String> names(Object item) {
            return new ArrayList<String>(List.of("name"));
        }
    }

    public static Both<? super Object> of() {
        return new All();
    }
}
```

```java
import preferred.Named;

public class ResultWithoutSubsignature {
    static void name() {
        Named.of().name("a");
    }
}
```

```java
import preferred.Named;

public class RawResultOfSubsignature {
    static String kind(Object value) {
        return "Object";
    }

    static String kind(String value) {
        return "String";
    }

    public static void main(String[] args) {
        System.out.println(kind(Named.of().names("a").get(0)));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts `ResultWithoutSubsignature.java`, and the call has the type `String`. `RawResultOfSubsignature.java` compiles and prints `String`, because the call has the type `List<String>` of `names(T)`. It also accepts `List<T> name(T)` beside `List<?> name(Object)`, and `List<Object> w(T)` beside `List<? super Object> w(Object)`.
- Required `njavac` behavior: reject `ResultWithoutSubsignature.java` as ambiguous with `NJS0001`. In `RawResultOfSubsignature.java`, select `names(Object)`, whose raw result `List` can take the place of `List<String>` (§8.4.5), and print `Object`.
- Current `njavac` status: implemented (`ResultWithoutSubsignature` and `RawResultOfSubsignature` in `corpus/divergences/`).

#### Lower Bound Compared in Place of a Captured Type Variable (JLS 25 §15.12.2.5, §4.10.2, §4.5.2)

- OpenJDK JBS: None confirmed.
- Specification rule: the parameters of a method of a value with wildcards have the captured type variables as their types (JLS 25 §4.5.2). A method is more specific than another one if its parameter types are subtypes of those of the other one (§15.12.2.5). A type variable is a subtype of the types in its bound, and a supertype of its lower bound (§4.10.2). For `? super Integer`, the type variable is therefore no subtype of `Number`, and `Integer` is a subtype of the type variable.
- Minimal reproducers (`LowerBoundBesideNumber.java` and `LowerBoundAsParameter.java`, each with a library class):

```java
package capture;

public class Picker<T> {
    public static Picker<? super Integer> of() {
        return new Picker<Integer>();
    }

    public String single(T item) {
        return "T";
    }

    public String pick(T item) {
        return "T";
    }

    public String pick(Number item) {
        return "Number";
    }
}
```

```java
import capture.Picker;

public class LowerBoundBesideNumber {
    public static void main(String[] args) {
        Integer five = 5;
        System.out.println(Picker.of().single(five));
        System.out.println(Picker.of().pick(five));
    }
}
```

```java
package capture;

public class Chooser<T> {
    public static Chooser<? super Integer> of() {
        return new Chooser<Number>();
    }

    public String pick(T item) {
        return "T";
    }

    public String pick(Integer item) {
        return "Integer";
    }
}
```

```java
import capture.Chooser;

public class LowerBoundAsParameter {
    public static void main(String[] args) {
        Integer five = 5;
        System.out.println(Chooser.of().pick(five));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts `LowerBoundBesideNumber.java`, which prints `T` twice, and refuses `LowerBoundAsParameter.java` with `error: reference to pick is ambiguous`. All observed calls fit one rule: to ask whether a method with a parameter `T` is more specific, `javac` uses the lower bound in its place, or the null type if there is none. So `pick(T)` is also selected before `pick(Comparable<?>)` for `? extends Number` and the argument `null`. In the other direction, and for `T[]` and `T...`, it uses the type variable.
- Required `njavac` behavior: refuse the call of `pick` in `LowerBoundBesideNumber.java` with `NJS0001`, and print `Integer` for `LowerBoundAsParameter.java`.
- Current `njavac` status: implemented for classes on the class path (the two programs in `corpus/divergences/`).

#### Members of Only One Parameterization of an Interface for a Captured Type Variable (JLS 25 §4.4, §4.9, §9.3, §9.4.1, §15.12.2.5)

- OpenJDK JBS: None confirmed.
- Specification rule: with `class Tree<T extends Cell<T>>` and `interface Leaf extends Cell<Leaf>`, the capture of a `Tree<? extends Leaf>` has a type variable with the bounds `Leaf` and `Cell` of itself (JLS 25 §5.1.10). It has the members of the interface that both bounds induce (§4.4, §4.9). That one inherits a method of `Cell` from each bound, with the type arguments of each, unless a method of `Leaf` overrides the declaration (§9.4.1). The type variable is a proper subtype of `Leaf`, so for `null` the method with the parameter of the type variable is the most specific one (§15.12.2.5).
- Minimal reproducer (`TwoParameterizations.java`):

```java
public class TwoParameterizations {
    static class Pack<T> { }
    interface Cell<T> { default Pack<T> of(T value) { return new Pack<>(); } }
    interface Leaf extends Cell<Leaf> { }
    static class Tree<T extends Cell<T>> { T top; }
    static String over(Pack<Leaf> pack) { return "Pack<Leaf>"; }
    static String over(Object value) { return "Object"; }
    public static void main(String[] args) {
        Tree<Leaf> leaf = new Tree<>();
        leaf.top = new Leaf() { };
        Tree<? extends Leaf> tree = leaf;
        System.out.println(over(tree.top.of(null)));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all TwoParameterizations` prints `Pack<Leaf>`. It takes the methods of `Cell` only with the type argument of the first bound, also if their signatures are not override-equivalent: with an overload `of(Object...)` in `Cell`, a call `of(5)` for the bounds `Leaf` and `Cell<Integer>` and a call `of("x")` for the bounds `Cell<Integer>` and `Cell<String>` select that overload, although `of(T)` is applicable without variable arity (§15.12.2.2). It does the same for a method `Pack<T> all(T... values)` that is called without arguments. It accepts a call of a method `List<T> peers()` of `Cell`, for which neither result can take the place of the other, as for `T get()` with the bounds `Cell<Integer>` and `Cell` of the type variable itself, and takes the constant of `Leaf` where `Leaf` and `Cell` declare one with the same name (§9.3), although both uses are ambiguous. If `Leaf` and `T` give a type parameter that the method throws different classes, it requires a handler for the exception of `Leaf`, also where only the method of the other bound is selected.
- Required `njavac` behavior: print `Object`, and refuse the ambiguous uses. A call throws what the clauses of the selected methods permit (§15.12.2.5).
- Current `njavac` status: with classes from class files, `of(null)` and `all()` have the required type, verified by compiler tests and by `SelectedByInterfaceBounds` in `corpus/divergences/`. The calls `of(5)` and `of("x")` select `of(T)`, verified by executed comparisons. The ambiguous uses return `NJS0001`, verified by compiler tests and by `ResultOfInterfaceBounds` and `ConstantOfInterfaceBounds` there. The exceptions are those of the selected methods, verified by compiler tests. If `Leaf` is a class, or the bound of `T` is raw or has a wildcard, such a call returns `NJS1001`, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture).

#### Members of a Class That Only a Lower Bound Makes a Supertype Ignored (JLS 25 §4.4, §4.9, §4.10.2, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: `hold.duo` has the type `Duo<? extends Own, ? super Own>`. In its capture, `Own` is a subtype of the second type variable (JLS 25 §4.10.2), which is a subtype of its bound `Base` (§5.1.10). So `Base` is the most specific class of which the bound `Own` is a subtype, and the class that the bounds of the first type variable induce extends it (§4.9). The value has the method `over(String)`, which applies without variable arity (§15.12.2.2).
- Minimal reproducer (`LowerBoundMembers.java`):

```java
public class LowerBoundMembers {
    static class Base {
        String over(String s) { return "String"; }
    }
    interface Extra { }
    interface Own extends Extra {
        default String over(Object... values) { return "Object..."; }
    }
    static class Duo<T extends Extra, U extends Base> { T value; }
    static class Hold<X> { Duo<? extends Own, ? super X> duo; }
    static class Impl extends Base implements Own { }
    public static void main(String[] args) {
        Hold<Own> hold = new Hold<>();
        Duo<Own, Base> duo = new Duo<>();
        duo.value = new Impl();
        hold.duo = (Duo) duo;
        System.out.println(hold.duo.value.over("x"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `Object...`.
- Required `njavac` behavior: print `String`.
- Same cause, observed in the same way: `equals("x")` with a method `equals(String)` in `Base` runs `Object.equals`. A field that `Base` and `Own` both declare is read from `Own`, although it is ambiguous (§15.11.1), and one that only `Base` has is refused. With `String arr(String[])` in `Base`, and `arr(String...)` and `arr(Object...)` in `Own`, `arr("x", "y")` selects `arr(String...)`, which the value does not inherit (§8.4.8). With `class Trio<T extends S, U extends D, V extends S>` and the unrelated classes `S` and `D`, `over("x")` on the value of a `Trio<? extends Own, ? super Own, ? super D>` runs `S.over(Object)`, although `D` is the most specific class and has no such method.
- Current `njavac` status: with classes from class files, returns `NJS1001` for each of these uses, verified by executed comparisons, by compiler tests for the calls of `over` and `equals`, and by `ClassThroughLowerBound` in `corpus/unsupported/`. Captures outside the expression of the use do not count (see [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture)).

#### Members of a Bound Taken Instead of Those of the Class That Extends It (JLS 25 §4.4, §4.9, §8.4.8)

- OpenJDK JBS: None confirmed.
- Specification rule: the members of a type variable are those of the class that its bounds induce (JLS 25 §4.4, §4.9). That class extends `C<String[]>`. It inherits the concrete `m(String[])` and therefore not the `default` method `m(String...)` of `I`, which has the same signature (§8.4.8). The erasure of the signature is enough, too (§8.4.2), as for `m(T)` of a `C<List>` beside `m(List<String>)` of `I`. Of the methods that it has, only `m(Object...)` applies to a `String` (§15.12.2.4). A value of the type `C<String[]>` itself has the method of `I`, too, because the declaration of `C` inherits it (§4.5.2).
- Minimal reproducer (`InducedClassMembers.java`):

```java
public class InducedClassMembers {
    interface I {
        default String m(String... values) { return "I"; }
    }
    static class C<T> implements I {
        public String m(T value) { return "T"; }
        public String m(Object... values) { return "Object..."; }
    }
    static class Box<X extends I> { X value; }
    public static void main(String[] args) {
        Box<C<String[]>> exact = new Box<>();
        exact.value = new C<>();
        Box<? extends C<String[]>> box = exact;
        System.out.println(box.value.m("a"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `I`.
- Required `njavac` behavior: print `Object...`.
- Current `njavac` status: with classes from class files, selects `m(Object...)`, also with `class Box<X>`, verified by executed comparisons, compiler tests and `UninheritedMethodOfBound` in `corpus/divergences/`. A call that only the missing method fits returns `NJS0001`, while the reference compiler runs that method: `only("a", "b")` if `I` has `default String only(String... values)` and `C` has `String only(T value)`.

#### `static` Method of an Interface Selected on a Value of a Type Variable (JLS 25 §4.4, §4.9, §9.4.1, §15.12.2)

- OpenJDK JBS: None confirmed.
- Specification rule: the interface that the bounds `Sub` and `Top` induce (JLS 25 §4.9) does not inherit the `static` method of `Sub` (§9.4.1). The value has only `over(Object)`, which applies.
- Minimal reproducer (`StaticBesideInherited.java`):

```java
public class StaticBesideInherited {
    interface Top {
        default String over(Object value) { return "Object"; }
    }
    interface Sub extends Top {
        static String over(String value) { return "String"; }
    }
    static class Box<T extends Top> { T value; }
    public static void main(String[] args) {
        Box<Sub> exact = new Box<>();
        exact.value = new Sub() { };
        Box<? extends Sub> box = exact;
        System.out.println(box.value.over("x"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `illegal static interface method call`.
- Required `njavac` behavior: print `Object`.
- Current `njavac` status: with classes from class files, refuses the call with `NJS0001`, too, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture).

#### Array of Another Bound Than the Leftmost One of a Captured Type Variable (JLS 25 §5.1.10, §4.6, §15.12.4.2)

- OpenJDK JBS: None confirmed.
- Specification rule: the capture of `? extends Runnable` for a type parameter with the bound `Comparable<T>` has the bound `Runnable & Comparable<T>` (JLS 25 §5.1.10). The erasure of a type variable is that of its leftmost bound (§4.6), and a call with variable arity creates an array of the erased parameter type (§15.12.4.2).
- Minimal reproducer (`ArrayOfLeftmostBound.java` with a library class):

```java
package capture;

public class Sorter<T extends Comparable<T>> {
    public static Sorter<? extends Runnable> of() {
        return new Sorter<Task>();
    }

    @SafeVarargs
    public final String component(T... items) {
        return items.getClass().getComponentType().getName();
    }

    static final class Task implements Runnable, Comparable<Task> {
        public void run() {}

        public int compareTo(Task other) {
            return 0;
        }
    }
}
```

```java
import capture.Sorter;

public class ArrayOfLeftmostBound {
    public static void main(String[] args) {
        System.out.println(Sorter.of().component());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` creates a `Comparable[]`, and the program prints `java.lang.Comparable`. The observed arrays for interfaces fit an order by their depth in the hierarchy and then by their names: `? extends AutoCloseable` gives an `AutoCloseable[]`. The bound of the wildcard is left out if a declared one is a subtype of it, so `? extends Collection<String>` for `T extends List<String>` gives a `List[]`. For the same reason a `Near<int[], ? extends Cloneable>` with `class Near<A, T extends A>` gives an `int[][]`. For `?` and `T extends Runnable & Comparable<T>`, and for `? extends AutoCloseable` and a type parameter whose bound is another one with several bounds, `javac` creates an `Object[]`.
- The cast of an operand of a `?:` to its type is wrong for a correct array, too: with `class Nums<T extends Number>`, `T[] all(T... items)` and a `Nums<? extends Runnable> nums`, `(c ? nums.all(null, null) : new Runnable[1]).length` throws a `ClassCastException`, because `javac` creates a `Number[]` and casts it to `Runnable[]`. `njavac` prints 2, because `length` needs no class of the elements.
- Required `njavac` behavior: create a `Runnable[]` in each case with `Runnable` as the leftmost bound, unless the descriptor has a class such as `Number`, a `Collection[]` for `? extends Collection<String>`, a `Cloneable[]` for the `Near`, and an `AutoCloseable[]` in the last case. A cast of the array to the erased type of the parameter in the called method, as after `items.clone()`, can then throw a `ClassCastException`, as it does with `javac` for `? extends AutoCloseable` and `T extends Comparable<T>`.
- The bound that counts must be accessible (§15.12.3). For `? extends Runnable` and `T extends Hidden` with an inaccessible interface `Hidden`, `javac` therefore refuses a call that `njavac` accepts.
- Same cause for `getClass()`: the call on a value of the type `T` of a `Held<? extends Runnable>` with `class Held<T extends Comparable<T>>` has the type `Class<? extends Comparable>` with `javac`, so a call with it selects a `kind(Object)` and not a `kind(Class<? extends Runnable>)`. The type argument is the erasure of the upper bound (§4.3.2, §15.12.1). §4.6 permits two readings, `Runnable` and `Runnable & Comparable<T>`, and `kind(Class<? extends Runnable>)` is the right method with both. `njavac` returns `NJS1001` (`corpus/unsupported/ClassOfLeftmostBound`, see [Known Issues](KNOWN-ISSUES.md#conversions-and-comparisons-between-parameterizations-not-refused)).
- Current `njavac` status: the arrays are implemented for classes on the class path (`corpus/divergences/ArrayOfLeftmostBound`).

#### Specificity of Variable Arity Methods With More Parameters (JLS 25 §15.12.2.5)

- OpenJDK JBS: None confirmed.
- Specification rule: for `k` arguments, `m1` is more specific than `m2` if its first `k` variable arity parameter types are subtypes of those of `m2`. Only if `m2` has `k + 1` parameters, the type `k + 1` counts as well. For `m(1)`, `m(int, Object...)` is therefore more specific than `m(int...)`, and not the other way round, as `int` is no subtype of `Object`. With `m(int, long...)` and `m(int...)`, each is more specific than the other, so the call is ambiguous. The most specific method is the only one than which no other is strictly more specific. As the relation is not transitive, that need not be a method that is more specific than all others.
- Minimal reproducers (`SpecificFixedPart.java` and `SpecificBothWays.java`):

```java
public class SpecificFixedPart {
    static String m(int first, Object... rest) {
        return "int, Object...";
    }

    static String m(int... all) {
        return "int...";
    }

    public static void main(String[] args) {
        System.out.println(m(1));
    }
}
```

```java
public class SpecificBothWays {
    static String m(int first, long... rest) {
        return "int, long...";
    }

    static String m(int... all) {
        return "int...";
    }

    public static void main(String[] args) {
        System.out.println(m(1));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` refuses `SpecificFixedPart.java` with `error: reference to m is ambiguous`, and accepts `SpecificBothWays.java`, which prints `int...`. Both results follow if the type `k + 1` counts whichever of the two methods has it. With a third method `m(long, long...)`, `javac` also refuses `SpecificOfThree.java`, where only `m(int, Object...)` is maximally specific, and accepts `SpecificBesideThird.java`, where `m(int...)` and `m(int, double...)` are more specific than each other.
- Required `njavac` behavior: select `m(int, Object...)` in `SpecificFixedPart.java` and `SpecificOfThree.java`, and refuse the other two with `NJS0001`.
- Current `njavac` status: implemented (the four programs in `corpus/divergences/`).

#### Numeric and Boolean Operands of `?:` Classified Together (JLS 25 §15.25, §15.25.3, §15.12.2.2)

- OpenJDK JBS: None confirmed.
- Specification rule: under JLS 25 §15.25, a conditional with a numeric and a boolean operand is a reference conditional. As an argument it is compatible with a parameter type if each operand is (§15.25.3), so `select(c ? 1 : true, i)` applies to no method with a reference type as first parameter by strict invocation (§15.12.2.2), as for `select(c ? 1 : "a", i)`.
- Minimal reproducer (`MixedOperandsOfArgument.java`):

```java
public class MixedOperandsOfArgument {
    static String select(Object o, Integer i) {
        return "Object, Integer";
    }

    static String select(Comparable c, int i) {
        return "Comparable, int";
    }

    public static void main(String[] args) {
        Integer i = 1;
        System.out.println(select(args.length == 0 ? 1 : true, i));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts the program and selects `select(Object, Integer)`. With `"a"` in place of `true`, it reports `error: reference to select is ambiguous`.
- Required `njavac` behavior: report the ambiguity with `NJS0001` in both cases. Both methods apply by loose invocation, and neither is more specific (§15.12.2.5).
- Current `njavac` status: implemented (`corpus/divergences/MixedOperandsOfArgument.java`).

#### Context-Dependent `?:` Classification With Wrapper-Bounded Type Variables (JLS 25 §15.25)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.25 classifies each conditional expression as boolean (§15.25.1), numeric (§15.25.2), or reference (§15.25.3) solely from its second and third operands, independent of the enclosing context. Treating the exact same expression as numeric/boolean under `var` and reference under `Object` (and ambiguous in overload resolution) is an unconditional contradiction of §15.25.
- Minimal reproducers (`CondTVar.java` and `CondTVarPrint.java`):

```java
public class CondTVar {
    static <T extends Byte> String fbVar(boolean b, T t) {
        try { var v = b ? t : 1; byte eb = v; return String.valueOf(eb); }
        catch (NullPointerException e) { return "NPE"; }
    }
    static <T extends Byte> String fbObj(boolean b, T t) {
        Object o = b ? t : 1;
        return String.valueOf(o);
    }
    static <T extends Boolean> String fboolVar(boolean b, T t) {
        try { var v = b ? t : true; return String.valueOf(v); }
        catch (NullPointerException e) { return "NPE"; }
    }
    static <T extends Boolean> String fboolObj(boolean b, T t) {
        Object o = b ? t : true;
        return String.valueOf(o);
    }
    public static void main(String[] args) {
        System.out.println(fbVar(true, null) + " " + fbObj(true, null) + " " + fboolVar(true, null) + " " + fboolObj(true, null));
    }
}
```

```java
class CondTVarPrint {
    static <T extends Character> void f(boolean b, T t) { System.out.println(b ? t : 65); }
    static <T extends Boolean> void g(boolean b, T t) { System.out.println(b ? t : true); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `CondTVar.java` compiles with exit `0` and prints `NPE null NPE null` (`var` unboxes `null` while `Object` assignment preserves `null` without unboxing); `CondTVarPrint.java` fails with `error: reference to println is ambiguous` on both calls (`println(double)` vs `println(Object)`, and `println(boolean)` vs `println(Object)`). With `class Num<T extends Integer>` and a `Num<? super Integer> n`, the target `Object` does not preserve the operand if that is the field, an assignment to it, or an update of it: `Object o = c ? n.v : 2.5` stores a `Double`. With the method call `n.get()` as the operand it stores the `Integer`.
- Required `njavac` behavior: classify `?:` identically regardless of enclosing context as a reference conditional: only a type with an unboxing conversion is convertible to a numeric type (§5.1.8), and a type variable has none. `CondTVar.java` returns `NJS0001` at `byte eb = v`; without that variable it prints `null null null null`. `CondTVarPrint.java` returns `NJS0001`, as with the reference compiler.
- Current `njavac` status: implemented for values of library types whose type is a type variable of a capture, verified by compiler tests and by executed programs: with a target, each operand converts on its own. Without one, the `?:` returns `NJS1001` if one operand has a type variable with a wrapper class as its bound, and the other one such a type variable, a primitive type, or a wrapper class. Type variables of the source follow with Generic declarations, and the program `CondTVar.java` with Invocation inference and local types, in [Roadmap](ROADMAP.md).

#### `@PolymorphicSignature` Poly `cond ? null : null` Emits `Ljava/lang/Void;` Contradicting Poly Target Typing (JLS 25 §15.12.2.2, §15.12.2.4, §15.12.3, §15.25.3, §15.28.1)

- OpenJDK JBS: None confirmed.
- Specification rule: under JLS 25 §15.2 and §15.8.5, both `null` and parenthesized `(null)` are standalone expressions of the `null` type (§4.1, which has no JVMS 25 §4.3.2 field descriptor) and never receive a target type; §15.12.3 encodes the `null` literal as `Ljava/lang/Void;`, and parenthesized `(null)` likewise encodes as `Ljava/lang/Void;` via §15.8.5 parenthesis transparency and the absence of a JVMS 25 §4.3.2 field descriptor for the `null` type. In contrast, `cond ? null : null` (§15.25.3) and `switch (k) { default -> null; }` (§15.28.1) are poly expressions in invocation contexts against `MethodHandle.invokeExact(Object...)` and `VarHandle.set(Object...)`: strict fixed-arity invocation (§15.12.2.2) targets a 1-argument poly expression with `Object[]` (`[Ljava/lang/Object;`) and variable-arity invocation (§15.12.2.4) targets a 2-argument poly expression with `Object` (`Ljava/lang/Object;`). Target-typing poly `switch (k) { default -> null; }`, `cond ? new String[0] : null`, and `cond ? "a" : "b"` while emitting `Ljava/lang/Void;` for poly `cond ? null : null` in both 1-argument and 2-argument positions is an unconditional internal contradiction on poly reference conditionals. `cond ? i : null` with an `Integer i` is one, too, because `null` is no numeric expression (§15.25).
- Minimal reproducer (`PolySigNull.java`):

```java
import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;
class PolySigNull {
    static void test(MethodHandle mh, VarHandle vh, boolean cond, int k) throws Throwable {
        mh.invokeExact(null);
        mh.invokeExact((null));
        mh.invokeExact(cond ? null : null);
        mh.invokeExact(switch (k) { default -> null; });
        vh.set(null, cond ? null : null);
        vh.set(null, switch (k) { default -> null; });
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings. For 1-argument `switch (k) { default -> null; }`, it emits `MethodHandle.invokeExact:([Ljava/lang/Object;)V` (consistent with strict fixed-arity target `Object[]`, matching `cond ? new String[0] : null` and `switch` arms containing `new String[0]` and `null`), while 2-argument `VarHandle.set` emits `(Ljava/lang/Void;Ljava/lang/Object;)V` (matching `cond ? "a" : "b"` -> `Ljava/lang/Object;`). In contrast, `cond ? null : null` emits `Ljava/lang/Void;` in both 1-argument and 2-argument positions alongside standalone `null` and `(null)` (three `MethodHandle.invokeExact:(Ljava/lang/Void;)V` calls plus `VarHandle.set:(Ljava/lang/Void;Ljava/lang/Void;)V`). With an `Integer i`, `vh.set(null, cond ? i : null)` likewise emits `Ljava/lang/Integer;` for the conditional; a `VarHandle` with exact invocation behavior shows the difference.
- Required `njavac` behavior: encode standalone null-typed arguments (`null` and `(null)`) as `Ljava/lang/Void;` per JLS 25 §15.8.5 and §15.12.3, and apply uniform invocation target typing to poly `cond ? null : null`, `cond ? i : null`, and `switch (k) { default -> null; }`: `Object[]` for a sole argument that converts to it (§15.12.2.2), otherwise `Object` (§15.12.2.4). Only the wording of §15.28.1 for `switch` awaits confirmation (see Verification Limits).
- Current `njavac` status: writes `Object`, or `Object[]` for a sole argument that converts to it, for a conditional with `null` operands, also for `cond ? i : null`; verified by compiler tests on `VarHandle`. The `switch` arguments need Switch expressions in [Roadmap](ROADMAP.md).

#### Cast of a `@PolymorphicSignature` Call to an Interface Not Tested (JLS 25 §15.12.3, §5.1.6.3, §5.5)

- OpenJDK JBS: None confirmed.
- Specification rule: for the operand of a cast, the erasure of the cast type is only the compile-time result, which the descriptor has. The call itself has the return type of the invocation type, here `Object` (JLS 25 §15.12.3, last paragraph). So the cast narrows from `Object`, and the value is tested when the program runs (§5.1.6.3, §5.5).
- Minimal reproducer (`PolySigCast.java`):

```java
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.util.List;

public class PolySigCast {
    public static void main(String[] args) throws Throwable {
        MethodHandle text = MethodHandles.constant(Object.class, "text");
        MethodHandle list =
                MethodHandles.explicitCastArguments(text, MethodType.methodType(List.class));
        Object value = (List) list.invokeExact();
        System.out.println(value);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and writes no `checkcast`, and `java -Xverify:all PolySigCast` prints `text`. The same holds for `(List<String>)` and `(List<?>)`. The verifier takes each reference for one of an interface (JVMS 25 §4.10.1.2), so only a cast to a class or an array needs no instruction.
- Required `njavac` behavior: throw a `ClassCastException` at the cast.
- Current `njavac` status: follows `javac`, except for a type whose type arguments the class of each object tells, such as `List<?>`, or `Box<? extends Number>` with `interface Box<T extends Number>`, which it tests. The rest follows with Generics in [Roadmap](ROADMAP.md) (see [Known Issues](KNOWN-ISSUES.md#checks-of-values-that-do-not-have-their-declared-type)).

#### Indirect Cyclic Type-Variable Bound Through an Array Type Crashes `javac` With `StackOverflowError` (JLS 25 §4.4)

- OpenJDK JBS: None confirmed (related to `JDK-8388990`).
- Specification rule: JLS 25 §4.4 forbids array types in type-parameter bounds and forbids cyclic bounds; a compiler must emit a diagnostic rather than overflowing the stack.
- Minimal reproducer (`CyclicArrayBound.java`):

```java
class CyclicArrayBound<A extends B, B extends A[]> {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `3` with `java.lang.StackOverflowError` cycling through `Types.erasure`, `Type$StructuralTypeMapping.visitArrayType`, and `Types$14.visitTypeVar` (direct `<K extends K[]>` exits `1` cleanly).
- Required `njavac` behavior: detect invalid array/cyclic bounds and emit `NJP0001` or `NJS0001`.
- Current `njavac` status: affects Generic declarations in [Roadmap](ROADMAP.md).

#### Exponential `O(2^N)` Compile-Time Hang on Parameterized Class With Nested Generic Array Field (JLS 25 §10.1, JVMS 25 §4.3.2)

- OpenJDK JBS: None confirmed (related to `JDK-8374910`).
- Specification rule: JLS 25 §10.1 and JVMS 25 §4.3.2 permit array types up to 255 dimensions; while neither specifies asymptotic compile-time bounds, exponential blowup prevents compiling legal generic array types well under the 255-dimension cap.
- Minimal reproducer (`GenericArrayExp.java`, where `/* REPEAT_BRACKETS_255 */` denotes 255 pairs of `[]`):

```java
class GenericArrayExp {
    static class B<T> { T/* REPEAT_BRACKETS_255 */ f; }
    static void m(B<String> b) { Object x = b.f; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: compile time doubles per added dimension (~4x per +2 dimensions: 20 dimensions 55 ms, 22 dimensions 168 ms, 24 dimensions 633 ms, 26 dimensions 2410 ms; concrete `String` with 255 `[]` pairs compiles in 13 ms in the same run). At 255 dimensions, `timeout 6 javac GenericArrayExp.java` exits `124` with empty output.
- Required `njavac` behavior: compare array component types linearly in dimension count (avoiding exponential recursion).
- Current `njavac` status: affects Generic declarations in [Roadmap](ROADMAP.md).

#### Over-255-Dimension Array Types Accepted in Generic Type Arguments (JVMS 25 §4.3.2, §4.7.9.1)

- OpenJDK JBS: None confirmed (related to `JDK-8357998`, `java.lang.classfile.Signature.ArrayTypeSig.of`).
- Specification rule: JVMS 25 §4.3.2 caps valid array field descriptors at 255 dimensions. Although a `List` parameterized by a 256-dimension `int` array has erased field descriptor `Ljava/util/List;` and JVMS 25 §4.7.9.1 grammar omits the numeric cap textually, emitting a `Signature` with >255 `[` characters produces an unrepresentable JVM array type that crashes reflection on reification and contradicts `javac`'s own rejection of a 256-dimension `int` array type argument in `implements Comparable` and `var e = f.get(0);`.
- Minimal reproducer (`ArrayDims256.java`, where `/* REPEAT_BRACKETS_255 */` denotes 255 additional `[]` pairs for 256 dimensions total):

```java
import java.util.List;
public class ArrayDims256 {
    List<int[]/* REPEAT_BRACKETS_255 */> f;
    public static void main(String[] args) throws Exception {
        ArrayDims256.class.getDeclaredField("f").getGenericType();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, emits a `Signature` attribute containing 256 `[` characters (which `javap -v -p` prints while exiting `1` with `Error: illegal array depth value`), and `java -Xverify:all ArrayDims256` throws `java.lang.UnsupportedOperationException: java.lang.IllegalArgumentException` inside `Class.arrayType` / `Array.newArray`. Controls using a 256-dimension `int` array type argument in `implements Comparable` and `var e = f.get(0);` reject with `error: array type has too many dimensions`.
- Required `njavac` behavior: reject a type argument with more than 255 dimensions where a descriptor or a `Signature` attribute names it (`NJC0001`).
- Current `njavac` status: a field, parameter or result with such a type argument returns `NJC0001` as required (`corpus/divergences/ArrayDims256.java`). So does a local variable, a created object or array, and a cast, also where no class file names the type (see [Known Issues](KNOWN-ISSUES.md#array-types-above-255-dimensions-and-calls-above-255-slots-refused-where-no-class-file-names-them)).

#### `clone()` of a Value Whose Type Is a Type Variable With an Array as Its Bound Gives an `Object` (JLS 25 §4.4, §5.1.10, §10.7)

- OpenJDK JBS: None confirmed.
- Specification rule: a type variable has the members of its bound (JLS 25 §4.4). The bound of the type variable of the capture of `Items<? extends int[]>` is `int[]` (§5.1.10), and an array type `T[]` has a method `clone` with the result `T[]` (§10.7).
- Minimal reproducer (`CloneOfCapturedArray.java`):

```java
public class CloneOfCapturedArray {
    static class Items<T> { T value; }
    static int[] copy(Items<? extends int[]> items) {
        return items.value.clone();
    }
    public static void main(String[] args) {
        Items<int[]> items = new Items<>();
        items.value = new int[2];
        System.out.println(copy(items).length);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: incompatible types: Object cannot be converted to int[]`. It accepts `items.value.length`, and `int[] array = items.value; return array.clone();`. For `over(items.value.clone())` with the methods `over(Object)` and `over(int[])` it selects `over(Object)`.
- Required `njavac` behavior: `items.value.clone()` has the type `int[]`, the reproducer prints `2`, and the call selects `over(int[])`.
- Current `njavac` status: implemented for classes from class files, verified by compiler tests and a corpus program.

#### Array Access Expressions Omit Capture Conversion in Standalone `?:` and `switch` Operands (JLS 25 §15.10.3, §15.11.1, §15.12.3, §15.25.3, §15.28.1, §4.10.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.10.3 specifies that the type of an array access expression (`arr[i]` on array type `T[]`) is the result of applying capture conversion (§5.1.10) to `T`, matching §15.11.1 for field access `box.f` and §15.12.3 for method invocation `get()`. When both arms of a standalone `?:` (§15.25.3) or `switch` (§15.28.1) expression capture `List<? super Integer>` into distinct fresh capture variables `List<CAP#1>` and `List<CAP#2>`, the least containing type argument (`lcta(CAP#1, CAP#2)`) yields `? extends Object` (§4.10.4), so `.add(1)` and `List<? super Integer>` assignment must fail. Omitting capture conversion on `arr[0]` leaves `arr[0]` typed as `List<? super Integer>` (allowing `List<CAP#1> <: List<? super Integer>` in mixed arms as well; see Verification Limits).
- Minimal reproducer (`ArrayAccessCapture.java`):

```java
import java.util.List;
class ArrayAccessCapture {
    static class Box { List<? super Integer> f; }
    static List<? super Integer> get() { return null; }
    static void test(boolean cond, int k, List<? super Integer>[] arr, Box box) {
        (cond ? arr[0] : arr[0]).add(1);
        (cond ? box.f : arr[0]).add(1);
        (cond ? get() : arr[0]).add(1);
        var rSwitch = switch (k) { case 0 -> arr[0]; default -> arr[0]; };
        List<? super Integer> cSwitch = rSwitch;
        (cond ? box.f : box.f).add(1);
        (cond ? get() : get()).add(1);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` rejects `(cond ? box.f : box.f).add(1)` and `(cond ? get() : get()).add(1)` (`error: incompatible types: int cannot be converted to CAP#1`, `CAP#1 extends Object from capture of ? extends Object`), while accepting all four `arr[0]` forms (`cond ? arr[0] : arr[0]`, `cond ? box.f : arr[0]`, `cond ? get() : arr[0]`, and `rSwitch`/`cSwitch`; similarly, passing `arr[0]` to a two-argument generic method `sameL(arr[0], arr[0])` reports uncaptured `found: List<? super Integer>,List<? super Integer>`, whereas passing a local variable reports `found: List<CAP#1>,List<CAP#2>`).
- Required `njavac` behavior: apply capture conversion (§5.1.10) to value-position array access expressions consistently with field accesses and method invocations per JLS 25 §15.10.3 (rejecting all five `.add(1)` calls and `cSwitch` with `NJS0001`).
- Current `njavac` status: affects Captured type variables and least upper bounds; Switch expressions in [Roadmap](ROADMAP.md).

#### Member Access or Reference Indexing on a Constant-Folded `null` Conditional Crashes `javac` With `AssertionError` (JLS 25 §15.25.3)

- OpenJDK JBS: `JDK-8394468` (reported fixed in JDK 28).
- Specification rule: under JLS 25 §15.25.3, a conditional with one operand of the null type and the other of reference type `T` has type `T`, whatever the value of its condition. `.length`, `.clone()`, and `[0]` on a conditional of array type, and an instance member selected on a conditional of class type, are therefore legal and throw `NullPointerException` at run time.
- Minimal reproducer (`NullCondLength.java`):

```java
public class NullCondLength {
    public static void main(String[] args) {
        int n = (true ? null : args).length;
        System.out.println(n);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `4` with `java.lang.AssertionError: Invalid pool entry` at `Type.poolTag(Type.java:129)`. The crash also occurs with `(false ? a : null).length`, `.clone()`, `(true ? null : s).length()`, `.toString()`, `.equals(...)`, or `.hashCode()` on a `String`, a field access or call on the enclosing class such as `(true ? null : c).f`, nested conditionals, and conditions that `javac` folds although they are not constant expressions, such as `true || c`. Loading an element of an array of references, as in `(true ? null : strings)[0]` and `(true ? null : int2d)[0][0] = 5`, fails with a bare `AssertionError`. Controls with a runtime condition, with one-dimensional primitive indexing, with a plain store to a reference element, or with the conditional stored in a local first compile cleanly.
- Required `njavac` behavior: accept these expressions with the type of the other operand and throw `NullPointerException` at run time.
- Current `njavac` status: implemented for `.length`, `.clone()`, indexing, members of source classes, and members of `String` and other library classes (verified by compiler tests and the live `-Xverify:all` `JlsFirstNullCondArrayLength`, `JlsFirstNullCondArrayClone`, `JlsFirstNullCondRefArrayIndex`, `JlsFirstNullCondField`, `JlsFirstNullCondFieldStore`, `JlsFirstNullCondFieldUpdate`, `JlsFirstNullCondCall`, `JlsFirstNullCondStringCall`, and `JlsFirstNullCondStringToString` boundary checks; `corpus/divergences/NullCondLength.java` also checks the crash).

#### Postfix `++` on a Field Whose Type Is a Captured Type Variable Crashes `javac` (JLS 25 §15.14.2, §15.15.1, §5.1.8, §5.1.10)

- OpenJDK JBS: None confirmed.
- Specification rule: the operand of `++` must be a variable of a type that is convertible to a numeric type (JLS 25 §15.14.2, §15.15.1). Only a type with an unboxing conversion is (§5.1.8), and a type variable has none, whatever its bound.
- Minimal reproducer (`CapturedIncrement.java`):

```java
class CapturedIncrement {
    static class Num<T extends Integer> { T v; }
    static void up(Num<? super Integer> n) { n.v++; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `4` with `java.lang.AssertionError: T.intValue` at `Symbol$MethodSymbol.<init>(Symbol.java:1985)`, also for a `Num<? extends Integer>`. If the class is in another package than the code, it reports `error: Integer.intValue() is defined in an inaccessible class or interface` instead (`corpus/divergences/PostfixOfCapturedType`). It accepts the prefix form `--n.v`, `v++` inside `Num`, and `v++` if `Num` inherits the field from a class with an unbounded type parameter. It also accepts these forms without a lower bound, as in `++box.v` for a `Box<? extends Integer>` (`corpus/divergences/IncrementBelowWildcard`), and `box.array()[0]++` with `T[] array()`: they store an `Integer` in a variable of a type of which `Integer` is no subtype. It refuses the equivalent `box.v += 1` and `box.v = box.v + 1`.
- Required `njavac` behavior: by the text each of these forms is an error. As with the other operators, `njavac` reads such a value as its bound does ([Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture)), and accepts an update only if the boxed result is a subtype of the type variable. So `n.v++` and `--n.v` are accepted for `Num<? super Integer>`, and return `NJS0001` for `Num<? extends Integer>` and inside `Num`. An element of an array of the type variable follows the same rule.
- Current `njavac` status: implemented for fields of class files and the elements of arrays from them, verified by compiler tests, the fixtures `CapturedFields` and `CapturedArrays`, and both corpus programs. The reproducer and `v++` inside `Num` follow with Generic declarations in [Roadmap](ROADMAP.md).

#### Constant Narrowed for a Variable Whose Type Is a Type Variable (JLS 25 §5.2)

- OpenJDK JBS: None confirmed.
- Specification rule: an assignment context narrows a constant of the type `int` if the variable has the type `byte`, `short`, `char`, `Byte`, `Short`, or `Character` (JLS 25 §5.2). A type variable is none of them, whatever its bound.
- Minimal reproducer (`NarrowedConstant.java`):

```java
class NarrowedConstant {
    static class Small<T extends Short> { T v; }
    static void set(Small<? super Short> s) { s.v = 1; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts the program and stores a `Short`. It refuses `box.v = 1` for a `Box<? super Short>` with an unbounded `T`.
- Required `njavac` behavior: return `NJS0001` for both.
- Current `njavac` status: implemented for fields of class files (`corpus/divergences/NarrowedConstantOfCapturedType`) and the elements of arrays from them. The reproducer follows with Generic declarations in [Roadmap](ROADMAP.md).

#### Member of a Conditional Whose Least Upper Bound Is Not Accessible Fails (JLS 25 §15.25.3, §4.10.4, §13.1, §6.6.1)

- OpenJDK JBS: None confirmed.
- Specification rule: the type of the conditional is the least upper bound of both operands (JLS 25 §15.25.3, §4.10.4), an intersection of which `CharSequence` is an accessible part with the member `length()`. The reference in the class file must name a class or interface that the code can access.
- Minimal reproducer (`InaccessibleLub.java`):

```java
public class InaccessibleLub {
    static int f(boolean c, StringBuilder a, StringBuffer b) { return (c ? a : b).length(); }
    public static void main(String[] args) {
        System.out.println(f(true, new StringBuilder("ab"), null));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` compiles the program with a reference to `java.lang.AbstractStringBuilder.length()`, and the program fails with `java.lang.IllegalAccessError: failed to access class java.lang.AbstractStringBuilder`.
- Required `njavac` behavior: print `2`, with a call through `CharSequence`.
- Current `njavac` status: returns `NJS1001`; affects Remaining refusals of valid programs in [Roadmap](ROADMAP.md).

### String Concatenation, Definite Assignment, Exceptions, and Loops

#### Definite Assignment and Definite Unassignment Across Non-Constant `(boolean)` and `(Boolean)` Casts (JLS 25 §16.1.7, §16.1.10, §15.8.5)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §16.1.7 and §16.1.10 specify that a non-constant `(boolean)` (or `(Boolean)`) cast does not preserve separate when-true and when-false definite-assignment (DA) or definite-unassignment (DU) states; both collapse to the state after the cast operand. Only boolean constant expressions (§15.29, §16.1.1) carry static branch flow across casts (outside casts, §15.8.5 parentheses and §16.1.6 `switch` expressions also preserve flow).
- Minimal reproducer (`BoolCastDa.java`):

```java
public class BoolCastDa {
    public static void main(String[] args) {
        boolean r = false;
        int x;
        if ((boolean)(r && false)) {
        } else {
            x = 1;
        }
        System.out.println(x);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts the invalid source (exit `0`) and emits bytecode that fails `java -Xverify:all BoolCastDa` with `java.lang.VerifyError: Bad local variable type` (`Type top (current frame, locals[2]) is not assignable to integer` at `@18: iload_2`). The same leak reproduces for `(Boolean)(r && false)`, `(boolean)(Boolean)(r && false)`, `(boolean)(Object)(r && false)`, `(boolean)(o instanceof String s && false)` (for `Object o`), `!(boolean)(r && false)`, `while`/`for`/`do`/`?:`/`switch`/`assert` message contexts, blank `final` DU violation (illegal reassignment in a dead branch: `final int x; x = 1; if ((boolean)(r && false)) { x = 2; }`), and cross-bug `if ((boolean)(true || 1 / 0 == 0))` / `if ((boolean)(true || (1 / 0 == 0)))`. Controls `(r && false)`, `(boolean) r`, and `(boolean)(r && false) == false` behave per spec.
- Required `njavac` behavior: reject with `NJS0001` (`x` might not have been initialized, or blank `final` already assigned) per JLS 25 §16.1.7 and §16.1.10; under published Oracle JLS 25 §15.29 (`ShortCircuitDivZero`), unparenthesized `if ((boolean)(true || 1 / 0 == 0))` folds as constant `true`, while parenthesized `if ((boolean)(true || (1 / 0 == 0)))` stays non-constant and is rejected with `NJS0001`.
- Current `njavac` status: primitive `(boolean)` casts are implemented in `njavac` across all currently supported boolean-flow and blank-`final` DU contexts (`if`, `while`, `for`, `do`, `assert`, `!`, `&&`, `||`, `?:`, and blank `final` DU, including `!(boolean)(r && false)`, `if ((boolean)(true || (1 / 0 == 0)))`, and `final int x; x = 1; if ((boolean)(r && false)) { x = 2; }`); casts to `Boolean` and conditions of that type are implemented too (`corpus/divergences/BoxedBoolCastDa.java`), and unimplemented expressions and statements (`instanceof` patterns, and `switch` expressions/guards) remain queued under their respective roadmap rungs.

#### Dead-Branch Blank-`final` Assignment Inside `while` and `for` Fails to Clear Post-Loop Definite Unassignment (JLS 25 §16.2.7, §16.2.10, §16.2.12)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §16.2.10 (`while (e) S`) and §16.2.12 (`for (init; e; update) S`) specify that a variable `V` is definitely unassigned before `e` (and therefore after the loop when `e` is false) only if `V` is definitely unassigned after the loop body `S`; under JLS 25 §16.2.7 (`if (false) T`), a blank `final` assigned inside `T` is not definitely unassigned after `if (false) T` because `V` is not definitely unassigned after `T`. Consequently, `x` is no longer definitely unassigned after the loop and a post-loop assignment `x = 2;` must be rejected (see Verification Limits).
- Minimal reproducers (`WhileDeadFinalDu.java` and `ForDeadFinalDu.java`):

```java
public class WhileDeadFinalDu {
    public static void main(String[] args) {
        final int x;
        boolean c = false;
        while (c) {
            if (false) {
                x = 1;
            }
        }
        x = 2;
        System.out.println(x);
    }
}
```

```java
public class ForDeadFinalDu {
    public static void main(String[] args) {
        final int x;
        boolean c = false;
        for (; c; ) {
            if (false) {
                x = 1;
            }
        }
        x = 2;
        System.out.println(x);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` compiles both reproducers with exit `0` and zero warnings, and `java -Xverify:all` executes both cleanly (printing `2`). Controls with `if (false) { x = 1; } x = 2;` outside a loop and `do { if (false) { x = 1; } } while (c); x = 2;` reject `x = 2;` with `error: variable x might already have been assigned`. A `continue` in the loop changes nothing: `while (c) { if (false) { x = 1; if (c) continue; } } x = 2;` is accepted too.
- Required `njavac` behavior: reject both `WhileDeadFinalDu.java` and `ForDeadFinalDu.java` with `NJS0001` (``variable `x` might already have been assigned``) per JLS 25 §16.2.7, §16.2.10, and §16.2.12.
- Current `njavac` status: implemented and verified in `njavac` (covered by compiler unit tests in `crates/njavac-compiler/src/lib.rs`).

#### Dead Assignment Is Not Seen Where a `try` Block Is Left or at the End of a `catch` Clause (JLS 25 §16.2.7, §16.2.8, §16.2.13, §16.2.15)

- OpenJDK JBS: None confirmed.
- Specification rule: by JLS 25 §16.2.15 a variable is definitely unassigned before a `catch` block only if it is so after the `try` block, before each `return`, `break` and `continue` that leaves it, after the expression of each `throw` in it, and after each `assert` in it. Before a `finally` block it must also be so after each `catch` block. After `x = 1` it is not, also below `if (false)`.
- Minimal reproducers (`DeadAssignmentBeforeCatch.java` and `DeadAssignmentBeforeFinally.java`):

```java
public class DeadAssignmentBeforeCatch {
    public static void main(String[] args) {
        final int x;
        try {
            if (false) {
                x = 1;
                return;
            }
            throw new IllegalStateException();
        } catch (IllegalStateException e) {
            x = 2;
        }
        System.out.println(x);
    }
}
```

```java
public class DeadAssignmentBeforeFinally {
    public static void main(String[] args) {
        final int x;
        try {
            System.out.println("block");
        } catch (IllegalStateException e) {
            if (false) {
                x = 1;
            }
        } finally {
            x = 2;
        }
        System.out.println(x);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts both programs, and they print `2`, and `block` and `2`. It also accepts `x = 2` in the clause after `try { if (false) { x = 1; return; } }` with `finally` in place of `catch`, with `throw`, `break`, or `assert b;` before a loop without an end in place of the `return`, and after `try { if (false) x = 1; return; }`. If the block then completes, as in `try { if (false) x = 1; } catch (RuntimeException e) { x = 2; }`, it refuses the second assignment.
- Required `njavac` behavior: reject both with `NJS0001` (``variable `x` might already have been assigned``). No path assigns `x` twice, but the text decides by the state at these places.
- Current `njavac` status: implemented (`corpus/divergences/DeadAssignmentBeforeCatch.java` and `DeadAssignmentBeforeFinally.java`).

#### Dead Assignment in a Nested `try` Statement Counts After the Statement (JLS 25 §16.2.15)

- OpenJDK JBS: None confirmed.
- Specification rule: the conditions of JLS 25 §16.2.15 for a `catch` block name the state after the `try` block and at the statements that leave it, but not the state after a statement in the block. After a loop without an end every variable is definitely unassigned.
- Minimal reproducer (`DeadAssignmentInNestedTry.java`):

```java
public class DeadAssignmentInNestedTry {
    static int calls;

    static void step() {
        calls++;
        if (calls == 3) {
            throw new IllegalStateException();
        }
    }

    public static void main(String[] args) {
        final int x;
        try {
            try {
                if (false) {
                    x = 1;
                }
            } catch (ArithmeticException e) {
                step();
            }
            while (true) {
                step();
            }
        } catch (IllegalStateException e) {
            x = 2;
        }
        System.out.println(x + " after " + calls);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` refuses `x = 2` with `error: variable x might already have been assigned`. It accepts the program if `if (false) { x = 1; }` stands in the outer block without the inner `try` statement. It also refuses `try { if (b) { try { return; } finally { if (false) x = 1; } } while (true) step(); } catch (IllegalStateException e) { x = 2; }`.
- Required `njavac` behavior: accept the program and print `2 after 3`.
- Current `njavac` status: implemented (`corpus/divergences/DeadAssignmentInNestedTry.java`). If the inner statement has resources, both compilers refuse `x = 2`, as in `try { try (r) { if (false) x = 1; } while (true) step(); }`: the translation of JLS 25 §14.20.3.1 throws an exception of the inner block again, and `x` is not definitely unassigned before that `throw`.

#### Chunked `invokedynamic` String Concatenation for `+=` on Proper Supertypes of `String` Emits `VerifyError` (JVMS 25 §4.10.1.9, JLS 25 §15.26.2, §15.18.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.26.2 and §15.18.1 produce a `String` for string concatenation; JVMS 25 §4.10.1.9 requires operand-stack types before `invokedynamic` to be assignable to the descriptor's parameter types.
- Minimal reproducer (`ConcatSupertypeVerify.java`, 199 `s` operands = 200 dynamic slots including `o`):

```java
public class ConcatSupertypeVerify {
    public static void main(String[] args) {
        Object o = "a";
        String s = "b";
        o += s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s;
        System.out.println(o.toString().length());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings on non-generic left-hand-side types, emits intermediate `invokedynamic` chunks returning `Ljava/lang/Object;` feeding a combining call expecting `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/Object;`, and `java -Xverify:all ConcatSupertypeVerify` fails with `java.lang.VerifyError: Bad type on operand stack` (`Type 'java/lang/Object' (current frame, stack[1]) is not assignable to 'java/lang/String'`). Also reproduces on `Comparable<?>`, `CharSequence`, `Serializable`, generic `<T>` (with an `[unchecked]` cast warning), and chunked `long` chains; controls with 198 `s` operands, a `String` left-hand side, or `o = o + ...` pass.
- Required `njavac` behavior: emit `Ljava/lang/String;` as the return descriptor for every intermediate concatenation chunk (passing `-Xverify:all` and printing `200`).
- Current `njavac` status: implemented for `+=` with a target of any supertype of `String` and for elements of `Object[]` and of the `Serializable` array that a `?:` can produce (every concatenation chunk emits `Ljava/lang/String;` as its return descriptor, verified by compiler tests and the live `-Xverify:all` `ChunkedObjectCompoundConcat` and `ChunkedObjectArrayConcat` boundary checks); type variables that the source declares follow with Generic declarations in [Roadmap](ROADMAP.md).

#### Boolean `switch` Expression With `try`/`finally` `yield` Allows Blank-`final` Double-Assignment and Breaks Definite Assignment (JLS 25 §4.12.4, §16.1.6, §16.2.15)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §4.12.4 allows a blank `final` variable to be assigned at most once on any execution path. Under JLS 25 §16.1.6, neither the primitive-`boolean` nor the non-`boolean` `switch`-expression rule explicitly accounts for `finally` updates on exiting `yield`; rejecting a post-`switch` read of `x` solely for primitive `boolean` `switch` expressions while accepting identical `Boolean`, `int`, `Object`, and `String` `switch` expressions is an unconditional internal compiler contradiction (see Verification Limits).
- Minimal reproducers (`SwitchFinallyYieldDu.java` and `SwitchFinallyYieldDa.java`):

```java
public class SwitchFinallyYieldDu {
    static final int x;
    static {
        int k = 0;
        if (switch (k) {
            case 0 -> { try { yield false; } finally { x = 1; System.out.println("f=" + x); } }
            default -> { yield true; }
        }) { throw new RuntimeException(); }
        else { x = 2; System.out.println("e=" + x); }
    }
    public static void main(String[] args) {
        System.out.println("m=" + x);
    }
}
```

```java
class SwitchFinallyYieldDa {
    static int boolSwitch(int k) {
        int x;
        boolean b = switch (k) { default -> { try { yield true; } finally { x = 1; } } };
        return x;
    }
    static int boxedSwitch(int k) {
        int x;
        Boolean b = switch (k) { default -> { try { yield true; } finally { x = 1; } } };
        return x;
    }
    static int intSwitch(int k) {
        int x;
        int b = switch (k) { default -> { try { yield 1; } finally { x = 1; } } };
        return x;
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `SwitchFinallyYieldDu.java` compiles with exit `0` (also for blank `final` locals, instance fields, lambda capture, and throwing default arms) and `java -Xverify:all SwitchFinallyYieldDu` prints `f=1`, `e=2`, `m=2`, executing two `putstatic` writes to `x` in `<clinit>` (reversing case order or removing the vacuous/throwing second arm rejects with `error: variable x might already have been assigned`). In `SwitchFinallyYieldDa.java`, `boxedSwitch` and `intSwitch` (as well as `Object` and `String` `switch` expressions) compile cleanly, while `boolSwitch` fails with `error: variable x might not have been initialized` (and reassigning a blank `final` after `boolSwitch` also fails with `might already have been assigned`).
- Required `njavac` behavior: track `finally` assignments uniformly across exiting `yield` paths regardless of `switch` expression type, unconditionally rejecting blank-`final` double-assignment (`NJS0001`) in `SwitchFinallyYieldDu.java` and handling primitive `boolean` identically to `Boolean`, `int`, `Object`, and `String` in `SwitchFinallyYieldDa.java` (final uniform accept-versus-reject definite-assignment polarity across all `switch` expression types awaits direct confirmation of published JLS 25 §16.1.6 wording; see Verification Limits).
- Current `njavac` status: affects Switch expressions in [Roadmap](ROADMAP.md).

#### `try (this)` and `try (Outer.this)` Accepted Despite `VariableAccess` Grammar (JLS 25 §14.20.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §14.20.3 defines `VariableAccess` in a `try-with-resources` header as `ExpressionName | FieldAccess`; neither `this` nor `Outer.this` is an `ExpressionName` or `FieldAccess`.
- Minimal reproducer (`TryThis.java`):

```java
public class TryThis implements AutoCloseable {
    public void close() { System.out.println("closed-this"); }
    void m() { try (this) { System.out.println("body"); } }
    public static void main(String[] args) { new TryThis().m(); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and `java -Xverify:all TryThis` prints `body` then `closed-this` (same for `Outer.this`; `try ((this))` is rejected).
- Required `njavac` behavior: reject `try (this)` and `try (Outer.this)` with `NJP0001` or `NJS0001` per JLS 25 §14.20.3.
- Current `njavac` status: implemented (`corpus/divergences/TryThis.java`, `corpus/divergences/TryOuterThis.java`).

#### Precise Rethrow Inside Lambda Breaks Generic `throws E` Type Inference (JLS 25 §11.2.2)

- OpenJDK JBS: `JDK-8064316` (reported open).
- Specification rule: JLS 25 §11.2.2 narrows `throw t` for an effectively-final `catch` parameter to the checked exceptions thrown by the `try` block (`IOException`), not the parameter's declared type (`Throwable` or `Exception`), and §18.2.5 propagates those thrown types into lambda `throws`-bound inference constraints.
- Minimal reproducer (`PreciseRethrowLambda.java`):

```java
import java.io.IOException;
class PreciseRethrowLambda {
    interface Task<E extends Throwable> { void run() throws E; }
    <E extends Throwable> void runTask(Task<E> t) throws E {}
    void m() throws IOException {
        try { throw new IOException(); }
        catch (Throwable t) { runTask(() -> { throw t; }); }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: unreported exception Throwable; must be caught or declared to be thrown` (assigning `Task<IOException> f = () -> { throw t; }; runTask(f);` or passing explicit `<IOException>` compiles cleanly).
- Required `njavac` behavior: propagate precise-rethrow exception sets into lambda `throws`-bound inference and accept `PreciseRethrowLambda.java`.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Pattern Variables Escaping Basic `for` (and Assignment-in-`while`) Conditions Cause `VerifyError` and False DA/DU Errors (JLS 25 §6.3.2.3, §6.3.2.5, §16.2.10, §16.2.12, §16.1.8, JVMS 25 §4.10.1.9)

- OpenJDK JBS: `JDK-8398488` (public entry notes the false uninitialized error; `VerifyError` and false blank-`final` rejection share the same trigger).
- Specification rule: JLS 25 §6.3.2.5 introduces a pattern variable when a basic `for` condition introduces it when false and the body contains no reachable `break` targeting the loop. Under JLS 25 §16.2.12 and §16.1.8, DA/DU of distinct locals `s` and `x` are independent.
- Minimal reproducers (`ForPatVerify.java`, `ForPatFinalDu.java`, `ForPatUninit.java`, and `WhileAssignPat.java`):

```java
public class ForPatVerify {
    public static void main(String[] args) {
        Object o = "a";
        for (; !(o instanceof String s); ) {
            return;
        }
        int x;
        s = "b";
        System.out.println(x);
    }
}
```

```java
public class ForPatFinalDu {
    public static void main(String[] args) {
        Object o = "a";
        for (; !(o instanceof String s); ) {
            return;
        }
        final int x;
        s = "b";
        x = 1;
        System.out.println(x);
    }
}
```

```java
public class ForPatUninit {
    static int m(Object o) {
        for (; !(o instanceof String s); ) { return 0; }
        int n = s.length();
        return n;
    }
}
```

```java
public class WhileAssignPat {
    static String m(Object[] arr) {
        int i = 0;
        Object o;
        while (!((o = arr[i++]) instanceof String s)) {}
        String t = s;
        return t;
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `ForPatVerify.java` compiles with zero warnings under `-Xlint:all` and fails `java -Xverify:all ForPatVerify` with `java.lang.VerifyError: Bad local variable type` (`Type top (current frame, locals[3]) is not assignable to integer` at `@25: iload_3`); `ForPatFinalDu.java` falsely fails with `error: variable x might already have been assigned`; `ForPatUninit.java` and `WhileAssignPat.java` falsely fail with `error: variable s might not have been initialized`. Controls using `while` without assignment in the condition or adding an unmatched `for` init count behave per spec.
- Required `njavac` behavior: keep DA/DU slots disjoint per variable (reject `ForPatVerify.java` with `NJS0001`; accept `ForPatFinalDu.java`, `ForPatUninit.java`, and `WhileAssignPat.java`).
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Static Initializers of an Anonymous Class Make Its Creation Throw Their Exceptions (JLS 25 §11.2.1, §11.2.3, §14.18, §15.9.5.1)

- OpenJDK JBS: None confirmed.
- Specification rule: a class instance creation expression with a body can throw what "some instance initializer or instance variable initializer in the ClassBody" can throw (§11.2.1), and the clause of the anonymous constructor lists the exceptions of the same initializers (§15.9.5.1). §11.2.3 forbids a checked exception in a static initializer or class variable initializer only for a named class or interface. So no code has to handle one that a call or a creation throws in an anonymous class, and a `catch` clause for it has a `try` block that cannot throw it. A `throw` statement of a checked exception has a rule of its own (§14.18). It must be in a method or constructor whose clause permits the exception, or in the `try` block of a statement that cannot throw it. A `try` block around the creation is such a block if no other code in the statement throws the exception.
- Minimal reproducers (`AnonymousStaticInitializer.java` and `AnonymousStaticInitializerCaught.java`):

```java
public class AnonymousStaticInitializer {
    static class Checked extends Exception {
    }

    static int fail() throws Checked {
        throw new Checked();
    }

    static void create() {
        new Object() {
            static int value = fail();
        };
    }

    public static void main(String[] args) {
        try {
            create();
        } catch (ExceptionInInitializerError e) {
            System.out.println(e.getCause() instanceof Checked);
        }
    }
}
```

```java
class AnonymousStaticInitializerCaught {
    static class Checked extends Exception {
    }

    static int fail() throws Checked {
        throw new Checked();
    }

    static void create() {
        try {
            new Object() {
                static int value = fail();
            };
        } catch (Checked e) {
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` refuses the first program with `error: unreported exception Checked; must be caught or declared to be thrown` and accepts the second one, whose anonymous constructor declares `Checked`. The clause never runs, because the first creation throws an `ExceptionInInitializerError` with the exception as its cause, and a later one a `NoClassDefFoundError` (§12.4.2).
- Required `njavac` behavior: accept the first program, which prints `true`, and refuse the second one with `NJS0001` at the class that the clause names. A `throw` statement in the static initializer is accepted if the class is in such a `try` block, in a method or constructor whose clause permits the exception, also outside a local class, or in an instance initializer of a named class whose constructors all permit it. `javac` treats it like a call and requires a handler for the creation.
- Current `njavac` status: implemented (`corpus/divergences/AnonymousStaticInitializer.java` and `AnonymousStaticInitializerCaught.java`), except that some `throw` statements in a `try` statement that can throw the exception are accepted (see [Known Issues](KNOWN-ISSUES.md#throw-in-a-static-initializer-of-an-anonymous-class)).

### Inheritance, Interfaces, and Nested Types

#### Inner Class Initialized Before the Qualifier of `new` Is Evaluated (JLS 25 §12.4.1, §15.9.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.9.4 evaluates the qualifying expression of `e.new C()` first, and a `null` value ends the evaluation with a `NullPointerException`. Only then is the object created, before which §12.4.1 initializes the class.
- Minimal reproducer (`InnerClassInitialization.java`):

```java
public class InnerClassInitialization {
    static InnerClassInitialization outer(boolean exists) {
        System.out.println("qualifier");
        return exists ? new InnerClassInitialization() : null;
    }

    class First {
        static {
            System.out.println("first initialized");
        }
    }

    class Second {
        static {
            System.out.println("second initialized");
        }
    }

    class Third {
        static {
            System.out.println("third initialized");
        }
    }

    public static void main(String[] args) {
        outer(true).new First();
        try {
            outer(false).new Second();
        } catch (NullPointerException e) {
            System.out.println("no second");
        }
        outer(true).new Third() { };
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` emits the `new` instruction before the code of the qualifier, so the program prints `first initialized` before `qualifier`, and `second initialized` although no object of `Second` is created. The same happens with a class body, as for `Third`.
- Required `njavac` behavior: evaluate and check the qualifier first, so that the program prints `qualifier`, `first initialized`, `qualifier`, `no second`, `qualifier`, and `third initialized`.
- Current `njavac` status: implemented (`corpus/divergences/InnerClassInitialization.java`).

#### Parameter Type of the Constructor of an Anonymous Class After a Qualified `new` (JLS 25 §15.9.5.1)

- OpenJDK JBS: None confirmed.
- Specification rule: if the superclass `S` of an anonymous class is an inner class, the first formal parameter of the anonymous constructor represents the enclosing instance with respect to `S`. By JLS 25 §15.9.5.1 its type is the class that immediately encloses the declaration of `S`.
- Minimal reproducer (`QualifierParameterType.java`):

```java
public class QualifierParameterType {
    static class Outer {
        String name = "outer";

        class Inner {
            String text() {
                return "inner of " + name;
            }
        }
    }

    static class Heir extends Outer {
        String own() {
            return this.new Inner() {
                String text() {
                    return super.text() + " in " + name;
                }
            }.text();
        }
    }

    public static void main(String[] args) throws ClassNotFoundException {
        System.out.println(new Heir().own());
        System.out.println(new Heir().new Inner() { }.text());
        Class type = Class.forName("QualifierParameterType$1");
        System.out.println(type.getDeclaredConstructors()[0]);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: the parameter has the type of the qualifier expression, so the program prints `QualifierParameterType$1(QualifierParameterType$Heir)`.
- Required `njavac` behavior: use the class that declares `Inner`, so that the program prints `QualifierParameterType$1(QualifierParameterType$Outer)`.
- Current `njavac` status: implemented (`corpus/divergences/QualifierParameterType.java`).

#### Enclosing Instance of a Class That Is Not Inherited (JLS 25 §8.2, §15.9.2)

- OpenJDK JBS: None confirmed.
- Specification rule: by JLS 25 §15.9.2, `new C()` passes the instance of the innermost enclosing class of which `C` is a member. A `private` member class of a superclass is no member of the subclass (§8.2), and neither is a hidden one (§8.5).
- Minimal reproducer (`InnerClassNotInherited.java`):

```java
public class InnerClassNotInherited {
    final String name;

    InnerClassNotInherited(String name) {
        this.name = name;
    }

    private class Inner {
        String outer() {
            return name;
        }
    }

    class Heir extends InnerClassNotInherited {
        Heir() {
            super("heir");
        }

        String created() {
            return new Inner().outer();
        }
    }

    public static void main(String[] args) {
        System.out.println(new InnerClassNotInherited("outer").new Heir().created());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` passes the instance of `Heir`, because it is a subclass of the class that declares `Inner`, so the program prints `heir`.
- Required `njavac` behavior: pass the instance of `InnerClassNotInherited`, so that the program prints `outer`.
- Current `njavac` status: implemented (`corpus/divergences/InnerClassNotInherited.java`).

#### Protected Field of an Enclosing Instance Read Without an Accessor (JLS 25 §6.6.2, JVMS 25 §5.4.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §6.6.2.1 permits an inner class to use a `protected` field that its enclosing class inherits from another package. JVMS 25 §5.4.4 permits this only through an object of the class that contains the code or of a subclass of it, so the enclosing class needs an accessor.
- Minimal reproducer (`l/Base.java` and `ProtectedOfEnclosingInstance.java`):

```java
package l;

public class Base {
    protected int value = 1;
}
```

```java
class ProtectedOfEnclosingInstance extends l.Base {
    class Inner extends Hiding {
        int outerValue() {
            return value;
        }
    }

    public static void main(String[] args) {
        System.out.println(new ProtectedOfEnclosingInstance().new Inner().outerValue());
    }
}

class Hiding extends l.Base {
    private int value = 2;
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits no accessor, because `Inner` itself is a subclass of `Base`. The program throws `IllegalAccessError`.
- Required `njavac` behavior: accept the program and print `1`.
- Current `njavac` status: implemented (`corpus/divergences/ProtectedOfEnclosingInstance`).

#### Accessor in a Class That Does Not Inherit the Field (JLS 25 §6.5.6.1, §8.2)

- OpenJDK JBS: None confirmed.
- Specification rule: a simple name denotes the field of the innermost enclosing class of which it is a member. A class whose superclass hides an inherited field with a `private` one has no such member (JLS 25 §8.2, §8.3), so the object is the instance of a class further out.
- Minimal reproducer (`l/Base.java` as above and `ProtectedOfHidingClass.java`):

```java
public class ProtectedOfHidingClass extends l.Base {
    static class Hiding extends l.Base {
        private int value = 2;
    }

    class Between extends Hiding {
        class Inner {
            int read() {
                return value;
            }
        }
    }

    public static void main(String[] args) {
        System.out.println(new ProtectedOfHidingClass().new Between().new Inner().read());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and calls an accessor in `Between`, the innermost subclass of `Base`, with the instance of `ProtectedOfHidingClass`. The class fails verification with a `VerifyError`.
- Required `njavac` behavior: accept the program and print `1`.
- Current `njavac` status: implemented (`corpus/divergences/ProtectedOfHidingClass`).

#### Accessor Found Before a Declared `default` Method (JLS 25 §15.12.4.4, JVMS 25 §5.4.3.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.12.4.4 runs the `default` method of `Named`, since no class declares a method with this signature. JVMS 25 §5.4.3.3 searches the superclasses before the superinterfaces and does not skip synthetic methods, so an added method must not have the name and descriptor of a declared one.
- Minimal reproducer (`l/Base.java` and `AccessorBeforeDefaultMethod.java`):

```java
package l;

public class Base {
    protected int twice(int value) {
        return 2 * value;
    }
}
```

```java
interface Named {
    default int access$000(Host host, int value) {
        return value;
    }
}

class Host extends l.Base {
    class Inner {
        int twice() {
            return Host.this.twice(4);
        }
    }
}

public class AccessorBeforeDefaultMethod extends Host implements Named {
    public static void main(String[] args) {
        AccessorBeforeDefaultMethod host = new AccessorBeforeDefaultMethod();
        System.out.println(host.access$000(host, 1));
        System.out.println(host.new Inner().twice());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and gives `Host` a synthetic method `static int access$000(Host, int)`. The call in `main` finds it and throws `IncompatibleClassChangeError: Expecting non-static method 'int Host.access$000(Host, int)'`.
- Required `njavac` behavior: print `1` and `8`.
- Current `njavac` status: implemented (`corpus/divergences/AccessorBeforeDefaultMethod`).

#### Accessor Reads the Hiding Field of Its Own Class (JLS 25 §13.1, §15.11.1)

- OpenJDK JBS: None confirmed.
- Specification rule: `C.f` denotes the member of `C`, and the class file names `C` as its qualifying class (JLS 25 §13.1), also where a class inside `C` hides the field.
- Minimal reproducer (`l/Base.java` and `AccessorOfHidingClass.java`):

```java
package l;

public class Base {
    protected static int value = 1;
}
```

```java
public class AccessorOfHidingClass extends l.Base {
    static class Hiding extends l.Base {
        static int value;

        static class Nested {
            static int read() {
                return AccessorOfHidingClass.value;
            }
        }
    }

    public static void main(String[] args) {
        System.out.println(Hiding.Nested.read());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits an accessor in `Hiding` whose instruction names the field of `Hiding`, so the program prints `0`. If the hiding field is an instance field, it throws `IncompatibleClassChangeError`.
- Required `njavac` behavior: print `1`.
- Current `njavac` status: implemented (`corpus/divergences/AccessorOfHidingClass`).

#### Compound Assignment Through an Accessor Evaluates the Right Operand First (JLS 25 §15.26.2)

- OpenJDK JBS: None confirmed.
- Specification rule: the value of the variable is saved before the right operand is evaluated, and a null object throws `NullPointerException` before that.
- Minimal reproducer (`l/Counter.java` and `CompoundThroughAccessor.java`):

```java
package l;

public class Counter {
    protected int count = 1;
}
```

```java
public class CompoundThroughAccessor extends l.Counter {
    class Inner {
        int add() {
            return count += (count = 10);
        }
    }

    static class Nested {
        static int operand() {
            System.out.println("operand");
            return 1;
        }

        static void add(CompoundThroughAccessor object) {
            object.count += operand();
        }
    }

    public static void main(String[] args) {
        System.out.println(new CompoundThroughAccessor().new Inner().add());
        try {
            Nested.add(null);
        } catch (NullPointerException e) {
            System.out.println("no object");
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: the accessor performs the whole assignment and takes the right operand as an argument, so the program prints `20`, `operand`, and `no object`.
- Required `njavac` behavior: print `11` and `no object`.
- Current `njavac` status: implemented with one accessor that reads and one that writes (`corpus/divergences/CompoundThroughAccessor`).

#### Accessor Initializes Its Class (JLS 25 §12.4.1)

- OpenJDK JBS: None confirmed.
- Specification rule: the use of an inherited member initializes no class but the one that declares a `static` member. A null object throws `NullPointerException` without any initialization.
- Minimal reproducer (`l/Base.java`, `Host.java`, and `AccessorInitialization.java`):

```java
package l;

public class Base {
    protected int value;
}
```

```java
class Host extends l.Base {
    static {
        System.out.println("initialized");
    }

    static class Nested {
        static int read(Host host) {
            return host.value;
        }
    }
}
```

```java
public class AccessorInitialization {
    public static void main(String[] args) {
        try {
            System.out.println(Host.Nested.read(null));
        } catch (NullPointerException e) {
            System.out.println("no object");
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: the accessor is a `static` method of `Host`, whose call initializes `Host` (JVMS 25 §5.5), so the program prints `initialized` before `no object`. A `static` member of `Base` used in `Nested` has the same effect. If the initializer of `Base` reads a `static` field of `Host`, it finds the default value instead of the one that the initializer of `Host` stores.
- Required `njavac` behavior: print only `no object`, and initialize only `Base` for a `static` member.
- Current `njavac` status: implemented for instance members (`corpus/divergences/AccessorInitialization`). The use of a `static` member returns `NJS1001` where the initialization can run an initializer, now or with a later version of the class path, and may not have begun (`corpus/unsupported/ProtectedStaticInitialization`).

#### Field of a Superclass Conflicts With the Synthetic Field of an Inner Class (JLS 25 §3.8, §8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §3.8 permits `this$0` as the name of a field, and no rule forbids an inner class to inherit it.
- Minimal reproducer (`InheritedOuterField.java`):

```java
public class InheritedOuterField {
    static class Base {
        InheritedOuterField this$0;
    }

    class Inner extends Base { // javac: error
        boolean separate() {
            return this$0 == null && InheritedOuterField.this != null;
        }
    }

    public static void main(String[] args) {
        System.out.println(new InheritedOuterField().new Inner().separate());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `the symbol this$0 conflicts with a compiler-synthesized symbol in Base`. If `Inner` itself declares the field, `javac` accepts the program and calls its own field `this$0$`.
- Required `njavac` behavior: accept the program and print `true`.
- Current `njavac` status: implemented (`corpus/divergences/InheritedOuterField.java`).

#### Declared Field Conflicts With the Synthetic Field for Assertions (JLS 25 §3.8, §14.10)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §3.8 permits `$assertionsDisabled` as the name of a field, and §14.10 forbids no class with an assertion to declare or inherit it.
- Minimal reproducer (`AssertionFieldOfSuperclass.java`):

```java
public class AssertionFieldOfSuperclass {
    static class Base {
        static boolean $assertionsDisabled = true;
    }

    static class Checked extends Base { // javac: error
        static int half(int value) {
            assert value % 2 == 0 : value;
            return value / 2;
        }
    }

    public static void main(String[] args) {
        System.out.println(Checked.half(4) + " " + Checked.$assertionsDisabled);
        Checked.$assertionsDisabled = false;
        System.out.println(Checked.half(5) + " " + Base.$assertionsDisabled);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `the symbol $assertionsDisabled conflicts with a compiler-synthesized symbol in Base`. If `Checked` itself declares the `boolean` field, `javac` refuses the program too.
- Required `njavac` behavior: accept the program and print `2 true` and `2 false`.
- Current `njavac` status: implemented (`corpus/divergences/AssertionFieldOfSuperclass.java`).

#### Field of an Interface Replaced by the Synthetic Field for Assertions (JLS 25 §8.3, §13.1)

- OpenJDK JBS: None confirmed.
- Specification rule: `Checked` inherits the fields of `Flags` (JLS 25 §8.3), and `Checked.$assertionsDisabled` denotes the inherited one.
- Minimal reproducer (`AssertionFieldOfInterface.java`):

```java
public class AssertionFieldOfInterface {
    interface Flags {
        boolean $assertionsDisabled = Boolean.parseBoolean("false");
        boolean $assertionsDisabled$1 = Boolean.parseBoolean("false");
    }

    static class Checked implements Flags {
        static int half(int value) {
            assert value % 2 == 0 : value;
            return value / 2;
        }
    }

    public static void main(String[] args) {
        System.out.println(Checked.half(5));
        System.out.println(Checked.$assertionsDisabled + " " + Checked.$assertionsDisabled$1);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. `Checked` gets a synthetic field `$assertionsDisabled`, and the reference `Checked.$assertionsDisabled` finds it instead of the one of `Flags`. Without `-ea` the program prints `true false` in the second line.
- Required `njavac` behavior: print `2` and `false false` without `-ea`. With `-ea`, `Checked.half(5)` throws an `AssertionError`, and the two fields still have the value `false`.
- Current `njavac` status: implemented (`corpus/divergences/AssertionFieldOfInterface.java`).

#### Compiler Crash on a Local Class That Extends a Later Capturing Class in a Constructor (JLS 25 §8.1.3, §14.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.1.3 permits the classes in a local class to use the effectively final variables around it, and §6.3 has a member class in scope in the whole body, also before its declaration.
- Minimal reproducer (`CapturedInConstructor.java`):

```java
public class CapturedInConstructor {
    static void run(int captured) {
        class Outer {
            Outer() {
                class Early extends Late { // javac: crash
                }
                System.out.println(new Early().read());
            }

            class Late {
                int read() {
                    class Reader {
                        int read() {
                            return captured;
                        }
                    }
                    return new Reader().read();
                }
            }
        }
        new Outer();
    }

    public static void main(String[] args) {
        run(3);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` crashes with `java.lang.AssertionError` in `Lower.loadFreevar`. The program compiles if `Late` uses the variable directly, or if a method contains `Early`.
- Required `njavac` behavior: accept the program and print `3`.
- Current `njavac` status: implemented (`corpus/divergences/CapturedInConstructor.java`).

#### Class That Extends a Later Capturing Member Class of Its Enclosing Class (JLS 25 §8.1.3, §15.9.5)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.9.5 permits an anonymous class to extend any accessible class in scope, and §6.3 has a member class in scope in the whole body, also before its declaration.
- Minimal reproducer (`ExtendsLaterCapturing.java`):

```java
public class ExtendsLaterCapturing {
    static void run(int captured) {
        class Outer {
            int read() {
                return new Late() {
                }.value();
            }

            class Late extends Outer {
                int value() {
                    return captured;
                }
            }
        }
        System.out.println(new Outer().read());
    }

    public static void main(String[] args) {
        run(5);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. The constructor of the anonymous class reads the field `val$captured` of its own object before the constructor of the superclass runs, so the program throws `VerifyError`. A local or member class in place of the anonymous one has the same defect. The program is correct if `Late` does not extend `Outer`.
- Required `njavac` behavior: accept the program and print `5`.
- Current `njavac` status: implemented (`corpus/divergences/ExtendsLaterCapturing.java`).

#### Superclass Name in a Block Skips a Local Class (JLS 25 §6.3, §6.4.1)

- OpenJDK JBS: None confirmed.
- Specification rule: by JLS 25 §6.3 the scope of a local class includes the blocks inside its block, and by §6.4.1 it shadows a member class of the same name there.
- Minimal reproducer (`ExtendsShadowingLocal.java`):

```java
public class ExtendsShadowingLocal {
    static class Base {
        String name() {
            return "member";
        }
    }

    public static void main(String[] args) {
        class Base {
            String name() {
                return "local";
            }
        }
        {
            class Derived extends Base {
            }
            System.out.println(new Derived().name());
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `member`. The defect needs a block or `switch` between the two local classes, and concerns only the names after `extends` and `implements`: `new Base()` in the block denotes the local class. For `interface Derived extends Base`, `javac` accepts the program although the local `Base` is a class.
- Required `njavac` behavior: print `local`.
- Current `njavac` status: implemented (`corpus/divergences/ExtendsShadowingLocal.java`).

#### Captured Variable Not Reachable in a `static` Class (JLS 25 §8.8.7.1, §15.9.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.9.2 and §8.8.7.1 permit to create or extend a local class of a `static` method in the same `static` method, also from a `static` class or an interface inside it.
- Minimal reproducer (`LocalClassWithoutVariable.java`):

```java
public class LocalClassWithoutVariable {
    static void run(int captured) {
        class Local {
            int read() {
                return captured;
            }
        }
        class Around {
            static class Fixed extends Local {
            }
        }
        System.out.println(new Around.Fixed().read());
    }

    public static void main(String[] args) {
        run(1);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. The constructor of `Fixed` reads the field `val$captured` of an object that does not exist, so the program throws `VerifyError`. A class file with `x.new In()` in a `static` method, where `In` is an inner class of another local class and uses a variable, is not valid either. If `Fixed` creates a `Local` in a method instead, the program prints `0`, and in a local interface with such code the field `val$captured` makes the class file invalid.
- Required `njavac` behavior: accept the program and print `1`.
- Current `njavac` status: implemented (`corpus/divergences/LocalClassWithoutVariable.java`, `corpus/divergences/CapturedInStaticClass.java`), except in the methods of an interface and where a `static` member creates an object that needs the value, which return `NJS1001` (`corpus/unsupported/CapturedValueInInterface.java`).

#### `static` Class That Extends a Local Class With an Enclosing Instance Accepted (JLS 25 §8.8.7.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.8.7.1 makes the implicit call of the superclass constructor an error if the superclass is a local class with an immediately enclosing instance, and the class that contains the call has none.
- Minimal reproducer (`StaticExtendsLocal.java`):

```java
public class StaticExtendsLocal {
    int value = 1;

    void run() {
        class Local {
            int read() {
                return value;
            }

            static class Fixed extends Local { // error: NJS0001
            }
        }
        System.out.println(new Local.Fixed().read());
    }

    public static void main(String[] args) {
        new StaticExtendsLocal().run();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the constructor of `Fixed` reads the field `this$0` of an object that does not exist, so the program throws `VerifyError`. If `Fixed` is a member of another local class than `Local`, `javac` ends with a `StackOverflowError` in `Lower`.
- Required `njavac` behavior: reject the program with `NJS0001`.
- Current `njavac` status: implemented (`corpus/divergences/StaticExtendsLocal.java`).

#### Type Arguments Before the Dot in the Type After `new` Accepted (JLS 25 §15.9)

- OpenJDK JBS: None confirmed.
- Specification rule: the type after `new` in a class instance creation expression is a list of identifiers with dots, and only the last one can be followed by type arguments or `<>` (JLS 25 §15.9). The type of an array creation is a `ClassOrInterfaceType` and has no such limit (§15.10.1).
- Minimal reproducer (`CreationAfterTypeArguments.java`):

```java
public class CreationAfterTypeArguments {
    class Outer<A> {
        class In<B> { }
        Object create() { return new Outer<Integer>.In<String>(); }
    }

    public static void main(String[] args) {
        CreationAfterTypeArguments test = new CreationAfterTypeArguments();
        System.out.println(test.new Outer<String>().create() != null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `true`. The object belongs to an `Outer<String>`, although the expression names an `Outer<Integer>`. If `In` has no type parameters, `javac` accepts `new Outer<Integer>.In()`, too. It refuses a `static` member class, because that cannot be selected from a parameterized type.
- Required `njavac` behavior: reject the expression with `NJP0001`.
- Current `njavac` status: implemented for class files, verified by a compiler test and by `CreationAfterTypeArguments` in `corpus/divergences/`. The reproducer itself returns `NJP1001`, because it declares a generic class.

#### Type Arguments Accepted in the Type of a `catch` Parameter (JLS 25 §4.3, §4.11, §14.20)

- OpenJDK JBS: None confirmed.
- Specification rule: "If type arguments appear anywhere in a class or interface type, it is a parameterized type" (JLS 25 §4.3). An exception parameter declaration and a `throws` clause "disallow a parameterized reference type altogether" (§4.11). This is about the written type, also if the class that it names gets no type arguments.
- Minimal reproducer (`CatchWithTypeArguments.java`):

```java
public class CatchWithTypeArguments {
    static class Plain {
        class Fault extends Exception { }
    }

    static class Sub<X> extends Plain { }

    public static void main(String[] args) {
        try {
            throw new Plain().new Fault();
        } catch (Sub<String>.Fault e) {
            System.out.println("caught");
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `caught`. It refuses `Exception<String>` and a `static` member class after type arguments there. In `throws Sub<String>.Fault` it reports a syntax error at the `<`.
- Required `njavac` behavior: reject the type in both clauses with `NJS0001`.
- Current `njavac` status: implemented, verified by compiler tests and by `CatchWithTypeArguments` in `corpus/divergences/`. The reproducer itself returns `NJP1001`, because it declares a generic class.

#### Inner Class of a Generic Class Cannot Extend `Throwable` (JLS 25 §8.1.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.1.2 makes it an error "if a generic class is a direct or indirect subclass of Throwable", and a class is generic "if the class declaration declares one or more type variables". An inner class without type parameters of its own is not generic, also in a generic class. §4.11 gives as a reason that "the type of an exception is non-generic", but the rule there only concerns types in which type arguments appear, and the type of `new Outer<String>().new Fault()` stands in neither clause.
- Minimal reproducer (`InnerException.java`):

```java
public class InnerException {
    static class Outer<T> {
        class Fault extends Exception { }
    }

    public static void main(String[] args) {
        System.out.println(new Outer<String>().new Fault().getMessage());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` reports `a generic class may not extend java.lang.Throwable` at `Exception`.
- Required `njavac` behavior: accept the class. The program then prints `null`.
- Current `njavac` status: needs Generic declarations in [Roadmap](ROADMAP.md). With such a class in a class file, a name such as `D.Fault` with `class D extends Outer<String>` returns `NJS1001` in `throws` and `catch`; see [Known Issues](KNOWN-ISSUES.md#inner-classes-that-a-subclass-of-a-generic-class-names).

#### `static` Member of a Class Without Type Parameters Refused After Type Arguments (JLS 25 §4.3, §4.5.2)

- OpenJDK JBS: None confirmed.
- Specification rule: `T.id` names "an accessible member type of T" (JLS 25 §4.3). If `T` has type arguments, `id` cannot be a "static member that is declared in a generic class or interface" (§4.5.2), and not a generic class without type arguments (§4.8). A class is generic only if its own declaration has type parameters (§8.1.2). No rule refuses a `static` member class that a class without type parameters declares, which can be a superclass of the class in `T` or an inner class of it.
- Minimal reproducer (`StaticMemberOfPlainClass.java`):

```java
public class StaticMemberOfPlainClass {
    static class Plain {
        static class Label { }
    }

    static class Outer<A> extends Plain {
        class In {
            static class Nest { }
        }
    }

    static Outer<String>.In.Nest nest = new Outer.In.Nest();
    static Outer<String>.Label label = new Outer.Label();

    public static void main(String[] args) {
        System.out.println(nest != null && label != null);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` reports `cannot select a static class from a parameterized type` for both fields. With `class Sub extends Outer<String>` it reports the same for `Sub.In.Nest`, also after `extends`.
- Required `njavac` behavior: accept both types. The program then prints `true`.
- Current `njavac` status: implemented for class files, verified by compiler tests and by `StaticMemberOfPlainClass` in `corpus/divergences/`. The reproducer itself returns `NJP1001`, because it declares a generic class.

#### Inherited Inner Class of a Local Class Refused (JLS 25 §8.2, §15.9.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.2 lets `Derived` inherit the member class `Member`, and §15.9.2 takes the object of `Derived` as its enclosing instance in `new Member()`.
- Minimal reproducer (`InheritedMemberOfLocal.java`):

```java
public class InheritedMemberOfLocal {
    static void run(int captured) {
        class Base {
            class Member {
                int read() {
                    return captured;
                }
            }
        }
        class Derived extends Base {
            int read() {
                return new Member().read(); // javac: error
            }
        }
        System.out.println(new Derived().read());
    }

    public static void main(String[] args) {
        run(4);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `no enclosing instance of type Base is in scope`. It accepts the program if `Base` and `Derived` are member classes.
- Required `njavac` behavior: accept the program and print `4`.
- Current `njavac` status: implemented (`corpus/divergences/InheritedMemberOfLocal.java`).

#### Captured Variable Conflicts With a Declared Field (JLS 25 §3.8, §8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §3.8 permits `val$captured` as the name of a field, and no rule forbids it in a local class.
- Minimal reproducer (`CapturedFieldName.java`):

```java
public class CapturedFieldName {
    static int read(int captured) {
        class Local { // javac: error
            int val$captured = 1;

            int sum() {
                return captured + val$captured;
            }
        }
        return new Local().sum();
    }

    public static void main(String[] args) {
        System.out.println(read(4));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error while generating class Local`, because the class file would have two fields with one name and type.
- Required `njavac` behavior: accept the program and print `5`.
- Current `njavac` status: implemented (`corpus/divergences/CapturedFieldName.java`).

#### Forward Reference in a Local Interface Accepted (JLS 25 §8.3.3, §9.3.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.3.3 forbids the use of a `static` field by its simple name in its own initializer, and §9.3.1 applies this to the fields of interfaces.
- Minimal reproducer (`LocalForwardReference.java`):

```java
public class LocalForwardReference {
    public static void main(String[] args) {
        interface Local {
            int VALUE = VALUE + 1; // error: NJS0001
        }
        System.out.println(Local.VALUE);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `1`. It refuses the same field in a top-level or member interface.
- Required `njavac` behavior: reject the program with `NJS0001`.
- Current `njavac` status: implemented (`corpus/divergences/LocalForwardReference.java`).

#### Package-Access Method Not Overridden Across a Class of Another Package (JLS 25 §8.4.8.1)

- OpenJDK JBS: None confirmed.
- Specification rule: by JLS 25 §8.4.8.1, `C.m` overrides `A.m` if `A.m` has package access in the package of `C`, also if a class between the two is in another package and does not inherit `A.m`. A call of `A.m` on a `C` then runs `C.m` (§15.12.4.4).
- Minimal reproducer (`p/A.java`, `q/B.java`, and `p/C.java`):

```java
package p;
public class A {
    Object m() { return "A"; }
    public static Object call(A a) { return a.m(); }
}
```

```java
package q;
public class B extends p.A {}
```

```java
package p;
public class C extends q.B {
    String m() { return "C"; }
    public static void main(String[] args) {
        System.out.println(call(new C()));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits no bridge method `Object m()` in `C`, so `java -Xverify:all p.C` prints `A`. With the result type `Object` in `C`, the program prints `C`. `javac` still checks the override: it rejects a `long m()` in `C`.
- Required `njavac` behavior: emit the bridge method, so that the program prints `C`.
- Current `njavac` status: prints `C`, verified by compiler tests.

#### Abstract Package-Access Method Implemented by a Class of Another Package (JLS 25 §8.1.1.1, §8.4.8.1)

- OpenJDK JBS: None confirmed.
- Specification rule: a class that is not `abstract` is an error if a superclass has an `abstract` method with package access that nothing overrides (JLS 25 §8.1.1.1). A method of another package does not override it (§8.4.8.1).
- Minimal reproducer (`p/A.java`, `q/B.java`, and `p/C.java`):

```java
package p;
public abstract class A {
    abstract void m();
    public static void call(A a) { a.m(); }
}
```

```java
package q;
public abstract class B extends p.A {
    public void m() {}
}
```

```java
package p;
public class C extends q.B {
    public static void main(String[] args) { call(new C()); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all p.C` throws `AbstractMethodError` in `A.call`.
- Required `njavac` behavior: return `NJS0001` for `C`.
- Current `njavac` status: returns `NJS0001`, verified by compiler tests.

#### Superclass Depends on the Order of the Source Files (JLS 25 §6.4.1, §7.5.3)

- OpenJDK JBS: None confirmed.
- Specification rule: `import static b.A.Builder` imports the member class that `A` inherits from `Calendar` (JLS 25 §7.5.3). It shadows the class `b.Builder` of another file (§6.4.1), so `B` extends `Calendar.Builder`.
- Minimal reproducer (`A.java`, `B.java`, and `Builder.java`, compiled in this order):

```java
package b;
import static b.B.*;
public class A extends java.util.GregorianCalendar {}
```

```java
package b;
import static b.A.Builder;
public class B extends Builder {
    public static void main(String[] args) {
        Object o = new B();
        System.out.println(o instanceof java.util.Calendar.Builder);
    }
}
```

```java
package b;
public class Builder {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, `B` extends `b.Builder`, and the program prints `false`. With `B.java` first, it prints `true`. Without `Builder.java`, `javac` rejects the program in the order above.
- Required `njavac` behavior: extend `Calendar.Builder` in every order.
- Current `njavac` status: prints `true` in both orders, verified by compiler tests.

#### Bridge Replaces an Unrelated Package-Access Method (JLS 25 §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: `X.put(Integer)` overrides `Mid.put(U)`, whose erasure is `put(Object)`. `Box.put(T)` has the same erasure, is accessible in `q.X`, and takes a `String` there, so `X.put(Integer)` does not override it. JLS 25 §8.4.8.3 makes this a compile-time error.
- Minimal reproducer (`q/Box.java`, `p/Mid.java`, `p/Duo.java`, and `q/X.java`):

```java
package q;
public class Box<T> {
    void put(T t) {}
}
```

```java
package p;
public class Mid<U> extends q.Box<String> {
    public void put(U u) {}
}
```

```java
package p;
public class Duo extends Mid<Integer> {}
```

```java
package q;
public class X extends p.Duo {
    public void put(Integer i) {}
    public static void main(String[] args) {
        Box<String> box = new X();
        box.put("s");
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. The bridge method `put(Object)` of `X` replaces `Box.put`, so `java q.X` throws `java.lang.ClassCastException` in a program without casts.
- Required `njavac` behavior: reject `X.put` with `NJS0001`.
- Current `njavac` status: rejects `X` as required if the other classes are class files, verified by compiler tests. Generic source classes are unsupported.

#### Inaccessible Static Method Skipped in Favor of the One It Hides (JLS 25 §8.4.8, §15.12.2.1)

- OpenJDK JBS: None confirmed.
- Specification rule: a class does not inherit a method that it hides (JLS 25 §8.4.8), so `p.B` has only its own `m`, which is `protected` and not accessible in `q.Main` (§6.6.2). No member of `p.B` is potentially applicable (§15.12.2.1).
- Minimal reproducer (`q/A.java`, `p/B.java`, and `q/Main.java`):

```java
package q;
public class A {
    protected static String m() { return "A"; }
}
```

```java
package p;
public class B extends q.A {
    protected static String m() { return "B"; }
}
```

```java
package q;
public class Main {
    public static void main(String[] args) {
        System.out.println(p.B.m());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits `invokestatic p/B.m`, and `java q.Main` throws `java.lang.IllegalAccessError`.
- Required `njavac` behavior: reject the call with `NJS0001`.
- Current `njavac` status: rejects the call as required, verified by compiler tests.

#### Call Selects an Interface Method but Runs an Unrelated Superclass Method (JLS 25 §8.2, §15.12.4)

- OpenJDK JBS: None confirmed.
- Specification rule: `X` does not inherit `A.m`, which has package access in another package (JLS 25 §8.2), so `x.m()` in `A` selects `I.m` (§15.12.2), which `Y.m` implements (§15.12.4.4).
- Minimal reproducer (`p/A.java`, `q/X.java`, and `q/Y.java`):

```java
package p;
public class A {
    String m() { return "A"; }
    public static String call(q.X x) { return x.m(); }
}
```

```java
package q;
interface I { String m(); }
public abstract class X extends p.A implements I {}
```

```java
package q;
public class Y extends X {
    public String m() { return "Y"; }
    public static void main(String[] args) { System.out.println(call(new Y())); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and emits `invokevirtual q/X.m`. The JVM searches the superclasses before the interfaces (JVMS 25 §5.4.3.3) and finds `A.m`, so `java -Xverify:all q.Y` prints `A`. If `A.m` is `private` or not accessible at the call, such a call throws `IllegalAccessError`; the `private` methods of `Object`, such as `wait0(long)`, count too.
- Required `njavac` behavior: call `Y.m`, so that the program prints `Y`, or refuse the call.
- Same cause with equal erased parameters: a class `P` with `private void m(List<String>)`, a `default void m(List<Integer>)` in `I`, and `class Q extends P implements I`, all in one top-level class. `q.m(integers)` for a `Q` selects `I.m`, and the program runs `P.m`. `i.m(integers)` for the same object as an `I` runs `I.m`. By [another rule](#erased-parameters-of-an-accessible-method-that-is-not-inherited-accepted-jls-25-8483) `Q` is an error already.
- Current `njavac` status: returns `NJS1001` for such a call, verified by compiler tests.

#### Inherited `default` Method Fails Beside a Package-Access Superclass Method (JLS 25 §8.4.8, §15.12.4.4)

- OpenJDK JBS: None confirmed.
- Specification rule: `X` does not inherit `A.m`, which has package access in another package, but it inherits the `default` method `I.m` (JLS 25 §8.4.8), which `i.m()` runs (§15.12.4.4).
- Minimal reproducer (`p/A.java` and `q/X.java`):

```java
package p;
public class A {
    void m() {}
}
```

```java
package q;
interface I { default void m() { System.out.println("I"); } }
public class X extends p.A implements I {
    public static void main(String[] args) {
        I i = new X();
        i.m();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all q.X` throws `java.lang.IllegalAccessError`, because the JVM selects `A.m` for the call through the interface (JVMS 25 §5.4.6).
- Required `njavac` behavior: run `I.m`, or refuse `X`.
- Current `njavac` status: returns `NJS1001` for `X`, verified by compiler tests.

#### Bridge for an Inherited Implementation Replaces a Package-Access Method (JLS 25 §8.4.8.1, §15.12.4.4)

- OpenJDK JBS: None confirmed.
- Specification rule: `B.m` does not override `A.m`, which has package access in another package (JLS 25 §8.4.8.1), and `X` declares no method. So `a.m()` runs `A.m` (§15.12.4.4).
- Minimal reproducer (`p/A.java`, `q/B.java`, and `p/X.java`):

```java
package p;
public class A {
    Object m() { return "A"; }
}
```

```java
package q;
public class B extends p.A {
    public String m() { return "B"; }
}
```

```java
package p;
interface I { Object m(); }
public class X extends q.B implements I {
    public static void main(String[] args) {
        A a = new X();
        System.out.println(a.m());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. `X` gets a bridge method `Object m()` that calls `B.m`, and the bridge overrides `A.m` in the JVM, so `java -Xverify:all p.X` prints `B`. The same happens to an overload if `X` extends a class of another package that extends `p.Y`: `p.Z` declares `int compareTo(Object)`, its subclass `p.Y` declares `public int compareTo(Delayed)`, and `X` implements `java.util.concurrent.Delayed`. A call of `Z.compareTo` with a `String` then throws `java.lang.ClassCastException`, although JLS 25 §8.4.8.3 forbids `X`. No interface is needed if `q.B` is a `protected static` member class with a `public void m()`, `A.m` has the same descriptor, and `X` is a `public` member class of a class in `p` that extends the class around `q.B`: `X` gets a bridge that makes `B.m` accessible, and the program runs `B.m`.
- Required `njavac` behavior: print `A`, or refuse `X`; refuse the class with the overload.
- Current `njavac` status: returns `NJS1001` for `X`, verified by compiler tests.

#### Erasure Clash Through a Package-Access Method Accepted in Another Package (JLS 25 §8.4.8.1, §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: `C.put` overrides `A.put(T)`, whose erasure is `put(Object)`. `X.put(Object)` has that erasure, but its signature is not a subsignature of that of `C.put`, a member of the superclass that is accessible from `X`. So `X` is an error (JLS 25 §8.4.8.3). The same holds for a method of an interface or its bridge in place of `X.put`.
- Minimal reproducer (`p/A.java`, `p/C.java`, and `q/X.java`):

```java
package p;
public class A<T> {
    String put(T t) { return "A"; }
    public static String call(A<CharSequence> a) { return a.put("s"); }
}
```

```java
package p;
public class C extends A<CharSequence> {
    public String put(CharSequence s) { return "C"; }
}
```

```java
package q;
public class X extends p.C {
    public String put(Object o) { return "X"; }
    public static void main(String[] args) { System.out.println(p.A.call(new X())); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. `X.put(Object)` replaces the bridge method of `C`, so `java -Xverify:all q.X` prints `X`, although `X.put` does not override `A.put`.
- Required `njavac` behavior: reject `X` with `NJS0001`.
- Current `njavac` status: rejects `X` as required if `A` and `C` are class files, verified by compiler tests.

#### `super.m()` Accepted for an Abstract Superclass Method Beside a `default` Method (JLS 25 §15.12.2.5, §15.12.3)

- OpenJDK JBS: None confirmed.
- Specification rule: `X` inherits the `abstract` method `Y.m` and the `default` method `D.m` with the same signature. The most specific method is then considered to be `abstract` (JLS 25 §15.12.2.5), and `super.m()` must not select an `abstract` method (§15.12.3).
- Minimal reproducer (`Z.java`):

```java
interface D { default void m() {} }
abstract class Y { public abstract void m(); }
abstract class X extends Y implements D {}
class Z extends X {
    public void m() { super.m(); }
    public static void main(String[] args) { new Z().m(); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all Z` throws `java.lang.AbstractMethodError`.
- Required `njavac` behavior: reject the call with `NJS0001`.
- Current `njavac` status: rejects the call as required, verified by compiler tests.

#### Inherited Superclass Method Bypasses Erasure-Clash Checks Against Generic Interface `default` Method (JLS 25 §8.4.8.1, §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.4.8.1 and §8.4.8.3 reject a class `B` inheriting method `m1` from superclass `A` and accessible method `m2` from interface `I<String>` when `m1` is not a subsignature of `m2` as a member of `I<String>` and both declared signatures have the same erasure.
- Minimal reproducer (`ErasureClashDefault.java`):

```java
public class ErasureClashDefault {
    interface I<T> { default T m(T t) { return t; } }
    static class A { public Object m(Object o) { return 42; } }
    static class B extends A implements I<String> {}
    public static void main(String[] args) {
        I<String> i = new B();
        String s = i.m("x");
        System.out.println(s);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings and emits no bridge method on `B`; `java -Xverify:all ErasureClashDefault` throws `java.lang.ClassCastException: class java.lang.Integer cannot be cast to class java.lang.String`. `javac` also accepts an `abstract` class with this clash if the method of the interface is `abstract`. Variants also trigger generic-parameter `ClassCastException`, uncaught checked `IOException`, `IllegalAccessError` (protected/package-private `A.m`), and dispatch divergence on covariant `A.m`. Controls removing `default` or declaring `m(Object)` directly in `B` reject properly.
- Required `njavac` behavior: reject with `NJS0001` per JLS 25 §8.4.8.3.
- Current `njavac` status: returns `NJP1001` for `B`, because `implements` takes no type arguments yet. A class that inherits `I<String>` through an interface of the class path, or both methods from a superclass of the class path, returns `NJS0001` as required, verified by compiler tests. The rest is planned with Parameterized types in source; Generic declarations in [Roadmap](ROADMAP.md).

#### Superclass `private` Method Erroneously Rejected Against Interface Method When a Supertype Is Raw (JLS 25 §8.4.8, §8.4.8.1)

- OpenJDK JBS: `JDK-8399076`.
- Specification rule: JLS 25 §8.4.8 and §8.4.8.1 never inherit `private` (or `private static`) superclass methods; they cannot override or implement interface methods.
- Minimal reproducer (`RawPrivateImpl.java`):

```java
class RawPrivateImpl {
    interface I { default void m() {} }
    static class B<T> { private int m() { return 0; } }
    static class S extends B implements I {}
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: m() in B cannot implement m() in I` (`attempting to assign weaker access privileges; was public`). The same rejection occurs for `private static`, abstract interface methods, raw interfaces with non-generic superclasses, and indirect raw supertypes. Parameterized `extends B<String>` compiles cleanly.
- Required `njavac` behavior: ignore `private` superclass methods during override/implementation checks and accept `RawPrivateImpl.java`.
- Current `njavac` status: accepts such a class if `B` is the class of a class file, verified by `PrivateMethodOfRawSuperclass` in `corpus/divergences`. The program itself needs Generic declarations in [Roadmap](ROADMAP.md).

#### Overridden Superclass Method Checked Against an Interface Method (JLS 25 §8.4.8)

- OpenJDK JBS: None confirmed.
- Specification rule: `B.m` overrides `A.m`, so `A.m` is no member of `B`, and `C` inherits only `B.m` from its superclass (JLS 25 §8.4.8). `B.m` is `public` and has a suitable result type, so `C` is valid beside `I.m`.
- Minimal reproducer (`Main.java`):

```java
interface I { Object m(); }
abstract class A { protected Object m() { return "A"; } }
abstract class B extends A { public abstract String m(); }
abstract class C extends B implements I {}
class Main extends C {
    public String m() { return "Main"; }
    public static void main(String[] args) { I i = new Main(); System.out.println(i.m()); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: m() in A cannot implement m() in I` (`attempting to assign weaker access privileges; was public`), also if `I.m` is a `default` method.
- Required `njavac` behavior: accept the program, which prints `Main`.
- Current `njavac` status: accepts such classes, verified by compiler tests.

#### `I.super.m()` Accepted for Implicitly Declared `Object` Methods on Empty Interfaces (JLS 25 §9.2, §15.12.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §9.2 states that an interface with no direct superinterfaces implicitly declares a `public abstract` member method corresponding to each `public` instance method of `Object`, unless a method with the same signature, same return type, and a compatible `throws` clause is explicitly declared by the interface; JLS 25 §15.12.3 rejects `TypeName.super.m(...)` when the compile-time declaration is `abstract`.
- Minimal reproducer (`EmptyIfaceSuperObj.java`):

```java
public class EmptyIfaceSuperObj {
    interface A {}
    static class Base { public String toString() { return "Base"; } }
    static class Sub extends Base implements A {
        public String toString() { return A.super.toString(); }
    }
    public static void main(String[] args) {
        System.out.println(new Sub().toString());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, emits `invokespecial` targeting `InterfaceMethod EmptyIfaceSuperObj$A.toString:()Ljava/lang/String;`, and `java -Xverify:all EmptyIfaceSuperObj` prints `EmptyIfaceSuperObj$Sub@...` (bypassing `Base.toString()`; `getClass()`, `notify()`, and `wait()` are also accepted). Explicitly declaring `String toString();` inside `A` fails with `error: abstract method toString() in A cannot be accessed directly`.
- Required `njavac` behavior: reject `I.super.m()` for implicitly declared `Object` methods with `NJS0001`.
- Current `njavac` status: rejects the call as required, verified by compiler tests.

#### Static Interface Method With the Erased Parameters of an Inherited Method Accepted (JLS 25 §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.4.8.3 forbids a method, `static` or not, whose erased parameters are those of a method of a supertype that is accessible from the interface, if its signature is not a subsignature of that method. `Delayed` inherits `compareTo(T)` from `Comparable<Delayed>`, whose erasure is `compareTo(Object)`.
- Minimal reproducer (`StaticErasure.java`):

```java
interface StaticErasure extends java.util.concurrent.Delayed {
    static int compareTo(Object other) { return 1; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. The same method with `private` in place of `static` fails with a name clash.
- Required `njavac` behavior: reject the method with `NJS0001`.
- Current `njavac` status: rejects the method as required, verified by compiler tests.

#### Erased Parameters of an Accessible Method That Is Not Inherited Accepted (JLS 25 §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: a class or interface `C` must not have a method `m1`, declared or inherited, whose name and erased parameters are those of a method `m2` that `C` or a supertype of it declares, if "m2 is accessible (§6.6) from C" and the signature of `m1` is not a subsignature of that of `m2` (JLS 25 §8.4.8.3). The rule asks only for access to `m2`, and not whether `C` inherits it. A `private` method is accessible in the whole body of the top-level class (§6.6.1).
- Minimal reproducer (`PrivateErasure.java`):

```java
import java.util.List;
class PrivateErasure {
    static class A { private void m(List<String> a) {} }
    static class B extends A { void m(List<Integer> a) {} }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`. It also accepts `m(List<Integer>)` in a class or interface below an interface with a `static` `m(List<String>)`, or with a `private` one in the same top-level class or interface, a class `p.C` below a `q.B` with that method if `m(List<String>)` of the superclass `p.A` has package access, and an `abstract` class whose superclass overrides an `m(List<String>)` with an `abstract` `m(List)`, beside an interface with `m(List<Integer>)`, also if the three methods are in interfaces.
- Required `njavac` behavior: reject each of them with `NJS0001`.
- Current `njavac` status: rejects the form with three interfaces, and accepts the others, without an effect on the method that a call runs (see [Known Issues](KNOWN-ISSUES.md#rare-supertypes)).

#### Static Method Refused After `I.super` (JLS 25 §15.12.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.12.3 lists the errors of `TypeName.super.m(...)`: an `abstract` method, a static or early construction context, and a method that another direct supertype overrides. A `static` method is none of them. §15.12.3 forbids `static` interface methods only after an expression.
- Minimal reproducer (`StaticSuper.java`):

```java
interface Helper { static int m() { return 1; } }
class StaticSuper implements Helper {
    int f() { return Helper.super.m(); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1`.
- Required `njavac` behavior: accept the call, or refuse it as unsupported.
- Current `njavac` status: returns `NJS1001`, verified by compiler tests.

#### Call Selects a `default` Method That a Subinterface Overrides (JLS 25 §8.4.8, §15.12.2.1)

- OpenJDK JBS: None confirmed.
- Specification rule: `Middle` inherits `Fixed.m`, which overrides the first method of `Base` from `Middle` (JLS 25 §8.4.8.1). So `Below` does not inherit that method from `Base`, although it names the interface again (§8.4.8). `Fixed.m` has no variable arity, and only the second method of `Base` can take two arguments.
- Minimal reproducer (`ReplacedDefaultMethod.java`):

```java
public class ReplacedDefaultMethod {
    interface Base {
        default String m(String... texts) { return "Base"; }
        default String m(Object... objects) { return "Object"; }
    }
    interface Fixed extends Base {
        default String m(String[] texts) { return "Fixed"; }
    }
    static class Middle implements Fixed {}
    static class Below extends Middle implements Base {}
    public static void main(String[] args) {
        System.out.println(new Below().m("x", "y"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and selects the first method of `Base`, so the program prints `Fixed`. It also selects such a method if the superclass or the type of the expression before the `.` is raw and the class has replaced the method with its type arguments. For example, `B<U>` declares `m(U)` and implements an interface with the `default` method `<V extends String> m(V)`. `C<T> extends B<String>` has only `B.m`, but `javac` also finds the `default` method for an expression of the raw type `C`. The same happens if a type of the class path between the class of the call and `Base` was compiled before the `default` method was added, and has a method with this signature that is `private`, `static` in an interface, or has package access. With package access, the call can end with `IllegalAccessError`.
- Required `njavac` behavior: select the second method of `Base`, so that the program prints `Object`.
- Current `njavac` status: implemented (`corpus/divergences/ReplacedDefaultMethod.java`).

#### `default` Method Beside an Inherited `abstract` One Not Found (JLS 25 §8.4.8, §15.12.2.5)

- OpenJDK JBS: None confirmed.
- Specification rule: only a concrete method that a class inherits from its superclass keeps it from inheriting a `default` method with the same signature (JLS 25 §8.4.8). `Middle.m` is `abstract` and does not override `Texts.m`, as `Middle` does not implement `Texts`. So `Both` has both methods. Only `Texts.m` and `Sequences.m(CharSequence...)` have variable arity, and the first is more specific (§15.12.2.5).
- Minimal reproducer (`DefaultBesideAbstract.java`):

```java
interface Texts {
    default String m(String... values) {
        return "Texts";
    }
}

abstract class Sequences {
    public String m(String[] values) {
        return "Sequences(String[])";
    }

    public String m(CharSequence... values) {
        return "Sequences(CharSequence...)";
    }
}

abstract class Middle extends Sequences {
    public abstract String m(String[] values);
}

abstract class Both extends Middle implements Texts {
}

public class DefaultBesideAbstract extends Both {
    public String m(String[] values) {
        return "own";
    }

    public static void main(String[] args) {
        Both both = new DefaultBesideAbstract();
        System.out.println(both.m("x", "y"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and selects `Sequences.m(CharSequence...)`, so the program prints `Sequences(CharSequence...)`.
- Required `njavac` behavior: select `Texts.m`. The object overrides it, so the program prints `own`.
- Current `njavac` status: selects the method as required, verified by `corpus/divergences/DefaultBesideAbstract.java`.

#### Class Refused Although Its Superclass Implements an Abstract Package-Access Method (JLS 25 §8.1.1.1, §8.4.8.1)

- OpenJDK JBS: None confirmed.
- Specification rule: in `B`, both methods of `A` have the signature `m(String)`. `B` has only the concrete one (JLS 25 §8.4.8), which overrides the `abstract` one from `B` (§8.4.8.1). So `C` does not have to be `abstract` (§8.1.1.1).
- Minimal reproducer (`p/A.java`, `p/B.java`, and `q/C.java`):

```java
package p;
public abstract class A<T> {
    abstract String m(T t);
    public String m(String s) { return "String"; }
}
```

```java
package p;
public abstract class B extends A<String> {}
```

```java
package q;
public class C extends p.B {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `C is not abstract and does not override abstract method m(String) in A`.
- Required `njavac` behavior: accept `C`.
- Current `njavac` status: accepts `C` below class files of `A` and `B`, verified by compiler tests.

A call can also select the `abstract` method that the class does not have. In `AbstractBesideConcrete.java`, `Impl` has the concrete `m(String[])` and not `m(T...)`, which has the same signature there, so only `m(Object...)` applies to a `String` (§15.12.2.4):

```java
public class AbstractBesideConcrete {
    static abstract class G<T extends CharSequence> {
        abstract String m(T... values);
        String m(String[] values) { return "String[]"; }
        String m(Object... values) { return "Object..."; }
    }
    static class Impl extends G<String> { }
    public static void main(String[] args) {
        System.out.println(new Impl().m("a"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `String[]`.
- Required `njavac` behavior: print `Object...`.
- Current `njavac` status: with `G` from a class file, the call on a subclass of `G<String>` selects `m(Object...)`, and so does one on the value of a `Box<? extends G<String>>` with `class Box<X>`, for which the reference compiler also prints `String[]`, verified by executed comparisons.

#### `super.m()` Runs a Method That the Superclass Does Not Inherit (JLS 25 §8.2, §15.12.2)

- OpenJDK JBS: None confirmed.
- Specification rule: `q.B` does not inherit `A.m`, which has package access in another package (JLS 25 §8.2), but it inherits `I.m`. So `super.m()` in a subclass selects `I.m` (§15.12.2).
- Minimal reproducer (`p/A.java`, `q/B.java`, and `p/C.java`):

```java
package p;
public class A { String m() { return "A"; } }
```

```java
package q;
interface I { default String m() { return "I"; } }
public abstract class B extends p.A implements I {}
```

```java
package p;
public class C extends q.B {
    public String m() { return "C"; }
    String f() { return super.m(); }
    public static void main(String[] args) { System.out.println(new C().f()); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and the program prints `A`.
- Required `njavac` behavior: run `I.m`, or refuse the call.
- Current `njavac` status: returns `NJS1001`, verified by compiler tests.

#### Call in a Nested Class Fails for an Interface Method Beside a `protected` One (JLS 25 §15.12.4.3)

- OpenJDK JBS: None confirmed.
- Specification rule: `X` inherits `m()` from `p.A` and from `I`. The body of `In` can access both, because it is inside a subclass of `p.A` (JLS 25 §6.6.2), so the call is valid and runs the method of `Y`.
- Minimal reproducer (`p/A.java`, `q/I.java`, `q/X.java`, and `q/Y.java`):

```java
package p;
public abstract class A { protected abstract void m(); }
```

```java
package q;
public interface I { void m(); }
```

```java
package q;
public abstract class X extends p.A implements I {
    class In { void f() { m(); } }
    void g() { new In().f(); }
}
```

```java
package q;
public class Y extends X {
    public void m() { System.out.println("Y"); }
    public static void main(String[] args) { new Y().g(); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and writes no accessor. The JVM finds the method of `p.A`, which `In` cannot access itself, so the program ends with `IllegalAccessError`.
- Required `njavac` behavior: print `Y`, or refuse the call.
- Current `njavac` status: returns `NJS1001`, verified by compiler tests.

#### Hidden Parameters Have the Wrong Flags (JLS 25 §4.12.4, §8.8.1, §13.1, §15.9.5.1, JVMS 25 §4.7.24)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §13.1 asks for the mark `mandated` for a parameter that the source declares implicitly, and for `synthetic` for a construct that corresponds to no declaration. Among the constructors of classes that are no records it names the first parameter in a non-private inner member class and in an anonymous class whose superclass is an inner class, "(not in a static context)". The second one is the enclosing instance for the superclass, and only a superclass that is a local class in a static context has none (§15.9.5.1). So the words in parentheses concern the superclass, and the parameter for a qualifier is mandated also if the anonymous class itself is in a static context. A note in §8.8.1 explains that a local or anonymous class declares no parameter for its own enclosing instance. So that parameter and those for captured variables are synthetic. `ACC_FINAL` says that a parameter "was declared final" (JVMS 25 §4.7.24), and the three kinds of variable that are implicitly declared `final` include no such parameter (JLS 25 §4.12.4).
- Minimal reproducer (`HiddenParameterFlags.java`):

```java
import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;

public class HiddenParameterFlags {
    class Member {
        Member(final int size) {
        }

        Object below() {
            return new Member(1) {
            };
        }
    }

    Object[] inInstance(int captured) {
        class Local {
            Local(final int size) {
            }

            int read() {
                return captured;
            }
        }
        return new Object[] {
            new Local(1),
            new Object() {
                int read() {
                    return captured;
                }
            },
            new Member(1) {
            },
            new HiddenParameterFlags().new Member(1) {
            },
            new Member(1).below(),
        };
    }

    static Object[] inStatic(int captured) {
        class Local {
            Local(final int size) {
            }

            int read() {
                return captured;
            }
        }
        return new Object[] {
            new Local(1),
            new HiddenParameterFlags().new Member(1) {
                int read() {
                    return captured;
                }
            },
        };
    }

    static void show(Object[] values) {
        for (Object value : values) {
            StringBuilder text = new StringBuilder(value.getClass().getName());
            for (Parameter it : value.getClass().getDeclaredConstructors()[0].getParameters()) {
                text.append(" [").append(it.getType().getSimpleName());
                text.append(it.isImplicit() ? " mandated" : "");
                text.append(it.isSynthetic() ? " synthetic" : "");
                text.append(Modifier.isFinal(it.getModifiers()) ? " final]" : "]");
            }
            System.out.println(text);
        }
    }

    public static void main(String[] args) {
        show(new HiddenParameterFlags().inInstance(1));
        show(inStatic(2));
        show(new Object[] {new HiddenParameterFlags().new Member(1)});
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior:
  - `javac` marks the parameter for the enclosing instance of a local or anonymous class as `mandated`, also if it is not the one for the superclass.
  - It writes no `MethodParameters` for a constructor of a local or anonymous class, or of a class in one, that has no parameter for its own enclosing instance. Its captured variables and the qualifier `e` of `e.new Member(1) { }` are not marked then, and a declared `final` is missing. This concerns static contexts and the arguments of `this(...)` and `super(...)`.
  - Where it writes the attribute, the qualifier has no flag.
  - It adds `ACC_FINAL` to each enclosing instance and captured variable that it marks. So it does to a parameter of an anonymous constructor if the superclass constructor declares the one that takes its value `final`, and to the parameter of a bridge if the method that the bridge calls does, but only if the source has that constructor or method.
  - It does not mark the parameters of the methods `access$000` that give a nested class access to a `protected` member.
  - Without a qualifier it lacks the first parameter of §15.9.5.1 if the instance for the superclass is another object than the enclosing instance of the anonymous class.
- Required `njavac` behavior: mark the parameter for the enclosing instance of the superclass and of a non-private member class as `mandated`, and the other hidden parameters as `synthetic`, in static contexts as well. Only a parameter that the source declares `final` is `final`.
- Current `njavac` status: the flags are implemented, verified by compiler tests and by `HiddenParameterFlags` in `corpus/divergences/`. The parameter of §15.9.5.1 that `javac` lacks is missing in `njavac`, too; see [Known Issues](KNOWN-ISSUES.md#parameter-for-the-enclosing-instance-of-the-superclass-of-an-anonymous-class).

#### Explicit `static` Modifier Accepted on Local Types When Preceded by Another Modifier or Annotation (JLS 25 §14.3)

- OpenJDK JBS: `JDK-8397283` (reported open).
- Specification rule: JLS 25 §14.3 makes it a compile-time error for a local class, interface, enum, or record declaration to carry the modifier `static`.
- Minimal reproducer (`StaticLocalType.java`):

```java
public class StaticLocalType {
    void m() {
        final static class C { static int x = 1; }
        System.out.println(C.x);
    }
    public static void main(String[] args) {
        new StaticLocalType().m();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, sets `ACC_STATIC` on `InnerClasses` (preventing capture of outer/local variables), and prints `1`. The same bypass applies to `@Deprecated static interface`, `@Deprecated static enum`, `@Deprecated static record`, `abstract static class`, and `strictfp static class`. Leading `static class C {}` fails to parse.
- Required `njavac` behavior: reject explicit `static` on all local type declarations (`NJS0001` or `NJP0001`).
- Current `njavac` status: implemented for classes and interfaces (`corpus/divergences/StaticLocalType.java`). The enum, record, annotated and `strictfp` forms are planned with Enums; Annotations and receivers; Records; Platform and command line in [Roadmap](ROADMAP.md).

### Annotations, JSR 308, Lambdas, and Method References

#### Synthetic Bridge Methods Copy Malformed `RuntimeVisibleTypeAnnotations` (JVMS 25 §4.7.20.1, §4.7.20.2)

- OpenJDK JBS: `JDK-8396673`.
- Specification rule: JVMS 25 §4.7.20.2 requires `type_path` entries to match the annotated type structure, and JVMS 25 §4.7.20.1 defines `THROWS` target `throws_type_index` as an index into the enclosing method's own `Exceptions` attribute.
- Minimal reproducer (`BridgeTypeAnns.java`):

```java
import java.io.FileNotFoundException;
import java.io.IOException;
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
import java.lang.reflect.Method;
import java.util.List;
import java.util.Map;
public class BridgeTypeAnns {
    @Retention(RetentionPolicy.RUNTIME) @Target(ElementType.TYPE_USE) @interface TA { int value(); }
    interface Base<T> { T f(T x); }
    static class Sub implements Base<@TA(1) List<@TA(2) String>> {
        @Override public @TA(1) List<@TA(2) String> f(@TA(3) List<@TA(4) String> arg) { return arg; }
    }
    static class BaseNest { Object g(Object x) throws IOException { return x; } }
    static class SubNest extends BaseNest {
        @Override public Map.@TA(5) Entry<@TA(6) String, @TA(7) Integer> g(Object x) throws @TA(8) FileNotFoundException { return null; }
    }
    public static void main(String[] args) {
        for (Method m : SubNest.class.getDeclaredMethods()) {
            if (m.getName().equals("g")) {
                System.out.println("bridge=" + m.isBridge() + " ex=" + java.util.Arrays.toString(m.getAnnotatedExceptionTypes()));
            }
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `Sub.f(Object)` copies `location=[TYPE_ARGUMENT(0)]` onto erased `Object`, and `SubNest.g(Object)` copies `TYPE_ARGUMENT(0)` and `TYPE_ARGUMENT(1)` onto `Object` plus `THROWS` `@TA(8)` onto `Exceptions: [java/io/IOException]`, printing `bridge=true ex=[@BridgeTypeAnns.TA(8) java.io.IOException]` alongside `bridge=false ex=[@BridgeTypeAnns.TA(8) java.io.FileNotFoundException]`.
- Required `njavac` behavior: emit only structurally valid `type_path` and `THROWS` type annotations on synthetic bridges (or omit erased/mismatched ones).
- Current `njavac` status: affects Annotations and receivers in [Roadmap](ROADMAP.md).

#### Compact Record Constructor Emits Invalid `FIELD` (`0x13`) `target_type` in `method_info` `RuntimeVisibleTypeAnnotations` (JVMS 25 §4.7.20, JLS 25 §8.10.4.2, §9.7.4)

- OpenJDK JBS: `JDK-8372382` / `JDK-8380086` (reported fixed in JDK 27).
- Specification rule: JVMS 25 §4.7.20 Table 4.7.20-A restricts `target_type` `0x13` (`FIELD`) to `field_info` and `record_component_info`; `method_info` formal parameter type annotations require `0x16` (`METHOD_FORMAL_PARAMETER`). JLS 25 §8.10.4.2 and §9.7.4 require propagating component annotations to the implicitly declared compact constructor parameters.
- Minimal reproducer (`CompactRecordTA.java`):

```java
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
import java.util.List;
public record CompactRecordTA(List<@TA String> a) {
    @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME) @interface TA {}
    public CompactRecordTA {}
    public static void main(String[] args) {
        System.out.println(CompactRecordTA.class.getDeclaredConstructors()[0].getParameters()[0].getAnnotatedType());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javap -v -p` on `public CompactRecordTA(java.util.List<java.lang.String>);` shows `0: ... FIELD, location=[TYPE_ARGUMENT(0)]` inside `<init>`, and `java -Xverify:all CompactRecordTA` prints `java.util.List<java.lang.String>` (silently dropping `@TA`). On nested qualified types such as `@A Out.@B In.@C Deep`, only the outermost annotation emits `METHOD_FORMAL_PARAMETER` while nested annotations emit `FIELD`. Implicit canonical constructors emit valid `METHOD_FORMAL_PARAMETER`, and explicit canonical constructors emit valid `METHOD_FORMAL_PARAMETER` for annotations written directly on their parameters.
- Required `njavac` behavior: emit `target_type` `0x16` (`METHOD_FORMAL_PARAMETER`) on compact record constructor parameter type annotations.
- Current `njavac` status: affects Records in [Roadmap](ROADMAP.md).

#### `@Target(TYPE_USE)`-Only Annotation Accepted on `var` Lambda Parameters and Enhanced `for` (JLS 25 §9.7.4)

- OpenJDK JBS: `JDK-8371683` / `JDK-8377357`.
- Specification rule: JLS 25 §9.7.4 states that a variable declaration using `var` has no closest type, so a `@Target(ElementType.TYPE_USE)`-only annotation before `var` is a compile-time error.
- Minimal reproducer (`VarTypeUseTarget.java`):

```java
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
import java.util.List;
import java.util.function.Function;
class VarTypeUseTarget {
    @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME) @interface TA {}
    Function<String, String> fVar = (@TA var x) -> x;
    Function<String, String> fExplicit = (@TA String x) -> x;
    void m(List<String> xs) {
        for (@TA var e : xs) { System.out.println(e); }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings, emits `RuntimeVisibleTypeAnnotations` (`METHOD_FORMAL_PARAMETER`) on the explicit-type lambda (`fExplicit`), and omits `RuntimeVisibleTypeAnnotations` on both the `var` lambda parameter (`fVar`) and the enhanced-`for` variable. Local `@TA var lv = "hi";`, `try (@TA var r = ...)`, and record pattern `R(@TA var x)` reject properly.
- Required `njavac` behavior: reject `@Target(TYPE_USE)`-only annotations on `var` in lambda parameters and enhanced `for` with `NJS0001`.
- Current `njavac` status: affects Annotations and receivers; Lambdas in [Roadmap](ROADMAP.md).

#### `RuntimeVisibleTypeAnnotations` Omitted on Unnamed `catch`, Multi-Catch, and Pattern Variables (JVMS 25 §4.7.20, JLS 25 §9.6.4.2, §9.7.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §9.6.4.2's binary-retention exemption applies to declaration annotations on local variable declarations rather than `catch` exception parameters, and JVMS 25 §4.7.20 defines `EXCEPTION_PARAMETER` (`0x42`) specifically for `catch` and multi-catch exception parameters and `LOCAL_VARIABLE` (`0x40`) for pattern variables (consistent with `javac`'s own emission on named forms and on unnamed locals, `try-with-resources` variables, and lambda parameters; see Verification Limits).
- Minimal reproducer (`UnnamedCatchTypeAnn.java`):

```java
import java.lang.annotation.*;
class UnnamedCatchTypeAnn {
    @Retention(RetentionPolicy.RUNTIME)
    @Target(ElementType.TYPE_USE)
    @interface TA {}
    record R(String s) {}

    static void namedCatch() {
        try { throw new NullPointerException(); } catch (@TA NullPointerException e) {}
    }
    static void unnamedCatch() {
        try { throw new NullPointerException(); } catch (@TA NullPointerException _) {}
    }
    static void namedMultiCatch() {
        try { throw new NullPointerException(); } catch (@TA NullPointerException | @TA IllegalArgumentException e) {}
    }
    static void unnamedMultiCatch() {
        try { throw new NullPointerException(); } catch (@TA NullPointerException | @TA IllegalArgumentException _) {}
    }
    static boolean namedInst(Object o) { return o instanceof @TA String s && !s.isEmpty(); }
    static boolean unnamedInst(Object o) { return o instanceof @TA String _; }
    static boolean plainInst(Object o) { return o instanceof @TA String; }
    static int namedRec(Object o) { return switch (o) { case R(@TA String s) -> s.length(); default -> 0; }; }
    static int unnamedRec(Object o) { return switch (o) { case R(@TA String _) -> 1; default -> 0; }; }
    static int namedCase(Object o) { return switch (o) { case @TA String s -> s.length(); default -> 0; }; }
    static int unnamedCase(Object o) { return switch (o) { case @TA String _ -> 1; default -> 0; }; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: under `javac -g`, `namedCatch` emits `EXCEPTION_PARAMETER` (`exception_index=0`), `namedMultiCatch` emits `EXCEPTION_PARAMETER` (`exception_index=0` and `1`), `plainInst` emits `INSTANCEOF`, and `namedInst`, `namedRec`, and `namedCase` emit `LOCAL_VARIABLE` in `RuntimeVisibleTypeAnnotations`, whereas `unnamedCatch`, `unnamedMultiCatch`, `unnamedInst`, `unnamedRec`, and `unnamedCase` all omit `RuntimeVisibleTypeAnnotations` entirely (unnamed locals, unnamed `try-with-resources` resources, and unnamed lambda parameters still emit `LOCAL_VARIABLE`, `RESOURCE_VARIABLE`, and `METHOD_FORMAL_PARAMETER`).
- Required `njavac` behavior: emit `EXCEPTION_PARAMETER` (`0x42`) in `RuntimeVisibleTypeAnnotations` and `RuntimeInvisibleTypeAnnotations` unconditionally for `RUNTIME`- and `CLASS`-retained `TYPE_USE` annotations on unnamed `catch` and multi-catch parameters; defer final unnamed pattern `LOCAL_VARIABLE` (`0x40`) emission polarity (including JVMS 25 §4.7.20.1 empty `localvar_target` `table_length = 0` versus live-slot representation when unnamed patterns require no local slot) until published JLS 25 §9.6.4.2 and JVMS 25 §4.7.20.1 are confirmed directly (see Verification Limits).
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Qualified Receiver Parameter Name Accepted on Instance Methods (JLS 25 §8.4.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.4.1 states that in an instance method, the name of the receiver parameter must be `this` (only inner-class constructors use `Outer.this`).
- Minimal reproducer (`QualifiedReceiver.java`):

```java
class QualifiedReceiver {
    void m(QualifiedReceiver QualifiedReceiver.this) {}
    class Inner {
        void m(Inner Inner.this) {}
        void m2(Inner QualifiedReceiver.Inner.this) {}
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` on all three instance methods (and equivalent enum, interface, static-nested, and local-class instance methods). Controls `void m(QualifiedReceiver Other.this)` and `void m(Inner QualifiedReceiver.this)` inside `Inner` reject properly.
- Required `njavac` behavior: require bare `this` on instance-method receiver parameters (`NJS0001` or `NJP0001`).
- Current `njavac` status: affects Annotations and receivers in [Roadmap](ROADMAP.md).

#### Annotated Array Constructor Reference Crashes `javac` With `AssertionError` (JLS 25 §15.13, §9.7.4)

- OpenJDK JBS: `JDK-8389076` (reported open).
- Specification rule: JLS 25 §15.13 permits `TYPE_USE` annotations on both the component type and array dimensions in `ArrayType::new`.
- Minimal reproducer (`AnnotatedArrayCtorRef.java`):

```java
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.IntFunction;
public class AnnotatedArrayCtorRef {
    @Target(ElementType.TYPE_USE) @interface A {}
    @Target(ElementType.TYPE_USE) @interface B {}
    public static void main(String[] args) {
        IntFunction<String[]> f = @A String @B []::new;
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` crashes with exit `4` (`java.lang.AssertionError` at `Type.addMetadata(Type.java:388)`). Same crash for `@A int @B []::new`. Single-side `@A String[]::new` and `String @B []::new` compile cleanly.
- Required `njavac` behavior: accept `@A String @B []::new` and emit valid `CONSTRUCTOR_REFERENCE` type annotations.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Parser Rejects Type-Annotated Qualified Method and Constructor References (JLS 25 §15.13)

- OpenJDK JBS: `JDK-8392939` (follow-up `JDK-8398032`).
- Specification rule: JLS 25 §15.13 allows `TYPE_USE` annotations on qualified member type names in `ReferenceType::Identifier` and `ArrayType::new`.
- Minimal reproducer (`QualifiedTypeAnnMref.java`):

```java
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.IntFunction;
import java.util.function.Supplier;
class QualifiedTypeAnnMref {
    @Target(ElementType.TYPE_USE) @interface A {}
    @Target(ElementType.TYPE_USE) @interface B {}
    static class S { static S get() { return null; } }
    Supplier<S> s = QualifiedTypeAnnMref.@A S::get;
    IntFunction<S[]> a = QualifiedTypeAnnMref.@A S @B []::new;
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: <identifier> expected` on both lines (also rejects `Outer<@A String>.@B Inner::m`).
- Required `njavac` behavior: parse and accept type-annotated qualified method and constructor references.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Intersection-Type Bound Ordering Mismatch Causes `BootstrapMethodError` (JLS 25 §15.27, §4.9, `LambdaMetafactory`)

- OpenJDK JBS: `JDK-8269020` (reported open).
- Specification rule: `java.lang.invoke.LambdaMetafactory` requires `instantiatedMethodType` parameter types to be subtypes of `samMethodType` parameter types; intersection types `X & Y` and `Y & X` are equivalent under JLS 25 §4.9.
- Minimal reproducer (`IntersectionBoundOrder.java`):

```java
public class IntersectionBoundOrder {
    interface X {}
    interface Y {}
    interface A extends X, Y {}
    interface B extends X, Y {}
    interface IFoo<T extends Y & X> { void foo(T x); }
    static <T> T sel(T a, T b) { return a; }
    static class G<T extends X & Y> {
        void check(IFoo<? extends T> foo) { foo.foo(null); }
    }
    static void test(G<A> ga, G<B> gb) {
        sel(ga, gb).check(v -> System.out.println("ok:" + v));
    }
    public static void main(String[] args) { test(new G<>(), new G<>()); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings, emits `samMethodType=(LIntersectionBoundOrder$Y;)V` and `instantiatedMethodType=(LIntersectionBoundOrder$X;)V`, and `java -Xverify:all IntersectionBoundOrder` fails with `java.lang.BootstrapMethodError` caused by `java.lang.invoke.LambdaConversionException: Type mismatch for dynamic parameter 0: interface IntersectionBoundOrder$X is not a subtype of interface IntersectionBoundOrder$Y`.
- Required `njavac` behavior: adapt or bridge lambda parameter descriptors when erased intersection bound orders differ so `LambdaMetafactory` linkage succeeds.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Explicit Type Arguments on Method Reference Fail to Eliminate Inapplicable Overload (JLS 25 §15.13.1, §15.12.2.1)

- OpenJDK JBS: `JDK-8399801` (reported open).
- Specification rule: JLS 25 §15.13.1 and §15.12.2.1 check potential compatibility (§15.12.2.1) of a method reference against each candidate functional interface using the explicit type argument list; when the supplied type-argument arity matches only one overloaded method (`<T> void m(int)` for `Action`, eliminating `<T, U> void m()` for `Runnable`), the other overload is inapplicable and the invocation is unambiguous.
- Minimal reproducers (`ExplicitTypeArgMref.java` and `ExplicitTypeArgMrefCtrl.java`):

```java
class ExplicitTypeArgMref {
    interface Action { void run(int x); }
    <T, U> void m() {}
    <T> void m(int x) {}
    void use(Runnable r) {}
    void use(Action a) {}
    void testControl() { Action a = this::<String>m; }
    void test() { use(this::<String>m); }
}
```

```java
class ExplicitTypeArgMrefCtrl {
    <T, U> void m() {}
    <T> void m(int x) {}
    void testBad() { Runnable r = this::<String>m; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `ExplicitTypeArgMref.java` accepts `testControl()` cleanly while rejecting `use(this::<String>m)` with `error: reference to use is ambiguous` (`both method use(Runnable) in ExplicitTypeArgMref and method use(Action) in ExplicitTypeArgMref match`) plus an invalid-method-reference diagnostic reporting `wrong number of type arguments; required 2` (with an unformatted `compiler message file broken` key). `ExplicitTypeArgMrefCtrl.java` confirms `Runnable r = this::<String>m;` is incompatible (`wrong number of type arguments; required 2`).
- Required `njavac` behavior: apply explicit method-reference type arguments during overload applicability checking so `use(this::<String>m)` resolves unambiguously to `use(Action)`.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

#### Multiple Serializable Method References to Same Target With Distinct Signatures Fail Deserialization (`Serializable`, `SerializedLambda`, JLS 25 §15.13.3)

- OpenJDK JBS: `JDK-8208752` (related `JDK-8376198`; reported fixed in JDK 27).
- Specification rule: `java.io.Serializable` and `java.lang.invoke.SerializedLambda` (with JLS 25 §15.13.3 governing runtime method-reference evaluation) require serializable method references to preserve their target instantiation signature across serialization round-trips.
- Minimal reproducer (`SerMrefDistinctSig.java`):

```java
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.ObjectInputStream;
import java.io.ObjectOutputStream;
import java.io.Serializable;
import java.util.function.Function;
public class SerMrefDistinctSig {
    public static void main(String[] args) throws Exception {
        Function<String, String> f1 = (Function<String, String> & Serializable) Object::toString;
        Function<Object, String> f2 = (Function<Object, String> & Serializable) Object::toString;
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        try (ObjectOutputStream oos = new ObjectOutputStream(baos)) { oos.writeObject(f2); }
        try (ObjectInputStream ois = new ObjectInputStream(new ByteArrayInputStream(baos.toByteArray()))) {
            Function<Object, String> d = (Function<Object, String>) ois.readObject();
            System.out.println(d.apply(new Object()));
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, `$deserializeLambda$` omits `getInstantiatedMethodType()` matching between the two `altMetafactory` sites sharing `Object::toString`, and `java -Xverify:all SerMrefDistinctSig` throws `java.lang.ClassCastException: class java.lang.Object cannot be cast to class java.lang.String`.
- Required `njavac` behavior: discriminate `$deserializeLambda$` branches using `getInstantiatedMethodType()` (printing `java.lang.Object@...`).
- Current `njavac` status: affects Lambdas (`Serializable` lambdas) in [Roadmap](ROADMAP.md).

#### Bound Serializable Method References on Sibling Subclasses Fail Deserialization (`Serializable`, `SerializedLambda`, JLS 25 §15.13.3)

- OpenJDK JBS: `JDK-8154236` (reported open).
- Specification rule: `java.io.Serializable` and `java.lang.invoke.SerializedLambda` (with JLS 25 §15.13.3 governing runtime method-reference evaluation) require serializable bound method references targeting distinct receiver subtypes to deserialize back to the matching receiver subtype.
- Minimal reproducer (`SerMrefSibling.java`):

```java
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.ObjectInputStream;
import java.io.ObjectOutputStream;
import java.io.Serializable;
public class SerMrefSibling {
    interface SRun extends Runnable, Serializable {}
    static class Base implements Serializable {
        private static final long serialVersionUID = 1L;
        public void f() {}
    }
    static class SubA extends Base { private static final long serialVersionUID = 1L; }
    static class SubB extends Base { private static final long serialVersionUID = 1L; }
    public static void main(String[] args) throws Exception {
        SRun r1 = new SubA()::f;
        SRun r2 = new SubB()::f;
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        try (ObjectOutputStream oos = new ObjectOutputStream(baos)) { oos.writeObject(r2); }
        try (ObjectInputStream ois = new ObjectInputStream(new ByteArrayInputStream(baos.toByteArray()))) {
            ((SRun) ois.readObject()).run();
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, both branches in `$deserializeLambda$` match `getImplClass().equals("SerMrefSibling$Base")` (casting to `SubA` first), and `java -Xverify:all SerMrefSibling` throws `java.io.InvalidObjectException: ReflectiveOperationException during deserialization` caused by `java.lang.ClassCastException: class SerMrefSibling$SubB cannot be cast to class SerMrefSibling$SubA`.
- Required `njavac` behavior: discriminate bound sibling references in `$deserializeLambda$` using captured receiver information or distinct synthetic target methods so `r2` deserializes cleanly.
- Current `njavac` status: affects Lambdas (`Serializable` lambdas) in [Roadmap](ROADMAP.md).

#### Undetected User `lambda$main$0` Collision Emits Duplicate Method (`ClassFormatError`, JVMS 25 §4.6)

- OpenJDK JBS: `JDK-8380419`.
- Specification rule: JVMS 25 §4.6 forbids two methods in the same class file from sharing the same name and descriptor.
- Minimal reproducer (`LambdaNameCollision.java`):

```java
public class LambdaNameCollision {
    private static void lambda$main$0() { System.out.println("USER"); }
    public static void main(String[] args) {
        Runnable r = () -> System.out.println("LAMBDA");
        r.run();
        lambda$main$0();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, emits two `lambda$main$0()V` methods, and `java -Xverify:all LambdaNameCollision` fails with `java.lang.ClassFormatError: Duplicate method name "lambda$main$0" with signature "()V" in class file LambdaNameCollision`.
- Required `njavac` behavior: disambiguate synthetic lambda method names against existing class member names so `LambdaNameCollision.java` compiles and runs cleanly.
- Current `njavac` status: affects Lambdas in [Roadmap](ROADMAP.md).

### Pattern Matching, Switch Expressions, Sealed Hierarchies, Unnamed `_`, and Java 25 Features

#### Pattern `switch` Over an Enum Keeps the Wrong Arm After It Ran During Initialization (JLS 25 §14.11.1.2, §14.11.3, §15.28.2, §12.4.2)

- OpenJDK JBS: None confirmed.
- Specification rule: an enum constant as a label applies if the selector value is that constant (JLS 25 §14.11.1.2). The rule has no exception for a value that exists before the initialization of its enum is complete.
- Minimal reproducer (`EnumEarly.java`):

```java
public class EnumEarly {
    enum E {
        A, B;
        E() { log(this); }
    }
    static void log(E e) { System.out.println("early " + e.name() + " " + Use.pattern(e)); }
    static class Use {
        static int pattern(E e) { return switch (e) { case A -> 1; case B -> 2; case E x -> 4; }; }
    }
    public static void main(String[] args) {
        E first = E.A;
        System.out.println("late A " + Use.pattern(E.A) + " B " + Use.pattern(E.B));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: prints `early A 4`, `early B 4` and `late A 4 B 4`. `SwitchBootstraps.enumSwitch` looks up each constant once and keeps the failure, so the call site takes the wrong arm for the rest of the program. `typeSwitch` with `EnumDesc` labels, as for `case E.A` over an interface, does the same. A `switch` without patterns prints the right values if the enum is a member of the same top-level class. Over an enum in another file it throws `ExceptionInInitializerError` and then `NoClassDefFoundError` for the rest of the program, because its `$SwitchMap` class calls `values()` too early.
- Required `njavac` behavior: print `early A 1`, `early B 2` and `late A 1 B 2`, in all of these forms.
- Current `njavac` status: affects Enums; Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Exhaustive `switch` Over `sealed` and `non-sealed` Diamond Hierarchy Rejected (JLS 25 §14.11.1.1)

- OpenJDK JBS: `JDK-8366968` (reported fixed in JDK 26).
- Specification rule: JLS 25 §14.11.1.1 deems a set of case elements exhaustive for sealed type `Base` when it covers every permitted direct subtype `D`. Here `case Value v` covers `Value` directly and covers `Special` because its sole permitted subtype `SpecialValue` implements `Value`.
- Minimal reproducer (`SealedDiamondSwitch.java`):

```java
public class SealedDiamondSwitch {
    sealed interface Base permits Special, Value {}
    non-sealed interface Value extends Base {}
    sealed interface Special extends Base permits SpecialValue {}
    record SpecialValue(int x) implements Special, Value {}
    static int f(Base b) { return switch (b) { case Value v -> 1; }; }
    public static void main(String[] args) { System.out.println(f(new SpecialValue(1))); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: the switch expression does not cover all possible input values`.
- Required `njavac` behavior: accept `SealedDiamondSwitch.java` and print `1`.
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Record-Pattern Exhaustiveness Rejects Exhaustive Array/Supertype Arm After Covariant Array Arm (JLS 25 §14.11.1.1, §14.30.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §14.11.1.1 covers record `R` when its component patterns cover the component type; the component type pattern `Object[] a` is unconditional for component type `Object[]` (JLS 25 §14.30.3), so `Box(Object[] a)` covers `Box` (with `null` as remainder) and cannot lose coverage when preceded by unguarded `Box(String[] a)`.
- Minimal reproducer (`RecordArrayExhaust.java`):

```java
public class RecordArrayExhaust {
    record Box(Object[] a) {}
    static int f(Box b) {
        return switch (b) {
            case Box(String[] a) -> 1;
            case Box(Object[] a) -> 2;
        };
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `1` with `error: the switch expression does not cover all possible input values` (same for `Box(Object a)`, `Box(var a)`, a two-dimensional `Object[][]` record component preceded by `String[][]`, and a generic record instantiated with `CharSequence[]` preceded by `String[]`). Controls with a single `Box(Object[] a)`, a guard on `Box(String[] a)`, or a non-record `switch` over an `Object[]` selector compile cleanly.
- Required `njavac` behavior: accept `RecordArrayExhaust.java` per JLS 25 §14.11.1.1.
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Assignment to a Field in a `when` Guard Refused (JLS 25 §14.11.1)

- OpenJDK JBS: None confirmed.
- Specification rule: a guard may use a local variable, formal parameter or exception parameter from outside only if it is `final` or effectively final, and a blank `final` variable only if it is definitely assigned before the guard (JLS 25 §14.11.1). No rule restricts the assignment to a field that is not `final`.
- Minimal reproducer (`GuardAssignsField.java`):

```java
class GuardAssignsField {
    int n;
    void f(Object o) {
        switch (o) {
            case String s when (n = n + 1) > 0 -> {}
            default -> {}
        }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `error: cannot assign to n, as it was not declared inside the guard`, also for `this.n = 1`, `n++`, a `static` field and a field of another object. It accepts `(a[0] = 1) > 0` for an array `a` that is a field.
- Required `njavac` behavior: accept `GuardAssignsField.java`.
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Switch `when` Guard Omits Checked-Exception and Reachability Checks (JLS 25 §11.2.1, §11.2.2, §11.2.3, §14.22)

- OpenJDK JBS: `JDK-8391610` / `JDK-8390759`.
- Specification rule: an exception of a guard leaves the `switch`: "If evaluation of the guard or the subsequent unboxing conversion (if any) completes abruptly for some reason, then the whole process of determining which switch label applies completes abruptly for the same reason" (JLS 25 §14.11.1.2), and §11.2 requires "handlers for checked exceptions which can result from execution of a method or constructor". The lists in §11.2.1 and §11.2.2 of what makes a `switch` throw leave out the guard. OpenJDK treats this as an omission of the JLS (`JDK-8391736`) and has corrected `javac` for JDK 28. Statements inside a guard are subject to reachability checking (§14.22).
- Minimal reproducers (`SwitchGuardEx.java` and `SwitchGuardReach.java`):

```java
import java.io.IOException;
public class SwitchGuardEx {
    static boolean boom() throws IOException { throw new IOException("sneaky"); }
    static int f(Object o) {
        return switch (o) {
            case String s when boom() -> 1;
            default -> 2;
        };
    }
    public static void main(String[] args) {
        System.out.println(f("hi"));
    }
}
```

```java
public class SwitchGuardReach {
    static int f(Object o) {
        return switch (o) {
            case String s when switch (s.length()) {
                default -> { yield true; System.out.println("dead"); }
            } -> 1;
            default -> 2;
        };
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `SwitchGuardEx.java` compiles with exit `0` and throws uncaught checked `java.io.IOException: sneaky` at runtime (wrapping it in `try { ... } catch (IOException e)` fails with `error: exception IOException is never thrown in body of corresponding try statement`); `SwitchGuardReach.java` compiles with exit `0` despite dead code after `yield true;`.
- Required `njavac` behavior: enforce checked-exception and reachability rules inside `when` guards (rejecting both reproducers with `NJS0001`).
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Type Parameter Shadowing Record Name in Record Pattern Crashes `javac` With `ClassCastException` (JLS 25 §6.4.1, §14.30.1)

- OpenJDK JBS: `JDK-8375571` (reported fixed in JDK 27).
- Specification rule: under JLS 25 §6.4.1, method type parameter `<R>` shadows enclosing `record R`; under JLS 25 §14.30.1, a record pattern's `ReferenceType` must denote a record class, producing a compile-time error rather than crashing.
- Minimal reproducer (`ShadowRecordPattern.java`):

```java
class ShadowRecordPattern {
    record R(int a) {}
    <R> void m(Object o) {
        if (o instanceof R(var a)) {}
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` crashes with exit `4` (`java.lang.ClassCastException: class com.sun.tools.javac.code.Symbol$TypeVariableSymbol cannot be cast to class com.sun.tools.javac.code.Symbol$ClassSymbol` at `Attr.visitRecordPattern(Attr.java:4269)`).
- Required `njavac` behavior: emit `NJS0001` cleanly when a type parameter shadows a record class in a record pattern.
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Parenthesized Qualified Enum Constants Accepted in `switch` Labels While Unqualified Forms Reject (JLS 25 §14.11.1)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §14.11.1 requires every `case` constant to be either a constant expression (§15.29) or the name of an enum constant (§8.9.1). A parenthesized expression `(E.A)` is neither a constant expression nor an enum constant name, and accepting `(E.A)` / `((E.A))` while rejecting `(A)` / `((B))` is an internal inconsistency (see Verification Limits).
- Minimal reproducers (`ParensEnum.java` and `ParensEnumUnqual.java`):

```java
public class ParensEnum {
    enum E { A, B }
    static int ok(E e) {
        return switch (e) {
            case (E.A) -> 1;
            case B -> 2;
        };
    }
    static int okObj(Object o) {
        return switch (o) {
            case ((E.A)) -> 1;
            default -> 2;
        };
    }
    public static void main(String[] args) {
        System.out.println(ok(E.A) + "," + ok(E.B) + "," + okObj(E.A));
    }
}
```

```java
class ParensEnumUnqual {
    enum E { A, B }
    static int f(E e) {
        return switch (e) {
            case (A) -> 1;
            case B -> 2;
        };
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `ParensEnum.java` compiles under `javac -Xlint:all` with exit `0` and zero warnings and prints `1,2,1`, while `ParensEnumUnqual.java` fails with `error: cannot find symbol` and `error: an enum switch constant case label must be an enumeration constant`.
- Required `njavac` behavior: reject parenthesized enum constants (both qualified `(E.A)` and unqualified `(A)`) in `switch` case labels with `NJS0001` per JLS 25 §14.11.1.
- Current `njavac` status: affects Enums; Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Guarded `case _ when` Accepted and Multi-Label `case _, ...` Parsed as a `CasePattern` (JLS 25 §3.9, §14.11.1, §14.30.1)

- OpenJDK JBS: `JDK-8391348`.
- Specification rule: JLS 25 §14.11.1 restricts `CasePattern` to `Pattern` (`TypePattern | RecordPattern`); under JLS 25 §14.30.1, `MatchAllPattern` (`_`) is permitted only as a `ComponentPattern` inside a `RecordPattern`.
- Minimal reproducer (`CaseUnderscoreWhen.java`):

```java
public class CaseUnderscoreWhen {
    static int m(Object o) {
        return switch (o) {
            case _ when true -> 1;
        };
    }
    public static void main(String[] args) {
        System.out.println("str=" + m("hi"));
        try { System.out.println("null=" + m(null)); }
        catch (Throwable t) { System.out.println("null=" + t.getClass().getName()); }
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac --release 25` exits `0` with zero warnings and emits an unconditional `typeSwitch` with `Objects.requireNonNull` (printing `str=1` and `null=java.lang.NullPointerException`). Multi-label `case String _, _ when o != null -> 1;` compiles cleanly, and `case _, String s -> 1; default -> 2;` parses `_` as a `CasePattern` (bypassing `underscore not allowed here`, whereas bare `case _ -> 1;` rejects properly).
- Required `njavac` behavior: reject bare `_` as a top-level `CasePattern` in all `switch` labels (`NJP0001` or `NJS0001`).
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Modifiers and Annotations on Bare `case _ ->` Accepted Without `when`, Skipping Annotation Checks (JLS 25 §14.11.1, §14.30.1, §9.7.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §14.11.1 and §14.30.1 forbid bare `_` as a `CasePattern` and allow no modifiers or annotations before bare `_`; JLS 25 §9.7.4 requires annotations to resolve and satisfy `@Target` and element-type rules.
- Minimal reproducer (`CaseAnnotatedUnderscore.java`):

```java
class CaseAnnotatedUnderscore {
    static int f1(Object o) { return switch (o) { case final _ -> 1; }; }
    static int f2(Object o) { return switch (o) { case @DoesNotExist _ -> 1; }; }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings, compiles both as unconditional `typeSwitch` patterns, and skips resolving `@DoesNotExist` (same bypass for wrong-target annotations like `@Target(ElementType.PARAMETER)` and ill-typed annotation elements).
- Required `njavac` behavior: reject modifiers/annotations on bare `case _` (`NJP0001` or `NJS0001`).
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### Modifiers and Annotations on Bare `_` Accepted in Record Patterns, Dropping Checks (JLS 25 §14.30.1, §9.7.4)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §14.30.1 defines `MatchAllPattern` as bare `_` without `VariableModifier` or annotations; JLS 25 §9.7.4 enforces annotation resolution, `@Target`, and repeatability.
- Minimal reproducer (`RecordAnnotatedUnderscore.java`):

```java
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
class RecordAnnotatedUnderscore {
    @Target(ElementType.FIELD) @interface FA {}
    record R(String s) {}
    static boolean f1(Object o) { return o instanceof R(final _); }
    static boolean f2(Object o) { return o instanceof R(@DoesNotExist _); }
    static boolean f3(Object o) { return o instanceof R(@FA @FA _); }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings, silently discarding `final`, unresolved `@DoesNotExist`, wrong-target `@FA`, and duplicate non-repeatable `@FA` (controls `R(public _)` and `R(@FA String _)` reject properly).
- Required `njavac` behavior: reject modifiers and annotations on bare `_` component patterns (`NJP0001` or `NJS0001`).
- Current `njavac` status: affects Patterns and unnamed variables in [Roadmap](ROADMAP.md).

#### JEP 513 `super.f = expr` Accepted in Early Construction Context for Hidden Instance Fields and `static` Superclass Fields (JLS 25 §8.8.7, §15.11.2, JVMS 25 §4.10.1.9)

- OpenJDK JBS: None confirmed (related to `JDK-8389737` and spec issue `JDK-8373719`).
- Specification rule: JLS 25 §15.11.2 and §8.8.7.1 forbid all `super.Identifier` field accesses (instance or `static`, read or write) in early construction contexts; JVMS 25 §4.10.1.9 (`putfield`) permits writing to `uninitializedThis` inside `<init>` only when the target field is declared by the current class (`classDeclaresMember(CurrentClass, FieldName, FieldDescriptor)`; see Verification Limits).
- Minimal reproducers (`PrologueSuperField.java` and `PrologueSuperStatic.java`):

```java
class S { int f = 1; }
public class PrologueSuperField extends S {
    int f;
    PrologueSuperField() {
        super.f = 2;
        super();
    }
    public static void main(String[] args) {
        new PrologueSuperField();
    }
}
```

```java
class SStatic { static int f = 1; }
public class PrologueSuperStatic extends SStatic {
    PrologueSuperStatic() {
        super.f = 2;
        super();
    }
    public static void main(String[] args) {
        new PrologueSuperStatic();
        System.out.println(SStatic.f);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `PrologueSuperField.java` compiles with exit `0`, emits `putfield S.f:I` on `uninitializedThis` before `invokespecial S.<init>`, and `java -Xverify:all PrologueSuperField` fails with `java.lang.VerifyError: Bad type on operand stack in putfield` (`Type uninitializedThis (current frame, stack[0]) is not assignable to 'S'`); the same error occurs when `f` has a different type (`String` vs `int`) or sits in a grandparent class, whereas a control without subclass field `f` rejects `super.f = 2` for an instance field. `PrologueSuperStatic.java` compiles under `javac -Xlint:static` with exit `0` and only `warning: [static]`, emits `putstatic` on `SStatic.f`, and prints `2` at runtime (likewise when the subclass also declares `int f`), while reading `int x = super.f;` in the same prologue fails with `cannot reference super before supertype constructor has been called`.
- Required `njavac` behavior: reject all `super.f = expr` field assignments (both instance and `static`) in early construction contexts with `NJS0001`.
- Current `njavac` status: affects Flexible constructor bodies in [Roadmap](ROADMAP.md).

#### JEP 513 Chained Field Assignment in Early Construction Context Crashes `javac` With `NullPointerException` (JLS 25 §8.8.7)

- OpenJDK JBS: `JDK-8385431`.
- Specification rule: JLS 25 §8.8.7 forbids chained field writes through current-class `this`, `super`, or `TypeName.this` in early construction contexts; compilers must emit a diagnostic instead of crashing.
- Minimal reproducer (`PrologueChainedAssign.java`):

```java
class PrologueChainedAssign {
    static class A { int x; }
    A a;
    PrologueChainedAssign() {
        this.a.x = 2;
        super();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` crashes with exit `4` (`java.lang.NullPointerException` at `Types.eraseNotNeeded(Types.java:2409)` via `Resolve.isAllowedEarlyReference(Resolve.java:3977)`). Same crash for `super.a.x = 2;` and `PrologueChainedAssign.this.a.x = 2;`.
- Required `njavac` behavior: reject chained field writes through current-class `this`, `super`, or `TypeName.this` in early construction contexts with `NJS0001` (`Outer.this.a.x = 2` inside an inner-class constructor prologue remains valid under JEP 513).
- Current `njavac` status: affects Flexible constructor bodies in [Roadmap](ROADMAP.md).

#### JEP 512 Compact Source File Parser Rejects Uninitialized Multi-Variable Fields and C-Style Array Fields (JLS 25 §7.3)

- OpenJDK JBS: `JDK-8370865` / `JDK-8380234`.
- Specification rule: JLS 25 §7.3 allows ordinary class member declarations, including multi-declarator and C-style array `FieldDeclaration` forms, inside compact compilation units.
- Minimal reproducers (`CompactMultiField.java` and `CompactCStyleField.java`):

```java
// CompactMultiField.java
int a, b;
void main() {}
```

```java
// CompactCStyleField.java
int a[];
void main() {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: both fail with `error: class, interface, annotation type, enum, record, method or field expected` (exit `1`), as does initialized C-style `int a[] = {1}; void main() {}`, whereas `int a = 1, b; void main() {}` and `int[] a; void main() {}` compile cleanly.
- Required `njavac` behavior: parse and accept all valid JLS 25 `FieldDeclaration` forms in compact source files.
- Current `njavac` status: affects Module imports and compact source files in [Roadmap](ROADMAP.md).

## Provisional and Literal-Specification Divergences

Entries below carry verified reproducers against pinned GraalVM CE `25.0.2` and rest on a likely JLS drafting asymmetry, an OpenJDK JBS closure or revert whose resolution is unconfirmed (`package-info.java`-only `exports`, dead-branch effectively-final assignments), or published JLS 25 clauses needing direct confirmation before treating their boundary wording as final.

### Short-Circuit Constant Expressions With Unevaluated Integral Division or Remainder by Zero (JLS 25 §15.29, §15.23, §15.24, §15.25, §15.6, §15.17.2, §15.17.3)

- OpenJDK JBS: None confirmed.
- Specification rule: confirmed directly against published Oracle JLS 25 §15.29, which defines a constant expression as an expression of primitive or `String` type that does not complete abruptly and is composed solely of permitted literals, constant variables, casts, parenthesized expressions whose contained expression is a constant expression, and permitted operators (including `&&` §15.23, `||` §15.24, `?:` §15.25, `*`, `/`, and `%` §15.17, without adding a recursive constant-operand clause to the operator bullets). Because integral division (§15.17.2) or remainder (§15.17.3) by zero completes abruptly (§15.6) only when evaluated, `true || 1 / 0 == 0` and `true ? 1 : 1 / 0` do not complete abruptly and literally qualify as constant expressions, whereas parenthesized `true || (1 / 0 == 0)` and `true ? 1 : (1 / 0)` contain a parenthesized expression whose contained expression completes abruptly and literally do not. This parenthesized-versus-unparenthesized split likely reflects a JLS 25 §15.29 drafting asymmetry rather than deliberate language design.
- Minimal reproducer (`ShortCircuitDivZero.java`):

```java
public class ShortCircuitDivZero {
    public static void main(String[] args) {
        int x;
        if ((true || 1 / 0 == 0) == true) {
            x = 1;
        }
        System.out.println(x);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` rejects with `error: variable x might not have been initialized` (and emits `warning: [divzero] division by zero` under `-Xlint:all`). It similarly treats `% 0`, `1L / 0L`, `byte b = (true || 1 / 0 == 0) ? 1 : 2`, `byte b = true ? 1 : 1 / 0`, `switch` case labels, annotation elements, `while (true || 1 / 0 == 0) {} System.out.println(1);` (which compiles and hangs at runtime instead of failing with `unreachable statement`), and `static final` `ConstantValue` attributes as non-constant regardless of parentheses (even though `int a = true ? 1 : 1 / 0;` still emits `iconst_1` without `idiv`). Floating-point `1.0f / 0.0f` and `0.0 / 0.0` fold normally to `Infinity` and `NaN` with `ConstantValue`.
- Required `njavac` behavior: fold short-circuit constant expressions whose unevaluated arm is syntactically constant without parenthesizing an abrupt subexpression (accepting `(true || 1 / 0 == 0)` and `true ? 1 : 1 / 0`, rejecting `true || (1 / 0 == 0)` and `true ? 1 : (1 / 0)` as non-constant per published Oracle JLS 25 §15.29), while keeping evaluated integral `/ 0` and `% 0`, non-short-circuit `/ 0` and `% 0`, and runtime operands non-constant and keeping floating-point `/ 0.0` and `% 0.0` as constant values.
- Current `njavac` status: `&&`, `||`, and ternary `?:` short-circuit folding and `Paren` downgrade are implemented in `njavac` across all currently supported JLS 25 §15.29 consumers (implicit constant narrowing, definite assignment, `final` constant locals, `static final` `ConstantValue` fields, constant `String` `+`, ternary `?:`, `while`/`for`/`do` reachability and conditions, and integral and `String` `switch` `case` labels, verified by compiler unit and negative tests and live `-Xverify:all` boundary checks `JlsFirstStaticConstantValue` and `JlsFirstSwitchAndLoopFolding`); remaining unimplemented JLS 25 §15.29 consumers (annotations) inherit `sema/constants.rs` folding when their roadmap rung lands.

### `exports` Rejects Packages Containing Only `package-info.java` (JLS 25 §7.7.2, §7.4.1)

- OpenJDK JBS: `JDK-8347912` (reported closed in JBS; resolution unconfirmed).
- Specification rule: JLS 25 §7.7.2 rejects `exports p;` only when `p` is not declared by any compilation unit associated with the current module; `package-info.java` is a compilation unit declaring the package (§7.4.1; see Verification Limits).
- Minimal reproducer (`module-info.java`, `only/package-info.java`):

```java
// module-info.java
module m { exports only; }
```

```java
// only/package-info.java
@Deprecated
package only;
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xpkginfo:always` exits `1` with `error: package is empty or does not exist: only` (whereas `opens only;` exits `0` with `warning: [opens] package is empty or does not exist: only`).
- Required `njavac` behavior: defer final acceptance polarity (accepting `package-info.java`-only `exports` per literal JLS 25 §7.7.2 versus matching `javac 25.0.2`'s empty-package rejection) until `JDK-8347912`'s closure resolution and published JLS 25 §7.7.2 are confirmed directly (if accepted, emitted module metadata must remain valid for runtime module packaging; see Verification Limits).
- Current `njavac` status: affects Modules in [Roadmap](ROADMAP.md).

### Assignments Inside Constant-Dead Branches Preserve Effectively-Final Status (JLS 25 §4.12.4, §11.2.2, §14.20.3, §15.27.2)

- OpenJDK JBS: None confirmed (related to reverted `JDK-8294461` / `JDK-8299849`; JBS relationship unconfirmed).
- Specification rule: literal JLS 25 §4.12.4 defines an initialized local variable, method parameter, or exception parameter as effectively final only if it never occurs as the left-hand side of an assignment expression (§15.26) or as the operand of an increment or decrement operator (§15.14, §15.15), with no vacuous-DU carve-out for unreachable constant-dead branches (see Verification Limits).
- Minimal reproducer (`EffFinalDead.java`):

```java
import java.io.IOException;
class EffFinalDead {
    void rethrow() throws IOException {
        try { throw new IOException(); }
        catch (Exception e) { if (false) { e = new Exception(); } throw e; }
    }
    void lambdaAndTwr() throws Exception {
        int x = 1;
        if (false) { x = 2; }
        if (true || (x = 3) == 0) {}
        if (false && (x = 4) == 0) {}
        int z = true ? 0 : (x = 5);
        Runnable r = () -> { int y = x; };
        AutoCloseable ac = () -> {};
        if (false) { ac = null; }
        try (ac) {}
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings, keeping `e`, `x`, and `ac` effectively final for precise rethrow (§11.2.2), lambda capture (§15.27.2), and `try-with-resources` `VariableAccess` (§14.20.3). Explicit `final int x = 1; if (false) { x = 2; }` and a non-constant `boolean` condition `if (cond) { x = 2; }` still reject properly.
- Required `njavac` behavior: follow literal JLS 25 §4.12.4 (rejecting assignments to initialized locals or parameters inside constant-dead branches for effectively-final status with `NJS0001`) unless direct confirmation of `JDK-8294461` / `JDK-8299849` and published JLS 25 §4.12.4 ratifies `javac 25.0.2`'s dead-branch exemption.
- Current `njavac` status: implemented for the precise rethrow of `catch` parameters (`corpus/divergences/EffFinalDead.java`), for resources (`corpus/divergences/ResourceDeadAssignment.java`), and for local and anonymous classes (`corpus/divergences/CapturedDeadAssignment.java`); still affects Lambdas in [Roadmap](ROADMAP.md).

### `@PolymorphicSignature` Rejects Boxing Inside Poly `?:` and `switch` Arguments (JLS 25 §15.12.2.4, §15.25.3, §15.28.1, §5.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §15.12.2.4 checks variable-arity invocations in a loose invocation context (§5.3, permitting boxing), and §15.25.3 / §15.28.1 propagate target type `Object` into poly conditional and `switch` arms (see Verification Limits).
- Minimal reproducer (`PolySigBox.java`):

```java
import java.lang.invoke.MethodHandle;
class PolySigBox {
    static void ov(Object... xs) {}
    static void test(MethodHandle mh, boolean cond, int k) throws Throwable {
        ov(cond ? "a" : 1);
        ov(switch (k) { default -> 1; });
        mh.invokeExact(1);
        mh.invoke(cond ? "a" : 1);
        mh.invokeExact(cond ? "a" : 1);
        mh.invoke(switch (k) { default -> 1; });
        mh.invokeExact(switch (k) { default -> true; });
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: both `ov(...)` calls and `mh.invokeExact(1)` compile, while all four `mh.invoke` and `mh.invokeExact` calls on poly `?:` and `switch` fail with `error: method invoke in class MethodHandle cannot be applied to given types` (and the `invokeExact` equivalent), reporting `bad type in conditional expression: int cannot be converted to Object` and the matching `switch` and `boolean` equivalents.
- Required `njavac` behavior: allow boxing inside poly `?:` and `switch` arguments passed to signature-polymorphic methods.
- Current `njavac` status: implemented for `?:` (`corpus/divergences/PolySigBox.java`). The `switch` arguments need Switch expressions in [Roadmap](ROADMAP.md).

### Qualified Static Field Forward Reference Rejected in Enum Constant Arguments (JLS 25 §8.3.3, §8.9.1, §8.9.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.3.3 restricts unqualified simple forward references rather than qualified `ClassName.field` references, and §8.9.1 / §8.9.2 restrict static field references from enum constructors, instance initializers, and instance variable initializers rather than enum constant argument lists (see Verification Limits).
- Minimal reproducer (`EnumQualFwd.java`):

```java
enum EnumQualFwd {
    A(EnumQualFwd.X);
    static int X = 7;
    EnumQualFwd(int v) {}
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `error: illegal forward reference` on `EnumQualFwd.X`, whereas an ordinary class `static final C A = new C(C.X); static int X = 7;` compiles cleanly (and enum constant arguments referencing a `static final` constant field or `static` method on `EnumQualFwd` also compile cleanly).
- Required `njavac` behavior: accept qualified static field references in enum constant argument lists unless direct confirmation of published JLS 25 §8.9.1 / §8.9.2 shows an explicit prohibition.
- Current `njavac` status: affects Enums in [Roadmap](ROADMAP.md).

### `default` Interface Methods Override-Equivalent With `protected` `Object.clone()` or `Object.finalize()` Accepted (JLS 25 §9.4.1.2, §9.2)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §9.4.1.2 forbids a `default` interface method from being override-equivalent with any non-`private` method of `java.lang.Object` (which includes `protected` `clone()` and `finalize()`), whereas §9.2 implicitly declares only `public` `Object` methods on interfaces.
- Minimal reproducer (`DefObjectProtected.java`):

```java
interface DefObjectProtected {
    default Object clone() { return null; }
    default void finalize() {}
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac -Xlint:all` exits `0` with zero warnings (rejecting only `default` overrides of `public` `Object` methods such as `toString()` and `equals(Object)`). Any concrete class implementing `DefObjectProtected` without redeclaring `public Object clone()` / `public void finalize()` still fails with weaker-access-privileges against `Object`.
- Required `njavac` behavior: reject `default` overrides of `protected` `Object.clone()` and `Object.finalize()` under JLS 25 §9.4.1.2.
- Current `njavac` status: rejects both methods as required, verified by compiler tests.

### Override Refused Although the Erased `throws` Clause Permits Its Exception (JLS 25 §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.4.8.3 compares each checked exception of the overriding method with the erasure of the `throws` clause of the overridden declaration. If only the clause without erasure lacks a supertype, it requires an unchecked warning and no error. The rule names the declaration and not its type as a member of the superclass, which may be an oversight of the text: a checked exception can then leave a call that seems to throw none.
- Minimal reproducer (`ErasedThrows.java`):

```java
class Step<X extends Exception> {
    void run() throws X {}
}

class Calm extends Step<RuntimeException> {}

class ErasedThrows extends Calm {
    void run() throws Exception {
        throw new Exception("not declared by the call");
    }

    public static void main(String[] args) {
        Calm calm = new ErasedThrows();
        calm.run();
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` refuses `ErasedThrows.run` with "overridden method does not throw Exception". It also refuses a class that declares or inherits such a method for an interface `K extends J<RuntimeException>`, where `J<X extends Exception>` declares `void m() throws X`.
- Required `njavac` behavior: accept these classes.
- Current `njavac` status: accepts such a class if `Step` and `Calm` come from class files, verified by compiler tests. Generic declarations in the source are unsupported.

### Raw Superclass Whose Method Implements a Parameterized Interface (JLS 25 §4.8, §8.4.8.3)

- OpenJDK JBS: None confirmed.
- Specification rule: the supertypes of the raw type `Named` are erased (JLS 25 §4.8), so `RawComparable` has `compareTo(Object)` of the raw `Comparable` as the inherited method of the interface. The signature of `compareTo(String)` is no subsignature of it, while the erasure of `Comparable.compareTo(T)`, which it overrides from `Named`, is the same. Taken literally, JLS 25 §8.4.8.3 forbids the class. This seems to be an oversight of the text, because the method implements that of the interface already.
- Minimal reproducer (`RawComparable.java`):

```java
class Named<U> implements Comparable<String> {
    public int compareTo(String other) {
        return 1;
    }
}

class RawComparable extends Named {
    public static void main(String[] args) {
        System.out.println(new RawComparable().compareTo("a"));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all RawComparable` prints `1`.
- For an interface, `javac` refuses a valid class: with `interface P<U> extends Comparable<String>` that declares `int compareTo(String s)`, it demands `compareTo(Object)` from a class that implements the raw `P` and declares `compareTo(String)`. `P` does not inherit the method that it overrides (§9.4.1), so the class has only this one to implement. `njavac` accepts it.
- Same oversight in JLS 25 §8.4.8: with `abstract class Base extends EnumMap` (raw) that declares `put(Enum, Object)`, a class `Y extends Base implements Map` inherits the `abstract` method `put(Object, Object)` by the text, because `Base.put` has no subsignature of it, and would have to be `abstract`. `javac` accepts `Y`.
- Required `njavac` behavior: accept these classes. Two methods clash only if neither overrides the other, directly or through methods that it overrides, and a method that is overridden in this way is not inherited.
- This rule still forbids `compareTo(Object)` in `RawComparable`, which does not override `Named.compareTo(String)`, and `put(Object, Object)` in a class below the raw `EnumMap`, which declares `put(Enum, Object)`. `javac` accepts both, and so does `njavac` (see [Known Issues](KNOWN-ISSUES.md#rare-supertypes)).
- Current `njavac` status: accepts a class below such a class file, verified by compiler tests and a fixture, but returns `NJS0001` for `Y` and for a class below an `abstract` class that names `Map` again (see [Known Issues](KNOWN-ISSUES.md#rare-supertypes)). Generic classes of the source are unsupported.

### Override Accepted Although Its Result Type Has No Unchecked Conversion to the Overridden One (JLS 25 §8.4.5, §5.1.9)

- OpenJDK JBS: None confirmed.
- Specification rule: JLS 25 §8.4.5 permits a result type that is a subtype of the overridden one, or that an unchecked conversion turns into such a subtype. That conversion (JLS 25 §5.1.9) starts from the raw type of a generic class. A class without type parameters whose superclass is raw is no raw type (JLS 25 §4.8). A raw type whose class has no bounded type parameter and gives fixed type arguments to its supertype converts only to types whose arguments contain these. A call of several inherited methods with one signature follows the same rule (JLS 25 §15.12.2.5). For a type parameter of the overridden method, §8.4.5 permits only its erasure to a method without type parameters.
- Minimal reproducer (`RawSuperclassResult.java`):

```java
import java.util.HashSet;
import java.util.Properties;

public class RawSuperclassResult {
    static class Names extends HashSet { }

    static class Table extends Properties {
        public Names keySet() {
            return new Names();
        }
    }

    public static void main(String[] args) {
        System.out.println(new Table().keySet().size());
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` accepts `Table.keySet`, which overrides a method with the result `Set<Object>`, with an unchecked warning, and `main` prints `0`. It also accepts the raw type of `Fixed<T> extends ArrayList<String>` for `List<Integer>`, that of `Same<A, B> extends HashMap<A, A>` for `Map<String, Integer>`, that of `Rows<T> extends ArrayList<T[]>` for `List<String>`, and that of `Mid<T> extends ArrayList`, whose supertype is the raw one. It accepts a call of `m()` on an interface from a class file that inherits two methods with such results, too. It accepts `String m()` for `<T> T m()` and `List<String> m()` for `<T extends List<Integer>> T m()`.
- Same cause, observed with library classes: `javac` accepts a class that inherits `T m()` with `T extends List` and `List<String> m()`, and a call of `m()` on a type variable that has both interfaces as its bound. `T` is a type variable and no raw type, so neither result can take the place of the other one, and the class is an error (§8.4.8.4) and the call is ambiguous (§15.12.2.5).
- Required `njavac` behavior: reject these methods and calls.
- Current `njavac` status: rejects each of them, except for a call with an unrelated `? super` in its receiver or an argument (see [Known Issues](KNOWN-ISSUES.md#rare-supertypes)), verified by compiler tests with classes from class files and by `RawSuperclassResult` and `RawResultOfCall` in `corpus/divergences`. For a raw type with a bounded type parameter, such as `Bound<T extends Runnable> extends ArrayList<T>` for `List<String>`, it returns `NJS1001` for a method and accepts a call, as `javac` accepts both: §4.5 calls `Bound<String>` not well-formed, and §5.1.9 does not say whether it counts. A `Box<? super Box<?>>` with `class Box<T extends L<Integer>>` is an `L<Integer>` through its bound (§4.10.2, §5.1.10), which `njavac` does not search for here. So it also accepts calls that are errors, as with the raw `Nums` for `List<String>` and `class Nums<T extends Number> extends ArrayList`. A call of two such inherited methods, one with a type variable as its result, returns `NJS0001`, verified by compiler tests.

### Member of an Intersection Type With an Inaccessible Part Fails (JLS 25 §4.9, §6.6.1, §13.1, §15.12.4.3)

- OpenJDK JBS: None confirmed.
- Specification rule: the interface that the type `Hidden & Public` induces has the method `text()` of `Open` (JLS 25 §4.9). §6.6.1 does not say when an intersection type is accessible, on which the access to its members depends. §13.1 makes the first type the qualifying one, but §4.10.4 gives the types of a least upper bound no order. `javac` takes `Hidden`, which is not accessible here (§15.12.4.3).
- Minimal reproducer (`IntersectionWithInaccessiblePart.java` and `p/*.java`):

```java
public class IntersectionWithInaccessiblePart {
    public static void main(String[] args) {
        System.out.println((args.length == 0 ? new p.Left() : new p.Right()).text());
    }
}
```

```java
package p;
public interface Open { default String text() { return "open"; } }
interface Hidden extends Open {}
public interface Public extends Open {}
public class Left implements Hidden, Public {}
public class Right implements Hidden, Public {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0` and names `p.Hidden`, so the call throws `IllegalAccessError`. It does the same for a `public` method or field of a class with package access that `Left` and `Right` extend. A method that `Hidden` itself declares has the same effect. If the operands of the `?:`, or the alternatives of a `catch` clause, also share a class, as `Exception`, `javac` refuses such a method, because `Hidden` is not public. For a `T[]` with `T extends Hidden & Public`, it names and casts to `Hidden[]` for `clone()`, and casts to it for `length`, an element and an enhanced `for` if the class file declares an array of another class, with the same error.
- Required `njavac` behavior: name a part or bound that is accessible, so that the program prints `open`, and refuse a member that only inaccessible parts have.
- Current `njavac` status: implemented (`corpus/divergences/IntersectionWithInaccessiblePart`), except that a call returns `NJS1001` if an inaccessible part has another method with the name that one of the accessible part cannot stand for, the use of a field if an inaccessible interface has another one and the operands share no class but `Object`, and a call, except of a `public` method of `Object`, if the type of the value is a type variable with several bounds and an inaccessible one of them can give members, as described in [Known Issues](KNOWN-ISSUES.md#member-calls-refused-on-intersection-types).

### Field of an Inaccessible Part Makes a Name Ambiguous on an Intersection Type (JLS 25 §4.9, §6.6.1, §8.3, §15.11.1)

- OpenJDK JBS: None confirmed.
- Specification rule: the class that `Hid & Other` induces is in the package of the code (JLS 25 §4.9). A class inherits the fields of its superclass that are "accessible (§6.6) to code in the class" (§8.3). A member of a class is accessible only if the class is (§6.6.1), so the field of `Hid` is not inherited, and the name denotes only the one of `Other` (§15.11.1).
- Minimal reproducer (`FieldOfInaccessiblePart.java` and `concealed/*.java`):

```java
import concealed.First;
import concealed.Second;

public class FieldOfInaccessiblePart {
    public static void main(String[] args) {
        System.out.println((args.length == 0 ? new First() : new Second()).size);
    }
}
```

```java
package concealed;
class Hid { public int size = 1; }
public interface Other { int size = 2; }
public class First extends Hid implements Other {}
public class Second extends Hid implements Other {}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `1` with `reference to size is ambiguous`. It does the same if `Hid` is an interface and the operands share another class.
- Required `njavac` behavior: accept the program, which prints `2`.
- Current `njavac` status: implemented (`corpus/divergences/FieldOfInaccessiblePart`).

### Interface Method Called Beside a `protected` Method of the Class of an Intersection Type (JLS 25 §4.9, §6.6.2.1, §8.4.8)

- OpenJDK JBS: None confirmed.
- Specification rule: the class that `Base & Copied` induces (JLS 25 §4.9) inherits `clone()` of `Object`, and so not the one of `Copied`, which has the same signature (§8.4.8). The method is `protected`, and the code cannot use it (§6.6.2.1). As a declaration, the induced class would break §8.4.8.3, for which §4.9 has no rule.
- Minimal reproducer (`CloneOfIntersection.java`):

```java
public class CloneOfIntersection {
    interface Copied {
        Object clone();
    }

    static class Base {
    }

    static class Left extends Base implements Copied {
        public Object clone() {
            return "left";
        }
    }

    static class Right extends Base implements Copied {
        public Object clone() {
            return "right";
        }
    }

    public static void main(String[] args) {
        Object copy = (args.length == 0 ? new Left() : new Right()).clone();
        System.out.println(copy);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, calls `Copied.clone()`, and the program prints `left`. It treats `finalize()` in the same way.
- Required `njavac` behavior: refuse the call (`NJS0001`).
- Current `njavac` status: implemented (`corpus/divergences/CloneOfIntersection.java`).

### Class Method Taken in Place of an Interface Method on an Intersection Type (JLS 25 §4.9, §8.4.2, §8.4.8, §15.12.2.5)

- OpenJDK JBS: None confirmed.
- Specification rule: the class that an intersection type induces (JLS 25 §4.9) inherits a `default` method of an interface unless a concrete method of its superclass has a subsignature (§8.4.8): an equal signature, or the erasure of the signature that the interface method has in the parameterized type (§8.4.2). `name(Object)` is neither for `name(String)`, a member of `Named<String>`. So both methods are members, and `name(String)` is the more specific one for a `String` (§15.12.2.5). As a declaration, the induced class would break §8.4.8.3, for which §4.9 has no rule. `javac` accepts `Both`, which breaks that rule, too, per `ErasureClashDefault`.
- Minimal reproducer (`DefaultMethodBesideClassMethod.java`, with a library class):

```java
package beside;

public class Values {
    public static class Base {
        public String name(Object value) {
            return "class";
        }
    }

    public interface Named<T> {
        default Object name(T value) {
            return "interface";
        }
    }

    static class Both extends Base implements Named<String> {}

    public static class Hold<T extends Base> {
        private final T value;

        Hold(T value) {
            this.value = value;
        }

        public T get() {
            return value;
        }
    }

    public static Hold<? extends Named<String>> named() {
        return new Hold<Both>(new Both());
    }
}
```

```java
import beside.Values;

public class DefaultMethodBesideClassMethod {
    public static void main(String[] args) {
        Object name = Values.named().get().name("a");
        System.out.println(name);
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, calls `Base.name(Object)`, and the program prints `class`. The call has the type `String`. It does the same for a type argument `? extends Runnable`. In all observed cases, `javac` leaves out an interface method whose descriptor has the same parameters as the one of the class. It also keeps one that the class method replaces (§8.4.8) if the result of the class method cannot take its place: for `Object m(Runnable)` in the class and `default String m(T)` in an interface with the type argument `? extends Runnable`, a call has the type `String`. If the bound of a wildcard and that of the type parameter are unrelated, as `Runnable` and `Number`, it uses the erasure of the class, and not of the leftmost bound (§4.6, §5.1.10).
- Required `njavac` behavior: call `Named.name`, so that the program prints `interface`. Give the call of `m` the type `Object`.
- Current `njavac` status: implemented (`corpus/divergences/DefaultMethodBesideClassMethod`), except that a call returns `NJS1001` if the bounds are unrelated, or if both methods have the same descriptor. It is planned with the bounds of captured type variables in [Roadmap](ROADMAP.md).

### Generic Method Not Found Applicable by Strict Invocation for a Conditional With a Primitive Operand (JLS 25 §15.12.2.2, §15.25.3, §18.5.1)

- OpenJDK JBS: None confirmed.
- Specification rule: a method with type parameters is not applicable by strict invocation if an argument is a standalone expression of a primitive type and the parameter has a reference type (JLS 25 §18.5.1). A reference conditional in an invocation context is a poly expression (§15.25.3), so its operands are compared with the parameter: ‹`1` → `T`› reduces to ‹`Integer` → `T`› (§18.2.1, §18.2.2) and holds. `m(Object, String)` has no type parameters, and an `int` does not convert to `Object` in a strict invocation context (§5.3). So only the generic method is applicable in the first phase.
- Minimal reproducer (`StrictPhaseConditional.java`):

```java
class StrictPhaseConditional {
    static <T> void m(T a, Object b) { System.out.println("T, Object"); }
    static void m(Object a, String b) { System.out.println("Object, String"); }

    public static void main(String[] args) {
        m(args.length == 0 ? 1 : "x", "s");
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all StrictPhaseConditional` prints `Object, String`.
- Required `njavac` behavior: select `m(T, Object)`, so that the program prints `T, Object`.
- Current `njavac` status: the declaration of a generic method returns `NJP1001`. With such methods in class files the call returns `NJS1001`. Inference in [Roadmap](ROADMAP.md) selects the required method.

### Type Arguments Below a Raw Supertype Ignored in a Chain of Conversions (JLS 25 §4.5, §4.8, §4.10.2, §5.1.9, §5.2, §5.3, §8.4.5)

- OpenJDK JBS: None confirmed.
- Specification rule: with `class Mid<T> extends ArrayList`, a `Mid<Integer>` has the raw type `List` as a supertype, and an unchecked conversion leads from there to `List<String>` (§5.1.9). But assignment and invocation contexts exclude a chain of conversions that "contains two parameterized types that are not in the subtype relation" (§5.2, §5.3). `Mid<Integer>` is no subtype of `List<String>` or `List<?>`, because its supertype is the raw `ArrayList` (§4.10.2), and these are no subtypes of it. A chain without a parameterized type before the raw one is permitted, as for the raw `Mid`, `class Raws extends ArrayList` and `class Direct extends Mid<Integer> implements List`. An `Outer<String>.In` with `class In extends ArrayList` is such a parameterized type, too, and the raw `Outer.In` is not.
- Interpretation: the example in §5.2 counts each direct supertype between the types as a part of the chain: `Integer`, `Comparable<Integer>`, `Comparable`, `Comparable<String>`. Only for this reason do a `class Below extends Mid<Integer>` and a type variable with the bound `Mid<Integer>` not convert. The text says "the chain" and does not tell which one counts if several lead to the raw type. One permitted chain is taken as enough, as a subtype needs only one way (§4.10). "In the subtype relation" names no order, so either of the two types can be the subtype. An inner class without type parameters of its own has a raw type, too, if its enclosing class is raw (§4.8). The supertypes of that type are taken as erased.
- Contrary indications: type inference accepts a class whose only supertype of the form `G` is raw for a parameter `G<T>` (§18.2.2).
- Minimal reproducer (`RawSuperclassChain.java`):

```java
import java.util.ArrayList;
import java.util.List;

public class RawSuperclassChain {
    @SuppressWarnings("rawtypes")
    static class Mid<T> extends ArrayList { }

    static String over(List<String> values) { return "List<String>"; }
    static String over(Object value) { return "Object"; }
    static String only(List<?> values) { return "List<?>"; }

    @SuppressWarnings("unchecked")
    public static void main(String[] args) {
        Mid<Integer> mid = new Mid<>();
        System.out.println(over(mid));
        System.out.println(only(mid));
        List<String> strings = mid;
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all RawSuperclassChain` prints `List<String>` and `List<?>`. It refuses the assignment of an `Integer` to a `Comparable<String>`, the example of §5.2.
- Required `njavac` behavior: select `over(Object)`, and return `NJS0001` for `only(mid)` and for the assignment. Two methods of one signature with the results `Mid<Integer>` and `List<String>` make a call ambiguous, as §8.4.5 asks for an unchecked conversion of the result itself. `javac` accepts such a call.
- Current `njavac` status: with methods and fields from class files this is so, verified by compiler tests and by `RawSuperclassOfArguments` and `RawSuperclassAssigned` in `corpus/divergences/`. The declarations in the reproducer return `NJP1001`.

### Array of a Type With Type Arguments Not Converted to One With Other Type Arguments (JLS 25 §4.5, §4.10.3, §5.1.9, §5.2, §5.3)

- OpenJDK JBS: None confirmed.
- Specification rule: `List<Integer>` is a subtype of the raw type `List` (§4.10.2), so a `List<Integer>[]` is a subtype of `List[]` (§4.10.3), and an unchecked conversion leads from there to `List<String>[]` (§5.1.9). Assignment and invocation contexts permit a widening reference conversion followed by an unchecked conversion (§5.2, §5.3). They exclude a chain that "contains two parameterized types that are not in the subtype relation", and a parameterized type is a class or interface type `C<T1,...,Tn>` (§4.5), which an array type is not. So an array converts to `G<...>[]` exactly if it is a subtype of `G[]`, if `G` has type parameters of its own.
- Contrary indications: the rule on chains can be meant for the element types of arrays, too. Type inference uses the unchecked conversion to an array `G<...>[]` only if no type of the form `G<...>[]` is a supertype of the other type (§18.2.2).
- Minimal reproducer (`ArrayChain.java`):

```java
import java.util.ArrayList;
import java.util.List;

public class ArrayChain {
    static String over(List<String>[] values) { return "List<String>[]"; }
    static String over(Object value) { return "Object"; }
    static String all(List<String>... values) { return "List<String>..."; }
    static String all(Object value, Object... values) { return "Object, Object..."; }
    static String pick(ArrayList<Integer>[] values) { return "ArrayList<Integer>[]"; }
    static String pick(List<String>[] values) { return "List<String>[]"; }

    @SuppressWarnings("unchecked")
    public static void main(String[] args) {
        ArrayList<Integer>[] values = new ArrayList[1];
        System.out.println(over(values));
        System.out.println(all(values));
        System.out.println(pick(values));
    }
}
```

- Observed pinned GraalVM CE `25.0.2` behavior: `javac` exits `0`, and `java -Xverify:all ArrayChain` prints `Object`, `Object, Object...` and `ArrayList<Integer>[]`. It refuses the assignment of a `List<Integer>[]` or a `new List<?>[1]` to a `List<String>[]` and the call of a single method with that parameter, and the same for an `Integer[]` and `Comparable<String>[]`.
- Required `njavac` behavior: select `over(List<String>[])`, and `all(List<String>...)` in the first phase (§15.12.2.2), accept the assignments, and return `NJS0001` for `pick(values)`. Both methods apply there, and neither parameter type is a subtype of the other (§15.12.2.5).
- Current `njavac` status: this is so, verified by compiler tests and by `ArrayOfOtherArguments` and `ArraysOfUnrelatedArguments` in `corpus/divergences/`.

## Paired JDK `25.0.2` Runtime, Reflection, CLI, and Spec-Gap Divergences

Items below are not classified as standalone JLS 25 / JVMS 25 `javac` bytecode-legality violations: they involve core-library reflection bugs paired with JVMS-permitted classfile layouts, CLI-flag asymmetries outside JLS, compiler convention gaps, diagnostic wording defects, or literal-text JLS specification gaps.

- Ignorable characters above U+FFFF in identifiers (JLS 25 §3.8, `JDK-8399079`): two identifiers are the same only if they are equal after the characters are ignored for which `Character.isIdentifierIgnorable(int)` returns `true`. That is a necessary condition, and the text does not say that it is sufficient. `javac` leaves the ignorable characters up to U+FFFF out of a name, but keeps the others, also in class files: with a field `ab`, `a\u200Bb` names that field, whereas `a\uDB40\uDC01b` is another name. `njavac` does the same. If `njavac` left them all out of its names, a class would no longer override a method that `javac` compiled with such a name.
- Source-parameter-indexed `RuntimeVisibleParameterAnnotations` and `RuntimeVisibleTypeAnnotations` on local-class and enum constructors breaking JDK `25.0.2` reflection (`JDK-8303112`, `JDK-8284333`; JVMS 25 §4.7.18 and §4.7.20.1 explicitly permit source-parameter-indexed layouts that omit synthetic leading `$enum$name`, `$enum$ordinal`, `this$0` and trailing captured `val$x` parameters rather than using descriptor-parameter indices): on GraalVM CE `25.0.2`, member inner-class reflection applies a +1 offset matching source-parameter-indexed layouts (a member inner-class constructor with parameter and `TYPE_USE` annotations on `List<String>` and `int` parameters returns exact parameter annotations and type annotations), while under the same source-parameter-indexed layout local-class constructors in instance methods return short `getParameterAnnotations()` (throwing `ArrayIndexOutOfBoundsException` on `getParameters()[1].getAnnotations()`) and map `getAnnotatedParameterTypes()` onto `this$0`, local-class constructors in `static` methods with trailing captured `val$x` parameters return length 2 from `getParameterAnnotations()` for 3 parameters (2 source parameters plus 1 trailing captured `val$x` parameter) and drop both the generic type argument of `List<java.lang.String>` and nested `TYPE_USE` annotations in `getAnnotatedParameterTypes()`, and enum constructors pad `getParameterAnnotations()` by +2 but map `getAnnotatedParameterTypes()` onto `$enum$name`/`$enum$ordinal` (dropping nested `TYPE_USE` annotations); `njavac` emits source-parameter-indexed layouts matching `Signature` and member inner-class reflection.
- `SwitchBootstraps.enumSwitch` and `typeSwitch` omitting null checks (`JDK-8363917`, reported fixed in JDK 26): passing `null` for `lookup` or `invocationName` to `SwitchBootstraps.enumSwitch`, or `null` for `invocationName` to `SwitchBootstraps.typeSwitch`, returns `ConstantCallSite` rather than throwing `NullPointerException` (JDK 25 `invocationName` javadoc wording for `typeSwitch` unconfirmed; see Verification Limits); `njavac` bytecode emission is unaffected because emitted `invokedynamic` call sites always supply a non-null `invocationName` and a JVM-supplied `lookup`.
- `java.lang.classfile` `BoundTableSwitchInstruction.cases()` signed 32-bit overflow when `high == Integer.MAX_VALUE` (no confirmed OpenJDK JBS ID; JVMS 25 §6.5 permits `tableswitch` with `low <= high == 2147483647`): on GraalVM CE `25.0.2`, calling `TableSwitchInstruction.cases()` (and `javap -v -c`) on any valid `tableswitch` whose `high == 2147483647` — including `javac 25.0.2`'s own bytecode for an 8-case contiguous switch `2147483640..=2147483647` — overflows the signed `int` case-index loop in `jdk.internal.classfile.impl.AbstractInstruction$BoundTableSwitchInstruction.cases(AbstractInstruction.java:328)` and reads trailing bytecode as jump offsets, throwing `java.lang.IllegalArgumentException: Bytecode offset out of range` while `ClassFile.of().verify(...)` and `java -Xverify:all` succeed cleanly; `njavac` continues to emit standard JVMS 25 `tableswitch` instructions and `tools/Observe.java` validates raw `tableswitch` and `lookupswitch` bytes directly (including zero-padding and signed key ordering) alongside `ClassFile.of().verify(...)`.
- `List<? extends Object>` and explicit-`Object`-bounded wildcard reifiability tension (JLS 25 §4.5.1 versus §4.7): `javac 25.0.2` treats `? extends Object` as equivalent to `?` across casts, `instanceof`, and `new List<? extends Object>[1]` (including on generic classes declaring `<T extends Object>`, with zero unchecked warnings), reflecting JLS 25 §4.5.1's equivalence rule against literal §4.7 "unbounded wildcard" wording (distinct from the next item, on other bounds); `njavac` matches `javac 25.0.2` by treating `? extends Object` as equivalent to `?` across casts, `instanceof`, and `new List<? extends Object>[1]` unless direct confirmation of published JLS 25 §4.7 and §15.10.1 requires rejecting generic array creation on `? extends Object` (see Verification Limits).
- Unchecked narrowing reference conversions (JLS 25 §5.1.6.2, §5.5, §15.20.2; related to the closed `JDK-6559175` on `? extends Object`): the text gives a definition, "the ability of the Java Virtual Machine to validate, or not, the type correctness of the conversion", and a list: a conversion from `S` to a parameterized type `T` is unchecked unless all type arguments of `T` are unbounded wildcards, or `T <: S` and `S` has no subtype `X` other than `T` whose type arguments are not contained in those of `T`. By its words the list calls nearly each conversion unchecked, also the one from `List<Integer>` to `ArrayList<Integer>` in an example of §15.20.2, because a class `Foo<A, B>` that implements `List<A>` is such an `X`. Read with an `X` of the class of `T` only, the two still differ. `njavac` then follows `javac`: a test is valid if all type arguments of `T` are unbounded wildcards, or if both of these conditions hold. Each type of the class of `T` that an object of the type `S` can have is a subtype of `T`. And the two are related: `S` is `Object`, or `S` and the class of `T` have another class or interface in common. If one of them is a supertype of the other, only this one counts, and `S` is a raw type, or it is raw for both or for neither. Otherwise none of the common ones is raw in `S` only. `javac` and `njavac` behave alike, except where an item or an entry on `instanceof` above says something else:
  - Only the definition permits the conversion, and it is accepted: from `List<Integer>` to `ArrayList<? extends Number>` and to `Set<Integer>`, and from `Object` or a raw type to a wildcard with the bound of the type parameter, as `Box<? extends Number>` with `class Box<T extends Number>`. `new Box<? extends Number>[1]` stays an error, because the type is not reifiable (§4.7, §15.10.1). The same holds for a `? super B` where `B` is that bound or `Object`, as from `List<? super Object>` to `ArrayList<Object>`, for which `njavac` returns `NJS1001`.
  - Only the definition permits it, and it is refused: from `Runnable`, or a class that extends the raw `Box`, to `Box<? extends Number>`; from `Source<String>` to `RawSource<? extends Number>` with `class RawSource<T extends Number> implements Source`; from a raw `List` to `Small<? extends Number>` with `interface Small<T extends Number> extends Collection<T>`; where only an `enum` type or a sealed interface leaves no other type, as from `Set<? extends TimeUnit>` to `EnumSet<TimeUnit>`; and where two bounds together tell the type arguments, for which `njavac` returns `NJS1001`, as it does where only a path through a type variable of a capture leads to `T`.
  - Only the list permits it, and it is refused: from a type variable with the lower bound `List<Integer>` to `ArrayList<Integer>`.
  - Only the definition permits the conversion from a raw `Names` to `ArrayList<String>` with `interface Texts extends List<String>` and `interface Names<T> extends Texts`. `njavac` accepts it, because the supertypes of `Texts` are not erased (§4.8), and `javac` refuses it (see the entry on members above a non-generic superclass).
  - The list has no arrays. Both compilers compare the elements. An `Object`, or an array with fewer dimensions, is refused for an array of a type that is not reifiable, although the definition permits `Box<? extends Number>[]`.
  - The conversion from a raw `List` to `List<Integer>` is an unchecked conversion (§5.1.9), which the list of §5.5 does not have. Both compilers refuse the test.
  - For a class with another bound, as the raw `Box & Runnable`, `javac` refuses `Box<? extends Number>`, and `njavac` accepts it, as with an interface in place of `Box`.
  - If no object can have both types, each answer is harmless. `njavac` accepts such a test or refuses it, as from `Source<? extends List<Integer>>` to a `Fixed<String>` with `class Fixed<T> implements Source<List<String>>`.
  - The conversions that `instanceof` permits count as checked for a cast, too: it tests the class, and throws for an object that lacks it, also where the type of the operand has this class (§5.5). `javac` gives no unchecked warning for the casts from `Object` and the raw `Box` to `Box<? extends Number>`.
- Types after `instanceof` in §4.11 and §15.20.2: §4.11 lists "the type that follows the instanceof relational operator (§15.20.2)" among the places that ask for "only unbounded wildcard type arguments". §15.20.2 permits other ones, and its example uses `ArrayList<Integer>`. Both compilers follow §15.20.2.
- Type parameters of a class around in a bound (JLS 25 §4.5, §4.5.2): for `class Table<T>` with an inner class `ByT<U extends T>`, §4.5 compares the type argument in `table.new ByT<Integer>()` with "S[F1:=T1,...,Fn:=Tn]", where F1 to Fn are the type parameters of `ByT` itself. No sentence says what `T` means there. Both compilers take the type argument that the type of `table` gives `T`, after capture conversion. So `ByT<Integer>` is valid on a `Table<Number>` and not on a `Table<String>` or `Table<? extends Number>`. In the written type `Table<?>.ByList<ArrayList<String>>` with `class ByList<U extends List<T>>`, `javac` puts the wildcard itself in the place of `T` and accepts the type. `njavac` uses the type variable of the capture, outside whose bound the type argument is, and returns `NJS1001`.
- Type arguments of a class around with wildcards (JLS 25 §4.5.2, §6.5.6.1): for a variable `table` of the type `Table<?>`, §6.5.6.1 applies capture conversion to an expression name only in an assignment, invocation, or casting context, which the `table` of `table.new Gen<Integer>()` is not in. §4.5.2 gives the types of the members of `Table<?>` from its capture conversion, and for a generic class `D` in it says "all type arguments are unbounded wildcards", which does not fit the written `Integer`. Both compilers capture the type of `table` and keep `Integer`. In a type, as `Table<?>.Gen<Integer>`, both keep the written type arguments of both classes, as §4.3 permits them after each name. `Table<?>.Gen` is an error for both (§4.8). For a member class that the type inherits, as `Sub<?>.In` with `class Sub<X> extends Table<X>`, §4.5.2 has a rule only for type arguments that are types. `javac` takes `Table<?>.In`, and `njavac` returns `NJS1001`.
- Reifiable types with a generic class around (JLS 25 §4.3, §4.7, §4.11): for a class `In` without type parameters in `class Outer<T>`, §4.7 calls `Outer<String>.In` reifiable, because one item is enough: "It refers to a non-generic class or interface type declaration". The item for nested types asks that each part is reifiable, and `Outer<String>` is not. §4.11 explains for the element type of an array creation that a parameterized type has "only unbounded wildcard type arguments (i.e. it is a reifiable type)", and §4.3 says: "If type arguments appear anywhere in a class or interface type, it is a parameterized type". Both compilers refuse `new Outer<String>.In[1]` and an array initializer for an `Outer<String>.In[]`, and accept `new Outer<?>.In[1]`.
- Type arguments that the named member does not keep (JLS 25 §4.3, §4.5.2, §4.8): with `class Sub<X> extends Plain` and an inner class `In` of `Plain`, `Sub<Integer>.In` "denotes that member type", the class `Plain.In` without type arguments, but §4.3 also calls a type parameterized if type arguments appear anywhere in it. §15.10.1 asks whether the element type "denotes" a reifiable type, and §4.7 calls one reifiable that "refers to a non-generic class or interface type declaration", while §4.11 explains this as a type with only unbounded wildcards. If the written type counts, `new Sub<Integer>.In[1]` and a raw `Sub<Integer>.In.Gen` would be errors. The same holds below a raw superclass, as `class Sub<X> extends Outer`, where `Sub<Integer>.In` is the raw `Outer.In`. Both compilers take the denoted type and accept these, and they write no `Signature` attribute for such a field. In `throws` and `catch` no rule asks for the denoted type. §4.3 and §4.11 speak of the written one, which is an error, see [Type Arguments Accepted in the Type of a `catch` Parameter](#type-arguments-accepted-in-the-type-of-a-catch-parameter-jls-25-43-411-1420). In the other direction, `class Sub<X> extends Outer<String>` makes `Sub<?>.In` the type `Outer<String>.In`. Both refuse an array of it and a test of an `Object` for it.
- Raw member class below a class without type parameters (JLS 25 §4.8): with `class Texts extends Outer<String>`, §4.8 forbids to use "a member class or interface of a parameterized type as a raw type", but does not say whether `Gen` in `Texts.Gen` is a member of `Texts` or of `Outer<String>`. Both compilers accept the raw `Texts.Gen`.
- Inherited inner class through an import on demand (JLS 25 §6.5.5.1, §7.5.2): with `class Texts extends Outer<String>` and an inner class `In` of `Outer<T>`, `import p.Texts.*;` imports the class `In`. §6.5.5.1 says only that the meaning of the name is "the in-scope class, interface, or type parameter", and not whether its type is the raw `Outer.In` or `Outer<String>.In`. `javac` does not find the class, see [Type Import on Demand Omits Inherited Member Classes](#type-import-on-demand-omits-inherited-member-classes-jls-25-752-82). If `import p.Outer.*;` stands beside it, `javac` takes the raw type, and so does `njavac`, which returns `NJS1001` for the import of `Texts` alone.
- Supertypes with different type arguments (JLS 25 §8.1.5, §4.10.2): §8.1.5 forbids two direct supertypes "which are, or which have supertypes (§4.10.2) which are, different parameterizations of the same generic interface (§9.1.2), or a parameterization of a generic interface and a raw type naming that same generic interface". §4.10.2 makes the raw `List` and types such as `List<?>` supertypes of `List<String>`. With these, the rule would forbid `class ArrayList<E> extends AbstractList<E> implements List<E>`. `javac` and `njavac` count only the types that the clauses of the class and of its supertypes give. For an interface, §9.1.3 has no such rule, and a note in §8.4.8.3 says that no interface can extend two parameterizations of one interface. Both compilers refuse an interface that inherits a raw interface and a parameterization of it. They differ for `interface X extends ScheduledFuture, Comparable` with raw types: `ScheduledFuture` leads to `Comparable<Delayed>`, which `javac` [takes as raw](#members-above-a-non-generic-superclass-of-a-raw-type-erased-jls-25-48) and accepts beside the raw `Comparable`, while `njavac` returns `NJS0001`.
- Simple name that two classes around inherit (JLS 25 §6.3, §6.4.1): if `class X extends Texts` contains `class Y extends Numbers`, with `Numbers extends Outer<Integer>`, the scopes of the same declaration `In` overlap in `Y`. No sentence says whether `In` is `Outer<String>.In` or `Outer<Integer>.In` there. Both compilers take the innermost class, as §15.9.2 does for the enclosing instance of `new In()`.
- Class literal of an inner class with a generic class around (JLS 25 §15.8.2): the type of `C.class` is `Class<C>`, "where C is the name of a class, interface, or array type (§4.3)". For `Texts.In.class` it does not say whether the type argument is the raw `Outer.In` or `Outer<String>.In`. Both compilers take the raw type.
- Simple name of a member class of a parameterized type (JLS 25 §4.5.2, §4.8): §4.5.2 says that a `static` member of a generic class "must be referred to using the name of the generic class or interface", and §4.8 forbids a generic member class "of a parameterized type" without type arguments. They do not say whether the simple name `Stat` or `Gen` in `class X extends Outer<String>` is such a use. Both compilers report these errors only after a dot.
- Simple expression-name capture conversion tension in standalone `?:`, standalone `switch`, and wildcard `switch` selectors (JLS 25 §6.5.6.1, §14.11.1, §15.25.3, §15.28.1, §4.10.4): JLS 25 §6.5.6.1's normative sentence applies capture conversion (§5.1.10) to a simple expression name only in an assignment, invocation, or casting context, whereas its accompanying gloss states that any expression name appearing on the right-hand side undergoes capture conversion. Following the right-hand-side rule, `javac 25.0.2` captures `List<? super Integer> a` inside standalone `f ? a : a`, `f ? exact : a`, and `switch (i) { case 0 -> a; default -> a; }` (yielding `List<CAP#1>` from `? extends Object`, rejecting assignment to `List<? super Integer>` and `.add(1)` while accepting poly `List<? super Integer> poly = f ? a : a;`) and rejects simple-name wildcard `switch` selectors `switch (e) { case E.A -> 1; default -> 2; }` for `Enum<?> e` and `Comparable<? super E> c` with `E cannot be converted to Enum<CAP#1>` / `Comparable<CAP#1>` (distinct from cast selectors `switch ((Enum<?>) e)` and method-call selectors `switch (get())`, which are unconditionally captured at expression level under JLS 25 §15.16 and §15.12.3); `njavac` matches `javac 25.0.2` by applying right-hand-side capture conversion to simple expression names in standalone `?:` and `switch` operands and simple-name `switch` selectors unless direct confirmation of published JLS 25 §6.5.6.1 and §14.11.1 establishes uncaptured evaluation in those positions (see Verification Limits).
- Automatic module JAR containing an unnamed-package `.class` file (`JDK-8396674`): `javac -p root-lib.jar` exits `0` when the root-package class is unreferenced, while `java -p root-lib.jar:...` fails with `InvalidModuleDescriptorException: ... found in top-level directory (unnamed package not allowed in module)` (JLS 25 §7.2 and §7.7 defer automatic-module derivation to the host system, while runtime module derivation follows `java.lang.module.ModuleFinder`); `njavac` matches `javac 25.0.2` unless `JDK-8396674` tightens compile-time automatic-module validation (see Verification Limits).
- JAR files that `javac` and the class loader read differently: `javac 25.0.2` ignores the version directories of a multi-release archive if its name does not end in `.jar` or if the only manifest has a name in another case, such as `meta-inf/manifest.mf`, while `java -cp` uses them in both cases, so a program can be compiled against another class than the one that is loaded. In the opposite direction, `javac` takes a directory that `Class-Path` names without a slash at the end, and `META-INF/versions/7`, `09`, and `+21` as versions, and `java` takes neither. Observed with a class that has a constant and a method for each version; `njavac` reads the classes that `java` loads. If `Class-Path` has a URL with the scheme `http`, `https`, or `ftp`, `java 25.0.2` searches the archive only after the later entries of the class path, although the JAR specification says that such a URL is ignored; `njavac` and `javac` keep the order.
- `--add-exports` does not expand `import module M;` while `--add-reads` does: compiler CLI-flag asymmetry outside JLS 25 §7.5.5 (`import p.*;` sees `--add-exports` packages while `import module M;` reports `cannot find symbol`); `njavac` matches `javac 25.0.2`'s CLI behavior for `--add-exports` and `--add-reads`.
- Missing visibility bridges for `default` methods inherited from package-private interfaces (`JDK-8136614`, reported open): direct cross-package calls succeed, while reflection throws `IllegalAccessException` (visibility bridges are a `javac` convention rather than a JLS requirement; `public final` and `public static` inherited from package-private superclasses behave similarly); `njavac` matches `javac 25.0.2` by emitting visibility bridges only for inherited `public` non-`final` instance methods of package-private superclasses.
- Precise rethrow of a subclass (JLS 25 §11.2.2 spec defect): with `class E1 extends E0` and a `try` block that throws `E0`, the text lets `catch (E1 e) { throw e; }` throw nothing, because `E0` is not assignment compatible with `E1`, so an undeclared checked `E1` could leave the method. `javac` and `njavac` count `E1` as thrown and reject the program. Both accept it if the `try` block throws a type variable of a capture whose bounds do not make `E1` a subtype, such as `X` for an `A<?>` with `class A<X extends Throwable>`.
- Blank `final` assigned before a loop without end or in the expression of a `return` (JLS 25 §16.2.15 spec defect): the text calls `x` definitely unassigned before the clause in `final int x; try { x = 1; while (true) f(); } catch (RuntimeException e) { x = 2; }`, so `x` could be assigned twice. The same holds for `return (x = 1) / z;` in the `try` block, because the text asks for the state before the `return`. The text also names no state before the `try` statement, so an assignment `x = 1` in front of `try { while (true) f(); }` does not count for the clause either. `javac` and `njavac` reject the second assignment, as after any other assignment in or before the `try` block that a path can reach. Both accept `try { if (false) { x = 1; while (true) { } } } catch (RuntimeException e) { x = 2; }`, because no path reaches the first assignment and it meets the conditions of the text. Both refuse `if (false) x = 1; try { while (true) f(); } catch (RuntimeException e) { x = 2; }`, because they count the state before the statement also here, although no path assigns `x` twice. The same holds for a statement with resources in the `try` block, as in `try { if (false) x = 1; try (r) { while (true) f(); } } catch (RuntimeException e) { x = 2; }`.
- Jumps through `finally` (JLS 25 §16.2.5, §16.2.9 to §16.2.12 spec defect): the text takes the state of a variable before a `break` or `continue` as its state at the target, without the `finally` blocks that run in between. It would permit a second assignment in `final int x; while (true) { try { if (c) break; } finally { x = 1; } return; } x = 2;`, and it refuses the read in `int x; while (true) { try { break; } finally { x = 1; } } int y = x;`. `javac` and `njavac` add the `finally` blocks to the state, so they reject the first program and accept the second. They also reject a sound program such as `final int x; L: { try { if (c) { x = 1; } else { break L; } } finally { f(); } return; } x = 2;`, because no variable that the `try` block assigns is unassigned again after the `finally` block. This also holds for a block such as `finally { if (true) return; }`, after which the text calls every variable unassigned. A jump that `finally` discards, as in `while (b) { try { x = 1; continue; } finally { return; } }` with a blank `final int x`, repeats the assignment by the text, although no way through the program does. Both compilers accept that program.
- Jumps in `catch` clauses with `finally` (JLS 25 §14.22, §16.2.15 wording): both sections name only the jumps of the `try` block. Read literally, a `break` in a `catch` clause reaches its target although `finally { return; }` discards it, and `final int x; try { f(); } catch (RuntimeException e) { x = 1; return; } finally { x = 2; }` is legal although both assignments run. `javac` and `njavac` treat a clause like the `try` block. For an assignment that never runs they differ: `catch (RuntimeException e) { if (false) { x = 1; return; } } finally { x = 2; }` is legal by the text and accepted by `javac`, but `njavac` rejects it, as it does in the `try` block.
- Constructor call after statements that cannot complete normally (JLS 25 §8.8.7, §14.22 wording): the call is no statement by the grammar, and §14.22 only says when the statements before and after it are reachable. `P() { while (true) {} super(); }` breaks no rule by the text. `javac` and `njavac` treat the call like a statement and reject it as unreachable.
- Blank `final` assigned in the block of a `try` statement with resources (JLS 25 §14.20.3.1, §16.2.15 wording): by the translation the statement has a `finally` clause, so a variable is unassigned after it only if it is unassigned before each jump, `return`, and `throw` of the block. This refuses `final int x; try (r) { if (b) { x = 1; return; } } x = 2;`, although no way through it assigns `x` twice. `javac` and `njavac` keep the state of the block, because closing assigns nothing, and accept the program.
- Effectively final variables without an initializer (JLS 25 §4.12.4 spec defect): the list of conditions asks for a variable that is not definitely assigned before an assignment, which no variable is in code that never runs. The end of the section calls a variable effectively final if `final` could be added. For `R r; if (false) r = a; else r = b;` the two disagree. They also do for `int x; if (false) x++; else x = 1;`, because the list forbids `x++` altogether. `javac` and `njavac` follow the end of the section and accept `r` as a resource, and `x` in a local class.
- Clause of an anonymous constructor (JLS 25 §15.9.5.1 wording): the clause "lists all the checked exceptions" of the superclass constructor and of the instance initializers. `javac` and `njavac` leave out a class if the clause has a superclass of it, which only reflection shows.
- Parameters for the arguments of an anonymous class (JLS 25 §13.1 and §15.9.5.1 contradiction): the anonymous constructor is declared implicitly with a parameter for each argument, so the general sentence of §13.1 makes these parameters mandated. Its list of the implicitly declared parameters does not name them, so they would be synthetic. `javac` and `njavac` mark them as neither, and write no `MethodParameters` for a constructor that has only such parameters.
- `throw` statements in initializers (JLS 25 §14.18 wording): the three conditions permit an uncaught checked exception only in a method or constructor with a clause for it. A later sentence permits it, too, in an instance initializer whose constructors all declare it, and §11.2.3 also in one of an anonymous class. `javac` and `njavac` follow §11.2.3. `njavac` reads the sentence of §14.18 on static initializers as a description of the check of §11.2.3, which covers only those of named classes. The exceptions of a rethrown parameter are those of §11.2.2, although §14.18 uses the type of the expression.
- Reachable `catch` clauses (JLS 25 §14.22 wording): the text makes a clause unreachable that catches only subclasses of the exceptions of the `try` block, or whose class is a subclass of the common type of an earlier clause with several alternatives. §11.2.3, with its example, and §14.20 permit both, and `javac` and `njavac` accept them.
- Soundness-preserving `assert false : (x = 1)` blank-`final` rejection (JLS 25 §16.2.8 spec defect): `javac` rejects `final int x; try { assert false : (x = 1); } catch (AssertionError e) { x = 2; }` (and the `finally` equivalent), preventing double-assignment under `-ea` that literal JLS 25 §16.2.8 would allow by omitting the second `assert` expression from definite-unassignment tracking, while accepting `assert true : (x = 1);`; `njavac` does the same, for soundness rather than implementing the literal §16.2.8 omission (`corpus/refused/exceptions/AssertMessageAssigned.java`).
- Assertions in the static initializers of their own class (JLS 25 §14.10 and §12.4.2 wording): an `assert` that runs before the initialization of its class completes is enabled by the text, so `class C { static { assert false; } }` fails without `-ea`. `javac` and `njavac` ask for the status at the start of the initialization, and the statement does nothing. Code of the class that runs before that, called by the initializer of a superclass, does find the assertions enabled. In a `default` method of an interface that is called so, they are disabled, because the status of the interface is asked for when the assertion runs.
- `@PolymorphicSignature` calls in the header of a `for`: for a `VarHandle v`, `for (; c; v.get(a, 0))` emits a descriptor with the result `V`, although JLS 25 §15.12.3 gives this result only to an expression statement, which a statement expression in the initializer or update is not by the grammar (§14.8, §14.14.1). The literal result is `Object`. The difference shows only on a handle with exact invocation behavior, which throws `WrongMethodTypeException` for `V`; `njavac` matches `javac 25.0.2`.
- `@PolymorphicSignature` void-targeted expression lambda versus block lambda and method reference asymmetry: for `MethodHandle mh`, `() -> mh.invokeExact()` emits `()Ljava/lang/Object;` followed by `pop` (matching literal JLS 25 §15.12.3 "expression statement" wording), whereas block lambda `() -> { mh.invokeExact(); }` and method reference `mh::invokeExact` emit `()V` (with the same expression-vs-block split on `VarHandle` calls); `njavac` matches `javac 25.0.2` pending direct confirmation of published JLS 25 §15.13.3 and §15.27.2 (see Verification Limits).
- Qualified `C.this.x`, `((C) this).x`, and `C.X` bypassing blank-`final` DA (`JDK-8193904`, reported open spec gap in JLS 25 §16): matches literal JLS 25 §16 wording restricting DA tracking to simple names and `this.field`; `njavac` follows literal JLS 25 §16.
- Early-construction `this.staticField = expr` accepted (no confirmed standalone `javac` JBS ID; related to specification issue `JDK-8373719`, "Clarify rules for this/super field accesses in early construction"): `javac 25.0.2` accepts `this.staticField = 2; super();` (distinct from `PrologueSuperStatic`'s `super.f = 2` rejection under §15.11.2); published JLS 25 §15.8.3 allows `this` as the qualifier of a field access that is the target of a simple assignment, whether the field is static or not; `njavac` matches `javac 25.0.2`, and the resolution of `JDK-8373719` remains pending (see Verification Limits).
- Type of a `?:` over array types whose component types have an intersection as their least upper bound, such as `int[][]` and `long[][]` (JLS 25 §4.9, §4.10.4, §15.25.3): the literal least-upper-bound rules produce an intersection of array types (`Cloneable[]` and `Serializable[]`), for which §4.9 requires a compile-time error because neither is a subtype of the other. `javac 25.0.2` accepts the expression: it takes the least upper bound of the component types, one dimension at a time, and gives an array of `Object & Serializable & Cloneable`; `njavac` matches `javac 25.0.2`.
- Static member of a generic interface that is selected through a value (JLS 25 §4.5.2, §15.11.1): §4.5.2 says that such a member "must be referred to using the name of the generic class or interface", or an error occurs. Its explanation limits this to a reference "by using a parameterized type", and §15.11.1 has a case for a `static` field of the type of a Primary. `njavac` and `javac` accept `value.KEY` for a constant of a generic interface.
- Members of a type variable with several bounds (JLS 25 §4.4, §4.9, §5.1.10, §6.6.1, §9.4.1.1). The text leaves these questions open, among others:
  - For a type variable among the bounds, §4.9 induces an interface "whose members are the same as the public members" of it, without superinterfaces. An interface overrides only methods of its superinterfaces (§9.4.1.1), so it is open whether this one overrides a method of another bound. With `Top { List<?> items(); }`, `Left extends Top` that declares `List items()` and `Right extends Top`, a value of the type variable `B` with `A extends Left` and `B extends A`, and the wildcard `? extends Right`, has the `items()` of `Left`, or both. Both compilers took that of `Left`. For `m("a", "b")` with `m(String...)` in `Top`, `m(String[])` in `Left`, `m(Object...)` in an `S extends Top`, `A extends S` and `? extends Left`, `javac` selects the method of `Left`. `njavac` returns `NJS1001` for each such call.
  - Whether each of two equal bounds with wildcards has its own capture. `njavac` takes them as one bound; with two, some calls that both compilers accept are ambiguous.
  - The package of the class that the bounds of a capture induce. §4.9 names the package in which the intersection type appears, and §4.4 the point where the type variable is declared. `njavac` takes the package of the code. A class of that package does not inherit a field of a bound that is not accessible there (§8.3), so `box.v.size` for a `Box<?>` and `class Box<V extends Hid & Other>` denotes the `size` of `Other` if `Hid` has package access in another package. `javac` refuses the name as ambiguous.
  - Whether the class that an intersection type induces inherits a field that its inaccessible superclass inherits from an accessible class. The field is `public` in an accessible class, but a member of a type that is not accessible (§6.6.1, §8.3). `njavac` does not count it and takes the field of another part, and `javac` refuses the name as ambiguous. This concerns a `?:` and a `catch` parameter, too.
  - Whether a member is accessible if the code can access only one of several bounds that have it. `njavac` returns `NJS1001`, but accepts a call of a `public` method of `Object`, such as `toString()`, which `javac` refuses.
- Two parameterizations of one class in a capture (JLS 25 §4.4, §4.9, §5.1.10): for `Rows<?, ? extends List<String>>` with `class Rows<A, B extends List<A>>`, the capture has a type variable with the bounds `List<String>` and `List<X>`. §4.4 says: "A type variable must not at the same time be a subtype of two interface types which are different parameterizations of the same generic interface, or a compile-time error occurs." §4.9 requires for the most specific class or array types of the parts: "Then there must be some Ck such that Ck <: Ci for any i (1 ≤ i ≤ n), or a compile-time error occurs." Two interfaces do not violate it. §4.10.5 calls the type variable of a capture "introduced by the compiler during capture conversion", so it is open whether §4.4, which is about declared type variables, applies to it. §5.1.10 names as its only error that of two classes of which neither is a subclass of the other, and §4.5 none for a capture with such bounds. By the letter of §4.4, the captures of common types such as `Rec<? extends Integer>` with `class Rec<T extends Comparable<T>>` would be errors. `javac` accepts the first type and refuses `Rows<? extends Number, ? extends List<String>>`. `njavac` returns `NJS1001` for both, and accepts such a type if the written bound itself satisfies the declared one or is a supertype of it (see [Known Issues](KNOWN-ISSUES.md#types-with-two-parameterizations-of-one-class-in-a-capture)).
- Qualifying type of a member of an intersection type (JLS 25 §13.1 spec defect): the text names the erasure of the first type of `V1 & … & Vn` for each field, and for each method that `Object` does not declare. For a method that only another type has, the JVM would then find no method (JVMS 25 §5.4.3.3, §5.4.3.4). `njavac` names a type of the intersection that has the member, and so does `javac` apart from the entries above.
- Implicit constructor of a class whose superclass constructor has a `throws` clause with only unchecked exceptions, as in `class B extends A {}` with `A() throws RuntimeException {}`: JLS 25 §8.8.9 literally requires a superclass constructor without a `throws` clause, although an explicit `B() {}` with the same call is valid. `javac 25.0.2` accepts the class and refuses it only for a checked exception; `njavac` matches `javac 25.0.2`.
- Diagnostic-only quirks: unnamed-module cross-package `sealed` `permits` error swaps subclass/superclass names; `--source 8` with `import module java.base;` emits cascading `imported module not found` after the unsupported-feature error; escaped `\u000d\u000a` and `\u000a\u000d` do not advance diagnostic line numbers identically to raw `CRLF` and raw `LF` followed by `CR`; `njavac` does not replicate `javac` diagnostic-text errors and maps diagnostics and `LineNumberTable` via physical source byte spans.

## Verification Limits

- All minimal reproducers in the first two sections are verified against the pinned GraalVM CE `25.0.2` Docker image via `javac`, `javap`, and `java -Xverify:all`; supplementary controls, variant sweeps, and paired observations in the third section were verified empirically against the same pinned image.
- Direct verification against the published Oracle JLS 25 / JVMS 25 specification text and official OpenJDK JBS issue records remains pending across all entries except published Oracle JLS 25 §14.20.3.1, §16.2.7, §16.2.8, §16.2.10, §16.2.12, §16.2.13, and §16.2.15 (covering assignments to blank `final` variables in dead branches), §3.8 and §3.9 (covering ignorable characters), §11.2.1, §11.2.3, §14.18, and §15.9.5.1 (covering the exceptions of anonymous classes), §4.3, §4.5.2, §4.8, §4.11, §8.1.2, §15.9, and §15.10.1 (covering type arguments before a dot), §8.4.6 and §14.20 (covering, with these, type arguments of exceptions), §15.29 (covering `ShortCircuitDivZero` and the §15.29 constant-expression rules in `LongUshrConst` and `BoolCastDa`), §4.9 (covering the `?:` over array types and the members of intersection types), §8.2, §8.3, §8.4.8, and §13.1 (covering these members), §8.4.8.3, §9.2, §9.4.1.2, and §15.12.3 (covering interface methods, `I.super.m()`, and signature polymorphic calls), §5.3, §15.12.2.2 to §15.12.2.5, §5.1.8, §15.25, and §15.25.3 (covering `?:` arguments, wrapper-bounded type variables in `?:`, and variable arity), §4.5, §4.5.1, §4.8, §5.1.6.1, and §15.21.3 (covering provably distinct type arguments in casts and comparisons), §3.2, §3.5, §4.4, §4.11, §5.1.6.2, §5.1.6.3, §5.5, §15.16, §15.18, and §15.20.2 (covering `instanceof` and casts with type arguments, and the operators after them), and §15.8.3 (covering early-construction `this.staticField = expr`; other cited JLS/JVMS clauses and OpenJDK JBS records remain pending, and cited JBS open/closed statuses and fix versions are point-in-time summaries subject to change).
- Polarity-pending clauses, javadocs, and JBS resolutions needing direct official verification:
  - JLS 25 and JVMS 25 clauses: JLS 25 §4.5.1 / §4.7 / §15.10.1 (`? extends Object` reifiability and generic array creation), §4.12.4 (dead-branch assignments and effectively-final status), §5.3 / §15.28.1 (boxing in poly `switch` arguments of signature polymorphic calls, and `switch` arguments of the null type), §6.5.6.1 and §14.11.1 (normative three-context list versus right-hand-side gloss for simple expression-name capture conversion in standalone `?:` / `switch` operands and simple-name wildcard `switch` selectors), §7.7.2 (`package-info.java`-only `exports`), §8.9.1 / §8.9.2 (qualified static field forward references in enum constant arguments), §9.6.4.2 and JVMS 25 §4.7.20.1 (binary retention and `localvar_target` representation of unnamed pattern `LOCAL_VARIABLE` type annotations; `catch` `EXCEPTION_PARAMETER` `0x42` is unconditionally required), §15.13.3 / §15.27.2 (void-targeted `@PolymorphicSignature` method references versus expression lambdas), and §16.1.6 (`finally` updates on exiting `yield` across `switch` expression types).
  - OpenJDK JBS and JDK javadoc records: `JDK-8347912` (`package-info.java`-only `exports`), `JDK-8294461` / `JDK-8299849` (dead-branch effectively-final assignments), `JDK-8373719` (early-construction `this`/`super` field-access specification clarification), `JDK-8396674` (automatic module JAR containing an unnamed-package class), and JDK 25 `SwitchBootstraps.typeSwitch` `invocationName` javadoc (distinct from confirmed `JDK-8363917` on `SwitchBootstraps.enumSwitch`).
- Confirmed-polarity entries awaiting verbatim wording verification: JLS 25 §14.11.1 (parenthesized qualified enum case constants), §15.10.3 (capture conversion on array access expressions), §15.11.2 (early-construction `super.Identifier` prohibition for `static` fields in `PrologueSuperStatic`), and JVMS 25 §4.10.1.9 (`putfield` predicate wording).
