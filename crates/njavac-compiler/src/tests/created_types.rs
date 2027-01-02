//! Objects created with type arguments: the choice of the constructor and the type of the value
//! (JLS 25 §15.9, §15.9.1, §15.9.3).

use super::class_path::{compile, references};
use super::decode_full_class;
use super::library_members::refusal;
use super::library_rules::references_and_arrays;
use super::units::assert_refused;
use crate::diagnostic::DiagnosticCode::{ParseError, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    class L = <T:{O}>{O}
      get(){O} = ()TT;
    class Box = <T:{O}>{O}
      <init>(LL;)V = (LL<+TT;>;)V
      <init>({O})V
      get(){O} = ()TT;
    class Two = <T:{O}>{O}
      <init>({O})V = (TT;)V
      <init>({S})V
    class Many = <T:{O}>{O}
      varargs <init>([{O})V = ([TT;)V
    class Own = <T:{O}>{O}
      <init>({O}{O})V = <U:{O}>(TU;TT;)V
    class Fail = <X:Ljava/lang/Exception;>{O}
      <init>(LL;)V throws java/lang/Exception = (LL<TX;>;)V^TX;
    class Out = <T:Ljava/lang/Exception;>{O}
    class Out$Fail
      <init>(LOut;LL;)V throws java/lang/Exception = (LL;)V^TT;
    class Early : Out = LOut<Ljava/lang/InterruptedException;>;
    class Num = <N:Ljava/lang/Number;>{O}
    class Plain
    class Plain$In = <T:{O}>{O}
      <init>(LPlain;{O})V = (TT;)V
    class Sink
      static take({S})V
      static take({O})V";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!("class X extends Plain {{ void f(L<String> s, L<Integer> i, L raw) {{ {code} }} }}")
}

#[test]
fn the_type_arguments_decide_which_constructor_is_called() {
    let (_root, library) = library();
    for (creation, expected) in [
        ("new Box<String>(s)", "Box.<init>:(LL;)V"),
        ("new Box<Object>(s)", "Box.<init>:(LL;)V"),
        ("new Box<String>(raw)", "Box.<init>:(LL;)V"),
        ("new Box<String>(i)", "Box.<init>:(Ljava/lang/Object;)V"),
        ("new Two<Integer>(1)", "Two.<init>:(Ljava/lang/Object;)V"),
        (
            "new In<String>(\"\")",
            "Plain$In.<init>:(LPlain;Ljava/lang/Object;)V",
        ),
    ] {
        let found = references(&library, &in_method(&format!("{creation};")));
        assert_eq!(
            found.last().unwrap(),
            &format!("special {expected}"),
            "{creation}"
        );
    }
    let found = refusal(&library, &in_method("new Two<String>(\"\");"));
    assert!(found.1.contains("is ambiguous"), "{found:?}");
    for (creation, code) in [
        ("new Many<String>(1)", SemanticError),
        ("new In<String>(1)", SemanticError),
        ("new Own<String>(1, \"\")", UnsupportedSemantic),
    ] {
        let found = refusal(&library, &in_method(&format!("{creation};")));
        assert_eq!(found.0, code, "{creation}");
    }
}

#[test]
fn a_variable_arity_constructor_takes_an_array_of_the_type_argument() {
    let (_root, library) = library();
    for (ty, element) in [("String", "java/lang/String"), ("L<String>", "L")] {
        let units = compile(
            &library,
            &[&in_method(&format!("new Many<{ty}>(null, null);"))],
        )
        .unwrap();
        let class = decode_full_class(&units[0].classes[0].bytes);
        let method = class.methods.iter().find(|it| it.name == "f").unwrap();
        let found = references_and_arrays(&class, method);
        assert!(found.contains(&format!("anewarray {element}")), "{found:?}");
    }
}

#[test]
fn the_created_object_keeps_its_type_arguments() {
    let (_root, library) = library();
    // An argument that needs an unchecked conversion does not erase them.
    for argument in ["s", "raw"] {
        let code = format!("Sink.take(new Box<String>({argument}).get());");
        let found = references(&library, &in_method(&code));
        let expected = "static Sink.take:(Ljava/lang/String;)V";
        assert_eq!(found.last().unwrap(), expected, "{argument}");
    }
    let found = refusal(&library, &in_method("L<Object> x = new L<String>();"));
    assert_eq!(found.0, SemanticError);
}

#[test]
fn the_type_arguments_give_the_thrown_types() {
    let (_root, library) = library();
    let source = |creation: &str, clause: &str| {
        format!("class X {{ void f(L raw) {clause} {{ {creation}; }} }}")
    };
    // The erasure after an unchecked conversion is that of the type argument, not of the bound.
    for argument in ["null", "raw"] {
        let unchecked = format!("new Fail<RuntimeException>({argument})");
        references(&library, &source(&unchecked, ""));
        let checked = format!("new Fail<InterruptedException>({argument})");
        references(&library, &source(&checked, "throws InterruptedException"));
        assert_eq!(refusal(&library, &source(&checked, "")).0, SemanticError);
    }
    let raw = source("new Fail(raw)", "throws InterruptedException");
    assert_eq!(refusal(&library, &raw).0, SemanticError);
    // The class around a simple name gives the type arguments.
    let source = |clause: &str| {
        format!("class X extends Early {{ void f() {clause} {{ new Fail(null); }} }}")
    };
    references(&library, &source("throws InterruptedException"));
    assert_eq!(refusal(&library, &source("")).0, SemanticError);
}

#[test]
fn a_created_type_has_well_formed_type_arguments_without_wildcards() {
    let (_root, library) = library();
    references(&library, &in_method("new L<L<?>>();"));
    let found = refusal(&library, &in_method("new Num<String>();"));
    assert_eq!(found.0, SemanticError);
    let wildcard = "a created object cannot have a wildcard as a type argument";
    for (code, message, creation) in [
        (SemanticError, wildcard, "new Comparable<¦?>()"),
        (SemanticError, wildcard, "new Comparable<¦? extends X>()"),
        (SemanticError, wildcard, "new Comparable<¦? super X>()"),
        // An error of the class or of the arguments comes later.
        (
            SemanticError,
            wildcard,
            "new Missing<X, ¦?, Missing>(missing)",
        ),
        (
            ParseError,
            "expected a type, found `)`",
            "new Comparable<X, ¦)",
        ),
    ] {
        let source = format!("class X {{ Object f = {creation}; }}");
        assert_refused(code, message, &[&source]);
    }
}
