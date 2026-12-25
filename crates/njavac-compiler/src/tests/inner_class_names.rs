//! Names of inner classes of generic classes, and the objects that `e.new In()` creates.

use super::class_path::compile;
use super::inheritance::{accept, refuse};
use super::library_members::refusal;
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::UnsupportedSemantic;
use crate::library::Library;
use crate::test_library::class_files::class_path;

const NAME: &str = "a type with type arguments from its enclosing class is unsupported";

/// `D` extends `Outer` with a type argument and `R` extends the raw type. The files of `Gone`
/// and of the superclass of `Half` are missing.
const CLASSES: &str = "
    class p/Outer = <T:{O}>{O}
    class p/Outer$In
      get(){O} = ()TT;
      static make()V
    static class p/Outer$In$Nested
    class p/Outer$Gen = <S:{O}>{O}
    class p/Outer$Mid
    class p/Outer$Mid$Deep
    static class p/Outer$Fixed
    package class p/Outer$Near
    class p/Outer$Choice
      <init>(Lp/Outer;{O})V = (TT;)V
      <init>(Lp/Outer;{C})V
    class p/D : p/Outer = Lp/Outer<{S}>;
    class q/D : p/Outer = Lp/Outer<{S}>;
    class p/R : p/Outer
    class p/LowD : p/D = <T:{O}>Lp/D;
    class p/GenD : p/Outer = <T:{O}>Lp/Outer<{S}>;
    class p/DM : p/Outer$Mid = Lp/Outer<{S}>.Mid;
    class p/Plain
    class p/Plain$Box
    class p/SubPlain : p/Plain
    class p/Gone$Mid
      get(){O} = ()TT;
    class p/Gone$Mid$Deep
    class p/OfGone : p/Gone$Mid = Lp/Gone<{S}>.Mid;
    class p/Half : gone/Base = <T:{O}>Lgone/Base;
    class p/Half$In
    class p/Use
      ints()Lp/Outer$In; = ()Lp/Outer<{I}>.In;
      texts()Lp/Outer; = ()Lp/Outer<{S}>;
      gone()Lp/Gone$Mid;";

/// The members that the method `f` of the last class of `program` refers to.
fn used(library: &Library, program: &str) -> Vec<String> {
    references_of(accept(library, program).last().unwrap())
}

#[test]
fn names_with_type_arguments_from_the_enclosing_class_are_refused() {
    let (_root, library) = class_path(CLASSES);
    let refused = [
        "class X { void f(p.D.¦In[] x) {} }",
        "class X { boolean f(Object x) { return x instanceof p.D.¦In; } }",
        "class X extends p.D { void f(¦In x) {} }",
        "class X extends p.D { void f() { new ¦In(); } }",
        "import p.D.*; class X { void f(¦In x) {} }",
        "import p.D.*; import p.Outer.*; class X { void f(¦In x) {} }",
        "import p.Outer.*; import p.D.*; class X { void f(¦In x) {} }",
        // `D` has no type parameters, so it is not raw below the raw `LowD`.
        "class X { void f(p.LowD.¦In x) {} }",
        "class X { void f(p.DM.¦Deep x) {} }",
        "class X { void f(p.OfGone.¦Deep x) {} }",
        // The name before a dot counts too.
        "class X { void f(p.D.¦Mid.Deep x) {} }",
        "class X { void f() { p.D.¦In.make(); } }",
    ];
    refuse(&library, &[(UnsupportedSemantic, NAME, &refused)]);
}

#[test]
fn names_of_raw_types_and_static_classes_are_accepted() {
    let (_root, library) = class_path(CLASSES);
    for name in [
        "p.Outer.In",
        "p.Outer.Mid.Deep",
        "p.R.In",
        "p.GenD.In",
        "p.D.Gen",
        "p.D.Fixed",
        "p.SubPlain.Box",
    ] {
        accept(&library, &format!("class X {{ void f({name}[] x) {{}} }}"));
    }
    accept(&library, "import p.Outer.*; class X { void f(In x) {} }");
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
    for (body, message) in [
        (
            "o(new p.D().new In().get());",
            "the result or declaration of method `get` is unsupported",
        ),
        (
            "new p.Use().texts().new Choice(\"x\");",
            "a generic or inaccessible type in a call of constructor `Choice` is unsupported",
        ),
        // It is not known whether the type is raw.
        (
            "new p.Use().gone().get();",
            "the result or declaration of method `get` is unsupported",
        ),
        (
            "(this == null ? new p.Use().texts() : new p.Outer()).new Choice(\"x\");",
            "a generic or inaccessible type in a call of constructor `Choice` is unsupported",
        ),
    ] {
        let expected = (UnsupportedSemantic, message.to_owned());
        assert_eq!(refusal(&library, &program(body)), expected, "{body}");
    }
}

#[test]
fn creating_a_declared_inner_class_needs_no_supertype() {
    let (_root, library) = class_path(CLASSES);
    let source = "class X { void f(p.Half o) { o.new In(); } }";
    compile(&library, &[source]).unwrap_or_else(|error| panic!("{error:?}"));
}
