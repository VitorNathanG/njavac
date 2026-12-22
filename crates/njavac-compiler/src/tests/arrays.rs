use super::{
    DecodedMethod, assert_code, assert_semantic_with_msg, classfile, compile, decode_full_class,
    wrap_main,
};
use crate::codegen::{DecodedInsn, decode_instructions_with_pc};
use crate::diagnostic::DiagnosticCode;

fn member(source: &str) -> String {
    format!("public class Negative {{ {source} }}")
}

fn assert_compiles(source: &str) -> Vec<u8> {
    compile(source, "Negative.java").unwrap_or_else(|err| {
        panic!(
            "expected success for {source}: {:?}: {}",
            err.code, err.message
        )
    })
}

/// Locals of every type the rows below index, mutate, or compare.
const LOCALS: &str = "boolean c = true; int n = 0; long l = 0L; float f = 0f; double d = 0.0; \
     String s = \"s\"; Object o = null; int[] a = {1}; long[] la = {1L}; byte[] b = {1}; \
     char[] ch = {'c'}; boolean[] z = {true}; String[] sa = {\"a\"}; Object[] oa = {null}; \
     int[][] a2 = {{1}}; long[][] la2 = {{1L}}; int[][][] a3 = {{{1}}}; long[][][] la3 = {{{1L}}};";

fn with_locals(body: &str) -> String {
    format!(
        "public class Negative {{ static int[] sf = {{1}}; static void v() {{}} \
         static int f(int x) {{ return x; }} static int m() {{ return 0; }} \
         public static void main(String[] args) {{ {LOCALS} {body} }} }}"
    )
}

#[test]
fn array_parameters_follow_ordinary_method_rules() {
    for source in [
        "public static void main(String[] a, int b) {}",
        "static void wait(long a[]) {}",
    ] {
        assert_compiles(&member(source));
    }
}

#[test]
fn array_syntax_negatives() {
    for body in [
        "int x = -2147483648[0];",
        "int x = -2147483648 .length;",
        "int x = -9223372036854775808L[0];",
        "int x = -9223372036854775808L.length;",
    ] {
        assert_code(&with_locals(body), DiagnosticCode::LexicalError);
    }

    for source in [
        "static int x[0];",
        "static void f(int a[0]) {}",
        "static int f()[0] { return null; }",
        "static int[] f() { return {1}; }",
        "} class Other {",
    ] {
        assert_code(&member(source), DiagnosticCode::ParseError);
    }
    for body in [
        "int x = -2147483648.length;",
        "int x = 1.length;",
        "double x = 1.5L;",
        "double x = 1e3L;",
        "Object x = new void[1];",
        "Object x = new var[1];",
        "Object x = new var<String>[1];",
        "Object x = new var();",
        "Object x = new record[1];",
        "Object x = new record();",
        "Object x = new sealed[1];",
        "Object x = new permits[1];",
        "Object x = new yield[1];",
        "Object x = new _[1];",
        "Object x = new int();",
        "Object x = new int;",
        "Object x = new String;",
        "Object x = new 1;",
        "Object x = new int[];",
        "Object x = new int[][];",
        "Object x = new int[][5];",
        "Object x = new int[3][][0];",
        "Object x = new int[3] {1, 2, 3};",
        "Object x = new int[3][] {{1}};",
        "int[] x = {,,};",
        "int[] x = {, 1};",
        "int[] x = {1,,};",
        "int[] x = {1,, 2};",
        "int[] x = {1 2};",
        "a = {1};",
        "int[] x = ({1});",
        "f({1});",
        "int[] x = c ? {1} : {2};",
        "switch (n) { case {1}: break; }",
        "a[0]();",
        "m()();",
        "(m)();",
        "1();",
        "\"a\"();",
        "new int[1]();",
        "int x = a[0]++[0];",
        "int x = a[0]++.length;",
        "a[0]++.clone();",
        "int new = 1;",
        "int[] x = (int[]) o;",
        "String[] x = (String[]) o;",
        "a[];",
        "a[0;",
    ] {
        assert_code(&with_locals(body), DiagnosticCode::ParseError);
    }

    for body in [
        "Object x = new Object();",
        "Object x = new Foo();",
        "Object x = new java.lang.String[1];",
        "Object x = new var.Inner[1];",
        "Object x = new var.Inner();",
        "Object x = new List<?>[1];",
        "int[] _ = {1, 2};",
        "switch (o) { case int[] e: break; }",
    ] {
        assert_code(&with_locals(body), DiagnosticCode::UnsupportedSyntax);
    }
    assert_code(
        &member("static void f(int[]... x) {}"),
        DiagnosticCode::UnsupportedSyntax,
    );
}

#[test]
fn array_type_and_conversion_negatives() {
    const INDEX: &str = "array index must have type byte, short, char, or int";
    const DIMENSION: &str = "array dimension must have type byte, short, char, or int";
    const INITIALIZER: &str = "illegal initializer for a non-array type";
    const NOT_ARRAY: &str = "array required for indexing";
    const INCOMPATIBLE: &str = "cannot assign";
    const COMPOUND: &str = "invalid compound assignment operands";
    const INCOMPARABLE: &str = "incomparable types";
    const LENGTH: &str = "cannot assign a value to final variable `length`";
    const NO_MEMBER: &str = "cannot access member";
    const NO_METHOD: &str = "on this receiver";
    const PROTECTED: &str = "`clone` has protected access";
    const VOID: &str = "void expression cannot be used as a value";

    for operand in ["l", "1L", "f", "d", "true", "s", "o", "null", "a"] {
        assert_semantic_with_msg(&with_locals(&format!("int x = a[{operand}];")), INDEX);
        assert_semantic_with_msg(&with_locals(&format!("a[{operand}] = 1;")), INDEX);
        assert_semantic_with_msg(
            &with_locals(&format!("Object x = new int[{operand}];")),
            DIMENSION,
        );
        assert_semantic_with_msg(
            &with_locals(&format!("Object x = new int[1][{operand}];")),
            DIMENSION,
        );
    }
    for (body, needle) in [
        ("int x = a[v()];", VOID),
        ("Object x = new int[v()];", VOID),
        ("int x = System.out.println(\"a\".length());", VOID),
        ("Object x = null[0];", NOT_ARRAY),
        ("Object x = o[0];", NOT_ARRAY),
        ("Object x = s[0];", NOT_ARRAY),
        ("Object x = n[0];", NOT_ARRAY),
        ("Object x = a[0][0];", NOT_ARRAY),
        ("Object x = (c ? a : la)[0];", NOT_ARRAY),
        ("n[0] = 1;", NOT_ARRAY),
        ("missing[0] = 1;", "missing"),
        ("int x = missing[0];", "missing"),
        ("int[] x = (Negative).sf;", "Negative"),
        ("(Negative).sf = null;", "Negative"),
        ("(Negative).m();", "Negative"),
        ("(Foo).x = 1;", "Foo"),
        ("(Foo).bar();", "Foo"),
        ("(System).out = null;", "System"),
        ("int x = {1};", INITIALIZER),
        ("Object x = {};", INITIALIZER),
        ("String x = {\"a\"};", INITIALIZER),
        ("Object[] x = {{1}};", INITIALIZER),
        ("Object[] x = {{}};", INITIALIZER),
        ("Object[] x = {1, \"x\"};", INCOMPATIBLE),
        ("Object[][] x = {new int[1]};", INCOMPATIBLE),
        ("byte[] x = {128};", INCOMPATIBLE),
        ("byte[] x = {-129};", INCOMPATIBLE),
        ("char[] x = {-1};", INCOMPATIBLE),
        ("char[] x = {65536};", INCOMPATIBLE),
        ("int[] x = {1L};", INCOMPATIBLE),
        ("byte[] x = {n};", INCOMPATIBLE),
        ("byte[] x = {c ? 128 : b[0]};", INCOMPATIBLE),
        ("byte[] x = {c ? b[0] : 128};", INCOMPATIBLE),
        ("Object[] x = new int[1];", INCOMPATIBLE),
        ("String[] x = new Object[1];", INCOMPATIBLE),
        ("int[] x = new int[1][1];", INCOMPATIBLE),
        ("int[][] x = new int[1];", INCOMPATIBLE),
        ("sa[0] = o;", INCOMPATIBLE),
        ("a[0] = 1L;", INCOMPATIBLE),
        ("b[0] = 128;", INCOMPATIBLE),
        ("b[0] = n;", INCOMPATIBLE),
        ("a2[0] = la;", INCOMPATIBLE),
        ("a.length = 1;", LENGTH),
        ("(a.length) = 1;", LENGTH),
        ("Negative.sf.length = 1;", LENGTH),
        ("a2[0].length = 1;", LENGTH),
        ("new int[1].length = 1;", LENGTH),
        ("a.length += 1;", LENGTH),
        ("a.length++;", LENGTH),
        ("a.foo = 1;", "cannot assign to member `foo`"),
        ("n.x = 1;", "cannot assign to member `x`"),
        ("Negative.sf.x = 1;", "cannot assign to member `x`"),
        ("Negative.missing = 1;", "cannot find symbol `missing`"),
        ("int x = Negative.missing;", "cannot find symbol `missing`"),
        ("int x = 0x1.fp3;", NO_MEMBER),
        ("int x = a.foo;", NO_MEMBER),
        ("int x = (c ? a : la).length;", NO_MEMBER),
        ("int x = \"a\".x;", NO_MEMBER),
        ("int x = null.x;", NO_MEMBER),
        ("int x = n.length;", NO_MEMBER),
        ("a.clone(1);", NO_METHOD),
        ("a.wait();", NO_METHOD),
        ("a.notify(1);", NO_METHOD),
        ("Object x = a.notify(1);", NO_METHOD),
        ("a.notifyAll(1);", NO_METHOD),
        ("a.getClass(1);", NO_METHOD),
        ("a.hashCode(1);", NO_METHOD),
        ("a.toString(1);", NO_METHOD),
        ("a.equals();", NO_METHOD),
        ("a.equals(o, o);", NO_METHOD),
        ("(1).toString();", NO_METHOD),
        ("null.toString();", NO_METHOD),
        ("n.g();", NO_METHOD),
        ("(c ? a : la).clone();", PROTECTED),
        ("(c ? \"a\" : new int[0]).clone();", PROTECTED),
        ("o.clone();", PROTECTED),
        ("s.clone();", PROTECTED),
        ("o.clone(1);", PROTECTED),
        ("Object x = a.notify();", VOID),
        ("Object x = a.notifyAll();", VOID),
        ("a.equals(v());", VOID),
        ("if (a[0]) {}", "boolean"),
        ("int x = a - n;", "arithmetic operator"),
        ("int x = n - a;", "arithmetic operator"),
        ("int x = a & n;", "bitwise operator"),
        ("int x = n & a;", "bitwise operator"),
        ("int x = a << n;", "shift operator"),
        ("int x = n << a;", "shift operator"),
        ("boolean x = a < n;", "relational operator"),
        ("boolean x = n < a;", "relational operator"),
        ("z[0]++;", "numeric"),
        ("sa[0]++;", "numeric"),
        ("a[0] <<= 1.0;", COMPOUND),
        ("a[0] &= true;", COMPOUND),
        ("z[0] += 1;", COMPOUND),
        ("a += \"x\";", COMPOUND),
        ("oa += \"x\";", COMPOUND),
        ("a[0] += \"x\";", COMPOUND),
        ("ch[0] += \"x\";", COMPOUND),
        ("(c ? a2 : la2)[0] += \"x\";", COMPOUND),
        ("(c ? a2 : sa)[0] += 1;", COMPOUND),
        ("oa[0] += 1;", COMPOUND),
        ("boolean x = a == la;", INCOMPARABLE),
        ("boolean x = a == sa;", INCOMPARABLE),
        ("boolean x = a == oa;", INCOMPARABLE),
        ("boolean x = a2 == new Object[0][0];", INCOMPARABLE),
        ("boolean x = sa == s;", INCOMPARABLE),
        ("boolean x = (c ? a : la) == \"s\";", INCOMPARABLE),
        ("boolean x = (c ? a2 : la2) == new String[0];", INCOMPARABLE),
        ("boolean x = (c ? a2 : la2)[0] == \"s\";", INCOMPARABLE),
        ("boolean x = (c ? a2 : la2) == new int[0];", INCOMPARABLE),
        ("boolean x = (c ? a2 : sa) == new int[0];", INCOMPARABLE),
        (
            "boolean x = (c ? sa : new String[0][0]) == \"s\";",
            INCOMPARABLE,
        ),
        (
            "boolean x = (c ? a3 : la3) == new String[0][0];",
            INCOMPARABLE,
        ),
        ("new int[1];", "statement"),
        ("new int[]{1};", "statement"),
        ("a[0];", "statement"),
        ("a.length;", "statement"),
        ("switch (n) { case List<String[0]> l: break; }", "List"),
        ("switch (n) { case a.length: break; }", "constant"),
        ("switch (n) { case new int[]{1}[0]: break; }", "constant"),
        (
            "switch (n) { case true ? 1 : a.length: break; }",
            "constant",
        ),
        ("byte x = new int[]{1}[0];", INCOMPATIBLE),
        ("byte x = true ? 1 : new int[]{1}[0];", INCOMPATIBLE),
        ("switch (a) {}", "switch"),
        ("switch (a) { case 1: break; }", "switch"),
    ] {
        assert_semantic_with_msg(&with_locals(body), needle);
    }

    for (source, needle) in [
        ("static final int X = {1};", INITIALIZER),
        ("static final String S = {\"a\"};", INITIALIZER),
        ("static final boolean B = 1;", INCOMPATIBLE),
        ("static final int N = true;", INCOMPATIBLE),
        (
            "static void f(int[] a) {} static void f(int a[]) {}",
            "duplicate method signature `f`",
        ),
        ("public int hashCode()[] { return null; }", "return type"),
        ("public String toString()[] { return null; }", "return type"),
        ("int clone()[] { return null; }", "weaker access"),
        (
            "static void f(int[] a) {} static void f(String[] a) {} static void g() { f(null); }",
            "ambiguous",
        ),
        (
            "static final int N = new int[1].length; static void f(int n) { switch (n) { case N: break; } }",
            "constant",
        ),
        (
            "static final int N = true ? 1 : new int[1].length; static void f(int n) { switch (n) { case N: break; } }",
            "constant",
        ),
        (
            "static final int N = true ? 1 : new int[]{1}[0]; static void f(int n) { switch (n) { case N: break; } }",
            "constant",
        ),
        (
            "static int x; static void f() { Negative.x.y = 1; }",
            "cannot assign to member `y`",
        ),
    ] {
        assert_semantic_with_msg(&member(source), needle);
    }
}

#[test]
fn array_definite_assignment_and_forward_reference_negatives() {
    const UNASSIGNED: &str = "might not have been initialized";
    const REASSIGNED: &str = "might already have been assigned";
    for (body, needle) in [
        ("int[] a; a[0] = 1;", UNASSIGNED),
        ("int[] a; a[0] += 1;", UNASSIGNED),
        ("int[] a; a[0]++;", UNASSIGNED),
        ("int[] a; int n = a[0];", UNASSIGNED),
        ("int[] a = {1}; int i; a[i] = 1;", UNASSIGNED),
        ("int[] a = {1}; int x; a[x] = (x = 0);", UNASSIGNED),
        ("int[] a = {1}; int x; a[x] += (x = 0);", UNASSIGNED),
        ("int[] a; int n = a.length;", UNASSIGNED),
        ("int[] a; a.clone();", UNASSIGNED),
        ("int[] a = { a.length };", UNASSIGNED),
        ("int i; int[][] m = {{1}}; m[i][i = 0] = 1;", UNASSIGNED),
        ("int i; int[][] m = {{1}}; int r = m[i][i = 0];", UNASSIGNED),
        ("int i; int r = (new int[i])[i = 0];", UNASSIGNED),
        ("int x; int[][] m = new int[x][x = 1];", UNASSIGNED),
        ("final int[] a = { (a = new int[1])[0] };", "final"),
        ("final int[] a = {1}; a = null;", "final"),
        ("final int x; int[] a = { x = 1, x = 2 };", REASSIGNED),
        (
            "final int x; int[][] m = new int[x = 1][x = 2];",
            REASSIGNED,
        ),
    ] {
        assert_semantic_with_msg(&wrap_main(body), needle);
    }
    for source in [
        "static int[] a = { b }; static int b = 1;",
        "static int x = (a[0] = 1); static int[] a = {1};",
        "static int x = a[0]; static int[] a = {1};",
        "static int x = a.length; static int[] a = {1};",
        "static int[] x = a.clone(); static int[] a = {1};",
    ] {
        assert_semantic_with_msg(&member(source), "forward reference");
    }
}

#[test]
fn array_unsupported_semantics() {
    for (file, source) in [
        (
            "Foo.java",
            "public class Foo { static Foo[] a; }".to_string(),
        ),
        (
            "String.java",
            "public class String { static String[] a; }".to_string(),
        ),
        ("Negative.java", member("static Unknown[] a;")),
        (
            "Negative.java",
            member(&format!("static Unknown{} a;", "[]".repeat(256))),
        ),
        ("Negative.java", with_locals("Object x = new Unknown[l];")),
        (
            "Negative.java",
            member("static int[] a; static final int N = true ? 1 : a;"),
        ),
        (
            "Negative.java",
            member("static final String S = true ? \"a\" : 1;"),
        ),
        (
            "Negative.java",
            member("public int clone()[] { return null; }"),
        ),
        (
            "Negative.java",
            member("protected int clone()[] { return null; }"),
        ),
        ("Negative.java", with_locals("a.getClass();")),
        ("Negative.java", with_locals("a.hashCode();")),
        ("Negative.java", with_locals("a.toString();")),
        ("Negative.java", with_locals("a.equals(o);")),
        ("Negative.java", with_locals("a.notify();")),
        ("Negative.java", with_locals("a.notifyAll();")),
        (
            "Negative.java",
            with_locals("switch (a) { default: break; }"),
        ),
        (
            "Negative.java",
            with_locals("Object x = String.CASE_INSENSITIVE_ORDER;"),
        ),
        ("Negative.java", with_locals("Object x = System.out;")),
        ("Negative.java", with_locals("System.err.println(a[0]);")),
        ("Negative.java", with_locals("Foo.out.println(a[0]);")),
        ("Negative.java", with_locals("Foo.bar(a);")),
        ("Negative.java", with_locals("int x = Foo.arr[0];")),
        ("Negative.java", with_locals("Foo.arr[0] = 1;")),
    ] {
        let err = compile(&source, file).expect_err(&source);
        assert_eq!(
            err.code,
            DiagnosticCode::UnsupportedSemantic,
            "{source}: {}",
            err.message
        );
    }
}

fn brackets(count: usize) -> String {
    "[]".repeat(count)
}

#[test]
fn array_dimension_and_descriptor_limits() {
    let limit = "array type exceeds JVM 255-dimension limit";
    let sites = |total: usize| {
        let prefix = brackets(total);
        [
            member(&format!("static int{prefix} a;")),
            member(&format!("static int a{prefix};")),
            member(&format!("static void f(int{prefix} a) {{}}")),
            member(&format!("static void f(int a{prefix}) {{}}")),
            member(&format!("static int{prefix} f() {{ return null; }}")),
            member(&format!("static int f(){prefix} {{ return null; }}")),
            wrap_main(&format!("int{prefix} a = null;")),
            wrap_main(&format!("int a{prefix} = null;")),
            wrap_main(&format!("for (int a{prefix} = null; ; ) {{}}")),
            wrap_main(&format!("Object o = new int[1]{};", brackets(total - 1))),
            wrap_main(&format!("Object o = new int{};", "[1]".repeat(total))),
            wrap_main(&format!("Object o = new int{prefix}{{}};")),
            // Brackets split between the type and the declarator.
            member(&format!("static int{} a[];", brackets(total - 1))),
            member(&format!("static int{} a[][];", brackets(total - 2))),
            member(&format!(
                "static void f(int{} a[]) {{}}",
                brackets(total - 1)
            )),
            member(&format!(
                "static int{} f()[] {{ return null; }}",
                brackets(total - 1)
            )),
            wrap_main(&format!("int{} a[] = null;", brackets(total - 1))),
        ]
    };
    for source in sites(255) {
        assert_compiles(&source);
    }
    for total in [256, 257, 10_000] {
        for source in sites(total) {
            let err = compile(&source, "Negative.java").expect_err("array type above 255");
            assert_eq!(err.code, DiagnosticCode::CodegenError, "{}", err.message);
            assert_eq!(err.message, limit);
        }
    }

    let deep = brackets(256);
    for (source, code) in [
        // Unreachable code and unselected arms are not exempt.
        (
            wrap_main(&format!("if (false) {{ int{deep} a = null; }}")),
            DiagnosticCode::CodegenError,
        ),
        (
            wrap_main(&format!("Object o = true ? null : new int{deep}{{}};")),
            DiagnosticCode::CodegenError,
        ),
        // Whole-class header checks run before member types resolve.
        (
            member(&format!(
                "static void f(int{deep} a) {{}} static void f(int a{deep}) {{}}"
            )),
            DiagnosticCode::SemanticError,
        ),
        (
            member(&format!("static int{deep} x; int y;")),
            DiagnosticCode::CodegenError,
        ),
        (
            member(&format!("int y; static int{deep} x;")),
            DiagnosticCode::UnsupportedSemantic,
        ),
        // Within one member, unsupported modifiers come before its types.
        (
            member(&format!("int{deep} x;")),
            DiagnosticCode::UnsupportedSemantic,
        ),
        (
            member(&format!("void f(int{deep} a) {{}}")),
            DiagnosticCode::UnsupportedSemantic,
        ),
    ] {
        assert_code(&source, code);
    }

    let parameters = |ty: &str, count: usize| {
        let list: Vec<String> = (0..count).map(|i| format!("{ty} p{i}")).collect();
        list.join(", ")
    };
    assert_compiles(&member(&format!(
        "static void f({}) {{}}",
        parameters("long[]", 255)
    )));
    for source in [
        format!("static void f({}) {{}}", parameters("long[]", 256)),
        format!("void f({}) {{}}", parameters("int", 255)),
        format!(
            "static void f({}) {{}}",
            parameters(&format!("String{}", brackets(255)), 255)
        ),
    ] {
        assert_code(&member(&source), DiagnosticCode::CodegenError);
    }
    // Duplicate signatures are reported before the parameter-slot limit.
    let oversized = format!("static void f({}) {{}}", parameters("int", 256));
    assert_code(
        &member(&format!("{oversized} {oversized}")),
        DiagnosticCode::SemanticError,
    );
    // The same shape with a shorter element descriptor stays below 65,535 bytes.
    assert_compiles(&member(&format!(
        "static void f({}) {{}}",
        parameters(&format!("int{}", brackets(255)), 255)
    )));
}

#[test]
fn array_diagnostics_span_the_reported_source() {
    let deep = brackets(256);
    for (source, reported) in [
        (
            member(&format!("static void f(int a{deep}) {{}}")),
            format!("int a{deep}"),
        ),
        (
            member(&format!("static int f(){deep} {{ return null; }}")),
            format!("int f(){deep}"),
        ),
        (member("static Unknown a;"), "Unknown".to_owned()),
        (member("static Unknown[] a;"), "Unknown[]".to_owned()),
        (
            with_locals("Object x = new Unknown[1];"),
            "Unknown".to_owned(),
        ),
        (with_locals("int x = {1, 2};"), "{1, 2}".to_owned()),
    ] {
        let err = compile(&source, "Negative.java").expect_err(&source);
        assert_eq!(source[err.span.start..err.span.end], reported);
    }
}

#[test]
fn long_postfix_chains_fail_without_native_recursion() {
    let members = ".x".repeat(20_000);
    let indices = "[0]".repeat(20_000);
    for chain in [
        format!("Negative.sf{members}"),
        format!("a[0]{members}"),
        format!("a{indices}"),
    ] {
        assert_code(
            &with_locals(&format!("Object x = {chain};")),
            DiagnosticCode::SemanticError,
        );
        assert_code(
            &with_locals(&format!("{chain} = 1;")),
            DiagnosticCode::SemanticError,
        );
        assert_code(
            &with_locals(&format!("{chain}.g();")),
            DiagnosticCode::SemanticError,
        );
    }
}

/// Instruction text; `operands` holds the code bytes after the opcode.
fn describe(pool: &classfile::DecodedPool, insn: &DecodedInsn, operands: &[u8]) -> String {
    match *insn {
        DecodedInsn::NewArray(element) => format!("newarray {element}"),
        DecodedInsn::Class { op: 0xbd, index } => format!("anewarray {}", pool.class_name(index)),
        DecodedInsn::Class { index, .. } => format!("checkcast {}", pool.class_name(index)),
        DecodedInsn::MultiANewArray { index, dimensions } => {
            format!("multianewarray {} {dimensions}", pool.class_name(index))
        }
        DecodedInsn::Other(op @ 0x02..=0x08) => (i32::from(op) - 0x03).to_string(),
        DecodedInsn::Other(op @ 0x09..=0x0a) => format!("{}L", op - 0x09),
        DecodedInsn::Other(0x10) => i8::from_be_bytes([operands[0]]).to_string(),
        DecodedInsn::Other(0xb6) => {
            let index = u16::from_be_bytes([operands[0], operands[1]]);
            let (owner, name, descriptor) = pool.methodref(index);
            format!("invokevirtual {owner}.{name}{descriptor}")
        }
        _ => match insn.opcode() {
            0x01 => "null",
            0x15 | 0x1a..=0x1d => "iload",
            0x16 | 0x1e..=0x21 => "lload",
            0x17 | 0x22..=0x25 => "fload",
            0x18 | 0x26..=0x29 => "dload",
            0x19 | 0x2a..=0x2d => "aload",
            0x36 | 0x3b..=0x3e => "istore",
            0x37 | 0x3f..=0x42 => "lstore",
            0x38 | 0x43..=0x46 => "fstore",
            0x39 | 0x47..=0x4a => "dstore",
            0x3a | 0x4b..=0x4e => "astore",
            0x2e => "iaload",
            0x2f => "laload",
            0x30 => "faload",
            0x31 => "daload",
            0x32 => "aaload",
            0x33 => "baload",
            0x34 => "caload",
            0x35 => "saload",
            0x4f => "iastore",
            0x50 => "lastore",
            0x51 => "fastore",
            0x52 => "dastore",
            0x53 => "aastore",
            0x54 => "bastore",
            0x55 => "castore",
            0x56 => "sastore",
            0x57 => "pop",
            0x58 => "pop2",
            0x59 => "dup",
            0x5b => "dup_x2",
            0x5c => "dup2",
            0x5e => "dup2_x2",
            0x60 => "iadd",
            0x61 => "ladd",
            0x64 => "isub",
            0x85 => "i2l",
            0x86 => "i2f",
            0x87 => "i2d",
            0x91 => "i2b",
            0x92 => "i2c",
            0x93 => "i2s",
            0xb1 => "return",
            0xba => "invokedynamic",
            0xbe => "arraylength",
            other => return format!("{other:#x}"),
        }
        .to_owned(),
    }
}

fn method_code(source: &str, name: &str) -> String {
    let class = decode_full_class(&assert_compiles(source));
    let method: &DecodedMethod = class
        .methods
        .iter()
        .find(|method| method.name == name)
        .expect("compiled method");
    let insns: Vec<String> = decode_instructions_with_pc(&method.code)
        .expect("well-formed method code")
        .iter()
        .map(|(pc, insn)| describe(&class.pool, insn, &method.code[usize::from(*pc) + 1..]))
        .collect();
    insns.join("; ")
}

fn body_code(parameters: &str, body: &str) -> String {
    method_code(
        &member(&format!("static void t({parameters}) {{ {body} }}")),
        "t",
    )
}

#[test]
fn array_creation_selects_the_instruction_and_class_operand() {
    for (creation, expected) in [
        ("new boolean[1]", "1; newarray 4"),
        ("new char[1]", "1; newarray 5"),
        ("new float[1]", "1; newarray 6"),
        ("new double[1]", "1; newarray 7"),
        ("new byte[1]", "1; newarray 8"),
        ("new short[1]", "1; newarray 9"),
        ("new int[1]", "1; newarray 10"),
        ("new long[1]", "1; newarray 11"),
        ("new String[1]", "1; anewarray java/lang/String"),
        ("new Object[1]", "1; anewarray java/lang/Object"),
        ("new int[1][]", "1; anewarray [I"),
        ("new String[1][]", "1; anewarray [Ljava/lang/String;"),
        ("new int[1][2]", "1; 2; multianewarray [[I 2"),
        ("new int[2][3][]", "2; 3; multianewarray [[[I 2"),
        (
            "new String[1][2][3]",
            "1; 2; 3; multianewarray [[[Ljava/lang/String; 3",
        ),
        ("new int[]{7}", "1; newarray 10; dup; 0; 7; iastore"),
        (
            "new int[][]{{7}, null}",
            "2; anewarray [I; dup; 0; 1; newarray 10; dup; 0; 7; iastore; aastore; \
             dup; 1; null; aastore",
        ),
    ] {
        assert_eq!(
            body_code("", &format!("Object o = {creation};")),
            format!("{expected}; astore; return"),
            "{creation}"
        );
    }
}

#[test]
fn array_element_operations_emit_expected_sequences() {
    for (parameters, body, expected) in [
        (
            "byte b",
            "long[] a = {b};",
            "1; newarray 11; dup; 0; iload; i2l; lastore; astore",
        ),
        (
            "char c",
            "float[] a = {c};",
            "1; newarray 6; dup; 0; iload; i2f; fastore; astore",
        ),
        (
            "double[] a, int i",
            "a[0] = i;",
            "aload; 0; iload; i2d; dastore",
        ),
        (
            "int[] a, int r",
            "r = (a[0] = 1);",
            "aload; 0; 1; dup_x2; iastore; istore",
        ),
        (
            "long[] a, long r",
            "r = (a[0] = 1L);",
            "aload; 0; 1L; dup2_x2; lastore; lstore",
        ),
        (
            "int[] a",
            "a[0] += 2;",
            "aload; 0; dup2; iaload; 2; iadd; iastore",
        ),
        (
            "byte[] a, int r",
            "r = (a[0] += 1);",
            "aload; 0; dup2; baload; 1; iadd; i2b; dup_x2; bastore; istore",
        ),
        (
            "long[] a, long r",
            "r = (a[0] += 1);",
            "aload; 0; dup2; laload; 1L; ladd; dup2_x2; lastore; lstore",
        ),
        (
            "char[] a",
            "a[0]++;",
            "aload; 0; dup2; caload; 1; iadd; i2c; castore",
        ),
        (
            "short[] a, int r",
            "r = a[0]--;",
            "aload; 0; dup2; saload; dup_x2; 1; isub; i2s; sastore; istore",
        ),
        (
            "short[] a, int r",
            "r = --a[0];",
            "aload; 0; dup2; saload; 1; isub; i2s; dup_x2; sastore; istore",
        ),
        (
            "long[] a, long r",
            "r = a[0]++;",
            "aload; 0; dup2; laload; dup2_x2; 1L; ladd; lastore; lstore",
        ),
        (
            "long[] a, long r",
            "r = ++a[0];",
            "aload; 0; dup2; laload; 1L; ladd; dup2_x2; lastore; lstore",
        ),
        (
            "int[] a",
            "++a[0];",
            "aload; 0; dup2; iaload; 1; iadd; iastore",
        ),
        (
            "long[] a",
            "a[0] += 1;",
            "aload; 0; dup2; laload; 1L; ladd; lastore",
        ),
        (
            "long[] a",
            "a[0]++;",
            "aload; 0; dup2; laload; 1L; ladd; lastore",
        ),
        (
            "long[] a",
            "++a[0];",
            "aload; 0; dup2; laload; 1L; ladd; lastore",
        ),
        (
            "String[] a, String s, String r",
            "r = (a[0] += s);",
            "aload; 0; dup2; aaload; aload; invokedynamic; dup_x2; aastore; astore",
        ),
        (
            "boolean[] a, boolean r",
            "r = a[0];",
            "aload; 0; baload; istore",
        ),
        (
            "float[] a, float r",
            "r = a[0];",
            "aload; 0; faload; fstore",
        ),
        (
            "double[] a, double r",
            "r = a[0];",
            "aload; 0; daload; dstore",
        ),
        (
            "int[][] a, int r",
            "r = a[0].length;",
            "aload; 0; aaload; arraylength; istore",
        ),
        (
            "int[] a",
            "a.clone();",
            "aload; invokevirtual [I.clone()Ljava/lang/Object;; checkcast [I; pop",
        ),
        (
            "",
            "new int[1].clone();",
            "1; newarray 10; invokevirtual [I.clone()Ljava/lang/Object;; checkcast [I; pop",
        ),
        (
            "int[] a",
            "a = a.clone();",
            "aload; invokevirtual [I.clone()Ljava/lang/Object;; checkcast [I; astore",
        ),
        (
            "String[][] a",
            "a = a.clone();",
            "aload; invokevirtual [[Ljava/lang/String;.clone()Ljava/lang/Object;; checkcast [[Ljava/lang/String;; astore",
        ),
    ] {
        assert_eq!(
            body_code(parameters, body),
            format!("{expected}; return"),
            "{parameters}: {body}"
        );
    }
}

#[test]
fn null_conditional_receivers_keep_every_instruction() {
    for (parameters, body, expected) in [
        (
            "int[] a, int r",
            "r = (true ? null : a).length;",
            "null; arraylength; istore",
        ),
        (
            "int[] a, int r",
            "r = (false ? a : null).length;",
            "null; arraylength; istore",
        ),
        (
            "int[] a",
            "(true ? null : a).clone();",
            "null; invokevirtual [I.clone()Ljava/lang/Object;; checkcast [I; pop",
        ),
        (
            "String[] a",
            "(true ? null : a).clone();",
            "null; invokevirtual [Ljava/lang/String;.clone()Ljava/lang/Object;; checkcast [Ljava/lang/String;; pop",
        ),
        (
            "int[][] a, int r",
            "r = ((true ? null : a)[0]).length;",
            "null; 0; aaload; arraylength; istore",
        ),
        (
            "int[][] a",
            "((true ? null : a)[0]).clone();",
            "null; 0; aaload; invokevirtual [I.clone()Ljava/lang/Object;; checkcast [I; pop",
        ),
        (
            "int[][] a",
            "(true ? null : a)[0][0] = 5;",
            "null; 0; aaload; 0; 5; iastore",
        ),
        (
            "int[] a, boolean c",
            "(true ? null : a)[c ? 0 : 1] = 2;",
            "null; iload; 0x99; 0; 0xa7; 1; 2; iastore",
        ),
        (
            "String[] a, String r",
            "r = ((true ? null : a)[0]) + \"x\";",
            "null; 0; aaload; invokedynamic; astore",
        ),
        (
            "String[] a",
            "(true ? null : a)[0] += \"x\";",
            "null; 0; dup2; aaload; invokedynamic; aastore",
        ),
    ] {
        assert_eq!(
            body_code(parameters, body),
            format!("{expected}; return"),
            "{body}"
        );
    }
    let switched = body_code(
        "String[] a",
        "switch ((true ? null : a)[0]) { case \"a\": break; }",
    );
    assert!(switched.starts_with("null; 0; aaload; "), "{switched}");
    assert!(switched.contains("invokevirtual"), "{switched}");
}

#[test]
fn array_expressions_are_never_constant() {
    let class = decode_full_class(&assert_compiles(&member(
        "static final int[] A = {1}; static int[] b = {2}; \
         static final boolean B = true || new int[0].length == 0; static final int K = 3;",
    )));
    let constants: Vec<(&str, bool)> = class
        .fields
        .iter()
        .map(|field| (field.name.as_str(), field.constant_value.is_some()))
        .collect();
    assert_eq!(
        constants,
        [("A", false), ("b", false), ("B", false), ("K", true)]
    );
    // The loop condition is not a constant expression, so the loop can complete.
    assert_compiles(&member(
        "static int f() { while (true || new int[0].length == 0) {} return 1; }",
    ));
    assert_semantic_with_msg(
        &member("static int f() { while (true) {} return 1; }"),
        "unreachable",
    );
}

#[test]
fn decoder_rejects_malformed_array_instructions() {
    for (code, message) in [
        (&[0xbc, 3][..], "invalid newarray type 3"),
        (&[0xbc, 12], "invalid newarray type 12"),
        (&[0xc5, 0, 1, 0], "multianewarray without dimensions"),
        (&[0xbd, 0], "truncated"),
        (&[0xc5, 0, 1], "truncated"),
    ] {
        let err = decode_instructions_with_pc(code).unwrap_err();
        assert!(err.contains(message), "{code:?}: {err}");
    }
    assert!(decode_instructions_with_pc(&[0xbc, 4, 0xbc, 11, 0xc5, 0, 1, 1]).is_ok());
}
