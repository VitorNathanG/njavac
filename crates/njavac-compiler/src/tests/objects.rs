use super::{DecodedFrame, DecodedFullClass, DecodedMethod, compile, decode_full_class};
use crate::classfile::VerificationType;
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{
    self, CodegenError, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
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
                "`this` cannot be used as an identifier",
                &["void f() { int this = 1; }", "void f(Negative this) {}"],
            ),
            (
                "expected identifier, found Lt",
                &["void f() { this.<String>f(); }"],
            ),
        ],
    );
}

#[test]
fn constructor_declarations_and_super_calls_are_checked() {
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
            ("expected LBrace, found Semicolon", &["Negative();"]),
            (
                "expected Semicolon, found RBrace",
                &["Negative() { super() }"],
            ),
            ("expected identifier, found LParen", &["Other() {}"]),
            (
                "unexpected keyword in expression: `super`",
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
                    "Negative() { return; super(); }",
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
                "constructor calls `super()` more than once",
                &[
                    "Negative() { super(); super(); }",
                    "Negative() { int x = 1; super(); super(); }",
                ],
            ),
            (
                "`super()` must be a statement of a constructor body",
                &[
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
            "`super()` after another statement is unsupported",
            &[
                "Negative() { int x = 1; super(); }",
                "Negative() { ; super(); }",
            ],
        )],
    );
    assert_rejections(
        UnsupportedSyntax,
        &[
            (
                "constructor call `this(...)` is unsupported",
                &["Negative() { this(1); } Negative(int x) {}"],
            ),
            (
                "throws clause is unsupported",
                &["Negative() throws Exception {}"],
            ),
            (
                "generic member declaration is unsupported",
                &["<T> Negative() {}"],
            ),
            (
                "variable-arity parameter is unsupported",
                &["Negative(int... x) {}"],
            ),
            ("instance initializer block is unsupported", &["{ }"]),
            (
                "member access through `super` is unsupported",
                &["Negative() { super.toString(); }"],
            ),
            (
                "qualified `super` is unsupported",
                &["Negative() { this.super(); }"],
            ),
            (
                "qualified `this` is unsupported",
                &["void f() { Negative.this.f(); }"],
            ),
        ],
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
            "expected a type, found Lt",
            &["void f() { new <String>Negative(); }"],
        )],
    );
    assert_rejections(
        UnsupportedSyntax,
        &[
            (
                "anonymous class body is unsupported",
                &["void f() { new Negative() {}; }"],
            ),
            (
                "qualified or parameterized type is unsupported",
                &[
                    "void f() { new Negative<>(); }",
                    "void f() { new java.lang.Object(); }",
                ],
            ),
            (
                "qualified object creation is unsupported",
                &["void f(Negative c) { c.new Inner(); }"],
            ),
        ],
    );
    assert_rejections(
        UnsupportedSemantic,
        &[
            (
                "creating an object of class `String` is unsupported",
                &["void f() { new String(); }"],
            ),
            (
                "reference type `negative` is unsupported here",
                &["void f() { new negative(); }", "negative c;"],
            ),
        ],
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
                &["int a = b, b = 1;"],
            ),
        ],
    );
    assert_rejections(
        UnsupportedSemantic,
        &[
            (
                "final instance fields are unsupported",
                &["final int x = 1;", "final int x; Negative() { x = 1; }"],
            ),
            (
                "transient and volatile field modifiers are unsupported",
                &["transient int x;", "volatile int x;"],
            ),
        ],
    );
    for body in [
        "int x = this.y; int y = 1;",
        "int x = (y = 1); int y;",
        "int x = (this.y += 1); int y;",
        "int x = y; static int y = 1;",
        "int x = f(); int f() { return y; } int y = 1;",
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
                &["void f() { Negative c = \"a\"; }"],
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
                &[
                    "void f() { Negative[] a = {new Object()}; }",
                    "void f(Negative c, boolean b) { Negative x = b ? c : \"a\"; }",
                ],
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
                &["void f(Negative c) { switch (c) { case 1: } }"],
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
                "void expression cannot be used as a value",
                &[
                    "void f(Negative c) { int x = c.notify(); }",
                    "void f(Negative c) { boolean b = c.notifyAll(); }",
                ],
            ),
            (
                "cannot find method `toString` with 1 argument(s)",
                &[
                    "void f(Negative c) { c.toString(1); }",
                    "void f(String o) { o.toString(1); }",
                ],
            ),
            (
                "`finalize` has protected access in `java.lang.Object`",
                &[
                    "void f(Object o) { o.finalize(); }",
                    "void f(int[] o) { o.finalize(); }",
                    "void f(String o) { o.finalize(); }",
                    "void f(boolean b, int[] a, String[] s) { (b ? a : s).finalize(); }",
                ],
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
        &[
            (
                "`java.lang.Object` method `notify` is unsupported",
                &["void f(Negative c) { c.notify(); }"],
            ),
            (
                "`java.lang.Object` method `getClass` is unsupported",
                &["void f(Negative c) { Object o = c.getClass(); }"],
            ),
            (
                "`java.lang.Object` method `notifyAll` is unsupported",
                &["void f(Object o) { o.notifyAll(); }"],
            ),
            (
                "`String` method `notify` is unsupported",
                &["void f(String o) { o.notify(); }"],
            ),
            (
                "`String` method `length` is unsupported",
                &["void f(String o) { o.length(); }"],
            ),
        ],
    );
    let class = compile_body(
        "boolean equals(String s) { return s == null; } \
         static boolean f(C c) { return c.equals(null); } \
         static boolean g(C c) { return c.equals(c); } \
         static boolean h(String s) { return s.equals(s); } \
         void wait(int x) { wait(1); }",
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
fn overrides_keep_the_result_and_the_access_of_object_methods() {
    assert_rejections(
        SemanticError,
        &[
            (
                "attempting to assign weaker access privileges for `toString`",
                &[
                    "protected String toString() { return null; }",
                    "synchronized String toString() { return null; }",
                ],
            ),
            (
                "attempting to assign weaker access privileges for `clone`",
                &["Negative clone() { return null; }"],
            ),
            (
                "static method `clone` cannot hide instance method in java.lang.Object",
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
}

#[test]
fn members_have_exactly_their_declared_flags() {
    let class = compile_body(
        "int a; public int b; protected int c; private static int d; \
         C() {} public C(int x) {} protected C(long x) {} private C(double x) {} \
         void m() {} private final void n() {} public void main(String[] a) {}",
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
            ("d", "I", 0x000a)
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
fn a_constructor_accepts_254_parameter_slots() {
    let parameters: Vec<String> = (0..254).map(|i| format!("int p{i}")).collect();
    compile_body(&format!("C({}) {{}}", parameters.join(", ")));
}
