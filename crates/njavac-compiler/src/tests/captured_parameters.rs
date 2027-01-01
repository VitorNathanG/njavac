//! Calls of methods with a parameter whose type is a type variable of a capture (JLS 25 §4.5.2,
//! §5.1.10, §15.12.2), or an array of one.

use super::class_path::{compile, references};
use super::decode_full_class;
use super::library_members::refusal;
use super::library_rules::references_and_arrays;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface Coll = <E:{O}>{O}
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
    class Names : - List = {O}LList<{S}>;
    class RawNames : Names List
    interface Cmp = <T:{O}>{O}
    interface Runs
    package interface p/Hidden
    interface p/OfHidden = <T::Lp/Hidden;>{O}
      abstract varargs none([Lp/Hidden;)V = ([TT;)V
      abstract one(Lp/Hidden;)V = (TT;)V
    interface ObjectRuns = <T:{O}:LRuns;>{O}
      abstract varargs any([{O})V = ([TT;)V
    interface ObjectHidden = <T:{O}:Lp/Hidden;>{O}
      abstract varargs any([{O})V = ([TT;)V
    interface OfList = <T::LList<{S}>;>{O}
      abstract varargs any([LList;)V = ([TT;)V
    interface OfRuns = <T::LRuns;>{O}
      abstract varargs none([LRuns;)V = ([TT;)V
    class Box = <T:{O}>{O}
      get(){O} = ()TT;
      set({O})V = (TT;)V
      array([{O})V = ([TT;)V
      deep([[{O})V = ([[TT;)V
      varargs any([{O})V = ([TT;)V
      varargs arrays([[{O})V = ([[TT;)V
      num({O})V = (TT;)V
      num(J)V
      wide({O})V = (TT;)V
      wide(Ljava/lang/Number;)V
      exact({O})V = (TT;)V
      exact({I})V
      some([{O})V = ([TT;)V
      some({O})V
      varargs own({O})V = (TT;)V
      varargs own([{O})V = ([TT;)V
      varargs all([{O})V = ([TT;)V
      varargs all([Ljava/lang/Number;)V
      mixed({O}{O})V = (TT;TT;)V
      mixed(J{O})V = (JTT;)V
      beside({O})V = (TT;)V
      beside(LCmp;)V
      sup()LBox; = ()LBox<-TT;>;
      supArray()LBox; = ()LBox<-[TT;>;
      supNum()LNum; = ()LNum<-TT;>;
    class NumBox : Box = <U:Ljava/lang/Number;>LBox<TU;>;
    class Rows : Box = <U:{O}>LBox<[TU;>;
    interface PutOf = <T:{O}>{O}
      abstract put({O})V = (TT;)V
    interface AlsoPut = <T:{O}>{O}
      abstract put({O})V = (TT;)V
    interface Puts : - PutOf AlsoPut = <T:{O}>{O}LPutOf<TT;>;LAlsoPut<TT;>;
    class Num = <T:Ljava/lang/Number;>{O}
      set(Ljava/lang/Number;)V = (TT;)V
      varargs any([Ljava/lang/Number;)V = ([TT;)V
    class Sorted = <T::LCmp<TT;>;>{O}
      set(LCmp;)V = (TT;)V
      varargs any([LCmp;)V = ([TT;)V
    class Lists = <T::LList<{S}>;>{O}
      set(LList;)LList; = (TT;)LList<{S}>;
    class Three = <A:{O}B:TA;D:TB;>{O}
      up([{O}{O})V = ([TA;{O})V
      up([{O}{S})V = ([TD;{S})V
      varargs last([{O})V = ([TB;)V
      cross({O}{S})V = (TA;{S})V
      cross({O}{O})V = (TB;{O})V
    abstract class Halves = <A:{O}B:Ljava/lang/Number;>{O}
      one({O})V = (TA;)V
      abstract one(Ljava/lang/Number;)V = (TB;)V
    class HalvesOf = <T:Ljava/lang/Number;>{O}
      get()LHalves; = ()LHalves<TT;TT;>;
    class Pair = <A:{O}B:Ljava/lang/Number;>{O}
      m({O})V = (TA;)V
      m(Ljava/lang/Number;)V = (TB;)V
      ofSecond()LBox; = ()LBox<-TB;>;
    class Day : - Cmp = {O}LCmp<LDay;>;
    class Late : Day
    class Order = <T::LCmp<TT;>;>{O}
      field v LCmp; = TT;
      get()LCmp; = ()TT;
      put(LCmp;)V = (TT;)V
      put({O})V
      same(LCmp;)V = (LCmp<TT;>;)V
      same({O})V
      below(LCmp;)V = (LCmp<-TT;>;)V
      below({O})V
      peers()LPeers; = ()LPeers<-TT;>;
      upper()LOrder; = ()LOrder<-TT;>;
    class Peers = <W:{O}>{O}
      with(LCmp;)V = (LCmp<+TW;>;)V
      with({O})V
    class Wide = <T::LCmp<-TT;>;>{O}
      put(LCmp;)V = (TT;)V
      put({O})V
    class Chain = <A:TB;B::LCmp<TB;>;>{O}
      below(LCmp;)V = (LCmp<-TA;>;)V
      below({O})V
    class Beside = <A:{O}B::LCmp<TB;>;>{O}
      put(LCmp;)V = (TB;)V
      put({O})V
    class Overloads = <T:Ljava/lang/Number;>{O}
      text(Ljava/lang/Number;)V = (TT;)V
      text({S})V
      object(Ljava/lang/Number;)V = (TT;)V
      object({O})V
    class Use
      overloads()LOverloads; = ()LOverloads<-{S}>;
      day()LDay;
      late()LLate;
      order()LOrder; = ()LOrder<-LDay;>;
      orderLate()LOrder; = ()LOrder<-LLate;>;
      wideLate()LWide; = ()LWide<-LLate;>;
      chain()LChain; = ()LChain<*-LDay;>;
      beside()LBeside; = ()LBeside<*-LDay;>;
      sup()LBox; = ()LBox<-{I}>;
      ext()LBox; = ()LBox<+Ljava/lang/Number;>;
      ints()LBox; = ()LBox<+{I}>;
      any()LBox; = ()LBox<*>;
      object()LBox; = ()LBox<-{O}>;
      strings()LBox; = ()LBox<-LList<{S}>;>;
      supInts()LBox; = ()LBox<-[I>;
      gone()LBox; = ()LBox<-LGone;>;
      rows()LRows; = ()LRows<-{I}>;
      puts()LPuts; = ()LPuts<-{I}>;
      num()LNum; = ()LNum<*>;
      numCmp()LNum; = ()LNum<+LCmp<*>;>;
      numInt()LNum; = ()LNum<+{I}>;
      numSup()LNum; = ()LNum<-{I}>;
      numText()LNum; = ()LNum<-{S}>;
      sorted()LSorted; = ()LSorted<+LRuns;>;
      rawNames()LLists; = ()LLists<-LRawNames;>;
      three()LThree; = ()LThree<***>;
      threeInts()LThree; = ()LThree<+{I}**>;
      pair()LPair; = ()LPair<**>;
      pairSup()LPair; = ()LPair<-Ljava/lang/Number;-{I}>;
      objectRuns()LObjectRuns; = ()LObjectRuns<*>;
      cmpObjectRuns()LObjectRuns; = ()LObjectRuns<+LCmp<*>;>;
      objectHidden()LObjectHidden; = ()LObjectHidden<*>;
      ofList()LOfList; = ()LOfList<+LColl<{S}>;>;
      ofListObject()LOfList; = ()LOfList<+{O}>;
      numBox()LNumBox; = ()LNumBox<-{I}>;
      intBox()LBox; = ()LBox<{I}>;
      halvesOf()LHalvesOf; = ()LHalvesOf<*>;
      hidden()Lp/OfHidden; = ()Lp/OfHidden<+LRuns;>;
      ownHidden()Lp/OfHidden; = ()Lp/OfHidden<*>;
      hiddenRuns()LOfRuns; = ()LOfRuns<+Lp/Hidden;>;
      strs()LList; = ()LList<{S}>;
      strsArray()[LList; = ()[LList<{S}>;";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ void f(Use u, List raw, List[] raws, boolean c, Integer integer, \
         Number number, Object object, byte small, Names names, RawNames rawNames) {{ {code} }} }}"
    )
}

/// Check that each call selects the method with these parameters.
fn select(library: &Library, rows: &[(&str, &str)]) {
    for (call, parameters) in rows {
        let found = references(library, &in_method(&format!("{call};")));
        let last = found.last().unwrap();
        assert!(last.contains(&format!("({parameters})")), "{call}: {last}");
    }
}

fn refuse(library: &Library, code: DiagnosticCode, message: &str, calls: &[&str]) {
    for call in calls {
        let found = refusal(library, &in_method(&format!("{call};")));
        assert_eq!(found.0, code, "{call}: {}", found.1);
        assert!(found.1.contains(message), "{call}: {}", found.1);
    }
}

const OBJECT: &str = "Ljava/lang/Object;";

#[test]
fn an_argument_converts_to_the_lower_bound() {
    let (_root, library) = library();
    select(
        &library,
        &[
            ("u.sup().set(5)", OBJECT),
            ("u.sup().set(integer)", OBJECT),
            ("u.sup().set(null)", OBJECT),
            ("u.sup().set(c ? 5 : null)", OBJECT),
            // The value of another type variable counts by its bounds.
            ("u.sup().set(u.ints().get())", OBJECT),
            ("u.ext().set(null)", OBJECT),
            ("u.any().set(null)", OBJECT),
            ("u.numSup().set(integer)", "Ljava/lang/Number;"),
            // The lower bound `String` is not within the bound `Number`.
            ("u.numText().set(\"a\")", "Ljava/lang/Number;"),
            ("u.overloads().text(\"a\")", "Ljava/lang/String;"),
            ("u.overloads().object(\"a\")", "Ljava/lang/Number;"),
            ("u.strings().set(u.strs())", OBJECT),
            ("u.strings().set(names)", OBJECT),
            ("u.sup().array(new Integer[0])", "[Ljava/lang/Object;"),
            ("u.sup().deep(new Integer[0][0])", "[[Ljava/lang/Object;"),
            ("u.ext().array(null)", "[Ljava/lang/Object;"),
            ("u.supInts().set(new int[0])", OBJECT),
            ("u.supInts().array(new int[0][0])", "[Ljava/lang/Object;"),
            // The conversion is not unchecked, so the result keeps its type arguments.
            ("u.strings().set(u.rawNames().set(rawNames))", OBJECT),
            // One type parameter gives two methods one signature.
            ("u.puts().put(5)", OBJECT),
            // Two type parameters with other bounds do, and one of the methods is concrete.
            ("u.halvesOf().get().one(null)", OBJECT),
        ],
    );
    refuse(
        &library,
        SemanticError,
        "no suitable overload found",
        &[
            "u.sup().set(object)",
            "u.sup().set(u.any().get())",
            "u.sup().set(c ? integer : object)",
            "u.sup().set(small)",
            "u.numSup().set(number)",
            "u.numText().set(5)",
            "u.ext().set(5)",
            "u.ext().set(u.ext().get())",
            "u.any().set(object)",
            // An unchecked conversion gives no subtype of the type variable.
            "u.strings().set(raw)",
            "u.strings().set(c ? raw : u.strs())",
            "u.sup().array(new Object[0])",
            "u.sup().array(new int[0])",
            "u.ext().array(new Integer[0])",
            "u.supInts().set(new long[0])",
        ],
    );
}

#[test]
fn a_type_variable_is_compared_by_its_bounds_with_other_parameters() {
    let (_root, library) = library();
    let number = "Ljava/lang/Number;";
    select(
        &library,
        &[
            ("u.sup().num(5)", "J"),
            ("u.sup().num(integer)", OBJECT),
            ("u.ext().wide(null)", OBJECT),
            ("u.ext().wide(5)", number),
            ("u.sup().exact(integer)", "Ljava/lang/Integer;"),
            ("u.ints().exact(null)", OBJECT),
            ("u.sup().some(null)", "[Ljava/lang/Object;"),
            ("u.object().own(null)", "[Ljava/lang/Object;"),
            ("u.ext().all(null, null)", "[Ljava/lang/Object;"),
            // The bound of a type variable is another one, whose bound is the third one.
            (
                "u.three().up(null, null)",
                "[Ljava/lang/Object;Ljava/lang/String;",
            ),
            ("u.pairSup().m(5)", number),
        ],
    );
    refuse(
        &library,
        SemanticError,
        "is ambiguous",
        &[
            "u.sup().wide(integer)",
            "u.ext().beside(null)",
            "u.any().own(null)",
            // Both apply by boxing, and no conversion goes between the first parameters.
            "u.sup().mixed(5, 5)",
            "u.sup().all(5, 6)",
            "u.three().cross(null, null)",
            "u.pair().m(null)",
        ],
    );
}

#[test]
fn a_call_with_variable_arity_creates_an_array_of_the_erased_type_variable() {
    let (_root, library) = library();
    for (call, created) in [
        ("u.sup().any(5)", "java/lang/Object"),
        ("u.num().any()", "java/lang/Number"),
        ("u.numCmp().any()", "java/lang/Number"),
        // The bound is that of another type variable.
        ("u.threeInts().last()", "java/lang/Integer"),
        ("u.numInt().any()", "java/lang/Integer"),
        // The bound of the wildcard comes before that of the type parameter.
        ("u.sorted().any()", "Runs"),
        // The leftmost bound counts, also if another one is a subtype of it.
        ("u.objectRuns().any()", "java/lang/Object"),
        ("u.objectHidden().any()", "java/lang/Object"),
        ("u.cmpObjectRuns().any()", "Cmp"),
        ("u.ofList().any()", "Coll"),
        // `? extends Object` is `?`.
        ("u.ofListObject().any()", "List"),
        (
            "u.sup().arrays(new Integer[0], null)",
            "[Ljava/lang/Object;",
        ),
        ("u.rows().any(new Integer[0], null)", "[Ljava/lang/Object;"),
        ("u.sup().any(5, c ? 6 : null)", "java/lang/Object"),
    ] {
        let units = compile(&library, &[&in_method(&format!("{call};"))]).unwrap();
        let class = decode_full_class(&units[0].classes[0].bytes);
        let method = class.methods.iter().find(|it| it.name == "f").unwrap();
        let found = references_and_arrays(&class, method);
        let expected = format!("anewarray {created}");
        assert!(found.contains(&expected), "{call}: {found:?}");
    }
    refuse(
        &library,
        SemanticError,
        "the element type `p.Hidden` for method `none` is not accessible",
        // The second one has two interfaces as bounds.
        &["u.ownHidden().none()", "u.hiddenRuns().none()"],
    );
    select(&library, &[("u.hidden().one(null)", "Lp/Hidden;")]);
}

#[test]
fn a_value_is_checked_against_the_erased_type_variable() {
    let (_root, library) = library();
    for call in ["set", "any"] {
        let found = references(
            &library,
            &in_method(&format!("u.numBox().{call}(u.intBox().get());")),
        );
        let expected = "checkcast java/lang/Number".to_owned();
        assert!(found.contains(&expected), "{call}: {found:?}");
    }
}

#[test]
fn a_lower_bound_can_be_a_type_variable() {
    let (_root, library) = library();
    select(
        &library,
        &[
            // The type variable below the parameter has no lower bound itself.
            ("u.ext().sup().set(null)", OBJECT),
            ("u.ext().supArray().set(null)", OBJECT),
            ("u.ext().sup().wide(integer)", "Ljava/lang/Number;"),
            // It has one, which each step leads to.
            ("u.sup().sup().set(5)", OBJECT),
            // Only the second type argument has it.
            ("u.pairSup().ofSecond().set(integer)", OBJECT),
            // The class file of the lower bound of the other type variable is missing.
            ("u.gone().sup().set(null)", OBJECT),
            ("u.sup().sup().sup().set(integer)", OBJECT),
            ("u.sup().sup().array(new Integer[0])", "[Ljava/lang/Object;"),
            ("u.sup().supArray().set(new Integer[0])", OBJECT),
            (
                "u.sup().supArray().supArray().set(new Integer[0][])",
                OBJECT,
            ),
            // The lower bound of the other type variable is outside the declared bound.
            ("u.strings().supNum().set(names)", "Ljava/lang/Number;"),
        ],
    );
    refuse(
        &library,
        SemanticError,
        "no suitable overload found for method `set`",
        &[
            "u.ext().sup().set(integer)",
            "u.ext().sup().set(u.ext().get())",
            "u.sup().sup().set(object)",
            "u.sup().sup().set(u.sup().get())",
            "u.sup().supArray().set(integer)",
            "u.sup().supArray().set(new Object[0])",
            "u.sup().supArray().supArray().set(new Integer[0])",
            "u.strings().supNum().set(integer)",
            "u.pairSup().ofSecond().set(number)",
        ],
    );
}

#[test]
fn parameters_with_unknown_bounds_are_refused() {
    let (_root, library) = library();
    refuse(
        &library,
        UnsupportedSemantic,
        "a lower bound whose effect is not known in a call of method",
        &["u.gone().sup().set(integer)"],
    );
    refuse(
        &library,
        UnsupportedSemantic,
        "a type argument whose effect is not known in a call of method",
        // The value can have a raw type.
        &["u.strings().set((c ? raws : u.strsArray())[0])"],
    );
}

#[test]
fn a_lower_bound_counts_beside_a_bound_that_mentions_a_type_variable() {
    let (_root, library) = library();
    let own = "LCmp;";
    select(
        &library,
        &[
            ("u.order().put(u.day())", own),
            ("u.order().put(u.late())", own),
            ("u.order().put(null)", own),
            ("u.order().put(integer)", OBJECT),
            // The value has another type variable, whose bounds are not below the lower bound.
            ("u.order().put(u.order().get())", OBJECT),
            ("u.wideLate().put(u.late())", own),
            ("u.beside().put(u.day())", own),
            // Only a subclass of the lower bound has the bounds of the type variable.
            ("u.orderLate().same(u.day())", OBJECT),
            // The argument is a subtype of the type variable, and so of its bounds.
            ("u.orderLate().same(u.late())", own),
            ("u.order().below(u.late())", own),
            // It is a `Cmp` of the second type variable, which is above the first one.
            ("u.chain().below(u.day())", own),
            // The type variable is in the capture of the receiver.
            ("u.orderLate().peers().with(u.late())", own),
            ("u.orderLate().peers().with(u.day())", OBJECT),
        ],
    );
    for code in [
        "Cmp value = u.order().get();",
        "Cmp value = u.order().v;",
        "u.order().v = u.late();",
        "u.order().v = null;",
        // The lower bound mentions a type variable.
        "Cmp value = u.order().upper().get();",
    ] {
        references(&library, &in_method(code));
    }
    let (code, message) = refusal(&library, &in_method("u.order().v = integer;"));
    assert_eq!(code, SemanticError, "{message}");
}

/// Interfaces whose methods have signatures of which one can be the erasure of the other.
const INHERITED: &str = "
    class Wide : java/lang/Exception
    class Narrow : Wide
    interface List = <E:{O}>{O}
      abstract get(){O} = ()TE;
    interface PutOf = <T:{O}>{O}
      abstract put({O})V throws Narrow = (TT;)V
    interface PutObject
      abstract put({O})V throws Wide
      abstract put(J)V
    interface AlsoPut = <T:{O}>{O}
      abstract put({O})V throws Wide = (TT;)V
    interface Three : - PutOf PutObject AlsoPut = <T:{O}>{O}LPutOf<TT;>;LPutObject;LAlsoPut<TT;>;
    interface NumOf = <T:Ljava/lang/Number;>{O}
      abstract num(Ljava/lang/Number;)V = (TT;)V
    interface NumNumber
      abstract num(Ljava/lang/Number;)V
      abstract put(Ljava/lang/Number;)V
    interface Num : - NumOf NumNumber PutOf = <T:Ljava/lang/Number;>{O}LNumOf<TT;>;LNumNumber;LPutOf<TT;>;
    interface ArrayOf = <T:{O}>{O}
      abstract array([{O})V = ([TT;)V
      abstract varargs any([{O})V = ([TT;)V
    interface ArrayObject
      abstract array([{O})V
      abstract varargs any([{O})V
    interface Arrays : - ArrayOf ArrayObject = <T:{O}>{O}LArrayOf<TT;>;LArrayObject;
    abstract class Concrete = <T:{O}U:{O}>{O}
      m({O}{O})V = (TT;TU;)V
      abstract m({O}{S})V
    interface One = <T:{O}>{O}
      abstract one({O})V = (TT;)V
      abstract two({O}{O})V = (TT;TT;)V
      abstract text({O}LList;)V = (TT;LList<{S}>;)V
    interface OneObject = <T:{O}>{O}
      abstract one({O})V
      abstract two({O}{O})V = (TT;{O})V
      abstract text({O}LList;)V = ({O}LList<{S}>;)V
    interface Other = <T:{O}>{O}
      abstract one({O})V = (TT;)V
    interface Ones : - One Other OneObject = <A:{O}B:{O}>{O}LOne<TA;>;LOther<TB;>;LOneObject<TA;>;
    interface ListOf = <T::LList<{S}>;>{O}
      abstract list(LList;)V = (TT;)V
    interface ListText
      abstract list(LList;)V = (LList<{S}>;)V
    interface Lists : - ListOf ListText = <T::LList<{S}>;>{O}LListOf<TT;>;LListText;
    interface ResultOf = <T:{O}>{O}
      abstract narrow({O}){S} = (TT;){S}
      abstract wide({O}){O} = (TT;){O}
      abstract raw({O})LList; = (TT;)LList<{S}>;
      abstract same({O}){O} = (TT;)TT;
    interface ResultObject
      abstract narrow({O}){O}
      abstract wide({O}){S}
      abstract raw({O})LList;
      abstract same({O}){O}
    interface PickOf = <T:{O}U:{O}>{O}
      abstract same({O}){O} = (TT;)TU;
    interface Picks : - PickOf ResultObject = <T:{O}U:{O}>{O}LPickOf<TT;TU;>;LResultObject;
    interface PickAny = <V:{O}>{O}
      abstract same({O}){O} = ({O})TV;
    interface TwoPicks : - PickOf PickAny = <T:{O}U:{O}V:{O}>{O}LPickOf<TT;TU;>;LPickAny<TV;>;
    interface Results : - ResultOf ResultObject = <T:{O}>{O}LResultOf<TT;>;LResultObject;
    class Use
      three()LThree; = ()LThree<-{O}>;
      num()LNum; = ()LNum<-Ljava/lang/Number;>;
      arrays()LArrays; = ()LArrays<-{O}>;
      concrete()LConcrete; = ()LConcrete<-{O}{S}>;
      ones()LOnes; = ()LOnes<-{O}-{O}>;
      lists()LLists; = ()LLists<-LList<{S}>;>;
      strings()LList; = ()LList<{S}>;
      twoPicks()LTwoPicks; = ()LTwoPicks<-{O}**>;
      picks()LPicks; = ()LPicks<-{O}*>;
      results()LResults; = ()LResults<-{O}>;";

#[test]
fn a_call_that_fits_override_equivalent_signatures_selects_one_or_is_ambiguous() {
    let (_root, library) = class_path(INHERITED);
    let method = |code: &str| {
        format!(
            "class X {{ void o(Object o) {{}} void o(String s) {{}} \
             void f(Use u) throws Narrow {{ {code} }} }}"
        )
    };
    for (code, descriptor) in [
        // The call throws only what each of the methods permits.
        ("u.three().put(\"\");", "(Ljava/lang/Object;)V"),
        ("u.num().num(null);", "(Ljava/lang/Number;)V"),
        ("u.arrays().array(null);", "([Ljava/lang/Object;)V"),
        ("u.arrays().any(\"\", 1);", "([Ljava/lang/Object;)V"),
        // The only concrete method counts, whatever its descriptor is.
        (
            "u.concrete().m(1, \"\");",
            "(Ljava/lang/Object;Ljava/lang/Object;)V",
        ),
        ("o(u.results().wide(1));", "(Ljava/lang/String;)V"),
        // `Object` is the lower bound of the other result.
        (
            "u.results().same(1);",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        // Only the signature with `Object` is a subsignature of the other one.
        ("o(u.results().raw(1).get());", "(Ljava/lang/Object;)V"),
    ] {
        let found = references(&library, &method(code));
        let last = found.last().unwrap();
        assert!(last.ends_with(descriptor), "{code}: {last}");
    }
    // Neither type variable is below the other one or is an erasure.
    let (code, message) = refusal(&library, &method("u.twoPicks().same(1);"));
    assert_eq!(code, SemanticError, "{message}");
    assert!(message.contains("is ambiguous"), "{message}");
    // `Object` is not below the other result `U`, but it is the erasure of it.
    let (code, message) = refusal(&library, &method("u.picks().same(1);"));
    assert_eq!(code, UnsupportedSemantic, "{message}");
    assert!(
        message.contains("several methods with equivalent"),
        "{message}"
    );
    for call in [
        // The descriptors differ.
        "num().put(null)",
        // Two of the three signatures have different type variables.
        "ones().one(null)",
        // Only one parameter has the erasure of the other one.
        "ones().two(null, null)",
        // The second parameter does not have the erasure of the other one.
        "ones().text(null, null)",
        // The erasure of the type variable is the raw type.
        "lists().list(u.strings())",
        // The other signature is no subsignature, and `Object` cannot take the place of `String`.
        "results().narrow(1)",
    ] {
        let (code, message) = refusal(&library, &method(&format!("u.{call};")));
        assert_eq!(code, SemanticError, "{call}: {message}");
        assert!(message.contains("is ambiguous"), "{call}: {message}");
    }
}
