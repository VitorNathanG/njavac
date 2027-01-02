//! Types that are not known and can have a type variable with a lower bound outside its declared
//! bound (JLS 25 §4.10.2, §5.1.10): the variable of `Num<? super String>` is above `String` and
//! below `Number`.

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{N}` stands for `Number`, and `{many}` for more type arguments than the compiler records.
const CLASSES: &str = "
    interface List = <E:{O}>{O}
    interface Names : - List = {O}LList<{S}>;
    class RawLists = <T::LList;>{O}
      get()LList; = ()TT;
    interface Tk
      abstract over({O})V
      abstract cells()LNumS; = ()LNumS<-LCell;>;
    class Shape : - Tk
      over({O})V
      over({I})V
    class Cell : - Tk
      over({O})V
    interface Lines = <E:{O}>{O}
      abstract lines()LBase; = ()LBase<{S}>;
    interface LinesOne = <T:{O}>{O}
      abstract m()LLines; = ()LLines<TT;>;
    interface LinesTwo = <U:{O}>{O}
      abstract m()LLines; = ()LLines<TU;>;
    interface LinesRaw
      abstract m()LLines;
    interface LinesOfAll : - LinesOne LinesTwo LinesRaw = <T:{O}U:{O}>{O}LLinesOne<TT;>;LLinesTwo<TU;>;LLinesRaw;
    class Num = <T:{N}>{O}
      in()LNum$In; = ()LNum<TT;>.In;
      lost()LNum$In; = ()LNum<TLost;>.In;
      self()LNum; = ()LNum<TT;>;
      over({N})V
      over({O})V
    class Num$In
      <init>(LNum;{N})V
      <init>(LNum;{O})V
      over({N})V
      over({O})V
    class Num$Sub : Num$In = LNum<TT;>.In;
      list()LList; = ()LList<TT;>;
    class First = <X:{O}Y:{O}>{O}
      first(){O} = ()TX;
    class Pair = <A:{N}B:TA;>{O}
      self()LPair; = ()LPair<TA;TB;>;
      two()LFirst; = ()LFirst<*TA;>;
    interface PairOfBoth = <A:{N}B:TA;>{O}
      abstract r()LPair; = ()LPair<TA;TB;>;
    interface PairOfInts
      abstract r()LPair; = ()LPair<{I}{I}>;
    interface PairOfEither : - PairOfBoth PairOfInts = <A:{N}B:TA;>{O}LPairOfBoth<TA;TB;>;LPairOfInts;
    class Three = <A:{N}B:TA;C:{O}>{O}
    class Base = <X:{O}>{O}
      x(){O} = ()TX;
    class Large : Base = <T:{O}>LBase<LThree<*-{S}LVast<{many}>;>;>;
    class Vast = <{parameters}>{O}
    class Outer = <T:{O}>{O}
    class Outer$In
    interface Runs
    interface Ys = <X:{O}Y:{O}>{O}
      abstract ys()LList; = ()LList<TY;>;
    interface YsOfAny : - Ys = <U:{O}T:{O}>{O}LYs<LOuter<TLost;>.In;TT;>;
    interface YsOfText : - Ys = <T:{O}>{O}LYs<LOuter<{S}>.In;TT;>;
    interface YsOfEither : - YsOfAny YsOfText = <T:{O}>{O}LYsOfAny<{S}TT;>;LYsOfText<TT;>;
    class Hub = <S:{N}T::LYsOfEither<TS;>;:LRuns;>{O}
      get()LYsOfEither; = ()TT;
    interface OfText = <X:{O}Y:{O}>{O}
      abstract last(){O} = ()TY;
    interface Left : - OfText = <A:{O}B:{N}>{O}LOfText<TA;{S}>;
    interface Right : - OfText = <A:{O}B:{N}>{O}LOfText<TA;{S}>;
    class Ends = <T::LLeft<{S}-{I}>;:LRight<{S}-{S}>;>{O}
      get()LLeft; = ()TT;
    class Chain = <A:LNum<-{O}>;B:TA;>{O}
    class NumS = <T:LShape;>{O}
      get()LShape; = ()TT;
      cell()LCell;
    class Caps = <T::LTk;>{O}
      over({O})V
    class Tks = <T:LShape;U::LTk;>{O}
      u()LTk; = ()TU;
    class HideS = <A:LShape;B:TA;>{O}
      self()LHideS; = ()LHideS<TA;TB;>;
    class Holder = <T:{O}>{O}
      over(LList;)V = (LList<TT;>;)V
      over({O})V
    class Use
      field above LNum$In; = LNum<-{S}>.In;
      linesOfText()LLinesOfAll; = ()LLinesOfAll<{S}{I}>;
      linesOfInteger()LLinesOfAll; = ()LLinesOfAll<{I}{S}>;
      ofText()LHolder; = ()LHolder<{S}>;
      ofInteger()LHolder; = ()LHolder<{I}>;
      anyList()LList; = ()LList<*>;
      nums()LNum; = ()LNum<-{S}>;
      num()LNum; = ()LNum<*>;
      pair()LPair; = ()LPair<*-{S}>;
      either()LPairOfEither; = ()LPairOfEither<*-{S}>;
      large()LLarge; = ()LLarge<{S}>;
      largeInt()LLarge; = ()LLarge<{I}>;
      hub()LHub; = ()LHub<-{S}*>;
      ends()LEnds; = ()LEnds<*>;
      chain()LChain; = ()LChain<*-{I}>;
      chains()LChain; = ()LChain<**>;
      names()LNames;
      rawLists()LRawLists; = ()LRawLists<-LNames;>;
      cells()LNumS; = ()LNumS<-LCell;>;
      shapes()LNumS; = ()LNumS<*>;
      tks()LNumS; = ()LNumS<-LTk;>;
      ints()LNumS; = ()LNumS<-{I}>;
      us()LTks; = ()LTks<-LTk;*>;
      hides()LHideS; = ()LHideS<*-LCell;>;
      caps()LCaps; = ()LCaps<-LCaps<*>;>;
      cell()LCell;
      shape()LShape;
      tk()LTk;
    class Take
      static perhaps(LNum;)LNum; = (LNum<*>;)LNum<-{S}>;
      static harmless(LNum;)LNum; = (LNum<*>;)LNum<*>;
      static text({O})V
      static text({S})V
      static num({O}{O})V
      static num({O}{N})V";

fn library() -> (Root, Library) {
    let parameters: String = (0..1100).map(|it| format!("T{it}:{{O}}")).collect();
    let classes = CLASSES.replace("{many}", &"{S}".repeat(1100));
    let classes = classes.replace("{parameters}", &parameters);
    class_path(&classes.replace("{N}", "Ljava/lang/Number;"))
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, Num raw, boolean c) {{ {code} }} }}")
}

/// Check that each call is refused with a message that contains the text.
fn refuse(library: &Library, calls: &[&str], expected: &str) {
    for call in calls {
        let (code, message) = refusal(library, &in_method(&format!("{call};")));
        assert_eq!(code, UnsupportedSemantic, "{call}: {message}");
        assert!(message.contains(expected), "{call}: {message}");
    }
}

/// Check that each call selects the method, given by its class, name and parameters.
fn select(library: &Library, calls: &[(&str, &str)]) {
    for (call, expected) in calls {
        let found = references(library, &in_method(&format!("{call};")));
        let last = found.last().unwrap();
        assert!(last.contains(expected), "{call}: {last}");
    }
}

/// The type of each value is not known completely, so that `String` can be a `Number`.
#[test]
fn a_lower_bound_counts_if_the_type_that_has_it_is_not_known() {
    let (_root, library) = library();
    let calls = [
        // The type argument of the class around the member is not known.
        "u.nums().lost().over(\"\")",
        // The type of a conditional.
        "(c ? u.nums() : u.num()).self().over(\"\")",
        "(c ? u.nums() : u.nums()).self().over(\"\")",
        "(c ? raw : u.nums()).self().over(\"\")",
        // A call that is perhaps unchecked, whose result has the bound.
        "Take.num(Take.perhaps((c ? raw : u.num()).self()), \"\")",
        // The lower bound is behind the type of another value in the argument.
        "Take.num(Take.perhaps((c ? raw : u.num()).self()).toString(), \"\")",
        // More types than the compiler records.
        "Take.num((c ? u.large() : u.largeInt()).x(), \"\")",
        // One part of an intersection type has a type variable of another capture.
        "Take.num(u.hub().get().ys(), \"\")",
    ];
    let expected = "a lower bound whose effect is not known in a call of";
    refuse(&library, &calls, expected);
}

#[test]
fn a_type_brings_the_lower_bounds_of_all_that_it_is_made_of() {
    let (_root, library) = library();
    let number = "Take.num:(Ljava/lang/Object;Ljava/lang/Number;)V";
    let object = "Take.num:(Ljava/lang/Object;Ljava/lang/Object;)V";
    let calls = [
        ("u.nums().in().over(\"\")", "over:(Ljava/lang/Number;)V"),
        ("u.above.over(\"\")", "over:(Ljava/lang/Number;)V"),
        // A created object has the type arguments of its enclosing instance.
        ("u.nums().new In().over(\"\")", "over:(Ljava/lang/Number;)V"),
        (
            "u.nums().new In(\"\")",
            "In.<init>:(LNum;Ljava/lang/Number;)V",
        ),
        ("Take.num(u.nums().new Sub().list(), \"\")", number),
        ("Take.num(u.pair().self(), \"\")", number),
        // The type variable is that of a type whose other type argument has the lower bound.
        ("Take.num(u.pair().two().first(), \"\")", number),
        // No path from `String` leads to the bound with the wildcard.
        ("Take.num(u.chain(), \"\")", object),
    ];
    select(&library, &calls);
    // Two inherited results with different type arguments.
    let (code, message) = refusal(&library, &in_method("u.either().r();"));
    assert_eq!(code, SemanticError, "{message}");
    assert!(message.contains("is ambiguous"), "{message}");
}

#[test]
fn an_unknown_type_without_a_lower_bound_changes_no_call() {
    let (_root, library) = library();
    let object = "Take.num:(Ljava/lang/Object;Ljava/lang/Object;)V";
    let calls = [
        ("u.num().new In().over(\"\")", "over:(Ljava/lang/Object;)V"),
        ("Take.num((c ? raw : u.num()).self(), \"\")", object),
        ("Take.num((c ? u.num() : u.num()).self(), \"\")", object),
        (
            "Take.num(Take.harmless((c ? raw : u.num()).self()), \"\")",
            object,
        ),
        ("Take.num(u.chains(), \"\")", object),
        // The type argument of the parameter is not known, but it is not the type variable of the
        // capture of the argument.
        (
            "(c ? u.ofText() : u.ofInteger()).over(u.anyList())",
            "Holder.over:(Ljava/lang/Object;)V",
        ),
    ];
    select(&library, &calls);
}

/// The type of the `?:` does not tell the lower bounds of its operands.
#[test]
fn a_lower_bound_that_is_not_known_can_lead_to_another_class() {
    let (_root, library) = library();
    let value = "(c ? u.ends().get() : u.ends().get())";
    refuse(
        &library,
        &[&format!("{value}.last()")],
        "can give the members of another class",
    );
    let text = format!("Take.text({value}.toString())");
    select(&library, &[(&text, "text:(Ljava/lang/String;)V")]);
}

/// `Lines<T>` and `Lines<U>` look the same if neither type argument is known, but the raw `Lines` is
/// the only result that can take the place of both.
#[test]
fn two_results_with_unknown_type_arguments_are_not_one_type() {
    let (_root, library) = library();
    let calls = ["Take.text((c ? u.linesOfText() : u.linesOfInteger()).m().lines().x())"];
    refuse(
        &library,
        &calls,
        "a type argument whose effect is not known in the result of method `x`",
    );
}

/// A type is above the lower bound of a type variable and below its declared bound, so the least
/// upper bound of both operands (JLS 25 §4.10.4) is not that of their classes.
#[test]
fn a_conditional_whose_type_a_lower_bound_can_change_is_refused() {
    let (_root, library) = library();
    let calls = [
        // Each operand can be the one below the bound.
        "(c ? u.cells().get() : u.cell()).over(1)",
        "(c ? u.cell() : u.cells().get()).over(1)",
        // The class of one operand is a supertype of that of the other one.
        "(c ? u.tks().get() : u.tk()).over(1)",
        // Both operands have the same class.
        "(c ? u.us().u() : u.tk()).over(1)",
        // An operand with a primitive type is boxed.
        "(c ? u.ints().get() : 1).toString()",
        // The lower bound is hidden.
        "(c ? u.hides().self() : u.cell()).toString()",
        // Both operands have the same type before their captures, which have other type variables.
        "(c ? u.caps() : u.caps()).over(1)",
        // The operand names no type variable of the value on which it is selected.
        "(c ? u.cells().cell() : u.shape()).over(1)",
        // It is in the condition.
        "(u.cells() == null ? u.cell() : u.shape()).over(1)",
    ];
    let expected = "a conditional expression whose type can depend on a lower bound";
    refuse(&library, &calls, expected);
}

#[test]
fn a_conditional_whose_type_no_lower_bound_can_change_has_a_type() {
    let (_root, library) = library();
    let integer = "Shape.over:(Ljava/lang/Integer;)V";
    let calls = [
        ("(c ? u.shapes().get() : u.cell()).over(1)", "Tk.over:"),
        ("(c ? u.cells().get() : u.shape()).over(1)", integer),
        ("(c ? u.cells().get() : u.cells().get()).over(1)", integer),
        ("(c ? u.cells().get() : null).over(1)", integer),
        // The declared bound is raw, and the lower bound is below it.
        (
            "(c ? u.rawLists().get() : u.names()).toString()",
            "List.toString:",
        ),
        (
            "(c ? u.cells().get() : \"none\").toString()",
            "Object.toString:",
        ),
        // The capture with the lower bound is beside the conditional expression.
        (
            "for (Object o = u.cells(); c; (c ? u.cell() : u.shape()).over(1)) { }",
            "Tk.over:",
        ),
        // The target decides the type, and not the operands.
        (
            "Object o = c ? u.cells().get() : u.cell()",
            "Use.cell:()LCell;",
        ),
    ];
    select(&library, &calls);
}
