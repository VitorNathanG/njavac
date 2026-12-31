use super::{DecodedFullClass, decode_full_class};
use crate::diagnostic::DiagnosticCode::{
    self, CodegenError, LexicalError, ParseError, SemanticError, UnsupportedSemantic,
};
use crate::diagnostic::{CompileError, UnitDiagnostic};
use crate::test_library::standard;
use crate::{CompiledUnit, SourceUnit, compile_units};

pub(super) fn compile(files: &[(&str, &str)]) -> Result<Vec<CompiledUnit>, UnitDiagnostic> {
    let units: Vec<_> = files
        .iter()
        .map(|&(source_file, source)| SourceUnit {
            source,
            source_file,
        })
        .collect();
    compile_units(&units, standard()).map_err(|error| match error {
        CompileError::Source(error) => error,
        CompileError::Library(error) => panic!("the library failed: {error}"),
    })
}

/// Check that the files `F0.java`, `F1.java`, and so on are refused at the `¦` in
/// one of them.
pub(super) fn assert_refused(code: DiagnosticCode, message: &str, marked: &[&str]) {
    let (unit, position) = marked
        .iter()
        .enumerate()
        .find_map(|(unit, source)| Some((unit, source.find('¦')?)))
        .expect("a file marks its position");
    let names: Vec<String> = (0..marked.len()).map(|i| format!("F{i}.java")).collect();
    let sources: Vec<String> = marked
        .iter()
        .map(|text| text.replacen('¦', "", 1))
        .collect();
    let files: Vec<_> = names
        .iter()
        .zip(&sources)
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect();
    let err = compile(&files).expect_err(marked[unit]);
    let found = &err.diagnostic;
    assert_eq!(
        (
            err.unit,
            found.code,
            found.message.as_str(),
            found.span.start
        ),
        (unit, code, message, position),
        "{marked:?}"
    );
}

#[test]
fn a_diagnostic_points_at_the_token_that_stands_for_the_expression() {
    for (message, body) in [
        (
            "do-while condition requires boolean operands",
            "do {\n f(1);\n } while (\n ¦1);",
        ),
        (
            "void expression cannot be used as a value",
            "int x = 1 +\n g()\n + v¦();",
        ),
        (
            "cannot assign `String` to `int`",
            "int x = b\n ? 1\n : ¦\"a\";",
        ),
        (
            "cannot assign `long` to `int`",
            "int x = g()\n ¦+ 2L * g();",
        ),
        (
            "arithmetic operator requires numeric operands",
            "int x = 3 * (g() - 1 ¦/ b);",
        ),
        (
            "local `z` might not have been initialized",
            "int z; f(1, ¦z += 1);",
        ),
        (
            "local `z` might not have been initialized",
            "int z; f(--(¦z));",
        ),
        (
            "array index must have type byte, short, char, or int",
            "int x = a[g()] + a[¦2L];",
        ),
        (
            "array dimension must have type byte, short, char, or int",
            "a = new int[g()] == a ? a : new int[¦2L];",
        ),
        ("array required for indexing", "int x = a[0]¦[1];"),
        ("unary `-` requires numeric operands", "int x = 1 - ¦-b;"),
        (
            "incompatible types: `boolean` cannot be converted to `int`",
            "int x = 1 + (int) ¦b;",
        ),
    ] {
        let source = format!(
            "class C {{ static void v() {{}} static int g() {{ return 1; }} \
             static void f(int... x) {{}} static void m(boolean b, int[] a) {{ {body} }} }}"
        );
        assert_refused(SemanticError, message, &[&source]);
    }
}

#[test]
fn a_missing_token_is_reported_after_the_previous_one() {
    for (message, source) in [
        (
            "expected `;`, found `}`",
            "class A { int f() { return 1¦ // One.\n } }",
        ),
        (
            "expected `}`, found the end of the file",
            "class A { void f() { f();¦\n // End.\n",
        ),
        (
            "expected `}`, found the end of the file",
            "class A { void f() { f(); }¦\n\n",
        ),
        (
            "expected identifier, found `}`",
            "class A { void f() { this.¦\n } }",
        ),
        (
            "expected `{` or `;`, found `return`",
            "class A { int f()¦\n return 1; }",
        ),
        ("expected `{`, found the end of the file", "class A¦\n"),
        (
            "expected `}`, found the end of the file",
            "class A { int[] a = { 1,¦\n",
        ),
        (
            "expected `:`, found `return`",
            "class A { void f(int i) { switch (i) { case 1¦\n return; } } }",
        ),
        ("expected `class`, found `clas`", "¦clas A {}"),
    ] {
        assert_refused(ParseError, message, &[source]);
    }
}

#[test]
fn a_diagnostic_names_the_unit_that_it_is_about() {
    assert_refused(
        SemanticError,
        "duplicate class `A`",
        &["class A {}", "class B {} class ¦A {}"],
    );
    assert_refused(
        SemanticError,
        "class `Other` is public, should be declared in a file named `Other.java`",
        &[
            "public class F0 {}",
            "public class F1 {} public class ¦Other {}",
        ],
    );
    assert_refused(
        SemanticError,
        "field `x` has private access in `B`",
        &[
            "class A { int f(B b) { return b.¦x; } }",
            "class B { private int x; }",
        ],
    );
    let err = compile(&[
        ("A.java", "class A {}"),
        ("b/B.jav", "class B {} class C {}"),
    ])
    .expect_err("suffix");
    assert_eq!((err.unit, err.diagnostic.span.start), (1, 6));
    assert_eq!(
        err.diagnostic.message,
        "the name of source file `B.jav` does not end in `.java`"
    );
    // Also without a class.
    let err = compile(&[("A.java", "class A {}"), ("B", ";")]).expect_err("suffix");
    assert_eq!((err.unit, err.diagnostic.code), (1, SemanticError));
}

#[test]
fn the_first_error_follows_the_steps_and_then_the_units() {
    // Each program adds an error of an earlier step to a later unit.
    assert_refused(
        SemanticError,
        "cannot assign `boolean` to `int`",
        &["class A { int x = ¦true; }", "class B { int y = true; }"],
    );
    assert_refused(
        SemanticError,
        "duplicate field `y`",
        &[
            "class A { int x = true; } class Z {}",
            "class B { int y; int ¦y; }",
            "class C { int z; int z; }",
        ],
    );
    assert_refused(
        SemanticError,
        "duplicate class `A`",
        &["class A { int y; int y; }", "class B {}", "class ¦A {}"],
    );
    assert_refused(
        SemanticError,
        "duplicate class `A`",
        &["class A {}", "class ¦A {}", "public class Other {}"],
    );
    assert_refused(
        ParseError,
        "expected `class`, found `}`",
        &["class A {} class A {}", "class B {} ¦}", "class C {} }"],
    );
    assert_refused(
        LexicalError,
        "unexpected character: '#'",
        &["class A {} }", "class B {} ¦#", "class C {} #"],
    );
}

#[test]
fn a_class_file_limit_names_its_unit() {
    let fields: String = (0..=u16::MAX).map(|i| format!("int f{i};")).collect();
    let locals: String = (0..32_766).map(|i| format!("long v{i};")).collect();
    let big = format!("class ¦B {{ {fields} }}");
    assert_refused(
        CodegenError,
        "fields count 65536 exceeds 65535",
        &["class A {} class Z {}", &big],
    );
    // All classes are planned before any is written.
    let first = format!("class A {{}} {}", big.replace('¦', ""));
    let deep = format!("class C {{ {{ {locals} long ¦last; }} C(long a) {{}} }}");
    assert_refused(
        CodegenError,
        "method requires too many local slots",
        &[&first, &deep],
    );
}

#[test]
fn units_declare_at_most_65536_classes_together() {
    let classes = |from: usize, to: usize| -> String {
        (from..to)
            .map(|i| format!("class C{i} {{ C{} next; }}", (i + 1) % 65_536))
            .collect()
    };
    let (first, second) = (classes(0, 40_000), classes(40_000, 65_536));
    let units = compile(&[("A.java", &first), ("B.java", &second)]).unwrap();
    assert_eq!(units[1].classes.len(), 25_536);
    assert_refused(
        UnsupportedSemantic,
        "more than 65536 classes in one compilation are unsupported",
        &[&first, &second, "class ¦C0 {}"],
    );
}

#[test]
fn classes_of_java_lang_are_hidden_in_every_unit() {
    assert_refused(
        SemanticError,
        "cannot find symbol `out`",
        &[
            "class A { void f() { System.¦out.println(); } }",
            "class System {}",
        ],
    );
    assert_refused(
        SemanticError,
        "cannot find constructor `Object` with 1 argument(s)",
        &[
            "class A { void f() { new ¦Object(1); } }",
            "class Object {}",
        ],
    );
}

fn class(units: &[CompiledUnit], unit: usize, position: usize) -> DecodedFullClass {
    decode_full_class(&units[unit].classes[position].bytes)
}

#[test]
fn the_result_is_grouped_by_unit() {
    assert_eq!(compile(&[]), Ok(Vec::new()));
    let units = compile(&[
        (
            "x/Two.java",
            "class Z {}\nclass Two { int f(One o) { return o.f(); } }",
        ),
        ("One.java", "\n\nclass One { int f() { return 1; } }"),
        ("y/Two.java", "class Three {}"),
        ("Empty.java", ""),
    ])
    .unwrap();
    let names: Vec<Vec<&str>> = units
        .iter()
        .map(|unit| {
            unit.classes
                .iter()
                .map(|class| class.binary_name.as_str())
                .collect()
        })
        .collect();
    assert_eq!(
        names,
        [vec!["Z", "Two"], vec!["One"], vec!["Three"], vec![]]
    );
    for (unit, position, file, line) in [
        (0, 1, "Two.java", 2),
        (1, 0, "One.java", 3),
        (2, 0, "Two.java", 1),
    ] {
        let class = class(&units, unit, position);
        assert_eq!(class.source_file.as_deref(), Some(file));
        assert_eq!(
            class.methods[0].lines.as_ref().unwrap()[0].1,
            line,
            "{file}"
        );
    }
}

#[test]
fn the_bytes_of_a_class_do_not_depend_on_the_order_of_the_units() {
    let files = [
        (
            "A.java",
            "class A { static final int K = B.K + 1, L = C.L; static String f(B b) { return \"a\" + b.g(K) + L; } }",
        ),
        (
            "B.java",
            "class B { static final int K = C.K * 2, L = A.L; int g(int x) { return x + new C().h + L; } }",
        ),
        (
            "C.java",
            "class C { static final int K = 21, L = B.L; int h = A.K; }",
        ),
    ];
    let expected = compile(&files).unwrap();
    assert_eq!(compile(&files).unwrap(), expected);
    for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let units = compile(&order.map(|i| files[i])).unwrap();
        for (unit, i) in units.iter().zip(order) {
            assert_eq!(*unit, expected[i], "{order:?}");
        }
    }
}

#[test]
fn try_statements_at_the_same_place_of_two_units_are_distinct() {
    // Only the first `finally` block cannot complete normally. If the second one seemed to be like
    // it, `x` would have no value after the statement.
    let abrupt = "class A { int f() { int x; try { x = 1; } finally { return 2; } } }";
    let normal = "class B { int f() { int x; try { x = 1; } finally { f(     ); } return x; } }";
    assert_eq!(abrupt.find("try"), normal.find("try"));
    assert_eq!(abrupt.find("; } } }"), normal.find("; } return x"));
    compile(&[("A.java", abrupt), ("B.java", normal)]).unwrap();
}
