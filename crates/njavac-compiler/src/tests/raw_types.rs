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
            .method(PUBLIC, "all", bases)
            .signed(&format!("()[{typed}")),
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
            .inner(PUBLIC, "p/Outer$Within", Some("p/Outer"), Some("Within")),
        class("p/D")
            .extends("p/Outer")
            .signed("Lp/Outer<Ljava/lang/String;>;"),
        class("p/Plain$Broken").extends("p/Missing").inner(
            PUBLIC,
            "p/Plain$Broken",
            Some("p/Plain"),
            Some("Broken"),
        ),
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

#[test]
fn members_of_types_with_arguments_are_refused() {
    let get = "the result or declaration of method `get` is unsupported";
    let set = "a generic or inaccessible type in a call of method `set` is unsupported";
    let read = "the result or declaration of method `read` is unsupported";
    let comparison = "this comparison of library types is unsupported";
    let rows: &[(DiagnosticCode, &str, &[&str])] = &[
        (
            UnsupportedSemantic,
            get,
            &[
                "p.User u) { u.typed.get();",
                "p.User u, p.Base b) { (u.typed = b).get();",
                "p.User u) { u.all()[0].get();",
                "p.User u) { u.all().clone()[0].get();",
                // A static member of a raw type keeps its type.
                ") { p.Base.made().get();",
                ") { p.Base.first.get();",
                // A class without type parameters keeps the argument for its superclass, also
                // below a raw type.
                "p.Mid m) { m.get();",
                "p.Low l) { l.get();",
                "p.Low l) { l.next.get();",
                "boolean c, p.Base b, p.Mid m) { (c ? b : m).get();",
                "boolean c, p.Base b, p.Mid m) { (c ? m : b).get();",
                "boolean c, p.Base b, p.User u) { (c ? u.typed : b).get();",
                // It is not known whether these are raw.
                "p.Outer.In i) { i.get();",
                "p.User u) { u.gone.get();",
                // The result can have the argument of the other method.
                "p.AB x) { x.m().get();",
                "p.BA x) { x.m().get();",
            ],
        ),
        (
            UnsupportedSemantic,
            set,
            &["p.User u) { u.typed.set(null);"],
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
