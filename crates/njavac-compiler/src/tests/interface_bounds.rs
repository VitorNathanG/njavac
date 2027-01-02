//! The members of a value whose type is a type variable with interfaces as bounds that give one
//! interface different type arguments (JLS 25 §4.4, §4.9, §9.4.1, §15.12.2.5).

use super::class_path::{compile, references};
use super::decode_full_class;
use super::inheritance::method;
use super::library_members::refusal;
use super::library_rules::references_and_arrays;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    class List = <E:{O}>{O}
    interface Cmp = <T:{O}>{O}
      static final field KEY I
      abstract get(){O} = ()TT;
      abstract of({O})LList; = (TT;)LList<TT;>;
      varargs abstract all([{O})LList; = ([TT;)LList<TT;>;
      abstract peers()LList; = ()LList<TT;>;
    interface Own : - Cmp = {O}LCmp<LOwn;>;
    interface Over : - Cmp = {O}LCmp<LOver;>;
      static final field KEY I
      abstract of(LOver;)LList; = (LOver;)LList<LOver;>;
      abstract peers()LList; = ()LList<LOver;>;
    interface Load : - Cmp = {O}LCmp<LLoad;>;
      abstract of({S})I
    interface Raw : - Cmp
    interface Far : - Cmp = <T:{O}>{O}LCmp;
      abstract self(){O} = ()TT;
    interface Near : - Far = {O}LFar<LNear;>;
      near()I
    class Fars = <T::LFar<TT;>;>{O}
      it()LFar; = ()TT;
    interface Mine : - Cmp = {O}LCmp<LMine;>;
      mine()I
    class Late = <T::LCmp<TT;>;:LMine;>{O}
      it()LCmp; = ()TT;
    class Item = <T:{O}>{O}
      one(){O} = ()TT;
    class Hold = <T:{O}>{O}
      it(){O} = ()TT;
    interface Extra
      more()I
    class Rec = <T::LCmp<TT;>;>{O}
      it()LCmp; = ()TT;
    class Beside = <T:{O}:LCmp<TT;>;:LExtra;>{O}
      it(){O} = ()TT;
    class Pair = <A:{O}T::LCmp<TA;>;:LExtra;>{O}
      it()LCmp; = ()TT;
      array()[LCmp; = ()[TT;
    class Box = <X:{O}>{O}
      pair()LPair; = ()LPair<TX;+LOwn;>;
      two()LPair; = ()LPair<TX;+LCmp<{S}>;>;
    interface Gen : - Cmp = <X:{O}>{O}LCmp<TX;>;
    interface One
      n()I
    interface Two
      n()I
    interface Both : - Cmp One = {O}LCmp<LBoth;>;LOne;
    class Bare = <A:{O}T::LCmp<TA;>;>{O}
      it()LCmp; = ()TT;
    class Defaults = <T::LCmp<TT;>;:LTwo;>{O}
      it()LCmp; = ()TT;
    class Low = <T::LCmp<TT;>;U::LExtra;>{O}
      it()LCmp; = ()TT;
    class Up = <A::LOver;>{O}
      rec()LRec; = ()LRec<+TA;>;
    class First : java/lang/Exception
    class Second : java/lang/Exception
    class Lower : First
    interface Run = <T:{O}E:Ljava/lang/Exception;>{O}
      run()V throws java/lang/Exception = ()V^TE;
      go({O})V throws java/lang/Exception = (TT;)V^TE;
    interface Quick : - Run = <E:Ljava/lang/Exception;>{O}LRun<LQuick<TE;>;TE;>;
    class Runs = <T::LRun<TT;LFirst;>;>{O}
      it()LRun; = ()TT;
    interface Base = <T:{O}S::LBase<TT;TS;>;>{O}
      abstract seq()LBase; = ()TS;
      abstract one(){O} = ()TT;
    interface Str : - Base = <T:{O}>{O}LBase<TT;LStr<TT;>;>;
    class Use
      own()LRec; = ()LRec<+LOwn;>;
      over()LRec; = ()LRec<+LOver;>;
      load()LRec; = ()LRec<+LLoad;>;
      ints()LRec; = ()LRec<+LCmp<{I}>;>;
      any()LRec; = ()LRec<+LCmp<*>;>;
      owns()LRec; = ()LRec<+LCmp<+LOwn;>;>;
      raw()LRec; = ()LRec<+LRaw;>;
      beside()LBeside; = ()LBeside<+LOwn;>;
      low()LLow; = ()LLow<+LOwn;-LExtra;>;
      outside()LLow; = ()LLow<+LOwn;-{I}>;
      up()LUp; = ()LUp<+LOver;>;
      second()LRuns; = ()LRuns<+LQuick<LSecond;>;>;
      lower()LRuns; = ()LRuns<+LQuick<LLower;>;>;
      bare()LBare; = ()LBare<{I}+LOwn;>;
      gen()LBare; = ()LBare<{I}+LGen<{S}>;>;
      defaults()LDefaults; = ()LDefaults<+LBoth;>;
      box()LBox; = ()LBox<{I}>;
      near()LFars; = ()LFars<+LNear;>;
      late()LLate; = ()LLate<*>;
      held()LHold; = ()LHold<+LItem<{S}>;>;
      item()LItem; = ()LItem<{S}>;
      base()LBase; = ()LBase<{S}+LStr<{S}>;>;
      static t(LList;)I = (LList<LOwn;>;)I
      static t({O})V
      static t(LOwn;)I
      static o(LList;)I = (LList<LOver;>;)I
      static o({O})V";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, boolean c, Own own) {{ {code} }} }}")
}

#[test]
fn a_method_is_a_member_once_for_each_type_of_its_interface() {
    let (_root, library) = library();
    // `t` and `o` tell a list of the type variable from one of its bound.
    let of_variable = "Use.t:({O})V";
    let of_bound = "Use.t:(LList;)I";
    for (code, expected) in [
        ("Use.t(u.own().it().of(null));", of_variable),
        ("Use.t(u.own().it().of(own));", of_bound),
        ("Use.t(u.own().it().of(u.own().it()));", of_bound),
        ("Use.t(u.own().it().all());", of_variable),
        ("Use.t(u.own().it().all(own));", of_bound),
        ("Use.t(u.own().it().get().of(null));", of_variable),
        // `Object` as a bound, and one without a common supertype, change nothing.
        ("Use.t(u.beside().it().of(null));", of_variable),
        // The lower bound of the other type variable leads to no other type.
        ("Use.t(u.low().it().of(null));", of_variable),
        // The declaration in `Over` overrides the one in `Cmp`, also for the other type.
        ("Use.o(u.over().it().of(null));", "Use.o:(LList;)I"),
        ("Use.o(u.over().it().peers());", "Use.o:(LList;)I"),
        ("Use.o(u.over().it().all());", "Use.o:({O})V"),
        // The least upper bound of two values has only the types that are no supertype of another.
        (
            "Use.t((c ? u.box().pair().it() : u.box().pair().it()).get());",
            "Use.t:(LOwn;)I",
        ),
        // So it is for the value of a variable whose type the source writes.
        (
            "Box<Integer> b = u.box(); Use.t((c ? b.pair().it() : b.pair().it()).get());",
            "Use.t:(LOwn;)I",
        ),
        (
            "Use.t((c ? u.bare().it() : u.bare().it()).get());",
            "Use.t:(LOwn;)I",
        ),
        (
            "Use.t((c ? u.box().pair().array() : u.box().pair().array())[0].get());",
            "Use.t:(LOwn;)I",
        ),
        (
            "(c ? u.box().two().it() : u.box().two().it()).more();",
            "Extra.more:()I",
        ),
        ("u.load().it().of(\"x\");", "Load.of:({S})I"),
        ("u.ints().it().of(5);", "Cmp.of:({O})LList;"),
        ("u.beside().it().more();", "Extra.more:()I"),
        ("int k = u.own().it().KEY;", ".KEY:I"),
        // Of the unrelated `default` methods of `One` and `Two`, either can be selected.
        ("u.defaults().it().n();", ".n:()I"),
        // Both bounds see `Cmp` as raw.
        ("u.near().it().self().near();", "Near.near:()I"),
        ("u.near().it().get();", "Near.get:(){O}"),
        // Only a class file can declare the bound with the type variable before the other one.
        ("u.late().it().get().mine();", "Mine.mine:()I"),
        ("u.base().seq().seq().one().length();", "{S}.length:()I"),
    ] {
        let expected = expected
            .replace("{O}", "Ljava/lang/Object;")
            .replace("({S})", "(Ljava/lang/String;)")
            .replace("{S}", "java/lang/String");
        let found = references(&library, &in_method(code));
        let is_expected = |it: &String| it.ends_with(&expected);
        assert!(found.iter().any(is_expected), "{code}: {found:?}");
    }
}

#[test]
fn a_created_array_has_the_type_of_the_selected_member() {
    let (_root, library) = library();
    let source = in_method("u.own().it().all(); u.ints().it().all(5);");
    let units = compile(&library, &[&source]).unwrap();
    let class = decode_full_class(&units[0].classes[0].bytes);
    let created = references_and_arrays(&class, method(&class, "f", "(LUse;ZLOwn;)V"));
    let created: Vec<_> = created
        .iter()
        .filter(|it| it.contains("newarray"))
        .collect();
    assert_eq!(created, ["anewarray Own", "anewarray java/lang/Integer"]);
}

#[test]
fn a_member_without_a_preferred_type_is_ambiguous() {
    let (_root, library) = library();
    for code in [
        "u.own().it().peers();",
        "u.load().it().of(null);",
        "u.ints().it().get();",
        "u.ints().it().of(null);",
        "u.ints().it().all();",
        "(c ? u.box().pair().it() : null).get();",
        "u.box().two().it().get();",
        "int k = u.over().it().KEY;",
    ] {
        let (code_of_error, message) = refusal(&library, &in_method(code));
        assert_eq!(code_of_error, SemanticError, "{code}: {message}");
        assert!(message.contains("is ambiguous"), "{code}: {message}");
    }
}

#[test]
fn bounds_whose_members_are_not_known_are_refused() {
    let (_root, library) = library();
    let of_value = "in the result of method `it`";
    for (code, reason) in [
        // The bound sees the interface as raw, or has a wildcard.
        ("u.raw().it().get();", of_value),
        ("u.owns().it().get();", of_value),
        // The bound of the wildcard is a supertype of the declared one.
        (
            "u.any().it().get();",
            "a call of method `get` on a value whose type variable has several bounds",
        ),
        // The bound is a type variable.
        ("u.up().rec().it().of(null);", of_value),
        // The lower bound of the other type variable is outside its bound.
        ("u.outside().it().of(null);", of_value),
        // The least upper bound of two captures has a type argument that is not known, also if both
        // have the same bounds.
        (
            "(c ? u.gen().it() : u.gen().it()).get();",
            "in the result of method `get`",
        ),
        (
            "(c ? u.box().two().it() : u.box().two().it()).of(5);",
            "a call of method `of`",
        ),
        (
            "(c ? u.box().two().array() : u.box().two().array())[0].get();",
            "in the result of method `get`",
        ),
        // So has that of values with one bound, or of one and a value with the type of its bound.
        (
            "(c ? u.held().it() : u.held().it()).one();",
            "in the result of method `one`",
        ),
        (
            "(c ? u.held().it() : u.item()).one();",
            "in the result of method `one`",
        ),
    ] {
        let (code_of_error, message) = refusal(&library, &in_method(code));
        assert_eq!(code_of_error, UnsupportedSemantic, "{code}: {message}");
        assert!(message.contains(reason), "{code}: {message}");
    }
}

#[test]
fn a_call_throws_what_its_members_throw() {
    let (_root, library) = library();
    let try_of = |call: &str, handled: &str| {
        in_method(&format!("try {{ {call} }} catch ({handled} e) {{ }}"))
    };
    for (call, thrown) in [
        // Only the member with the type variable is selected.
        ("u.second().it().go(null);", "First"),
        // Both are, and each clause has to permit the exception.
        ("u.lower().it().run();", "Lower"),
    ] {
        references(&library, &try_of(call, thrown));
        let (code, message) = refusal(&library, &in_method(call));
        assert_eq!(code, SemanticError, "{call}: {message}");
    }
    references(&library, &in_method("u.second().it().run();"));
}
