//! Local variables with type arguments: their syntax and their use (JLS 25 §3.5, §4.3, §4.5.1,
//! §6.5.6.1).

use super::class_path::references;
use super::library_members::refusal;
use super::units::assert_refused;
use crate::diagnostic::DiagnosticCode::{
    CodegenError, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    class Q
    interface p/Far = <T:{O}>{O}
    class L = <T:{O}>{O}
      get(){O} = ()TT;
      all()LL; = ()LL<LL<TT;>;>;
    interface M = <A:{O}B:{O}>{O}
    class Use
      field ints LL; = LL<{I}>;
      field lists [LL; = [LL<{I}>;
      static take({S})V
      static take({C})V
      static take({O})V";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(int n, Use u) {{ {code} }} }}")
}

#[test]
fn each_kind_of_declaration_takes_type_arguments() {
    let (_root, library) = library();
    for ty in [
        "L<Q>",
        "L<?>",
        "L<? extends Q>",
        "L<? super int[]>",
        "L<X[][]>",
        "L<L<Q>[]>",
        "L<L<Q[]>>",
        "L<? extends L<L<Q>>>",
        "L<L<L<L<Q>>>>",
        "L<M<L<L<Q>>, L<L<L<Q>>>>>",
        "M<Q, L<? super M<?, p.Far<Q>>>>",
        "p.Far<Q>",
    ] {
        references(&library, &in_method(&format!("{ty} x;")));
    }
    for statement in [
        "final L<L<Q>> x = null, y;",
        "for (L<L<Q>> x = null; n > 0; ) { }",
        "for (L<L<Q>> x : (L[]) null) { }",
        "switch (n) { case 1: L<L<Q>> x = null; }",
    ] {
        references(&library, &in_method(statement));
    }
    let message = "`L` has 1 type parameters, but 2 type arguments are given";
    for statement in [
        "L<Q, Q> x;",
        "for (L<Q, Q> x = null; n > 0; ) { }",
        "for (L<Q, Q> x : (L[]) null) { }",
        "try (L<Q, Q> x = null) { }",
    ] {
        let found = refusal(&library, &in_method(statement));
        assert_eq!(found, (SemanticError, message.to_owned()), "{statement}");
    }
    assert_refused(
        ParseError,
        "a local declaration is not allowed here",
        &[&in_method("if (n > 0) ¦L<Q> x = null;")],
    );
}

#[test]
fn errors_in_type_arguments_have_a_position() {
    for (code, message, statement) in [
        (ParseError, "expected a type, found `>`", "final L<¦> x;"),
        (ParseError, "expected a type, found `>`", "final L<Q, ¦> x;"),
        (
            ParseError,
            "expected a type, found `>`",
            "final L<? super ¦> x;",
        ),
        (ParseError, "expected `>`, found `x`", "final L<Q¦ x;"),
        (ParseError, "expected `>`, found `x`", "final L<L<Q>¦ x;"),
        (
            ParseError,
            "expected `>`, found `&`",
            "final L<? extends Q¦ & Q> x;",
        ),
        // Only a part of the token closes the type arguments.
        (
            ParseError,
            "expected identifier, found `>`",
            "final L<Q>¦> x;",
        ),
        (
            ParseError,
            "expected identifier, found `>>`",
            "final L<Q>¦>> x;",
        ),
        (
            ParseError,
            "expected identifier, found `>`",
            "final L<L<Q>>¦> x;",
        ),
        (
            ParseError,
            "expected identifier, found `;`",
            "final L<L<Q>>¦;",
        ),
        (
            ParseError,
            "`var` cannot be used as a type name",
            "final L<¦var> x;",
        ),
        (ParseError, PRIMITIVE, "final L<¦int> x;"),
        (ParseError, PRIMITIVE, "final L<? extends ¦int> x;"),
        // The first error in the text counts.
        (ParseError, PRIMITIVE, "final L<¦int>.In x;"),
        (UnsupportedSyntax, BEFORE_DOT, "L<Q>¦.In x;"),
        (UnsupportedSyntax, BEFORE_DOT, "L<L<Q>¦.In> x;"),
        (
            UnsupportedSyntax,
            "parameterized type is unsupported",
            "Object x = this.new ¦In<Q>();",
        ),
        (
            UnsupportedSyntax,
            "parameterized type is unsupported",
            "Object x = this.new ¦In<>();",
        ),
    ] {
        assert_refused(code, message, &[&in_method(statement)]);
    }
}

const PRIMITIVE: &str = "a primitive type cannot be a type argument or its bound";
const BEFORE_DOT: &str = "type arguments before a `.` are unsupported";

#[test]
fn a_divided_token_does_not_change_the_next_file() {
    // The name is missing at the position among the tokens that the `>>` has in the first file.
    assert_refused(
        ParseError,
        "expected identifier, found `;`",
        &[
            "class X { void f() { L<L<Q>> x; } }",
            "class Y { int a; int b; int c; int¦ ; }",
        ],
    );
}

#[test]
fn arrays_of_a_parameterized_type_are_unsupported() {
    let (_root, library) = library();
    let message = "an array of a parameterized type is unsupported";
    for code in [
        "L<Q>[] x;",
        "L<Q> x[];",
        "L<Q> x, y[];",
        "for (L<Q>[] x : (L[][]) null) { }",
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found, (UnsupportedSemantic, message.to_owned()), "{code}");
    }
}

#[test]
fn an_array_in_a_type_argument_has_at_most_255_dimensions() {
    let (_root, library) = library();
    let code = |dims| in_method(&format!("L<Q{}> x;", "[]".repeat(dims)));
    references(&library, &code(255));
    assert_eq!(refusal(&library, &code(256)).0, CodegenError);
}

/// The descriptor of the last method to which the code refers.
fn called(library: &Library, code: &str) -> String {
    let found = references(library, &in_method(code));
    let last = found.last().unwrap();
    last.split_once(':').unwrap().1.to_owned()
}

#[test]
fn the_type_arguments_count_in_an_expression() {
    let (_root, library) = library();
    for (ty, expected) in [
        ("L<String>", "(Ljava/lang/String;)V"),
        ("L<? extends String>", "(Ljava/lang/String;)V"),
        ("L<? super String>", "(Ljava/lang/Object;)V"),
        ("L<?>", "(Ljava/lang/Object;)V"),
        ("L", "(Ljava/lang/Object;)V"),
    ] {
        let code = format!("{ty} x = null; Use.take(x.get());");
        assert_eq!(called(&library, &code), expected, "{ty}");
    }
    let code = "L<String> x = null; L<L<String>> y = x.all(); Use.take(y.get().get());";
    assert_eq!(called(&library, code), "(Ljava/lang/String;)V");
    // Both wildcards are one type argument.
    references(
        &library,
        &in_method("L<L<? extends Object>> x = null; L<L<?>> y = x;"),
    );
}

#[test]
fn a_value_needs_fitting_type_arguments() {
    let (_root, library) = library();
    let message = "cannot assign `L` to `L` with other type arguments";
    for code in [
        "L<String> x = u.ints;",
        "L<String> x; x = u.ints;",
        "L<? super String> x = u.ints;",
        "for (L<String> x : u.lists) { }",
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found, (SemanticError, message.to_owned()), "{code}");
    }
    references(
        &library,
        &in_method("L<? super Integer> x = u.ints; L<?> y = x; L<String> z; z = (L) null;"),
    );
}
