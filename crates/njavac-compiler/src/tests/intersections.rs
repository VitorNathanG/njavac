//! The least upper bounds of conditional expressions and `catch` clauses, and the intersection
//! types among them (JLS 25 §4.9, §4.10.4).

use super::inheritance::{accept, refuse};
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::class_path;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PUBLIC, library_of, standard_classes,
};

const FAMILY: &str = "interface I { void i(); } interface J {} \
     interface K extends J {} class S { int m(Object o) { return 1; } int m(S s) { return 2; } \
     private int own(String s) { return 1; } int own(Object o) { return 2; } public boolean equals(S s) { return true; } } \
     abstract class A extends S implements I, K {} abstract class B extends S implements I, K {} \
     abstract class C implements I {} abstract class D implements I {} abstract class E implements I, K {} \
     abstract class G extends S implements Runnable {} abstract class H extends S implements Runnable {} \
     final class F {}";

fn library() -> Library {
    let class = |name: &str| ClassSpec::new(PUBLIC, name).method(PUBLIC, "<init>", "()V");
    let mut classes = standard_classes();
    classes.extend([
        class("java/lang/StringBuffer").extends("java/lang/AbstractStringBuilder"),
        ClassSpec::new(ABSTRACT, "java/lang/Shut").implements(&["java/lang/Runnable"]),
        class("java/lang/Open").extends("java/lang/Shut"),
        class("java/lang/Opened").extends("java/lang/Open"),
        class("java/lang/OpenedToo").extends("java/lang/Open"),
        ClassSpec::new(ABSTRACT, "java/lang/ShutException").extends("java/lang/Exception"),
        class("java/lang/FirstException").extends("java/lang/ShutException"),
        class("java/lang/SecondException").extends("java/lang/ShutException"),
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "java/lang/Sealed")
            .permits(&["java/lang/One", "java/lang/Two"]),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/One")
            .implements(&["java/lang/Runnable", "java/lang/Sealed"]),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/Two")
            .implements(&["java/lang/Runnable", "java/lang/Sealed"]),
        ClassSpec::new(PUBLIC, "java/lang/Box")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "put", "(Ljava/lang/Object;)V")
            .signed("(TT;)V"),
        class("java/lang/RawBox")
            .extends("java/lang/Box")
            .implements(&["java/lang/Runnable"]),
        class("java/lang/OtherRawBox")
            .extends("java/lang/Box")
            .implements(&["java/lang/Runnable"]),
        ClassSpec::new(PUBLIC, "java/lang/Words")
            .extends("java/lang/Box")
            .signed("Ljava/lang/Box<Ljava/lang/String;>;"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/LastWords")
            .extends("java/lang/Box")
            .signed("Ljava/lang/Box<Ljava/lang/String;>;"),
        ClassSpec::new(PUBLIC, "java/lang/Texts")
            .extends("java/lang/Box")
            .implements(&["java/lang/Runnable"])
            .signed("Ljava/lang/Box<Ljava/lang/String;>;Ljava/lang/Runnable;"),
    ]);
    library_of(&classes)
}

fn with_family(member: &str) -> String {
    format!("class X {{ {member} }} {FAMILY}")
}

#[test]
fn a_bound_has_the_most_specific_common_classes_and_interfaces() {
    let library = library();
    for (parameters, value, bound) in [
        ("C a, D b", "c ? a : b", "I"),
        ("A a, C b", "c ? a : b", "I"),
        ("A a, B b", "c ? a : b", "S & I & K"),
        ("A a, B b", "c ? a : c ? null : b", "S & I & K"),
        ("A a, G b", "c ? a : b", "S"),
        ("A a, B b, E e", "c ? c ? a : b : e", "I & K"),
        ("A a, B b, E e", "c ? e : c ? b : a", "I & K"),
        ("A a, B b, G g", "c ? c ? a : b : g", "S"),
        ("A[] a, B[] b", "c ? a : b", "(S & I & K)[]"),
        ("A[][] a, B[][] b", "c ? a : b", "(S & I & K)[][]"),
        ("C[] a, D[] b", "c ? a : b", "I[]"),
        (
            "Integer a, String b",
            "c ? a : b",
            "java.io.Serializable & Comparable",
        ),
        ("int[] a, String b", "c ? a : b", "java.io.Serializable"),
        (
            "int[] a, long[] b",
            "c ? a : b",
            "java.io.Serializable & Cloneable",
        ),
        // The inaccessible class is only between two of the three.
        (
            "Opened a, OpenedToo b, Runnable r",
            "c ? c ? a : b : r",
            "Runnable",
        ),
    ] {
        let program = with_family(&format!(
            "Object f(boolean c, {parameters}) {{ return (F) ¦({value}); }}"
        ));
        let message = format!("incompatible types: `{bound}` cannot be converted to `F`");
        refuse(&library, &[(SemanticError, &message, &[&program])]);
    }
    let program = with_family(
        "Object f(boolean c, StringBuilder a, StringBuffer b) { return \"\" + (c ¦? a : b); }",
    );
    let array = with_family(
        "Object f(boolean c, StringBuilder[] a, StringBuffer[] b) { return \"\" + (c ¦? a : b); }",
    );
    let message = "a conditional expression whose operands have an inaccessible common superclass is unsupported";
    refuse(
        &library,
        &[(UnsupportedSemantic, message, &[&program, &array])],
    );
}

#[test]
fn a_generic_part_is_raw_if_every_operand_has_it_raw() {
    let library = library();
    accept(
        &library,
        "class X { void f(boolean c, RawBox p, OtherRawBox q) { (c ? p : q).put(1); } }",
    );
    let typed = [
        "class X { void f(boolean c, RawBox p, Texts t) { (c ? p : t).¦put(1); } }",
        "class X { void f(boolean c, RawBox p, OtherRawBox q, Texts t) { (c ? c ? p : q : t).¦put(1); } }",
        "class X { void f(boolean c, RawBox p, OtherRawBox q, Texts t) { (c ? c ? p : t : q).¦put(1); } }",
    ];
    // The interface is disjoint from a final class, whatever the other part is.
    let compared = |class: &str| {
        format!(
            "class X {{ boolean f(boolean c, RawBox p, Texts t, {class} o) {{ return o ¦== (c ? p : t); }} }}"
        )
    };
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                "this comparison of library types is unsupported",
                &[&compared("Words")],
            ),
            (
                SemanticError,
                "incomparable types: `LastWords` and `Box & Runnable`",
                &[&compared("LastWords")],
            ),
        ],
    );
    let message =
        "a type argument whose effect is not known in a call of method `put` is unsupported";
    refuse(&library, &[(UnsupportedSemantic, message, &typed)]);
}

#[test]
fn a_value_converts_by_the_parts_of_its_type() {
    let library = library();
    for member in [
        "void g(S s) {} void f(boolean c, A a, B b, Object[] o) { o[0] = (c ? a : b); g(c ? a : b); }",
        "J f(boolean c, A a, B b) { return (J) (c ? a : b); }",
        "Runnable f(boolean c, A a, B b) { return (Runnable) (c ? a : b); }",
        "S[] f(boolean c, A[] a, B[] b) { return (S[]) (c ? a : b); }",
        // Neither of the two types has all parts of the other one.
        "boolean f(boolean c, A a, B b, G g, H h) { return (c ? a : b) == (c ? g : h); }",
        "boolean f(boolean c, A a, B b, I d) { return (c ? a : b) == (c ? b : a) & d == (c ? a : b); }",
        "boolean f(boolean c, Integer i) { return i == (c ? \"a\" : i); }",
        "int f(boolean c) { return (int) (c ? 7 : \"a\"); }",
        "boolean f(boolean c, A a, B b) { return (c ? a : b) instanceof G; }",
        "String f(boolean c, A a, B b) { return \"\" + (c ? a : b) + (c ? new Integer[1] : new String[1]); }",
        "void f(boolean c, A a, B b) { synchronized (c ? a : b) { } }",
        "int f(boolean c, A[] a, B[] b) { return (c ? a : b).length + (c ? a : b).clone().length; }",
        "void f(boolean c, A[] a, B[] b, A v) { (c ? a : b)[0] = v; (c ? a : b)[0] = null; }",
        "void f(boolean c, A[] a, B[] b, A v, B w) { (c ? a : b)[0] = (c ? v : w); }",
        "void f(boolean c, Integer[] a, String[] b) { (c ? a : b)[0] = 5; (c ? a : b)[0] += \"x\"; }",
    ] {
        accept(&library, &with_family(member));
    }
    let thrown = "static class X1 extends Exception implements I { public void i() {} } static class X2 extends Exception implements I { public void i() {} }";
    let throws =
        format!("void f(boolean c) throws Exception {{ throw c ? new X1() : new X2(); }} {thrown}");
    accept(&library, &with_family(&throws));
    let unreported = format!("void f(boolean c) {{ ¦throw c ? new X1() : new X2(); }} {thrown}");
    let message = "unreported checked exception thrown by `throw`";
    refuse(
        &library,
        &[(SemanticError, message, &[&with_family(&unreported)])],
    );
    let rows = [
        // Only the interface `Sealed` is disjoint from the class.
        (
            "incomparable types: `S` and `Runnable & Sealed`",
            "boolean f(boolean c, One a, Two b, S s) { return s ¦== (c ? a : b); }",
        ),
        (
            "incompatible types: `Runnable & Sealed` cannot be converted to `S`",
            "S f(boolean c, One a, Two b) { return (S) ¦(c ? a : b); }",
        ),
        (
            "incompatible types: `S & I & K` cannot be converted to `F`",
            "F f(boolean c, A a, B b) { return (F) ¦(c ? a : b); }",
        ),
        (
            "incomparable types: `F` and `S & I & K`",
            "boolean f(boolean c, A a, B b, F x) { return x ¦== (c ? a : b); }",
        ),
        (
            "cannot assign `Object` to `java.io.Serializable & Comparable`",
            "void f(boolean c, Integer[] a, String[] b) { (c ? a : b)[0] = ¦new Object(); }",
        ),
        // This is a subtype of one of the parts.
        (
            "cannot assign `Throwable` to `java.io.Serializable & Comparable`",
            "void f(boolean c, Integer[] a, String[] b) { (c ? a : b)[0] = ¦new Throwable(); }",
        ),
    ];
    for (message, member) in rows {
        refuse(
            &library,
            &[(SemanticError, message, &[&with_family(member)])],
        );
    }
}

#[test]
fn a_call_finds_the_methods_of_the_class() {
    let library = library();
    let program = with_family(
        "void f(boolean c, A a, B b, G g, H h) { (c ? a : b).m(a); (c ? g : h).m(\"x\"); (c ? g : h).equals(g); (c ? a : b).hashCode(); (c ? g : h).own(\"x\"); }",
    );
    assert_eq!(
        references_of(&accept(&library, &program)[0]),
        [
            "virtual S.m:(LS;)I",
            "virtual S.m:(Ljava/lang/Object;)I",
            "virtual S.equals:(LS;)Z",
            "virtual java/lang/Object.hashCode:()I",
            // The private method is no member.
            "virtual S.own:(Ljava/lang/Object;)I",
        ]
    );
    // A public method can be used although the interface is not accessible.
    accept(
        &library,
        "package q; class X { int f(boolean c, p.A a, p.B b) { return (c ? a : b).m(); } } \
         | package p; public class A extends S implements I {} | package p; public class B extends S implements I {} \
         | package p; public class S { public int m() { return 1; } } | package p; interface I {}",
    );
    // The object has the class of the code.
    accept(
        &library,
        "package q; class X extends p.S { static class A extends X implements I {} static class B extends X implements I {} interface I {} \
         static int f(boolean c, A a, B b) { return (c ? a : b).m(); } } \
         | package p; public class S { protected int m() { return 1; } }",
    );
    // The parts can be local classes.
    let local = "class X { void f(boolean c) { interface I { void i(); } class S { void m() {} } \
         abstract class A extends S implements I {} abstract class B extends S implements I {} \
         A a = null; B b = null; (c ? a : b).i(); (c ? a : b).m(); } }";
    assert_eq!(
        references_of(&accept(&library, local)[0]),
        ["interface X$1I.i:()V", "virtual X$1S.m:()V"]
    );
    let created = with_family("void f(boolean c, A a, B b) { (c ? a : b).new ¦In(); }");
    let message = "using `In` of a value of type `S & I & K` is unsupported";
    refuse(&library, &[(UnsupportedSemantic, message, &[&created])]);
    let enclosing = "class X extends S.In { X(boolean c, A a, B b) { ¦(c ? a : b).super(); } } class S { class In {} } interface I {} class A extends S implements I {} class B extends S implements I {}";
    let message = "using `S.In` of a value of type `S & I` is unsupported";
    refuse(&library, &[(UnsupportedSemantic, message, &[enclosing])]);
    let switch = "class X { void f(boolean c) { switch (c ¦? 1 : \"a\") { default: } } }";
    let message = "a switch over this type is unsupported";
    refuse(&library, &[(UnsupportedSemantic, message, &[switch])]);
}

#[test]
fn an_exception_parameter_has_the_bound_of_the_alternatives() {
    let library = library();
    let family = "class L extends Exception implements I, AutoCloseable { public void i() {} public void close() {} } \
         class M extends Exception implements I, AutoCloseable { public void i() {} public void close() {} } class N extends Exception {} interface I { void i(); }";
    let program = |body: &str| {
        format!(
            "class X {{ static void t() throws L, M, N {{}} static void f() throws N {{ try {{ t(); }} catch (L|M x) {{ {body} }} }} }} {family}"
        )
    };
    for body in [
        "Exception e = x; I i = x; Object o = x; x.hashCode(); x.i();",
        "class In { I i = x; }",
    ] {
        accept(&library, &program(body));
    }
    // The common class declares `close()`.
    let closed = "class X { static void t() throws L, M {} static void f() { try { t(); } catch (L|M x) { try (x) { } } } } \
         class K extends Exception implements AutoCloseable { public void close() {} } interface I {} class L extends K implements I {} class M extends K implements I {}";
    let class = &accept(&library, closed)[0];
    let calls = references_of(class);
    assert!(
        calls.contains(&"virtual K.close:()V".to_owned()),
        "{calls:?}"
    );
    let bound = "Exception & I & AutoCloseable";
    refuse(
        &library,
        &[
            // The interface declares the exception, but not the classes of the values.
            (
                SemanticError,
                "unreported checked exception thrown by method `close`",
                &[&program("try (¦x) { }")],
            ),
            (
                UnsupportedSemantic,
                "a clause for exceptions whose common superclass is not accessible is unsupported",
                &[
                    "class X { static void t() throws FirstException, SecondException {} void f() { try { t(); } catch (FirstException|SecondException ¦x) { } } }",
                ],
            ),
            (
                SemanticError,
                &format!("cannot assign `{bound}` to `N`"),
                &[&program("N n = ¦x;")],
            ),
        ],
    );
}

/// `A` and `B` have a class and interfaces in common, and `U` and `V` only interfaces.
const MEMBERS: &str = "interface I { int K = 1; void who(); void i(); void t() throws Exception; void over(Object o); static void s() {} } \
     interface J { int K = 2; void j(); void over(String s); boolean equals(Object o); } \
     interface L extends J {} interface P { default void p() {} } \
     class S { static int K; int n; public void who() {} public void m() {} public void t() {} private void p() {} } \
     abstract class A extends S implements I, L, P {} abstract class B extends S implements I, L, P {} \
     abstract class U implements I, J {} abstract class V implements I, J {}";

/// The references of `body`, in which `a` and `b` have the classes `A` and `B` of `classes`.
fn references(library: &Library, body: &str, classes: &str) -> Vec<String> {
    let program = format!("class X {{ void f(boolean c, A a, B b) {{ {body} }} }} {classes}");
    references_of(&accept(library, &program)[0])
}

#[test]
fn a_reference_names_the_part_that_has_the_member() {
    let library = library();
    for (body, expected) in [
        ("(c ? a : b).who();", "virtual S.who:()V"),
        ("(c ? a : b).m();", "virtual S.m:()V"),
        // The method of the class throws nothing.
        ("(c ? a : b).t();", "virtual S.t:()V"),
        ("(c ? a : b).i();", "interface I.i:()V"),
        // A superinterface of the part declares it.
        ("(c ? a : b).j();", "interface L.j:()V"),
        // The private method of the class is no member.
        ("(c ? a : b).p();", "interface P.p:()V"),
        (
            "(c ? a : b).over(\"x\");",
            "interface L.over:(Ljava/lang/String;)V",
        ),
        (
            "(c ? a : b).over(a);",
            "interface I.over:(Ljava/lang/Object;)V",
        ),
        ("int i = (c ? a : b).n;", "getfield S.n:I"),
        ("(c ? a : b).n = 1;", "putfield S.n:I"),
    ] {
        assert_eq!(references(&library, body, MEMBERS), [expected], "{body}");
    }
    assert_eq!(
        references(&library, "(c ? a : b).n += 2;", MEMBERS),
        ["getfield S.n:I", "putfield S.n:I"]
    );
    let only_interfaces = "class X { void f(boolean c, U u, V v) { (c ? u : v).equals(u); (c ? u : v).hashCode(); } }";
    let program = format!("{only_interfaces} {MEMBERS}");
    assert_eq!(
        references_of(&accept(&library, &program)[0]),
        [
            "virtual java/lang/Object.equals:(Ljava/lang/Object;)Z",
            "virtual java/lang/Object.hashCode:()I",
        ]
    );
    let program = |body: &str| {
        format!("class X {{ void f(boolean c, A a, B b, U u, V v) {{ {body} }} }} {MEMBERS}")
    };
    refuse(
        &library,
        &[
            (
                SemanticError,
                "reference to `K` is ambiguous",
                &[
                    &program("int k = (c ? a : b).¦K;"),
                    &program("int k = (c ? u : v).¦K;"),
                ],
            ),
            (
                SemanticError,
                "cannot find method `s` with 0 argument(s)",
                &[&program("(c ? a : b).¦s();")],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by method `t`",
                &[&program("(c ? u : v).¦t();")],
            ),
            (
                SemanticError,
                "method `clone` has protected access in `java.lang.Object`",
                &[
                    "class X { void f(boolean c, A a, B b) { (c ? a : b).¦clone(); } } interface N { Object clone(); } class S {} abstract class A extends S implements N { public abstract Object clone(); } abstract class B extends S implements N { public abstract Object clone(); }",
                ],
            ),
            (
                UnsupportedSemantic,
                "a type argument whose effect is not known in a call of method `compareTo` is unsupported",
                &["class X { void f(boolean c) { (c ? 1 : \"a\").¦compareTo(null); } }"],
            ),
        ],
    );
}

#[test]
fn a_field_that_hides_another_one_is_not_named() {
    let library = library();
    let body = "void f(boolean c, A a, B b) { Object o = (c ? a : b).K; }";
    // The type has the field of `I` through `J`, because it does not inherit that of `S`.
    for (program, expected) in [
        (
            format!(
                "class X {{ {body} static class S implements I {{ private static int[] K = {{2}}; }} \
                 static class A extends S implements J {{}} static class B extends S implements J {{}} }} \
                 interface I {{ int[] K = {{1}}; }} interface J extends I {{}}"
            ),
            "getstatic J.K:[I",
        ),
        (
            format!(
                "package q; class X {{ {body} }} interface J extends p.I {{}} \
                 class A extends p.S implements J {{}} class B extends p.S implements J {{}} \
                 | package p; public interface I {{ int[] K = {{1}}; }} \
                 | package p; public class S implements I {{ static int[] K = {{2}}; }}"
            ),
            "getstatic q/J.K:[I",
        ),
    ] {
        assert_eq!(references_of(&accept(&library, &program)[0]), [expected]);
    }
}

#[test]
fn parts_with_one_signature_are_one_method() {
    let library = library();
    let values = "abstract class A extends S implements I, J { public abstract String m(); } abstract class B extends S implements I, J { public abstract String m(); }";
    for (body, classes, expected) in [
        // The result of the interface can take the place of the other one.
        (
            "String s = (c ? a : b).m();",
            "abstract class S { abstract Object m(); } interface I { String m(); } interface J {}",
            "interface I.m:()Ljava/lang/String;",
        ),
        (
            "String s = (c ? a : b).m();",
            "class S {} interface I { Object m(); } interface J { String m(); }",
            "interface J.m:()Ljava/lang/String;",
        ),
        // Only one of the clauses permits the exception.
        (
            "(c ? a : b).m();",
            "class S {} interface I { String m() throws Exception; } interface J { String m(); }",
            "interface J.m:()Ljava/lang/String;",
        ),
        (
            "(c ? a : b).m();",
            "class S {} interface I { String m(); } interface J { String m() throws Exception; }",
            "interface J.m:()Ljava/lang/String;",
        ),
        // The class of each value has its own method.
        (
            "(c ? a : b).m();",
            "class S {} interface I { default String m() { return null; } } interface J { default String m() { return null; } }",
            "interface J.m:()Ljava/lang/String;",
        ),
        (
            "(c ? a : b).toString();",
            "abstract class S { public abstract String toString(); } interface I {} interface J {}",
            "virtual S.toString:()Ljava/lang/String;",
        ),
        (
            "(c ? a : b).toString();",
            "abstract class S { public abstract String toString(); } interface I { String toString(); } interface J {}",
            "interface I.toString:()Ljava/lang/String;",
        ),
    ] {
        let classes = format!("{values} {classes}");
        assert_eq!(
            references(&library, body, &classes),
            [expected],
            "{classes}"
        );
    }
    let (_root, library) = class_path(
        "class S
         interface I = <X:Ljava/lang/Exception;>{O}
           abstract m()V throws java/lang/Exception = ()V^TX;
           abstract n()V throws java/lang/Exception = ()V^TX;
         interface J
           abstract m()V
         class A : S I J = LS;LI<Ljava/lang/RuntimeException;>;LJ;
           m()V
           n()V
         class B : S I J = LS;LI<Ljava/lang/RuntimeException;>;LJ;
           m()V
           n()V",
    );
    assert_eq!(
        references(&library, "(c ? a : b).m();", ""),
        ["interface J.m:()V"]
    );
    let message = "an exception of an unknown type thrown by method `n` is unsupported";
    let program = "class X { void f(boolean c, A a, B b) { (c ? a : b).¦n(); } }";
    refuse(&library, &[(UnsupportedSemantic, message, &[program])]);
}

#[test]
fn a_part_that_is_not_accessible_is_not_named() {
    let library = library();
    // The names give both orders.
    for (hidden, open) in [("H", "O"), ("O", "H")] {
        let program = |body: &str| {
            format!(
                "package q; class X {{ void f(boolean c, p.A a, p.B b) {{ {body} }} }} \
                 | package p; public abstract class A implements {hidden}, {open} {{}} | package p; public abstract class B implements {hidden}, {open} {{}} \
                 | package p; interface {hidden} extends T {{ int H = 1; void both(); void t(); String toString(); void hidden(); }} \
                 | package p; public interface {open} extends T {{ void both(); }} \
                 | package p; public interface T {{ Object K = \"\"; void t(); void u(); }}"
            )
        };
        for (body, expected) in [
            ("(c ? a : b).u();", format!("interface p/{open}.u:()V")),
            // Both inherit it.
            (
                "Object o = (c ? a : b).K;",
                format!("getstatic p/{open}.K:Ljava/lang/Object;"),
            ),
            (
                "(c ? a : b).both();",
                format!("interface p/{open}.both:()V"),
            ),
            (
                "(c ? a : b).toString();",
                "virtual java/lang/Object.toString:()Ljava/lang/String;".to_owned(),
            ),
            (
                "(c ? a : b).hashCode();",
                "virtual java/lang/Object.hashCode:()I".to_owned(),
            ),
        ] {
            let classes = accept(&library, &program(body));
            assert_eq!(references_of(&classes[0]), [expected], "{body}");
        }
        let method =
            format!("method `hidden` is a member of `p.{hidden}`, which is not accessible");
        // The method of the interface overrides the one that the other interface inherits.
        let overriding = format!("method `t` is a member of `p.{hidden}`, which is not accessible");
        let field = format!("field `H` is a member of `p.{hidden}`, which is not accessible");
        refuse(
            &library,
            &[
                (
                    SemanticError,
                    &method,
                    &[&program("(c ? a : b).¦hidden();")],
                ),
                (SemanticError, &overriding, &[&program("(c ? a : b).¦t();")]),
                (
                    SemanticError,
                    &field,
                    &[&program("int k = (c ? a : b).¦H;")],
                ),
            ],
        );
    }
    let class = "package q; class X { void f(boolean c, p.A a, p.B b) { (c ? a : b).¦m(); } } \
         | package p; public class A extends S implements I {} | package p; public class B extends S implements I {} \
         | package p; class S { public void m() {} } | package p; public interface I {}";
    let message = "method `m` is a member of `p.S`, which is not accessible";
    refuse(&library, &[(SemanticError, message, &[class])]);
}

#[test]
fn an_inaccessible_part_with_another_member_refuses_the_use() {
    let library = library();
    let program = |body: &str, hidden: &str, open: &str| {
        let supertypes = if hidden.starts_with("class") {
            "extends H implements O"
        } else {
            "implements H, O"
        };
        format!(
            "package q; class X {{ void f(boolean c, p.A a, p.B b) {{ {body} }} }} \
             | package p; public abstract class A {supertypes} {{}} | package p; public abstract class B {supertypes} {{}} \
             | package p; {hidden} | package p; public interface O {{ {open} }}"
        )
    };
    for (body, hidden, open) in [
        // The hidden method does not apply.
        (
            "(c ? a : b).¦m(5);",
            "interface H { void m(String s); }",
            "void m(Object o);",
        ),
        // The type of the call depends on it.
        (
            "(c ? a : b).¦m();",
            "interface H { String m(); }",
            "Object m();",
        ),
        // So do its exceptions.
        (
            "(c ? a : b).¦m();",
            "interface H { void m(); }",
            "void m() throws Exception;",
        ),
        // It takes other numbers of arguments.
        (
            "(c ? a : b).¦m(null);",
            "interface H { void m(Object... o); }",
            "void m(Object[] o);",
        ),
        // The accessible method has the types of only one of two.
        (
            "(c ? a : b).¦m(\"\");",
            "interface H { void m(Object o); void m(String s); }",
            "void m(Object o);",
        ),
    ] {
        let message = "a use of method `m` on a value with an inaccessible supertype that has \
                       another method of this name is unsupported";
        refuse(
            &library,
            &[(
                UnsupportedSemantic,
                message,
                &[&program(body, hidden, open)],
            )],
        );
    }
    let message = "a use of field `K` on a value with an inaccessible supertype that has another \
                   field of this name is unsupported";
    let interface = program(
        "Object k = (c ? a : b).¦K;",
        "interface H { Object K = \"\"; }",
        "Object K = \"\";",
    );
    refuse(&library, &[(UnsupportedSemantic, message, &[&interface])]);
    // A class does not inherit a field that its code cannot access.
    let class = program(
        "Object k = (c ? a : b).K;",
        "class H { public Object K; }",
        "Object K = \"\";",
    );
    assert_eq!(
        references_of(&accept(&library, &class)[0]),
        ["getstatic p/O.K:Ljava/lang/Object;"]
    );
    for (body, hidden, open, expected) in [
        // No number of arguments fits both methods.
        (
            "(c ? a : b).m(1, 2);",
            "class H { public void m(int i) {} }",
            "void m(int i, int j);",
            "interface p/O.m:(II)V",
        ),
        // One of two accessible methods has the types.
        (
            "(c ? a : b).m(\"\");",
            "interface H { void m(String s); }",
            "void m(String s); void m(Object o);",
            "interface p/O.m:(Ljava/lang/String;)V",
        ),
        // The results and the exceptions are equal, too.
        (
            "try { Object o = (c ? a : b).m(); } catch (Exception e) {}",
            "interface H { Object m() throws Exception; }",
            "Object m() throws Exception;",
            "interface p/O.m:()Ljava/lang/Object;",
        ),
    ] {
        let classes = accept(&library, &program(body, hidden, open));
        assert_eq!(references_of(&classes[0]), [expected], "{body}");
    }
    for (argument, generic, open) in [
        // The result has another type argument.
        (
            "null",
            "abstract m({O})LList; = ({O})LList<TT;>;",
            "abstract m({O})LList; = ({O})LList<{O}>;",
        ),
        // The types are equal, but the descriptors differ.
        ("null", "abstract m({O})V = (TT;)V", "abstract m({S})V"),
        // The type argument gives the method other types than the descriptor.
        ("null", "abstract m({O})V = (TT;)V", "abstract m({O})V"),
        // The type of the parameter is not known.
        (
            "null",
            "abstract m({O})V = <U:{O}>(TU;)V",
            "abstract m({O})V",
        ),
        // Each method throws its own type parameter.
        (
            "",
            "abstract m()V throws java/lang/Exception = <E:Ljava/lang/Exception;>()V^TE;",
            "abstract m()V throws java/lang/Exception = <E:Ljava/lang/Exception;>()V^TE;",
        ),
    ] {
        let (_root, library) = class_path(&format!(
            "interface List = <E:{{O}}>{{O}}
             package interface p/G = <T:{{O}}>{{O}}
               {generic}
             package interface p/H : - p/G = {{O}}Lp/G<{{S}}>;
             interface p/O
               {open}
             abstract class p/A : - p/H p/O
             abstract class p/B : - p/H p/O"
        ));
        let program = format!(
            "class X {{ void f(boolean c, p.A a, p.B b) {{ (c ? a : b).¦m({argument}); }} }}"
        );
        let message = "a use of method `m` on a value with an inaccessible supertype that has \
                       another method of this name is unsupported";
        refuse(&library, &[(UnsupportedSemantic, message, &[&program])]);
    }
    let fields = |supertypes: &str| {
        class_path(&format!(
            "package interface p/H
               static final field K {{O}}
             interface p/O
               static final field K {{O}}
             interface p/P
               static final field K {{O}}
             class p/S
             abstract class p/A : {supertypes}
             abstract class p/B : {supertypes}"
        ))
    };
    let program = "class X { void f(boolean c, p.A a, p.B b) { Object k = (c ? a : b).¦K; } }";
    // Accessible parts alone make the name ambiguous.
    let (_root, library) = fields("- p/H p/O p/P");
    let message = "reference to `K` is ambiguous";
    refuse(&library, &[(SemanticError, message, &[program])]);
    // The class does not inherit the field of the interface.
    let (_root, library) = fields("p/S p/H p/O");
    let classes = accept(&library, &program.replace('¦', ""));
    assert_eq!(
        references_of(&classes[0]),
        ["getstatic p/O.K:Ljava/lang/Object;"]
    );
}

#[test]
fn members_with_less_access_depend_on_the_place() {
    let library = library();
    let values = "| package p; public class A extends S implements q.I {} | package p; public class B extends S implements q.I {}";
    // Both packages use the same type in one program.
    let program = format!(
        "package p; class X {{ void f(boolean c, A a, B b) {{ (c ? a : b).near(); }} }} \
         | package q; class Y {{ void f(boolean c, p.A a, p.B b) {{ (c ? a : b).¦near(); }} }} \
         | package p; public class S {{ void near() {{}} }} | package q; public interface I {{}} {values}"
    );
    let message = "cannot find method `near` with 0 argument(s)";
    refuse(&library, &[(SemanticError, message, &[&program])]);
    let near = program.replace("(c ? a : b).¦near();", "");
    assert_eq!(
        references_of(&accept(&library, &near)[0]),
        ["virtual p/S.near:()V"]
    );
    // The JVM selects the method of the class, although the code cannot use it.
    let (_root, library) = class_path(
        "class p/S
           package m()V
           package s()V
           package d()V
         interface p/I
           m()V
         class p/A : p/S p/I q/J java/util/Loud
         class p/B : p/S p/I q/J java/util/Loud",
    );
    let source = "| package q; public interface J { default void s() {} }";
    let message = |name: &str| {
        format!(
            "a call of method `{name}` of an interface beside one of a superclass that is not inherited or accessible is unsupported"
        )
    };
    let program = |name: &str| {
        format!(
            "package r; class X {{ void f(boolean c, p.A a, p.B b) {{ (c ? a : b).¦{name}(); }} }} {source}"
        )
    };
    refuse(
        &library,
        &[
            (UnsupportedSemantic, &message("m"), &[&program("m")]),
            (UnsupportedSemantic, &message("s"), &[&program("s")]),
            (UnsupportedSemantic, &message("d"), &[&program("d")]),
        ],
    );
}

#[test]
fn a_subclass_uses_protected_members_of_the_class() {
    let library = library();
    let program = |superclass: &str, place: &str| {
        format!(
            "package q; class X extends p.S {{ {place} }} class Z extends p.S {{}} class A extends {superclass} implements I {{}} class B extends {superclass} implements I {{}} interface I {{}} \
             | package p; public class S {{ protected int n; protected void m() {{}} }}"
        )
    };
    let body = "void f(boolean c, A a, B b) { (c ? a : b).m(); (c ? a : b).n = 1; }";
    assert_eq!(
        references_of(&accept(&library, &program("X", body))[0]),
        ["virtual q/X.m:()V", "putfield q/X.n:I"]
    );
    // An accessor of the subclass uses them.
    let classes = accept(&library, &program("X", &format!("class In {{ {body} }}")));
    let inner = classes.iter().find(|it| it.this_class == "q/X$In");
    assert_eq!(
        references_of(inner.expect("the class is written")),
        ["virtual q/X.access-0:()V", "virtual q/X.access-1:(I)V"]
    );
    let use_of = |call: &str| program("Z", &format!("void f(boolean c, A a, B b) {{ {call} }}"));
    let message = |member: &str| format!("{member} has protected access in `p.S`");
    refuse(
        &library,
        &[
            (
                SemanticError,
                &message("method `m`"),
                &[&use_of("(c ? a : b).¦m();")],
            ),
            (
                SemanticError,
                &message("field `n`"),
                &[&use_of("(c ? a : b).¦n = 1;")],
            ),
        ],
    );
}

#[test]
fn unknown_type_arguments_give_no_erased_types() {
    let (_root, library) = class_path(
        "interface Tag
         class Outer = <T:{O}>{O}
         class Outer$In
           get(){O} = ()TT;
         class InText : Outer$In Tag = LOuter<{S}>.In;LTag;
         class InNumber : Outer$In Tag = LOuter<{S}>.In;LTag;
         interface G = <T:{O}>{O}
           abstract get(){O} = ()TT;
           abstract put({O})V = (TT;)V
           abstract all(LG;)V = (LG<*>;)V
           abstract size()I
         class S
         class Text : S G = LS;LG<{S}>;
         class Words : S G = LS;LG<{S}>;
         class Number : S G = LS;LG<{I}>;
         class Raw : S G
         class OtherRaw : S G
         class Common : - G = {O}LG<{S}>;
         class First : Common Tag
         class Second : Common Tag",
    );
    let program = |classes: [&str; 2], body: &str| {
        let [a, b] = classes;
        format!("class X {{ void f(boolean c, {a} a, {b} b) {{ {body} }} }}")
    };
    let get = "(c ? a : b).¦get();";
    let message =
        "a type argument whose effect is not known in the result of method `get` is unsupported";
    let put = "a type argument whose effect is not known in a call of method `put` is unsupported";
    for classes in [["Text", "Words"], ["Text", "Number"], ["Text", "Raw"]] {
        for body in ["(c ? a : b).size();", "(c ? a : b).all(null);"] {
            accept(&library, &program(classes, body));
        }
        let program = |body: &str| program(classes, body);
        refuse(
            &library,
            &[
                (UnsupportedSemantic, message, &[&program(get)]),
                (
                    UnsupportedSemantic,
                    put,
                    &[&program("(c ? a : b).¦put(null);")],
                ),
            ],
        );
    }
    let inner = program(["InText", "InNumber"], get);
    refuse(&library, &[(UnsupportedSemantic, message, &[&inner])]);
    // The class of the intersection itself names the type arguments.
    let common = program(
        ["First", "Second"],
        "String s = (c ? a : b).get(); (c ? a : b).put(s);",
    );
    accept(&library, &common);
    let raw = program(
        ["Raw", "OtherRaw"],
        "Object o = (c ? a : b).get(); (c ? a : b).put(1);",
    );
    accept(&library, &raw);
}

#[test]
fn a_call_does_not_run_another_method_with_the_descriptor() {
    // The interfaces got their methods after the classes were compiled.
    let (_root, library) = class_path(
        "interface List = <E:{O}>{O}
         interface I
           varargs m([LList;)V
           n({O})V
         class C
           m([LList;)V = ([LList<{I}>;)V
         class A : C I
         class B : C I
         class G = <T:{O}>{O}
           n({O})V = (TT;)V
         class D : G = LG<{S}>;
         class E : D I
         class F : D I",
    );
    for (name, call) in [
        (
            "m",
            "void f(boolean c, A a, B b, List x) { (c ? a : b).¦m(x, x); }",
        ),
        (
            "n",
            "void f(boolean c, E a, F b) { (c ? a : b).¦n(new Object()); }",
        ),
    ] {
        let message = format!(
            "a call of method `{name}` for which the JVM finds another method with its descriptor is unsupported"
        );
        let program = format!("class X {{ {call} }}");
        refuse(&library, &[(UnsupportedSemantic, &message, &[&program])]);
    }
}

#[test]
fn some_valid_calls_are_refused() {
    let beside = "a call of method `p` of an interface beside one of a superclass that is not inherited or accessible is unsupported";
    let another = "a call of method `z` for which the JVM finds another method with its descriptor is unsupported";
    let library = library();
    // The class has the method of `P`, but the JVM finds the private one of `S` in it.
    let hidden = "class X { void f(boolean c, A a, B b) { (c ? a : b).¦p(); } } interface P { default void p() {} } interface J extends P {} \
         class S { private void p() {} } class T extends S implements P {} class A extends T implements J {} class B extends T implements J {}";
    let inaccessible = "package q; class X { void f(boolean c, p.A a, p.B b) { (c ? a : b).¦z(); } } \
         | package p; interface Hid { default void z() {} } | package p; public interface Pub { void z(); } \
         | package p; public abstract class A implements Hid, Pub { public abstract void z(); } \
         | package p; public abstract class B implements Hid, Pub { public abstract void z(); }";
    refuse(
        &library,
        &[
            (UnsupportedSemantic, beside, &[hidden]),
            (UnsupportedSemantic, another, &[inaccessible]),
        ],
    );
    let (_root, library) = class_path(
        "interface Tag
         interface Coll = <E:{O}>{O}
           to(LTag;)[{O} = <T:{O}>(LTag;)[TT;
         class List : - Coll = <E:{O}>{O}LColl<TE;>;
           to()[{O}
           to([{O})[{O} = <T:{O}>([TT;)[TT;
           all(LColl;)Z = (LColl<*>;)Z
         class Raw : List Tag
         class Texts : List Tag = LList<{S}>;LTag;
         class Numbers : List Tag = LList<{I}>;LTag;",
    );
    accept(
        &library,
        "class X { void f(boolean c, Texts a, Numbers b) { Object[] o = (c ? a : b).to(); boolean d = (c ? a : b).all(a); } }",
    );
    let message = "a type whose methods `to` depend on a type argument whose effect is not known is unsupported";
    let program = "class X { void f(boolean c, Raw a, Texts b) { (c ? a : b).¦to(); } }";
    refuse(&library, &[(UnsupportedSemantic, message, &[program])]);
}
