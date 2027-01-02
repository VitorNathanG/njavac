//! Source classes whose superclass or superinterfaces are raw types of class files.

use super::inheritance::{accept, refuse};
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::test_library::class_files::class_path;

const CLASSES: &str = "
    interface p/Order = <T:{O}>{O}
      abstract order({O})I = (TT;)I
    interface p/OrderOfStrings : - p/Order = {O}Lp/Order<{S}>;
    class p/List = <E:{O}>{O}
    class p/Box = <T:{O}>{O}
      get(){O} = ()TT;
      put(Lp/List;)V = (Lp/List<TT;>;)V
    class p/Failing = <E:Ljava/lang/Exception;>{O}
      run()V throws java/lang/Exception = ()V^TE;
    class p/Self = <T::Lp/Order<TT;>;>{O}
    interface p/M = <T:{O}>{O}
      m({O})V = (TT;)V
    class p/Integers : - p/M = {O}Lp/M<{I}>;
    class p/Again : p/Integers p/M = <T:{O}>Lp/Integers;Lp/M<{I}>;";

#[test]
fn raw_types_have_erased_members() {
    let (_root, library) = class_path(CLASSES);
    for source in [
        "class X implements p.Order { public int order(Object o) { return 0; } }",
        "class X extends p.Box { public void put(p.List l) {} }",
        "class X { p.Order o = new p.Order() { public int order(Object o) { return 0; } }; }",
    ] {
        accept(&library, source);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "class `X` does not implement the abstract method `order` of `p.Order`",
                &["class ¦X implements p.Order { public int order(X o) { return 0; } }"],
            ),
            (
                SemanticError,
                "class `X` inherits `p.Order` with different type arguments",
                &["abstract class ¦X implements p.Order, p.OrderOfStrings {}"],
            ),
            (
                SemanticError,
                "cannot assign `Object` to `String`",
                &["class X extends p.Box { String s = get¦(); }"],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `p.Box` that it does not override",
                &["class X extends p.Box { public void ¦put(p.List<String> l) {} }"],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by method `run`",
                &["class X extends p.Failing { void f() { ¦run(); } }"],
            ),
            // `X` is a subtype of the raw `p.Order` only.
            (
                SemanticError,
                "the type argument is not within the bound of the type parameter `T`",
                &["abstract class X implements p.Order { p.Self<¦X> s; }"],
            ),
            (
                UnsupportedSemantic,
                "a type whose methods `m` depend on a type argument whose effect is not known is \
                 unsupported",
                &["class X extends p.Again { public void ¦m(Integer i) {} }"],
            ),
        ],
    );
}
