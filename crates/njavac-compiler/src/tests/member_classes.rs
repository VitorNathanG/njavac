use super::class_path::{compile, library_failure, references};
use super::{DecodedFullClass, decode_full_class};
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::Root;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PRIVATE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, Value,
    library_of_file,
};

const OPEN: u16 = PUBLIC | STATIC;

/// Add to `outer` the member class `name`, which has the static field `k`, a field `f`, and a
/// constructor.
fn nest(classes: &mut Vec<ClassSpec>, flags: u16, outer: &str, name: &str) {
    let binary = format!("{outer}${name}");
    let class_flags = if flags & (PUBLIC | PROTECTED) == 0 {
        0
    } else {
        PUBLIC
    };
    let member = ClassSpec::new(class_flags, &binary)
        .inner(flags, &binary, Some(outer), Some(name))
        .method(PUBLIC, "<init>", "()V")
        .field(OPEN | FINAL, "k", "I")
        .constant(Value::Int(3))
        .field(PUBLIC, "f", "I")
        .method(OPEN, "m", "()V");
    let position = classes.iter().position(|it| it.name == outer).unwrap();
    let owner = classes.remove(position);
    let owner = owner.inner(flags, &binary, Some(outer), Some(name));
    classes.insert(position, owner);
    classes.push(member);
}

fn classes() -> Vec<ClassSpec> {
    let interface = |name: &str| ClassSpec::new(PUBLIC | ABSTRACT | INTERFACE, name);
    let mut classes = vec![
        ClassSpec::new(PUBLIC, "p/A")
            .field(OPEN, "Both", "I")
            .method(OPEN, "Both", "()I")
            // They do not count where a class can be named.
            .field(PRIVATE, "S", "I")
            .method(OPEN, "S", "()V"),
        ClassSpec::new(PUBLIC, "p/B").extends("p/A"),
        interface("p/I"),
        interface("p/J"),
        ClassSpec::new(PUBLIC, "p/IJ").implements(&["p/I", "p/J"]),
        interface("p/K").implements(&["p/I"]),
        ClassSpec::new(PUBLIC, "p/AgainI").implements(&["p/K", "p/I"]),
        ClassSpec::new(0, "p/Closed"),
        ClassSpec::new(PUBLIC, "p/Door").extends("p/Closed"),
        ClassSpec::new(PUBLIC, "p/Internal").extends("logging/internal/Other"),
        ClassSpec::new(PUBLIC, "p/Torn").extends("p/Gone"),
        ClassSpec::new(PUBLIC, "q/S").field(OPEN, "k", "I"),
        ClassSpec::new(PUBLIC, "q/Z").method(OPEN, "own", "()Lp/A$Own;"),
    ];
    for (flags, outer, name) in [
        (OPEN, "p/A", "S"),
        (OPEN, "p/A$S", "Deep"),
        (OPEN, "p/A", "Both"),
        (OPEN, "p/A", "Hid"),
        (OPEN | SYNTHETIC, "p/A", "Made"),
        (PUBLIC, "p/A", "Inner"),
        (PROTECTED | STATIC, "p/A", "Kept"),
        (STATIC, "p/A", "Near"),
        (PRIVATE | STATIC, "p/A", "Own"),
        (PRIVATE | STATIC, "p/B", "Hid"),
        (OPEN, "p/I", "E"),
        (OPEN, "p/J", "E"),
        (OPEN, "p/Closed", "In"),
        (OPEN, "p/Torn", "Own"),
        (OPEN, "q/Z", "S"),
    ] {
        nest(&mut classes, flags, outer, name);
    }
    let soon = "p/A$Soon";
    let entry = |class: ClassSpec| class.inner(OPEN, soon, Some("p/A"), Some("Soon"));
    let outer = classes.remove(0);
    classes.insert(0, entry(outer));
    classes.push(entry(ClassSpec::new(PUBLIC, soon)).preview());
    classes
}

fn library_with(classes: &[ClassSpec]) -> (Root, Library) {
    let root = Root::with(classes);
    let library = root.library(&["d"]);
    (root, library)
}

fn accept(library: &Library, source: &str) -> DecodedFullClass {
    let units = compile(library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    decode_full_class(&units[0].classes[0].bytes)
}

/// The mark `¦` is before the position of the error.
fn refuse(library: &Library, rows: &[(DiagnosticCode, &str, &[&str])]) {
    for (code, message, sources) in rows {
        for marked in *sources {
            let position = marked.find('¦').unwrap();
            let source = marked.replace('¦', "");
            match compile(library, &[&source]) {
                Err(CompileError::Source(error)) => {
                    let found = error.diagnostic;
                    let actual = (found.code, &*found.message, found.span.start);
                    assert_eq!(actual, (*code, *message, position), "{marked}");
                }
                other => panic!("{marked}: {other:?}"),
            }
        }
    }
}

/// The classes in the `InnerClasses` attribute of the class `p.C`.
fn listed(library: &Library, source: &str) -> Vec<String> {
    let mut units = compile(library, &[source]).unwrap();
    let compiled = library_of_file("p/C", units.remove(0).classes.remove(0).bytes);
    let class = compiled.find("p/C").unwrap().unwrap();
    let entries = class.inner_classes.iter();
    entries.map(|it| it.class.clone()).collect()
}

/// The descriptor of the field `x` of the first class.
fn type_of_x(library: &Library, source: &str) -> String {
    let class = accept(library, source);
    let field = class.fields.iter().find(|it| it.name == "x").unwrap();
    field.descriptor.clone()
}

#[test]
fn a_type_name_selects_declared_and_inherited_member_classes() {
    let (_root, library) = library_with(&classes());
    for (source, expected) in [
        ("class C { p.A.S x; }", "Lp/A$S;"),
        ("class C { p.A.S.Deep[] x; }", "[Lp/A$S$Deep;"),
        ("class C { p.B.S.Deep x; }", "Lp/A$S$Deep;"),
        ("class C { p.A.Inner x; }", "Lp/A$Inner;"),
        ("class C { p.A.Both x; }", "Lp/A$Both;"),
        ("import p.*; class C { int B; B.S x; }", "Lp/A$S;"),
        // One class by two paths is no ambiguity.
        ("class C { p.AgainI.E x; }", "Lp/I$E;"),
        // The class that declares the member need not be accessible.
        ("class C { p.Door.In x; }", "Lp/Closed$In;"),
        ("package p; class C { A.Near x; }", "Lp/A$Near;"),
        ("package p; class C { A.Kept x; }", "Lp/A$Kept;"),
        // The supertypes are not needed.
        ("class C { p.Torn.Own x; }", "Lp/Torn$Own;"),
        ("class C { Thread.State x; }", "Ljava/lang/Thread$State;"),
        (
            "import java.util.*; class C { TreeMap.Entry x; }",
            "Ljava/util/Map$Entry;",
        ),
    ] {
        assert_eq!(type_of_x(&library, source), expected, "{source}");
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find symbol `Kept`",
                &["class C { p.A.¦Kept x; }"],
            ),
            (
                SemanticError,
                "cannot find symbol `Near`",
                &["class C { p.A.¦Near x; }", "class C { p.B.¦Near x; }"],
            ),
            (
                SemanticError,
                "cannot find symbol `Own`",
                &["package p; class C { A.¦Own x; }"],
            ),
            (
                UnsupportedSemantic,
                "`Soon` is a preview class, which is unsupported",
                &["class C { p.A.¦Soon x; }"],
            ),
            // No module exports the package of the inherited class.
            (
                SemanticError,
                "cannot find symbol `In`",
                &["class C { p.Internal.¦In x; }"],
            ),
            // The private class hides the inherited one.
            (
                SemanticError,
                "cannot find symbol `Hid`",
                &["class C { p.B.¦Hid x; }", "class C extends p.B { ¦Hid x; }"],
            ),
            (
                SemanticError,
                "cannot find symbol `Made`",
                &["class C { p.A.¦Made x; }"],
            ),
            (
                SemanticError,
                "cannot find symbol `None`",
                &["class C { p.A.S.¦None x; }"],
            ),
            // The class file of `S` has an entry for the class itself, too.
            (
                SemanticError,
                "cannot find symbol `S`",
                &["class C { p.A.S.¦S x; }"],
            ),
            (
                SemanticError,
                "reference to `E` is ambiguous",
                &["class C { p.IJ.¦E x; }"],
            ),
            (
                SemanticError,
                "class `p.Closed` is not public in its package",
                &["class C { p.¦Closed.In x; }"],
            ),
        ],
    );
}

#[test]
fn expressions_use_member_classes() {
    let (_root, library) = library_with(&classes());
    for (body, expected) in [
        ("p.A.S.m();", &["static p/A$S.m:()V"][..]),
        ("p.B.S.Deep.m();", &["static p/A$S$Deep.m:()V"]),
        (
            "p.A.S s = new p.A.S(); s.f = 1;",
            &["special p/A$S.<init>:()V", "putfield p/A$S.f:I"],
        ),
        (
            "p.Door.In s = new p.Door.In(); s.f = 1;",
            &["special p/Closed$In.<init>:()V", "putfield p/Closed$In.f:I"],
        ),
        ("p.A.Both = 1;", &["putstatic p/A.Both:I"]),
        (
            "p.A.Both b = new p.A.Both();",
            &["special p/A$Both.<init>:()V"],
        ),
    ] {
        let source = format!("class C {{ void f() {{ {body} }} }}");
        assert_eq!(references(&library, &source), expected, "{body}");
    }
    let label = "package p; class C { static final int K = p.B.S.k; int f(int a) { \
        switch (a) { case K: case p.A.S.Deep.k + 1: return 1; default: return 2; } } }";
    // A constant does not refer to its class.
    assert_eq!(listed(&library, label), [""; 0]);
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot access member `k`",
                &["class C { int f() { return p.A.Both.¦k; } }"],
            ),
            (
                SemanticError,
                "field `S` has private access in `p.A`",
                &[
                    "class C { Object f() { return p.A.¦S; } }",
                    "class C { int f(p.A a) { return a.¦S.k; } }",
                ],
            ),
            (
                SemanticError,
                "`Inner` is an inner class, which needs an enclosing instance",
                &[
                    "class C { Object f() { return new p.A.¦Inner(); } }",
                    "class C { Object f(p.A a) { return new p.A.¦Inner(a); } }",
                ],
            ),
        ],
    );
}

#[test]
fn a_class_file_lists_the_member_classes_that_it_names() {
    let (_root, library) = library_with(&classes());
    let source = "package p; import p.A.Both; class C { p.A.Inner x; \
        Object f() { return new p.B.S.Deep(); } }";
    assert_eq!(listed(&library, source), ["p/A$S", "p/A$S$Deep"]);
    let source = "package p; class C { Object a = p.A.S.class; Object b = p.B.S.Deep[].class; }";
    assert_eq!(listed(&library, source), ["p/A$S"]);
}

#[test]
fn imports_give_member_classes() {
    let (_root, library) = library_with(&classes());
    for (imports, name, expected) in [
        ("import p.A.S;", "S", "Lp/A$S;"),
        ("import p.A.S.Deep;", "Deep", "Lp/A$S$Deep;"),
        ("import p.A.Inner;", "Inner", "Lp/A$Inner;"),
        ("import p.Torn.Own;", "Own", "Lp/Torn$Own;"),
        ("import p.A.*;", "Inner", "Lp/A$Inner;"),
        ("import p.B.*;", "S", "Lp/A$S;"),
        (
            "import p.A.*; import p.B.*; import static p.B.*;",
            "S",
            "Lp/A$S;",
        ),
        ("import static p.B.S;", "S", "Lp/A$S;"),
        ("import static p.B.*;", "S", "Lp/A$S;"),
        ("import static p.Door.In;", "In", "Lp/Closed$In;"),
        ("import static p.A.S.*;", "Deep", "Lp/A$S$Deep;"),
        (
            "import static p.A.S; import static p.B.S; import p.A.S;",
            "S",
            "Lp/A$S;",
        ),
        // One by name shadows those on demand.
        ("import q.*; import static p.B.S;", "S", "Lp/A$S;"),
        ("import q.S; import p.A.*;", "S", "Lq/S;"),
        // Two classes of one import conflict only where the name is used.
        (
            "import static p.IJ.E; import static p.IJ.*;",
            "p.A.S",
            "Lp/A$S;",
        ),
    ] {
        let source = format!("{imports} class C {{ {name} x; }}");
        assert_eq!(type_of_x(&library, &source), expected, "{source}");
    }
    let both = "import static p.A.Both; class C { void f() { Both b = null; Both = Both(); } }";
    assert_eq!(
        references(&library, both),
        ["static p/A.Both:()I", "putstatic p/A.Both:I"]
    );
    // So does a class of the file.
    let own = "import p.A.*; class C { S x; } class S {}";
    assert_eq!(type_of_x(&library, own), "LS;");
    refuse(
        &library,
        &[
            // Only the class that declares a member class gives its canonical name.
            (
                SemanticError,
                "cannot find symbol `S`",
                &[
                    "import p.B.¦S; class C {}",
                    "import p.B.¦S.*; class C {}",
                    "import static p.B.¦S.m; class C {}",
                    "import static p.B.¦S.*; class C {}",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `Kept`",
                &["import p.A.¦Kept; class C {}"],
            ),
            (
                SemanticError,
                "`p.A` has no accessible static member `Inner`",
                &["import static p.A.¦Inner; class C {}"],
            ),
            (
                SemanticError,
                "`p.B` has no accessible static member `Hid`",
                &["import static p.B.¦Hid; class C {}"],
            ),
            (
                SemanticError,
                "cannot find symbol `Hid`",
                &[
                    "import p.B.*; class C { ¦Hid x; }",
                    "import static p.B.*; class C { ¦Hid x; }",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `Inner`",
                &["import static p.A.*; class C { ¦Inner x; }"],
            ),
            (
                SemanticError,
                "reference to `E` is ambiguous",
                &[
                    "import static p.IJ.E; class C { ¦E x; }",
                    "import static p.IJ.*; class C { ¦E x; }",
                    "import p.IJ.*; class C { Object f() { return ¦E.k; } }",
                    "import p.I.*; import p.J.*; class C { ¦E x; }",
                ],
            ),
            (
                SemanticError,
                "reference to `S` is ambiguous",
                &[
                    "import p.A.*; import q.*; class C { ¦S x; }",
                    "import static p.A.*; import q.Z.*; class C { ¦S x; }",
                ],
            ),
        ],
    );
}

#[test]
fn unused_imports_of_different_classes_with_one_name_conflict() {
    let (_root, library) = library_with(&classes());
    refuse(
        &library,
        &[
            (
                SemanticError,
                "this file imports another class `S`",
                &[
                    "import p.A.S; import q.Z.¦S; class C {}",
                    "import static p.A.S; import static q.Z.¦S; class C {}",
                    "import static p.B.S; import q.¦S; class C {}",
                    "import q.S; import static p.A.¦S; class C {}",
                ],
            ),
            (
                SemanticError,
                "this file imports another class `E`",
                &["import p.I.E; import static p.IJ.¦E; class C {}"],
            ),
            (
                SemanticError,
                "this file declares another class `S`",
                &[
                    "import p.A.¦S; class C {} class S {}",
                    "import static p.A.¦S; class C {} class S {}",
                ],
            ),
        ],
    );
}

#[test]
fn a_member_class_needs_a_class_file_that_agrees() {
    let mut classes = classes();
    classes.retain(|it| !matches!(&*it.name, "p/A$S" | "p/A$Own"));
    let (root, library) = library_with(&classes);
    // The entry in the class outside decides about the access.
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot find symbol `Own`",
            &["class C { p.A.¦Own x; }"],
        )],
    );
    let source = "class C { p.A.S x; }";
    let missing = (None, "p/A$S: the class is missing".to_owned());
    assert_eq!(library_failure(&library, source), missing);
    root.write("d/p/A$S.class", &ClassSpec::new(PUBLIC, "p/A$S").encode());
    let (_, reason) = library_failure(&root.library(&["d"]), source);
    assert_eq!(
        reason,
        "p/A$S: the class is not declared like a member class"
    );

    let sources = ["class C { p.A.S x; }", "package p; class A$S {}"];
    match compile(&library, &sources) {
        Err(CompileError::Source(error)) => {
            assert_eq!(error.diagnostic.code, UnsupportedSemantic);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_source_class_is_not_around_a_private_class_of_a_class_file() {
    let (_root, library) = library_with(&classes());
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot select `f` from a value of type `p.A.Own`, which is not public in its package",
            &["package p; public class A { int f() { return q.Z.own().¦f; } }"],
        )],
    );
}

#[test]
fn a_nested_exception_of_a_bridge_is_listed() {
    let entry = |class: ClassSpec| class.inner(OPEN, "p/Risk$Fail", Some("p/Risk"), Some("Fail"));
    let risk = ClassSpec::new(PUBLIC, "p/Risk")
        .method(PUBLIC, "<init>", "()V")
        .method(PUBLIC, "m", "()Ljava/lang/Object;")
        .throws(&["p/Risk$Fail"]);
    let fail = ClassSpec::new(PUBLIC, "p/Risk$Fail").extends("java/lang/Exception");
    let (_root, library) = library_with(&[entry(risk), entry(fail)]);
    let source = "package p; class C extends Risk { public String m() { return null; } }";
    assert_eq!(listed(&library, source), ["p/Risk$Fail"]);
}
