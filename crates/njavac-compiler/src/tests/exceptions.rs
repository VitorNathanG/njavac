use super::inheritance::{accept, method, refuse};
use super::{DecodedFrame, DecodedFullClass};
use crate::classfile::VerificationType;
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{ParseError, SemanticError};
use crate::library::Library;
use crate::test_library::class_files::{Root, jdk};
use crate::test_library::{ClassSpec, PUBLIC};

/// `E` and `F` are checked, `F` is a subclass of `E`, `G` is an unrelated one, and `U` is unchecked.
/// Closing `Q` throws no checked exception, and closing `R` throws `E`.
const CLASSES: &str = "class E extends Exception {} class F extends E {} \
     class G extends Exception {} class U extends RuntimeException {} \
     class Q implements AutoCloseable { Q q; final Q f = null; Q() {} Q(int a) {} public void close() {} } \
     class R implements AutoCloseable { public void close() throws E {} }";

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
            "class X { void f() { throw ¦1; } }",
            "class X { void f() { throw ¦\"\"; } }",
            "class X { void f(Object o) { throw ¦o; } }",
            "class X { void f(E[] o) { throw ¦o; } }",
            "class X { void f(Runnable o) { throw ¦o; } }",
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
                SemanticError,
                "the type of an exception cannot have type arguments",
                &[
                    "class X { void f() throws ¦Exception<String> {} }",
                    "class X { X() throws Exception, ¦Comparable<String> {} }",
                    "interface X { void f() throws ¦Comparable<X>.Missing; }",
                ],
            ),
            (
                ParseError,
                "expected a type, found `{`",
                &[
                    "class X { void f() throws ¦{} }",
                    "class X { void f() throws E, ¦{} }",
                ],
            ),
            (
                ParseError,
                "expected a type, found `int`",
                &["class X { void f() throws ¦int {} }"],
            ),
            (
                ParseError,
                "expected `{` or `;`, found `[`",
                &["class X { void f() throws E¦ [] {} }"],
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
            "class X { { if (true) throw new E(); } void m() {} X() throws E {} X(int a) throws Exception {} }",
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
    let of_object = |name: &str, programs: &[&str]| {
        let message = format!(
            "method `{name}` throws a checked exception that is not permitted by the method of `java.lang.Object`"
        );
        refuse_all(&library, &message, programs);
    };
    of_object(
        "toString",
        &[
            "class X { public String ¦toString() throws E { return null; } }",
            "interface X { String ¦toString() throws U, E; }",
        ],
    );
    of_object(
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

/// Methods that can throw `E`, `F`, `G`, and nothing checked.
const CALLS: &str = "static void e() throws E {} static void f() throws F {} \
     static void g() throws G {} static void n() {}";

fn with_calls(members: &[&str]) -> Vec<String> {
    let programs = members
        .iter()
        .map(|it| format!("class X {{ {it} {CALLS} }}"));
    programs.collect()
}

pub(super) fn accept_members(library: &Library, members: &[&str]) {
    let programs = with_calls(members);
    accept_all(
        library,
        &programs.iter().map(String::as_str).collect::<Vec<_>>(),
    );
}

pub(super) fn refuse_members(library: &Library, message: &str, members: &[&str]) {
    let programs = with_calls(members);
    let programs: Vec<_> = programs.iter().map(String::as_str).collect();
    refuse_all(library, message, &programs);
}

#[test]
fn a_try_statement_has_clauses_with_one_parameter_each() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m() { try { e(); } catch (final E x) { } }",
            "void m() { try { e(); g(); } catch (E|G x) { } }",
            "void m() { try { } catch (java.lang.RuntimeException x) { } catch (Throwable x) { } }",
            "void m() { L: try { break L; } catch (Error x) { } }",
        ],
    );
    let refused = |code, message: &str, bodies: &[&str]| {
        let programs: Vec<_> = bodies
            .iter()
            .map(|body| format!("class X {{ void m() {{ {body} }} }}"))
            .collect();
        let programs: Vec<_> = programs.iter().map(String::as_str).collect();
        refuse(&library, &[(code, message, &programs)]);
    };
    refused(
        ParseError,
        "`try` without `catch`, `finally`, or a resource",
        &["¦try { }", "¦try { } m();"],
    );
    refused(
        ParseError,
        "expected an expression, found `catch`",
        &["¦catch (Error x) { }", "{ } ¦catch (Error x) { }"],
    );
    refused(
        ParseError,
        "expected a type, found `final`",
        &["try { } catch (final ¦final Error x) { }"],
    );
    refused(
        ParseError,
        "expected a type, found `static`",
        &["try { } catch (¦static Error x) { }"],
    );
    refused(
        ParseError,
        "expected a type, found `int`",
        &[
            "try { } catch (¦int x) { }",
            "try { } catch (Error|¦int x) { }",
        ],
    );
    refused(
        SemanticError,
        "the type of an exception cannot have type arguments",
        &[
            "try { } catch (¦Comparable<String> x) { }",
            "try { } catch (Error|¦Missing<?>.In x) { }",
        ],
    );
    refused(
        ParseError,
        "expected identifier, found `)`",
        &["try { } catch (Error¦) { }"],
    );
    refused(
        ParseError,
        "expected identifier, found `[`",
        &["try { } catch (Error¦[] x) { }"],
    );
    refused(
        ParseError,
        "expected `)`, found `[`",
        &["try { } catch (Error x¦[]) { }"],
    );
    refused(
        ParseError,
        "expected `{`, found `;`",
        &["try¦;", "try { } catch (Error x)¦;"],
    );
    refused(
        ParseError,
        "expected an expression, found `catch`",
        &["try { } finally { } ¦catch (Error x) { }"],
    );
    refused(
        ParseError,
        "expected an expression, found `finally`",
        &["¦finally { }", "try { } finally { } ¦finally { }"],
    );
    refused(
        ParseError,
        "expected `{`, found `;`",
        &["try { } finally¦;"],
    );
}

#[test]
fn a_clause_catches_exceptions_that_no_earlier_one_catches() {
    let library = jdk();
    refuse_members(
        &library,
        "`String` is not a subclass of `Throwable`",
        &["void m() { try { } catch (¦String x) { } }"],
    );
    refuse_members(
        &library,
        "the alternatives of a `catch` clause cannot be subclasses of each other",
        &[
            "void m() { try { e(); } catch (E|¦F x) { } }",
            "void m() { try { e(); } catch (F|¦E x) { } }",
            "void m() { try { } catch (Error|RuntimeException|¦java.lang.Error x) { } }",
        ],
    );
    refuse_members(
        &library,
        "`F` has already been caught",
        &[
            "void m() { try { e(); } catch (E x) { } catch (¦F x) { } }",
            "void m() { try { e(); g(); } catch (G|E x) { } catch (Error|¦F x) { } }",
            "void m() { try { f(); } catch (F x) { } catch (E x) { } catch (¦F x) { } }",
        ],
    );
    refuse_members(
        &library,
        "`U` has already been caught",
        &["void m() { try { } catch (RuntimeException x) { } catch (¦U x) { } }"],
    );
    refuse_members(
        &library,
        "`Error` has already been caught",
        &["void m() { try { } catch (Error x) { } catch (¦java.lang.Error x) { } }"],
    );
}

#[test]
fn a_clause_for_a_checked_exception_needs_a_block_that_throws_it() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m() { try { } catch (U x) { } catch (Error x) { } catch (Exception x) { } catch (Throwable x) { } }",
            "void m() { try { f(); } catch (E x) { } }",
            "void m() throws E { try { e(); } catch (F x) { } }",
            // The first clause catches all that the block throws.
            "void m() { try { f(); } catch (F x) { } catch (E x) { } }",
            "void m() { try { if (false) e(); } catch (E x) { } }",
            "void m() { try { throw new E(); } catch (E x) { } }",
            "void m() { try { try { e(); } catch (F x) { } } catch (E x) { } }",
            "void m() { try { try { e(); } catch (E x) { f(); } } catch (F x) { } }",
        ],
    );
    refuse_members(
        &library,
        "the `try` block never throws `E`",
        &[
            "void m() { try { } catch (¦E x) { } }",
            "void m() { try { n(); throw new U(); } catch (¦E x) { } }",
            "void m() { try { g(); } catch (G|¦E x) { } }",
            "void m() { try { throw null; } catch (¦E x) { } }",
            "void m() { try { try { e(); } catch (E x) { } } catch (¦E x) { } }",
            // The block of a clause is not part of the `try` block.
            "void m() throws E { try { n(); } catch (U x) { e(); } catch (¦E x) { } }",
        ],
    );
}

#[test]
fn an_exception_that_no_clause_catches_leaves_the_statement() {
    let library = jdk();
    let message = |method| format!("unreported checked exception thrown by method `{method}`");
    refuse_members(
        &library,
        &message("e"),
        &[
            "void m() { try { ¦e(); } catch (F x) { } }",
            "void m() { try { ¦e(); } catch (RuntimeException x) { } }",
            "void m() { try { f(); } catch (F x) { ¦e(); } }",
            "void m() { try { f(); } catch (F x) { ¦e(); } catch (E x) { } }",
            "void m() { try { try { ¦e(); } catch (F x) { } } catch (F x) { } }",
            "void m() { try { e(); } catch (E x) { } ¦e(); }",
            "static { try { ¦e(); } catch (F x) { } }",
        ],
    );
    accept_members(
        &library,
        &[
            "int a; { try { e(); a = 1; } catch (E x) { } }",
            "static { try { e(); } catch (E x) { } }",
            "X() { try { e(); } catch (Throwable x) { } }",
        ],
    );
}

#[test]
fn a_parameter_that_is_never_assigned_throws_what_the_block_throws() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m() throws E { try { e(); } catch (Exception x) { throw x; } }",
            "void m() throws E { try { e(); } catch (Throwable x) { throw ((x)); } }",
            "void m() { try { n(); } catch (final Throwable x) { throw x; } }",
            "void m() throws E, G { try { e(); g(); } catch (Exception x) { throw x; } }",
            "void m() throws G { try { e(); g(); } catch (E x) { } catch (Exception x) { throw x; } }",
            "void m() throws F { try { e(); } catch (F x) { throw x; } catch (E x) { } }",
            "void m() throws E, G { try { e(); g(); } catch (E|G x) { throw x; } }",
            "void m() throws E { try { try { e(); } catch (Exception x) { throw x; } } catch (F x) { } }",
            "void m() throws E { try { e(); } catch (Exception x) { try { n(); } catch (U y) { throw x; } } }",
            // It assigns a field.
            "Exception x; void m() throws E { try { e(); } catch (Exception x) { this.x = null; throw x; } }",
            // Only an unchecked exception arrives at the first clause.
            "void m() { try { throw new Exception(); } catch (RuntimeException x) { throw x; } catch (Exception x) { } }",
            // It assigns another variable with the name or another parameter.
            "void m() throws E { try { e(); } catch (Exception x) { class L { void h(Exception x) { x = null; } } throw x; } }",
            "void m() throws E { try { e(); } catch (Exception x) { try { n(); } catch (U y) { y = null; } throw x; } }",
            "void m() throws E { try { e(); } catch (F x) { x = null; } catch (Exception x) { throw x; } }",
            "void m() throws E { try { e(); } catch (Exception x) { try { throw x; } catch (Exception y) { throw y; } } }",
            // Code of a class throws it.
            "void m() { try { e(); } catch (Exception x) { class L { void h() throws E { throw x; } } } }",
            "void m() { try { e(); } catch (Exception x) { class L { void h() { new Object() { void i() throws E { throw x; } }; } } } }",
            "void m() throws E { try { e(); } catch (Exception x) { new Object() { { if (hashCode() > 1) throw x; } }; } }",
        ],
    );
    refuse_members(
        &library,
        "unreported checked exception thrown by `throw`",
        &[
            "void m() { try { e(); } catch (Exception x) { ¦throw x; } }",
            "void m() { try { e(); } catch (F x) { ¦throw x; } catch (E x) { } }",
            "void m() throws E { try { e(); } catch (Exception x) { x = null; ¦throw x; } }",
            "void m() throws E { try { e(); } catch (Exception x) { (x) = null; ¦throw x; } }",
            "void m(boolean b) throws E { try { e(); } catch (Exception x) { if (b) ¦throw x; x = null; } }",
            "void m() throws E { try { e(); } catch (Exception x) { if (false) x = null; ¦throw x; } }",
            "void m() throws E { try { e(); } catch (Exception x) { Exception y = x; ¦throw y; } }",
            "void m() throws E { try { e(); } catch (Exception x) { ¦throw true ? x : x; } }",
            "void m(Throwable t) { try { throw t; } catch (Throwable x) { ¦throw x; } }",
            "void m(boolean b) throws E { try { e(); } catch (Exception x) { for (; b; x = null) ¦throw x; } }",
            "void m() { try { e(); } catch (Exception x) { class L { void h() throws F { ¦throw x; } } } }",
            // What the inner statement throws and catches depends on the last assignment.
            "void m(boolean b) throws E { try { e(); } catch (Exception x) { try { throw x; } catch (Exception y) { if (b) ¦throw y; } x = null; } }",
            "void m() throws E { try { e(); } catch (Exception x) { try { ¦throw x; } catch (G y) { } x = null; } }",
        ],
    );
    refuse_members(
        &library,
        "the `try` block never throws `E`",
        &["void m() { try { n(); } catch (Exception x) { try { throw x; } catch (¦E y) { } } }"],
    );
}

#[test]
fn exceptions_are_checked_after_types_and_assignments() {
    let library = jdk();
    refuse_all(
        &library,
        "cannot assign `boolean` to `int`",
        &[
            "class X { void f() { throw new E(); } void g() { int y = ¦true; } }",
            "class X { void f() { class L { void g() { throw new E(); } } int y = ¦true; } }",
            "class X { void f() { new Object() { void g() { throw new E(); } }; int y = ¦true; } }",
            "class X { void f() { throw new E(); } static class In { int y = ¦true; } }",
            "class X { void f() { try { } catch (E x) { } int y = ¦true; } }",
        ],
    );
    refuse_all(
        &library,
        "local `x` might not have been initialized",
        &[
            "class X { void f() { throw new E(); } void g() { int x; ¦x++; } }",
            "class X { int a = g(); int g() throws E { int x; ¦x++; return 1; } }",
            "class X { void f() { new Object() { int y = g(); }; int x; ¦x++; } static int g() throws E { return 1; } }",
            "class X { void f() { try { } catch (E y) { } int x; ¦x++; } }",
        ],
    );
    refuse_all(
        &library,
        "unreported checked exception thrown by `throw`",
        &[
            "class X { void f() { ¦throw new E(); } } class Y { int y = true; }",
            "class X { void f() { ¦throw new E(); } void g() { throw new G(); } }",
            // The other error is returned last.
            "class X { void f() { int x = 1; class L { int g() { return x; } } x = 2; ¦throw new E(); } }",
            "class X { void f(Q q) { q = null; try (q) { } ¦throw new E(); } }",
            "class X { X() { int a = 1; super(); ¦throw new E(); } }",
            "class X extends Y { final int b; X() { super(b = 1); ¦throw new E(); } } class Y { Y(int a) { } }",
        ],
    );
    refuse_all(
        &library,
        "the `try` block never throws `G`",
        &[
            "class X { void f() { try { throw new E(); } catch (E x) { throw new E(); } catch (¦G y) { } } }",
        ],
    );
    refuse_all(
        &library,
        "the local `x`, which a class in its scope uses, is neither `final` nor effectively final",
        &[
            "class X { X() { int a = 1; super(); } void f() { int x = 1; class L { int g() { return ¦x; } } x = 2; } }",
            "class X { void f() { int x = 1; class L { L() { int a = 1; super(); } int g() { return ¦x; } } x = 2; } }",
        ],
    );
}

#[test]
fn an_exception_parameter_is_a_local_of_its_clause() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int x; void m() { try { n(); } catch (U x) { x = new U(); x = null; } catch (Error x) { } int x; }",
            "void m() { try { int x; } catch (U x) { } }",
            "void m() { try { } catch (Error|RuntimeException x) { Throwable t = x; } }",
        ],
    );
    refuse_members(
        &library,
        "duplicate local `x`",
        &[
            "void m(int x) { try { } catch (U ¦x) { } }",
            "void m() { try { } catch (U x) { int ¦x; } }",
            "void m() { try { } catch (U x) { try { } catch (Error ¦x) { } } }",
        ],
    );
    refuse_members(
        &library,
        "cannot assign a value to final variable `x`",
        &[
            "void m() { try { } catch (final U x) { ¦x = null; } }",
            "void m() { try { } catch (final U x) { if (false) ¦x = null; } }",
            "void m() { try { } catch (Error|RuntimeException x) { ¦x = null; } }",
        ],
    );
    refuse_members(
        &library,
        "cannot find symbol `x`",
        &["void m() { try { } catch (U x) { } ¦x = null; }"],
    );
}

#[test]
fn the_type_of_several_alternatives_is_common_to_all() {
    let library = jdk();
    let classes = "interface I {} class A extends E implements I {} class B extends E implements I {} \
         class C extends E {} class X { static void t() throws A, B, C {}";
    accept_all(
        &library,
        &[
            &format!("{classes} void m() {{ try {{ t(); }} catch (A|B|C x) {{ E y = x; }} }} }}"),
            &format!("{classes} void m() {{ try {{ t(); }} catch (A|C|B x) {{ E y = x; }} }} }}"),
            &format!(
                "{classes} void m() throws C {{ try {{ t(); }} catch (A|B x) {{ E y = x; I z = x; }} }} }}"
            ),
        ],
    );
}

#[test]
fn a_clause_can_run_after_each_assignment_of_the_block() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m() { int a; try { a = 1; } catch (U x) { a = 2; } return a; }",
            "int m() { int a; try { a = 1; } catch (U x) { return 2; } return a; }",
            "int m() { int a; try { return 1; } catch (U x) { a = 2; } return a; }",
            "void m() { final int a; try { n(); } catch (U x) { a = 1; } catch (Error x) { a = 2; } }",
            "void m() { final int a; try { n(); } catch (U x) { a = 1; return; } a = 2; }",
            "void m() { final int a; while (true) { try { a = 1; break; } catch (U x) { return; } } }",
            "void m() { try { final int a; a = 1; } catch (U x) { final int a; a = 1; } }",
            "final int a; X() { try { n(); } catch (U x) { throw x; } a = 1; }",
            "final int a; X() { try { a = 1; } catch (U x) { throw x; } }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might already have been assigned",
        &[
            "void m() { final int a; try { a = 1; } catch (U x) { ¦a = 2; } }",
            "void m() { final int a; try { n(); } catch (U x) { a = 1; } ¦a = 2; }",
            "void m(boolean b) { final int a; try { if (b) { a = 1; return; } } catch (U x) { ¦a = 2; } }",
            "void m() { final int a; try { a = 1; throw new U(); } catch (U x) { ¦a = 2; } }",
            "void m() { final int a; try { if (false) a = 1; } catch (U x) { ¦a = 2; } }",
            "int m(int z) { final int a; try { return (a = 1) / z; } catch (U x) { ¦a = 2; } return a; }",
            "void m(boolean b) { final int a; try { if (b) { a = 1; while (true) n(); } } catch (U x) { ¦a = 2; } }",
            "void m() { final int a; try { try { a = 1; } catch (Error x) { } while (true) n(); } catch (U x) { ¦a = 2; } }",
            "void m() { final int a; try { try { n(); } catch (Error x) { a = 1; } } catch (U x) { ¦a = 2; } }",
            "void m() { final int a; try { for (;;) { a = 1; break; } } catch (U x) { ¦a = 2; } }",
            "final int a; X() { try { a = 1; } catch (U x) { ¦a = 2; } }",
            "static final int a; static { try { a = 1; } catch (U x) { ¦a = 2; } }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might be assigned in loop",
        &[
            "void m() { final int a; while (true) { try { ¦a = 1; break; } catch (U x) { continue; } } }",
            "void m() { final int a; while (true) { try { n(); break; } catch (U x) { ¦a = 1; } } }",
        ],
    );
    refuse_members(
        &library,
        "local `a` might not have been initialized",
        &[
            "int m() { int a; try { a = 1; } catch (U x) { return ¦a; } return a; }",
            "int m() { int a; try { a = 1; } catch (U x) { } return ¦a; }",
            "int m() { int a; try { a = 1; } catch (U x) { a = 2; } catch (Error x) { } return ¦a; }",
        ],
    );
}

#[test]
fn a_try_statement_completes_if_its_block_or_a_clause_does() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m() { try { return 1; } catch (U x) { return 2; } }",
            "int m() { try { throw new U(); } catch (U x) { throw x; } }",
            "int m() { try { while (true) n(); } catch (U x) { } return 1; }",
            "int m() { try { if (true) return 1; } catch (U x) { return 2; } return 3; }",
            "int m() { while (true) { try { break; } catch (U x) { } } return 1; }",
        ],
    );
    refuse_members(
        &library,
        "unreachable statement",
        &[
            "int m() { try { return 1; } catch (U x) { return 2; } ¦n(); }",
            "void m() { try { return; ¦n(); } catch (U x) { } }",
            "void m() { try { } catch (U x) { return; ¦n(); } }",
        ],
    );
    refuse_members(
        &library,
        "missing return statement",
        &[
            "¦int m() { try { return 1; } catch (U x) { } }",
            "¦int m() { try { } catch (U x) { return 1; } }",
        ],
    );
    refuse_members(
        &library,
        "initializer must be able to complete normally",
        &["¦{ try { throw new U(); } catch (U x) { throw x; } }"],
    );
    let programs = with_calls(&["X() { try { ¦this(1); } catch (U x) { } } X(int a) { }"]);
    refuse(
        &library,
        &[(
            SemanticError,
            "a constructor call must be a statement of a constructor body",
            &[&format!("{} | {CLASSES}", programs[0])],
        )],
    );
}

/// The exception table, `max_stack`, `max_locals`, and the locals and the stack of each frame
/// of a method `m(int a, long l)` with `body`.
pub(super) fn handlers_of(body: &str) -> String {
    let member = format!("static int m(int a, long l) throws Throwable {{ {body} }}");
    handlers_in(&member, "m", "(IJ)I")
}

pub(super) fn handlers_in(members: &str, name: &str, descriptor: &str) -> String {
    let program =
        format!("class X {{ {members} static int i() {{ return 0; }} {CALLS} }} | {CLASSES}");
    let classes = accept(&jdk(), &program);
    let method = method(&classes[0], name, descriptor);
    let rows = method.handlers.iter();
    let rows = rows.map(|(start, end, handler, class)| format!("{start}-{end}:{handler} {class}"));
    let frames = method.frames.iter().flatten().map(|frame| match frame {
        DecodedFrame::SameLocals1(_, value) => format!("stack {}", type_name(value)),
        DecodedFrame::Full(_, locals, stack) => {
            let names = |types: &[VerificationType]| {
                types.iter().map(type_name).collect::<Vec<_>>().join(" ")
            };
            format!("full [{}] [{}]", names(locals), names(stack))
        }
        DecodedFrame::Same(_) => "same".to_owned(),
        other => format!("{other:?}"),
    });
    format!(
        "{} / {} {} / {}",
        rows.collect::<Vec<_>>().join(", "),
        method.max_stack,
        method.max_locals,
        frames.collect::<Vec<_>>().join(", ")
    )
}

fn type_name(ty: &VerificationType) -> String {
    match ty {
        VerificationType::Object(name) => name.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn each_clause_has_rows_for_the_code_of_the_block() {
    for (body, expected) in [
        (
            "try { i(); } catch (U x) { } return 1;",
            "0-4:7 U / 1 4 / stack U, same",
        ),
        (
            "try { i(); } catch (U x) { } catch (Error|RuntimeException x) { a = 1; } return 1;",
            "0-4:7 U, 0-4:11 java/lang/Error, 0-4:11 java/lang/RuntimeException / 1 4 / \
             stack U, stack java/lang/Throwable, same",
        ),
        // The rows of the inner statement come first.
        (
            "try { try { i(); } catch (U x) { i(); } } catch (Error x) { } return 1;",
            "0-4:7 U, 0-12:15 java/lang/Error / 1 4 / stack U, same, stack java/lang/Error, same",
        ),
        ("try { } catch (U x) { i(); } return 1;", " / 1 3 / "),
        (
            "try { return 1; } catch (U x) { return 2; }",
            "0-2:2 U / 1 4 / stack U",
        ),
        (
            "try { if (true) return 1; } catch (U x) { return 2; } return 3;",
            "0-2:2 U / 1 4 / stack U",
        ),
        (
            "try { e(); return 1; } catch (E x) { throw x; }",
            "0-5:5 E / 1 4 / stack E",
        ),
        // Only the exception is on the stack.
        (
            "while (true) { try { a++; } catch (U x) { } }",
            "0-3:6 U / 1 4 / same, stack U, same",
        ),
        (
            "while (true) { try { a = i(); break; } catch (U x) { continue; } } return a;",
            "0-7:7 U / 1 4 / same, stack U, same",
        ),
    ] {
        assert_eq!(handlers_of(body), expected, "{body}");
    }
    let body = format!(
        "try {{ if (a > 0) {{ {} }} }} catch (U x) {{ }} return 1;",
        "i(); ".repeat(9_000)
    );
    assert_eq!(
        handlers_of(&body),
        "0-36009:36012 U / 1 4 / same, SameExtended(35999), stack U, same"
    );
}

#[test]
fn a_handler_has_the_locals_from_before_the_block() {
    for (body, expected) in [
        (
            "long k = 1; int u; try { u = 1; int v = i(); a = v; } \
             catch (U x) { return (int) k; } return 1;",
            "2-13:16 U / 2 7 / full [Integer Long Long] [U], Append(4, [Integer])",
        ),
        (
            "{ long k = i(); } int u; try { u = i(); } catch (U x) { u = 3; } return u;",
            "5-9:12 U / 2 5 / stack U, Append(3, [Integer])",
        ),
        // The second group does not have the value of the first one.
        (
            "switch (a) { case 1: int v = 1; case 2: try { v = i(); } catch (U x) { v = 2; } \
             return v; default: return 0; }",
            "26-30:33 U / 1 5 / same, same, stack U, Append(3, [Integer]), Chop(1, 1)",
        ),
    ] {
        assert_eq!(handlers_of(body), expected, "{body}");
    }
}

#[test]
fn each_constructor_has_the_handlers_of_the_initializers() {
    let members = "int a; { try { a = i(); } catch (U x) { a = 1; } } X(long s, int t) { } X(int t) { \
         try { i(); } catch (U x) { } }";
    let handlers = |descriptor| handlers_in(members, "<init>", descriptor);
    assert_eq!(
        handlers("(JI)V"),
        "4-11:14 U / 2 5 / full [X Long Integer] [U], same"
    );
    assert_eq!(
        handlers("(I)V"),
        "4-11:14 U, 20-24:27 U / 2 3 / full [X Integer] [U], same, stack U, same"
    );
}
