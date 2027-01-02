//! Casts to types with type arguments (JLS 25 §5.1.6.1, §5.1.6.3, §5.5, §15.16).

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{N}` stands for `Number`, and `{P}` for `Comparable`, before its type arguments.
const CLASSES: &str = "
    interface Box = <T:{O}>{O}
      abstract get(){O} = ()TT;
    class Item : - Box = <T:{O}>{O}LBox<TT;>;
      get(){O} = ()TT;
    class TextItem : Item = LItem<{S}>;
    class Num = <T:{N}>{O}
    final class Last
    class Both = <A:LLast;:LBox<*>;>{O}
      get()LLast; = ()TA;
    class Hold = <A:{N}:{P}<TA;>;>{O}
      box()LBox; = ()LBox<TA;>;
    class Use
      hold()LHold; = ()LHold<*>;
      both()LBoth; = ()LBoth<*>;
      static take({S})V
      static take({I})V
      static take({O})V
      static only(LBox;)V = (LBox<{S}>;)V
      static only({O})V";

fn library() -> (Root, Library) {
    let classes = CLASSES.replace("{N}", "Ljava/lang/Number;");
    class_path(&classes.replace("{P}", "Ljava/lang/Comparable"))
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ void f(Object o, Item raw, Item<String> text, Item<Integer>[] items, \
         Box<? extends Number> number, Integer integer, Use u) {{ {code} }} }}"
    )
}

#[test]
fn a_cast_tests_the_class_where_the_type_of_the_operand_does_not_tell_it() {
    let (_root, library) = library();
    for (cast, class) in [
        ("(Box<String>) o", Some("Box")),
        ("(Item<String>) (Box<String>) text", Some("Item")),
        ("(Num<? extends Number>) o", Some("Num")),
        ("(Box<String>[]) o", Some("[LBox;")),
        // These conversions widen.
        ("(Box<?>) text", None),
        ("(Box<?>[]) items", None),
        ("(Box<? extends Comparable<String>>) text", None),
        ("(Comparable<Integer>) 5", None),
        // An unchecked conversion to a supertype of the erasure.
        ("(Box<String>) raw", None),
        ("(Box<Integer>) number", None),
        // The type arguments of the conditional expression are not known.
        ("(Box<String>) (o == raw ? text : number)", None),
        // Only the upper bounds of wildcards are compared.
        ("(Box<? super String>) number", None),
        ("(Box<? extends Comparable<Integer>>) text", None),
        ("(Comparable<? super Number>) integer", None),
        // The text leaves open whether `Number` or `Comparable` decides, but the type is a subtype.
        ("(Box<? extends Comparable<?>>) u.hold().box()", None),
        // A checked conversion, although each object has the class.
        ("(Box<?>) raw", Some("Box")),
        ("(Num<? extends Number>) new Num()", Some("Num")),
        ("(Box<String>[]) new Item[1]", Some("[LBox;")),
    ] {
        let found = references(&library, &in_method(&format!("o = {cast};")));
        let tests = found.iter().filter_map(|it| it.strip_prefix("checkcast "));
        assert_eq!(
            Vec::from_iter(tests),
            Vec::from_iter(class),
            "{cast}: {found:?}"
        );
    }
}

#[test]
fn distinct_type_arguments_prevent_a_cast_that_the_classes_permit() {
    let (_root, library) = library();
    let other = "cannot be converted to `Box` with other type arguments";
    for (cast, message) in [
        ("(Box<Object>) text", other),
        ("(Box<? extends Comparable<String>>) number", other),
        ("(Box<Integer>) new TextItem()", other),
        // An assignment permits this unchecked conversion.
        ("(Box<String>[]) items", "with other type arguments"),
        ("(Item<Integer>) (Box<String>) text", "incompatible types"),
        // A boxed value only widens.
        (
            "(Comparable<? super Number>) 5",
            "with other type arguments",
        ),
        // The bound `Last` has no subclass that could be a `Box`.
        ("(Box<String>) u.both().get()", "incompatible types"),
        ("(Num<String>) o", "not within the bound"),
    ] {
        let (code, found) = refusal(&library, &in_method(&format!("o = {cast};")));
        assert_eq!(code, SemanticError, "{cast}: {found}");
        assert!(found.contains(message), "{cast}: {found}");
    }
    // The leftmost bound `Number` is distinct, and the bound `Comparable` is not.
    let open = "o = (Box<Comparable<String>>) u.hold().box();";
    assert_eq!(refusal(&library, &in_method(open)).0, UnsupportedSemantic);
}

#[test]
fn the_cast_has_the_capture_of_its_type() {
    let (_root, library) = library();
    for (code, expected) in [
        (
            "Use.take(((Box<String>) o).get());",
            "static Use.take:(Ljava/lang/String;)V",
        ),
        (
            "Use.take(((Box<? extends Integer>) o).get());",
            "static Use.take:(Ljava/lang/Integer;)V",
        ),
        (
            "Use.only((Box<Integer>) o);",
            "static Use.only:(Ljava/lang/Object;)V",
        ),
    ] {
        let found = references(&library, &in_method(code));
        assert_eq!(found.last().unwrap(), expected, "{code}");
    }
}
