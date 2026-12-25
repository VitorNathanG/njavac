use super::inheritance::{accept, bridges, method, refuse};
use super::library_rules::references_of;
use super::source_interfaces::class_files;
use crate::diagnostic::DiagnosticCode::{
    CodegenError, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::test_library::{PRIVATE, PUBLIC, STATIC};

#[test]
fn methods_with_a_body_have_their_flags_and_code() {
    let (_root, library) = class_files();
    let class = &accept(
        &library,
        "interface I { default int a() { return 1; } public default int b() { return 1; } static int c() { return 1; } public static int d() { return 1; } private int e() { return 1; } private static int f() { return 1; } static private int g() { return 1; } }",
    )[0];
    let expected = [
        ("a", PUBLIC),
        ("b", PUBLIC),
        ("c", PUBLIC | STATIC),
        ("d", PUBLIC | STATIC),
        ("e", PRIVATE),
        ("f", PRIVATE | STATIC),
        ("g", PRIVATE | STATIC),
    ];
    assert_eq!(class.methods.len(), expected.len());
    for (name, flags) in expected {
        let method = method(class, name, "()I");
        assert_eq!(method.access_flags, flags, "{name}");
        assert!(!method.code.is_empty(), "{name}");
    }
}

#[test]
fn modifiers_and_bodies_must_fit() {
    let (_root, library) = class_files();
    let combination =
        |a: &str, b: &str| format!("illegal combination of modifiers: `{a}` and `{b}`");
    let default_static = combination("default", "static");
    let default_private = combination("default", "private");
    let abstract_default = combination("abstract", "default");
    let abstract_static = combination("abstract", "static");
    let abstract_private = combination("abstract", "private");
    refuse(
        &library,
        &[
            (
                ParseError,
                &default_static,
                &[
                    "interface I { default ¦static void m() {} }",
                    "interface I { static ¦default void m() {} }",
                ],
            ),
            (
                ParseError,
                &default_private,
                &["interface I { private ¦default void m() {} }"],
            ),
            (
                ParseError,
                &abstract_default,
                &["interface I { abstract ¦default void m() {} }"],
            ),
            (
                ParseError,
                &abstract_static,
                &["interface I { abstract ¦static void m(); }"],
            ),
            (
                ParseError,
                &abstract_private,
                &["interface I { abstract ¦private void m(); }"],
            ),
            (
                ParseError,
                "conflicting access modifier `private`",
                &["interface I { public ¦private void m() {} }"],
            ),
            (
                ParseError,
                "modifier `strictfp` not allowed on a method without a body",
                &[
                    "interface I { ¦strictfp void m(); }",
                    "interface I { abstract ¦strictfp void m(); }",
                ],
            ),
            (
                ParseError,
                "expected `{`, found `;`",
                &[
                    "interface I { default void m()¦; }",
                    "interface I { static void m()¦; }",
                    "interface I { private void m()¦; }",
                ],
            ),
            (
                ParseError,
                "modifier `default` not allowed on method",
                &["abstract class X { public ¦default void m() {} }"],
            ),
            (
                ParseError,
                "modifier `default` not allowed on field",
                &["class X { ¦default int a; }"],
            ),
            (
                ParseError,
                "modifier `default` not allowed on constructor",
                &["class X { ¦default X() {} }"],
            ),
            (
                ParseError,
                "modifier `default` not allowed on interface field",
                &["interface I { ¦default int A = 1; }"],
            ),
            (
                UnsupportedSemantic,
                "strictfp methods are unsupported",
                &["interface I { ¦default strictfp void m() {} }"],
            ),
        ],
    );
}

#[test]
fn methods_with_a_body_are_checked_against_others() {
    let (_root, library) = class_files();
    for program in [
        "interface I { static Object clone() { return null; } private void finalize() {} }",
        // The method of `Object` is `private`.
        "interface I { default void wait0(long a) {} }",
        "interface I { static void m() {} private void n() {} void o(); } interface J extends I { default int m() { return 1; } int n(); private void o(int a) {} }",
        "interface I { default void m() {} } interface J extends I { void m(); } abstract class X implements J {}",
        "interface I { private void m() {} static void n() {} } class X implements I { private int m() { return 1; } int n() { return 1; } }",
        "interface I extends l.Strings { private void put(Integer i) {} static void put(Number n) {} default void put(String s) {} }",
        // The class inherits only the abstract method, not the one that this overrides.
        "abstract class X extends Y implements I {} abstract class Y extends Z { public abstract String m(); } class Z { protected Object m() { return null; } } interface I { default Object m() { return null; } }",
        "abstract class X extends Y implements I {} abstract class Y extends Z { public abstract String m(); } class Z { protected Object m() { return null; } } interface I { Object m(); }",
        "interface I { default void m() {} } interface J extends I {} interface K extends I { default void m() {} } class X implements J, K {}",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "duplicate method signature `m`",
                &[
                    "interface I { default void m() {} static int ¦m() { return 1; } }",
                    "interface I { private void m() {} void ¦m(); }",
                ],
            ),
            (
                SemanticError,
                "default method `toString` cannot override the method of java.lang.Object",
                &["interface I { default String ¦toString() { return null; } }"],
            ),
            (
                SemanticError,
                "default method `clone` cannot override the method of java.lang.Object",
                &["interface I { default int ¦clone() { return 1; } }"],
            ),
            (
                SemanticError,
                "default method `finalize` cannot override the method of java.lang.Object",
                &["interface I { default void ¦finalize() {} }"],
            ),
            (
                SemanticError,
                "default method `wait` cannot override the method of java.lang.Object",
                &["interface I { default void ¦wait(long a) {} }"],
            ),
            (
                SemanticError,
                "method `hashCode` has weaker access than the method of `java.lang.Object`",
                &["interface I { private int ¦hashCode() { return 1; } }"],
            ),
            (
                SemanticError,
                "method `hashCode` is static and cannot hide the instance method of `java.lang.Object`",
                &["interface I { static int ¦hashCode() { return 1; } }"],
            ),
            (
                SemanticError,
                "method `m` is static and cannot hide the instance method of `I`",
                &[
                    "interface J extends I { static void ¦m() {} } interface I { void m(); }",
                    "interface J extends I { private static void ¦m() {} } interface I { default void m() {} }",
                ],
            ),
            (
                SemanticError,
                "method `m` has weaker access than the method of `I`",
                &[
                    "interface J extends I { private void ¦m() {} } interface I { default void m() {} }",
                ],
            ),
            (
                SemanticError,
                "method `m` has another result than the method of `I`",
                &[
                    "interface J extends I { default long ¦m() { return 1; } } interface I { int m(); }",
                ],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `l.Sink` that it does not override",
                &[
                    "interface I extends l.Strings { default void put(String s) {} private void ¦put(Object o) {} }",
                    "interface I extends l.Strings { static void ¦put(Object o) {} }",
                ],
            ),
            (
                SemanticError,
                "class `X` inherits a default method `m` and another one from `J` and `I`",
                &[
                    "class ¦X implements I, J {} interface I { default void m() {} } interface J { void m(); }",
                ],
            ),
            (
                SemanticError,
                "interface `K` inherits a default method `m` and another one from `J` and `I`",
                &[
                    "interface ¦K extends I, J {} interface I { default void m() {} } interface J { default void m() {} }",
                ],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `m` of `J`",
                &[
                    "class ¦X implements J, I {} interface J extends I { void m(); } interface I { default void m() {} }",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting the default method `m` of `p.I` beside one with package access of a superclass is unsupported",
                &[
                    "package p; class ¦X extends q.Y implements I {} | package p; interface I { default void m() {} } | package q; public class Y { void m() {} }",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting the default method `m` of `p.J` beside one with package access of a superclass is unsupported",
                &[
                    "package p; class ¦X extends Z {} abstract class Z extends q.Y implements J {} interface I { Object m(); } interface J extends I { default String m() { return null; } } | package q; public class Y { Object m() { return null; } }",
                ],
            ),
        ],
    );
}

#[test]
fn a_default_method_has_the_bridges_of_its_interface() {
    let (_root, library) = class_files();
    let family = "interface I { Object m(); } interface J extends I { default CharSequence m() { return null; } }";
    for (program, expected) in [
        (
            format!("interface K extends J {{ default String m() {{ return null; }} }} {family}"),
            &[
                "1 m()Ljava/lang/CharSequence; -> interface K.m()Ljava/lang/String;",
                "1 m()Ljava/lang/Object; -> interface K.m()Ljava/lang/String;",
            ][..],
        ),
        (format!("class X implements J {{}} {family}"), &[]),
        (
            format!(
                "class X implements J {{ public CharSequence m() {{ return null; }} }} {family}"
            ),
            &["1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/CharSequence;"],
        ),
    ] {
        let class = &accept(&library, &program)[0];
        assert_eq!(bridges(class), expected, "{program}");
    }
}

#[test]
fn calls_name_the_interface() {
    let (_root, library) = class_files();
    for (program, expected) in [
        (
            "interface I { default void f(I o) { a(); this.b(); o.b(); c(); I.d(); toString(); } void a(); private void b() {} static void c() {} private static void d() {} }",
            &[
                "interface I.a:()V",
                "interface I.b:()V",
                "interface I.b:()V",
                "static interface I.c:()V",
                "static interface I.d:()V",
                "interface I.toString:()Ljava/lang/String;",
            ][..],
        ),
        (
            "class X implements J { void f() { J.super.m(); m(); I.s(); } } interface J extends I {} interface I { default void m() {} static void s() {} }",
            &[
                "special interface J.m:()V",
                "virtual X.m:()V",
                "static interface I.s:()V",
            ],
        ),
        (
            "interface K extends J { default void f() { J.super.m(); m(); } } interface J extends I {} interface I { default void m() {} }",
            &["special interface J.m:()V", "interface K.m:()V"],
        ),
        (
            "package q; public interface K extends p.J { int p = 1; default void f() { m(); this.m(); p.J.super.m(); } } | package p; public interface J extends I {} | package p; interface I { default void m() {} }",
            &[
                "interface q/K.m:()V",
                "interface q/K.m:()V",
                "special interface p/J.m:()V",
            ],
        ),
        (
            "abstract class X implements CharSequence { void f() { CharSequence.super.isEmpty(); java.lang.CharSequence.super.isEmpty(); } }",
            &[
                "special interface java/lang/CharSequence.isEmpty:()Z",
                "special interface java/lang/CharSequence.isEmpty:()Z",
            ],
        ),
    ] {
        let class = &accept(&library, program)[0];
        assert_eq!(references_of(class), expected, "{program}");
    }
}

#[test]
fn bodies_in_interfaces_are_checked() {
    let (_root, library) = class_files();
    for program in [
        // Neither the subinterface nor the class has the method of `I`.
        "import static p.U.m; class X implements I { int f() { return m(); } } interface I { static void m() {} } | package p; public class U { public static int m() { return 1; } }",
        "package q; public class X extends Y implements J { public void m() { J.super.m(); } } interface J extends I {} interface I { default void m() {} } abstract class Y extends p.Z implements I {} | package p; public class Z { void m() {} }",
        "class X extends Y implements I { int f() { return X.m(); } } class Y { static int m() { return 1; } } interface I { static void m() {} }",
        "interface I { private void m() {} default void f(J j) { ((I) j).m(); } } interface J extends I {}",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find method `m` with 0 argument(s)",
                &[
                    "class X implements I { void f() { ¦m(); } } interface I { static void m() {} }",
                    "class X implements I { void f() { X.¦m(); } } interface I { static void m() {} }",
                    "interface J extends I { default void f() { ¦m(); } } interface I { static void m() {} }",
                    "interface J extends I { default void f() { J.¦m(); } } interface I { static void m() {} }",
                    "class X implements I { void f() { ¦m(); } } interface I { private void m() {} }",
                    "interface I { private void m() {} default void f(J j) { j.¦m(); } } interface J extends I {}",
                ],
            ),
            (
                SemanticError,
                "method `m` has private access in `I`",
                &[
                    "class X { void f(I i) { i.¦m(); } } interface I { private void m() {} }",
                    "class X { void f() { I.¦m(); } } interface I { private static void m() {} }",
                    "class X implements I { void f() { I.super.¦m(); } } interface I { private void m() {} }",
                ],
            ),
            (
                SemanticError,
                "static method `m` of an interface can be called only through its name",
                &[
                    "class X { void f(I i) { i.¦m(); } } interface I { static void m() {} }",
                    "interface I { static void m() {} default void f() { this.¦m(); } }",
                ],
            ),
            (
                SemanticError,
                "non-static method `m` cannot be referenced from a static context",
                &[
                    "interface I { default void m() {} static void f() { ¦m(); } }",
                    "interface I { private int m() { return 1; } int A = ¦m(); }",
                ],
            ),
            (
                SemanticError,
                "`this` cannot be referenced from a static context",
                &["interface I { static Object f() { return ¦this; } }"],
            ),
            (
                SemanticError,
                "`super` needs the name of a superinterface in an interface",
                &[
                    "interface I { default void f() { ¦super.hashCode(); } }",
                    "interface I extends J { default int f() { return ¦super.A; } } interface J { int A = 1; }",
                ],
            ),
            (
                SemanticError,
                "missing return statement",
                &["interface I { ¦default int m() {} }"],
            ),
        ],
    );
}

#[test]
fn super_names_a_direct_superinterface() {
    let (_root, library) = class_files();
    let i = "interface I { default int m() { return 1; } }";
    for program in [
        "class X implements I { int I = 1; int a = I.super.m(); { a = I.super.m(); } X() { a = I.super.m() + I; } int f(int I) { return I.super.m(); } }",
        "class X extends Y implements I { int f() { return I.super.m(); } } class Y { public int m() { return 2; } }",
        "abstract class X extends Y implements I { int f() { return I.super.m(); } } abstract class Y { public abstract int m(); }",
        // `Y` inherits both methods.
        "abstract class X extends Y implements J { int f() { return J.super.m(); } } interface J extends I {} abstract class Y extends Z implements I {} abstract class Z { public abstract int m(); }",
        "abstract class X extends Y implements J { int f() { return J.super.m(); } } interface J extends I {} abstract class Y extends W implements I {} abstract class W extends Z { public abstract int m(); } class Z { public int m() { return 2; } }",
        "class X implements J, K { int f() { return J.super.m() + K.super.m(); } } interface J extends I {} interface K extends I {}",
        "class X implements J, K { public int m() { return J.super.m(); } } interface J extends I { default int m() { return 2; } } interface K extends I {}",
    ] {
        accept(&library, &format!("{program} {i}"));
    }
    for method in ["static", "private"] {
        for parents in ["I, L", "L, I"] {
            accept(
                &library,
                &format!(
                    "class X implements J, K {{ public int m() {{ return J.super.m(); }} }} interface J extends {parents} {{}} interface K extends L {{ default int m() {{ return 2; }} }} interface L {{ {method} int m() {{ return 3; }} }} {i}"
                ),
            );
        }
    }
    let with_i = |program: &str| format!("{program} {i}");
    let not_direct = [
        with_i(
            "class X implements J { int f() { return ¦I.super.m(); } } interface J extends I {}",
        ),
        with_i("class X { int f() { return ¦I.super.m(); } }"),
        "interface I { default int m() { return ¦I.super.m(); } }".to_owned(),
    ];
    let repeated = [
        with_i(
            "class X implements J, I { int f() { return ¦I.super.m(); } } interface J extends I {}",
        ),
        with_i(
            "class X extends Y implements I { int f() { return ¦I.super.m(); } } class Y implements I {}",
        ),
    ];
    let overridden = [
        with_i("class X implements J, K { int f() { return J.super.¦m(); } } interface J extends I {} interface K extends I { default int m() { return 2; } }"),
        with_i("abstract class X implements J, K { int f() { return J.super.¦m(); } } interface J extends I {} interface K extends I { int m(); }"),
        with_i("interface X extends J, K { default int f() { return J.super.¦m(); } } interface J extends I {} interface K extends L {} interface L extends I { default int m() { return 2; } }"),
        with_i("class X extends Y implements J { int f() { return J.super.¦m(); } } interface J extends I {} class Y implements I { public int m() { return 2; } }"),
        with_i("class X implements J, K { int f() { return J.super.¦m(); } } interface J extends I, L {} interface K extends I { default int m() { return 2; } } interface L { static int m() { return 3; } }"),
        // `Y` inherits the method from a class without the interface.
        with_i("class X extends Y implements J { int f() { return J.super.¦m(); } } interface J extends I {} class Y extends Z implements I {} class Z { public int m() { return 2; } }"),
        "class X implements J, K { public String m() { J.super.¦m(); return null; } } interface J extends L {} interface K extends L { String m(); } interface L { default Object m() { return null; } }".to_owned(),
    ];
    let static_context = [
        with_i("class X implements I { static void f() { I¦.super.m(); } }"),
        with_i("class X implements I { static int a = I¦.super.m(); }"),
    ];
    let early = [with_i(
        "class X implements I { X(int a) {} X() { this(I¦.super.m()); } }",
    )];
    let field = [
        "class X implements I { int f() { return I.super.¦A; } } interface I { int A = 1; }",
        "class X implements I { void f() { I.super.¦A = 1; } } interface I { int A = 1; }",
    ];
    let not_direct = not_direct.each_ref().map(String::as_str);
    let repeated = repeated.each_ref().map(String::as_str);
    let overridden = overridden.each_ref().map(String::as_str);
    let static_context = static_context.each_ref().map(String::as_str);
    let early = early.each_ref().map(String::as_str);
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`I` is not a direct superinterface",
                &not_direct,
            ),
            (
                SemanticError,
                "`I` is also a superinterface of another direct supertype",
                &repeated,
            ),
            (
                SemanticError,
                "another direct supertype overrides method `m`",
                &overridden,
            ),
            (
                SemanticError,
                "`super` cannot be referenced from a static context",
                &static_context,
            ),
            (
                SemanticError,
                "`super` cannot be referenced before the constructor call returns",
                &early,
            ),
            (
                SemanticError,
                "a field of an interface cannot be selected through `super`",
                &field,
            ),
            (
                SemanticError,
                "abstract method `m` cannot be called through `super`",
                &[
                    "class X implements I { public void m() { I.super.¦m(); } } interface I { void m(); }",
                    "class X implements l.DefaultFirst { public void m() { l.DefaultFirst.super.¦m(); } }",
                    "class X implements l.VoidFirst { public void m() { l.VoidFirst.super.¦m(); } }",
                    "class X extends Y { public void m() { super.¦m(); } } abstract class Y extends Z implements I {} abstract class Z { public abstract void m(); } interface I { default void m() {} }",
                ],
            ),
            (
                SemanticError,
                "abstract method `toString` cannot be called through `super`",
                &["class X implements I { void f() { I.super.¦toString(); } } interface I {}"],
            ),
            (
                SemanticError,
                "`Y` is neither a superinterface nor a class around the code",
                &["class X extends Y { void f() { ¦Y.super.toString(); } } class Y {}"],
            ),
            (
                SemanticError,
                "cannot find symbol `i`",
                &["class X implements I { void f(I i) { ¦i.super.toString(); } } interface I {}"],
            ),
            (
                UnsupportedSemantic,
                "a call of the static method `m` through `super` is unsupported",
                &[
                    "class X implements I { void f() { I.super.¦m(); } } interface I { static void m() {} }",
                ],
            ),
            (
                UnsupportedSyntax,
                "qualified `super` is unsupported",
                &["class X implements I { Object f() { return I.¦super::m; } } interface I {}"],
            ),
            (
                ParseError,
                "expected `.`, found `;`",
                &["class X { Object f() { return I.super¦; } }"],
            ),
            (
                ParseError,
                "only the name of a type can precede `.this` or `.super`",
                &[
                    "class X { void f() { f().¦super.m(); } }",
                    "class X { void f() { (X).¦super.m(); } }",
                ],
            ),
        ],
    );
}

#[test]
fn this_takes_a_parameter_slot_of_an_interface_method() {
    let (_root, library) = class_files();
    let parameters = |count: usize| {
        let parameters: Vec<String> = (0..count).map(|it| format!("int a{it}")).collect();
        parameters.join(", ")
    };
    let arguments = vec!["1"; 254].join(", ");
    accept(
        &library,
        &format!(
            "interface I {{ default void a({0}) {{ b({arguments}); this.a({arguments}); }} private void b({0}) {{}} static void c({1}) {{ c({arguments}, 1); }} }}",
            parameters(254),
            parameters(255)
        ),
    );
    let too_many = ["default", "private"].map(|modifier| {
        format!(
            "interface I {{ {modifier} void ¦m({}) {{}} }}",
            parameters(255)
        )
    });
    let too_many = too_many.each_ref().map(String::as_str);
    refuse(
        &library,
        &[(
            CodegenError,
            "method requires more than 255 parameter slots",
            &too_many,
        )],
    );
}
