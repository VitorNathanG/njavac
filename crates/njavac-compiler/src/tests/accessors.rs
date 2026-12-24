//! The methods through which code uses members that only a class around it can use.

use super::DecodedFullClass;
use super::class_path::Root;
use super::inheritance::{accept, refuse};
use super::library_rules::{method_references, references_of};
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PRIVATE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, Value,
};

const BRIDGE: u16 = 0x0040;

fn class_files() -> (Root, Library) {
    let open = |name: &str| ClassSpec::new(PUBLIC, name).method(PUBLIC, "<init>", "()V");
    let interface = |name: &str| {
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name).method(STATIC, "<clinit>", "()V")
    };
    let root = Root::with(&[
        open("l/Base")
            .field(PROTECTED, "f", "I")
            .field(PROTECTED, "w", "J")
            .field(PUBLIC, "open", "I")
            .field(PROTECTED | STATIC, "s", "I")
            .field(PROTECTED | FINAL, "k", "I")
            .constant(Value::Int(4))
            .field(PROTECTED | STATIC | FINAL, "K", "I")
            .constant(Value::Int(3))
            .field(PROTECTED | FINAL, "r", "Ll/Res;")
            .field(PROTECTED, "q", "Ll/Res;")
            .method(PROTECTED, "m", "(I)J")
            .throws(&["java/io/IOException"])
            .method(PROTECTED, "m", "(JD)V")
            .method(PUBLIC, "o", "()I")
            .method(PROTECTED | STATIC, "sm", "(I)I"),
        open("l/Quiet").extends("l/Base"),
        open("l/Res")
            .implements(&["java/lang/AutoCloseable"])
            .method(PUBLIC, "close", "()V"),
        open("l/Shared")
            .implements(&["l/Default"])
            .field(PROTECTED | STATIC, "s", "I"),
        // Only a `final` field is a constant variable.
        open("l/Open")
            .field(PROTECTED, "v", "I")
            .constant(Value::Int(4)),
        open("l/Loud")
            .extends("l/Base")
            .method(STATIC, "<clinit>", "()V"),
        // The JVM ignores the other flags of an initializer.
        open("l/Hidden")
            .extends("l/Base")
            .method(STATIC | SYNTHETIC, "<clinit>", "()V"),
        interface("l/Abstract").method(PUBLIC | ABSTRACT, "a", "()V"),
        interface("l/Default").method(PUBLIC, "d", "()V"),
        interface("l/Bridge").method(PUBLIC | BRIDGE | SYNTHETIC, "b", "()Ljava/lang/Object;"),
        interface("l/Private").method(PRIVATE, "p", "()V"),
        interface("l/Static").method(PUBLIC | STATIC, "s", "()V"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

/// The accessors of a class: the flags, the name, the descriptor, and what the code refers to.
fn accessors(class: &DecodedFullClass) -> Vec<String> {
    let methods = class.methods.iter();
    let accessors = methods.filter(|it| it.access_flags & (SYNTHETIC | BRIDGE) == SYNTHETIC);
    accessors
        .map(|it| {
            let kind = match it.access_flags & !SYNTHETIC {
                PRIVATE => "private",
                STATIC => "static",
                _ => "other",
            };
            assert!(it.exceptions.is_none(), "{}", it.name);
            let used = method_references(class, it).join(" ");
            format!("{kind} {}{} {used}", it.name, it.descriptor)
        })
        .collect()
}

fn class<'c>(classes: &'c [DecodedFullClass], name: &str) -> &'c DecodedFullClass {
    let mut classes = classes.iter();
    classes.find(|it| it.this_class == name).expect(name)
}

/// Check the accessors of `X`, and what the method `f` of `X$N` refers to.
fn check(library: &Library, rows: &[(&str, &[&str], &[&str])]) {
    for (program, expected, used) in rows {
        let classes = accept(library, program);
        assert_eq!(accessors(class(&classes, "X")), *expected, "{program}");
        assert_eq!(references_of(class(&classes, "X$N")), *used, "{program}");
    }
}

#[test]
fn one_accessor_performs_one_operation_on_one_member() {
    let (_root, library) = class_files();
    check(
        &library,
        &[
            (
                "class X extends l.Base { static class N { int f(X x) { x.f = 1; x.f = x.f; return x.f; } } }",
                &[
                    "private access$0(I)V putfield X.f:I",
                    "private access$1()I getfield X.f:I",
                ],
                &[
                    "virtual X.access$0:(I)V",
                    "virtual X.access$1:()I",
                    "virtual X.access$0:(I)V",
                    "virtual X.access$1:()I",
                ],
            ),
            (
                "class X extends l.Base { static class N { long f(X x) { return x.w += x.f++; } } }",
                &[
                    "private access$0()J getfield X.w:J",
                    "private access$1(J)V putfield X.w:J",
                    "private access$2()I getfield X.f:I",
                    "private access$3(I)V putfield X.f:I",
                ],
                &[
                    "virtual X.access$0:()J",
                    "virtual X.access$2:()I",
                    "virtual X.access$3:(I)V",
                    "virtual X.access$1:(J)V",
                ],
            ),
            (
                "class X extends l.Base { static class N { void f(X x) throws java.io.IOException { x.m(1); x.m(2L, 3D); x.o(); x.open = 1; } } }",
                &[
                    "private access$0(I)J virtual X.m:(I)J",
                    "private access$1(JD)V virtual X.m:(JD)V",
                ],
                &[
                    "virtual X.access$0:(I)J",
                    "virtual X.access$1:(JD)V",
                    "virtual X.o:()I",
                    "putfield X.open:I",
                ],
            ),
            (
                "class X extends l.Base { static class N { int f() { return sm(s) + X.s++; } } }",
                &[
                    "static access$0()I getstatic X.s:I",
                    "static access$1(I)I static X.sm:(I)I",
                    "static access$2(I)V putstatic X.s:I",
                ],
                &[
                    "static X.access$0:()I",
                    "static X.access$1:(I)I",
                    "static X.access$0:()I",
                    "static X.access$2:(I)V",
                ],
            ),
            // The value of a constant needs no access.
            (
                "class X extends l.Base { static class N { int f() { return K + X.K; } } }",
                &[],
                &[],
            ),
            (
                "class X extends l.Open { static class N { int f(X x) { return x.v; } } }",
                &["private access$0()I getfield X.v:I"],
                &["virtual X.access$0:()I"],
            ),
            (
                "class X { static class N { Object f(X x) throws Throwable { x.finalize(); return x.clone(); } } }",
                &[
                    "private access$0()V virtual java/lang/Object.finalize:()V",
                    "private access$1()Ljava/lang/Object; virtual java/lang/Object.clone:()Ljava/lang/Object;",
                ],
                &[
                    "virtual X.access$0:()V",
                    "virtual X.access$1:()Ljava/lang/Object;",
                ],
            ),
            // The reference names the class of the object.
            (
                "class X extends l.Base { static class N { int f(X x, Y y) { return y.f + x.f; } } } class Y extends X {}",
                &[
                    "private access$0()I checkcast Y getfield Y.f:I",
                    "private access$1()I getfield X.f:I",
                ],
                &["virtual X.access$0:()I", "virtual X.access$1:()I"],
            ),
        ],
    );
}

#[test]
fn super_with_the_name_of_a_class_calls_the_method_of_its_superclass() {
    let (_root, library) = class_files();
    check(
        &library,
        &[
            (
                "class X extends l.Base { class N { int f() { return X.super.o() + X.super.open + X.super.f + X.super.k; } } public int o() { return 1; } }",
                &[
                    "private access$0()I special l/Base.o:()I",
                    "private access$1()I getfield l/Base.f:I",
                ],
                &[
                    "getfield X$N.this$0:LX;",
                    "virtual X.access$0:()I",
                    "getfield X$N.this$0:LX;",
                    "getfield l/Base.open:I",
                    "getfield X$N.this$0:LX;",
                    "virtual X.access$1:()I",
                ],
            ),
            // The object is no instance of `N`, which has the same access itself.
            (
                "class X extends l.Base { class N extends l.Base { int f() { return X.super.f + N.super.f + N.super.o(); } } }",
                &["private access$0()I getfield l/Base.f:I"],
                &[
                    "getfield X$N.this$0:LX;",
                    "virtual X.access$0:()I",
                    "getfield l/Base.f:I",
                    "special l/Base.o:()I",
                ],
            ),
            (
                "class X { class N { String f() { return X.super.toString(); } } }",
                &[
                    "private access$0()Ljava/lang/String; special java/lang/Object.toString:()Ljava/lang/String;",
                ],
                &[
                    "getfield X$N.this$0:LX;",
                    "virtual X.access$0:()Ljava/lang/String;",
                ],
            ),
            (
                "class X { class N { Object f(X x) throws Throwable { x.clone(); return X.super.clone(); } } }",
                &[
                    "private access$0()Ljava/lang/Object; virtual java/lang/Object.clone:()Ljava/lang/Object;",
                    "private access$1()Ljava/lang/Object; special java/lang/Object.clone:()Ljava/lang/Object;",
                ],
                &[
                    "virtual X.access$0:()Ljava/lang/Object;",
                    "getfield X$N.this$0:LX;",
                    "virtual X.access$1:()Ljava/lang/Object;",
                ],
            ),
            (
                "class X extends l.Base { class N { int f() { return X.super.sm(X.super.s); } } }",
                &[
                    "static access$0()I getstatic l/Base.s:I",
                    "static access$1(I)I static l/Base.sm:(I)I",
                ],
                &["static X.access$0:()I", "static X.access$1:(I)I"],
            ),
        ],
    );
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`Y` is neither a superinterface nor a class around the code",
                &["class X { class N { void f() { ¦Y.super.toString(); } } } class Y {}"],
            ),
            (
                SemanticError,
                "`X` has no instance for `super` from a static context",
                &[
                    "class X { static class N { void f() { ¦X.super.toString(); } } }",
                    "class X extends l.Base { static class N { int f() { return ¦X.super.f; } } }",
                    "class X extends l.Base { static class N { int f() { return ¦X.super.s; } } }",
                    "class X { static void f() { ¦X.super.toString(); } }",
                ],
            ),
            (
                SemanticError,
                "`X` has no instance for `super` before the constructor call returns",
                &[
                    "class X { X(int a) {} X() { this(¦X.super.hashCode()); } }",
                    "class X { X(Object a) {} X() { this(new Object() { int g() { return ¦X.super.hashCode(); } }); } }",
                ],
            ),
            (
                SemanticError,
                "abstract method `m` cannot be called through `super`",
                &[
                    "class X extends Y { void m() {} class N { void f() { X.super.¦m(); } } } abstract class Y { abstract void m(); }",
                ],
            ),
        ],
    );
}

#[test]
fn the_innermost_class_that_permits_the_use_hosts_the_accessor() {
    let (_root, library) = class_files();
    for (program, hosts) in [
        (
            "class X extends l.Base { class A extends l.Base { class B { int f() { return f; } } } }",
            ["X$A"],
        ),
        (
            "class X extends l.Base { class A extends l.Base { class B { int f() { return X.this.f; } } } }",
            ["X"],
        ),
        // `A` has another member with this name.
        (
            "class X extends l.Base { class A extends H { int f() { return f; } } } class H extends l.Base { private int f; }",
            ["X"],
        ),
        (
            "class X extends l.Base { class A extends l.Base { class B { long f(X x) throws java.io.IOException { return x.m(1); } } } }",
            ["X"],
        ),
        (
            "class X extends l.Base { class A extends l.Base { class B { int f() { return sm(1); } } } }",
            ["X$A"],
        ),
        (
            "class X { Object o = new l.Base() { class B { int f() { return f; } } }; }",
            ["X$1"],
        ),
        (
            "class X extends l.Base { interface I { default int f(X x) { return x.f; } } }",
            ["X"],
        ),
    ] {
        let classes = accept(&library, program);
        let found = classes.iter().filter(|it| !accessors(it).is_empty());
        let found: Vec<&str> = found.map(|it| &*it.this_class).collect();
        assert_eq!(found, hosts, "{program}");
    }
}

#[test]
fn a_final_field_behind_an_accessor_can_be_a_resource() {
    let (_root, library) = class_files();
    let program = "class X extends l.Base { static class N { void f(X x) { try (x.r) { } } } }";
    let classes = accept(&library, program);
    assert_eq!(
        accessors(class(&classes, "X")),
        ["private access$0()Ll/Res; getfield X.r:Ll/Res;"]
    );
    refuse(
        &library,
        &[(
            SemanticError,
            "a field that is a resource must be `final`",
            &["class X extends l.Base { static class N { void f(X x) { try (¦x.q) { } } } }"],
        )],
    );
}

#[test]
fn names_of_accessors_are_free() {
    let (_root, library) = class_files();
    let program = "class X extends Y { void access$0() {} static class N { int f(X x) { x.f = 1; return x.f; } } } class Y extends l.Base { static int access$2(int a) { return a; } }";
    let classes = accept(&library, program);
    assert_eq!(
        accessors(class(&classes, "X")),
        [
            "private access$1(I)V putfield X.f:I",
            "private access$3()I getfield X.f:I"
        ]
    );
}

#[test]
fn a_static_accessor_is_refused_where_it_can_run_an_initializer() {
    let (_root, library) = class_files();
    let field = "the use of the static protected field `s` of another package is unsupported where it can initialize `X`";
    let method = "the use of the static protected method `sm` of another package is unsupported where it can initialize `X`";
    let programs = |header: &str, member: &str, others: &str| {
        format!(
            "class X extends {header} {{ {member} static class N {{ int f() {{ return ¦s; }} }} }} {others}"
        )
    };
    let run = "static Object run() { return null; }";
    let refused = [
        programs("l.Base", "static { }", ""),
        programs("l.Base", &format!("static Object o = run(); {run}"), ""),
        programs("l.Base", "static int[] o = { 1 };", ""),
        // The initialization of the superclass can read the field, or call the method.
        programs("l.Base", "static int o = 1;", ""),
        programs("l.Base", "static Object o = null;", ""),
        programs("l.Base", "static void g(int a) { assert a > 0; }", ""),
        programs("l.Loud", "", ""),
        programs("l.Hidden", "", ""),
        programs("Y", "", "class Y extends l.Base { static { } }"),
        programs("l.Base implements l.Default", "", ""),
        programs("l.Base implements l.Private", "", ""),
        programs("l.Base implements l.Bridge", "", ""),
        programs(
            "l.Base implements I",
            "",
            &format!("interface I {{ Object o = Y.run(); default void d() {{}} }} class Y {{ {run} }}"),
        ),
        // The class file of `I` has a bridge.
        programs(
            "l.Base implements I",
            "public String t() { return null; }",
            &format!("interface I extends J {{ Object o = Y.run(); String t(); }} interface J {{ Object t(); }} class Y {{ {run} }}"),
        ),
        "class X extends l.Base { static { } static class N { void g() { new Object() { int h() { return ¦s; } }; } } }".to_owned(),
        // The argument is evaluated before the check of the enclosing instance.
        "class X extends l.Base { static { } class N { N(int a) {} N() { this(¦s); } } }".to_owned(),
        // An object that is read from a stream can run the code.
        "class X extends l.Base { static { } class N implements java.io.Serializable { int f() { return ¦s; } } }".to_owned(),
        "class X extends l.Base { static { } class M implements java.io.Serializable { class N { int f() { return ¦s; } } } }".to_owned(),
        "class X extends l.Base { static { } static void g() { class L implements java.io.Serializable { int h() { return ¦s; } } } }".to_owned(),
        "class X extends l.Base { static { } static void g() { class L { static int h() { return ¦s; } } class K implements java.io.Serializable { int h() { return L.h(); } } } }".to_owned(),
    ];
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                field,
                &refused.each_ref().map(String::as_str),
            ),
            (
                UnsupportedSemantic,
                method,
                &[
                    "class X extends l.Base { static { } static class N { int f() { return ¦sm(1); } } }",
                ],
            ),
        ],
    );
    let accepted = [
        programs("l.Base", "", ""),
        programs("l.Quiet", "", ""),
        programs(
            "l.Base",
            "static int a; static final int E = 1 + 2; int e = a; { a = 2; } void g() { new Object() { void h() { assert a > 0; } }; }",
            "",
        ),
        programs("l.Base implements l.Abstract", "public void a() {}", ""),
        programs("l.Base implements l.Static", "", ""),
        programs("l.Shared implements l.Default", "", ""),
        programs(
            "l.Base implements I",
            "",
            &format!("interface I {{ Object o = Y.run(); static void d() {{}} }} class Y {{ {run} }}"),
        ),
        // The initialization has begun.
        "class X extends l.Base { static { } class N { int f() { return ¦s; } } }".to_owned(),
        "class X extends l.Base { static { } class N { int f() { return ¦s; } } class M implements java.io.Serializable {} }".to_owned(),
        "class X extends l.Base { static Object o = new Object() { int h() { return ¦s; } }; }".to_owned(),
        "class X extends l.Base { static { } static void g() { interface L { static int h() { return ¦s; } } } }".to_owned(),
        "class X extends l.Base { static { } static void g() { class L { static class M { int h() { return ¦s; } } } } }".to_owned(),
        // The use of an instance member initializes nothing.
        "class X extends l.Base { static { } static class N { int f(X x) { return x.¦f; } } }".to_owned(),
    ];
    for program in accepted {
        accept(&library, &program.replace('¦', ""));
    }
}
