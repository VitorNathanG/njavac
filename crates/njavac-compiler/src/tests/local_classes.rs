//! Classes and interfaces that code declares, and the variables around them.

use super::DecodedFullClass;
use super::class_path::compile;
use super::inheritance::{accept, method, refuse};
use super::library_rules::{method_references, references_of};
use crate::diagnostic::DiagnosticCode::{
    CodegenError, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::class_files::Root;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, library_of_file,
    source_error,
};

const MANDATED: u16 = 0x8000;

fn class_files() -> (Root, Library) {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "l/Taken")
            .method(PUBLIC, "<init>", "()V")
            .field(PROTECTED, "val$p", "I"),
        ClassSpec::new(0, "A$1X").method(PUBLIC, "<init>", "()V"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

fn class<'c>(classes: &'c [DecodedFullClass], name: &str) -> &'c DecodedFullClass {
    let mut classes = classes.iter();
    classes.find(|it| it.this_class == name).expect(name)
}

/// The fields for captured variables, and the descriptors of the constructors.
fn captured(classes: &[DecodedFullClass], name: &str) -> String {
    let class = class(classes, name);
    let fields = class.fields.iter().filter(|it| {
        let is_synthetic = it.access_flags & SYNTHETIC != 0;
        if is_synthetic {
            assert_eq!(it.access_flags, FINAL | SYNTHETIC, "{}", it.name);
        }
        is_synthetic && it.name.starts_with("val$")
    });
    let fields = fields.map(|it| format!("{}:{}", it.name, it.descriptor));
    let constructors = class.methods.iter().filter(|it| it.name == "<init>");
    let constructors = constructors.map(|it| it.descriptor.clone());
    fields.chain(constructors).collect::<Vec<_>>().join(" ")
}

#[test]
fn local_classes_have_numbered_names_and_name_their_method() {
    let (_root, library) = class_files();
    let source = "package r; class A { \
         A(int other) {} A(long q) { class C { C(int x) { class D {} } } } \
         static int s; { class X {} } static { class X {} } \
         static final void f(int p) { abstract class X { int g() { return p; } } \
             { final class Y {} } { class Y { class M {} } } interface I { class N {} } } }";
    let units = compile(&library, &[source]).unwrap();
    let interface = INTERFACE | ABSTRACT;
    let own = |name: &'static str| Some(name.to_owned());
    let expected = [
        ("r/A", None, 0),
        ("r/A$1C", Some(("r/A", own("<init>(J)V"))), 0),
        ("r/A$1C$1D", Some(("r/A$1C", own("<init>(Lr/A;I)V"))), 0),
        ("r/A$1X", Some(("r/A", None)), 0),
        ("r/A$2X", Some(("r/A", None)), 0),
        ("r/A$3X", Some(("r/A", own("f(I)V"))), ABSTRACT),
        ("r/A$1Y", Some(("r/A", own("f(I)V"))), FINAL),
        ("r/A$2Y", Some(("r/A", own("f(I)V"))), 0),
        ("r/A$2Y$M", None, 0),
        ("r/A$1I", Some(("r/A", own("f(I)V"))), STATIC | interface),
        ("r/A$1I$N", None, PUBLIC | STATIC),
    ];
    let classes = &units[0].classes;
    assert_eq!(classes.len(), expected.len());
    let names: Vec<&str> = expected.iter().map(|it| it.0).collect();
    for (class, (name, place, flags)) in classes.iter().zip(expected) {
        let decoded = super::decode_full_class(&class.bytes);
        assert_eq!(decoded.this_class, name);
        let place = place.map(|(class, method)| (class.to_owned(), method));
        assert_eq!(decoded.enclosing_method, place, "{name}");
        if name == "r/A" {
            assert_eq!(decoded.nest_members, names[1..]);
            continue;
        }
        assert_eq!(decoded.nest_host.as_deref(), Some("r/A"), "{name}");
        let file = library_of_file(name, class.bytes.clone());
        let record = file.find(name).unwrap().unwrap();
        let entry = record.own_inner_class().unwrap();
        assert_eq!(entry.flags, flags, "{name}");
        let (outer, last) = name.rsplit_once('$').unwrap();
        let is_member = decoded.enclosing_method.is_none();
        assert_eq!(entry.outer.as_deref(), is_member.then_some(outer), "{name}");
        let simple = last.trim_start_matches(|it: char| it.is_ascii_digit());
        assert_eq!(entry.name.as_deref(), Some(simple));
    }
}

#[test]
fn class_names_have_characters_outside_ascii() {
    // The declaration has a character that the name of the file leaves out.
    let source = "public class Caf\u{200b}\u{e9} { class \u{540d} { } \
                  void f() { class \u{3a9} { } new Object() { }; } }";
    let (_root, library) = class_files();
    let classes = crate::compile(source, "Caf\u{e9}.java", &library).unwrap();
    let names: Vec<_> = classes
        .iter()
        .map(|it| super::decode_full_class(&it.bytes).this_class)
        .collect();
    let expected = ["", "$\u{540d}", "$1\u{3a9}", "$1"].map(|it| format!("Caf\u{e9}{it}"));
    assert_eq!(names, expected);
}

#[test]
fn a_class_file_lists_the_local_classes_in_its_code() {
    let (_root, library) = class_files();
    let source = "package r; class A { static class B { void f() { class X { class M {} } } } void f(B b) {} }";
    let units = compile(&library, &[source]).unwrap();
    let listed = |name: &str| {
        let mut classes = units[0].classes.iter();
        let class = classes.find(|it| it.binary_name == name).unwrap();
        let name = name.replace('.', "/");
        let file = library_of_file(&name, class.bytes.clone());
        let record = file.find(&name).unwrap().unwrap();
        let entries = record.inner_classes.iter().map(|it| it.class.clone());
        entries.collect::<Vec<_>>().join(" ")
    };
    // The JVM requires the entry in the class around the local one.
    assert_eq!(listed("r.A$B"), "r/A$B r/A$B$1X");
    assert_eq!(listed("r.A$B$1X"), "r/A$B r/A$B$1X r/A$B$1X$M");
    assert_eq!(listed("r.A$B$1X$M"), "r/A$B r/A$B$1X r/A$B$1X$M");
}

#[test]
fn a_number_skips_the_names_of_other_source_classes_only() {
    let (_root, library) = class_files();
    let names = |program: &str| {
        let classes = accept(&library, program);
        let names: Vec<String> = classes.into_iter().map(|it| it.this_class).collect();
        names.join(" ")
    };
    // The class path has a class file `A$1X`.
    assert_eq!(names("class A { void f() { class X {} } }"), "A A$1X");
    assert_eq!(
        names("class A { void f() { class X {} { class Y {} } } } class A$1X {}"),
        "A A$2X A$1Y A$1X"
    );
    assert_eq!(
        names("class A { class B$1X {} } class A$B { void f() { class X {} } }"),
        "A A$B$1X A$B A$B$2X"
    );
    assert_eq!(
        names("class A { void f() { class X$M {} } } class A$1X { class M {} }"),
        "A A$2X$M A$1X A$1X$M"
    );
}

#[test]
fn declarations_are_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                ParseError,
                "a local declaration is not allowed here",
                &[
                    "class A { void f() { if (true) ¦class X {} } }",
                    "class A { void f() { while (true) ¦abstract class X {} } }",
                    "class A { void f() { l: ¦interface X {} } }",
                ],
            ),
            (
                SemanticError,
                "duplicate class `X`",
                &[
                    "class A { void f() { class X {} class ¦X {} } }",
                    "class A { void f() { class X {} { class ¦X {} } } }",
                    "class A { void f() { class X { void g() { class ¦X {} } } } }",
                    "class A { void f() { switch (1) { case 0: class X {} class ¦X {} } } }",
                ],
            ),
            (
                SemanticError,
                "duplicate class `X.X`",
                &["class A { void f() { class X { class ¦X {} } } }"],
            ),
            (
                SemanticError,
                "duplicate class `A`",
                &["class A { void f() { class ¦A {} } }"],
            ),
            (
                SemanticError,
                "class `X` depends on itself through its supertypes",
                &["class A { static class X {} void f() { class X extends ¦X {} } }"],
            ),
            (
                SemanticError,
                "unreachable statement",
                &["class A { void f() { return; ¦class X {} } }"],
            ),
            (
                UnsupportedSyntax,
                "type parameters are unsupported",
                &["class A { void f() { class X¦<T> {} } }"],
            ),
            (
                UnsupportedSemantic,
                "a local class before the constructor call is unsupported",
                &["class A { A() { ¦class X {} super(); } }"],
            ),
        ],
    );
    for program in [
        "class A { void f() { { class X {} } { class X {} } class X {} } }",
        "class A { void f() { class X {} class Y { void g() { class X {} } class Z { class X {} } } } }",
        "class A { void f() { switch (1) { case 0: class X {} case 1: class X {} } class X {} } }",
        "class A { void f() { int X = 1; class X { static int y; } int z = X; } }",
        "class A { class X {} void f() { class X {} } }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn modifiers_are_checked() {
    let (_root, library) = class_files();
    for modifier in ["public", "protected", "private", "static"] {
        for kind in ["class", "interface"] {
            let program = format!("class A {{ void f() {{ {modifier} {kind} X {{}} }} }}");
            let error = compile(&library, &[&program]).unwrap_err();
            assert_eq!(source_error(error).code, ParseError, "{program}");
        }
    }
    for modifiers in [
        "final interface",
        "final abstract class",
        "abstract abstract class",
    ] {
        let program = format!("class A {{ void f() {{ {modifiers} X {{}} }} }}");
        let error = compile(&library, &[&program]).unwrap_err();
        assert_eq!(source_error(error).code, ParseError, "{program}");
    }
    accept(&library, "class A { void f() { abstract interface X {} } }");
}

#[test]
fn a_local_class_is_in_scope_from_its_declaration_to_the_end_of_the_block() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot find symbol `X`",
            &[
                "class A { void f() { ¦X x; class X {} } }",
                "class A { void f() { { class X {} } ¦X x; } }",
                "class A { void f() { class Y extends ¦X {} class X {} } }",
                "class A { void f() { switch (1) { case 0: class X {} case 1: ¦X x; } } }",
                "class A { void f() { class X {} } ¦X g() { return null; } }",
                "class A { void f() { class X {} } void g() { ¦X x; } }",
            ],
        )],
    );
    // What the method `f` creates last, or the superclass of the class `Y`.
    let created = |program: &str| {
        let classes = accept(&library, program);
        if let Some(class) = classes.iter().find(|it| it.this_class.ends_with('Y')) {
            return class.super_class.clone();
        }
        let class = classes
            .iter()
            .find(|it| it.methods.iter().any(|it| it.name == "f"));
        let calls = references_of(class.unwrap());
        let call = calls
            .iter()
            .rev()
            .find_map(|it| it.strip_prefix("special "));
        call.unwrap().split_once('.').unwrap().0.to_owned()
    };
    for (program, expected) in [
        (
            "class A { static class X {} void f() { class X {} new X(); } }",
            "A$1X",
        ),
        (
            "class A { static class X {} void f() { new X(); class X {} } }",
            "A$X",
        ),
        (
            "class A { static class X {} void f() { { class X {} } new X(); } }",
            "A$X",
        ),
        (
            "class A { void f() { class X {} { } { new X(); } } }",
            "A$1X",
        ),
        // A clause and a member of an inner body come first.
        (
            "class A { void f() { class X {} class Y extends X {} } }",
            "A$1X",
        ),
        (
            "class A { void g() { class X {} class B { class X {} void h() { class Y extends X {} } } } }",
            "A$1B$X",
        ),
        (
            "class B { static class X {} } class A { void g() { class X {} class C extends B { class Y extends X {} } } }",
            "B$X",
        ),
        (
            "class B { static class X {} } class A { void g() { class X {} class Y extends X {} } }",
            "A$1X",
        ),
        // The members of a class are not in scope in its clauses.
        ("class X {} class Y extends X { static class X {} }", "X"),
        // The chain goes on around the class that declares the inner one.
        (
            "class A { void g() { class X {} class B { void h() { class C {} class Y extends X {} } } } }",
            "A$1X",
        ),
    ] {
        assert_eq!(created(program), expected, "{program}");
    }
}

#[test]
fn excluded_code_declares_classes_too() {
    let (_root, library) = class_files();
    let program =
        "class A { void f(int p) { if (false) { class X { int g() { return p; } } new X(); } } }";
    let classes = accept(&library, program);
    assert_eq!(captured(&classes, "A$1X"), "val$p:I (LA;I)V");
}

#[test]
fn the_classes_of_a_file_share_private_members() {
    let (_root, library) = class_files();
    for program in [
        "class A { int f() { class X { private int x; private X() {} } return new X().x; } }",
        "class A { void f() { class X { private int x; } class Y { private int y = new X().x; } class Z { int g() { return new Y().y; } } } }",
        "class A { void f() { class X { private int x = new M().m; class M { private int m = x; } } int y = new X().new M().m; } }",
        "class A { private static int a; static class B { void f() { class X { int g() { return a; } } } } }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn a_local_class_is_no_member() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot find symbol `X`",
            &[
                "class A { void f(A a) { class X {} a.new ¦X(); } }",
                "class A { void f() { class X {} A.¦X x; } }",
            ],
        )],
    );
}

#[test]
fn a_class_captures_what_its_objects_need() {
    let (_root, library) = class_files();
    for (program, expected) in [
        (
            "class A { void f(int p, long q) { class X { long g() { return q + p; } } } }",
            &[("A$1X", "val$p:I val$q:J (LA;IJ)V")][..],
        ),
        (
            "class A { static void f(int p, String s, int[] r) { class X { X(int k) {} X() {} Object g() { return r[p] + s; } } } }",
            &[(
                "A$1X",
                "val$p:I val$s:Ljava/lang/String; val$r:[I (IILjava/lang/String;[I)V (ILjava/lang/String;[I)V",
            )],
        ),
        // Neither unused variables nor constants nor own variables.
        (
            "class A { static void f(int p) { final int c = 1; class X { int g(int q) { int r = c + q; return r; } } } }",
            &[("A$1X", "()V")],
        ),
        // A constant value that only one place has is no constant variable.
        (
            "class A { static void f() { int c = 1; class X { int g() { return c; } } } }",
            &[("A$1X", "val$c:I (I)V")],
        ),
        // Creation and extension, also before the end of the declaration.
        (
            "class A { static void f(int p) { class X { int g() { return p; } } class Y extends X {} class Z { X h() { return new X(); } } } }",
            &[
                ("A$1X", "val$p:I (I)V"),
                ("A$1Y", "val$p:I (I)V"),
                ("A$1Z", "val$p:I (I)V"),
            ],
        ),
        (
            "class A { static void f(int p) { class X { X h() { return new X(); } int g() { return p; } } } }",
            &[("A$1X", "val$p:I (I)V")],
        ),
        // The creations are followed in any order and over several classes.
        (
            "class A { static void f(int p) { class X { class P { Object g() { return new Q(); } } class Q { Object g() { return new R(); } } class R { int g() { return p; } } } } }",
            &[
                ("A$1X$P", "val$p:I (LA$1X;I)V"),
                ("A$1X$Q", "val$p:I (LA$1X;I)V"),
                ("A$1X$R", "val$p:I (LA$1X;I)V"),
            ],
        ),
        // Classes inside have copies, those of the variables around both.
        (
            "class A { static void f(int p) { class X { class M { int g() { return p; } } void h(int q) { class Y { int g() { return p + q; } } } } } }",
            &[
                ("A$1X", "val$p:I (I)V"),
                ("A$1X$M", "val$p:I (LA$1X;I)V"),
                ("A$1X$1Y", "val$p:I val$q:I (LA$1X;II)V"),
            ],
        ),
        // Two variables with one name.
        (
            "class A { static void f(int p) { class X { int g() { return p; } void h(long p) { class Y extends X { long k() { return p; } } } } } }",
            &[("A$1X$1Y", "val$p:I val$p$1:J (LA$1X;IJ)V")],
        ),
        // The name of a field that is there already.
        (
            "class A { static void f(int p) { class X { int val$p; int g() { return p; } } } }",
            &[("A$1X", "val$p$1:I (I)V")],
        ),
        (
            "class A { static void f(int p) { class X extends l.Taken { int g() { return p; } } } }",
            &[("A$1X", "val$p$1:I (I)V")],
        ),
        (
            "class A { static void f(long p) { class X extends l.Taken { long g() { return p; } } } }",
            &[("A$1X", "val$p:J (J)V")],
        ),
        // A static class keeps the value, but not the classes around it.
        (
            "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X() {}; } } } } }",
            &[
                ("A$1Y", "()V"),
                ("A$1Y$Z", "val$p:I (I)V"),
                ("A$1Y$Z$1", "val$p:I (LA$1Y$Z;I)V"),
            ],
        ),
        (
            "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z extends X { Z(long k) {} static class W { static Z m() { return null; } } } } } }",
            &[("A$1Y$Z", "val$p:I (JI)V"), ("A$1Y$Z$W", "()V")],
        ),
        (
            "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { class W { void h() { new X(); } } } Z z() { return new Z(); } } } }",
            &[
                ("A$1Y", "val$p:I (I)V"),
                ("A$1Y$Z", "val$p:I (I)V"),
                ("A$1Y$Z$W", "val$p:I (LA$1Y$Z;I)V"),
            ],
        ),
        (
            "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { static Z make() { return new Z(); } static class W { void h() { new X(); } } } } new Y.Z.W(); } }",
            &[("A$1Y$Z", "()V"), ("A$1Y$Z$W", "val$p:I (I)V")],
        ),
        (
            "class A { static void f(int p) { class X { int g() { return p; } } interface Y { class Z { void h() { new X(); } } } new Y.Z(); } }",
            &[("A$1Y", ""), ("A$1Y$Z", "val$p:I (I)V")],
        ),
        // The code around an unused class in a static method needs nothing.
        (
            "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } } static void k() { class W { void m() { new Z(); } } } } } }",
            &[("A$1Y", "()V"), ("A$1Y$1W", "val$p:I (I)V")],
        ),
        // A qualifier gives the enclosing instance, but not the value.
        (
            "class A { void f(int p) { class X { class In { int g() { return p; } } } class Y { static class Z { void h(X x) { x.new In(); } } static class W extends X.In { W(X x) { x.super(); } } } } }",
            &[("A$1Y$Z", "val$p:I (I)V"), ("A$1Y$W", "val$p:I (LA$1X;I)V")],
        ),
        // A constant condition does not change the class.
        (
            "class A { static void f(int p) { class X { int g() { if (false) { return p; } return 1; } } } }",
            &[("A$1X", "val$p:I (I)V")],
        ),
    ] {
        let classes = accept(&library, program);
        for (name, expected) in expected {
            assert_eq!(captured(&classes, name), *expected, "{program}");
        }
    }
}

#[test]
fn captured_values_are_stored_before_the_superclass_constructor_runs() {
    let (_root, library) = class_files();
    let program = "class A { int f; void f(int p) { class X { int a = p; X(int q) { q += p + f; } X() { this(p); } } } }";
    let classes = accept(&library, program);
    let class = class(&classes, "A$1X");
    let constructor = method(class, "<init>", "(LA;II)V");
    assert_eq!(
        method_references(class, constructor),
        [
            "static java/util/Objects.requireNonNull:(Ljava/lang/Object;)Ljava/lang/Object;",
            "putfield A$1X.val$p:I",
            "special java/lang/Object.<init>:()V",
            // An initializer reads the field, and the constructor its parameter.
            "getfield A$1X.val$p:I",
            "putfield A$1X.a:I",
            "getfield A.f:I",
        ]
    );
    let other = method(class, "<init>", "(LA;I)V");
    assert_eq!(
        method_references(class, other),
        ["special A$1X.<init>:(LA;II)V"]
    );
}

#[test]
fn hidden_parameters_of_local_and_anonymous_classes_have_flags() {
    let (_root, library) = class_files();
    for (members, name, descriptor, flags) in [
        // No source declares the enclosing instance of a local class.
        (
            "void f(int p) { class X { X(final int a, int b) { a(p); } void a(int x) {} } }",
            "A$1X",
            "(LA;III)V",
            Some(vec![SYNTHETIC, FINAL, 0, SYNTHETIC]),
        ),
        (
            "void f() { class X {} }",
            "A$1X",
            "(LA;)V",
            Some(vec![SYNTHETIC]),
        ),
        // That of a member class is declared, also in a local class.
        (
            "void f(int p) { class X { class M { int g() { return p; } } } }",
            "A$1X$M",
            "(LA$1X;I)V",
            Some(vec![MANDATED, SYNTHETIC]),
        ),
        // Without an enclosing instance.
        (
            "static void f(int p) { class X { X(final int a) { a(p); } void a(int x) {} } }",
            "A$1X",
            "(II)V",
            Some(vec![FINAL, SYNTHETIC]),
        ),
        (
            "static void f() { class X { X(final int a) {} } }",
            "A$1X",
            "(I)V",
            None,
        ),
        (
            "static Object f() { return new Object() {}; }",
            "A$1",
            "()V",
            None,
        ),
        (
            "static class S { S(final int a) {} } static Object f() { return new S(1) {}; }",
            "A$1",
            "(I)V",
            None,
        ),
        // A static class that creates a local one has the variables of it.
        (
            "static void f(int p) { class X { int g() { return p; } } class Y { static class S { S(final int a) {} X h() { return new X(); } } } }",
            "A$1Y$S",
            "(II)V",
            Some(vec![FINAL, SYNTHETIC]),
        ),
        // The arguments of a constructor call have no instance of the class.
        (
            "A(Object o) {} A(int p) { this(new Object() { int g() { return p; } }); }",
            "A$1",
            "(I)V",
            Some(vec![SYNTHETIC]),
        ),
        // The superclass has no enclosing instance.
        (
            "Object f() { return new Object() {}; }",
            "A$1",
            "(LA;)V",
            Some(vec![SYNTHETIC]),
        ),
        (
            "static class S { S(A a) {} } Object f() { return new S(null) {}; }",
            "A$1",
            "(LA;LA;)V",
            Some(vec![SYNTHETIC, 0]),
        ),
        (
            "static void f() { class X {} class Y { Object g() { return new X() {}; } } }",
            "A$1Y$1",
            "(LA$1Y;)V",
            Some(vec![SYNTHETIC]),
        ),
        // The instance around the superclass is that around the anonymous class.
        (
            "class In {} Object f() { return new In() {}; }",
            "A$1",
            "(LA;)V",
            Some(vec![MANDATED]),
        ),
        (
            "private class In { In(final int a) {} } Object f(int p) { return new In(1) { int g() { return p; } }; }",
            "A$1",
            "(LA;II)V",
            Some(vec![MANDATED, 0, SYNTHETIC]),
        ),
        (
            "Object f() { class X {} return new X() {}; }",
            "A$1",
            "(LA;)V",
            Some(vec![MANDATED]),
        ),
        (
            "class In {} class B { B(Object o) {} B() { this(new In() {}); } }",
            "A$B$1",
            "(LA;)V",
            Some(vec![MANDATED]),
        ),
        (
            "class In {} static class Sub extends A { Object f() { return new In() {}; } }",
            "A$Sub$1",
            "(LA$Sub;)V",
            Some(vec![MANDATED]),
        ),
        // It is another one.
        (
            "class In {} class Sub extends In { Object f() { return new In() {}; } }",
            "A$Sub$1",
            "(LA$Sub;)V",
            Some(vec![SYNTHETIC]),
        ),
        (
            "private class In {} class Sub extends A { Object f() { return new In() {}; } }",
            "A$Sub$1",
            "(LA$Sub;)V",
            Some(vec![SYNTHETIC]),
        ),
        (
            "void f() { class X {} class Y { Object g() { return new X() {}; } } }",
            "A$1Y$1",
            "(LA$1Y;)V",
            Some(vec![SYNTHETIC]),
        ),
        // The qualifier gives it.
        (
            "class In { In(int a) {} } Object f(A q) { return q.new In(1) {}; }",
            "A$1",
            "(LA;LA;I)V",
            Some(vec![SYNTHETIC, MANDATED, 0]),
        ),
        (
            "class In {} static Object f(A q, int p) { return q.new In() { int g() { return p; } }; }",
            "A$1",
            "(LA;I)V",
            Some(vec![MANDATED, SYNTHETIC]),
        ),
    ] {
        let program = format!("class A {{ {members} }}");
        let classes = accept(&library, &program);
        let constructor = method(class(&classes, name), "<init>", descriptor);
        assert_eq!(constructor.parameters, flags, "{program}");
    }
}

#[test]
fn each_parameter_of_a_generated_method_is_synthetic() {
    let (_root, library) = class_files();
    let program = "class P { Object f(final int a, long b) { return null; } Object g() { return null; } \
                   public void h(int a, final A b) {} } \
                   class A extends P { String f(int a, final long b) { return null; } \
                   String g() { return null; } } | \
                   public class B extends P { }";
    let classes = accept(&library, program);
    for (name, member, descriptor, flags) in [
        ("A", "f", "(IJ)Ljava/lang/Object;", Some(vec![SYNTHETIC; 2])),
        ("A", "g", "()Ljava/lang/Object;", None),
        // The method is in another class.
        ("B", "h", "(ILA;)V", Some(vec![SYNTHETIC; 2])),
        ("P", "h", "(ILA;)V", None),
    ] {
        let found = method(class(&classes, name), member, descriptor);
        assert_eq!(found.parameters, flags, "{name}.{member}");
    }
}

#[test]
fn a_name_denotes_the_variable_or_field_in_the_innermost_body() {
    let (_root, library) = class_files();
    let read = |program: &str| {
        let classes = accept(&library, program);
        let mut inner = classes.iter().filter(|it| it.this_class.ends_with('X'));
        let class = inner.next().unwrap();
        let method = method(class, "g", "()I");
        method_references(class, method).join(" ")
    };
    for (program, expected) in [
        (
            "class A { int q; void f(int q) { class X { int g() { return q; } } } }",
            "getfield A$1X.val$q:I",
        ),
        // The first local of each body.
        (
            "class A { void f(int q) { class X { int g() { int own = 1; return q; } } } }",
            "getfield A$1X.val$q:I",
        ),
        (
            "class A { void f(int q) { class X { int q; int g() { return q; } } } }",
            "getfield A$1X.q:I",
        ),
        (
            "class B { int q; } class A { void f(int q) { class X extends B { int g() { return q; } } } }",
            "getfield A$1X.q:I",
        ),
        (
            "class A { void f(int q) { class X { int g() { int q = 1; return q; } } } }",
            "",
        ),
        (
            "class A { void f(int q) { class B { static int q; class X { int g() { return q; } } } } }",
            "getstatic A$1B.q:I",
        ),
        (
            "class A { void f(int q) { class B { void h(int q) { class X { int g() { return q; } } } } } }",
            "getfield A$1B$1X.val$q:I",
        ),
        // Also as the start of a qualified name.
        (
            "class A { static class b { static int c; } void f(l.Taken b) { class X { boolean h() { return b == null; } int g() { return b.hashCode(); } } } }",
            "getfield A$1X.val$b:Ll/Taken; virtual java/lang/Object.hashCode:()I",
        ),
    ] {
        assert_eq!(read(program), expected, "{program}");
    }
}

#[test]
fn a_variable_of_the_enclosing_code_is_assigned_once_before_the_class() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "the local `p`, which a class in its scope uses, is neither `final` nor effectively final",
                &[
                    "class A { void f() { int p = 1; p = 2; class X { int g() { return ¦p; } } } }",
                    "class A { void f() { int p = 1; class X { int g() { return ¦p; } } p++; } }",
                    "class A { void f(int p) { class X { class M { int g() { return ¦p; } } } p = 1; } }",
                    "class A { void f(int p) { class X { void g() { class Y { int h() { return ¦p; } } } } p = 1; } }",
                    "class A { { int p = 1; class X { int g() { return ¦p; } } p = 2; } }",
                ],
            ),
            (
                SemanticError,
                "cannot assign a value to local `p` in a class in its scope",
                &[
                    "class A { void f(int p) { class X { void g() { ¦p = 2; } } } }",
                    "class A { void f(int p) { class X { void g() { ¦p++; } } } }",
                    "class A { void f() { final int p; class X { void g() { ¦p = 2; } } } }",
                ],
            ),
            (
                SemanticError,
                "local `p` might not have been initialized before the class",
                &[
                    "class A { void f() { int p; class X { int g() { return ¦p; } } p = 1; } }",
                    "class A { void f() { int p; class X { int g() { if (false) return ¦p; return 1; } } } }",
                ],
            ),
        ],
    );
    for program in [
        "class A { void f(boolean b) { final int p; if (b) p = 1; else p = 2; class X { int g() { return p; } } } }",
        "class A { void f(int[] p) { class X { void g() { p[0]++; } } } }",
        "class A { void f() { for (int i = 0; i < 3; i++) { int j = i; class X { int g() { return j; } } } } }",
        "class A { void f() { int p = 1; p = 2; class X { int p; int g() { return p; } } } }",
        "class A { void f(int p) { class X { int g(int p) { p++; return p; } } } }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn a_static_context_hides_the_variables_around() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "local `p` cannot be referenced from a static context",
                &[
                    "class A { void f(int p) { class X { static int g() { return ¦p; } } } }",
                    "class A { void f(int p) { class X { static int g = ¦p; } } }",
                    "class A { void f(int p) { class X { static class M { int g() { return ¦p; } } } } }",
                    "class A { void f(int p) { interface X { default int g() { return ¦p; } } } }",
                    "class A { void f(int p) { interface X { int K = ¦p; } } }",
                    "class A { void f() { final int p = 1; class X { static int g() { return ¦p; } } } }",
                    "class A { void f(int p) { class X { static void g() { class Y { int h() { return ¦p; } } } } } }",
                ],
            ),
            (
                SemanticError,
                "non-static field `k` cannot be referenced from a static context",
                &["class A { int k; static void f() { class X { int g() { return ¦k; } } } }"],
            ),
        ],
    );
}

#[test]
fn a_constant_variable_is_constant_in_the_class() {
    let (_root, library) = class_files();
    let program = "class A { static final int q = 1; int f() { class Y { int g() { final int q = 3; \
         class K { final int V = q; int h(int z) { switch (z) { case V: return 10; case q + 1: return 20; } return V; } } \
         return 0; } } return 0; } }";
    let classes = accept(&library, program);
    let class = class(&classes, "A$1Y$1K");
    let value = class.fields[0]
        .constant_value
        .expect("the field is constant");
    assert_eq!(
        class.pool.get(value),
        &crate::classfile::DecodedEntry::Integer(3)
    );
    assert_eq!(captured(&classes, "A$1Y$1K"), "(LA$1Y;)V");
    refuse(
        &library,
        &[(
            SemanticError,
            "duplicate case label `4`",
            &[
                "class A { void f() { final int q = 4; class X { void g(int z) { switch (z) { case 4: case ¦q: } } } } }",
            ],
        )],
    );
}

#[test]
fn an_object_of_a_local_class_needs_the_context_of_the_declaration() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`X` is an inner class, which needs an enclosing instance",
                &[
                    "class A { void f() { class X {} class Y { static void g() { new ¦X(); } } } }",
                    "class A { void f() { class X {} interface Y { default void g() { new ¦X(); } } } }",
                    "class A { void f() { class X {} class Y { static class ¦Z extends X {} } } }",
                ],
            ),
            (
                SemanticError,
                "the local class `X` cannot be created or extended from another static context",
                &[
                    "class A { static void f() { class X {} class Y { static void g() { new ¦X(); } } } }",
                    "class A { static void f() { class X {} class Y { static void g() { class ¦Z extends X {} } } } }",
                    "class A { static void f() { class X {} class Y { static void g() { class Z { void h() { new ¦X(); } } } } } }",
                    "class A { static void f() { class X {} interface Y { Object K = new ¦X(); } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { static X k = new ¦X(); } } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { static { new ¦X(); } } } } }",
                ],
            ),
            (
                SemanticError,
                "`X` takes no enclosing instance",
                &[
                    "class A { static void f() { class X {} class Y extends X { Y(A a) { ¦a.super(); } } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "calling a constructor of `X` in code that does not have the value of the variable `p`, which the class uses, is unsupported",
                &[
                    "class A { static void f(int p) { class X { int g() { return p; } } interface Y { default void h() { new ¦X(); } } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } interface Y { default void h() { class ¦Z extends X {} } } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "calling a constructor of `<anonymous Z>` in code that does not have the value of the variable `p`, which the class uses, is unsupported",
                &[
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } } static void k() { new ¦Z() {}; } } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "calling a constructor of `Y.Z` in code that does not have the value of the variable `p`, which the class uses, is unsupported",
                &[
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } } static void k() { new ¦Z(); } } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } } static Object k = new ¦Z(); } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } } static { new ¦Z(); } } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } static void k() { new ¦Z(); } } } } }",
                    "class A { static void f(int p) { class X { int g() { return p; } } interface Y { class Z { void h() { new X(); } } Object K = new ¦Z(); } } }",
                ],
            ),
            // The object that needs the value is created in the static method.
            (
                UnsupportedSemantic,
                "calling a constructor of `W` in code that does not have the value of the variable `p`, which the class uses, is unsupported",
                &[
                    "class A { static void f(int p) { class X { int g() { return p; } } class Y { static class Z { void h() { new X(); } } static void k() { class W { void m() { new Z(); } } new ¦W(); } } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "calling a constructor of `<anonymous In>` in code that does not have the value of the variable `p`, which the class uses, is unsupported",
                &[
                    "class A { void f(int p) { class X { class In { int g() { return p; } } } class Y { static void h(X x) { x.new ¦In() {}; } } } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "calling a constructor of `X.In` in code that does not have the value of the variable `p`, which the class uses, is unsupported",
                &[
                    "class A { void f(int p) { class X { class In { int g() { return p; } } } class Y { static void h(X x) { x.new ¦In(); } } } }",
                ],
            ),
        ],
    );
    for program in [
        // Static classes and interfaces in between have no context of their own.
        "class A { static void f() { class X {} class Y { static class Z { void g() { new X(); } } } } }",
        "class A { static void f() { class X {} interface Y { default void g() { new X(); } } } }",
        "class A { static void f() { class X {} class Y { static class Z extends X {} } } }",
        "class A { void f() { class X {} class Y { class Z { void g() { new X(); } } } } }",
        "class A { void f() { class X {} class Y extends X { Y(A a) { a.super(); } } } }",
        "class B extends A {} class A { void f() { class X {} class Y extends X { Y(B b) { b.super(); } } } }",
        "class A { static void f() { class X { static void g() { class Z {} new Z(); } } } }",
        "interface I { default void f(int p) { class X { int g() { return p; } I h() { return I.this; } } new X(); } }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn jumps_and_exceptions_stay_in_the_class() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "break outside switch or loop",
                &["class A { void f() { while (true) { class X { void g() { ¦break; } } } } }"],
            ),
            (
                SemanticError,
                "undefined label `l`",
                &[
                    "class A { void f() { l: while (true) { class X { void g() { continue ¦l; } } } } }",
                ],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by `throw`",
                &[
                    "class A { void f() { try { class X { void g() { ¦throw new Exception(); } } } catch (Exception e) {} } }",
                    "class A { void f() { try { throw new java.io.IOException(); } catch (Exception e) { class X { void g() { ¦throw e; } } } } }",
                ],
            ),
        ],
    );
    for program in [
        // A variable of the class with the name does not count for the clause.
        "class A { void f() throws java.io.IOException { try { throw new java.io.IOException(); } catch (Exception e) { \
             class X { void g(Exception e) { e = null; } } throw e; } } }",
        "class A { void f() { try { throw new java.io.IOException(); } catch (Exception e) { \
             class X { RuntimeException e; void g() { throw e; } } } } }",
    ] {
        accept(&library, program);
    }
    // An exception parameter throws in the class what it throws in its clause.
    accept(
        &library,
        "class A { void f() { try { throw new java.io.IOException(); } catch (Exception e) { \
             class X { void g() throws java.io.IOException { throw e; } } } } }",
    );
}

#[test]
fn a_call_throws_the_local_class_that_the_method_declares() {
    let (_root, library) = class_files();
    let declared = "class E extends Exception {} class C { void m() throws E {} }";
    let caught =
        format!("class A {{ void f() {{ {declared} try {{ new C().m(); }} catch (E e) {{}} }} }}");
    accept(&library, &caught);
    let thrown = format!("class A {{ void f() {{ {declared} new C().¦m(); }} }}");
    let message = "unreported checked exception thrown by method `m`";
    refuse(&library, &[(SemanticError, message, &[&thrown])]);
}

#[test]
fn a_field_has_the_local_class_that_its_declaration_names() {
    let (_root, library) = class_files();
    let program =
        "class A { void f() { class L { L next; int v; } L l = new L(); l.next.v = 1; } }";
    assert_eq!(
        references_of(&accept(&library, program)[0]),
        [
            "special A$1L.<init>:(LA;)V",
            "getfield A$1L.next:LA$1L;",
            "putfield A$1L.v:I",
        ]
    );
}

#[test]
fn a_call_uses_the_local_classes_in_the_types_of_the_method() {
    let (_root, library) = class_files();
    let program = "class A { void f() { class P {} class Q { Q(P p, P[] more) {} P m(P p) { return p; } P[] n(P... p) { return p; } } \
         Q q = new Q(new P(), null); q.n(q.m(new P()), null); } }";
    assert_eq!(
        references_of(&accept(&library, program)[0]),
        [
            "special A$1P.<init>:(LA;)V",
            "special A$1Q.<init>:(LA;LA$1P;[LA$1P;)V",
            "special A$1P.<init>:(LA;)V",
            "virtual A$1Q.m:(LA$1P;)LA$1P;",
            "virtual A$1Q.n:([LA$1P;)[LA$1P;",
        ]
    );
}

#[test]
fn a_creation_passes_the_enclosing_instance_the_arguments_and_the_captured_values() {
    let (_root, library) = class_files();
    let program = "class A { class In { In(int a) {} In(long... a) {} } static class Nested { Nested(int a) {} } \
         void f(int v) { class L { int q = v; L(long a) {} } \
         new In(1); new In(1L, 2L); new Nested(3); new L(1L); new In(2) {}; new L(2L) {}; } \
         static void g(int v) { class L { int q = v; L(long a) {} } new L(1L); new L(2L) {}; } }";
    let classes = accept(&library, program);
    let constructors = |class: &DecodedFullClass, name: &str| {
        let method = class.methods.iter().find(|it| it.name == name).unwrap();
        let mut found = method_references(class, method);
        found.retain(|it| it.contains(".<init>:"));
        found
    };
    let outer = class(&classes, "A");
    assert_eq!(
        constructors(outer, "f"),
        [
            "special A$In.<init>:(LA;I)V",
            "special A$In.<init>:(LA;[J)V",
            "special A$Nested.<init>:(I)V",
            "special A$1L.<init>:(LA;JI)V",
            "special A$1.<init>:(LA;I)V",
            "special A$2.<init>:(LA;JI)V",
        ]
    );
    assert_eq!(
        constructors(outer, "g"),
        ["special A$2L.<init>:(JI)V", "special A$3.<init>:(JI)V"]
    );
    for (anonymous, expected) in [
        ("A$1", "special A$In.<init>:(LA;I)V"),
        ("A$2", "special A$1L.<init>:(LA;JI)V"),
        ("A$3", "special A$2L.<init>:(JI)V"),
    ] {
        assert_eq!(
            constructors(class(&classes, anonymous), "<init>"),
            [expected]
        );
    }
}

#[test]
fn an_assertion_asks_for_the_status_of_the_top_level_class() {
    let (_root, library) = class_files();
    let program = "class A { void f() { class X { void g(int x) { assert x > 0; } } } }";
    let classes = accept(&library, program);
    let class = class(&classes, "A$1X");
    let [0x12, index, ..] = method(class, "<clinit>", "()V").code[..] else {
        panic!("a class literal comes first");
    };
    assert_eq!(class.pool.class_name(u16::from(index)), "A");
}

#[test]
fn captured_variables_count_for_the_limit_of_parameters() {
    let (_root, library) = class_files();
    let program = |count: usize| {
        let parameters: Vec<String> = (0..count).map(|it| format!("int p{it}")).collect();
        let parameters = parameters.join(", ");
        format!(
            "class A {{ static void f(long q) {{ class X {{ ¦X({parameters}) {{}} long g() {{ return q; }} }} }} }}"
        )
    };
    accept(&library, &program(252).replace('¦', ""));
    let implicit = {
        let parameters: Vec<String> = (0..254).map(|it| format!("int p{it}")).collect();
        let uses: Vec<String> = (0..254).map(|it| format!("p{it}")).collect();
        format!(
            "class A {{ void f({}) {{ class ¦X {{ int g() {{ return {}; }} }} }} }}",
            parameters.join(", "),
            uses.join(" + ")
        )
    };
    refuse(
        &library,
        &[(
            CodegenError,
            "method requires more than 255 parameter slots",
            &[&program(253), &implicit],
        )],
    );
}
