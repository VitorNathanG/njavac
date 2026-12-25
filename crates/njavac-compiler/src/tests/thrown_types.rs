use super::class_path::{Root, compile};
use super::decode_full_class;
use super::library_members::{class_path, refusal};
use crate::diagnostic::DiagnosticCode::SemanticError;
use crate::library::Library;

const UNREPORTED: &str = "unreported checked exception thrown by method `m`";
const NEVER_THROWN: &str = "the `try` block never throws `IOException`";

/// `A` throws its type parameter, and the other classes give it a class.
const CLASSES: &str = "
    class A = <X:Ljava/lang/Exception;>{O}
      m()V throws java/lang/Exception = ()V^TX;
      two()V throws java/io/IOException,java/lang/Exception = ()V^Ljava/io/IOException;^TX;
      hidden()V throws java/lang/Exception = <X:Ljava/lang/Exception;>()V^TX;
      cut(I)V throws java/lang/Exception = ()V^TX;
      left()V throws java/lang/Exception,java/lang/Error = ()V^TX;
    class B : A = LA<Ljava/lang/RuntimeException;>;
    class RawB : A
    class Io : A = LA<Ljava/io/IOException;>;
    class Pass : A = <Y:Ljava/lang/Exception;>LA<TY;>;
    class Through : Pass = LPass<Ljava/lang/RuntimeException;>;
    class Generic : A = <T:{O}>LA<Ljava/lang/RuntimeException;>;
    class Fixed : Generic = LGeneric<{S}>;
    class AboveB : B = <T:{O}>LB;
    class Other : A = LA<{S}>;
    class Missing : A = LA<LGone;>;
    class Count : A = LA<Ljava/lang/RuntimeException;{S}>;
    class Lost : Gone = <X:Ljava/lang/Exception;>LGone;
      <init>(I)V throws java/lang/Exception = (I)V^TX;
    interface H
      abstract hidden()V = <X:Ljava/lang/Exception;>()V
    interface I
      abstract m()V
    interface J = <X:Ljava/lang/Exception;>{O}
      abstract m()V throws java/lang/Exception = ()V^TX;
    interface K
      abstract m()V throws java/lang/Exception
    abstract class Both : - J K = {O}LJ<Ljava/lang/RuntimeException;>;LK;
    interface Twice : - J J2 = {O}LJ<Ljava/lang/RuntimeException;>;LJ2;
    interface J2 : - J = {O}LJ<Ljava/io/IOException;>;
    class Made = <X:Ljava/lang/Exception;>{O}
      <init>(I)V throws java/lang/Exception = (I)V^TX;
    class Taker = <T:{O}X:Ljava/lang/Exception;>{O}
      m({O})V throws java/lang/Exception = (TT;)V^TX;
    class Text : Taker = LTaker<{S}Ljava/lang/RuntimeException;>;
    class Closed : - java/lang/AutoCloseable = <X:Ljava/lang/Exception;>{O}Ljava/lang/AutoCloseable;
      close()V throws java/lang/Exception = ()V^TX;
    class Quiet : Closed = LClosed<Ljava/lang/RuntimeException;>;";

fn check(library: &Library, source: &str, expected: Option<&str>) {
    match expected {
        None => {
            compile(library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
        }
        Some(expected) => {
            let (code, message) = refusal(library, source);
            assert_eq!(code, SemanticError, "{source}");
            assert!(message.contains(expected), "{source}: {message}");
        }
    }
}

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

#[test]
fn a_call_throws_the_class_that_the_type_argument_gives() {
    let (_root, library) = library();
    for (class, call, expected) in [
        ("A", "a.m()", Some(UNREPORTED)),
        ("B", "a.m()", None),
        ("RawB", "a.m()", Some(UNREPORTED)),
        ("Io", "a.m()", Some(UNREPORTED)),
        ("Through", "a.m()", None),
        ("Fixed", "a.m()", None),
        // The raw type of a class has erased members of its generic supertypes only.
        ("Generic", "a.m()", Some(UNREPORTED)),
        ("AboveB", "a.m()", None),
        // The class files leave the exception open or do not fit together.
        ("Missing", "a.m()", Some(UNREPORTED)),
        ("Count", "a.m()", Some(UNREPORTED)),
        ("Twice", "a.m()", Some(UNREPORTED)),
        // One of two inherited methods permits less than the other.
        ("Both", "a.m()", None),
        // The signature leaves a parameter out.
        ("B", "a.cut(1)", None),
        ("B", "a.two()", Some("thrown by method `two`")),
        ("B", "a.left()", Some("thrown by method `left`")),
        ("Quiet", "a.close()", None),
        ("Closed", "a.close()", Some("thrown by method `close`")),
    ] {
        let source = format!("class X {{ void f({class} a) {{ {call}; }} }}");
        check(&library, &source, expected);
    }
}

#[test]
fn thrown_types_reach_each_kind_of_call_and_catch_clauses() {
    let (_root, library) = library();
    let handled = |class: &str, exception: &str| {
        format!(
            "class X {{ void f({class} a) {{ try {{ a.m(); }} catch ({exception} e) {{ }} }} }}"
        )
    };
    for (source, expected) in [
        (handled("Io", "java.io.IOException"), None),
        (handled("B", "java.io.IOException"), Some(NEVER_THROWN)),
        (handled("A", "java.io.IOException"), Some(UNREPORTED)),
        // `String` is no exception.
        (handled("Other", "Exception"), None),
        // A constructor does not need the superclass, whose class file is missing.
        (
            "class X { void f() { try { new Lost(1); } catch (Exception e) { } } }".into(),
            None,
        ),
        ("class X extends B { void f() { super.m(); } }".into(), None),
        (
            "class X extends B { class In { void f() { m(); } } }".into(),
            None,
        ),
        (
            "class X extends Io { class In { void f() { m(); } } }".into(),
            Some(UNREPORTED),
        ),
        (
            "class X { void f() { new Made(1); } }".into(),
            Some("unreported checked exception"),
        ),
        ("class X { void f(Quiet q) { try (q) { } } }".into(), None),
        (
            "class X { void f(Closed q) { try (q) { } } }".into(),
            Some("unreported"),
        ),
    ] {
        check(&library, &source, expected);
    }
}

#[test]
fn inherited_methods_have_the_thrown_types_of_the_class() {
    let (_root, library) = library();
    let inherited = "throws a checked exception that is not permitted by the method of `I`";
    for (source, expected) in [
        ("class X extends B implements I { }", None),
        ("class X extends Io implements I { }", Some(inherited)),
        // The type parameter of the method hides that of the class.
        (
            "class X extends B implements H { }",
            Some("throws a checked exception that is not permitted by the method of `H`"),
        ),
        // Only the erasure of the overridden clause counts.
        (
            "class X extends B { public void m() throws Exception { } }",
            None,
        ),
        (
            "class X extends B { public void m() throws Throwable { } }",
            Some("throws a checked exception that is not permitted by the method of `A`"),
        ),
    ] {
        check(&library, source, expected);
    }
}

#[test]
fn a_bridge_declares_the_exceptions_of_the_overridden_declaration() {
    let (_root, library) = library();
    let units = compile(
        &library,
        &["class X extends Text { public void m(String s) { } }"],
    );
    let class = decode_full_class(&units.unwrap()[0].classes[0].bytes);
    let methods = class.methods.iter().filter(|it| it.name == "m");
    let found: Vec<_> = methods
        .map(|it| (it.descriptor.as_str(), it.exceptions.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("(Ljava/lang/String;)V", None),
            (
                "(Ljava/lang/Object;)V",
                Some(vec!["java/lang/Exception".to_owned()])
            ),
        ]
    );
}
