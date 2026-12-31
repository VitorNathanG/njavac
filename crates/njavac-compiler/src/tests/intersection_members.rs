//! The members of a value whose type is a type variable with several bounds (JLS 25 §4.4, §4.9). The
//! bounds have type arguments.

use super::class_path::{library_failure, references};
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::class_path;

const CLASSES: &str = "
    interface Coll = <E:{O}>{O}
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
    interface Cmp = <T:{O}>{O}
    interface Runs
    class Top = <T:{O}>{O}
      field v {O} = TT;
      first(){O} = ()TT;
      put({O})V = (TT;)V
      own({O}){S}
      over(Ljava/lang/Number;){S}
      runs(LRuns;){S}
    interface Of = <T:{O}>{O}
      abstract second(){O} = ()TT;
      abstract sink({O})V = (TT;)V
      abstract all()LList; = ()LList<TT;>;
      abstract eat(LList;)V = (LList<TT;>;)V
      abstract two(LColl;)V = (LColl<TT;>;)V
      abstract two(LList;)V = (LList<TT;>;)V
      runs({O}){O} = (TT;){O}
      own({O}){O} = (TT;){O}
    interface Mix = <A:{O}B:{O}>{O}
      abstract mix({O}{O})V = (TA;TB;)V
    interface OfNumber = <T:Ljava/lang/Number;>{O}
      own(Ljava/lang/Number;){O} = (TT;){O}
      over(Ljava/lang/Number;){O} = (TT;){O}
      abstract size()I
    interface OfSeveral = <T:{O}:LCmp<TT;>;>{O}
      runs({O}){O} = (TT;){O}
    interface Par = <A:{O}B:TA;>{O}
      abstract a(){O} = ()TA;
      runs({O}){O} = (TB;){O}
    interface Common = <T:{O}>{O}
      abstract item(){O} = ()TT;
    interface Left : - Common = <T:{O}>{O}LCommon<TT;>;
    interface Right : - Common = <T:{O}>{O}LCommon<TT;>;
    class Hold = <X:LTop<{I}>;>{O}
      get()LTop; = ()TX;
    class HoldAny = <X:LTop<+Ljava/lang/Number;>;>{O}
      get()LTop; = ()TX;
    class HoldLeft = <X::LLeft<{S}>;>{O}
      get()LLeft; = ()TX;
    class Use
      exact()LHold; = ()LHold<+LOf<{S}>;>;
      raw()LHold; = ()LHold<+LOf;>;
      wild()LHoldAny; = ()LHoldAny<+LOf<+LRuns;>;>;
      mix()LHold; = ()LHold<+LMix<{S}*>;>;
      above()LHold; = ()LHold<+LOfNumber<-{I}>;>;
      other()LHold; = ()LHold<+LOfNumber<+LRuns;>;>;
      gone()LHold; = ()LHold<+LOfNumber<+LGone;>;>;
      several()LHold; = ()LHold<+LOfSeveral<+LRuns;>;>;
      par()LHold; = ()LHold<+LPar<LRuns;*>;>;
      shared()LHoldLeft; = ()LHoldLeft<+LRight<{S}>;>;";

fn in_method(code: &str) -> String {
    format!(
        "class X {{ void o(Object o) {{}} void o(String s) {{}} void o(Integer i) {{}} \
         void o(Number n) {{}} void o(Runs r) {{}} void f(Use u, List list) {{ {code}; }} }}"
    )
}

#[test]
fn the_members_have_the_type_arguments_of_the_bounds() {
    let (_root, library) = class_path(CLASSES);
    for (code, descriptor) in [
        ("o(u.exact().get().first())", "(Ljava/lang/Integer;)V"),
        ("o(u.exact().get().v)", "(Ljava/lang/Integer;)V"),
        ("o(u.exact().get().second())", "(Ljava/lang/String;)V"),
        ("u.exact().get().sink(\"\")", "(Ljava/lang/Object;)V"),
        ("u.exact().get().eat(u.exact().get().all())", "(LList;)V"),
        // Each bound has its own type variable.
        ("o(u.wild().get().first())", "(Ljava/lang/Number;)V"),
        ("o(u.wild().get().second())", "(LRuns;)V"),
        ("u.wild().get().sink(null)", "(Ljava/lang/Object;)V"),
        // Both candidates have the type variable of one capture.
        ("u.wild().get().two(list)", "(LList;)V"),
        // The second type variable has no known erasure.
        ("o(u.par().get().a())", "(LRuns;)V"),
        (
            "u.mix().get().mix(\"\", null)",
            "(Ljava/lang/Object;Ljava/lang/Object;)V",
        ),
        // The members of a raw type are erased, but not those of the other bound.
        ("o(u.raw().get().second())", "(Ljava/lang/Object;)V"),
        ("u.raw().get().sink(1)", "(Ljava/lang/Object;)V"),
        ("o(u.raw().get().first())", "(Ljava/lang/Integer;)V"),
        // Both bounds give their common supertype the same type argument.
        ("o(u.shared().get().item())", "(Ljava/lang/String;)V"),
    ] {
        let found = references(&library, &in_method(code));
        let last = found.last().unwrap();
        assert!(last.ends_with(descriptor), "{code}: {last}");
    }
    for (code, message) in [
        ("u.exact().get().put(\"\")", "no suitable overload"),
        ("u.exact().get().v = \"\"", "cannot assign"),
        ("u.exact().get().sink(1)", "no suitable overload"),
        ("u.wild().get().sink(\"\")", "no suitable overload"),
        ("u.mix().get().mix(\"\", \"\")", "no suitable overload"),
        // Each selection has type variables of its own.
        (
            "u.wild().get().eat(u.wild().get().all())",
            "no suitable overload",
        ),
    ] {
        let (found, text) = refusal(&library, &in_method(code));
        assert_eq!(found, SemanticError, "{code}: {text}");
        assert!(text.contains(message), "{code}: {text}");
    }
}

#[test]
fn a_method_of_the_class_replaces_one_with_the_same_erased_signature() {
    let (_root, library) = class_path(CLASSES);
    for (code, descriptor) in [
        // The type variable has the erasure `Number`.
        ("o(u.above().get().over(1))", "(Ljava/lang/String;)V"),
        ("o(u.above().get().own(1))", "(Ljava/lang/Object;)V"),
        // It has the erasure `Runs`.
        ("o(u.wild().get().runs(null))", "(Ljava/lang/String;)V"),
        // A type argument is not erased.
        ("o(u.exact().get().own(\"\"))", "(Ljava/lang/Object;)V"),
        // The bound of the wildcard has no class file, but the method does not need it.
        ("o(u.gone().get().size())", "(Ljava/lang/Integer;)V"),
    ] {
        let found = references(&library, &in_method(code));
        let last = found.last().unwrap();
        assert!(last.ends_with(descriptor), "{code}: {last}");
    }
    for call in [
        // The bound of the wildcard is no subtype of each bound of the type parameter.
        "other().get().over(null)",
        "several().get().runs(null)",
        "gone().get().over(null)",
        // The bound of the type parameter is another one.
        "par().get().runs(null)",
    ] {
        let (code, message) = refusal(&library, &in_method(&format!("u.{call}")));
        assert_eq!(code, UnsupportedSemantic, "{call}: {message}");
        let cause = "depend on a type argument whose effect is not known is unsupported";
        assert!(message.ends_with(cause), "{call}: {message}");
    }
}

#[test]
fn a_bound_that_names_its_own_variable_adds_no_members() {
    let (_root, library) = class_path(
        "interface Cmp = <T:{O}>{O}
           over({O}){S} = (TT;){S}
           me(){O} = ()TT;
         class Own : - Cmp = {O}LCmp<LOwn;>;
           over(LOwn;){S}
           own()I
         class Raw : - Cmp
           raw()I
         interface Mine : - Cmp = {O}LCmp<LMine;>;
           mine(){S}
         class Gen : - Cmp = <X:{O}>{O}LCmp<LGen<TX;>;>;
           item(){O} = ()TX;
         interface Text : - Cmp = {O}LCmp<{S}>;
         interface Runs
         class Late = <T::LCmp<TT;>;:LMine;>{O}
           get()LCmp; = ()TT;
         class Fix : - Cmp = <X:{O}>{O}LCmp<LFix<*>;>;
         interface Items = <E:{O}>{O}
         class Listed : - Cmp Items = {O}LCmp<LListed;>;LItems<LItems<*>;>;
           listed()I
         class WithExact = <T::LCmp<TT;>;:LItems<LItems<*>;>;>{O}
           get()LCmp; = ()TT;
         class WithAny = <T::LCmp<TT;>;:LItems<*>;>{O}
           get()LCmp; = ()TT;
         class Beside = <T::LCmp<TT;>;U::LCmp<LOwn;>;>{O}
           get()LCmp; = ()TT;
         class WithItems = <T::LCmp<TT;>;U::LItems<*>;>{O}
           get()LCmp; = ()TT;
         class Keeper = <S:{O}U::LItems<{S}>;>{O}
           kept()LBeside; = ()LBeside<+TS;*>;
         class Later = <T::LCmp<TT;>;S:{O}>{O}
           link()LLink; = ()LLink<TT;-TS;>;
         class Link = <X:{O}U::LRuns;>{O}
           get(){O} = ()TX;
         class Host = <S::LItems<*>;>{O}
           held()LSelf; = ()LSelf<+TS;>;
         class WithRaw = <T::LCmp<TT;>;:LItems;>{O}
           get()LCmp; = ()TT;
         class Self = <T::LCmp<TT;>;>{O}
           get()LCmp; = ()TT;
           all()[LCmp; = ()[TT;
         class Also = <T::LCmp<TT;>;:LRuns;>{O}
           get()LCmp; = ()TT;
         class OfArray = <T::LCmp<[TT;>;>{O}
           get()LCmp; = ()TT;
         class Texts = <T::LText;>{O}
           get()LText; = ()TT;
         class Compared = <T::Ljava/lang/Comparable<TT;>;>{O}
           get()Ljava/lang/Comparable; = ()TT;
         class Two = <A:LOwn;:LRuns;T::LCmp<TA;>;>{O}
           get()LCmp; = ()TT;
         interface Duo = <A:{O}B:{O}>{O}
           other(){O} = ()TB;
         class Both : - Cmp Duo = {O}LCmp<LBoth;>;LDuo<LBoth;{S}>;
         class Three = <T::LCmp<TT;>;:LDuo<TT;{S}>;>{O}
           get()LCmp; = ()TT;
         class Wrong = <T::LCmp<TT;>;:LDuo<TT;{I}>;>{O}
           get()LCmp; = ()TT;
         class Use
           own()LSelf; = ()LSelf<+LOwn;>;
           fix()LSelf; = ()LSelf<+LFix<*>;>;
           withExact()LWithExact; = ()LWithExact<+LListed;>;
           withAny()LWithAny; = ()LWithAny<+LListed;>;
           later()LLater; = ()LLater<+LOwn;LOwn;>;
           beside()LBeside; = ()LBeside<+LOwn;-LOwn;>;
           withItems()LWithItems; = ()LWithItems<+LListed;-LListed;>;
           keeper()LKeeper; = ()LKeeper<+LOwn;-LOwn;>;
           host()LHost; = ()LHost<+LListed;>;
           withRaw()LWithRaw; = ()LWithRaw<+LListed;>;
           raw()LSelf; = ()LSelf<+LRaw;>;
           late()LLate; = ()LLate<*>;
           generic()LSelf; = ()LSelf<+LGen<{S}>;>;
           also()LAlso; = ()LAlso<+LOwn;>;
           ofArray()LOfArray; = ()LOfArray<+LOwn;>;
           array()LTexts; = ()LTexts<+[LCmp<{S}>;>;
           integer()LCompared; = ()LCompared<+{I}>;
           two()LTwo; = ()LTwo<*+LOwn;>;
           three()LThree; = ()LThree<+LBoth;>;
           wrong()LWrong; = ()LWrong<+LBoth;>;",
    );
    let program = |code: &str| format!("class X {{ void f(Use u) {{ {code} }} }}");
    for (code, expected) in [
        (
            "u.own().get().over(null);",
            &[
                "checkcast Own",
                "virtual Own.over:(LOwn;)Ljava/lang/String;",
            ][..],
        ),
        // The result has the type argument that the subclass gives.
        (
            "u.own().get().me().own();",
            &[
                "checkcast Own",
                "virtual Own.me:()Ljava/lang/Object;",
                "checkcast Own",
                "virtual Own.own:()I",
            ],
        ),
        (
            "u.own().all()[0].own();",
            &["checkcast [LOwn;", "virtual Own.own:()I"],
        ),
        (
            "u.generic().get().me().item().length();",
            &[
                "checkcast Gen",
                "virtual Gen.me:()Ljava/lang/Object;",
                "checkcast Gen",
                "virtual Gen.item:()Ljava/lang/Object;",
                "checkcast java/lang/String",
                "virtual java/lang/String.length:()I",
            ],
        ),
        // The other type variable is above the class, but the class is a subtype of its bound, too.
        (
            "u.beside().get().me().own();",
            &[
                "checkcast Own",
                "virtual Own.me:()Ljava/lang/Object;",
                "checkcast Own",
                "virtual Own.own:()I",
            ],
        ),
        // The class is a subtype of a third bound without a wildcard.
        (
            "u.withExact().get().me().listed();",
            &[
                "checkcast Listed",
                "virtual Listed.me:()Ljava/lang/Object;",
                "checkcast Listed",
                "virtual Listed.listed:()I",
            ],
        ),
        // The bound with the members is the last one, which only a class file can declare.
        (
            "u.late().get().me().mine();",
            &[
                "interface Cmp.me:()Ljava/lang/Object;",
                "checkcast Mine",
                "interface Mine.mine:()Ljava/lang/String;",
            ],
        ),
        // The value has the wrapper class, so it is unboxed.
        (
            "int i = u.integer().get();",
            &[
                "checkcast java/lang/Integer",
                "virtual java/lang/Integer.intValue:()I",
            ],
        ),
        // Two other bounds name the type variable, one with a second type argument.
        (
            "u.three().get().other().length();",
            &[
                "checkcast Both",
                "virtual Both.other:()Ljava/lang/Object;",
                "checkcast java/lang/String",
                "virtual java/lang/String.length:()I",
            ],
        ),
    ] {
        let found = references(&library, &program(code));
        let found: Vec<_> = found
            .iter()
            .filter(|it| {
                !["virtual Use.", ".get:", ".all:"]
                    .iter()
                    .any(|part| it.contains(part))
            })
            .collect();
        assert_eq!(found, expected, "{code}");
    }
    for (code, expected, message) in [
        (
            "u.own().get().over(\"\");",
            SemanticError,
            "no suitable overload",
        ),
        // The type variables of both type parameters are different, so `me()` has two types.
        (
            "u.two().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // `Raw` has no type arguments there.
        (
            "u.raw().get();",
            UnsupportedSemantic,
            "a type argument whose effect is not known",
        ),
        // The second type argument is another class.
        (
            "u.wrong().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // The result `T` of `me()` converts to a `Fix<String>`, but a `Fix<?>` does not.
        (
            "u.fix().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // It converts to an `Items<String>`, too, which a `Listed` does not.
        (
            "u.withAny().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // Through the lower bound `Listed` of the other type variable, `T` is an `Items<?>`.
        (
            "u.withItems().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // The lower bound is in the capture of the type that has the method.
        (
            "u.keeper().kept().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // The type variable with the lower bound is that of a later selection.
        (
            "u.later().link().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // The bound with the wildcard is that of another type variable.
        (
            "u.host().held().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        (
            "u.withRaw().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // `Runs` is one more bound.
        (
            "u.also().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // `me()` gives an array of the type variable there.
        (
            "u.ofArray().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
        // One bound is an array of a supertype of the other one.
        (
            "u.array().get();",
            UnsupportedSemantic,
            "a type without support",
        ),
    ] {
        let (found, text) = refusal(&library, &program(code));
        assert_eq!(found, expected, "{code}: {text}");
        assert!(text.contains(message), "{code}: {text}");
    }
}

#[test]
fn an_intersection_can_have_a_final_class() {
    let (_root, library) = class_path(
        "interface Right
           m(){S}
           size()I
         final class Closed
           size()I
           own()I
         class Hold = <T:LClosed;:LRight;>{O}
           get()LClosed; = ()TT;
         class Sub : Closed
         class Use
           static any()LHold; = ()LHold<*>;",
    );
    for (method, reference) in [
        ("m", "Right.m:()Ljava/lang/String;"),
        ("own", "Closed.own:()I"),
        ("size", "Closed.size:()I"),
    ] {
        let source = format!("class X {{ void f() {{ Use.any().get().{method}(); }} }}");
        let found = references(&library, &source);
        assert!(found.last().unwrap().ends_with(reference), "{found:?}");
    }
    // The class of a class file cannot extend it.
    let (_, reason) = library_failure(&library, "class X extends Sub {}");
    assert!(reason.contains("extends the final class"), "{reason}");
}

#[test]
fn a_call_names_object_if_it_is_the_leftmost_bound() {
    let (_root, library) = class_path(
        "interface Right
           m()I
         interface Below : - Right
           toString(){S}
         interface Par = <A:{O}B:TA;>{O}
           second(){O} = ()TB;
         class Led = <T:{O}:LRight;>{O}
           get(){O} = ()TT;
           all()[{O} = ()[TT;
         class Again = <T:{O}:LBelow;>{O}
           get(){O} = ()TT;
         class Alone = <T::LRight;>{O}
           get()LRight; = ()TT;
         class Through = <A:{O}:LRight;B:TA;>{O}
           get(){O} = ()TB;
         class LedPar = <T:{O}:LPar<+{I}*>;>{O}
           get(){O} = ()TT;
         class Use
           static led()LLed; = ()LLed<*>;
           static below()LLed; = ()LLed<+LBelow;>;
           static again()LAgain; = ()LAgain<*>;
           static alone()LAlone; = ()LAlone<*>;
           static through()LThrough; = ()LThrough<**>;
           static par()LLedPar; = ()LLedPar<*>;",
    );
    for (call, reference) in [
        ("Use.led().get().toString()", "java/lang/Object.toString:"),
        ("Use.led().get().notify()", "java/lang/Object.notify:"),
        (
            "Use.led().all()[0].toString()",
            "java/lang/Object.toString:",
        ),
        ("Use.again().get().toString()", "java/lang/Object.toString:"),
        (
            "Use.through().get().toString()",
            "java/lang/Object.toString:",
        ),
        (
            "(c ? Use.led().get() : null).toString()",
            "java/lang/Object.toString:",
        ),
        ("Use.led().get().m()", "Right.m:"),
        // The wildcard gives the leftmost bound.
        ("Use.below().get().toString()", "Below.toString:"),
        ("Use.alone().get().toString()", "Right.toString:"),
        // The operands have different type variables with one least upper bound.
        (
            "(c ? Use.led().get() : Use.led().get()).toString()",
            "Right.toString:",
        ),
        // The other members are those of the interface.
        ("Use.par().get().second()", "Par.second:"),
    ] {
        let source = format!("class X {{ void f(boolean c) {{ {call}; }} }}");
        let found = references(&library, &source);
        let last = found.last().unwrap();
        assert!(last.contains(reference), "{source}: {last}");
    }
    // Only the interface needs a cast.
    for (call, casts) in [("toString()", 0), ("m()", 1)] {
        let source = format!("class X {{ void f() {{ Use.led().get().{call}; }} }}");
        let found = references(&library, &source);
        let found = found.iter().filter(|it| it.starts_with("checkcast "));
        assert_eq!(found.count(), casts, "{source}");
    }
}

#[test]
fn an_array_has_the_erasure_of_the_leftmost_bound() {
    let (_root, library) = class_path(
        "interface Right
           m()I
         class Led = <T:{O}:LRight;>{O}
           all()[{O} = ()[TT;
           rows()[[{O} = ()[[TT;
         class Alone = <T::LRight;>{O}
           all()[{O} = ()[TT;
         class Cell = <T:{O}>{O}
           get(){O} = ()TT;
         class Grid : Cell = <T:{O}:LRight;>LCell<[[TT;>;
         class Use
           static led()LLed; = ()LLed<*>;
           static grid()LGrid; = ()LGrid<*>;
           static alone()LAlone; = ()LAlone<*>;",
    );
    for (code, expected) in [
        ("int n = Use.led().all().length;", &[][..]),
        ("Right right = Use.led().all()[0];", &["checkcast Right"]),
        // Without a lower bound, each test finds an object of another class.
        (
            "boolean is = Use.led().all()[0] instanceof Right;",
            &["instanceof Right"],
        ),
        (
            "boolean is = Use.led().rows()[0] instanceof Right[];",
            &["instanceof [LRight;"],
        ),
        (
            "Object o = (Right) Use.led().all()[0];",
            &["checkcast Right"],
        ),
        (
            "for (Right right : Use.led().all()) { }",
            &["checkcast Right"],
        ),
        ("synchronized (Use.led().all()) { }", &[]),
        (
            "assert false : Use.led().all();",
            &[
                "getstatic X.$assertionsDisabled",
                "special java/lang/AssertionError.<init>",
            ],
        ),
        (
            "int n = Use.grid().get().length;",
            &["checkcast [[Ljava/lang/Object;"],
        ),
        (
            "Use.led().all().toString();",
            &["virtual java/lang/Object.toString"],
        ),
        (
            "Use.led().rows().clone();",
            &["virtual [[Ljava/lang/Object;.clone"],
        ),
        (
            "int n = Use.led().all().clone().length;",
            &[
                "virtual [Ljava/lang/Object;.clone",
                "checkcast [Ljava/lang/Object;",
            ],
        ),
        ("Right[] all = Use.led().all();", &["checkcast [LRight;"]),
        (
            "Use.alone().all().clone();",
            &["checkcast [LRight;", "virtual [LRight;.clone"],
        ),
    ] {
        let found = references(&library, &format!("class X {{ void f() {{ {code} }} }}"));
        let found: Vec<_> = found
            .iter()
            .filter(|it| {
                !it.contains("Use.")
                    && !it.contains("Led.")
                    && !it.contains("Alone.")
                    && !it.contains(".get")
            })
            .map(|it| it.split(':').next().unwrap())
            .collect();
        assert_eq!(found, expected, "{code}");
    }
}

#[test]
fn a_call_names_the_leftmost_bound_that_has_the_method() {
    let (_root, library) = class_path(
        "interface Right
           m()I
           again()I
         interface SubRight : - Right
           again()I
           own()I
         interface Other
           other()I
         interface Last : - SubRight
           last()I
         class Box = <T:{O}>{O}
           get(){O} = ()TT;
           all()[{O} = ()[TT;
         class Two : Box = <T::LRight;:LSubRight;>LBox<TT;>;
         class Three : Box = <T:{O}:LRight;:LSubRight;>LBox<TT;>;
         class Mixed : Box = <T::LRight;:LSubRight;:LOther;>LBox<TT;>;
         class Steps : Box = <T::LRight;:LSubRight;:LLast;>LBox<TT;>;
         package interface p/Hidden
           m()I
         interface p/Shown : - p/Hidden
         class Veiled : Box = <T::Lp/Hidden;:Lp/Shown;>LBox<TT;>;
         interface p/Aside : - p/Hidden
         class Veils : Box = <T::Lp/Hidden;:Lp/Shown;:Lp/Aside;>LBox<TT;>;
         class Use
           static veils()LVeils; = ()LVeils<*>;
           static two()LTwo; = ()LTwo<*>;
           static below()LTwo; = ()LTwo<-{S}>;
           static three()LThree; = ()LThree<*>;
           static mixed()LMixed; = ()LMixed<*>;
           static veiled()LVeiled; = ()LVeiled<*>;
           static steps()LSteps; = ()LSteps<*>;",
    );
    for (code, expected) in [
        (
            "Use.two().get().m();",
            &["checkcast Right", "interface Right.m"][..],
        ),
        // The later bound declares the method again.
        (
            "Use.two().get().again();",
            &["checkcast SubRight", "interface SubRight.again"],
        ),
        (
            "Use.two().get().toString();",
            &["checkcast Right", "virtual java/lang/Object.toString"],
        ),
        (
            "Use.two().all().clone();",
            &["checkcast [LRight;", "virtual [LRight;.clone"],
        ),
        ("int n = Use.two().all().length;", &["checkcast [LRight;"]),
        (
            "(X.c ? Use.two().get() : null).m();",
            &["getstatic X.c", "checkcast Right", "interface Right.m"],
        ),
        (
            "(X.c ? null : (X.c ? Use.two().get() : null)).m();",
            &[
                "getstatic X.c",
                "getstatic X.c",
                "checkcast Right",
                "interface Right.m",
            ],
        ),
        (
            "int n = (X.c ? Use.two().all() : null).length;",
            &["getstatic X.c", "checkcast [LRight;"],
        ),
        (
            "(X.c ? Use.three().get() : null).toString();",
            &["getstatic X.c", "virtual java/lang/Object.toString"],
        ),
        // The lower bound permits an array of another class.
        (
            "Use.below().get().m();",
            &["checkcast Right", "interface Right.m"],
        ),
        ("int n = Use.below().all().length;", &[]),
        (
            "Use.three().get().m();",
            &["checkcast Right", "interface Right.m"],
        ),
        (
            "Use.mixed().get().m();",
            &["checkcast Right", "interface Right.m"],
        ),
        (
            "Use.steps().get().own();",
            &["checkcast SubRight", "interface SubRight.own"],
        ),
        // The code cannot access the leftmost bound.
        (
            "Use.veiled().get().m();",
            &["checkcast p/Shown", "interface p/Shown.m"],
        ),
        (
            "Use.veils().get().m();",
            &["checkcast p/Shown", "interface p/Shown.m"],
        ),
        (
            "(X.c ? Use.veils().get() : null).m();",
            &["getstatic X.c", "checkcast p/Shown", "interface p/Shown.m"],
        ),
        (
            "Use.veiled().all().clone();",
            &["checkcast [Lp/Shown;", "virtual [Lp/Shown;.clone"],
        ),
    ] {
        let source = format!("class X {{ static boolean c; void f() {{ {code} }} }}");
        assert_eq!(uses(&library, &source), expected, "{code}");
    }
}

#[test]
fn a_class_among_the_bounds_gives_a_value_its_type() {
    let (_root, library) = class_path(
        "class p/Base
           protected guard()I
           open()I
         package class p/Hidden : p/Base
         class p/Seen : p/Hidden
         class Veil = <T:Lp/Hidden;>{O}
           all()[Lp/Hidden; = ()[TT;
         interface Right
           m()I
         class Box = <T:{O}>{O}
           get(){O} = ()TT;
           all()[{O} = ()[TT;
         class Own : Box = <T:LX;>LBox<TT;>;
           field item LX; = TT;
         class Low : Box = <T:Lp/Seen;>LBox<TT;>;
         class Use
           static hiddens()[Lp/Hidden;
           static low()LLow; = ()LLow<+LRight;>;
           static veil()LVeil; = ()LVeil<+Lp/Base;>;
           static own()LOwn; = ()LOwn<+Lp/Base;>;
           static right()LOwn; = ()LOwn<+LRight;>;",
    );
    for (code, expected) in [
        // A `protected` method needs an object of the class of the code.
        (
            "Use.own().get().guard();",
            &["checkcast X", "virtual X.guard"][..],
        ),
        // The class file gives the value the class, but not the leftmost bound.
        ("Use.right().item.open();", &["virtual X.open"]),
        (
            "Use.right().item.toString();",
            &["virtual java/lang/Object.toString"],
        ),
        (
            "Use.right().item.m();",
            &["checkcast Right", "interface Right.m"],
        ),
        // Beside `null`, the conditional expression is cast like its operand.
        (
            "(true ? Use.right().item : null).m();",
            &["checkcast Right", "interface Right.m"],
        ),
        // An array from a call with variable arity can have only the class of the leftmost bound.
        (
            "Use.own().all().clone();",
            &["checkcast [Lp/Base;", "virtual [Lp/Base;.clone"],
        ),
        // Beside an interface as that bound, it can have the class of either.
        (
            "Use.right().all().clone();",
            &["virtual [Ljava/lang/Object;.clone"],
        ),
        (
            "(c ? Use.own().all() : null)[0].guard();",
            &[
                "getstatic X.c",
                "checkcast [Lp/Base;",
                "checkcast X",
                "virtual X.guard",
            ],
        ),
        // The type of the conditional expression does not tell the leftmost bound.
        (
            "int n = (c ? Use.right().all() : new Right[1]).length;",
            &["getstatic X.c"],
        ),
        (
            "int n = (true ? (true ? Use.own().all() : null) : new X[1]).length;",
            &[],
        ),
        (
            "(c ? Use.own().all() : Use.right().all())[0].open();",
            &["getstatic X.c", "checkcast X", "virtual X.open"],
        ),
        // An element is checked by its own class.
        (
            "boolean is = (c ? Use.own().all() : new X[1])[0] instanceof X;",
            &["getstatic X.c", "instanceof X"],
        ),
        // The class file gives the array, whose class the code cannot name. The first statement has
        // a cast, without which no cast is decided in the method.
        (
            "int n = Use.own().all().length; Object o = (true ? Use.veil().all() : null)[0];",
            &["checkcast [Lp/Base;"],
        ),
        (
            "Object o = (c ? (c ? Use.low().all() : new p.Seen[1]) : Use.hiddens())[0];",
            &["getstatic X.c", "getstatic X.c", "checkcast [Lp/Seen;"],
        ),
        (
            "Object o = (c ? (c ? Use.low().all() : Use.hiddens()) : new p.Base[1])[0];",
            &["getstatic X.c", "getstatic X.c"],
        ),
        (
            "(c ? Use.own().all() : new p.Base[1]).clone();",
            &[
                "getstatic X.c",
                "checkcast [Lp/Base;",
                "virtual [Lp/Base;.clone",
            ],
        ),
    ] {
        let source =
            format!("class X extends p.Base {{ static boolean c; void f() {{ {code} }} }}");
        assert_eq!(uses(&library, &source), expected, "{code}");
    }
}

/// The casts and calls in `source`, without the calls that only give a value of `Use`.
fn uses(library: &Library, source: &str) -> Vec<String> {
    let is_source = |it: &&String| {
        ["Use.", ".get:", ".all:", ".item:", "p/Base.<init>"]
            .iter()
            .any(|part| it.contains(part))
    };
    references(library, source)
        .iter()
        .filter(|it| !is_source(it))
        .map(|it| it.split(':').next().unwrap().to_owned())
        .collect()
}
