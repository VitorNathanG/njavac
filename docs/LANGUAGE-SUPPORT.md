# Language Support

This document specifies the currently implemented Java 25 subset of `njavac` on the path to a complete Java 25 compiler (excluding JSR 269 annotation processing and `--enable-preview` preview features). A program is within contract when it is valid Java 25 under JLS 25, satisfies every structural, statement, expression, literal, and size limit below, and is accepted by the Docker-pinned reference `javac` except for confirmed reference `javac` bugs and JLS-first divergences recorded in [Known `javac` Bugs](JAVAC-BUGS.md). See [Manifesto and Architecture](MANIFESTO.md) for the compatibility contract.

Acceptance by `njavac` alone does not establish support.

## Compilation-Unit Shape and Members

A supported source file declares any number of top-level classes and interfaces ([Interfaces](#interfaces)), each class with the modifiers `public`, `abstract`, and `final` or without one, with bare `;` allowed around them, after an optional `package` declaration and `import` declarations (JLS 25 §7.3, §7.6; [Packages and Imports](#packages-and-imports)). A class contains zero or more bare `;` empty member declarations (JLS 25 §8.1.6), fields, methods, constructors, [member classes](#member-classes), and `static { ... }` and `{ ... }` initializer blocks in any textual order:

```java
public class Example {
    static final int LIMIT = 10;
    static int counter;

    private int value = LIMIT;

    Example(int extra) {
        value += extra;
    }

    static {
        counter = LIMIT;
    }

    int value() {
        return this.value;
    }

    static int add(int a, int b) {
        return a + b;
    }

    public static void main(String[] args) {
        System.out.println(add(counter, new Example(1).value()) + Helper.PREFIX);
    }
}

class Helper {
    static final String PREFIX = "!";
}
```

- Each class becomes one class file. A class can be `public` and `abstract` or `final`, and can extend another one as described in [Superclasses](#superclasses). It can implement interfaces as described in [Interfaces](#interfaces). It can contain others as described in [Member Classes](#member-classes). Classes have no type parameters, annotations, or other modifiers.
- After stripping any leading `/` or `\` path prefix from `source_file`, the basename must end in `.java`, and a `public` class or interface must have that name without the suffix (JLS 25 §7.6; `NJS0001` on mismatch), so a file has at most one. The basename is emitted in `SourceFile`.
- Files are compiled together as one program. The scope of a class is every file of its package (JLS 25 §6.3): classes use each other whatever the order of the files and of the text, as described in [Several Classes](#several-classes). Two classes with the same name in one package return `NJS0001` (JLS 25 §7.6), and more than 65,536 classes return `NJS1001`.
- `main` is optional (empty classes and utility classes compile cleanly) and may be overloaded with other supported signatures (`static int main(int x)`, `static void main(Object o)`, or `static void main(int[] a)` alongside `public static void main(String[] args)`).
- Constructors follow the parameter types and the parameter-slot limit of instance methods. The limit includes the enclosing instance of an inner class and the captured variables of a [local](#local-classes) or [anonymous](#anonymous-classes) class.
- Methods support `public`, `private`, `protected`, package-private, `final`, `synchronized`, `native`, and, in an `abstract` class, `abstract` modifiers (`NJP0001` on duplicate/conflicting/illegal modifiers), `0..N` primitive, `Object`, `String`, source-class, library-class, and array parameters (within the JVMS 25 §4.3.3 255 parameter-slot limit, of which `this` takes one, returning `NJC0001` above it), `void`, primitive, `Object`, `String`, source-class, library-class, and array return types, direct and mutual recursion, the annotation [`@Override`](#override), and the calls described in [Objects](#objects). A source class named `Object` or `String` is an ordinary class that hides the one of `java.lang` in its package.
- A `native` method has a semicolon as its body, no `Code` attribute, and otherwise the rules of a method with code: it implements and overrides inherited methods (JLS 25 §8.4.3.4, §8.4.8.1). A field can be `volatile`, unless it is `final`, and `transient` (§8.3.1.3, §8.3.1.4). `transient` does not change whether a field is a constant.
- Intra-class header validation refuses duplicate field names, duplicate parameter names, and duplicate method and constructor signatures (JLS 25 §8.4.2). The methods of `Object` are inherited like those of any superclass, so the rules on overriding and hiding in [Superclasses](#superclasses) apply to them (`NJS0001`): `clone()` can have a more specific result, `getClass()`, `notify()`, `notifyAll()`, and `wait` are `final`, and `static boolean equals(String)` is an overload.
- Overload selection implements the three phases of JLS 25 §15.12.2. The first is strict invocation (exact match, JLS 25 §5.1.2 primitive widening excluding implicit constant narrowing, and reference subtyping: `null` converts to every reference type, `String`, source classes, and arrays to `Object`, classes to their superclasses and interfaces, arrays to `Cloneable` and `java.io.Serializable`, and arrays covariantly to arrays, selecting the unique most-specific candidate). If no candidate applies, loose invocation also [boxes and unboxes](#boxing-and-unboxing) arguments. The third is variable arity invocation. No match in all phases and ambiguity return `NJS0001`.
- The last parameter of a method or constructor can be `T... name` (§8.4.1). A call that applies only by variable arity invocation passes a new array of the remaining arguments, also if there are none. So `m()`, `m(1, "a")`, and `m((Object) null)` pass a new array to `m(Object... all)`, while `m(null)` and `m(new String[0])` pass the argument itself. The element type must be accessible at the call (§15.12.3).
- Static fields support `public`, `private`, `protected`, package-private, `final`, `volatile`, and `transient` modifiers across all eight primitive types, `Object`, `String`, source classes, library classes, and arrays, single or multiple declarators, unqualified reads/writes and qualified `ClassName.field` reads/writes (including parenthesized targets per JLS 25 §15.8.5), default zero/`false`/`null` values, and shadowing by locals and parameters (JLS 25 §6.4.1, §6.5.2).
- `static final` primitive and `String` constant fields whose initializer is a well-typed acyclic JLS 25 §15.29 constant expression emit a JVMS 25 §4.7.2 `ConstantValue` attribute and are never initialized in `<clinit>`. `static final` `Object` and array fields, `null` or nullable-conditional `String` fields, cyclic `static final` fields (including cycles through unevaluated `&&`/`||`/`?:` arms), and other non-constant `static final` fields omit `ConstantValue` and initialize at runtime in `<clinit>`.
- Static field initializers (non-`ConstantValue`) and `static { ... }` blocks execute in exact textual order inside a synthesized `<clinit>()V` method (`ACC_STATIC`), which is omitted completely when no runtime initialization instructions are emitted. Each `static {}` block runs in its own lexical scope (reclaiming local slots across sibling blocks), must be able to complete normally (JLS 25 §14.22, forbidding `return` and non-terminating loops with `NJS0001`), enforces JLS 25 §8.3.3 illegal unqualified forward references (exempting direct optionally parenthesized simple-assignment LHS; see [Known Issues](KNOWN-ISSUES.md) for compound assignment), and tracks JLS 25 §16.8 blank `static final` definite assignment and definite unassignment across initializers, `static {}` blocks, branches, loops, and switches without consuming physical JVM local slots.
- `njavac` emits the implicit constructor, which takes no argument except the enclosing instance of an [inner class](#inner-classes) and the captured variables of a [local](#local-classes) or [anonymous](#anonymous-classes) class, with the access of its class when the class declares none, `field_info` entries, constructors, and methods with exactly their declared JVM `access_flags` in textual order, optional `<clinit>()V`, the `Exceptions` of methods and constructors with a `throws` clause, `SourceFile`, optional `BootstrapMethods` (when runtime `String` concatenation emits `invokedynamic`), `LineNumberTable` (for methods with at least one emitted instruction on source lines `1..=65,535`), and `StackMapTable` for methods with reachable branch or switch targets or exception handlers.

## Objects

- Constructors may be overloaded and take any access modifier. The body may start with `super(...)` or `this(...)`; `new C(...)` and `this(...)` select a constructor with the overload rules of methods, and `new Object()` is supported. The arguments of `new` are evaluated left to right after allocation. Unless its body starts with `this(...)`, a constructor calls one of the superclass, then runs every instance field initializer and `{ ... }` block in textual order, then the rest of its body.
- The arguments of `this(...)` and `super(...)` cannot use `this`, `super`, or an instance field or method of the own class by simple name. Those of an enclosing class are described in [Inner Classes](#inner-classes). The only exceptions are simple assignments to a non-`final` instance field that the class itself declares without an initializer, as in `this(x = 5)` or `this(this.x = 5)`, and to a static field through `this` (JLS 25 §8.8.7; see [Known Issues](KNOWN-ISSUES.md) for fields with an initializer). Constructors that call each other in a cycle return `NJS0001` (§8.8.7.1).
- An instance initializer block is a scope of its own, cannot contain `return`, and must be able to complete normally (JLS 25 §8.6).
- Instance fields support access modifiers, `final`, `volatile`, and `transient`, one or several declarators, and initializers, and take every type a static field can have. An initializer or initializer block cannot use by simple name an instance field that is declared later, nor can an initializer use its own field, except as the target of a simple assignment; `this.f` is allowed (JLS 25 §8.3.3).
- A `final` instance field without an initializer must be assigned exactly once on every path, by its simple name or through `this`, in the initializers and blocks or in each constructor that does not call `this(...)` (JLS 25 §16.9; see [Known Issues](KNOWN-ISSUES.md) for `return`).
- A `final` instance field of primitive or `String` type with a constant initializer is a constant expression by its simple name only. `this.K` and `e.K` evaluate the expression before `.`, throw `NullPointerException` if it is `null`, and yield the constant. The field carries a `ConstantValue` attribute and is also stored by each constructor that runs the initializers.
- `this` is a value and a qualifier in constructors, instance methods, instance field initializers, and instance initializer blocks. In a static context, `this`, an instance field, and an instance method return `NJS0001`.
- Members can be selected through any expression of the class type. An instance member checks the receiver for `null` after the arguments of a call and after the right-hand side of a simple assignment, and before the right-hand side of a compound assignment. The receiver of a compound assignment, `++`, or `--` is evaluated once. A static member evaluates the expression, discards it, and never checks it for `null`.
- A name before `.` denotes a variable if one is in scope, else a class if one is in scope, and a package otherwise (JLS 25 §6.5.2). A `static final` constant is a constant expression as `K` or `ClassName.K`, not through another expression: `byte b = this.K;` returns `NJS0001` for an `int` constant.
- The methods of `Object` take part in overload resolution. The `public` ones can be called on every reference expression, including arrays and those of an interface type. `clone()` and `finalize()` are `protected`. A call of `getClass()` has the type `Class<? extends |T|>` with the erasure of the type `T` of the value (§4.3.2, §15.12.2.6): for an array the array type, which §15.12.1 does not name, for a type variable of a capture its bound, for an array of one its leftmost bound, and for `super.getClass()` the superclass. So `x.getClass() == String.class` is valid for an `Object x` and returns `NJS0001` for an `Integer x`. The type argument is not known for a `?:` with an intersection type, as `(c ? a : b).getClass()`, and for a type variable with several bounds, unless the leftmost one is a subtype of the others. `getName()` and the other methods of `Class` work then, but some uses that need the type argument return `NJS1001`, which a cast of the value to `Object` before the call avoids (see [Known Issues](KNOWN-ISSUES.md#conversions-and-comparisons-between-parameterizations-not-refused)).
- A source class converts to itself and to its supertypes, and `null` converts to it.

## Several Classes

- A class can create the other classes of the program, call their methods, and read and write their fields. A `private` member or constructor of a class outside the same top-level class, and one that is not `public` of a class in another package, except for `protected` ones in a subclass, returns `NJS0001`, and does not take part in overload selection (JLS 25 §6.6.1, §15.12.2.1).
- `clone()` and `finalize()` of `Object` are accessible only through a class whose body contains the call and the subclasses of that class, unless the other class declares or inherits accessible ones (JLS 25 §6.6.2).
- A `final` field of another class cannot be assigned. The rules on forward references and on `this(...)` arguments restrict only members of the class that contains the code.
- `B.K` is a constant expression if `K` is a constant `static` field of `B`. Its value replaces the field, so reading it does not initialize `B` (JLS 25 §12.4.1, §13.1). The value of `e.K` also replaces the field, but `e` is evaluated, which can initialize `B`, and `e.K` is not a constant expression.
- Two source classes of which none extends the other do not convert to each other, and comparing them with `==` returns `NJS0001`. Outside an [assignment or argument](#boxing-and-unboxing), a conditional over both has their [least upper bound](#least-upper-bounds) as its type. A cast between an interface and another type is valid unless no value can have both types, as with a `final` class that does not implement the interface (§5.1.6.1).

## Superclasses

```java
class Account {
    protected long balance;

    Account(long balance) {
        this.balance = balance;
    }

    Object label() {
        return "account";
    }
}

final class Savings extends Account {
    Savings() {
        super(100);
    }

    String label() {
        return super.label() + " with " + balance;
    }
}
```

- A class can extend a source class or a library class. A missing, inaccessible, or `final` class, an interface, `Enum`, `Record`, a sealed class that does not permit the class, and a class that depends on itself return `NJS0001` (JLS 25 §8.1.4). A class of the class path can have a superclass in the source files.
- Fields, methods, and member classes are inherited as described in JLS 25 §8.2: never `private` ones, and those with package access only if every class between the two is in the package. An own field hides inherited ones with its name. Inherited member classes are in scope in the class body, but not in the `extends` and `implements` clauses.
- A method that overrides or hides another one is checked for `static`, `final`, access, and result type (`NJS0001`, §8.4.8). A method with package access is overridden from its package, also if a class of another package is between the two classes; see [Known `javac` Bugs](JAVAC-BUGS.md). A class that is not `abstract` and has an abstract method without an implementation returns `NJS0001`.
- A `protected` member of a class in another package is accessible in its subclasses: a static one always, and an instance member by its simple name, through `super`, or through an expression of the class that contains the code or of a subclass of it. An enclosing class that is a subclass gives the same permission (see [Member Classes](#member-classes)). A `protected` constructor can be called there only by `super(...)` and by `new` with a [body](#anonymous-classes) (§6.6.2).
- An `abstract` class can have `abstract` methods, and need not implement the inherited ones. `new` with such a class returns `NJS0001` if no [body](#anonymous-classes) follows (§15.9.1). An `abstract` method can override one with a body, which a subclass then has to implement again.
- `super.f` and `super.m(...)` select the members of the superclass. In a static context and in the arguments of `this(...)` and `super(...)` they return `NJS0001`, and so does the call of an abstract method.
- `super(...)` selects a constructor of the superclass with the overload rules of methods. A constructor without a call of `super` or `this`, and the implicit constructor, select the constructor for a call without arguments, which can have variable arity.
- An inherited constant field is a constant expression as `K` or `C.K`. `super.K` is none, but its value replaces the field (§13.1, §15.29).
- An inherited member is named in the class file with the class that the source uses to select it (§13.1), except for the methods that `Object` declares.
- A method that overrides one with another erased parameter or result type gets a bridge method. A `public` class also gets one for each `public` instance method that it inherits from a superclass that is not `public`, unless the method is `final` or `abstract`, so that reflection can call it. If a superclass from a class file lacks such a bridge, because it was compiled against another version of its supertypes, the class returns `NJS1001`, unless it gets a bridge itself that leads to the right method.

## Interfaces

```java
interface Drawable extends Runnable {
    String BORDER = "|";

    CharSequence draw(int width);

    default void run() { System.out.println(framed(3)); }

    private String framed(int width) { return BORDER + draw(width) + BORDER; }

    static Drawable line() { return new Line(); }
}

class Line implements Drawable {
    public String draw(int width) { return "-" + width; }
    public void run() {
        Drawable.super.run();
        System.out.println("done");
    }
}

class Stars implements CharSequence, Runnable {
    public int length() { return 3; }
    public char charAt(int index) { return '*'; }
    public CharSequence subSequence(int start, int end) { return "***".subSequence(start, end); }
    public void run() { System.out.println(length()); }
}
```

- An interface can be `public` and `abstract`, and `extends` names any number of interfaces. It has constant fields, which need an initializer and are `public static final`, and methods. A method with `default`, `static`, or `private` has a body, and any other one has none and is `abstract`; all but the `private` ones are `public`, also without the word (JLS 25 §9.3, §9.4). Type parameters return `NJP1001`, and `strictfp` on a method with a body `NJS1001`. Other modifiers and combinations, a missing or additional body, constructors, and initializer blocks return `NJP0001`.
- `implements` and the `extends` of an interface name source or library interfaces without type parameters. A class, an inaccessible interface, one that is named twice, a sealed one that does not permit the class, and one through which the type depends on itself return `NJS0001` (§8.1.5, §9.1.3), and so do supertypes that contain one interface with different type arguments.
- A class or interface inherits the constants, `abstract` and `default` methods, and member classes of its superinterfaces, but no `static` or `private` methods (§8.2, §9.2). A `static` method is called by its simple name in its interface, through the name of the interface, or through a static import, and a `private` one only in the top-level class or interface that contains it. Neither can have the signature of an instance method that the interface inherits (`NJS0001`, §9.4.1). A field name that stands for two inherited fields returns `NJS0001` where it is used.
- If an interface has a method with the signature of one that the class declares or inherits with a body from its superclass, the latter must be `public`, not static, have a suitable result type, and declare no additional checked exceptions (`NJS0001`, §8.4.8.3). A lower bound counts for the result: `Num<? super Num<?>>` with `class Num<T extends Number>` can take the place of `Number`, and the bridge casts the value (§4.10.2, §8.4.5). `clone()` and `finalize()` of `Object` are not `public` and implement nothing.
- Two inherited methods with one signature need results of which one can replace the other. If one of them is a `default` method, the class or its superclass, or the interface itself, must have a method for both (`NJS0001`, §8.4.8.4, §9.4.1.3). Results with type arguments follow the same rule, and return `NJS1001` where the comparison has no answer. A call selects the only one of them that is neither `abstract` nor `default`. If there is not exactly one, it selects the method whose result can take the place of the others (§8.4.5) if their erased parameters are equal, and is otherwise ambiguous (`NJS0001`, §15.12.2.5).
- Two methods of a class with equal erased parameters are an error if neither overrides the other and their signatures differ, also if the class inherits both from one class file (`NJS0001`, §8.4.8.3).
- An interface can declare the `public` methods of `Object` again, with their result types and unless they are `final` (§9.2). A method with a body cannot have the signature of one of them, nor a `default` method that of `clone()` or `finalize()` (`NJS0001`, §9.4.1.2). `clone()` and `finalize()` are no members of an interface that does not declare them.
- `I.super.m(...)` calls the `default` method that `I` declares or inherits, where `I` is a direct superinterface of the class or interface that contains the code (§15.12). It returns `NJS0001` if another direct supertype is a subtype of `I` or overrides the method, if the method is `abstract`, which includes the methods of `Object`, and in a static context or in the arguments of `this(...)` or `super(...)`. No variable hides the name before `.super`. In an interface, `super` without a name returns `NJS0001`. A `static` method after `I.super` returns `NJS1001`. For `C.super` with the name of a class, see [Inner Classes](#inner-classes).
- The initializer of a field that is no constant runs when a program first reads such a field of the interface that declares it, or calls one of its `static` methods. Creating an instance of a class initializes an interface only if it has a method with a body that is not `static` (§12.4.1; see [Known Issues](KNOWN-ISSUES.md) for `private` ones).
- A class gets a bridge method for each interface method that its own or inherited method implements with another erased parameter or result type, and an interface for each one that a method declared in it overrides so. An interface of the class path with a `default` method that lacks such a bridge returns `NJS1001`.
- The JVM also finds superclass methods that the class does not inherit, and bridge methods of class files that were compiled against another version of their supertypes. It would run the wrong method or fail. A call through a class or interface of the source or the class path, a class that inherits such a method, or a bridge for which that is the case returns `NJS1001`; see [Known `javac` Bugs](JAVAC-BUGS.md). A call is checked for the class or interface through which it is made, not for the class of the object; see [Known Issues](KNOWN-ISSUES.md).

## `@Override`

```java
class Account {
    @Override
    public String toString() { return "account"; }
}
```

- `@Override`, `@Override()`, and `@java.lang.Override` can stand before, between, and after the keywords of a method. The method must override one of a supertype. In an interface, the `public` methods of `Object` count too, so the annotation is right on `hashCode()` and wrong on `clone()` (JLS 25 §9.6.4.4). A method that overrides nothing, a `static` method, and a repeated annotation (§9.7.5) return `NJS0001`. The class file does not contain the annotation.
- The name is resolved as that of a type, so a class `Override` of the source hides the one of `java.lang` and is refused as an annotation (`NJS0001`).
- Another annotation on a method returns `NJS1001`. Annotations on other declarations and on types, annotations with elements, and `@interface` return `NJP1001`. So does a statement that starts with an annotation. Method references and lambdas return `NJP0001`, also with an annotated type.

## Member Classes

```java
class Bank {
    private static int accounts;

    static class Account {
        private int balance = ++accounts * 10;
    }

    interface Rule {
        boolean allows(Account account);

        class Positive implements Rule {
            public boolean allows(Account account) {
                return account.balance > 0;
            }
        }
    }
}
```

- A class or an interface can contain classes and interfaces, to any depth. Members of an interface are `public` and `static`, and an interface is `static`, also without the words (JLS 25 §8.5.1, §9.5). A member class of a class has any access modifier. A class without `static` in a class is an inner class, as described in [Inner Classes](#inner-classes). Two member classes with one name, and one with the name of a class that encloses it, return `NJS0001` (§8.1), and so does a class `A$B` beside a member class `B` of `A`.
- The scope of a member class is the body of the class that declares or inherits it, with the bodies inside (§6.3). A simple name of a class, a field, or a method is searched from the innermost class outwards, and the first class that has a member with the name counts. For a method this holds whatever its parameters are (§15.12.1). A `private` member of a superclass is not inherited, so the search goes on.
- An instance field or method of an enclosing class returns `NJS0001` by its simple name in a `static` class, which has no enclosing instance.
- The body of a top-level class shares its `private` members, constructors, and member classes (§6.6.1).
- Code can use a `protected` member of another package that only an enclosing class permits (§6.6.2.1). The JVM knows no such permission, so the class file of the enclosing class gets a synthetic method for each operation on such a member, and the code calls it. Its name is `access-0`, `access-1` and so on, which no Java source can declare. If a supertype from a class file has a method with the name that is not synthetic, a `-` follows. For an instance member it is `private`, and for a `static` one it is `static`. A call of the latter initializes the enclosing class, which §12.4.1 does not permit, so the use of a `static` member returns `NJS1001` where that could be visible: if the class, or a supertype that is initialized with it but not with the class of the member, has a `static` initializer, a `static` field with an initializer that is not constant, or an `assert` statement, or if a supertype that is not initialized with the class of the member comes from the class path, because it can get an initializer later. The use is accepted if the code has an instance of the class, because its initialization has begun then. That does not count in the arguments of a constructor call, or if a class between is `Serializable`, because an object that is read from a stream can run its code before.
- Member classes are named as described in [Library Classes](#library-classes), and imported as described in [Packages and Imports](#packages-and-imports). The binary name, such as `Bank$Account`, names no class in the source.
- The class files have `InnerClasses`, `NestHost`, and `NestMembers` (JVMS 25 §4.7.6, §4.7.28, §4.7.29). An `assert` statement asks for the assertion status of the top-level class (§14.10). A class keeps it in a synthetic field `$assertionsDisabled`, or `$assertionsDisabled$1` and so on if it or a supertype declares a `boolean` field with that name. An interface keeps it in `$assertions-disabled`, a name that no Java source can declare.

## Inner Classes

```java
class Account {
    private long balance;

    class Entry {
        final long amount;

        Entry(long amount) {
            this.amount = amount;
            balance += amount;
        }

        Entry reverse() {
            return Account.this.new Entry(-amount);
        }
    }

    static class Fee extends Entry {
        Fee(Account account) {
            account.super(-5);
        }
    }

    Entry deposit(long amount) {
        return new Entry(amount);
    }
}
```

- An object of a member class without `static` in a class has an enclosing instance of that class (JLS 25 §8.1.3). `C.this` names the instance of the enclosing class `C` (§15.8.4), and a simple name of an instance field or method of `C` uses it. Without an instance, such as in a `static` method, both return `NJS0001`.
- `C.super.m(...)` and `C.super.f` select a member of the superclass of `C`, for the class itself or an enclosing class `C`, without the overriding methods and hiding fields of `C` and its subclasses (§15.11.2, §15.12.4.4). They need an instance of `C` like `C.this`, also for a `static` member, and an `abstract` method returns `NJS0001`. An enclosing class `C` gets a method `access-n` for the call, as described in [Member Classes](#member-classes).
- `e.new In(...)` gives the enclosing instance by the expression `e`, in whose type `In` is searched. `e` is evaluated and checked for `null` before the class is initialized and the arguments are evaluated (§15.9.4). `new In(...)` uses the instance of the innermost enclosing class of which `In` is a member, declared or inherited (§15.9.2). For a class from a class file, the object of `e.new In(...)` has the type arguments that the type of `e` gives the class around `In` (§4.5.2), and so have the parameter types and the `throws` clause of the constructor. If that class is raw in the type of `e`, they are erased (§4.8). An inner class with type parameters of its own needs type arguments if the type of `e` has some (§4.8, §15.9.1). §4.8 forbids the raw use only for a member of a parameterized type. A type variable (§4.3) and a class without type parameters below `Outer<String>` (§4.5) are none, so the class without type arguments is accepted as raw there, as by the reference compiler.
- A constructor of a class that extends an inner class passes the enclosing instance of the superclass with `e.super(...)`. Without `e` it is the instance of the innermost enclosing class around the current one of which the superclass is a member (§8.8.7.1).
- The arguments of a constructor call can use the enclosing instances, but not the one of the own class.
- The instance is the first parameter of each constructor in the class file, with the flag `mandated` in `MethodParameters`, or `synthetic` for a `private` class (§13.1, JVMS 25 §4.7.24). `javac` adds `final`; see [Known `javac` Bugs](JAVAC-BUGS.md). It counts for the limit of 255 parameter slots. A `final synthetic` field `this$n` holds it if a method, an initializer, or an inner class uses it in code that the class file has, or if the class is `Serializable`.
- `new`, `e.new`, class bodies, and `extends` work for inner classes of class files too. Their constructors begin with the enclosing instance (§13.1), and a call that could select one without it returns `NJS1001`. So does `extends` or a class body for an inner class that has type parameters, or that is inside a class with type parameters without a `static` class between them.

## Local Classes

```java
class Report {
    private int lines;

    Runnable printer(String title, int[] values) {
        final int limit = 10;
        class Printer implements Runnable {
            public void run() {
                lines++;
                System.out.println(title + values.length + limit);
            }
        }
        return new Printer();
    }
}
```

- A block or a `switch` group can declare classes and interfaces (JLS 25 §14.3), with the modifiers `abstract` and `final` for a class and `abstract` for an interface. Their bodies can contain everything that [member classes](#member-classes) can. A local interface is `static`.
- The name is in scope in the declaration itself and in the rest of the block or `switch` group (§6.3). A second local class with the name in its scope returns `NJS0001`, unless another class is between (§6.4). No qualified name denotes a local class.
- The class can use the variables around it that are `final` or effectively final and definitely assigned before the class (§8.1.3, §16). Any other use, an assignment, and a use in a `static` context of the class return `NJS0001`. An assignment that never runs counts too. A constant variable is constant in the class.
- The class file has a `final synthetic` field `val$x`, or `val$x$1` and so on if the name is taken, for each variable `x` that is used and not constant, and each constructor takes the values behind its own parameters, in the order of the declarations. They count for the limit of 255 parameter slots. The fields are set before the constructor of the superclass runs. A class that creates or extends a local class takes the variables of that class too, also a `static` class in another local class, whose code cannot name them.
- An object of a local class has an enclosing instance unless the code around the declaration is `static`. `new X(...)` and `super(...)` return `NJS0001` where that instance is missing, or in another `static` context than the declaration (§8.8.7.1, §15.9.2).
- `new X(...)` and `super(...)` return `NJS1001` in code that does not have the value of a variable that `X` needs, itself or for a class that it creates or extends: in the `static` members of a class inside the method of the variable, if §15.9.2 permits it there, and in the methods of an interface inside it. `static` code also returns `NJS1001` for `x.new In()` if the inner class `In` of a local class uses the variable, although `x` has the value (see [Known Issues](KNOWN-ISSUES.md)). So does a local class before a constructor call.
- The parameters of its constructors for the enclosing instance and the captured variables are `synthetic` in `MethodParameters` (§13.1). `javac` differs; see [Known `javac` Bugs](JAVAC-BUGS.md).
- The binary name is that of the class around, `$`, a number, and the name, such as `Report$1Printer` (§13.1). `EnclosingMethod` names the method or constructor (JVMS 25 §4.7.7).

## Anonymous Classes

```java
abstract class Shape {
    final String name;

    Shape(String name) {
        this.name = name;
    }

    abstract double area();

    static Shape square(double side) {
        return new Shape("square") {
            double area() {
                return side * side;
            }
        };
    }
}
```

- `new T(...) { ... }` declares a class without a name and creates its object (JLS 25 §15.9.5). `T` is a class that is not `final`, or an interface, which takes no arguments and gives the class `Object` as its superclass. The body can contain everything that the one of a [local class](#local-classes) can, also `static` members, but no constructor.
- The type of the expression is the class itself, so `new Object() { int x; }.x` is valid.
- The class uses the variables around it and has an enclosing instance by the rules of local classes. In the arguments and the qualifier of a constructor call, that instance is the enclosing one of the class of the constructor, if it has one (§8.8.7.1).
- The arguments select a constructor of `T` with the overload rules, and the anonymous constructor passes them on in parameters of the types of that constructor (§15.9.5.1). They are evaluated before the constructor runs, and the captured variables are set before that of the superclass.
- The checked exceptions of that constructor and of the instance initializers in the body belong to the anonymous constructor, so the code around the expression must handle them (§11.2.1). Those of static initializers do not, and a call that throws one needs no handler. A `throw` statement there needs a `try` statement around it that catches the exception or cannot throw it, or a method or constructor around it whose clause permits the exception, or an instance initializer of a named class whose constructors all permit it (§14.18; see [Known Issues](KNOWN-ISSUES.md#throw-in-a-static-initializer-of-an-anonymous-class)). If the exception leaves the initializer at run time, the first creation throws an `ExceptionInInitializerError` with the exception as its cause (§12.4.2; see [Known `javac` Bugs](JAVAC-BUGS.md)).
- The binary name is that of the class around, `$`, and a number, such as `Shape$1` (§13.1). `InnerClasses` has no name for the class, and `EnclosingMethod` names the method or constructor around it (JVMS 25 §4.7.6, §4.7.7).
- In `MethodParameters` (JVMS 25 §4.7.24) the parameter that gives the superclass its enclosing instance is `mandated` (§13.1): that for `e` in `e.new In(...) { ... }`, or the one for the enclosing instance if it is also that of the superclass. The other parameters for the enclosing instance and for captured variables are `synthetic`. `javac` differs; see [Known `javac` Bugs](JAVAC-BUGS.md).
- `e.new In(...) { ... }` declares a subclass of the inner class `In`, which is searched in the type of `e` (§15.9.1). The value of `e` is the enclosing instance for `In`, evaluated and checked like that of [`e.new In(...)`](#inner-classes), and apart from the enclosing instance of the anonymous class itself. The anonymous constructor takes it before the arguments, in a parameter of the class that declares `In` (§15.9.5.1).

## Packages and Imports

```java
package shop.orders;

import java.util.*;
import shop.stock.Item;

import static java.lang.Math.max;
import static java.time.Year.*;

public class Order {
    public final Date created = new Date(0L);
    Item item = new shop.stock.Item();

    static int year() {
        return max(MIN_VALUE, java.time.Year.MAX_VALUE);
    }
}
```

- A file has an optional `package` declaration, then `import T;`, `import p.*;`, `import static T.m;`, and `import static T.*;` declarations. It can have no class at all. `import module` returns `NJP1001`.
- A simple class name denotes, in this order, a local class in scope or a member class of a class around the code, whichever is nearer, as described in [Local Classes](#local-classes) and [Member Classes](#member-classes), a class of the file or one that it imports by name, a class of the package, and an accessible class that an import on demand gives, also the implicit one of `java.lang`. If the last give two different classes, the use of the name returns `NJS0001` (JLS 25 §6.4.1, §6.5.5.1).
- An import by name of a class that does not exist or is not accessible, of a second class with one simple name, or of another class than the one the file declares with this name returns `NJS0001`, also if it is not used. So does the import on demand of a package that does not exist (§7.5).
- An import by name of a static member gives the accessible static fields, methods, and member classes with this name, and returns `NJS0001` if there is none, also if it is not used. An import on demand gives all accessible static members of the class (§7.5.3, §7.5.4). Members of a superclass are included, and the first import in the file that gives a member determines the class that the class file names.
- An imported field is used like `T.f`: it can be assigned, is a constant expression if `T.f` is, and does not initialize `T` in that case. Local variables, also those around a local class, and fields of the class and of those that enclose it shadow it, and it obscures classes and packages in expressions. A field imported by name shadows those on demand; two different ones of the same kind return `NJS0001` where the name is used (§6.4.1, §6.4.2).
- A call by simple name selects among all imported methods with this name. One that is imported by name shadows those on demand with the same signature. A method of the class or of one that encloses it with this name, also one of `Object` such as `toString`, shadows all imported ones, whatever its parameters (§6.4.1, §15.12.1). See [Known `javac` Bugs](JAVAC-BUGS.md) for two calls that the reference compiler treats differently.
- A qualified class name such as `java.util.Date` is allowed wherever a class name is, and `a.b.C.K` is a constant expression if `C.K` is. A variable `a`, or a class `a` in scope, obscures the package `a` in expressions, and the class also in types (§6.4.2).
- A top-level class without `public` can be named in its package only. A value of such a type can be passed, assigned, compared, and printed elsewhere, but selecting one of its members, or `length` or `clone()` of an array of it, returns `NJS0001` (§6.6.1).
- The packages of the JDK are those that a module exports to every other one, in all modules except `jdk.incubator.vector`. A file cannot declare one of them (§7.4.3). A file in a package that such a module has but does not export to every other one, such as `jdk.internal.misc`, returns `NJS1001` (see [Known Issues](KNOWN-ISSUES.md#name-clashes-with-the-jdk-and-packages-without-classes)). A class and a package with the same full name return `NJS0001`, except in the unnamed package (§7.1; see [Known Issues](KNOWN-ISSUES.md) for clashes with the JDK).

## Library Classes

A library class is a class or interface with a class file, also a member class of another one: a public one in the image of the JDK 25 given to the command, or one on the class path. Those of `java.lang` are in scope without an import (JLS 25 §7.3). Library classes can be used wherever this document allows a source class as a type. An unknown type name returns `NJS0001`.

```java
StringBuilder text = new StringBuilder("max ");
text.append(Math.max(Integer.MAX_VALUE, 'c')).append('!');
System.out.println(text);
```

- `C.f`, `C.m(...)`, and `new C(...)` select the static members and constructors of a library class, and `e.f` and `e.m(...)` the members of an expression of such a class or of `String`. The class of the expression can be in another package, such as `java.io.PrintStream` for `System.out`. Members that a class inherits from its superclasses and interfaces are included (JLS 25 §8.2). `public` members are accessible, in the package of a class on the class path all but the `private` ones, and in a subclass the `protected` ones.
- `T.C` names the member class `C` that `T` declares or inherits, in types, in `new`, and before a static member, as in `Thread.State.NEW` or `java.util.Map.Entry`. A member that `T` declares hides the inherited ones, also if it is not accessible, and two different inherited ones return `NJS0001` (§6.5.5.2, §8.5). In an expression, a field with the same name comes first (§6.5.2). Inner classes of class files are described in [Inner Classes](#inner-classes).
- `import T.C;` gives a member class, and `import T.*;` all accessible ones of `T`, also those that are inherited or not static. Every class name in an import must be canonical, so `import T.C;` needs a `C` that `T` declares itself; only the member name of a static import can be inherited (§6.7, §7.5).
- An interface has the members that it declares or inherits, and the `public` methods of `Object` (JLS 25 §9.2). A static method of an interface can be called only through the name of the interface that declares it: calls through a subinterface, a class, or an expression return `NJS0001` (§9.4.1, §15.12.3).
- Overload selection is that described above, with the supertypes in the class files. So `String.format("%d", 5)` and `System.out.printf("a")` are calls by variable arity invocation. Generic methods that could be the target too can make a call unsupported, as for `List.of(1)`; the refusals are listed below.
- The access methods of `VarHandle`, such as `v.set(a, 0, 5)`, are signature polymorphic: they take any number of arguments, and the descriptor of the call has their types (JLS 25 §15.12.3). `null` has the type `Void`, and a reference `?:` the type `Object`, or `Object[]` if it is the only argument and converts to it. It boxes primitive operands, and casts one that only a lower bound makes an `Object[]`. If a lower bound leaves open whether it converts to `Object[]`, the call returns `NJS1001` (see [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture)). If the method declares the result `Object`, a call that is a statement, or stands in the initializer or update of a `for`, has no result, and the operand of a cast has the type of the cast, so `(int) v.get(a, 0)` is an `int` without a conversion. A call with more than 255 parameter slots returns `NJC0001`. `MethodHandle.invoke` and `invokeExact` are called in the same way, and can throw `Throwable`.
- `C.K` is a constant expression if `K` is a constant `static` field: it folds, and can be a `case` label (JLS 25 §15.29). `e.K` evaluates `e` and is not a constant expression.
- A class file that refers to a nested class, as for `Thread.currentThread().getState().name()`, lists it and its enclosing nested classes in `InnerClasses` (JVMS 25 §4.7.6).
- A class with type parameters, such as `List`, is written without type arguments, which gives a raw type. Its instance methods, fields, and constructors have the erasures of their declared types and no type parameters, so `list.add("x")`, `(String) map.get(key)`, and `new ArrayList(list)` work. A supertype is raw too if each direct subtype of it on the way names it without type arguments or is raw itself. A class without type parameters keeps the type arguments that it writes for its supertypes, so inherited members have known types. With `class Mid extends Base<String>` in a class file, and `T get()`, `void set(T t)`, and `void all(T... t)` in `Base<T>`, `mid.get().length()` and `mid.set("x")` work, and `mid.all("x")` creates a `String[]` (§15.12.4.2). This also applies in source classes below `Mid` (JLS 25 §4.5.2). If the type arguments give two methods that are `abstract` or `default` override-equivalent signatures, but their erased parameters differ, a call is ambiguous (`NJS0001`, §15.12.2.5). The value is cast where its use needs the class, as in the reference compiler: `Object o = mid.get()` has no cast. Static members keep their declared types (JLS 25 §4.8).
- The result of a method and the type of a field that have type arguments in a class file, such as `System.getenv()`, keep them unless the member has erased types, so `System.getenv().get("PATH").length()` works. `+=` and `++` work on a field whose type is a type parameter with a known type argument, and an assignment and a `?:` whose operands have one type keep the type arguments, a `?:` only if they neither have `? super` nor are or mention a type variable of a capture, or one is `null`. For other operands of a `?:` over a class with type parameters, the type is raw if both operands other than `null` have the class as a raw type, and otherwise its type arguments are not known. If several methods fit best, their signatures must be equal, or one the erasure of the other, as `put(T)` and `put(Object)` for a value with `? super Object` (§8.4.2). Otherwise the call is ambiguous (`NJS0001`). If exactly one of them is neither `abstract` nor `default`, the call selects it (§15.12.2.5). Otherwise only a method counts whose signature is equal to that of each other one or its erasure. If none has a result that can take the place of the others, the call is ambiguous, too. The call has the result that is a subtype of all others, such as `List<String>` beside the raw `List`. Type arguments count for this, so `List<String>` is the result beside `List<?>` and `Collection<String>`, and so do lower bounds: `ArrayList w()` and `List<String> w()` in the superinterfaces of `R<T extends ArrayList<?>>` give `List<String>` for an `R<? super List<String>>`. If several results are subtypes of each other, the one whose class tells it is chosen. If it is not certain that one is a subtype of all others, the call has the type of the only result that can be one, or that can take their place by an unchecked conversion of its own (§8.4.5), such as the raw `ArrayList` beside `List<String>`. A class without type parameters that extends the raw `ArrayList` has none, so the call is ambiguous. An open answer accepts the call (see [Known Issues](KNOWN-ISSUES.md#rare-supertypes)). If several different ones can, the type arguments of the result are not known. The call returns `NJS1001` if these have different classes, if it is not known whether a lower bound decides, or if the erasure of a type variable of a capture could take its place. Two different type variables of which neither is a subtype of the other make the call ambiguous. An assignment to a library field or an array element compares the type arguments (§5.2): a `List<Integer>` for a field of the type `List<String>` returns `NJS0001`, and a raw `List` is accepted (§5.1.9). If it is not certain that they differ, it is accepted (see [Known Issues](KNOWN-ISSUES.md#conversions-and-comparisons-between-parameterizations-not-refused)). The type arguments are lost when a value is assigned to a variable of the source, so `Map m = System.getenv(); m.get("PATH");` is accepted.
- A member of a value with wildcards has the type variables of the capture in its type (§5.1.10). For a field `ints` of the type `Box<? extends Integer>`, `ints.get()` has the class and members of the bound `Integer`, so `int i = ints.get();` works, and `ints.list()` is an argument for a `List<? extends Number>`, but not for a `List<Integer>`. The bounds of the type parameter count, too: `get()` for a `Num<?>` with `class Num<T extends Number>` is a `Number`, and several bounds of which none is a subtype of another one give an [intersection type](#least-upper-bounds), whose members have the type arguments of the bounds: `n.get().compareTo(5)` works for a `Num<? extends Comparable<Integer>>`. Two bounds of one type variable that are classes or arrays return `NJS0001` if neither is a subtype of the other without its type arguments (§4.9). A bound such as `Comparable<T>`, which names the type variable itself, adds nothing to the class `Integer`: `get()` for a `Rec<? extends Integer>` with `class Rec<T extends Comparable<T>>` is an `Integer`. If the bounds are interfaces, a method that they inherit with different type arguments is a candidate once for each (§9.4.1, §15.12.2.5): for a `Rec<? extends Own>` with `interface Own extends Cmp<Own>` and `class Rec<T extends Cmp<T>>`, `of(null)` for a method `List<T> of(T)` of `Cmp` gives a list of the type variable, `of(own)` a `List<Own>`, and `peers()` for `List<T> peers()` is ambiguous. If the bound is an array, as in `get()` for a `Box<? extends int[]>`, the value has `length` and `clone()`, which gives an `int[]` (§10.7), it can be iterated over and converts as an `int[]` does. An index returns `NJS0001`, because the type variable is no array type (§15.10.3): `int[] a = arrays.get();` gives it one. An array of the type variable, as from `T[] array()`, has the type variable as the type of its elements (§15.10.3), so `ints.array()[0].intValue()` and `String.class.getInterfaces()[0].getEnumConstants()` work. Such a value is not one of the wrapper class: `Object o = c ? ints.get() : 2.5` keeps the object, and `strs.get() + 1` and a `switch` over the value return `NJS1001`. So do `(c ? ints.get() : 1).toString()`, an argument with such a value, or an array of the type variable, for a signature polymorphic method, a call with an unchecked conversion whose result is such a value or array, and a member that is `private` in the bound.
- A parameter with the type `T`, or an array of it, has the type variable in a value with wildcards (§4.5.2). It accepts `null`, and for `? super L` the subtypes of `L`: `add(5)` works on a `List<? super Integer>`, and returns `NJS0001` on a `List<? extends Number>` and a `List<?>`. The bound of the type parameter can mention the parameter itself: `put("x")` works on a `Sorted<? super String>` with `class Sorted<T extends Comparable<T>>`. A lower bound can be outside the bound of the type parameter: `set("x")` compiles on a `Num<? super String>` with `class Num<T extends Number>` and throws a `ClassCastException` (§5.3). Such a value is not cast for a `public` method that `Object` declares, a `static` member, or a string concatenation, and an array of such values not to the class of its type for `length`, an access to an element, or an enhanced `for`, unlike in the reference compiler (§5.1.11, §10.7, §13.1, §15.11.1). An argument can also be unboxed after such a conversion: `m("x")` selects `m(int)` on an `Of<? super String>` with `class Of<T extends Integer>`, and the value is cast to `Integer` first. In a call with such a value, `String` is a subtype of `Number` also for a parameter whose type is no type variable, with a few [exceptions](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture): `over("x")` selects `over(Number)` beside `over(Object)`, and `over(1)` on a `Num<? super Object>` is ambiguous and returns `NJS0001` (§4.10.2, §15.12.2.5). The value is cast to the type that the parameter has in the declaration (§5.3, §15.12.4.5). As an element of the array for `T...` or `Number...` it has no cast and causes an `ArrayStoreException` (§10.5, §15.12.4.2). The overload rules compare the type variable by its bounds (§4.10.2). A call with variable arity creates an array of the erased type variable, such as a `Number[]` for `T...` and `Num<?>` with `class Num<T extends Number>` (§15.12.4.2). That is the erasure of its leftmost bound (§4.6), with [one exception](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture).
- An assignment to a field with the type `T`, or an array of it, of a value with wildcards takes the same values as such a parameter (§5.2, §15.26.1), and so does one to an element of an array of the type variable: `box.v = 5` and `box.array()[0] = 5` work for a `Box<? super Integer>`, and return `NJS0001` for a `Box<? extends Number>`. A value that only a lower bound outside the bound permits throws a `ClassCastException` if it is no instance of the erased type that the field has in its declaration, and an `ArrayStoreException` if it does not fit the array. `box.v += "a"` casts the result to the type variable (§15.26.2), so it works if `String` can be cast to the upper bounds, as for a `Box<? extends CharSequence>`, or is a subtype of the lower bound, and returns `NJS0001` for a `Box<? extends Runnable>` and a `Box<? extends Comparable<Integer>>`. The assignment has the type variable as its type. A value that only such a lower bound makes a subtype of the type of any other variable, or of the result of a method, is cast to that type in an assignment, a `return` and an enhanced `for`: `Number n = num` throws a `ClassCastException` for a `Num<? super Object>` with `class Num<T extends Number>`. As an argument, such a value, or one of a cast that only a path permits, is cast to the erased type that the parameter has in the declaration of the method (§15.12.4.5), and for a field whose type is no type variable of a capture to the erased type of the field for the object: with `class Keep<T> { T kept; void put(T value) }`, `keep.put((Number) num)` on a `Keep<Number>` stores each object, and `keep.kept = (Number) num` only a `Number`. A value for an array element is not cast: storing it throws an `ArrayStoreException` if it does not fit the array, also in an array initializer (§10.5, §15.26.1), and the value of the assignment is cast where its use needs the class. A path can lead to a wrapper class, too, whose value is then unboxed (§5.2, §5.5). A cast to a type that only such a lower bound makes a supertype checks nothing, because it is a widening conversion (§5.1.5): `Object o = (Number) num` throws no exception, and `num instanceof Number` is true for each object (§15.20.2). `Number n = (Number) num` throws one, because the virtual machine needs the class there. `num == n` compares the references, and `+=` adds a `String` to a field of the type `Number`, if the lower bound of its object permits it, and to an array element if the lower bound of a wildcard in its type does (§15.26.2). If the upper bound is a wrapper class, `++`, `--`, and the compound operators work where the boxed result is a subtype of the type variable, as for a `Num<? super Integer>` with `class Num<T extends Integer>`, and return `NJS0001` for a `Box<? extends Integer>`. Assignments with [some bounds](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture) return `NJS1001`.
- A library class and `String` convert to their superclasses and interfaces, and arrays convert accordingly. A cast and `instanceof` that narrow compare the type arguments of the supertypes that both types have: from a `Comparable<String>` to `Integer` they return `NJS0001`, and from a `Comparable<?>` or a `Comparable<? super Number>` they are valid (§4.5.1, §5.1.6.1). The cast in `+=` with a `String` follows the same rule (§15.26.2). If the specification permits two answers, they return `NJS1001` (see [Known Issues](KNOWN-ISSUES.md#conversions-and-comparisons-between-parameterizations-not-refused)). `==` and `!=` accept two reference types if a cast converts one to the other, so a `List<String>` is comparable with a `Collection<String>`, and with a `Set<Integer>` they return `NJS0001`. They return `NJS1001` in two cases, unless one type is certainly a subtype of the other. In the first, the specification permits two answers. In the second, a type argument is not known, as those of a `?:` over two parameterizations, or a value can have a raw type, as a `?:` with a raw operand, and the class of one operand is a subclass of that of the other or equal to it. The second case does not apply if the wider class has no type parameters, or if an operand has an intersection type. Nor does it apply to a type argument that is not known if the other one is a wildcard or type variable with only `Object` as its upper bound. Outside an [assignment or argument](#boxing-and-unboxing), a reference `?:` has the [least upper bound](#least-upper-bounds) of its operands as its type.
- A parameter can have type arguments, also through those of the value, as in `map.put("a", list)` for a `Map<String, List<Integer>>`. They decide which methods a call can select (§4.5.1, §15.12.2): a `List<Integer>` is no argument for a `List<String>` or a `Collection<? extends CharSequence>` (`NJS0001`), and `m(List<String>)` is more specific than `m(Collection<?>)`. A raw type converts to each parameterization (§5.1.9), and the call then has the erased type and throws the erasures of its thrown types, so `take(new ArrayList()).get(0)` is an `Object` for `List<String> take(List<String> l)` (§15.12.2.6). In the same way, a `List<Integer>[]` converts to `List<String>[]`, because it is a `List[]` (§4.10.3). The reference compiler refuses this, as the entry on arrays in [Known `javac` Bugs](JAVAC-BUGS.md) says. The conversion needs a class with type parameters of its own, so an `Outer<Integer>.In[]` does not convert to `Outer<String>.In[]`, but the raw `Outer.In` and `Outer.In[]` [do](KNOWN-ISSUES.md#conversions-of-raw-types-that-jls-25-leaves-out). With `class Mid<T> extends ArrayList`, a `Mid<Integer>` converts neither to `List<String>` nor to `List<?>` (§5.2, §5.3), and a class that extends `Mid<Integer>` only if another way leads to the raw `List`. The raw `Mid` and `class Raws extends ArrayList` do. The reference compiler accepts each of them, as the entry on raw supertypes there says.
- The checked exceptions that a library method or constructor declares follow the rules of [Exceptions](#exceptions). One that is a type parameter of its class has the type that the type arguments of the value or of a supertype give, and its bound in a raw type: `a.m()` with `void m() throws X` in `A<X extends Exception>` throws `IOException` for a field of the type `A<IOException>`, and `Exception` for the raw type (§8.2). If a class inherits several methods with one signature, a call throws the types that each `throws` clause permits, also through the lower bound of a wildcard (§4.10.2, §15.12.2.5). An assignment to a `final` field and `new` with an abstract class or an interface, but without a body, return `NJS0001`.

The class path is a list of directories and JAR files, in which the class `p.C` is `p/C.class`:

- The first entry that has the file counts. A class of the source files wins over all of them. The packages of the JDK have no classes on the class path, as for the class loader of an application; this includes those that no module exports.
- A class of the package of a file is in scope without an import and hides those imported on demand, such as those of `java.lang` (JLS 25 §6.4.1). A package exists if it has a class file for a class.
- A member with package access is inherited only within the package: `p.C` does not have that of `p.A` if a class of another package is between them (§8.2). A value of an inaccessible class can be used like one of a source class.
- A source package with the name of a class on the class path, and a source class in a named package with the name of a package there, return `NJS0001` (§7.1).
- Class files have the versions 45.3 to 69.0 without preview features; the reference compiler accepts version 70 with a warning. The supertypes of a class are read where they matter, such as for a call. A file that cannot be read, declares another class, or names a missing supertype ends the compilation with the reason.
- A JAR file is a ZIP archive with stored or deflated entries, also with 64-bit fields or other data before it, whatever its name. Of entries with equal names the last one counts. Entries of more than 64 MiB and those with a wrong checksum are refused when they are read; the reference compiler does not check the latter.
- The entries that the `Class-Path` attribute of a manifest names come right after its JAR file: paths and `file:` URLs of JAR files, and of directories if they end in `/`, `.`, or `..`. They are relative to the file, or to the target if the class path has a link. Other URLs and missing files are ignored. In a JAR file with `Multi-Release: true`, the class of the highest version from 8 to 25 counts.
- A JAR file with a malformed directory or manifest, an encrypted entry, another compression method, or other data after it ends the compilation when a name is first looked up, also if no class of it is used. A file that is no ZIP archive is ignored, unless its name ends in `.jar` or `.zip`.
- Source files are not searched on the class path, unlike by the reference compiler. A source class can stand between two class files of a hierarchy.

These valid programs return `NJS1001`:

- a call for which an accessible candidate has type parameters; a parameter of a class that is inaccessible in the JDK; a parameter with a type argument other than `?` if the value can have a raw type, also `?` if the argument is a `Mid<Integer>` with `class Mid<T> extends ArrayList`, a subclass of it or a value with this bound; or a parameter whose type is a type variable, or an array of one, unless the type arguments of the value or of a supertype give it a type that is within its bound, or a type variable of a capture whose bounds are [known](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture). The same holds if the types leave open whether an argument converts, as for `(c ? raws : integers)[0]` with a `List[]` and a `List<Integer>[]` and the parameter type `List<String>`. This does not apply to instance members and constructors that have erased types because their class is raw, as described above. A call is also refused if a path through the lower bound of a wildcard could change the selection before some unchecked conversions, if a comparison of a lower bound with its declared bound is open, if a path needs its own answer again with the type variables of new captures or more than twice (see [Known Issues](KNOWN-ISSUES.md#calls-whose-type-arguments-are-not-compared-to-the-end)), or if a type that is not known completely could hide such a lower bound (see [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture)). The type of a type variable of an enclosing class is not known in the [bound of a capture](KNOWN-ISSUES.md#bounds-of-captures-that-name-a-type-parameter-of-a-class-around-their-own) of a type parameter of an inner class. Nor is the type of a name known that no declaration in scope of the signature has. It is also not known in a supertype that is reached in different ways, unless several interfaces as the bounds of a type variable lead to it. So `List.of(1)` is refused. A candidate with parameters that are not known does not matter if its erased parameters show that it is not applicable (§15.12.2), in a call of a method that is not on a value, such as `Arrays.copyOf(ints, ints.length * 2)`. Each argument must have a primitive type or be an array with primitive elements, and must be a literal, a variable, a field of `this`, of `super`, of a class or of a variable with a simple name, the `length` of an array, an element of an array with primitive elements, a new array, a cast, a comparison, a logical operation, a `?:` with a primitive type, or another operation on these. With a call as an argument, as in `Arrays.copyOf(text.getBytes(), 4)`, the call is refused; a variable or a cast for the argument helps;
- a field, a method or an inner class of a value whose type is a type variable of a capture or an intersection type, and such a value as a resource, if a lower bound that is outside the bound of its type parameter, or not known, can make the value a subtype of another class or array type, or of the same class with other type arguments, also if it belongs to another value inside the same expression, except a call without arguments of a `public` method of `Object`, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture);
- a use that a lower bound of another value inside its own expression could change, if it is outside the bound of its type parameter, or that bound is raw, a class that leads to a raw type without type arguments on the way, or a type with a wildcard, such as `plain(num.toString())` beside `plain(Number)` and `plain(Object)` for a `Num<? super String>` with `class Num<T extends Number>`, as described with its exceptions in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture);
- a call on a value whose type variable has several bounds, if a bound that is a supertype of another one can give the value a method with other types, as `of(null)` for a `Rec<? extends Own>` with a class `Own` that implements `Cmp<Own>`, `class Rec<T extends Cmp<T>>` and a method `List<T> of(T)` in `Cmp<T>`, if one of several different bounds is another type variable, or if the code cannot access one that stays, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture). A call that can only select a `public` method of `Object` is accepted;
- a member whose result or field type is a type variable, or an array of one, whose type is not known. That is so for a wildcard whose bounds do not agree, such as `get()` for a `Self<? extends Near<?>>` with `class Self<T extends Far<T>>`, where `Near<T>` and `Far<T>` extend one interface, or if the value can have a raw type, as in `(c ? map : System.getenv()).get("PATH")` with a raw `map`, or as the result of a call to which such a value is passed for a parameter with type arguments. So is one whose type is known, but is a class that the code cannot access, unless it is a call used as a statement;
- a call on a value whose type variable has a class as a bound, if it is not known whether the value inherits an `abstract` or `default` method of that class beside a concrete one, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture);
- a value with several bounds that is assigned or passed as an interface that the code cannot access, as described in [Known Issues](KNOWN-ISSUES.md#members-with-a-class-that-the-code-cannot-access-or-a-protected-class-of-the-jdk);
- a call that throws a type parameter whose type is [not known](KNOWN-ISSUES.md#throws-with-a-type-parameter-read-as-its-bound), without a handler for its bound;
- the name of an inner class of a generic class `Outer<T>` through a class that extends `Outer` with type arguments, because it stands for a type with type arguments (JLS 25 §4.8): `Sub.In` with `class Sub extends Outer<String>` in a class file, `In` in a subclass of `Sub`, and `Sub.In.make()`. The raw types `Outer.In`, and `Raw.In` with `class Raw extends Outer`, are supported, and so is `Sub.Gen` for an inner class with type parameters of its own, which is raw without type arguments;
- a call or an override of `m`, or a class that inherits it, where it is not known which methods named `m` a class inherits, for example because a `Signature` omits parameters, the class file of an enclosing class is missing, or a class file inherits an interface both as a raw type and with type arguments; the diagnostic names the kind of cause (see [Known Issues](KNOWN-ISSUES.md));
- preview classes and members, a library member class whose binary name a source class has, such as `A$S`, and a class file with the binary name of a source member or local class. A class file of which a declaration has the binary name of a local or anonymous source class, or of one inside it, is an error of the class path;
- `extends` and `implements` with a type that has type parameters or with a sealed one that permits the class;
- a method that overrides or implements one with a parameterized result type, if the comparison of the two has no answer, as for the raw `Rows` and `L<String[]>` with `class Rows<T> implements L<T[]>`, or for a raw result whose class has a bounded type parameter; the other cases are in [Known Issues](KNOWN-ISSUES.md#rare-supertypes);
- the uses of a [least upper bound](#least-upper-bounds) that are listed there; `==` and `!=` if the type arguments leave the answer open, as described [above](#library-classes); and `switch` over a library type other than `Byte`, `Short`, `Character`, and `Integer`.

## Least Upper Bounds

A `?:` outside an [assignment or argument](#boxing-and-unboxing) and the parameter of a `catch` clause with several alternatives have the least upper bound of their operands or alternatives as their type (JLS 25 §4.10.4).

- If all types convert to one of them, that is the bound. The bound of other arrays of references is an array of the bound of their components. Otherwise it consists of the most specific class and interfaces that all types share. If that is more than one, it is an intersection type (§4.9), such as `Serializable & Comparable`.
- An intersection converts to each of its parts and to their supertypes. A cast, `instanceof`, or `==` accepts it if it accepts each part; a type argument of a part that is not known refuses none of them. It can be thrown, concatenated, and used in `synchronized`. An element of an array of it accepts the values that convert to every part, so `(c ? new Integer[1] : new String[1])[0] = 5` compiles.
- The members of an intersection are those of an empty class of the package of the code that extends its class and implements its interfaces, each with its type arguments if they are known, or of an empty interface if the class is `Object` (§4.9). A member that only an inaccessible one of these types has cannot be used, and another one with its name can return `NJS1001`, as described in [Known Issues](KNOWN-ISSUES.md#member-calls-refused-on-intersection-types).
- A reference in the class file names the class of the intersection or the first interface, in the order of the binary names, that has the member and is accessible. It names `Object` for a method that `Object` declares and, if the types share no other class, for each method with the name and descriptor of a `public` method of `Object`. If the bounds of a type variable are only interfaces or `Object`, and the leftmost one is accessible, a call names the leftmost bound that has the method, as `Right` with `T extends Right & SubRight` for a method that `SubRight` inherits from `Right`. `clone()` of a `T[]` names an array of the leftmost bound (§4.6) if that is accessible, or `Object[]` if it is an interface beside a class. For the `public` methods of `Object`, a call names `Object` if not only the leftmost bound gives a value its type, as in `T extends Object & Runnable`.
- `NJS1001` is returned for a bound that is none of the operands and whose class, or only interface, is one of the JDK that is not accessible, as for `StringBuilder` and `StringBuffer`.
- `NJS1001` is also returned if the bound is an interface that the code cannot access, or an array of one, and an operand with several bounds does not have it by its class file, as described in [Known Issues](KNOWN-ISSUES.md#members-with-a-class-that-the-code-cannot-access-or-a-protected-class-of-the-jdk).
- `NJS1001` is also returned if a lower bound of a wildcard outside the bound of its type parameter could change the bound, unless an operand is `null` or both have one type without wildcards, as described in [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture).
- `NJS1001` is also returned for these uses of an intersection:
  - a member whose type names a type parameter of a class or interface of the intersection, if the type argument there is not known. That is so for operands of different types, as two values with type variables of captures are, unless the class or interface is raw in all of them. A class without type parameters, such as one that extends `ArrayList<String>`, gives the members that it inherits known types. The type arguments are known for a value whose type is a type variable with [several bounds](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture), apart from the cases listed there;
  - its member classes, as in `(c ? a : b).new In()`, and its use as the enclosing instance of a superclass;
  - `switch`;
  - an argument of a signature polymorphic method, except for the bound of two arrays.

## Arrays

Arrays of every primitive type, `Object`, `String`, source classes, and library classes are supported with 1 to 255 dimensions as fields, parameters, return types, and locals.

- Brackets may follow the type, the declared name, or both (`int[] a[]`), and a method's parameter list (`int f()[]`). In a declaration with several declarators, brackets after a name apply only to that name.
- Array creation supports `new T[n]`, `new T[m][n]`, partial `new T[m][]`, and `new T[]{...}`. Dimension expressions undergo unary promotion to `int` and evaluate left to right before allocation; `long`, `float`, `double`, `boolean`, and reference dimensions return `NJS0001`, except for the wrapper classes that [unbox](#boxing-and-unboxing) to an accepted type.
- Array initializers `{...}` are supported in field and local declarations (including `for` headers) and in `new T[]{...}`, nested to the declared depth and with an optional trailing comma. Each element converts as in an assignment, including constant narrowing into `byte[]`, `short[]`, and `char[]`.
- `a[i]` is supported as a value and as the target of `=`, compound assignment, and prefix or postfix `++`/`--`. The array and index are evaluated once. The index follows the same type rule as a dimension expression. Plain assignment evaluates the right-hand side before the null and bounds checks (JLS 25 §15.26.1); compound assignment reads the element first (§15.26.2).
- `.length` is an `int` that is neither assignable (`NJS0001`) nor a constant expression. `.clone()` returns the receiver's own array type.
- Arrays convert to `Object`, `Cloneable`, and `java.io.Serializable`, and covariantly to other array types (`String[]` to `Object[]`, `int[][]` to `Object[]`). Storing an incompatible element throws `ArrayStoreException` at runtime. `==` and `!=` compare array references when a cast could relate the operand types (JLS 25 §15.21.3); for arrays of library classes, the narrower rule in [Library Classes](#library-classes) applies.
- Outside an [assignment or argument](#boxing-and-unboxing), a reference `?:` whose arms have unrelated array types takes their [least upper bound](#least-upper-bounds): `int[]` and `long[]` give `Cloneable & Serializable`, and `int[][]` and `long[][]` give an array of it. `String` and an array give `Serializable`, and `int[][]` and `String[]` give an array of it, whose elements accept `+=` with a `String` operand. A constant condition that selects `null`, as in `(true ? null : a).length`, keeps the array type and throws `NullPointerException` at runtime.
- An array type above 255 dimensions returns `NJC0001`, including in unreachable code.

## Local Declarations, Scoping, `final`, Definite Assignment, and Reachability

All eight primitive types (`boolean`, `byte`, `short`, `char`, `int`, `long`, `float`, and `double`) plus `Object`, `String`, source classes, library classes, and arrays are supported as locals. `long` and `double` occupy two local slots and two operand-stack words; all other primitives and references occupy one. Wide local loads and stores (including `wide aload`/`astore`) use the JVM `wide` prefix above one-byte slot indices.

- Declarations support single and multiple declarators (`[final] type name [= initializer], ...;`, with the bracket and array-initializer forms described in [Arrays](#arrays)) inside method and constructor bodies, initializer blocks, standalone `{ ... }` blocks, braced control-flow bodies, basic `for` headers (`for ([final] type name ...; ...; ...)`), and `switch` groups (one shared lexical scope across all groups of a block). Unbraced declarations directly in `if`, `else`, `while`, `for`, `do`, or labeled statement bodies, or after `->`, are syntax errors (`NJP0001`, JLS 25 §14.7, §14.9, §14.11.1, §14.12–§14.14). Locals, parameters, and fields named `Object` or `String` live in the expression-name namespace and do not shadow the type names `Object` or `String` (JLS 25 §6.5).
- Lexical blocks, `for` headers, and `switch` blocks enforce enclosing-scope no-shadowing among locals/parameters (JLS 25 §6.4), allow shadowing fields, and reclaim physical local slots across sibling scopes while retaining `max_locals` as the high-water mark.
- `final` locals support initialized `final` locals, blank `final` locals with full JLS 25 Chapter 16 definite-unassignment (DU) checking across branches, loops (§16.2.10–§16.2.12, rejecting reassignment across iterations and clearing post-loop DU on dead-branch loop assignments), `switch` fallthrough and rules (§16.2.9), labeled statements, short-circuit operators, conditional expressions, dead arms, and non-constant `(boolean)` casts, and JLS 25 §4.12.4 compile-time constant variables (only initialized primitive or `String` `final` locals and acyclic `final` fields whose initializer is a JLS 25 §15.29 constant expression fold as constant variables; `final` `Object` and array locals are never constant variables).
- `var` and unnamed locals (`_`) return `NJP1001`, and local `enum` and `record` declarations are not supported.
- Variable reads and assignments enforce full JLS 25 Chapter 16 definite assignment (DA) and definite unassignment (DU) across blocks, `if`/`else` joins, loops, labeled statements, `break`/`continue`, `return`, `switch` groups and rules, assignments, updates, constant or short-circuit conditions, and conditional expressions: non-constant `(boolean)` casts collapse when-true/when-false DA/DU per JLS 25 §16.1.7, while constant boolean casts fold per JLS 25 §15.29. Reads and declarations in unreachable arms or dead `&&`/`||`/`?:` operands remain subject to name resolution, type checking, and JLS 25 Chapter 16 rules.
- Reachability follows JLS 25 §14.22: `while (false)`, `for (; false; )`, non-`void` methods that can complete normally without returning, initializer blocks that cannot complete normally, and statements after `return`, `while (true)`, `for (;;)`, or `do ... while (true)` when no reachable `break` exits the loop (as well as after `break`, `continue`, exhaustive non-completing `switch`, or both-arms-diverging `if`/`else`) return `NJS0001`. JLS reachability is tracked separately from bytecode emission, preserving the JLS 25 §14.22 `if (false)` exemption and validating unreachable `for` `update` and `do` `cond` clauses under vacuous DA/DU while omitting unreachable bytecode.
- Identifiers have the characters that `Character.isJavaIdentifierStart` and `isJavaIdentifierPart` accept in Unicode 16.0, also those above U+FFFF (JLS 25 §3.8), excluding Java reserved keywords, `null`, and standalone `_` (`NJP0001`). The ignorable characters up to U+FFFF, such as U+200B, do not count: `a\u200Bb` is the name `ab`. A reserved word or contextual keyword with such a character is an ordinary identifier (§3.9), so `v\u200Bar` can name a class. Nothing else is normalized. A public class needs a file with this name, without the ignorable characters. Type and class names also reject contextual restricted type identifiers (`var`, `record`, `sealed`, `permits`, `yield`) with `NJP0001`, and a method `yield` can be called only with a qualifier (`NJP0001`, JLS 25 §3.8).

## Statements

Supported statements in method and constructor bodies, initializer blocks, nested blocks, control-flow bodies, `switch` groups, and the blocks of `switch` rules:

- Empty statements (`;`) and lexical blocks (`{ ... }`).
- Local declarations of every type described above (optionally `final`, single or multiple declarators, inside blocks, `for` headers, and `switch` groups).
- Declarations of [local classes](#local-classes) and interfaces.
- Statement expressions (JLS 25 §14.8): method invocations (both `void` and discarded non-`void` calls emitting `POP`/`POP2`), object creation, plain assignment (`target = expr;`), compound assignment (`+=` including `String += <non-void>` and `<String>` added to a supertype of `String`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`, `>>>=`), prefix or postfix `++`/`--` (including array-element targets and parenthesized variable or field targets per JLS 25 §15.8.5), and array `.clone()` calls. Non-statement expressions (such as `(x = 1);`, `(x++);`, `(System.out.println(1));`, field reads, and `c ? 1 : 2;`) are rejected with `NJS0001` (including in `for` `init` and `update` clauses).
- `return;` (in `void` methods and constructors) and `return expr;` (in value-returning methods, supporting JLS 25 §5.2 primitive widening, implicit constant narrowing, and reference widening).
- `if`, `else if`, and `else`, nested or unnested, with braced blocks or a single supported non-declaration statement.
- Loops: `while (cond) stmt`, `do stmt while (cond);`, and C-style basic `for ([init]; [cond]; [update]) stmt` (multi-declarator or comma-separated statement expressions in `init`, optional boolean `cond`, comma-separated statement expressions in `update`).
- Enhanced `for ([final] type name : array) stmt` over arrays (JLS 25 §14.14.2). The array expression is evaluated once, outside the scope of the variable. Each element converts to the type of the variable as in an assignment, with boxing, unboxing, and widening. The variable is effectively final if the body does not assign it. For definite assignment, the body can run any number of times. A type that is no array, and no type variable with one as its bound, returns `NJS0001`, an `Iterable`, also an array that a [lower bound](#library-classes) can make one, returns `NJS1001`, and `var`, `_`, and type arguments in the header return `NJP1001`.
- Labeled statements (`label: stmt` in a label namespace separate from variables and methods, JLS 25 §14.7) and unlabeled or labeled `break` and `continue` (JLS 25 §14.15, §14.16).
- `switch (expr)` over `byte`, `short`, `char`, `int`, their [wrapper classes](#boxing-and-unboxing), and `String` with `default` and `case` labels of one or more constants, as in `case 1, 2` (JLS 25 §14.11). The labels of a block have either `:` before statements, with fallthrough and one lexical scope for the block, or `->` before one statement expression, block, or `throw` statement, which never runs into the next rule. Both have JLS 25 §15.29 constant-expression case validation (target-type range and duplicate checks for integral switches; exact UTF-16 code-unit duplicate checks for `String` switches). Integral switches lower to `TABLESWITCH` or `LOOKUPSWITCH`; non-empty `String` switches throw `NullPointerException` on a `null` selector and dispatch directly through `String.hashCode()` (`TABLESWITCH` or `LOOKUPSWITCH`) and `String.equals(Object)` chains; empty and `default`-only `String` switches null-check the selector via `Objects.requireNonNull`.
- `throw expr;` with an expression that is `null` or assignable to `Throwable` (JLS 25 §14.18; see [Exceptions](#exceptions)). A value that only a [lower bound](#library-classes) makes a `Throwable` is cast to it, so an object of another class gives a `ClassCastException`.
- `try` with `catch` clauses, each with one class or several alternatives, a `finally` clause, or both (JLS 25 §14.20; see [Exceptions](#exceptions)).
- `try` with resources, with or without clauses (JLS 25 §14.20.3; see [Exceptions](#exceptions)).
- `assert condition;` and `assert condition : message;` (JLS 25 §14.10). The condition is evaluated only if assertions are enabled for the top-level class, so it assigns no variable for the code after it, but a blank `final` variable that it assigns cannot be assigned there. One that the message assigns cannot be assigned in a clause of an enclosing `try` statement, unless the message never runs, as in `assert true : (x = 1);`. As with `javac`, the class asks for its status before its static initializers run and keeps the answer in a synthetic field. Without `-ea` the assertions in these initializers are therefore disabled too. An assertion in an instance method of an interface returns `NJS1001` if the interface has a field whose value is not constant.
- `synchronized (object) { ... }` (JLS 25 §14.19) with a value of any reference type except the type of `null`; a value that is `null` throws `NullPointerException`. Each way out of the block unlocks the monitor, a `return` after its value is evaluated. Methods can be `synchronized` too (§8.4.3.6), except `abstract` ones and those of interfaces. `wait`, `notify()`, and `notifyAll()` can be called on the locked object.

## Exceptions

```java
class Failure extends Exception {
    Failure(String message) {
        super(message);
    }
}

public class Check {
    static int positive(int value) throws Failure {
        if (value <= 0) {
            throw new Failure("not positive: " + value);
        }
        return value;
    }

    public static void main(String[] args) {
        try {
            System.out.println(positive(args.length));
        } catch (Failure e) {
            System.out.println(e.getMessage());
        } finally {
            System.out.println("checked");
        }
    }
}
```

- Methods, constructors, and methods of interfaces can have a `throws` clause with subclasses of `Throwable`; another class returns `NJS0001` (JLS 25 §8.4.6). The class file names all of them in the attribute `Exceptions`.
- A `throw`, a call, or an object creation that can throw a checked exception returns `NJS0001` unless a `catch` clause of an enclosing `try` block or the `throws` clause has its class or a superclass, or a `finally` block discards it (§11.2). Static initializers of [anonymous classes](#anonymous-classes) have rules of their own. The static type of the thrown expression counts, or `Throwable` if only a [lower bound](#library-classes) makes the value one, and so does code that never runs, as in `if (false)`.
- A `catch` clause names subclasses of `Throwable`. `NJS0001` is returned for a class that an earlier clause catches, for alternatives of which one is a subclass of another, and for a checked class other than `Exception` and `Throwable` if the `try` block can throw neither a subclass nor a superclass of it (§11.2.3, §14.20). For a thrown type variable of a capture, the clause needs a superclass of the upper bound or a subclass of the lower bound: `catch (FileNotFoundException e)` is refused for an `A<? extends IOException>` with `class A<X extends Exception>` whose method throws `X`, and works for an `A<? super IOException>`.
- The parameter of a clause with several alternatives is `final` and has their [least upper bound](#least-upper-bounds) as its type.
- `throw e;` with a parameter `e` of a `catch` clause that is `final` or never assigned throws only what the `try` block can throw and the clause catches, instead of the type of `e` (§11.2.2). An assignment counts wherever it stands in the clause.
- A `catch` clause can run after any assignment of its `try` block. A variable is therefore assigned there only if it was before the statement, and a blank `final` variable that the block assigns cannot be assigned again (§16.2.15). An assignment that never runs, as below `if (false)`, counts only if the code after it leads to the end of the block, to a `throw` or `assert` in it, to the end of a nested `try` block with resources, or to a `return`, `break` or `continue` that leaves the block or a nested one with resources. In `if (false) { a = 1; while (true) { } }` it leads to none of them, so `a` stays unassigned.
- A `finally` block runs after the `try` block and the `catch` clauses, however they end: normally, with an exception, or with `return`, `break`, or `continue` (§14.20.2). The value of a `return` is evaluated before. If the `finally` block cannot complete normally, exceptions, jumps, and values of the other blocks are discarded: a checked exception needs no clause, and what only a discarded `break` reaches is unreachable (§11.2.2, §14.22).
- A blank `final` variable that the `try` block or a `catch` clause assigns, by the same rule, cannot be assigned in the `finally` block, or after a statement that can complete normally. What the `finally` block assigns counts as assigned after the statement, at the target of each jump out of the `try` block or a clause, and at each `return` of a constructor (§16.2.15; see [Known `javac` Bugs](JAVAC-BUGS.md) for the gaps of the text).
- The class file has a copy of the `finally` block for each way out. Nested blocks can therefore exceed the size limit of a method, which returns `NJC0001`.
- A resource is a declaration of one variable with an initializer, a variable, or a field access, such as `try (Reader r = open(); lock; this.log)`. Its type is a subtype of `AutoCloseable`, or `NJS0001` is returned, but `NJS1001` if only a [lower bound](#library-classes) can make it one. `this`, a call, and other supported expressions return `NJP0001` (§14.20.3).
- A declared resource is `final`. A field must be `final`, and a local variable or parameter `final` or effectively final: no assignment changes it, also after the statement or in code that never runs. A variable without an initializer can have several assignments if `final` would permit them (§4.12.4).
- Resources are closed in reverse order before a clause runs, on each way out of the block, unless they are `null`. If the block or a later resource has thrown an exception, one from `close()` is added to it with `addSuppressed`. The checked exceptions of the method `close` in the type of the resource count as thrown by the statement.
- An instance initializer can throw a checked exception that every constructor permits, if the class declares a constructor. Static initializers, initializers of static fields, and the implicit constructor can throw none (§11.2.3). These rules do not hold for [anonymous classes](#anonymous-classes). An initializer that always ends with `throw` returns `NJS0001` (§8.6, §8.7).
- A method that overrides, hides, or implements another one can declare only checked exceptions that the other one permits (§8.4.8.3). This includes the methods of `Object`.
- No statement after a `throw` is reachable, and a variable counts as assigned there (§14.22, §16).

## Literals and Text Limits

- Integers: decimal, hexadecimal (`0x`/`0X`), octal (leading `0`), and binary (`0b`/`0B`) with underscores between digits and optional `L`/`l`, which is accepted only after an integer literal. Decimal minimum-magnitude literals (`2147483648` and `9223372036854775808L`) follow JLS 25 §3.10.1 and are accepted only as the immediate unparenthesized operand of unary `-` (not followed by postfix `++`/`--`, `[`, or `.`), returning `NJL0001` elsewhere; unsigned bit patterns above signed maximum apply only to hexadecimal, octal, and binary integer literals (such as `0xFFFFFFFF`).
- Floating point: decimal literals with optional `.`, exponent (`e`/`E` with optional sign), `f`/`F`/`d`/`D` suffix (default `double`), and underscores between digits. The value is rounded once to the type of the literal; a literal other than zero that rounds to zero or infinity returns `NJL0001` (JLS 25 §3.10.2). Hexadecimal literals such as `0x1.8p3` need an exponent after `p` or `P`, take the same signs, suffixes, and underscores, and round in the same way. Special IEEE-754 values (`NaN`, infinities, `-0.0`, `+0.0`) are reachable through folding; `NaN` values are canonicalized in the constant pool while `-0.0` remains distinct from `+0.0`.
- Booleans and `null`: `true`, `false`, and `null` (JLS 25 §3.10.8).
- Text blocks (JLS 25 §3.10.6): three double quotes, optional spaces, tabs or form feeds, and a line terminator open one, and the next three double quotes without an escape close it. Line terminators become LF, then the common indentation and the white space at the end of each line are removed as by `String.stripIndent`, then escapes are interpreted. They are those of string literals and a backslash before a line terminator, which joins the lines. A text block is a constant like a string literal.
- Class literals: `String.class`, `int[].class`, `void.class` (JLS 25 §15.8.2). The type is `Class` with the named type as its argument, which is raw for a generic class: `List.class` is a `Class<List>`. The argument is the wrapper class for a primitive type and `Void` for `void`, so `Integer.class == int.class` is valid and `String.class == Integer.class` returns `NJS0001` (§15.21.3). A literal does not initialize the class and is no constant expression.
- Pre-lex Unicode translation, characters, and strings: full JLS 25 §3.3 pre-lex `\uXXXX` translation across the entire source file (including repeated `u`, ASCII-only hex digits per `JDK-8394557`, the count of the backslashes before an escape, also of those from escapes and after high surrogates, per `JDK-8394548`, and escaped `\u000a`/`\u000d` acting as lexical line terminators while physical newlines drive `LineNumberTable`), JLS 25 §3.5 optional trailing ASCII `SUB` (`0x1A`), and JLS 25 §3.6 form feed (`0x0C`) whitespace. Escapes in character literals, string literals, and text blocks decode `\b`, `\t`, `\n`, `\f`, `\r`, `\s`, `\"`, `\'`, `\\`, and octal `\0`..`\377`. String literals store lossless UTF-16 code units, supporting arbitrary raw BMP and supplementary UTF-8 characters as well as paired and lone UTF-16 surrogates encoded directly into JVM Modified UTF-8. Character literals support raw BMP UTF-8 characters and single UTF-16 code units (including surrogate escapes) while rejecting raw/escaped CR/LF and supplementary raw UTF-8 characters with `NJL0001`.

## Expressions and Constant Folding

Parentheses, casts, `this`, field accesses, method invocations, and object creation as described in [Objects](#objects), and the array expressions described in [Arrays](#arrays) are supported. `void` method calls cannot appear in any value context (`NJS0001`). Supported operators from lowest to highest precedence (assignment and conditional are right-associative; all binary levels are left-associative):

| Family | Operators | Operand rules |
| --- | --- | --- |
| Assignment | `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `\|=`, `^=`, `<<=`, `>>=`, `>>>=` | right-associative; local, field, or array-element target (optionally parenthesized); `+=` supports numeric operands, `String += <non-void>` (type `String`), and a target of a supertype of `String`, such as `Object` or `CharSequence`, with a `String` operand (type of the target) |
| Conditional | `?:` | right-associative; `boolean` condition, two `boolean`, two numeric (JLS 25 §15.25.2), or any other (JLS 25 §15.25.3) arms; see [Least Upper Bounds](#least-upper-bounds) |
| Short-circuit OR | `\|\|` | `boolean` only |
| Short-circuit AND | `&&` | `boolean` only |
| Bitwise / logical OR | `\|` | both integral or both `boolean` |
| Bitwise / logical XOR | `^` | both integral or both `boolean` |
| Bitwise / logical AND | `&` | both integral or both `boolean` |
| Equality | `==`, `!=` | both numeric, both `boolean`, or reference/null operands that a cast could relate (JLS 25 §15.21.3); narrower for [library classes](#library-classes) |
| Relational | `<`, `<=`, `>`, `>=`, `instanceof` | numeric only; `instanceof` takes a reference or `null` and a type, see below |
| Shift | `<<`, `>>`, `>>>` | integral only; result follows unary promotion of left operand |
| Additive | `+`, `-` | numeric operands for `+` and `-`, plus left-associative `String` `+` concatenation when either operand has type `String` and the other is non-`void` (JLS 25 §15.18.1) |
| Multiplicative | `*`, `/`, `%` | numeric only |
| Unary | `+`, `-`, `~`, `!`, prefix `++`/`--`, `(Type)` | numeric (`+`, `-`, `++`/`--`), integral (`~`), `boolean` (`!`), see below for casts |
| Postfix | `++`, `--` | tighter than unary (`-x++` parses as `-(x++)`); numeric variable target |

A cast `(Type) expr` to a primitive type takes a numeric operand, or a `boolean` one for `boolean`, or one that [unboxes](#boxing-and-unboxing), or a call of a [signature polymorphic method](#library-classes) that declares the result `Object`. One to a class, interface, or array type, and `expr instanceof Type`, take a reference or `null` of a type that a cast can convert (JLS 25 §5.5). A cast to a class or interface type also boxes a primitive value. Types convert if their classes and interfaces permit an object of both; for final and sealed ones, the class files tell that (§5.1.6.1). If a cast narrows, also to a wrapper class for a primitive type, the [type arguments](#library-classes) of a library type must permit it, too. A type also converts to one that a lower bound makes its supertype, and returns `NJS1001` if that is not known. Otherwise they return `NJS0001`. A cast that fails at run time throws `ClassCastException`. `(Name)` starts a cast only before an operand without a sign, so `(a) - b` is a subtraction (§15.16).

Java binary numeric promotion applies across `int`, `long`, `float`, and `double` (`byte`, `short`, `char` promote to `int`). Unary `+` promotes `byte`/`short`/`char` to `int` and preserves `-0.0f`/`-0.0`. Numeric conditional expressions follow JLS 25 §15.25.2 (same type, `{byte, short} -> short`, constant-`int` narrowing into `byte`/`short`/`char`, and binary numeric promotion otherwise). Shift distances consume `int` (narrowing runtime `long` distances). Assignment and `return` support widening and Java constant-expression narrowing into `byte`, `short`, and `char`. Compound assignment evaluates the left-hand target before the right-hand operand (JLS 25 §15.26.2); numeric compound assignments narrow the promoted result back to the target type, while `String += <non-void>` and a `String` added to a target of a supertype of `String` concatenate the left-hand value with the right-hand operand before storing the resulting `String`.

Runtime `String` concatenation (`+` and `+=`) evaluates dynamic operands strictly left-to-right and lowers through 5-byte `invokedynamic` (`0xba`) targeting `java.lang.invoke.StringConcatFactory.makeConcatWithConstants`, escaping literal `\u0001`/`\u0002` and spilling oversized constant pieces into `BootstrapMethods` static string arguments, chunking chains that exceed 200 dynamic parameter slots (counting `long`/`double` as 2 slots), 200 static constant arguments (201 `BootstrapMethods` arguments including the recipe), or the 65,535-byte recipe limit while returning `Ljava/lang/String;` from every chunk, converting every reference operand that is not known to be a `String` or `null` with `String.valueOf(Object)` before the next operand is evaluated, passing `null` as `Ljava/lang/Object;`, and deduplicating `BootstrapMethods` entries per class.

Constant primitive and `String` subtrees (including JLS 25 §4.12.4 `final` constant locals, acyclic `static final` `ConstantValue` fields `CONST` and unshadowed `ClassName.CONST`, constant `final` instance fields by simple name, unary `+`, constant `String` `+` and `==`/`!=` by UTF-16 code-unit equality, casts to a primitive type or `String`, and conditional `?:`) fold with wrapping integer arithmetic, IEEE-754 floating arithmetic (including floating-point `/ 0.0` and `% 0.0` yielding infinities and `NaN`), Java shift masking (including `long >>> long`), comparisons, casts, and boolean logic per JLS 25 §15.29. Constant `String` concatenation preserves `char` values as single UTF-16 code units (while unary `+` promotes `char` to `int`) and formats `float` and `double` constants with exact JDK 25 Schubfach `Float.toString`/`Double.toString` conversion. `null`, `null == null`, `"a" == null`, `"a" + null`, `true ? "a" : null`, and `final Object` variables are never compile-time constants. Oversized constant concatenations remain legal in dead or comparison-folded contexts and enforce the 65,535 Modified UTF-8 byte limit when emitted into the constant pool. Evaluated integral `/` and `%` by zero do not fold and raise `ArithmeticException` at runtime. Short-circuit `&&`, `||`, and `?:` expressions whose unevaluated arm contains a parenthesized abrupt subexpression (such as `true || (1 / 0 == 0)` or `true ? 1 : (1 / 0)`) or a runtime operand (such as `true || r` or `true ? 1 : x`) are not JLS 25 §15.29 constant expressions, while still short-circuiting without throwing at runtime and preserving JLS 25 §16.1.2/§16.1.3/§16.1.5 definite-assignment flow when uncast. Short-circuit expressions whose unevaluated arm uses only permitted JLS 25 §15.29 constructs without parenthesizing an abrupt subexpression (such as `true || 1 / 0 == 0`, `false && 1L % 0L == 0L`, `true ? 1 : 1 / 0`, `true ? "ok" : "" + 1 / 0`, or `true ? "ok" : 1 / 0 == 0 ? "a" : "b"`) fold as JLS 25 §15.29 constant expressions (including in `static final` `ConstantValue` fields and `switch` `case` labels).

## Boxing and Unboxing

Values convert between a primitive type and its wrapper class (JLS 25 §5.1.7, §5.1.8). Boxing calls `valueOf` of the wrapper class, so `Integer a = 127, b = 127;` gives one object, and unboxing calls a method such as `intValue`, which throws `NullPointerException` for `null`.

- Initializers, array elements, `=`, and `return` box a value for its wrapper class and the supertypes of it, as in `Object o = 1;`, and unbox and then widen it, as in `long l = integer;`. A constant can be narrowed before it is boxed, as in `Byte b = 10;`, but not widened: `Long l = 10;` returns `NJS0001` (§5.2).
- An argument is boxed for the wrapper class and the supertypes of it, or unboxed and then widened, if no method applies without that (§15.12.2.2, §15.12.2.3). So `m(1)` selects `m(long)` rather than `m(Integer)`. A constant is not narrowed: `m(1)` does not apply to `m(byte)` or `m(Byte)` (§5.3).
- A cast boxes a value for its wrapper class and the supertypes of it, as in `(Object) 1`, but does not convert it first, so `(Long) 1` returns `NJS0001`. It unboxes a wrapper class and can widen the value, so `(long) integer` is valid and `(byte) integer` returns `NJS0001`. A cast of another type, such as `(int) object`, throws `ClassCastException` unless the object has exactly the wrapper class (§5.5). If a lower bound makes the operand a subtype of a wrapper class whose value widens to the target, the cast takes that class: `(long) duo.a()` takes an `Integer` for a value of a type parameter without a bound that a lower bound puts below `Integer`. The cast returns `NJS1001` if there are several such classes, or if it is not known whether there is one other than the class that the cast would take, as for `(long) object` beside a value that can make `Object` a subtype of `Integer`. `(int) object` is accepted there, because both ways take an `Integer`. See [Known Issues](KNOWN-ISSUES.md#values-whose-type-is-a-type-variable-of-a-capture).
- Numeric and boolean operators, indexes, dimensions, and conditions unbox their operands. `==` and `!=` do so only if one operand has a primitive type, and otherwise compare references (§15.21).
- `++`, `--`, and compound assignments work on variables of wrapper classes, with one evaluation of the object and index. The value of `i++` is the object that `i` had. The result of a compound assignment must have the primitive type of the variable: `b += 1` returns `NJS0001` for a `Byte b` (§15.26.2).
- `switch` accepts `Byte`, `Short`, `Character`, and `Integer`. The constants for an `Integer` must have the type `int` (§14.11.1).
- `?:` unboxes two operands of different numeric types, also if the result is boxed again, so `c ? 1 : integer` throws `NullPointerException` for `null`. Two operands of the same wrapper class keep it (§15.25). In an initializer, an array element, `=`, `return`, and an argument, each operand of a reference `?:` converts to the target type on its own, as in `Object o = c ? 1 : "a";` (§15.25.3).
- A variable of a wrapper class is not a constant variable, and a cast to a wrapper class is not a constant expression (§4.12.4, §15.29).

## Conditions and Boolean Materialization

Comparisons (numeric, boolean, and reference `==`/`!=` emitting `ifnull`/`ifnonnull`/`if_acmpeq`/`if_acmpne`), `!`, `&&`, `||`, boolean `?:`, boolean field reads, `boolean[]` element reads, `instanceof`, and boolean-returning method calls work directly as `if`, `while`, `for`, `do`, and `?:` conditions and materialize into `boolean` values both on an empty operand stack (such as local assignments and `return`) and over a live operand stack (such as `System.out.println(a < b)`, `b & (a < b)`, nested method arguments, or `System.out.println(c ? a < b : b < d)`), including mid-condition assignments. Numeric and reference `?:` also evaluate over empty and live operand stacks (including JVMS `ITEM_Null` (tag 5) frames).

## Comments, Line Numbers, and Size Limits

Space, tab, form feed (`0x0C`), `LF`, `CR`, `CRLF`, optional trailing `SUB` (`0x1A`), `//` comments, and non-nesting `/* ... */` comments (including arbitrary raw UTF-8 and translated Unicode escapes) are supported. Source files may exceed 65,535 lines (`u32` physical line tracking with saturating increment): `LineNumberTable` entries are emitted for lines `1..=65,535`, entries above 65,535 are omitted, and the `LineNumberTable` attribute is omitted when empty. Permanent JVMS 25 class-file and codegen limits are enforced with structured `NJC0001` diagnostics: method parameter slots are capped at 255 (JVMS 25 §4.3.3, counting `long`/`double` as 2 slots and implicit `this` on constructors and non-`static` methods as 1 slot, like the enclosing instance of an inner class, and the captured variables of a local or anonymous class); local slots (`max_locals`), operand-stack depth (`max_stack`), method bytecode length (`code_length`), Modified UTF-8 constant-pool payloads (accepting exact 65,535-byte ASCII constant string literals, constant string concatenations, and `ConstantValue` strings per JVMS 25 §4.4.7), and table counts (`fields`, `methods`, `BootstrapMethods`, `BootstrapMethods arguments`, `Exceptions`, and attribute tables) are capped at 65,535; the constant pool holds at most 65,534 usable slots (`constant_pool_count <= 65,535`, max 2-slot entry at index 65,533); and serialized attribute body lengths fit in `u32`.

## Deliberate Refusals and Excluded Areas

Deliberate subset refusals use `NJP1001` (`sealed`, `non-sealed`, and `strictfp` types, `extends` and `implements` with type arguments, `I.super::m`, nested `enum` and `record`, generic member declarations, parameterized types of members and local variables, `new`, casts, and `instanceof` with a parameterized type; patterns after `instanceof`; `import module`; local variables with `var` or the name `_` in declarations, resources and the headers of `for` statements, and exception parameters `catch (E _)`; `case null` / `case null, default`, and Java 25 `switch` type/record/guarded pattern labels; expression-position `switch (...)`; annotations on types and on declarations other than methods, annotations with elements, and `@interface` (see [`@Override`](#override)); standalone `?`, `:`, `->`, `::`, and `...`, and local `enum` and `record`, return `NJP0001`) and `NJS1001` (an enhanced `for` over an `Iterable`, `super(...)` or `this(...)` after another statement, an assignment to a `final` field in their arguments, `strictfp` methods, annotations of a method other than `@Override`, some uses of a `protected static` member that only an enclosing class permits, a field for which the JVM would find a synthetic one of a class file, an assertion in an instance method of an interface with a field whose value is not constant, a `static` method after `I.super`, `default`-only `switch` over a reference other than `String` and the wrapper classes that `switch` accepts, and the uses of library classes listed in [Library Classes](#library-classes)). A member access or call on `null` (such as `null.toString()`), and the `clone()` and `finalize()` of `Object` on a value of a class that does not extend the current one or one that encloses it (protected access) return `NJS0001`; `NJC1001` is currently unused (reserved for unsupported backend shapes). Permanent JVMS hard limits return `NJC0001`, and other out-of-subset inputs fail closed with a deterministic `NJL0001`, `NJP0001`, or `NJS0001`.

Java 25 language features beyond the surface above are not yet implemented and are planned in [Roadmap](ROADMAP.md): enhanced `for` over an `Iterable`, `switch` expressions, generics, annotations other than `@Override`, annotation interfaces and their metadata, lambdas, records, enums, sealed hierarchies, pattern matching, unnamed `_`, modules, and finalized Java 25 JEPs.

Permanently excluded from scope: JSR 269 annotation processing (`javax.annotation.processing`, `-processor`) and `--enable-preview` preview features.
