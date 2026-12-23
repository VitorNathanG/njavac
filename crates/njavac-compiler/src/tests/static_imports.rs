//! Static imports (JLS 25 §7.5.3, §7.5.4).

use super::library_rules::references_of;
use super::units::{assert_refused, compile};
use super::{DecodedFullClass, decode_full_class};
use crate::diagnostic::DiagnosticCode::{self, ParseError, SemanticError, UnsupportedSemantic};

const P: &str = "package p; public class F1 { public static int x, y; static int near; public int i; \
    private static int own; protected static int kept; public static final int K = 7; \
    public static final String T = \"t\"; public static F1 it; \
    public static int calc() { return 1; } public static int calc(int a) { return 2; } \
    static int calc(String a) { return 3; } private static int g() { return 4; } \
    public int h() { return 5; } public static int m(long a) { return 6; } \
    public static int yield() { return 7; } public static int toString(int a) { return 8; } }";
const Q: &str = "package q; public class F2 { public static int x; \
    public static int calc(double a) { return 1; } public static int calc(int a) { return 2; } \
    public static int m(int a) { return 3; } public static int only() { return 4; } }";
const H: &str = "package p; class H { public static int z; }";

fn refuse(rows: &[(DiagnosticCode, &str, &[&str])]) {
    for (code, message, sources) in rows {
        for source in *sources {
            assert_refused(*code, message, &[source, P, Q, H]);
        }
    }
}

/// Compile `source` with the other files and return its first class.
fn accept(source: &str) -> DecodedFullClass {
    let files = [
        ("C.java", source),
        ("F1.java", P),
        ("F2.java", Q),
        ("H.java", H),
    ];
    let units = compile(&files).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    decode_full_class(&units[0].classes[0].bytes)
}

/// The members of other classes that the program refers to.
fn references(source: &str) -> Vec<String> {
    references_of(&accept(source))
}

#[test]
fn the_syntax_of_static_imports() {
    refuse(&[
        (
            ParseError,
            "expected Dot, found Semicolon",
            &["import static F1¦;"],
        ),
        (
            ParseError,
            "expected identifier, found Star",
            &["import static ¦*;"],
        ),
        (
            ParseError,
            "expected identifier, found Static",
            &["import static ¦static p.F1.x;"],
        ),
        (
            ParseError,
            "`var` cannot be used as a type name",
            &["import static p.¦var.x;", "import static p.¦var.*;"],
        ),
        (
            ParseError,
            "a method `yield` can be called only with a qualifier",
            &[
                "import static p.F1.yield; class C { int f() { return ¦yield(); } }",
                "class C { static void yield(int i) {} void f() { ¦yield(4); } }",
                "class C { static int[] yield(int i) { return null; } int f() { return ¦yield(4)[0]; } }",
            ],
        ),
    ]);
    assert_eq!(
        references("import static p.F1.yield; class C { int f() { return p.F1.yield(); } }"),
        ["static p/F1.yield:()I"]
    );
}

#[test]
fn a_static_import_names_an_accessible_class_and_member() {
    refuse(&[
        (
            SemanticError,
            "`p.F1` has no accessible static member `none`",
            &["import static p.F1.¦none; class C {}"],
        ),
        (
            SemanticError,
            "`p.F1` has no accessible static member `i`",
            &["import static p.F1.¦i;"],
        ),
        (
            SemanticError,
            "`p.F1` has no accessible static member `h`",
            &["import static p.F1.¦h;"],
        ),
        (
            SemanticError,
            "`p.F1` has no accessible static member `near`",
            &[
                "import static p.F1.¦near;",
                "package z; import static p.F1.¦near;",
            ],
        ),
        (
            SemanticError,
            "`p.F1` has no accessible static member `kept`",
            &["import static p.F1.¦kept;"],
        ),
        (
            SemanticError,
            "`p.F1` has no accessible static member `own`",
            &["package p; import static p.F1.¦own;"],
        ),
        (
            SemanticError,
            "`p.C` has no accessible static member `own`",
            &["package p; import static p.C.¦own; class C { private static int own; }"],
        ),
        (
            SemanticError,
            "`java.util.GregorianCalendar` has no accessible static member `count`",
            &["import static java.util.GregorianCalendar.¦count;"],
        ),
        (
            SemanticError,
            "`java.util.Calendar` has no accessible static member `Node`",
            &["import static java.util.Calendar.¦Node;"],
        ),
        (
            SemanticError,
            "`Object` has no accessible static member `hashCode`",
            &["import static java.lang.Object.¦hashCode;"],
        ),
        (
            SemanticError,
            "class `p.H` is not public in its package",
            &["import static p.¦H.z;", "import static p.¦H.*;"],
        ),
        (
            SemanticError,
            "`p.F1` has no accessible static member `g`",
            &["package p; import static p.F1.¦g;"],
        ),
        (
            SemanticError,
            "`java.util.logging.Level` has no accessible static member `intValue`",
            &["import static java.util.logging.Level.¦intValue;"],
        ),
        (
            SemanticError,
            "cannot find symbol `p.None`",
            &["import static p.¦None.x;", "import static p.¦None.*;"],
        ),
        (
            SemanticError,
            "package `none` does not exist",
            &["import static ¦none.F1.x;", "import static ¦none.F1.*;"],
        ),
        // The class of the unnamed package.
        (
            SemanticError,
            "cannot find symbol `C`",
            &[
                "import static ¦C.v; class C { static int v; }",
                "import static ¦C.*; class C { static int v; }",
            ],
        ),
        (
            UnsupportedSemantic,
            "member class `Entry` is unsupported",
            &[
                "import static java.util.Map.¦Entry;",
                "import static java.util.TreeMap.¦Entry;",
                "import static java.util.Map.¦Entry.comparingByKey;",
                "import static java.util.Map.¦Entry.*;",
            ],
        ),
        (
            UnsupportedSemantic,
            "`java.lang.StableValue` is a preview class, which is unsupported",
            &["import static java.lang.¦StableValue.*;"],
        ),
    ]);
    for source in [
        "import static p.F1.x; import static q.F2.x; class C {}",
        "import static p.F1.*; import static q.F2.*; class C {}",
        "package p; import static p.F1.near; import static p.F1.kept; import static p.H.*; \
         class C { int f() { return near + kept + z; } }",
        "package p; import static p.C.v; class C { static int v; }",
    ] {
        accept(source);
    }
}

#[test]
fn imported_fields_behave_like_those_of_their_class() {
    assert_eq!(
        references(
            "import static p.F1.*; import static java.util.logging.Level.INFO; class C { \
             int f() { x = 3; y += x; it.i++; (x)--; return INFO.intValue(); } }"
        ),
        [
            "putstatic p/F1.x:I",
            "getstatic p/F1.y:I",
            "getstatic p/F1.x:I",
            "putstatic p/F1.y:I",
            "getstatic p/F1.it:Lp/F1;",
            "getfield p/F1.i:I",
            "putfield p/F1.i:I",
            "getstatic p/F1.x:I",
            "putstatic p/F1.x:I",
            "getstatic java/util/logging/Level.INFO:Ljava/util/logging/Level;",
            "virtual java/util/logging/Level.intValue:()I",
        ]
    );
    refuse(&[
        (
            SemanticError,
            "cannot assign a value to final variable `K`",
            &["import static p.F1.K; class C { void f() { ¦K = 1; } }"],
        ),
        // Instance fields and those that are not accessible are not imported.
        (
            SemanticError,
            "cannot find symbol `near`",
            &["import static p.F1.*; class C { int f() { return ¦near; } }"],
        ),
        (
            SemanticError,
            "cannot find symbol `i`",
            &["import static p.F1.*; class C { int f() { return ¦i; } }"],
        ),
        (
            SemanticError,
            "cannot find symbol `x`",
            &[
                "class C { int f() { return ¦x; } }",
                "import static p.F1.y; class C { int f() { return ¦x; } }",
            ],
        ),
        (
            UnsupportedSemantic,
            "selecting `LIMIT` from an interface is unsupported",
            &["import static java.util.Rules.*; class C { int f() { return ¦LIMIT; } }"],
        ),
        (
            UnsupportedSemantic,
            "a switch over this type is unsupported",
            &["import static java.util.logging.Level.*; class C { \
               void f(Object o) { ¦switch (o) { case INFO: default: } } }"],
        ),
    ]);
    assert_refused(
        SemanticError,
        "cannot find symbol `x`",
        &[
            "import static p.F1.x; class C { int f() { return x; } }",
            P,
            "class D { int f() { return ¦x; } }",
        ],
    );
}

#[test]
fn the_nearest_declaration_of_a_field_wins() {
    // By name before on demand, whatever the order.
    for imports in [
        "import static p.F1.*; import static q.F2.x;",
        "import static q.F2.x; import static p.F1.*;",
        "import static q.F2.x; import static q.F2.x; import static q.F2.*;",
        "import static q.F2.*; import static q.F2.*;",
    ] {
        let source = format!("{imports} class C {{ int f() {{ return x; }} }}");
        assert_eq!(references(&source), ["getstatic q/F2.x:I"], "{imports}");
    }
    // The fields of the class and the variables of the method shadow all imports.
    for members in [
        "boolean x; boolean f() { return x; }",
        "static boolean x; boolean f() { return x; }",
        "boolean f(boolean x) { return x; }",
        "boolean f() { boolean x = true; return x; }",
    ] {
        accept(&format!("import static p.F1.x; class C {{ {members} }}"));
    }
    refuse(&[
        (
            SemanticError,
            "reference to `x` is ambiguous",
            &[
                "import static p.F1.x; import static q.F2.x; class C { int f() { return ¦x; } }",
                "import static p.F1.*; import static q.F2.*; class C { void f() { ¦x = 1; } }",
                "import static p.F1.*; import static q.F2.*; class C { int f() { return ¦x.y; } }",
            ],
        ),
        (
            SemanticError,
            "non-static field `x` cannot be referenced from a static context",
            &["import static p.F1.x; class C { int x; static int f() { return ¦x; } }"],
        ),
    ]);
    // One field of a superclass, named by the first class that offers it.
    for (first, second) in [
        ("Calendar", "GregorianCalendar"),
        ("GregorianCalendar", "Calendar"),
    ] {
        assert_eq!(
            references(&format!(
                "import static java.util.{first}.*; import static java.util.{second}.*; \
                 class C {{ int f() {{ return zone; }} }}"
            )),
            [format!("getstatic java/util/{first}.zone:I")]
        );
    }
    // An instance field hides that of the superclass, so only one import offers it.
    assert_eq!(
        references(
            "import static java.util.GregorianCalendar.*; import static java.util.Calendar.*; \
             class C { int f() { return count; } }"
        ),
        ["getstatic java/util/Calendar.count:I"]
    );
}

#[test]
fn an_imported_field_obscures_classes_and_packages_in_expressions() {
    let accepted = compile(&[
        (
            "C.java",
            "import static p.D.E; class C { E e; int f() { return E.z; } }",
        ),
        (
            "D.java",
            "package p; public class D { public static p.F E; }",
        ),
        ("F.java", "package p; public class F { public int z; }"),
        ("E.java", "class E { static boolean z; }"),
    ]);
    assert!(accepted.is_ok());
    for import in ["import static p.F2.p;", "import static p.F2.*;"] {
        assert_refused(
            SemanticError,
            "cannot access member `F1`",
            &[
                &format!("{import} class C {{ int f() {{ return p.¦F1.x; }} }}"),
                P,
                "package p; public class F2 { public static int p; }",
            ],
        );
    }
}

#[test]
fn imported_constants_are_constant_expressions() {
    let class = accept(
        "import static p.F1.*; import static java.util.logging.Level.LIMIT; class C { \
         static final int A = K + 1; static final String B = T + K; static final byte D = LIMIT; \
         static final int E = x; int f(int i) { switch (i) { case K: return 1; } byte b = K; return b; } }",
    );
    let constant = |index: usize| class.fields[index].constant_value.is_some();
    assert_eq!([0, 1, 2, 3].map(constant), [true, true, true, false]);
    // Chains and cycles over several classes.
    let chain = |value: &str| {
        let units = compile(&[
            (
                "C.java",
                "package p; import static p.D.*; class C { static final int Q = R + 1; }",
            ),
            (
                "D.java",
                &format!(
                    "package p; import static p.C.*; class D {{ static final int R = {value}; }}"
                ),
            ),
        ]);
        let class = decode_full_class(&units.unwrap()[0].classes[0].bytes);
        class.fields[0].constant_value.is_some()
    };
    assert!(chain("4"));
    assert!(!chain("Q + 1"));
    // The order of declarations counts only within one class.
    accept("import static p.F1.K; class C { static final int X = K; static final int Y = 1; }");
    refuse(&[(
        SemanticError,
        "illegal forward reference to static field `b`",
        &["package p; import static p.C.b; class C { static int a = ¦b; static int b = 1; }"],
    )]);
    // The imported variable obscures the class, so the initializer is not constant.
    let units = compile(&[
        (
            "C.java",
            "package p; import static p.D.Lim; class C { static final int X = Lim.K; }",
        ),
        ("D.java", "package p; class D { static Other Lim; }"),
        (
            "Lim.java",
            "package p; class Lim { static final int K = 1; }",
        ),
        (
            "Other.java",
            "package p; class Other { static final int K = 2; }",
        ),
    ]);
    let class = decode_full_class(&units.unwrap()[0].classes[0].bytes);
    assert!(class.fields[0].constant_value.is_none());
}

#[test]
fn methods_of_several_imports_take_part_in_overload_selection() {
    let selects = |imports: &str, call: &str, expected: &str| {
        let source = format!("{imports} class C {{ void f() {{ {call}; }} }}");
        assert_eq!(references(&source), [expected], "{source}");
    };
    let both = "import static p.F1.calc; import static q.F2.calc;";
    selects(both, "calc()", "static p/F1.calc:()I");
    selects(both, "calc(1.0)", "static q/F2.calc:(D)I");
    let demand = "import static q.F2.*; import static p.F1.*;";
    selects(demand, "m(1)", "static q/F2.m:(I)I");
    selects(demand, "m(1L)", "static p/F1.m:(J)I");
    selects(demand, "only()", "static q/F2.only:()I");
    // An import by name shadows the equal signature only.
    let mixed = "import static q.F2.*; import static p.F1.calc; import static p.F1.m;";
    selects(mixed, "calc(1)", "static p/F1.calc:(I)I");
    selects(mixed, "calc(1.0)", "static q/F2.calc:(D)I");
    selects(mixed, "m(1)", "static q/F2.m:(I)I");
    selects(
        "package p; import static p.F1.*;",
        "calc(\"\")",
        "static p/F1.calc:(Ljava/lang/String;)I",
    );
    selects(
        "import static java.lang.String.*;",
        "valueOf(1)",
        "static java/lang/String.valueOf:(I)Ljava/lang/String;",
    );
    // A method that two classes offer counts once.
    let calendars =
        "import static java.util.GregorianCalendar.*; import static java.util.Calendar.*;";
    selects(
        calendars,
        "at(1)",
        "static java/util/GregorianCalendar.at:(I)I",
    );
    selects(
        "import static java.util.Rules.*; import static java.lang.Math.*;",
        "max(1, 2)",
        "static java/lang/Math.max:(II)I",
    );
    refuse(&[
        (
            SemanticError,
            "reference to method `calc` is ambiguous",
            &[
                "import static p.F1.calc; import static q.F2.calc; class C { void f() { ¦calc(1); } }",
            ],
        ),
        // The method of the subclass hides the other one only in that class.
        (
            SemanticError,
            "reference to method `of` is ambiguous",
            &[
                "import static java.util.GregorianCalendar.of; import static java.util.Calendar.of; \
               class C { void f() { ¦of(1); } }",
            ],
        ),
        (
            SemanticError,
            "no suitable overload found for method `calc`",
            &["import static p.F1.calc; class C { void f() { ¦calc(\"\"); } }"],
        ),
        (
            SemanticError,
            "cannot find method `intValue` with 0 argument(s)",
            &["import static java.util.logging.Level.*; class C { void f() { ¦intValue(); } }"],
        ),
        (
            UnsupportedSemantic,
            "a generic or inaccessible type in a call of method `calc` is unsupported",
            &[
                "import static java.util.GregorianCalendar.calc; import static q.F2.*; \
                 class C { void f() { ¦calc(1); } }",
                "import static q.F2.calc; import static java.util.GregorianCalendar.*; \
                 class C { void f() { ¦calc(1); } }",
            ],
        ),
        (
            SemanticError,
            "cannot find method `h` with 0 argument(s)",
            &["import static p.F1.*; class C { void f() { ¦h(); } }"],
        ),
        (
            UnsupportedSemantic,
            "selecting `rule` from an interface is unsupported",
            &["import static java.util.Rules.rule; class C { void f() { ¦rule(); } }"],
        ),
    ]);
}

#[test]
fn a_method_of_the_class_shadows_all_imported_ones() {
    refuse(&[
        (
            SemanticError,
            "cannot find method `calc` with 0 argument(s)",
            &[
                "import static p.F1.calc; class C { int calc(char c) { return 0; } void f() { ¦calc(); } }",
            ],
        ),
        (
            SemanticError,
            "non-static method `calc` cannot be referenced from a static context",
            &[
                "import static p.F1.calc; class C { int calc(int i) { return 0; } static void f() { ¦calc(1); } }",
            ],
        ),
        // Every class has the methods of `Object`.
        (
            SemanticError,
            "cannot find method `toString` with 1 argument(s)",
            &["import static p.F1.toString; class C { void f() { ¦toString(1); } }"],
        ),
    ]);
}

#[test]
fn member_classes_of_imports_on_demand_are_unsupported_where_they_are_used() {
    refuse(&[
        (
            UnsupportedSemantic,
            "member class `Level` is unsupported",
            &[
                "import static java.util.Calendar.*; class C { ¦Level x; }",
                "import static java.util.Calendar.*; import static java.util.GregorianCalendar.*; \
                 class C { ¦Level x; }",
                "import static java.util.Calendar.*; class C { Object f() { return ¦Level.X; } }",
                "import static java.util.Calendar.*; class C { void f() { ¦Level.x(); } }",
            ],
        ),
        (
            SemanticError,
            "reference to `Level` is ambiguous",
            &[
                "import static java.util.Calendar.*; import java.util.logging.*; class C { ¦Level x; }",
            ],
        ),
        (
            SemanticError,
            "cannot find symbol `Node`",
            &["import static java.util.Calendar.*; class C { ¦Node x; }"],
        ),
    ]);
    // Any other declaration of the name shadows them.
    accept(
        "import static java.util.Calendar.*; import java.util.logging.Level; class C { Level x; }",
    );
    accept("import static java.util.Calendar.*; class C { Level x; } class Level {}");
    // They obscure a package.
    assert_refused(
        UnsupportedSemantic,
        "member class `Level` is unsupported",
        &[
            "import static java.util.Calendar.*; class C { int f() { return ¦Level.F1.x; } }",
            "package Level; public class F1 { public static int x; }",
        ],
    );
}

#[test]
fn imports_are_checked_in_their_order_before_the_headers() {
    refuse(&[
        (
            SemanticError,
            "`p.F1` has no accessible static member `none`",
            &["import static p.F1.¦none; import none.*; class C { int a; int a; }"],
        ),
        (
            SemanticError,
            "package `none` does not exist",
            &["import ¦none.*; import static p.F1.none;"],
        ),
    ]);
}
