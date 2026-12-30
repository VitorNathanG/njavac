use super::class_path::{self, references};
use super::{DecodedFrame, DecodedFullClass, DecodedMethod, compile, decode_full_class};
use crate::classfile::VerificationType;
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{
    self, CodegenError, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::test_library::{
    ABSTRACT, ClassSpec, INTERFACE, PUBLIC, library_of, source_error, standard, standard_classes,
};

const GETSTATIC: u8 = 0xb2;
const GETFIELD: u8 = 0xb4;
const PUTFIELD: u8 = 0xb5;
const RETURN: u8 = 0xb1;

/// Check that each class body is refused with `code` and the message of its row.
fn assert_rejections(code: DiagnosticCode, rows: &[(&str, &[&str])]) {
    for (message, class_bodies) in rows {
        for body in *class_bodies {
            let err = compile(
                &format!("public class Negative {{ {body} }}"),
                "Negative.java",
            )
            .expect_err(body);
            assert_eq!((err.code, err.message.as_str()), (code, *message), "{body}");
        }
    }
}

fn compile_body(body: &str) -> DecodedFullClass {
    let bytes = compile(&format!("public class C {{ {body} }}"), "C.java")
        .unwrap_or_else(|err| panic!("{body}: {:?}: {}", err.code, err.message));
    decode_full_class(&bytes)
}

fn method<'c>(class: &'c DecodedFullClass, name: &str, descriptor: &str) -> &'c DecodedMethod {
    class
        .methods
        .iter()
        .find(|method| method.name == name && method.descriptor == descriptor)
        .unwrap_or_else(|| panic!("no method {name}{descriptor}"))
}

fn count_opcode(method: &DecodedMethod, opcode: u8) -> usize {
    decode_instructions_with_pc(&method.code)
        .expect("well-formed method code")
        .iter()
        .filter(|&&(pc, _)| method.code[usize::from(pc)] == opcode)
        .count()
}

#[test]
fn static_contexts_have_no_current_object() {
    assert_rejections(
        SemanticError,
        &[
            (
                "non-static field `x` cannot be referenced from a static context",
                &[
                    "int x; static int f() { return x; }",
                    "int x; static void f() { x = 1; }",
                    "int x; static void f() { x++; }",
                ],
            ),
            (
                "`this` cannot be referenced from a static context",
                &[
                    "int x; static int f() { return this.x; }",
                    "int x; static void f() { this.x = 1; }",
                    "static Negative c = this;",
                    "static { this.toString(); }",
                ],
            ),
            (
                "non-static field `x` cannot be referenced through the class name",
                &[
                    "int x; static int f() { return Negative.x; }",
                    "int x; int f() { return Negative.x; }",
                ],
            ),
            (
                "non-static method `f` cannot be referenced from a static context",
                &[
                    "int f() { return 1; } static int g() { return f(); }",
                    "int f() { return 1; } int g() { return Negative.f(); }",
                ],
            ),
            (
                "non-static method `toString` cannot be referenced from a static context",
                &[
                    "static void f() { toString(); }",
                    "void f() { Negative.toString(); }",
                ],
            ),
            (
                "non-static method `hashCode` cannot be referenced from a static context",
                &["static int f() { return hashCode(); }"],
            ),
            (
                "non-static field `y` cannot be referenced from a static context",
                &["int y = 1; static int x = y;"],
            ),
            ("not a statement expression", &["void f() { this; }"]),
            (
                "left-hand side must be a variable",
                &[
                    "void f() { this = null; }",
                    "void f() { this += \"a\"; }",
                    "void f() { (this)++; }",
                ],
            ),
            (
                "non-static method `notify` cannot be referenced from a static context",
                &["static void f() { notify(); }"],
            ),
            (
                "non-static method `getClass` cannot be referenced from a static context",
                &["void f() { Negative.getClass(); }"],
            ),
        ],
    );
    assert_rejections(
        ParseError,
        &[
            (
                "expected identifier, found `this`",
                &["void f() { int this = 1; }", "void f(Negative this) {}"],
            ),
            (
                "expected identifier, found `<`",
                &["void f() { this.<String>f(); }"],
            ),
        ],
    );
}

#[test]
fn constructor_declarations_and_calls_are_checked() {
    assert_rejections(
        ParseError,
        &[
            (
                "modifier `static` not allowed on constructor",
                &["static Negative() {}"],
            ),
            (
                "modifier `synchronized` not allowed on constructor",
                &["synchronized Negative() {}"],
            ),
            ("expected `{`, found `;`", &["Negative();"]),
            ("expected `;`, found `}`", &["Negative() { super() }"]),
            ("expected identifier, found `(`", &["Other() {}"]),
            (
                "expected an expression, found `<`",
                &["Negative(int a) {} Negative() { <String>this(1); }"],
            ),
            (
                "expected an expression, found `super`",
                &["Negative() { int x = super(); }"],
            ),
            (
                "modifier `final` not allowed on constructor",
                &["final Negative() {}"],
            ),
            (
                "conflicting access modifier `private`",
                &["public private Negative() {}"],
            ),
        ],
    );
    assert_rejections(
        SemanticError,
        &[
            (
                "duplicate constructor signature",
                &[
                    "Negative() {} Negative() {}",
                    "Negative(int a) {} private Negative(int b) {}",
                ],
            ),
            ("duplicate parameter `a`", &["Negative(int a, int a) {}"]),
            ("duplicate local `a`", &["Negative(int a) { int a; }"]),
            (
                "cannot assign a value to final variable `a`",
                &["Negative(final int a) { a = 1; }"],
            ),
            (
                "cannot return a value from a void method",
                &["Negative() { return 1; }"],
            ),
            (
                "unreachable statement",
                &[
                    "Negative() { return; int x; }",
                    "Negative() { while (true) {} super(); }",
                    "Negative() { super(); return; super(); }",
                ],
            ),
            (
                "return before the constructor call",
                &[
                    "Negative() { return; super(); }",
                    "Negative(boolean b) { if (b) return; super(); }",
                    "Negative(int a) {} Negative(boolean b) { if (b) return; this(1); }",
                ],
            ),
            (
                "the constructor of `java.lang.Object` takes no arguments",
                &[
                    "Negative() { super(1); }",
                    "Negative() { int x = 1; super(1); }",
                ],
            ),
            (
                "recursive constructor invocation",
                &[
                    "Negative() { this(); }",
                    "Negative() { this(1); } Negative(int a) { this(); }",
                    "Negative(String s) { this(); } Negative() { this(1); } Negative(int a) { this(); }",
                    "Negative() {} Negative(int a) { this(1L); } Negative(long a) { this(1); }",
                ],
            ),
            (
                "no suitable overload found for constructor `Negative`",
                &["Negative(int a) {} Negative() { this(\"a\"); }"],
            ),
            (
                "cannot find constructor `Negative` with 2 argument(s)",
                &["Negative(int a) {} Negative() { this(1, 2); }"],
            ),
            (
                "constructor body has more than one constructor call",
                &[
                    "Negative() { super(); super(); }",
                    "Negative() { int x = 1; super(); super(); }",
                    "Negative(int a) {} Negative() { this(1); this(1); }",
                    "Negative(int a) {} Negative() { this(1); super(); }",
                    "Negative(int a) {} Negative() { super(); this(1); }",
                ],
            ),
            (
                "a constructor call must be a statement of a constructor body",
                &[
                    "Negative(int a) {} Negative() { { this(1); } }",
                    "Negative(int a) {} void f() { this(1); }",
                    "Negative(int a) {} { this(1); }",
                    "{ super(); }",
                    "Negative() { { super(); } }",
                    "Negative() { if (true) super(); }",
                    "void f() { super(); }",
                    "static { super(); }",
                ],
            ),
            (
                "cannot find method `Negative` with 0 argument(s)",
                &["void f() { Negative(); }"],
            ),
        ],
    );
    assert_rejections(
        UnsupportedSemantic,
        &[(
            "constructor call after another statement is unsupported",
            &[
                "Negative(int a) {} Negative() { int x = 1; this(x); }",
                "final int x; Negative(int a) { x = a; } Negative() { int a = 1; this(a); a = x; return; }",
                "final int x; Negative() { x = 1; super(); int y = x; }",
                "Negative() { int x = 1; super(); }",
                "Negative() { ; super(); }",
            ],
        )],
    );
    assert_rejections(
        UnsupportedSyntax,
        &[(
            "generic member declaration is unsupported",
            &["<T> Negative() {}"],
        )],
    );
}

#[test]
fn object_creation_selects_a_constructor() {
    assert_rejections(
        SemanticError,
        &[
            (
                "cannot find constructor `Negative` with 0 argument(s)",
                &["Negative(int a) {} void f() { new Negative(); }"],
            ),
            (
                "no suitable overload found for constructor `Negative`",
                &["Negative(int a) {} void f() { new Negative(\"a\"); }"],
            ),
            (
                "reference to constructor `Negative` is ambiguous",
                &[
                    "Negative(int a, long b) {} Negative(long a, int b) {} void f() { new Negative(1, 2); }",
                    "Negative(Negative a) {} Negative(String a) {} void f() { new Negative(null); }",
                    "Negative(Negative[] a) {} Negative(Negative a) {} void f() { new Negative(null); }",
                ],
            ),
            (
                "cannot find constructor `Negative` with 1 argument(s)",
                &["void Negative(int x) {} void f() { new Negative(1); }"],
            ),
            (
                "the constructor of `java.lang.Object` takes no arguments",
                &["void f() { new Object(1); }"],
            ),
            (
                "cannot assign `Negative` to `int`",
                &["int f() { return new Negative(); }"],
            ),
            (
                "cannot assign `Object` to `Negative`",
                &["void f() { Negative c = new Object(); }"],
            ),
            (
                "left-hand side must be a variable",
                &["void f() { new Negative()++; }"],
            ),
            (
                "local `x` might not have been initialized",
                &[
                    "Negative(boolean x) {} int f(boolean b) { int x; new Negative(b && (x = 2) > 1); return x; }",
                ],
            ),
        ],
    );
    assert_rejections(
        ParseError,
        &[(
            "expected a type, found `<`",
            &["void f() { new <String>Negative(); }"],
        )],
    );
    assert_rejections(
        UnsupportedSyntax,
        &[(
            "parameterized type is unsupported",
            &["void f() { new Negative<>(); }"],
        )],
    );
    for body in [
        "C(C a) {} C(Object a) {} void f() { new C(null); }",
        "C(int a) {} C(long a) {} C(double a) {} void f(byte b) { new C(b); new C(1L); new C(1f); }",
        "C(int x) {} C() {} int f() { int x; new C(x = 1); return x; }",
        "void f() { new Object(); Object o = new C(); }",
    ] {
        compile_body(body);
    }
}

#[test]
fn field_modifiers_are_checked() {
    assert_rejections(
        ParseError,
        &[(
            "illegal combination of modifiers: `final` and `volatile`",
            &["volatile final int x = 1;"],
        )],
    );
}

#[test]
fn instance_initializers_cannot_read_later_fields_by_simple_name() {
    assert_rejections(
        SemanticError,
        &[
            (
                "illegal forward reference to instance field `y`",
                &[
                    "int x = y; int y = 1;",
                    "int x = (y += 1); int y;",
                    "int x = y++; int y;",
                ],
            ),
            (
                "illegal forward reference to instance field `x`",
                &[
                    "int x = x + 1;",
                    "int x = (x = 1) + x;",
                    "int[] x = {x.length};",
                ],
            ),
            (
                "illegal forward reference to instance field `b`",
                &[
                    "int a = b, b = 1;",
                    "int a = b; final int b = 1;",
                    "{ int a = b; } int b;",
                    "{ b++; } int b;",
                    "{ b = b + 1; } int b;",
                    "{ b += 1; } int b;",
                ],
            ),
        ],
    );
    for body in [
        "int x = this.y; int y = 1;",
        "int x = (y = 1); int y;",
        "int x = (this.y += 1); int y;",
        "int x = y; static int y = 1;",
        "int x = f(); int f() { return y; } int y = 1;",
        "{ b = 1; this.b++; int a = this.b; } int b;",
    ] {
        compile_body(body);
    }
}

#[test]
fn values_of_the_source_class_convert_only_to_itself_and_object() {
    assert_rejections(
        SemanticError,
        &[
            (
                "cannot assign `String` to `Negative`",
                &[
                    "void f() { Negative c = \"a\"; }",
                    "void f(Negative c, boolean b) { Negative x = b ? c : \"a\"; }",
                ],
            ),
            (
                "cannot assign `Negative` to `String`",
                &["String x = this;"],
            ),
            (
                "cannot assign `Negative[]` to `Negative`",
                &["void f(Negative[] a) { Negative c = a; }"],
            ),
            (
                "cannot assign `Object` to `Negative`",
                &["void f() { Negative[] a = {new Object()}; }"],
            ),
            (
                "cannot assign `Object[]` to `Negative[]`",
                &["void f(Object[] a) { Negative[] b = a; }"],
            ),
            (
                "incomparable types: `Negative` and `String`",
                &["void f(Negative c) { boolean b = c == \"a\"; }"],
            ),
            (
                "invalid equality operands",
                &["void f(Negative c) { boolean b = c == 1; }"],
            ),
            (
                "incomparable types: `Negative` and `Negative[]`",
                &["void f(Negative c, Negative[] a) { boolean b = c == a; }"],
            ),
            (
                "incomparable types: `Negative[]` and `int[][]`",
                &["void f(Negative[] c, int[][] a) { boolean b = c == a; }"],
            ),
            (
                "incomparable types: `Negative[]` and `Negative[][]`",
                &["void f(Negative[] c, Negative[][] a) { boolean b = c == a; }"],
            ),
            (
                "invalid compound assignment operands",
                &["void f(Negative c) { c += \"a\"; }"],
            ),
            (
                "arithmetic operator requires numeric operands",
                &["void f(Negative c) { String s = c + c; }"],
            ),
            (
                "unary `-` requires numeric operands",
                &["void f(Negative c) { int x = -c; }"],
            ),
            (
                "if condition requires boolean operands",
                &["void f(Negative c) { if (c) {} }"],
            ),
            (
                "incompatible switch case label for reference selector",
                &[
                    "void f(Negative c) { switch (c) { case 1: } }",
                    "static Object k; void f(Object o) { switch (o) { case k: } }",
                ],
            ),
            (
                "the switch statement does not cover all possible input values",
                &["void f(Negative c) { switch (c) {} }"],
            ),
        ],
    );
    assert_rejections(
        UnsupportedSemantic,
        &[(
            "reference-type switch is unsupported",
            &["void f(Negative c) { switch (c) { default: } }"],
        )],
    );
    for body in [
        "void f(C[] a, C[][] b) { Object[] c = a; c = b; Object d = this; }",
        "void f(C c, boolean b) { boolean x = c == (b ? \"a\" : new String[1]); }",
        "void f(C c, String s) { s += c; Object o = s; o += c + s; o = b(c) ? c : s; } boolean b(C c) { return c != null; }",
    ] {
        compile_body(body);
    }
}

#[test]
fn static_finals_are_constants_only_through_the_class() {
    assert_rejections(
        SemanticError,
        &[
            (
                "cannot assign `int` to `byte`",
                &[
                    "static final int K = 1; byte b = this.K;",
                    "static final int K = 1; void f(Negative c) { byte b = c.K; }",
                ],
            ),
            (
                "switch case label must be a constant expression",
                &["static final int K = 1; void f(int x) { switch (x) { case this.K: } }"],
            ),
            (
                "missing return statement",
                &["static final boolean K = true; int f(Negative c) { while (c.K) {} }"],
            ),
            (
                "cannot assign a value to final variable `K`",
                &[
                    "static final int K = 1; void f(Negative c) { c.K++; }",
                    "static final int K = 1; void f() { this.K = 2; }",
                    "static final int K; static { Negative c = null; c.K = 1; }",
                    "static final int K; static { K = 1; } int x = K = 2;",
                    "static final int K; static { K = 1; } Negative() { K = 2; }",
                    "static final int K; static { K = 1; } void f() { K = 2; }",
                ],
            ),
        ],
    );
    for body in [
        "static final int K = 1; byte b = K; byte c = C.K;",
        "static final boolean K = true; int f() { while (C.K) {} }",
        "static final int K; static { C c = null; int x = c.K; K = 1; }",
        "static final int K; static { K = 1; } int x = K; int y = C.K; int f() { return K + C.K; }",
    ] {
        compile_body(body);
    }
}

#[test]
fn a_variable_named_like_the_class_hides_it() {
    assert_rejections(
        SemanticError,
        &[
            (
                "local `Negative` might not have been initialized",
                &["static int k; static void f() { Negative Negative; int b = Negative.k; }"],
            ),
            (
                "illegal forward reference to instance field `Negative`",
                &["static int k; int j = Negative.k; Negative Negative;"],
            ),
            (
                "non-static field `Negative` cannot be referenced from a static context",
                &["static int k; Negative Negative; static void f() { int b = Negative.k; }"],
            ),
            (
                "cannot assign `int` to `byte`",
                &["static final int K = 1; void f(Negative Negative) { byte b = Negative.K; }"],
            ),
        ],
    );
    let class = compile_body("int x; static int f(C C) { return C.x; }");
    assert_eq!(count_opcode(method(&class, "f", "(LC;)I"), GETFIELD), 1);
    compile(
        "public class System { static int out; static void f() { System.out = 1; } }",
        "System.java",
    )
    .expect("`System` denotes the source class");
}

#[test]
fn inherited_object_methods_take_part_in_overload_resolution() {
    assert_rejections(
        SemanticError,
        &[
            (
                "unreported checked exception thrown by method `wait`",
                &[
                    "void f(Negative c) { c.wait(); }",
                    "void f(Negative c) { c.wait(1); }",
                    "void f(String o) { o.wait(); }",
                    "void f(String o) { o.wait(1L); }",
                    "void f(String o) { o.wait(1L, 1); }",
                    "void f(Object o) { o.wait(); }",
                    "void f(int[] o) { o.wait(1L); }",
                    "void wait(int x) { wait(1L); }",
                ],
            ),
            (
                "unreported checked exception thrown by method `clone`",
                &["void f(Negative c) { c.clone(); }"],
            ),
            (
                "unreported checked exception thrown by method `finalize`",
                &["void f() { finalize(); }"],
            ),
            (
                "cannot find method `toString` with 1 argument(s)",
                &[
                    "void f(Negative c) { c.toString(1); }",
                    "void f(String o) { o.toString(1); }",
                ],
            ),
            (
                "method `finalize` has protected access in `java.lang.Object`",
                &[
                    "void f(Object o) { o.finalize(); }",
                    "void f(int[] o) { o.finalize(); }",
                    "void f(String o) { o.finalize(); }",
                ],
            ),
            // The type induces an interface, which has only the public methods of `Object`.
            (
                "cannot find method `finalize` with 0 argument(s)",
                &["void f(boolean b, int[] a, String[] s) { (b ? a : s).finalize(); }"],
            ),
            (
                "cannot find method `missing` with 0 argument(s)",
                &["void f(Object o) { o.missing(); }"],
            ),
            (
                "cannot invoke `toString` on a value of type `int`",
                &["void f(int o) { o.toString(); }"],
            ),
            (
                "non-static method `hashCode` cannot be referenced from a static context",
                &["static int hashCode(int x) { return hashCode(); }"],
            ),
            (
                "void expression cannot be used as a value",
                &["void f(Negative c) { int x = c.notify(); }"],
            ),
            (
                "cannot find method `equals` with 2 argument(s)",
                &["boolean equals(String c) { return equals(new Negative(), 1); }"],
            ),
            (
                "reference to method `wait` is ambiguous",
                &["static void wait(int a, long b) {} static void f() { wait(1, 2); }"],
            ),
            (
                "non-static method `wait` cannot be referenced from a static context",
                &[
                    "static void wait(double a) {} static void f() { wait(5); }",
                    "static void wait(double a) {} void f() { Negative.wait(5); }",
                ],
            ),
        ],
    );
    assert_rejections(
        UnsupportedSemantic,
        &[(
            "`java.lang.Object` method `getClass` is unsupported",
            &["void f(Negative c) { Object o = c.getClass(); }"],
        )],
    );
    let class = compile_body(
        "boolean equals(String s) { return s == null; } \
         static boolean f(C c) { return c.equals(null); } \
         static boolean g(C c) { return c.equals(c); } \
         static boolean h(String s) { return s.equals(s); } \
         void wait(int x) { wait(1); } \
         static int getClass(int x) { return x; } static int i(C c) { return c.getClass(1); }",
    );
    let invoked = |name: &str, descriptor: &str| {
        let code = &method(&class, name, descriptor).code;
        class.pool.methodref(u16::from_be_bytes([code[3], code[4]]))
    };
    assert_eq!(
        invoked("f", "(LC;)Z"),
        ("C", "equals", "(Ljava/lang/String;)Z")
    );
    assert_eq!(
        invoked("g", "(LC;)Z"),
        ("java/lang/Object", "equals", "(Ljava/lang/Object;)Z")
    );
    assert_eq!(
        invoked("h", "(Ljava/lang/String;)Z"),
        ("java/lang/String", "equals", "(Ljava/lang/Object;)Z")
    );
}

#[test]
fn calls_of_object_methods_name_the_class_or_the_interface() {
    for (source, expected) in [
        (
            "class C { void f(C c) { c.notify(); } }",
            "virtual java/lang/Object.notify:()V",
        ),
        (
            "class C { void f(I i) { i.notifyAll(); } } interface I {}",
            "interface I.notifyAll:()V",
        ),
        (
            "class C { void f(String s) { s.notify(); } }",
            "virtual java/lang/Object.notify:()V",
        ),
        (
            "class C { void f(int[] a) { a.notify(); } }",
            "virtual java/lang/Object.notify:()V",
        ),
        (
            "class C { void f(boolean b, int[] a, String[] s) { (b ? a : s).notify(); } }",
            "virtual java/lang/Object.notify:()V",
        ),
        (
            "class C { void f(I i) { i.toString(); } } \
             interface I extends A, B {} interface A {} interface B { String toString(); }",
            "interface I.toString:()Ljava/lang/String;",
        ),
    ] {
        assert_eq!(references(standard(), source), [expected], "{source}");
    }
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let mut classes = standard_classes();
    classes.extend([
        interface("java/lang/Empty"),
        interface("java/lang/Named").method(PUBLIC | ABSTRACT, "toString", "()Ljava/lang/String;"),
        interface("java/lang/Joined").implements(&["java/lang/Empty", "java/lang/Named"]),
    ]);
    assert_eq!(
        references(
            &library_of(&classes),
            "class C { void f(Joined i) { i.toString(); } }"
        ),
        ["interface java/lang/Joined.toString:()Ljava/lang/String;"]
    );
}

#[test]
fn clone_can_have_a_more_specific_result() {
    const BRIDGE: u16 = 0x1000 | 0x40;
    for (result, descriptor) in [("C", "()LC;"), ("int[]", "()[I")] {
        let class = compile_body(&format!(
            "protected {result} clone() throws CloneNotSupportedException {{ return null; }}"
        ));
        assert_eq!(method(&class, "clone", descriptor).access_flags, 0x4);
        let bridge = method(&class, "clone", "()Ljava/lang/Object;");
        assert_eq!(bridge.access_flags, BRIDGE | 0x4);
        let exceptions = bridge.exceptions.as_deref().unwrap_or_default();
        assert_eq!(exceptions, ["java/lang/CloneNotSupportedException"]);
    }
    let message = "method `clone` has another result than the method of `java.lang.Object`";
    assert_rejections(
        SemanticError,
        &[(message, &["public int clone() { return 0; }"])],
    );
}

#[test]
fn overrides_keep_the_result_and_the_access_of_object_methods() {
    assert_rejections(
        SemanticError,
        &[
            (
                "method `toString` has weaker access than the method of `java.lang.Object`",
                &["protected String toString() { return null; }"],
            ),
            (
                "method `clone` has weaker access than the method of `java.lang.Object`",
                &["Negative clone() { return null; }"],
            ),
            (
                "method `clone` is static and cannot hide the instance method of `java.lang.Object`",
                &["public static Negative clone() { return null; }"],
            ),
        ],
    );
    for body in [
        "public final String toString() { return null; } public Object clone() { return this; }",
        "protected void finalize() {} public boolean equals(Object o) { return o == this; }",
        "String clone(int x) { return null; }",
    ] {
        compile_body(body);
    }
    // The superclass permits less than `Object`.
    let source = "class X extends Y { public String toString() { return null; } } \
                  class Y { public final String toString() { return null; } }";
    let error = source_error(class_path::compile(standard(), &[source]).unwrap_err());
    assert_eq!(
        error.message,
        "method `toString` cannot override the final method of `Y`"
    );
}

#[test]
fn members_have_exactly_their_declared_flags() {
    let class = compile_body(
        "int a; public int b; protected int c; private static int d; \
         transient int e, f; static volatile int g; private transient volatile int h; \
         C() {} public C(int x) {} protected C(long x) {} private C(double x) {} \
         void m() {} private final void n() {} public void main(String[] a) {} \
         native int o(long x); private static final synchronized native void p(int... x);",
    );
    let fields: Vec<_> = class
        .fields
        .iter()
        .map(|field| {
            (
                field.name.as_str(),
                field.descriptor.as_str(),
                field.access_flags,
            )
        })
        .collect();
    assert_eq!(
        fields,
        [
            ("a", "I", 0),
            ("b", "I", 1),
            ("c", "I", 4),
            ("d", "I", 0x000a),
            ("e", "I", 0x0080),
            ("f", "I", 0x0080),
            ("g", "I", 0x0048),
            ("h", "I", 0x00c2),
        ]
    );
    let methods: Vec<_> = class
        .methods
        .iter()
        .map(|method| {
            (
                method.name.as_str(),
                method.descriptor.as_str(),
                method.access_flags,
                method.max_locals,
            )
        })
        .collect();
    assert_eq!(
        methods,
        [
            ("<init>", "()V", 0, 1),
            ("<init>", "(I)V", 1, 2),
            ("<init>", "(J)V", 4, 3),
            ("<init>", "(D)V", 2, 3),
            ("m", "()V", 0, 1),
            ("n", "()V", 0x0012, 1),
            ("main", "([Ljava/lang/String;)V", 1, 2),
            ("o", "(J)I", 0x0100, 0),
            ("p", "([I)V", 0x01ba, 0),
        ]
    );
    assert_eq!(method(&compile_body(""), "<init>", "()V").access_flags, 1);
}

#[test]
fn a_constant_selected_through_an_expression_does_not_read_its_field() {
    let class = compile_body(
        "static final int K = 5; static int v; C next() { return this; } \
         int f() { return next().K; } int g() { return next().v; }",
    );
    assert_eq!(count_opcode(method(&class, "f", "()I"), GETSTATIC), 0);
    assert_eq!(count_opcode(method(&class, "g", "()I"), GETSTATIC), 1);
}

#[test]
fn every_constructor_runs_the_initializers_with_its_own_frames() {
    let class = compile_body(
        "static boolean b; int x = b ? 1 : 2; int y = 0; C() {} C(long p, C q) { super(); }",
    );
    let object = || VerificationType::Object("C".into());
    for (descriptor, locals) in [
        ("()V", vec![object()]),
        ("(JLC;)V", vec![object(), VerificationType::Long, object()]),
    ] {
        let constructor = method(&class, "<init>", descriptor);
        assert_eq!(count_opcode(constructor, PUTFIELD), 2, "{descriptor}");
        // `this` was uninitialized on entry, so no frame repeats the entry locals.
        assert_eq!(
            constructor.frames.as_deref().expect("initializer frames"),
            [
                DecodedFrame::Full(15, locals.clone(), vec![object()]),
                DecodedFrame::Full(0, locals, vec![object(), VerificationType::Integer]),
            ],
            "{descriptor}"
        );
    }
}

#[test]
fn a_constructor_that_cannot_complete_has_no_final_return() {
    let class = compile_body("C(int x) { while (true) { x++; } } C() { return; }");
    assert_eq!(count_opcode(method(&class, "<init>", "(I)V"), RETURN), 0);
    assert_eq!(count_opcode(method(&class, "<init>", "()V"), RETURN), 1);
}

#[test]
fn an_oversized_constructor_is_reported_at_its_name_or_at_the_class() {
    let initializers = |count: usize| {
        (0..count)
            .map(|i| format!("int x{i} = {i} * v + {i};"))
            .collect::<String>()
    };
    for constructor in ["", "protected Negative() {}"] {
        let source = |count: usize| {
            format!(
                "public class Negative {{ static int v; {} {constructor} }}",
                initializers(count)
            )
        };
        compile(&source(4_000), "Negative.java").expect("constructor within the limit");
        let source = source(6_000);
        let err = compile(&source, "Negative.java").expect_err("oversized constructor");
        assert_eq!(err.code, CodegenError);
        assert_eq!(&source[err.span.start..err.span.end], "Negative");
        assert_eq!(err.span.start > 100, !constructor.is_empty());
    }
}

#[test]
fn initializer_locals_follow_254_parameter_slots() {
    let parameters: Vec<String> = (0..254).map(|i| format!("int p{i}")).collect();
    let class = compile_body(&format!(
        "{{ int a = 0, b = 0; b++; }} C({}) {{}}",
        parameters.join(", ")
    ));
    let constructor = &class.methods[0];
    assert_eq!(constructor.max_locals, 257);
    // `b` takes slot 256, so its increment needs the wide form.
    let increment = [0xc4, 0x84, 0x01, 0x00, 0x00, 0x01];
    assert!(
        constructor
            .code
            .windows(increment.len())
            .any(|bytes| bytes == increment)
    );
}

#[test]
fn constructor_call_arguments_cannot_use_the_current_object() {
    assert_rejections(
        SemanticError,
        &[
            (
                "`this` cannot be referenced before the constructor call returns",
                &[
                    "Negative(Object a) {} Negative() { this(this); }",
                    "int x; Negative(int a) {} Negative() { this(this.x); }",
                    "int x; Negative(int a) {} Negative() { this(this.x += 1); }",
                    "static int s; Negative(int a) {} Negative() { this(this.s); }",
                    "final int K = 1; Negative(int a) {} Negative() { this(this.K); }",
                    "int x; Negative(int a) {} Negative() { this(new Negative(this.x).x); }",
                ],
            ),
            (
                "field `x` cannot be referenced before the constructor call returns",
                &[
                    "int x; Negative(int a) {} Negative() { this(x); }",
                    "int x; Negative(int a) {} Negative() { this(x++); }",
                    "int x; Negative(int a) {} Negative() { this((x = 5) + x); }",
                    "int x; Negative(int a) {} Negative() { this((this.x = 5) + x); }",
                    "int[] x; Negative(int a) {} Negative() { this(x[0] = 1); }",
                    "final int x = 1; Negative(int a) {} Negative() { this(x); }",
                    "int x; Negative(int a) {} Negative() { int y = 1; this(x); }",
                    "int x; Negative(int a) {} Negative() { int y = x; this(y); }",
                ],
            ),
            (
                "initialized field `x` cannot be assigned before the constructor call returns",
                &[
                    "int x = 1; Negative(int a) {} Negative() { this(x = 5); }",
                    "int x = 1; Negative(int a) {} Negative() { this((this).x = 5); }",
                ],
            ),
            (
                "method `f` cannot be called before the constructor call returns",
                &["int f() { return 1; } Negative(int a) {} Negative() { this(f()); }"],
            ),
            (
                "method `toString` cannot be called before the constructor call returns",
                &["Negative(String a) {} Negative() { this(toString()); }"],
            ),
        ],
    );
    for body in [
        "static int s = 1; static int f() { return s; } C(int a) {} C() { this(s++ + f() + C.s + (this.s = 2)); }",
        "int x = 1; C(int a) {} C() { this(new C(3).x = new C(4).x); }",
        "int x; C(int a) {} C() { this(((x) = 1) + ((this).x = 2) + ((this.x) = 3)); }",
        "C(int a, int b) {} C(int a) { this(a, a = 2); } C(long a) { this(1); } C(char a) { this(1); }",
    ] {
        compile_body(body);
    }
}

#[test]
fn initializer_blocks_must_complete_and_own_their_scope() {
    assert_rejections(
        SemanticError,
        &[
            (
                "return outside method",
                &["{ return; }", "{ if (true) return; }"],
            ),
            (
                "initializer must be able to complete normally",
                &["{ while (true) {} }", "{ L: { while (true) {} } }"],
            ),
            (
                "cannot find symbol `a`",
                &["{ int b = a; } Negative(int a) {}"],
            ),
            ("cannot find symbol `t`", &["{ int t = 1; } int x = t;"]),
            ("duplicate local `a`", &["{ int a; int a; }"]),
        ],
    );
    assert_rejections(
        ParseError,
        &[(
            "invalid modifiers on initializer block",
            &["final { }", "private { }"],
        )],
    );
    compile_body("{ int a = 1; } { int a = 2; L: { break L; } } C(int a) {}");
}

#[test]
fn blank_final_fields_are_assigned_exactly_once() {
    assert_rejections(
        SemanticError,
        &[
            (
                "variable `x` might not have been initialized",
                &[
                    "final int x;",
                    "final int x; Negative() {}",
                    "static boolean b; final int x; { if (b) x = 1; } Negative() {}",
                    "final int x; Negative(int a) { x = a; } Negative() {}",
                    "final int x; Negative(boolean b) { if (b) x = 1; }",
                    "final int x; Negative(boolean b) { if (b) return; x = 1; }",
                    "final int x; Negative(int n) { while (true) { if (n > 3) return; } }",
                    "final int x; Negative() { int y = x; x = 1; }",
                    "final int x; Negative() { int y = this.x; x = 1; }",
                    "final int x; Negative() { int y = (this).x; x = 1; }",
                    "final int x; Negative() { x++; }",
                    "final int x; int y = x; Negative() { x = 1; }",
                    "{ int y = this.x; } final int x; Negative() { x = 1; }",
                    "final int x; Negative(int x) { x = x; }",
                ],
            ),
            (
                "variable `x` might already have been assigned",
                &[
                    "final int x; { x = 1; } Negative() { x = 2; }",
                    "static boolean b; final int x; { if (b) x = 1; } Negative() { x = 2; }",
                    "final int x; Negative(int a) { x = a; } Negative() { int a = 1; this(a); x = 2; }",
                    "final int x; Negative() { this.x = 1; x = 2; }",
                    "final int x; Negative() { x = 1; x += 2; }",
                    "final int x; Negative(int a) { x = a; } Negative() { this(1); x = 2; }",
                    "final int x; Negative(int a) { x = a; } Negative() { this(x = 5); }",
                    "final int x; Negative(int a) { x = a; } Negative() { this(true ? 1 : (x = 5)); }",
                    "final int x; Negative(boolean b) { if (b && (x = 1) > 0) {} else x = 2; }",
                ],
            ),
            (
                "variable `x` might be assigned in loop",
                &["final int x; { for (int i = 0; i < 2; i++) { x = i; } }"],
            ),
            (
                "cannot assign a value to final variable `x`",
                &[
                    "final int x = 1; Negative() { x = 2; }",
                    "final int x = 1; Negative() { this.x = 2; }",
                    "static int f() { return 1; } { x = 2; } final int x = f();",
                    "final int x = 1; void f(Negative o) { o.x = 2; }",
                    "final String x = \"a\"; Negative() { x += \"b\"; }",
                    "final int x; { x = 1; } void f() { x = 2; }",
                    "final int x; { x = 1; } void f() { this.x = 2; }",
                    "final int x; Negative(Negative o) { x = 1; o.x = 1; }",
                    "static final int x; static { x = 1; } Negative() { this.x = 2; }",
                ],
            ),
        ],
    );
    for body in [
        "final int x; C(boolean b) { x = 1; if (b) return; int y = x + this.x; }",
        "final int x; C(boolean b) { if (false) return; if (b) x = 1; else this.x = 2; }",
        "final int x; C(int a) { x = a; } C() { this(1); int y = x + this.x; }",
        "final int x; C(int a) { x = a; } C(C o) { this(o.x); }",
        "final int x, y; { (this).x = 1; } C() { (this.y) = x; }",
        "int y = (x = 5); final int x;",
        "final int x; C() { while (true) {} }",
        "static boolean f() { return true; } final int x; { while (f() || true) {} } C() {}",
        "final int x; C() { f(); x = 1; } int f() { return x; }",
        "final int[] x = {1}; C() { x[0] = 2; }",
    ] {
        compile_body(body);
    }
}

#[test]
fn a_constant_instance_field_is_a_constant_only_by_simple_name() {
    assert_rejections(
        SemanticError,
        &[
            (
                "cannot assign `int` to `byte`",
                &["final int K = 3; byte b = this.K;"],
            ),
            (
                "local `x` might not have been initialized",
                &["final boolean B = true; int f() { int x; if (this.B) x = 1; return x; }"],
            ),
            (
                "non-static field `K` cannot be referenced from a static context",
                &["final int K = 3; static int s = K;"],
            ),
            (
                "non-static field `K` cannot be referenced through the class name",
                &["final int K = 3; int f() { return Negative.K; }"],
            ),
        ],
    );
    let class = compile_body(
        "final byte K = 5; final int A = S; static final int S = 3; final int v = f(); \
         byte b = A; int f() { return K; } int g(C c) { return c.K; } \
         int h(int x) { switch (x) { case K: return 1; default: return 2; } }",
    );
    let constants: Vec<_> = class
        .fields
        .iter()
        .map(|field| {
            (
                field.name.as_str(),
                field.access_flags,
                field.constant_value.is_some(),
            )
        })
        .collect();
    assert_eq!(
        constants,
        [
            ("K", 0x0010, true),
            ("A", 0x0010, true),
            ("S", 0x0018, true),
            ("v", 0x0010, false),
            ("b", 0, false),
        ]
    );
    let constructor = method(&class, "<init>", "()V");
    assert_eq!(count_opcode(constructor, PUTFIELD), 4);
    assert_eq!(method(&class, "f", "()I").code, [0x08, 0xac]);
    // The qualifier is loaded and checked for null, then the constant is loaded.
    let through_expression = &method(&class, "g", "(LC;)I").code;
    assert_eq!(through_expression[..2], [0x2b, 0xb8]);
    assert_eq!(through_expression[4..], [0x57, 0x08, 0xac]);
    assert_eq!(
        class.pool.methodref(u16::from_be_bytes([
            through_expression[2],
            through_expression[3]
        ])),
        (
            "java/util/Objects",
            "requireNonNull",
            "(Ljava/lang/Object;)Ljava/lang/Object;"
        )
    );
}

#[test]
fn frames_in_constructor_call_arguments_hold_uninitialized_this() {
    let class = compile_body(
        "int x; int y = 1; C(int a, int b) {} \
         C(long p, boolean c) { this(c ? 1 : 2, x = c ? 3 : 4); if (c) y = 2; }",
    );
    let constructor = method(&class, "<init>", "(JZ)V");
    // Only the constructor that calls `super()` runs the initializer.
    assert_eq!(count_opcode(constructor, PUTFIELD), 2);
    assert_eq!(count_opcode(method(&class, "<init>", "(II)V"), PUTFIELD), 1);
    let this = || VerificationType::UninitializedThis;
    let int = || VerificationType::Integer;
    let locals = |this| vec![this, VerificationType::Long, int()];
    assert_eq!(
        constructor.frames.as_deref().expect("argument frames"),
        [
            DecodedFrame::SameLocals1(9, this()),
            DecodedFrame::Full(0, locals(this()), vec![this(), int()]),
            DecodedFrame::Full(8, locals(this()), vec![this(), int(), this()]),
            DecodedFrame::Full(0, locals(this()), vec![this(), int(), this(), int()]),
            DecodedFrame::Full(15, locals(VerificationType::Object("C".into())), vec![]),
        ]
    );
}

#[test]
fn initializer_block_locals_follow_the_parameters_of_each_constructor() {
    let class = compile_body(
        "static boolean b; int x; { long t = 1; int gap; int u = 2; if (b) u = 3; x = u; } \
         C() {} C(long p, int q) { int r = q; }",
    );
    let object = || VerificationType::Object("C".into());
    let (long, int) = (|| VerificationType::Long, || VerificationType::Integer);
    let top = || VerificationType::Top;
    for (descriptor, max_locals, locals) in [
        ("()V", 5, vec![object(), long(), top(), int()]),
        (
            "(JI)V",
            8,
            vec![object(), long(), int(), long(), top(), int()],
        ),
    ] {
        let constructor = method(&class, "<init>", descriptor);
        assert_eq!(constructor.max_locals, max_locals, "{descriptor}");
        assert!(
            matches!(
                constructor.frames.as_deref(),
                Some([DecodedFrame::Full(_, actual, stack)])
                    if *actual == locals && stack.is_empty()
            ),
            "{descriptor}: {:?}",
            constructor.frames
        );
    }
}

#[test]
fn a_widened_branch_in_an_initializer_keeps_the_parameters_in_its_frames() {
    let class = compile_body(&format!(
        "static boolean b; int x; {{ int t = 1; if (b) {{ {} }} x = t; }} C(int p) {{}}",
        "x++; ".repeat(4_000)
    ));
    let locals = vec![
        VerificationType::Object("C".into()),
        VerificationType::Integer,
        VerificationType::Integer,
    ];
    let frames = method(&class, "<init>", "(I)V").frames.as_deref();
    // The first frame follows the inverted branch, the second is its far target.
    assert!(
        matches!(
            frames,
            Some([DecodedFrame::Full(_, actual, stack), DecodedFrame::SameExtended(_)])
                if *actual == locals && stack.is_empty()
        ),
        "{frames:?}"
    );
}

#[test]
fn a_constructor_stops_after_an_initializer_whose_code_cannot_complete() {
    let class = compile_body(
        "static boolean f() { return true; } int x; { while (f() || true) {} } int y = 1; \
         C() { x = 2; } C(int a) { this(); x = 3; }",
    );
    let looping = method(&class, "<init>", "()V");
    assert_eq!(count_opcode(looping, PUTFIELD), 0);
    assert_eq!(count_opcode(looping, RETURN), 0);
    let delegating = method(&class, "<init>", "(I)V");
    assert_eq!(count_opcode(delegating, PUTFIELD), 1);
    assert_eq!(count_opcode(delegating, RETURN), 1);
}
