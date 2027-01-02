use std::sync::LazyLock;

use super::library_rules::references_of;
use super::{DecodedFullClass, decode_full_class, source_error};
use crate::diagnostic::Diagnostic;
use crate::diagnostic::DiagnosticCode::{
    self, LexicalError, ParseError, SemanticError, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PUBLIC, library_of, standard_classes,
};

/// The standard classes and some sealed ones.
static SEALED: LazyLock<Library> = LazyLock::new(|| {
    let named = |flags: u16, name: &str| ClassSpec::new(flags, &format!("java/lang/{name}"));
    let class = |name: &str| named(PUBLIC, name);
    let last = |name: &str| named(PUBLIC | FINAL, name);
    let interface = |name: &str| named(PUBLIC | INTERFACE | ABSTRACT, name);
    let mut classes = standard_classes();
    classes.extend([
        last("Last"),
        // One of the permitted types is open.
        interface("Shape").permits(&["java/lang/Circle", "java/lang/Polygon"]),
        last("Circle").implements(&["java/lang/Shape"]),
        class("Polygon").implements(&["java/lang/Shape"]),
        // All are final, one of them only below another sealed interface.
        interface("Unit").permits(&["java/lang/Meter", "java/lang/Weight"]),
        last("Meter").implements(&["java/lang/Unit", "java/lang/Runnable"]),
        interface("Weight")
            .implements(&["java/lang/Unit"])
            .permits(&["java/lang/Gram"]),
        last("Gram").implements(&["java/lang/Weight"]),
        // Two paths lead to the only class.
        interface("Badge").permits(&["java/lang/Round", "java/lang/Flat"]),
        interface("Round")
            .implements(&["java/lang/Badge"])
            .permits(&["java/lang/Disc"]),
        interface("Flat")
            .implements(&["java/lang/Badge"])
            .permits(&["java/lang/Disc"]),
        last("Disc").implements(&["java/lang/Round", "java/lang/Flat"]),
        named(PUBLIC | ABSTRACT, "Coin").permits(&["java/lang/Cent"]),
        last("Cent").extends("java/lang/Coin"),
        interface("Torn").permits(&["java/lang/Absent"]),
        interface("Outside").permits(&["C"]),
        // Each permits the other one.
        interface("Loop").permits(&["java/lang/Back"]),
        interface("Back")
            .implements(&["java/lang/Loop"])
            .permits(&["java/lang/Loop"]),
    ]);
    library_of(&classes)
});

fn compile(source: &str) -> Result<DecodedFullClass, Diagnostic> {
    crate::compile(source, "C.java", &SEALED)
        .map(|classes| decode_full_class(&classes[0].bytes))
        .map_err(source_error)
}

#[test]
fn only_types_that_can_share_an_object_convert() {
    for (from, to, expected) in [
        ("Object", "Runnable", true),
        ("Runnable", "Object", true),
        ("Number", "Integer", true),
        ("Integer", "Long", false),
        ("Thread", "java.util.Map", true),
        ("Runnable", "java.util.Map", true),
        // A final class has no subclass that could implement the interface.
        ("Last", "Runnable", false),
        ("String", "Runnable", false),
        ("String", "CharSequence", true),
        // Source classes are open.
        ("C", "Runnable", true),
        ("C", "Thread", false),
        ("C", "D", false),
        ("Circle", "Runnable", false),
        ("Polygon", "Runnable", true),
        ("Shape", "Runnable", true),
        ("Shape", "Last", false),
        ("Shape", "Thread", false),
        ("Shape", "C", false),
        ("Unit", "Runnable", true),
        ("Weight", "Runnable", false),
        ("Weight", "Meter", false),
        ("Weight", "Shape", false),
        ("Unit", "Thread", false),
        ("Unit", "C", false),
        ("Badge", "Runnable", false),
        ("Round", "Flat", true),
        ("Coin", "Runnable", false),
        ("Torn", "Runnable", true),
        ("Torn", "Thread", true),
        ("Outside", "Runnable", true),
        ("Loop", "Runnable", true),
        ("Runnable[]", "C[]", true),
        ("Runnable[]", "Last[]", false),
        ("int[]", "int[]", true),
        ("int[]", "long[]", false),
        ("int[]", "Object[]", false),
        ("int[][]", "Object[]", true),
        ("Object", "int[][]", true),
        ("Cloneable", "int[]", true),
        ("java.io.Serializable", "C[]", true),
        ("Runnable", "int[]", false),
        ("C", "int[]", false),
    ] {
        for (from, to) in [(from, to), (to, from)] {
            for body in [
                format!("{to} f({from} x) {{ return ({to}) x; }}"),
                format!("boolean f({from} x) {{ return x instanceof {to}; }}"),
                format!("boolean f({from} x, {to} y) {{ return x == y; }}"),
            ] {
                let found = compile(&format!("class C {{ {body} }} class D {{}}"));
                let code = found.err().map(|error| error.code);
                assert_eq!(code, (!expected).then_some(SemanticError), "{body}");
            }
        }
    }
    // The type of a conditional expression can stand for several interfaces.
    for (operand, to, expected) in [
        ("b ? \"a\" : i", "Runnable", true),
        ("b ? \"a\" : i", "Last", false),
        ("b ? i : l", "java.util.Date", true),
        ("b ? i : l", "Error", true),
        ("b ? i : l", "Last", false),
    ] {
        let source = format!(
            "class C {{ Object f(boolean b, int[] i, long[] l) {{ return ({to}) ({operand}); }} }}"
        );
        let code = compile(&source).err().map(|error| error.code);
        assert_eq!(code, (!expected).then_some(SemanticError), "{source}");
    }
}

#[test]
fn a_cast_is_checked_unless_the_type_is_known() {
    for (members, expected) in [
        (
            "String f(Object o) { return (String) o; }",
            &["checkcast java/lang/String"][..],
        ),
        (
            "Object f(String s) { return (Object) (CharSequence) s; }",
            &[],
        ),
        (
            "int f() { return ((String) null).length(); }",
            &[
                "checkcast java/lang/String",
                "virtual java/lang/String.length:()I",
            ],
        ),
        (
            "int f(Object o) { return ((int[][]) o)[0].length; }",
            &["checkcast [[I"],
        ),
        (
            "void f(Object o) { ((Runnable) o).run(); }",
            &[
                "checkcast java/lang/Runnable",
                "interface java/lang/Runnable.run:()V",
            ],
        ),
        // The type of the cast selects the method.
        (
            "void f(String s) { System.out.print((Object) s); }",
            &[
                "getstatic java/lang/System.out:Ljava/io/PrintStream;",
                "virtual java/io/PrintStream.print:(Ljava/lang/Object;)V",
            ],
        ),
        // `null` is an instance of no type, so the answer is not known.
        (
            "boolean f(String s) { return s instanceof Object; }",
            &["instanceof java/lang/Object"],
        ),
        (
            "int f(Object o) { return !(o instanceof int[]) && o != null ? 1 : 2; }",
            &["instanceof [I"],
        ),
        (
            "boolean f(Object o, boolean b) { return b == o instanceof String | true; }",
            &["instanceof java/lang/String"],
        ),
        (
            "boolean f(Object o, String s) { return s + o instanceof String; }",
            &[
                "static java/lang/String.valueOf:(Ljava/lang/Object;)Ljava/lang/String;",
                "instanceof java/lang/String",
            ],
        ),
    ] {
        let class = compile(&format!("class C {{ {members} }}"));
        let class = class.unwrap_or_else(|error| panic!("{members}: {}", error.message));
        assert_eq!(references_of(&class), expected, "{members}");
    }
}

#[test]
fn only_a_cast_to_string_is_constant() {
    let class = compile(
        "class C { static final String A = (String) \"a\" + 1; static final Object B = (Object) \"b\"; \
         static final String D = (String) null; static final boolean E = \"e\" instanceof String; \
         void f(String s) { switch (s) { case (String) \"c\": } } }",
    )
    .unwrap();
    let constant = |index: usize| class.fields[index].constant_value.is_some();
    assert_eq!([0, 1, 2, 3].map(constant), [true, false, false, false]);
}

#[test]
fn a_name_in_parentheses_is_a_type_only_before_an_operand() {
    for body in [
        "int x = (i) + 1;",
        "int x = (i) - 1;",
        "(i)++;",
        "(i)--;",
        "boolean x = (o) instanceof String;",
        "boolean x = (i & 1) == 0;",
        "boolean x = (i < 1);",
        "int x = (a[0]);",
        "int x = (int) +i;",
        "Object x = (java.lang.Object) (o);",
        "Object x = (Object) new int[1];",
        "Object x = (Object) this;",
        "Object x = (Object[]) o;",
        "boolean x = !(boolean) !b;",
        "Object x = (Object) (Object) o;",
        "Object x = (Comparable<Comparable<?>>[]) o;",
        // The `>` that end type arguments are no part of the operator.
        "boolean x = o instanceof Comparable<?>==true;",
        "boolean x = null instanceof Comparable<Comparable<?>>==true;",
        "boolean x = null instanceof Comparable<Comparable<Comparable<?>>>==true;",
    ] {
        let source =
            format!("class C {{ void f(int i, int[] a, boolean b, Object o) {{ {body} }} }}");
        if let Err(error) = compile(&source) {
            panic!("{body}: {}", error.message);
        }
    }
    let refused: &[(DiagnosticCode, &str, &[&str])] = &[
        (
            LexicalError,
            "integer number too large",
            &["Object x = (Integer) ¦2147483648;"],
        ),
        (
            LexicalError,
            "long number too large",
            &["Object x = (Long) ¦9223372036854775808L;"],
        ),
        (
            SemanticError,
            "cannot find symbol `String`",
            &["Object x = (¦String) + 1;"],
        ),
        (
            SemanticError,
            "`instanceof` cannot test the type arguments of `Comparable` for a value of the type `Object`",
            &["boolean x = ¦o instanceof Comparable<String>;"],
        ),
        (
            ParseError,
            "expected an expression, found `=`",
            &["boolean x = o instanceof Comparable<?>= ¦= b;"],
        ),
        (
            UnsupportedSyntax,
            "a pattern after `instanceof` is unsupported",
            &[
                "boolean x = o instanceof String ¦s;",
                "boolean x = o instanceof String ¦_;",
                "boolean x = o instanceof ¦final String s;",
                "boolean x = o instanceof Point¦(int a);",
                "boolean x = o instanceof Comparable<?> ¦c;",
                "boolean x = i instanceof int ¦j;",
            ],
        ),
        (
            ParseError,
            "the type after `instanceof` must be a class, interface, or array type",
            &["boolean x = o instanceof ¦int;"],
        ),
        (
            SemanticError,
            "incompatible types: `int` cannot be converted to `Object`",
            &["boolean x = ¦i instanceof Object;"],
        ),
        (
            SemanticError,
            "incompatible types: `int` cannot be converted to `String`",
            &["Object x = (String) ¦i;"],
        ),
        (
            SemanticError,
            "not a statement expression",
            &["¦(Object) o;", "o ¦instanceof String;"],
        ),
        (
            SemanticError,
            "left-hand side must be a variable",
            &["¦(Object) o = null;"],
        ),
        (
            SemanticError,
            "cannot find symbol `Missing`",
            &[
                "Object x = (¦Missing) o;",
                "boolean x = o instanceof ¦Missing;",
            ],
        ),
    ];
    for (code, message, bodies) in refused {
        for body in *bodies {
            let marked = format!("class C {{ void f(int i, Object o) {{ {body} }} }}");
            let position = marked.find('¦').expect("the body marks its position");
            let error = compile(&marked.replacen('¦', "", 1)).err().expect(body);
            assert_eq!(
                (error.code, error.message.as_str(), error.span.start),
                (*code, *message, position),
                "{body}"
            );
        }
    }
}
