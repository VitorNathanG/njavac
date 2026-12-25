//! Members whose types mention the type parameters of a supertype (JLS 25 §4.5.2), and the casts
//! of their values.

use super::class_path::{Root, compile};
use super::inheritance::{accept, refuse};
use super::library_rules::{method_references, references_of};
use crate::diagnostic::DiagnosticCode::UnsupportedSemantic;
use crate::library::Library;
use crate::test_library::{ABSTRACT, ClassSpec, INTERFACE, PUBLIC};

const OBJECT: &str = "Ljava/lang/Object;";

fn classes() -> Root {
    let class = |name: &str| ClassSpec::new(PUBLIC, name);
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let of = |argument: &str| format!("Lp/Base<{argument}>;");
    let sub = |name: &str, argument: &str| class(name).extends("p/Base").signed(&of(argument));
    let getter = format!("(){OBJECT}");
    let result = |name: &str, argument: &str| {
        interface(name)
            .implements(&["p/Get"])
            .signed(&format!("{OBJECT}Lp/Get<{argument}>;"))
    };
    let text = "Ljava/lang/String;";
    Root::with(&[
        class("p/Base")
            .signed(&format!("<T:{OBJECT}>{OBJECT}"))
            .field(PUBLIC, "v", OBJECT)
            .signed("TT;")
            .field(PUBLIC, "a", &format!("[{OBJECT}"))
            .signed("[TT;")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "get", &getter)
            .signed("()TT;")
            .method(PUBLIC, "set", &format!("({OBJECT})V"))
            .signed("(TT;)V")
            .method(PUBLIC, "bases", "()Lp/Base;")
            .signed("()Lp/Base<TT;>;")
            .method(PUBLIC, "of", &format!("(Lp/Base;){OBJECT}"))
            .signed("(Lp/Base<*>;)TT;"),
        sub("p/Text", text).method(PUBLIC, "<init>", "()V"),
        sub("p/Run", "Ljava/lang/Runnable;"),
        sub("p/Num", "Ljava/lang/Integer;"),
        sub("p/Seq", "Ljava/lang/CharSequence;"),
        sub("p/Wide", "Ljava/lang/Number;"),
        sub("p/Texts", &format!("[{text}")),
        sub("p/Failed", "Ljava/lang/RuntimeException;"),
        sub("p/Source", "Lapp/Own;"),
        sub("p/OfHidden", "Lp/Hidden;"),
        sub("p/OfLocal", "LX$1Own;"),
        sub("p/OfShown", "Lp/Shown;"),
        sub("p/OfText", "Lp/Base<Ljava/lang/String;>;"),
        sub("p/OfRaw", "Lp/Base;"),
        ClassSpec::new(0, "p/Hidden"),
        class("p/Shown").extends("p/Hidden"),
        class("p/User").method(PUBLIC, "take", "(Lp/Hidden;)V"),
        // The parameters change places.
        class("p/Two")
            .signed(&format!("<A:{OBJECT}B:{OBJECT}>{OBJECT}"))
            .field(PUBLIC, "a", OBJECT)
            .signed("TA;")
            .field(PUBLIC, "b", OBJECT)
            .signed("TB;"),
        class("p/Swap")
            .extends("p/Two")
            .signed(&format!("<A:{OBJECT}B:{OBJECT}>Lp/Two<TB;TA;>;")),
        class("p/Low")
            .extends("p/Swap")
            .signed("Lp/Swap<Ljava/lang/String;Ljava/lang/Integer;>;"),
        interface("p/Get")
            .signed(&format!("<T:{OBJECT}>{OBJECT}"))
            .method(PUBLIC | ABSTRACT, "get", &getter)
            .signed("()TT;"),
        result("p/Left", text),
        result("p/Right", text),
        interface("p/Both").implements(&["p/Left", "p/Right"]),
        interface("p/Chars").method(PUBLIC | ABSTRACT, "get", "()Ljava/lang/CharSequence;"),
        interface("p/First").implements(&["p/Left", "p/Chars"]),
        interface("p/Second").implements(&["p/Chars", "p/Left"]),
        interface("p/Raw").implements(&["p/Get"]),
        interface("p/Mixed").implements(&["p/Left", "p/Raw"]),
        // Its bound is of another version of the class file.
        class("p/Bound")
            .signed(&format!("<T:Ljava/lang/Number;>{OBJECT}"))
            .method(PUBLIC, "get", "()Ljava/lang/Number;")
            .signed("()TT;"),
        class("p/Outside")
            .extends("p/Bound")
            .signed(&format!("Lp/Bound<{text}>;")),
    ])
}

const DECLARATIONS: &str = "class D { \
    static void over(Object o) {} static void over(String s) {} static void run(Runnable r) {} \
    static void many(Runnable... r) {} static void any(Object... o) {} static int next() { return 0; } \
    static void two(String s, int i) {} }";

/// The instructions with a class or member in the method `f` with `code`.
fn references(library: &Library, code: &str) -> Vec<String> {
    let source = format!("class X {{ static void f({code} }} }} {DECLARATIONS}");
    references_of(&accept(library, &source)[0])
}

/// The type of each checked cast in the method `f` with `code`.
fn casts(library: &Library, code: &str) -> Vec<String> {
    references(library, code)
        .into_iter()
        .filter_map(|it| it.strip_prefix("checkcast ").map(str::to_owned))
        .collect()
}

#[test]
fn each_use_casts_the_value_of_a_member_to_what_it_needs() {
    let root = classes();
    let library = root.library(&["d"]);
    let text = "java/lang/String";
    let run = "java/lang/Runnable";
    let integer = "java/lang/Integer";
    let rows: &[(&str, &[&str])] = &[
        // Members, also those of `Object` and of arrays.
        ("p.Text t) { t.get().length();", &[text]),
        ("p.Text t) { ((t.v)).hashCode();", &[text]),
        ("p.Text t) { t.get().valueOf(1);", &[text]),
        ("p.Run r) { r.get().run();", &[run]),
        ("p.Text t) { int i = t.a.length;", &["[Ljava/lang/String;"]),
        (
            "p.Text t) { int i = t.a[0].length();",
            &["[Ljava/lang/String;"],
        ),
        ("p.Text t) { t.a[0] = null;", &["[Ljava/lang/String;"]),
        ("p.Run r) { r.a[0] = r.v;", &["[Ljava/lang/Runnable;", run]),
        (
            "p.Texts t) { int i = t.v[0].length();",
            &["[Ljava/lang/String;"],
        ),
        (
            "p.Texts t) { int i = t.a[0][0].length();",
            &["[[Ljava/lang/String;"],
        ),
        // Uses that accept each object.
        ("p.Text t) { t.get();", &[]),
        ("p.Text t) { boolean b = t.get() == null;", &[]),
        ("p.Text t) { boolean b = (t.v) != (t.get());", &[]),
        ("p.Text t) { boolean b = (t.get()) instanceof String;", &[]),
        ("p.Text t) { Object o = t.get();", &[]),
        ("p.Text t) { Object o = t.a;", &[]),
        ("p.Run r) { String s = \"a\" + r.get() + (r.v);", &[]),
        ("p.Num n) { String s = n.get() + \"a\";", &[]),
        ("p.Num n, String s) { s += n.v;", &[]),
        ("p.Seq q) { q.v += \"a\";", &[]),
        ("p.Text t) { t.v += \"a\";", &[]),
        ("p.Text t) { String s = \"a\" + (t.get());", &[text]),
        ("p.Text t, String s) { s += t.v;", &[text]),
        // Assignment.
        ("p.Run r) { Runnable o = r.get();", &[run]),
        (
            "p.Text t) { CharSequence o = (t.get());",
            &["java/lang/CharSequence"],
        ),
        ("p.Text t, String s) { s = t.get();", &[text]),
        ("p.Run r) { Runnable[] o = {r.get(), (r.v)};", &[run, run]),
        ("p.Run r, Runnable[] o) { o[0] = r.get();", &[run]),
        ("p.Run r) { r.v = r.get();", &[]),
        ("p.Text t) { String s = (t.v = t.get());", &[text]),
        ("p.Text t) { Object s = t.v = t.get();", &[]),
        // Arguments.
        ("p.Text t) { D.over(t.get());", &[text]),
        ("p.Run r) { D.over(r.get());", &[]),
        ("p.Run r) { D.run(r.get());", &[run]),
        ("p.Run r) { D.many(r.get(), (r.v));", &[run, run]),
        ("p.Text t) { D.any(t.get(), 1);", &[]),
        ("p.OfShown s, p.User u) { u.take(s.get());", &["p/Shown"]),
        // Casts.
        ("p.Run r) { Object o = (Runnable) r.get();", &[run]),
        ("p.Text t) { Object o = (Object) t.get();", &[]),
        (
            "p.Wide w) { Object o = (Comparable) w.get();",
            &["java/lang/Comparable"],
        ),
        ("p.Wide w) { Object o = (Integer) (w.get());", &[integer]),
        ("p.Num n) { int i = (int) n.get();", &[integer]),
        // Conversion to a primitive type.
        ("p.Num n) { int i = n.get();", &[integer]),
        ("p.Num n) { long i = (n.v) + 1L;", &[integer]),
        ("p.Num n) { if (n.get() > 1) {}", &[integer]),
        ("p.Num n) { n.v++;", &[integer]),
        ("p.Num n) { int i = n.v++;", &[integer]),
        ("p.Num n) { int i = ++(n.v);", &[integer]),
        ("p.Num n) { n.v += n.get();", &[integer, integer]),
        ("p.Num n, int[] a) { a[n.get()] = 1;", &[integer]),
        // Conditional expressions.
        (
            "boolean c, p.Text t) { Object o = c ? t.get() : \"x\";",
            &[],
        ),
        (
            "boolean c, p.Text t) { t.v = c ? (t.get()) : \"x\";",
            &[text],
        ),
        (
            "boolean c, p.Text t) { String s = \"\" + (c ? t.get() : \"x\");",
            &[text],
        ),
        (
            "boolean c, p.Run r) { boolean b = (c ? r.get() : null) == null;",
            &[run],
        ),
        ("boolean c, p.Run r) { D.run(c ? r.get() : null);", &[run]),
        (
            "boolean c, p.Text t) { Object o = \"\" + (c ? t.get() : 1);",
            &[text],
        ),
        ("boolean c, p.Num n) { int i = c ? n.get() : 1;", &[integer]),
        // Statements.
        ("p.Text t) { synchronized (t.get()) {}", &[text]),
        (
            "p.Failed e) { throw e.get();",
            &["java/lang/RuntimeException"],
        ),
        ("p.Text t) { switch (t.get()) { case \"a\": }", &[text]),
        ("p.Text t) { assert false : t.get();", &[text]),
    ];
    let mut wrong = Vec::new();
    for (code, expected) in rows {
        let found = casts(&library, code);
        if found != *expected {
            wrong.push(format!("{code}: {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_cast_comes_directly_after_the_value() {
    let root = classes();
    let library = root.library(&["d"]);
    let get = format!("get:(){OBJECT}");
    assert_eq!(
        references(&library, "p.Text t) { D.two(t.get(), D.next());"),
        [
            &format!("virtual p/Text.{get}"),
            "checkcast java/lang/String",
            "static D.next:()I",
            "static D.two:(Ljava/lang/String;I)V",
        ]
    );
    let class = "Ljava/lang/Integer;";
    assert_eq!(
        references(&library, "p.Num n) { Integer i = n.v++;"),
        [
            &format!("getfield p/Num.v:{OBJECT}"),
            "checkcast java/lang/Integer",
            "virtual java/lang/Integer.intValue:()I",
            &format!("static java/lang/Integer.valueOf:(I){class}"),
            &format!("putfield p/Num.v:{OBJECT}"),
        ]
    );
}

#[test]
fn members_have_the_types_that_the_class_gives_to_its_supertypes() {
    let root = classes();
    let library = root.library(&["d"]);
    for (code, expected) in [
        (
            "p.Low l) { D.over(l.b); D.over(l.a);",
            vec!["java/lang/String"],
        ),
        (
            "p.Low l) { int i = l.a; String s = l.b;",
            vec!["java/lang/Integer", "java/lang/String"],
        ),
        ("p.Both b) { b.get().length();", vec!["java/lang/String"]),
        // The result that replaces the other one is that of the generic interface.
        ("p.First f) { f.get().length();", vec!["java/lang/String"]),
        ("p.Second s) { s.get().length();", vec!["java/lang/String"]),
        ("p.OfRaw b) { Object o = b.get().get();", vec!["p/Base"]),
        (
            "p.Text t, p.Base b) { t.of(b).length();",
            vec!["java/lang/String"],
        ),
        ("p.Text t) { Object o = t.bases();", vec![]),
    ] {
        assert_eq!(casts(&library, code), expected, "{code}");
    }
    // Source classes inherit the members, and are type arguments.
    let source = "package app; public class Own { int size; \
         static void f(p.Source s) { int i = s.get().size + s.v.size; } }";
    let found = references_of(&accept(&library, source)[0]);
    let casts = found.iter().filter(|it| *it == "checkcast app/Own");
    assert_eq!(casts.count(), 2);
    let source = "class X extends p.Text { \
         int f() { return get().length() + v.length() + super.get().length() + super.v.length(); } \
         class In { int f() { return get().length() + X.this.v.length() + X.super.get().length(); } } }";
    for class in &accept(&library, source) {
        let method = class.methods.iter().find(|it| it.name == "f").unwrap();
        let found = method_references(class, method);
        let casts = found
            .iter()
            .filter(|it| *it == "checkcast java/lang/String");
        let lengths = found.iter().filter(|it| it.contains(".length:"));
        let count = casts.count();
        assert_eq!(count, lengths.count());
        assert!(count >= 3);
    }
}

#[test]
fn members_without_a_known_type_are_refused() {
    let root = classes();
    let library = root.library(&["d"]);
    let within = |code: &str| format!("class X {{ void f({code} }} }}");
    let refused = |message: &str, codes: &[&str]| {
        let sources: Vec<String> = codes.iter().map(|it| within(it)).collect();
        let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
        refuse(&library, &[(UnsupportedSemantic, message, &sources)]);
    };
    refused(
        "the result or declaration of method `get` is unsupported",
        &[
            // One way to `Get` is raw.
            "p.Mixed m) { m.¦get();",
            "p.Outside o) { o.¦get();",
            "p.OfText t) { t.get().¦get();",
            "p.Text t) { t.bases().¦get();",
        ],
    );
    let local = "class X { void f(p.OfLocal o) { class Own {} o.¦get(); } }";
    refuse(
        &library,
        &[(
            UnsupportedSemantic,
            "the result or declaration of method `get` is unsupported",
            &[local],
        )],
    );
    refused(
        "the type of field `v` is unsupported",
        &["p.OfText t) { Object o = t.v.¦v;"],
    );
    refused(
        "a value of the inaccessible type `p.Hidden` is unsupported here",
        &[
            "p.OfHidden h) { Object o = h.¦get();",
            "p.OfHidden h) { Object o = h.¦v;",
        ],
    );
    refused(
        "a generic or inaccessible type in a call of method `set` is unsupported",
        &["p.Text t) { t.¦set(\"a\");"],
    );
    assert!(compile(&library, &[&within("p.OfHidden h) { h.get();")]).is_ok());
}
