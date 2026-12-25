//! The least upper bounds of conditional expressions and `catch` clauses, and the intersection
//! types among them (JLS 25 §4.9, §4.10.4).

use super::inheritance::{accept, refuse};
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PUBLIC, library_of, standard_classes,
};

const FAMILY: &str = "interface I { void i(); static void s() {} } interface J { boolean equals(K o); } \
     interface K extends J {} class S { int n; int m(Object o) { return 1; } int m(S s) { return 2; } \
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
    let message = "a generic or inaccessible type in a call of method `put` is unsupported";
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
        "void f(boolean c, A a, B b, G g, H h) { (c ? a : b).m(a); (c ? g : h).m(\"x\"); (c ? g : h).equals(g); (c ? a : b).hashCode(); (c ? g : h).own(1); }"
    ).replace("private int own(String s) { return 1; } ", "");
    assert_eq!(
        references_of(&accept(&library, &program)[0]),
        [
            "virtual S.m:(LS;)I",
            "virtual S.m:(Ljava/lang/Object;)I",
            "virtual S.equals:(LS;)Z",
            "virtual java/lang/Object.hashCode:()I",
            "static java/lang/Integer.valueOf:(I)Ljava/lang/Integer;",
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
    for (name, bound, member) in [
        (
            "i",
            "S & I & K",
            "void f(boolean c, A a, B b) { (c ? a : b).¦i(); }",
        ),
        (
            "s",
            "S & I & K",
            "void f(boolean c, A a, B b) { (c ? a : b).¦s(); }",
        ),
        // A superinterface of one of the parts declares it.
        (
            "equals",
            "S & I & K",
            "void f(boolean c, A a, B b) { (c ? a : b).¦equals(a); }",
        ),
        // A private method is no member of the type.
        (
            "own",
            "S & Runnable",
            "void f(boolean c, G a, H b) { (c ? a : b).¦own(1); }",
        ),
        (
            "compareTo",
            "java.io.Serializable & Comparable",
            "void f(boolean c) { (c ? 1 : \"a\").¦compareTo(null); }",
        ),
        (
            "n",
            "S & I & K",
            "int f(boolean c, A a, B b) { return (c ? a : b).¦n; }",
        ),
        (
            "n",
            "S & I & K",
            "void f(boolean c, A a, B b) { (c ? a : b).¦n = 1; }",
        ),
        (
            "In",
            "S & I & K",
            "void f(boolean c, A a, B b) { (c ? a : b).new ¦In(); }",
        ),
    ] {
        let message = format!("using `{name}` of a value of type `{bound}` is unsupported");
        refuse(
            &library,
            &[(UnsupportedSemantic, &message, &[&with_family(member)])],
        );
    }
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
        "Exception e = x; I i = x; Object o = x; x.hashCode();",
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
            (
                UnsupportedSemantic,
                &format!("using `i` of a value of type `{bound}` is unsupported"),
                &[&program("x.¦i();")],
            ),
            (
                UnsupportedSemantic,
                &format!("using `close` of a value of type `{bound}` is unsupported"),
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
