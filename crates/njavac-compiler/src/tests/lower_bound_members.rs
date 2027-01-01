//! Members of a value that a lower bound makes a subtype of another class. By JLS 25 §4.9 and
//! §4.10.2 the value then has the members of that class.

use super::class_path::{compile, references};
use super::library_members::refusal;
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::UnsupportedSemantic;
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    class Base
      over({S}){S}
      equals({S})Z
      only({S})I
      close()V
      field f I
      field length I
    class Base$In
    class Low : Base
    class Lone
    interface Extra
    interface Mark
    interface Other
    interface Own : - Extra
      varargs over([{O}){S}
      free()I
      low()LBound; = ()LBound<-LOwn;>;
    interface Ends : - Extra java/lang/AutoCloseable
    interface Mid = <V:LBase;>{O}
    class Duo = <T::LExtra;U:LBase;>{O}
      it()LExtra; = ()TT;
      final field v LExtra; = TT;
    class Give = <T::LExtra;>{O}
      both()LDuo; = ()LDuo<TT;-TT;>;
    class ToOther = <T::LExtra;U::LOther;>{O}
      it()LExtra; = ()TT;
    class Steps = <T::LExtra;U::LMark;V:LBase;>{O}
      it()LExtra; = ()TT;
    class Chain = <T::LExtra;A:LBase;U:TA;>{O}
      it()LExtra; = ()TT;
    class InBound = <T::LExtra;Y:{O}U::LMid<-TY;>;>{O}
      it()LExtra; = ()TT;
    class OfMid = <T::LExtra;:LMid<-LOwn;>;>{O}
      it()LExtra; = ()TT;
    class Around = <T::LExtra;X:{O}>{O}
      it()LExtra; = ()TT;
    class Has = <T:LBase;U:LLow;>{O}
      it()LBase; = ()TT;
    class Trio = <T:LBase;U:LLone;V:LBase;>{O}
      it()LBase; = ()TT;
    class OfArray = <A:{O}T:TA;U:LBase;>{O}
      it(){O} = ()TT;
    class Arrays = <T::LExtra;A:{O}U:TA;>{O}
      it()LExtra; = ()TT;
    class Gone = <T::LExtra;U:LMissing;>{O}
      it()LExtra; = ()TT;
    class Bound = <U:LBase;>{O}
    class Below = <U:Ljava/lang/Number;>{O}
      put(I){S}
    class Val = <T::LOwn;>{O}
      it()LOwn; = ()TT;
    class Box = <T:{O}>{O}
      it(){O} = ()TT;
      visitor()LVisitor; = ()LVisitor<-TT;>;
      below()LBound; = ()LBound<-TT;>;
    class Visitor = <T:LBase;>{O}
      visit(I)I
    class Gen = <V:{O}>{O}
      m({O}){S} = (TV;){S}
      varargs m([{O}){S}
    class Text : Gen = LGen<{S}>;
      size()I
    class OfAny = <T:LGen<*>;U:LGen<{S}>;>{O}
      it()LGen; = ()TT;
    class OfRaw = <T:LGen;U:LGen<{S}>;>{O}
      it()LGen; = ()TT;
    class ToRaw = <U:LGen;>{O}
    class RawGen : Gen = <X:{O}>LGen;
    class RawGens = <T:LRawGen<{S}>;U:LRawGen<{I}>;>{O}
      it()LRawGen; = ()TT;
    class Within = <T:LGen<{I}>;U:LGen<+{S}>;>{O}
      it()LGen; = ()TT;
    class Gens = <T:LGen<{S}>;>{O}
      it()LGen; = ()TT;
    class Outer = <A:{O}>{O}
    class Outer$Row
      values()LBox; = ()LBox<TA;>;
      size()I
    class One : - Own Mark
      field g I
    class One$In
      <init>(LOne;LBound;)V
    class Ones = <T:LOne;>{O}
      it()LOne; = ()TT;
    class Two : - Own Mark
    class Num = <T:Ljava/lang/Number;>{O}
      own({O})V
    class OfNum = <T:LNum<-{O}>;>{O}
      it()LNum; = ()TT;
    class Texts = <T:LText;>{O}
      it()LText; = ()TT;
    class Rows = <A:LBase;>{O}
      row()LOuter$Row; = ()LOuter<TA;>.Row;
      box()LBox; = ()LBox<+LOuter<TA;>.Row;>;
      order()LBox; = ()LBox<-LOuter<TA;>.Row;>;
    class Entity = <E:{O}>{O}
      id()I
    class User : Entity = LEntity<LUser;>;
    class Repo = <T:LEntity<TT;>;>{O}
    class Ofs = <T:LUser;>{O}
      it()LUser; = ()TT;
    class Use
      duo()LDuo; = ()LDuo<+LOwn;-LOwn;>;
      give()LGive; = ()LGive<+LOwn;>;
      ends()LDuo; = ()LDuo<+LEnds;-LEnds;>;
      other()LToOther; = ()LToOther<+LOwn;-LOwn;>;
      steps()LSteps; = ()LSteps<+LOwn;-LOwn;-LMark;>;
      chain()LChain; = ()LChain<+LOwn;*-LOwn;>;
      inBound()LInBound; = ()LInBound<+LOwn;LOwn;-LOwn;>;
      ofMid()LOfMid; = ()LOfMid<+LOwn;>;
      around()LAround; = ()LAround<+LOwn;LBound<-LOwn;>;>;
      has()LHas; = ()LHas<*-LBase;>;
      trio()LTrio; = ()LTrio<+LOwn;-LOwn;-LLone;>;
      ofArray()LOfArray; = ()LOfArray<[{S}*-Ljava/lang/Cloneable;>;
      arrays()LArrays; = ()LArrays<+LOwn;[LExtra;-LOwn;>;
      gone()LGone; = ()LGone<+LOwn;-LOwn;>;
      val()LVal; = ()LVal<*>;
      bound()LBound; = ()LBound<-LOwn;>;
      below()LBelow; = ()LBelow<-{O}>;
      ints()LBox; = ()LBox<+{I}>;
      any()LBox; = ()LBox<*>;
      ofNum()LOfNum; = ()LOfNum<*>;
      ofAny()LOfAny; = ()LOfAny<+LOwn;-LOwn;>;
      ofRaw()LOfRaw; = ()LOfRaw<+LOwn;-LOwn;>;
      toRaw()LToRaw; = ()LToRaw<-{O}>;
      gens()LGens; = ()LGens<*>;
      within()LWithin; = ()LWithin<*-LGen<{S}>;>;
      rawGens()LRawGens; = ()LRawGens<*-LRawGen<{I}>;>;
      texts()LTexts; = ()LTexts<+LText;>;
      rows()LRows; = ()LRows<LLow;>;
      ownRows()LRows; = ()LRows<-LOwn;>;
      owns()LBox; = ()LBox<-LOwn;>;
      repo()LRepo; = ()LRepo<-LUser;>;
      users()LOfs; = ()LOfs<+LUser;>;
      pair({O}{O}){S}
      ones()LOnes; = ()LOnes<*>;
      toBase()LBound; = ()LBound<-LOne;>;
      one()LOne;
      two()LTwo;";

const PAIR: &str = "Use.pair:(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/String;";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, boolean c) throws Exception {{ {code} }} }}")
}

#[track_caller]
fn assert_refused(library: &Library, code: &str, member: &str) {
    let (code_of_error, message) = refusal(library, &in_method(code));
    assert_eq!(code_of_error, UnsupportedSemantic, "{code}: {message}");
    let expected = format!(
        "the member `{member}` of a value to which a lower bound of a type variable can give the \
         members of another class is unsupported"
    );
    assert_eq!(message, expected, "{code}");
}

#[test]
fn a_member_is_refused_if_a_lower_bound_leads_to_another_class() {
    let (_root, library) = library();
    for (code, member) in [
        ("u.duo().it().over(\"x\");", "over"),
        // The class has another method with the name of one of `Object`.
        ("u.duo().it().equals(\"x\");", "equals"),
        // Only the class has the member.
        ("u.duo().it().only(\"x\");", "only"),
        ("int n = u.duo().it().f;", "f"),
        ("u.duo().it().f = 1;", "f"),
        ("Object o = u.duo().it().new In();", "In"),
        // Only the interface has the method.
        ("u.duo().it().free();", "free"),
        // Both have it.
        ("try (u.ends().v) { }", "close"),
        // The lower bound is the type variable of the value.
        ("u.give().both().it().over(\"x\");", "over"),
        // Two lower bounds lead to the class, over an interface.
        ("u.steps().it().over(\"x\");", "over"),
        // The declared bound is a type variable.
        ("u.chain().it().over(\"x\");", "over"),
        // The lower bound is that of a wildcard in a bound.
        ("u.inBound().it().over(\"x\");", "over"),
        ("u.ofMid().it().over(\"x\");", "over"),
        // It is that of another capture.
        ("u.val().it().over(u.bound());", "over"),
        ("u.pair(u.bound(), u.val().it().over(\"x\"));", "over"),
        ("(c ? u.one() : u.two()).over(u.bound());", "over"),
        // The lower bound is a type variable that has one itself.
        ("u.val().it().over(u.owns().below());", "over"),
        // The capture is made after the selection.
        (
            "Object a = u.val().it().over(\"x\"), b = u.bound();",
            "over",
        ),
        ("Object a = u.ones().it().g, b = u.toBase();", "g"),
        ("Object a = u.ones().it().g = 1, b = u.toBase();", "g"),
        (
            "Object a = u.ones().it().new In(null), b = u.toBase();",
            "In",
        ),
        // The capture is that of an argument for a constructor.
        ("Object o = u.ones().it().new In(u.toBase());", "In"),
        // The value of which the row is a member has it.
        (
            "u.pair(u.ownRows().row(), u.val().it().over(\"x\"));",
            "over",
        ),
        // The type arguments of the second value are not known.
        (
            "u.pair(u.pair(u.rows().row(), u.rows().row().values()), u.val().it().over(\"x\"));",
            "over",
        ),
        // The class has other type arguments than the bound.
        ("u.ofAny().it().m(\"x\");", "m"),
        ("u.ofRaw().it().m(\"x\");", "m"),
        // The value has a class, and the other one is a subclass, or unrelated.
        ("u.has().it().over(\"x\");", "over"),
        ("u.trio().it().over(\"x\");", "over"),
        // The value is an array, or can be one.
        ("Object o = u.ofArray().it().clone();", "clone"),
        ("int n = u.ofArray().it().length;", "length"),
        ("u.arrays().it().over(\"x\");", "over"),
        // The class has no class file.
        ("u.gone().it().over(\"x\");", "over"),
        // `Object` is below `Number` here, and so is each type.
        ("u.ofNum().it().own(\"x\");", "own"),
    ] {
        assert_refused(&library, code, member);
    }
}

#[test]
fn other_members_are_accepted() {
    let (_root, library) = library();
    for (code, expected) in [
        // Each class has this method with the same type.
        ("u.duo().it().toString();", ".toString:()Ljava/lang/String;"),
        ("u.duo().it().hashCode();", ".hashCode:()I"),
        // An interface at the end of a path adds no members.
        (
            "u.other().it().over(\"x\");",
            "Own.over:([Ljava/lang/Object;)Ljava/lang/String;",
        ),
        // `Object` is below `Number` here, but `Integer` is a `Number` by its class.
        (
            "u.below().put(u.ints().it().intValue());",
            "Below.put:(I)Ljava/lang/String;",
        ),
        // The wildcard is inside a type argument, which is not captured.
        (
            "u.around().it().over(\"x\");",
            "Own.over:([Ljava/lang/Object;)Ljava/lang/String;",
        ),
        // The path ends at the raw type of the class, which is a supertype of the bound.
        ("u.pair(u.toRaw(), u.gens().it().m(\"x\"));", PAIR),
        // The lower bound is within the declared one. The value stays a `Gen<Integer>`.
        (
            "u.within().it().m(\"x\");",
            "Gen.m:([Ljava/lang/Object;)Ljava/lang/String;",
        ),
        (
            "u.rawGens().it().m(\"x\");",
            "RawGen.m:(Ljava/lang/Object;)Ljava/lang/String;",
        ),
        // The type of the row does not tell its type arguments, but no step leads to a class.
        ("u.pair(u.rows().row(), u.texts().it().size());", PAIR),
        ("u.pair(u.rows().order(), u.texts().it().size());", PAIR),
        ("u.rows().box().it().size();", "Outer$Row.size:()I"),
        // The class of the value is a subclass of the other one, whatever its type arguments are.
        ("u.pair(u.repo(), u.users().it().id());", PAIR),
        // The type of the value is not below the lower bound.
        ("u.pair(u.bound(), u.ints().it().intValue());", PAIR),
        // The lower bound is a type variable, and the value has another one.
        (
            "u.any().visitor().visit(u.val().it().free());",
            "Visitor.visit:(I)I",
        ),
        // The capture of the result leads to the other class, and a later one does not.
        (
            "Object a = u.val().it().low(), b = u.toBase();",
            "Use.toBase:()LBound;",
        ),
        // No lower bound counts.
        (
            "u.val().it().over(\"x\");",
            "Own.over:([Ljava/lang/Object;)Ljava/lang/String;",
        ),
        (
            "(c ? u.one() : u.two()).over(\"x\");",
            "Own.over:([Ljava/lang/Object;)Ljava/lang/String;",
        ),
    ] {
        let found = references(&library, &in_method(code));
        assert!(
            found.last().unwrap().ends_with(expected),
            "{code}: {found:?}"
        );
    }
}

#[test]
fn the_refusal_stands_at_the_name_or_the_resource() {
    let (_root, library) = library();
    for (code, reported) in [
        ("u.duo().it().over(\"x\");", "over"),
        ("try (u.ends().v) { }", "."),
    ] {
        let source = in_method(code);
        let Err(CompileError::Source(error)) = compile(&library, &[&source]) else {
            panic!("{code} is accepted");
        };
        let span = error.diagnostic.span;
        assert_eq!(&source[span.start..span.end], reported);
    }
}
