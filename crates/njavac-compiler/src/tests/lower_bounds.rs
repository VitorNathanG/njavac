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
    class OfQ = <T:LQ<-{S}>;>{O}
      over(LP;)V = (LP<+{N}>;)V
      over({O})V
    class OfTwo = <T:LNum<-LRuns;>;:LList<LRuns;>;>{O}
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
    class OfTwoSwapped = <T::LList<LRuns;>;:LRunsIn<-LRuns;>;>{O}
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
    interface RunsIn = <T:{N}>{O}
    class K : - Runs List = {O}LRuns;LList<LW<-LRuns;>;>;
    class W : - List = <T:{N}>{O}LList<LK;>;
      ext(LList;)V = (LList<+{N}>;)V
      ext({O})V
      besides(LList;{O})V = (LList<+{N}>;{O})V
      besides({O}{O})V
    class Roster : - Mark List = <T:LNum<-LRuns;>;>{O}LMark;LList<LEntrant;>;
    class Entrant : - Runs List = {O}LRuns;LList<LRoster<-LMark;>;>;
    interface Coll = <E:{O}>{O}
    class Third : - Runs List Coll = {O}LRuns;LList<LOfThird<-LColl<+LList<+{N}>;>;>;>;LColl<LOfThird<-LRuns;>;>;
    class OfThird : - List = <T:{N}>{O}LList<LThird;>;
    class Me : - List = {O}LList<LMe;>;
    class Again = <A:{N}B:LNum<-LRuns;>;>{O}
      over({N})V
      over({O})V
    class Values = <T::LRuns;:LList<{S}>;>{O}
      list()LList; = ()LList<TT;>;
    interface RunsRanked = <E::LRuns;>{O}
    class SelfRanked : - Runs RunsRanked = {O}LRuns;LRunsRanked<LSelfRanked;>;
    class Sorter = <T::LRunsRanked<-TT;>;>{O}
      over({S})V
      over({O})V
    class ViaInner = <S::LRuns;>{O}
      inner()LInner; = ()LInner<-TS;>;
    class OfText = <T:LNum<-{S}>;>{O}
      hold(LValues;)V = (LValues<+LList<+{N}>;>;)V
      hold({O})V
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
    class OfTextList = <T:LNum<-{S}>;>{O}
      over(LList;)V = (LList<+LList<+{N}>;>;)V
      over({O})V
    class OfPar = <T:LPar<*-LRuns;>;>{O}
    class Reach = <T:LOfPar<-LRuns;>;>{O}
      over(LList;)V = (LList<+LList<+{N}>;>;)V
      over({O})V
    interface RunsNames : - Runs List = {O}LRuns;LList<{S}>;
    class Num = <T:{N}>{O}
      arrays(LList;)V = (LList<+[{N}>;)V
      arrays({O})V
      nestedArrays(LList;)V = (LList<+[[{N}>;)V
      nestedArrays({O})V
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
      varargs any([J)V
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
      list()LList; = ()LList<+[TB;>;
      grow([[{S})V
      grow({O})V
      longs([J)V
      longs({O})V
      runs(LRuns;)V
      runs({O})V
      number({N})V
      number({O})V
      lists([LList;)V = ([LList<{S}>;)V
      lists({O})V
      inners([LOuter$In;)V = ([LOuter<{S}>.In;)V
      inners({O})V
      tables([[LList;)V = ([[LList<{S}>;)V
      tables({O})V
      grids([[Ljava/io/Serializable;)V
      grids({O})V
    class Par = <A:{I}B:TA;>{O}
      over({N})V
      over({O})V
      loose(I)V
      varargs loose([{O})V
      listArray()[LList; = ()[LList<TB;>;
    class Supers = <A::Ljava/io/Serializable;B:TA;>{O}
      m(Ljava/io/Serializable;)V = (TA;)V
      m({O})V
    class Pairs = <A:{N}B:TA;>{O}
      m({N})V = (TA;)V
      m({O})V
      other(LRuns;)V
      other({O})V
    class ToRaw = <A:LArray;B:TA;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class LooseBoth = <S:{O}T::Ljava/io/Serializable;:LG<TT;-TS;>;>{O}
      m(Ljava/io/Serializable;)V = (TT;)V
      m(LG;)V = (LG<TT;-TS;>;)V
    class Hold = <S:{O}>{O}
      num()LNum; = ()LNum<-TS;>;
      raws()LRaws; = ()LRaws<-TS;>;
    class Item : - Runs = <A:{O}B::LRuns;>{O}LRuns;
      field v {O} = TA;
    class Box = <S:{I}>{O}
      item()LItem; = ()LItem<TS;-{I}>;
    class OfItem = <T:LItem<-LRuns;*>;>{O}
      get()LItem; = ()TT;
    class Sink = <T:{O}>{O}
      self()LSink; = ()LSink<TT;>;
      put({O})V = (TT;)V
      varargs put([{O})V
    class OfRuns = <T::LRuns;>{O}
      sink()LSink; = ()LSink<-LRuns;>;
    class Via = <S:{N}>{O}
      num()LNum; = ()LNum<-TS;>;
    class Inner = <T:LNum<-{O}>;>{O}
      over({N})V
      over({O})V
    class Bounded = <R:{O}T:LNum<-TR;>;>{O}
      array()[LNum; = ()[TT;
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
    interface PairTag = <F:{O}E::LCmp;>{O}
    interface NumKey : - Cmp PairTag = {O}LCmp<LNumKey;>;LPairTag<LNum<-{O}>;LNumKey;>;
    class NumKeyBox = <T::LPairTag<+{N}-LNumKey;>;>{O}
      over(LCmp;)V = (LCmp<{I}>;)V
      over({O})V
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
      inside(LP;)V = (LP<+LList<{S}>;>;)V
      inside({O})V
    class NumArrays = <T:LArray<LNum<-{O}>;>;>{O}
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
    class Raws = <T:LArray;>{O}
      raw(LArray;)V
      raw({O})V
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class SubList : - List = <E:{O}>{O}LList<TE;>;
    class Unbounded = <T:{O}>{O}
      get(){O} = ()TT;
    class MidList : Array = <E:{O}>{O}LArray;
    interface Seq : - List = <E:{O}>{O}LList<TE;>;
    class IntSeq : - Seq = {O}LSeq<{I}>;
    class TwoLists = <A::LList<{I}>;B::LList<{I}>;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class MidLists = <T:LMidList<{I}>;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class AnyThenRaw = <A::LList<+{I}>;B:LSubList;>{O}
      over(LSubList;)V = (LSubList<{I}>;)V
      over({O})V
    class RunsOf : - Runs = <E:{O}>{O}LRuns;
    class RunsOf5 : RunsOf = LRunsOf<{I}>;
    class TwoWays : RunsOf Runs = LRunsOf<{I}>;LRuns;
    class GoneLists : - List = {O}LList<LGone;>;
    class Apart = <A::LNumI<-LRuns;>;B:LCell;>{O}
      over({N})V
      over({O})V
    class Cut = <A:{O}B:TA;E:{O}F:TE;D:LRun<-{O}>;>{O}
      over(LRuns;)V
      over({O})V
    class Growing = <A:{O}B:TA;C:{I}>{O}
      over({I})V
      over({O})V
    class Crossed = <A::LList;B::LRuns;>{O}
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
      pass(LList;)LList; = (LList<{S}>;)LList<{S}>;
    class Foo = <E:{O}>{O}
    class Foo5 : Foo = LFoo<{I}>;
    class BelowFoo = <A:LFoo<{I}>;B:LArray;>{O}
      over(LArray;)V = (LArray<{S}>;)V
      over({O})V
    class OverObject = <A:{O}B:LArray;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class OverRuns = <A::LRuns;B:LArray;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class OfIntegers = <T::LList<{I}>;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class SubList2 : SubList = <E:{O}>{O}LSubList<TE;>;
    class Skip = <A:LSubList<*>;B:LSubList2;>{O}
      over(LSubList2;)V = (LSubList2<{S}>;)V
      over({O})V
    class BelowAny = <T::LList<*>;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class NamedBase : - List = {O}LList<{I}>;
    class Named : NamedBase = <E:{O}>LNamedBase;
    class Outer = <E:{O}>{O}
    class Outer$In
      texts()LList; = ()LList<TE;>;
    class RawInner = <T:LOuter$In;>{O}
      inners([LOuter$In;)V = ([LOuter<{S}>.In;)V
      inners({O})V
      over(LOuter$In;)V = (LOuter<{S}>.In;)V
      over({O})V
    class AnyNums = <A:{N}B::LList<+{N}>;>{O}
      get()LList; = ()TB;
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class NumsAndRuns = <A:{N}B::LList<+{N}>;:LRuns;>{O}
      get()LList; = ()TB;
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class OfKnown = <T:LKnown<{I}>;>{O}
      over(LOfKnown;)V = (LOfKnown<-{O}>;)V
      over({O})V
    class Known : OfKnown = <E:{O}>LOfKnown<LKnown<{I}>;>;
    class ThroughRaws = <T:LRaws<-{O}>;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class RawSubLists = <T:LSubList;>{O}
      over(LSubList;)V = (LSubList<{S}>;)V
      over({O})V
    class ThroughGone = <A:LGone;B:{N}>{O}
      only({N})V
      over({N})V
      over({O})V
    class RawArray : Array
    class OverRawArray : RawArray = <E:{O}>LRawArray;
    class BelowOver : OverRawArray = LOverRawArray<{I}>;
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
    class AboveRaw = <A:LRawArray;B:TA;>{O}
      over(LList;)V = (LList<{S}>;)V
      over({O})V
    class AboveList = <A::LList;B:TA;>{O}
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
    class Twin = <T::LHolds<-LTwin<-TT;>;>;>{O}
    class Nest : - List = <T::LHolds<-LList<+LNest<TT;>;>;>;>{O}LList<LNest<-LMark;>;>;
    class Rec = <T:LRec<+TT;>;>{O}
    interface Pairing = <A:{O}B:{O}>{O}
    class Cross : - Pairing = <T::LHolds<-LPairing<TT;TT;>;>;R:{O}>{O}LPairing<TT;TR;>;
    class Listed : - List = <T::LHolds<-LList<LListed<TT;>;>;>;>{O}LList<LListed<TT;>;>;
    class Part = <E:{O}>{O}
    class Whole : Part = <T::LHolds<-LPart<TT;>;>;>LPart<TT;>;
    class Wholes : - Mark List = {O}LMark;LList<LWhole<-LMark;>;>;
    interface HoldsPair = <U:{O}W::LHolds<-TU;>;>{O}
    class Own : - Mark = <T::LHoldsPair<-LOwn<TT;>;-LMark;>;>{O}LMark;
    class Twist = <T::LHoldsPair<-LTwist<TT;>;-LTwist<*>;>;>{O}
    class MarkList : - Mark List = {O}LMark;LList<LSelf<-LMark;>;>;
    class Knot : - Mark List = <E:{O}S::LHolds<-LList<+LKnot<*TS;>;>;>;>{O}LMark;LList<TE;>;
    class KnotBox = <T:LKnot<TT;-LMark;>;>{O}
      get()LKnot; = ()TT;
    class Echo : - Mark Pairing = <T::LHolds<-LPairing<TT;+LRuns;>;>;>{O}LMark;LPairing<TT;LEcho<-LMark;>;>;
    class Turn : - Mark List = <T::LHolds<-LList<+LRuns;>;>;>{O}LMark;LList<LBack<-LMark;>;>;
    class Back : - Mark List = <T::LHolds<-LList<+LRuns;>;>;>{O}LMark;LList<LTurn<-LMark;>;>;
    class MarkedTexts : - Mark List = <A::LRuns;>{O}LMark;LList<{S}>;
    class Through = <U::LHolds<-{S}>;T:TU;>{O}
      over(LList;)V = (LList<+LRuns;>;)V
      over({O})V
    class MarkSelf : - Mark = <T::LHolds<-LMarkSelf<TT;>;>;>{O}LMark;
    interface Seed
    class Seeds : - Seed List = {O}LSeed;LList<LSeed;>;
    class MarkFirst = <A:LMarkSelf<-LMark;>;B:TA;D:LNum<-LRuns;>;>{O}
      over(LList;)V = (LList<+{N}>;)V
      over({O})V
    class Loopy : - List = <X:{O}>{O}LList<LLoopy<TX;>;>;
    class OfLoopy = <T:LLoopy<-{I}>;>{O}
      over(LList;)V = (LList<-{S}>;)V
      over({O})V
    class NumList : - List = {O}LList<LNum<-{O}>;>;
    class Broken : Gone = <T:{O}>LGone;
    class OfBroken = <T:LBroken;>{O}
      over(LBroken;)V = (LBroken<{S}>;)V
      over({O})V
    interface Holder = <E:{O}>{O}
    class SelfBox = <T::LHolder<LSelfBox<*>;>;>{O}
    class OverSelfBox = <T::LRuns;>{O}
      over(LSelfBox;)V = (LSelfBox<+LRuns;>;)V
      over({O})V
    class Wrap = <T:{O}>{O}
    class Ring = <A:TB;B:TA;>{O}
      list()LList; = ()LList<+[TA;>;
    class Wrapped : - List = <T::LHolds<-LWrap<TT;>;>;>{O}LList<LWrap<TT;>;>;
    class MarkedWrapped = <A::LMark;>{O}
      over(LList;)V = (LList<+LRuns;>;)V
      over({O})V
    class Day : - Cmp Supply = {O}LCmp<LDay;>;LSupply<LDay;>;
    interface Supply = <T:{O}>{O}
    class SortedDays = <T::LCmp<TT;>;>{O}
      take(LSupply;)V = (LSupply<TT;>;)V
      take({O})V
    class CmpList : - List = <T::LCmp<TT;>;>{O}LList<LCmp<TT;>;>;
    class Held = <T::Ljava/lang/CharSequence;>{O}
      put({O}Ljava/lang/CharSequence;)V = ({O}TT;)V
    class Under = <T:{S}>{O}
      get(){S} = ()TT;
    class Put = <T:{O}>{O}
      put({O}{O})V = ({O}TT;)V
    class Marked = <A::LMark;>{O}
      over(LRuns;)V
      over({O})V
    class MarkedSelf = <A::LMark;B:LSelf<-LMark;>;>{O}
      over(LRuns;)V
      over({O})V
    class NumKeys = <T:{N}>{O}
      over(LList;)V = (LList<-LKey;>;)V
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
      lists([LList;)V = ([LList<{S}>;)V
      lists({O})V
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
    interface GetApart : - GetRuns GetNumber = <A::LRuns;B:{N}C::LRuns;>{O}LGetRuns<TA;>;LGetNumber<TB;>;
    interface GetAnyNumber
      abstract w(){N}
    interface GetNumbers : - GetInteger GetAnyNumber = <T:{I}>{O}LGetInteger;LGetAnyNumber;
    interface GetListOf = <T:LList;>{O}
      abstract w()LList; = ()TT;
    interface GetVariable : - GetListOf GetList = <T:LList;>{O}LGetListOf<TT;>;LGetList;
    interface GetInteger
      abstract w(){I}
    interface GetMixed : - GetInteger GetList = <T:LArray;>{O}LGetInteger;LGetList;
    class Shape = {O}
    class Shapes : Shape List = <E:{O}>LShape;LList<TE;>;
    interface GetShape
      abstract w()LShape;
    interface GetShapes
      abstract w()LShapes;
    interface GetShapeFirst : - GetShape GetShapes GetList = <T:LList;>{O}LGetShape;LGetShapes;LGetList;
    interface GetTexts : - GetList GetRawList = <T:LList<{S}>;>{O}LGetList;LGetRawList;
    interface GetRawList
      abstract w()LList;
    interface GetEither : - GetArray GetList = <T:LArray<*>;U:LList<{S}>;>{O}LGetArray;LGetList;
    class Small : Array = <E:{O}>{O}LArray<TE;>;
    interface GetSmall
      abstract w()LSmall;
    interface GetThree : - GetArray GetSmall GetList = <T:LSmall;>{O}LGetArray;LGetSmall;LGetList;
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
      field kept LNum; = LNum<-{S}>;
      num()LNum; = ()LNum<-{S}>;
      inOfText()LOuter$In; = ()LOuter<{S}>.In;
      numOf({O}{O})LNum; = ({O}{O})LNum<-{S}>;
      numRuns()LNum; = ()LNum<-LRuns;>;
      superTexts()LList; = ()LList<-{S}>;
      cell()LOfCell; = ()LOfCell<-{S}>;
      both({O}{N})V
      both({O}{O})V
      pair(LTwice;)V = (LTwice<+LNum<*>;+{N}>;)V
      pair({O})V
      twoNums()LTwice; = ()LTwice<LNum<-{O}>;LNum<-{O}>;>;
      numObject()LNum; = ()LNum<-{O}>;
      numArray()LNum; = ()LNum<-[{N}>;
      growing()LGrowing; = ()LGrowing<[{N}-{O}-LRuns;>;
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
      cut()LCut; = ()LCut<[[{I}-{S}[[LCell;-{I}-LCell;>;
      texts()LBelow; = ()LBelow<[{S}-{S}>;
      listArrays()LBelow; = ()LBelow<[LList<{I}>;-{S}>;
      rawInnerArrays()LBelow; = ()LBelow<[LOuter$In;-{S}>;
      innersOfInteger()[LOuter$In; = ()[LOuter<{I}>.In;
      rawInnerAboveInteger()LRawInner; = ()LRawInner<-LOuter<{I}>.In;>;
      textInners()LBelow; = ()LBelow<[LOuter<{S}>.In;-{S}>;
      numGrids()LBelow; = ()LBelow<[[{N}-LRuns;>;
      numsBelow()LBelow; = ()LBelow<[LNum<-{O}>;-{S}>;
      objectArrays()LRawArrays; = ()LRawArrays<-{O}>;
      wider()LWider; = ()LWider<-LList<LGone;>;>;
      listOfGone()LList; = ()LList<LGone;>;
      apart()LApart; = ()LApart<-{S}-LList<+LNumI<*>;>;>;
      rawListsBelowInts()LRawLists; = ()LRawLists<+LInts;>;
      key()LKey;
      numKey()LNumKey;
      numKeyBox()LNumKeyBox; = ()LNumKeyBox<-LNumKey;>;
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
      supers()LSupers; = ()LSupers<-{I}-{S}>;
      goneSupers()LSupers; = ()LSupers<-LList<+LRuns;>;-LList<LGone;>;>;
      pairs()LPairs; = ()LPairs<*-{S}>;
      intPairs()LPairs; = ()LPairs<*-{I}>;
      toRaw()LToRaw; = ()LToRaw<*-{S}>;
      looseBoth()LLooseBoth; = ()LLooseBoth<{O}*>;
      par()LPar; = ()LPar<*-{S}>;
      hold()LHold; = ()LHold<-{S}>;
      first(LList;){N} = (LList<{S}>;){N}
      texts(LList;)V = (LList<{S}>;)V
      either(LList;){N} = (LList<{S}>;){N}
      either({O}){N}
      pick({N}){N}
      pick({O}){N}
      box()LBox; = ()LBox<-LRuns;>;
      ofItem()LOfItem; = ()LOfItem<-{S}>;
      put()LPut; = ()LPut<{N}>;
      held()LHeld; = ()LHeld<{S}>;
      under()LUnder; = ()LUnder<-{I}>;
      rawArrays()LRawArrays; = ()LRawArrays<-{S}>;
      aboveBelowOver()LRawArrays; = ()LRawArrays<-LBelowOver;>;
      belowOver()LBelowOver;
      belowOvers()[LBelowOver;
      aboveRaw()LAboveRaw; = ()LAboveRaw<-LRawArray;-LBelowOver;>;
      aboveList()LAboveList; = ()LAboveList<-LList;-LInts;>;
      ofRawInts()LRawArrays; = ()LRawArrays<-LList<{I}>;>;
      intList()LList; = ()LList<{I}>;
      ofInts()LP; = ()LP<LInts;>;
      numArrays()LNumArrays; = ()LNumArrays<-{S}>;
      anyList()LList; = ()LList<*>;
      rawSubLists()LRawSubLists; = ()LRawSubLists<-LList<{S}>;>;
      intSubLists()LRawSubLists; = ()LRawSubLists<-LList<{I}>;>;
      subListsOfLists()LRawSubLists; = ()LRawSubLists<-LList;>;
      subListsOfRuns()LRawSubLists; = ()LRawSubLists<-LRuns;>;
      belowAnyList()LUnbounded; = ()LUnbounded<+LList<*>;>;
      twoWays()LTwoWays;
      rawsOfObjects()LRaws; = ()LRaws<-{O}>;
      midLists()LMidLists; = ()LMidLists<-{S}>;
      midOfNames()LMidLists; = ()LMidLists<-LList<{S}>;>;
      intSeq()LIntSeq;
      twoLists()LTwoLists; = ()LTwoLists<-LList<{S}>;-LIntSeq;>;
      midList()LMidList; = ()LMidList<{I}>;
      anyThenRaw()LAnyThenRaw; = ()LAnyThenRaw<-{S}-LList<+{N}>;>;
      goneLists()LGoneLists;
      crossed()LCrossed; = ()LCrossed<-LGoneLists;-[{I}>;
      crossedObjects()LCrossed; = ()LCrossed<-{O}-[{I}>;
      foo()LFoo; = ()LFoo<{I}>;
      foo5()LFoo5;
      runsOf5()LRunsOf5;
      ofIntegers()LOfIntegers; = ()LOfIntegers<-LList<{S}>;>;
      skip()LSkip; = ()LSkip<-{S}-LList;>;
      belowAny()LBelowAny; = ()LBelowAny<-LInts;>;
      rawNamed()LRawLists; = ()LRawLists<-LNamed;>;
      named()LNamed;
      rawInner()LRawInner; = ()LRawInner<-{S}>;
      anyNums()LAnyNums; = ()LAnyNums<-{S}*>;
      numsAndRuns()LNumsAndRuns; = ()LNumsAndRuns<-{S}*>;
      ofKnown()LOfKnown; = ()LOfKnown<LKnown<{I}>;>;
      known()LKnown; = ()LKnown<{I}>;
      throughRaws()LThroughRaws; = ()LThroughRaws<-LArray;>;
      runBox()LUnbounded; = ()LUnbounded<+LRuns;>;
      belowFoo()LBelowFoo; = ()LBelowFoo<-LArray<{S}>;-LFoo<{I}>;>;
      overObject()LOverObject; = ()LOverObject<-LFoo5;-{O}>;
      overRuns()LOverRuns; = ()LOverRuns<-LRunsOf5;-LRuns;>;
      anySubLists()LRawSubLists; = ()LRawSubLists<-LList<*>;>;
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
      nest()LNest; = ()LNest<-LMark;>;
      markedNest()LMarked; = ()LMarked<-LNest<*>;>;
      rec()LRec; = ()LRec<-{S}>;
      chains(LRec;LRec;)V = (LRec<-{S}>;LRec<-{S}>;)V
      chains({O}{O})V
      markedSelf()LMarkedSelf; = ()LMarkedSelf<-LSelf<*>;-{S}>;
      selfBelow()LUnbounded; = ()LUnbounded<+LSelf<-LMark;>;>;
      cross()LCross; = ()LCross<-LMark;-LMark;>;
      markedCross()LMarked; = ()LMarked<-LCross<**>;>;
      listed()LListed; = ()LListed<-LMark;>;
      markedListed()LMarked; = ()LMarked<-LListed<*>;>;
      markedWrapped()LMarkedWrapped; = ()LMarkedWrapped<-LWrapped<*>;>;
      textArrays()LList; = ()LList<+[{S}>;
      overSelfBox()LOverSelfBox; = ()LOverSelfBox<-LHolder<+LSelfBox<+LRuns;>;>;>;
      selfBox()LSelfBox; = ()LSelfBox<*>;
      whole()LWhole; = ()LWhole<-LMark;>;
      wholes()LWholes;
      withWhole(LList;{O})V = (LList<+LRuns;>;{O})V
      withWhole({O}{O})V
      own()LOwn; = ()LOwn<-LMark;>;
      twist()LTwist; = ()LTwist<-LTwist<*>;>;
      markList()LMarkList;
      numList()LNumList;
      ofLoopy()LOfLoopy; = ()LOfLoopy<-{S}>;
      nestedGrowing()LGrowing; = ()LGrowing<+[[{S}-LRuns;-{S}>;
      ring()LRing; = ()LRing<**>;
      arraysBelow()LBelow; = ()LBelow<+[{S}*>;
      knotBox()LKnotBox; = ()LKnotBox<*>;
      broken()LBroken; = ()LBroken<*>;
      ofBroken()LOfBroken; = ()LOfBroken<-LBroken<*>;>;
      markedTexts()LMarkedTexts; = ()LMarkedTexts<-LMark;>;
      through()LThrough; = ()LThrough<*-LMarkedTexts<-LMark;>;>;
      markFirst()LMarkFirst; = ()LMarkFirst<*-LSeed;-LList<LSeed;>;>;
      seeds()LSeeds;
      echo()LEcho; = ()LEcho<-LMark;>;
      turn()LTurn; = ()LTurn<-LMark;>;
      withSelf(LSelf;LList;)V = (LSelf<*>;LList<+LRuns;>;)V
      withSelf(LSelf;{O})V = (LSelf<*>;{O})V
      isRuns(LRuns;)V
      isRuns({O})V
      wrapped()LWrapped; = ()LWrapped<-LMark;>;
      sortedDays()LSortedDays; = ()LSortedDays<-LDay;>;
      day()LDay;
      lowPar()LPar; = ()LPar<*-{I}>;
      runsLists(LList;)V = (LList<+LRuns;>;)V
      runsLists({O})V
      pars(LPar;)V = (LPar<-{I}*>;)V
      pars({O})V
      cmpList()LCmpList; = ()LCmpList<-LKey;>;
      keys()LNumKeys; = ()LNumKeys<-{S}>;
      twin()LTwin; = ()LTwin<-LMark;>;
      markedTwin()LMarked; = ()LMarked<-LTwin<*>;>;
      marked()LMarked; = ()LMarked<-LSelf<*>;>;
      ofNum()LOfNum; = ()LOfNum<-{S}>;
      intLists()LLists; = ()LLists<-LList<{I}>;*>;
      ofMark()LSelf; = ()LSelf<-LMark;>;
      subOfMark()LSubSelf; = ()LSubSelf<-LMark;>;
      sortedRuns()LSorted; = ()LSorted<-LRuns;>;
      namesLinks()LLinks; = ()LLinks<-LNames;-{S}>;
      anyHold()LHold; = ()LHold<*>;
      via()LVia; = ()LVia<*>;
      ofRuns()LOfRuns; = ()LOfRuns<-{I}>;
      sorted()LSorted; = ()LSorted<-{S}>;
      raws()LRaws; = ()LRaws<-{S}>;
      nestedIn()LNested; = ()LNested<-{S}-LList<+{N}>;>;
      innerOfNumber()LInner; = ()LInner<-{N}>;
      inner()LInner; = ()LInner<-{S}>;
      multi()LMulti; = ()LMulti<-{S}>;
      grow()LGrow; = ()LGrow<{S}{S}-{S}>;
      low()LLow; = ()LLow<-LChain<{S}>;>;
      lost()LLost; = ()LLost<-{S}>;
      lostOfGone()LLost; = ()LLost<-LGone;>;
      gone()LAny; = ()LAny<-LGone;>;
      getBoth()LGetBoth; = ()LGetBoth<-LList<{S}>;>;
      getAny()LGetBoth; = ()LGetBoth<*>;
      getOther()LGetBoth; = ()LGetBoth<-LList<{I}>;>;
      getOpen()LGetBoth; = ()LGetBoth<-LGone;>;
      shapeFirst()LGetShapeFirst; = ()LGetShapeFirst<-LShape;>;
      getVariable()LGetVariable; = ()LGetVariable<*>;
      getEither()LGetEither; = ()LGetEither<-LList<{S}>;-LArray;>;
      getMixed()LGetMixed; = ()LGetMixed<-{I}>;
      getTexts()LGetTexts; = ()LGetTexts<-LList;>;
      getThree()LGetThree; = ()LGetThree<-LArray;>;
      getApart()LGetApart; = ()LGetApart<**-{N}>;
      getNumbers()LGetNumbers; = ()LGetNumbers<-{N}>;
      getParts()LGetParts; = ()LGetParts<-{I}*>;
      meet()LMeet; = ()LMeet<*>;
      map()LMap; = ()LMap<-{I}-{S}-{S}>;
      sub()LSub; = ()LSub<-{S}>;
      ofSub()LOfSub; = ()LOfSub<*>;
      subOfX()LSubOfX; = ()LSubOfX<-{S}>;
      nums()LList; = ()LList<LNum<-{O}>;>;
      runsList()LList; = ()LList<LRuns;>;
      grid()[[LRun; = ()[[LRun<-{O}>;
      listOfQ()LList; = ()LList<LQ<-{S}>;>;
      ofQ()LOfQ; = ()LOfQ<-LRuns;>;
      ofTwo()LOfTwo; = ()LOfTwo<-{S}>;
      ofTwoSwapped()LOfTwoSwapped; = ()LOfTwoSwapped<-{S}>;
      ofLists()LW; = ()LW<-LList<+LList<+{N}>;>;>;
      listOfThird()LList; = ()LList<LThird;>;
      roster()LRoster; = ()LRoster<-LMark;>;
      listOfEntrant()LList; = ()LList<LEntrant;>;
      ofList()LNum; = ()LNum<-LList<+{N}>;>;
      listOfK()LList; = ()LList<LK;>;
      me()LMe;
      again()LAgain; = ()LAgain<-LList<+{N}>;-LList<LRuns;>;>;
      values()LValues; = ()LValues<*>;
      runsNames()LRunsNames;
      selfRanked()LSelfRanked;
      sorter()LSorter; = ()LSorter<-LSelfRanked;>;
      viaInner()LViaInner; = ()LViaInner<-{S}>;
      viaInnerOfObject()LViaInner; = ()LViaInner<-{O}>;
      anyRuns()LList; = ()LList<+LRuns;>;
      ofText()LOfText; = ()LOfText<-LRuns;>;
      ofTextList()LOfTextList; = ()LOfTextList<-LRuns;>;
      reach()LReach; = ()LReach<-LList<LRuns;>;>;
      listOfRunsLists()LList; = ()LList<LList<LRuns;>;>;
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

/// The members to which the methods of all classes of the source refer.
fn references_of_classes(library: &Library, source: &str) -> Vec<String> {
    let units = compile(library, &[source]);
    let units = units.unwrap_or_else(|error| panic!("{source}: {error:?}"));
    let mut found = Vec::new();
    for class in &units[0].classes {
        let class = decode_full_class(&class.bytes);
        let methods = class.methods.iter();
        found.extend(methods.flat_map(|it| method_references(&class, it)));
    }
    found
}

/// Check that the source is refused because the selection is not known.
fn refuse(library: &Library, source: &str) {
    let (code, message) = refusal(library, source);
    assert_eq!(code, UnsupportedSemantic, "{source}: {message}");
    let expected = "a lower bound whose effect is not known in a call of";
    assert!(message.contains(expected), "{source}: {message}");
}

#[test]
fn a_call_that_another_capture_of_the_statement_can_change_is_refused() {
    let (_root, library) = library();
    for call in [
        // The type of the argument names no type variable of the receiver before it.
        "u.plain(u.num().toString())",
        // The selection is in an argument of a call on the type with the wildcard.
        "u.num().over(u.pick(\"x\"))",
        // The receiver has the same class with another lower bound.
        "u.numRuns().over(u.num().toString())",
        // Nothing is selected on the value with the wildcard.
        "u.both(u.num(), u.pick(\"x\"))",
        // The bound of its type variable is raw, so an unchecked conversion can follow.
        "u.both(u.rawListsOfInts(), u.either(ints))",
        // The assigned variable has the wildcard.
        "u.kept = u.pick(\"x\") == null ? null : null",
        // The statement in the class body has its own captures, and those around it count again.
        "u.both(u.num().toString() + new Object() { { u.num(); } }, u.pick(\"x\"))",
        // The captures in the header of a loop count again after the body.
        "for (Object o = u.num(); u == null; u.pick(\"x\")) { }",
        // An equal capture in the header does not replace that in the body.
        "for (Object o = u.num(); u == null; ) { u.both(u.num(), u.pick(\"x\")); }",
        // Only the class `Runs` is between the two type variables.
        "u.ofRuns().sink().self().put(5)",
    ] {
        refuse(&library, &in_method(&format!("{call};")));
    }
}

/// A selection also sees the captures of the expressions after it in the statement.
#[test]
fn a_call_that_a_later_capture_can_change_is_refused() {
    let (_root, library) = library();
    for (code, called) in [
        (
            "class In { In(Number n) { } In(Object o) { } } Object a = new In(\"x\"), b = u.num();",
            "constructor `In`",
        ),
        // The results of several inherited methods count without an argument, too.
        ("Object a = u.getAny().w(), b = u.getBoth();", "method `w`"),
        // Calls that are statement expressions. The type argument `Integer` can be below `Runs`.
        (
            "for (;; u.runsLists(ints), u.run()) { }",
            "method `runsLists`",
        ),
        (
            "for (Object o = u.pick(\"x\");; u.num()) { }",
            "method `pick`",
        ),
        // The expression around the call has an equal capture, which is made last.
        ("u.numOf(u.pick(\"x\"), u.num()).get();", "method `pick`"),
        // The chain around the call has an equal capture, which is made first.
        (
            "Object a = u.numOf(u.pick(\"x\"), u).get(), b = u.num();",
            "method `pick`",
        ),
        // The type arguments of the result depend on whether the conversion is unchecked.
        (
            "Object a = u.rawListsOfInts().pass(raw), b = u.objectLists();",
            "method `pass`",
        ),
        // Only a capture before the call and one after it together can change it.
        (
            "for (;; u.of(), u.isRuns(\"x\"), u.run()) { }",
            "method `isRuns`",
        ),
        // The first one of two such calls is reported. An unchecked conversion can follow the raw
        // bound.
        (
            "Object a = u.either(ints), b = u.pick(\"x\"), c = u.num(), d = u.rawListsOfInts();",
            "method `either`",
        ),
        // The type of the list is a type argument of the enclosing class, which is not known.
        (
            "Object a = u.pick(\"x\"), b = u.inOfText().texts();",
            "method `pick`",
        ),
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, UnsupportedSemantic, "{code}: {message}");
        let expected = format!("in a call of {called} ");
        assert!(message.contains(&expected), "{code}: {message}");
    }
    let constructor = "class X { X(Object a, Object b) { }";
    for source in [
        format!("{constructor} Object f = new X(new Use().pick(\"x\"), new Use().num()); }}"),
        format!("{constructor} X(Use u) {{ this(u.pick(\"x\"), u.num()); }} }}"),
        format!(
            "{constructor} }} class Y extends X {{ Y(Use u) {{ super(u.pick(\"x\"), u.num()); }} }}"
        ),
    ] {
        let (_, message) = refusal(&library, &source);
        assert!(
            message.contains("in a call of method `pick`"),
            "{source}: {message}"
        );
    }
}

#[test]
fn a_later_capture_that_cannot_change_a_call_does_not_matter() {
    let (_root, library) = library();
    for (body, selected) in [
        // The chain around the call captures its result, and a later value has another capture.
        (
            "Object a = u.numOf(u.pick(\"x\"), u).get(), b = u.numRuns();",
            "Use.pick:(Ljava/lang/Object;)",
        ),
        // Boxing certainly gives a subtype of `Number`.
        (
            "for (;; u.plain(5), u.num()) { }",
            "Use.plain:(Ljava/lang/Number;)",
        ),
        // The capture is in the next statement, or in the body after the header.
        ("u.pick(\"x\"); u.num();", "Use.pick:(Ljava/lang/Object;)"),
        (
            "for (Object o = u.pick(\"x\"); u == null; ) { u.num(); }",
            "Use.pick:(Ljava/lang/Object;)",
        ),
        // The result has no type arguments that an unchecked conversion erases, or there is none.
        (
            "for (;; u.texts(raw), u.objectLists()) { }",
            "Use.texts:(LList;)",
        ),
        (
            "Object a = u.first(raw), b = u.objectLists();",
            "Use.first:(LList;)",
        ),
        // Only the type argument of the enclosing class is not known.
        (
            "Object a = u.pick(\"x\"), b = u.inOfText();",
            "Use.pick:(Ljava/lang/Object;)",
        ),
    ] {
        let found = references_of_classes(&library, &in_method(body));
        let is_selected = found.iter().any(|it| it.contains(selected));
        assert!(is_selected, "{body}: {found:?}");
    }
}

#[test]
fn a_call_that_a_lower_bound_can_change_is_refused() {
    let (_root, library) = library();
    for call in [
        // The path could lead to ever more dimensions, and the last step to another type, or from
        // there to another declared bound.
        "u.growing().over(\"x\")",
        "u.cut().over(\"x\")",
        // The lower bound can be below the declared one by the wildcard in its own supertype.
        "u.numKeyBox().over(u.numKey())",
        // The declared bound names its type variable in a wildcard.
        "u.sorter().over(u.selfRanked())",
        // The path needs itself, but each time with type variables of other captures: those of the type
        // inside its type argument, or of the bound of a type variable that is its own type argument.
        "u.markedNest().over(u.nest())",
        "u.isRuns(u.knotBox().get())",
        // The path reaches a bound that is a type variable. It is open whether the wildcard in the
        // bound of that one counts.
        "u.through().over(u.markedTexts())",
        // The lower bound is a type variable whose bound is below that of the wildcard.
        "u.viaInnerOfObject().inner().over(\"x\")",
        // The question comes a third time, and each round has added another type.
        "u.ofLists().ext(u.listOfThird())",
        // The parameter has a lower bound itself, which can permit an unchecked conversion.
        "u.chains(\"x\", u.rec())",
        // The comparison of `Object` with a class needs its class file, which is missing.
        "u.throughGone().over(\"x\")",
        // The capture of the value is not known, as the file of a superclass is missing.
        "u.ofBroken().over(u.broken())",
        // A raw type is on the way, but no permitted chain to it is certain. A type before it has
        // other type arguments than the parameter.
        "u.ofRawInts().over(u.intList())",
        "u.rawListsOfIntLists().over(ints)",
        "u.subListsOfLists().over(ints)",
        // The lower bound permits `MidList<Integer>` before the raw type.
        "u.midOfNames().over(u.midList())",
        // It permits `List<Integer>` after `IntSeq`, without the type `Seq<Integer>` of its class.
        "u.twoLists().over(u.intSeq())",
        "u.anySubLists().over(u.anyList())",
        // One bound of the value leads to the lower bound. The other one, which is raw, does not.
        "u.intSubLists().over(u.rawListsBelowInts().get())",
        // The class of the argument leads through a type with other type arguments than those of the
        // parameter. The way around it leads through another type variable.
        "u.overObject().over(u.foo5())",
        "u.overRuns().over(u.runsOf5())",
        // The parameter is a subtype of the type of the argument by a lower bound.
        "u.belowFoo().over(u.foo())",
        "u.ofIntegers().over(u.intList())",
        // The raw type comes after a bound with a wildcard.
        "u.skip().over(\"x\")",
        // The lower bound in the parameter itself makes it a subtype of the type of the value.
        "u.ofKnown().over(u.known())",
        // The parameter is a subtype of the lower bound, but no declared bound leads back to it.
        "u.numObject().sup(ints)",
        // The bounds have ever larger types.
        "u.grow().over(\"x\")",
        // The class file of the bound is missing.
        "u.lost().over(\"x\")",
        "u.lost().lists(\"x\")",
    ] {
        refuse(&library, &in_method(&format!("{call};")));
    }
}

#[test]
fn a_missing_class_file_stays_the_cause_beside_a_lower_bound() {
    let (_root, library) = library();
    let (code, message) = refusal(&library, &in_method("u.num().ext(u.listOfGone());"));
    assert_eq!(code, UnsupportedSemantic, "{message}");
    let expected = "a missing or damaged class file in a call of";
    assert!(message.contains(expected), "{message}");
}

#[test]
fn a_search_over_type_variables_that_bound_each_other_ends() {
    let (_root, library) = library();
    let source = in_method("u.num().nestedArrays(u.ring().list());");
    let (code, message) = refusal(&library, &source);
    assert_eq!(code, UnsupportedSemantic, "{message}");
    assert!(
        message.contains("a type argument whose effect"),
        "{message}"
    );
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
        // The path leads to an array with other type arguments, which converts unchecked.
        ("u.listArrays().lists(\"x\")", "[LList;", Some("[LList;")),
        (
            "u.listArrays().tables(new String[] { \"x\" })",
            "[[LList;",
            Some("[[LList;"),
        ),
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
        // Each of a type variable and a type with a wildcard is below the other one.
        "u.looseBoth().m(null)",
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
        // The path leads through a type that names a type variable of the argument itself.
        ("u.marked().over(u.ofMark())", "LRuns;"),
        ("u.marked().over(u.subOfMark())", "LRuns;"),
        ("u.markedTwin().over(u.twin())", "LRuns;"),
        ("u.markedListed().over(u.listed())", "LRuns;"),
        // No conversion is needed for a class without type parameters of its own.
        ("u.textInners().inners(\"x\")", "[LOuter$In;"),
        // The path starts from a type variable whose bound has the type variable.
        ("u.marked().over(u.selfBelow().get())", "LRuns;"),
        // The path is that of a type argument. The parameter names no type variable.
        ("u.markedWrapped().over(u.wrapped())", "LList;"),
        // The path leads between the components of the array that bounds the type variable.
        ("u.num().arrays(u.textArrays())", "LList;"),
        ("u.num().nestedArrays(u.arraysBelow().list())", "LList;"),
        // The path of the call has reached the bound of a type variable before the type argument needs
        // it, too.
        ("u.markFirst().over(u.seeds())", "LList;"),
        // The path is that of a type argument of the class. No type in the call has a wildcard.
        ("u.take(u.numList())", "LList;"),
        // The lower bound of the type variable names the type at the start.
        ("u.isRuns(u.own())", "LRuns;"),
        ("u.isRuns(u.twist())", "LRuns;"),
        // One bound of the type variable leads to the wildcard that another one needs.
        ("u.ofText().hold(u.values())", "LValues;"),
        // The lower bound is a type variable, and the declared one has a wildcard.
        ("u.viaInner().inner().over(\"x\")", NUMBER),
        // The lower bound of a type variable is below a type that names it.
        ("u.keys().over(u.cmpList())", "LList;"),
        // A lower bound outside the declared one makes a wildcard contained in another one.
        ("u.pars(u.lowPar())", "LPar;"),
        // The same after a step to a declared bound.
        ("u.markedSelf().over(\"x\")", "LRuns;"),
        // The path leads through a type variable without a lower bound, which is the declared bound
        // of another one, to the bound of the first one.
        ("u.par().over(\"x\")", NUMBER),
        ("u.par().over((Object) \"x\")", OBJECT),
        ("u.par().loose(\"x\")", "I"),
        ("u.both(u.par().listArray(), \"x\")", OBJECT_AND_NUMBER),
        ("u.reach().over(u.listOfRunsLists())", "LList;"),
        // It ends at that type variable, which can have another lower bound.
        ("u.pairs().m(\"x\")", NUMBER),
        ("u.intPairs().m(5)", NUMBER),
        ("u.intPairs().other(5)", OBJECT),
        ("u.supers().m(\"x\")", "Ljava/io/Serializable;"),
        // The comparison with that lower bound needs a class file that is missing.
        ("u.goneSupers().m(u.listOfGone())", "Ljava/io/Serializable;"),
        // A type with a wildcard is below a type variable, but the variable is not below it.
        ("u.loose().m(null)", "LG;"),
        // An unchecked conversion follows after the raw bound of such a type variable.
        ("u.toRaw().over(\"x\")", "LList;"),
        // The path leads through a raw type.
        ("u.raws().raw(\"x\")", "LArray;"),
        // The path is certain, but the comparison without it is not.
        ("u.wider().over(u.listOfGone())", "LList;"),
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
        // The value is unboxed after the path, and widened, also as an operand or as an element.
        ("u.of().loose(\"x\")", "J"),
        ("u.of().loose(raw == null ? \"x\" : 5)", "J"),
        ("u.of().any(\"x\", 5)", "[J"),
        // A type argument needs the lower bound of the receiver, or of a wildcard in the argument.
        ("u.num().ext(names)", "LList;"),
        ("u.num().sup(numbers)", "LList;"),
        ("u.take(u.nums())", "LList;"),
        ("u.nested(u.listOfQ())", "LList;"),
        // The same type twice, of which only the second one needs the lower bound.
        ("u.pair(u.twoNums())", "LTwice;"),
        // The first step needs the other lower bound of the receiver.
        ("u.nestedIn().over(names)", "LRuns;"),
        // One bound of a type variable leads through the wildcard in another one.
        ("u.take(u.boxI().list())", "LList;"),
        ("u.takeBox(u.boxI())", "LBoxI;"),
        ("u.takeTwo(u.boxTwo())", "LBoxTwo;"),
        // The bound is a type variable itself, and one of its bounds has the wildcard.
        ("u.takeRuns(u.source().runBox())", "LRunBox;"),
        ("u.takeV(u.boxV())", "LBoxV;"),
        // One part of the argument has the wildcard, and another one the type arguments.
        ("u.take(u.meet().get())", "LList;"),
        // The bound is reached, and a type argument in the last step needs the wildcard in it.
        ("u.numArrays().over(\"x\")", "LList;"),
        // The bound is reached, and a type argument of its supertype needs the wildcard in it.
        ("u.ofQ().over(runs)", "LP;"),
        // A type argument of one bound needs the wildcard in another one, in both orders.
        ("u.ofTwo().over(\"x\")", "LList;"),
        ("u.ofTwoSwapped().over(\"x\")", "LList;"),
        // The type at the start needs the wildcard in the bound that it leads to.
        ("u.ofText().over(u.runsNames())", "LList;"),
        // One bound of a type variable leads to the wildcard that another one needs.
        ("u.ofTextList().over(u.values().list())", "LList;"),
        // The step to the first lower bound needs the wildcard in the second declared one.
        ("u.again().over(u.runsList())", NUMBER),
        // `K` is below `Number` if it is that with the wildcard in its own supertype.
        ("u.ofLists().ext(u.listOfK())", "LList;"),
        // The second time, only a bound that the path has reached is new.
        (
            "u.ofLists().besides(u.listOfEntrant(), u.roster())",
            "LList;Ljava/lang/Object;",
        ),
        // The parameter is a subtype of the bound of the value, so an unchecked conversion follows
        // after the raw type. In the second row, the bound of the value is an intersection type.
        ("u.anyNums().over(u.anyNums().get())", "LList;"),
        ("u.numsAndRuns().over(u.numsAndRuns().get())", "LList;"),
        // The path leads from component to component, and from an array to another type.
        ("u.num().arr(new String[0])", "[Ljava/lang/Number;"),
        ("u.numArray().over(new Integer[0][0])", NUMBER),
        ("u.texts().grow(\"x\")", "[[Ljava/lang/String;"),
        // The array on the way has more dimensions than the others.
        (
            "u.numGrids().grids(new Runs[0][0])",
            "[[Ljava/io/Serializable;",
        ),
        // The supertypes of an array are those of its component.
        ("u.plain(u.objectNums())", NUMBER),
        ("u.grids(u.grid())", "[[LRuns;"),
        ("u.numsBelow().number(\"x\")", NUMBER),
        // The declared bound is an array.
        ("u.boxed().longs(5)", "[J"),
        ("u.longs().longs(new int[0])", "[J"),
        ("u.arrays().longs(new int[0])", "[J"),
        // An unchecked conversion can follow after a raw bound.
        ("u.raws().over(\"x\")", "LList;"),
        ("u.rawArrays().over(\"x\")", "LList;"),
        // The path avoids `OverRawArray<Integer>`, which the class of the value has before the raw
        // type.
        ("u.aboveBelowOver().over(u.belowOver())", "LList;"),
        // The declared bound is a type variable, which has the other bound.
        ("u.aboveRaw().over(u.belowOver())", "LList;"),
        ("u.aboveList().over(ints)", "LList;"),
        // Also if the class of the value has type arguments for `List` on another way.
        ("u.rawListsOfInts().over(ints)", "LList;"),
        // The parameter is a subtype of the type with type arguments on the way.
        ("u.rawSubLists().over(names)", "LSubList;"),
        // The type on the way has a wildcard, and the parameter is a subtype of that type.
        ("u.anyThenRaw().over(\"x\")", "LSubList;"),
        (
            "u.subListsOfLists().over(u.belowAnyList().get())",
            "LSubList;",
        ),
        // A way through a type without type arguments is enough: to an interface, and through one
        // to `Object`.
        ("u.subListsOfRuns().over(u.twoWays())", "LSubList;"),
        ("u.rawsOfObjects().over(u.twoWays())", "LList;"),
        // Also if the lower bound is raw, and its class has type arguments for `List`.
        ("u.rawNamed().over(u.named())", "LList;"),
        // The raw type is a supertype of a bound with a wildcard, too.
        ("u.belowAny().over(ints)", "LList;"),
        // The lower bound is a type variable.
        ("u.hold().raws().over(\"x\")", "LList;"),
        // A missing class file leaves it open whether the argument is a subtype.
        ("u.crossed().over(u.goneLists())", "LList;"),
        // Only a subtype counts for the most specific method, and `Object` is none of `List<String>`.
        ("u.objectArrays().over(names)", "LList;"),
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
        // A raw bound counts beside the one below it, but the raw `List` above `List<..>` does not.
        (
            "u.rawListsBelowInts().over(u.rawListsBelowInts().get())",
            "LList;",
        ),
        ("u.rawListsBelowInts().over(ints)", OBJECT),
        // The argument is not below the lower bound.
        ("u.num().over(5)", NUMBER),
        ("u.num().over(runs)", OBJECT),
        ("u.num().arr(new Object[0])", OBJECT),
        // The path leads to a raw inner class without type parameters of its own. No unchecked
        // conversion starts there.
        ("u.rawInner().over(\"x\")", OBJECT),
        ("u.rawInnerArrays().inners(\"x\")", OBJECT),
        // The array is a subtype of the raw bound, too, but its type arguments count.
        (
            "u.rawInnerAboveInteger().inners(u.innersOfInteger())",
            OBJECT,
        ),
        ("u.bothText().m(5)", NUMBER),
        // The declared bound is not below the parameter.
        ("u.num().prim(\"x\")", OBJECTS),
        ("u.order().other(\"x\")", OBJECT),
        // The argument is no subtype of the lower bound, and `null` has no unboxing conversion.
        ("u.of().loose(names)", OBJECTS),
        ("u.of().loose(null)", OBJECTS),
        ("u.of().loose(raw == null ? \"x\" : null)", OBJECTS),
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
        // Inside a type argument only a subtype counts.
        ("u.rawListsOfInts().inside(u.ofInts())", OBJECT),
        // The lower bound is the declared one, which has no class file.
        ("u.lostOfGone().over(\"x\")", OBJECT),
        // The lower bound and the declared bound are raw.
        ("u.rawListsOfLists().over(ints)", OBJECT),
        // The lower bound is a type variable that has none itself.
        ("u.anyHold().num().over(5)", NUMBER),
        // The type arguments of the declared bound do not fit those of the parameter.
        ("u.sorted().over(\"x\")", OBJECT),
        // An unchecked conversion can only be the last step.
        ("u.namesRun().over(raw)", OBJECT),
        // No path leads to the bound of the type variable whose wildcard is in it.
        ("u.grow().over(5)", OBJECT),
        ("u.both(u.bounded().get(), \"x\")", OBJECT_AND_OBJECT),
        ("u.both(u.bounded().array(), \"x\")", OBJECT_AND_OBJECT),
        ("u.inner().over(5)", NUMBER),
        ("u.ofMark().over(u.ofMark())", OBJECT),
        // A lower bound on the way names the type variable of an argument that is written like the
        // type argument.
        (
            "u.withWhole(u.wholes(), u.whole())",
            "Ljava/lang/Object;Ljava/lang/Object;",
        ),
        // The bound that the other argument reaches is not that of an equal type in a type argument.
        (
            "u.withSelf(u.ofMark(), u.markList())",
            "LSelf;Ljava/lang/Object;",
        ),
        // The path needs itself, through a wildcard whose bound names the same type.
        ("u.overSelfBox().over(u.selfBox())", OBJECT),
        // Two paths need each other, and each round reaches the bounds again.
        ("u.isRuns(u.turn())", OBJECT),
        // The bound that the path reaches names the type variable of its start.
        ("u.isRuns(u.echo())", OBJECT),
        // The bound mentions its type variable in a supertype, and a question about that one has
        // another capture of the bound.
        ("u.ofLoopy().over(\"x\")", OBJECT),
        // The path ends at an array of two dimensions that bounds a type variable.
        ("u.nestedGrowing().over(runs)", OBJECT),
        // No path reaches the bound with the wildcard above the type argument.
        ("u.runsLists(u.wrapped())", OBJECT),
        // The value is below the type variable, but is not the type variable.
        ("u.sortedDays().take(u.day())", OBJECT),
        // The path needs one type variable of the argument in the place of another one.
        ("u.markedCross().over(u.cross())", OBJECT),
        // The receiver and the argument have equal types, but each has its own capture.
        ("u.num().own(u.num())", OBJECT),
        // No path reaches the bound with the wildcard that a type argument or a step needs.
        ("u.throughRaws().over(u.runBox().get())", OBJECT),
        ("u.innerOfNumber().over(u.runBox().get())", OBJECT),
        // No path makes one type argument a subtype of the other one.
        ("u.num().ext(u.runsList())", OBJECT),
        // A path reaches a wildcard, but that makes no bound of the type argument a subtype.
        ("u.ofText().over(u.values().list())", OBJECT),
        ("u.ofText().over(u.anyRuns())", OBJECT),
        // A bound that only the question about a type argument has reached does not count here.
        ("u.apart().over(u.runsNames())", OBJECT),
        // `Me` is below `Number` only if it is.
        ("u.ofList().over(u.me())", OBJECT),
        // A path leads to the bound, but not to an array of it, or only to one.
        ("u.numObject().arr(new int[0])", OBJECT),
        ("u.num().over(new String[0])", OBJECT),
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
        // No unchecked conversion leads from an array to a class.
        ("u.aboveBelowOver().over(u.belowOvers())", OBJECT),
        // The path leads to `MidList<Integer>`, which cannot be before the raw type.
        ("u.midLists().over(\"x\")", OBJECT),
        // An `Integer` is a `Number` without the lower bound.
        ("u.plain(u.num().toString().length())", NUMBER),
        // The lower bound is that of another statement.
        ("u.num().toString(); u.plain(\"x\")", OBJECT),
        // A raw type converts in each case, perhaps without an unchecked conversion.
        ("u.rawLists().over(raw)", "LList;"),
    ] {
        select(&library, call, parameters);
    }
    let is_selected = |it: &String| it.contains(&format!("Use.pick:({OBJECT})"));
    for call in [
        // The lower bound is within the declared one.
        "u.both(u.superTexts(), u.pick(\"x\"));",
        // The captures in the body of a loop do not count after it.
        "for (; u == null; u.pick(\"x\")) { u.num(); }",
    ] {
        let found = references(&library, &in_method(call));
        assert!(found.iter().any(is_selected), "{call}: {found:?}");
    }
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
    for argument in [
        // Each conversion of the raw type is unchecked, also the one through the raw bound.
        "raw",
        // Only a path through the raw bound leads to the parameter.
        "\"x\"",
        // The bound of the value has a wildcard, and no path is needed.
        "u.belowAnyList().get()",
    ] {
        let use_of_result = format!("u.rawListsOfObjects().pass({argument}).get().length();");
        let (code, message) = refusal(&library, &in_method(&use_of_result));
        assert_eq!(code, SemanticError, "{message}");
    }
    // The raw type is no subtype of the array, so only an unchecked conversion is left here, too.
    let (code, message) = refusal(
        &library,
        &in_method("u.crossedObjects().pass(raw).get().length();"),
    );
    assert_eq!(code, SemanticError, "{message}");
}

/// The specification leaves open whether these captures count.
#[test]
fn captures_whose_effect_is_open_do_not_count() {
    let (_root, library) = library();
    let is_selected = |it: &String| it.contains(&format!("Use.pick:({OBJECT})"));
    for body in [
        // The type with the wildcard does not depend on the call inside the expression.
        "u.textNums()[u.pick(\"x\").hashCode()].get();",
        // It is in the code around the statement with the selection.
        "u.both(u.num(), new Object() { { u.pick(\"x\"); } });",
        "for (Object o = u.num(); u == null; ) { u.pick(\"x\"); }",
        "u.both(u.num(), new Object() { Object f = u.pick(\"x\"); });",
        // The statement in the class body ends before the expression around it goes on.
        "u.both(new Object() { { u.pick(\"x\"); } }, u.num());",
        // It is in a field initializer that is over.
        "u.both(new Object() { Object f = u.num(); }, u.pick(\"x\"));",
        // The expression of a rule counts like a statement in the `switch`.
        "switch (u.num().hashCode()) { default -> u.pick(\"x\"); }",
    ] {
        let found = references_of_classes(&library, &in_method(body));
        assert!(found.iter().any(is_selected), "{body}: {found:?}");
    }
}

#[test]
fn a_lower_bound_decides_which_result_takes_the_place_of_others() {
    let (_root, library) = library();
    for (call, method) in [
        ("u.getAny().w();", "w:()LArray;"),
        // `List<String>` is a subtype of the raw `Array` here, and not the other way round.
        ("u.getBoth().w();", "w:()LList;"),
        (
            "u.getBoth().w().get().length();",
            "java/lang/String.length:()I",
        ),
        // `List<String>` is not below the lower bound `List<Integer>`, so no result is a subtype of
        // the other one, and the raw `Array` converts to `List<String>`.
        ("u.getOther().w();", "w:()LArray;"),
        // The type variable with the bound `Integer` is below the one with that lower bound.
        (
            "u.getParts().w().intValue();",
            "java/lang/Integer.intValue:()I",
        ),
        // `Number` and `Integer` are subtypes of each other, and the class of one tells it.
        ("u.getNumbers().w();", "w:()Ljava/lang/Integer;"),
        // Lower bounds make the raw `Array` and `List<String>` subtypes of each other. The classes
        // tell neither, so either one can be chosen.
        ("u.getEither().w();", "w:()LList;"),
        // The raw `Shapes` converts to `List<String>`. `Shape` is no subtype of `Shapes`, so it does
        // not matter that a lower bound leads from it to `List`.
        ("u.shapeFirst().w();", "w:()LShapes;"),
        // The raw `List` and `List<String>` are subtypes of each other here.
        (
            "u.getTexts().w().get().length();",
            "java/lang/String.length:()I",
        ),
    ] {
        let found = references(&library, &in_method(call));
        let last = found.last().unwrap();
        assert!(last.contains(method), "{call}: {last}");
    }
    for call in [
        // The lower bound of another type variable leads from the bound of one result to that of the
        // other one, but not to its type variable.
        "u.getApart().w();",
        // A type variable is not raw, although its bound is.
        "u.getVariable().w();",
    ] {
        let (code, message) = refusal(&library, &in_method(call));
        assert_eq!(code, SemanticError, "{call}: {message}");
        assert!(message.contains("is ambiguous"), "{call}: {message}");
    }
    for call in [
        // It is not known whether `List<String>` is below the lower bound.
        "u.getOpen().w();",
        // The raw `Array` and `Small` are subtypes of each other and convert to `List<String>`.
        "u.getThree().w();",
        // `Integer` is below the raw `Array` only through the lower bound, and is not raw itself.
        "u.getMixed().w();",
    ] {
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
        let found = references_of_classes(&library, &source);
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
