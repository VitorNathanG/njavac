use super::class_path::compile;
use super::inheritance::accept;
use super::library_methods::jdk_without;

/// Classes with an expression `¦` that no path reaches. The compiler accepts them, because the
/// rules of the language do not count the code after `if (true) return;` as unreachable, and
/// have none on the expressions of a loop whose body does not complete (JLS 25 §14.22).
const CLASSES: [&str; 5] = [
    "class A { static { if (true) throw new RuntimeException(); } static Object o = ¦; }",
    "class A { { if (true) throw new RuntimeException(); } Object o = ¦; }",
    "class A { void m() { for (;; n(¦)) return; } void n(Object o) {} }",
    "class A { void m() { do { if (true) return; } while (¦ == null); } }",
    "class A { void m(int k) { \
     switch (k) { case 0: if (true) return; Object o = ¦; case 1: o = null; } } }",
];

#[test]
fn an_unreachable_expression_needs_no_constant_and_no_class() {
    let library = jdk_without("java/lang/Void");
    let compile = |class: &str, expression| {
        let source = class.replace('¦', expression);
        let units = compile(&library, &[&source]);
        let mut units = units.unwrap_or_else(|error| panic!("{source}: {error:?}"));
        units.remove(0).classes.remove(0).bytes
    };
    for class in CLASSES {
        let expected = compile(class, "null");
        for expression in [
            "\"text\"",
            "\"text\" + 1234567L + new int[1][2]",
            "(Object) 1234567.5",
            "(Integer) (Object) 7",
            "void.class",
            "new A()",
            "(Object) (new A() instanceof A)",
        ] {
            assert!(
                compile(class, expression) == expected,
                "{class}: {expression}"
            );
        }
    }
}

#[test]
fn an_unreachable_expression_can_use_enclosing_code() {
    let library = jdk_without("java/lang/Void");
    for class in &CLASSES[1..] {
        for expression in ["field", "parameter"] {
            let class = class.replace('¦', expression);
            let source = format!(
                "class O {{ private Object field; void f(Object parameter) {{ {class} }} }}"
            );
            accept(&library, &source);
        }
    }
}
