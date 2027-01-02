use super::class_path::{compile, references};
use super::decode_full_class;
use super::inheritance::bridges;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::test_library::class_files::{class_path, erased};

/// `L` has one type parameter and `M` has two. The other classes give them types.
const TYPES: &str = "
    interface L = <E:{O}>{O}
    interface M = <K:{O}V:{O}>{O}
    class Free : - L = <T:{O}>{O}LL<TT;>;
    class Swap : - M = <A:{O}B:{O}>{O}LM<TB;TA;>;
    class Same : - M = <A:{O}B:{O}>{O}LM<TA;TA;>;
    class Fixed : - L = <T:{O}>{O}LL<{S}>;
    class Bound : - L = <T:{O}:Ljava/lang/Runnable;>{O}LL<TT;>;
    class Rows : - L = <T:{O}>{O}LL<[TT;>;
    class Nest : - M = <T:{O}>{O}LM<TT;LL<TT;>;>;
    class Box : - L = <T::LL<{I}>;>{O}LL<{S}>;
    interface Pair = <A:{O}B:Ljava/lang/Number;>{O}
    class Num = <T:Ljava/lang/Number;>{O}
    class Wrap : - L = <T:{O}>{O}LL<LNum<-LNum<*>;>;>;
    class Outer$OfNum : - L = {O}LL<LNum<-LNum<*>;>;>;
    class Outer$Low : - L = <T::LL<{I}>;>{O}LL<{S}>;
    class OfRaw : Free
    class SubRaw : Free = <T:{O}>LFree;
    class Text : Free = LFree<{S}>;
    class Outer = <X:{O}>{O}
    class Outer$In : - L = <T:{O}>{O}LL<TT;>;
    static class Outer$Nested : - L = <T:{O}>{O}LL<TT;>;
    class Outer$Two : - L = <T:{O}>{O}LL<TT;>;
    class Outer$Flat
    class Outer$OfOuter : - L = {O}LL<TX;>;
    class OfFlat : Outer$Flat
    class OfTextFlat : Outer$Flat = LOuter<{S}>.Flat;
    class SubFlat : OfTextFlat = <T::LL<{I}>;>LOfTextFlat;
    interface OneWay : - L = <T:{O}U:{O}>{O}LL<TT;>;
    class Ways : - L OneWay = <T:{O}U:{O}>{O}LL<TU;>;LOneWay<TT;TU;>;
    class SubBound : Free = <T::LL<{S}>;>LFree;
    class OverRaw : OfRaw = <T::LL<{S}>;>LOfRaw;
    class SubText : Text = <T::LL<{I}>;>LText;
    class Limit = <X:Ljava/lang/Number;>{O}
    class Limit$In : Free = <T:{O}>LFree;
    static class Limit$Alone : Free = <T:{O}>LFree;
    class Outer$OfRaw : Free = <T:{O}>LFree;
    class Gone$In : Free = <T:{O}>LFree;
    interface Was
    class OfWas : - Was = <T:{O}>{O}LWas;";

/// What a class gets that overrides a method whose result has the signature `other` by one whose
/// result is `own`: the code of the refusal, or nothing.
fn override_with(own: &str, erased: &str, other: &str) -> Option<DiagnosticCode> {
    let classes = format!("{TYPES}\n class Base\n m(){erased} = {other}");
    let (_root, library) = class_path(&classes);
    let source = format!("class X extends Base {{ public {own} m() {{ return null; }} }}");
    if let Ok(units) = compile(&library, &[&source]) {
        let result = match own.strip_suffix("[]") {
            Some(element) => format!("[L{element};"),
            None => format!("L{own};"),
        };
        let bridge = format!("1 m(){erased} -> virtual X.m(){result}");
        let expected: Vec<_> = (result != erased).then_some(bridge).into_iter().collect();
        let class = decode_full_class(&units[0].classes[0].bytes);
        assert_eq!(bridges(&class), expected, "{own} for {other}");
        return None;
    }
    let (code, message) = refusal(&library, &source);
    let expected = match code {
        SemanticError => "method `m` has another result than the method of `Base`",
        _ => "overriding the generic method `m` is unsupported",
    };
    assert_eq!(message, expected, "{own} for {other}");
    Some(code)
}

#[test]
fn a_method_overrides_one_whose_result_its_own_converts_to() {
    let accepted = None;
    let (refused, open) = (Some(SemanticError), Some(UnsupportedSemantic));
    for (own, other, expected) in [
        // An unchecked conversion of a raw type gives any type arguments.
        ("Free", "LL<{S}>;", accepted),
        ("Swap", "LM<{S}{I}>;", accepted),
        ("Fixed", "LL<{S}>;", accepted),
        ("Fixed", "LL<+{C}>;", accepted),
        ("Fixed", "LL<{I}>;", refused),
        // One type parameter has one type.
        ("Same", "LM<{S}{S}>;", accepted),
        ("Same", "LM<{S}*>;", accepted),
        ("Same", "LM<{S}{I}>;", refused),
        ("Same", "LM<LL<-{O}>;LL<{O}>;>;", refused),
        ("Same", "LM<+{C}{S}>;", open),
        // The type parameter is unknown inside another type.
        ("Nest", "LM<{S}LL<{S}>;>;", open),
        ("Nest", "LM<{S}{S}>;", refused),
        ("Rows", "LL<{S}>;", refused),
        ("Rows", "LL<[{S}>;", open),
        ("Rows", "LL<+[{O}>;", accepted),
        // A bound, different ways, or another number of type arguments leave the answer open.
        ("Bound", "LL<{S}>;", open),
        ("Bound", "LL<*>;", accepted),
        ("Ways", "LL<{S}>;", open),
        ("OfWas", "LWas<{S}>;", open),
        // A class without type parameters has no raw type, and no type arguments pass a raw
        // supertype.
        ("OfRaw", "LL<{S}>;", refused),
        ("OfRaw", "LL<*>;", refused),
        ("SubRaw", "LL<{S}>;", refused),
        // `Box<? super Box<?>>` is below the bound of the type parameter, which a comparison of
        // type arguments does not find. The same holds if a supertype of the class is raw.
        ("Box", "LL<{S}>;", accepted),
        ("Box", "LL<{I}>;", open),
        ("Box", "LL<+LL<{I}>;>;", open),
        ("SubBound", "LL<{S}>;", open),
        ("OverRaw", "LL<{S}>;", open),
        // A type argument is a subtype through its own lower bound.
        ("Wrap", "LL<+Ljava/lang/Number;>;", accepted),
        ("Text", "LL<{S}>;", accepted),
        ("Text", "LL<*>;", accepted),
        ("Text", "LL<+{C}>;", accepted),
        ("Text", "LL<{I}>;", refused),
        ("Text", "LL<-{I}>;", refused),
        ("Text", "LFree<{S}>;", accepted),
    ] {
        let erased = format!("{};", other.split('<').next().unwrap());
        let found = override_with(own, &erased, &format!("(){other}"));
        assert_eq!(found, expected, "{own} for {other}");
    }
    for (own, erased, other, expected) in [
        ("Free[]", "[LL;", "()[LL<{S}>;", accepted),
        ("Fixed[]", "[LL;", "()[LL<{I}>;", refused),
        // Only the class around the other one has type parameters.
        ("OfFlat", "LOuter$Flat;", "()LOuter<{S}>.Flat;", open),
        // Only the array has this supertype, and a class file gives it type arguments.
        (
            "Free[]",
            "Ljava/lang/Cloneable;",
            "()Ljava/lang/Cloneable<{S}>;",
            open,
        ),
        ("Free", "{O}", "()Ljava/lang/Object<{S}>;", open),
        // Whether `String` is a subtype of the type parameter, or the other way round, is open.
        ("Text", "LL;", "<T:{O}>()LL<+TT;>;", open),
        ("Text", "LL;", "<T:{O}>()LL<-TT;>;", open),
        ("Text", "LL;", "<T:{O}>()LL<TT;>;", refused),
        ("String[]", "[{O}", "<T:{O}>()[TT;", refused),
        ("Free", "LL;", "<T:{O}>()LL<+TT;>;", accepted),
    ] {
        let found = override_with(own, erased, other);
        assert_eq!(found, expected, "{own} for {other}");
    }
}

#[test]
fn a_local_class_can_be_the_result() {
    let (_root, library) = class_path(&format!(
        "{TYPES}
         class Base
           m()LL; = ()LL<{{S}}>;"
    ));
    let source = "class X { void f() { class Loc extends Text { } \
                  class Y extends Base { public Loc m() { return null; } } } }";
    compile(&library, &[source]).unwrap();
}

#[test]
fn inherited_results_follow_the_same_rule() {
    let source = "class X extends A implements I { }";
    let accepted = None;
    let (refused, open) = (Some(SemanticError), Some(UnsupportedSemantic));
    for (erased, own, other_erased, other, expected) in [
        ("LFree;", "()LFree<{S}>;", "LL;", "()LL<{S}>;", accepted),
        ("LFree;", "()LFree<{I}>;", "LL;", "()LL<{S}>;", refused),
        ("LFree;", "()LFree<+{S}>;", "LL;", "()LL<{S}>;", refused),
        ("LFree;", "()LFree<+{S}>;", "LL;", "()LL<+{C}>;", accepted),
        ("LFree;", "()LFree<*>;", "LL;", "()LL<*>;", accepted),
        ("LL;", "()LL<+{S}>;", "LL;", "()LL<+{C}>;", accepted),
        ("LL;", "()LL<+{S}>;", "LL;", "()LL<{S}>;", refused),
        ("LL;", "()LL<-{O}>;", "LL;", "()LL<{O}>;", refused),
        (
            "LL;",
            "()LL<LFree<*>;>;",
            "LL;",
            "()LL<LFree<+{C}>;>;",
            refused,
        ),
        // `String` is below the type variable for `B`, and this one is below `Number`.
        (
            "LPair;",
            "()LPair<{S}-{S}>;",
            "LPair;",
            "()LPair<+Ljava/lang/Number;*>;",
            accepted,
        ),
        // `Box<? super Box<?>>` is a `Box<?>`, which is below the type variable, and this one is
        // below `L<Integer>`.
        ("LBox;", "()LBox<-LBox<*>;>;", "LL;", "()LL<{I}>;", accepted),
        // So is `Box<? super L<String>>`, which is an `L<String>`. Without a lower bound it is not.
        ("LBox;", "()LBox<-LL<{S}>;>;", "LL;", "()LL<{I}>;", accepted),
        ("LBox;", "()LBox<*>;", "LL;", "()LL<{I}>;", refused),
        // `Num<? super Num<?>>` is a `Num<?>`, which is below the type variable, and this one is
        // below `Number`. That does not hold for `Num<? super Text>`.
        ("LNum;", "()LNum<-LNum<*>;>;", "{N}", "(){N}", accepted),
        ("LNum;", "()LNum<-LText;>;", "{N}", "(){N}", refused),
        ("LNum;", "()LNum<-LNum<*>;>;", "{I}", "(){I}", refused),
        // The class file of the lower bound is missing.
        ("LNum;", "()LNum<-LGone;>;", "{N}", "(){N}", open),
        (
            "LOuter$Low;",
            "()LOuter<{I}>.Low<-LGone;>;",
            "LL;",
            "()LL<{I}>;",
            open,
        ),
        // The lower bound is in a type argument, or in one of the supertype.
        (
            "LL;",
            "()LL<LNum<-LNum<*>;>;>;",
            "LL;",
            "()LL<+{N}>;",
            accepted,
        ),
        (
            "LOuter$OfNum;",
            "()LOuter<{I}>.OfNum;",
            "LL;",
            "()LL<+{N}>;",
            accepted,
        ),
        // A type parameter of the method is equal to itself and below `Object`.
        (
            "LL;",
            "<T:{O}>()LL<TT;>;",
            "LL;",
            "<T:{O}>()LL<TT;>;",
            accepted,
        ),
        ("LL;", "()LL<{O}>;", "LL;", "<T:{O}>()LL<-TT;>;", accepted),
        ("{O}", "<A:{O}B:TA;>()TB;", "{O}", "<A:{O}B:TA;>()TA;", open),
        // The arguments of the enclosing class are known.
        (
            "LOuter$Two;",
            "()LOuter<{I}>.Two<{S}>;",
            "LL;",
            "()LL<{S}>;",
            accepted,
        ),
        (
            "LOuter$Two;",
            "()LOuter<{I}>.Two<{S}>;",
            "LL;",
            "()LL<{I}>;",
            refused,
        ),
        // The other result is that of the second bound.
        (
            "Ljava/lang/Number;",
            "<T:Ljava/lang/Number;:LL<{I}>;>()TT;",
            "LL;",
            "<T:Ljava/lang/Number;:LL<{I}>;>()LL<{I}>;",
            open,
        ),
        // The raw type of an inner class with type parameters converts like that of another class.
        // The text leaves open what holds if only a class around it has some.
        (
            "LOuter$Nested;",
            "()LOuter$Nested;",
            "LL;",
            "()LL<{S}>;",
            accepted,
        ),
        ("LOuter$In;", "()LOuter$In;", "LL;", "()LL<{S}>;", accepted),
        (
            "LOuter$OfOuter;",
            "()LOuter$OfOuter;",
            "LL;",
            "()LL<{S}>;",
            open,
        ),
        (
            "LOuter$OfOuter;",
            "()LOuter<{I}>.OfOuter;",
            "LL;",
            "()LL<{S}>;",
            refused,
        ),
        // The bound of a type parameter of an enclosing instance counts, and the class file of one
        // can be missing.
        ("LLimit$In;", "()LLimit$In;", "LL;", "()LL<{S}>;", open),
        (
            "LLimit$Alone;",
            "()LLimit$Alone;",
            "LL;",
            "()LL<{S}>;",
            refused,
        ),
        (
            "LOuter$OfRaw;",
            "()LOuter$OfRaw;",
            "LL;",
            "()LL<{S}>;",
            refused,
        ),
        ("LGone$In;", "()LGone$In;", "LL;", "()LL<{S}>;", open),
        // A bound adds no supertype to a type with type arguments.
        (
            "LSubBound;",
            "()LSubBound<LText;>;",
            "LL;",
            "()LL<{S}>;",
            refused,
        ),
        // A type parameter is no raw type.
        (
            "LFree;",
            "<T:LFree<{I}>;>()TT;",
            "LL;",
            "<T:LFree<{I}>;>()LL<{S}>;",
            open,
        ),
        // Only the erasure of a type parameter of the other method replaces it.
        ("LL;", "()LL;", "LL;", "<T::LL<{I}>;>()TT;", accepted),
        ("LL;", "()LL<{S}>;", "LL;", "<T::LL<{I}>;>()TT;", refused),
    ] {
        let (_root, library) = class_path(
            &format!(
                "{TYPES}
             class A
               m(){erased} = {own}
             interface I
               abstract m(){other_erased} = {other}"
            )
            .replace("{N}", "Ljava/lang/Number;"),
        );
        let found = compile(&library, &[source]).err().map(|_| {
            let (code, message) = refusal(&library, source);
            let expected = match code {
                SemanticError => {
                    "the inherited method `m` of `A` has another result than the method of `I`"
                }
                _ => "implementing `m` of `I` with another generic result is unsupported",
            };
            assert_eq!(message, expected, "{own} for {other}");
            code
        });
        assert_eq!(found, expected, "{own} for {other}");
    }
}

#[test]
fn equal_classes_are_compared_without_their_class_files() {
    let (_root, library) = class_path(
        "interface J
           abstract m()LL; = ()LL<{S}>;
         interface K
           abstract m()LL; = ()LL<*>;",
    );
    compile(&library, &["abstract class X implements J, K { }"]).unwrap();
}

#[test]
fn one_of_several_inherited_results_replaces_the_others() {
    let (_root, library) = class_path(&format!(
        "{TYPES}
         class Other : - L = <T:{{O}}>{{O}}LL<TT;>;
         interface I
           abstract m()LL; = ()LL<{{S}}>;
         interface J
           abstract m()LFree;
         interface K
           abstract m()LOther;"
    ));
    let source = "abstract class X implements I, J { static void f(X x) { x.m(); } }";
    assert_eq!(references(&library, source), ["virtual X.m:()LFree;"]);
    let (code, message) = refusal(&library, "abstract class X implements I, J, K { }");
    assert_eq!(code, SemanticError);
    assert!(message.contains("have incompatible results"), "{message}");
}

#[test]
fn a_lower_bound_decides_which_inherited_result_replaces_the_others() {
    let (_root, library) = class_path(&format!(
        "{TYPES}
         interface I
           abstract m()Ljava/lang/Number;
         interface J
           abstract m()LNum; = ()LNum<-LNum<*>;>;"
    ));
    let source = "abstract class X implements I, J { static void f(X x) { x.m(); } }";
    assert_eq!(references(&library, source), ["virtual X.m:()LNum;"]);
}

/// Results of methods without parameters. `K` has a type parameter and extends one interface for
/// each method.
const RESULTS: &str = "
    interface Coll = <E:{O}>{O}
      abstract get(){O} = ()TE;
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
    interface Map = <A:{O}B:{O}>{O}
      abstract key(){O} = ()TA;
    interface Hash : - Map = <A:{O}B:{O}>{O}LMap<TA;TB;>;
    interface G = <E:{O}>{O}
      abstract names()LList; = ()LList<{S}>;
    interface Rows : - Coll = <E:{O}>{O}LColl<LList<TE;>;>;
    interface Sub : - List = <E::LList<{S}>;>{O}LList;
      abstract item()LList; = ()TE;
    class Use
      k()LK; = ()LK<*>;";

/// The descriptor of `o(Object)` or `o(String)` for the argument `u.k().m()` followed by `use_`,
/// where the methods `m` have the results `results`, or the message for a refused call.
fn parameter_for(results: &[&str], use_: &str) -> Result<String, String> {
    let mut classes = RESULTS.to_owned();
    let (mut names, mut supertypes) = (String::new(), String::new());
    for (position, result) in results.iter().enumerate() {
        let erased = erased(result);
        classes += &format!(
            "\n interface I{position} = <T:{{O}}>{{O}}\n abstract m(){erased} = (){result}"
        );
        names += &format!(" I{position}");
        supertypes += &format!("LI{position}<TT;>;");
    }
    classes += &format!("\n interface K : -{names} = <T:{{O}}>{{O}}{supertypes}");
    let (_root, library) = class_path(&classes);
    let source = format!(
        "class X {{ void o(Object x) {{}} void o(String x) {{}} \
         void f(Use u) {{ o(u.k().m(){use_}); }} }}"
    );
    if compile(&library, &[&source]).is_err() {
        let (code, message) = refusal(&library, &source);
        assert_eq!(code, SemanticError, "{results:?}: {message}");
        return Err(message);
    }
    let found = references(&library, &source);
    let (_, descriptor) = found.last().unwrap().split_once("X.o:").unwrap();
    Ok(descriptor.to_owned())
}

#[test]
fn the_type_of_a_call_covers_the_result_of_each_method_that_can_be_preferred() {
    let text = Ok("(Ljava/lang/String;)V".to_owned());
    let object = Ok("(Ljava/lang/Object;)V".to_owned());
    let conflict = Err("reference to method `m` is ambiguous".to_owned());
    for (results, use_, expected) in [
        // Only the raw array converts to both others.
        (
            &["[LList;", "[LList<{I}>;", "[LList<{S}>;"][..],
            "[0].get()",
            &object,
        ),
        // A subtype of all others is preferred, also over a raw type.
        (&["LList<{S}>;", "LList;"], ".get()", &text),
        (&["LList;", "LList<{S}>;"], ".get()", &text),
        (&["[LList;", "[LList<{S}>;"], "[0].get()", &text),
        (
            &["LList<*>;", "LList<{S}>;", "LColl<{S}>;"],
            ".get()",
            &text,
        ),
        // `List<String>` is no `Coll<Integer>`, to which the raw type converts.
        (&["LList<{S}>;", "LList;", "LColl<{I}>;"], ".get()", &object),
        (&["LList<{S}>;", "LColl<{I}>;"], "", &conflict),
        // `T` is not `String`, so only the raw type can take the place of the others.
        (&["LG<TT;>;", "LG;", "LG<{S}>;"], ".names().get()", &object),
        (&["LG;", "LG<TT;>;", "LG<{S}>;"], ".names().get()", &object),
        (&["LG<TT;>;", "LG<{S}>;"], "", &conflict),
        // The results are one type, or one is possible.
        (&["LMap<{S}TT;>;", "LMap<{S}TT;>;"], ".key()", &text),
        (&["LHash<{S}TT;>;", "LMap<{S}TT;>;"], ".key()", &text),
        // `Rows<String>` is a `Coll<List<String>>`, and so the raw type converts to no
        // `Coll<String>`.
        (&["LRows<{S}>;", "LRows;", "LColl<{S}>;"], "", &conflict),
        // `Sub<List<String>>` has only the raw `Coll` as a supertype, so the raw array is left.
        (
            &["[LSub;", "[LSub<LList<{S}>;>;", "[LColl<{S}>;"],
            "[0].item().get()",
            &object,
        ),
        (&["LList;", "LMap<{S}{S}>;"], "", &conflict),
    ] {
        assert_eq!(parameter_for(results, use_), *expected, "{results:?}");
    }
}

/// Whether the call of `r` in `call` is accepted, with `own` as its type. The type that declares
/// it inherits one method with the result `own` and one with the result `other`.
fn is_preferred(own: &str, other: &str, call: &str) -> bool {
    let (own_erased, other_erased) = (erased(own), erased(other));
    let (_root, library) = class_path(
        &format!(
            "{TYPES}
             interface First
               abstract r(){own_erased} = (){own}
               abstract r({{O}}){own_erased} = ({{O}}){own}
             interface Second
               abstract r(){other_erased} = (){other}
               abstract r({{O}}){other_erased} = ({{O}}){other}
             interface Both : - First Second = <U:{{N}}>{{O}}LFirst;LSecond;
             class Use
               any()LBoth; = ()LBoth<*>;
               above()LBoth; = ()LBoth<-{{S}}>;"
        )
        .replace("{N}", "Ljava/lang/Number;"),
    );
    let source =
        format!("class X {{ void two(Object a, Object b) {{}} void f(Use u) {{ {call}; }} }}");
    if compile(&library, &[&source]).is_ok() {
        let found = references(&library, &source);
        let is_call =
            |it: &String| it.starts_with("interface Both.r:(") && it.ends_with(&own_erased);
        assert!(found.iter().any(is_call), "{own} for {other}: {found:?}");
        return true;
    }
    let (code, message) = refusal(&library, &source);
    assert_eq!(code, SemanticError, "{own} for {other}: {message}");
    assert_eq!(message, "reference to method `r` is ambiguous");
    false
}

#[test]
fn only_a_raw_result_converts_to_one_with_type_arguments() {
    for (own, other, expected) in [
        ("LFree;", "LL<{S}>;", true),
        ("[LFree;", "[LL<{S}>;", true),
        ("LFixed;", "LL<{S}>;", true),
        ("LFixed;", "LL<{I}>;", false),
        ("LRows;", "LL<{S}>;", false),
        // A class without type parameters and a type with type arguments are not raw.
        ("LOfRaw;", "LL<{S}>;", false),
        ("LOfFlat;", "LOuter<{S}>.Flat;", false),
        ("[LOfTextFlat;", "[LOuter<{I}>.Flat;", false),
        ("[LSubRaw<{I}>;", "[LL<{S}>;", false),
        // No type arguments pass a raw supertype.
        ("LSubRaw;", "LL<{S}>;", false),
        ("LSubRaw;", "LL<*>;", false),
        ("[LSubRaw;", "[LL<{S}>;", false),
        // The type can be below the bound of its type parameter.
        ("LBox;", "LL<{I}>;", true),
        ("LBox;", "LL<+LL<{I}>;>;", true),
        ("LSubBound;", "LL<{S}>;", true),
        // `L<Integer>` is no supertype of `Text`, which has no type parameters.
        ("LSubText;", "LL<{I}>;", true),
        // Whether the raw type converts is open.
        ("LRows;", "LL<[{S}>;", true),
        ("LBound;", "LL<{S}>;", true),
        ("LOuter$Flat;", "LOuter<{S}>.Flat;", true),
        // This result cannot convert, but a raw type with a bound gives no answer.
        ("[LSubFlat;", "[LOuter<{I}>.Flat;", true),
    ] {
        let found = is_preferred(own, other, "u.any().r()");
        assert_eq!(found, expected, "{own} for {other}");
    }
}

#[test]
fn a_raw_result_can_convert_to_a_type_below_a_lower_bound() {
    // `String` is below the type variable of `Both<? super String>`, and this one below `Number`.
    let (raw, other) = ("LFixed;", "LL<+Ljava/lang/Number;>;");
    for (own, call, expected) in [
        (raw, "u.above().r()", true),
        (raw, "u.any().r()", false),
        // The bound counts only inside the call.
        (raw, "two(u.above(), u.any().r())", false),
        (raw, "two(u.any().r(), u.above())", false),
        (raw, "u.any().r(u.above())", true),
        // A class without type parameters does not convert.
        ("LOfRaw;", "u.any().r(u.above())", false),
    ] {
        assert_eq!(is_preferred(own, other, call), expected, "{own} in {call}");
    }
}
