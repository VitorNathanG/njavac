use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::decode_full_class;
use super::library_rules::references_of;
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PRIVATE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, Tables,
    VARARGS, Value, resources, standard_classes,
};
use crate::{CompiledUnit, SourceUnit};

/// A directory with subdirectories for class paths, deleted when dropped.
pub(super) struct Root(pub(super) PathBuf);

impl Root {
    pub(super) fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "njavac-test-class-path-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// Write a file, for a class `p/C` in the directory `d` to `d/p/C.class`.
    pub(super) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    pub(super) fn with(classes: &[ClassSpec]) -> Self {
        let root = Self::new();
        for class in classes {
            root.write(&format!("d/{}.class", class.name), &class.encode());
        }
        root
    }

    pub(super) fn library(&self, directories: &[&str]) -> Library {
        let directories = directories.iter().map(|it| self.0.join(it)).collect();
        jdk().with_class_path(directories)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The standard library with a class in a hidden and in an unresolved package.
pub(super) fn jdk() -> Library {
    let mut classes = standard_classes();
    classes.push(ClassSpec::new(PUBLIC, "request/Other"));
    for name in ["logging/internal/Other", "logging/internal/Other$In"] {
        classes.push(ClassSpec::new(PUBLIC, name).inner(
            PUBLIC | STATIC,
            "logging/internal/Other$In",
            Some("logging/internal/Other"),
            Some("In"),
        ));
    }
    // Both have code, but only one has an initializer, of which the JVM ignores the other flags.
    let interface =
        |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name).method(PUBLIC, "d", "()V");
    classes.push(interface("java/util/Quiet"));
    classes.push(interface("java/util/Loud").method(STATIC | SYNTHETIC, "<clinit>", "()V"));
    crate::test_library::library_of_image(&Tables::new(&resources(&classes)).encode())
}

/// Compile files that have the names of their classes.
pub(super) fn compile(
    library: &Library,
    sources: &[&str],
) -> Result<Vec<CompiledUnit>, CompileError> {
    let name = |source: &str| {
        let mut words = source.split(' ');
        words.find(|it| matches!(*it, "class" | "interface"));
        format!("{}.java", words.next().unwrap_or("X"))
    };
    let names: Vec<_> = sources.iter().map(|source| name(source)).collect();
    let units: Vec<_> = sources
        .iter()
        .zip(&names)
        .map(|(source, source_file)| SourceUnit {
            source,
            source_file,
        })
        .collect();
    crate::compile_units(&units, library)
}

/// The members to which the method `f` of the first class refers.
pub(super) fn references(library: &Library, source: &str) -> Vec<String> {
    let units = compile(library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    references_of(&decode_full_class(&units[0].classes[0].bytes))
}

fn assert_refused(library: &Library, source: &str) {
    match compile(library, &[source]) {
        Err(CompileError::Source(error)) => {
            assert_eq!(error.diagnostic.code, SemanticError, "{source}");
        }
        other => panic!("{source}: {other:?}"),
    }
}

pub(super) fn library_failure(library: &Library, source: &str) -> (Option<PathBuf>, String) {
    match compile(library, &[source]) {
        Err(CompileError::Library(error)) => (error.path, error.reason),
        other => panic!("{source}: {other:?}"),
    }
}

/// `p.A`, its subclass `q.B`, and the subclass `p.C` of that, with members of each access.
fn hierarchy() -> [ClassSpec; 4] {
    [
        ClassSpec::new(PUBLIC, "p/A")
            .method(PUBLIC, "<init>", "()V")
            .method(0, "<init>", "(I)V")
            .method(PRIVATE, "<init>", "(II)V")
            .field(PROTECTED, "prot", "I")
            .field(0, "near", "I")
            .field(PRIVATE, "own", "I")
            .field(STATIC | FINAL, "K", "I")
            .constant(Value::Int(3))
            .field(PUBLIC, "hidden", "Lp/H;")
            .method(STATIC, "s", "(I)V")
            .method(PUBLIC | STATIC, "s", "(J)V")
            .method(PUBLIC | STATIC, "take", "(Lp/H;)V"),
        ClassSpec::new(PUBLIC, "q/B")
            .extends("p/A")
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "p/C")
            .extends("q/B")
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(0, "p/H").field(PUBLIC, "x", "I"),
    ]
}

#[test]
fn members_need_access_from_the_package_and_to_be_inherited() {
    let root = Root::with(&hierarchy());
    let library = root.library(&["d"]);
    for (package, body, expected) in [
        ("p", "new p.A(1);", &["special p/A.<init>:(I)V"][..]),
        ("p", "p.A.s(1);", &["static p/A.s:(I)V"]),
        // Neither `q.B` nor its subclass inherits the method with package access.
        ("p", "p.C.s(1);", &["static p/C.s:(J)V"]),
        ("p", "q.B.s(1);", &["static q/B.s:(J)V"]),
        ("q", "p.A.s(1);", &["static p/A.s:(J)V"]),
        ("q", "p.A.take(null);", &["static p/A.take:(Lp/H;)V"]),
        (
            "p",
            "int i = new q.B().prot;",
            &["special q/B.<init>:()V", "getfield q/B.prot:I"],
        ),
        (
            "p",
            "int i = new p.A().hidden.x;",
            &[
                "special p/A.<init>:()V",
                "getfield p/A.hidden:Lp/H;",
                "getfield p/H.x:I",
            ],
        ),
        (
            "q",
            "Object o = new p.A().hidden;",
            &["special p/A.<init>:()V", "getfield p/A.hidden:Lp/H;"],
        ),
        ("p", "switch (3) { case p.A.K: }", &[]),
    ] {
        let source = format!("package {package}; class X {{ static void f() {{ {body} }} }}");
        assert_eq!(references(&library, &source), expected, "{source}");
    }
    for (package, body) in [
        ("p", "new p.A(1, 2);"),
        ("p", "int i = new p.A().own;"),
        ("p", "int i = new q.B().near;"),
        ("p", "int i = new p.C().near;"),
        ("p", "int i = p.C.K;"),
        ("q", "new p.A(1);"),
        ("q", "int i = new p.A().near;"),
        ("q", "int i = new p.A().prot;"),
        ("q", "int i = p.A.K;"),
        ("q", "p.H h;"),
        ("q", "int i = new p.A().hidden.x;"),
    ] {
        let source = format!("package {package}; class X {{ static void f() {{ {body} }} }}");
        assert_refused(&library, &source);
    }
}

#[test]
fn a_class_of_the_own_package_hides_those_imported_on_demand() {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "p/Math").method(PUBLIC | STATIC, "m", "()V"),
        ClassSpec::new(PUBLIC, "Plain").method(PUBLIC | STATIC, "m", "()V"),
        ClassSpec::new(PUBLIC, "p/A").method(PUBLIC | STATIC, "m", "()V"),
    ]);
    let library = root.library(&["d"]);
    for (source, expected) in [
        ("package p; class X { void f() { Math.m(); } }", "p/Math"),
        ("class X { void f() { Plain.m(); } }", "Plain"),
        ("import p.*; class X { void f() { A.m(); } }", "p/A"),
        (
            "import p.Math; class X { void f() { Math.m(); } }",
            "p/Math",
        ),
        ("import static p.A.*; class X { void f() { m(); } }", "p/A"),
    ] {
        let expected = [format!("static {expected}.m:()V")];
        assert_eq!(references(&library, source), expected, "{source}");
    }
    for source in [
        "import p.*; class X { Math m; }",
        "package p; class X { Plain m; }",
    ] {
        assert_refused(&library, source);
    }
    // The source class wins over a class file of an earlier compilation.
    let sources = [
        "package p; class X { void f() { A.n(); } }",
        "package p; class A { static void n() {} }",
    ];
    assert!(compile(&library, &sources).is_ok());
}

#[test]
fn the_first_directory_and_the_packages_of_the_jdk_win() {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "java/util/Mine"),
        ClassSpec::new(PUBLIC, "logging/internal/Mine"),
        ClassSpec::new(PUBLIC, "request/Mine"),
    ]);
    for (directory, method) in [("one", "m"), ("two", "n")] {
        let class = ClassSpec::new(PUBLIC, "p/A").method(PUBLIC | STATIC, method, "()V");
        root.write(&format!("{directory}/p/A.class"), &class.encode());
    }
    let source = |method| format!("class X {{ void f() {{ p.A.{method}(); }} }}");
    for (directories, first, second) in [
        (["one", "two", "absent"], "m", "n"),
        (["absent", "two", "one"], "n", "m"),
    ] {
        let library = root.library(&directories);
        assert!(compile(&library, &[&source(first)]).is_ok());
        assert_refused(&library, &source(second));
    }
    let library = root.library(&["d"]);
    assert!(compile(&library, &["class X { request.Mine m; }"]).is_ok());
    for name in ["java.util.Mine", "logging.internal.Mine", "request.Other"] {
        assert_refused(&library, &format!("class X {{ {name} m; }}"));
    }
}

#[test]
fn only_files_with_the_name_of_a_class_make_a_package() {
    let root = Root::new();
    for name in ["package-info.class", "1x.class", "A.txt", "sub/A.class"] {
        root.write(&format!("d/p/{name}"), b"");
    }
    root.write("d/q", b"a file");
    let library = root.library(&["d"]);
    for package in ["p", "q"] {
        assert_refused(&library, &format!("import {package}.*;"));
    }
    // The file itself is not read.
    assert!(compile(&library, &["import p.sub.*;"]).is_ok());
}

#[test]
fn packages_and_classes_of_the_class_path_clash_with_the_source() {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "p/A"),
        ClassSpec::new(PUBLIC, "A"),
        ClassSpec::new(PUBLIC, "p/sub/B"),
    ]);
    let library = root.library(&["d"]);
    for source in [
        "package p.A; class X {}",
        "package p.A.deep; class X {}",
        "package p; class sub {}",
    ] {
        assert_refused(&library, source);
    }
    // A class of the unnamed package can have the name of a package.
    for source in [
        "package A; class X {}",
        "class p {}",
        "package p.a; class X {}",
    ] {
        assert!(compile(&library, &[source]).is_ok(), "{source}");
    }
}

#[test]
fn a_damaged_or_unsupported_class_file_is_named() {
    let class = ClassSpec::new(PUBLIC, "p/A").encode();
    let version = |major: u8, minor: [u8; 2]| {
        let mut bytes = class.clone();
        bytes[4..8].copy_from_slice(&[minor[0], minor[1], 0, major]);
        bytes
    };
    let use_a = "class X { p.A a; }";
    for (bytes, reason) in [
        (
            class[..class.len() - 1].to_vec(),
            "the class file is cut off",
        ),
        (
            ClassSpec::new(PUBLIC, "p/B").encode(),
            "the class file declares p/B",
        ),
        (
            version(70, [0, 0]),
            "the class file has version 70.0, but only 45.3 to 69.0 are supported",
        ),
        (
            version(45, [0, 2]),
            "the class file has version 45.2, but only 45.3 to 69.0 are supported",
        ),
        (
            version(69, [0xff, 0xff]),
            "the class file uses preview features, which are unsupported",
        ),
    ] {
        let root = Root::new();
        let path = root.write("d/p/A.class", &bytes);
        let expected = (Some(path), reason.to_owned());
        assert_eq!(library_failure(&root.library(&["d"]), use_a), expected);
    }
    for bytes in [version(45, [0, 3]), version(52, [0, 0])] {
        let root = Root::new();
        root.write("d/p/A.class", &bytes);
        assert!(compile(&root.library(&["d"]), &[use_a]).is_ok());
    }
}

#[test]
fn old_class_files_mark_synthetic_members_and_interfaces_differently() {
    let mut class = ClassSpec::new(PUBLIC, "p/A")
        .field(PUBLIC | SYNTHETIC, "x", "I")
        .method(PUBLIC | SYNTHETIC, "m", "()I")
        .implements(&["p/I"]);
    class.major = 48;
    let mut interface = ClassSpec::new(PUBLIC | INTERFACE, "p/I").field(PUBLIC | STATIC, "y", "I");
    interface.major = 48;

    let root = Root::new();
    root.write("d/p/A.class", &class.encode());
    root.write("d/p/I.class", &interface.encode());
    let library = root.library(&["d"]);
    for member in ["x", "m()"] {
        let source = format!("class X {{ int f(p.A a) {{ return a.{member}; }} }}");
        assert_refused(&library, &source);
    }
    assert!(compile(&library, &["class X { int f(p.A a) { return a.y; } }"]).is_ok());

    interface.major = 50;
    let root = Root::new();
    root.write("d/p/I.class", &interface.encode());
    let (path, _) = library_failure(&root.library(&["d"]), "class X { p.I i; }");
    assert!(path.is_some());
}

#[test]
fn a_missing_superclass_matters_only_where_it_is_needed() {
    let root = Root::with(&[ClassSpec::new(PUBLIC, "p/A")
        .extends("p/Base")
        .method(PUBLIC, "<init>", "()V")
        .method(PUBLIC, "<init>", "(Ljava/lang/Class;)V")
        .signed("(Ljava/lang/Class<*>;)V")
        .field(PUBLIC, "x", "I")
        .field(PUBLIC, "type", "Ljava/lang/Class;")
        .signed("Ljava/lang/Class<Ljava/lang/String;>;")
        .method(PUBLIC, "m", "()V")]);
    let library = root.library(&["d"]);
    let source = "class X { Object f(Class c) { \
                  int i = new p.A().x; Object type = new p.A().type; return new p.A(c); } }";
    compile(&library, &[source]).expect("the superclass is not needed");
    for body in ["a.m();", "int i = a.y;"] {
        let source = format!("class X {{ void f(p.A a) {{ {body} }} }}");
        let expected = (None, "p/Base: the class is missing".to_owned());
        assert_eq!(library_failure(&library, &source), expected);
    }
    // The source can have the superclass.
    let sources = [
        "class X { void f(p.A a) { a.m(); } }",
        "package p; public class Base {}",
    ];
    assert!(compile(&library, &sources).is_ok());
}

#[test]
fn a_static_import_ignores_the_types_of_methods_that_do_not_accept_the_arguments() {
    let root = Root::with(&[ClassSpec::new(PUBLIC, "p/Util")
        .method(PUBLIC | STATIC | VARARGS, "m", "(I[I)V")
        .method(PUBLIC | STATIC, "m", "(Lp/Gone;I)V")]);
    for import in ["p.Util.*", "p.Util.m"] {
        let source = format!("import static {import}; class X {{ void f() {{ m(1); }} }}");
        assert_eq!(
            references(&root.library(&["d"]), &source),
            ["static p/Util.m:(I[I)V"]
        );
    }
}

#[test]
fn the_jdk_is_not_asked_for_classes_of_the_unnamed_package() {
    let root = Root::with(&[ClassSpec::new(PUBLIC, "Plain")]);
    let library = Library::missing("no JDK").with_class_path(vec![root.0.join("d")]);
    assert!(library.find("Plain").is_ok_and(|it| it.is_some()));
    let error = library.find("Absent").expect_err("the JDK is asked");
    assert_eq!((error.path, &*error.reason), (None, "no JDK"));
}

#[test]
fn a_library_type_can_be_a_source_class() {
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "p/User")
            .method(PUBLIC | STATIC, "make", "()Lp/Made;")
            .method(PUBLIC | STATIC, "take", "(Lp/Made;)V"),
        ClassSpec::new(PUBLIC, "p/Made"),
    ]);
    let library = root.library(&["d"]);
    let sources = [
        "class X { int f() { p.User.take(p.User.make()); return p.User.make().size; } }",
        "package p; public class Made { public int size; }",
    ];
    let units = compile(&library, &sources).unwrap();
    assert_eq!(
        references_of(&decode_full_class(&units[0].classes[0].bytes)),
        [
            "static p/User.make:()Lp/Made;",
            "static p/User.take:(Lp/Made;)V",
            "static p/User.make:()Lp/Made;",
            "getfield p/Made.size:I",
        ]
    );
}

#[test]
fn a_class_file_can_extend_a_source_class() {
    let root = Root::with(&[ClassSpec::new(PUBLIC, "p/Leaf")
        .extends("p/Base")
        .method(PUBLIC, "<init>", "()V")]);
    let library = root.library(&["d"]);
    let base = "package p; public class Base { public int x; public void n() {} }";
    let source = "class X { void m(p.Base b) {} void m(Object o) {} \
                  void m(p.Base[] b) {} void f(p.Leaf l) { m(l); m(new p.Leaf[l.x]); l.n(); } }";
    let units = compile(&library, &[source, base]).unwrap();
    assert_eq!(
        references_of(&decode_full_class(&units[0].classes[0].bytes)),
        [
            "virtual X.m:(Lp/Base;)V",
            "getfield p/Leaf.x:I",
            "virtual X.m:([Lp/Base;)V",
            "virtual p/Leaf.n:()V",
        ]
    );
}

#[test]
fn a_method_that_is_not_inherited_does_not_implement_one_of_an_interface() {
    let text = "(Ljava/lang/String;)V";
    let abstract_class = |name| ClassSpec::new(PUBLIC | ABSTRACT, name);
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "p/A").method(0, "m", text).method(
            PUBLIC,
            "m",
            "(Ljava/lang/Object;)V",
        ),
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "p/I").method(PUBLIC | ABSTRACT, "m", text),
        abstract_class("q/B").extends("p/A").implements(&["p/I"]),
        abstract_class("p/C").extends("q/B"),
    ]);
    // Only the interface gives `p.C` the method with the exact parameter, but the JVM
    // finds that of `p.A`.
    let source = "package p; class X { void f(C c) { c.m(\"\"); } }";
    let error =
        crate::test_library::source_error(compile(&root.library(&["d"]), &[source]).unwrap_err());
    assert_eq!(error.code, UnsupportedSemantic);
    assert_eq!(
        error.message,
        "a call of method `m` of an interface beside one of a superclass that is not inherited or accessible is unsupported"
    );
}

#[test]
fn a_generic_method_disappears_only_if_it_is_certainly_overridden() {
    let object = "(Ljava/lang/Object;)V";
    let list = "(Lp/List;)V";
    let text = "(Ljava/lang/String;)V";
    let subclass = |name: &str, signature: &str, descriptor: &str| {
        ClassSpec::new(PUBLIC, name)
            .extends("p/A")
            .signed(signature)
            .method(PUBLIC, "m", descriptor)
    };
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "p/List").signed("<E:Ljava/lang/Object;>Ljava/lang/Object;"),
        ClassSpec::new(PUBLIC, "p/A")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC, "m", object)
            .signed("(TT;)V"),
        subclass("p/Exact", "Lp/A<Ljava/lang/String;>;", text),
        subclass("p/Same", "Lp/A<Ljava/lang/Object;>;", object),
        subclass("p/Wild", "Lp/A<Lp/List<*>;>;", list).signed("(Lp/List<*>;)V"),
        subclass("p/Erased", "Lp/A<Lp/List<Ljava/lang/String;>;>;", list),
        subclass(
            "p/Generic",
            "<U:Ljava/lang/Object;>Lp/A<Ljava/lang/String;>;",
            text,
        ),
        // These have both methods. The first is valid if `p.A` was compiled again later.
        subclass("p/Later", "Lp/A<Ljava/lang/String;>;", object),
        subclass(
            "p/OtherArgument",
            "Lp/A<Lp/List<Ljava/lang/String;>;>;",
            list,
        )
        .signed("(Lp/List<*>;)V"),
        ClassSpec::new(PUBLIC, "p/RawParent")
            .extends("p/Between")
            .method(PUBLIC, "m", text),
        ClassSpec::new(PUBLIC, "p/Between")
            .extends("p/A")
            .signed("<U:Ljava/lang/Object;>Lp/A<Ljava/lang/String;>;"),
        // `V` is declared nowhere.
        subclass("p/Inner", "Lp/A<TV;>;", text),
    ]);
    let library = root.library(&["d"]);
    let source = |class: &str| format!("class X {{ void f(p.{class} a) {{ a.m(null); }} }}");
    for (class, descriptor) in [
        ("Exact", text),
        ("Same", object),
        ("Erased", list),
        ("Wild", list),
        ("Generic", text),
    ] {
        let expected = [format!("virtual p/{class}.m:{descriptor}")];
        assert_eq!(references(&library, &source(class)), expected, "{class}");
    }
    // It has the method of `p.A` too, with the erased parameter.
    let raw_parent = "class X { void f(p.RawParent a, Object o) { a.m(o); } }";
    let expected = [format!("virtual p/RawParent.m:{object}")];
    assert_eq!(references(&library, raw_parent), expected);
    let generic = "a generic or inaccessible type in a call of method `m` is unsupported";
    let undecided =
        "class files that leave open which methods `m` a class inherits are unsupported";
    for (class, message) in [
        ("OtherArgument", generic),
        ("Later", generic),
        ("Inner", undecided),
    ] {
        match compile(&library, &[&source(class)]) {
            Err(CompileError::Source(error)) => {
                assert_eq!(error.diagnostic.code, UnsupportedSemantic, "{class}");
                assert_eq!(error.diagnostic.message, message, "{class}");
            }
            other => panic!("{class}: {other:?}"),
        }
    }
}

#[test]
fn an_inaccessible_generic_method_does_not_replace_an_accessible_one() {
    let text = "(Ljava/lang/String;)V";
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "p/A")
            .signed("<X:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC, "m", "(Ljava/lang/Object;)V")
            .signed("(TX;)V")
            .method(PUBLIC, "m", "(Ljava/lang/CharSequence;)V"),
        ClassSpec::new(PUBLIC, "p/B")
            .extends("p/A")
            .signed("Lp/A<Ljava/lang/String;>;")
            .method(PRIVATE, "m", text)
            .signed("<T:Ljava/lang/String;>(TT;)V"),
    ]);
    let source = "class X { void f(p.B b) { b.m(\"\"); } }";
    match compile(&root.library(&["d"]), &[source]) {
        Err(CompileError::Source(error)) => {
            assert_eq!(error.diagnostic.code, UnsupportedSemantic);
            let expected = "a generic or inaccessible type in a call of method `m` is unsupported";
            assert_eq!(error.diagnostic.message, expected);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_method_of_object_can_come_between_a_class_file_and_its_interface() {
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let object = "()Ljava/lang/Object;";
    let root = Root::with(&[
        interface("p/Copy").method(PUBLIC | ABSTRACT, "clone", object),
        ClassSpec::new(PUBLIC, "p/Old")
            .implements(&["p/Copy"])
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "p/New")
            .implements(&["p/Copy"])
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "clone", object),
    ]);
    let library = root.library(&["d"]);
    assert!(compile(&library, &["class X extends p.New {}"]).is_ok());
    match compile(&library, &["class X extends p.Old {}"]) {
        Err(CompileError::Source(error)) => {
            let diagnostic = error.diagnostic;
            assert_eq!(diagnostic.code, UnsupportedSemantic);
            let reason = "for which the JVM finds another method with its descriptor";
            assert!(
                diagnostic.message.contains(reason),
                "{}",
                diagnostic.message
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_generic_method_can_overload_one_of_object() {
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let numbers = interface("p/Numbers")
        .signed("<T:Ljava/lang/Number;>Ljava/lang/Object;")
        .method(PUBLIC | ABSTRACT, "equals", "(Ljava/lang/Number;)Z")
        .signed("(TT;)Z");
    let known = interface("p/Known")
        .implements(&["p/Numbers"])
        .signed("Ljava/lang/Object;Lp/Numbers<Ljava/lang/Integer;>;");
    let raw = interface("p/Raw").implements(&["p/Numbers"]);
    let root = Root::with(&[numbers, known, raw]);
    let library = root.library(&["d"]);
    for class in ["Known", "Raw"] {
        let source = format!("abstract class X implements p.{class} {{}}");
        assert!(compile(&library, &[&source]).is_ok(), "{class}");
    }
}
