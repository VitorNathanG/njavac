//! Names of inner classes of generic classes, the objects that `e.new In()` creates, and the
//! parameters of the constructors.

use super::class_path::library_failure;
use super::inheritance::{accept, refuse};
use super::library_members::refusal;
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::class_path;

/// `D` extends `Outer` with a type argument and `R` extends the raw type. The file of `Gone`
/// is missing, and `Misfit` gives `Outer` one type argument too many.
const CLASSES: &str = "
    class p/Outer = <T:{O}>{O}
    class p/Outer$In
      get(){O} = ()TT;
      static make()V
      static field count I
      put({O})V = (TT;)V
      static varargs put([{O})V
      set({O})V = (TT;)V
      static set({C})V
    static class p/Outer$In$Nested
    static class p/Outer$In$NestedG = <Q:{O}>{O}
      static make()V
      static field count I
    static class p/Outer$In$NestedG$Part
    static interface p/Outer$In$NestedG$Face
    class p/Outer$Ex : java/lang/Exception
    class p/Outer$Gen = <S:{O}>{O}
      get(){O} = ()TT;
      own(){O} = ()TS;
      static make()V
      static field count I
    class p/Outer$Gen$Inner
      get(){O} = ()TT;
    static class p/Outer$Gen$Fixed
    class p/Outer$Heir : p/Box = Lp/Box<TT;>;
    class p/Outer$ByT = <U:TT;>{O}
    class p/Outer$Mid
    class p/Outer$Mid$Deep
      get(){O} = ()TT;
    static class p/Outer$Fixed
    package class p/Outer$Near
    class p/Outer$Choice
      <init>(Lp/Outer;{O})V = (TT;)V
      <init>(Lp/Outer;{C})V
    class p/D : p/Outer = Lp/Outer<{S}>;
      take(Lp/Outer$In;)V = (Lp/Outer<{S}>.In;)V
    class p/Misfit : p/Outer = Lp/Outer<{S}{S}>;
    class p/OfInt : p/Outer = Lp/Outer<{I}>;
    class p/Box = <A:{O}>{O}
    static class p/Box$Held
    class p/Box$E : p/Outer = Lp/Outer<TA;>;
    class q/D : p/Outer = Lp/Outer<{S}>;
    class p/R : p/Outer
    class p/LowD : p/D = <T:{O}>Lp/D;
    class p/GenD : p/Outer = <T:{O}>Lp/Outer<{S}>;
    class p/DM : p/Outer$Mid = Lp/Outer<{S}>.Mid;
    class p/Plain
    class p/Plain$Box
    class p/Plain$Gen = <S:{O}>{O}
    class p/SubPlain : p/Plain
    class p/Gone$Mid
      get(){O} = ()TT;
    class p/Gone$Mid$Deep
    class p/OfGone : p/Gone$Mid = Lp/Gone<{S}>.Mid;
    class p/Use
      ints()Lp/Outer$In; = ()Lp/Outer<{I}>.In;
      texts()Lp/Outer; = ()Lp/Outer<{S}>;
      gone()Lp/Gone$Mid;";

/// The members that the method `f` of the last class of `program` refers to.
fn used(library: &Library, program: &str) -> Vec<String> {
    references_of(accept(library, program).last().unwrap())
}

#[test]
fn a_name_has_the_type_arguments_of_the_class_that_inherits_it() {
    let (_root, library) = class_path(CLASSES);
    let methods = "static void o(Object x) {} static void o(String x) {} \
                   static void o(Integer x) {}";
    let check = |program: &str, class: &str| {
        let program = program.replace("{o}", methods);
        let expected = format!("static X.o:(Ljava/lang/{class};)V");
        assert_eq!(
            used(&library, &program).last(),
            Some(&expected),
            "{program}"
        );
    };
    for (ty, class) in [
        ("p.D.In", "String"),
        ("p.D.Mid.Deep", "String"),
        ("p.D.Gen<Integer>", "String"),
        ("p.D.Gen", "Object"),
        ("p.D.Gen.Inner", "Object"),
        ("p.Outer.In", "Object"),
        ("p.R.In", "Object"),
        ("p.GenD.In", "Object"),
        // The superclass `D` of the raw type is its own erasure.
        ("p.LowD.In", "String"),
        ("p.LowD.Gen<Integer>", "String"),
        // `DM` extends an inner class of a parameterized type.
        ("p.DM.Deep", "String"),
        ("p.Box<Integer>.E.In", "Integer"),
        ("p.Box.E.In", "Object"),
    ] {
        check(
            &format!("class X {{ {{o}} void f({ty} x) {{ o(x.get()); }} }}"),
            class,
        );
    }
    for (program, class) in [
        (
            "class X extends p.D { {o} void f(In x) { o(x.get()); } }",
            "String",
        ),
        (
            "class X extends p.D { {o} void f(Gen<X> x) { o(x.get()); } }",
            "String",
        ),
        (
            "class X extends p.D { {o} void f(Gen<Integer> x) { o(x.own()); } }",
            "Integer",
        ),
        (
            "class X extends p.R { {o} void f(In x) { o(x.get()); } }",
            "Object",
        ),
        (
            "class X extends p.D { {o} void f() { o(new In().get()); } }",
            "String",
        ),
        // A member of `X` hides the inherited one.
        (
            "class X extends p.D { class In { Integer get() { return 1; } } {o} \
             class Y { void f(In x) { o(x.get()); } } }",
            "Integer",
        ),
        // Here the name is not one that a class around the place inherits.
        (
            "class X extends p.D { {o} void f(p.Outer.In x) { o(x.get()); } }",
            "Object",
        ),
        (
            "import p.Outer.*; class X { {o} void f(In x) { o(x.get()); } }",
            "Object",
        ),
        (
            "import p.D.*; import p.Outer.*; class X { {o} void f(In x) { o(x.get()); } }",
            "Object",
        ),
        (
            "import p.Outer.*; import p.D.*; class X { {o} void f(In x) { o(x.get()); } }",
            "Object",
        ),
        // `R` extends a raw type.
        (
            "import p.R.*; class X { {o} void f(In x) { o(x.get()); } }",
            "Object",
        ),
        // A generic class without type arguments is raw, whichever class is imported or around.
        (
            "class X extends p.D { {o} void f(Gen x) { o(x.get()); o(new Gen().get()); } }",
            "Object",
        ),
        (
            "import p.D.*; class X { {o} void f(Gen x) { o(x.get()); } }",
            "Object",
        ),
        (
            "import p.Outer.In; class X extends p.D { {o} void f(In x) { o(x.get()); } }",
            "String",
        ),
    ] {
        check(program, class);
    }
    // The innermost class around the place that has the member counts.
    for (superclass, class) in [
        ("p.OfInt", "Integer"),
        ("p.R", "Object"),
        ("Object", "String"),
    ] {
        check(
            &format!(
                "class X extends p.D {{ {{o}} class Y extends {superclass} {{ \
                 void f(In x) {{ o(x.get()); }} }} }}"
            ),
            class,
        );
    }
    // The parameters of a constructor and of a method have these types, too.
    for (body, expected) in [
        (
            "new Choice(\"x\");",
            "special p/Outer$Choice.<init>:(Lp/Outer;Ljava/lang/Object;)V",
        ),
        ("t(u.texts().new In());", "virtual X.t:(Lp/Outer$In;)V"),
        ("t(u.ints());", "virtual X.t:(Ljava/lang/Object;)V"),
    ] {
        let program = format!(
            "class X extends p.D {{ void t(In x) {{}} void t(Object x) {{}} \
             void f(p.Use u) {{ {body} }} }}"
        );
        assert_eq!(used(&library, &program).last().unwrap(), expected, "{body}");
    }
}

#[test]
fn a_wrong_use_of_a_name_with_type_arguments_from_a_class_is_refused() {
    let (_root, library) = class_path(CLASSES);
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`NestedG` needs type arguments as a member of a parameterized type",
                &["class X { p.D.In.¦NestedG x; }"],
            ),
            (
                SemanticError,
                "`Gen` cannot have type arguments as a member of a raw type",
                &[
                    "class X { p.Outer.¦Gen<X> x; }",
                    "class X { p.R.¦Gen<X> x; }",
                    "class X { p.GenD.¦Gen<X> x; }",
                    "class X extends p.R { ¦Gen<X> x; }",
                    "import p.Outer.Gen; class X { ¦Gen<X> x; }",
                ],
            ),
            // The specification does not say whether the class is raw.
            (
                UnsupportedSemantic,
                "the type of `In` through an import of a class that inherits it is unsupported",
                &[
                    "import p.D.*; class X { ¦In x; }",
                    "import p.D.*; class X { void f() { ¦In.make(); } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "the type of `Gen` through an import of a class that inherits it is unsupported",
                &["import p.D.*; class X { ¦Gen<X> x; }"],
            ),
            (
                UnsupportedSemantic,
                "the type arguments that `In` gets from the class around it are unsupported",
                &[
                    "class X { p.Misfit.¦In x; }",
                    "class X extends p.Misfit { Object o = new ¦In(); }",
                ],
            ),
            (
                SemanticError,
                "the type argument is not within the bound of the type parameter `U`",
                &["class X extends p.D { ByT<¦Integer> x; }"],
            ),
            (
                SemanticError,
                "an array of `p.Outer.In` with a type argument other than `?` cannot be created",
                &["class X extends p.D { Object o = new ¦In[1]; }"],
            ),
            (
                SemanticError,
                "`instanceof` cannot test the type arguments of `p.Outer.In` for a value of the type \
                 `Object`",
                &["class X { boolean f(Object o) { return ¦o instanceof p.D.In; } }"],
            ),
            (
                SemanticError,
                "`In` is not a subclass of `Throwable`",
                &["class X extends p.D { void f() throws ¦In { } }"],
            ),
            (
                UnsupportedSemantic,
                "an exception with type arguments from the class around it is unsupported",
                &["class X extends p.D { void f() throws ¦Ex { } }"],
            ),
        ],
    );
    accept(&library, "class X extends p.D { ByT<String> x; }");
    // The class file of a class around is missing.
    let program = "class X { void f(p.OfGone.Deep x) {} }";
    let (_, reason) = library_failure(&library, program);
    assert_eq!(reason, "p/Gone: the class is missing");
}

#[test]
fn a_method_is_searched_in_the_type_that_the_name_denotes() {
    let (_root, library) = class_path(CLASSES);
    // `put(T)` does not take the number as a member of `Outer<String>.In`.
    for (class, name) in [("X", "p.D.In"), ("X extends p.D", "In")] {
        let program = format!("class {class} {{ void f() {{ {name}.put(5); }} }}");
        let expected = "static p/Outer$In.put:([Ljava/lang/Object;)V";
        assert_eq!(used(&library, &program).last().unwrap(), expected);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "non-static method `set` cannot be referenced from a static context",
                &["class X { void f() { p.D.In.¦set(\"\"); } }"],
            ),
            (
                SemanticError,
                "non-static method `put` cannot be referenced from a static context",
                &["class X { void f() { p.Outer.In.¦put(5); } }"],
            ),
        ],
    );
    // A generic class without type arguments is raw here, although no type could have this name.
    for name in ["p.D.In", "p.D.In.NestedG"] {
        let program = format!("class X {{ int f() {{ {name}.make(); return {name}.count; }} }}");
        accept(&library, &program);
    }
}

#[test]
fn a_class_literal_names_the_class_without_type_arguments() {
    let (_root, library) = class_path(CLASSES);
    for (name, class) in [
        ("p.D.In", "p.Outer.In"),
        ("p.D.In.NestedG", "p.Outer.In.NestedG"),
        ("In", "p.Outer.In"),
    ] {
        let program = format!(
            "import p.D.*; class X {{ static void o(Object x) {{}} \
             static void o(Class<{class}> x) {{}} void f() {{ o({name}.class); }} }}"
        );
        let expected = "static X.o:(Ljava/lang/Class;)V";
        assert_eq!(used(&library, &program).last().unwrap(), expected, "{name}");
    }
}

#[test]
fn a_method_overrides_one_with_a_parameter_of_an_inherited_class() {
    let (_root, library) = class_path(CLASSES);
    accept(
        &library,
        "class X extends p.D { @Override public void take(In x) {} }",
    );
    let (code, message) = refusal(
        &library,
        "class X extends p.D { public void take(p.OfInt.In x) {} }",
    );
    assert_eq!(code, SemanticError, "{message}");
}

#[test]
fn a_clause_names_a_type() {
    let (_root, library) = class_path(CLASSES);
    for source in [
        "class X extends p.Outer.In { X(p.Outer o) { o.super(); } }",
        "class X extends p.R { class Y extends In {} }",
        "class X extends p.D.Gen { X(p.D o) { o.super(); } }",
        "import static p.Outer.Fixed; class X extends Fixed {}",
        "class X { Object o = new p.Outer.In.NestedG.Part() {}; }",
        "class X { Object f(p.Plain p) { return p.new Gen() {}; } }",
    ] {
        accept(&library, source);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`NestedG` needs type arguments as a member of a parameterized type",
                &[
                    "class X extends p.D.In.¦NestedG {}",
                    "class X extends p.D.In.¦NestedG.Part {}",
                    "class X implements p.D.In.¦NestedG.Face {}",
                    "class X { Object o = new p.D.In.¦NestedG() {}; }",
                    "class X extends p.D { static class Y extends In.¦NestedG {} }",
                ],
            ),
            // The classes of all clauses come before the types.
            (
                SemanticError,
                "cannot find symbol `p.None`",
                &["class X extends p.D.In.NestedG {} | class Y extends ¦p.None {}"],
            ),
            (
                UnsupportedSemantic,
                "extending the inner class `In` of a generic class is unsupported",
                &[
                    "class X extends ¦p.D.In { X(p.D o) { o.super(); } }",
                    "class X extends p.D { class Y extends ¦In {} }",
                    "class X extends p.D { Object o = new ¦In() {}; }",
                ],
            ),
            (
                UnsupportedSemantic,
                "extending the inner class `Deep` of a generic class is unsupported",
                &["class X extends ¦p.D.Mid.Deep { X(p.D.Mid o) { o.super(); } }"],
            ),
            (
                UnsupportedSemantic,
                "the type of `In` through an import of a class that inherits it is unsupported",
                &["import p.D.*; class X extends ¦In {}"],
            ),
            (
                UnsupportedSemantic,
                "`NestedG` without type arguments in a value that can have a raw type is \
                 unsupported",
                &["import p.D.*; class X extends In.¦NestedG {}"],
            ),
            (
                UnsupportedSemantic,
                "the type arguments that `Deep` gets from the class around it are unsupported",
                &["import p.D.*; class X { Mid.¦Deep x; }"],
            ),
            (
                UnsupportedSemantic,
                "the static class `Held` of a generic class in a type that can be raw is unsupported",
                &["import p.D.*; class X { Heir.¦Held x; }"],
            ),
        ],
    );
}

#[test]
fn names_of_raw_types_and_static_classes_are_accepted() {
    let (_root, library) = class_path(CLASSES);
    for name in ["p.Outer.Mid.Deep", "p.D.Fixed", "p.SubPlain.Box"] {
        accept(&library, &format!("class X {{ void f({name}[] x) {{}} }}"));
    }
    // The type of the first class does not matter, or it is raw.
    for source in [
        "class X extends In.Nested {}",
        "class X extends Gen.Fixed {}",
        "class X { void f(Fixed a, In.Nested b, In.NestedG<X> c, Gen.Fixed d, Gen.Inner e) {} }",
    ] {
        accept(&library, &format!("import p.D.*; {source}"));
    }
    accept(&library, "class X { void f() throws p.Outer.Ex {} }");
    accept(&library, "class X extends p.D.In.Nested {}");
    // `q.D` does not inherit a class with package access.
    let imported = "package p; import p.Outer.Near; class X extends q.D { void f(Near x) {} }";
    accept(&library, imported);
}

#[test]
fn a_raw_parameter_accepts_an_inner_class_with_type_arguments() {
    let (_root, library) = class_path(CLASSES);
    let program = "class X { void t(p.Outer.In x) {} void t(Object x) {} \
                   void f(p.Use u) { t(u.ints()); } }";
    let expected = [
        "virtual p/Use.ints:()Lp/Outer$In;",
        "virtual X.t:(Lp/Outer$In;)V",
    ];
    assert_eq!(used(&library, program), expected);
}

#[test]
fn a_created_object_has_the_type_arguments_of_its_enclosing_instance() {
    let (_root, library) = class_path(CLASSES);
    let program = |body: &str| {
        format!("class X {{ void o(Object x) {{}} void o(String x) {{}} void f() {{ {body} }} }}")
    };
    for outer in ["Outer", "R"] {
        let found = used(
            &library,
            &program(&format!("o(new p.{outer}().new In().get());")),
        );
        assert_eq!(found.last().unwrap(), "virtual X.o:(Ljava/lang/Object;)V");
        let found = used(
            &library,
            &program(&format!("new p.{outer}().new Choice(\"x\");")),
        );
        let expected = "special p/Outer$Choice.<init>:(Lp/Outer;Ljava/lang/CharSequence;)V";
        assert_eq!(found.last().unwrap(), expected);
    }
    accept(&library, &program("p.Outer.In i = new p.D().new In();"));
    // `D` has the type argument also below a raw type.
    for outer in ["new p.D()", "new p.LowD()", "new p.Use().texts()"] {
        let found = used(&library, &program(&format!("o({outer}.new In().get());")));
        assert_eq!(found.last().unwrap(), "virtual X.o:(Ljava/lang/String;)V");
        let found = used(&library, &program(&format!("{outer}.new Choice(\"x\");")));
        let expected = "special p/Outer$Choice.<init>:(Lp/Outer;Ljava/lang/Object;)V";
        assert_eq!(found.last().unwrap(), expected);
    }
    for (body, message) in [
        // It is not known whether the type is raw.
        (
            "new p.Use().gone().get();",
            "a missing or damaged class file in the result of method `get` is unsupported",
        ),
        (
            "(this == null ? new p.Use().texts() : new p.Outer()).new Choice(\"x\");",
            "a type argument whose effect is not known in a call of constructor `Choice` is unsupported",
        ),
    ] {
        let expected = (UnsupportedSemantic, message.to_owned());
        assert_eq!(refusal(&library, &program(body)), expected, "{body}");
    }
}

/// The signatures leave out the enclosing instance, except that of the second constructor of
/// `Self`. Those of `Odd` do not agree with the descriptors.
const CONSTRUCTORS: &str = "
    abstract interface p/Coll = <T:{O}>{O}
    class p/List : java/lang/Object p/Coll = <T:{O}>{O}Lp/Coll<TT;>;
    class p/Plain
    class p/Plain$Self
      <init>(Lp/Plain;Lp/Plain;Lp/List;)V = (Lp/Plain;Lp/List<{S}>;)V
      <init>(Lp/Plain;Lp/List;)V = (Lp/Plain;Lp/List<{S}>;)V
    class p/Plain$Odd
      <init>(Lp/Plain;Lp/List;I)V = (Lp/List<{S}>;)V
      <init>(Lp/Plain;Lp/List;)V = (Lp/Set<{S}>;)V
      size()I
    class p/Num = <T:Ljava/lang/Number;>{O}
    class p/Num$Tee
      <init>(Lp/Num;Ljava/lang/Number;)V = (TT;)V
    class p/Num$Pair
      <init>(Lp/Num;Lp/List;{O})V = (Lp/List<*>;{O})V
      <init>(Lp/Num;Lp/List;{S})V
    class p/Num$Orphan : gone/Base
      <init>(Lp/Num;Lp/List;)V = (Lp/List<*>;)V
      <init>(Lp/Num;Lp/Coll;)V = (Lp/Coll<*>;)V
    class p/Num$Odd
      <init>(Lp/Num;Lp/List;I)V = (Lp/List<{S}>;)V
    class p/Use
      strings()Lp/List; = ()Lp/List<{S}>;
      ints()Lp/List; = ()Lp/List<{I}>;
      raw()Lp/List;
      num()Lp/Num; = ()Lp/Num<{I}>;";

#[test]
fn a_constructor_has_the_parameter_types_of_its_signature() {
    let (_root, library) = class_path(CONSTRUCTORS);
    let program =
        |body: &str| format!("class X {{ void f(p.Use u, p.Plain o, p.Num raw) {{ {body} }} }}");
    for (body, descriptor) in [
        (
            "o.new Self(o, u.strings());",
            "p/Plain$Self.<init>:(Lp/Plain;Lp/Plain;Lp/List;)V",
        ),
        (
            "o.new Self(u.strings());",
            "p/Plain$Self.<init>:(Lp/Plain;Lp/List;)V",
        ),
        // The class file of the superclass is missing.
        (
            "raw.new Orphan(u.raw());",
            "p/Num$Orphan.<init>:(Lp/Num;Lp/List;)V",
        ),
        // The raw type has the erasure of the bound.
        (
            "raw.new Tee(1.5);",
            "p/Num$Tee.<init>:(Lp/Num;Ljava/lang/Number;)V",
        ),
        (
            "raw.new Pair(u.raw(), \"\");",
            "p/Num$Pair.<init>:(Lp/Num;Lp/List;Ljava/lang/String;)V",
        ),
    ] {
        let found = used(&library, &program(body));
        assert_eq!(found.last().unwrap(), &format!("special {descriptor}"));
    }
    accept(
        &library,
        "class X { int f(p.Plain.Odd o) { return o.size(); } }",
    );
    for (body, class) in [
        ("o.new Self(o, u.ints());", "Self"),
        ("o.new Self(u.ints());", "Self"),
        ("raw.new Tee(\"\");", "Tee"),
    ] {
        let message = format!("no suitable overload found for constructor `{class}`");
        let expected = (SemanticError, message);
        assert_eq!(refusal(&library, &program(body)), expected, "{body}");
    }
    let mismatch = "a mismatch in the class files";
    // The constructor has types with type arguments where the raw type has erasures.
    let ambiguous = "reference to constructor `Pair` is ambiguous".to_owned();
    let found = refusal(&library, &program("u.num().new Pair(u.raw(), \"\");"));
    assert_eq!(found, (SemanticError, ambiguous));
    for (body, class, reason) in [
        ("o.new Odd(u.strings(), 1);", "Odd", mismatch),
        ("o.new Odd(u.strings());", "Odd", mismatch),
        ("raw.new Odd(u.strings(), 1);", "Odd", mismatch),
    ] {
        let message = format!("{reason} in a call of constructor `{class}` is unsupported");
        let expected = (UnsupportedSemantic, message);
        assert_eq!(refusal(&library, &program(body)), expected, "{body}");
    }
}
