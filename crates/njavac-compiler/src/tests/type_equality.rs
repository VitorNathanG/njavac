//! Which parameterized types are the same (JLS 25 §4.3.4, §4.5.1). No type is the same as a
//! wildcard with that bound, or as the type variable that stands for the wildcard.

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::SemanticError;
use crate::test_library::class_files::class_path;

const CLASSES: &str = "
    interface Cmp = <T:{O}>{O}
    interface Coll = <E:{O}>{O}
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
    class Num = <T:Ljava/lang/Number;>{O}
    interface OfAbove
      abstract v()LList; = ()LList<LCmp<{O}>;>;
    interface OfAboveObject
      abstract v()LList; = ()LList<LCmp<-{O}>;>;
    interface NoneFirst : - OfAbove OfAboveObject
    interface OfObjects
      abstract w()LList; = ()LList<{O}>;
    interface OfWild
      abstract w()LList; = ()LList<-{O}>;
    interface ObjectsFirst : - OfObjects OfWild
    interface TakesT = <T:{O}>{O}
      abstract x({O})LList; = (TT;)LList<{O}>;
    interface TakesObject
      abstract x({O})LList; = ({O})LList<-{O}>;
    interface Taking : - TakesT TakesObject = <T:{O}>{O}LTakesT<TT;>;LTakesObject;
    class Cmps : - List = {O}LList<LCmp<-{O}>;>;
    class Holder = <T::LList<LCmp<{O}>;>;>{O}
      over(LList;)V = (LList<LCmp<{O}>;>;)V
      over({O})V
    class Hidden = <A::LList<LCmp<{O}>;>;B:TA;>{O}
      self()LHidden; = ()LHidden<TA;TB;>;
    class Box = <T:{O}>{O}
      field v {O} = TT;
      eat(LList;)V = (LList<TT;>;)V
      eat({O})V
    interface Pair = <A:{O}B:{O}>{O}
    class First
      m(LList;)V = (LList<LPair<{S}>;>;)V
    class Second : First
      m(LList;)V = (LList<LPair<{S}{S}>;>;)V
      m({I})V
    class Get = <T::LList<{O}>;>{O}
      get()LList; = ()TT;
    class Use
      holder()LHolder; = ()LHolder<-LCmps;>;
      holders()LHolder; = ()LHolder<*>;
      hidden()LHidden; = ()LHidden<*-LCmps;>;
      cmps()LCmps;
      box()LBox; = ()LBox<-{I}>;
      get()LGet; = ()LGet<+LList<-{O}>;>;
      list()LBox; = ()LBox<-LList<LCmp<{O}>;>;>;
      taking()LTaking; = ()LTaking<-{O}>;
      none()LNoneFirst;
      second()LSecond;
      objectsFirst()LObjectsFirst;
      integers()LList; = ()LList<{I}>;
      objects()LList; = ()LList<{O}>;
      cmp()LCmp; = ()LCmp<-{O}>;
      cmpList()LList; = ()LList<LCmp<-{O}>;>;
      nums()LList; = ()LList<LNum<*>;>;
    class Take
      static cmp(LCmp;)V = (LCmp<{O}>;)V
      static cmp({O})V
      static nums(LList;)V = (LList<LNum<+Ljava/lang/Number;>;>;)V
      static nums({O})V
      static pick(LList;)V = (LList<-{O}>;)V
      static pick(LColl;)V = (LColl<{O}>;)V
      static objects(LList;)V = (LList<{O}>;)V
      static objects({O})V
      static both({O}LList;)V = ({O}LList<LCmp<{O}>;>;)V
      static both({O}{O})V
      static nested(LList;)V = (LList<LCmp<{O}>;>;)V
      static only(LList;)V = (LList<LNum<+Ljava/lang/Number;>;>;)V";

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u) {{ {code}; }} }}")
}

#[test]
fn a_method_with_another_type_is_not_applicable() {
    let (_root, library) = class_path(CLASSES);
    for (call, expected) in [
        ("Take.cmp(u.cmp())", "cmp:(Ljava/lang/Object;)V"),
        // The bound of a wildcard inside another type is not completed.
        ("Take.nums(u.nums())", "nums:(Ljava/lang/Object;)V"),
        // The type variable is no other type, also not its lower bound.
        ("u.box().eat(u.integers())", "eat:(Ljava/lang/Object;)V"),
        // One of two bounds of a type variable is the type.
        ("Take.objects(u.get().get())", "objects:(LList;)V"),
        // `List<Object>` is a subtype of `List<? super Object>`, so it is the result.
        ("Take.objects(u.objectsFirst().w())", "objects:(LList;)V"),
        // Class files of different versions give `Pair` other type parameters, which does not matter
        // for another method.
        ("u.second().m(1)", "m:(Ljava/lang/Integer;)V"),
        ("u.holders().over(u.cmps())", "over:(Ljava/lang/Object;)V"),
    ] {
        let found = references(&library, &in_method(call));
        let last = found.last().unwrap();
        assert!(last.ends_with(expected), "{call}: {last}");
    }
}

#[test]
fn a_program_without_an_applicable_or_best_method_is_an_error() {
    let (_root, library) = class_path(CLASSES);
    for (code, expected) in [
        ("Take.nested(u.cmpList())", "no suitable overload"),
        ("Take.only(u.nums())", "no suitable overload"),
        // `List<? super Object>` is no subtype of `Collection<Object>`.
        ("Take.pick(u.objects())", "is ambiguous"),
        // Neither of two results takes the place of the other one.
        ("u.none().v()", "is ambiguous"),
        ("u.taking().x(new Object())", "is ambiguous"),
        // The type variable has another lower bound.
        ("u.list().v = u.cmpList()", "cannot assign"),
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, SemanticError, "{code}: {message}");
        assert!(message.contains(expected), "{code}: {message}");
    }
}

/// `Cmps` is no `List<Cmp<Object>>`, but it is below the type variable, and this one is below that
/// bound.
#[test]
fn a_different_type_can_still_be_below_through_a_lower_bound() {
    let (_root, library) = class_path(CLASSES);
    let found = references(&library, &in_method("u.holder().over(u.cmps())"));
    assert!(
        found.last().unwrap().ends_with("over:(LList;)V"),
        "{found:?}"
    );
    // The bound of the type variable is another one.
    let call = "Take.both(u.hidden().self(), u.cmps())";
    let (_, message) = refusal(&library, &in_method(call));
    let expected = "a lower bound whose effect is not known in a call of";
    assert!(message.starts_with(expected), "{call}: {message}");
}
