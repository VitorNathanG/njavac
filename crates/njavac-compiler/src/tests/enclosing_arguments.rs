//! Members, supertypes and bounds of inner classes whose types name type parameters of the classes
//! around them (JLS 25 §4.5, §4.5.2, §5.1.10, §6.4.1, §8.1.3).

use super::class_path::{compile, library_failure, references};
use super::decode_full_class;
use super::inheritance::bridges;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{N}` stands for `Number`.
const CLASSES: &str = "
    interface List = <E:{O}>{O}
      abstract get(){O} = ()TE;
    class Outer = <A:{O}B:{O}>{O}
      flat()LOuter$Flat; = ()LOuter<TA;TB;>.Flat;
      swapped()LOuter$Flat; = ()LOuter<TB;TA;>.Flat;
      flats()[LOuter$Flat; = ()[LOuter<TA;TB;>.Flat;
      wild()LList; = ()LList<+LOuter<TA;TB;>.Flat;>;
    class Outer$Base
      inherited(){O} = ()TA;
    class Outer$Flat : Outer$Base List = LOuter<TA;TB;>.Base;LList<TB;>;
      field field {O} = TB;
      first(){O} = ()TA;
      second(){O} = ()TB;
      take(LList;)V = (LList<TA;>;)V
      take({O})V
    class Outer$Swapped : Outer$Base = LOuter<TB;TA;>.Base;
    class Outer$Flat$Deep = <S:{O}>{O}
    class Outer$Bare : - List
    class Outer$Alone : Lost
      <init>(LOuter;LList;)V = (LList<TA;>;)V
    class Outer$Make
      <init>(LOuter;LList;{O})V = (LList<TA;>;TB;)V
      <init>(LOuter;{O}{O})V
    class OfOuter : Outer = LOuter<{S}{I}>;
    class LowOuter : OfOuter = <X:{O}>LOfOuter;
    class RawOuter : Outer = <X:{O}>LOuter;
    class PassOuter : Outer = <X:{O}>LOuter<{I}TX;>;
    class Has = <Z:LOuter<{S}{I}>;>{O}
      get()LOuter; = ()TZ;
    class Outer$Mid = <C:{O}>{O}
    class Outer$Mid$In
      first(){O} = ()TA;
      second(){O} = ()TB;
      third(){O} = ()TC;
    class Outer$Mid$Turned : Outer$Mid$In = LOuter<TB;TA;>.Mid<TC;>.In;
    class Bound = <A:{O}B:TA;>{O}
    class Bound$Base
      first(){O} = ()TA;
      size()I
    class Bound$In = <A:{O}>{O}
      get(){O} = ()TB;
    class Bound$Own = <A:{O}U:TA;>{O}
      get(){O} = ()TU;
    class Bound$ByA = <U:TA;>{O}
      get(){O} = ()TU;
    class Bound$ByBase = <U:LBound<TA;TB;>.Base;>{O}
      get()LBound$Base; = ()TU;
    class Throws = <E:Ljava/lang/Exception;>{O}
    class Throws$In
      <init>(LThrows;I)V throws java/lang/Exception = (I)V^TE;
      run()V throws java/lang/Exception = ()V^TE;
    class Mine : java/lang/Exception
    class Top = <T:{O}>{O}
    class Top$Base
      get(){O} = ()TT;
      k({O})V = (TT;)V
    class Top$In : Top$Base = LTop<TT;>.Base;
    class BelowTop : Top$In = LTop<{S}>.In;
    static class Top$Stat = <X:{O}>{O}
      static field shared {O} = TX;
      base()LTop$Base; = ()LTop<TT;>.Base;
    class BelowStat : Top$Stat = <T:{O}>LTop$Stat<TT;>;
    class Lists
      static m([LList;)V = ([LList<{S}>;)V
      static varargs m([{O})V
    class StaticLists : Lists = <T:{O}>LLists;
      static m([LList;)V = ([LList<TT;>;)V
    class Top$Gone$In
      get(){O} = ()TT;
    class Top$Below : Lost
      field list LList; = LList<TT;>;
    class Orphan : Lost = <T:{O}>LLost;
    class Orphan$In
    class Use
      mid()LOuter$Mid; = ()LOuter<{S}{I}>.Mid<Ljava/lang/Long;>;
      rawOuter()LRawOuter; = ()LRawOuter<{S}>;
      passOuter()LPassOuter; = ()LPassOuter<{S}>;
      has()LHas; = ()LHas<*>;
      thrower()LThrows; = ()LThrows<LMine;>;
      anyThrower()LThrows; = ()LThrows<*>;
      orphan()LOrphan; = ()LOrphan<{S}>;
      outer()LOuter; = ()LOuter<{S}{I}>;
      numbers()LOuter; = ()LOuter<+{N}*>;
      flat()LOuter$Flat; = ()LOuter<{S}{I}>.Flat;
      swapped()LOuter$Swapped; = ()LOuter<{S}{I}>.Swapped;
      three()LOuter$Mid$In; = ()LOuter<{S}{I}>.Mid<Ljava/lang/Long;>.In;
      turned()LOuter$Mid$Turned; = ()LOuter<{S}{I}>.Mid<Ljava/lang/Long;>.Turned;
      strings()LList; = ()LList<{S}>;
      integers()LList; = ()LList<{I}>;
      boundIn()LBound$In; = ()LBound<{I}*>.In<{S}>;
      own()LBound$Own; = ()LBound<{S}*>.Own<{I}*>;
      byA()LBound$ByA; = ()LBound<{S}*>.ByA<*>;
      byString()LBound$ByA; = ()LBound<{S}*>.ByA<{S}>;
      byBase()LBound$ByBase; = ()LBound<{S}*>.ByBase<*>;
      throwing()LThrows$In; = ()LThrows<LMine;>.In;
      stat()LBelowStat; = ()LBelowStat<{S}>;
      lists()LStaticLists; = ()LStaticLists<{S}>;
      gone()LTop$Gone$In; = ()LTop<{S}>.Gone.In;
      below()LTop$Below; = ()LTop<{S}>.Below;
    class Take
      static of({O})V
      static of({S})V
      static of({N})V
      static of({I})V
      static of(Ljava/lang/Long;)V
      static list(LList;)V = (LList<{I}>;)V
      static list({O})V";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", "Ljava/lang/Number;"))
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u) {{ {code} }} }}")
}

#[test]
fn a_name_in_a_member_means_the_argument_of_its_declaration() {
    let (_root, library) = library();
    let [object, string, integer, number, long] =
        ["Object", "String", "Integer", "Number", "Long"].map(|it| format!("Ljava/lang/{it};"));
    for (value, parameter) in [
        ("u.flat().first()", &string),
        ("u.flat().second()", &integer),
        ("u.flat().field", &integer),
        ("u.flat().inherited()", &string),
        // The class gives its superclass the arguments in the other order.
        ("u.swapped().inherited()", &integer),
        // The type of the member has the arguments of the receiver.
        ("u.outer().flat().first()", &string),
        ("u.outer().swapped().first()", &integer),
        ("u.outer().flats()[0].first()", &string),
        ("u.outer().wild().get().first()", &string),
        ("u.numbers().flat().first()", &number),
        ("u.numbers().flat().second()", &object),
        // Each level has its own arguments.
        ("u.three().first()", &string),
        ("u.three().second()", &integer),
        ("u.three().third()", &long),
        ("u.turned().first()", &integer),
        ("u.turned().second()", &string),
        ("u.turned().third()", &long),
        // The bound of a type parameter names the one of its own class.
        ("u.boundIn().get()", &integer),
        ("u.own().get()", &integer),
        // A created object has the arguments of the value that encloses it.
        ("u.outer().new Flat().first()", &string),
        ("u.outer().new Flat().second()", &integer),
        ("u.outer().new Swapped().inherited()", &integer),
        ("u.numbers().new Flat().first()", &number),
        ("u.mid().new In().first()", &string),
        ("u.mid().new In().third()", &long),
        ("u.mid().new Turned().first()", &integer),
        ("new OfOuter().new Flat().second()", &integer),
        // `OfOuter` has type arguments also below a raw type, and `RawOuter` has none for `Outer`.
        ("new LowOuter().new Flat().second()", &integer),
        ("u.rawOuter().new Flat().first()", &object),
        ("new Outer().new Flat().first()", &object),
        ("u.passOuter().new Flat().second()", &string),
        ("new PassOuter().new Flat().first()", &object),
        // A type variable has the members of its bound.
        ("u.has().get().new Flat().first()", &string),
        // Without its own type arguments, the class is raw.
        ("new OfOuter().new Mid().new In().first()", &object),
        // A type argument needs no bound.
        ("u.byString().get()", &string),
    ] {
        let found = references(&library, &in_method(&format!("Take.of({value});")));
        let expected = format!("static Take.of:({parameter})V");
        assert_eq!(found.last(), Some(&expected), "{value}");
    }
    for (call, expected) in [
        ("u.flat().take(u.strings())", "take:(LList;)V"),
        ("u.flat().take(u.integers())", "take:(Ljava/lang/Object;)V"),
        ("Take.list(u.flat())", "list:(LList;)V"),
        (
            "Take.list(u.outer().swapped())",
            "list:(Ljava/lang/Object;)V",
        ),
        ("u.byBase().get().size()", "size:()I"),
        // The raw supertype converts only below a raw type.
        (
            "Take.list(u.outer().new Bare())",
            "list:(Ljava/lang/Object;)V",
        ),
        ("Take.list(new Outer().new Bare())", "list:(LList;)V"),
        (
            "u.outer().new Make(u.strings(), 1)",
            "(LOuter;LList;Ljava/lang/Object;)V",
        ),
        (
            "u.outer().new Make(u.strings(), \"\")",
            "(LOuter;Ljava/lang/Object;Ljava/lang/Object;)V",
        ),
        (
            "u.outer().new Make(u.integers(), 1)",
            "(LOuter;Ljava/lang/Object;Ljava/lang/Object;)V",
        ),
    ] {
        let found = references(&library, &in_method(&format!("{call};")));
        assert!(
            found.last().unwrap().ends_with(expected),
            "{call}: {found:?}"
        );
    }
}

#[test]
fn an_inner_class_throws_the_exception_that_the_type_argument_names() {
    let (_root, library) = library();
    let handled = "try { u.throwing().run(); } catch (Mine e) { }";
    references(&library, &in_method(handled));
    let handled = "try { u.thrower().new In(1); } catch (Mine e) { }";
    references(&library, &in_method(handled));
    for code in [
        "u.throwing().run();",
        "u.thrower().new In(1);",
        // The erasure and the bound are `Exception`.
        "try { new Throws().new In(1); } catch (Mine e) { }",
        "try { u.anyThrower().new In(1); } catch (Mine e) { }",
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, SemanticError, "{code}: {message}");
        assert!(message.contains("unreported"), "{code}: {message}");
    }
}

#[test]
fn a_generic_member_of_a_parameterized_type_needs_type_arguments() {
    let (_root, library) = library();
    for value in [
        "new Outer()",
        "new OfOuter()",
        "new LowOuter()",
        "new PassOuter()",
        "u.has().get()",
    ] {
        references(&library, &in_method(&format!("{value}.new Mid();")));
    }
    let raw_or_not = "(u == null ? u.outer() : new Outer())";
    for (value, expected) in [
        ("u.outer()", SemanticError),
        ("u.numbers()", SemanticError),
        // The superclass is raw, but not the type.
        ("u.rawOuter()", SemanticError),
        ("u.passOuter()", SemanticError),
        (raw_or_not, UnsupportedSemantic),
    ] {
        let (code, message) = refusal(&library, &in_method(&format!("{value}.new Mid();")));
        assert_eq!(code, expected, "{value}: {message}");
        assert!(message.contains("`Mid`"), "{value}: {message}");
    }
    // `Flat` has no type parameters, but the type of the value has type arguments.
    let (code, message) = refusal(&library, &in_method("u.flat().new Deep();"));
    assert_eq!(code, SemanticError, "{message}");
    references(&library, &in_method("new Outer().new Flat().new Deep();"));
}

#[test]
fn a_source_class_overrides_a_method_with_the_type_argument() {
    let (_root, library) = library();
    let source = "class X extends BelowTop { public void k(String s) { } }";
    let units = compile(&library, &[source]).unwrap();
    let class = decode_full_class(&units[0].classes[0].bytes);
    let bridge = "1 k(Ljava/lang/Object;)V -> virtual X.k(Ljava/lang/String;)V";
    assert_eq!(bridges(&class), [bridge]);
}

#[test]
fn a_name_without_a_type_is_refused() {
    let (_root, library) = library();
    let result = "a type argument whose effect is not known in the result of method";
    for (code, cause) in [
        // A captured type argument keeps a type parameter of the class around in its bound.
        ("Take.of(u.byA().get());", result),
        ("Take.of(u.byBase().get().first());", result),
        // The `T` of a subclass is another one than that around the static class.
        ("Take.of(u.stat().base().get());", result),
        // A static member has no type parameter of its class.
        (
            "Take.of(u.stat().shared);",
            "a type argument whose effect is not known in the type of field",
        ),
        (
            "u.lists().m(null, null);",
            "a type whose methods `m` depend on a type argument whose effect is not known",
        ),
        (
            "Take.of(u.gone().get());",
            "a missing or damaged class file",
        ),
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, UnsupportedSemantic, "{code}: {message}");
        assert!(message.contains(cause), "{code}: {message}");
    }
}

#[test]
fn a_member_with_a_type_parameter_needs_the_supertypes_of_its_class() {
    let (_root, library) = library();
    for code in [
        "Take.of(u.below().list);",
        "u.orphan().new In();",
        "u.outer().new Alone(u.strings());",
    ] {
        let (_, reason) = library_failure(&library, &in_method(code));
        assert!(reason.contains("Lost"), "{code}: {reason}");
    }
    references(&library, &in_method("new Orphan().new In();"));
    references(&library, &in_method("new Outer().new Alone(u.strings());"));
}
