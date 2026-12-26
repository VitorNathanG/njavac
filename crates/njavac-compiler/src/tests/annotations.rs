use super::class_path::compile;
use super::inheritance::{class_files, refuse};
use crate::diagnostic::DiagnosticCode::{
    ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;

fn class_bytes(library: &Library, files: &[&str]) -> Vec<Vec<u8>> {
    let units = compile(library, files).unwrap_or_else(|error| panic!("{files:?}: {error:?}"));
    let classes = units.into_iter().flat_map(|unit| unit.classes);
    classes.map(|it| it.bytes).collect()
}

#[test]
fn override_changes_no_class_file() {
    let (_root, library) = class_files();
    let forms = [
        "@Override",
        "@Override()",
        "@java.lang.Override",
        "@ java . lang /* */ . Override ( )",
    ];
    // Each `#` is the place of an annotation.
    let programs: &[&[&str]] = &[
        &["class X { # public String toString() { return null; } }"],
        &["class X { public # final String toString() { return null; } }"],
        &["class X { public final # String toString() { return null; } }"],
        &["class X { # protected Object clone() { return null; } }"],
        &["abstract class X implements Runnable { # public abstract void run(); }"],
        &["class X implements Runnable { # public native void run(); }"],
        &["class X { Object o = new Object() { # public int hashCode() { return 1; } }; }"],
        &["class X { void f() { class L { # public int hashCode() { return 1; } } } }"],
        &["interface X { # int hashCode(); }"],
        &["interface X { void m(); interface J extends X { # default void m() { } } }"],
        &["class X { Object m() { return null; } \
             static class A extends X { } static class B extends A { # String m() { return null; } } }"],
        // The parameter of the overridden method has another erasure.
        &["class X extends g.Text { # public void put(String s) { } }"],
        // A field is no type name, and a class after the local one is not in scope there.
        &["class X { int Override; # public String toString() { return null; } }"],
        &[
            "class X { void f() { class L { # public int hashCode() { return 1; } } class Override { } } }",
        ],
        // The method of `a.A` has package access, and the class between is in another package.
        &[
            "package a; public class A { void m() { } }",
            "package b; public class B extends a.A { void m() { } }",
            "package a; class C extends b.B { # void m() { } }",
        ],
        &[
            "package a; public class A { void m() { } }",
            "package b; public class B extends a.A { }",
            "package a; class C extends b.B { # void m() { } }",
        ],
    ];
    for files in programs {
        let with =
            |text: &str| -> Vec<String> { files.iter().map(|it| it.replace('#', text)).collect() };
        let bytes = |text: &str| {
            let files = with(text);
            class_bytes(
                &library,
                &files.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        };
        let expected = bytes("");
        for form in forms {
            assert!(bytes(form) == expected, "{:?}", with(form));
        }
    }
}

#[test]
fn override_needs_an_overridden_method() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "method `equals` does not override a method",
                &["class X { ¦@Override public boolean equals(X other) { return true; } }"],
            ),
            (
                SemanticError,
                "method `m` does not override a method",
                &[
                    "class X { private void m() { } static class B extends X { ¦@Override void m() { } } }",
                    "interface X { static void m() { } interface J extends X { ¦@Override void m(); } }",
                    "interface X { private void m() { } interface J extends X { ¦@Override void m(); } }",
                    "class X { Object o = new Object() { ¦@Override void m() { } }; }",
                    "package a; public class A { void m() { } } \
                     | package b; class B extends a.A { ¦@Override void m() { } }",
                ],
            ),
            (
                SemanticError,
                "method `clone` does not override a method",
                &["interface X { ¦@Override Object clone(); }"],
            ),
            // The wrong name comes before the method that is not implemented.
            (
                SemanticError,
                "method `Run` does not override a method",
                &["class X implements Runnable { ¦@Override public void Run() { } }"],
            ),
            (
                SemanticError,
                "method `m` is static and cannot override a method",
                &[
                    "class X { ¦@Override static void m() { } }",
                    "class X { static void m() { } static class B extends X { ¦@Override static void m() { } } }",
                ],
            ),
            // Errors of the overriding come first.
            (
                SemanticError,
                "method `toString` has weaker access than the method of `java.lang.Object`",
                &["class X { @Override String ¦toString() { return null; } }"],
            ),
            (
                SemanticError,
                "method `m` is not static and cannot override the static method of `X`",
                &[
                    "class X { static void m() { } static class B extends X { @Override void ¦m() { } } }",
                ],
            ),
            (
                SemanticError,
                "method `id` has another result than the method of `g.Free`",
                &[
                    "class X extends g.Free { @Override public String ¦id(Object o) { return null; } }",
                ],
            ),
        ],
    );
}

#[test]
fn the_name_of_an_annotation_is_resolved() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`X.B.Override` is not an annotation interface",
                &["class X { static class B { static class Override { } } \
                     static class C extends B { ¦@Override public String toString() { return null; } } }"],
            ),
            (
                SemanticError,
                "`java.lang.Runnable` is not an annotation interface",
                &["class X { ¦@Runnable public String toString() { return null; } }"],
            ),
            (
                SemanticError,
                "cannot find symbol `Missing`",
                &["class X { @¦Missing public String toString() { return null; } }"],
            ),
            (
                SemanticError,
                "repeated annotation `Override`",
                &[
                    "class X { @Override ¦@Override public String toString() { return null; } }",
                    "class X { @Override public ¦@java.lang.Override() String toString() { return null; } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "the annotation `java.lang.Deprecated` is unsupported",
                &["class X { @Override ¦@Deprecated public String toString() { return null; } }"],
            ),
        ],
    );
}

#[test]
fn annotations_are_unsupported_elsewhere() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                UnsupportedSyntax,
                "an annotation is supported only on a method",
                &[
                    "¦@Deprecated class X { }",
                    "public ¦@Deprecated interface X { }",
                    "¦@Deprecated package p;",
                    "class X { ¦@Deprecated class In { } }",
                    "class X { ¦@Deprecated int x; }",
                    "class X { ¦@Deprecated X() { } }",
                    "class X { ¦@Override { } }",
                    "class X { void m() { ¦@Deprecated int x; } }",
                    "class X { void m() { final ¦@Deprecated int x = 1; } }",
                    "class X { void m() { ¦@Deprecated class L { } } }",
                    "class X { void m() { abstract strictfp ¦@Deprecated class L { } } }",
                ],
            ),
            (
                UnsupportedSyntax,
                "the elements of an annotation are unsupported",
                &["class X { @SuppressWarnings¦(\"x\") void m() { } }"],
            ),
            (
                UnsupportedSyntax,
                "`sealed`, `non-sealed`, and `strictfp` types are unsupported",
                &[
                    "¦sealed @Deprecated interface X permits Y { }",
                    "class X { ¦sealed @Deprecated interface I permits Y { } }",
                ],
            ),
            (
                UnsupportedSyntax,
                "expected `;`, found `@`; an annotation is supported only on a method",
                &["class X { int x ¦@Override public String toString() { return null; } }"],
            ),
            (
                UnsupportedSyntax,
                "expected `class`, found `@`; an annotation is supported only on a method",
                &["public ¦@interface X { }"],
            ),
            (
                UnsupportedSyntax,
                "expected an expression, found `@`; an annotation is supported only on a method",
                &[
                    "class X { void m() { for (¦@Deprecated int i = 0; ; ) { } } }",
                    "class X { void m() { try (¦@Deprecated X x = null) { } } }",
                    "class X { void m(Object o) { switch (o) { case ¦@Deprecated X x -> { } } } }",
                    "class X { Object o = (¦@Deprecated X) null; }",
                ],
            ),
            (
                UnsupportedSyntax,
                "switch pattern label is unsupported",
                &[
                    "class X { void m(Object o) { switch (o) { ¦case final @Deprecated X x -> { } } } }",
                ],
            ),
            (
                UnsupportedSyntax,
                "expected a type, found `@`; an annotation is supported only on a method",
                &[
                    "class X { ¦@interface A { } }",
                    "class X { void m(¦@Deprecated int x) { } }",
                    "class X { void m(final ¦@Deprecated int x) { } }",
                    "class X { void m() { for (final ¦@Deprecated int i = 0; ; ) { } } }",
                    "class X { void m(int[] a) { for (final ¦@Deprecated int x : a) { } } }",
                    "class X { void m() { try { } catch (¦@Deprecated RuntimeException e) { } } }",
                    "class X { boolean m(Object o) { return o instanceof ¦@Deprecated X; } }",
                    "class X { Object o = new ¦@Deprecated X(); }",
                    "class X { void m() throws ¦@Deprecated Exception { } }",
                    "class X extends ¦@Deprecated Object { }",
                ],
            ),
            (
                UnsupportedSyntax,
                "expected identifier, found `@`; an annotation is supported only on a method",
                &["class X { String ¦@Deprecated [] x; }"],
            ),
            // The error is about a token before the annotation.
            (
                ParseError,
                "expected an expression, found `;`",
                &["class X { int x = ¦; @Override public String toString() { return null; } }"],
            ),
            (
                ParseError,
                "expected a name after `@`, found `@`",
                &["class X { ¦@ @Override void m() { } }"],
            ),
            (
                ParseError,
                "`record` cannot be used as a type name",
                &["class X { @¦record @Override void m() { } }"],
            ),
        ],
    );
}
