use super::class_path::jdk;
use super::exceptions::{accept_members, handlers_of, refuse_members};
use super::inheritance::{accept, refuse};
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::ParseError;

#[test]
fn a_synchronized_statement_locks_a_reference() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m(Object o) { synchronized (o) { } }",
            "void m(int[] a) { synchronized (a) { a = null; } }",
            "void m() { synchronized (\"a\") { } synchronized (this) { } synchronized (X.class) { } }",
            "void m(Integer i) { if (i == null) synchronized (i) { } }",
        ],
    );
    refuse_members(
        &library,
        "`synchronized` requires a value of a reference type",
        &[
            "void m() { ¦synchronized (1) { } }",
            "void m(boolean b) { ¦synchronized (b) { } }",
            "void m() { ¦synchronized (null) { } }",
        ],
    );
    refuse_members(
        &library,
        "void expression cannot be used as a value",
        &["void m() { ¦synchronized (m()) { } }"],
    );
    let refused = |message: &str, statement: &str| {
        let program = format!("class X {{ void m(Object o) {{ {statement} }} }}");
        refuse(&library, &[(ParseError, message, &[&program])]);
    };
    refused("expected LBrace, found Semicolon", "synchronized (o)¦;");
    refused("expected LParen, found LBrace", "synchronized ¦{ }");
    refused(
        "unexpected token in expression: RParen",
        "synchronized (¦) { }",
    );
    refused("expected LParen, found Class", "synchronized ¦class L { }");
    refused("expected LParen, found Colon", "synchronized¦: { }");
    refused(
        "`synchronized` cannot be used as an identifier",
        "int ¦synchronized = 1;",
    );
}

#[test]
fn a_synchronized_statement_completes_like_its_block() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m(Object o) { synchronized (o) { return 1; } }",
            "int m(Object o) { synchronized (o) { while (true) { } } }",
            "int m(Object o) { final int x; synchronized (o) { x = 1; } return x; }",
            "int m(Object o) { int x; synchronized ((x = 1) > 0 ? o : null) { x++; } return x; }",
            "void m(Object o) { final int x; synchronized (o) { if (o == null) { x = 1; return; } } x = 2; }",
            "void m(Object o) { L: synchronized (o) { break L; } }",
            "void m(Object o) { try { synchronized (o) { e(); } } catch (E x) { } }",
        ],
    );
    refuse_members(
        &library,
        "unreachable statement",
        &["void m(Object o) { synchronized (o) { return; } ¦o = null; }"],
    );
    refuse_members(
        &library,
        "local `x` might not have been initialized",
        &["void m(Object o) { int x; synchronized (o) { } ¦x++; }"],
    );
    refuse_members(
        &library,
        "variable `x` might already have been assigned",
        &["void m(Object o) { final int x; synchronized (o) { x = 1; } ¦x = 2; }"],
    );
    refuse_members(
        &library,
        "unreported checked exception thrown by method `e`",
        &["void m(Object o) { synchronized (o) { ¦e(); } }"],
    );
}

#[test]
fn each_way_out_unlocks_inside_the_protected_code() {
    let source = "class A { static int m(Object o, int i) {
 synchronized (o) {
  if (i > 0) return i;
 }
 return 0; } }";
    let a = &accept(&jdk(), source)[0];
    let method = a.methods.iter().find(|it| it.name == "m").unwrap();
    let code: Vec<_> = decode_instructions_with_pc(&method.code)
        .unwrap()
        .iter()
        .map(|&(pc, _)| format!("{:02x}", method.code[usize::from(pc)]))
        .collect();
    assert_eq!(
        format!("{} {:?}", code.join(" "), method.lines),
        "2a 59 4d c2 1b 9e 1b 3e 2c c3 1d ac 2c c3 a7 4e 2c c3 2d bf 03 ac \
         Some([(0, 2), (4, 3), (14, 4), (24, 5)])"
    );
    for (expected, body) in [
        (
            "5-7:10 any, 12-14:10 any / \
             2 5 / full [Integer Long java/lang/Object] [java/lang/Throwable], same",
            "synchronized (\"\") { } return 1;",
        ),
        (
            "5-10:13 any, 15-17:13 any / \
             2 5 / full [Integer Long java/lang/Object] [java/lang/Throwable]",
            "synchronized (\"\") { return a; }",
        ),
        (
            "5-11:31 any, 14-20:31 any, 23-28:31 any, 33-35:31 any / \
             2 5 / same, Append(13, [Object(\"java/lang/Object\")]), same, stack java/lang/Throwable, same, Chop(2, 1)",
            "while (true) { synchronized (\"\") { if (a > 0) break; if (a < 0) continue; a++; } } return a;",
        ),
        (
            "11-17:22 any, 24-27:22 any, 5-19:30 any, 22-30:30 any, 32-34:30 any / \
             2 6 / full [Integer Long java/lang/Object java/lang/Object] [java/lang/Throwable], full [Integer Long java/lang/Object] [java/lang/Throwable]",
            "synchronized (\"\") { synchronized (\"a\") { return a; } }",
        ),
        (
            "5-10:16 any, 18-20:16 any, 0-10:23 any, 16-23:23 any / \
             2 5 / full [Integer Long java/lang/Object] [java/lang/Throwable], full [Integer Long] [java/lang/Throwable]",
            "try { synchronized (\"\") { return a; } } finally { a++; }",
        ),
        (
            "5-8:16 any, 5-13:24 any, 16-24:24 any, 26-28:24 any / \
             2 5 / full [Integer Long java/lang/Object] [java/lang/Throwable], stack java/lang/Throwable",
            "synchronized (\"\") { try { return a; } finally { a++; } }",
        ),
        (
            "5-17:20 any, 22-24:20 any / \
             2 5 / Append(5, [Object(\"java/lang/Object\")]), same, same, stack java/lang/Throwable, same",
            "synchronized (\"\") { while (true) { if (a > 0) break; } } return a;",
        ),
    ] {
        assert_eq!(handlers_of(body), expected, "{body}");
    }
}

#[test]
fn a_synchronized_method_has_the_flag_and_its_bridge_has_not() {
    let source = "class A extends B { synchronized void a() { } \
        private static final synchronized void b() { } \
        public synchronized String c() { return null; } void d() { } } | \
        class B { synchronized void d() { } Object c() { return null; } }";
    let classes = accept(&jdk(), source);
    let flags = |class: usize| -> Vec<_> {
        let methods = classes[class].methods.iter();
        methods
            .map(|it| format!("{}{} {:#x}", it.name, it.descriptor, it.access_flags))
            .collect()
    };
    assert_eq!(
        flags(0),
        [
            "<init>()V 0x0",
            "a()V 0x20",
            "b()V 0x3a",
            "c()LString; 0x21",
            "d()V 0x0",
            "c()LObject; 0x1041",
        ]
        .map(|it| it
            .replace("LString", "Ljava/lang/String")
            .replace("LObject", "Ljava/lang/Object"))
    );
    assert_eq!(flags(1)[1], "d()V 0x20");
}
