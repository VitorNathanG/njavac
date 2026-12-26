//! Calls with arguments whose primitive type the source shows, beside methods whose parameter types
//! are not known.

use super::class_path::{compile, references};
use super::decode_full_class;
use super::library_members::refusal;
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    class Of = <T:{O}>{O}
      field v {O} = TT;
    class U
      static m(I)V
      static m([{O})V = <T:{O}>([TT;)V
      static one(I)I
      static one({O})I = <T:{O}>(TT;)I
      static box({I})V
      static box({O})V = <T:{O}>(TT;)V
      static bounded({N})V = <T:{N}>(TT;)V
      static bounded({O})V
      static chained({N})V = <A:{N}B:TA;>(TB;)V
      static chained({O})V
      static ordered(Ljava/lang/Comparable;)V = <T::Ljava/lang/Comparable<TT;>;>(TT;)V
      static ordered({O})V
      varargs static any([{O})V = <T:{O}>([TT;)V
      static any({O})V
      varargs static sum(I[{N})V = <T:{N}>(I[TT;)V
      varargs static sum(I[{O})V
      static many()V
      varargs static many([{O})V = <T:{O}>([TT;)V
      static only([{O})V = <T:{O}>([TT;)V
      static other(Ljava/lang/Runnable;)V = <T:{O}>(TT;)V
      static other({O})V
      static hidden(I{N})V = <T:{N}>(TT;)V
      static hidden({O}{O})V
      static absent(LGone;)V = <T:LGone;>(TT;)V
      static absent(I)V
      static two([{O}I)V = <T:{O}>([TT;I)V
      static two([II)V
    class Num = <T:{N}>{O}
      set({N})V = (TT;)V
      set({O})V
      sub({N})V = <U:TT;>(TU;)V
      sub({O})V
    class Mid : Num = LNum<Ljava/lang/Boolean;>;
    class Made
      <init>([{O})V = <T:{O}>([TT;)V
      <init>(I)V
    interface Ops
      m(I)V
      m([{O})V = <T:{O}>([TT;)V
    class pack/Q
      protected field n I
    class pack/P
      static field x I
      static field of LOf; = LOf<{I}>;";

const OBJECT: &str = "Ljava/lang/Object;";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", "Ljava/lang/Number;"))
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ int n; static int s; int[] ints; X x; String[] names; X x() {{ return this; }} \
         int g() {{ return 1; }} void f(boolean c, int[] a, int[][] grid, Integer boxed, \
         U u, String text) {{ {code} }} }}"
    )
}

/// Check that each call selects the method with these parameters, whatever its arguments call.
fn select(rows: &[(&str, &str)]) {
    let (_root, library) = library();
    for (call, parameters) in rows {
        let name = &call[..call.find('(').unwrap()];
        let expected = format!("static {name}:({parameters})");
        let found = references(&library, &in_method(&format!("{call};")));
        let is_selected = found.iter().any(|it| it.starts_with(&expected));
        assert!(is_selected, "{call}: {found:?}");
    }
}

/// Check that each call is refused because it is not known whether a method is applicable.
fn refuse(calls: &[&str]) {
    let (_root, library) = library();
    for call in calls {
        let reason = "a generic method or a type without support";
        assert_undecided(&library, &in_method(&format!("{call};")), reason);
    }
}

fn assert_undecided(library: &Library, source: &str, reason: &str) {
    let (code, message) = refusal(library, source);
    assert_eq!(code, UnsupportedSemantic, "{source}: {message}");
    let expected = format!("{reason} in a call of");
    assert!(message.starts_with(&expected), "{source}: {message}");
}

#[test]
fn a_method_that_no_type_argument_makes_applicable_is_left_out() {
    select(&[
        ("U.m(1)", "I"),
        ("U.m('a')", "I"),
        // The phase without boxing comes first.
        ("U.one(1)", "I"),
        // The bound of the type parameter, also through another one.
        ("U.bounded(true)", OBJECT),
        ("U.chained(true)", OBJECT),
        ("U.ordered(a)", OBJECT),
        // No type parameter stands for a component of the array, or for a number as an array. The
        // component of the parameter counts only for variable arity.
        ("U.any(a)", OBJECT),
        ("U.any(1)", OBJECT),
        // One of the arguments is enough.
        ("U.two(a, 1)", "[II"),
        ("U.sum(1, 2, true)", "I[Ljava/lang/Object;"),
        ("U.many()", ""),
    ]);
}

#[test]
fn a_method_that_can_be_applicable_is_not_left_out() {
    refuse(&[
        "U.box(1)",
        "U.bounded(1)",
        "U.chained(1)",
        "U.ordered(1)",
        "U.sum(1, 2, 3)",
        // An array of arrays is an array of objects.
        "U.any(grid)",
        // The signature names another type than the descriptor, or fewer parameters.
        "U.other(1)",
        "U.hidden(1, true)",
        // The class file is missing.
        "U.absent(1)",
    ]);
}

#[test]
fn a_call_without_an_applicable_method_is_an_error() {
    let (_root, library) = library();
    for call in ["U.m(1.5)", "U.only(1)", "U.only(a)", "U.two(grid, true)"] {
        let (code, message) = refusal(&library, &in_method(&format!("{call};")));
        assert_eq!(code, SemanticError, "{call}: {message}");
        let expected = "no suitable overload found for";
        assert!(message.starts_with(expected), "{call}: {message}");
    }
}

#[test]
fn the_form_of_an_argument_shows_its_type() {
    let expressions = [
        "s",
        "n",
        "X.s",
        "this.n",
        "x.n",
        "(x).n",
        "X.this.n",
        "pack.P.x",
        "a.length",
        "this.ints.length",
        "names.length",
        "a[0]",
        "grid[0][1]",
        "new int[] { 1 }[0]",
        "new int[2].length",
        "(int) 1L",
        "(1)",
        "-n",
        "n + a[0] * 2",
        "boxed + 1",
        "n++",
        "--a[0]",
        "n = 2",
        "x.n += 2",
        "c ? 1 : n",
        // The type does not depend on what is called here.
        "a[g()]",
        "(int) x().g()",
        "n = g()",
        "g() > 0 ? 1 : 2",
    ];
    let calls = expressions.map(|it| (format!("U.m({it})"), "I"));
    let others = [
        "U.bounded(c)",
        "U.bounded(!text.equals(boxed))",
        "U.bounded(g() > 0)",
        "U.bounded(c && g() > 0)",
        "U.bounded(text instanceof String)",
        "U.any(2L)",
        "U.any(1.5f)",
        "U.any((float) g())",
        "U.any(new int[2])",
        "U.any((int[]) x().ints)",
        "U.any(ints)",
        "U.any(grid[0])",
    ];
    let others = others.map(|it| (it.to_owned(), OBJECT));
    let calls = calls.iter().chain(&others);
    let rows: Vec<_> = calls.map(|(call, it)| (call.as_str(), *it)).collect();
    select(&rows);
}

#[test]
fn another_argument_is_not_evident() {
    refuse(&[
        "U.m(g())",
        "U.m(-g())",
        "U.m(1 + g())",
        "U.m(c ? g() : 1)",
        "U.m(x().n)",
        "U.m(x().n++)",
        "U.m(x().n = 1)",
        "U.m(x().ints[0])",
        "U.m(x().names.length)",
        "U.m(x.x.n)",
        "U.m(pack.P.of.v + 1)",
        "U.m(boxed)",
        "U.m(text)",
        "U.m((c ? a : ints)[0])",
        "U.any(c ? a : ints)",
        "U.any(c ? 1 : text)",
        "U.two(a, g())",
        "U.two(a, boxed)",
    ]);
}

#[test]
fn a_field_behind_an_accessor_shows_its_type() {
    let (_root, library) = library();
    let source =
        "class X extends pack.Q { class In { void f() { U.m(X.this.n); U.m(X.super.n); } } }";
    let units = compile(&library, &[source]).unwrap_or_else(|error| panic!("{error:?}"));
    let mut classes = units[0].classes.iter();
    let inner = classes.find(|it| it.binary_name == "X$In").unwrap();
    let mut found = references_of(&decode_full_class(&inner.bytes));
    found.retain(|it| it.starts_with("static U."));
    assert_eq!(found, ["static U.m:(I)V"; 2]);
}

#[test]
fn only_a_call_that_is_on_no_value_leaves_a_method_out() {
    refuse(&["u.m(1)", "new Made(1)"]);
    let (_root, library) = library();
    for (source, expected) in [
        (
            "class X extends U { void f() { super.m(1); } }",
            "static U.m:(I)V",
        ),
        (
            "class X extends U { void f() { m(1); } }",
            "static X.m:(I)V",
        ),
        (
            "class X implements Ops { void f() { Ops.super.m(1); } }",
            "special interface Ops.m:(I)V",
        ),
    ] {
        let found = references(&library, source);
        let is_found = found.iter().any(|it| it.starts_with(expected));
        assert!(is_found, "{source}: {found:?}");
    }
}

#[test]
fn the_bound_of_a_type_parameter_of_a_class_proves_nothing() {
    let (_root, library) = library();
    // The class files disagree: `Boolean` is outside the bound.
    for (call, reason) in [
        ("set(true)", "a mismatch between class files"),
        ("sub(true)", "a generic method or a type without support"),
    ] {
        let source = format!("class X extends Mid {{ void f() {{ {call}; }} }}");
        assert_undecided(&library, &source, reason);
    }
}
