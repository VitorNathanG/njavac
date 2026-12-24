use super::class_path::{Root, compile};
use super::inheritance::{accept, bridges, method, refuse};
use super::library_rules::references_of;
use crate::diagnostic::DiagnosticCode::{
    ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::{ABSTRACT, ClassSpec, FINAL, INTERFACE, PUBLIC, STATIC};

/// Interfaces with methods that the source cannot declare, in the package `l`.
fn class_files() -> (Root, Library) {
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let root = Root::with(&[
        interface("l/Default").method(PUBLIC, "m", "()V"),
        interface("l/Other").method(PUBLIC, "m", "()V"),
        interface("l/Static").method(PUBLIC | STATIC, "m", "()V"),
        interface("l/Sink")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC | ABSTRACT, "put", "(Ljava/lang/Object;)V")
            .signed("(TT;)V"),
        interface("l/Strings")
            .implements(&["l/Sink"])
            .signed("Ljava/lang/Object;Ll/Sink<Ljava/lang/String;>;"),
        interface("l/Integers")
            .implements(&["l/Sink"])
            .signed("Ljava/lang/Object;Ll/Sink<Ljava/lang/Integer;>;"),
        interface("l/Sealed").permits(&["l/Some"]),
        interface("l/Mine").permits(&["I"]),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

#[test]
fn an_interface_has_its_flags_and_members() {
    let (_root, library) = class_files();
    let classes = accept(
        &library,
        "public abstract interface I extends J, Runnable { ; int A = 1, B[] = {A}; public static final String S = \"s\"; void m(); public abstract int n(long a, Object b); ; } interface J { char C = 'c'; }",
    );
    let class = &classes[0];
    // Without ACC_SUPER.
    assert_eq!(class.access_flags, PUBLIC | INTERFACE | ABSTRACT);
    assert_eq!(class.super_class, "java/lang/Object");
    assert_eq!(class.interfaces, ["J", "java/lang/Runnable"]);
    assert_eq!(class.fields.len(), 3);
    for field in &class.fields {
        assert_eq!(field.access_flags, PUBLIC | STATIC | FINAL);
    }
    let names: Vec<_> = class.methods.iter().map(|it| &*it.name).collect();
    assert_eq!(names, ["m", "n", "<clinit>"]);
    for (name, descriptor) in [("m", "()V"), ("n", "(JLjava/lang/Object;)I")] {
        let method = method(class, name, descriptor);
        assert_eq!(method.access_flags, PUBLIC | ABSTRACT, "{name}");
        assert!(method.code.is_empty(), "{name}");
    }
    // Constants need no initializer.
    assert!(classes[1].fields[0].constant_value.is_some());
    assert_eq!(classes[1].access_flags, INTERFACE | ABSTRACT);
    assert!(classes[1].methods.is_empty());
}

#[test]
fn the_syntax_of_interfaces_is_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                ParseError,
                "modifier `final` not allowed on interface",
                &[
                    "¦final interface I {}",
                    "public ¦final interface I {}",
                    "¦final public interface I {}",
                ],
            ),
            (
                ParseError,
                "repeated class modifier",
                &[
                    "public ¦public interface I {}",
                    "abstract ¦abstract interface I {}",
                ],
            ),
            (
                ParseError,
                "expected Class, found Static",
                &["¦static interface I {}"],
            ),
            (
                ParseError,
                "expected LBrace, found Ident(\"implements\")",
                &["interface I ¦implements Runnable {}"],
            ),
            (
                ParseError,
                "expected LBrace, found Ident(\"permits\")",
                &["interface I ¦permits J {}"],
            ),
            (
                ParseError,
                "a field of an interface needs an initializer",
                &["interface I { int ¦A; }", "interface I { int A = 1, ¦B; }"],
            ),
            (
                ParseError,
                "modifier `private` not allowed on interface field",
                &["interface I { ¦private int A = 1; }"],
            ),
            (
                ParseError,
                "modifier `protected` not allowed on interface field",
                &["interface I { static ¦protected int A = 1; }"],
            ),
            (
                ParseError,
                "modifier `volatile` not allowed on interface field",
                &["interface I { ¦volatile int A = 1; }"],
            ),
            (
                ParseError,
                "modifier `transient` not allowed on interface field",
                &["interface I { ¦transient int A = 1; }"],
            ),
            (
                ParseError,
                "repeated modifier `static`",
                &["interface I { static ¦static int A = 1; }"],
            ),
            (
                ParseError,
                "modifier `protected` not allowed on interface method",
                &["interface I { ¦protected void m(); }"],
            ),
            (
                ParseError,
                "modifier `final` not allowed on interface method",
                &["interface I { public ¦final void m(); }"],
            ),
            (
                ParseError,
                "modifier `native` not allowed on interface method",
                &["interface I { ¦native void m(); }"],
            ),
            (
                ParseError,
                "modifier `synchronized` not allowed on interface method",
                &["interface I { ¦synchronized void m(); }"],
            ),
            (
                ParseError,
                "repeated modifier `abstract`",
                &["interface I { abstract ¦abstract void m(); }"],
            ),
            (
                ParseError,
                "expected Semicolon, found LBrace",
                &[
                    "interface I { void m() ¦{} }",
                    "interface I { abstract void m() ¦{} }",
                ],
            ),
            (
                ParseError,
                "an interface cannot have initializer blocks",
                &["interface I { ¦{} }", "interface I { static ¦{} }"],
            ),
            (
                ParseError,
                "expected identifier, found LParen",
                &["interface I { I¦(); }", "interface I { public I¦() {} }"],
            ),
            (
                UnsupportedSyntax,
                "default methods are unsupported",
                &["interface I { public ¦default void m() {} }"],
            ),
            (
                UnsupportedSyntax,
                "`static` interface methods are unsupported",
                &["interface I { public ¦static void m() {} }"],
            ),
            (
                UnsupportedSyntax,
                "`private` interface methods are unsupported",
                &["interface I { ¦private void m() {} }"],
            ),
            (
                UnsupportedSyntax,
                "`strictfp` interface methods are unsupported",
                &["interface I { ¦strictfp void m(); }"],
            ),
            (
                UnsupportedSyntax,
                "type parameters are unsupported",
                &["interface I¦<T> {}", "class X¦<T> {}"],
            ),
            (
                UnsupportedSyntax,
                "`sealed`, `non-sealed`, and `strictfp` types are unsupported",
                &[
                    "¦sealed interface I permits J {}",
                    "public ¦non-sealed interface I {}",
                    "¦strictfp interface I {}",
                    "¦strictfp class X {}",
                ],
            ),
            (
                UnsupportedSyntax,
                "parameterized type is unsupported",
                &["interface I extends ¦Comparable<String> {}"],
            ),
            (
                UnsupportedSyntax,
                "throws clause is unsupported",
                &["interface I { void m() ¦throws Exception; }"],
            ),
            (
                UnsupportedSyntax,
                "nested class declaration is unsupported",
                &["interface I { ¦class C {} }"],
            ),
        ],
    );
}

#[test]
fn the_clauses_name_the_right_kind_of_type() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`Y` is a class, but an interface is expected",
                &["interface I extends ¦Y {} class Y {}"],
            ),
            (
                SemanticError,
                "`Object` is a class, but an interface is expected",
                &["interface I extends ¦Object {}"],
            ),
            (
                SemanticError,
                "interface `J` is public, should be declared in a file named `J.java`",
                &["interface I {} public interface ¦J {}"],
            ),
            (
                SemanticError,
                "`J` is an interface",
                &["class X extends ¦J {} interface J {}"],
            ),
            (
                SemanticError,
                "`J` is named twice",
                &[
                    "interface I extends J, ¦J {} interface J {}",
                    "package p; class X implements J, ¦p.J {} interface J {}",
                ],
            ),
            (
                SemanticError,
                "class `p.J` is not public in its package",
                &[
                    "package q; interface I extends p.¦J {} | package p; interface J {}",
                    "package q; class X implements p.¦J {} | package p; interface J {}",
                ],
            ),
            (
                SemanticError,
                "`Sealed` is sealed and does not permit this type",
                &["interface I extends ¦l.Sealed {}"],
            ),
            (
                UnsupportedSemantic,
                "extending the sealed interface `Mine` is unsupported",
                &["interface I extends ¦l.Mine {}"],
            ),
            (
                UnsupportedSemantic,
                "extending the generic interface `Sink` is unsupported",
                &["interface I extends ¦l.Sink {}"],
            ),
            (
                SemanticError,
                "interface `I` depends on itself through its supertypes",
                &[
                    "interface I extends ¦I {}",
                    "interface I extends ¦J {} | interface J extends I {}",
                    "interface I extends ¦Runnable, J {} | interface J extends K {} | interface K extends I {}",
                ],
            ),
            (
                SemanticError,
                "interface `I` inherits `l.Sink` with different type arguments",
                &["interface ¦I extends l.Strings, l.Integers {}"],
            ),
            (
                SemanticError,
                "`I` is abstract and cannot be instantiated",
                &["interface I { Object A = new ¦I(); }"],
            ),
        ],
    );
}

#[test]
fn the_order_of_the_files_does_not_change_the_supertypes() {
    let (_root, library) = class_files();
    let files = [
        "package p; public interface I extends J, K {}",
        "package p; public interface J extends q.Q, K {}",
        "package p; public interface K {}",
        "package q; import p.*; public interface Q extends K {}",
        "package q; import p.*; public class X extends Y implements I {}",
        "package q; import p.*; class Y implements J, Q {}",
        "package q; import p.*; class Z implements Q, J {}",
    ];
    for first in 0..files.len() {
        let mut files = files;
        files.rotate_left(first);
        for reversed in [false, true] {
            if reversed {
                files.reverse();
            }
            let classes = accept(&library, &files.join(" | "));
            let interfaces = |name: &str| {
                let class = classes.iter().find(|it| it.this_class == name).unwrap();
                class.interfaces.join(" ")
            };
            assert_eq!(interfaces("p/I"), "p/J p/K");
            assert_eq!(interfaces("p/J"), "q/Q p/K");
            assert_eq!(interfaces("q/Q"), "p/K");
            assert_eq!(interfaces("q/X"), "p/I");
            assert_eq!(interfaces("q/Y"), "p/J q/Q");
            assert_eq!(interfaces("q/Z"), "q/Q p/J");
        }
    }
}

#[test]
fn methods_of_an_interface_are_checked_against_the_inherited_ones() {
    let (_root, library) = class_files();
    for program in [
        "interface I extends J { String m(); } interface J { Object m(); }",
        "interface I extends J, K {} interface J { Object m(); } interface K { String m(); }",
        "interface I extends l.Default, l.Other { void m(); }",
        "interface I extends l.Static { int m(); }",
        "interface I { String toString(); boolean equals(Object o); int hashCode(); }",
        // Those of `Object` are no members of an interface.
        "interface J extends I {} interface I { int clone(); int finalize(); }",
        "import static p.U.*; interface I { Object A = clone(1); } | package p; public class U { public static Object clone(int a) { return null; } }",
        "class X implements I { public Object clone() { return null; } } interface I { Object clone(); }",
        // A method that overrides both, although only the second has its signature.
        "interface I extends l.Strings, T { void put(String s); } interface T { void put(String s); }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "method `m` has another result than the method of `J`",
                &[
                    "interface I extends J { Object ¦m(); } interface J { String m(); }",
                    "class X implements J { public Object ¦m() { return null; } } interface J { String m(); }",
                ],
            ),
            (
                SemanticError,
                "method `m` has weaker access than the method of `J`",
                &["class X implements J { void ¦m() {} } interface J { void m(); }"],
            ),
            (
                SemanticError,
                "method `m` is static and cannot hide the instance method of `J`",
                &["class X implements J { public static void ¦m() {} } interface J { void m(); }"],
            ),
            (
                SemanticError,
                "the methods `m` of `K` and `J` have incompatible results",
                &[
                    "interface ¦I extends J, K {} interface J { int m(); } interface K { String m(); }",
                    "abstract class ¦X implements J, K {} interface J { int m(); } interface K { String m(); }",
                ],
            ),
            (
                SemanticError,
                "interface `I` inherits a default method `m` and another one from `l.Other` and `l.Default`",
                &["interface ¦I extends l.Default, l.Other {}"],
            ),
            (
                SemanticError,
                "interface `I` inherits a default method `m` and another one from `J` and `l.Default`",
                &["interface ¦I extends l.Default, J {} interface J { void m(); }"],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `l.Sink` that it does not override",
                &["interface I extends l.Strings { void ¦put(Object o); }"],
            ),
            (
                SemanticError,
                "`put` of `J` has the erased parameters of a method of `l.Sink` that it does not override",
                &["interface ¦I extends l.Strings, J {} interface J { void put(Object o); }"],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `m` of `J`",
                &[
                    "class ¦X implements J {} interface J { void m(); }",
                    "class ¦X implements I {} interface I extends J {} interface J { void m(); }",
                    "class ¦X extends Y implements J {} class Y { private void m() {} } interface J { void m(); }",
                ],
            ),
            (
                SemanticError,
                "the inherited method `m` of `Y` has weaker access than the method of `J`",
                &[
                    "abstract class ¦X extends Y implements J {} class Y { void m() {} } interface J { void m(); }",
                ],
            ),
            (
                SemanticError,
                "cannot override final method `notify` in java.lang.Object",
                &["interface I { void ¦notify(); }"],
            ),
            (
                SemanticError,
                "return type is not compatible with `java.lang.Object.toString()`",
                &["interface I { Object ¦toString(); }"],
            ),
            (
                SemanticError,
                "method `finalize` of `java.lang.Object` has weaker access than the method of `J`",
                &["abstract class ¦X implements J {} interface J { void finalize(); }"],
            ),
            (
                SemanticError,
                "duplicate method signature `m`",
                &["interface I { void m(int a); int ¦m(int b); }"],
            ),
            (
                SemanticError,
                "duplicate field `A`",
                &["interface I { int A = 1; long ¦A = 2; }"],
            ),
        ],
    );
}

#[test]
fn an_interface_has_bridges_for_the_methods_that_it_declares() {
    let (_root, library) = class_files();
    let whole = "interface I { Object m(); } interface J extends I { CharSequence m(); }";
    for (program, expected) in [
        (
            format!("interface K extends J {{ String m(); }} {whole}"),
            &[
                "1 m()Ljava/lang/CharSequence; -> interface K.m()Ljava/lang/String;",
                "1 m()Ljava/lang/Object; -> interface K.m()Ljava/lang/String;",
            ][..],
        ),
        // It only inherits the methods.
        (
            format!("interface K extends J, L {{}} interface L {{ String m(); }} {whole}"),
            &[],
        ),
        (
            "interface K extends l.Strings { void put(String s); }".to_owned(),
            &["1 put(Ljava/lang/Object;)V -> interface K.put(Ljava/lang/String;)V"],
        ),
        // A class has its own ones, also if an interface has them.
        (
            format!("class X implements J {{ public String m() {{ return null; }} }} {whole}"),
            &[
                "1 m()Ljava/lang/CharSequence; -> virtual X.m()Ljava/lang/String;",
                "1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/String;",
            ],
        ),
        (
            format!(
                "class X extends Y implements J {{}} class Y {{ public String m() {{ return null; }} }} {whole}"
            ),
            &[
                "1 m()Ljava/lang/CharSequence; -> special Y.m()Ljava/lang/String;",
                "1 m()Ljava/lang/Object; -> special Y.m()Ljava/lang/String;",
            ],
        ),
        (
            format!(
                "class X extends Y implements J {{}} class Y implements J {{ public String m() {{ return null; }} }} {whole}"
            ),
            &[],
        ),
    ] {
        let class = &accept(&library, &program)[0];
        assert_eq!(bridges(class), expected, "{program}");
    }
}

#[test]
fn members_of_interfaces_are_used() {
    let (_root, library) = class_files();
    let family = "interface I { int A = 1; Object O = \"o\"; Object m(); } interface J extends I { String m(); } abstract class X implements J {} interface P extends I, L {} interface Q extends L, I {} interface L { String m(); }";
    for (body, expected) in [
        (
            "void f(I i, J j, X x) { i.m(); j.m(); x.m(); }",
            &[
                "interface I.m:()Ljava/lang/Object;",
                "interface J.m:()Ljava/lang/String;",
                "virtual X.m:()Ljava/lang/String;",
            ][..],
        ),
        (
            "void f(J j, X x) { j.hashCode(); j.toString(); x.hashCode(); }",
            &[
                "interface J.hashCode:()I",
                "interface J.toString:()Ljava/lang/String;",
                "virtual java/lang/Object.hashCode:()I",
            ],
        ),
        (
            "void f(P p, Q q) { p.m(); q.m(); }",
            &[
                "interface P.m:()Ljava/lang/String;",
                "interface Q.m:()Ljava/lang/String;",
            ],
        ),
        (
            "int f(Object a) { a = J.O; a = X.O; return I.A + J.A + X.A; }",
            &[
                "getstatic J.O:Ljava/lang/Object;",
                "getstatic X.O:Ljava/lang/Object;",
            ],
        ),
    ] {
        let program = format!("class C {{ {body} }} {family}");
        let class = &accept(&library, &program)[0];
        assert_eq!(references_of(class), expected, "{program}");
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "reference to `A` is ambiguous",
                &[
                    "interface I extends J, K { int B = ¦A; } interface J { int A = 1; } interface K { int A = 1; }",
                    "class X extends Y implements J { int f() { return X.¦A; } } class Y { int A; } interface J { int A = 1; }",
                    "class X implements J, I { int B = ¦A; } interface J extends I { int A = 1; } interface I { int A = 1; }",
                ],
            ),
            (
                SemanticError,
                "cannot assign a value to final variable `A`",
                &["class X implements J { void f() { ¦A = 2; } } interface J { int A = 1; }"],
            ),
            (
                SemanticError,
                "method `clone` has protected access in `java.lang.Object`",
                &[
                    "interface I { I A = null; Object B = A.¦clone(); }",
                    "class X implements I { Object f(I i) { return i.¦clone(); } } interface I {}",
                ],
            ),
            (
                SemanticError,
                "`this` cannot be referenced from a static context",
                &["interface I { Object ¦A = this; }"],
            ),
            (
                SemanticError,
                "cannot find method `toString` with 1 argument(s)",
                &[
                    "import static p.U.*; interface I { Object A = ¦toString(1); } | package p; public class U { public static Object toString(int a) { return null; } }",
                ],
            ),
            (
                SemanticError,
                "non-static method `m` cannot be referenced from a static context",
                &[
                    "interface I { int A = ¦m(); int m(); }",
                    "class X { void f() { I.¦m(); } } interface I { void m(); }",
                ],
            ),
            (
                SemanticError,
                "illegal forward reference to static field `B`",
                &["interface I { int A = ¦B; int B = 1; }"],
            ),
            (
                SemanticError,
                "abstract method `m` cannot be called through `super`",
                &[
                    "class X extends Y { public void m() { super.¦m(); } } abstract class Y implements I {} interface I { void m(); }",
                ],
            ),
        ],
    );
}

#[test]
fn values_convert_between_classes_and_interfaces() {
    let (_root, library) = class_files();
    let family = "interface I {} interface J extends I {} class A implements J {} final class B {} class O {}";
    for (body, is_valid) in [
        ("I f(A a) { return a; }", true),
        ("I[] f(A[] a) { return a; }", true),
        ("Object f(I i) { return i; }", true),
        ("I f(J j) { return j; }", true),
        ("J f(I i) { return (J) i; }", true),
        ("Runnable f(I i) { return (Runnable) i; }", true),
        ("I f(O o) { return (I) o; }", true),
        ("boolean f(O o) { return o instanceof I; }", true),
        ("boolean f(A a, I i) { return a == i; }", true),
        ("I f(boolean c, A a, I i) { return c ? a : i; }", true),
        ("void g(I i) {} void g(J j) {} void f(A a) { g(a); }", true),
        ("J f(I i) { return i; }", false),
        ("A f(I i) { return i; }", false),
        ("I f(O o) { return o; }", false),
        ("I f(B b) { return (I) b; }", false),
        ("B f(I i) { return (B) i; }", false),
        ("I f(String s) { return (I) s; }", false),
        ("I f(int[] a) { return (I) a; }", false),
        ("boolean f(B b, I i) { return b == i; }", false),
        // No class that boxes a primitive value implements a source interface.
        ("I f() { return 1; }", false),
        ("I f() { return (I) 1; }", false),
        ("int f(I i) { return i; }", false),
        ("int f(I i) { return (int) i; }", false),
        ("boolean f(I i) { return i == 1; }", false),
    ] {
        let program = format!("class X {{ {body} }} {family}");
        let code = compile(&library, &[&program]).map_err(|error| match error {
            crate::diagnostic::CompileError::Source(error) => error.diagnostic.code,
            other => panic!("{body}: {other:?}"),
        });
        let expected = if is_valid { Ok(()) } else { Err(SemanticError) };
        assert_eq!(code.map(drop), expected, "{body}");
    }
    refuse(
        &library,
        &[(
            UnsupportedSemantic,
            "a conditional expression over unrelated types is unsupported",
            &[
                "class X { I f(boolean c, A a, B b) { ¦return c ? a : b; } } interface I {} class A implements I {} class B implements I {}",
                "class X { Object f(boolean c, I i, O o) { ¦return c ? i : o; } } interface I {} class O {}",
                "class X { Object f(boolean c, I i, int[] a) { ¦return c ? i : a; } } interface I {}",
            ],
        )],
    );
}

#[test]
fn methods_that_the_jvm_would_not_find_are_refused() {
    let (_root, library) = class_files();
    let of_interface = "interface I { void m(); }";
    let call = "a call of method `m` of an interface beside one of a superclass that is not inherited or accessible is unsupported";
    let programs = [
        format!("abstract class X extends Y implements I {{ void f() {{ ¦m(); }} }} class Y {{ private void m() {{}} }} {of_interface}"),
        "package q; public abstract class X extends p.Y implements p.I {} | package p; public class Y { void m() {} static void f(q.X x) { x.¦m(); } } | package p; public interface I { void m(); }".to_owned(),
    ];
    let programs = programs.each_ref().map(String::as_str);
    refuse(
        &library,
        &[
            (UnsupportedSemantic, call, &programs),
            (
                UnsupportedSemantic,
                "a bridge for the inherited method `m` that overrides one with package access is unsupported",
                &[
                    "package p; public class ¦X extends q.Y implements I {} | package p; interface I { Object m(); } | package q; public class Y extends p.Z { public String m() { return null; } } | package p; public class Z { Object m() { return null; } }",
                ],
            ),
        ],
    );
    accept(
        &library,
        &format!(
            "abstract class X extends Y implements I {{}} class Y {{ private void m() {{}} }} class C {{ void f(I i, X x) {{ i.m(); i = x; }} }} {of_interface}"
        ),
    );
}
