use super::DecodedFullClass;
use super::class_path::{Root, jdk};
use super::inheritance::{accept, method, refuse};
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{ParseError, SemanticError, UnsupportedSyntax};
use crate::library::Library;
use crate::test_library::{ClassSpec, PUBLIC};

/// `E` and `F` are checked, `F` is a subclass of `E`, `G` is an unrelated one, and `U` is unchecked.
const CLASSES: &str = "class E extends Exception {} class F extends E {} \
     class G extends Exception {} class U extends RuntimeException {}";

fn accept_all(library: &Library, programs: &[&str]) {
    for program in programs {
        accept(library, &format!("{program} | {CLASSES}"));
    }
}

fn refuse_all(library: &Library, message: &str, programs: &[&str]) {
    let programs: Vec<_> = programs
        .iter()
        .map(|it| format!("{it} | {CLASSES}"))
        .collect();
    let programs: Vec<_> = programs.iter().map(String::as_str).collect();
    refuse(library, &[(SemanticError, message, &programs)]);
}

#[test]
fn a_body_throws_what_its_clause_permits() {
    let library = jdk();
    accept_all(
        &library,
        &[
            "class X { void f() throws E { throw new E(); } }",
            "class X { void f() throws E { throw new F(); } }",
            "class X { void f() throws G, E { throw new F(); } }",
            "class X { void f() throws Throwable { throw new E(); } }",
            "class X { void f() { throw new U(); } }",
            "class X { void f() { throw new Error(); } }",
            "class X { void f(RuntimeException e) { throw e; } }",
            "class X { void f() { throw null; } }",
            "class X { void f() { throw (null); } }",
            "class X { void f(boolean b, U u) { throw b ? null : u; } }",
            "class X { void f(boolean b) throws Throwable { throw b ? new Error() : new U(); } }",
            "class X { X() throws E { throw new E(); } }",
            "class X { static void g() throws F {} static void f() throws E { g(); X.g(); } }",
            "class X { X(int a) throws F {} static X f() throws E { return new X(1); } }",
            "class X { X() throws E { this(g()); } X(int a) {} static int g() throws E { return 1; } }",
            "class X extends Y { X() throws E { super(g()); } static int g() throws E { return 1; } } class Y { Y(int a) {} }",
            "class X extends Y { X() throws E {} } class Y { Y() throws E {} }",
            "class X extends Y { X() throws E { super(); } } class Y { Y() throws E {} }",
            "class X { void f(Object o) throws InterruptedException { o.wait(); wait(1L); } }",
            "class X { void f(Runnable r) throws InterruptedException { r.wait(1L, 2); } }",
            "class X { Object f() throws CloneNotSupportedException { return super.clone(); } }",
            "class X { void f() throws Throwable { finalize(); super.finalize(); } }",
            "class X { void f(java.io.Closeable c) throws java.io.IOException { c.close(); } }",
        ],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by `throw`",
        &[
            "class X { void f() { ¦throw new E(); } }",
            "class X { void f() throws F { ¦throw new E(); } }",
            "class X { void f() throws G { ¦throw new E(); } }",
            "class X { void f() throws U, Error { ¦throw new E(); } }",
            "class X { void f(Throwable t) throws Exception { ¦throw t; } }",
            // The static type counts, and so does code that never runs.
            "class X { void f() { Exception e = new U(); ¦throw e; } }",
            "class X { void f() { if (false) ¦throw new E(); } }",
            "class X { X() { ¦throw new E(); } }",
            // Their type is `Throwable`.
            "class X { void f(boolean b) { ¦throw b ? new Error() : new U(); } }",
        ],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by method `g`",
        &[
            "class X { static void g() throws E {} void f() { ¦g(); } }",
            "class X { static void g() throws U, E {} void f() { X.¦g(); } }",
            "class X { static void g() throws E {} void f() throws F { ¦g(); } }",
            "class X { static int g() throws E { return 1; } int f() { return true ? 1 : ¦g(); } }",
            "class X { X() { this(¦g()); } X(int a) {} static int g() throws E { return 1; } }",
            "class X extends Y { X() { super(¦g()); } static int g() throws E { return 1; } } class Y { Y(int a) {} }",
            "interface X { void g() throws E; } class Y { void f(X x) { x.¦g(); } }",
            "import static p.Y.g; class X { void f() { ¦g(); } } | package p; public class Y { public static void g() throws Exception {} }",
        ],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by constructor `X`",
        &[
            "class X { X() throws E {} static void f() { new ¦X(); } }",
            "class X { X() throws E {} X(int a) { ¦this(); } }",
        ],
    );
}

#[test]
fn only_throwables_are_thrown() {
    let library = jdk();
    refuse_all(
        &library,
        "the thrown value is not a `Throwable`",
        &[
            "class X { void f() { ¦throw 1; } }",
            "class X { void f() { ¦throw \"\"; } }",
            "class X { void f(Object o) { ¦throw o; } }",
            "class X { void f(E[] o) { ¦throw o; } }",
            "class X { void f(Runnable o) { ¦throw o; } }",
        ],
    );
    let clause = |name: &str, programs: &[&str]| {
        let message = format!("`{name}` is not a subclass of `Throwable`");
        refuse_all(&library, &message, programs);
    };
    clause(
        "String",
        &[
            "class X { void f() throws ¦String {} }",
            "class X { void f() throws E, ¦java.lang.String {} }",
            "class X { X() throws ¦String {} }",
            "interface X { void f() throws ¦String; }",
        ],
    );
    clause("Runnable", &["class X { void f() throws ¦Runnable {} }"]);
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find symbol `Gone`",
                &[
                    "class X { void f() throws ¦Gone {} }",
                    "class X { ¦Gone f() throws Missing {} }",
                    "class X { X(¦Gone a) throws Missing {} }",
                ],
            ),
            (
                UnsupportedSyntax,
                "parameterized type is unsupported",
                &["class X { void f() throws ¦Exception<String> {} }"],
            ),
            (
                ParseError,
                "expected a type, found LBrace",
                &[
                    "class X { void f() throws ¦{} }",
                    "class X { void f() throws E, ¦{} }",
                ],
            ),
            (
                ParseError,
                "expected a type, found Int",
                &["class X { void f() throws ¦int {} }"],
            ),
            (
                ParseError,
                "expected '{' or ';', found LBracket",
                &["class X { void f() throws E¦[] {} }"],
            ),
        ],
    );
}

#[test]
fn an_initializer_throws_what_every_constructor_permits() {
    let library = jdk();
    accept_all(
        &library,
        &[
            "class X { { if (true) throw new E(); } X() throws E {} X(int a) throws Exception {} }",
            "class X { { g(); } int a = g(); static int g() throws F { return 1; } X() throws E {} }",
            "class X { { if (true) throw new U(); } final int a; { a = 1; } }",
        ],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by `throw`",
        &[
            "class X { { if (true) ¦throw new E(); } }",
            "class X { { if (true) ¦throw new E(); } X() throws E {} X(int a) {} }",
            "class X { { if (true) ¦throw new E(); } X() throws E {} X(int a) throws F {} }",
            "class X { static { if (true) ¦throw new E(); } X() throws E {} }",
        ],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by method `g`",
        &[
            "class X { int a = ¦g(); static int g() throws E { return 1; } }",
            "class X { static int a = ¦g(); static int g() throws E { return 1; } X() throws E {} }",
            "interface X { int A = Y.¦g(); } class Y { static int g() throws E { return 1; } }",
        ],
    );
}

#[test]
fn the_implicit_constructor_throws_nothing_checked() {
    let library = jdk();
    accept_all(
        &library,
        &["class X extends Y {} class Y { Y() throws U, Error {} }"],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by constructor `Y`",
        &[
            "class ¦X extends Y {} class Y { Y() throws E {} }",
            "class X extends Y { ¦X() {} } class Y { Y() throws E {} }",
        ],
    );
}

#[test]
fn an_overriding_method_throws_what_the_other_one_permits() {
    let library = jdk();
    accept_all(
        &library,
        &[
            "class X extends Y { void m() throws F, U {} } class Y { void m() throws E {} }",
            "class X extends Y { void m() {} } class Y { void m() throws E {} }",
            "class X extends Y { void m() throws E {} } class Y { private void m() {} }",
            "class X extends Y { int m() throws F { return 1; } } class Y { int m() throws G, E { return 1; } }",
            "class X extends Y { static void m() throws F {} } class Y { static void m() throws E {} }",
            "class X implements Y { public void m() throws F {} } interface Y { void m() throws E; }",
            "class X extends Y { X() throws E {} } class Y {}",
            "class X { protected Object clone() throws CloneNotSupportedException { return null; } }",
            "class X { protected void finalize() throws Throwable {} }",
            "interface X { Object clone() throws E; void finalize() throws E; }",
            "class X { public String toString() throws U { return null; } }",
            "class X { public String toString(int a) throws E { return null; } }",
        ],
    );
    let refused = |target: &str, programs: &[&str]| {
        let message = format!(
            "method `m` throws a checked exception that is not permitted by the method of `{target}`"
        );
        refuse_all(&library, &message, programs);
    };
    refused(
        "Y",
        &[
            "class X extends Y { void ¦m() throws E {} } class Y { void m() {} }",
            "class X extends Y { void ¦m() throws E {} } class Y { void m() throws F, G {} }",
            "class X extends Y { int ¦m() throws E { return 1; } } class Y { int m() { return 1; } }",
            "class X extends Y { static void ¦m() throws E {} } class Y { static void m() {} }",
            "class X implements Y { public void ¦m() throws E {} } interface Y { void m(); }",
            "interface X extends Y { void ¦m() throws E; } interface Y { void m(); }",
        ],
    );
    let of_object = |exception: &str, name: &str, programs: &[&str]| {
        let message =
            format!("`{exception}` is not permitted by the method `{name}` of `java.lang.Object`");
        refuse_all(&library, &message, programs);
    };
    of_object(
        "E",
        "toString",
        &[
            "class X { public String ¦toString() throws E { return null; } }",
            "interface X { String ¦toString() throws U, E; }",
        ],
    );
    of_object(
        "java.lang.Exception",
        "clone",
        &["class X { protected Object ¦clone() throws Exception { return null; } }"],
    );
}

#[test]
fn methods_of_class_files_and_other_packages_are_compared_too() {
    let base = ClassSpec::new(PUBLIC, "p/Base")
        .method(PUBLIC, "<init>", "()V")
        .method(PUBLIC, "m", "()V")
        .throws(&["java/io/IOException"]);
    let middle = ClassSpec::new(PUBLIC, "p/Middle")
        .extends("p/Base")
        .method(PUBLIC, "<init>", "()V");
    let root = Root::with(&[base, middle]);
    let library = root.library(&["d"]);
    accept_all(
        &library,
        &[
            "class X extends p.Middle { public void m() throws java.io.IOException {} }",
            "class X extends q.Y { void m() throws E {} } | package q; public class Y { void m() {} }",
        ],
    );
    let message = |target: &str| {
        format!(
            "method `m` throws a checked exception that is not permitted by the method of `{target}`"
        )
    };
    refuse_all(
        &library,
        &message("p.Base"),
        &["class X extends p.Middle { public void ¦m() throws Exception {} }"],
    );
    refuse_all(
        &library,
        &message("q.Y"),
        &[
            "class X extends q.Y { protected void ¦m() throws E {} } | package q; public class Y { protected void m() {} }",
        ],
    );
}

#[test]
fn a_method_inherited_twice_throws_what_both_permit() {
    let library = jdk();
    let types = "interface I { void m() throws E, G; } interface J { void m() throws F, U; } \
         interface K { void m() throws G; } abstract class C implements I, J {} abstract class D implements J, K {}";
    accept_all(
        &library,
        &[&format!(
            "class X {{ void f(C c) throws F {{ c.m(); }} void g(D d) {{ d.m(); }} }} {types}"
        )],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by method `m`",
        &[&format!(
            "class X {{ void f(C c) throws G {{ c.¦m(); }} }} {types}"
        )],
    );
}

#[test]
fn nothing_follows_a_throw() {
    let library = jdk();
    accept_all(
        &library,
        &[
            "class X { int f() { throw new U(); } }",
            "class X { int f(boolean b) { if (b) return 1; else throw new U(); } }",
            "class X { int f(int a) { switch (a) { case 1: return 1; default: throw new U(); } } }",
            "class X { int f(boolean b) { int a; if (b) a = 1; else throw new U(); return a; } }",
            "class X { void f(boolean b) { final int a; if (b) { a = 1; throw new U(); } a = 2; } }",
            "class X { final int a; X() { throw new U(); } }",
            "class X { final int a; X(boolean b) { if (b) throw new U(); a = 1; } }",
            "class X { void f() { while (true) { throw new U(); } } }",
        ],
    );
    refuse_all(
        &library,
        "unreachable statement",
        &[
            "class X { void f() { throw new U(); ¦f(); } }",
            "class X { void f() { while (true) { throw new U(); } ¦f(); } }",
            "class X { void f(boolean b) { { throw new U(); } ¦; } }",
        ],
    );
    refuse_all(
        &library,
        "initializer must be able to complete normally",
        &[
            "class X { ¦{ throw new U(); } }",
            "class X { ¦static { throw new U(); } }",
        ],
    );
}

fn exceptions(class: &DecodedFullClass) -> Vec<String> {
    let methods = class.methods.iter();
    methods
        .map(|it| {
            let synthetic = if it.access_flags & 0x1000 == 0 {
                ""
            } else {
                "bridge "
            };
            let names = it.exceptions.as_ref().map(|names| names.join(" "));
            format!(
                "{synthetic}{}{}: {}",
                it.name,
                it.descriptor,
                names.as_deref().unwrap_or("none")
            )
        })
        .collect()
}

#[test]
fn class_files_name_the_exceptions() {
    let library = jdk();
    let program = format!(
        "public abstract class X extends Y {{ X() throws E {{}} X(int a) {{}} \
             void a() throws U, E, U {{}} abstract void b() throws java.io.IOException; \
             String m() throws F {{ return null; }} }} \
         class Y {{ Object m() throws E, U {{ return null; }} }} | {CLASSES}"
    );
    assert_eq!(
        exceptions(&accept(&library, &program)[0]),
        [
            "<init>()V: E",
            "<init>(I)V: none",
            "a()V: U E U",
            "b()V: java/io/IOException",
            "m()Ljava/lang/String;: F",
            "bridge m()Ljava/lang/Object;: E U",
        ]
    );
    // A bridge for a public method of a superclass that is not accessible everywhere, and one
    // for an inherited method that implements one with another result.
    let program = format!(
        "public class X extends Y implements I {{}} \
         class Y {{ public void a() throws F {{}} public String m() {{ return null; }} }} \
         interface I {{ Object m() throws G; }} | {CLASSES}"
    );
    let mut found = exceptions(&accept(&library, &program)[0]);
    found.sort();
    assert_eq!(
        found,
        [
            "<init>()V: none",
            "bridge a()V: F",
            "bridge m()Ljava/lang/Object;: G",
            "bridge m()Ljava/lang/String;: none",
        ]
    );
}

#[test]
fn code_ends_at_a_throw() {
    let library = jdk();
    let code = |body: &str| {
        let program = format!("class X {{ static int f(int a, U u) {{ {body} }} }} | {CLASSES}");
        let classes = accept(&library, &program);
        let method = method(&classes[0], "f", "(ILU;)I");
        let instructions = decode_instructions_with_pc(&method.code).unwrap();
        let opcodes: Vec<_> = instructions
            .iter()
            .map(|&(pc, _)| format!("{:02x}", method.code[usize::from(pc)]))
            .collect();
        let frames = method.frames.as_ref().map_or(0, Vec::len);
        format!("{} / {frames}", opcodes.join(" "))
    };
    assert_eq!(code("throw u;"), "2b bf / 0");
    assert_eq!(code("throw null;"), "01 bf / 0");
    assert_eq!(
        code("if (a > 0) throw u; return a;"),
        "1a 9e 2b bf 1a ac / 1"
    );
    assert_eq!(
        code("if (a > 0) return a; else throw u;"),
        "1a 9e 1a ac 2b bf / 1"
    );
    assert_eq!(
        code("while (a > 0) { throw u; } return a;"),
        "1a 9e 2b bf 1a ac / 1"
    );
    assert_eq!(
        code("switch (a) { case 1: throw u; case 2: return a; default: throw null; }"),
        "1a aa 2b bf 1a ac 01 bf / 3"
    );
}
