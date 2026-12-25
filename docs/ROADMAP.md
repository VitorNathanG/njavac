# Roadmap

This document is the engineering execution plan to grow `njavac` from the currently implemented subset in [Language Support](LANGUAGE-SUPPORT.md) to a complete, functional Java 25 compiler emitting verified, deterministic JVM class files (major version 69), excluding JSR 269 annotation processing (`javax.annotation.processing` / `-processor`) and `--enable-preview` preview features (such as JEP 507 Primitive Types in Patterns).

JLS 25 and JVMS 25 are normative; confirmed reference GraalVM CE `25.0.2` `javac` bugs and JLS-first divergences where `njavac` follows JLS/JVMS 25 are recorded in [Known `javac` Bugs](JAVAC-BUGS.md). Delete completed items instead of keeping historical checklists; git history records completed work.

## Dependency Progression

```mermaid
flowchart TD
    Arguments["Type arguments of library classes, intersections, capture"]
    Arguments --> Declarations["Type arguments in the source, generic declarations, enhanced for"]
    Declarations --> Generics["Compatibility check, Core JLS 18 Inference, var"]
    Generics --> Enums["Enums and SwitchBootstraps.enumSwitch"]
    Enums --> Annotations["Annotations, package-info, Receiver Params, JSR 308"]
    Annotations --> Lambdas["Lambdas, Method References, LambdaMetafactory"]
    Lambdas --> ModernCore["Switch Expressions, Records, Sealed, Pattern Matching, Unnamed _"]
    ModernCore --> Java25JPMS["JEP 513 Prologues, JPMS, JEP 511 Imports, JEP 512 Compact Sources"]
    Java25JPMS --> Completeness["Unicode 16.0 Identifiers, Text Blocks, Hex Floats, -g/-parameters, Multi-Error, CLI"]
```

## Architectural Seam: Typed-AST Desugaring

Bytecode lowering remains direct with no SSA and no generic optimizing IR. The stage `desugar` between `sema` and `codegen` decides the methods of each class file and gives each body as steps over the syntax tree and its analysis. It also splits each string concatenation into calls of `StringConcatFactory`, when `codegen` reaches it, and adds the synthetic field that keeps the assertion status:

- `sema` owns source-level JLS analysis: symbol/name resolution, typing, generic inference, override/bridge validation, JLS 16 DA/DU, JLS 14.22 reachability, checked exceptions, pattern dominance/exhaustiveness, constant folding, the conversion of each value for its use (cast, boxing, unboxing, and primitive conversion), and all source errors/warnings.
- `desugar` owns the lowering into a flat deterministic list of erased JVM-level class models: hoisting auxiliary types, capture rewriting and synthetic accessors, type erasure of declarations and synthetic bridges, syntactic sugar expansion (enhanced `for`, enums, records, pattern matching, unnamed `_`), and the plan of each `invokedynamic` call, of which `codegen` emits the operands and the entries of the class file. Other uses than string concatenation come with their features. Classic direct-jump `String` `switch` stays in `codegen` alongside integral `switch` lowering.
- `codegen` owns physical local-slot allocation (including `max_locals`, the hidden parameters and temporary locals that `desugar` adds, and `finally`, `synchronized`, and spill temporaries), direct bytecode emission, short-circuit branching, `try` (with `catch`, `finally`, and resources) and `synchronized` exception-table range splitting (omitting zero-length ranges and ensuring copies of a `finally` clause never cover themselves), unreachable-tail suppression, `tableswitch`/`lookupswitch` alignment padding, localized `relax_branches`, `max_stack`, `LineNumberTable`/`LocalVariableTable`, `StackMapTable` frames (including `Uninitialized(new_pc)` and exception-handler local meets), and JVM numeric limit checks.

## Macro Milestones to Complete Java 25

Execute one cohesive milestone per cycle in strict JLS/JVMS dependency order. Every milestone compiles, passes `java.lang.classfile` structural verification and JVM `-Xverify:all`, and executes with observable behavioral verification under `make test` and `make ci`. Each milestone is strictly acyclic and grows `fixtures/` with programs that both compilers accept, and `corpus/` with programs that are refused or on which the compilers differ. "Corpus" below means both directories.

The order of this document is the order of work: the milestones from top to bottom, and the entries of each milestone from top to bottom. An entry that replaces a temporary structure comes before the first feature that needs the new one. Each entry is one increment that can be reviewed and committed alone, except for those on exit criteria and exclusions. "Then" says what an entry makes possible.

Such an entry names the code that goes away with it, and is complete only when that code is deleted in the same change. A new path beside the old one does not count. If the output must not change, the class files of `fixtures/` and `corpus/` before and after the change are compared. A new temporary check needs an entry here with the code to delete, and its observable limit in [Known Issues](KNOWN-ISSUES.md).

### Generics, Wildcards, Core JLS 18 Inference, Enhanced `for`, and Local `var`

#### Type Arguments of Library Classes

- Captured type variables as targets (JLS 5.1.10): parameters, assignments, `++` and compound assignments, arrays for variable arity, and overload selection. They replace the refusal of assignments in `resolve_select_target`. The parameters of the constructor of an inner class, whose signature leaves out some of the descriptor, are matched here. Then `list.add(5)` compiles for a `List<? super Integer>`.
- Captures with an identity, and all supertypes of their type variables (JLS 4.10.2): each access makes type variables of its own, so that two equal ones are known to be one or two, and a lower bound counts for the other type variables. It replaces `is_simple_capture`, the missing answers for two captured elements in `GenericType::equals`, for `can_be_one` in `is_variable_subtype`, and for a type variable and its lower bound in `are_equal_elements`, the refusals of array bounds in `bound_type` and `bounds_of_value` and of a wrapper class beside other bounds there, that of arrays of type variables in `value_type`, that of bounds with different type arguments in `agree_on_supertypes`, and the missing answer of `least_bounds`. Includes bounds that mention the type variable itself (GLB with `Comparable<T>`), and arrays of type variables as values. Capture applies to array accesses per `ArrayAccessCapture`, and the paired entry on simple expression names (JLS 6.5.6.1) in [Known `javac` Bugs](JAVAC-BUGS.md) is reconciled. Then `get()` for a `Rec<? extends Integer>` with `class Rec<T extends Comparable<T>>` compiles.
- LUB with type arguments (`lub`, `mec`, `lcta`; JLS 4.10.4), recursive, and `?:` (JLS 15.25). The parts of an intersection then have their own type arguments, in place of the views in `supertypes_with_views` and `seen_as`. It replaces `type_of_two_values`, and `TypeArguments::Perhaps` for a `?:` and for the result of a call to which such a value is passed. Then the value of `c ? names : numbers` keeps its type arguments.
- Assignments compare type arguments with `relation` (JLS 5.2). Then a value with other type arguments than those of a field is an error, and one with contained type arguments is accepted.
- Casts, `instanceof`, and `==` with type arguments (JLS 5.5, 15.20.2, 15.21.3): provably distinct type arguments are refused, also before unboxing (per `CapUnbox` in [Known `javac` Bugs](JAVAC-BUGS.md)). Then a cast from a `Comparable<String>` to `Integer` is an error.
- Class literals and `getClass()` (JLS 4.3.2, 15.8.2) have type arguments. It replaces `is_get_class`. Then `x.getClass() == String.class` is decided.
- Inner classes of generic library classes: they have the type arguments of their enclosing instance (JLS 4.8, 6.5.5), also for the types that their methods and constructors throw. This replaces `TypeArguments::Perhaps` in `member_use`, and a source class that extends one names the arguments of the enclosing class. After this entry, `TypeArguments::Perhaps` stands only for class files that do not tell whether a type is raw, and for a full table of argument lists.
- Imports by name: signatures with type arguments decide which imported method is hidden (JLS 6.4.1). Methods with type parameters of their own are compared, too, so that `is_undecidable` in `imported_candidates` stands only for parameters whose type is not known.

#### Type Arguments and Generic Declarations in the Source

- Roles of constructor parameters: enclosing instance, instance for the superclass, declared, and captured. Descriptor, slots, flags (JLS 13.1), and `Signature` follow from the list. Enums and records use it too. The output does not change.
- Type arguments of library classes in the types of variables, fields, parameters, results, casts, and arrays, also nested ones such as `Outer<A>.Inner<B>`, wildcards (`?`, `? extends T`, `? super T`), and raw types as the source writes them. They replace the refusal in `named_member`. Includes the check of type arguments against bounds (JLS 4.5), and the `Signature` attribute of fields and methods (JVMS 4.7.9, `.` separator for parameterized inner classes). Then `List<String> names` compiles.
- Object creation and supertypes with type arguments: `new ArrayList<String>()`, `implements Comparable<Item>`, and class bodies. It replaces the exception for headers in `named_member`. Includes generic bridge methods for class files, the `Signature` attribute of classes, and the refusal of two parameterizations of one interface (JLS 8.1.5).
- Generic classes and interfaces of the source (JLS 4.4, 4.6, 8.1.2, 9.1.2): type variables with their declaration as identity, which replace types by name in `Substitution`; one bound for each parameter; erasure to it, and casts from the erasure of type variables that the source declares, which `sema` records with the value of the member. The rules for values whose type is a type variable then replace the refusals in `require_no_wrapper_variable`, `require_no_string_variable`, `require_no_private_member`, and `require_no_type_variable` for a `switch`, of an argument of a signature polymorphic call and of an unchecked call in `resolve_method_call`, and of results of which only some are type variables in `preferred_candidate`. Then `class Box<T>` compiles.
- Bounds in full: multiple bounds (`<T extends C & I1 & I2>`) with erasure to the leftmost one, bounds that are type variables, and F-bounded recursion. Inner classes of bounded type variables keep the parameterization of the enclosing class per `RawInnerSigErr` / `RawInnerSigOk` / `JDK-8357653` in [Known `javac` Bugs](JAVAC-BUGS.md).
- Generic methods and constructors: declarations, and calls with explicit type arguments on methods (`obj.<T>m(...)`) and constructors (`new <T>C(...)`, `expr.new <T>Inner(...)`, `<T>this(...)`, `<T>super(...)`, `expr.<T>super(...)`). Calls without them need inference.
- Overriding with type variables: signatures that are the same after adaptation (JLS 8.4.2), generic bridge methods of source classes (the result of a declared method can then need a cast to a class that the class with the bridge cannot access), and erasure clash checks (JLS 8.4.8.3).
- Checks of inherited methods (JLS 8.4.8.3, 8.4.8.4) for a class that names no interface and extends a generic class of the source, with type arguments or raw. They remove the condition on the origin of the superclass in `check_methods` and the early return for undecided names in `Inheritance::check`.
- Type variables and exceptions: `throws` clauses with them (`<E extends Throwable> void f() throws E`, JLS 8.4.6, 11.2.2) and their `ThrowsSignature` `^TE;`, no generic subclasses of `Throwable` (JLS 8.1.2), and no type variables in `catch` (JLS 14.20).
- Reifiable types (JLS 4.7, 15.10.1, 15.20.2): no creation of generic arrays, with `? extends Object` and bounded wildcards reconciled per `BoundedWildcardReif` and the paired `? extends Object` entry in [Known `javac` Bugs](JAVAC-BUGS.md); unchecked or provably disjoint `instanceof` tests are errors, and safe ones such as `List<String> instanceof ArrayList<String>` compile.
- Casts of type variables and to intersections: `(T) value`, `(A & B) expr` (JLS 15.16) with one `CHECKCAST` per component and the disjointness checks of JLS 5.5, and `+=` with a `String` on compatible type variables through a casting conversion (JLS 15.26.2).
- `Signature` attributes in full (JVMS 4.7.9): without the synthetic constructor parameters `this$0`, `$enum$name`/`$enum$ordinal`, and captured `val$x`. A test with reflection reads every form.

#### Enhanced `for` and Generated Code

- Generated code: `desugar` gets a small typed form for code that is not in the source, and classes and fields of its own. It replaces the steps with one emitter for each kind of generated method. The rule on direct lowering in the compiler rules may need a clarification first. The output does not change.
- Enhanced `for` (JLS 14.14.2): both array and `Iterable<T>` forms (null check, `iterator()`/`hasNext()`/`next()`, generic typing and unboxing). Then `for (String name : names)` compiles.
- Accessors for `static` protected members: the accessor moves into a synthetic class without an initializer that extends the declaring class. It replaces `check_initialization` with `runs_with_instance`, `is_serializable`, `runs_other_initializer`, `can_run_initializer`, `has_initializer`, and `StaticMember`, and removes the refusals and the possible deadlock (JLS 12.4.1). A declaring class that is `sealed` or has package access needs another answer. The assertion status of interfaces and the one status for each top-level class (JLS 14.10) can use such a class too.

#### Inference and `var`

- Compatibility of an expression with a target (JLS 5.2, 5.3, 15.2): a test without side effects, and one step that completes a pending expression with its target. It replaces `poly_expr`, `PolyContext`, `add_operands`, `set_conditional_type`, `set_argument_type`, and the provisional type `Object` of `?:` in arguments.
- Headers of anonymous and local classes: they are resolved when the analysis reaches the declaration (JLS 15.9.5), in place of `QualifiedSuperclasses` and the repeated analysis in `analyze_passes`.
- Bounds and their incorporation (JLS 18.1–18.3): inference variables, constraint formulas for types, and reduction. No program changes yet; the tests compare with examples from the specification.
- Resolution and applicability of generic methods (JLS 18.4, 18.5.1), with a result that does not depend on the target. Then `Collections.max(numbers)` compiles.
- Inference from the target (JLS 18.5.2), and unchecked invocation as its fallback. Then `List<String> names = List.of()` compiles.
- Calls as arguments of generic calls, in any depth, and `?:` among them (JLS 18.2.1, 18.5.2.2). Then `names.addAll(List.of("a"))` compiles.
- Specificity of generic methods (JLS 18.5.4), and inference of thrown types (JLS 18.1.3, 18.4), as for `Optional.orElseThrow` without a lambda.
- The diamond `<>` (JLS 15.9.3). Then `new ArrayList<>()` compiles.
- The diamond on anonymous classes (JEP 213), with checks that the inferred types can be written.
- Generic variable arity: heap pollution honoring external `@SafeVarargs` (with warning emission wired when `DiagnosticSink` lands).
- Local variable type inference (`var`, JEP 286): contextual keyword `var`, upward projection (JLS 4.10.5) eliminating non-denotable captured wildcards while keeping anonymous/intersection types locally, `var` in locals, enhanced `for`, and `try-with-resources`, and all JLS restrictions.
- Captured variables: code that does not have the value of a variable reads it from the qualifier in `x.new In()`, in place of the refusal in `has_value`.

#### Completion of the Milestone

- Harness: `corpus/` cases with a class path.
- Exit criteria: corpus compiles and runs real generic collections, F-bounded comparables, wildcard capture, nested generic inner classes, anonymous diamond, safe non-reifiable `instanceof`, `Optional.orElseThrow` and generic `throws E` inference, `var` with intersection/anonymous types, reflection inspection of `Signature` attributes, and negative tests for erasure clashes, `catch (E e)`, generic `Throwable` subclasses, unchecked `instanceof`, and invalid `var` initializers.

### Enums

- Declarations (JLS 8.9) without constant bodies: `ACC_ENUM`, implicit `extends java.lang.Enum<E>`, trailing commas, implicitly `private` constructors with synthetic `(String $enum$name, int $enum$ordinal, ...)` parameters (omitted in `Signature`), `$VALUES`, `values()`, `valueOf(String)`, and no overrides of `final` `Enum` methods. Then `enum Color { RED, GREEN }` compiles.
- Bodies of constants, and all three class-flag states: `ACC_FINAL` when no constant-specific bodies exist, `ACC_ABSTRACT` when declaring or inheriting unimplemented abstract methods, and neither `ACC_FINAL` nor `ACC_ABSTRACT` when constant-specific bodies exist with no unimplemented abstract methods. Then a constant can override a method.
- Static fields in enum constructors, instance initializers, and instance field initializers: non-constant ones can be neither read nor written there (JLS 8.9.2), while qualified static field references in enum constant arguments are reconciled per `EnumQualFwd` in [Known `javac` Bugs](JAVAC-BUGS.md).
- Local enums (JEP 395).
- `enum` `switch`: lower via `invokedynamic` to `java.lang.runtime.SwitchBootstraps.enumSwitch` (emitting an explicit null check in `desugar` because `enumSwitch` returns `-1` on `null` rather than throwing `NullPointerException`, including for empty `enum` switches; separate-compilation-safe with no synthetic `$SwitchMap` helper classes). Fixtures must have the same class names as under `javac`, except for the numbers of anonymous classes, so the runner has to allow for the private helper classes that `javac` generates here. Then `switch (color) { case RED: ... }` compiles.
- Exit criteria: corpus verifies all three enum class-flag states, constant-specific subclasses, reflection (`getEnumConstants`, `valueOf`, generic `compareTo`, `Signature`), local enums, `enum` `switch` (including separate-compilation stability and null NPE), and negative tests for illegal static field references in enum constructors.

### Annotations, JSR 308 Type Annotations, `package-info.class`, and Receiver Parameters

- Annotations in class files: the reader decodes `AnnotationDefault` (JVMS 4.7.22) and full annotation `element_value` payloads, which the checks of `@Target`, `@Retention`, `@Repeatable`, and defaults need. `PreviewFeature(reflective = true)` APIs are permitted instead of refused, with warning emission wired when `DiagnosticSink` lands.
- Annotations on declarations, with annotation types of class files: compile-time constant evaluation of the elements, `@Target` for declarations, `@Retention` (`SOURCE`/`CLASS`/`RUNTIME`), and `Runtime[In]VisibleAnnotations`. Then a program can use the annotations of a library.
- Annotations with rules of their own: `@Override`, `@Deprecated(since, forRemoval)` (emitting both annotation and `Deprecated` attribute, and reading them from class files), `@SuppressWarnings`, and `@SafeVarargs` (including `private` instance methods per JEP 213). Then `@Override` compiles, and an unmatched one is an error.
- Functional interfaces (JLS 9.8) and `@FunctionalInterface`: the classification excludes the implicit `Object` methods of JLS 9.2 and enforces the rules for generic functional interfaces. Lambdas reuse it.
- `@interface` declarations (`ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION`): allowed element types (primitives, `String`, `Class<?>`, enums, annotations, 1D arrays), cycle rejection, and `AnnotationDefault`.
- Meta-annotations on the annotation types of the source: `@Target` (all `ElementType` values including `TYPE_PARAMETER`, `TYPE_USE`, `MODULE`, `RECORD_COMPONENT`), `@Retention`, `@Inherited`, `@Documented`, and `@Repeatable` (container validation and wrapping in `desugar`).
- Annotations on parameters: `Runtime[In]VisibleParameterAnnotations`, indexed by the parameters of the source on constructors of enums, member inner classes, and local classes. Synthetic leading `$enum$name`, `$enum$ordinal`, and `this$0` and trailing captured `val$x` parameters are left out, to align with `Signature` (JVMS 25 §4.7.18), and JDK `25.0.2` member inner-class reflection. The JDK `25.0.2` enum and local reflection bugs `JDK-8284333` and `JDK-8303112` are in [Known `javac` Bugs](JAVAC-BUGS.md).
- `package-info.java`: emit synthetic `p/package-info.class` (`ACC_INTERFACE | ACC_ABSTRACT | ACC_SYNTHETIC`) when package annotations exist (including `SOURCE`-retained annotations under default `-Xpkginfo:legacy`, omitting it for unannotated or javadoc-only files unless `-Xpkginfo:always` is requested). The harness compares these classes too, although they are `ACC_SYNTHETIC`.
- Type annotations on declarations (JSR 308): `Runtime[In]VisibleTypeAnnotations` in signatures of classes, fields, and methods, with `target_info`, `type_path`, and the difference between `@A Outer.Inner` and `Outer.@A Inner` and in `int @A [] @B []`. Those on parameters have the index of the source parameter as above (JVMS 25 §4.7.20.1). Erased `type_path` or mismatched `THROWS` type annotations are omitted on synthetic bridges (per `BridgeTypeAnns` / `JDK-8396673`).
- Type annotations in code: the targets for local variables, resources, `catch`, `instanceof`, `new`, casts, and explicit type arguments, so that all `target_type` values `0x00`..`0x4B` are covered but those of lambdas, method references, records, and unnamed variables, which come with their features.
- Receiver parameters (JLS 8.4.1: `void m(@A Foo<T> this)` and inner constructor `Inner(@A Outer<T> Outer.this)`): strict type and name validation (rejecting qualified receiver names on instance methods per `QualifiedReceiver` in [Known `javac` Bugs](JAVAC-BUGS.md)), zero JVM descriptor/slot impact, attaching `METHOD_RECEIVER` type annotations.
- Explicitly excluded: JSR 269 annotation processing (`javax.annotation.processing`, `-processor`).
- Exit criteria: corpus verifies runtime reflection over class, member, parameter, repeatable, package, and JSR 308 type annotations (including source-parameter-indexed constructor parameter and type annotations, accounting for `JDK-8284333` and `JDK-8303112` on GraalVM CE `25.0.2`, plus valid bridge type annotations) and negative checks on invalid targets, cycles, `@Override`, `@FunctionalInterface` (including zero/multiple abstract methods and `Object`-method redeclarations), and `@SafeVarargs`.

### Lambdas and Method References

#### Structure

The output does not change with these entries, except where they remove a limit.

- Context of code: one list of frames, each with an instance, static, or in early construction (JLS 8.1.3, 8.8.7), in place of `InConstructorCall` in the parser, `LocalContext` in the class table, and `early_construction` in the analyzer.
- Scopes: one chain of scopes (JLS 6.3, 6.4.1) for all kinds of names, in place of one walk for each kind and the copied `environment` of a local class.
- Definite assignment (JLS 16): a pass over the attributed body, in place of the state in the attribution with `dep_from` and `finalize_loop`, and of the search by name in `ExprArena::assigns`.
- Constants of fields: the initializer is attributed on demand, in place of the second type checker `Resolver` in `sema.rs`.

#### Lambda Expressions

- Lowering of a lambda in `desugar`: extend `classfile` (`pool.rs` and `writer.rs`) with `CONSTANT_MethodType` (tag 16) interning and emission for `BootstrapArg`, lift the body to a synthetic `private [static] lambda$...` method (disambiguating synthetic names against existing class members per `LambdaNameCollision` / `JDK-8380419` in [Known `javac` Bugs](JAVAC-BUGS.md)), and emit `invokedynamic` to `LambdaMetafactory.metafactory`. Comes with lambdas without captured variables that are assigned to a functional interface without type parameters. Then `Runnable r = () -> run();` compiles.
- Lambda expressions in full (JLS 15.27): explicit, implicit, and JEP 323 `var` parameters (all-or-none), expression and block bodies, void/value compatibility, and checked-exception compatibility.
- Code around a lambda: effectively-final capture, and lexical `this`/`super` (including JLS 8.3.3 rejecting forward field reads inside lambdas in field initializers).
- Generic functional interfaces as targets, with wildcards (JLS 9.9), and lambdas as arguments of methods that are not generic: potential compatibility, pertinence to applicability, and most specific methods (JLS 15.12.2). Then `names.forEach(n -> print(n))` compiles.
- Lambdas in inference (JLS 18.2.1, 18.5.2): functional-interface reduction, and implicit lambdas that wait for their parameter types. Then `names.stream().map(n -> n.length()).toList()` compiles.

#### Method References

- Method references (JLS 15.13) to methods: `Type::static`, `expr::instance` with eager evaluation and `Objects.requireNonNull(expr)` at creation time, and `Type::instance` with an unbound receiver.
- The other forms: `super::m` and `Outer.super::m` via synthetic accessor, `Class::new` with enclosing capture, and `Type[]::new`; bridgeable references are lifted to synthetic methods.
- Method references in overload selection and inference: exact and inexact ones, enforcing explicit type arguments during overload elimination (per `ExplicitTypeArgMref` / `JDK-8399801` in [Known `javac` Bugs](JAVAC-BUGS.md)).

#### Completion of the Milestone

- `altMetafactory`: intersection cast targets `(Serializable & Runnable) () -> {}`, marker intersections, bridge signatures, and `Serializable` lambdas with `$deserializeLambda$`.
- Type annotations (JSR 308): those of lambda parameters (`target_type` `0x16`), and the targets of method references (`0x45`, `0x46`, `0x4A`, `0x4B`).
- Exit criteria: corpus verifies JDK `java.util.stream` pipelines, all six method-reference forms, eager receiver null-check on `((String) null)::toString` (with `null::toString` rejected as `NJS0001` per JLS 15.13.1), `Serializable` lambda round-trip serialization, intersection casts, and poly-expression overload resolution.

### Switch Expressions, Records, Sealed Hierarchies, Pattern Matching, and Unnamed `_`

#### Structure

- Code that is left out: branches have a target for true and one for false, and synthetic fields follow from the emitted code. They replace the predictions in `BooleanFlow`, `stmt_emits_code`, `block_emits_code`, and `is_omitted`.
- Operand stack: labels keep the whole state, and operands move to locals before a `try` or `synchronized` inside an expression. This replaces `stack_snapshot` in the callers, and permits to store uninitialized objects as JVMS 4.10.1.9 does.

#### Switch Expressions

- New forms of the `switch` statement (JEP 361, JLS 14.11): arrow `->` with expression, block, and `throw` arms (allowing `break` in statement blocks and forbidding `yield`), and comma-separated case labels. Then `case 1, 2 -> run();` compiles.
- `switch` expressions (JLS 15.28) that stand alone: arrow and colon `:` forms with fallthrough and contextual `yield`, exhaustiveness checks, forbidding `break`/`continue`/`return` out of them, and live-stack frames across arms. Then `int n = switch (k) { case 1 -> 10; default -> 0; };` compiles.
- Definite assignment for them (JLS 16.1.6): boolean switch expressions carrying when-true/when-false states, `yield` joins, and uniform `finally`-on-`yield` DA/DU tracking regardless of switch expression type per `SwitchFinallyYieldDu` / `SwitchFinallyYieldDa` in [Known `javac` Bugs](JAVAC-BUGS.md), where uniform accept-versus-reject definite-assignment polarity awaits direct confirmation of published JLS 25 §16.1.6 wording.
- `try` and `synchronized` in an arm: operands are moved to locals in strict JLS 15.7 evaluation order (since JVMS 2.10 clears the operand stack on exception dispatch), and `yield` unwinds enclosing `finally` and `synchronized` exits while preserving the yielded value unless `finally` completes abruptly.
- `switch` expressions with a target type, also in inference (JLS 18). `switch` arguments of signature polymorphic methods have the target type of the parameter, per `PolySigNull` and `PolySigBox` in [Known `javac` Bugs](JAVAC-BUGS.md).

#### Records

- Records (JEP 395, JLS 8.10): contextual `record`, implicitly `final extends java.lang.Record`, canonical constructor synthesis, accessors, the `Record` attribute (JVMS 4.7.30), unconditional `MethodParameters` on canonical constructors, and `ObjectMethods.bootstrap` `invokedynamic` for `equals`/`hashCode`/`toString`. Then `record Point(int x, int y) {}` compiles.
- Constructors and accessors in the source: explicit canonical ones, explicit accessor overrides, non-canonical constructors delegating via `this(...)`, and compact constructors (JLS 8.10.4.2: mutable parameters, implicit `this.c = c;` at normal exit, forbidding explicit `this.c = ...`, `this(...)`, `super(...)`, `return`, exact DU rules, and `MethodParameters` with `ACC_MANDATED`).
- Generic, nested, and local records, and varargs final record components (JLS 8.10.1: `record R(String... xs)` synthesizing an `ACC_VARARGS` canonical/compact constructor with `String[]` field and accessor).
- Annotations of components: `@Target(RECORD_COMPONENT)` with propagation to field, accessor, and parameter, emitting `METHOD_FORMAL_PARAMETER` `0x16` rather than `FIELD` `0x13` on compact constructor parameters per `CompactRecordTA` / `JDK-8372382` / `JDK-8380086` in [Known `javac` Bugs](JAVAC-BUGS.md). The reader decodes nested `Signature`/annotation sub-attributes inside `Record` `record_component_info` (JVMS 4.7.30).

#### Sealed Hierarchies

- Sealed classes and interfaces (JEP 409, JLS 3.9, 8.1.1.2, 14.3): contextual `sealed`, `permits` (explicit and same-file inferred), and `non-sealed` (lexing `non`, `-`, `sealed` separately and recognizing `non-sealed` in modifier position only when byte spans are strictly adjacent with zero intervening whitespace or comments, preserving `non - sealed` subtraction expressions such as `int x = non-sealed;`), and the `PermittedSubclasses` attribute (JVMS 4.7.31).
- Rules on sealed hierarchies: at least one permitted direct subtype, mandatory `final`/`sealed`/`non-sealed` direct subtypes (with `record` types implicitly `final` and `enum` types, including constant-body enums, implicitly `final` or `sealed` per JLS 8.9/8.10), forbidding local classes, anonymous classes, and lambdas from directly extending or implementing `sealed` types, same-package locality (generalized to same-module in JPMS), and disjoint cast checks for sealed source types (JLS 5.5).

#### Pattern Matching and Unnamed `_`

- `instanceof` type patterns (JEP 394) with JLS 6.3.1 (expressions) and JLS 6.3.2 (statements) flow-sensitive scoping across `&&`, `||`, `!`, `?:`, `if`/`else`, and loops. Then `if (o instanceof String s)` compiles.
- Record patterns in `instanceof` (JEP 440): nested deconstruction, `var` components, generic record pattern inference, and `MatchException` wrapping accessor exceptions.
- Type patterns in `switch` (JEP 441) for statements and expressions: `case null`, `case null, default`, and JLS 14.11.1 dominance, lowered via `SwitchBootstraps.typeSwitch`.
- Guards: `when` with JLS 16.2.9 DA/DU propagation into guarded arms, false-guard fallthrough to subsequent case labels, no dominance by guarded patterns, and restart loops.
- Enum constants in pattern `switch`: qualified ones, simple-name wildcard selector capture reconciliation per the paired JLS 25 §6.5.6.1 / §14.11.1 entry in [Known `javac` Bugs](JAVAC-BUGS.md), and lowering via `typeSwitch`/`enumSwitch`; add `CONSTANT_Dynamic` tag 17 interning and emission in `classfile/pool.rs` and `classfile/writer.rs` for `EnumDesc` bootstrap arguments on qualified enum constants with non-enum selectors.
- Exhaustiveness (JLS 14.11.1.1) over enums and sealed hierarchies with generic instantiation pruning, and `MatchException` fallbacks.
- Record patterns in `switch`, with exhaustiveness over record Cartesian products.
- Unnamed variables `_` (JEP 456), promoting `_` from `Ident` to a dedicated JLS 3.9 keyword token, across locals, loops, `try-with-resources`, `catch`, and lambdas: preserving side effects and resource closing, forbidding reads, rejecting `class _` and uninitialized `int _;` with `NJP0001`, and emitting `EXCEPTION_PARAMETER` (`0x42`) on unnamed `catch`/multi-catch parameters.
- Unnamed patterns: rejecting bare `_` as a top-level `CasePattern` (including guarded `case _ when`, multi-label `case _, ...`, and modified or annotated bare `_`) and modified or annotated `_` in record patterns per `CaseUnderscoreWhen`, `CaseAnnotatedUnderscore`, and `RecordAnnotatedUnderscore` in [Known `javac` Bugs](JAVAC-BUGS.md), and reconciling unnamed pattern `LOCAL_VARIABLE` type annotations per `UnnamedCatchTypeAnn`.
- Explicit preview boundary: reject JEP 507 primitive patterns, primitive `instanceof`, and `long`/`float`/`double`/`boolean` `switch` with structured diagnostics.

#### Completion of the Milestone

- Exit criteria: corpus exercises exhaustive sealed + record + guarded pattern switches, colon switch expressions and arrow switch statements, switch expressions containing `try`/`catch`/`finally` and `synchronized` over live operand stacks (including `yield` unwinding `finally` and monitors under `-Xverify:all`), `non-sealed` subtraction expressions alongside modifier-position `non-sealed`, reflection over `Record` (including varargs components) and `PermittedSubclasses`, compact constructor validation, `MatchException` behavior, flow-scoping and guard DA/DU edge cases, unnamed `_`, and negative tests for `class _`, `int _;`, reading `_`, `case null, String s`, local/anonymous subclasses of `sealed` types, empty `sealed` types, dominance, exhaustiveness, and JEP 507.

### Java 25 Finalized Features and Module System (JEP 513, JPMS, JEP 511, JEP 512)

#### Flexible Constructor Bodies (JEP 513, JLS 8.8.7, 16.9, JVMS 4.10.1.9)

- Statements before `super(...)`/`this(...)` that do not use the object: the early construction context forbids `this` reads/escapes/method calls, `super(...)`/`this(...)` inside any nested block or statement, including `try`, and `return` in prologues (JLS 8.8.7). Includes `UninitializedThis` in stack-map frames, also for `try`/`catch`. Then a constructor can check its arguments first.
- Assignments of fields before the call: permitting simple assignment (`putfield` on `UninitializedThis`) to uninitialized current-class non-`final` fields before `super(...)` or `this(...)`, and to blank `final` fields before `super(...)` only (forbidding blank-`final` assignment before `this(...)` per JLS 16.9 DU). Forbidden are reading or compound-assigning current-class instance fields, assigning current-class instance fields that declare initializers, all `super.f` reads and `super.f = expr` writes (both instance and `static`, even when hidden by a subclass field), and chained early field writes (`this.a.x = 2`, `super.a.x = 2`, `C.this.a.x = 2`) per `PrologueSuperField`, `PrologueSuperStatic`, and `PrologueChainedAssign` in [Known `javac` Bugs](JAVAC-BUGS.md) (while reconciling early-construction `this.staticField = expr` per the paired JLS 25 §15.8.3 / `JDK-8373719` entry).
- Inner and local classes: reading `Outer.this` and captured locals inside prologues from synthetic constructor parameter slots rather than `getfield` on `UninitializedThis` (forbidden by JVMS 4.10.1.9), while initializing `this$0` and `val$x` via `putfield` immediately before `super(...)` (never before `this(...)`); and non-canonical record and enum `this(...)` prologues.

#### Java Platform Module System (JPMS, JLS 7.7, JVMS 4.7.25–4.7.26)

- `module-info.java` as syntax and class file: `open`, `module`, `requires [transitive] [static]`, `exports [to]`, `opens [to]`, `uses`, `provides ... with ...`, and module annotations, compiled to `module-info.class` (`ACC_MODULE`, `super_class = 0` requiring `Option<String>` in `classfile/model.rs`, `CONSTANT_Module` tag 19, `CONSTANT_Package` tag 20, `Module`, `ModulePackages`; `ModuleMainClass` is populated by packaging tools rather than `javac`). The harness compares `module-info` classes.
- Module graph: resolution over `jimage` and `--module-path`, automatic/unnamed modules, and split-package and cycle checks. The harness runs modules on `--module-path`.
- Accessibility by readability and exports, and `sealed` class locality generalized to same-named-module.
- Service providers: validation of `uses` and `provides` (rejecting `enum` service types, non-static inner-class providers, and inaccessible enclosing provider types per [Known `javac` Bugs](JAVAC-BUGS.md)).
- Several modules in one compilation: `--module-source-path`.

#### Module Imports and Compact Source Files

- Module Import Declarations (JEP 511, JLS 7.5.5, 6.4.1): `import module M;` importing public top-level types from packages exported to the current module by `M` (or packages exported unqualifiedly or qualifiedly to `M` when `M` is the current module) and modules read by virtue of reading `M` (including `requires transitive` and implied readability among automatic modules), with exact JLS shadowing precedence (local/enclosing > single-type/static > same-package > on-demand/`java.lang.*` > module imports) and reference-time ambiguity checks.
- Compact Source Files and Instance Main Methods (JEP 512, JLS 7.3, 8.1.8, 12.1.4): in `ast`/`sema`, model `CompactCompilationUnit` with an implicitly declared unnamed-package `final` class symbol and implicit `import module java.base;`, forbid `package`, explicit constructors, static/instance initializer blocks, and naming the implicit class in source, and enforce JLS 7.3/8.1.8 compile-time validation requiring a non-`private` candidate `void main(String[])` / `void main()` on compact source files only (without rejecting ordinary classes); in `desugar`, materialize the implicit class body (`ACC_FINAL | ACC_SUPER`, no `ACC_SYNTHETIC` per JLS 8.1.8/13.1) and its package-private default no-arg constructor (flags `0x0000`, no `ACC_SYNTHETIC`); verify JLS 12.1.4 runtime launcher priority and non-private no-arg constructor rules at runtime via `java` (including ordinary classes with private constructors and `void main()`). The harness needs program arguments and the source launcher.

#### Completion of the Milestone

- Exit criteria: corpus verifies JEP 513 prologues across normal, inner (reading `Outer.this`/enclosing members before both `super(...)` and `this(...)`), record, enum, and prologue-`try`/`catch` classes under `-Xverify:all` (plus negative tests for blank-`final` assignment before `this(...)`, initialized-field assignment, current-class instance field reads, `super.f` reads and `super.f = expr` writes, and chained early field writes `this.a.x = 2` / `super.a.x = 2` / `C.this.a.x = 2` in prologues), multi-module JPMS compilation and readability enforcement, `import module java.base;` shadowing/ambiguity, JEP 512 compact source files executing via `java`, and ordinary classes with `private` constructors plus `void main()` compiling cleanly.

### Lexical, Platform, Multi-Error Recovery, and `javac` CLI Completeness

#### Lexical Completeness

- Line terminators: align `Diagnostic::render` with JLS 3.4 (`CRLF`, bare `CR`, and bare `LF` each counted as one line terminator and stripped from rendered `source_line`).
- Numbers: enforce JLS 3.10.2 float/double overflow-to-infinity and nonzero underflow-to-zero rejection (`NJL0001`), JLS 3.10.1/3.10.2 strictly-between-digits underscore validation (preserving octal `0_7`), and empty hex/binary/exponent rejection; add hexadecimal floating-point literals (JLS 3.10.2).
- Text Blocks (JEP 378): incidental whitespace stripping, `CR`/`CRLF` normalization, `\<LineTerminator>`, `\s` preservation, and the 65,535-byte ASCII text-block limit in [Known `javac` Bugs](JAVAC-BUGS.md).
- Identifiers: Unicode 16.0 `Character.isJavaIdentifierStart`/`Part` tables (including supplementary code points and ignorable code points), honoring the JLS-first divergences (`JDK-8399079` and ignorable keyword classification) in [Known `javac` Bugs](JAVAC-BUGS.md).

#### Modifiers, Attributes, and Platform

- Remaining modifiers: `native` (code-less methods), `strictfp` (JEP 306: accepted with warning, never emitting `ACC_STRICT` in major 69), `volatile`, and `transient`.
- `--release 25` / `-source 25` / `-target 25` validation (against exported `lib/modules` or `$JAVA_HOME/lib/ct.sym`, refusing releases `< 25` with structured `NJC1001`/`NJS1001` diagnostics while class-file emission targets major version 69).
- Debugging attributes: `-parameters` (`MethodParameters` on all methods/constructors), and `-g` / `-g:{none,lines,vars,source}` (`LocalVariableTable`, `LocalVariableTypeTable`).

#### Diagnostics

- `DiagnosticSink` in place of fail-fast `CompileResult<T>`, with `Type::Error` poisoning in `sema` to suppress cascades.
- Parser synchronization points (members, blocks, statements), so that one file reports several syntax errors.
- Warnings: `Severity::Warning` (`@Deprecated`, reflective `PreviewFeature(reflective = true)` APIs, unchecked/raw/varargs heap pollution, `strictfp`, `-Xlint`, `-Werror`, `-nowarn`).

#### Command Line

- Source and output options: `-d`, `-cp`/`-classpath`/`--class-path`, `-sourcepath`, `-implicit`, `-encoding`, `-Xpkginfo`, `-version`, and `@argfiles`. The options of the entries above (`--release`/`-source`/`-target`, `-parameters`, `-g`, `-Xlint`, `-Werror`, `-nowarn`) have the names and forms of `javac` too.
- Module options: `--module-path`/`-p`, `--module-source-path`, `--add-modules`, `--add-exports`, `--add-reads`, and `--limit-modules`.

#### Completion of the Milestone

- Real projects: corpus compiles and passes real multi-module Java 25 projects (including self-compiling Java tools in the repo and curated OpenJDK langtools-style conformance suites) with verified bytecode, deterministic output, and full diagnostic recovery.
- Exit criteria: unit tests verify `Diagnostic::render` line, column, source line, and caret placement across `LF`, bare `CR`, `CRLF`, and mixed endings; positive fixtures verify octal `0_7`, Unicode 16.0 identifiers, hexadecimal floats, and text blocks; negative tests reject invalid underscore positions, float/double overflow and underflow, and empty hex/binary/exponent literals (`NJL0001`).

## Deferred Ideas

Unordered non-active improvements to promote only on concrete demand:

- CI BuildKit cache export and restore when cold Docker build latency becomes a bottleneck.
- Automated baseline-versus-current benchmark comparison with interleaved runs and per-metric deltas when active compiler-performance work begins.
- Constant-pool frequency prioritization for narrow `ldc` indices only if measured code-size or runtime data justifies multi-pass interning.
- Lightweight grammar or mutation-based differential fuzzing (using `javac` as the legality oracle with no duplicated `sema`) only if real-world corpus testing leaves uncovered compiler edges.
