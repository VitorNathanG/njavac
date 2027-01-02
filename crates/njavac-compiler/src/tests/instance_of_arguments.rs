//! Types with type arguments after `instanceof` (JLS 25 §5.1.6.2, §5.5, §15.20.2).

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path, erased};

/// `{N}` stands for `Number`.
const CLASSES: &str = "
    interface Coll = <T:{O}>{O}
    interface Lst : - Coll = <T:{O}>{O}LColl<TT;>;
    interface Uniq : - Coll = <T:{O}>{O}LColl<TT;>;
    class Arr : - Lst = <T:{O}>{O}LLst<TT;>;
    interface Small : - Coll = <T:{N}>{O}LColl<TT;>;
    interface Names : - Lst = {O}LLst<{S}>;
    interface RawNames : - Names = <T:{O}>{O}LNames;
    interface Rules : - Lst = {O}LLst<LD<-{O}>;>;
    interface Tag
    interface Runs
    class Box : - Tag = <T:{N}>{O}LTag;
    class Sub : Box = <T:{N}>LBox<TT;>;
    class RawSub : Box
    class SubOfInts : Box = <T:{O}>LBox<{I}>;
    interface D : - Tag = <T:{O}>{O}LTag;
    interface E = <T:{O}>{O}
    interface SubE : - E = <T:{O}>{O}LE<TT;>;
    interface RawE : - E
    class RawNumE : - E = <T:{N}>{O}LE;
    interface Few = <T:{N}>{O}
    class One : - Few = {O}LFew<{I}>;
    class Other : - Few = {O}LFew<Ljava/lang/Long;>;
    class NumD : - D = <T:{N}>{O}LD<TT;>;
    class IntD : - D = <T:{N}>{O}LD<{I}>;
    interface RawD : - D
    class RawNumD : - D = <T:{N}>{O}LD;
    class Nest : - D = <T:{O}>{O}LD<LLst<TT;>;>;
    class Wild : - D = <T:{O}>{O}LD<LLst<+TT;>;>;
    class OfArray : - D = <T:{O}>{O}LD<[TT;>;
    class OfBound : - D = <A:{O}B:TA;>{O}LD<TB;>;
    class PairOfBound : - Pair = <A:{O}B:TA;>{O}LPair<TA;TB;>;
    class OfTexts : - D = <A::LLst<TB;>;B:{O}>{O}LD<TA;>;
    interface Self = <T:LSelf<TT;>;>{O}
    interface Pair = <A:{O}B:{O}>{O}
    class RowOf : - Pair = <T:{O}>{O}LPair<[TT;TT;>;
    class Twice : - Pair = <T:{O}>{O}LPair<TT;TT;>;
    class Both : - D E = <A:{O}B:{O}>{O}LD<TA;>;LE<TB;>;
    interface AB : - D E = <A:{O}B:{O}>{O}LD<TA;>;LE<TB;>;
    interface BA : - D E = <A:{O}B:{O}>{O}LD<TB;>;LE<TA;>;
    interface Holder : - D = <A:{O}B:{O}>{O}LD<TA;>;
    interface TagA : - Tag = <T:{O}>{O}LTag;
    interface TagB : - Tag = <T:{N}>{O}LTag;
    interface TagC : - Tag
    interface DTag : - D Tag = <T:{O}>{O}LD<TT;>;LTag;
    interface NumDTag : - D Tag = <T:{N}>{O}LD<TT;>;LTag;
    class ListAndRuns = <T::LLst<{S}>;:LRuns;>{O}
      field v LLst; = TT;
    class RunsAndList = <T::LRuns;:LLst<{S}>;>{O}
      field v LRuns; = TT;
    class RawAndRuns = <T::LFew;:LRuns;>{O}
      field v LFew; = TT;
    class RunsAndRaw = <T::LRuns;:LFew;>{O}
      field v LRuns; = TT;
    class Parts = <T::LD<{I}>;:LE<{S}>;>{O}
      field v LD; = TT;
    class RunsAndTag = <T::LRuns;:LTagged;>{O}
      field v LRuns; = TT;
    interface Tagged
    class Use
      field lists LD; = LD<LLst<{S}>;>;
    class OfAny = <A:{O}>{O}
      field one LD; = LD<TA;>;
      field first LPair; = LPair<TA;{I}>;
      field second LPair; = LPair<{I}TA;>;
      field list LLst; = LLst<TA;>;
    class Chain = <A::LLst<{I}>;>{O}
      field next LValue; = LValue<+TA;>;
    class Value = <T:{O}>{O}
      field v {O} = TT;
    class Next = <T::LFew<{I}>;>{O}
      field v LFew; = TT;
      field all [LFew; = [TT;
      field next LNext; = LNext<-TT;>;
    class SubFew : - Few = <T:{N}>{O}LFew<TT;>;
    class Outer = <A:{O}>{O}
    class Outer$In : - D = <U:TA;>{O}LD<TU;>;
    class Inner : Outer = LOuter<{N}>;
      field f LOuter$In; = LOuter<{N}>.In<-{N}>;
    class OfLower = <T::LLst<-{O}>;>{O}
    class Kind = <T:{O}>{O}
      up()LKind; = ()LKind<-TT;>;
      cast({O}){O} = ({O})TT;";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", "Ljava/lang/Number;"))
}

/// `value instanceof target` with a parameter `v` of the type `ty`.
fn test_of(ty: &str, value: &str, target: &str) -> String {
    format!("class X {{ boolean f({ty} v) {{ return {value} instanceof {target}; }} }}")
}

/// Check that each test is valid and has the erasure of its type in the instruction.
fn assert_valid(rows: &[(&str, &str, &str)]) {
    let (_root, library) = library();
    for &(ty, value, target) in rows {
        let source = test_of(ty, value, target);
        let found = references(&library, &source);
        let mut tests = found.iter().filter_map(|it| it.strip_prefix("instanceof "));
        let class = erased(target);
        let expected = match class.strip_suffix("[]") {
            Some(element) => format!("[L{element};"),
            None => class,
        };
        assert_eq!(tests.next(), Some(expected.as_str()), "{source}");
        assert_eq!(tests.next(), None, "{source}");
    }
}

/// Check that nothing in the class of a value of the type `name` validates the type of each test.
fn assert_untested(rows: &[(&str, &str, &str, &str)]) {
    let (_root, library) = library();
    for &(ty, value, target, name) in rows {
        let class = erased(target);
        let message = format!(
            "`instanceof` cannot test the type arguments of `{class}` for a value of the type `{name}`"
        );
        let source = test_of(ty, value, target);
        assert_eq!(
            refusal(&library, &source),
            (SemanticError, message),
            "{source}"
        );
    }
}

/// Check that njavac leaves the tests open because of `cause`, for a value of the type `name`.
fn assert_open(cause: &str, rows: &[(&str, &str, &str, &str)]) {
    let (_root, library) = library();
    for &(ty, value, target, name) in rows {
        let class = erased(target);
        let message = format!(
            "{cause} whose effect is not known in a conversion of `{name}` to `{class}` is unsupported"
        );
        let source = test_of(ty, value, target);
        assert_eq!(
            refusal(&library, &source),
            (UnsupportedSemantic, message),
            "{source}"
        );
    }
}

#[test]
fn a_type_that_the_class_of_the_value_tells_is_tested() {
    assert_valid(&[
        // These conversions widen.
        ("Arr<Integer>", "v", "Lst<Integer>"),
        ("ListAndRuns<?>", "v.v", "Lst<String>"),
        ("Object", "null", "Lst<String>"),
        // Each type argument is an unbounded wildcard.
        ("Object", "v", "Arr<?>"),
        ("Lst", "v", "Arr<?>"),
        ("Object", "v", "Lst<?>[]"),
        ("RawD", "v", "D<? extends Object>"),
        // The class of the value gives the type arguments.
        ("Lst<Integer>", "v", "Arr<Integer>"),
        ("Lst<Integer>", "v", "Arr<? extends Number>"),
        ("Lst<? extends Integer>", "v", "Arr<? extends Number>"),
        ("Lst<? super Integer>", "v", "Arr<? super Integer>"),
        ("OfAny<?>", "v.one", "IntD<? extends Number>"),
        ("D<Lst<String>>", "v", "Nest<String>"),
        ("D<String[]>", "v", "OfArray<String>"),
        ("D<? extends Lst<String>>", "v", "Nest<String>"),
        ("D<? extends Number[]>", "v", "OfArray<? extends Number>"),
        // The source does not name the class of the type argument.
        ("Use", "v.lists", "Nest<String>"),
        // A raw type has the supertypes of a class without type parameters.
        ("RawNames", "v", "Arr<String>"),
        // Each type argument of the class is within the bound.
        ("Object", "v", "Box<? extends Number>"),
        ("Box", "v", "Sub<? extends Number>"),
        ("Sub", "v", "Box<? extends Number>"),
        // The elements decide.
        ("Lst<Integer>[]", "v", "Arr<Integer>[]"),
        ("Object[]", "v", "Box<? extends Number>[]"),
    ]);
}

#[test]
fn two_type_arguments_can_concern_one_type_parameter() {
    assert_valid(&[
        ("Pair<Integer, ? extends Number>", "v", "Twice<Integer>"),
        ("Pair<? extends Number, Integer>", "v", "Twice<Integer>"),
        (
            "Pair<? extends Integer, ? extends Number>",
            "v",
            "Twice<? extends Integer>",
        ),
        (
            "Pair<? extends Object[], ? extends Number>",
            "v",
            "RowOf<? extends Number>",
        ),
        ("OfAny<?>", "v.first", "Twice<Integer>"),
        ("OfAny<?>", "v.second", "Twice<Integer>"),
    ]);
}

#[test]
fn a_common_supertype_tells_the_type_arguments() {
    assert_valid(&[
        ("Lst<Integer>", "v", "Uniq<Integer>"),
        ("Lst<? extends Number>", "v", "Uniq<? extends Number>"),
        ("Lst<? super Integer>", "v", "Uniq<? super Integer>"),
        ("AB<Integer, String>", "v", "BA<String, Integer>"),
        ("Names", "v", "Uniq<String>"),
        // The common interface has no type parameters, or is raw in the tested class.
        ("TagA<String>", "v", "TagB<? extends Number>"),
        ("TagA", "v", "TagB<? extends Number>"),
        ("RawE", "v", "RawNumE<? extends Number>"),
        ("SubE<String>", "v", "RawNumE<? extends Number>"),
    ]);
}

#[test]
fn one_bound_that_decides_is_enough() {
    assert_valid(&[
        ("ListAndRuns<?>", "v.v", "Arr<String>"),
        ("RunsAndList<?>", "v.v", "Arr<String>"),
        ("RawAndRuns<?>", "v.v", "SubFew<? extends Number>"),
        ("RunsAndRaw<?>", "v.v", "SubFew<? extends Number>"),
        ("Parts<?>", "v.v", "Both<Integer, ?>"),
    ]);
}

#[test]
fn a_type_that_the_class_of_the_value_does_not_tell_is_refused() {
    assert_untested(&[
        ("Object", "v", "Lst<String>", "Object"),
        ("Lst", "v", "Arr<Integer>", "Lst"),
        ("SubOfInts", "v", "Box<Integer>", "SubOfInts"),
        (
            "Lst<? extends Number>",
            "v",
            "Arr<? extends Integer>",
            "Lst",
        ),
        // `String` says nothing on the other type parameter.
        ("D<String>", "v", "Both<String, Integer>", "D"),
        // The bound names the other type parameter.
        ("Object", "v", "OfBound<Number, Integer>", "Object"),
        (
            "Pair<Number, Number>",
            "v",
            "PairOfBound<? extends Integer, ?>",
            "Pair",
        ),
        ("Object", "v", "Self<? extends Runs>", "Object"),
        // The lower bound does not limit the values of the type variable.
        (
            "Value<? super Lst<Integer>>",
            "v.v",
            "Arr<Integer>",
            "Object",
        ),
        // The elements decide, if there are some.
        ("Object", "v", "Lst<String>[]", "Object"),
        ("Lst<?>[]", "v", "Lst<String>[]", "Lst[]"),
        ("Object[]", "v", "Lst<String>[][]", "Object[]"),
        ("Object", "v", "Box<? extends Number>[]", "Object"),
        ("RawSub[]", "v", "Box<? extends Number>[]", "RawSub[]"),
    ]);
}

#[test]
fn classes_that_are_not_related_tell_no_type_arguments() {
    assert_untested(&[
        ("Runs", "v", "Box<? extends Number>", "Runs"),
        (
            "RunsAndTag<?>",
            "v.v",
            "Box<? extends Number>",
            "Runs & Tagged",
        ),
        // One class has the raw type of the other as its supertype.
        ("RawSub", "v", "Box<? extends Number>", "RawSub"),
        ("D<String>", "v", "RawNumD<? extends Number>", "D"),
        // A common interface is raw for the value only.
        ("Lst", "v", "Small<? extends Number>", "Lst"),
        ("DTag", "v", "NumDTag<? extends Number>", "DTag"),
    ]);
}

#[test]
fn classes_with_a_common_supertype_can_have_free_type_arguments() {
    assert_untested(&[
        ("AB<Integer, String>", "v", "Holder<Integer, String>", "AB"),
        (
            "AB<Integer, String>[]",
            "v",
            "Holder<Integer, String>[]",
            "AB[]",
        ),
        ("TagC", "v", "TagB<Integer>", "TagC"),
    ]);
}

#[test]
fn a_test_needs_a_type_and_a_cast_that_exist() {
    let (_root, library) = library();
    for (ty, value, target, message) in [
        (
            "Object",
            "null",
            "Box<String>",
            "the type argument is not within the bound of the type parameter `T`",
        ),
        (
            "Lst<Integer>",
            "v",
            "Arr<String>",
            "incompatible types: `Lst` cannot be converted to `Arr`",
        ),
        (
            "Lst<String>",
            "v",
            "Coll<Object>",
            "incompatible types: `Lst` cannot be converted to `Coll` with other type arguments",
        ),
    ] {
        let source = test_of(ty, value, target);
        let expected = (SemanticError, message.to_owned());
        assert_eq!(refusal(&library, &source), expected, "{source}");
    }
}

#[test]
fn a_no_that_is_not_certain_is_open() {
    assert_open(
        "a type argument",
        &[
            // Two type arguments for one type parameter.
            (
                "Pair<? extends Number, ? extends Integer>",
                "v",
                "Twice<? extends Integer>",
                "Pair",
            ),
            // A bound names another type parameter.
            ("D<Integer>", "v", "OfBound<? super Integer, Integer>", "D"),
            ("D<Arr<String>>", "v", "OfTexts<Arr<String>, String>", "D"),
            // A type variable of a capture.
            ("OfAny<?>", "v.one", "NumD<? extends Number>", "D"),
            // A lower bound.
            ("Lst<? super Object>", "v", "Uniq<Object>", "Lst"),
            (
                "D<? super Integer>",
                "v",
                "OfBound<? super Integer, ?>",
                "D",
            ),
            ("OfAny<? super Object>", "v.list", "Arr<Object>", "Lst"),
            // A wildcard inside a type argument, in a bound, and behind the name of a class.
            (
                "Lst<? extends D<? super Object>>",
                "v",
                "Arr<? extends D<Object>>",
                "Lst",
            ),
            ("Object", "v", "OfLower<? extends Lst<Object>>", "Object"),
            (
                "Lst<? extends Rules>",
                "v",
                "Arr<? extends Lst<? extends D<Object>>>",
                "Lst",
            ),
            // A wildcard of the tested class around its type parameter.
            ("D<Lst<? extends Number>>", "v", "Wild<Number>", "D"),
            // Only both bounds decide.
            ("Parts<?>", "v.v", "Both<Integer, String>", "D & E"),
        ],
    );
    assert_open(
        "a lower bound",
        &[("Inner", "v.f", "D<Number>", "Outer.In")],
    );
}

#[test]
fn a_lower_bound_outside_of_the_bounds_permits_other_values() {
    let chain = "Chain<? super Arr<String>>";
    assert_open(
        "a lower bound",
        &[
            (chain, "v.next.v", "Arr<Integer>", "Lst"),
            ("Next<? super Other>", "v.v", "SubFew<Integer>", "Few"),
            ("Next<? super Other>", "v.all", "SubFew<Integer>[]", "Few[]"),
            ("Next<? super Other>", "v.next.v", "SubFew<Integer>", "Few"),
        ],
    );
    assert_valid(&[
        ("Chain<? super Arr<Integer>>", "v.next.v", "Arr<Integer>"),
        ("Next<? super One>", "v.v", "SubFew<Integer>"),
        ("Next<? super One>", "v.all", "SubFew<Integer>[]"),
        ("Next<? super One>", "v.next.v", "SubFew<Integer>"),
        // The lower bound is a type variable.
        ("Kind<?>", "v.up().cast(v)", "Lst<?>"),
    ]);
    assert_untested(&[("Kind<?>", "v.up().cast(v)", "Lst<String>", "Object")]);
}

#[test]
fn the_type_arguments_of_a_conditional_expression_can_be_open() {
    let value = "(v ? new One() : new Other())";
    assert_open(
        "a type argument",
        &[("boolean", value, "SubFew<Integer>", "Few")],
    );
    assert_valid(&[("boolean", value, "SubFew<?>")]);
}
