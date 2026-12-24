use super::class_path::jdk;
use super::classes::member_operands;
use super::exceptions::{accept_members, refuse_members};
use super::inheritance::{accept, refuse};
use crate::diagnostic::DiagnosticCode::{CodegenError, ParseError};

#[test]
fn a_class_literal_is_a_primary_that_starts_with_a_type() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "Object m() { return (Object) int.class; }",
            "Object m() { return (Object) java.lang.String[].class; }",
            "String m() { return void.class.getName() + (X[].class); }",
            "int m() { return boolean[][].class.getName().length(); }",
            "void m() { int.class.getName(); int[].class.getName(); int[] a; }",
            "void m() { void.class.getName(); X[].class.getName(); X[] a; }",
            "void m() { for (int.class.getName(); ; int[].class.getName()) { } }",
            "void m() { for (X[].class.getName(); ; void.class.getName()) { } }",
        ],
    );
    let refused = |message: &str, statements: &[&str]| {
        let programs: Vec<_> = statements
            .iter()
            .map(|it| format!("class X {{ void m(int[] a) {{ {it} }} }}"))
            .collect();
        let programs: Vec<_> = programs.iter().map(String::as_str).collect();
        refuse(&library, &[(ParseError, message, &programs)]);
    };
    refused(
        "only the name of a type can precede `[]` or `.class`",
        &[
            "Object o = this¦.class;",
            "Object o = super¦.class;",
            "Object o = a[0]¦.class;",
            "Object o = \"\"¦.class;",
            "Object o = (X)¦.class;",
            "Object o = m(a)¦.class;",
            "Object o = new X()¦.class;",
            "Object o = X.class¦.class;",
            "Object o = X.class¦[];",
        ],
    );
    refused(
        "expected Dot, found Semicolon",
        &[
            "Object o = X[]¦;",
            "Object o = int[]¦;",
            "Object o = void¦;",
        ],
    );
    refused(
        "expected Class, found Ident(\"x\")",
        &["int.¦x = 1;", "X[].¦x();", "void.¦x();"],
    );
    refused(
        "expected RBracket, found IntLit(1)",
        &["Object o = int[¦1].class;"],
    );
    refused(
        "expected Dot, found LBracket",
        &["Object o = void¦[].class;"],
    );
    refused("unexpected token in expression: Int", &["Object o = ¦int;"]);
    refused(
        "`var` cannot be used as a type name",
        &["Object o = ¦var.class;", "Object o = X.¦var[].class;"],
    );
}

#[test]
fn a_class_literal_names_a_type_and_is_no_variable() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "Class X, Object; Object m(int X) { return X.class; }",
            "Object m(int java) { return java.lang.String.class; }",
            "int f(Object a) { return 1; } String f(Class a) { return null; } String m() { return f(X.class); }",
        ],
    );
    refuse_members(
        &library,
        "cannot find symbol `x`",
        &[
            "Object m(int x) { return ¦x.class; }",
            "Object m(int x) { return ¦x[].class; }",
        ],
    );
    refuse_members(
        &library,
        "incompatible types: `Class` cannot be converted to `String`",
        &["void m() { Object ¦o = (String) X.class; }"],
    );
    refuse_members(
        &library,
        "left-hand side must be a variable",
        &["void m() { ¦X.class = null; }"],
    );
    let brackets = "[]".repeat(256);
    let program = format!("class X {{ Object m() {{ return ¦int{brackets}.class; }} }}");
    refuse(
        &library,
        &[(
            CodegenError,
            "array type exceeds JVM 255-dimension limit",
            &[&program],
        )],
    );
}

#[test]
fn a_class_literal_loads_a_constant_or_reads_a_field() {
    let source = "class A { \
            void named() { Object o = A.class; o = java.lang.Thread.class; } \
            void arrays() { Object o = A[].class; o = int[][].class; } \
            void primitives() { \
                Object o = boolean.class; o = byte.class; o = char.class; o = short.class; \
                o = int.class; o = long.class; o = float.class; o = double.class; o = void.class; } \
        }";
    let a = &accept(&jdk(), source)[0];
    assert_eq!(member_operands(a, "named"), ["A", "java/lang/Thread"]);
    assert_eq!(member_operands(a, "arrays"), ["[LA;", "[[I"]);
    let fields = [
        "Boolean",
        "Byte",
        "Character",
        "Short",
        "Integer",
        "Long",
        "Float",
        "Double",
        "Void",
    ]
    .map(|it| format!("java/lang/{it}.TYPE:Ljava/lang/Class;"));
    assert_eq!(member_operands(a, "primitives"), fields);
    let own = "class A { void f() { Object o = int.class; o = Integer.class; } } | class Integer {} | class Class {}";
    let a = &accept(&jdk(), own)[0];
    assert_eq!(
        member_operands(a, "f"),
        ["java/lang/Integer.TYPE:Ljava/lang/Class;", "Integer"]
    );
}
