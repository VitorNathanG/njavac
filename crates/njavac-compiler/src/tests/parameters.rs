//! Calls of methods whose parameters have type arguments (JLS 25 §15.12.2).

use super::class_path::{library_failure, references};
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::test_library::class_files::class_path;

const CLASSES: &str = "
    interface Coll = <E:{O}>{O}
      abstract get(){O} = ()TE;
      abstract put(LColl;)V = (LColl<+TE;>;)V
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
    interface Names : - List = {O}LList<{S}>;
    interface Mid : - List = <T:{O}>{O}LList;
    interface Map = <K:{O}V:{O}>{O}
      abstract put({O}{O}){O} = (TK;TV;)TV;
    interface Holder = <T:{O}>{O}
      abstract text(LList;)V = (LList<{S}>;)V
      abstract own()LList; = ()LList<TT;>;
      abstract same(LList;)V = (LList<TT;>;)V
      abstract add(LColl;)V = (LColl<+TT;>;)V
      abstract add({O})V
      abstract above(LList;)V = (LList<-TT;>;)V
    class Pair = <A:{O}B:{O}>{O}
    interface Large = <T:{O}>{O}
      abstract next()LLarge; = ()LLarge<LPair<TT;TT;>;>;
      abstract box({O})V
      abstract box(LList;)V = (LList<LPair<TT;TT;>;>;)V
    class Bag
      <init>(LList;)V = (LList<{S}>;)V
    class Num = <T:Ljava/lang/Number;>{O}
    interface OfMid = <T::LMid<{I}>;>{O}
      abstract own()LMid; = ()TT;
      abstract wild(LList;)V = (LList<*>;)V
      abstract wild({O})V
    interface OfMidAndRaw = <T::LMid<{I}>;:LList;>{O}
      abstract own()LMid; = ()TT;
    interface Mark
    class Loop = <T::Ljava/lang/Comparable<-LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;>;>{O}
    interface One
      abstract m(LList;)LList; = (LList<{S}>;)LList<{S}>;
    interface Other
      abstract m(LList;)LList; = (LList<{S}>;)LList<*>;
    interface Both : - One Other
    interface AnyOf = <T:{O}>{O}
      abstract r()LList; = ()LList<*>;
    interface OneOf
      abstract r()LList; = ()LList<{S}>;
    interface MidOf
      abstract r()LMid; = ()LMid<{I}>;
    interface MidAndList : - MidOf OneOf
    interface Ofs : - AnyOf OneOf = <T:{O}>{O}LAnyOf<TT;>;LOneOf;
    abstract class Half = <T:{O}>{O}
      m(LList;{O})LList; = (LList<{S}>;TT;)LList<{S}>;
      abstract m(LList;{S})LList; = (LList<{S}>;{S})LList<{S}>;
    class Use
      half()LHalf; = ()LHalf<{S}>;
      midAndList()LMidAndList;
      ofs()LOfs; = ()LOfs<{S}>;
      lower()LList; = ()LList<-{S}>;
      strings()LList; = ()LList<{S}>;
      all()[LList; = ()[LList<{S}>;
      ints()LList; = ()LList<{I}>;
      intArrays()[LList; = ()[LList<{I}>;
      goneArrays()[LList; = ()[LList<LGone;>;
      any()LList; = ()LList<*>;
      objects()LList; = ()LList<{O}>;
      wild()LList; = ()LList<+{S}>;
      mid()LMid; = ()LMid<{I}>;
      integerTypes()[Ljava/lang/Class; = ()[Ljava/lang/Class<{I}>;
      textTypes()[Ljava/lang/Class; = ()[Ljava/lang/Class<{S}>;
      mids()[LMid; = ()[LMid<{I}>;
      rawMids()[LMid;
      boundedByBoth()LOfMidAndRaw; = ()LOfMidAndRaw<*>;
      boundedByMid()LOfMid; = ()LOfMid<*>;
      map()LMap; = ()LMap<{S}LList<{I}>;>;
      holder()LHolder; = ()LHolder<+{S}>;
      typed()LHolder; = ()LHolder<{S}>;
      large()LLarge; = ()LLarge<{S}>;
      local()LList; = ()LList<LX$1Own;>;
      number()LNum; = ()LNum<*>;
      loop()LLoop; = ()LLoop<*>;
    class Take
      static text(LList;)LList; = (LList<{S}>;)LList<{S}>;
      static upper(LList;)LList; = (LList<+{C}>;)LList<{S}>;
      static array([LList;)LList; = ([LList<{S}>;)LList<{S}>;
      static uppers([LList;)LList; = ([LList<+{C}>;)LList<{S}>;
      static varargs many([LList;)LList; = ([LList<{S}>;)LList<{S}>;
      static pair(LList;LList;)LList; = (LList<*>;LList<*>;)LList<{S}>;
      static two(LList;)V = (LList<{S}>;)V
      static two(LColl;)V = (LColl<{I}>;)V
      static spec(LList;)V = (LList<*>;)V
      static spec(LColl;)V = (LColl<{S}>;)V
      static sub(LColl;)V = (LColl<*>;)V
      static sub(LList;)V = (LList<{S}>;)V
      static num(LColl;)V = (LColl<+{C}>;)V
      static num(LList;)V = (LList<+{C}>;)V
      static wide(J)V
      static wide(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<{I}>;)V
      static box({O})V
      static box(LList;)V = (LList<{S}>;)V
      static kind({O})V
      static kind(Ljava/lang/Class;)V = (Ljava/lang/Class<{S}>;)V
      static mix(Ljava/lang/Class;LList;)V = (Ljava/lang/Class<+{C}>;LList<{S}>;)V
      static mixed(LList;Ljava/lang/Class;)V = (LList<{S}>;Ljava/lang/Class<+{C}>;)V
      static same(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<{I}>;)V
      static differs(Ljava/lang/Comparable;)V = (Ljava/lang/Comparable<{S}>;)V
      static bound({O})V
      static bound(LNum;)V = (LNum<+Ljava/lang/Number;>;)V
      static marks(LList;)V = (LList<+LMark;>;)V
      static loop(LLoop;)V = (LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;)V
      static loops(LList;)V = (LList<+LLoop<*>;>;)V
      static loops(LColl;)V = (LColl<+LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;>;)V
      static localFirst(LX$1Own;)V
      static localFirst({O})V = <T:{O}>(TT;)V
      static genericFirst({O})V = <T:{O}>(TT;)V
      static genericFirst(LX$1Own;)V";

const PROGRAM: &str = "class X {
    static void o(Object x) { } static void o(String x) { }
    void f(Use u, List raw, List[] raws, Names names, Holder h, Both b, Ofs ofs, OfMid ofMid,
        boolean c) {";

#[test]
fn type_arguments_select_the_method() {
    let (_root, library) = class_path(CLASSES);
    let list = "(LList;)V";
    let coll = "(LColl;)V";
    let object = "(Ljava/lang/Object;)V";
    let text = "(Ljava/lang/String;)V";
    for (body, expected) in [
        ("Take.two(u.strings());", list),
        ("Take.two(u.ints());", coll),
        ("Take.sub(u.strings());", list),
        ("Take.sub(raw);", list),
        ("Take.sub(u.ints());", coll),
        ("Take.num(u.wild());", list),
        ("Take.box(u.strings());", list),
        ("Take.box(raw);", list),
        // The superclass of `Mid<Integer>` is a raw type, but no chain of conversions can have
        // both that type and `List<String>` (JLS 25 §5.3).
        ("Take.box(u.mid());", object),
        ("Take.box(u.boundedByMid().own());", object),
        // The other bound is the raw type.
        ("Take.box(u.boundedByBoth().own());", list),
        ("Take.box(u.ints());", object),
        ("Take.box(c ? u.strings() : u.ints());", object),
        // A wildcard has the bound of its type parameter, which is `Object` for a list.
        ("Take.bound(u.number());", "(LNum;)V"),
        ("u.typed().add(u.any());", object),
        ("Take.same(1);", "(Ljava/lang/Comparable;)V"),
        // A method that applies without boxing comes first.
        ("Take.wide(1);", "(J)V"),
        ("new Bag(u.strings());", list),
        ("u.typed().same(u.strings());", list),
        ("u.typed().add(u.wild());", coll),
        ("u.typed().add(u.ints());", object),
        ("u.holder().add(u.strings());", object),
        // The type argument of the holder has no lower bound, but a raw type converts to each one.
        ("u.holder().add(raw);", coll),
        // Each type is a subtype of `Object`.
        ("u.holder().above(u.objects());", list),
        ("h.text(u.ints());", list),
        // An unchecked conversion erases the result.
        ("o(Take.text(u.strings()).get());", text),
        ("o(Take.text(names).get());", text),
        ("o(Take.text(null).get());", text),
        ("o(Take.text(raw).get());", object),
        ("o(Take.upper(u.wild()).get());", text),
        ("o(Take.upper(raw).get());", object),
        ("o(Take.array(raws).get());", object),
        ("o(Take.array(u.all()).get());", text),
        ("o(Take.array(u.intArrays()).get());", object),
        ("o(Take.many(u.strings(), names).get());", text),
        ("o(Take.many(u.strings(), raw).get());", object),
        ("o(Take.many(raw, u.strings()).get());", object),
        ("o(Take.text(c ? raw : names).get());", object),
        // Both arguments decide, of which one perhaps needs the conversion.
        ("o(Take.pair((c ? raws : u.all())[0], raw).get());", object),
        ("o(Take.pair(raw, (c ? raws : u.all())[0]).get());", object),
        // Two methods have the signature, and one result is preferred.
        ("o(b.m(u.strings()).get());", text),
        ("o(b.m(raw).get());", object),
        // Only one of two methods with the signature is concrete.
        ("o(u.half().m(u.strings(), \"\").get());", text),
        ("o(u.half().m(raw, \"\").get());", object),
    ] {
        let found = references(&library, &format!("{PROGRAM} {body} }} }}"));
        let (_, descriptor) = found.last().unwrap().split_once(':').unwrap();
        assert_eq!(descriptor, expected, "{body}");
    }
    let put = references(
        &library,
        &format!("{PROGRAM} u.map().put(\"a\", u.ints()); u.map().put(\"a\", raw); }} }}"),
    );
    assert_eq!(put.iter().filter(|it| it.contains("Map.put")).count(), 2);
}

#[test]
fn other_type_arguments_are_refused() {
    let (_root, library) = class_path(CLASSES);
    let no_method = "no suitable overload found for";
    let is_ambiguous = "is ambiguous";
    let type_argument = "a type argument whose effect is not known in a call of";
    let mismatch = "a mismatch in the class files in a call of";
    let generic = "a candidate with type parameters in a call of";
    for (body, code, reason) in [
        ("Take.text(u.ints());", SemanticError, no_method),
        ("Take.text(u.any());", SemanticError, no_method),
        ("Take.text(u.mid());", SemanticError, no_method),
        ("Take.upper(u.ints());", SemanticError, no_method),
        (
            "Take.many(u.strings(), u.ints());",
            SemanticError,
            no_method,
        ),
        ("Take.differs(1);", SemanticError, no_method),
        // The array converts, but it is not known whether that erases the result.
        (
            "o(Take.uppers(u.goneArrays()).get());",
            UnsupportedSemantic,
            "a type argument whose effect is not known in the result of",
        ),
        ("new Bag(u.ints());", SemanticError, no_method),
        ("u.map().put(\"a\", u.strings());", SemanticError, no_method),
        ("u.strings().put(u.ints());", SemanticError, no_method),
        // The type argument of `(c ? .. : ..)[0]` is not known, as this is no operand of the call.
        // But one argument is certainly wrong, whatever the other one is.
        (
            "Take.mix((c ? u.textTypes() : u.integerTypes())[0], u.ints());",
            SemanticError,
            no_method,
        ),
        (
            "Take.mixed(u.ints(), (c ? u.textTypes() : u.integerTypes())[0]);",
            SemanticError,
            no_method,
        ),
        (
            "Take.mix((c ? u.textTypes() : u.integerTypes())[0], u.strings());",
            UnsupportedSemantic,
            type_argument,
        ),
        (
            "Take.mixed(u.strings(), (c ? u.textTypes() : u.integerTypes())[0]);",
            UnsupportedSemantic,
            type_argument,
        ),
        // The supertypes of a local class are not compared with a type argument of a class file.
        (
            "class Own { } Take.mix(Own.class, u.strings());",
            UnsupportedSemantic,
            mismatch,
        ),
        // An unchecked conversion makes no method more specific.
        ("Take.two(raw);", SemanticError, is_ambiguous),
        ("Take.two(null);", SemanticError, is_ambiguous),
        ("Take.spec(raw);", SemanticError, is_ambiguous),
        ("Take.spec(names);", SemanticError, is_ambiguous),
        (
            "Take.kind((c ? u.textTypes() : u.integerTypes())[0]);",
            UnsupportedSemantic,
            type_argument,
        ),
        ("Take.text(u.lower());", SemanticError, no_method),
        // No unchecked conversion starts at the result `Mid<Integer>` (JLS 25 §8.4.5).
        ("u.midAndList().r();", SemanticError, is_ambiguous),
        // One of the two results can be raw.
        (
            "(c ? ofs : u.ofs()).r().get();",
            UnsupportedSemantic,
            "a type argument whose effect is not known in the result of",
        ),
        ("u.holder().same(u.any());", SemanticError, no_method),
        // The value can be raw, and then it converts.
        (
            "Take.box((c ? u.mids() : u.rawMids())[0]);",
            UnsupportedSemantic,
            type_argument,
        ),
        // The receiver can be raw, and then the argument is a subtype of the parameter type.
        (
            "(c ? ofMid : u.boundedByMid()).wild(u.mid());",
            UnsupportedSemantic,
            type_argument,
        ),
        // The receiver can be raw, and then the method accepts the argument.
        (
            "(c ? h : u.typed()).text(u.ints());",
            UnsupportedSemantic,
            type_argument,
        ),
        // The parameter has too many types.
        (
            "u.large().next().next().next().next().next().next().next().next().next()\
             .box(u.ints());",
            UnsupportedSemantic,
            type_argument,
        ),
        // The class file does not mean the local class.
        (
            "class Own implements Mark { } Take.marks(u.local());",
            UnsupportedSemantic,
            mismatch,
        ),
        // The bound of the type parameter repeats the question, so no chain of supertypes ends.
        ("Take.loop(u.loop());", SemanticError, no_method),
        // For the same reason, neither parameter type is more specific.
        ("Take.loops(null);", SemanticError, "is ambiguous"),
        // Neither method has parameter types, and the first one counts.
        (
            "class Own { } Take.localFirst(u.any());",
            UnsupportedSemantic,
            mismatch,
        ),
        (
            "class Own { } Take.genericFirst(u.any());",
            UnsupportedSemantic,
            generic,
        ),
    ] {
        let (found, message) = refusal(&library, &format!("{PROGRAM} {body} }} }}"));
        assert_eq!(found, code, "{body}: {message}");
        assert!(message.contains(reason), "{body}: {message}");
    }
}

#[test]
fn an_import_by_name_hides_only_a_method_with_equal_type_arguments() {
    let classes = "
        interface List = <E:{O}>{O}
        class p/ByName
          static m(LList;)V = (LList<{S}>;)V
        class p/Same
          static m(LList;)V = (LList<{S}>;)V
        class p/Different
          static m(LList;)V = (LList<{I}>;)V
        class Use
          strings()LList; = ()LList<{S}>;
          ints()LList; = ()LList<{I}>;";
    let (_root, library) = class_path(classes);
    for (on_demand, argument, expected) in [
        ("Same", "strings", Some("ByName")),
        ("Same", "ints", None),
        ("Different", "strings", Some("ByName")),
        ("Different", "ints", Some("Different")),
    ] {
        let source = format!(
            "import static p.ByName.m; import static p.{on_demand}.*; \
             class X {{ void f(Use u) {{ m(u.{argument}()); }} }}"
        );
        match expected {
            Some(owner) => {
                let found = references(&library, &source);
                assert_eq!(
                    found.last().unwrap(),
                    &format!("static p/{owner}.m:(LList;)V")
                );
            }
            None => assert_eq!(refusal(&library, &source).0, SemanticError),
        }
    }
}

#[test]
fn a_method_that_can_only_hide_others_does_not_need_its_classes() {
    let classes = "
        interface List = <E:{O}>{O}
        class p/ByName
          static m(LList;Lgone/C;)V = (LList<{S}>;Lgone/C;)V
        class p/OnDemand
          static varargs m(I[{O})V";
    let source = "import static p.ByName.m; import static p.OnDemand.*; \
                  class X { void f(Object o) { m(1, o, o); } }";
    let (root, library) = class_path(classes);
    let expected = "static p/OnDemand.m:(I[Ljava/lang/Object;)V";
    assert_eq!(references(&library, source).last().unwrap(), expected);
    let damaged = root.write("d/gone/C.class", b"damaged");
    let library = root.library(&["d"]);
    assert_eq!(references(&library, source).last().unwrap(), expected);
    // A method that the call can select needs them.
    let source = "import static p.ByName.m; class X { void f(Object o) { m(null, o); } }";
    assert_eq!(library_failure(&library, source).0, Some(damaged));
}

#[test]
fn the_first_method_without_an_answer_gives_the_reason() {
    let (root, _library) = class_path(
        "interface Coll = <E:{O}>{O}
         interface List : - Coll = <E:{O}>{O}LColl<TE;>;
         class Use
           integerTypes()[Ljava/lang/Class; = ()[Ljava/lang/Class<{I}>;
           textTypes()[Ljava/lang/Class; = ()[Ljava/lang/Class<{S}>;
           strings()LList; = ()LList<{S}>;
         class ArgumentFirst
           static m(Ljava/lang/Class;LList;)V = (Ljava/lang/Class<{S}>;LList<{S}>;)V
           static m(Ljava/lang/Class;LColl;)V = (Ljava/lang/Class<*>;LColl<+Lgone/C;>;)V
         class FileFirst
           static m(Ljava/lang/Class;LColl;)V = (Ljava/lang/Class<*>;LColl<+Lgone/C;>;)V
           static m(Ljava/lang/Class;LList;)V = (Ljava/lang/Class<{S}>;LList<{S}>;)V",
    );
    root.write("d/gone/C.class", b"damaged");
    let library = root.library(&["d"]);
    for (class, reason) in [
        ("ArgumentFirst", "a type argument whose effect is not known"),
        ("FileFirst", "a missing or damaged class file"),
    ] {
        let source = format!(
            "class X {{ void f(Use u, boolean c) {{ {class}.m((c ? u.textTypes() : u.integerTypes())[0], u.strings()); }} }}"
        );
        let message = format!("{reason} in a call of method `m` is unsupported");
        assert_eq!(refusal(&library, &source), (UnsupportedSemantic, message));
    }
}

/// Class files of different versions can have both methods, of which neither implements the other.
#[test]
fn a_method_with_other_type_arguments_is_no_implementation() {
    let (_root, library) = class_path(
        "interface List = <E:{O}>{O}
         abstract class Open = <T:{O}>{O}
           abstract m(LList;)V = (LList<{I}>;)V
         interface Finished
           m(LList;)V = (LList<{S}>;)V
         abstract class Plain : Open Finished = LOpen<{S}>;LFinished;
         abstract class Unfinished : Open Finished = <T:{O}>LOpen<TT;>;LFinished;
         class Use
           strings()LList; = ()LList<{S}>;",
    );
    for class in ["Plain", "Unfinished"] {
        let source = format!("class X {{ void f({class} p, Use u) {{ p.m(u.strings()); }} }}");
        let (code, message) = refusal(&library, &source);
        assert_eq!(code, UnsupportedSemantic, "{class}");
        assert!(
            message.contains("the JVM finds another method"),
            "{class}: {message}"
        );
    }
}
