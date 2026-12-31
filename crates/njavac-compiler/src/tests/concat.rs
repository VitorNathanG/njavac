use crate::CompilePhase;
use crate::ast::{ClassMember, ExprId, ExprKind, MethodBody, StmtKind};
use crate::desugar::{ConcatCall, concat_calls};
use crate::diagnostic::DiagnosticCode::CodegenError;
use crate::test_library::standard;

/// The calls for the concatenation `expr`, or for `s += expr` with `appends`. An operand is shown
/// by its name, or as `?` if it is not a name.
fn calls(consts: &[&str], expr: &str, appends: bool) -> Vec<(bool, String, Vec<u16>, Vec<String>)> {
    let consts = consts.iter().enumerate();
    let consts: String = consts
        .map(|(i, it)| format!("static final String K{i} = \"{it}\"; "))
        .collect();
    let operator = if appends { "+=" } else { "=" };
    let source = format!(
        "class C {{ {consts} static void f(int i, long l, double d, String s, Object o) {{ s {operator} {expr}; }} }}"
    );
    let tokens = crate::lexer::lex(&source).unwrap();
    let program = crate::parser::parse(vec![tokens]).unwrap();
    let analysis = crate::sema::analyze(&program, &["C.java"], standard()).unwrap();
    let Some(ClassMember::Method(method)) = program.classes[0].members.last() else {
        panic!("the last member is a method");
    };
    let MethodBody::Block { stmts, .. } = &method.body else {
        panic!("the method has a body");
    };
    let StmtKind::Expr(statement) = &stmts[0].kind else {
        panic!("the statement is an expression");
    };
    let (ExprKind::Assign { value: root, .. } | ExprKind::CompoundAssign { value: root, .. }) =
        program.exprs[*statement]
    else {
        panic!("the expression is an assignment");
    };
    let name = |id: ExprId| match &program.exprs[id] {
        ExprKind::Name(name) => name.text.clone().into_string(),
        _ => "?".to_owned(),
    };
    let show = |call: ConcatCall| {
        let operands: String = call.operands.into_iter().map(name).collect();
        let constants = call.constants.iter();
        let constants = constants.map(|it| String::from_utf16(it.units()).unwrap());
        (
            call.appends,
            operands,
            call.recipe.units().to_vec(),
            constants.collect(),
        )
    };
    let calls = concat_calls(&program.exprs, &analysis, root, appends);
    calls.into_iter().map(show).collect()
}

/// Check whether each call appends, its operands, its recipe, and its constants.
fn assert_calls(
    consts: &[&str],
    expr: &str,
    appends: bool,
    expected: &[(bool, &str, &str, &[&str])],
) {
    let found = calls(consts, expr, appends);
    assert_eq!(
        found.len(),
        expected.len(),
        "{}",
        &expr[..expr.len().min(80)]
    );
    for (found, expected) in found.iter().zip(expected) {
        assert_eq!((found.0, found.1.as_str()), (expected.0, expected.1));
        let recipe: Vec<u16> = expected.2.encode_utf16().collect();
        assert!(found.2 == recipe, "recipe of {} units", found.2.len());
        assert!(found.3 == expected.3, "{} constants", found.3.len());
    }
}

#[test]
fn operands_and_constants_keep_their_order() {
    for (expr, appends, operands, recipe) in [
        ("s + i + l", false, "sil", "\u{1}\u{1}\u{1}"),
        ("1 + 2 + s + 1 + 2", false, "s", "3\u{1}12"),
        ("i + i + s", false, "?s", "\u{1}\u{1}"),
        ("s + (i + i)", false, "s?", "\u{1}\u{1}"),
        (
            "(\"a\" + ((s)) + 'b') + (true + (\"\" + o))",
            false,
            "so",
            "a\u{1}btrue\u{1}",
        ),
        ("\"\" + s + \"\" + null", false, "s?", "\u{1}\u{1}"),
        ("i", true, "i", "\u{1}\u{1}"),
        ("i + i", true, "?", "\u{1}\u{1}"),
        ("\"a\" + 1", true, "", "\u{1}a1"),
        ("\"a\" + s + 1", true, "s", "\u{1}a\u{1}1"),
        ("\"\"", true, "", "\u{1}"),
    ] {
        assert_calls(&[], expr, appends, &[(appends, operands, recipe, &[])]);
    }
}

#[test]
fn a_constant_with_a_tag_is_not_part_of_the_recipe() {
    assert_calls(
        &["\\1", "b\\2"],
        "K0 + s + \"a\" + K1 + i + \"c\"",
        false,
        &[(false, "si", "\u{2}\u{1}\u{2}\u{1}c", &["\u{1}", "ab\u{2}"])],
    );
}

#[test]
fn a_call_has_at_most_200_slots_of_operands() {
    for (start, operand, count, appends, first) in [
        ("\"\"", "i", 200, false, 200),
        ("\"\"", "i", 201, false, 200),
        ("\"\"", "l", 100, false, 100),
        ("\"\"", "d", 101, false, 100),
        ("\"\"", "i", 199, true, 199),
        ("\"\"", "i", 200, true, 199),
        // One slot of the 200 stays free.
        ("\"\"", "l", 99, true, 99),
        ("\"\"", "l", 100, true, 99),
    ] {
        let expr = format!("{start}{}", format!(" + {operand}").repeat(count));
        let tags = |count: usize| "\u{1}".repeat(count);
        let (operands, rest) = (operand.repeat(first), operand.repeat(count - first));
        let recipe = tags(first + usize::from(appends));
        let next = tags(1 + count - first);
        let calls: [(bool, &str, &str, &[&str]); 2] = [
            (appends, &operands, &recipe, &[]),
            (true, &rest, &next, &[]),
        ];
        let len = if count > first { 2 } else { 1 };
        assert_calls(&[], &expr, appends, &calls[..len]);
    }
    let tags = "\u{1}".repeat(200);
    let expr = format!("\"\"{}", " + i".repeat(400));
    let (first, second) = ("i".repeat(200), "i".repeat(199));
    assert_calls(
        &[],
        &expr,
        false,
        &[
            (false, &first, &tags, &[]),
            (true, &second, &tags, &[]),
            (true, "i", "\u{1}\u{1}", &[]),
        ],
    );
}

#[test]
fn long_constants_leave_the_recipe() {
    // Characters with one, two, and three bytes.
    for (char, count, rest) in [
        ("a", 65_534, ""),
        ("\u{e9}", 32_767, ""),
        ("\u{20ac}", 21_844, "aa"),
    ] {
        let fits = format!("{}{rest}", char.repeat(count));
        let long = format!("{fits}a");
        assert_calls(
            &[&long],
            "K0 + s",
            false,
            &[(false, "s", "\u{2}\u{1}", &[&long])],
        );
        assert_calls(&[&fits], "K0", true, &[(true, "", "\u{1}\u{2}", &[&fits])]);
        // A full recipe takes no other operand.
        assert_calls(
            &[&fits],
            "K0 + s + s",
            false,
            &[
                (false, "s", &format!("{fits}\u{1}"), &[]),
                (true, "s", "\u{1}\u{1}", &[]),
            ],
        );
    }
}

#[test]
fn adjacent_constants_merge_up_to_the_limit_of_a_string() {
    let (a, b) = ("a".repeat(40_000), "b".repeat(25_535));
    assert_calls(
        &[&a, &b],
        "K0 + (K1 + s)",
        false,
        &[(false, "s", "\u{2}\u{1}", &[&format!("{a}{b}")])],
    );
    let longer = format!("{b}b");
    assert_calls(
        &[&a, &longer],
        "K0 + (K1 + s)",
        false,
        &[(false, "s", &format!("{a}\u{2}\u{1}"), &[&longer])],
    );
    // The recipe is full before the first operand. The constant that starts the next call would
    // fit in its recipe.
    let full = "a".repeat(65_534);
    assert_calls(
        &[&full, &a],
        "K0 + (K0 + (K1 + s))",
        false,
        &[
            (false, "", &format!("{full}\u{2}"), &[&full]),
            (true, "s", "\u{1}\u{2}\u{1}", &[&a]),
        ],
    );
    // The first constant is in the recipe, and 200 more are the limit of a call.
    let expr = format!("{}s{}", "K0 + (".repeat(202), ")".repeat(202));
    let constants = [a.as_str(); 200];
    assert_calls(
        &[&a],
        &expr,
        false,
        &[
            (
                false,
                "",
                &format!("{a}{}", "\u{2}".repeat(200)),
                &constants,
            ),
            (true, "s", "\u{1}\u{2}\u{1}", &[&a]),
        ],
    );
}

#[test]
fn a_constant_that_no_class_file_can_have_is_an_error_of_code_generation() {
    let (a, b) = ("a".repeat(40_000), "b".repeat(40_000));
    assert_calls(
        &[&a, &b],
        "s + (K0 + K1) + i",
        false,
        &[(false, "si", "\u{1}\u{2}\u{1}", &[&format!("{a}{b}")])],
    );
    let source = format!(
        "class C {{ static final String A = \"{a}\", B = \"{b}\"; static void f(String s) {{ s = s + (A + B); }} }}"
    );
    let (err, phases) = super::observed_err(&source, "C.java");
    assert_eq!(err.code, CodegenError);
    assert_eq!(&source[err.span.start..err.span.end], "s = s + (A + B);");
    assert_eq!(phases.last(), Some(&CompilePhase::CodegenPlan));
}
