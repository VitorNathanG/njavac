//! Members whose types mention the type parameters of a supertype (JLS 25 §4.5.2), and the casts
//! of their values.

use super::class_path::compile;
use super::inheritance::{accept, refuse};
use super::library_rules::{method_references, references_and_arrays, references_of};
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::Root;
use crate::test_library::{ABSTRACT, ClassSpec, INTERFACE, PROTECTED, PUBLIC, STATIC, VARARGS};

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
            .method(PUBLIC, "pick", &format!("({OBJECT})I"))
            .signed("(TT;)I")
            .method(PUBLIC, "pick", "(Ljava/lang/CharSequence;)I")
            .method(PUBLIC | VARARGS, "all", &format!("([{OBJECT})V"))
            .signed("([TT;)V")
            .method(
                PUBLIC,
                "two",
                &format!("(Ljava/lang/CharSequence;{OBJECT})V"),
            )
            .signed("(Ljava/lang/CharSequence;TT;)V")
            .method(
                PUBLIC,
                "two",
                &format!("({OBJECT}Ljava/lang/CharSequence;)V"),
            )
            .signed("(TT;Ljava/lang/CharSequence;)V")
            .method(PROTECTED, "near", "(I)V")
            .method(PROTECTED, "near", &format!("({OBJECT}{OBJECT})V"))
            .signed("(TT;TT;)V")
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
        // The type parameter is an argument of another type.
        class("p/Nest")
            .extends("p/Base")
            .signed(&format!("<T:{OBJECT}>Lp/Base<Lp/Base<TT;>;>;")),
        class("p/RawBase")
            .extends("p/Base")
            .signed(&format!("<T:{OBJECT}>Lp/Base;")),
        class("p/Values")
            .field(PUBLIC, "text", "Lp/Base;")
            .signed(&of(text))
            .field(PUBLIC, "num", "Lp/Base;")
            .signed(&of("Ljava/lang/Integer;"))
            .field(PUBLIC, "swap", "Lp/Swap;")
            .signed("Lp/Swap<Ljava/lang/String;Ljava/lang/Integer;>;")
            .field(PUBLIC, "nest", "Lp/Nest;")
            .signed(&format!("Lp/Nest<{text}>;"))
            .field(PUBLIC, "raw", "Lp/RawBase;")
            .signed(&format!("Lp/RawBase<{text}>;"))
            .field(PUBLIC, "wild", "Lp/Base;")
            .signed("Lp/Base<+Ljava/lang/CharSequence;>;")
            .field(PUBLIC, "other", "Lp/Base;")
            .signed(&format!("Lp/Base<{text}{text}>;"))
            .field(PUBLIC, "bound", "Lp/Bound;")
            .signed(&format!("Lp/Bound<{text}>;"))
            .field(PUBLIC, "missing", "Lp/Base;")
            .signed("Lp/Base<Lgone/Class;>;"),
        sub("p/OfAny", "Lp/Base<*>;"),
        sub("p/OfRaw", "Lp/Base;"),
        sub("p/OfMissing", "Lgone/Class;").method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(0, "p/Hidden"),
        class("p/Shown").extends("p/Hidden"),
        class("p/Lower").extends("p/Shown"),
        sub("p/OfLower", "Lp/Lower;"),
        // Its descriptor names a class that other packages cannot access.
        class("p/Holder")
            .signed(&format!("<T:Lp/Hidden;>{OBJECT}"))
            .field(PUBLIC, "v", "Lp/Hidden;")
            .signed("TT;"),
        class("p/HoldsShown")
            .extends("p/Holder")
            .signed("Lp/Holder<Lp/Shown;>;"),
        class("p/Below")
            .extends("p/Text")
            .signed(&format!("<T:{OBJECT}>Lp/Text;")),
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
            .signed("()TT;")
            .method(PUBLIC, "take", "(Ljava/lang/Number;)V")
            .signed("(TT;)V"),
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
        (
            "p.Text t) { Object o = t.get().CASE_INSENSITIVE_ORDER;",
            &[text],
        ),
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
        (
            "p.HoldsShown h, p.OfLower o) { h.v = o.get();",
            &["p/Shown"],
        ),
        ("p.HoldsShown h, p.HoldsShown o) { h.v = o.v;", &[]),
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
        (
            "boolean c, p.Num n) { Object o = c ? n.get() : (n.v);",
            &[integer, integer],
        ),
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
        // The value has type arguments itself.
        (
            "p.OfText t) { t.get().get().length();",
            vec!["p/Base", "java/lang/String"],
        ),
        (
            "p.Text t) { t.bases().get().length();",
            vec!["java/lang/String"],
        ),
        (
            "p.Values x) { D.over(x.swap.a); D.over(x.swap.b); int i = x.swap.a;",
            vec!["java/lang/String", "java/lang/Integer"],
        ),
        (
            "p.Values x) { D.over(x.nest.get().get());",
            vec!["p/Base", "java/lang/String"],
        ),
        ("p.Values x) { D.over(x.raw.get());", vec![]),
        ("p.Values x) { x.num.v++;", vec!["java/lang/Integer"]),
        ("p.Values x) { x.text.v += \"a\"; x.text.v = \"b\";", vec![]),
        (
            "p.Values x) { int i = x.text.a[0].length();",
            vec!["[Ljava/lang/String;"],
        ),
        (
            "p.Values x) { x.other.bases(); x.wild.bases(); x.missing.bases();",
            vec![],
        ),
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
        "a type argument whose effect is not known in the result of method `get` is unsupported",
        &[
            // One way to `Get` is raw.
            "p.Mixed m) { m.¦get();",
            "p.Values x) { x.other.¦get();",
        ],
    );
    let mismatch = "a mismatch in the class files in the result of method `get` is unsupported";
    refused(
        mismatch,
        &["p.Outside o) { o.¦get();", "p.Values x) { x.bound.¦get();"],
    );
    let local = "class X { void f(p.OfLocal o) { class Own {} o.¦get(); } }";
    refuse(&library, &[(UnsupportedSemantic, mismatch, &[local])]);
    refused(
        "a value of the inaccessible type `p.Hidden` is unsupported here",
        &[
            "p.OfHidden h) { Object o = h.¦get();",
            "p.OfHidden h) { Object o = h.¦v;",
        ],
    );
    refused(
        "a mismatch in the class files in a call of method `take` is unsupported",
        &["p.Outside o) { o.¦take(null);"],
    );
    assert!(compile(&library, &[&within("p.OfHidden h) { h.get();")]).is_ok());
}

/// Library classes in which the type argument String gives two methods one signature.
fn with_one_signature() -> Root {
    let class = |name: &str| ClassSpec::new(PUBLIC | ABSTRACT, name);
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let of_text = |name: &str| format!("L{name}<Ljava/lang/String;>;");
    let parameter = format!("<T:{OBJECT}>{OBJECT}");
    let generic = |spec: ClassSpec, flags: u16| {
        let spec = spec.signed(&parameter);
        spec.method(flags, "m", &format!("({OBJECT})V"))
            .signed("(TT;)V")
    };
    let exact = |spec: ClassSpec, flags: u16| spec.method(flags, "m", "(Ljava/lang/String;)V");
    let sub = |name: &str, of: &str| class(name).extends(of).signed(&of_text(of));
    let abstracts = PUBLIC | ABSTRACT;
    let extending = |name: &str, supertypes: &[&str]| {
        let types: String = supertypes.iter().map(|it| of_text(it)).collect();
        let spec = interface(name).implements(supertypes);
        spec.signed(&format!("{OBJECT}{types}"))
    };
    let result = |name: &str, result: &str| {
        let spec = interface(name).signed(&parameter);
        spec.method(abstracts, "r", &format!("({OBJECT}){result}"))
            .signed(&format!("(TT;){result}"))
    };
    let mixed = format!("{}Lp/Exact;", of_text("p/Generic"));
    let returning = |name: &str, parameters: &str, result: &str| {
        let class = result.split(['<', ';']).next().unwrap();
        let descriptor = format!("(){class};");
        let spec = interface(name).signed(&format!("{parameters}{OBJECT}"));
        spec.method(abstracts, "r", &descriptor)
            .signed(&format!("(){result}"))
    };
    let both = |name: &str, supertypes: &[&str]| interface(name).implements(supertypes);
    Root::with(&[
        exact(generic(class("p/A"), abstracts), PUBLIC).throws(&["java/lang/Exception"]),
        sub("p/ExactIsConcrete", "p/A"),
        exact(generic(class("p/B"), PUBLIC), abstracts),
        sub("p/GenericIsConcrete", "p/B"),
        generic(class("p/C"), PUBLIC),
        exact(interface("p/Exact"), abstracts),
        class("p/Inherits")
            .extends("p/C")
            .implements(&["p/Exact"])
            .signed(&format!("{}Lp/Exact;", of_text("p/C"))),
        exact(generic(class("p/D"), PUBLIC), PUBLIC),
        sub("p/BothConcrete", "p/D"),
        exact(generic(interface("p/E"), abstracts), abstracts),
        extending("p/BothAbstract", &["p/E"]),
        generic(interface("p/Generic"), abstracts),
        extending("p/OfText", &["p/Generic"]),
        interface("p/OfTwo")
            .implements(&["p/Generic", "p/Exact"])
            .signed(&format!("{OBJECT}{mixed}")),
        // A class can have a default method beside an abstract one of its superclass.
        generic(class("p/F"), abstracts),
        exact(interface("p/Default"), PUBLIC),
        class("p/BesideDefault")
            .extends("p/F")
            .implements(&["p/Default"])
            .signed(&format!("{}Lp/Default;", of_text("p/F"))),
        result("p/Wide", OBJECT),
        result("p/Narrow", "Ljava/lang/String;"),
        extending("p/WideFirst", &["p/Wide", "p/Narrow"]),
        extending("p/NarrowFirst", &["p/Narrow", "p/Wide"]),
        class("p/G")
            .extends("p/F")
            .implements(&["p/Default"])
            .signed(&format!("<T:{OBJECT}>Lp/F<TT;>;Lp/Default;")),
        exact(generic(interface("p/H"), abstracts), PUBLIC | STATIC),
        class("p/Typed")
            .field(PUBLIC, "a", "Lp/A;")
            .signed(&of_text("p/A"))
            .field(PUBLIC, "b", "Lp/B;")
            .signed(&of_text("p/B"))
            .field(PUBLIC, "d", "Lp/D;")
            .signed(&of_text("p/D"))
            .field(PUBLIC, "e", "Lp/E;")
            .signed(&of_text("p/E"))
            .field(PUBLIC, "g", "Lp/G;")
            .signed(&of_text("p/G"))
            .field(PUBLIC, "h", "Lp/H;")
            .signed(&of_text("p/H"))
            .method(PUBLIC | STATIC, "made", "(Lp/Box;)Lp/Made;")
            .signed("(Lp/Box<*>;)Lp/Made<Ljava/lang/Integer;>;"),
        interface("p/Box")
            .signed(&parameter)
            .method(abstracts, "get", &format!("(){OBJECT}"))
            .signed("()TT;"),
        interface("p/TextBox")
            .implements(&["p/Box"])
            .signed(&format!("{OBJECT}{}", of_text("p/Box"))),
        returning("p/AnyBox", "", "Lp/Box<*>;"),
        returning("p/OneBox", "", "Lp/Box<Ljava/lang/String;>;"),
        returning("p/OwnBox", "", "Lp/TextBox;"),
        both("p/AnyOne", &["p/AnyBox", "p/OneBox"]),
        both("p/OneAny", &["p/OneBox", "p/AnyBox"]),
        both("p/OneOwn", &["p/OneBox", "p/OwnBox"]),
        both("p/OwnOne", &["p/OwnBox", "p/OneBox"]),
        returning(
            "p/Ordered",
            "",
            "Ljava/lang/Comparable<Ljava/lang/String;>;",
        ),
        returning("p/Name", "", "Ljava/lang/String;"),
        both("p/OrderedName", &["p/Ordered", "p/Name"]),
        both("p/NameOrdered", &["p/Name", "p/Ordered"]),
        class("p/Around").signed(&parameter).inner(
            PUBLIC,
            "p/Around$In",
            Some("p/Around"),
            Some("In"),
        ),
        class("p/Around$In").inner(PUBLIC, "p/Around$In", Some("p/Around"), Some("In")),
        interface("p/AnyIn")
            .method(abstracts, "r", "()Lp/Around$In;")
            .signed("()Lp/Around<*>.In;"),
        interface("p/OneIn")
            .method(abstracts, "r", "()Lp/Around$In;")
            .signed("()Lp/Around<Ljava/lang/String;>.In;"),
        both("p/Ins", &["p/AnyIn", "p/OneIn"]),
        returning("p/AnyOf", &format!("<T:{OBJECT}>"), "Lp/Box<*>;"),
        returning(
            "p/OneOf",
            &format!("<T:{OBJECT}>"),
            "Lp/Box<Ljava/lang/String;>;",
        ),
        interface("p/Made")
            .implements(&["p/AnyOf", "p/OneOf"])
            .signed(&format!("{parameter}Lp/AnyOf<TT;>;Lp/OneOf<TT;>;")),
        // Two methods of a class file can differ only in their results.
        class("p/Results")
            .method(PUBLIC, "m", &format!("(Ljava/lang/String;){OBJECT}"))
            .method(PUBLIC, "m", "(Ljava/lang/String;)Ljava/lang/String;"),
    ])
}

#[test]
fn a_call_with_equal_parameters_selects_one_method_or_is_ambiguous() {
    let root = with_one_signature();
    let library = root.library(&["d"]);
    for (code, expected) in [
        (
            "p.ExactIsConcrete x) throws Exception { x.m(\"\");",
            "(Ljava/lang/String;)V",
        ),
        (
            "p.GenericIsConcrete x) { x.m(\"\");",
            "(Ljava/lang/Object;)V",
        ),
        ("p.Inherits x) { x.m(\"\");", "(Ljava/lang/Object;)V"),
        (
            "p.WideFirst x) { x.r(\"\").length();",
            "(Ljava/lang/Object;)Ljava/lang/String;",
        ),
        (
            "p.NarrowFirst x) { x.r(\"\").length();",
            "(Ljava/lang/Object;)Ljava/lang/String;",
        ),
        (
            "p.Results x) { x.m(\"\").length();",
            "(Ljava/lang/String;)Ljava/lang/String;",
        ),
        // The class has both methods, and only the value tells that their parameters are equal.
        (
            "p.Typed x) throws Exception { x.a.m(\"\");",
            "(Ljava/lang/String;)V",
        ),
        ("p.Typed x) { x.b.m(\"\");", "(Ljava/lang/Object;)V"),
        // The most exact result, in both orders.
        ("p.AnyOne x) { x.r().get().length();", "()Lp/Box;"),
        ("p.OneAny x) { x.r().get().length();", "()Lp/Box;"),
        ("p.OneOwn x) { x.r().get().length();", "()Lp/TextBox;"),
        ("p.OwnOne x) { x.r().get().length();", "()Lp/TextBox;"),
        (
            "p.OrderedName x) { String s = x.r() + 1;",
            "()Ljava/lang/String;",
        ),
        (
            "p.NameOrdered x) { String s = x.r() + 1;",
            "()Ljava/lang/String;",
        ),
        ("p.Ins x) { Object o = x.r();", "()Lp/Around$In;"),
    ] {
        let found = references(&library, code);
        let mut calls = found.iter().filter(|it| !it.starts_with("getfield"));
        let (_, descriptor) = calls.next().unwrap().split_once(':').unwrap();
        assert_eq!(descriptor, expected, "{code}");
    }
    let classes = ["BothConcrete", "BothAbstract", "OfTwo", "BesideDefault"];
    let sources = classes.map(|it| format!("class X {{ void f(p.{it} x) {{ x.¦m(\"\"); }} }}"));
    let mut sources: Vec<&str> = sources.iter().map(String::as_str).collect();
    sources.push(
        "interface I { void m(String s); } interface J extends p.OfText, I {} \
         class X { void f(J x) { x.¦m(\"\"); } }",
    );
    let fields = ["d", "e", "g"];
    let of_values =
        fields.map(|it| format!("class X {{ void f(p.Typed x) {{ x.{it}.¦m(\"\"); }} }}"));
    sources.extend(of_values.iter().map(String::as_str));
    let message = "reference to method `m` is ambiguous";
    refuse(
        &library,
        &[
            (SemanticError, message, &sources),
            (
                SemanticError,
                "unreported checked exception thrown by method `m`",
                &["class X { void f(p.Typed x) { x.a.¦m(\"\"); } }"],
            ),
            // The static method is the only concrete one.
            (
                SemanticError,
                "static method `m` of an interface can be called only through its name",
                &["class X { void f(p.Typed x) { x.h.¦m(\"\"); } }"],
            ),
            // The receiver can be raw.
            (
                UnsupportedSemantic,
                "a type argument whose effect is not known in the result of method `get` is unsupported",
                &[
                    "class X { void f(boolean c, p.Made m) { (c ? p.Typed.made(null) : m).r().¦get(); } }",
                ],
            ),
        ],
    );
    let source =
        "class X { void f(boolean c, p.Made m) { (c ? p.Typed.made(null) : m).r().hashCode(); } }";
    accept(&library, source);
}

#[test]
fn arguments_convert_to_the_types_that_the_class_gives_to_its_supertypes() {
    let root = classes();
    let library = root.library(&["d"]);
    let set = |class: &str| format!("virtual p/{class}.set:({OBJECT})V");
    let all = |class: &str| format!("virtual p/{class}.all:([{OBJECT})V");
    let array = |class: &str| format!("anewarray {class}");
    let rows: &[(&str, &[String])] = &[
        ("p.Text t) { t.set(\"a\");", &[set("Text")]),
        (
            "p.Text t) { t.set(t.v);",
            &[
                format!("getfield p/Text.v:{OBJECT}"),
                "checkcast java/lang/String".to_owned(),
                set("Text"),
            ],
        ),
        (
            "p.Num n) { n.set(1);",
            &[
                "static java/lang/Integer.valueOf:(I)Ljava/lang/Integer;".to_owned(),
                set("Num"),
            ],
        ),
        // The type of the parameter is String, and more specific than CharSequence.
        (
            "p.Text t) { t.pick(\"a\");",
            &[format!("virtual p/Text.pick:({OBJECT})I")],
        ),
        (
            "p.Base t) { t.pick(\"a\");",
            &["virtual p/Base.pick:(Ljava/lang/CharSequence;)I".to_owned()],
        ),
        // The array has elements of the type of the parameter.
        (
            "p.Text t) { t.all();",
            &[array("java/lang/String"), all("Text")],
        ),
        (
            "p.Text t) { t.all(\"a\", \"b\");",
            &[array("java/lang/String"), all("Text")],
        ),
        (
            "p.Text t) { t.all((String) null);",
            &[
                array("java/lang/String"),
                "checkcast java/lang/String".to_owned(),
                all("Text"),
            ],
        ),
        ("p.Text t, String[] a) { t.all(a);", &[all("Text")]),
        // A class without type parameters keeps its supertypes below a raw type.
        ("p.Below b) { b.set(\"a\");", &[set("Below")]),
        (
            "p.Texts t, String[] a) { t.all(a);",
            &[array("[Ljava/lang/String;"), all("Texts")],
        ),
        (
            "p.Base t) { t.all(\"a\");",
            &[array("java/lang/Object"), all("Base")],
        ),
        // The supertype gives the parameter a type with type arguments.
        ("p.OfText t, p.Base b) { t.set(b);", &[set("OfText")]),
        ("p.OfAny t, p.Base b) { t.set(b);", &[set("OfAny")]),
        ("p.OfHidden h) { h.set(null);", &[set("OfHidden")]),
    ];
    for (code, expected) in rows {
        let source = format!("class X {{ void f({code} }} }}");
        let class = &accept(&library, &source)[0];
        let method = class.methods.iter().find(|it| it.name == "f").unwrap();
        assert_eq!(references_and_arrays(class, method), *expected, "{code}");
    }
    let message = "no suitable overload found for method `set`";
    let programs: &[&str] = &[
        "class X { void f(p.Text t, Object o) { t.¦set(o); } }",
        "class X { void f(p.Num n) { n.¦set(1L); } }",
        "class X { void f(p.Below b, Object o) { b.¦set(o); } }",
        "class X extends p.Text { void f() { super.¦set(1); } }",
    ];
    let hidden: &[&str] = &["class X { void f(p.OfHidden h) { h.¦all(); } }"];
    let element = "the element type `p.Hidden` for method `all` is not accessible";
    refuse(
        &library,
        &[
            (SemanticError, message, programs),
            (SemanticError, element, hidden),
            (
                SemanticError,
                "reference to method `two` is ambiguous",
                &["class X { void f(p.Text t) { t.¦two(\"a\", \"b\"); } }"],
            ),
        ],
    );
}

#[test]
fn source_classes_call_and_override_the_methods_of_a_typed_supertype() {
    let root = classes();
    let library = root.library(&["d"]);
    let text = "Ljava/lang/String;";
    // The accessor for one method needs no types of the others, which can be missing.
    let source = "class X extends p.OfMissing { class In { void f() { near(1); } } }";
    compile(&library, &[source]).unwrap();
    // A source class overrides the method, or takes the type from the supertype.
    let source = "class Y extends p.Text { public void set(String s) {} } class Z extends p.Text {} \
         class X { static void f(Y y, Z z) { y.set(\"a\"); z.set(\"a\"); } }";
    let classes = accept(&library, source);
    let expected = [
        format!("virtual Y.set:({text})V"),
        format!("virtual Z.set:({OBJECT})V"),
    ];
    let class = classes
        .iter()
        .find(|it| it.methods.iter().any(|it| it.name == "f"));
    let class = class.unwrap();
    assert_eq!(references_of(class), expected);
}
