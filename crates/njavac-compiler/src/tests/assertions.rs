use super::classes::member_operands;
use super::exceptions::{accept_members, refuse_members};
use super::inheritance::{accept, refuse};
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{ParseError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, jdk};
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PUBLIC, STATIC, SYNTHETIC, Value,
};

const FIELD: &str = "$assertionsDisabled:Z";

#[test]
fn an_assertion_has_a_boolean_condition_and_a_message_with_a_value() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m(boolean b) { assert b; assert b : 1; assert b ? b : !b : b ? 1 : 2; }",
            "void m(boolean b) { if (b) assert b; else assert !b : null; while (b) assert b; }",
            "int m() { assert false; return 1; }",
            "void m() { try { assert x() : 1; } catch (E x) { } } boolean x() throws E { return true; }",
            "void m() throws E { assert false : x(); } int x() throws E { return 1; }",
        ],
    );
    refuse_members(
        &library,
        "unreported checked exception thrown by method `x`",
        &[
            "void m() { assert ¦x(); } boolean x() throws E { return true; }",
            "void m() { assert false : ¦x(); } int x() throws E { return 1; }",
        ],
    );
    refuse_members(
        &library,
        "the resource `q` is neither `final` nor effectively final",
        &[
            "void m(Q q) { try (¦q) { } assert (q = null) == null; }",
            "void m(Q q) { try (¦q) { } assert false : (q = null); }",
        ],
    );
    refuse_members(
        &library,
        "assertion requires boolean operands",
        &[
            "void m() { assert ¦1; }",
            "void m() { assert ¦\"a\" : 1; }",
            "void m() { assert ¦null; }",
        ],
    );
    refuse_members(
        &library,
        "void expression cannot be used as a value",
        &[
            "void m() { assert m¦(); }",
            "void m() { assert false : m¦(); }",
        ],
    );
    accept(&library, "class X { void m(Boolean b) { assert b : 1; } }");
    let refused = |message: &str, statements: &[&str]| {
        let programs: Vec<_> = statements
            .iter()
            .map(|it| format!("class X {{ void m(boolean b) {{ {it} }} }}"))
            .collect();
        let programs: Vec<_> = programs.iter().map(String::as_str).collect();
        refuse(&library, &[(ParseError, message, &programs)]);
    };
    refused(
        "expected an expression, found `;`",
        &["assert ¦;", "assert b : ¦;"],
    );
    refused("expected `;`, found `:`", &["assert b : 1¦ : 2;"]);
    refused("expected `;`, found `}`", &["assert b¦ }"]);
}

#[test]
fn an_assertion_assigns_no_variable_after_it() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m(boolean b) { final int x; assert b : (x = 1); x = 2; }",
            "void m(boolean b) { final int x; assert b || (x = 1) > 0 : x; }",
            "void m(boolean b) { final int x; while (b) { assert b : (x = 1); } x = 2; }",
            "void m(boolean b) { int x; assert !b && (x = 1) > 0 || x() > 0; } int x() { return 1; }",
            "void m() { int x; assert true : x; }",
            "void m() { int x; assert (x = 1) > 0 : x; }",
        ],
    );
    refuse_members(
        &library,
        "local `x` might not have been initialized",
        &[
            "void m() { int x; assert (x = 1) > 0; ¦x++; }",
            "void m(boolean b) { int x; assert b : (x = 1); ¦x++; }",
            "void m(boolean b) { int x; assert b && (x = 1) > 0 : ¦x; }",
        ],
    );
    refuse_members(
        &library,
        "variable `x` might already have been assigned",
        &[
            "void m() { final int x; assert (x = 1) > 0; ¦x = 2; }",
            "void m(boolean b) { final int x; assert b && (x = 1) > 0; ¦x = 2; }",
            "void m(boolean b) { final int x; assert b || (x = 1) > 0 : (¦x = 2); }",
            "void m(boolean b) { final int x; try { assert b : (x = 1); } catch (Error e) { ¦x = 2; } }",
            "void m(boolean b) { final int x; try { assert b : (x = 1); } finally { ¦x = 2; } }",
        ],
    );
}

#[test]
fn the_message_selects_the_constructor_by_its_type() {
    let source = "class A { void m(boolean b, byte s, char c, long j, float f, double d, Object o, Integer i) { \
        assert b; assert b : b; assert b : s; assert b : (short) s; assert b : ((s)); assert b : 1; assert b : c; \
        assert b : j; assert b : f; assert b : d; assert b : null; assert b : o; assert b : i; } }";
    let a = &accept(&jdk(), source)[0];
    let expected: Vec<_> = [
        "", "Z", "I", "I", "I", "I", "C", "J", "F", "D", "Object", "Object", "Object",
    ]
    .iter()
    .flat_map(|it| {
        let parameter = it.replace("Object", "Ljava/lang/Object;");
        [
            format!("A.{FIELD}"),
            "java/lang/AssertionError".to_owned(),
            format!("java/lang/AssertionError.<init>({parameter})V"),
        ]
    })
    .collect();
    assert_eq!(member_operands(a, "m"), expected);
    let own = "class A { void m() { assert false; } } | class AssertionError {} | class Class {}";
    let a = &accept(&jdk(), own)[0];
    assert_eq!(member_operands(a, "m")[1], "java/lang/AssertionError");
    assert_eq!(
        member_operands(a, "<clinit>")[1],
        "java/lang/Class.desiredAssertionStatus()Z"
    );
}

#[test]
fn only_an_assertion_with_code_needs_the_field() {
    let library = jdk();
    let flags = |member: &str| {
        let class = &accept(&library, member)[0];
        let field = class
            .fields
            .iter()
            .find(|it| it.name.starts_with("$assertions"));
        let initialized = class.methods.iter().any(|it| it.name == "<clinit>");
        assert_eq!(field.is_some(), initialized, "{member}");
        field.map(|it| it.access_flags)
    };
    let in_class = Some(0x1018);
    for (expected, member) in [
        (in_class, "class A { void m(int i) { assert i > 0; } }"),
        (in_class, "class A { { assert false; } }"),
        (in_class, "class A { A() { assert false; } }"),
        (in_class, "class A { static { assert false; } }"),
        (
            in_class,
            "class A { void m() { if (true) { assert false; } } }",
        ),
        (
            in_class,
            "class A { void m() { if (false) { } else { assert false; } } }",
        ),
        (
            in_class,
            "class A { void m() { assert false; if (false) { assert false; } } }",
        ),
        (
            Some(0x1019),
            "interface A { static void m() { assert false; } }",
        ),
        (
            None,
            "class A { void m() { assert true : 1; assert true || m(1) == 1; } int m(int i) { return 1; } }",
        ),
        (
            in_class,
            "class A { void m() { if (f() && false) { assert false; } } boolean f() { return true; } }",
        ),
        (
            None,
            "class A { void m() { if (false) { assert false; } } }",
        ),
        (
            None,
            "class A { void m() { if (true) { } else { assert false; } } }",
        ),
        (
            in_class,
            "class A { void m() { if (true) return; assert false; } }",
        ),
        (
            None,
            "class A { void m() { try { } catch (RuntimeException e) { if (e != null) { assert false; } } } }",
        ),
    ] {
        assert_eq!(flags(member), expected, "{member}");
    }
}

#[test]
fn the_code_tests_the_field_and_then_the_condition() {
    let source = "class A {
 static int a = 1;
 static void none() {
  assert false; }
 static void one(boolean b) {
  assert b; }
 static void two(boolean b, int i) {
  assert b
   : i;
 } }";
    let a = &accept(&jdk(), source)[0];
    let code = |name: &str| {
        let method = a.methods.iter().find(|it| it.name == name).unwrap();
        let instructions = decode_instructions_with_pc(&method.code).unwrap();
        let opcodes: Vec<_> = instructions
            .iter()
            .map(|&(pc, _)| format!("{:02x}", method.code[usize::from(pc)]))
            .collect();
        format!("{} {:?}", opcodes.join(" "), method.lines)
    };
    assert_eq!(
        code("<clinit>"),
        "12 b6 04 82 b3 04 b3 b1 Some([(0, 1), (10, 2)])"
    );
    assert_eq!(code("none"), "b2 9a bb 59 b7 bf b1 Some([(0, 4)])");
    assert_eq!(code("one"), "b2 9a 1a 9a bb 59 b7 bf b1 Some([(0, 6)])");
    assert_eq!(
        code("two"),
        "b2 9a 1a 9a bb 59 1b b7 bf b1 Some([(0, 8), (19, 10)])"
    );
    assert_eq!(
        member_operands(a, "<clinit>")[..3],
        [
            "A",
            "java/lang/Class.desiredAssertionStatus()Z",
            "A.$assertionsDisabled:Z"
        ]
    );
}

#[test]
fn a_nested_class_has_the_status_of_the_top_level_class() {
    let source = "class A { static class B { static class C { void m() { assert false; } } } }";
    let classes = accept(&jdk(), source);
    assert_eq!(
        member_operands(&classes[2], "<clinit>"),
        [
            "A",
            "java/lang/Class.desiredAssertionStatus()Z",
            "A$B$C.$assertionsDisabled:Z"
        ]
    );
}

#[test]
fn an_assertion_does_not_initialize_an_interface() {
    let library = jdk();
    accept(
        &library,
        "interface A { int A = 1; default void m() { assert false; } } | \
         interface B { int B = g(); static int g() { assert false; return 1; } default void m() { assert true; } } | \
         interface C { int C = B.g(); default void m() { try { } catch (RuntimeException e) { assert false; } } }",
    );
    refuse(
        &library,
        &[(
            UnsupportedSemantic,
            "an assertion in an instance method of an interface with initializers is unsupported",
            &[
                "interface A { int A = 1, B = g(); static int g() { return 1; } default void m() { ¦assert false; } }",
                "interface A { Object A = null; private void m() { ¦assert false; } }",
            ],
        )],
    );
}

/// The assertion field of each class of the program that has one.
fn assertion_fields(library: &Library, program: &str) -> Vec<String> {
    let classes = accept(library, program);
    let fields = classes.iter().flat_map(|class| {
        let fields = class.fields.iter();
        let fields = fields.filter(|it| it.access_flags & SYNTHETIC != 0);
        fields.map(|it| format!("{}.{}", class.this_class, it.name))
    });
    fields.collect()
}

#[test]
fn the_field_does_not_hide_a_declared_one() {
    let library = jdk();
    let base = "class B { static boolean $assertionsDisabled; }";
    let check = "interface I { default void m() { assert false; } }";
    let flag =
        "interface F { boolean $assertionsDisabled = g(); static boolean g() { return true; } }";
    let rows: [(&str, &[&str]); 6] = [
        (
            "class C { boolean $assertionsDisabled, $assertionsDisabled$1; void m() { assert false; } }",
            &["C.$assertionsDisabled$2"],
        ),
        (
            "class B { static int $assertionsDisabled; } | \
             class C extends B { void m() { assert false; } }",
            &["C.$assertionsDisabled"],
        ),
        (
            "class B { void m() { assert false; } } | class C extends B { void m() { assert false; } }",
            &["B.$assertionsDisabled", "C.$assertionsDisabled"],
        ),
        (
            "{base} | class C extends B { } | class D extends C { void m() { assert false; } }",
            &["D.$assertionsDisabled$1"],
        ),
        (
            "{flag} | class C implements F { void m() { assert false; } }",
            &["C.$assertionsDisabled$1"],
        ),
        // No class can declare the field of an interface.
        (
            "{check} | interface J extends I { default void n() { assert false; } }",
            &["I.$assertions-disabled", "J.$assertions-disabled"],
        ),
    ];
    for (program, fields) in rows {
        let program = program
            .replace("{base}", base)
            .replace("{check}", check)
            .replace("{flag}", flag);
        assert_eq!(assertion_fields(&library, &program), fields, "{program}");
    }
}

#[test]
fn a_field_behind_a_synthetic_one_is_refused() {
    let class = |name: &str| ClassSpec::new(PUBLIC, name);
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let hidden = PUBLIC | STATIC | FINAL | SYNTHETIC;
    let root = Root::with(&[
        class("p/A")
            .field(PUBLIC | STATIC, "f", "Z")
            .field(PUBLIC | STATIC | FINAL, "K", "I")
            .constant(Value::Int(3)),
        class("p/B")
            .extends("p/A")
            .field(hidden, "f", "Z")
            .field(hidden, "K", "I"),
        class("p/C").extends("p/B"),
        class("p/Other").extends("p/A").field(hidden, "f", "I"),
        interface("p/I").field(hidden, "f", "Z"),
        interface("p/J").field(PUBLIC | STATIC | FINAL, "f", "Z"),
        class("p/D").extends("p/A").implements(&["p/I"]),
        // The superinterfaces are searched in the order of the declaration, each with its own
        // superinterfaces before the next.
        interface("p/Sub").implements(&["p/I"]),
        class("p/First").implements(&["p/Sub", "p/J"]),
        class("p/Second").implements(&["p/J", "p/I"]),
        class("p/S").field(hidden, "f", "Z"),
        class("p/E").extends("p/S").implements(&["p/J"]),
    ]);
    let library = root.library(&["d"]);
    refuse(
        &library,
        &[(
            UnsupportedSemantic,
            "the field `f` behind a synthetic field of a class file is unsupported",
            &[
                "class X { boolean m() { return p.B.¦f; } }",
                "class X extends p.B { boolean m() { return ¦f; } }",
                "class X { void m() { p.C.¦f = true; } }",
                "class X { boolean m() { return p.D.¦f; } }",
                "class X { boolean m() { return p.First.¦f; } }",
            ],
        )],
    );
    // The class file has no reference to a constant.
    accept(&library, "class X { int m() { return p.B.K; } }");
    for class in ["p.Other", "p.E", "p.Second"] {
        accept(
            &library,
            &format!("class X {{ boolean m() {{ return {class}.f; }} }}"),
        );
    }
}
