use super::class_path::library_failure;
use super::inheritance::accept;
use crate::library::Library;
use crate::test_library::{library_of, standard_classes};

pub(super) fn jdk_without(class: &str) -> Library {
    let mut classes = standard_classes();
    let count = classes.len();
    classes.retain(|it| it.name != class);
    assert_eq!(classes.len() + 1, count, "{class}");
    library_of(&classes)
}

#[test]
fn a_jdk_without_a_class_that_the_code_needs_is_an_error() {
    let of_resource = "interface R extends AutoCloseable { void close(); } \
        void m(R q) { try (q) { m(q); } }";
    for (class, members) in [
        (
            "java/lang/Throwable",
            "void m() { synchronized (this) { } }",
        ),
        (
            "java/lang/Throwable",
            "void m() { try { m(); } finally { m(); } }",
        ),
        // `close()` throws nothing, so that the analysis looks for no class of an exception.
        ("java/lang/Throwable", of_resource),
        ("java/lang/Error", "void m() { assert false; }"),
        ("java/lang/AssertionError", "void m() { assert false; }"),
        ("java/lang/Class", "void m() { assert false; }"),
        ("java/lang/Integer", "Object m() { return int.class; }"),
        ("java/lang/Void", "Object m() { return void.class; }"),
        (
            "java/util/Objects",
            "class In {} Object m(A a) { return a.new In(); }",
        ),
    ] {
        let source = format!("class A {{ {members} }}");
        let (_, reason) = library_failure(&jdk_without(class), &source);
        assert_eq!(reason, format!("{class}: the class is missing"), "{source}");
    }
}

#[test]
fn only_code_that_is_generated_needs_the_classes() {
    let library = jdk_without("java/lang/Throwable");
    accept(
        &library,
        "class A { void m() { if (false) synchronized (this) { } } }",
    );
    accept(
        &library,
        "class A { void m() { try { m(); } finally { } } }",
    );
    let library = jdk_without("java/lang/AssertionError");
    accept(
        &library,
        "class A { void m() { assert true; if (false) assert false; } }",
    );
}
