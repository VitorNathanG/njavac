//! Members of raw types (JLS 25 §4.8).

use super::class_path::{Root, compile, references};
use super::inheritance::{accept, refuse};
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::test_library::{ABSTRACT, ClassSpec, INTERFACE, PUBLIC, STATIC, VARARGS, source_error};

const OBJECT: &str = "Ljava/lang/Object;";

fn classes() -> Root {
    let class = |name: &str| ClassSpec::new(PUBLIC, name);
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let parameter = "<T:Ljava/lang/Object;>";
    let generic = format!("{parameter}{OBJECT}");
    let (getter, setter) = (format!("(){OBJECT}"), format!("({OBJECT})V"));
    let typed = "Lp/Base<Ljava/lang/String;>;";
    let bases = "()[Lp/Base;";
    Root::with(&[
        class("p/Base")
            .signed(&generic)
            .field(PUBLIC, "value", OBJECT)
            .signed("TT;")
            .field(PUBLIC, "next", "Lp/Base;")
            .signed(typed)
            .field(PUBLIC | STATIC, "first", "Lp/Base;")
            .signed(typed)
            .method(PUBLIC, "<init>", &setter)
            .signed("(TT;)V")
            .method(PUBLIC, "get", &getter)
            .signed("()TT;")
            .method(PUBLIC, "set", &setter)
            .signed("(TT;)V")
            .method(PUBLIC, "names", "()Lp/Base;")
            .signed(&format!("(){typed}"))
            .method(
                PUBLIC,
                "convert",
                "(Lp/Base;Ljava/lang/Number;)Ljava/lang/Number;",
            )
            .signed("<U:Ljava/lang/Number;>(Lp/Base<TU;>;TU;)TU;")
            .method(PUBLIC | STATIC, "of", &setter)
            .signed("<U:Ljava/lang/Object;>(TU;)V")
            .method(PUBLIC | STATIC, "made", "()Lp/Base;")
            .signed(&format!("(){typed}"))
            .method(PUBLIC | VARARGS, "all", &format!("([{OBJECT})V"))
            .signed("([TT;)V")
            .method(PUBLIC, "pick", &setter)
            .signed("(TT;)V")
            .method(PUBLIC | STATIC, "pick", "(Ljava/lang/String;)V")
            .method(PUBLIC, "run", "()V")
            .signed("<X:Ljava/lang/Exception;>()V^TX;")
            .throws(&["java/lang/Exception"]),
        // `Mid` keeps its argument for `Base`, also below the raw `Low`. `RawChild` has none, and
        // `Child` passes its own on.
        class("p/Mid").extends("p/Base").signed(typed),
        class("p/Low")
            .extends("p/Mid")
            .signed(&format!("{parameter}Lp/Mid;")),
        class("p/RawChild")
            .extends("p/Base")
            .method(PUBLIC, "<init>", "()V"),
        class("p/Child")
            .extends("p/Base")
            .signed(&format!("{parameter}Lp/Base<TT;>;")),
        interface("p/Source")
            .signed(&generic)
            .method(PUBLIC | ABSTRACT, "read", &getter)
            .signed("()TT;"),
        class("p/Reader")
            .implements(&["p/Source"])
            .signed(&format!("{OBJECT}Lp/Source<Ljava/lang/String;>;")),
        // It has `Source` as a raw type and through `Reader` with an argument.
        class("p/Twice")
            .extends("p/Reader")
            .implements(&["p/Source"])
            .signed(&format!("{parameter}Lp/Reader;Lp/Source;")),
        class("p/User")
            .field(PUBLIC, "typed", "Lp/Base;")
            .signed(typed)
            .field(PUBLIC, "gone", "Lp/Gone$In;")
            .field(PUBLIC, "within", "Lp/Outer$Within;")
            .signed("Lp/Outer<Ljava/lang/String;>.Within;")
            .field(PUBLIC, "low", "Lp/Low;")
            .signed("Lp/Low<Ljava/lang/Integer;>;")
            .field(PUBLIC, "text", "Lp/Low;")
            .signed("Lp/Low<Ljava/lang/String;>;")
            .method(PUBLIC, "all", bases)
            .signed(&format!("()[{typed}")),
        // The raw type sees a raw `Base`.
        class("p/Direct")
            .extends("p/Base")
            .signed(&format!("{parameter}{typed}")),
        interface("p/X").signed(&generic),
        interface("p/Y"),
        class("p/WithText")
            .implements(&["p/X", "p/Y"])
            .signed(&format!("{OBJECT}Lp/X<Ljava/lang/String;>;Lp/Y;")),
        class("p/WithRaw").implements(&["p/X", "p/Y"]),
        // The class of the parameter has a missing superclass.
        class("p/Broken").extends("gone/Class").signed(&generic),
        class("p/Make")
            .method(PUBLIC | STATIC, "low", "(Lp/Base;)Lp/Low;")
            .signed("(Lp/Base<*>;)Lp/Low<Ljava/lang/Integer;>;")
            .method(PUBLIC | STATIC, "direct", "(Lp/Base;)Lp/Direct;")
            .signed("(Lp/Base<*>;)Lp/Direct<Ljava/lang/Integer;>;")
            .method(PUBLIC | STATIC, "results", "(Lp/Base;)Lp/Results;")
            .signed("(Lp/Base<*>;)Lp/Results<Ljava/lang/Integer;>;")
            .method(PUBLIC | STATIC, "two", "(Lp/Base;)Lp/TwoLists;")
            .signed("(Lp/Base<*>;)Lp/TwoLists<Ljava/lang/Integer;>;")
            .method(PUBLIC | STATIC, "base", "(Lp/Base;)Lp/Base;")
            .signed(&format!("(Lp/Base<*>;){typed}"))
            .method(PUBLIC | STATIC, "array", "([Lp/Base;)Lp/Base;")
            .signed(&format!("([Lp/Base<*>;){typed}"))
            .method(PUBLIC | STATIC | VARARGS, "many", "([Lp/Base;)Lp/Base;")
            .signed(&format!("([Lp/Base<*>;){typed}"))
            .method(PUBLIC | STATIC, "x", "(Lp/X;)Lp/Base;")
            .signed(&format!("(Lp/X<*>;){typed}"))
            .method(PUBLIC | STATIC, "broken", "(Lp/Broken;)Lp/Base;")
            .signed(&format!("(Lp/Broken<*>;){typed}"))
            .method(PUBLIC | STATIC, "literal", "(Ljava/lang/Class;)Lp/Base;")
            .signed(&format!("(Ljava/lang/Class<*>;){typed}")),
        // Two overloads of one class are raw together.
        interface("p/TwoLists")
            .signed(&generic)
            .method(PUBLIC | ABSTRACT, "take", "(Lp/Base;)V")
            .signed("(Lp/Base<*>;)V")
            .method(PUBLIC | ABSTRACT, "take", "(Lp/Child;)V")
            .signed("(Lp/Child<*>;)V")
            .method(PUBLIC | ABSTRACT, "take", "(Lp/OverRaw;)V")
            .signed("(Lp/OverRaw<*>;)V"),
        // `OverRaw<?>` is no subtype of `Base<?>`, but the raw types are subtypes.
        class("p/OverRaw")
            .extends("p/Base")
            .signed(&format!("{parameter}Lp/Base;")),
        class("p/BesideLow").extends("p/Mid"),
        class("p/Plain")
            .inner(PUBLIC, "p/Plain$Box", Some("p/Plain"), Some("Box"))
            .inner(PUBLIC, "p/Plain$Broken", Some("p/Plain"), Some("Broken")),
        class("p/Plain$Box")
            .signed(&generic)
            .inner(PUBLIC, "p/Plain$Box", Some("p/Plain"), Some("Box"))
            .method(PUBLIC, "<init>", &format!("(Lp/Plain;{OBJECT})V"))
            .signed("(TT;)V")
            .method(PUBLIC, "get", &getter)
            .signed("()TT;"),
        class("p/Outer")
            .signed(&generic)
            .inner(PUBLIC, "p/Outer$In", Some("p/Outer"), Some("In"))
            .inner(PUBLIC, "p/Outer$Within", Some("p/Outer"), Some("Within")),
        class("p/Outer$In")
            .signed(&format!("<U:{OBJECT}>{OBJECT}"))
            .inner(PUBLIC, "p/Outer$In", Some("p/Outer"), Some("In"))
            .method(PUBLIC, "get", &getter)
            .signed("()TT;"),
        // It is not known how `Within` sees `Base`.
        class("p/Outer$Within")
            .extends("p/Base")
            .signed("Lp/Base<TT;>;")
            .field(PUBLIC, "own", "Lp/Base;")
            .signed(typed)
            .field(PUBLIC, "of", OBJECT)
            .signed("TT;")
            .inner(PUBLIC, "p/Outer$Within", Some("p/Outer"), Some("Within")),
        // The class names the type argument of the enclosing one.
        class("p/OfWithin")
            .extends("p/Outer$Within")
            .signed("Lp/Outer<Ljava/lang/String;>.Within;"),
        class("p/D")
            .extends("p/Outer")
            .signed("Lp/Outer<Ljava/lang/String;>;"),
        class("p/Plain$Broken")
            .extends("p/Missing")
            .inner(PUBLIC, "p/Plain$Broken", Some("p/Plain"), Some("Broken"))
            .field(PUBLIC, "own", "Lp/Base;")
            .signed(typed),
        interface("p/Value")
            .signed(&generic)
            .method(PUBLIC | ABSTRACT, "value", &getter)
            .signed("()TT;"),
        interface("p/NumberValue")
            .signed(&format!("<T:Ljava/lang/Number;>{OBJECT}"))
            .method(PUBLIC | ABSTRACT, "value", "()Ljava/lang/Number;")
            .signed("()TT;"),
        interface("p/Values")
            .implements(&["p/Value", "p/NumberValue"])
            .signed(&format!(
                "<T:Ljava/lang/Number;>{OBJECT}Lp/Value<TT;>;Lp/NumberValue<TT;>;"
            )),
        class("p/ByName")
            .method(PUBLIC | STATIC, "open", "(Lp/Base;)V")
            .method(PUBLIC | STATIC, "m", "(ILp/Outer$In;)V"),
        class("p/OnDemand")
            .method(PUBLIC | STATIC, "open", "(Lp/Base;)V")
            .signed("(Lp/Base<*>;)V")
            .method(PUBLIC | STATIC, "m", "(ILp/Outer$In;)V"),
        class("p/Gone$In")
            .signed(&generic)
            .inner(PUBLIC, "p/Gone$In", Some("p/Gone"), Some("In"))
            .method(PUBLIC, "get", &getter)
            .signed("()TT;"),
        interface("p/A")
            .method(PUBLIC | ABSTRACT, "m", "()Lp/Base;")
            .signed(&format!("(){typed}")),
        // `Chosen` has `m(String)` of `Declared<String>`, which replaces that of `Bounded`.
        interface("p/Bounded")
            .method(PUBLIC, "m", "(Ljava/lang/String;)V")
            .signed("<U:Ljava/lang/String;>(TU;)V"),
        class("p/Declared")
            .implements(&["p/Bounded"])
            .signed(&format!("{parameter}{OBJECT}Lp/Bounded;"))
            .method(PUBLIC, "m", &setter)
            .signed("(TT;)V"),
        class("p/Chosen")
            .extends("p/Declared")
            .signed(&format!("{parameter}Lp/Declared<Ljava/lang/String;>;")),
        // The parameter of the `abstract` method is a raw type in the raw `Unfinished`.
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Open")
            .signed(&generic)
            .method(PUBLIC | ABSTRACT, "m", "(Lp/Base;)V")
            .signed("(Lp/Base<*>;)V"),
        interface("p/Finished")
            .method(PUBLIC, "m", "(Lp/Base;)V")
            .signed("(Lp/Base<*>;)V"),
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Unfinished")
            .extends("p/Open")
            .implements(&["p/Finished"])
            .signed(&format!("{parameter}Lp/Open<TT;>;Lp/Finished;")),
        // In the raw `Results`, only the method of `Any` has a parameter with `?`.
        interface("p/Numbers")
            .signed(&format!("<T:Ljava/lang/Number;>{OBJECT}"))
            .method(PUBLIC | ABSTRACT, "n", "(Lp/Base;)Ljava/lang/Number;")
            .signed("(Lp/Base<*>;)TT;"),
        interface("p/Any")
            .method(PUBLIC | ABSTRACT, "n", &format!("(Lp/Base;){OBJECT}"))
            .signed(&format!("(Lp/Base<*>;){OBJECT}")),
        interface("p/Results")
            .implements(&["p/Numbers", "p/Any"])
            .signed(&format!(
                "<T:Ljava/lang/Number;>{OBJECT}Lp/Numbers<TT;>;Lp/Any;"
            )),
        interface("p/B").method(PUBLIC | ABSTRACT, "m", "()Lp/Child;"),
        interface("p/AB").implements(&["p/A", "p/B"]),
        interface("p/BA").implements(&["p/B", "p/A"]),
        class("p/Calls")
            .method(PUBLIC | STATIC, "both", &format!("(Lp/Base;{OBJECT})V"))
            .method(PUBLIC | STATIC, "both", "(Lp/Base;Ljava/lang/String;)V")
            .signed("(Lp/Base<*>;Ljava/lang/String;)V")
            .method(PUBLIC | STATIC, "within", "(Lp/Outer$Within;)V")
            .method(PUBLIC | STATIC, "within", "(Lp/Base;)V")
            .signed("(Lp/Base<*>;)V")
            .method(PUBLIC | STATIC, "none", "(Lp/Base;Ljava/lang/String;)V")
            .method(PUBLIC | STATIC, "none", &format!("(Lp/Base;{OBJECT})V"))
            .signed(&format!("(Lp/Base<*>;{OBJECT})V")),
    ])
}

#[test]
fn members_of_raw_types_have_erased_types() {
    let root = classes();
    let library = root.library(&["d"]);
    let get = "()Ljava/lang/Object;";
    for (body, expected) in [
        (
            "p.Base b) { b.get();",
            vec![format!("virtual p/Base.get:{get}")],
        ),
        (
            "p.Base b) { b.set(b.value); b.value = \"x\";",
            vec![
                format!("getfield p/Base.value:{OBJECT}"),
                format!("virtual p/Base.set:({OBJECT})V"),
                format!("putfield p/Base.value:{OBJECT}"),
            ],
        ),
        // The type arguments are erased also if they mention no variable.
        (
            "p.Base b) { b.names().get(); b.next.get();",
            vec![
                "virtual p/Base.names:()Lp/Base;".to_owned(),
                format!("virtual p/Base.get:{get}"),
                "getfield p/Base.next:Lp/Base;".to_owned(),
                format!("virtual p/Base.get:{get}"),
            ],
        ),
        (
            "p.Base b, Integer i) { b.convert(b, i);",
            vec![
                "virtual p/Base.convert:(Lp/Base;Ljava/lang/Number;)Ljava/lang/Number;".to_owned(),
            ],
        ),
        (
            "Object o) { new p.Base(o);",
            vec![format!("special p/Base.<init>:({OBJECT})V")],
        ),
        (
            "p.Plain p) { p.new Box(\"x\").get();",
            vec![
                "static java/util/Objects.requireNonNull:(Ljava/lang/Object;)Ljava/lang/Object;"
                    .to_owned(),
                format!("special p/Plain$Box.<init>:(Lp/Plain;{OBJECT})V"),
                format!("virtual p/Plain$Box.get:{get}"),
            ],
        ),
        // A supertype is raw below a raw type or if it is named without arguments.
        (
            "p.Child c) { c.get();",
            vec![format!("virtual p/Child.get:{get}")],
        ),
        (
            "p.RawChild c) { c.get();",
            vec![format!("virtual p/RawChild.get:{get}")],
        ),
        (
            "p.Base[] b) { b.clone()[0].get();",
            vec![
                "virtual [Lp/Base;.clone:()Ljava/lang/Object;".to_owned(),
                "checkcast [Lp/Base;".to_owned(),
                format!("virtual p/Base.get:{get}"),
            ],
        ),
        (
            "boolean c, p.Base b, p.Child d) { (c ? b : d).get(); (c ? null : b).get();",
            vec![format!("virtual p/Base.get:{get}"); 2],
        ),
        (
            "p.Base b) { b.value += \"x\";",
            vec![
                format!("getfield p/Base.value:{OBJECT}"),
                "static java/lang/String.valueOf:(Ljava/lang/Object;)Ljava/lang/String;".to_owned(),
                format!("putfield p/Base.value:{OBJECT}"),
            ],
        ),
        (
            "p.Base b) { b.all(\"x\", 1);",
            vec![
                "static java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_owned(),
                format!("virtual p/Base.all:([{OBJECT})V"),
            ],
        ),
        // The name of a class denotes the raw type, whose instance method takes an `Object`.
        (
            ") { p.Base.pick(\"x\");",
            vec!["static p/Base.pick:(Ljava/lang/String;)V".to_owned()],
        ),
        // The erased results decide between the two inherited methods.
        (
            "p.Values v) { v.value();",
            vec!["interface p/Values.value:()Ljava/lang/Number;".to_owned()],
        ),
        // The raw type has the methods of the class, although with other types.
        (
            "p.Chosen c) { c.m(\"x\");",
            vec![format!("virtual p/Chosen.m:({OBJECT})V")],
        ),
        // The method that the JVM finds first is `abstract`, and an object has another one.
        (
            "p.Unfinished u, p.Base b) { u.m(b);",
            vec!["virtual p/Unfinished.m:(Lp/Base;)V".to_owned()],
        ),
        // `Base<?>` is more specific than the raw `Base`, so the results do not matter.
        (
            "p.Results r, p.Base b) { r.n(b);",
            vec![format!("interface p/Results.n:(Lp/Base;){OBJECT}")],
        ),
        // The value of a variable has the type of the variable.
        (
            "p.User u) { p.Base b = u.typed; b.get();",
            vec![
                "getfield p/User.typed:Lp/Base;".to_owned(),
                format!("virtual p/Base.get:{get}"),
            ],
        ),
        // `Base<?>` is a subtype of `Base`, so the method with it is more specific.
        (
            "p.Base b) { p.Calls.both(b, \"x\");",
            vec!["static p/Calls.both:(Lp/Base;Ljava/lang/String;)V".to_owned()],
        ),
        // Only an unchecked conversion makes a raw `Child` a `Base<String>`.
        (
            "p.AB x) { x.m();",
            vec!["interface p/AB.m:()Lp/Child;".to_owned()],
        ),
        (
            "p.BA x) { x.m();",
            vec!["interface p/BA.m:()Lp/Child;".to_owned()],
        ),
    ] {
        let source = format!("class X {{ void f({body} }} }}");
        assert_eq!(references(&library, &source), expected, "{body}");
    }
    // The import by name shadows only a method with its signature, and the other one is more
    // specific.
    let source = "import static p.ByName.open; import static p.OnDemand.*; \
                  class X { void f() { open(p.Base.made()); } }";
    assert_eq!(
        references(&library, source),
        [
            "static p/Base.made:()Lp/Base;",
            "static p/OnDemand.open:(Lp/Base;)V",
        ]
    );
    let source = "class X { static Object f() { return new p.RawChild() { \
                  Object g() { set(value); return super.get(); } }.names().get(); } }";
    references(&library, source);
    let source = "class X extends p.RawChild { Object f() { super.set(value); return get(); } }";
    assert_eq!(
        references(&library, source),
        [
            format!("getfield X.value:{OBJECT}"),
            format!("special p/RawChild.set:({OBJECT})V"),
            format!("virtual X.get:{get}"),
        ]
    );
}

/// The overload for String is selected only if the type of the value is known.
#[test]
fn values_have_type_arguments_if_they_are_certainly_not_raw() {
    let root = classes();
    let library = root.library(&["d"]);
    let selected = |body: &str| {
        let source = format!(
            "class X {{ static void f({body} }} \
             static void over(Object o) {{}} static void over(String s) {{}} }}"
        );
        let found = references(&library, &source);
        let call = found.last().expect("a call").clone();
        call.strip_prefix("static X.over:").map(str::to_owned)
    };
    for body in [
        "p.User u) { over(u.typed.get());",
        "p.User u, p.Base b) { over((u.typed = b).get());",
        "p.User u) { over(u.all()[0].get());",
        "p.User u) { over(u.all().clone()[0].get());",
        "p.User u) { over(u.typed.names().get());",
        // A static member of a raw type keeps its type.
        ") { over(p.Base.made().get());",
        ") { over(p.Base.first.get());",
        // `Mid` keeps the argument for `Base`, whether `Low` is raw or not.
        "p.Low l) { over(l.next.get());",
        "p.Base b) { over(p.Make.low(b).get());",
        "boolean c, p.User u) { over((c ? u.low : u.text).get());",
        "p.User u) { over(u.within.own.get());",
        "p.OfWithin w) { over(w.get());",
        // No unchecked conversion.
        "p.User u) { over(p.Make.base(u.typed).get());",
        "p.User u) { over(p.Make.array(u.all()).get());",
        "p.User u, p.Mid m) { over(p.Make.many(u.typed, m, null).get());",
        ") { over(p.Make.base(null).get());",
        ") { over(p.Make.literal(String.class).get());",
        "p.WithText t) { over(p.Make.x(t).get());",
        "boolean c, p.User u) { over(p.Make.base(c ? u.typed : null).get());",
        // Conditional expressions.
        "boolean c, p.User u) { over((c ? u.typed : p.Base.first).get());",
        "boolean c, p.User u) { over((c ? u.typed : null).get());",
        "boolean c, p.Low l, p.BesideLow o) { over((c ? l : o).names().get());",
    ] {
        let expected = Some("(Ljava/lang/String;)V".to_owned());
        assert_eq!(selected(body), expected, "{body}");
    }
    for body in [
        // The class has type parameters itself, so its name alone is the raw type.
        "p.Outer.In i) { over(i.get());",
        "p.User u) { over(u.gone.get());",
        "p.RawChild r) { over(r.names().get());",
    ] {
        assert_eq!(selected(body), Some(format!("({OBJECT})V")), "{body}");
    }
    // Nothing depends on arguments that are not known.
    for body in [
        "p.Base b) { p.Make.base(b).names();",
        "p.Broken b) { p.Make.broken(b).names();",
        "p.Plain.Broken b) { b.own.names();",
        "p.Outer.Within w) { w.names().names();",
        "p.User u) { u.typed.set(null);",
        "p.Base b, p.Child c) { p.Make.two(b).take(c);",
    ] {
        let source = format!("class X {{ void f({body} }} }}");
        references(&library, &source);
    }
}

#[test]
fn members_of_types_that_can_be_raw_are_refused() {
    let get = "the result or declaration of method `get` is unsupported";
    let set = "a generic or inaccessible type in a call of method `set` is unsupported";
    let read = "the result or declaration of method `read` is unsupported";
    let comparison = "this comparison of library types is unsupported";
    let rows: &[(DiagnosticCode, &str, &[&str])] = &[
        (
            UnsupportedSemantic,
            get,
            &[
                "boolean c, p.Base b, p.Mid m) { (c ? b : m).get();",
                "boolean c, p.Base b, p.Mid m) { (c ? m : b).get();",
                "boolean c, p.Base b, p.User u) { (c ? u.typed : b).get();",
                "p.Base b) { p.Make.direct(b).get();",
                "p.Outer.Within w) { w.names().get();",
                "p.Outer.Within w) { w.own.get();",
                // The argument can need an unchecked conversion.
                "p.Base b) { p.Make.base(b).get();",
                "p.Base b) { p.Make.base(p.Make.base(b)).get();",
                "p.Base b) { p.Make.direct(b).names().get();",
                "boolean c, p.User u, p.Base b) { p.Make.base(c ? u.typed : b).get();",
                "p.Base[] b) { p.Make.array(b).get();",
                "p.Base[] b) { p.Make.many(b).get();",
                "p.User u, p.Base b) { p.Make.many(u.typed, b).get();",
                "p.Broken b) { p.Make.broken(b).get();",
                "boolean c, p.WithText[] t, p.WithRaw[] r) { p.Make.x((c ? t : r)[0]).get();",
                // The result can have the argument of the other method.
                "p.AB x) { x.m().get();",
                "p.BA x) { x.m().get();",
            ],
        ),
        (
            UnsupportedSemantic,
            set,
            &["p.Base b) { p.Make.direct(b).set(\"a\");"],
        ),
        (
            UnsupportedSemantic,
            "the type of field `of` is unsupported",
            &["p.User u) { Object o = u.within.of;"],
        ),
        // Raw `Results` has other parameters for the method of `Numbers`.
        (
            UnsupportedSemantic,
            "a generic or inaccessible type in a call of method `n` is unsupported",
            &["p.Base b) { p.Make.results(b).n(b);"],
        ),
        (
            UnsupportedSemantic,
            "a generic or inaccessible type in a call of method `take` is unsupported",
            &["p.Base b, p.OverRaw o) { p.Make.two(b).take(o);"],
        ),
        (UnsupportedSemantic, read, &["p.Twice t) { t.read();"]),
        (
            UnsupportedSemantic,
            "a generic or inaccessible type in a call of method `of` is unsupported",
            &[") { p.Base.of(\"x\");", "p.Base b) { b.of(\"x\");"],
        ),
        (
            UnsupportedSemantic,
            comparison,
            &[
                "p.User u, p.Mid m) { boolean b = u.typed == m;",
                "p.User u) { boolean b = u.all() == u.all();",
            ],
        ),
        (
            UnsupportedSemantic,
            "a generic or inaccessible type in a call of method `within` is unsupported",
            &["p.Outer.Within w) { p.Calls.within(w);"],
        ),
        // The type parameter for the exception is erased to its bound.
        (
            SemanticError,
            "unreported checked exception thrown by method `run`",
            &["p.Base b) { b.run();"],
        ),
        // The raw `Base` is no subtype of `Base<?>`.
        (
            SemanticError,
            "reference to method `none` is ambiguous",
            &["p.Base b) { p.Calls.none(b, \"x\");"],
        ),
    ];
    let root = classes();
    let library = root.library(&["d"]);
    for (code, message, bodies) in rows {
        for body in *bodies {
            let source = format!("class X {{ void f({body} }} }}");
            let error = source_error(compile(&library, &[&source]).expect_err(body));
            assert_eq!((error.code, &*error.message), (*code, *message), "{body}");
        }
    }
}

/// `D.In` has the type arguments of `Outer<String>` if `D` extends it, and `Outer.In` is raw.
#[test]
fn a_call_is_refused_if_an_import_by_name_may_hide_another_signature() {
    let root = classes();
    let library = root.library(&["d"]);
    let program = |[by_name, on_demand]: [&str; 2]| {
        format!(
            "package q; import static q.A.m; import static q.B.*; \
             class A {{ static void m(int a, {by_name} x) {{}} }} \
             class B {{ static void m(int a, {on_demand} x) {{}} }} \
             class X {{ void f({on_demand} x) {{ ¦m(1, x); }} }}"
        )
    };
    let message = "imported methods `m` whose parameters can differ in the type arguments of an enclosing class are unsupported";
    let with_class_file = |imports: &str, body: &str| {
        format!(
            "package q; {imports} import static p.OnDemand.*; \
             class A {{ static void m(int a, p.D.In x) {{}} static void m() {{}} }} \
             class X {{ void f(p.Outer.In x) {{ {body} }} }}"
        )
    };
    let refused = [
        program(["p.Outer.In", "p.D.In"]),
        program(["p.Outer.In[]", "p.D.In[]"]),
        with_class_file("import static q.A.m;", "¦m(1, x);"),
    ];
    let refused = refused.each_ref().map(String::as_str);
    refuse(&library, &[(UnsupportedSemantic, message, &refused)]);
    // Two class files tell that the signatures are equal, also after a method of the source.
    for (imports, body, expected) in [
        (
            "import static p.ByName.m;",
            "m(1, x);",
            "static p/ByName.m:",
        ),
        (
            "import static q.A.m; import static p.ByName.m;",
            "m();",
            "static q/A.m:",
        ),
    ] {
        let classes = accept(&library, &with_class_file(imports, body));
        let found = references_of(classes.last().unwrap());
        assert!(found[0].starts_with(expected), "{imports} {found:?}");
    }
    for parameter in ["p.Plain.Box", "p.Plain.Broken"] {
        let program = program([parameter; 2]).replace('¦', "");
        let classes = accept(&library, &program);
        let caller = classes.last().unwrap();
        let [called] = &references_of(caller)[..] else {
            panic!("{parameter}: one call");
        };
        assert!(called.starts_with("static q/A.m:"), "{called}");
    }
}

#[test]
fn a_comparison_with_a_raw_type_is_valid() {
    let root = classes();
    let library = root.library(&["d"]);
    for body in [
        "p.Base b, p.Mid m) { return b == m;",
        "p.Base b, p.User u) { return b == u.typed;",
        "p.Child c, p.User u) { return u.typed == c;",
        "p.Child[] c, p.User u) { return u.all() == c;",
    ] {
        let source = format!("class X {{ boolean f({body} }} }}");
        references(&library, &source);
    }
}
