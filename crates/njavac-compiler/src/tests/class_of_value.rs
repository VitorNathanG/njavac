//! The type of a call of `getClass()` (JLS 25 §4.3.2, §15.12.1, §15.12.2.6):
//! `Class<? extends |T|>` for the type `T` that is searched for the method.

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface List = <E:{O}>{O}
    interface Runs
    interface Marks
    class Plain
    class Left : Plain Runs Marks
    class Right : Plain Runs Marks
    class RunsLeft : - Runs Marks
    class RunsRight : - Runs Marks
    class Held = <T:{O}>{O}
      get(){O} = ()TT;
      all()[{O} = ()[TT;
    class OfPlain = <T:LPlain;>{O}
      get()LPlain; = ()TT;
    class OfBoth = <T::LRuns;:LMarks;>{O}
      get()LRuns; = ()TT;
      all()[LRuns; = ()[TT;
    class OfOther = <A:LPlain;B:TA;>{O}
      get()LPlain; = ()TB;
    class Foreign
      static getClass()Ljava/lang/Class; = ()Ljava/lang/Class<LPlain;>;
    class Use
      field ofLists Ljava/lang/Class; = Ljava/lang/Class<+LList<{S}>;>;
      field ofLeft Ljava/lang/Class; = Ljava/lang/Class<+LLeft;>;
      list()LList; = ()LList<{S}>;
      wild()LHeld; = ()LHeld<+LPlain;>;
      above()LHeld; = ()LHeld<-LPlain;>;
      leftOfPlain()LOfPlain; = ()LOfPlain<+LLeft;>;
      marksOfPlain()LOfPlain; = ()LOfPlain<+LMarks;>;
      foreign()LForeign;
      both()LOfBoth; = ()LOfBoth<*>;
      other()LOfOther; = ()LOfOther<**>;
    class Take
      static list(Ljava/lang/Class;)V = (Ljava/lang/Class<+LList;>;)V
      static list({O})V
      static plain(Ljava/lang/Class;)V = (Ljava/lang/Class<+LPlain;>;)V
      static plain({O})V
      static plains(Ljava/lang/Class;)V = (Ljava/lang/Class<+[LPlain;>;)V
      static plains({O})V
      static runs(Ljava/lang/Class;)V = (Ljava/lang/Class<+LRuns;>;)V
      static runs({O})V
      static left(Ljava/lang/Class;)V = (Ljava/lang/Class<+LLeft;>;)V
      static left({O})V
      static foreign(Ljava/lang/Class;)V = (Ljava/lang/Class<LPlain;>;)V
      static foreign({O})V
      static runsArray(Ljava/lang/Class;)V = (Ljava/lang/Class<+[LRuns;>;)V
      static runsArray({O})V
      static ints(Ljava/lang/Class;)V = (Ljava/lang/Class<+[I>;)V
      static ints({O})V
      static any(Ljava/lang/Class;)V = (Ljava/lang/Class<*>;)V
      static any({O})V";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!(
        "class X extends Plain {{ void f(Use u, Left left, Right right, RunsLeft runsLeft, RunsRight runsRight, int[] ints, \
         Object o, boolean c) {{ {code} }} }}"
    )
}

#[test]
fn the_type_argument_selects_a_method() {
    const YES: &str = "(Ljava/lang/Class;)V";
    const NO: &str = "(Ljava/lang/Object;)V";
    let (_root, library) = library();
    for (method, value, expected) in [
        ("list", "u.list().", YES),
        ("list", "o.", NO),
        ("ints", "ints.", YES),
        ("plain", "", YES),
        ("plain", "this.", YES),
        ("plain", "super.", YES),
        ("plain", "u.wild().get().", YES),
        ("plains", "u.wild().all().", YES),
        // The upper bound is `Object`.
        ("plain", "u.above().get().", NO),
        // The leftmost bound is a subtype of the other one.
        ("left", "u.leftOfPlain().get().", YES),
        // The element type of an array is the type variable, whose erasure is the leftmost bound.
        ("runsArray", "u.both().all().", YES),
        // The bound is another type variable, which stands for its bound.
        ("plain", "u.other().get().", YES),
        // The type argument is not known.
        ("any", "u.both().get().", YES),
        ("any", "(c ? runsLeft : runsRight).", YES),
        // A method of another class with this name.
        ("foreign", "u.foreign().", YES),
    ] {
        let code = in_method(&format!("Take.{method}({value}getClass());"));
        let found = references(&library, &code);
        let called = format!("Take.{method}:{expected}");
        assert!(
            found.iter().any(|it| it.contains(&called)),
            "{method} {value}: {found:?}"
        );
    }
}

#[test]
fn uses_that_need_another_or_an_unknown_type_argument_are_refused() {
    let (_root, library) = library();
    for (code, expected) in [
        // The type argument is erased.
        ("u.ofLists = u.list().getClass();", SemanticError),
        // The supertypes of a local class count as those of any other class.
        (
            "class Own extends Plain { } u.ofLeft = Own.class;",
            SemanticError,
        ),
        (
            "class Own extends Plain { } u.ofLeft = new Own().getClass();",
            SemanticError,
        ),
        // The class itself is searched, and not its superclass.
        ("Object x = getClass() == Right.class;", SemanticError),
        // The erasure is the leftmost bound or the intersection type (JLS 25 §4.6).
        ("Take.runs(u.both().get().getClass());", UnsupportedSemantic),
        (
            "Take.plain(u.marksOfPlain().get().getClass());",
            UnsupportedSemantic,
        ),
        (
            "Take.plain((c ? left : right).getClass());",
            UnsupportedSemantic,
        ),
        (
            "Take.runs((c ? runsLeft : runsRight).getClass());",
            UnsupportedSemantic,
        ),
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, expected, "{code}: {message}");
    }
}
