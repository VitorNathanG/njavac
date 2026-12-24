//! The member classes of source classes.

use super::class_path::{Root, compile};
use super::inheritance::{accept, bridges, method, refuse};
use super::library_rules::references_of;
use super::{CompiledClass, DecodedFullClass, decode_full_class};
use crate::diagnostic::DiagnosticCode::{
    ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PRIVATE, PROTECTED, PUBLIC, STATIC, Value,
    library_of_file,
};

fn class_files() -> (Root, Library) {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "l/Base")
            .method(PUBLIC, "<init>", "()V")
            .field(PROTECTED, "f", "I")
            .field(PROTECTED | STATIC, "s", "I")
            .method(PROTECTED, "m", "(I)V")
            .method(PUBLIC, "m", "(J)V")
            .method(PROTECTED | STATIC, "sm", "()V")
            .method(PROTECTED, "<init>", "(I)V")
            .field(PROTECTED | STATIC | FINAL, "K", "I")
            .constant(Value::Int(3)),
        ClassSpec::new(0, "p/A$B").method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "q/A$B").method(PUBLIC, "<init>", "()V"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

fn compiled(library: &Library, source: &str) -> Vec<CompiledClass> {
    let units = compile(library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    units.into_iter().flat_map(|unit| unit.classes).collect()
}

fn class<'c>(classes: &'c [DecodedFullClass], name: &str) -> &'c DecodedFullClass {
    let mut classes = classes.iter();
    classes.find(|it| it.this_class == name).expect(name)
}

/// The class of the only object that the method `f` of `name` creates.
fn created(classes: &[DecodedFullClass], name: &str) -> String {
    let calls = references_of(class(classes, name));
    let mut created = calls.iter().filter_map(|it| {
        let call = it.strip_prefix("special ")?;
        call.split_once(".<init>").map(|(class, _)| class)
    });
    created.next().expect("an object is created").to_owned()
}

/// The nested classes in the class file of `name` in the test below.
fn listed(name: &str) -> Vec<&str> {
    match name {
        "r/A" => vec![
            "r/A$Z",
            "r/A$Z$Deep",
            "r/A$P",
            "r/A$Q",
            "r/A$F",
            "r/A$F$In",
            "r/A$S",
        ],
        "r/A$Z" | "r/A$Z$Deep" => vec!["r/A$Z", "r/A$Z$Deep"],
        "r/A$F" | "r/A$F$In" => vec!["r/A$F", "r/A$F$In"],
        other => vec![other],
    }
}

#[test]
fn member_classes_have_their_names_flags_and_attributes() {
    let (_root, library) = class_files();
    let source = "package r; public class A { static class Z { static class Deep {} } private static class P {} \
         protected static final class Q {} public interface F { class In {} } \
         static abstract class S {} }";
    let classes = compiled(&library, source);
    let interface = INTERFACE | ABSTRACT;
    let expected = [
        ("r/A", PUBLIC, None),
        ("r/A$Z", 0, Some(STATIC)),
        ("r/A$Z$Deep", 0, Some(STATIC)),
        ("r/A$P", 0, Some(PRIVATE | STATIC)),
        ("r/A$Q", PUBLIC | FINAL, Some(PROTECTED | STATIC | FINAL)),
        (
            "r/A$F",
            PUBLIC | interface,
            Some(PUBLIC | STATIC | interface),
        ),
        ("r/A$F$In", PUBLIC, Some(PUBLIC | STATIC)),
        ("r/A$S", ABSTRACT, Some(STATIC | ABSTRACT)),
    ];
    assert_eq!(classes.len(), expected.len());
    let acc_super = 0x0020;
    for (class, (name, flags, declared)) in classes.iter().zip(expected) {
        assert_eq!(class.binary_name.replace('.', "/"), name);
        let decoded = decode_full_class(&class.bytes);
        assert_eq!(decoded.this_class, name);
        assert_eq!(decoded.access_flags & !acc_super, flags, "{name}");
        let file = library_of_file(name, class.bytes.clone());
        let record = file.find(name).unwrap().unwrap();
        let own = record.own_inner_class();
        assert_eq!(own.map(|it| it.flags), declared, "{name}");
        let entries = record.inner_classes.iter();
        let entries: Vec<&str> = entries.map(|it| it.class.as_str()).collect();
        assert_eq!(entries, listed(name), "{name}");
        let (outer, simple) = name.rsplit_once('$').unzip();
        assert_eq!(own.and_then(|it| it.outer.as_deref()), outer, "{name}");
        assert_eq!(own.and_then(|it| it.name.as_deref()), simple, "{name}");
        let is_host = name == "r/A";
        let members = listed("r/A");
        assert_eq!(decoded.nest_host.as_deref(), (!is_host).then_some("r/A"));
        assert_eq!(decoded.nest_members, if is_host { members } else { vec![] });
    }
    let flags_of = |name: &str| {
        let class = classes.iter().find(|it| it.binary_name == name).unwrap();
        method(&decode_full_class(&class.bytes), "<init>", "()V").access_flags
    };
    for (name, flags) in [
        ("r.A$Z", 0),
        ("r.A$P", PRIVATE),
        ("r.A$Q", PROTECTED),
        ("r.A$F$In", PUBLIC),
    ] {
        assert_eq!(flags_of(name), flags, "{name}");
    }
}

#[test]
fn a_class_file_lists_only_the_nested_classes_that_concern_it() {
    let (_root, library) = class_files();
    let source = "package r; class A { static class B {} static class C { Object f() { return new D.E(); } } } \
         class D { static class E {} static class G {} } class H {}";
    let expected: [(&str, &[&str]); 7] = [
        ("r/A", &["r/A$B", "r/A$C"]),
        ("r/A$B", &["r/A$B"]),
        ("r/A$C", &["r/A$C", "r/D$E"]),
        ("r/D", &["r/D$E", "r/D$G"]),
        ("r/D$E", &["r/D$E"]),
        ("r/D$G", &["r/D$G"]),
        ("r/H", &[]),
    ];
    let classes = compiled(&library, source);
    assert_eq!(classes.len(), expected.len());
    for (class, (name, listed)) in classes.into_iter().zip(expected) {
        assert_eq!(class.binary_name.replace('.', "/"), name);
        let file = library_of_file(name, class.bytes);
        let record = file.find(name).unwrap().unwrap();
        let entries = record.inner_classes.iter();
        let entries: Vec<&str> = entries.map(|it| it.class.as_str()).collect();
        assert_eq!(entries, listed, "{name}");
    }
}

#[test]
fn an_older_class_file_does_not_change_the_entries() {
    let older = |class: ClassSpec| {
        let class = class.inner(STATIC | FINAL, "r/A$B", Some("r/A"), Some("B"));
        class.inner(PUBLIC | STATIC, "r/A$B$C", Some("r/A$B"), Some("C"))
    };
    let root = Root::with(&[
        older(ClassSpec::new(PUBLIC, "r/A")),
        older(ClassSpec::new(FINAL, "r/A$B")),
        older(ClassSpec::new(PUBLIC, "r/A$B$C")).method(PUBLIC, "g", "()V"),
        older(ClassSpec::new(PUBLIC, "r/X")).method(PUBLIC | STATIC, "make", "()Lr/A$B$C;"),
    ]);
    let library = root.library(&["d"]);
    let source = "package r; public class A { protected static class B { static class D {} } void f() { X.make().g(); } }";
    let b = ("r/A$B", PROTECTED | STATIC);
    let d = ("r/A$B$D", STATIC);
    let expected = [
        ("r/A", vec![b, d, ("r/A$B$C", PUBLIC | STATIC)]),
        ("r/A$B", vec![b, d]),
        ("r/A$B$D", vec![b, d]),
    ];
    let classes = compiled(&library, source);
    assert_eq!(classes.len(), expected.len());
    for (class, (name, expected)) in classes.into_iter().zip(expected) {
        let file = library_of_file(name, class.bytes);
        let record = file.find(name).unwrap().unwrap();
        let entries = record.inner_classes.iter();
        let entries: Vec<_> = entries.map(|it| (it.class.as_str(), it.flags)).collect();
        assert_eq!(entries, expected, "{name}");
    }
    // Here `A$B` is a top-level class.
    let source = "package r; class A$B { void f() { X.make().g(); } }";
    let class = compiled(&library, source).remove(0);
    let file = library_of_file("r/A$B", class.bytes);
    let record = file.find("r/A$B").unwrap().unwrap();
    assert!(record.own_inner_class().is_none());
}

#[test]
fn declarations_are_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "duplicate class `A.A`",
                &["class A { static class ¦A {} }"],
            ),
            (
                SemanticError,
                "duplicate class `A.B.A`",
                &["class A { static class B { static class ¦A {} } }"],
            ),
            (
                SemanticError,
                "duplicate class `A.B`",
                &["class A { static class B {} interface ¦B {} }"],
            ),
            (
                SemanticError,
                "duplicate class `A$B`",
                &["class A { static class B {} } class ¦A$B {}"],
            ),
            (
                SemanticError,
                "duplicate class `A.B.C`",
                &["class A { static class B$C {} static class B { static class ¦C {} } }"],
            ),
            (
                ParseError,
                "repeated modifier `static`",
                &["class A { static ¦static class B {} }"],
            ),
            (
                ParseError,
                "conflicting access modifier `private`",
                &["class A { public ¦private static class B {} }"],
            ),
            (
                ParseError,
                "modifier `private` not allowed on class",
                &["interface I { ¦private class B {} }", "¦private class A {}"],
            ),
            (
                ParseError,
                "modifier `protected` not allowed on interface",
                &["interface I { ¦protected interface B {} }"],
            ),
            (
                ParseError,
                "modifier `final` not allowed on interface",
                &["class A { ¦final interface B {} }"],
            ),
            (
                ParseError,
                "modifier `synchronized` not allowed on class",
                &["class A { static ¦synchronized class B {} }"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `final`",
                &["class A { static abstract ¦final class B {} }"],
            ),
            (
                UnsupportedSyntax,
                "a member class without `static` is unsupported",
                &[
                    "class A { ¦class B {} }",
                    "class A { static class B { private ¦class C {} } }",
                ],
            ),
            (
                UnsupportedSyntax,
                "`sealed`, `non-sealed`, and `strictfp` types are unsupported",
                &[
                    "class A { static ¦sealed class B permits C {} }",
                    "class A { static ¦non-sealed class B extends C {} }",
                    "class A { static ¦strictfp class B {} }",
                ],
            ),
            (
                SemanticError,
                "class `A` depends on itself through its supertypes",
                &[
                    "class A extends ¦A.B { static class B {} }",
                    "class A implements ¦A.I { interface I {} }",
                    "class A extends ¦C.D {} class C { static class D extends A {} }",
                ],
            ),
            (
                SemanticError,
                "class `r.A` depends on itself through its supertypes",
                &["package r; import r.A.B; class A extends ¦B { static class B {} }"],
            ),
            (
                SemanticError,
                "class `A.B` depends on itself through its supertypes",
                &["class A { static class B extends ¦C {} static class C extends B {} }"],
            ),
        ],
    );
}

#[test]
fn a_type_name_selects_the_innermost_class_in_scope() {
    let (_root, library) = class_files();
    let new_x = "Object f() { return new X(); }";
    for (program, name, expected) in [
        // Declared ones come before inherited ones, and those before outer ones.
        (
            format!("class P {{ static class X {{}} }} class A {{ static class X {{}} static class B extends P {{ static class X {{}} {new_x} }} }}"),
            "A$B",
            "A$B$X",
        ),
        (
            format!("class P {{ static class X {{}} }} class A {{ static class X {{}} static class B extends P {{ {new_x} }} }}"),
            "A$B",
            "P$X",
        ),
        (
            format!("class P {{ private static class X {{}} }} class A {{ static class X {{}} static class B extends P {{ {new_x} }} }}"),
            "A$B",
            "A$X",
        ),
        (
            format!("class P {{ static class X {{}} }} class X {{}} class A extends P {{ static class B {{ {new_x} }} }}"),
            "A$B",
            "P$X",
        ),
        // A member class shadows the classes of imports and packages in its scope only.
        (
            format!("import java.util.Date; class A {{ static class Date {{}} Object f() {{ return new Date(); }} }} class C {{ {new_x} }} class X {{}}"),
            "A",
            "A$Date",
        ),
        (
            "class A { static class Object {} static class B { java.lang.Object f() { return new Object(); } } }".into(),
            "A$B",
            "A$Object",
        ),
        (
            "class B {} class A { static class B {} } class C { Object f() { return new B(); } }".into(),
            "C",
            "B",
        ),
        // The binary name of a member class is no name.
        (
            "package p; class C { static class D {} } | package p; import q.*; class U { Object f() { return new C.D(); } }".into(),
            "p/U",
            "p/C$D",
        ),
        (
            "package r; class A { static class B {} } | package r; import q.*; class U { Object f() { return new A$B(); } }".into(),
            "r/U",
            "q/A$B",
        ),
    ] {
        assert_eq!(created(&accept(&library, &program), name), expected, "{program}");
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find symbol `A$B`",
                &[
                    "class A { static class B {} } class U { ¦A$B b; }",
                    "class A { static class B {} } class U { Object o = new ¦A$B(); }",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `r.A$B`",
                &["package r; class A { static class B {} } | import r.¦A$B; class U {}"],
            ),
            (
                SemanticError,
                "reference to `X` is ambiguous",
                &[
                    "class P { static class X {} } interface I { class X {} } class A { static class X {} static class B extends P implements I { ¦X x; } }",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `B`",
                &[
                    "class A { private static class B {} } class C { A.¦B b; }",
                    "class A { static class B {} } class C { ¦B b; }",
                    "package r; public class A { static class B {} } | package t; import r.A.¦B; class U {}",
                ],
            ),
        ],
    );
}

#[test]
fn a_class_file_with_the_binary_name_of_a_member_class_is_refused() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                "`A$B` is a class file with the binary name of a member class of the source",
                &[
                    "package p; class A { static class B {} } class U { ¦A$B b; }",
                    "package p; class A { static class B {} } class U { Object o = new ¦A$B(); }",
                    "package p; class A { static class B {} } class U extends ¦A$B {}",
                ],
            ),
            (
                UnsupportedSemantic,
                "`p.A$B` is a class file with the binary name of a member class of the source",
                &[
                    "package p; class A { static class B {} } | package p; import p.¦A$B; class U {}",
                ],
            ),
        ],
    );
    let program =
        "package p; class A { static class B {} } class U { Object f() { return new A.B(); } }";
    assert_eq!(created(&accept(&library, program), "p/U"), "p/A$B");
}

#[test]
fn imports_give_member_classes_of_the_source() {
    let (_root, library) = class_files();
    let declaring = "package r; public class A { public static class B { public static class C {} public static int k; } }";
    let subclass = "package s; public class D extends r.A {}";
    let inherited = "package t; import s.D.*; class U { Object f() { return new B(); } }";
    let classes = accept(&library, &format!("{declaring} | {subclass} | {inherited}"));
    assert_eq!(created(&classes, "t/U"), "r/A$B");
    for (import, name) in [
        ("r.A.B", "B"),
        ("r.A.*", "B"),
        ("static r.A.B", "B"),
        ("static r.A.*", "B"),
        ("r.A.B.C", "C"),
        ("r.A.B.*", "C"),
        ("r.A", "A.B.C"),
    ] {
        let user = format!(
            "package t; import {import}; class U {{ Object f() {{ return new {name}(); }} }}"
        );
        let expected = if name == "B" { "r/A$B" } else { "r/A$B$C" };
        let classes = accept(&library, &format!("{declaring} | {user}"));
        assert_eq!(created(&classes, "t/U"), expected, "{import}");
    }
    let shared = "package r; public class A { public static class N {} } | package s; public class B { public static class N {} }";
    let conflicting = format!("{shared} | import static r.A.N; import static s.B.¦N; class U {{}}");
    refuse(
        &library,
        &[(
            SemanticError,
            "this file imports another class `N`",
            &[&conflicting],
        )],
    );
}

#[test]
fn simple_names_of_variables_and_methods_search_the_enclosing_classes() {
    let (_root, library) = class_files();
    for (program, name, expected) in [
        (
            "class A { static int x; static class B { int f() { return x; } } }",
            "A$B",
            "getstatic A.x:I",
        ),
        // The class of which it is a member is named, not the one that declares it.
        (
            "class P { static int x; } class A extends P { static class B { int f() { return x; } } }",
            "A$B",
            "getstatic A.x:I",
        ),
        (
            "class P { static int x; } class A { static int x; static class B extends P { int f() { return x; } } }",
            "A$B",
            "getstatic A$B.x:I",
        ),
        (
            "class P { private int x; } class A { static int x; static class B extends P { int f() { return x; } } }",
            "A$B",
            "getstatic A.x:I",
        ),
        (
            "class A { static void m() {} static class B { void f() { m(); } } }",
            "A$B",
            "static A.m:()V",
        ),
        (
            "class P { static void m() {} } class A extends P { static class B { void f() { m(); } } }",
            "A$B",
            "static A.m:()V",
        ),
        (
            "class P { private void m() {} } class A { static void m() {} static class B extends P { void f() { m(); } } }",
            "A$B",
            "static A.m:()V",
        ),
        (
            "import static java.lang.Math.*; class A { static int abs(int x) { return x; } static class B { int f() { return abs(1) + max(1, 2); } } }",
            "A$B",
            "static A.abs:(I)I, static java/lang/Math.max:(II)I",
        ),
        // An interface has only the public methods of `Object`.
        (
            "class A { static void clone(int x) {} interface B { default void f() { clone(1); } } }",
            "A$B",
            "static A.clone:(I)V",
        ),
        // A variable obscures a nearer class.
        (
            "class O { int k; } class A { static O X; static class B { static class X { static int k; } int f() { return X.k; } } }",
            "A$B",
            "getstatic A.X:LO;, getfield O.k:I",
        ),
        (
            "class O { int k; } class P { static O X; } class A extends P { static class B { static class X { static int k; } int f() { return X.k; } } }",
            "A$B",
            "getstatic A.X:LO;, getfield O.k:I",
        ),
        (
            "package r; public class O { public int k; public static O X; } | import static r.O.X; class A { static class B { static class X { static int k; } int f() { return X.k; } } }",
            "A$B",
            "getstatic r/O.X:Lr/O;, getfield r/O.k:I",
        ),
    ] {
        let classes = accept(&library, program);
        assert_eq!(
            references_of(class(&classes, name)).join(", "),
            expected,
            "{program}"
        );
    }
    refuse(
        &library,
        &[
            // Not even an unsupported use of a protected member.
            (
                SemanticError,
                "non-static field `f` cannot be referenced from a static context",
                &["class S extends l.Base { static class N { int f() { return ¦f; } } }"],
            ),
            (
                SemanticError,
                "non-static method `m` cannot be referenced from a static context",
                &["class S extends l.Base { static class N { void f() { ¦m(1); } } }"],
            ),
            // Messages have the names of the source.
            (
                SemanticError,
                "class `C` does not implement the abstract method `m` of `A.I`",
                &["class A { interface I { void m(); } static class ¦C implements I {} }"],
            ),
            (
                SemanticError,
                "method `clone` has protected access in `java.lang.Object`",
                &[
                    "interface I { static Object f(C c) throws CloneNotSupportedException { return c.¦clone(); } } class C implements I {}",
                ],
            ),
            (
                SemanticError,
                "non-static field `x` cannot be referenced from a static context",
                &[
                    "class A { int x; static class B { int f() { return ¦x; } } }",
                    "class A { private int x; static class B extends A { int f() { return ¦x; } } }",
                ],
            ),
            (
                SemanticError,
                "non-static method `m` cannot be referenced from a static context",
                &["class A { void m() {} static class B { void f() { ¦m(); } } }"],
            ),
            (
                SemanticError,
                "reference to `x` is ambiguous",
                &[
                    "interface I { int x = 1; } interface J { int x = 2; } class A { static int x; static class B implements I, J { int f() { return ¦x; } } }",
                ],
            ),
            // The first class with a method of the name is searched, whatever its parameters are.
            (
                SemanticError,
                "cannot find method `m` with 1 argument(s)",
                &[
                    "class A { static void m(int x) {} static class B { void m() {} void f() { ¦m(1); } } }",
                ],
            ),
            (
                SemanticError,
                "cannot find method `equals` with 2 argument(s)",
                &[
                    "class A { static boolean equals(int a, int b) { return true; } static class B { void f() { ¦equals(1, 2); } } }",
                ],
            ),
        ],
    );
}

#[test]
fn a_nest_shares_its_private_members() {
    let (_root, library) = class_files();
    let program = "class A { private int x; private void m() {} private static void s() {} private A() {} \
         private A(int a) {} A(long a) {} interface I { private void p() {} } \
         static class B { private void o(int a) {} void o(long a) {} \
         void f(A a, I i, B b) { a.x = 1; a.m(); s(); i.p(); b.o(1); new A(1); } } \
         static class C extends A { void f() { super.x = 1; super.m(); ((A) this).m(); } } }";
    let classes = accept(&library, program);
    assert_eq!(
        references_of(class(&classes, "A$B")),
        [
            "putfield A.x:I",
            "virtual A.m:()V",
            "static A.s:()V",
            "interface A$I.p:()V",
            "virtual A$B.o:(I)V",
            "special A.<init>:(I)V",
        ]
    );
    assert_eq!(
        references_of(class(&classes, "A$C")),
        ["putfield A.x:I", "special A.m:()V", "virtual A.m:()V",]
    );
    let program = "interface I { private int p() { return 1; } class C implements I { int f() { return I.super.p(); } } }";
    let classes = accept(&library, program);
    assert_eq!(
        references_of(class(&classes, "I$C")),
        ["special interface I.p:()I"]
    );
    accept(
        &library,
        "class A { private static class P {} static class B extends P {} }",
    );
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find symbol `x`",
                &[
                    "class A { private int x; static class B extends A {} int f(B b) { return b.¦x; } }",
                ],
            ),
            // The name alone makes no member class.
            (
                SemanticError,
                "field `x` has private access in `A`",
                &["class A { private static int x; } class A$X { int f() { return A.¦x; } }"],
            ),
            (
                SemanticError,
                "field `x` has private access in `A.B`",
                &[
                    "class A { static class B { private int x; } } class C { int f(A.B b) { return b.¦x; } }",
                ],
            ),
            (
                SemanticError,
                "cannot select `x` from a value of type `A.B`, which is not public in its package",
                &[
                    "class A { private static class B { public int x; } static B b() { return null; } } class C { int f() { return A.b().¦x; } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "a call of method `m` of an interface beside one of a superclass that is not inherited or accessible is unsupported",
                &[
                    "class T { static class P { private void m() {} } interface I { default void m() {} } static class B extends P implements I {} void f(B b) { b.¦m(); } }",
                ],
            ),
        ],
    );
}

#[test]
fn protected_access_of_an_enclosing_class_alone_is_unsupported() {
    let (_root, library) = class_files();
    let field = "the use of the protected field `f` of another package, which only an enclosing class permits, is unsupported";
    let static_field = "the use of the protected field `s` of another package, which only an enclosing class permits, is unsupported";
    let called = "the use of the protected method `m` of another package, which only an enclosing class permits, is unsupported";
    let static_method = "the use of the protected method `sm` of another package, which only an enclosing class permits, is unsupported";
    let cloned = "the use of the protected method `clone` of another package, which only an enclosing class permits, is unsupported";
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                called,
                &[
                    "class S extends l.Base { static class N extends l.Base { void f(S s) { s.¦m(1); } } }",
                    "class S extends l.Base { static class N { void f(S s) { s.¦m(1); } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                field,
                &[
                    "class S extends l.Base { static class N extends l.Base { int f(S s) { return s.¦f; } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                static_field,
                &["class S extends l.Base { static class N { int f() { return ¦s; } } }"],
            ),
            (
                UnsupportedSemantic,
                static_method,
                &["class S extends l.Base { static class N { void f() { ¦sm(); } } }"],
            ),
            (
                UnsupportedSemantic,
                cloned,
                &[
                    "class S { static class N { Object f(S s) throws CloneNotSupportedException { return s.¦clone(); } } }",
                ],
            ),
        ],
    );
    // A constant needs no reference, and only `super` can call a protected constructor.
    accept(
        &library,
        "class S extends l.Base { static class N { int f() { return K; } } }",
    );
    refuse(
        &library,
        &[(
            SemanticError,
            "constructor `Base` has protected access in `l.Base`",
            &[
                "class S extends l.Base { static class N { Object f() { return new l.¦Base(1); } } }",
            ],
        )],
    );
    let program = "class S extends l.Base { static class N extends l.Base { void f(N n) { n.m(1); n.f = s; } } }";
    let classes = accept(&library, program);
    assert_eq!(
        references_of(class(&classes, "S$N")),
        [
            "virtual S$N.m:(I)V",
            "getstatic S$N.s:I",
            "putfield S$N.f:I"
        ]
    );
}

#[test]
fn a_final_field_is_assigned_only_by_its_own_class() {
    let (_root, library) = class_files();
    for program in [
        "class A { static final int X; static { X = 1; } static class B { int f() { return X; } } }",
        "class A { static class B { static int y = X; } static int X = 1; }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot assign a value to final variable `X`",
            &[
                "class A { static final int X; static { X = 1; } static class B { static { ¦X = 2; } } }",
            ],
        )],
    );
}

#[test]
fn an_assertion_asks_for_the_status_of_the_top_level_class() {
    let (_root, library) = class_files();
    let program =
        "class A { static class B { static class C { void f(int x) { assert x > 0; } } } }";
    let classes = accept(&library, program);
    let class = class(&classes, "A$B$C");
    let code = &method(class, "<clinit>", "()V").code;
    let [0x12, index, ..] = code[..] else {
        panic!("a class literal comes first: {code:?}");
    };
    assert_eq!(class.pool.class_name(u16::from(index)), "A");
    assert!(
        class
            .fields
            .iter()
            .any(|it| it.name == "$assertionsDisabled")
    );
}

#[test]
fn only_a_public_declaration_has_access_bridges() {
    let (_root, library) = class_files();
    let program = "class A { static class P { public void m() {} } public static class B extends P {} \
         protected static class C extends P {} } interface I { class D extends A.P {} }";
    let classes = accept(&library, program);
    assert_eq!(bridges(class(&classes, "A$B")).len(), 1);
    assert_eq!(bridges(class(&classes, "A$C")).len(), 0);
    assert_eq!(bridges(class(&classes, "I$D")).len(), 1);
}

#[test]
fn supertypes_of_member_classes_are_found_in_every_order() {
    let (_root, library) = class_files();
    let files = [
        "package r; import static r.X.*; public class O extends Thread { static class In extends Foo {} }",
        "package r; class X extends O.In {}",
        "package r; class Foo {}",
    ];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let program = order.map(|it| files[it]).join(" | ");
        let classes = accept(&library, &program);
        for (name, superclass) in [
            ("r/O", "java/lang/Thread"),
            ("r/O$In", "r/Foo"),
            ("r/X", "r/O$In"),
        ] {
            assert_eq!(class(&classes, name).super_class, superclass, "{program}");
        }
    }
    // Nor does the content of the class files depend on the order.
    let first = "package r; class C { static class N {} }";
    let second = "package r; class A { static class N {} Object f() { return new C.N(); } }";
    let bytes = |sources: [&str; 2]| {
        let units = compile(&library, &sources).unwrap();
        let classes = units.into_iter().flat_map(|unit| unit.classes);
        let mut classes: Vec<_> = classes.map(|it| (it.binary_name, it.bytes)).collect();
        classes.sort();
        classes
    };
    assert_eq!(bytes([first, second]), bytes([second, first]));
    // The body of `M` is nearer than that of `A`, also with what it inherits.
    let program = "class A { static class M extends B { static class Q extends N {} } static class N {} } class B { static class N {} }";
    let classes = accept(&library, program);
    assert_eq!(class(&classes, "A$M$Q").super_class, "B$N");
}
