use super::class_path::{compile, references};
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::test_library::class_files::class_path;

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
    class OfRaw : Free
    class Text : Free = LFree<{S}>;
    class Outer = <X:{O}>{O}
    class Outer$In : - L = <T:{O}>{O}LL<TT;>;
    static class Outer$Nested : - L = <T:{O}>{O}LL<TT;>;
    class Outer$Two : - L = <T:{O}>{O}LL<TT;>;
    interface OneWay : - L = <T:{O}U:{O}>{O}LL<TT;>;
    class Ways : - L OneWay = <T:{O}U:{O}>{O}LL<TU;>;LOneWay<TT;TU;>;
    interface Was
    class OfWas : - Was = <T:{O}>{O}LWas;";

/// Whether a class can override a method whose result has the signature `other` by one whose
/// result is `own`.
fn overrides(own: &str, erased: &str, other: &str) -> bool {
    let classes = format!("{TYPES}\n class Base\n m(){erased} = (){other}");
    let (_root, library) = class_path(&classes);
    let source = format!("class X extends Base {{ public {own} m() {{ return null; }} }}");
    match compile(&library, &[&source]) {
        Ok(_) => true,
        Err(_) => {
            let message = "overriding the generic method `m` is unsupported".to_owned();
            assert_eq!(refusal(&library, &source), (UnsupportedSemantic, message));
            false
        }
    }
}

#[test]
fn a_method_overrides_one_whose_result_its_own_converts_to() {
    for (own, other, expected) in [
        // An unchecked conversion of a raw type gives any type arguments.
        ("Free", "LL<{S}>;", true),
        ("Swap", "LM<{S}{I}>;", true),
        ("Same", "LM<{S}{I}>;", false),
        ("Fixed", "LL<{I}>;", false),
        ("Bound", "LL<{S}>;", false),
        ("Rows", "LL<{S}>;", false),
        ("Ways", "LL<{S}>;", false),
        ("OfWas", "LWas<{S}>;", false),
        // A class without type parameters has no raw type.
        ("OfRaw", "LL<{S}>;", false),
        ("Text", "LL<{S}>;", true),
        ("Text", "LL<*>;", true),
        ("Text", "LL<{I}>;", false),
        ("Text", "LL<+{C}>;", false),
        ("Text", "LFree<{S}>;", true),
    ] {
        let erased = format!("{};", other.split('<').next().unwrap());
        assert_eq!(
            overrides(own, &erased, other),
            expected,
            "{own} for {other}"
        );
    }
    assert!(overrides("Free[]", "[LL;", "[LL<{S}>;"));
}

#[test]
fn inherited_results_follow_the_same_rule() {
    let inherited = |erased: &str, own: &str, other: &str| {
        class_path(&format!(
            "{TYPES}
             class A
               m(){erased} = {own}
             interface I
               abstract m()LL; = {other}"
        ))
    };
    let source = "class X extends A implements I { }";
    for (erased, own, other, expected) in [
        ("LFree;", "()LFree;", "()LL<{S}>;", true),
        ("LFree;", "()LFree<{S}>;", "()LL<{S}>;", true),
        ("LFree;", "()LFree<{I}>;", "()LL<{S}>;", false),
        ("LFree;", "()LFree<+{S}>;", "()LL<{S}>;", false),
        ("LFree;", "()LFree<*>;", "()LL<*>;", true),
        ("LL;", "()LL<{S}>;", "()LL<*>;", true),
        ("LL;", "()LL<+{S}>;", "()LL<{S}>;", false),
        ("LOuter$Two;", "()LOuter<{I}>.Two<{S}>;", "()LL<{S}>;", true),
        (
            "LOuter$Two;",
            "()LOuter<{I}>.Two<{S}>;",
            "()LL<{I}>;",
            false,
        ),
        // The other result is that of the second bound.
        (
            "Ljava/lang/Number;",
            "<T:Ljava/lang/Number;:LL<{I}>;>()TT;",
            "<T:Ljava/lang/Number;:LL<{I}>;>()LL<{I}>;",
            false,
        ),
        // Only an inner class has a raw type because of its enclosing class.
        ("LOuter$Nested;", "()LOuter$Nested;", "()LL<{S}>;", true),
        ("LOuter$In;", "()LOuter$In;", "()LL<{S}>;", false),
        // A type parameter is no raw type.
        (
            "LFree;",
            "<T:LFree<{I}>;>()TT;",
            "<T:LFree<{I}>;>()LL<{S}>;",
            false,
        ),
        // Only the erasure of a type parameter of the other method replaces it.
        ("LL;", "()LL;", "<T::LL<{I}>;>()TT;", true),
        ("LL;", "()LL<{S}>;", "<T::LL<{I}>;>()TT;", false),
    ] {
        let (_root, library) = inherited(erased, own, other);
        let result = compile(&library, &[source]);
        assert_eq!(
            result.is_ok(),
            expected,
            "{own} for {other}: {:?}",
            result.err()
        );
        if !expected {
            let (code, message) = refusal(&library, source);
            assert_eq!(code, UnsupportedSemantic, "{own}");
            assert!(message.contains("with another generic result"), "{message}");
        }
    }
}

#[test]
fn equal_classes_are_compared_without_their_supertypes() {
    let (_root, library) = class_path(
        "interface L : - Gone = <E:{O}>{O}LGone;
         interface J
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
    class Use
      k()LK; = ()LK<*>;";

/// The descriptor of `o(Object)` or `o(String)` for the argument `u.k().m()` followed by `use_`,
/// where the methods `m` have the results `results`, or the message for a refused call.
fn parameter_for(results: &[&str], use_: &str) -> Result<String, String> {
    let mut classes = RESULTS.to_owned();
    let (mut names, mut supertypes) = (String::new(), String::new());
    for (position, result) in results.iter().enumerate() {
        let erased = match result.split_once('<') {
            Some((class, _)) => format!("{class};"),
            None => (*result).to_owned(),
        };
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
        assert_eq!(code, UnsupportedSemantic, "{results:?}: {message}");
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
    let unknown = Err("the result or declaration of method `get` is unsupported".to_owned());
    let conflict = "several declarations with one signature in a call of method `m` is unsupported";
    let conflict = Err(conflict.to_owned());
    for (results, use_, expected) in [
        // A subtype of all others is preferred, also over a raw type.
        (&["LList<{S}>;", "LList;"][..], ".get()", &text),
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
        // It is not known whether `T` is `String`.
        (&["LG<TT;>;", "LG;", "LG<{S}>;"], ".names().get()", &unknown),
        (&["LG;", "LG<TT;>;", "LG<{S}>;"], ".names().get()", &unknown),
        (&["LG<TT;>;", "LG<{S}>;"], ".names().get()", &text),
        // The results are one type, or one is possible.
        (&["LMap<{S}TT;>;", "LMap<{S}TT;>;"], ".key()", &text),
        (&["LHash<{S}TT;>;", "LMap<{S}TT;>;"], ".key()", &text),
        // `Rows<String>` is a `Coll<List<String>>`.
        (&["LRows<{S}>;", "LRows;", "LColl<{S}>;"], ".get()", &object),
        (&["LList;", "LMap;"], "", &conflict),
    ] {
        assert_eq!(parameter_for(results, use_), *expected, "{results:?}");
    }
}
