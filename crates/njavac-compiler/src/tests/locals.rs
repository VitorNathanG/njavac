use super::{DecodedFrame, DecodedMethod, compile, decode_full_class};
use crate::classfile::VerificationType;
use crate::diagnostic::DiagnosticCode::{CodegenError, SemanticError};

/// The locals of each frame of a method.
fn frame_locals(method: &DecodedMethod, entry: Vec<VerificationType>) -> Vec<String> {
    let mut locals = entry;
    let frames = method.frames.as_deref().unwrap_or_default();
    let texts = frames.iter().map(|frame| {
        match frame {
            DecodedFrame::Chop(_, count) => locals.truncate(locals.len() - usize::from(*count)),
            DecodedFrame::Append(_, added) => locals.extend(added.iter().cloned()),
            DecodedFrame::Full(_, all, _) => locals.clone_from(all),
            _ => {}
        }
        let names = locals.iter().map(|local| match local {
            VerificationType::Top => "-",
            VerificationType::Integer => "int",
            VerificationType::Long => "long",
            VerificationType::Object(class) => class.rsplit('/').next().expect("a class name"),
            other => panic!("unexpected local {other:?}"),
        });
        names.collect::<Vec<_>>().join(" ")
    });
    texts.collect()
}

/// Check `max_locals` and the locals of each frame of the method `f` with a body.
fn assert_locals(parameters: &str, body: &str, max_locals: u16, frames: &[&str]) {
    let source = format!(
        "class C {{ static int n; static boolean b; static void f({parameters}) {{ {body} }} }}"
    );
    let bytes = compile(&source, "C.java").unwrap_or_else(|err| panic!("{body}: {}", err.message));
    let class = decode_full_class(&bytes);
    let method = class.methods.iter().find(|it| it.name == "f").expect("f");
    let entry = match parameters {
        "" => vec![],
        _ => vec![VerificationType::Object("java/lang/String".into())],
    };
    assert_eq!(frame_locals(method, entry), frames, "{body}");
    assert_eq!(method.max_locals, max_locals, "{body}");
}

#[test]
fn a_slot_has_no_type_after_the_scope_of_its_local() {
    for (body, max_locals, frames) in [
        (
            "{ int a = 1; n = a; } do { long t = 1; n = (int) t; } while (b);",
            2,
            &[""][..],
        ),
        (
            "{ int a = 1; n = a; } long u; do { u = 1; n = (int) u; } while (b);",
            2,
            &[""],
        ),
        (
            "{ int a = 1; n = a; } for (long i = 0; b; i++) {}",
            2,
            &["long", "long"],
        ),
        (
            "{ long a = 1; n = (int) a; } int x = 1, y; if (b) y = 2; else y = 3; n = x + y;",
            2,
            &["int", "int int"],
        ),
        (
            "{ int x = 1, y = 2; n = x + y; } long a; if (b) a = 1; else a = 2; n = (int) a;",
            2,
            &["", "long"],
        ),
        (
            "while (true) { int a = n; if (a > 0) break; } \
             do { long t = 1; n = (int) t; } while (b);",
            2,
            &["", "int", ""],
        ),
        (
            "do { int a = n; if (a > 0) continue; else break; } while (b); \
             long t = 1; while (b) t = 2;",
            2,
            &["", "int", "", "", "long", "long"],
        ),
        (
            "for (int i = 0; b && false; ) {} long t = 1; if (b) n = (int) t;",
            2,
            &["int", "long"],
        ),
    ] {
        assert_locals("", body, max_locals, frames);
    }
}

#[test]
fn a_continue_target_has_the_locals_of_the_for_header() {
    for (body, max_locals, frames) in [
        (
            "for (int i = 0, j = 1; b; i += j) { long t = 1; if (t > 0) continue; n++; }",
            4,
            &["int int", "int int long", "int int", "int int"][..],
        ),
        (
            "for (long i = 0; b; i++) { int t = n; if (t > 0) continue; n++; }",
            3,
            &["long", "long int", "long", "long"],
        ),
        (
            "o: for (int i = 0; b; i++) { for (long j = 0; b; j++) { if (b) continue o; } }",
            3,
            &["int", "int long", "int long", "int", "int"],
        ),
        (
            "for (long x : new int[1]) { if (b) continue; n++; } int t = 1; if (b) n = t;",
            5,
            &[
                "[I int int",
                "[I int int long",
                "[I int int",
                "[I int int",
                "int",
            ],
        ),
    ] {
        assert_locals("", body, max_locals, frames);
    }
}

#[test]
fn a_loop_head_has_the_locals_that_are_assigned_before_the_loop() {
    assert_locals("", "int x; do { x = 1; } while (b); n = x;", 1, &[""]);
}

#[test]
fn an_initializer_can_assign_and_read_its_local() {
    assert_locals("", "int x = (x = 1) + x; if (b) n = x;", 1, &["int"]);
    assert_locals("", "int x = (x = 1) + (b ? x : 2);", 1, &["int", "int"]);
}

#[test]
fn a_string_switch_stores_its_selector_during_the_dispatch() {
    assert_locals(
        "String s",
        "switch (s) { case \"a\": int i = 1; n = i; break; default: for (i = 0; b; i++) {} }",
        2,
        &["String String", "String", "String", "String int", "String"],
    );
    assert_locals(
        "String s",
        "int gap; switch (s) { case \"a\": String t = s; switch (t) { case \"b\": n = 1; } }",
        4,
        &[
            "String - String",
            "String",
            "String - String String",
            "String - String",
            "String",
        ],
    );
}

#[test]
fn only_declarations_that_can_be_used_take_slots() {
    assert_locals(
        "",
        "switch (n) { case 0: if (true) break; int i = 5; \
         default: long k = 3; i = 2; if (b) n = i; n = (int) k; }",
        3,
        &["", "", "int long", ""],
    );
    assert_locals(
        "",
        "if (false) { long a = 1, c = 2; } int x = 1; if (b) n = x;",
        1,
        &["int"],
    );
}

#[test]
fn initializer_blocks_use_the_same_slots() {
    let source = "class C { static boolean b; int n; { long t = 1; if (b) n = (int) t; } \
                  { int u = 2; if (b) n = u; } }";
    let class = decode_full_class(&compile(source, "C.java").expect("valid source"));
    let constructor = class.methods.iter().find(|it| it.name == "<init>");
    let constructor = constructor.expect("a constructor");
    let entry = vec![VerificationType::UninitializedThis];
    assert_eq!(frame_locals(constructor, entry), ["C long", "C int"]);
    assert_eq!(constructor.max_locals, 3);
}

/// Declarations that take `count` slots.
fn declarations(count: usize) -> String {
    let longs = (0..count / 2).map(|i| format!("long l{i};"));
    longs
        .chain((count % 2 == 1).then(|| "int last;".into()))
        .collect()
}

#[test]
fn a_body_has_at_most_65535_slots() {
    let full = declarations(65_535);
    let one_free = declarations(65_534);
    let switch = "switch (s) { case \"\": }";
    for (accepted, refused) in [
        (
            format!("static {{ {full} }}"),
            format!("static {{ {full} int ¦x; }}"),
        ),
        (
            format!("{{ {one_free} }}"),
            format!("{{ {one_free} int ¦x; }}"),
        ),
        (
            format!("{{ {} }} C(long a) {{}}", declarations(65_532)),
            format!("{{ {} int ¦x; }} C(long a) {{}}", declarations(65_532)),
        ),
        (
            format!(
                "static void f(String s) {{ {} {switch} }}",
                declarations(65_533)
            ),
            format!("static void f(String s) {{ {one_free} ¦{switch} }}"),
        ),
        (
            format!("static void f() {{ if (false) {{ {full} int x; }} }}"),
            format!("static void f() {{ if (false) {{ }} else {{ {one_free} long ¦x; }} }}"),
        ),
        (
            format!(
                "static {{ {} for (int x : new int[0]) {{ }} }}",
                declarations(65_531)
            ),
            format!(
                "static {{ {} for (int ¦x : new int[0]) {{ }} }}",
                declarations(65_532)
            ),
        ),
    ] {
        compile(&format!("class C {{ {accepted} }}"), "C.java").expect("65,535 slots");
        let marked = format!("class C {{ {refused} }}");
        let err = compile(&marked.replace('¦', ""), "C.java").expect_err("more slots");
        assert_eq!(
            (err.code, err.message.as_str()),
            (CodegenError, "method requires too many local slots")
        );
        assert_eq!(Some(err.span.start), marked.find('¦'));
    }
}

#[test]
fn an_error_of_the_source_precedes_too_many_slots() {
    let source = format!(
        "class C {{ static void f() {{ {} int x; }} }} class D {{ int x = true; }}",
        declarations(65_535)
    );
    let err = compile(&source, "C.java").expect_err("two errors");
    assert_eq!(err.code, SemanticError);
}
