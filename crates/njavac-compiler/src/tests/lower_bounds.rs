//! Calls that depend on a lower bound outside the bound of its type parameter (JLS 25 §4.10.2,
//! §5.1.10): the type variable of `Num<? super String>` is above `String` and below `Number`.

use super::class_path::{compile, references};
use super::decode_full_class;
use super::library_members::refusal;
use super::library_rules::method_references;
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
      two({N})V
      two(Ljava/lang/CharSequence;)V
      own(LNum;)V = (LNum<TT;>;)V
      own({O})V
      list()LList; = ()LList<TT;>;
      listArray()[LList; = ()[LList<TT;>;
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
      number({N})V
      number({O})V
    class Par = <A:{I}B:TA;>{O}
      over({N})V
      over({O})V
      loose(I)V
      varargs loose([{O})V
      listArray()[LList; = ()[LList<TB;>;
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
    class Bounded = <R:{O}T:LNum<-TR;>;>{O}
      get()LNum; = ()TT;
    class InnerText = <T:LNum<-{S}>;>{O}
      over({N})V
      over({O})V
    class Sorted = <T::Ljava/lang/Comparable<TT;>;>{O}
      over(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<{I}>;)V
      over({O})V
      same(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<TT;>;)V
      same({O})V
    class Wider = <T::LList<+{N}>;>{O}
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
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
    class Raws = <T:LArray;>{O}
      raw(LArray;)V
      raw({O})V
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class ThroughGone = <A:LGone;B:{N}>{O}
      only({N})V
      over({N})V
      over({O})V
    class RawArray : Array
    interface NumI = <T:{N}>{O}
    class BoxI = <R:{O}T::LNumI<-TR;>;>{O}
      list()LList; = ()LList<TT;>;
      get()LNumI; = ()TT;
    class RunBox = <E::LRuns;>{O}
    class Source = <T::LNumI<-LRuns;>;>{O}
      runBox()LRunBox; = ()LRunBox<+TT;>;
    class BoxV = <R:{O}A::LNumI<-TR;>;B:TA;>{O}
    class BoxTwo = <R:{O}T::LRuns;:LNumI<-TR;>;>{O}
    class RawAndNames = <A:LRawArray;B::LList<{S}>;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class RawArrays = <T:LRawArray;>{O}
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
    class SubSelf : Self = <V::LHolds<-LSelf<TV;>;>;>LSelf<TV;>;
    class Held = <T::Ljava/lang/CharSequence;>{O}
      put({O}Ljava/lang/CharSequence;)V = ({O}TT;)V
    class Under = <T:{S}>{O}
      get(){S} = ()TT;
    class Put = <T:{O}>{O}
      put({O}{O})V = ({O}TT;)V
    class Marked = <A::LMark;>{O}
      over(LRuns;)V
      over({O})V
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
    class OfSub = <T:LSub<-{S}>;>{O}
      get()LSub; = ()TT;
    class SubOfX : X = <T:{N}>LX;
    class Use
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
      objectLists()LLists; = ()LLists<-{O}*>;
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
      numsBelow()LBelow; = ()LBelow<[LNum<-{O}>;-{S}>;
      objectArrays()LRawArrays; = ()LRawArrays<-{O}>;
      wider()LWider; = ()LWider<-LList<LNum<-{O}>;>;>;
      rawListsBelowInts()LRawLists; = ()LRawLists<+LInts;>;
      key()LKey;
      keyBox()LKeyBox; = ()LKeyBox<-LKey;>;
      rawListsOfIntLists()LRawLists; = ()LRawLists<-LList<{I}>;>;
      rawArray()LArray;
      rawListsOfObjects()LRawLists; = ()LRawLists<-{O}>;
      rawListsOfArrays()LRawLists; = ()LRawLists<-LArray;>;
      rawListsOfLists()LRawLists; = ()LRawLists<-LList;>;
      rawListsOfInts()LRawLists; = ()LRawLists<-LInts;>;
      boxed()LBelow; = ()LBelow<[J-{I}>;
      arrays()LBelow; = ()LBelow<[J-Ljava/lang/Cloneable;>;
      longs()LBelow; = ()LBelow<[J-[I>;
      par()LPar; = ()LPar<*-{S}>;
      hold()LHold; = ()LHold<-{S}>;
      pick({N}){N}
      pick({O}){N}
      box()LBox; = ()LBox<-LRuns;>;
      ofItem()LOfItem; = ()LOfItem<-{S}>;
      put()LPut; = ()LPut<{N}>;
      held()LHeld; = ()LHeld<{S}>;
      under()LUnder; = ()LUnder<-{I}>;
      rawArrays()LRawArrays; = ()LRawArrays<-{S}>;
      ofRawInts()LRawArrays; = ()LRawArrays<-LList<{I}>;>;
      intList()LList; = ()LList<{I}>;
      innerText()LInnerText; = ()LInnerText<-{S}>;
      objectNums()[LNum; = ()[LNum<-{O}>;
      textNums()[LNum; = ()[LNum<-{S}>;
      bounded()LBounded; = ()LBounded<{S}*>;
      throughGone()LThroughGone; = ()LThroughGone<-{S}-LGone;>;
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
      rawAndNames()LRawAndNames; = ()LRawAndNames<-{S}-{S}>;
      marked()LMarked; = ()LMarked<-LSelf<*>;>;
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
      lostOfGone()LLost; = ()LLost<-LGone;>;
      gone()LAny; = ()LAny<-LGone;>;
      getBoth()LGetBoth; = ()LGetBoth<-LList<{S}>;>;
      getAny()LGetBoth; = ()LGetBoth<*>;
      getParts()LGetParts; = ()LGetParts<-{I}*>;
      meet()LMeet; = ()LMeet<*>;
      map()LMap; = ()LMap<-{I}-{S}-{S}>;
      sub()LSub; = ()LSub<-{S}>;
      ofSub()LOfSub; = ()LOfSub<*>;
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
const OBJECT_AND_OBJECT: &str = "Ljava/lang/Object;Ljava/lang/Object;";
const OBJECT_AND_NUMBER: &str = "Ljava/lang/Object;Ljava/lang/Number;";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", NUMBER))
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ void f(Use u, List raw, Names names, Ints ints, Numbers numbers, Runs runs) {{ {code} }} }}"
    )
}

/// Check that `call` selects the method with these `parameters`.
fn select(library: &Library, call: &str, parameters: &str) {
    let found = references(library, &in_method(&format!("{call};")));
    let last = found.last().unwrap();
    assert!(last.contains(&format!("({parameters})")), "{call}: {last}");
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
        // A type argument, or the component of an array, needs the lower bound.
        "u.num().ext(names)",
        "u.num().sup(numbers)",
        "u.num().arr(new String[0])",
        "u.take(u.nums())",
        "u.grids(u.grid())",
        "u.nested(u.listOfQ())",
        // The same type twice, of which only the second one decides.
        "u.pair(u.twoNums())",
        // A type argument in the first step needs the other lower bound.
        "u.nestedIn().over(names)",
        // Unboxing of what is above the text.
        "u.of().loose(\"x\")",
        // Arrays as lower bounds and as declared ones.
        "u.numArray().over(new Integer[0][0])",
        "u.texts().grow(\"x\")",
        // The declared bound is a type variable.
        "u.par().over(\"x\")",
        "u.par().over((Object) \"x\")",
        "u.par().loose(\"x\")",
        "u.both(u.par().listArray(), \"x\")",
        // A type variable without a lower bound beside a type with a wildcard.
        "u.loose().m(null)",
        // The declared bound in the type of the argument names the type variable of that type.
        "u.marked().over(u.ofMark())",
        "u.marked().over(u.subOfMark())",
        // The last step is an unchecked conversion of a raw bound.
        "u.raws().over(\"x\")",
        // The comparison of `Object` with a class needs its class file, which is missing.
        "u.throughGone().over(\"x\")",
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
        // The wildcard is in the component of an array.
        "u.plain(u.objectNums())",
        "u.numsBelow().number(\"x\")",
        // The last step is an unchecked conversion.
        "u.rawArrays().over(\"x\")",
        "u.objectArrays().over(names)",
        // Then the chain would have two types with type arguments, and none is a subtype of the
        // other: the first one is the argument, or the lower bound.
        "u.ofRawInts().over(u.intList())",
        "u.ofRawInts().over(ints)",
        // One part of the argument has the wildcard, and another one the type arguments.
        "u.take(u.meet().get())",
        // The bounds have ever larger types.
        "u.grow().over(\"x\")",
        // The class file of the bound is missing.
        "u.lost().over(\"x\")",
    ] {
        refuse(&library, &in_method(&format!("{call};")));
    }
}

#[test]
fn an_argument_is_cast_to_the_type_of_the_parameter_in_the_declaration() {
    let (_root, library) = library();
    for (call, parameters, cast) in [
        // The declaration has the type `Object`, or `CharSequence`, and the call the type `Number`
        // or `String`.
        ("u.put().put(u.num().get(), \"x\")", OBJECT_AND_OBJECT, None),
        (
            "u.held().put(u.under().get(), 5)",
            "Ljava/lang/Object;Ljava/lang/CharSequence;",
            Some("java/lang/CharSequence"),
        ),
        (
            "u.held().put(u.under().get(), raw == null ? 5 : null)",
            "Ljava/lang/Object;Ljava/lang/CharSequence;",
            Some("java/lang/CharSequence"),
        ),
        // The declaration has the type of the call.
        (
            "u.both(u.num().get(), \"x\")",
            OBJECT_AND_NUMBER,
            Some("java/lang/Number"),
        ),
        // The store checks an element of the array that the call creates.
        ("u.run().va(5, 5)", "[LRuns;", None),
    ] {
        select(&library, call, parameters);
        let found = references(&library, &in_method(&format!("{call};")));
        let casts: Vec<_> = found
            .iter()
            .filter_map(|it| it.strip_prefix("checkcast "))
            .collect();
        assert_eq!(casts, Vec::from_iter(cast), "{call}: {found:?}");
    }
}

#[test]
fn a_lower_bound_can_make_a_call_ambiguous() {
    let (_root, library) = library();
    for call in [
        // Two types, a type and a type variable, a type variable and a type, two type variables.
        "u.numObject().over(5)",
        "u.bothObject().m(5)",
        "u.two().m(null)",
        "u.three().m(null)",
        // The argument has the type with the wildcard.
        "u.plain(u.numObject())",
        // A value is an `Ints` and a raw `List`.
        "u.rawListsBelowInts().beside(u.rawListsBelowInts().get())",
        // Only the lower bound permits one of the two unrelated types.
        "u.num().two(\"x\")",
    ] {
        let (code, message) = refusal(&library, &in_method(&format!("{call};")));
        assert_eq!(code, SemanticError, "{call}: {message}");
        assert!(message.contains("is ambiguous"), "{call}: {message}");
    }
}

#[test]
fn a_lower_bound_makes_a_value_a_subtype() {
    let (_root, library) = library();
    for (call, parameters) in [
        ("u.num().over(\"x\")", NUMBER),
        ("u.lists().over(ints)", "LList;"),
        // The path leads through a type without a class file.
        ("u.throughGone().only(\"x\")", NUMBER),
        // The path leads through a raw type.
        ("u.raws().raw(\"x\")", "LArray;"),
        // The path is certain, but the comparison without it is not.
        ("u.wider().over(u.nums())", "LList;"),
        // Another method is applicable without the lower bound.
        ("u.num().narrow(\"x\")", "Ljava/lang/String;"),
        // The argument for a type variable.
        ("u.bothText().m(\"x\")", NUMBER),
        // Only the type of a parameter has a wildcard.
        ("u.none(null)", "LNum;"),
        // The path begins at one type variable and ends at another one.
        ("u.links().over(\"x\")", "LRuns;"),
        // The lower bound is a type variable.
        ("u.hold().num().over(\"x\")", NUMBER),
        // The type of another argument mentions the type variable, or is one, or an array of one.
        (
            "u.beside(u.num().list(), \"x\")",
            "LList;Ljava/lang/Number;",
        ),
        ("u.both(u.num().array(), \"x\")", OBJECT_AND_NUMBER),
        ("u.both(u.num().listArray(), \"x\")", OBJECT_AND_NUMBER),
        // The argument is a type variable, and the wildcard is in its bound.
        ("u.plain(u.ofNum().get())", NUMBER),
        ("u.plain(u.boxI().get())", NUMBER),
        // The declared bound names the type variable, as the parameter does.
        ("u.sortedRuns().same(runs)", "Ljava/lang/Comparable;"),
        // The path leads through the wildcard of the bound.
        ("u.inner().over(\"x\")", NUMBER),
        // The wildcard of the bound counts beside the path that has reached the bound.
        ("u.innerText().over(\"x\")", NUMBER),
        // The type variable has a second bound.
        ("u.multi().over(\"x\")", "LRuns;"),
        // The argument is boxed.
        ("u.run().over(5)", "LRuns;"),
        // Each operand has its own path.
        ("u.num().over(raw == null ? \"x\" : 5)", NUMBER),
        // The declared bound is an array.
        ("u.boxed().longs(5)", "[J"),
        ("u.longs().longs(new int[0])", "[J"),
        ("u.arrays().longs(new int[0])", "[J"),
        // Another path ends in an unchecked conversion.
        ("u.rawAndNames().over(\"x\")", "LList;"),
        // The type of the receiver has several parts, or is a type variable.
        ("u.meet().get().over(\"x\")", NUMBER),
        ("u.cell().get().over(\"x\")", "LCell;"),
    ] {
        select(&library, call, parameters);
    }
    // The raw type is a subtype of the parameter there, so the result keeps its type arguments.
    references(
        &library,
        &in_method("u.objectLists().pass(raw).get().length();"),
    );
    references(
        &library,
        &in_method("u.rawLists().pass(raw).get().length();"),
    );
    // The type of the field does not name the lower bound of the object that leads to its own.
    for assignment in ["u.box().item().v = 5", "u.ofItem().get().v = \"x\""] {
        references(&library, &in_method(&format!("{assignment};")));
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
        // The argument is not below the lower bound.
        ("u.num().over(5)", NUMBER),
        ("u.num().over(runs)", OBJECT),
        ("u.num().arr(new Object[0])", OBJECT),
        ("u.bothText().m(5)", NUMBER),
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
        // No path leads to the bound of the type variable whose wildcard is in it.
        ("u.grow().over(5)", OBJECT),
        ("u.both(u.bounded().get(), \"x\")", OBJECT_AND_OBJECT),
        ("u.inner().over(5)", NUMBER),
        ("u.ofMark().over(u.ofMark())", OBJECT),
        // An array is not captured.
        ("u.both(u.textNums(), \"x\")", OBJECT_AND_OBJECT),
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
        select(&library, call, parameters);
    }
    // The type of the receiver of the outer call does not count for the inner one.
    let found = references(&library, &in_method("u.num().only(u.pick(\"x\"));"));
    let inner = found.iter().find(|it| it.contains("pick")).unwrap();
    assert!(inner.contains(&format!("({OBJECT})")), "{inner}");
    // The raw type is no subtype of the lower bound, so only an unchecked conversion is left.
    let (code, message) = refusal(
        &library,
        &in_method("u.intLists().pass(raw).get().length();"),
    );
    assert_eq!(code, SemanticError, "{message}");
    // The bounds are both raw, so the result is certainly erased.
    let use_of_result = "u.rawListsOfArrays().pass(u.rawArray()).get().length();";
    let (code, message) = refusal(&library, &in_method(use_of_result));
    assert_eq!(code, SemanticError, "{message}");
    // The unchecked conversion from a raw bound erases the result.
    let own = "u.rawListsBelowInts()";
    let use_of_result = format!("{own}.pass({own}.get()).get().length();");
    let (code, message) = refusal(&library, &in_method(&use_of_result));
    assert_eq!(code, SemanticError, "{message}");
    let (code, message) = refusal(&library, &in_method("u.num().only(runs);"));
    assert_eq!(code, SemanticError, "{message}");
    // Another conversion of the raw type can lead through the raw bound.
    let (code, message) = refusal(
        &library,
        &in_method("u.rawListsOfObjects().pass(raw).get();"),
    );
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
    let inner = "class In { In(Number n) { } In(Object o) { } }";
    let in_source = |code: &str| format!("class X {{ {inner} void f(Use u) {{ {code} }} }}");
    let source_subclass = "class Y extends X.In { Y(Use u) { u.subOfX().super(\"x\"); } }";
    for source in [
        in_method("u.sub().new In(\"x\");"),
        in_method("u.ofSub().get().new In(\"x\");"),
        in_method("u.sub().new In(\"x\") { };"),
        "class Y extends Base.In { Y(Use u) { u.sub().super(\"x\"); } }".to_owned(),
        in_source("u.subOfX().new In(\"x\");"),
        in_source("u.subOfX().new In(\"x\") { };"),
        format!("{} {source_subclass}", in_source("")),
    ] {
        let units = compile(&library, &[&source]);
        let units = units.unwrap_or_else(|error| panic!("{source}: {error:?}"));
        let mut found = Vec::new();
        for class in &units[0].classes {
            let class = decode_full_class(&class.bytes);
            let methods = class.methods.iter();
            found.extend(methods.flat_map(|it| method_references(&class, it)));
        }
        let is_selected = |it: &String| it.contains("<init>") && it.contains(NUMBER);
        assert!(found.iter().any(is_selected), "{source}: {found:?}");
    }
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
    // Each declared bound is the lower bound of the type variable before, and the last one has other
    // type arguments than the parameter.
    let library = |length: usize, is_reversed: bool| {
        let mut text = String::from("interface List = <E:{O}>{O}");
        for position in 0..=length {
            text += &format!("\n class C{position}");
        }
        text += " : - List = {O}LList<{S}>;";
        let mut order: Vec<usize> = (1..=length).collect();
        if is_reversed {
            order.reverse();
        }
        let parameters: String = order.iter().map(|it| format!("T{it}:LC{it};")).collect();
        let arguments: String = order.iter().map(|it| format!("-LC{};", it - 1)).collect();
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
    for (length, is_reversed) in [(20, true), (120, false)] {
        let (_root, short) = library(length, is_reversed);
        let found = references(&short, source);
        assert!(found.last().unwrap().contains(OBJECT), "{found:?}");
    }
    let (_root, long) = library(120, true);
    refuse(&long, source);
}
