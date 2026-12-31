//! Member classes without `static`, whose objects have an enclosing instance.

use super::inheritance::{accept, method, refuse};
use super::library_rules::{method_references, references_of};
use super::{DecodedFullClass, DecodedMethod};
use crate::diagnostic::DiagnosticCode::{
    CodegenError, ParseError, SemanticError, UnsupportedSemantic,
};
use crate::library::Library;
use crate::test_library::class_files::Root;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PROTECTED, PUBLIC, STATIC, SYNTHETIC,
};

const MANDATED: u16 = 0x8000;

fn class_files() -> (Root, Library) {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "l/Taken")
            .method(PUBLIC, "<init>", "()V")
            .field(PROTECTED, "this$0", "LA;"),
        ClassSpec::new(PUBLIC, "l/Compiled")
            .method(PUBLIC, "<init>", "()V")
            .field(PROTECTED | SYNTHETIC, "this$0", "LA;"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

fn class<'c>(classes: &'c [DecodedFullClass], name: &str) -> &'c DecodedFullClass {
    let mut classes = classes.iter();
    classes.find(|it| it.this_class == name).expect(name)
}

/// The synthetic fields of a class, which are all `final` with package access, except for the one
/// with the assertion status.
fn outer_fields(class: &DecodedFullClass) -> String {
    let fields = class.fields.iter();
    let synthetic =
        fields.filter(|it| it.access_flags & SYNTHETIC != 0 && it.name != "$assertionsDisabled");
    let fields: Vec<String> = synthetic
        .map(|it| {
            assert_eq!(it.access_flags, FINAL | SYNTHETIC, "{}", it.name);
            format!("{}:{}", it.name, it.descriptor)
        })
        .collect();
    fields.join(", ")
}

/// The only constructor of a class.
fn constructor(class: &DecodedFullClass) -> &DecodedMethod {
    let mut constructors = class.methods.iter().filter(|it| it.name == "<init>");
    let found = constructors.next().expect("a class has a constructor");
    assert!(constructors.next().is_none());
    found
}

#[test]
fn a_constructor_takes_the_enclosing_instance_before_its_parameters() {
    let (_root, library) = class_files();
    let mandated = FINAL | MANDATED;
    let synthetic = FINAL | SYNTHETIC;
    for (program, name, descriptor, parameters) in [
        (
            "class A { class B {} }",
            "A$B",
            "(LA;)V",
            Some(vec![mandated]),
        ),
        (
            "class A { private class B {} }",
            "A$B",
            "(LA;)V",
            Some(vec![synthetic]),
        ),
        (
            "class A { class B { B(final int x, long y) {} } }",
            "A$B",
            "(LA;IJ)V",
            Some(vec![mandated, FINAL, 0]),
        ),
        (
            "class A { private class B { B(int x, final String[] y) {} } }",
            "A$B",
            "(LA;I[Ljava/lang/String;)V",
            Some(vec![synthetic, 0, FINAL]),
        ),
        (
            "class A { class B { class C {} } }",
            "A$B$C",
            "(LA$B;)V",
            Some(vec![mandated]),
        ),
        (
            "class A { static class B { B(final int x) {} } }",
            "A$B",
            "(I)V",
            None,
        ),
        ("interface A { class B {} }", "A$B", "()V", None),
        (
            "class A { class B {} A(final int x) {} }",
            "A",
            "(I)V",
            None,
        ),
    ] {
        let classes = accept(&library, program);
        let constructor = constructor(class(&classes, name));
        assert_eq!(constructor.descriptor, descriptor, "{program}");
        assert_eq!(constructor.parameters, parameters, "{program}");
    }
    let classes = accept(&library, "class A { class B { void f(final int x) {} } }");
    let method = method(class(&classes, "A$B"), "f", "(I)V");
    assert_eq!(method.parameters, None);
}

#[test]
fn a_class_keeps_its_enclosing_instance_only_if_something_reads_it_later() {
    let (_root, library) = class_files();
    let a = "this$0:LA;";
    for (members, expected) in [
        ("", ""),
        // A constructor has the parameter.
        ("B() { x = 1; m(); A.this.x++; new C(); }", ""),
        ("B(int x) {} B() { this(A.this.x); }", ""),
        ("int f() { return x; }", a),
        ("void f() { x = 1; }", a),
        ("void f() { m(); }", a),
        ("Object f() { return A.this; }", a),
        ("Object f() { return new C(); }", a),
        ("int y = x;", a),
        ("{ m(); }", a),
        // The value of a constant and a static member need no instance.
        ("byte f() { s = A.s; return K; }", ""),
        ("int f() { return A.this.K; }", a),
        ("static int f(A a) { return a.x; }", ""),
        // Code that the class file does not have reads nothing.
        ("int f() { if (false) return x; return 0; }", ""),
        ("int f() { return true ? 0 : x; }", ""),
        ("int f() { if (true) return 0; else return x; }", ""),
        ("boolean f() { return false && x == 0; }", ""),
        ("boolean f() { return true || x == 0; }", ""),
        ("boolean f() { return false || x == 0; }", a),
        ("boolean f() { return true && x == 0; }", a),
        ("int f() { return false ? 0 : x; }", a),
        (
            "int f(int p) { if ((false && p > 0) ? x > 0 : p > 1) p = 0; return p; }",
            "",
        ),
        (
            "int f(int p) { if (p > 0 && ((true || x > 0) ? p < 9 : x > 1)) p = 0; return p; }",
            "",
        ),
        (
            "int f(int p) { while ((true || p > 0) ? p > 1 : x > 1) p = 0; return p; }",
            "",
        ),
        (
            "int f(int p) { do p--; while (p > 0 || (false && x > 0)); return p; }",
            "",
        ),
        (
            "int f(int p) { for (; !(true || x > 0) || p > 0; p--) ; return p; }",
            "",
        ),
        ("void f() { assert true : x; }", ""),
        ("void f(boolean b) { assert b : x; }", a),
        (
            "void f() { try { } catch (RuntimeException e) { x = 1; } }",
            "",
        ),
        (
            "void f() { try { } catch (RuntimeException e) { } finally { x = 1; } }",
            a,
        ),
        (
            "void f() { try { ; } catch (RuntimeException e) { x = 1; } }",
            a,
        ),
        ("void f() { while (false && x > 0) x = 1; }", a),
        // The class file of `D` exists.
        (
            "void f() { try { } catch (RuntimeException e) { class D { int g() { return x; } } } }",
            a,
        ),
        // An inner class goes through this one, also from its constructor.
        ("class D { D() { x = 1; } }", a),
        ("class D { int f() { return x; } }", a),
        // The path to the instance of this class ends here.
        ("class D { Object f() { return B.this; } }", ""),
        ("static class D { int f(A a) { return a.x; } }", ""),
    ] {
        let program = format!(
            "class A {{ int x; static int s; final int K = 1; void m() {{}} class C {{}} class B {{ {members} }} }}"
        );
        let classes = accept(&library, &program);
        assert_eq!(outer_fields(class(&classes, "A$B")), expected, "{members}");
    }
    for (header, expected) in [
        ("implements java.io.Serializable", a),
        ("extends Exception", a),
        ("extends C", ""),
    ] {
        let program = format!("class A {{ class C {{}} class B {header} {{}} }}");
        let classes = accept(&library, &program);
        assert_eq!(outer_fields(class(&classes, "A$B")), expected, "{header}");
    }
}

#[test]
fn the_name_of_the_field_has_the_number_of_instances_around_and_no_other_meaning() {
    let (_root, library) = class_files();
    for (program, name, expected) in [
        (
            "class A { class B { class C { Object f() { return A.this; } } } }",
            "A$B$C",
            "this$1:LA$B;",
        ),
        (
            "class A { class B { static class C { class D { Object f() { return C.this; } } } } }",
            "A$B$C$D",
            "this$0:LA$B$C;",
        ),
        (
            "interface A { class B { class C { class D { Object f() { return C.this; } } } } }",
            "A$B$C$D",
            "this$1:LA$B$C;",
        ),
        (
            "class A { class B { int this$0; Object f() { return A.this; } } }",
            "A$B",
            "this$0$:LA;",
        ),
        (
            "class A { class B { A this$0; int this$0$; Object f() { return A.this; } } }",
            "A$B",
            "this$0$$:LA;",
        ),
        // An inherited field with this type is a member with the name in the class file.
        (
            "class P { A this$0; } class A { class B extends P { Object f() { return A.this; } } }",
            "A$B",
            "this$0$:LA;",
        ),
        (
            "class P { int this$0; } class A { class B extends P { Object f() { return A.this; } } }",
            "A$B",
            "this$0:LA;",
        ),
        (
            "class A { class B extends l.Taken { Object f() { return A.this; } } }",
            "A$B",
            "this$0$:LA;",
        ),
        (
            "class A { class B extends l.Compiled { Object f() { return A.this; } } }",
            "A$B",
            "this$0:LA;",
        ),
        (
            "class A { class P { Object f() { return A.this; } } class B extends P { Object f() { return A.this; } } }",
            "A$B",
            "this$0:LA;",
        ),
    ] {
        let classes = accept(&library, program);
        assert_eq!(outer_fields(class(&classes, name)), expected, "{program}");
    }
}

#[test]
fn members_of_enclosing_classes_are_used_through_the_fields() {
    let (_root, library) = class_files();
    for (program, name, expected) in [
        (
            "class A { int x; class B { int f() { return x; } } }",
            "A$B",
            "getfield A$B.this$0:LA;, getfield A.x:I",
        ),
        (
            "class A { int x; class B { class C { void f() { x += 1; } } } }",
            "A$B$C",
            "getfield A$B$C.this$1:LA$B;, getfield A$B.this$0:LA;, getfield A.x:I, putfield A.x:I",
        ),
        (
            "class A { private void m() {} class B { void f() { m(); A.this.m(); } } }",
            "A$B",
            "getfield A$B.this$0:LA;, virtual A.m:()V, getfield A$B.this$0:LA;, virtual A.m:()V",
        ),
        // The class of which it is a member is named, not the one that declares it.
        (
            "class P { int x; void m() {} } class A extends P { class B { void f() { x = 1; m(); } } }",
            "A$B",
            "getfield A$B.this$0:LA;, putfield A.x:I, getfield A$B.this$0:LA;, virtual A.m:()V",
        ),
        // The nearest class with a member of the name counts, inherited or not.
        (
            "class A { int x; class B extends A { int f() { return x; } } }",
            "A$B",
            "getfield A$B.x:I",
        ),
        (
            "class A { private int x; class B extends A { int f() { return x; } } }",
            "A$B",
            "getfield A$B.this$0:LA;, getfield A.x:I",
        ),
        // `this` of the own class needs no field, and a variable does not obscure a class.
        (
            "class A { class B { int x; int f(int A, int B) { return B.this.x; } } }",
            "A$B",
            "getfield A$B.x:I",
        ),
        (
            "class A { int x; class B { int f(int A) { return A.this.x; } } }",
            "A$B",
            "getfield A$B.this$0:LA;, getfield A.x:I",
        ),
        (
            "package p; class A { class B { int x; class C { int f() { return p.A.B.this.x; } } } }",
            "p/A$B$C",
            "getfield p/A$B$C.this$1:Lp/A$B;, getfield p/A$B.x:I",
        ),
        (
            "interface I { default Object f() { return I.this; } }",
            "I",
            "",
        ),
    ] {
        let classes = accept(&library, program);
        assert_eq!(
            references_of(class(&classes, name)).join(", "),
            expected,
            "{program}"
        );
    }
}

#[test]
fn an_object_creation_passes_the_instance_of_the_innermost_class_with_the_member() {
    let (_root, library) = class_files();
    let from_a = "getfield A$B.this$0:LA;, special A$In.<init>:(LA;)V";
    let checked = "static java/util/Objects.requireNonNull:(Ljava/lang/Object;)Ljava/lang/Object;";
    for (program, name, expected) in [
        (
            "class A { class In {} void f() { new In(); } }",
            "A",
            "special A$In.<init>:(LA;)V".to_owned(),
        ),
        (
            "class A { class In {} class B { void f() { new In(); } } }",
            "A$B",
            from_a.to_owned(),
        ),
        (
            "class A { class In {} class B { void f() { new A.In(); } } }",
            "A$B",
            from_a.to_owned(),
        ),
        // A class that inherits the member class is nearer than the one that declares it.
        (
            "class A { class In {} class B extends A { void f() { new In(); } } }",
            "A$B",
            "special A$In.<init>:(LA;)V".to_owned(),
        ),
        (
            "class P { class In {} } class A extends P { class B { void f() { new In(); } } }",
            "A$B",
            "getfield A$B.this$0:LA;, special P$In.<init>:(LP;)V".to_owned(),
        ),
        // A private or hidden class of a superclass is no member.
        (
            "class A { private class In {} class B extends A { void f() { new In(); } } }",
            "A$B",
            from_a.to_owned(),
        ),
        (
            "class A { class In {} class B extends A { class In {} void f() { new A.In(); } } }",
            "A$B",
            from_a.to_owned(),
        ),
        // Only an instance that can be null is checked.
        (
            "class A { class In { In(int x) {} } void f(A a, int x) { a.new In(x); } }",
            "A",
            format!("{checked}, special A$In.<init>:(LA;I)V"),
        ),
        (
            "class A { class In {} void f() { this.new In(); new A().new In(); (A.this).new In(); } }",
            "A",
            "special A$In.<init>:(LA;)V, special A.<init>:()V, special A$In.<init>:(LA;)V, special A$In.<init>:(LA;)V".to_owned(),
        ),
        (
            "class A { class In {} } class X extends A { void f(X x) { x.new In(); } }",
            "X",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        (
            "class A { class In { class Deep {} } void f(A a) { a.new In().new Deep(); } }",
            "A",
            format!("{checked}, special A$In.<init>:(LA;)V, special A$In$Deep.<init>:(LA$In;)V"),
        ),
        // The scope does not matter for a name after a qualifier.
        (
            "class A { class In {} } class In {} class X { void f(A a) { a.new In(); } }",
            "X",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
    ] {
        let classes = accept(&library, program);
        assert_eq!(
            references_of(class(&classes, name)).join(", "),
            expected,
            "{program}"
        );
    }
}

#[test]
fn a_constructor_gives_its_superclass_an_enclosing_instance() {
    let (_root, library) = class_files();
    let checked = "static java/util/Objects.requireNonNull:(Ljava/lang/Object;)Ljava/lang/Object;";
    for (program, name, expected) in [
        (
            "class A { class In {} class B extends In {} }",
            "A$B",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        (
            "class A { class In {} class B extends In { B() { super(); } } }",
            "A$B",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        (
            "class A { class In {} static class B extends In { B(A a) { a.super(); } } }",
            "A$B",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        (
            "class A { class In { In(long x) {} } } class X extends A.In { X(A a, long y) { a.super(y); } }",
            "X",
            format!("{checked}, special A$In.<init>:(LA;J)V"),
        ),
        (
            "class A { class In {} } class S extends A {} class X extends S.In { X(S s) { s.super(); } }",
            "X",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        (
            "class A { class In {} } class X extends A.In { X(A a, A b) { (a = b).super(); } }",
            "X",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        // The class itself does not count, although it inherits the member class.
        (
            "class A { class In extends A {} class B extends In {} }",
            "A$B",
            format!("{checked}, special A$In.<init>:(LA;)V"),
        ),
        (
            "class A { class In {} class B { class C extends In {} } }",
            "A$B$C",
            format!("{checked}, getfield A$B.this$0:LA;, special A$In.<init>:(LA;)V"),
        ),
    ] {
        let classes = accept(&library, program);
        let class = class(&classes, name);
        let constructor = class.methods.iter().find(|it| it.name == "<init>").unwrap();
        assert_eq!(
            method_references(class, constructor).join(", "),
            expected,
            "{program}"
        );
    }
    // Only a constructor that calls the superclass stores the instance, and does so first.
    let program = "class A { class B { B(int x, double y, int z) { int w = z; } \
         B() { this(1, 2, 3); } Object f() { return A.this; } } }";
    let classes = accept(&library, program);
    let class = class(&classes, "A$B");
    let references =
        |descriptor| method_references(class, method(class, "<init>", descriptor)).join(", ");
    assert_eq!(
        references("(LA;IDI)V"),
        format!("{checked}, putfield A$B.this$0:LA;, special java/lang/Object.<init>:()V")
    );
    assert_eq!(references("(LA;)V"), "special A$B.<init>:(LA;IDI)V");
    let long = method(class, "<init>", "(LA;IDI)V");
    assert_eq!(long.max_locals, 7);
}

#[test]
fn an_enclosing_instance_is_used_only_where_there_is_one() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`In` is an inner class, which needs an enclosing instance",
                &[
                    "class A { class In {} static void f() { new ¦In(1); } }",
                    "class A { class In {} static class B { void f() { new ¦In(); } } }",
                    "class A { class In {} } class X { void f() { new A.¦In(); } }",
                    "class A { class In {} A(In x) {} A() { this(new ¦In()); } }",
                    "class A { class In {} class B extends A { static void f() { new ¦In(); } } }",
                    // The own instance of `B` does not exist yet, and no other class counts.
                    "class A { class In {} class B extends A { B(In x) {} B() { this(new ¦In()); } } }",
                    "class A { class In {} } class C { class B extends A { B(int x) {} B() { this(g(new ¦In())); } static int g(A.In x) { return 1; } } }",
                    "class A { private class In {} static class B extends A { void f() { new ¦In(); } } }",
                    "class A { static class In2 { class In {} } class B extends In2 { static class C { void f() { new ¦In(); } } } }",
                    "class A { static int x = new ¦In().hashCode(); class In {} }",
                ],
            ),
            (
                SemanticError,
                "`A.In` is an inner class, which needs an enclosing instance",
                &[
                    "class A { class In {} static class ¦B extends In {} }",
                    "class A { class In {} } class ¦X extends A.In {}",
                    "class A { class In {} } class X extends A.In { ¦X() {} }",
                    "class A { class In {} } class X extends A.In { X() { ¦super(1); } }",
                ],
            ),
            (
                SemanticError,
                "`A.S.In` is an inner class, which needs an enclosing instance",
                &["class A { static class S { class In {} } class ¦B extends S.In {} }"],
            ),
            (
                SemanticError,
                "`A.this` cannot be referenced from a static context",
                &[
                    "class A { static class B { Object f() { return ¦A.this; } } }",
                    "class A { static Object f() { return ¦A.this; } }",
                    "class A { class B { static Object f() { return ¦A.this; } } }",
                    "class A { class B { static class C { Object f() { return ¦A.this; } } } }",
                ],
            ),
            (
                SemanticError,
                "`A.this` cannot be referenced before the constructor call returns",
                &["class A { A(Object x) {} A() { this(¦A.this); } }"],
            ),
            (
                SemanticError,
                "`B.this` cannot be referenced before the constructor call returns",
                &["class A { class B { B(Object x) {} B() { this(¦B.this); } } }"],
            ),
            (
                SemanticError,
                "`X` does not enclose the code",
                &[
                    "class A { class B { Object f() { return ¦X.this; } } } class X {}",
                    "class X {} class A extends X { Object f() { return ¦X.this; } }",
                    "class A { class X {} Object f() { return ¦X.this; } }",
                ],
            ),
            (
                SemanticError,
                "non-static field `x` cannot be referenced from a static context",
                &[
                    "class A { int x; class B { static int f() { return ¦x; } } }",
                    "class A { int x; class B { static class C { int f() { return ¦x; } } } }",
                    "class A { int x; class B { static int y = ¦x; } }",
                ],
            ),
            (
                SemanticError,
                "non-static method `m` cannot be referenced from a static context",
                &["class A { void m() {} class B { static void f() { ¦m(); } } }"],
            ),
        ],
    );
    // The enclosing instances exist before the constructor call returns.
    for program in [
        "class A { int x; class B { B(int y) {} B() { this(x + A.this.x++ + (x = 2)); } } }",
        "class A { int m() { return 1; } class B { B(int y) {} B() { this(m()); } } }",
        // An own field can be assigned there, and `A.this.x` is no forward reference.
        "class A { class B { int x; B(int y) {} B() { this(B.this.x = 5); } } }",
        "class A { int y = A.this.x; int x; }",
        "class A { class In {} class B { B(In y) {} B() { this(new In()); } } }",
        "class A { class In {} static class S { S(In y) {} } class B extends S { B() { super(new In()); } } }",
        "class A { class In {} class B extends In { B(A a) { a.super(); } B() { A.this.super(); } } }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn qualifiers_and_member_names_are_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find symbol `In`",
                &[
                    "class A { void f(A a) { a.new ¦In(); } } class In {}",
                    "class A { private class In {} } class X extends A { void f(X x) { x.new ¦In(); } }",
                    "class A { void f(int a) { a.new ¦In(); } }",
                    "class A { class In {} void f(A[] a) { a.new ¦In(); } }",
                    "class A { class In {} void f() { null.new ¦In(); } }",
                ],
            ),
            (
                SemanticError,
                "`In` is static and takes no enclosing instance",
                &[
                    "class A { static class In {} void f(A a) { a.new ¦In(); } }",
                    "class A { interface In {} void f(A a) { a.new ¦In(); } }",
                ],
            ),
            (
                SemanticError,
                "`In` is abstract and cannot be instantiated",
                &["class A { abstract class In {} void f(A a) { a.new ¦In(); } }"],
            ),
            (
                SemanticError,
                "cannot find constructor `In` with 1 argument(s)",
                &[
                    "class A { class In { In() {} } void f(A a) { a.new ¦In(a); } }",
                    // The enclosing instance is missing too.
                    "class A { class In {} static void f() { new ¦In(1) {}; } }",
                ],
            ),
            (
                SemanticError,
                "`P` takes no enclosing instance",
                &["class P {} class B extends P { B(P a) { ¦a.super(); } }"],
            ),
            (
                SemanticError,
                "`A.P` takes no enclosing instance",
                &["class A { static class P {} class B extends P { B(A a) { ¦a.super(); } } }"],
            ),
            (
                SemanticError,
                "the enclosing instance of `A.In` must be a `A`, not a `X`",
                &["class A { class In {} } class X extends A.In { X a; X(X b) { b¦.a.super(); } }"],
            ),
            (
                SemanticError,
                "`this` cannot be referenced before the constructor call returns",
                &["class A { class In extends A { In() { ¦this.super(); } } }"],
            ),
            (
                SemanticError,
                "a constructor call must be a statement of a constructor body",
                &["class A { class In {} class B extends In { void f(A a) { ¦a.super(); } } }"],
            ),
            (
                SemanticError,
                "cannot assign a value to final variable `x`",
                &[
                    "class A { final int x = 1; class B { void f() { ¦x = 2; } } }",
                    "class A { final int x; A() { x = 1; } class B { B() { ¦x = 2; } } }",
                    "class A { final int x; A() { A.this¦.x = 1; } }",
                ],
            ),
            (
                SemanticError,
                "cannot select `In` from a value of type `r.Hidden`, which is not public in its package",
                &[
                    "package q; class X { void f(r.Open o) { o.hidden().new ¦In(); } } | package r; public class Open { public Hidden hidden() { return null; } } | package r; class Hidden { public class In {} }",
                ],
            ),
            (
                ParseError,
                "`super` cannot precede `.new`",
                &[
                    "class A { class In {} void f() { super.¦new In(); } }",
                    "class A implements I { class In {} void f() { I.super.¦new In(); } } interface I {}",
                ],
            ),
            (
                ParseError,
                "expected `(`, found `.`",
                &["class A { class In {} void f(A a) { a.new A¦.In(); } }"],
            ),
            (
                ParseError,
                "expected `(`, found `[`",
                &["class A { class In {} void f(A a) { a.new In¦[1]; } }"],
            ),
            (
                ParseError,
                "expected identifier, found `int`",
                &["class A { class In {} void f(A a) { a.new¦ int[1]; } }"],
            ),
            (
                ParseError,
                "expected `;`, found `.`",
                &[
                    "class A { class In {} class B extends In { B() { super¦.super(); } } }",
                    "class A { class In {} class B extends In { B(A a, A b) { b = a¦.super(); } } }",
                ],
            ),
            (
                SemanticError,
                "left-hand side must be a variable",
                &["class A { class B { void f() { A¦.this = null; } } }"],
            ),
            (
                SemanticError,
                "cannot assign `int` to `byte`",
                &["class A { final int K = 1; class B { byte f() { return A.this¦.K; } } }"],
            ),
            (
                ParseError,
                "a resource must be a declaration, a variable, or a field",
                &[
                    "class A implements AutoCloseable { public void close() {} void f() { try (¦A.this) {} } }",
                ],
            ),
            (
                ParseError,
                "only the name of a type can precede `.this` or `.super`",
                &[
                    "class A { Object f() { return f().¦this; } }",
                    "class A { Object f() { return (A).¦this; } }",
                ],
            ),
        ],
    );
}

/// `l.Room` with inner classes, `l.Box` with type parameters, and files that contradict others.
fn inner_class_files() -> (Root, Library) {
    let member = |class: ClassSpec, flags: u16, outer: &str, name: &str| {
        let inner = format!("{outer}${name}");
        class.inner(flags, &inner, Some(outer), Some(name))
    };
    let open = |name: &str| ClassSpec::new(PUBLIC, name).method(PUBLIC, "<init>", "()V");
    let room = ["In", "Fixed", "Listed", "Bare", "Face", "Kept", "Last"]
        .iter()
        .fold(open("l/Room"), |class, name| match *name {
            "Fixed" => member(class, PUBLIC | STATIC, "l/Room", name),
            "Kept" => member(class, PROTECTED, "l/Room", name),
            "Last" => member(class, PUBLIC | FINAL, "l/Room", name),
            _ => member(class, PUBLIC, "l/Room", name),
        });
    let inner = |name: &str| {
        let class = ClassSpec::new(PUBLIC, &format!("l/Room${name}"));
        member(class, PUBLIC, "l/Room", name)
    };
    let root = Root::with(&[
        room,
        inner("In")
            .method(PUBLIC, "<init>", "(Ll/Room;)V")
            .method(PUBLIC, "<init>", "(Ll/Room;Ll/Room;)V")
            .method(PUBLIC, "<init>", "(Ll/Room;IJ)V")
            .throws(&["java/io/IOException"])
            .method(PROTECTED, "<init>", "(Ll/Room;Ljava/lang/String;)V"),
        member(open("l/Room$Fixed"), PUBLIC | STATIC, "l/Room", "Fixed"),
        // A signature that has the enclosing instance too.
        inner("Listed")
            .method(PUBLIC, "<init>", "(Ll/Room;Ljava/lang/Object;)V")
            .signed("(Ll/Room;Ljava/lang/Object;)V")
            // An array is no enclosing instance.
            .method(PUBLIC, "<init>", "([Ll/Room;Ljava/lang/Object;)V"),
        // One constructor does not take the enclosing instance.
        inner("Bare")
            .method(PUBLIC, "<init>", "(I)V")
            .method(PUBLIC, "<init>", "(Ll/Room;I)V")
            .method(PUBLIC, "<init>", "(Ll/Room;)V"),
        member(
            ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "l/Room$Face"),
            PUBLIC,
            "l/Room",
            "Face",
        ),
        member(
            ClassSpec::new(PUBLIC, "l/Room$Kept"),
            PROTECTED,
            "l/Room",
            "Kept",
        )
        .method(PROTECTED, "<init>", "(Ll/Room;)V"),
        member(
            ClassSpec::new(PUBLIC | FINAL, "l/Room$Last"),
            PUBLIC | FINAL,
            "l/Room",
            "Last",
        )
        .method(PUBLIC, "<init>", "(Ll/Room;)V"),
        open("l/Sub").extends("l/Room"),
        // This class claims a member of `l.Room`.
        open("l/Thief").inner(PUBLIC, "l/Room$In", Some("l/Thief"), Some("In")),
        member(
            ClassSpec::new(PUBLIC, "l/Box").signed("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
            PUBLIC,
            "l/Box",
            "Item",
        ),
        member(
            member(
                ClassSpec::new(PUBLIC, "l/Box$Item"),
                PUBLIC,
                "l/Box",
                "Item",
            ),
            PUBLIC,
            "l/Box$Item",
            "Leaf",
        )
        .method(PUBLIC, "<init>", "(Ll/Box;)V")
        .method(PUBLIC, "<init>", "(Ll/Box;Ljava/lang/Object;)V")
        .signed("(TT;)V"),
        ClassSpec::new(PUBLIC, "l/Words")
            .extends("l/Box")
            .signed("Ll/Box<Ljava/lang/String;>;"),
        member(
            member(
                ClassSpec::new(PUBLIC, "l/Box$Item$Leaf"),
                PUBLIC,
                "l/Box",
                "Item",
            ),
            PUBLIC,
            "l/Box$Item",
            "Leaf",
        )
        .method(PUBLIC, "<init>", "(Ll/Box$Item;)V"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

#[test]
fn constructors_of_class_files_take_the_enclosing_instance() {
    let (_root, library) = inner_class_files();
    for (program, class_name, expected) in [
        (
            "class X { void f(l.Room o) { o.new In(); } }",
            "X",
            "CHECK, special l/Room$In.<init>:(Ll/Room;)V",
        ),
        (
            "class X { void f(l.Sub o) { o.new In(); } }",
            "X",
            "CHECK, special l/Room$In.<init>:(Ll/Room;)V",
        ),
        (
            "class X { void f(l.Room o) { o.new In(o); } }",
            "X",
            "CHECK, special l/Room$In.<init>:(Ll/Room;Ll/Room;)V",
        ),
        (
            "class X { void f(l.Room o) throws java.io.IOException { o.new In(1, 2); } }",
            "X",
            "CHECK, special l/Room$In.<init>:(Ll/Room;IJ)V",
        ),
        (
            "class X extends l.Room { void f() { new In(); } }",
            "X",
            "special l/Room$In.<init>:(Ll/Room;)V",
        ),
        (
            "class X extends l.Room { class Y { void f() { new In(); } } }",
            "X$Y",
            "getfield X$Y.this$0:LX;, special l/Room$In.<init>:(Ll/Room;)V",
        ),
        (
            "class X extends l.Room { class Y extends In {} }",
            "X$Y",
            "CHECK, special l/Room$In.<init>:(Ll/Room;)V",
        ),
        (
            "class X extends l.Room.In { X(l.Room o) { o.super(\"\"); } }",
            "X",
            "CHECK, special l/Room$In.<init>:(Ll/Room;Ljava/lang/String;)V",
        ),
        (
            "class X extends l.Room { class Y extends Kept {} }",
            "X$Y",
            "CHECK, special l/Room$Kept.<init>:(Ll/Room;)V",
        ),
        (
            "class X extends l.Room { void f() { new Kept() {}; } }",
            "X$1",
            "CHECK, special l/Room$Kept.<init>:(Ll/Room;)V",
        ),
        (
            "class X { void f(l.Room o) { o.new In(\"\") {}; } }",
            "X$1",
            "CHECK, special l/Room$In.<init>:(Ll/Room;Ljava/lang/String;)V",
        ),
        (
            "class X { void f(l.Room o) { o.new Listed(o); } }",
            "X",
            "CHECK, special l/Room$Listed.<init>:(Ll/Room;Ljava/lang/Object;)V",
        ),
        (
            "class X { void f(l.Room o) { o.new Bare(); } }",
            "X",
            "CHECK, special l/Room$Bare.<init>:(Ll/Room;)V",
        ),
        (
            "class X { void f(l.Box b) { b.new Item().new Leaf(); } }",
            "X",
            "CHECK, special l/Box$Item.<init>:(Ll/Box;)V, special l/Box$Item$Leaf.<init>:(Ll/Box$Item;)V",
        ),
    ] {
        let classes = accept(&library, program);
        let class = class(&classes, class_name);
        let method = class.methods.iter().find(|it| it.name == "f");
        let method = method.unwrap_or_else(|| constructor(class));
        let found = method_references(class, method).join(", ");
        let null_check =
            "static java/util/Objects.requireNonNull:(Ljava/lang/Object;)Ljava/lang/Object;";
        assert_eq!(found.replace(null_check, "CHECK"), expected, "{program}");
    }
    // The parameter for the qualifier has the class that declares the superclass.
    let program = "class X { int k; void f(l.Sub o, long p) { o.new In(o) { long g() { return p + k; } }; } }";
    let classes = accept(&library, program);
    assert_eq!(
        constructor(class(&classes, "X$1")).descriptor,
        "(LX;Ll/Room;Ll/Room;J)V"
    );
}

#[test]
fn uses_of_inner_classes_of_class_files_are_checked() {
    let (_root, library) = inner_class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`In` is an inner class, which needs an enclosing instance",
                &[
                    "class X { void f() { new l.Room.¦In(); } }",
                    "class X { void f() { new l.Room.¦In() {}; } }",
                    "class X extends l.Room { static void f() { new ¦In(); } }",
                    // The instance would not be an `l.Room`.
                    "class X extends l.Thief { void f() { new l.Room.¦In(); } }",
                ],
            ),
            (
                SemanticError,
                "`l.Room.In` is an inner class, which needs an enclosing instance",
                &[
                    "class ¦X extends l.Room.In {}",
                    "class X extends l.Room { static class ¦Y extends In {} }",
                    "class X extends l.Thief { class ¦Y extends l.Room.In {} }",
                ],
            ),
            (
                SemanticError,
                "`Fixed` is static and takes no enclosing instance",
                &["class X { void f(l.Room o) { o.new ¦Fixed(); } }"],
            ),
            (
                SemanticError,
                "`Face` is static and takes no enclosing instance",
                &["class X { void f(l.Room o) { o.new ¦Face() {}; } }"],
            ),
            (
                SemanticError,
                "`Last` is final",
                &["class X { void f(l.Room o) { o.new ¦Last() {}; } }"],
            ),
            (
                SemanticError,
                "no suitable overload found for constructor `In`",
                &["class X { void f(l.Room o) { o.new ¦In(\"\"); } }"],
            ),
            (
                SemanticError,
                "the enclosing instance of `l.Room.In` must be a `l.Room`, not a `Object`",
                &["class X extends l.Room.In { X(Object o) { ¦o.super(); } }"],
            ),
            // A constructor without the enclosing instance stays a candidate.
            (
                UnsupportedSemantic,
                "a mismatch in the class files in a call of constructor `Bare` is unsupported",
                &["class X { void f(l.Room o) { o.new ¦Bare(1); } }"],
            ),
            // The type arguments of the enclosing class are not known.
            (
                UnsupportedSemantic,
                "a type argument whose effect is not known in a call of constructor `Item` is unsupported",
                &["class X { void f(l.Words o) { o.new ¦Item(\"\"); } }"],
            ),
            (
                UnsupportedSemantic,
                "extending the generic class `Item` is unsupported",
                &["class X { void f(l.Box b) { b.new ¦Item() {}; } }"],
            ),
            (
                UnsupportedSemantic,
                "extending the generic class `Leaf` is unsupported",
                &["class X { void f(l.Box b) { b.new Item().new ¦Leaf() {}; } }"],
            ),
        ],
    );
}

#[test]
fn the_enclosing_instance_counts_for_the_limit_of_parameters() {
    let (_root, library) = class_files();
    let program = |count: usize| {
        let parameters: Vec<String> = (0..count).map(|it| format!("int p{it}")).collect();
        format!(
            "class A {{ class B {{ ¦B({}) {{}} }} }}",
            parameters.join(", ")
        )
    };
    accept(&library, &program(253).replace('¦', ""));
    refuse(
        &library,
        &[(
            CodegenError,
            "method requires more than 255 parameter slots",
            &[&program(254)],
        )],
    );
}
