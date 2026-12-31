//! Calls on a value whose type is a type variable of which a bound is a supertype of another one.
//! That bound can still give the value other members (JLS 25 §4.4, §4.9, §8.4.8, §9.4.1).

use super::class_path::{compile, references};
use super::library_members::refusal;
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::UnsupportedSemantic;
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

// Some of these methods are errors in source beside those that they inherit (JLS 25 §8.4.8.3).
// Class files that were compiled against other versions of each other can have them.
const CLASSES: &str = "
    interface List = <E:{O}>{O}
    class Outer = <E:{O}>{O}
    class Outer$In
    interface Mixed = <T:{O}>{O}
      static same({O}){O} = <T:{O}>(TT;)TT;
      private same({C}){O} = ({C})TT;
      same({S}){S}
    interface Mixes : - Mixed = {O}LMixed<{S}>;
    class OfMixed = <T::LMixed<*>;>{O}
      it()LMixed; = ()TT;
    package interface Near
      near()I
    interface Cmp = <T:{O}>{O}
      of({O})LList; = (TT;)LList<TT;>;
      me(){O} = ()TT;
      peers()LList; = ()LList<TT;>;
      code()I
      odd({O})V = ()V
      names()LList; = ()LList<{S}>;
      gone()LList; = ()LList<LGone;>;
      inner()LOuter$In; = ()LOuter<TT;>.In;
      bounded({O}){O} = <E:TT;>(TE;)TE;
      over({O}){S} = (TT;){S}
      varargs over([{O}){S}
    class Own : - Cmp = {O}LCmp<LOwn;>;
    class RawOwn : - Cmp
    interface Extra
      more()I
    interface Texts
      of({S})I
    class OwnTexts : - Texts Cmp = {O}LTexts;LCmp<LOwnTexts;>;
    class Rec = <T::LCmp<TT;>;>{O}
      it()LCmp; = ()TT;
    class Wide = <T::LCmp<+LOwn;>;>{O}
      it()LCmp; = ()TT;
    class Any = <T::LCmp<*>;:LExtra;>{O}
      it()LCmp; = ()TT;
    class OfAny = <T::LCmp<*>;>{O}
      it()LCmp; = ()TT;
    class Super = <T::LCmp<-LOwn;>;>{O}
      it()LCmp; = ()TT;
    class Pass = <A:{O}B:TA;>{O}
      it(){O} = ()TB;
    class OfRaw = <T::LCmp;>{O}
      it()LCmp; = ()TT;
    class RawExtra = <T::LCmp;:LExtra;>{O}
      it()LCmp; = ()TT;
    class Base = <T:{O}>{O}
      self(){O} = ()TT;
    class Low : Base = LBase<LLow;>;
    class OfBase = <T:LBase<TT;>;>{O}
      it()LBase; = ()TT;
    interface OfOwn : - Cmp = {O}LCmp<LOwn;>;
    interface OfText : - Cmp = {O}LCmp<{S}>;
    class Ways = <T::LOfText;:LCmp<{S}>;>{O}
      it()LOfText; = ()TT;
    class WithTexts = <T::LTexts;:LCmp<TT;>;>{O}
      it()LTexts; = ()TT;
    interface Stat
      static equals({S})Z
      one()I
    interface Sub : - Stat
      toString(I){S}
      abstract finalize()V
    class Host = <A::LStat;>{O}
      two()LTwo; = ()LTwo<+TA;>;
    class Par = <A::LStat;B:TA;>{O}
      it()LStat; = ()TB;
    interface Other
      oth()I
    package interface p/Hidden
      hid()I
      equals({S})Z
    package interface p/HiddenOther : - Other
      hid()I
    class Two = <T::LOther;>{O}
      it()LOther; = ()TT;
    class Both = <T::LOther;:LExtra;>{O}
      it()LOther; = ()TT;
    interface Top
      over({S}){S}
    class C
      over({S}){S}
    interface Inherits : - Top
    interface Declares : - Top
      over({S}){S}
    class Hides : - Top
      private over({S}){S}
      over({O}){S}
    class Adds : - Top
      private over(I){S}
      over({S}){S}
    class p/Packaged : - Top
      package over({S}){S}
    class Beyond : p/Packaged
      over({O}){S}
    class OfPackaged = <T:Lp/Packaged;:LTop;>{O}
      it()Lp/Packaged; = ()TT;
    interface Fixed : - Several
      abstract many([{S}){S}
    interface HidesFixed : - Fixed
      static many([{S}){S}
    interface Open : - Several
      varargs many([{O}){S}
    class OfFixed = <T::LFixed;:LOpen;>{O}
      it()LFixed; = ()TT;
    interface Statics : - Several
      static many([{S}){S}
      varargs many([{O}){S}
    interface Several
      varargs many([{S}){S}
    class OfSeveral = <T::LSeveral;>{O}
      it()LSeveral; = ()TT;
    class OfTop = <T::LTop;>{O}
      it()LTop; = ()TT;
    class WithClass = <T:LC;:LTop;>{O}
      it()LC; = ()TT;
    interface Res : - java/lang/AutoCloseable = <E:Ljava/lang/Exception;>{O}Ljava/lang/AutoCloseable;
      close()V throws java/lang/Exception = ()V^TE;
    class Failure : java/lang/Exception
    interface Quick : - Res = {O}LRes<LFailure;>;
    interface RawQuick : - Res
    class OfRes = <T::LRes<*>;>{O}
      final field v LRes; = TT;
    class OfRawRes = <T::LRes;>{O}
      final field v LRes; = TT;
    class Use
      own()LRec; = ()LRec<+LOwn;>;
      wide()LWide; = ()LWide<+LOwn;>;
      any()LAny; = ()LAny<+LOwn;>;
      wild()LOfAny; = ()LOfAny<+LCmp<*>;>;
      sup()LSuper; = ()LSuper<+LOwn;>;
      pass()LPass; = ()LPass<*+LSub;>;
      pair({O}{O})V
      raw()LOfRaw; = ()LOfRaw<+LOwn;>;
      raws()LOfRaw; = ()LOfRaw<+LRawOwn;>;
      rawExtra()LRawExtra; = ()LRawExtra<+LOwn;>;
      low()LOfBase; = ()LOfBase<+LLow;>;
      ways()LWays; = ()LWays<+LOfOwn;>;
      texts()LWithTexts; = ()LWithTexts<+LOwnTexts;>;
      par()LPar; = ()LPar<*+LSub;>;
      host()LHost; = ()LHost<+LSub;>;
      equal()LPar; = ()LPar<*+LStat;>;
      one()LPar; = ()LPar<**>;
      hidden()LTwo; = ()LTwo<+Lp/Hidden;>;
      hiddenOther()LTwo; = ()LTwo<+Lp/HiddenOther;>;
      both()LBoth; = ()LBoth<*>;
      inherits()LWithClass; = ()LWithClass<+LInherits;>;
      declares()LWithClass; = ()LWithClass<+LDeclares;>;
      mixed()LOfMixed; = ()LOfMixed<+LMixes;>;
      near()LTwo; = ()LTwo<+LNear;>;
      adds()LOfTop; = ()LOfTop<+LAdds;>;
      beyond()LOfTop; = ()LOfTop<+LBeyond;>;
      packaged()LOfPackaged; = ()LOfPackaged<+LBeyond;>;
      fixed()LOfFixed; = ()LOfFixed<+LHidesFixed;>;
      statics()LOfSeveral; = ()LOfSeveral<+LStatics;>;
      hides()LOfTop; = ()LOfTop<+LHides;>;
      quick()LOfRes; = ()LOfRes<+LQuick;>;
      rawQuick()LOfRawRes; = ()LOfRawRes<+LRawQuick;>;";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, boolean c) throws Exception {{ {code} }} }}")
}

#[track_caller]
fn assert_refused(library: &Library, code: &str, method: &str) {
    let (code_of_error, message) = refusal(library, &in_method(code));
    assert_eq!(code_of_error, UnsupportedSemantic, "{code}: {message}");
    let expected = format!(
        "a call of method `{method}` on a value whose type variable has several bounds that can \
         give it different members is unsupported"
    );
    assert_eq!(message, expected, "{code}");
}

#[test]
fn a_call_is_refused_if_a_left_out_bound_can_change_it() {
    let (_root, library) = library();
    for (call, method) in [
        ("own().it().of(null)", "of"),
        ("own().it().me()", "me"),
        ("own().it().peers()", "peers"),
        ("wide().it().of(null)", "of"),
        // The generic signature does not fit the descriptor.
        ("own().it().odd(null)", "odd"),
        // The type argument is that of the class around the result.
        ("own().it().inner()", "inner"),
        // A method with a type parameter whose bound names that of the interface.
        ("own().it().bounded(null)", "bounded"),
        // Another bound stays, and the one that is left out has a wildcard or is raw.
        ("any().it().of(null)", "of"),
        ("rawExtra().it().of(null)", "of"),
        // Only one of the two views is raw, so the result of one is erased.
        ("raw().it().of(null)", "of"),
        ("raw().it().over(5)", "over"),
        ("raw().it().names()", "names"),
        // `Texts` is left out, too, and has no other method than the value.
        ("texts().it().of(null)", "of"),
        // The class does not implement the interface, so its method overrides none there.
        ("inherits().it().over(\"x\")", "over"),
        // The `private` method does not override that of the interface.
        ("hides().it().over(\"x\")", "over"),
        // Neither does one with package access in another package, which the subclass lacks.
        ("beyond().it().over(\"x\")", "over"),
        // Nor does a `static` method, which has another number of parameters than the call.
        ("statics().it().many(\"x\", \"y\")", "many"),
        // `Packaged` overrides the method, but the value inherits only from the class below it.
        ("packaged().it().over(\"x\")", "over"),
        // `Fixed`, which is left out, overrides the candidate of `Several`.
        ("fixed().it().many(\"x\", \"y\")", "many"),
        // The argument is wrong for each method.
        ("own().it().of(5)", "of"),
    ] {
        assert_refused(&library, &format!("u.{call};"), method);
    }
    assert_refused(&library, "(c ? u.own().it() : null).of(null);", "of");
    // Only the `throws` clause names the type parameter.
    assert_refused(&library, "try (u.quick().v) { }", "close");
}

#[test]
fn a_call_is_refused_if_a_bound_is_inaccessible_or_a_type_variable() {
    let (_root, library) = library();
    for (call, method) in [
        ("hidden().it().oth()", "oth"),
        ("hidden().it().equals(null)", "equals"),
        ("par().it().one()", "one"),
        ("par().it().none()", "none"),
        // The bound of the wildcard is a type variable.
        ("host().two().it().one()", "one"),
        ("par().it().toString(1)", "toString"),
        // The method of `Object` is not `public`.
        ("par().it().finalize()", "finalize"),
    ] {
        assert_refused(&library, &format!("u.{call};"), method);
    }
    // The value is refused before the call.
    let (code, message) = refusal(&library, &in_method("u.hiddenOther().it().hid();"));
    assert_eq!(code, UnsupportedSemantic);
    let expected = "a value of the inaccessible type `p.HiddenOther` is unsupported here";
    assert_eq!(message, expected);
}

#[test]
fn a_call_that_no_bound_can_change_is_accepted() {
    let (_root, library) = library();
    for (call, expected) in [
        ("own().it().code()", ".code:()I"),
        // The type has arguments, and they are the same in both views.
        ("own().it().names()", ".names:()LList;"),
        // A type argument has no class file.
        ("own().it().gone()", ".gone:()LList;"),
        ("own().it().toString()", ".toString:()Ljava/lang/String;"),
        ("raw().it().code()", ".code:()I"),
        ("any().it().more()", ".more:()I"),
        (
            "raws().it().bounded(null)",
            ".bounded:(Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        ("raws().it().of(null)", ".of:(Ljava/lang/Object;)LList;"),
        (
            "raws().it().over(5)",
            ".over:(Ljava/lang/Object;)Ljava/lang/String;",
        ),
        // `Declares` overrides the method of the interface that is left out.
        (
            "declares().it().over(\"x\")",
            "C.over:(Ljava/lang/String;)Ljava/lang/String;",
        ),
        // The `private` method has another signature, so it hides none.
        (
            "adds().it().over(\"x\")",
            "Adds.over:(Ljava/lang/String;)Ljava/lang/String;",
        ),
        // Each bound has the methods of `Object`. A `static` method is no member of the value.
        ("par().it().toString()", ".toString:()Ljava/lang/String;"),
        ("par().it().equals(null)", ".equals:(Ljava/lang/Object;)Z"),
        ("hidden().it().toString()", ".toString:()Ljava/lang/String;"),
        // A `static` or `private` method of the interface that is left out is no member either.
        (
            "mixed().it().same(\"x\")",
            ".same:(Ljava/lang/String;)Ljava/lang/String;",
        ),
        // The interface with package access is in the package of the code.
        ("near().it().near()", "Near.near:()I"),
        ("near().it().oth()", "Other.oth:()I"),
        // There is one bound, or two that are equal.
        ("one().it().one()", "Stat.one:()I"),
        ("equal().it().one()", "Stat.one:()I"),
        ("wild().it().me()", ".me:()Ljava/lang/Object;"),
        // `Object` as the bound of the other type variable adds nothing.
        ("pass().it().one()", ".one:()I"),
        // The comparison with a bound that has a lower bound does not affect the next call.
        (
            "pair(u.sup().it().names(), u.ways().it().of(\"x\"))",
            "Use.pair:(Ljava/lang/Object;Ljava/lang/Object;)V",
        ),
        // A class that is left out adds no methods.
        ("low().it().self()", "Low.self:()Ljava/lang/Object;"),
        // The method is a candidate for each of two bounds, and has the same types in the second.
        ("ways().it().of(\"x\")", ".of:(Ljava/lang/Object;)LList;"),
        // Both bounds stay.
        ("both().it().oth()", "Other.oth:()I"),
        ("both().it().more()", "Extra.more:()I"),
    ] {
        let code = format!("u.{call};");
        let found = references(&library, &in_method(&code));
        assert!(
            found.last().unwrap().ends_with(expected),
            "{code}: {found:?}"
        );
    }
    references(&library, &in_method("try (u.rawQuick().v) { }"));
}

#[test]
fn a_refused_call_is_reported_at_its_name_or_resource() {
    let (_root, library) = library();
    for (code, reported) in [
        ("u.own().it().of(null);", "of"),
        // A field access is reported at its dot.
        ("try (u.quick().v) { }", "."),
    ] {
        let source = in_method(code);
        let Err(CompileError::Source(error)) = compile(&library, &[&source]) else {
            panic!("{code} is accepted");
        };
        let span = error.diagnostic.span;
        assert_eq!(&source[span.start..span.end], reported);
    }
}
