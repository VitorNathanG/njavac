//! Methods of the bound of a type variable that a value does not have, because the class that the
//! bound induces inherits a concrete method instead (JLS 25 §4.4, §4.9, §8.4.8).

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface List = <E:{O}>{O}
    interface Texts
      varargs m([{S}){S}
      l(LList;){S} = (LList<{S}>;){S}
      n({S}){S}
    class Gen : - Texts = <T:{O}>{O}LTexts;
      m({O}){S} = (TT;){S}
      varargs m([{O}){S}
      l({O}){S} = (TT;){S}
      n({C}){S}
    abstract class Own = <T::{C}>{O}
      varargs abstract m([{C}){S} = ([TT;){S}
      m([{S}){S}
      varargs m([{O}){S}
    abstract class Shape = <T:LShape<TT;>;>{O}
      abstract same(LShape;)Z = (TT;)Z
      same({S})Z
      self()LShape; = ()TT;
    abstract class Pair = <A:{O}B:{O}>{O}
      abstract k({O})V = (TA;)V
      k({S})V
      varargs abstract n([{O})V = ([TA;)V
      n({O})V = (TB;)V
    abstract class Same = <A:{O}B::LRuns;>{O}
      varargs abstract w({O}[{S})V = (TA;[{S})V
      w(LRuns;[{S})V = (TB;[{S})V
    class Word = <X:{S}:LRuns;>{O}
      own()LBox; = ()LBox<+LOwn<TX;>;>;
      same()LBox; = ()LBox<+LSame<TX;TX;>;>;
    class Twin = <X:{O}>{O}
      pair()LBox; = ()LBox<+LPair<TX;[TX;>;>;
      list()LBox; = ()LBox<+LPair<TX;LList<TX;>;>;>;
      runs()LRan; = ()LRan<+LPair<TX;TX;>;>;
    abstract class Par = <A:{O}B:TA;>{O}
      abstract k({O})V = (TB;)V
      k({S})V
      k({S}{S})V
    abstract class Store = <T::LRuns;>{O}
      abstract k(LRuns;)V = (TT;)V
      k({S})V
    abstract class Bare
      abstract run(){S}
      run({S}){S}
    class Box = <T:{O}>{O}
      it(){O} = ()TT;
    class Near = <T::LTexts;>{O}
      it()LTexts; = ()TT;
    class Only : - Texts = <T:{O}>{O}LTexts;
      m({O}){S} = (TT;){S}
    interface Runs
    class Ran = <T::LRuns;>{O}
      it()LRuns; = ()TT;
    class Use
      arrays()LBox; = ()LBox<+LGen<[{S}>;>;
      near()LNear; = ()LNear<+LGen<[{S}>;>;
      lists()LBox; = ()LBox<+LGen<LList;>;>;
      texts()LBox; = ()LBox<+LGen<{S}>;>;
      any()LBox; = ()LBox<+LGen<*>;>;
      own()LBox; = ()LBox<+LOwn<{S}>;>;
      shape()LShape; = ()LShape<*>;
      twin()LTwin; = ()LTwin<*>;
      par()LBox; = ()LBox<+LPar<**>;>;
      stored()LBox; = ()LBox<+LStore<+LList<*>;>;>;
      word()LWord; = ()LWord<*>;
      none()LBox; = ()LBox<+LOnly<[{S}>;>;
      ran()LRan; = ()LRan<+LGen<[{S}>;>;
      bare()LBox; = ()LBox<+LBare;>;
      exact()LGen; = ()LGen<[{S}>;
      list()LList; = ()LList<{S}>;";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

#[track_caller]
fn assert_selected(library: &Library, code: &str, expected: &str) {
    let found = references(library, &in_method(code));
    assert!(
        found.last().unwrap().ends_with(expected),
        "{code}: {found:?}"
    );
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u) {{ {code} }} }}")
}

#[test]
fn a_method_that_is_not_inherited_is_not_selected() {
    let (_root, library) = library();
    let m_of_objects = "m:([Ljava/lang/Object;)Ljava/lang/String;";
    let l_of_type = "l:(Ljava/lang/Object;)Ljava/lang/String;";
    for (code, expected) in [
        ("u.arrays().it().m(\"a\");", m_of_objects),
        // The concrete method does not fit the number of arguments.
        ("u.arrays().it().m(\"a\", \"b\");", m_of_objects),
        // It fits itself.
        (
            "u.arrays().it().m(new String[0]);",
            "m:(Ljava/lang/Object;)Ljava/lang/String;",
        ),
        // The interface is the declared bound, too.
        ("u.near().it().m(\"a\");", m_of_objects),
        // With another bound the class that both induce is searched.
        ("u.ran().it().m(\"a\");", m_of_objects),
        // The signature is the erasure of the other one.
        ("u.lists().it().l(u.list());", l_of_type),
        // The class declares both methods.
        ("u.own().it().m(\"a\");", m_of_objects),
        // The erasure of `X` is that of its first bound.
        ("u.word().own().it().m(null, null);", m_of_objects),
    ] {
        assert_selected(&library, code, expected);
    }
    // Only the method that is not inherited fits.
    for call in [
        "u.none().it().m(\"a\", \"b\");",
        // The type variable of another capture is in both signatures.
        "u.twin().pair().it().n(null, null);",
        // One type variable is the argument for both type parameters.
        "u.word().same().it().w(null, \"a\", \"b\");",
    ] {
        let (code, message) = refusal(&library, &in_method(call));
        assert_eq!(code, SemanticError, "{call}: {message}");
        assert!(
            message.starts_with("cannot find method"),
            "{call}: {message}"
        );
    }
}

#[test]
fn other_methods_are_kept() {
    let (_root, library) = library();
    let m_of_texts = "m:([Ljava/lang/String;)Ljava/lang/String;";
    for (code, expected) in [
        // The signatures differ for these type arguments.
        ("u.texts().it().m(\"a\", \"b\");", m_of_texts),
        ("u.any().it().m(\"a\", \"b\");", m_of_texts),
        // No other method has the signature.
        (
            "u.arrays().it().n(\"a\");",
            "n:(Ljava/lang/String;)Ljava/lang/String;",
        ),
        ("u.bare().it().run();", "run:()Ljava/lang/String;"),
        // The type argument is the type variable of another capture, whose erasure is `Shape`.
        (
            "u.shape().self().same(\"a\");",
            "same:(Ljava/lang/String;)Z",
        ),
        // The declaration of the class of this value inherits the method.
        ("u.exact().m(\"a\");", m_of_texts),
        // A bound beside the class.
        ("u.twin().runs().it().k(\"a\");", "k:(Ljava/lang/String;)V"),
        // The methods that cannot be compared do not fit the number of arguments, and the one that
        // does is concrete.
        (
            "u.par().it().k(\"a\", \"b\");",
            "k:(Ljava/lang/String;Ljava/lang/String;)V",
        ),
    ] {
        assert_selected(&library, code, expected);
    }
}

#[test]
fn a_call_is_refused_if_it_is_not_known_what_is_inherited() {
    let (_root, library) = library();
    for call in [
        // The erasure of the type variable of `Twin` is needed, but it is also inside the other
        // type argument.
        "u.twin().pair().it().k(\"a\");",
        "u.twin().list().it().k(\"a\");",
        // The bound of the type parameter is another type parameter.
        "u.par().it().k(\"a\");",
        // The bound of the wildcard is no subtype of that of the type parameter.
        "u.stored().it().k(\"a\");",
    ] {
        let (code, message) = refusal(&library, &in_method(call));
        assert_eq!(code, UnsupportedSemantic, "{call}: {message}");
        assert_eq!(
            message,
            "a call of method `k` on a value whose type variable can lack a method of its bound \
             is unsupported"
        );
    }
}
