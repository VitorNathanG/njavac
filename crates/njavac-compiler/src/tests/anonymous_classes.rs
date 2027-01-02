//! Classes that an object creation expression declares.

use super::class_path::{compile, library_failure};
use super::inheritance::{accept, method, refuse};
use super::library_rules::method_references;
use super::{DecodedFullClass, decode_full_class, desugar::assert_class_lowered};
use crate::diagnostic::DiagnosticCode::{
    CodegenError, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::class_files::Root;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, library_of_file,
};

fn class_files() -> (Root, Library) {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC | ABSTRACT, "l/Open")
            .method(PROTECTED, "<init>", "(I)V")
            .method(PUBLIC, "<init>", "()V")
            .method(0, "<init>", "(J)V"),
        ClassSpec::new(PUBLIC, "l/Throwing")
            .method(PROTECTED, "<init>", "()V")
            .throws(&["java/io/IOException"]),
        ClassSpec::new(PUBLIC, "l/Checked")
            .extends("java/lang/Exception")
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "l/Missing")
            .extends("java/io/IOException")
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "l/Generic")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

fn class<'c>(classes: &'c [DecodedFullClass], name: &str) -> &'c DecodedFullClass {
    let mut classes = classes.iter();
    classes.find(|it| it.this_class == name).expect(name)
}

/// The synthetic fields and the descriptor of the constructor.
fn hidden(classes: &[DecodedFullClass], name: &str) -> String {
    let class = class(classes, name);
    let fields = class.fields.iter();
    let fields = fields.filter(|it| it.access_flags == FINAL | SYNTHETIC);
    let mut parts: Vec<String> = fields.map(|it| it.name.clone()).collect();
    let mut constructors = class.methods.iter().filter(|it| it.name == "<init>");
    let constructor = constructors.next().expect("a class has a constructor");
    assert!(constructors.next().is_none());
    assert_eq!(constructor.access_flags, 0);
    parts.push(constructor.descriptor.clone());
    parts.join(" ")
}

#[test]
fn anonymous_classes_have_numbers_and_name_their_method() {
    let (_root, library) = class_files();
    let source = "package r; class A { \
         Object f = new Object() { Object g = new Object() {}; }; \
         static class T { T(Object o) {} } \
         A() { new T(new Runnable() { public void run() {} }) {}; } \
         static { new Object() {}; } \
         static void m() { class X { Object h() { return new Object() {}; } } } }";
    let units = compile(&library, &[source]).unwrap();
    let own = |name: &str| Some(name.to_owned());
    let expected = [
        ("r/A$1", "java/lang/Object", "r/A", None),
        ("r/A$1$1", "java/lang/Object", "r/A$1", None),
        // The body of the argument begins first.
        ("r/A$2", "java/lang/Object", "r/A", own("<init>()V")),
        ("r/A$3", "r/A$T", "r/A", own("<init>()V")),
        ("r/A$4", "java/lang/Object", "r/A", None),
        (
            "r/A$1X$1",
            "java/lang/Object",
            "r/A$1X",
            own("h()Ljava/lang/Object;"),
        ),
    ];
    for (name, superclass, outer, place) in expected {
        let mut classes = units[0].classes.iter();
        let class = classes.find(|it| it.binary_name.replace('.', "/") == name);
        let bytes = &class.expect(name).bytes;
        let class = decode_full_class(bytes);
        assert_eq!(class.super_class, superclass);
        assert_eq!(class.access_flags, 0x20);
        assert_eq!(class.enclosing_method, Some((outer.to_owned(), place)));
        assert_eq!(class.nest_host.as_deref(), Some("r/A"));
        let has_interface = name == "r/A$2";
        let interfaces = has_interface.then_some("java/lang/Runnable");
        assert_eq!(class.interfaces, Vec::from_iter(interfaces));
        let record = library_of_file(name, bytes.clone()).find(name).unwrap();
        let record = record.unwrap();
        let entry = record.own_inner_class().unwrap();
        assert_eq!((&entry.outer, &entry.name, entry.flags), (&None, &None, 0));
    }
}

#[test]
fn a_number_skips_the_names_of_other_source_classes() {
    let (_root, library) = class_files();
    let source = "class A { Object f = new Object() {}; } class A$1 {} class A$2 {}";
    let names: Vec<String> = accept(&library, source)
        .into_iter()
        .map(|it| it.this_class)
        .collect();
    assert_eq!(names, ["A", "A$3", "A$1", "A$2"]);
}

#[test]
fn the_constructor_passes_its_parameters_to_the_superclass() {
    assert_class_lowered(
        "class C { C(final int a, long b) {}
 Object f(int q) {
  return
   new C(q, 2) { int g() { return q; } };
 }
}",
        1,
        &[],
        &[
            "0x0 <init>(LC;IJI)V [1000, 0, 0, 1000] at `C`:4: check EnclosingInstance 0 @4, val$q = Captured 0 @4, call `C`:4 @4 (None) with the parameters, initializers, 0 statements; return None",
            "0x0 g()I at `g`:4: 1 statements; unreachable",
        ],
    );
    assert_class_lowered(
        "class C { class In { In(C a) {} }
 Object f(C c) { return c.new In(null) { C g() { return c; } }; }
}",
        2,
        &[],
        &[
            "0x0 <init>(LC;LC;LC;LC;)V [1000, 8000, 0, 1000] at `In`:2: check EnclosingInstance 0 @2, val$c = Captured 0 @2, call `In`:2 @2 (None) with the parameters after SuperclassQualifier 0, initializers, 0 statements; return None",
            "0x0 g()LC; at `g`:2: 1 statements; unreachable",
        ],
    );
}

#[test]
fn a_class_takes_an_instance_and_variables_where_the_code_has_them() {
    let (_root, library) = class_files();
    for (program, name, expected) in [
        (
            "class A { Object f() { return new Object() {}; } }",
            "A$1",
            "(LA;)V",
        ),
        (
            "class A { Object f() { return new Object() { A g() { return A.this; } }; } }",
            "A$1",
            "this$0 (LA;)V",
        ),
        (
            "class A { static Object f(int p) { return new Object() { int g() { return p; } }; } }",
            "A$1",
            "val$p (I)V",
        ),
        (
            "class A { static Object f = new Object() {}; }",
            "A$1",
            "()V",
        ),
        ("interface I { Object K = new Object() {}; }", "I$1", "()V"),
        (
            "interface I { default Object f() { return new Object() {}; } }",
            "I$1",
            "(LI;)V",
        ),
        // What the superclass captures.
        (
            "class A { static void f(int p) { class T { T(long q) {} int g() { return p; } } new T(1) {}; } }",
            "A$1",
            "val$p (JI)V",
        ),
        // A constant is no captured variable.
        (
            "class A { static void f() { final int c = 1; new Object() { int g() { return c; } }; } }",
            "A$1",
            "()V",
        ),
        // An inner superclass gets its instance from those around.
        (
            "class A { class T {} class B { Object f() { return new T() {}; } } }",
            "A$B$1",
            "(LA$B;)V",
        ),
    ] {
        assert_eq!(
            hidden(&accept(&library, program), name),
            expected,
            "{program}"
        );
    }
}

#[test]
fn a_constructor_call_gives_the_instance_around_its_class() {
    let (_root, library) = class_files();
    for (program, name, expected) in [
        (
            "class A { int f; class B { B(Object o) {} B() { this(new Object() { int g() { return f; } }); } } }",
            "A$B$1",
            "this$0 (LA;)V",
        ),
        (
            "class A { A(Object o) {} A() { this(new Object() {}); } }",
            "A$1",
            "()V",
        ),
        // The parameters of the constructor, and the variables around its class.
        (
            "class A { void f(int v) { class B { B(Object o) {} B(int p) { this(new Object() { int g() { return v + p; } }); } } } }",
            "A$1B$1",
            "val$v val$p (LA;II)V",
        ),
        (
            "class A { static void f(int v) { class B { B(Object o) {} B() { this(new Object() { int g() { return v; } }); } } } }",
            "A$1B$1",
            "val$v (I)V",
        ),
        (
            "class A { static void f(int v) { class T { int g() { return v; } } class B { B(T o) {} B() { this(new T() {}); } } } }",
            "A$1B$1",
            "val$v (I)V",
        ),
        // The qualifier of `super`.
        (
            "class A { class In {} class B extends In { B() { new Object() { A g() { return A.this; } }.g().super(); } } }",
            "A$B$1",
            "this$0 (LA;)V",
        ),
        // The arguments after a qualifier.
        (
            "class A { class In { In(Object o) {} } class B extends In { B(A a) { a.super(new Object() { A g() { return A.this; } }); } } }",
            "A$B$1",
            "this$0 (LA;)V",
        ),
        // After the call, there is an object of the class.
        (
            "class A { A(Object o) {} A() { this(null); new Object() { A g() { return A.this; } }; } }",
            "A$1",
            "this$0 (LA;)V",
        ),
        // The body of an argument has its own objects.
        (
            "class A { int x; class B { B(Object o) {} B() { this(new Object() { int y; Object g() { return new Object() { int h() { return x + y; } }; } }); } } }",
            "A$B$1$1",
            "this$2 (LA$B$1;)V",
        ),
    ] {
        assert_eq!(
            hidden(&accept(&library, program), name),
            expected,
            "{program}"
        );
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`A.this` cannot be referenced before the constructor call returns",
                &[
                    "class A { A(Object o) {} A() { this(new Object() { A g() { return ¦A.this; } }); } }",
                    "class A { A(Object o) {} A() { this(new Object() { Object g() { return new Object() { A h() { return ¦A.this; } }; } }); } }",
                ],
            ),
            (
                SemanticError,
                "non-static field `q` cannot be referenced before the constructor call returns",
                &[
                    "class A { int q; A(Object o) {} A() { this(new Object() { int g() { return ¦q; } }); } }",
                ],
            ),
            (
                SemanticError,
                "non-static field `q` cannot be referenced from a static context",
                &[
                    "class A { int q; class B { B(Object o) {} B() { this(new Object() { static int g() { return ¦q; } }); } } }",
                ],
            ),
            (
                SemanticError,
                "non-static method `q` cannot be referenced before the constructor call returns",
                &[
                    "class A { void q() {} A(Object o) {} A() { this(new Object() { void g() { ¦q(); } }); } }",
                ],
            ),
            (
                SemanticError,
                "`In` is an inner class, which needs an enclosing instance",
                &["class A { class In {} A(Object o) {} A() { this(new ¦In() {}); } }"],
            ),
            (
                UnsupportedSemantic,
                "an anonymous class before the constructor call is unsupported",
                &["class A { A(Object o) {} A() { Object o = new ¦Object() {}; this(o); } }"],
            ),
        ],
    );
}

#[test]
fn the_superclass_constructor_is_called_for_the_anonymous_class() {
    let (_root, library) = class_files();
    let program = "class A { void f(byte b) { new l.Open(b) {}; new l.Open() {}; } }";
    let classes = accept(&library, program);
    let expected = "special l/Open.<init>:(I)V";
    let constructor = method(class(&classes, "A$1"), "<init>", "(LA;I)V");
    let references = method_references(class(&classes, "A$1"), constructor);
    assert!(references.contains(&expected.to_owned()), "{references:?}");
    for program in [
        "class A { static class T { private T(int x) {} } void f() { new T(1) {}; } }",
        "class A { void f() { abstract class T { abstract int g(); } new T() { int g() { return 1; } }.g(); } }",
        "package p; class A { void f() { new q.B(1) {}; } } | package q; public class B { protected B(int x) {} }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[(
            SemanticError,
            "constructor `B` has package access in `q.B`",
            &[
                "package p; class A { void f() { new q.¦B(1) {}; } } | package q; public class B { B(int x) {} }",
            ],
        )],
    );
}

#[test]
fn the_expression_has_the_type_of_the_class() {
    let (_root, library) = class_files();
    for program in [
        "class A { int f() { return new Object() { int y = 1; }.y + new Object() { int g() { return 2; } }.g(); } }",
        "class A { Runnable f() { return new Thread() { public void run() {} }; } }",
        "class A { static long g(Object o) { return 1; } static int g(Runnable r) { return 2; } \
             int f() { return g(new Runnable() { public void run() {} }); } }",
        "class A { Object f(boolean b) { return b ? new Object() {} : new Object() {}; } }",
        "class A { Object f(boolean b) { return (Object) (b ? new Runnable() { public void run() {} } : new Runnable() { public void run() {} }); } }",
        "class A { String f() { return \"\" + new Object() {}; } }",
        "class A { Runnable f() { return (Runnable) new Object() {}; } }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot assign `<anonymous Object>` to `Runnable`",
            &[
                "class A { Runnable f() { return ¦new java.lang.Object() { public void run() {} }; } }",
            ],
        )],
    );
}

#[test]
fn declarations_are_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`F` is final",
                &["class A { static final class F {} Object f = new ¦F() {}; }"],
            ),
            (
                SemanticError,
                "an anonymous class of an interface takes no arguments",
                &["class A { Object f = new ¦Runnable(1) { public void run() {} }; }"],
            ),
            (
                SemanticError,
                "the constructor of `java.lang.Object` takes no arguments",
                &["class A { Object f = new ¦Object(1) {}; }"],
            ),
            (
                SemanticError,
                "cannot find symbol `Missing`",
                &["class A { Object f = new ¦Missing() {}; }"],
            ),
            (
                SemanticError,
                "duplicate field `a`",
                &["class A { Object f = new Object() { int a, ¦a; }; }"],
            ),
            (
                SemanticError,
                "variable `a` might not have been initialized",
                &["class A { Object f = new Object() { final int ¦a; }; }"],
            ),
            (
                SemanticError,
                "initializer must be able to complete normally",
                &["class A { Object f = new Object() { ¦{ throw new RuntimeException(); } }; }"],
            ),
            (
                UnsupportedSemantic,
                "implementing the generic interface `Generic` is unsupported",
                &["class A { Object f = new ¦l.Generic() {}; }"],
            ),
            (
                UnsupportedSyntax,
                "an anonymous class whose supertype has type arguments is unsupported",
                &["class A { Object f = new ¦Object<?>() {}; }"],
            ),
            (
                ParseError,
                "expected identifier, found `(`",
                &["class A { Object f = new Object() { Object¦() {} }; }"],
            ),
        ],
    );
}

#[test]
fn the_body_sees_what_is_around_the_expression() {
    let (_root, library) = class_files();
    for program in [
        // A local class in scope, as the superclass and in the body.
        "class A { void f() { class L {} new L() { L g() { return new L(); } }; } }",
        // Fields that are declared later.
        "class A { int f = new Object() { int g() { return h; } }.g(); int h = 1; }",
        // An assignment in the arguments.
        "class A { A(int x) {} static void f() { int p; new A(p = 1) { int g() { return p; } }; } }",
        "class A { final int x; A() { x = 1; new Object() { int g() { return x; } }; } }",
        // The class can have a variable or class with a name from around it.
        "class A { void f(int p) { new Object() { void g() { long p = 1; class f {} } }; } }",
        "class A { int f(int x) { switch (x) { case 1: final int k = 1; return new Object() { int g(int y) { switch (y) { case k: return 2; } return 3; } }.g(1); } return 0; } }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "the local `p`, which a class in its scope uses, is neither `final` nor effectively final",
                &["class A { void f(int p) { p++; new Object() { int g() { return ¦p; } }; } }"],
            ),
            (
                SemanticError,
                "local `p` might not have been initialized before the class",
                &[
                    "class A { void f() { int p; new Object() { int g() { return ¦p; } }; } }",
                    "class A { void f(boolean b) { int p; Object o = b && (p = 1) > 0 ? \"\" : new Object() { int g() { return ¦p; } }; } }",
                ],
            ),
            (
                SemanticError,
                "cannot assign a value to final variable `x`",
                &["class A { final int x; A() { new Object() { void g() { ¦x = 1; } }; x = 2; } }"],
            ),
            (
                SemanticError,
                "`A.this` cannot be referenced from a static context",
                &["class A { static Object f = new Object() { A g() { return ¦A.this; } }; }"],
            ),
            (
                SemanticError,
                "`In` is an inner class, which needs an enclosing instance",
                &["class A { class In {} static Object f() { return new ¦In() {}; } }"],
            ),
            (
                SemanticError,
                "the local class `X` cannot be created or extended from another static context",
                &[
                    "class A { static void f() { class X {} class Y { static void g() { new ¦X() {}; } } } }",
                ],
            ),
            (
                SemanticError,
                "cannot assign a value to local `p` in a class in its scope",
                &["class A { void f(int p) { new Object() { void g() { ¦p = 2; } }; } }"],
            ),
        ],
    );
}

#[test]
fn the_expression_throws_what_the_initializers_and_the_superclass_throw() {
    let (_root, library) = class_files();
    let throwing = "static int g() throws java.io.IOException { return 1; }";
    let declared = |classes: &[DecodedFullClass], descriptor: &str| {
        let constructor = method(class(classes, "A$1"), "<init>", descriptor);
        constructor.exceptions.clone().unwrap_or_default()
    };
    for (body, exceptions) in [
        ("new l.Throwing() {};", &["java/io/IOException"][..]),
        ("new Object() { int x = g(); };", &["java/io/IOException"]),
        ("new Object() { { g(); } };", &["java/io/IOException"]),
        // The initialization of the class wraps what the static initializers throw.
        (
            "new Object() { static { if (g() > 1) throw new l.Checked(); } int x = g(); };",
            &["java/io/IOException"],
        ),
        (
            "new Object() { { if (g() > 1) throw new l.Checked(); } };",
            &["java/io/IOException", "l/Checked"],
        ),
        (
            "class E extends Exception {} class T { void m() {} T(int x) {} T() throws E, Error {} } new T() {};",
            &["A$1E"],
        ),
        // The superclass comes first, then the initializers.
        (
            "new l.Throwing() { { if (hashCode() > 1) throw new l.Checked(); g(); } };",
            &["java/io/IOException", "l/Checked"],
        ),
        // The class of one exception includes another one.
        (
            "new Object() { { if (g() > 1) throw new l.Missing(); } };",
            &["java/io/IOException"],
        ),
        (
            "new Object() { { if (hashCode() > 1) throw new l.Missing(); g(); } };",
            &["java/io/IOException"],
        ),
        (
            "new Object() { { if (hashCode() > 1) throw new Error(); } };",
            &[],
        ),
        (
            "new Object() { { try { g(); } catch (java.io.IOException e) {} } };",
            &[],
        ),
    ] {
        let program =
            format!("class A {{ {throwing} static void f() throws Exception {{ {body} }} }}");
        assert_eq!(
            declared(&accept(&library, &program), "()V"),
            exceptions,
            "{body}"
        );
    }
    let program = format!(
        "class A {{ {throwing} void f() {{ try {{ new Object() {{ int x = g(); }}; }} catch (java.io.IOException e) {{}} }} }}"
    );
    accept(&library, &program);
    let unreported = |body: &str| format!("class A {{ {throwing} {body} }}");
    accept(
        &library,
        &unreported(
            "void f() { new Object() { static int x = g(); static { new Object() { int y = g(); }; } }; }",
        ),
    );
    refuse(
        &library,
        &[
            (
                SemanticError,
                "unreported checked exception thrown by an initializer of the class body",
                &[
                    &unreported("void f() { new ¦Object() { int x = g(); }; }"),
                    &unreported("Object f = new ¦Object() { { g(); } };"),
                ],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by constructor `Throwing`",
                &["class A { void f() { new l.¦Throwing() {}; } }"],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by method `g`",
                &[
                    &unreported("void f() { new Object() { void h() { ¦g(); } }; }"),
                    &unreported(
                        "void f() { new Object() { static class B { static int x = ¦g(); } }; }",
                    ),
                ],
            ),
            (
                SemanticError,
                "the `try` block never throws `IOException`",
                &[&unreported(
                    "void f() { try { new Object() { static int x = g(); }; } catch (¦java.io.IOException e) {} }",
                )],
            ),
        ],
    );
}

#[test]
fn a_try_statement_or_clause_permits_a_throw_statement_in_a_static_initializer() {
    let (_root, library) = class_files();
    // A `try` statement that cannot throw the exception, or a clause, permits a `throw` statement.
    for code in [
        "void f() throws Exception { CLASS; }",
        "A() throws Exception { CLASS; }",
        "class R implements AutoCloseable { public void close() { } } void f() { try (R r = new R()) { CLASS; } }",
        "void f() throws Exception { new Object() { { CLASS; } }; }",
        "void f() { try { CLASS; } finally { } }",
        "void f() { try { CLASS; } catch (RuntimeException e) { } }",
        "void f() throws Exception { class L { void g() { CLASS; } } }",
        "A() throws Exception { } Object o = CLASS;",
        "void f() { new Object() { static { try { CLASS; } catch (Throwable e) { } } }; }",
    ] {
        let class = "new Object() { static { if (true) throw new Exception(); } }";
        let classes = accept(
            &library,
            &format!("class A {{ {} }}", code.replace("CLASS", class)),
        );
        let anonymous = classes.iter().filter(|it| it.this_class.contains('$'));
        for method in anonymous.flat_map(|it| &it.methods) {
            assert_eq!(method.exceptions, None, "{code}");
        }
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "unreported checked exception thrown by `throw`",
                &[
                    "class A { void f() { new Object() { static { if (true) ¦throw new Exception(); } }; } }",
                    "class A { void f() throws java.io.IOException { new Object() { static { if (true) ¦throw new Exception(); } }; } }",
                    "class A { void f() { new Object() { { new Object() { static { if (true) ¦throw new Exception(); } }; } }; } }",
                    "class A { void f() { new Object() { static { new Object() { static { if (true) ¦throw new Exception(); } }; } }; } }",
                    "class A { static Object f = new Object() { static { if (true) ¦throw new Exception(); } }; }",
                    "class A { void f() { new Object() { static { try { if (true) throw new Exception(); } catch (Exception e) { ¦throw e; } } }; } }",
                    // Only the block of the statement is a `try` block.
                    "class A { static class R implements AutoCloseable { R(Object o) { } public void close() { } } void f() { try (R r = new R(new Object() { static { if (true) ¦throw new Exception(); } })) { } } }",
                    "class A { void f() { try { } catch (RuntimeException e) { new Object() { static { if (true) ¦throw new Exception(); } }; } } }",
                    "class A { void f() { try { } finally { new Object() { static { if (true) ¦throw new Exception(); } }; } } }",
                    // A call before it throws the same class.
                    "class A { static void g() throws Exception {} void f() { new Object() { static { try { g(); if (true) ¦throw new Exception(); } finally { } } }; } }",
                ],
            ),
            (
                SemanticError,
                "the `try` block never throws `Checked`",
                &[
                    "class A { void f() { try { new Object() { static { if (true) throw new l.Checked(); } }; } catch (¦l.Checked e) {} } }",
                ],
            ),
        ],
    );
}

#[test]
fn a_class_is_declared_wherever_its_expression_is() {
    let (_root, library) = class_files();
    for (body, count) in [
        ("if (false) { new Object() {}; }", 1),
        ("Object o = false ? new Object() {} : null;", 1),
        ("try { f(); } finally { new Object() {}; }", 1),
        (
            "Object[][] o = { { new Object() {} }, { new Object() {} } };",
            2,
        ),
        (
            "for (Object o = new Object() {}; o == null; o = new Object() {}) { }",
            2,
        ),
        ("assert new Object() {} != null : new Object() {};", 2),
        ("synchronized (new Object() {}) { }", 1),
        ("throw new RuntimeException() {};", 1),
        (
            "int x = new int[] { 1 }[new Object() { int g() { return 0; } }.g()];",
            1,
        ),
    ] {
        let program = format!("class A {{ void f() {{ {body} }} }}");
        assert_eq!(accept(&library, &program).len(), 1 + count, "{body}");
    }
}

#[test]
fn hidden_parameters_count_for_the_limit_of_parameters() {
    let (_root, library) = class_files();
    let program = |count: usize, method: &str| {
        let parameters: Vec<String> = (0..count).map(|it| format!("int p{it}")).collect();
        let arguments = vec!["0"; count].join(", ");
        let parameters = parameters.join(", ");
        format!(
            "class A {{ static class T {{ T({parameters}) {{}} }} {method} {{ new ¦T({arguments}) {{}}; }} }}"
        )
    };
    for accepted in [program(254, "static void f()"), program(253, "void f()")] {
        accept(&library, &accepted.replace('¦', ""));
    }
    refuse(
        &library,
        &[(
            CodegenError,
            "method requires more than 255 parameter slots",
            &[&program(254, "void f()")],
        )],
    );
    // The value of the qualifier counts too.
    let qualified = |method: &str| {
        let program = program(253, method);
        program
            .replace("static class T", "class T")
            .replace("new ¦T", "a.new ¦T")
    };
    accept(&library, &qualified("static void f(A a)").replace('¦', ""));
    refuse(
        &library,
        &[(
            CodegenError,
            "method requires more than 255 parameter slots",
            &[&qualified("void f(A a)")],
        )],
    );
}

#[test]
fn the_constructor_takes_the_qualifier_before_the_arguments() {
    let (_root, library) = class_files();
    let inner = "class O { O self() { return this; } class In { In(long a) {} In() {} } } class S extends O {}";
    for (program, name, expected) in [
        (
            "class A { static Object f(O o) { return o.new In() {}; } }",
            "A$1",
            "(LO;)V",
        ),
        (
            "class A { Object f(O o) { return o.new In(1) {}; } }",
            "A$1",
            "(LA;LO;J)V",
        ),
        (
            "class A { int q; Object f(O o, int p) { return o.new In(1) { int g() { return p + q; } }; } }",
            "A$1",
            "this$0 val$p (LA;LO;JI)V",
        ),
        // The type is the class around `In`, not that of the expression.
        (
            "class A { static Object f(S s) { return s.new In() {}; } }",
            "A$1",
            "(LO;)V",
        ),
        // The qualifier belongs to the code around the class.
        (
            "class A { Object f(O o) { return new O() { O self() { return o; } }.self().new In() {}; } }",
            "A$2",
            "(LA;LO;)V",
        ),
        (
            "class A { A(Object x) {} A(O o) { this(o.new In() {}); } }",
            "A$1",
            "(LO;)V",
        ),
        (
            "class A { Object f(O o) { return o.new In() { Object g() { return o.new In() {}; } }; } }",
            "A$1$1",
            "(LA$1;LO;)V",
        ),
    ] {
        let program = format!("{inner} {program}");
        let classes = accept(&library, &program);
        assert_eq!(hidden(&classes, name), expected, "{program}");
        assert_eq!(class(&classes, name).super_class, "O$In", "{program}");
    }
}

#[test]
fn a_qualifier_has_the_type_that_the_bodies_in_it_give() {
    let (_root, library) = class_files();
    // `Mk.self` returns an `A`, whose `In` is abstract, and the overriding method a `B`.
    let classes = "class A { abstract class In { abstract int g(); } class Mk { A self() { return null; } } } \
         class B extends A { class In { int h() { return 2; } } }";
    let accepted = [
        "new A().new Mk() { B self() { return null; } }.self().new In() { int z() { return h(); } }.z()",
        "new A().new Mk() { int x; }.x",
        "new A().new Mk() { int g() { return new A().new Mk() { int y; }.y; } }.g()",
        "new A().new Mk() { class C { int x; } int g() { return new C().x; } }.g()",
    ];
    for expression in accepted {
        let program = format!("{classes} class M {{ int f() {{ return {expression}; }} }}");
        accept(&library, &program);
    }
    // The class around the expression is the superclass, or the one around that.
    for program in [
        "class O { class In { Object f(O o) { return o.new In() {}; } } }",
        "class O { class In { Object f() { return O.this.new In() { Object g() { return O.this.new In() {}; } }; } } }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn an_anonymous_class_after_a_qualified_new_is_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`In` is static and takes no enclosing instance",
                &["class A { static class In {} Object f(A a) { return a.new ¦In() {}; } }"],
            ),
            (
                SemanticError,
                "`In` is final",
                &["class A { final class In {} Object f(A a) { return a.new ¦In() {}; } }"],
            ),
            (
                SemanticError,
                "duplicate field `x`",
                &["class A { class In {} Object f(A a) { return a.new In() { int x, ¦x; }; } }"],
            ),
            (
                SemanticError,
                "cannot find symbol `q`",
                &[
                    "class A { class In {} Object f(A a) { return a.new In() { int g() { return ¦q; } }; } }",
                    "class A { class In { In(int x) {} } Object f(A a) { return a.new In(¦q) {}; } }",
                    "class A { class In {} Object f(A a) { return ¦q.new In() {}; } }",
                    "class B { int g() { return ¦q; } } class A { class In {} Object f(A a) { return a.new In() { int g() { return r; } }; } }",
                    "class A { class In {} Object f(A a) { return a.new In() {}; } } class B { int g() { return ¦q; } }",
                    "class A { class In {} class B { Object g(A a) { return a.new In() {}; } int h() { return ¦q; } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "an anonymous class before the constructor call is unsupported",
                &[
                    "class A { class In {} A(Object o) {} A(A a) { Object o = a.new ¦In() {}; this(o); } }",
                ],
            ),
        ],
    );
}

/// The analysis reaches the superclass, the clauses, the members, the overriding, the arguments and
/// the body of such a class in this order, all of it where the expression is.
#[test]
fn the_first_error_that_the_analysis_reaches_counts() {
    let (_root, library) = class_files();
    let two = |first: &str, second: &str| {
        format!(
            "class A {{ class In {{ In() {{}} In(Object o) {{}} }} \
             Object f(A a) {{ return {first}; }} Object g(A a) {{ return {second}; }} }}"
        )
    };
    let program = |creation: &str| two(creation, "null");
    let clause = "class C extends ¦Gone {}";
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`In` is final",
                &[
                    "class A { final class In {} Object f(A a) { return a.new ¦In() { class C extends Gone {} }; } }",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `Gone`",
                &[&program(&format!("a.new In() {{ int x, x; {clause} }}"))],
            ),
            (
                SemanticError,
                "class `<anonymous In>.C` depends on itself through its supertypes",
                &[&program(
                    "a.new In() { class C extends ¦D {} class D extends C {} }",
                )],
            ),
            (
                SemanticError,
                "method `hashCode` has weaker access than the method of `java.lang.Object`",
                &[&program("a.new In(q) { int ¦hashCode() { return 0; } }")],
            ),
            (
                SemanticError,
                "duplicate field `y`",
                &[
                    &program("a.new In() { int hashCode() { return 0; } int y, ¦y; }"),
                    // The class of the argument comes after the one around it.
                    &program("a.new In(a.new In() { int x, x; }) { int y, ¦y; }"),
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `q`",
                &[
                    &program("a.new In(¦q) { int g() { return r; } }"),
                    &two("a.new In() { int x; }.x + ¦q", "a.new In() { int x, x; }"),
                ],
            ),
        ],
    );
}

#[test]
fn a_class_file_does_not_name_a_class_after_a_qualified_new() {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "W")
            .method(PUBLIC | STATIC, "run", "()V")
            .throws(&["A$1$Own"]),
        ClassSpec::new(PUBLIC, "R")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "m", "()LA$1$Own;"),
    ]);
    let library = root.library(&["d"]);
    let class = "class In {} Object f(A a) { return a.new In() { class Own extends RuntimeException {} }; }";
    for (program, user) in [
        (
            format!("class A {{ void g() {{ W.run(); }} {class} }}"),
            "W",
        ),
        (
            format!("class A {{ {class} void g() {{ W.run(); }} }}"),
            "W",
        ),
        (
            format!(
                "interface I {{ RuntimeException m(); }} class S extends R implements I {{}} class A {{ {class} }}"
            ),
            "R",
        ),
    ] {
        let reason = format!("{user}: the class file names A$1$Own, a local class of the source");
        assert_eq!(library_failure(&library, &program).1, reason, "{program}");
    }
}

#[test]
fn a_class_file_does_not_name_a_local_class_of_the_source() {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "X")
            .method(PUBLIC, "<init>", "()V")
            .extends("A$1"),
        ClassSpec::new(PUBLIC, "Y")
            .method(PUBLIC, "<init>", "()V")
            .extends("X"),
        ClassSpec::new(PUBLIC, "Z")
            .method(PUBLIC, "<init>", "()V")
            .extends("A$1L$M"),
        ClassSpec::new(PUBLIC, "W").field(PUBLIC, "f", "LA$1;"),
    ]);
    let library = root.library(&["d"]);
    let qualified = "class In {} static int h() { return 1; } Object f(A a) { return a.new In() { int x = h(); }; }";
    let first = "X: the class file names A$1, a local class of the source";
    for (members, user, reason) in [
        (qualified, "class B extends X {}", first),
        (qualified, "class B extends Y {}", first),
        (
            qualified,
            "class B { int g(Y y) { return y.hashCode(); } }",
            first,
        ),
        ("Object f = new Object() {};", "class B extends X {}", first),
        (
            "void f() { class L { class M {} } }",
            "class B extends Z {}",
            "Z: the class file names A$1L$M, a local class of the source",
        ),
        (
            "Object f = new Object() {}; Object g(W w) { return w; }",
            "",
            "W: the class file names A$1, a local class of the source",
        ),
    ] {
        let program = format!("class A {{ {members} }} {user}");
        assert_eq!(library_failure(&library, &program).1, reason, "{program}");
    }
    // The first class that `W$X` names as an outer one is `A$1`.
    let nested = PUBLIC | STATIC;
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "W")
            .method(PUBLIC, "<init>", "()V")
            .inner(nested, "W$X", Some("W"), Some("X")),
        ClassSpec::new(PUBLIC, "W$X")
            .method(PUBLIC, "<init>", "()V")
            .inner(nested, "W$X", Some("W"), Some("X"))
            .inner(nested, "W", Some("A$1"), Some("W")),
    ]);
    let program = "class A { class In {} Object f(A a) { return a.new In() { int x = hashCode(); void g() {} }; } } class Z extends W.X {}";
    let reason = "W$X: the class file names A$1, a local class of the source";
    assert_eq!(library_failure(&root.library(&["d"]), program).1, reason);
    // The class file is no part of the program.
    accept(&library, &format!("class A {{ {qualified} }}"));
}

/// Each place of a declaration can have the name of a class.
#[test]
fn a_class_file_names_no_local_class_in_any_declaration() {
    let interface = PUBLIC | INTERFACE | ABSTRACT;
    let object = "Ljava/lang/Object;";
    let list = "Ljava/util/List;";
    let named = || ClassSpec::new(interface, "N");
    let method = |result: &str| named().method(PUBLIC | ABSTRACT, "m", result);
    for class in [
        named().implements(&["A$1L"]),
        named().permits(&["A$1L"]),
        named().signed(&format!("<T:LA$1L;>{object}")),
        named()
            .implements(&["java/util/List"])
            .signed(&format!("{object}Ljava/util/List<LA$1L;>;")),
        named().field(PUBLIC | STATIC | FINAL, "f", "[LA$1L;"),
        named()
            .field(PUBLIC | STATIC | FINAL, "f", list)
            .signed("Ljava/util/List<-[LA$1L;>;"),
        method("()LA$1L;"),
        method("(LA$1L;)V"),
        method("()V").throws(&["A$1L"]),
        method(&format!("({list})V")).signed("(Ljava/util/List<+LA$1L;>;)V"),
        method("()V").signed("<T:LA$1L;>()V"),
        named().method(PUBLIC | SYNTHETIC | ABSTRACT, "m", "()LA$1L;"),
        named().field(PUBLIC | STATIC | FINAL | SYNTHETIC, "f", "LA$1L;"),
        method("()LA$1L$M;"),
    ] {
        let root = Root::with(&[class]);
        let library = root.library(&["d"]);
        let user = "int g(N n) { return n.hashCode(); }";
        let program = format!("class A {{ void f() {{ class L {{ class M {{ }} }} }} {user} }}");
        let reason = library_failure(&library, &program).1;
        assert!(
            reason.starts_with("N: the class file names A$1L"),
            "{reason}"
        );
    }
    // Another class of the source can have a name of this form.
    let root = Root::with(&[method("()LA$1L;")]);
    let library = root.library(&["d"]);
    accept(
        &library,
        "class A { A$1L g(N n) { return n.m(); } } class A$1L { }",
    );
}
