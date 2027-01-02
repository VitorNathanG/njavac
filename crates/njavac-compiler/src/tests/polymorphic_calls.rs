use std::sync::LazyLock;

use super::inheritance::{accept, refuse};
use super::library_rules::references_of;
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{CodegenError, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, NATIVE, PUBLIC, STATIC, VARARGS, library_of, standard_classes,
};

static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    const NATIVE_VARARGS: u16 = PUBLIC | FINAL | NATIVE | VARARGS;
    let of_objects = |result: &str| format!("([Ljava/lang/Object;){result}");
    let mut classes = standard_classes();
    classes.extend([
        ClassSpec::new(PUBLIC | ABSTRACT, "java/lang/invoke/MethodHandle")
            .method(NATIVE_VARARGS, "invoke", &of_objects("Ljava/lang/Object;"))
            .throws(&["java/lang/Throwable"]),
        ClassSpec::new(PUBLIC | ABSTRACT, "java/lang/invoke/VarHandle")
            .method(NATIVE_VARARGS, "get", &of_objects("Ljava/lang/Object;"))
            .method(NATIVE_VARARGS, "set", &of_objects("V"))
            .method(NATIVE_VARARGS, "compareAndSet", &of_objects("Z"))
            .method(PUBLIC | VARARGS, "plain", &of_objects("V")),
        ClassSpec::new(PUBLIC, "java/lang/Kept")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC | STATIC, "any", "()Ljava/lang/Kept;")
            .signed("()Ljava/lang/Kept<+Ljava/lang/Integer;>;")
            .method(PUBLIC, "get", "()Ljava/lang/Object;")
            .signed("()TT;")
            .method(PUBLIC, "all", "()[Ljava/lang/Object;")
            .signed("()[TT;"),
        // The type variable of `B` is above another `Below` or `Object`, and below an array.
        ClassSpec::new(PUBLIC, "java/lang/Below")
            .signed("<A:Ljava/lang/Object;B:TA;>Ljava/lang/Object;")
            .method(PUBLIC | STATIC, "any", "()Ljava/lang/Below;")
            .signed(
                "()Ljava/lang/Below<[Ljava/lang/String;-Ljava/lang/Below<Ljava/lang/Object;*>;>;",
            )
            .method(PUBLIC | STATIC, "object", "()Ljava/lang/Below;")
            .signed("()Ljava/lang/Below<[Ljava/lang/String;-Ljava/lang/Object;>;")
            .method(PUBLIC | STATIC, "gone", "()Ljava/lang/Below;")
            .signed("()Ljava/lang/Below<[Ljava/lang/String;-Ljava/lang/Gone;>;"),
        ClassSpec::new(PUBLIC, "java/lang/Natives")
            .method(
                PUBLIC | NATIVE | VARARGS,
                "objects",
                &of_objects("Ljava/lang/Object;"),
            )
            .method(PUBLIC | VARARGS, "flagged", "(I)V")
            .method(
                PUBLIC | NATIVE | VARARGS,
                "strings",
                "([Ljava/lang/String;)V",
            ),
    ]);
    library_of(&classes)
});

/// A class whose method `f` has the parameters that the calls use.
fn program(body: &str) -> String {
    format!(
        "import java.lang.invoke.*; class X {{ static Object f(VarHandle v, boolean c, boolean d, int n, long l, String s, Integer i, Integer j, Integer k, int[] a, String[] t) {{ {body} }} static void none() {{}} }}"
    )
}

/// The descriptors of the calls of `VarHandle` in the method `f`.
fn descriptors(body: &str) -> Vec<String> {
    let class = &accept(&LIBRARY, &program(body))[0];
    let references = references_of(class);
    references
        .iter()
        .filter_map(|it| {
            let (_, member) = it.split_once("java/lang/invoke/VarHandle.")?;
            Some(member[member.find('(')?..].to_owned())
        })
        .collect()
}

#[test]
fn argument_types_become_parameter_types() {
    for (args, expected) in [
        ("", ""),
        ("n, l, s, a, t", "IJLjava/lang/String;[I[Ljava/lang/String;"),
        ("(byte) n, (short) n, 'a', 1f, 1.0, c", "BSCFDZ"),
        ("i, new X(), new X[1][1]", "Ljava/lang/Integer;LX;[[LX;"),
        ("(Object) s", "Ljava/lang/Object;"),
        ("t", "[Ljava/lang/String;"),
        ("null", "Ljava/lang/Void;"),
        ("((null)), 1", "Ljava/lang/Void;I"),
        ("(String) null", "Ljava/lang/String;"),
        // Standalone conditional expressions.
        ("c ? 1 : l, c ? c : d", "JZ"),
        ("c ? i : j", "Ljava/lang/Integer;"),
        // Only the first operand converts to `Object[]`.
        ("c ? t : n", "Ljava/lang/Object;"),
        ("(c ? (d ? i : j) : (k))", "Ljava/lang/Integer;"),
        // Conditional expressions with a target type.
        ("c ? null : null, 1", "Ljava/lang/Object;I"),
        ("c ? i : null", "Ljava/lang/Object;"),
        ("c ? i : (d ? i : null)", "Ljava/lang/Object;"),
        ("c ? t : null", "[Ljava/lang/Object;"),
        ("c ? new int[1][] : t", "[Ljava/lang/Object;"),
        ("((c ? null : null))", "[Ljava/lang/Object;"),
        ("c ? t : null, 1", "Ljava/lang/Object;I"),
        ("c ? (Object) t : null", "Ljava/lang/Object;"),
        ("c ? a : a", "Ljava/lang/Object;"),
        // The first operand has a type variable below an array type, but is no subtype of it.
        ("c ? Below.any() : null", "Ljava/lang/Object;"),
        // The other operand is no array, or there is another argument.
        ("c ? Below.any() : s", "Ljava/lang/Object;"),
        ("c ? Below.gone() : null, 1", "Ljava/lang/Object;I"),
        // The first operand is a subtype of an array type through its wildcard.
        ("c ? Below.object() : null", "[Ljava/lang/Object;"),
        // The component type of these arrays is a type that no declaration can have.
        (
            "(c ? new int[1][] : new String[1])[0]",
            "Ljava/io/Serializable;",
        ),
        (
            "(c ? new int[1][] : new long[1][])[0]",
            "Ljava/io/Serializable;",
        ),
        (
            "(c ? new int[1][][] : new String[1][])[0]",
            "[Ljava/io/Serializable;",
        ),
        (
            "(c ? new int[1][][] : new long[1][][])[0]",
            "[Ljava/io/Serializable;",
        ),
    ] {
        let found = descriptors(&format!("v.set({args}); return s;"));
        assert_eq!(found, [format!("({expected})V")], "{args}");
    }
}

#[test]
fn an_argument_can_have_an_inaccessible_class() {
    let class = &accept(
        &LIBRARY,
        "class X { void f(java.lang.invoke.VarHandle v) { v.set(p.Open.make()); } } | package p; public class Open { public static Shut make() { return null; } } class Shut {}",
    )[0];
    let references = references_of(class);
    assert_eq!(
        references.last().unwrap(),
        "virtual java/lang/invoke/VarHandle.set:(Lp/Shut;)V"
    );
}

#[test]
fn the_context_gives_the_result_type() {
    const OBJECT: &str = "Ljava/lang/Object;";
    for (body, expected) in [
        ("v.get(); return s;", "V"),
        ("for (v.get(); c; ) {} return s;", "V"),
        ("for (; c; v.get()) {} return s;", "V"),
        ("return v.get();", OBJECT),
        ("return (v.get());", OBJECT),
        ("Object o = c ? v.get() : s; return o;", OBJECT),
        ("return (String) (c ? v.get() : s);", OBJECT),
        ("return s + v.get();", OBJECT),
        ("return v.get().toString();", OBJECT),
        ("return (String) v.get();", "Ljava/lang/String;"),
        (
            "return (Object) (String) ((v.get()));",
            "Ljava/lang/String;",
        ),
        ("return (int[]) v.get();", "[I"),
        ("return (Kept<Integer>) v.get();", "Ljava/lang/Kept;"),
        ("n = (int) v.get(); return s;", "I"),
        ("l = (long) (int) (v.get()); return s;", "I"),
        ("c = (boolean) v.get(); return s;", "Z"),
        ("return (String) String.valueOf(v.get());", OBJECT),
        // Another declared result type stays.
        ("v.compareAndSet(); return s;", "Z"),
        ("c = (boolean) v.compareAndSet(); return s;", "Z"),
    ] {
        assert_eq!(descriptors(body), [format!("(){expected}")], "{body}");
    }
    assert_eq!(
        descriptors("return (String) v.get((int) v.get(1), v.get(l));"),
        [
            "(I)I",
            "(J)Ljava/lang/Object;",
            "(ILjava/lang/Object;)Ljava/lang/String;"
        ]
    );
}

#[test]
fn the_statement_and_a_cast_that_the_result_satisfies_write_nothing() {
    for (body, expected) in [
        ("v.get(); return null;", &[0x2a, 0xb6, 0x01, 0xb0][..]),
        ("return (String) v.get();", &[0x2a, 0xb6, 0xb0]),
        // The result is the raw type, whose conversion to this one is checked.
        ("return (Kept<?>) v.get();", &[0x2a, 0xb6, 0xc0, 0xb0]),
    ] {
        let class = &accept(&LIBRARY, &program(body))[0];
        let method = class.methods.iter().find(|it| it.name == "f").unwrap();
        let instructions = decode_instructions_with_pc(&method.code).unwrap();
        let opcodes: Vec<_> = instructions
            .iter()
            .map(|&(pc, _)| method.code[usize::from(pc)])
            .collect();
        assert_eq!(opcodes, expected, "{body}");
    }
}

#[test]
fn a_call_has_at_most_255_slots() {
    let call = |arg: &str, count: usize, last: &str| {
        format!("v.¦set({}{last});", vec![arg; count].join(", "))
    };
    for (accepted, refused) in [
        (call("1", 254, ""), call("1", 255, "")),
        (call("1L", 127, ""), call("1L", 127, ", 1")),
        (call("1.0", 126, ", 1, 1"), call("1.0", 128, "")),
    ] {
        let accepted = accepted.replace('¦', "");
        accept(&LIBRARY, &program(&format!("{accepted} return s;")));
        for body in [
            format!("{refused} return s;"),
            format!("if (false) {refused} return s;"),
        ] {
            refuse(
                &LIBRARY,
                &[(
                    CodegenError,
                    "a call of method `set` requires more than 255 parameter slots",
                    &[&program(&body)],
                )],
            );
        }
    }
}

#[test]
fn other_calls_follow_the_ordinary_rules() {
    accept(
        &LIBRARY,
        "class X { Object f(Natives n, Object[] o, String[] s, VarHandle v) { n.strings(s); n.strings(); n.strings(\"a\", \"b\"); v.plain(1); n.objects(s); return n.objects(o, 1); } }"
            .replace("class X", "import java.lang.invoke.*; class X")
            .as_str(),
    );
    let row = |body: &str| program(&format!("{body} return s;"));
    accept(&LIBRARY, &row("n = (int) (c ? v.get() : v.get());"));
    refuse(
        &LIBRARY,
        &[
            (
                UnsupportedSemantic,
                "this call with a value whose type is a type variable is unsupported",
                &[&row("v.set(1, Kept.any().get¦());")],
            ),
            (
                UnsupportedSemantic,
                "this call with a value whose type is an array of a type variable is unsupported",
                &[&row("v.set(1, Kept.any().all¦());")],
            ),
            (
                UnsupportedSemantic,
                "a conditional expression that perhaps is an array as the argument of a signature polymorphic method is unsupported",
                &[&row("v.set(c ¦? Below.gone() : null);")],
            ),
            (
                SemanticError,
                "cannot assign `Object` to `int`",
                &[&row("n = v.get¦();")],
            ),
            (
                SemanticError,
                "void expression cannot be used as a value",
                &[&row("v.set(none¦());"), &row("Object o = v.set¦(1);")],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by method `invoke`",
                &[&row("MethodHandle m = null; m.¦invoke(1);")],
            ),
            (
                SemanticError,
                "no suitable overload found for method `strings`",
                &[
                    &row("Natives m = null; m.¦strings(n);"),
                    &row("Natives m = null; m.¦strings(s, n);"),
                ],
            ),
            (
                UnsupportedSemantic,
                "an argument of type `java.io.Serializable & Comparable` in a call of method `set` is unsupported",
                &[
                    "class X { void f(boolean c, java.lang.invoke.VarHandle v) { v.¦set((c ? new Integer[1] : new String[1])[0]); } }",
                ],
            ),
            // The class file has the flag for variable arity, but no array parameter.
            (
                SemanticError,
                "cannot find method `flagged` with 2 argument(s)",
                &[&row("Natives m = null; m.¦flagged(1, 2);")],
            ),
        ],
    );
}
