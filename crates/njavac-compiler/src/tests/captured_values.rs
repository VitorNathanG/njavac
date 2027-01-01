//! Values whose type is a type variable of a capture (JLS 25 §4.4, §4.10.2, §5.1.10) or has one.

use super::class_path::{library_failure, references};
use super::inheritance::accept;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path, erased};

const CLASSES: &str = "
    interface Coll = <E:{O}>{O}
      abstract get(){O} = ()TE;
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
    interface Cmp = <T:{O}>{O}
    interface Map = <K:{O}V:{O}>{O}
    interface Left
      abstract left()I
    interface Right
      abstract right()I
    class Thing
      own()I
    package class p/Hidden
    package interface p/Secret : - Left
    class SecretThing : - p/Secret Right
    class OtherSecretThing : - p/Secret Right
    class Point
      field x I
      field y J
      static field zero I
      static origin()I
    class Kept
      field object {O}
      field number Ljava/lang/Number;
      field secret Lp/Secret;
      field integer {I}
      field text {S}
      field left LLeft;
      field right LRight;
      field lefts [LLeft;
      field integers [{I}
      field size J
    class RightText : Box = <T:{S}:LRight;>LBox<TT;>;
    class Wraps = <A:Ljava/lang/Short;B:{I}>{O}
      same(I)V
      wider(D)V
    class Box = <T:{O}>{O}
      field v {O} = TT;
      final field last {O} = TT;
      field items LList; = LList<TT;>;
      field arr [{O} = [TT;
      array(LList;)[{O} = (LList<{S}>;)[TT;
      get(){O} = ()TT;
      put({O})V = (TT;)V
      get(LList;){O} = (LList<{S}>;)TT;
      pick(LList;){O} = (LList<*>;)TT;
      list()LList; = ()LList<TT;>;
      lists()LList; = ()LList<LList<TT;>;>;
      arrays()LList; = ()LList<[TT;>;
      orders()LList; = ()LList<LCmp<-TT;>;>;
      wild()LList; = ()LList<+TT;>;
      map()LMap; = ()LMap<TT;LList<TT;>;>;
      array()[{O} = ()[TT;
      self()LBox; = ()LBox<TT;>;
      sup()LBox; = ()LBox<-TT;>;
      same(LList;)V = (LList<TT;>;)V
      into(LColl;)V = (LColl<-TT;>;)V
      from(LColl;)V = (LColl<+TT;>;)V
      two(LColl;)V = (LColl<TT;>;)V
      two(LList;)V = (LList<TT;>;)V
      eat(LList;)V = (LList<TT;>;)V
      eat({O})V
      nest({O}LList;)V = ({O}LList<TT;>;)V
      nest({O}{O})V
    class Grid : Box = <E:{O}>LBox<[TE;>;
    class Two = <A:{O}B:{O}>{O}
      flip()LTwo; = ()LTwo<TB;TA;>;
      map()LMap; = ()LMap<TA;TB;>;
      one(LColl;)V = (LColl<TA;>;)V
      one(LList;)V = (LList<TB;>;)V
      grow()LTwo; = ()LTwo<-LMap<TA;TB;>;-LMap<TA;TB;>;>;
    class Num = <T:Ljava/lang/Number;>{O}
      field v Ljava/lang/Number; = TT;
      get()Ljava/lang/Number; = ()TT;
      text(){S} = ()TT;
      set(Ljava/lang/Number;)V = (TT;)V
      array()[Ljava/lang/Number; = ()[TT;
      list()LList; = ()LList<TT;>;
      eat(LList;)V = (LList<TT;>;)V
      eat({O})V
    class Rows : - Coll = <E:{O}>{O}LColl<LList<TE;>;>;
      take(LColl;)V = (LColl<LList<TE;>;>;)V
      take({O})V
    class NumBox : Box = <T:Ljava/lang/Number;>LBox<TT;>;
    class Whole = <T:{I}>{O}
      field v {I} = TT;
      array()[{I} = ()[TT;
    class Small = <T:Ljava/lang/Short;>{O}
      field v Ljava/lang/Short; = TT;
    class Flag = <T:Ljava/lang/Boolean;>{O}
      field v Ljava/lang/Boolean; = TT;
    class WholeBox : Box = <T:{I}>LBox<TT;>;
    class Holder = <T:{O}>{O}
      field box LBox; = LBox<TT;>;
    class Sorted = <T::Ljava/lang/Comparable<TT;>;>{O}
      field v Ljava/lang/Comparable; = TT;
    class Chars = <T::Ljava/lang/CharSequence;:Ljava/lang/Comparable<{S}>;>{O}
      field v Ljava/lang/CharSequence; = TT;
    class SortedRight = <A:{O}B::Ljava/lang/Comparable<TA;>;:LRight;>{O}
      field v Ljava/lang/Comparable; = TB;
    class TwoClasses = <T:{S}:Ljava/lang/Number;>{O}
      get(){S} = ()TT;
    class Lefts = <T::LLeft;>{O}
      get()LLeft; = ()TT;
    class Both = <T::LLeft;:LRight;>{O}
      field v LLeft; = TT;
      get()LLeft; = ()TT;
      set(LLeft;)V = (TT;)V
      array()[LLeft; = ()[TT;
      grid()[[LLeft; = ()[[TT;
    class OfSecret = <T::Lp/Secret;>{O}
      field arr [Lp/Secret; = [TT;
    class OfHidden = <T:Lp/Hidden;>{O}
      field v Lp/Hidden; = TT;
      array()[Lp/Hidden; = ()[TT;
      set(Lp/Hidden;)V = (TT;)V
    interface Runs
    class Chained = <A::LRuns;B:{I}>{O}
      field v {I} = TB;
    class ThingBox : Box = <T:LThing;:LRight;>LBox<TT;>;
    class Secrets : Box = <T::Lp/Secret;:LRight;>LBox<TT;>;
    class TextBox : Box = <T:{S}>LBox<TT;>;
    class PointBox : Box = <T:LPoint;>LBox<TT;>;
    class LeftBox : Box = <T::LLeft;>LBox<TT;>;
    class OwnBox : Box = <T:LX;>LBox<TT;>;
    class SidesBox : Box = <T::LLeft;:LRight;>LBox<TT;>;
    class Rights = <T::LRight;>{O}
      right(LRight;)V = (TT;)V
    class LeftRights : Rights = <T::LLeft;:LRight;>LRights<TT;>;
    class Self = <T::LLeft;:LColl<TT;>;>{O}
      get()LLeft; = ()TT;
    interface OneColl : - Coll = <E:{O}>{O}LColl<TE;>;
    interface OtherColl : - Coll = <E:{O}>{O}LColl<TE;>;
    class Colls = <T::LOneColl<TT;>;:LOtherColl<TT;>;>{O}
      get()LOneColl; = ()TT;
    class Fixed = <T:{I}>{O}
      get(){I} = ()TT;
    class FixedText = <T:{S}>{O}
      get(){S} = ()TT;
    class Moved = <T:Ljava/lang/Number;>{O}
      get(){S} = ()TT;
    class Pair = <A:{O}B::LList<TA;>;>{O}
      take(LList;)V = (LList<TA;>;)V
      take({O})V
    class Rec = <T::LCmp<TT;>;>{O}
      get()LCmp; = ()TT;
      list()LList; = ()LList<TT;>;
    interface RawFace : - List
    interface Selves : - RawFace = <E:{O}>{O}LRawFace;
    class OwnSelves : - Selves = {O}LSelves<LOwnSelves;>;
    class RecSelves = <T::LSelves<TT;>;:LRawFace;>{O}
      get()LSelves; = ()TT;
    class Par = <A:{O}B:TA;>{O}
      first(){O} = ()TA;
      second(){O} = ()TB;
      firsts()LList; = ()LList<TA;>;
      seconds()LList; = ()LList<TB;>;
    class NumPar = <A:Ljava/lang/Number;B:TA;>{O}
      field v Ljava/lang/Number; = TA;
    class IntPar = <A:{I}B:TA;>{O}
      field v {I} = TA;
    interface Owner = <T:{O}>{O}
      twin()LTwin; = ()LTwin<TT;-{S}>;
      owners()LList; = ()LList<LOwner<TT;>;>;
    class Twin = <A:{O}B::LOwner<TA;>;>{O}
      par()LPar; = ()LPar<TB;-{I}>;
      open()LPar; = ()LPar<TB;*>;
      owners()LList; = ()LList<LOwner<TA;>;>;
    class Foo = <T:{O}>{O}
      pick({O})LPar; = (TT;)LPar<TT;-{I}>;
      varargs pick([{O})LPar; = ([{O})LPar<TT;-{I}>;
      list()LList; = ()LList<TT;>;
      mid()LTwin; = ()LTwin<TT;*>;
      twin()LTwin; = ()LTwin<TT;-{S}>;
      par()LPar; = ()LPar<TT;-{I}>;
      array()LBox; = ()LBox<+[TT;>;
      four()LFour; = ()LFour<TT;-TT;>;
      five()LFive; = ()LFive<TT;-TT;>;
    class Five = <A:{O}B:LNum<-{S}>;>{O}
      firsts()LList; = ()LList<TA;>;
    class Four = <A:{O}B:Ljava/lang/Number;>{O}
      firsts()LList; = ()LList<TA;>;
      others()LList; = ()LList<{S}>;
    class Lost = <T:LGone;>{O}
      arrays()LList; = ()LList<[TT;>;
      list()LList; = ()LList<TT;>;
    class Outer = <T:Ljava/lang/Number;>{O}
      in()LOuter$In; = ()LOuter<-TT;>.In<TT;>;
    class Outer$In = <U:{O}>{O}
    class Outer$Plain
    class OfPlain : Outer$Plain = LOuter<{I}>.Plain;
    class PlainPair = <A:{O}B:TA;>{O}
      get()LOuter$Plain; = ()TB;
      all()[LOuter$Plain; = ()[TB;
    class MidPlain : Outer$Plain = <T:{O}>LOuter$Plain;
    class PlainBox = <T:LOuter$Plain;>{O}
      get()LOuter$Plain; = ()TT;
      all()[LOuter$Plain; = ()[TT;
    interface GetOf = <T:{O}>{O}
      abstract m(){O} = ()TT;
    interface GetText
      abstract m(){O} = (){O}
    interface AlsoOf = <T:{O}>{O}
      abstract m(){O} = ()TT;
    interface Twice : - GetOf AlsoOf = <T:{O}>{O}LGetOf<TT;>;LAlsoOf<TT;>;
    interface Below : - AlsoOf GetOf = <A:Ljava/lang/Number;:LCmp<*>;B:TA;>{O}LAlsoOf<TB;>;LGetOf<TA;>;
    interface Above : - GetOf AlsoOf = <A:Ljava/lang/Number;:LCmp<*>;B:TA;>{O}LGetOf<TA;>;LAlsoOf<TB;>;
    interface Halves : - GetOf AlsoOf = <A::LCmp<+LGone;>;B::LCmp<+LLostToo;>;>{O}LGetOf<TA;>;LAlsoOf<TB;>;
    interface GetArray = <T:{O}>{O}
      abstract a()[{O} = ()[TT;
    interface AlsoArray = <T:{O}>{O}
      abstract a()[{O} = ()[TT;
    interface GetIntegers
      abstract a()[{I}
    interface TwoArrays : - GetArray AlsoArray = <T:{O}>{O}LGetArray<TT;>;LAlsoArray<TT;>;
    interface BelowArrays : - GetArray AlsoArray = <A:Ljava/lang/Number;B:TA;>{O}LGetArray<TA;>;LAlsoArray<TB;>;
    interface HalvesArrays : - GetArray AlsoArray = <A::LCmp<+LGone;>;B::LCmp<+LLostToo;>;>{O}LGetArray<TA;>;LAlsoArray<TB;>;
    interface MixedArrays : - GetArray GetIntegers = <T:{O}>{O}LGetArray<TT;>;LGetIntegers;
    interface Mixed : - GetOf GetText = <T:{O}>{O}LGetOf<TT;>;LGetText;
    class Use
      any()LBox; = ()LBox<*>;
      all()[LList; = ()[LList<{S}>;
      listGrid()[[LList; = ()[[LList<{S}>;
      integerArray()[{I}
      numberArray()[Ljava/lang/Number;
      inners()[LOuter$In; = ()[LOuter<{I}>.In<{S}>;
      plains()[LOuter$Plain; = ()[LOuter<{I}>.Plain;
      rawPlains()[LOuter$Plain;
      belowPlains()[LOfPlain;
      plainBox()LPlainBox; = ()LPlainBox<*>;
      plainBoxOfLeft()LPlainBox; = ()LPlainBox<+LLeft;>;
      midPlain()LMidPlain; = ()LMidPlain<{I}>;
      midPlains()[LMidPlain; = ()[LMidPlain<{I}>;
      gonePlainBox()LPlainBox; = ()LPlainBox<+LOuter<+LGone;>.Plain;>;
      midPlainBox()LPlainBox; = ()LPlainBox<+LMidPlain<{I}>;>;
      plainPair()LPlainPair; = ()LPlainPair<*+LOuter$Plain;>;
      wildPlainBox()LPlainBox; = ()LPlainBox<+LOuter<*>.Plain;>;
      integerPlainPair()LPlainPair; = ()LPlainPair<+LOuter<{I}>.Plain;+LOuter$Plain;>;
      integerPlainBox()LPlainBox; = ()LPlainBox<+LOuter<{I}>.Plain;>;
      fixed()LFixed; = ()LFixed<*>;
      colls()LColls; = ()LColls<*>;
      itself()LSelf; = ()LSelf<*>;
      comparable()Ljava/lang/Comparable; = ()Ljava/lang/Comparable<*>;
      fixedText()LFixedText; = ()LFixedText<*>;
      moved()LMoved; = ()LMoved<*>;
      pair()LPair; = ()LPair<*-LList<{I}>;>;
      anyPair()LPair; = ()LPair<*-LList<*>;>;
      parInt()LPar; = ()LPar<+{I}*>;
      twice()LTwice; = ()LTwice<+{I}>;
      below()LBelow; = ()LBelow<*+LCmp<{S}>;>;
      halves()LHalves; = ()LHalves<**>;
      twoArrays()LTwoArrays; = ()LTwoArrays<+{I}>;
      belowArrays()LBelowArrays; = ()LBelowArrays<**>;
      halvesArrays()LHalvesArrays; = ()LHalvesArrays<**>;
      mixedArrays()LMixedArrays; = ()LMixedArrays<+{I}>;
      above()LAbove; = ()LAbove<*+LCmp<{S}>;>;
      ownLeft()LLefts; = ()LLefts<+LX;>;
      resource()LBox; = ()LBox<+LR;>;
      ints()LBox; = ()LBox<+{I}>;
      strs()LBox; = ()LBox<+{S}>;
      flags()LBox; = ()LBox<+Ljava/lang/Boolean;>;
      shorts()LBox; = ()LBox<+Ljava/lang/Short;>;
      sup()LBox; = ()LBox<-{I}>;
      rows()LRows; = ()LRows<*>;
      supByte()LBox; = ()LBox<-Ljava/lang/Byte;>;
      supList()LBox; = ()LBox<-LList<{S}>;>;
      supGone()LBox; = ()LBox<-LGone;>;
      texts()LBox; = ()LBox<+Ljava/lang/CharSequence;>;
      sameTexts()LBox; = ()LBox<+Ljava/lang/Comparable<{S}>;>;
      rights()LBox; = ()LBox<+LRight;>;
      point()LPoint;
      pointAboveText()LPointBox; = ()LPointBox<-{S}>;
      rightText()LRightText; = ()LRightText<*>;
      wraps()LWraps; = ()LWraps<-{S}-{S}>;
      box()LBox; = ()LBox<{I}>;
      numBox()LNumBox; = ()LNumBox<-{I}>;
      whole()LWhole; = ()LWhole<-{I}>;
      wholeAboveNumber()LWhole; = ()LWhole<-Ljava/lang/Number;>;
      wholeAboveText()LWhole; = ()LWhole<-{S}>;
      small()LSmall; = ()LSmall<-Ljava/lang/Short;>;
      flag()LFlag; = ()LFlag<-Ljava/lang/Boolean;>;
      wholeBox()LWholeBox; = ()LWholeBox<-{I}>;
      holder()LHolder; = ()LHolder<-{I}>;
      sorted()LSorted; = ()LSorted<*>;
      sortedAboveText()LSorted; = ()LSorted<-{S}>;
      chars()LChars; = ()LChars<*>;
      sortedRight()LSortedRight; = ()LSortedRight<**>;
      own()LBox; = ()LBox<+LX;>;
      grid()LGrid; = ()LGrid<+{S}>;
      hidden()LBox; = ()LBox<+Lp/Hidden;>;
      lists()LBox; = ()LBox<+LList<{S}>;>;
      wilds()LBox; = ()LBox<+LList<+{I}>;>;
      num()LNum; = ()LNum<*>;
      numInt()LNum; = ()LNum<+{I}>;
      fixedNumber()LFixed; = ()LFixed<+Ljava/lang/Number;>;
      numSame()LNum; = ()LNum<+Ljava/lang/Number;>;
      numSup()LNum; = ()LNum<-{I}>;
      numAboveText()LNum; = ()LNum<-{S}>;
      numBoxAboveText()LNumBox; = ()LNumBox<-{S}>;
      numBoxAboveGone()LNumBox; = ()LNumBox<-LGone;>;
      wholeBoxAboveObject()LWholeBox; = ()LWholeBox<-{O}>;
      textBoxAboveInteger()LTextBox; = ()LTextBox<-{I}>;
      leftBoxAboveText()LLeftBox; = ()LLeftBox<-{S}>;
      ownBoxAboveText()LOwnBox; = ()LOwnBox<-{S}>;
      sidesAboveText()LSidesBox; = ()LSidesBox<-{S}>;
      thingAboveText()LThingBox; = ()LThingBox<-{S}>;
      bothAboveText()LBoth; = ()LBoth<-{S}>;
      bothAboveInteger()LBoth; = ()LBoth<-{I}>;
      bothAboveLeft()LBoth; = ()LBoth<-LLeft;>;
      rightAboveLeft()LLeftRights; = ()LLeftRights<-LLeft;>;
      left()LLeft;
      right()LRight;
      rightArray()[LRight;
      chained()LChained; = ()LChained<-{I}-LRuns;>;
      chainedAboveText()LChained; = ()LChained<-{S}-LRuns;>;
      bothBox()LThingBox; = ()LThingBox<*>;
      secrets()LSecrets; = ()LSecrets<*>;
      secret()Lp/Secret;
      secretBox()LBox; = ()LBox<Lp/Secret;>;
      secretThing()LSecretThing;
      secretThings()[LSecretThing;
      otherSecretThing()LOtherSecretThing;
      hiddenAboveText()LOfHidden; = ()LOfHidden<-{S}>;
      secretAboveText()LOfSecret; = ()LOfSecret<-{S}>;
      numTop()LNum; = ()LNum<-Ljava/lang/Number;>;
      numCmp()LNum; = ()LNum<+LCmp<{I}>;>;
      twoClasses()LTwoClasses; = ()LTwoClasses<*>;
      things()LLefts; = ()LLefts<+LThing;>;
      wrapped()LLefts; = ()LLefts<+{I}>;
      both()LBoth; = ()LBoth<*>;
      rec()LRec; = ()LRec<*>;
      recSelves()LRecSelves; = ()LRecSelves<+LOwnSelves;>;
      par()LPar; = ()LPar<**>;
      numPar()LNumPar; = ()LNumPar<*-{S}>;
      intPar()LIntPar; = ()LIntPar<*-{I}>;
      parSup()LPar; = ()LPar<*-{I}>;
      parObject()LPar; = ()LPar<{O}-{I}>;
      foo()LFoo; = ()LFoo<*>;
      lost()LLost; = ()LLost<*>;
      outer()LOuter; = ()LOuter<*>;
      two()LTwo; = ()LTwo<-{S}+{I}>;
      mixed()LMixed; = ()LMixed<+{S}>;
      mixedArraysAny()LMixedArrays; = ()LMixedArrays<*>;
      objects()LList; = ()LList<{O}>;
      lower()LList; = ()LList<-{I}>;
      numbers()LList; = ()LList<Ljava/lang/Number;>;
      integers()LList; = ()LList<{I}>;
      strings()LList; = ()LList<{S}>;
    class Take
      static secret(Lp/Secret;)V
      static secrets([Lp/Secret;)V
      static integer({I})V
      varargs static all([{O})V";

/// Whether a method with a parameter of some type accepts an argument.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Yes,
    /// The method with `Object` is selected.
    No,
    /// It is not known whether the argument converts, for this reason.
    Refused(&'static str),
    /// The type of the argument is not known, for this reason.
    Untyped(&'static str),
}

use Answer::{No, Refused, Untyped, Yes};

const LOWER_BOUND: &str = "a lower bound whose effect is not known";
const TYPE_ARGUMENT: &str = "a type argument whose effect is not known";
const CLASS_FILE: &str = "a missing or damaged class file";

/// Check for each row whether a method with a parameter of the type in the middle, which stands
/// beside one with `Object`, accepts the value of the expression.
fn check(rows: &[(&str, &str, Answer)]) {
    let mut classes = CLASSES.to_owned();
    for (position, (_, ty, _)) in rows.iter().enumerate() {
        classes += &format!(
            "\n static over{position}({})V = ({ty})V\n static over{position}({{O}})V",
            erased(ty)
        );
    }
    let (_root, library) = class_path(&classes);
    let mut wrong = Vec::new();
    for (position, (value, ty, expected)) in rows.iter().enumerate() {
        let source = in_method(&format!("Take.over{position}({value});"));
        let found = if matches!(expected, Refused(_) | Untyped(_)) {
            let (code, message) = refusal(&library, &source);
            assert_eq!(code, UnsupportedSemantic, "{value}: {message}");
            let mut reasons = [LOWER_BOUND, TYPE_ARGUMENT, CLASS_FILE].into_iter();
            let reason = reasons.find(|it| message.starts_with(it)).expect(&message);
            let place = &message[reason.len()..];
            if place == format!(" in a call of method `over{position}` is unsupported") {
                Refused(reason)
            } else {
                assert!(place.starts_with(" in the result of method"), "{message}");
                Untyped(reason)
            }
        } else {
            let references = references(&library, &source);
            if references
                .last()
                .unwrap()
                .ends_with("(Ljava/lang/Object;)V")
            {
                No
            } else {
                Yes
            }
        };
        if found != *expected {
            wrong.push((value, ty, found));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ X() {{ }} private int secret; private void hide() {{ }} \
         private void mix(int a) {{ }} void mix(long a) {{ }} void open() {{ }} int shown; \
         private class In {{ }} class Out {{ }} \
         void f(Use u, List raw, List[] raws, boolean c, boolean d, Integer integer) {{ {code} }} }}"
    )
}

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn accepted(library: &Library, codes: &[&str]) {
    for code in codes {
        references(library, &in_method(code));
    }
}

fn unsupported(library: &Library, message: &str, codes: &[&str]) {
    for code in codes {
        let found = refusal(library, &in_method(code));
        assert_eq!(found.0, UnsupportedSemantic, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
}

/// The types of the checked casts in the method `f` with `code`.
fn casts(library: &Library, code: &str) -> Vec<String> {
    references(library, &in_method(code))
        .into_iter()
        .filter_map(|it| it.strip_prefix("checkcast ").map(str::to_owned))
        .collect()
}

#[test]
fn a_value_has_the_bounds_of_its_type_variable() {
    check(&[
        ("u.any().get()", "{S}", No),
        ("u.ints().get()", "{I}", Yes),
        ("u.ints().v", "{I}", Yes),
        ("u.ints().get()", "{S}", No),
        ("u.ints().get()", "Ljava/lang/Comparable<{I}>;", Yes),
        ("u.ints().get()", "Ljava/lang/Comparable<{S}>;", No),
        ("u.lists().get()", "LColl<{S}>;", Yes),
        ("u.lists().get()", "LColl<{I}>;", No),
        // A lower bound does not tell what a value is.
        ("u.sup().get()", "{I}", No),
        ("u.num().get()", "Ljava/lang/Number;", Yes),
        ("u.numSup().get()", "Ljava/lang/Number;", Yes),
        ("u.numSup().get()", "{I}", No),
        // The bound of the wildcard is below, above, equal to, and beside the declared one.
        ("u.numInt().get()", "{I}", Yes),
        ("u.fixedNumber().get()", "{I}", Yes),
        ("u.numSame().get()", "Ljava/lang/Number;", Yes),
        ("u.numCmp().get()", "Ljava/lang/Number;", Yes),
        ("u.numCmp().v", "LCmp<{I}>;", Yes),
        ("u.numCmp().get()", "LCmp<{S}>;", No),
        // The type variable is below the class that is the other result.
        ("u.mixed().m()", "{S}", Yes),
        ("u.mixedArrays().a()", "[{I}", Yes),
        // The method whose result is a subtype of the other result, in both orders.
        ("u.below().m()", "LCmp<{S}>;", Yes),
        ("u.above().m()", "LCmp<{S}>;", Yes),
        // The raw type is a supertype of a bound with a wildcard, too. The type arguments of the
        // bound have to contain those of the parameter.
        ("u.above().m()", "LCmp<{I}>;", Yes),
        ("u.wilds().get()", "LList<{I}>;", Yes),
        ("u.wilds().get()", "LList<{S}>;", No),
        ("u.wilds().get()", "LList<*>;", Yes),
        // An array has no type arguments itself.
        ("u.all()", "[LList<{S}>;", Yes),
        ("u.all()", "[LList<{I}>;", Yes),
        ("u.all()", "[{S}", No),
        ("u.wilds().array()", "[LList<{I}>;", Yes),
        // Each subtype of the array of the raw type converts.
        ("u.listGrid()", "[[LList<{I}>;", Yes),
        ("u.all()", "[[LList<{I}>;", No),
        ("u.integerArray()", "[Ljava/lang/Comparable<{S}>;", Yes),
        ("u.numberArray()", "[Ljava/lang/Comparable<{S}>;", No),
        // An array of a class with type parameters of its own converts through the array of the raw
        // type, so the type arguments of the enclosing class do not matter. If the class has none
        // of its own, they have to fit, unless the array is raw.
        ("u.inners()", "[LOuter<Ljava/lang/Number;>.In<{S}>;", Yes),
        ("u.plains()", "[LOuter<Ljava/lang/Number;>.Plain;", No),
        ("u.belowPlains()", "[LOuter<Ljava/lang/Number;>.Plain;", No),
        ("u.rawPlains()", "[LOuter<{I}>.Plain;", Yes),
        // A chain has no two types with type arguments of which neither is a subtype of the other.
        ("u.midPlain()", "LOuter<{I}>.Plain;", No),
        ("u.midPlains()", "[LOuter<{I}>.Plain;", Yes),
        (
            "u.plainBox().get()",
            "LOuter<Ljava/lang/Number;>.Plain;",
            Yes,
        ),
        (
            "u.plainBoxOfLeft().get()",
            "LOuter<Ljava/lang/Number;>.Plain;",
            Yes,
        ),
        (
            "u.plainPair().get()",
            "LOuter<Ljava/lang/Number;>.Plain;",
            Yes,
        ),
        // For the value of a type variable, the chain can begin with the raw bound.
        ("u.midPlainBox().get()", "LOuter<{I}>.Plain;", Yes),
        ("u.midPlainBox().all()", "[LOuter<{I}>.Plain;", Yes),
        // A bound that gives the enclosing class other type arguments counts beside the raw one.
        (
            "u.gonePlainBox().get()",
            "LOuter<+LCmp<*>;>.Plain;",
            Refused(CLASS_FILE),
        ),
        ("u.wildPlainBox().get()", "LOuter<{I}>.Plain;", No),
        (
            "u.integerPlainPair().get()",
            "LOuter<Ljava/lang/Number;>.Plain;",
            No,
        ),
        (
            "u.integerPlainBox().get()",
            "LOuter<Ljava/lang/Number;>.Plain;",
            No,
        ),
        (
            "u.integerPlainBox().all()",
            "[LOuter<Ljava/lang/Number;>.Plain;",
            No,
        ),
        ("u.integerPlainBox().get()", "LOuter<{I}>.Plain;", Yes),
        ("u.things().get()", "LLeft;", Yes),
        ("u.things().get()", "LThing;", Yes),
        ("u.both().get()", "LRight;", Yes),
        ("u.both().get()", "LThing;", No),
        // Both bounds have the variable itself as the type argument of their common supertype.
        ("u.colls().get()", "LOtherColl<+LColl<*>;>;", Yes),
        ("u.rec().get()", "LCmp<+LCmp<*>;>;", Yes),
        ("u.rec().get()", "LCmp<{I}>;", No),
        // The bound is another variable.
        ("u.par().second()", "{S}", No),
        ("u.parInt().second()", "{I}", Yes),
        // A variable for a type argument of another call.
        ("u.ints().self().get()", "{I}", Yes),
        ("u.ints().list().get()", "{I}", Yes),
        ("u.ints().sup().get()", "{I}", No),
        ("u.two().flip().map()", "LMap<+{I}-{S}>;", Yes),
    ]);
}

#[test]
fn type_arguments_with_a_type_variable_are_compared_by_its_bounds() {
    check(&[
        ("u.num().list()", "LList<+Ljava/lang/Number;>;", Yes),
        ("u.num().list()", "LList<+{S}>;", No),
        ("u.num().list()", "LList<Ljava/lang/Number;>;", No),
        ("u.ints().list()", "LList<+Ljava/lang/Number;>;", Yes),
        ("u.ints().list()", "LList<*>;", Yes),
        ("u.ints().list()", "LList<{I}>;", No),
        ("u.ints().list()", "LList<-{I}>;", No),
        ("u.ints().list()", "LColl<+{I}>;", Yes),
        ("u.sup().list()", "LList<-{I}>;", Yes),
        ("u.sup().list()", "LList<-Ljava/lang/Number;>;", No),
        ("u.sup().list()", "LList<Ljava/lang/Number;>;", No),
        // A variable and its lower bound are different types.
        ("u.sup().list()", "LList<{I}>;", No),
        ("u.sup().list()", "LList<+Ljava/lang/Number;>;", No),
        ("u.numSup().list()", "LList<+Ljava/lang/Number;>;", Yes),
        ("u.numSup().list()", "LList<-{I}>;", Yes),
        ("u.rec().list()", "LList<+LCmp<*>;>;", Yes),
        ("u.rec().list()", "LList<+LCmp<{I}>;>;", No),
        // The variable is inside another type.
        ("u.ints().lists()", "LList<+LList<+{I}>;>;", Yes),
        ("u.ints().lists()", "LList<+LList<{I}>;>;", No),
        ("u.ints().wild()", "LList<+{I}>;", Yes),
        ("u.ints().wild()", "LList<+{S}>;", No),
        ("u.sup().arrays()", "LList<-[{I}>;", Yes),
        ("u.ints().arrays()", "LList<+[{I}>;", Yes),
        ("u.ints().arrays()", "LList<+[{S}>;", No),
        ("u.any().arrays()", "LList<+[{O}>;", Yes),
        ("u.lost().arrays()", "LList<+[{O}>;", Yes),
        ("u.sup().arrays()", "LList<-{I}>;", No),
        ("u.strs().orders()", "LList<-LCmp<{S}>;>;", Yes),
        ("u.sup().orders()", "LList<-LCmp<{S}>;>;", No),
        ("u.ints().map()", "LMap<+{I}+LList<+{I}>;>;", Yes),
        ("u.ints().map()", "LMap<+{I}+LList<+{S}>;>;", No),
        // A bound is another type parameter.
        ("u.par().seconds()", "LList<+{S}>;", No),
    ]);
}

#[test]
fn a_capture_counts_in_its_expression_after_its_selection() {
    let mut classes = CLASSES.to_owned();
    classes += "\n static low(LList;)V = (LList<-{I}>;)V\n static low({O})V\
        \n static two(LList;{O})V = (LList<-{I}>;{O})V\n static two({O}{O})V\
        \n static three({O}LList;)V = ({O}LList<-{I}>;)V\n static three({O}{O})V";
    let (_root, library) = class_path(&classes);
    let code = "Take.low(u.foo().par().firsts()); Take.low(u.foo().list()); \
                Take.low(u.foo().par().firsts() == null ? null : u.foo().list()); \
                Take.two(u.foo().par().firsts(), new Object() { void g() { u.foo(); } }); \
                Take.three(new Object() { void g() { u.foo().par().firsts(); } }, u.foo().list()); \
                u.foo().pick(5).firsts();";
    let found = references(&library, &in_method(code));
    let calls: Vec<_> = found.iter().filter(|it| it.contains("Take.low")).collect();
    assert!(calls[0].ends_with("(LList;)V"), "{calls:?}");
    assert!(calls[1].ends_with("(Ljava/lang/Object;)V"), "{calls:?}");
    // Another occurrence of an expression has another capture.
    assert!(calls[2].ends_with("(Ljava/lang/Object;)V"), "{calls:?}");
    // The statements of a class body are in the expression.
    let call_with_body = found.iter().find(|it| it.contains("Take.two")).unwrap();
    assert!(call_with_body.contains("(LList;"), "{call_with_body}");
    // Its captures are not, and later ones of the expression have the same numbers.
    let call_after_body = found.iter().find(|it| it.contains("Take.three")).unwrap();
    assert!(
        call_after_body.contains(";Ljava/lang/Object;)"),
        "{call_after_body}"
    );
    // The selection of `pick` comes before the capture of its result.
    let pick = found.iter().find(|it| it.contains("Foo.pick")).unwrap();
    assert!(pick.contains("([Ljava/lang/Object;)"), "{pick}");
}

#[test]
fn a_type_variable_brings_those_of_its_capture() {
    check(&[
        // `Integer` is below the second variable, and this one below the first one.
        ("u.parSup().firsts()", "LList<-{I}>;", Yes),
        ("u.foo().par().seconds()", "LList<-{I}>;", Yes),
        ("u.parObject().seconds()", "LList<-{I}>;", Yes),
        // The type names only the variable of another capture. That of a later selection in the
        // same expression gives it another subtype or supertype.
        ("u.foo().par().firsts()", "LList<-{I}>;", Yes),
        (
            "u.foo().four().firsts()",
            "LList<+Ljava/lang/Number;>;",
            Yes,
        ),
        ("u.foo().four().others()", "LList<{S}>;", Yes),
        ("u.foo().five().firsts()", "LList<+{S}>;", No),
        // The variable of a capture without a lower bound is between the two.
        ("u.foo().mid().par().first().owners()", "LList<-{I}>;", Yes),
        ("u.foo().mid().open().first().owners()", "LList<-{I}>;", No),
        // The last selection has the type of the first one again.
        (
            "u.foo().twin().par().first().twin().owners()",
            "LList<-{I}>;",
            Yes,
        ),
        // The lower bound for the enclosing class is a type variable.
        (
            "u.outer().in()",
            "LOuter<*>.In<+{S}>;",
            Refused(LOWER_BOUND),
        ),
        // The class file of the bound is missing.
        ("u.lost().list()", "LList<*>;", Yes),
        (
            "u.lost().list()",
            "LList<+Ljava/lang/Number;>;",
            Refused(CLASS_FILE),
        ),
    ]);
}

#[test]
fn each_selection_of_a_member_has_its_own_type_variables() {
    let (_root, library) = library();
    let list = "(LList;)V";
    let object = "(Ljava/lang/Object;)V";
    for (code, descriptor) in [
        // The methods that one selection finds have the same variable.
        ("u.any().two(raw);", list),
        // One type variable has the lower bound, and the parameter names the other one.
        ("u.pair().take(u.integers());", list),
        ("u.anyPair().take(u.integers());", list),
        ("u.ints().two(raw);", list),
        ("u.sup().two(raw);", list),
        ("u.box().eat(u.box().list());", list),
        ("u.any().eat(u.any().list());", object),
        ("u.ints().eat(u.ints().list());", object),
        ("u.sup().eat(u.sup().list());", object),
        ("u.sup().eat(u.lower());", object),
        ("u.ints().self().eat(u.ints().self().list());", object),
        ("u.ints().eat(u.ints().items);", object),
        // The bounds of the variable do not make it another type.
        ("u.numTop().eat(u.numTop().list());", object),
        // The argument has a variable of its own in the comparison, too.
        ("u.rows().take(u.rows());", object),
        // The body of the class is between the captures.
        (
            "u.ints().nest(new Object() { void g() { u.any(); } }, u.ints().list());",
            "(Ljava/lang/Object;Ljava/lang/Object;)V",
        ),
    ] {
        let references = references(&library, &in_method(code));
        let selected = references.last().unwrap();
        assert!(selected.ends_with(descriptor), "{code}: {selected}");
    }
    for code in [
        "u.ints().same(u.ints().list());",
        "u.ints().from(u.ints().list());",
        "u.ints().self().same(u.ints().list());",
        "u.sup().same(u.sup().list());",
        "u.sup().from(u.numbers());",
        "u.ints().same(u.strs().list());",
        "u.ints().into(u.strings());",
        "u.ints().same(u.integers());",
        // The type variables of one capture are different, too.
        "u.two().one(raw);",
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, SemanticError, "{code}: {}", found.1);
    }
    accepted(
        &library,
        &[
            "u.sup().from(u.integers());",
            "u.sup().into(u.objects());",
            // `Integer` is between the two type variables.
            "u.sup().from(u.ints().list());",
            "u.ints().into(u.integers());",
            "u.ints().into(u.numbers());",
        ],
    );
    // The captured types double with each call.
    let calls = ".grow()".repeat(40);
    accepted(&library, &[&format!("u.two(){calls}.flip();")]);
}

#[test]
fn a_value_without_one_type_is_refused() {
    let (_root, library) = library();
    unsupported(
        &library,
        "a type without support in the result of method",
        &[
            // The declaration has two classes as bounds, one of them as an interface.
            "u.twoClasses().get();",
            // One of several bounds is a wrapper class.
            "u.wrapped().get();",
            // A bound that is left out has the raw `List` as a supertype, and so more types.
            "u.recSelves().get();",
        ],
    );
    // The class files are of different versions.
    unsupported(
        &library,
        "a mismatch in the class files in the result of method",
        // The same type variable is the type of a member that fits.
        &["u.moved().get();", "u.num().get(); u.num().text();"],
    );
    // The bound of the type variable is an array of another one.
    unsupported(
        &library,
        "a type argument whose effect is not known in the result of method",
        &["u.foo().array().get();"],
    );
    unsupported(
        &library,
        "a value of the inaccessible type `p.Hidden` is unsupported",
        &["Object o = u.hidden().get();"],
    );
    // The cast to `Left` relies on the interface, which the first operand can lack.
    unsupported(
        &library,
        "a cast to the inaccessible type `p.Secret",
        &[
            "Left l = (Left) (c ? (d ? u.secrets().get() : null) : u.secret());",
            "Kept k = null; k.secret = u.secrets().get();",
            "Take.secret(u.secrets().get());",
            "Take.secrets(u.secrets().array());",
        ],
    );
    // The parameter has the type `Object` in the class file.
    accepted(&library, &["u.secretBox().put(u.secrets().get());"]);
    // Neither result is a subtype of the other one: two type variables, or one and a class.
    for (call, name) in [
        ("u.mixedArraysAny().a()", "a"),
        ("u.halves().m()", "m"),
        ("u.halvesArrays().a()", "a"),
    ] {
        let (code, message) = refusal(&library, &in_method(&format!("Object o = {call};")));
        assert_eq!(code, SemanticError, "{call}: {message}");
        assert_eq!(
            message,
            format!("reference to method `{name}` is ambiguous")
        );
    }
    unsupported(
        &library,
        "the result of an unchecked call of method `get` is unsupported",
        &["u.ints().get(raw);"],
    );
    unsupported(
        &library,
        "the result of an unchecked call of method `array` is unsupported",
        &["u.ints().array(raw);"],
    );
    // The argument can be raw.
    unsupported(
        &library,
        "the result of an unchecked call of method `pick` is unsupported",
        &["u.ints().pick((c ? raws : u.all())[0]);"],
    );
    accepted(&library, &["int i = u.ints().get(u.strings());"]);
}

#[test]
fn a_value_is_cast_to_its_type() {
    let (_root, library) = library();
    let integer = "java/lang/Integer";
    let integers = "[Ljava/lang/Integer;";
    let number = "java/lang/Number";
    let objects = "[Ljava/lang/Object;";
    for (code, expected) in [
        ("u.ints().get();", &[][..]),
        ("Object o = u.ints().get();", &[]),
        ("Object o = u.any().get();", &[]),
        ("int i = u.ints().get();", &[integer]),
        ("long i = u.ints().v;", &[integer]),
        ("Take.integer(u.ints().get());", &[integer]),
        ("Take.integer(c ? u.ints().get() : null);", &[integer]),
        ("int i = u.num().get().intValue();", &[]),
        ("int i = u.numInt().get().intValue();", &[integer]),
        ("int i = u.numCmp().get().intValue();", &[]),
        ("int i = u.things().get().left();", &["Thing"]),
        ("int i = u.things().get().own();", &["Thing"]),
        ("boolean b = u.flags().get();", &["java/lang/Boolean"]),
        // The field has the type `Object` in its class file.
        ("int i = u.wholeBox().v++;", &[integer]),
        ("u.wholeBox().v += 1;", &[integer]),
        ("u.numBox().v = u.box().v;", &[]),
        // The lower bound is that of another type variable, whose bound is the one of the field.
        ("u.numPar().v = \"a\";", &[number]),
        ("u.numBox().v = c ? u.box().v : null;", &[number]),
        ("String s = \"a\" + u.strs().get();", &["java/lang/String"]),
        (
            "String s = \"a\"; s += u.strs().get();",
            &["java/lang/String"],
        ),
        // Each operand of a reference conditional converts to the target.
        ("Object o = c ? u.ints().get() : 2.5;", &[]),
        ("Object o = (c ? u.ints().get() : 2.5);", &[]),
        ("Object o = c ? (u.numInt().get()) : 'a';", &[]),
        // A wildcard in the type does not keep the value from being unboxed.
        ("int i = (int) u.comparable();", &[integer]),
        // Uses of an array that need no class.
        ("u.ints().array();", &[]),
        ("Object o = u.ints().array();", &[]),
        ("Object[] o = u.ints().array();", &[]),
        ("boolean b = u.ints().array() == null;", &[]),
        ("boolean b = u.ints().array() instanceof Integer[];", &[]),
        ("String s = \"a\" + u.ints().array();", &[]),
        ("Take.all(u.ints().array());", &[]),
        // Uses that need its class.
        ("Integer[] n = u.ints().array();", &[integers]),
        ("Number[] n = u.ints().array();", &["[Ljava/lang/Number;"]),
        ("Integer[] n = u.ints().arr;", &[integers]),
        ("int i = u.ints().array().length;", &[integers]),
        ("int i = u.ints().array()[0];", &[integers]),
        ("Object o = u.ints().array()[0];", &[integers]),
        // The method in the class file returns an `Object`, which has a cast only for a use of
        // the array.
        ("Object o = u.ints().array().clone();", &[integers]),
        (
            "Integer[] n = u.ints().array().clone();",
            &[integers, integers],
        ),
        ("int i = u.ints().array().hashCode();", &[integers]),
        ("for (Object o : u.ints().array()) { }", &[integers]),
        ("synchronized (u.ints().array()) { }", &[integers]),
        // The class of several interfaces is `Object`.
        ("int i = u.both().array().length;", &[]),
        // The array has the first bound in its class file, but its clone has not.
        ("for (Left l : u.both().array()) { }", &[]),
        ("for (Right r : u.both().array()) { }", &["Right"]),
        (
            "for (Right r : u.bothBox().array()) { }",
            &["[LThing;", "Right"],
        ),
        ("for (Left l : u.both().array().clone()) { }", &["[LLeft;"]),
        ("Left[] l = u.both().array().clone();", &["[LLeft;"]),
        (
            "Left[] l = (Left[]) u.bothAboveText().array().clone();",
            &["[LLeft;", "[LLeft;"],
        ),
        ("for (Right[] r : u.both().grid()) { }", &["[LRight;"]),
        ("for (Left l : (c ? u.both().array() : null)) { }", &[]),
        // The lower bound is not within the upper one.
        ("u.numAboveText().v = \"a\";", &[number]),
        ("u.numAboveText().v = null;", &[]),
        ("u.numAboveText().v = c ? \"a\" : null;", &[number]),
        ("u.numAboveText().set(\"a\");", &[number]),
        ("u.numAboveText().set(null);", &[]),
        ("u.numAboveText().set(c ? \"a\" : null);", &[number]),
        // The value has the type `Object` in its class file.
        ("u.numAboveText().set(u.strs().v);", &[number]),
        ("u.numSup().set(5);", &[]),
        // The declaration has the type `Object`.
        ("u.numBoxAboveText().v = \"a\";", &[]),
        // The class of the intersection is `Object`, and a use can need another part of it.
        ("Left l = u.both().get();", &[]),
        ("Right r = u.both().get();", &["Right"]),
        ("Object o = (Right) u.both().get();", &["Right"]),
        ("Right r = (Right) (c ? u.both().get() : null);", &["Right"]),
        // A conditional expression in another one, which has the type `Right`.
        (
            "Right r = (Right) (c ? (c ? u.both().get() : null) : u.right());",
            &["Right"],
        ),
        (
            "int i = (c ? (d ? u.both().get() : null) : u.right()).right();",
            &["Right"],
        ),
        (
            "Right r = (c ? u.both().array().clone() : u.rightArray())[0];",
            &["[Ljava/lang/Object;", "Right"],
        ),
        ("Left l = (Left) (c ? u.secrets().get() : null);", &["Left"]),
        // Each operand has the inaccessible interface.
        (
            "boolean b = (c ? (d ? u.secretThing() : u.otherSecretThing()) : u.secret()) == null;",
            &[],
        ),
        // The element has the type `Left & Right`.
        (
            "Right r = (c ? u.both().array() : u.secretThings())[0] = u.both().get();",
            &["Right"],
        ),
        // The lower bound permits an object that is no `Right`, which the comparison takes.
        (
            "boolean b = (c ? (d ? u.bothAboveInteger().get() : null) : u.right()) == null;",
            &[],
        ),
        (
            "String s = \"a\" + (c ? (d ? u.bothAboveInteger().get() : null) : u.right());",
            &[],
        ),
        (
            "String s = \"a\"; s += (c ? u.numBoxAboveText().get() : null);",
            &[],
        ),
        ("String s = \"a\" + u.textBoxAboveInteger().get();", &[]),
        (
            "String s = \"a\"; s += (c ? (d ? (u.textBoxAboveInteger().v) : null) : \"b\");",
            &[],
        ),
        (
            "String s = \"a\" + (String) u.textBoxAboveInteger().get();",
            &[],
        ),
        // Each array of references has a length and elements, whose uses need a class or not.
        ("int i = u.numBoxAboveText().arr.length;", &[]),
        ("int i = (c ? u.numBoxAboveText().arr : null).length;", &[]),
        ("int i = u.numBoxAboveGone().arr.length;", &[]),
        (
            "String s = \"a\" + u.textBoxAboveInteger().array()[0];",
            &[],
        ),
        ("Number n = u.numBoxAboveText().arr[0];", &[number]),
        (
            "Number n = (c ? u.numBoxAboveText().arr : null)[0];",
            &[number],
        ),
        ("u.numBoxAboveText().arr[0] = \"a\";", &[]),
        ("u.numBoxAboveText().arr[0] += \"a\";", &[]),
        ("u.textBoxAboveInteger().arr[0] += \"a\";", &[]),
        ("u.wholeBoxAboveObject().arr[0]++;", &[integer]),
        ("u.wholeBoxAboveObject().arr[0] += 1;", &[integer]),
        ("for (Object o : u.numBoxAboveText().arr) { }", &[]),
        ("for (Number n : u.numBoxAboveText().arr) { }", &[number]),
        ("for (int i : u.wholeBoxAboveObject().arr) { }", &[integer]),
        // The lower bound is within the bound.
        ("int i = u.numBox().arr.length;", &["[Ljava/lang/Number;"]),
        ("for (int i : u.wholeBox().arr) { }", &[integers]),
        // The call names the class of the array.
        (
            "int i = u.numBoxAboveText().arr.clone().length;",
            &["[Ljava/lang/Number;", objects],
        ),
        (
            "Number n = u.numBoxAboveText().arr.clone()[0];",
            &["[Ljava/lang/Number;", objects, "java/lang/Number"],
        ),
        // `Object` declares the method, so the call needs no `Number`.
        ("int i = u.numBoxAboveText().get().hashCode();", &[]),
        (
            "int i = (c ? (d ? (u.numBoxAboveText().v) : null) : null).hashCode();",
            &[],
        ),
        ("int i = u.numBoxAboveText().array().hashCode();", &[]),
        // The lower bound is within the bound.
        ("int i = u.numBox().get().hashCode();", &[number]),
        // The class of the bound overrides the method.
        (
            "String s = u.textBoxAboveInteger().get().toString();",
            &["java/lang/String"],
        ),
        // An interface declares the method itself.
        ("int i = u.leftBoxAboveText().get().hashCode();", &["Left"]),
        // With several bounds, the call names `Object`.
        ("int i = u.sidesAboveText().get().hashCode();", &[]),
        ("int i = u.thingAboveText().get().hashCode();", &[]),
        // The virtual machine requires an `X` for a `protected` method.
        (
            "try { u.ownBoxAboveText().get().finalize(); } catch (Throwable e) { }",
            &["X"],
        ),
        // The object before a `static` member is discarded.
        ("int i = u.pointAboveText().get().origin();", &[]),
        ("int i = (c ? (u.pointAboveText().v) : null).zero;", &[]),
        ("u.pointAboveText().get().zero = 1;", &[]),
        ("int i = u.pointAboveText().get().x;", &["Point"]),
        ("int i = u.both().get().left();", &[]),
        ("int i = u.both().get().right();", &["Right"]),
        ("int i = (u.bothBox().get()).right();", &["Thing", "Right"]),
        ("Right r = u.bothAboveText().v = null;", &["Right"]),
        // The type of the conditional expression has the class `Object`, but the field is a `Left`.
        (
            "u.bothAboveLeft().v = c ? u.secrets().get() : null;",
            &["Left"],
        ),
        ("Right r = u.both().array()[0];", &["Right"]),
        ("Left l = u.both().array()[0];", &[]),
        ("Object o = (Right) u.both().array()[0];", &["Right"]),
        ("int i = u.both().array()[0].right();", &["Right"]),
        ("Right r = c ? u.both().array()[0] : null;", &["Right"]),
        // The declaration of the parameter has another bound than the first one.
        ("u.rightAboveLeft().right(u.both().get());", &["Right"]),
        // The declaration has an interface that is not the first bound.
        ("u.rightAboveLeft().right(u.left());", &["Right"]),
        ("u.rightAboveLeft().right(c ? u.left() : null);", &["Right"]),
        // The first of several interfaces.
        ("u.bothAboveText().set(\"a\");", &["Left"]),
        ("u.bothAboveInteger().set(5);", &["Left"]),
        // The value is cast before it is unboxed. Paths lead to `Short` and `Integer`. That of the
        // parameter type comes first, and else the narrower one.
        ("u.wraps().same(\"a\");", &[integer]),
        ("u.wraps().wider(\"a\");", &["java/lang/Short"]),
        // No cast to the bound of the value comes first, because the object need not fit it.
        ("u.wraps().same(u.strs().v);", &[integer]),
        ("int i = (int) u.numBoxAboveText().v;", &[integer]),
        // The value is unboxed for a field with a primitive type.
        ("u.point().x = u.ints().v;", &[integer]),
        ("u.point().y = u.box().get();", &[integer]),
        // The erased type of the value is `String`, which its other bound does not change.
        (
            "Object o = \"a\" + u.rightText().get();",
            &["java/lang/String"],
        ),
        (
            "String s = \"a\"; s += u.rightText().v;",
            &["java/lang/String"],
        ),
        // The result of a concatenation is stored like another value.
        ("u.numAboveText().v += \"a\";", &[number]),
        ("Number n = u.numAboveText().v += \"a\";", &[number]),
        ("u.numBoxAboveText().v += \"a\";", &[]),
        // The lower bound of the other type variable leads to that of the field.
        ("u.chainedAboveText().v += \"a\";", &[integer]),
        ("u.numAboveText().array()[0] += \"a\";", &[]),
        (
            "Number n = u.numAboveText().array()[0] += \"a\";",
            &[number],
        ),
        // The virtual machine checks what is stored in an array.
        ("u.numAboveText().array()[0] = \"a\";", &[]),
        ("u.numAboveText().array()[0] = u.strs().v;", &[]),
        ("Number n = u.numAboveText().array()[0] = \"a\";", &[number]),
    ] {
        assert_eq!(casts(&library, code), expected, "{code}");
    }
}

#[test]
fn an_accessor_of_a_protected_method_takes_the_class_of_the_code() {
    let (_root, library) = library();
    let code = "new Object() { void g() throws Throwable { u.ownBoxAboveText().v.finalize(); } };";
    accepted(&library, &[code]);
}

#[test]
fn an_operand_becomes_a_text_before_the_next_one_is_evaluated() {
    let (_root, library) = library();
    let code = "String s = \"a\" + u.textBoxAboveInteger().get() + u.point();";
    let found = references(&library, &in_method(code));
    let place = |name| found.iter().position(|it| it.contains(name)).unwrap();
    assert!(place("String.valueOf") < place("Use.point"), "{found:?}");
}

#[test]
fn a_field_of_the_source_is_used_like_one_of_a_class_file() {
    let (_root, library) = library();
    let own = "class Own { Object object; Number number; Integer integer; String text; \
               Left left; Right right; Left[] lefts; Integer[] integers; long size; }";
    for (code, expected) in [
        ("o.object = u.ints().get();", &[][..]),
        ("o.number = u.ints().v;", &["Number"]),
        ("o.integer = u.ints().get();", &["Integer"]),
        ("o.integer = c ? u.ints().get() : null;", &["Integer"]),
        ("Object x = o.number = u.ints().get();", &["Number"]),
        ("o.object = o.integer = u.ints().get();", &["Integer"]),
        ("o.size = u.ints().v;", &["Integer"]),
        ("o.text += u.ints().v;", &[]),
        ("o.text = u.strs().get(); o.text.length();", &["String"]),
        ("o.left = u.both().get();", &[]),
        ("o.right = u.both().get();", &["Right"]),
        ("o.right = c ? u.both().get() : null;", &["Right"]),
        ("o.lefts = u.both().array();", &[]),
        ("o.lefts[0] = u.both().get();", &[]),
        ("o.integers = u.ints().array();", &["[Integer"]),
        ("int x = o.integers[0] + o.integers.length;", &[]),
    ] {
        let use_of = |class: &str| {
            let program = in_method(&format!("{class} o = null; {code}"));
            references(&library, &format!("{program} {own}"))
        };
        let of_source = use_of("Own");
        let of_file = use_of("Kept");
        let renamed: Vec<_> = of_file.iter().map(|it| it.replace("Kept", "Own")).collect();
        assert_eq!(of_source, renamed, "{code}");
        let casts = of_source
            .iter()
            .filter_map(|it| it.strip_prefix("checkcast "));
        let casts = casts.map(|it| {
            it.replace("java/lang/", "")
                .replace("[L", "[")
                .replace(';', "")
        });
        assert_eq!(casts.collect::<Vec<_>>(), expected, "{code}");
    }
}

#[test]
fn a_type_variable_is_not_its_bound() {
    let (_root, library) = library();
    accepted(
        &library,
        &[
            // Contexts that unbox the value.
            "int i = u.numInt().v;",
            "boolean b = u.ints().get() == 1;",
            "int i = -u.ints().get() + u.ints().get() * 2;",
            "if (c && !u.flags().get()) { }",
            "int i = 1 << u.ints().get();",
            "int i = (new int[3])[u.ints().get()];",
            "assert u.flags().get();",
            "while (u.flags().get()) { }",
            "int i = new int[2][u.ints().get()].length;",
            "long l = (long) u.ints().get();",
            // The operands have one class without a target, too.
            "Object o = (c ? u.strs().get() : \"a\").length();",
            "String s = u.strs().get() + \"a\";",
            "Object o = (c ? u.strs().get() : \"a\") + 1;",
            "Object o = (c ? \"a\" : u.strs().get()) + 1;",
            "Object o = c ? u.sup().get() : u.sup().get();",
        ],
    );
    unsupported(
        &library,
        "a conditional expression with a value whose type is a type variable is unsupported",
        &[
            "Object o = (c ? u.ints().get() : 1) + 1;",
            "Object o = (c ? u.fixed().get() : 1).toString();",
            "boolean b = (c ? u.numInt().get() : u.numInt().get()) == 1;",
            "Object o = (c ? 1 : (u.numInt().v)).toString();",
            "Object o = (c ? u.ints().get() : integer).toString();",
            "int i = (int) (c ? u.ints().get() : 'c');",
            "Object o = (c ? u.whole().v++ : 1).toString();",
            "Object o = (c ? (u.whole().v += 1) : 1).toString();",
        ],
    );
    unsupported(
        &library,
        "an addition of a value whose type is a type variable is unsupported",
        &[
            "Object o = u.strs().get() + 1;",
            "Object o = 1 + u.strs().get();",
            "Object o = u.fixedText().get() + 1;",
            "Object o = (c ? null : u.strs().get()) + 1;",
            "Object o = u.strs().get(); o += u.strs().get();",
            "Object o = (u.strs().v = null) + 1;",
            "Object o = (u.strs().v += \"a\") + 1;",
            "u.strs().v += 1;",
            "u.any().v += u.strs().v;",
        ],
    );
    unsupported(
        &library,
        "a switch over a value whose type is a type variable is unsupported",
        &[
            "switch (u.strs().get()) { default: }",
            "switch (u.numInt().v) { default: }",
            "switch (u.fixed().get()) { default: }",
            // Both inherited methods have the type variable as their result.
            "switch (u.twice().m()) { default: }",
            "switch ((c ? u.ints().get() : null)) { default: }",
        ],
    );
}

#[test]
fn a_type_variable_has_the_name_of_its_bounds() {
    let (_root, library) = library();
    for (code, name) in [
        ("Integer i = u.both().get();", "`Left & Right`"),
        ("String s = c ? u.numInt().get() : null;", "`Integer`"),
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, SemanticError, "{code}: {}", found.1);
        assert!(found.1.contains(name), "{code}: {}", found.1);
    }
}

#[test]
fn a_field_takes_the_values_within_the_lower_bound() {
    let (_root, library) = library();
    accepted(
        &library,
        &[
            "u.sup().v = integer;",
            "u.supList().v = u.strings();",
            "u.holder().box.v = 1;",
            // The field has the type `Number` in its class file.
            "u.numSup().v = c ? (d ? 1 : null) : null;",
        ],
    );
    for code in [
        "u.ints().v = 1;",
        "u.numAboveText().v = 1;",
        "u.sup().v = u.sup().v;",
        // A constant is narrowed only for a primitive type or a wrapper class.
        "u.supByte().v = 1;",
        // No unchecked conversion ends at a type variable.
        "u.supList().v = raw;",
        "u.sup().v = c ? integer : \"a\";",
        // It is open whether the first operand is raw, but the second one does not fit.
        "u.supList().v = c ? (d ? raws : u.all())[0] : integer;",
    ] {
        let (code_found, message) = refusal(&library, &in_method(code));
        assert_eq!(code_found, SemanticError, "{code}: {message}");
        assert!(
            message.contains("whose type is a type variable"),
            "{message}"
        );
    }
    let (code, message) = refusal(&library, &in_method("u.any().last = integer;"));
    assert_eq!(code, SemanticError, "{message}");
    assert!(message.contains("final variable `last`"), "{message}");
    unsupported(
        &library,
        "a value of the inaccessible type `p.Hidden` is unsupported",
        &["u.hidden().v = null;"],
    );
    unsupported(
        &library,
        "a cast to the inaccessible type `p.Hidden` is unsupported",
        &[
            "u.hiddenAboveText().v = \"a\";",
            "u.hiddenAboveText().v += \"a\";",
            "u.hiddenAboveText().set(\"a\");",
        ],
    );
    // The value of the assignment has the inaccessible type.
    unsupported(
        &library,
        "a value of the inaccessible type `p.Hidden` is unsupported",
        &["u.hiddenAboveText().array()[0] = \"a\";"],
    );
    // The conditional expression gives an `Object[]`, so that its element would be cast.
    unsupported(
        &library,
        "a value of the inaccessible type `p.Secret` is unsupported",
        &["Object o = (c ? u.secretAboveText().arr : null)[0];"],
    );
    accepted(&library, &["Object o = u.secretAboveText().arr[0];"]);
    unsupported(
        &library,
        "an assignment to field `v` is unsupported",
        &[
            // The value can have a raw type.
            "u.supList().v = (d ? raws : u.all())[0];",
            // The lower bound of the type variable that is the lower bound has no class file.
            "u.supGone().sup().v = integer;",
        ],
    );
    accepted(
        &library,
        &[
            "u.ints().sup().v = null;",
            "u.supGone().sup().v = null;",
            // The lower bound is another type variable, which has one itself.
            "u.sup().sup().sup().v = integer;",
            "Object o = u.ints().sup().v;",
            "Object o = u.supGone().v;",
            "u.supGone().v += \"a\";",
            // Only the bounds of the other type variable permit it.
            "u.chained().v = 1;",
            "u.chained().v++;",
            "u.chained().v += 1;",
        ],
    );
    check(&[
        ("u.sup().v = 1", "{I}", No),
        // Accepted, with the type of the field.
        ("u.sup().sup().v = 1", "{I}", No),
        ("u.ints().v = null", "{I}", Yes),
    ]);
}

#[test]
fn a_concatenation_is_cast_to_the_type_variable_of_the_field() {
    let (_root, library) = library();
    accepted(
        &library,
        &[
            "u.any().v += \"a\";",
            "u.sup().v += \"a\";",
            "u.sameTexts().v += \"a\";",
            "u.chars().v += \"a\";",
            // The bound `Comparable<T>` is compared without its type argument.
            "u.sorted().v += \"a\";",
        ],
    );
    for code in [
        "u.rights().v += \"a\";",
        "u.sortedRight().v += \"a\";",
        // The lower bound is no supertype of `String`.
        "u.numSup().v += \"a\";",
    ] {
        let (code_found, message) = refusal(&library, &in_method(code));
        assert_eq!(code_found, SemanticError, "{code}: {message}");
        assert!(message.contains("incompatible types"), "{message}");
    }
    check(&[
        ("u.texts().v += \"a\"", "Ljava/lang/CharSequence;", Yes),
        ("u.texts().v += \"a\"", "{S}", No),
        ("u.strs().v += \"a\"", "{S}", Yes),
    ]);
}

#[test]
fn an_update_stores_only_values_within_the_lower_bound() {
    let (_root, library) = library();
    accepted(
        &library,
        &[
            "u.whole().v++;",
            "u.intPar().v++;",
            "int i = --u.whole().v;",
            "u.whole().v <<= 1L;",
            "u.wholeAboveNumber().v++;",
            "u.wholeAboveNumber().v += 1;",
            "u.small().v++;",
            "u.flag().v &= c;",
        ],
    );
    for (code, message) in [
        ("u.ints().v++;", "whose type is a type variable"),
        ("u.ints().v += 1;", "whose type is a type variable"),
        ("u.wholeAboveText().v++;", "whose type is a type variable"),
        (
            "u.wholeAboveText().v += 1;",
            "whose type is a type variable",
        ),
        // The result is not narrowed before it is boxed.
        ("u.small().v += 1;", "incompatible types"),
        ("u.whole().v += 1L;", "incompatible types"),
        ("u.flag().v++;", "increment/decrement operator"),
        // The bound is `Object`.
        ("u.sup().v += 1;", "invalid compound assignment operands"),
        ("u.sup().v++;", "increment/decrement operator"),
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, SemanticError, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
}

#[test]
fn an_array_has_the_type_variable_as_the_type_of_its_elements() {
    let (_root, library) = library();
    accepted(
        &library,
        &[
            "Number n = u.ints().arrays().get()[0];",
            "int n = u.grid().get()[0].length();",
            "u.both().array()[0].left();",
            "Integer[] a = u.twoArrays().a();",
            "Number[] a = u.belowArrays().a();",
            "Integer[] a = (Integer[]) u.any().array();",
            "Object o = (c ? u.ints().array() : null)[0];",
            "Integer[] a = (c ? u.ints().array() : u.ints().array());",
            "Object o = u.supGone().array()[0];",
            // Assignments.
            "u.sup().array()[0] = integer;",
            "u.sup().array()[0] = 5;",
            "u.ints().array()[0] = null;",
            "u.ints().array().clone()[0] = null;",
            "u.sup().arr = new Integer[1];",
            "u.ints().arr = c ? null : null;",
            "u.whole().array()[0] += 1;",
            "u.whole().array()[0]++;",
            "u.texts().array()[0] += \"a\";",
            "u.supGone().array()[0] += \"a\";",
        ],
    );
    let element = "to an array element whose type is a type variable of a wildcard";
    let array = "to a field whose type is an array of a type variable of a wildcard";
    for (code, message) in [
        ("u.ints().array()[0] = integer;", element),
        ("u.ints().array()[0] = u.ints().array()[0];", element),
        ("u.ints().array().clone()[0] = integer;", element),
        ("(c ? u.ints().array() : null)[0] = integer;", element),
        ("u.sup().array()[0] = u.num().get();", element),
        // A constant is not narrowed.
        ("u.supByte().array()[0] = 1;", element),
        // It is open whether the first operand is raw, but the second one does not fit.
        (
            "u.supList().array()[0] = c ? (d ? raws : u.all())[0] : integer;",
            element,
        ),
        ("u.ints().array()[0] += 1;", element),
        ("u.ints().array()[0]++;", element),
        ("u.ints().array()[0] += \"a\";", "incompatible types"),
        (
            "u.grid().array()[0] = new String[1];",
            "to an array element whose type is an array of a type variable of a wildcard",
        ),
        ("u.ints().arr = new Integer[1];", array),
        ("u.ints().arr = u.ints().arr;", array),
        ("u.ints().arr += \"a\";", "incompatible types"),
        ("Object o = u.ints().array() + 1;", "arithmetic operator"),
        ("Integer[] a = u.both().array();", "`(Left & Right)[]`"),
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, SemanticError, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
    unsupported(
        &library,
        "an assignment to an array element whose type is a type variable is unsupported",
        &["u.supList().array()[0] = (d ? raws : u.all())[0];"],
    );
    unsupported(
        &library,
        "a switch over this type is unsupported",
        &["switch (u.ints().array()) { default: }"],
    );
    unsupported(
        &library,
        "an addition of a value whose type is a type variable is unsupported",
        &[
            "u.strs().array()[0] += 1;",
            "Object o = u.strs().array()[0] + 1;",
        ],
    );
}

#[test]
fn a_lower_bound_is_read_before_the_assigned_value() {
    let (_root, library) = library();
    for code in [
        "u.supGone().v = null;",
        "u.supGone().v = unknown;",
        "u.supGone().array()[0] = null;",
        "u.supGone().array()[0] = unknown;",
    ] {
        let (_, reason) = library_failure(&library, &in_method(code));
        assert_eq!(reason, "Gone: the class is missing", "{code}");
    }
    let (code, message) = refusal(&library, &in_method("u.supGone().array()[unknown] = 1;"));
    assert_eq!(code, SemanticError, "{message}");
    assert!(message.contains("`unknown`"), "{message}");
}

#[test]
fn the_targets_of_a_nested_conditional_are_not_its_type() {
    let (_root, library) = library();
    // The inner conditional is no numeric operand, so its value is not promoted.
    for code in [
        "Object o = c ? (d ? u.ints().get() : integer) : 2.5;",
        "Object o = c ? (d ? u.ints().get() : 1) : 2.5;",
        "Object o = c ? u.ints().array()[0] : 2.5;",
    ] {
        let found = references(&library, &in_method(code));
        assert!(
            !found.iter().any(|it| it.contains("Value:")),
            "{code}: {found:?}"
        );
    }
    accepted(
        &library,
        &["short s = c ? (d ? u.shorts().get() : 1) : 'a';"],
    );
}

#[test]
fn private_members_of_a_bound_are_not_selected() {
    let (_root, library) = library();
    unsupported(
        &library,
        "of the bound of a type variable is unsupported",
        &[
            "u.own().get().hide();",
            "u.own().v.hide();",
            "(c ? u.own().get() : null).hide();",
            "u.own().get().mix(1);",
            "int i = u.own().get().secret;",
            "u.own().get().secret = 1;",
            "u.own().get().secret++;",
            "u.own().get().new In();",
        ],
    );
    accepted(
        &library,
        &[
            "u.own().get().open();",
            "u.own().get().new Out();",
            "u.own().get().shown = u.own().get().shown;",
            "X x = u.own().get(); x.hide();",
            "u.ownLeft().get().mix(1);",
        ],
    );
    // An intersection type has no private members.
    for code in [
        "u.ownLeft().get().hide();",
        "int i = u.ownLeft().get().secret;",
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, SemanticError, "{code}: {}", found.1);
    }
    let resource = |close: &str| {
        format!(
            "class R implements AutoCloseable {{ public void close() {{ }} {close} }} \
             class X {{ void f(Use u) {{ try (u.resource().last) {{ }} }} }}"
        )
    };
    accept(&library, &resource("void close(int a) { }"));
    let (code, message) = refusal(&library, &resource("private void close(int a) { }"));
    assert_eq!(code, UnsupportedSemantic, "{message}");
    assert!(message.contains("private member `close`"), "{message}");
}

#[test]
fn two_values_of_a_conditional_have_different_type_variables() {
    check(&[
        (
            "(c ? u.ints().list() : u.ints().list()).get()",
            "{I}",
            Untyped(TYPE_ARGUMENT),
        ),
        ("(c ? u.ints().list() : null).get()", "{I}", Yes),
        ("u.itself().get()", "LLeft;", Yes),
        (
            "(c ? u.sup() : u.sup()).list()",
            "LList<-{I}>;",
            Refused(TYPE_ARGUMENT),
        ),
        ("(c ? u.ints() : u.ints()).list()", "LList<+{I}>;", Yes),
        ("(c ? u.integers() : u.integers()).get()", "{I}", Yes),
        ("(c ? u.strs().get() : u.strs().get())", "{S}", Yes),
        // Each operand converts to the type of the parameter.
        ("c ? u.sup().list() : u.sup().list()", "LList<-{I}>;", Yes),
    ]);
}
