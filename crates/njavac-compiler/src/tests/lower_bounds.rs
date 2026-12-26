//! Calls that depend on a lower bound outside the bound of its type parameter (JLS 25 §4.10.2,
//! §5.1.10): the type variable of `Num<? super String>` is above `String` and below `Number`.

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface Runs
    interface List = <E:{O}>{O}
      abstract get(){O} = ()TE;
    class Names : - List = {O}LList<{S}>;
    class Ints : - List = {O}LList<{I}>;
    class Numbers : - List = {O}LList<{N}>;
    interface G = <A:{O}B:TA;>{O}
    interface P = <E:{O}>{O}
    class Q : - P = <T:{N}>{O}LP<{S}>;
    interface RunsNames : - Runs List = {O}LRuns;LList<{S}>;
    class Num = <T:{N}>{O}
      over({N})V
      over({O})V
      ext(LList;)V = (LList<+{N}>;)V
      ext({O})V
      sup(LList;)V = (LList<-{S}>;)V
      sup({O})V
      arr([{N})V
      arr({O})V
      narrow({S})V
      narrow({N})V
      prim(D)V
      varargs prim([{O})V
      only({N})V
      own(LNum;)V = (LNum<TT;>;)V
      own({O})V
      list()LList; = ()LList<TT;>;
      get(){N} = ()TT;
      array()[{N} = ()[TT;
    class Cell
      over(LCell;)V
      over({O})V
    class OfCell = <T:LCell;>{O}
      get()LCell; = ()TT;
    class Of = <T:{I}>{O}
      strict(I)V
      strict({O})V
      loose(J)V
      varargs loose([{O})V
    class Lists = <T::LList<{S}>;U:{N}>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
      pass(LList;)LList; = (LList<{S}>;)LList<{S}>;
    class Order = <T::Ljava/lang/Comparable<TT;>;>{O}
      other(LRuns;)V
      other({O})V
    class Two = <A:{N}B:{I}>{O}
      m({N})V = (TA;)V
      m({I})V
    class Both = <A:{N}B:{N}>{O}
      m({N})V = (TB;)V
      m({O})V
    class Three = <A:{N}B:{I}C:{I}>{O}
      m({N})V = (TA;)V
      m({I})V = (TB;)V
    class Loose = <S:{O}T::Ljava/io/Serializable;>{O}
      m(Ljava/io/Serializable;)V = (TT;)V
      m(LG;)V = (LG<TT;-TS;>;)V
    class Links = <A::LRuns;B:{I}>{O}
      over(LRuns;)V
      over({O})V
    class Run = <T::LRuns;>{O}
      over(LRuns;)V
      over({O})V
      varargs va([LRuns;)V
      varargs va([{O})V
      own(LRuns;)V = (TT;)V
      own({O})V
    class Below = <A:{O}B:TA;>{O}
      grow([[{S})V
      grow({O})V
      longs([J)V
      longs({O})V
      runs(LRuns;)V
      runs({O})V
    class Par = <A:{I}B:TA;>{O}
      over({N})V
      over({O})V
      loose(I)V
      varargs loose([{O})V
    class Hold = <S:{O}>{O}
      num()LNum; = ()LNum<-TS;>;
    class Item : - Runs = <A:{O}B::LRuns;>{O}LRuns;
      field v {O} = TA;
    class Box = <S:{I}>{O}
      item()LItem; = ()LItem<TS;-{I}>;
    class OfItem = <T:LItem<-LRuns;*>;>{O}
      get()LItem; = ()TT;
    class Via = <S:{N}>{O}
      num()LNum; = ()LNum<-TS;>;
    class Inner = <T:LNum<-{O}>;>{O}
      over({N})V
      over({O})V
    class Sorted = <T::Ljava/lang/Comparable<TT;>;>{O}
      over(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<{I}>;)V
      over({O})V
      same(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<TT;>;)V
      same({O})V
    class Raws = <T:LArray;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class Nested = <A:{N}B::LRuns;>{O}
      over(LRuns;)V
      over({O})V
    interface Holds = <U::LRuns;>{O}
    interface Mark
    class Self = <T::LHolds<-LSelf<TT;>;>;>{O}
      over(LRuns;)V
      over({O})V
      over(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<TT;>;)V
    class SubSelf : Self = <V::LHolds<-LSelf<TV;>;>;>LSelf<TV;>;
    class OfNum = <T:LNum<-{O}>;>{O}
      get()LNum; = ()TT;
    class Multi = <T:{N}:LRuns;>{O}
      over(LRuns;)V
      over({O})V
    class Twice = <A:{O}B:{O}>{O}
    class Grow = <S:{O}A:{O}T:LGrow<TS;LTwice<TA;TA;>;-TS;>;>{O}
      over(LRuns;)V
      over({O})V
    class Chain : - List = <X:{O}>{O}LList<LList<-LChain<LChain<TX;>;>;>;>;
    class Low = <T::LList<-LChain<LChain<{S}>;>;>;>{O}
      over({N})V
      over({O})V
    class Lost = <T:LGone;>{O}
      over(LRuns;)V
      over({O})V
    class Any = <T:{O}>{O}
      varargs log([{O})V
      log({O})V
    class Array : - List = <E:{O}>{O}LList<TE;>;
    interface GetArray
      abstract w()LArray;
    interface GetList
      abstract w()LList; = ()LList<{S}>;
    interface GetBoth : - GetArray GetList = <T:LArray<*>;>{O}LGetArray;LGetList;
    interface GetRuns = <X::LRuns;>{O}
      abstract w()LRuns; = ()TX;
    interface GetNumber = <Y:{N}>{O}
      abstract w(){N} = ()TY;
    interface GetParts : - GetRuns GetNumber = <T::LRuns;:{C}S:{I}>{O}LGetRuns<TT;>;LGetNumber<TS;>;
    class Meet = <T:LNum<-{S}>;:LRunsNames;>{O}
      get()LNum; = ()TT;
    class Map = <K:{N}V::{C}E:{N}>{O}
      find({N})V = (TK;)V
      find({C})V = (TV;)V
    class Base
    class Base$In
      <init>(LBase;{N})V
      <init>(LBase;{O})V
    class Sub : Base = <T:{N}>LBase;
    class SubOfX : X = <T:{N}>LX;
    interface Cmp = <E:{O}>{O}
    interface Tag = <E::LCmp;>{O}
    interface Key : - Cmp Tag = {O}LCmp<LKey;>;LTag<LKey;>;
    class KeyBox = <T::LTag<-LKey;>;>{O}
      over(LCmp;)V = (LCmp<{I}>;)V
      over({O})V
    class RawLists = <T::LList;>{O}
      get()LList; = ()TT;
      beside(LInts;)V
      beside(LList;)V = (LList<{S}>;)V
      pass(LList;)LList; = (LList<{S}>;)LList<{S}>;
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    interface NumI = <T:{N}>{O}
    class BoxI = <R:{O}T::LNumI<-TR;>;>{O}
      list()LList; = ()LList<TT;>;
      get()LNumI; = ()TT;
    class RunBox = <E::LRuns;>{O}
    class Source = <T::LNumI<-LRuns;>;>{O}
      runBox()LRunBox; = ()LRunBox<+TT;>;
    class BoxV = <R:{O}A::LNumI<-TR;>;B:TA;>{O}
    class BoxTwo = <R:{O}T::LRuns;:LNumI<-TR;>;>{O}
    class Use
      rawListsBelowInts()LRawLists; = ()LRawLists<+LInts;>;
      key()LKey;
      keyBox()LKeyBox; = ()LKeyBox<-LKey;>;
      rawListsOfIntLists()LRawLists; = ()LRawLists<-LList<{I}>;>;
      rawArray()LArray;
      rawListsOfArrays()LRawLists; = ()LRawLists<-LArray;>;
      rawListsOfLists()LRawLists; = ()LRawLists<-LList;>;
      rawListsOfInts()LRawLists; = ()LRawLists<-LInts;>;
      lostOfGone()LLost; = ()LLost<-LGone;>;
      boxI()LBoxI; = ()LBoxI<LRuns;+LRuns;>;
      boxTwo()LBoxTwo; = ()LBoxTwo<LRuns;*>;
      takeBox(LBoxI;)V = (LBoxI<LRuns;+{N}>;)V
      takeBox({O})V
      takeTwo(LBoxTwo;)V = (LBoxTwo<LRuns;+{N}>;)V
      takeTwo({O})V
      source()LSource; = ()LSource<*>;
      takeRuns(LRunBox;)V = (LRunBox<+{N}>;)V
      takeRuns({O})V
      boxV()LBoxV; = ()LBoxV<LRuns;*+LRuns;>;
      takeV(LBoxV;)V = (LBoxV<LRuns;*+{N}>;)V
      takeV({O})V
      num()LNum; = ()LNum<-{S}>;
      cell()LOfCell; = ()LOfCell<-{S}>;
      both({O}{N})V
      both({O}{O})V
      pair(LTwice;)V = (LTwice<+LNum<*>;+{N}>;)V
      pair({O})V
      twoNums()LTwice; = ()LTwice<LNum<-{O}>;LNum<-{O}>;>;
      numObject()LNum; = ()LNum<-{O}>;
      numArray()LNum; = ()LNum<-[{N}>;
      of()LOf; = ()LOf<-{S}>;
      ofObject()LOf; = ()LOf<-{O}>;
      lists()LLists; = ()LLists<-LInts;*>;
      rawLists()LLists; = ()LLists<-LList;*>;
      goodLists()LLists; = ()LLists<-LList<{S}>;-LRuns;>;
      order()LOrder; = ()LOrder<-{S}>;
      two()LTwo; = ()LTwo<-{I}-{N}>;
      bothText()LBoth; = ()LBoth<-{S}-{N}>;
      bothObject()LBoth; = ()LBoth<-{O}-{N}>;
      three()LThree; = ()LThree<-{I}-{I}-{N}>;
      loose()LLoose; = ()LLoose<{O}*>;
      links()LLinks; = ()LLinks<-{I}-{S}>;
      run()LRun; = ()LRun<-{I}>;
      namesRun()LRun; = ()LRun<-LList<{S}>;>;
      anyRun()LRun; = ()LRun<*>;
      texts()LBelow; = ()LBelow<[{S}-{S}>;
      boxed()LBelow; = ()LBelow<[J-{I}>;
      longs()LBelow; = ()LBelow<[J-[I>;
      par()LPar; = ()LPar<*-{S}>;
      hold()LHold; = ()LHold<-{S}>;
      pick({N}){N}
      pick({O}){N}
      box()LBox; = ()LBox<-LRuns;>;
      ofItem()LOfItem; = ()LOfItem<-{S}>;
      ofNum()LOfNum; = ()LOfNum<-{S}>;
      intLists()LLists; = ()LLists<-LList<{I}>;*>;
      ofMark()LSelf; = ()LSelf<-LMark;>;
      subOfMark()LSubSelf; = ()LSubSelf<-LMark;>;
      sortedRuns()LSorted; = ()LSorted<-LRuns;>;
      namesLinks()LLinks; = ()LLinks<-LNames;-{S}>;
      anyHold()LHold; = ()LHold<*>;
      via()LVia; = ()LVia<*>;
      sorted()LSorted; = ()LSorted<-{S}>;
      raws()LRaws; = ()LRaws<-{S}>;
      nestedIn()LNested; = ()LNested<-{S}-LList<+{N}>;>;
      inner()LInner; = ()LInner<-{S}>;
      multi()LMulti; = ()LMulti<-{S}>;
      grow()LGrow; = ()LGrow<{S}{S}-{S}>;
      low()LLow; = ()LLow<-LChain<{S}>;>;
      lost()LLost; = ()LLost<-{S}>;
      gone()LAny; = ()LAny<-LGone;>;
      getBoth()LGetBoth; = ()LGetBoth<-LList<{S}>;>;
      getAny()LGetBoth; = ()LGetBoth<*>;
      getParts()LGetParts; = ()LGetParts<-{I}*>;
      meet()LMeet; = ()LMeet<*>;
      map()LMap; = ()LMap<-{I}-{S}-{S}>;
      sub()LSub; = ()LSub<-{S}>;
      subOfX()LSubOfX; = ()LSubOfX<-{S}>;
      nums()LList; = ()LList<LNum<-{O}>;>;
      grid()[[LRun; = ()[[LRun<-{O}>;
      listOfQ()LList; = ()LList<LQ<-{S}>;>;
      take(LList;)V = (LList<+{N}>;)V
      take({O})V
      nested(LList;)V = (LList<+LP<+{N}>;>;)V
      nested({O})V
      grids([[LRuns;)V
      grids({O})V
      beside(LList;{N})V = (LList<*>;{N})V
      beside(LList;{O})V = (LList<*>;{O})V
      none(LNum;)V = (LNum<-{O}>;)V
      none({N})V
      plain({N})V
      plain({O})V";

const NUMBER: &str = "Ljava/lang/Number;";
const OBJECT: &str = "Ljava/lang/Object;";
const OBJECTS: &str = "[Ljava/lang/Object;";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", NUMBER))
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ void f(Use u, List raw, Names names, Ints ints, Numbers numbers, Runs runs) {{ {code} }} }}"
    )
}

/// Check that the source is refused because the selection is not known.
fn refuse(library: &Library, source: &str) {
    let (code, message) = refusal(library, source);
    assert_eq!(code, UnsupportedSemantic, "{source}: {message}");
    let expected = "a lower bound whose effect is not known in a call of";
    assert!(message.contains(expected), "{source}: {message}");
}

#[test]
fn a_call_that_a_lower_bound_can_change_is_refused() {
    let (_root, library) = library();
    for call in [
        // The declared bound is raw. In the first call the lower bound is certainly below it.
        "u.rawListsOfInts().over(ints)",
        "u.rawListsOfIntLists().over(ints)",
        // One bound of a type variable leads through the wildcard in another one.
        "u.take(u.boxI().list())",
        "u.takeBox(u.boxI())",
        "u.takeTwo(u.boxTwo())",
        // The bound is a type variable itself, and one of its bounds has the wildcard.
        "u.takeRuns(u.source().runBox())",
        "u.takeV(u.boxV())",
        "u.num().over(\"x\")",
        "u.num().ext(names)",
        "u.num().sup(numbers)",
        "u.num().arr(new String[0])",
        "u.lists().over(ints)",
        // Unboxing of what is above the text.
        "u.of().loose(\"x\")",
        // Applicable without the lower bound, but it decides which method is more specific: of two
        // types, of a type and a type variable, of a type variable and a type, and of two type
        // variables.
        "u.numObject().over(5)",
        "u.bothObject().m(5)",
        "u.two().m(null)",
        "u.three().m(null)",
        // A type variable without a lower bound beside a type with a wildcard.
        "u.loose().m(null)",
        // The argument for a type variable.
        "u.bothText().m(\"x\")",
        // The argument has the type with the wildcard, or an array or list of it.
        "u.plain(u.numObject())",
        "u.take(u.nums())",
        "u.grids(u.grid())",
        "u.nested(u.listOfQ())",
        // The same type twice, of which only the second one decides.
        "u.pair(u.twoNums())",
        // Only the type of a parameter has a wildcard.
        "u.none(null)",
        // The path begins at one type variable and ends at another one.
        "u.links().over(\"x\")",
        // Arrays as lower bounds and as declared ones.
        "u.numArray().over(new Integer[0][0])",
        "u.texts().grow(\"x\")",
        "u.boxed().longs(5)",
        "u.longs().longs(new int[0])",
        // The lower bound or the declared one is a type variable.
        "u.hold().num().over(\"x\")",
        "u.par().over(\"x\")",
        "u.par().over((Object) \"x\")",
        "u.par().loose(\"x\")",
        // The type of the argument mentions the type variable.
        "u.beside(u.num().list(), \"x\")",
        // The declared bound names the type variable, as the parameter does.
        "u.sortedRuns().same(runs)",
        // The lower bound of the last step names the type variable of the argument.
        // The method with the type `Comparable<T>` names the capture of the receiver, which is not
        // that of the argument.
        "u.ofMark().over(u.ofMark())",
        "u.ofMark().over(u.subOfMark())",
        // The last step is an unchecked conversion.
        "u.raws().over(\"x\")",
        // A type argument in the first step needs the other lower bound.
        "u.nestedIn().over(names)",
        // The declared bound has a wildcard itself.
        "u.inner().over(\"x\")",
        // The bound counts although the path of the argument does not reach it.
        "u.inner().over(5)",
        // The type variable has a second bound.
        "u.multi().over(\"x\")",
        // The argument is boxed.
        "u.run().over(5)",
        "u.run().va(5, 5)",
        // The type of the receiver or argument has several parts. One has the wildcard, and for the
        // argument another one has the type arguments.
        "u.meet().get().over(\"x\")",
        "u.take(u.meet().get())",
        // The bounds have ever larger types, or their class file is missing.
        "u.grow().over(5)",
        "u.lost().over(\"x\")",
        // Another method is applicable without the lower bound.
        "u.num().narrow(\"x\")",
        // An argument or the receiver has the type variable as its type.
        "u.both(u.num().get(), \"x\")",
        "u.both(u.num().array(), \"x\")",
        "u.cell().get().over(\"x\")",
    ] {
        refuse(&library, &in_method(&format!("{call};")));
    }
}

#[test]
fn a_call_that_no_lower_bound_can_change_selects_a_method() {
    let (_root, library) = library();
    for (call, parameters) in [
        // A raw bound counts beside the one below it, but a raw supertype of a class does not.
        (
            "u.rawListsBelowInts().over(u.rawListsBelowInts().get())",
            "LList;",
        ),
        ("u.rawListsBelowInts().over(ints)", OBJECT),
        // The lower bound is within the declared one, whose wildcard has a raw bound.
        ("u.keyBox().over(u.key())", OBJECT),
        // The lower bound is the declared one, which has no class file.
        ("u.lostOfGone().over(\"x\")", OBJECT),
        // The lower bound and the declared bound are raw.
        ("u.rawListsOfLists().over(ints)", OBJECT),
        // The lower bound is a type variable that has none itself.
        ("u.anyHold().num().over(5)", NUMBER),
        // The type arguments of the declared bound do not fit those of the parameter.
        ("u.sorted().over(\"x\")", OBJECT),
        // The bound and the receiver of the call are captured each by itself.
        ("u.ofNum().get().own(\"x\")", OBJECT),
        // An unchecked conversion can only be the last step.
        ("u.namesRun().over(raw)", OBJECT),
        // The argument is not below the lower bound.
        ("u.num().over(5)", NUMBER),
        ("u.num().over(runs)", OBJECT),
        ("u.num().arr(new Object[0])", OBJECT),
        ("u.bothText().m(5)", NUMBER),
        (
            "u.both(u.num().array(), 5)",
            "Ljava/lang/Object;Ljava/lang/Number;",
        ),
        (
            "u.both(u.num().get(), 5)",
            "Ljava/lang/Object;Ljava/lang/Number;",
        ),
        // The declared bound is not below the parameter.
        ("u.num().prim(\"x\")", OBJECTS),
        ("u.order().other(\"x\")", OBJECT),
        ("u.texts().runs(\"x\")", OBJECT),
        // No conversion unboxes in the first phase, or after boxing.
        ("u.of().strict(\"x\")", OBJECT),
        ("u.ofObject().loose(true)", OBJECTS),
        // Each type variable counts by its own lower bound.
        ("u.map().find(\"x\")", "Ljava/lang/CharSequence;"),
        // The lower bound is within the declared bound, or the argument is not below the other one.
        ("u.goodLists().over(names)", "LList;"),
        ("u.goodLists().over(ints)", OBJECT),
        ("u.via().num().over(\"x\")", OBJECT),
        // The lower bound is a type variable that has none itself.
        ("u.anyHold().num().over(5)", NUMBER),
        // The type arguments of the declared bound do not fit those of the parameter.
        ("u.sorted().over(\"x\")", OBJECT),
        // The bound and the receiver of the call are captured each by itself.
        ("u.ofNum().get().own(\"x\")", OBJECT),
        // An unchecked conversion can only be the last step.
        ("u.namesRun().over(raw)", OBJECT),
        // The path begins at one type variable, and none leads on to the other one.
        ("u.namesLinks().over(\"x\")", OBJECT),
        // Nothing but a bound that names the type variable is below it.
        ("u.anyRun().own(u.numObject())", OBJECT),
        // The comparison of the lower bound with the declared one is too deep, and the argument is
        // not below the lower one.
        ("u.low().over(\"x\")", OBJECT),
        // Each type is below `Object`, also without its class file.
        ("u.gone().log(new int[0])", OBJECT),
        // The type with the wildcard is that of the receiver of another call.
        ("u.plain(u.num().toString())", OBJECT),
        // A raw type converts in each case, perhaps without an unchecked conversion.
        ("u.rawLists().over(raw)", "LList;"),
    ] {
        let found = references(&library, &in_method(&format!("{call};")));
        let last = found.last().unwrap();
        assert!(last.contains(&format!("({parameters})")), "{call}: {last}");
    }
    // The type of the receiver of the outer call does not count for the inner one.
    let found = references(&library, &in_method("u.num().only(u.pick(\"x\"));"));
    let inner = found.iter().find(|it| it.contains("pick")).unwrap();
    assert!(inner.contains(&format!("({OBJECT})")), "{inner}");
    // The raw type is no subtype of the lower bound, so only an unchecked conversion is left.
    references(&library, &in_method("u.intLists().pass(raw).get();"));
    // The type of the field does not name the lower bound of the object that leads to its own.
    for assignment in [
        "u.box().item().v = 5",
        "u.box().item().v++",
        "u.ofItem().get().v = \"x\"",
    ] {
        let (code, message) = refusal(&library, &in_method(&format!("{assignment};")));
        assert_eq!(code, UnsupportedSemantic, "{assignment}: {message}");
        let expected = "an assignment to field `v` is unsupported";
        assert!(message.contains(expected), "{assignment}: {message}");
    }
    // The bounds are both raw, so the result is certainly erased.
    let use_of_result = "u.rawListsOfArrays().pass(u.rawArray()).get().length();";
    let (code, message) = refusal(&library, &in_method(use_of_result));
    assert_eq!(code, SemanticError, "{message}");
    // The unchecked conversion from a raw bound erases the result.
    let own = "u.rawListsBelowInts()";
    let use_of_result = format!("{own}.pass({own}.get()).get().length();");
    let (code, message) = refusal(&library, &in_method(&use_of_result));
    assert_eq!(code, SemanticError, "{message}");
    // A value is an `Ints` and a raw `List`, and neither parameter is more specific.
    let call = "u.rawListsBelowInts().beside(u.rawListsBelowInts().get());";
    let (code, message) = refusal(&library, &in_method(call));
    assert_eq!(code, SemanticError, "{message}");
    assert!(message.contains("is ambiguous"), "{message}");
    let (code, message) = refusal(&library, &in_method("u.num().only(runs);"));
    assert_eq!(code, SemanticError, "{message}");
    let (code, message) = refusal(&library, &in_method("u.rawLists().pass(raw).get();"));
    assert_eq!(code, UnsupportedSemantic, "{message}");
    let expected = "a type argument whose effect is not known in the result of method `get`";
    assert!(message.contains(expected), "{message}");
}

#[test]
fn a_lower_bound_can_change_which_result_takes_the_place_of_others() {
    let (_root, library) = library();
    let found = references(&library, &in_method("u.getAny().w();"));
    let last = found.last().unwrap();
    assert!(last.contains("w:()LArray;"), "{last}");
    // `List<String>` is a subtype of the raw `Array` here, and not the other way round.
    // An `Integer` is one of `Runs & CharSequence` there.
    for call in ["u.getBoth().w();", "u.getParts().w();"] {
        let (code, message) = refusal(&library, &in_method(call));
        assert_eq!(code, UnsupportedSemantic, "{call}: {message}");
        let expected = "several methods with equivalent signatures";
        assert!(message.contains(expected), "{call}: {message}");
    }
}

#[test]
fn a_constructor_depends_on_the_type_of_the_enclosing_instance() {
    let (_root, library) = library();
    for creation in ["u.sub().new In(\"x\");", "u.sub().new In(\"x\") { };"] {
        refuse(&library, &in_method(creation));
    }
    refuse(
        &library,
        "class Y extends Base.In { Y(Use u) { u.sub().super(\"x\"); } }",
    );
    let found = references(&library, &in_method("u.sub().new In(5);"));
    assert!(found.last().unwrap().contains(NUMBER), "{found:?}");
    let inner = "class In { In(Number n) { } In(Object o) { } }";
    let in_source = |code: &str| format!("class X {{ {inner} void f(Use u) {{ {code} }} }}");
    refuse(&library, &in_source("u.subOfX().new In(\"x\");"));
    refuse(&library, &in_source("u.subOfX().new In(\"x\") { };"));
    let subclass = "class Y extends X.In { Y(Use u) { u.subOfX().super(\"x\"); } }";
    refuse(&library, &format!("{} {subclass}", in_source("")));
    let found = references(&library, &in_source("u.subOfX().new In(5);"));
    assert!(found.last().unwrap().contains(NUMBER), "{found:?}");
}

#[test]
fn a_bound_can_name_its_type_parameter_in_an_argument_of_an_enclosing_class() {
    let (_root, library) = class_path(
        "class Outer = <T:{O}>{O}
         class Outer$In
         class Foo : Outer$In = LOuter<LFoo;>.In;
         class Rec = <T:LOuter<TT;>.In;>{O}
           get()LOuter$In; = ()TT;
           static make()LRec; = ()LRec<-LFoo;>;",
    );
    let source = "class X { void f() { Rec.make().get(); } }";
    let expected = ["static Rec.make:()LRec;", "virtual Rec.get:()LOuter$In;"];
    assert_eq!(references(&library, source), expected);
}

#[test]
fn a_search_that_is_too_long_refuses_the_call() {
    // Each declared bound is the next lower bound, and the last one has other type arguments than
    // the parameter.
    let library = |length: usize| {
        let mut text = String::from("interface List = <E:{O}>{O}");
        for position in 0..=length {
            text += &format!("\n class C{position}");
        }
        text += " : - List = {O}LList<{S}>;";
        let parameters: String = (1..=length).map(|it| format!("T{it}:LC{it};")).collect();
        let arguments: String = (0..length).map(|it| format!("-LC{it};")).collect();
        text += &format!(
            "\n class Chain = <{parameters}>{{O}}
               over(LList;)V = (LList<{{I}}>;)V
               over({{O}})V
             class Use
               chain()LChain; = ()LChain<{arguments}>;"
        );
        class_path(&text)
    };
    let source = "class X { void f(Use u, C0 first) { u.chain().over(first); } }";
    let (_root, short) = library(20);
    let found = references(&short, source);
    assert!(found.last().unwrap().contains(OBJECT), "{found:?}");
    let (_root, long) = library(120);
    refuse(&long, source);
}
