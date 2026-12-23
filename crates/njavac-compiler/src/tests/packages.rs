use super::library_rules::references_of;
use super::units::{assert_refused, compile};
use super::{DecodedFullClass, decode_full_class};
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{
    self, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::test_library::failing;
use crate::{SourceUnit, compile_units};

/// The files `F1.java` and `F2.java` of the programs below, whose own file is `F0.java`.
const P: &str = "package p; public class F1 { \
    public static final int K = 7; public static int s; public int i; static int near; \
    protected int kept; private int own; public F1() {} F1(int x) {} protected F1(long x) {} \
    public F1(int x, double y) {} F1(int x, int y) {} \
    public int get() { return 1; } int close() { return 2; } protected int guard() { return 3; } \
    public static F1 make() { return null; } \
    public Hidden hidden; public Hidden[] many() { return null; } } \
    class Hidden { public int x; public int f() { return 1; } }";
const Q: &str = "package p.q; public class F2 { public static p.F1 next; public static final String T = \"t\"; }";

fn refuse(rows: &[(DiagnosticCode, &str, &[&str])]) {
    for (code, message, sources) in rows {
        for source in *sources {
            assert_refused(*code, message, &[source, P, Q]);
        }
    }
}

/// Compile `source` with the other files and return its first class.
fn accept(source: &str) -> DecodedFullClass {
    let units = compile(&[("F0.java", source), ("F1.java", P), ("F2.java", Q)]);
    let units = units.unwrap_or_else(|error| panic!("{source}: {error:?}"));
    decode_full_class(&units[0].classes[0].bytes)
}

fn descriptors(class: &DecodedFullClass) -> Vec<&str> {
    class.fields.iter().map(|it| &*it.descriptor).collect()
}

#[test]
fn a_unit_is_a_package_then_imports_then_classes() {
    refuse(&[
        (
            ParseError,
            "expected Class, found Ident(\"import\")",
            &[
                "package p;; ¦import p.F1;",
                "import p.F1;; ¦import p.F1;",
                "; ¦import p.F1; class A {}",
                "class A {} ¦import p.F1;",
            ],
        ),
        (
            ParseError,
            "expected Class, found Ident(\"package\")",
            &[
                "; ¦package a;",
                "import p.F1; ¦package a;",
                "package a; ¦package a;",
            ],
        ),
        (
            ParseError,
            "expected Dot, found Semicolon",
            &["import F1¦;", "import module¦;"],
        ),
        (
            ParseError,
            "`var` cannot be used as a type name",
            &["import p.¦var;", "class A { p.¦var x; }"],
        ),
        (
            ParseError,
            "expected Semicolon, found Dot",
            &["import p.*¦.q;"],
        ),
        (
            UnsupportedSyntax,
            "`import static` is unsupported",
            &["import ¦static p.F1.s;", "import ¦static p.F1.*;"],
        ),
        (
            UnsupportedSyntax,
            "`import module` is unsupported",
            &["import ¦module java.base;"],
        ),
        (
            UnsupportedSyntax,
            "parameterized type is unsupported",
            &["class A { ¦java.util.ArrayList<String> x; }"],
        ),
    ]);
    for source in [
        "",
        ";",
        "package a;",
        "package a;;",
        "import p.F1;",
        "import p.*;;",
        "package a; import p.F1; import p.q.*;",
    ] {
        let units = compile(&[("F0.java", source), ("F1.java", P), ("F2.java", Q)]).unwrap();
        assert!(units[0].classes.is_empty(), "{source}");
    }
    // Contextual keywords can be packages, and `module` one without a module import.
    let units = compile(&[
        (
            "A.java",
            "import module.record.B; class A { B b; module.record.B[] c; }",
        ),
        ("B.java", "package module.record; public class B {}"),
    ]);
    let class = decode_full_class(&units.unwrap()[0].classes[0].bytes);
    assert_eq!(
        descriptors(&class),
        ["Lmodule/record/B;", "[Lmodule/record/B;"]
    );
}

#[test]
fn classes_are_named_with_their_package() {
    let units = compile(&[
        (
            "x/One.java",
            "package a.b; public class One { One f(Two t) { return t.one(new One[1]); } }",
        ),
        (
            "Two.java",
            "package a.b; class Two { One one(One[] x) { return x[0]; } }",
        ),
        ("y/One.java", "package c; class One {}"),
        ("One.java", "class One {} class a {}"),
    ])
    .unwrap();
    let names = units.iter().flat_map(|unit| &unit.classes);
    let names: Vec<_> = names.map(|class| class.binary_name.as_str()).collect();
    assert_eq!(names, ["a.b.One", "a.b.Two", "c.One", "One", "a"]);
    let class = decode_full_class(&units[0].classes[0].bytes);
    assert_eq!(class.this_class, "a/b/One");
    assert_eq!(class.source_file.as_deref(), Some("One.java"));
    assert_eq!(
        references_of(&class),
        ["virtual a/b/Two.one:([La/b/One;)La/b/One;"]
    );
}

#[test]
fn packages_and_classes_do_not_clash() {
    assert_refused(
        SemanticError,
        "duplicate class `a.X`",
        &[
            "package a; class X {}",
            "class X {}",
            "package a; class ¦X {}",
        ],
    );
    for (first, second) in [
        ("package a; class b {}", "package ¦a.b;"),
        ("package a; class b {}", "package ¦a.b.c;"),
    ] {
        assert_refused(
            SemanticError,
            "a package has the name of class `a.b`",
            &[first, second],
        );
    }
    for first in ["package a.b;", "package a.b.c;"] {
        assert_refused(
            SemanticError,
            "class `a.b` has the name of a package",
            &[first, "package a; class ¦b {}"],
        );
    }
    refuse(&[(
        SemanticError,
        "package `java.util` is already a package of the JDK",
        &["package ¦java.util;"],
    )]);
    // Neither is visible outside its module.
    for package in ["logging.internal", "request", "java", "java.util.none"] {
        accept(&format!("package {package}; class X {{}}"));
    }
    // The class of the source hides the one of the JDK.
    let units = compile(&[
        (
            "A.java",
            "class A { request.Vector v = request.Vector.make(); }",
        ),
        (
            "Vector.java",
            "package request; public class Vector { public static Vector make() { return null; } }",
        ),
    ]);
    assert!(units.is_ok(), "{units:?}");
}

#[test]
fn an_import_names_an_accessible_class_or_a_package() {
    refuse(&[
        (
            SemanticError,
            "package `z` does not exist",
            &["import ¦z.A;", "import ¦z.*;"],
        ),
        (
            SemanticError,
            "package `java` does not exist",
            &["import ¦java.*;", "import ¦java.util;"],
        ),
        (
            SemanticError,
            "package `logging.internal` does not exist",
            &[
                "import ¦logging.internal.*;",
                "import ¦logging.internal.Secret;",
            ],
        ),
        (
            SemanticError,
            "package `request` does not exist",
            &["import ¦request.Vector;"],
        ),
        (
            SemanticError,
            "package `F1` does not exist",
            &["import ¦F1.*;", "import ¦F1.*; class F1 {}"],
        ),
        (
            SemanticError,
            "cannot find symbol `p.None`",
            &["import p.¦None;"],
        ),
        (
            SemanticError,
            "cannot find symbol `java.util.Map$Entry`",
            &["import java.util.¦Map$Entry;"],
        ),
        (
            SemanticError,
            "class `p.Hidden` is not public in its package",
            &["import p.¦Hidden;", "import p.¦Hidden.*;"],
        ),
        (
            SemanticError,
            "class `java.util.Hidden` is not public in its package",
            &["import java.util.¦Hidden;"],
        ),
        (
            UnsupportedSemantic,
            "`java.lang.StableValue` is a preview class, which is unsupported",
            &["import java.lang.¦StableValue;"],
        ),
        (
            UnsupportedSemantic,
            "member class `Entry` is unsupported",
            &[
                "import java.util.Map.¦Entry;",
                "import java.util.Map.¦Entry.*;",
            ],
        ),
        // Only the class that declares a member class can import it.
        (
            SemanticError,
            "cannot find symbol `Entry`",
            &["import java.util.TreeMap.¦Entry;"],
        ),
        (
            SemanticError,
            "cannot find symbol `X`",
            &["import p.F1.¦X;", "import p.F1.¦X.*;"],
        ),
        (
            UnsupportedSemantic,
            "the import of the member classes of `java.util.Map` is unsupported",
            &["import ¦java.util.Map.*;"],
        ),
        (
            SemanticError,
            "this file declares another class `F1`",
            &["import p.¦F1; class F1 {}"],
        ),
    ]);
    for source in [
        "package p; import p.F1; class F0 {}",
        "import p.F1; import p.F1; class F0 {}",
        "import p.F1.*; import java.util.*; import java.lang.*; class F0 {}",
        "import java.util.Date; class F0 {} ",
    ] {
        accept(source);
    }
    // The class of the unit itself, and an import that repeats a name.
    let other = ("a/F1.java", "package a; import a.F1; public class F1 {}");
    assert!(compile(&[other]).is_ok());
    let user = ("U.java", "import p.F1; import a.F1; class U {}");
    let error = compile(&[user, other, ("F1.java", P)]).unwrap_err();
    assert_eq!(
        (
            error.unit,
            &*error.diagnostic.message,
            error.diagnostic.span.start
        ),
        (0, "this file imports another class `F1`", 22)
    );
}

#[test]
fn a_package_without_classes_can_be_imported() {
    assert!(
        compile(&[
            ("A.java", "import a.*; class A {}"),
            ("B.java", "package a;")
        ])
        .is_ok()
    );
    assert_refused(
        SemanticError,
        "package `a` does not exist",
        &["import ¦a.*;", "package a.b; class X {}"],
    );
}

/// The descriptor of a field of type `X` with the header `header`, where the packages
/// `a`, `b`, and the unnamed one have such a class.
fn type_of_x(header: &str) -> Result<String, String> {
    let user = format!("{header} class User {{ X x; }}");
    let units = compile(&[
        ("User.java", &user),
        ("X.java", "public class X {}"),
        ("a/X.java", "package a; public class X {}"),
        ("b/X.java", "package b; public class X {}"),
        ("c/X.java", "package c; class X {}"),
        ("d/X.java", "package d; class Other {}"),
    ])
    .map_err(|error| error.diagnostic.message)?;
    let class = decode_full_class(&units[0].classes[0].bytes);
    Ok(class.fields[0].descriptor.clone())
}

#[test]
fn a_simple_name_is_looked_up_in_the_order_of_its_scopes() {
    let ambiguous = Err("reference to `X` is ambiguous");
    let missing = Err("cannot find symbol `X`");
    for (header, expected) in [
        ("", Ok("LX;")),
        ("import a.*;", Ok("LX;")),
        ("import a.X;", Ok("La/X;")),
        ("import a.X; import b.*;", Ok("La/X;")),
        ("package a;", Ok("La/X;")),
        ("package a; import b.*;", Ok("La/X;")),
        ("package a; import b.X;", Ok("Lb/X;")),
        ("package d; import b.*;", Ok("Lb/X;")),
        (
            "package d; import c.*; import b.*; import b.*;",
            Ok("Lb/X;"),
        ),
        ("package d; import a.*; import b.*;", ambiguous),
        ("package d; import c.*;", missing),
        // The classes of the unnamed package are in no other scope.
        ("package d;", missing),
    ] {
        let found = type_of_x(header);
        let found = found.as_deref().map_err(String::as_str);
        assert_eq!(found, expected, "{header}");
    }
}

#[test]
fn classes_of_java_lang_are_imported_like_any_others() {
    let lib = [
        ("Integer", "public"),
        ("String", "public"),
        ("Object", "public"),
        ("Long", ""),
        ("StableValue", "public"),
    ];
    let sources: Vec<_> = lib
        .iter()
        .map(|(name, access)| {
            (
                format!("{name}.java"),
                format!("package l; {access} class {name} {{}}"),
            )
        })
        .collect();
    let field = |header: &str, name: &str| {
        let user = format!("{header} class User {{ {name} x; }}");
        let mut files = vec![("User.java", user.as_str())];
        files.extend(sources.iter().map(|(name, text)| (&**name, &**text)));
        compile(&files)
            .map(|units| {
                let class = decode_full_class(&units[0].classes[0].bytes);
                class.fields[0].descriptor.clone()
            })
            .map_err(|error| error.diagnostic.message)
    };
    for name in ["Integer", "String", "Object", "StableValue"] {
        let ambiguous = format!("reference to `{name}` is ambiguous");
        assert_eq!(field("import l.*;", name), Err(ambiguous));
        let own = Ok(format!("Ll/{name};"));
        assert_eq!(field(&format!("import l.{name};"), name), own);
        assert_eq!(field("package l; import java.lang.*;", name), own);
    }
    // A class that is not accessible does not count.
    assert_eq!(field("import l.*;", "Long"), Ok("Ljava/lang/Long;".into()));
    // Every spelling gives the same types.
    let class = accept(
        "import java.lang.Object; class A { java.lang.String a; java.lang.Object[] b; Object c; \
         public java.lang.String toString() { return a + 1; } \
         public boolean equals(java.lang.Object o) { return a == \"\"; } }",
    );
    assert_eq!(
        descriptors(&class),
        [
            "Ljava/lang/String;",
            "[Ljava/lang/Object;",
            "Ljava/lang/Object;"
        ]
    );
}

#[test]
fn headers_compare_types_and_not_spellings() {
    refuse(&[
        (
            SemanticError,
            "duplicate method signature `f`",
            &[
                "class A { void f(String s) {} void ¦f(java.lang.String t) {} }",
                "import p.*; class A { void f(p.F1[] s) {} void ¦f(F1[] t) {} }",
            ],
        ),
        (
            SemanticError,
            "duplicate constructor signature",
            &["class A { A(Object s) {} ¦A(java.lang.Object t) {} }"],
        ),
        (
            SemanticError,
            "static method `equals` cannot hide instance method in java.lang.Object",
            &["class A { static boolean ¦equals(java.lang.Object o) { return true; } }"],
        ),
    ]);
    let source = "import l.String; class A { public String ¦toString() { return null; } }";
    let start = source.find('¦').unwrap();
    let source = source.replace('¦', "");
    let error = compile(&[
        ("A.java", &source),
        ("String.java", "package l; public class String {}"),
    ])
    .unwrap_err()
    .diagnostic;
    assert_eq!(
        (&*error.message, error.span.start),
        (
            "return type is not compatible with `java.lang.Object.toString()`",
            start
        )
    );
}

#[test]
fn a_qualified_name_is_a_type_in_every_position() {
    let class = accept(
        "class A { p.F1 a; java.util.logging.Level[] b; p.F1 f(p.F1 x, p.F1[] y) { \
         p.F1 l = new p.F1(); final p.F1[] m = new p.F1[1], n[] = {}; p.F1 o[] = {l}; \
         for (p.F1 q = x; q != null; q = null) {} java.util.Date d = new java.util.Date(1L); \
         return d.getTime() > 0 ? o[0] : m[0]; } }",
    );
    assert_eq!(
        descriptors(&class),
        ["Lp/F1;", "[Ljava/util/logging/Level;"]
    );
    assert_eq!(
        references_of(&class),
        [
            "special p/F1.<init>:()V",
            "special java/util/Date.<init>:(J)V",
            "virtual java/util/Date.getTime:()J"
        ]
    );
    refuse(&[
        (
            SemanticError,
            "cannot find symbol `p.None`",
            &[
                "class A { ¦p.None x; }",
                "class A { void f() { new ¦p.None(); } }",
            ],
        ),
        (
            SemanticError,
            "cannot find symbol `record.Inner`",
            &["class A { ¦record.Inner x; }"],
        ),
        (
            SemanticError,
            "class `p.Hidden` is not public in its package",
            &[
                "class A { p.¦Hidden x; }",
                "class A { void f() { new p.¦Hidden(); } }",
                "class A { int f() { return p.¦Hidden.x; } }",
            ],
        ),
        // The first identifier is a class if one is in scope.
        (
            SemanticError,
            "cannot find symbol `F1`",
            &["class A { p.¦F1 x; } class p {}"],
        ),
        (
            UnsupportedSemantic,
            "member class `Entry` is unsupported",
            &[
                "class A { java.util.Map.¦Entry x; }",
                "import java.util.*; class A { Map.¦Entry x; }",
                "import java.util.*; class A { TreeMap.¦Entry x; }",
            ],
        ),
        (
            SemanticError,
            "cannot find symbol `java.util.Map$Entry`",
            &["class A { ¦java.util.Map$Entry x; }"],
        ),
    ]);
    // Variables do not count in a type, and a class of the unnamed package counts only there.
    accept("class A { int p; p.F1 x; void f(int p) { p.F1 y = null; } }");
    accept("package z; class A { p.F1 x; }");
}

#[test]
fn the_start_of_a_dotted_expression_is_classified() {
    let class = accept(
        "class A { p.F1 q; int f(p.F1 v) { p.F1.s = p.F1.K; p.F1.make().i++; \
         p.q.F2.next.i = 1; p.F1.s += v.i; A.g(); java.lang.Math.max(1, 2); \
         return p.q.F2.next.get() + q.i + java.util.logging.Level.INFO.intValue(); } \
         static void g() {} }",
    );
    assert_eq!(
        references_of(&class),
        [
            "putstatic p/F1.s:I",
            "static p/F1.make:()Lp/F1;",
            "getfield p/F1.i:I",
            "putfield p/F1.i:I",
            "getstatic p/q/F2.next:Lp/F1;",
            "putfield p/F1.i:I",
            "getstatic p/F1.s:I",
            "getfield p/F1.i:I",
            "putstatic p/F1.s:I",
            "static A.g:()V",
            "static java/lang/Math.max:(II)I",
            "getstatic p/q/F2.next:Lp/F1;",
            "virtual p/F1.get:()I",
            "getfield A.q:Lp/F1;",
            "getfield p/F1.i:I",
            "getstatic java/util/logging/Level.INFO:Ljava/util/logging/Level;",
            "virtual java/util/logging/Level.intValue:()I"
        ]
    );
    refuse(&[
        // A variable obscures the package.
        (
            SemanticError,
            "cannot access member `F1`",
            &[
                "class A { int f(int p) { return p.¦F1.K; } }",
                "class A { int p; int f() { return p.¦F1.K; } }",
            ],
        ),
        (
            SemanticError,
            "cannot find symbol `F1`",
            &["class A { int f() { return p.¦F1.K; } } class p {}"],
        ),
        (
            SemanticError,
            "cannot find symbol `p`",
            &[
                "class A { int f() { return ¦p.x; } }",
                "class A { void f() { ¦p.x(); } }",
            ],
        ),
        (
            SemanticError,
            "cannot find symbol `p.q`",
            &[
                "class A { int f() { return ¦p.q.x; } }",
                "class A { void f() { ¦p.q.x(); } }",
                "class A { void f() { ¦p.q.x = 1; } }",
            ],
        ),
        (
            UnsupportedSemantic,
            "`java.lang.StableValue` is a preview class, which is unsupported",
            &["class A { void f() { java.lang.¦StableValue.of(); } }"],
        ),
    ]);
}

#[test]
fn constants_can_have_qualified_names() {
    let class = accept(
        "class A { static final int A = p.F1.K + 1; static final String B = p.q.F2.T + \"u\"; \
         static final int C = java.util.logging.Level.LIMIT; static final byte D = p.F1.K; \
         static final int E = p.F1.s; \
         int f(int x) { switch (x) { case p.F1.K: return 1; default: return 0; } } }",
    );
    let constant = |index: usize| class.fields[index].constant_value.is_some();
    assert_eq!(
        [0, 1, 2, 3, 4].map(constant),
        [true, true, true, true, false]
    );
    // The field obscures the package.
    let class = accept(
        "class A { static B p; static final int N = p.F1.K; } class B { C F1; } \
         class C { static final int K = 1; }",
    );
    assert!(class.fields[1].constant_value.is_none());
    refuse(&[(
        SemanticError,
        "cannot find symbol `F1`",
        &["class A { static final java.util.Date p = null; static final int N = p.¦F1.K; }"],
    )]);
}

#[test]
fn members_are_accessible_by_package() {
    refuse(&[
        (
            SemanticError,
            "field `near` has package access in `p.F1`",
            &["class A { int f() { return p.F1.¦near; } }"],
        ),
        (
            SemanticError,
            "field `kept` has protected access in `p.F1`",
            &[
                "class A { int f(p.F1 x) { return x.¦kept; } }",
                "package p.q; class A { void f(p.F1 x) { x.¦kept = 1; } }",
            ],
        ),
        (
            SemanticError,
            "field `own` has private access in `p.F1`",
            &["package p; class A { int f(F1 x) { return x.¦own; } }"],
        ),
        (
            SemanticError,
            "method `close` has package access in `p.F1`",
            &["class A { int f(p.F1 x) { return x.¦close(); } }"],
        ),
        (
            SemanticError,
            "method `guard` has protected access in `p.F1`",
            &["class A { int f(p.F1 x) { return x.¦guard(); } }"],
        ),
    ]);
    accept(
        "package p; class A { A() { new F1(1); new F1(1L); } \
         int f(F1 x) { F1.near = x.kept; return x.close() + x.guard() + x.hidden.x; } }",
    );
    // An inaccessible constructor is not selected.
    let class = accept("class A { p.F1 f() { return new p.F1(1, 1); } }");
    assert_eq!(references_of(&class), ["special p/F1.<init>:(ID)V"]);
    refuse(&[(
        SemanticError,
        "constructor `F1` has package access in `p.F1`",
        &["class A { void f() { new p.¦F1(1); } }"],
    )]);
}

#[test]
fn members_of_a_value_need_its_class_to_be_accessible() {
    let message =
        "cannot select `NAME` from a value of type `TYPE`, which is not public in its package";
    for (name, ty, body) in [
        ("x", "p.Hidden", "return v.hidden.¦x;"),
        ("x", "p.Hidden", "v.hidden.¦x = 1; return 0;"),
        ("f", "p.Hidden", "return v.hidden.¦f();"),
        ("hashCode", "p.Hidden", "return v.hidden.¦hashCode();"),
        ("length", "p.Hidden[]", "return v.many().¦length;"),
        ("clone", "p.Hidden[]", "v.many().¦clone(); return 0;"),
        ("x", "p.Hidden", "return v.many()[0].¦x;"),
    ] {
        refuse(&[(
            SemanticError,
            &message.replace("NAME", name).replace("TYPE", ty),
            &[&format!("class A {{ int f(p.F1 v) {{ {body} }} }}")],
        )]);
    }
    accept(
        "class A { Object f(p.F1 v, boolean b) { v.hidden = v.many()[0]; Object o = v.hidden; \
         String s = \"\" + v.hidden; g(b ? v.hidden : null); \
         return v.hidden == v.many()[0] ? o : s; } void g(Object o) {} }",
    );
}

#[test]
fn array_and_conditional_types_convert_to_their_interfaces() {
    accept(
        "import java.io.Serializable; class A { Serializable a = new int[1]; Cloneable b = new long[1]; \
         Serializable f(boolean c, int[] x, long[] y, java.util.Date d) { \
         Cloneable k = c ? x : y; Serializable[] r = c ? new int[1][1] : new long[1][1]; \
         a = d; b = d; return c ? x : y; } }",
    );
    refuse(&[(
        SemanticError,
        "cannot assign `Serializable` to `Cloneable`",
        &["class A { void f(boolean c, int[] x) { Cloneable ¦k = c ? \"a\" : x; } }"],
    )]);
}

#[test]
fn imports_do_not_affect_other_units() {
    assert_refused(
        SemanticError,
        "cannot find symbol `ArrayList`",
        &[
            "import java.util.ArrayList; class A { ArrayList a; }",
            "class B { ¦ArrayList b; }",
        ],
    );
}

#[test]
fn errors_follow_the_steps_and_then_the_units() {
    // Classes before packages and imports, and these before headers.
    assert_refused(
        SemanticError,
        "duplicate class `a.X`",
        &[
            "import z.*;",
            "package a; class X {}",
            "package a; class ¦X {}",
        ],
    );
    assert_refused(
        SemanticError,
        "package `z` does not exist",
        &["class A { int x; int x; }", "import ¦z.*;", "import y.*;"],
    );
    assert_refused(
        SemanticError,
        "package `java.util` is already a package of the JDK",
        &["package ¦java.util; import z.*;"],
    );
}

#[test]
fn only_packages_and_imports_need_the_library() {
    let run = |files: &[&str]| {
        let units: Vec<_> = files
            .iter()
            .map(|&source| SourceUnit {
                source,
                source_file: "A.java",
            })
            .collect();
        compile_units(&units, failing())
    };
    assert!(
        run(&[
            "class A { B b = new B(); Object o = \"\" + b; int m = Math.max; }",
            "class B {} class Math { static int max; } class a { static int b; }",
            "class C { int f() { return a.b; } }",
        ])
        .is_ok()
    );
    for source in [
        "package p;",
        "import java.util.*;",
        "class A { java.lang.String s; }",
    ] {
        let result = run(&[source]);
        assert!(matches!(result, Err(CompileError::Library(_))), "{source}");
    }
    let result = run(&["package p; class A {}", "package p; class A {}"]);
    assert!(matches!(result, Err(CompileError::Source(_))));
}
