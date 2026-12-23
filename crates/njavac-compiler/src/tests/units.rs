use super::{DecodedFullClass, decode_full_class};
use crate::diagnostic::DiagnosticCode::{
    self, CodegenError, LexicalError, ParseError, SemanticError, UnsupportedSemantic,
};
use crate::diagnostic::{CompileError, UnitDiagnostic};
use crate::test_library::standard;
use crate::{CompiledUnit, SourceUnit, compile_units};

fn compile(files: &[(&str, &str)]) -> Result<Vec<CompiledUnit>, UnitDiagnostic> {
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
fn assert_refused(code: DiagnosticCode, message: &str, marked: &[&str]) {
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
    // Each file must declare a class.
    assert_refused(
        ParseError,
        "expected Class, found Eof",
        &["class A {}", ";;¦", "class B {}"],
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
}

#[test]
fn the_first_error_follows_the_steps_and_then_the_units() {
    // Each program adds an error of an earlier step to a later unit.
    assert_refused(
        SemanticError,
        "cannot assign `boolean` to `int`",
        &["class A { int ¦x = true; }", "class B { int y = true; }"],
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
        "expected Class, found RBrace",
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
    let locals: String = (0..32_767).map(|i| format!("long v{i};")).collect();
    let big = format!("class ¦B {{ {fields} }}");
    assert_refused(
        CodegenError,
        "fields count 65536 exceeds 65535",
        &["class A {} class Z {}", &big],
    );
    // All classes are planned before any is written.
    let first = format!("class A {{}} {}", big.replace('¦', ""));
    let deep = format!("class C {{ {{ {locals} }} ¦C(long a) {{}} }}");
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
        UnsupportedSemantic,
        "source class `String` hides `java.lang.String`, which is unsupported",
        &["class A { ¦String s = \"a\"; }", "class String {}"],
    );
    assert_refused(
        UnsupportedSemantic,
        "source class `Object` hides `java.lang.Object`, which is unsupported",
        &["class A { void f() { new ¦Object(); } }", "class Object {}"],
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
    assert_eq!(names, [vec!["Z", "Two"], vec!["One"], vec!["Three"]]);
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
