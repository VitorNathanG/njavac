//! A capture that gives a type variable two bounds without a greatest lower bound (JLS 25 §4.9,
//! §5.1.10).

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::SemanticError;
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface Runs
    interface Marks
    class Plain
    class Sub : Plain
    class Other : - Runs
    class Lost : Gone
    class Base = <T:{O}>{O}
    class Self : Base = LBase<LSelf;>;
    class OfPlain = <T:LPlain;>{O}
      field it LPlain; = TT;
      get()LPlain; = ()TT;
      name()LPlain;
    class OfSelf = <T:LBase<TT;>;>{O}
      get()LBase; = ()TT;
    class Near = <A:{O}B:TA;>{O}
      get(){O} = ()TB;
      name()V
    class Three = <A:{O}B:TA;C:TB;>{O}
      name()V
    class Via = <A:{O}T:TA;U:TA;>{O}
      name()V
    class Outer = <A:LPlain;>{O}
    class Outer$In : - = <B:{O}>{O}
      name()V
    class Above = <T:{O}>{O}
      field low LOfPlain; = LOfPlain<+TT;>;
    class Use
      field value LOfPlain; = LOfPlain<+LOther;>;
      call()LOfPlain; = ()LOfPlain<+LOther;>;
      all()[LOfPlain; = ()[LOfPlain<+LOther;>;
      above()LAbove; = ()LAbove<LOther;>;
      arrays()LNear; = ()LNear<[LPlain;+[LRuns;>;
      interfaces()LNear; = ()LNear<[LMarks;+[LRuns;>;
      arrayAndClass()LNear; = ()LNear<[LPlain;+LPlain;>;
      variables()LNear; = ()LNear<+LOther;+LPlain;>;
      three()LThree; = ()LThree<LPlain;*+LOther;>;
      outer()LOuter$In; = ()LOuter<+LOther;>.In<{S}>;
      below()LOfPlain; = ()LOfPlain<+LSub;>;
      marked()LOfPlain; = ()LOfPlain<+LRuns;>;
      self()LOfSelf; = ()LOfSelf<+LSelf;>;
      objects()LNear; = ()LNear<[LPlain;+{O}>;
      lowerOther()LOfPlain; = ()LOfPlain<-LOther;>;
      subs()LNear; = ()LNear<[LPlain;+[LSub;>;
      arrayAndInterface()LNear; = ()LNear<[LPlain;+LRuns;>;
      lost()LOfPlain; = ()LOfPlain<+LLost;>;
      inside()LNear; = ()LNear<LOfPlain<+LOther;>;*>;
      threeLost()LThree; = ()LThree<LPlain;+LLost;+LOther;>;
      ints()LNear; = ()LNear<[I+[LPlain;>;
      subsOfBase()LNear; = ()LNear<[LBase<LPlain;>;+[LSelf;>;
      between()LVia; = ()LVia<[LPlain;+[LRuns;-[LRuns;>;
      classesBetween()LVia; = ()LVia<LPlain;+LOther;-LOther;>;";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, boolean c) {{ {code} }} }}")
}

#[test]
fn each_value_with_such_a_type_is_an_error() {
    let (_root, library) = library();
    for code in [
        "Object o = u.value.it;",
        "Object o = u.value;",
        "boolean b = u.value == null;",
        "u.call();",
        "Object o = u.all()[0];",
        "Object o = u.above().low;",
        "u.value = null;",
        "u.all()[0] = null;",
        "for (Object o : u.all()) { }",
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, SemanticError, "{code}: {message}");
        let expected =
            "the bounds `Other` and `Plain` of a wildcard in the type `OfPlain` are not related";
        assert_eq!(message, expected, "{code}");
    }
}

#[test]
fn classes_and_arrays_need_a_common_subtype_among_them() {
    let (_root, library) = library();
    for (method, bounds) in [
        ("arrays", "`Runs[]` and `Plain[]`"),
        ("ints", "`Plain[]` and `int[]`"),
        ("interfaces", "`Runs[]` and `Marks[]`"),
        ("arrayAndClass", "`Plain` and `Plain[]`"),
        // The bounds of another type variable stand in its place.
        ("variables", "`Plain` and `Other`"),
        ("three", "`Other` and `Plain`"),
        // A bound whose class file is missing leaves the others.
        ("threeLost", "`Other` and `Plain`"),
        ("outer", "`Other` and `Plain`"),
        // Two classes are an error whatever is between them.
        ("classesBetween", "`Other` and `Plain`"),
    ] {
        let (found, message) = refusal(&library, &in_method(&format!("u.{method}().name();")));
        assert_eq!(found, SemanticError, "{method}: {message}");
        assert!(message.contains(bounds), "{method}: {message}");
    }
}

#[test]
fn other_bounds_are_valid() {
    let (_root, library) = library();
    for code in [
        "u.below().get();",
        "u.marked().get();",
        // The type arguments of the bounds `Self` and `Base<T>` differ.
        "u.self().get();",
        "u.objects().get();",
        "u.subsOfBase().name();",
        // By the path through the third type variable, `Runs[]` is below `Plain[]`.
        "u.between().name();",
        // A lower bound is no bound of the capture that another one must be related to.
        "u.lowerOther().name();",
        "u.subs().get();",
        "u.arrayAndInterface().name();",
        // A superclass of `Lost` is missing.
        "u.lost();",
        // The array and a type inside another one are not captured.
        "Object o = u.all();",
        "u.inside().name();",
    ] {
        references(&library, &in_method(code));
    }
}
