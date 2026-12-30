use super::class_path::compile;
use super::library_rules::references_of;
use super::{DecodedFullClass, DecodedMethod, decode_full_class};
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{
    self, ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::class_files::{Root, nest_in};
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, Value, library_of,
    standard_classes,
};

/// Class files in the packages `p` and `g`.
pub(super) fn class_files() -> (Root, Library) {
    let open = |name: &str| ClassSpec::new(PUBLIC, name).method(PUBLIC, "<init>", "()V");
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let nest = |class: ClassSpec, flags: u16, name: &str| nest_in("p/Outer", class, flags, name);
    let root = Root::with(&[
        // A class with members of each access.
        open("p/Base")
            .method(PROTECTED, "<init>", "(I)V")
            .method(PUBLIC, "<init>", "(Ljava/lang/String;)V")
            .throws(&["java/lang/Exception"])
            .field(PROTECTED, "kept", "I")
            .field(PROTECTED | STATIC, "shared", "I")
            .field(PUBLIC | FINAL, "fixed", "I")
            .field(PUBLIC | STATIC | FINAL, "K", "I")
            .constant(Value::Int(3))
            .field(0, "near", "I")
            .method(PROTECTED, "guard", "()I")
            .method(PROTECTED | STATIC, "make", "()I")
            .method(PUBLIC, "get", "()Ljava/lang/Object;")
            .method(PUBLIC, "none", "()V")
            .method(PUBLIC, "risk", "()V")
            .throws(&["Risk"])
            .method(PUBLIC | FINAL, "last", "()V")
            .method(0, "close", "()V"),
        ClassSpec::new(PUBLIC, "p/Guarded").method(PROTECTED, "<init>", "(I)V"),
        ClassSpec::new(PUBLIC, "p/Near").method(0, "<init>", "()V"),
        // A class file whose superclass is in the source of some programs.
        nest_in(
            "p/Mid",
            open("p/Mid").extends("p/Low"),
            PUBLIC | STATIC,
            "In",
        ),
        nest_in("p/Mid", open("p/Mid$In"), PUBLIC | STATIC, "In"),
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Task")
            .implements(&["p/Job"])
            .method(PUBLIC, "<init>", "()V")
            .method(PROTECTED | ABSTRACT, "step", "()Ljava/lang/Object;"),
        interface("p/Job")
            .field(PUBLIC | STATIC | FINAL, "K", "I")
            .constant(Value::Int(4))
            .method(PUBLIC | ABSTRACT, "run", "()V")
            .method(PUBLIC | STATIC, "of", "()V"),
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Shut")
            .method(PUBLIC, "<init>", "()V")
            .method(ABSTRACT, "far", "()V"),
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Few")
            .method(PUBLIC, "<init>", "()V")
            .permits(&["p/One"]),
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Mine")
            .method(PUBLIC, "<init>", "()V")
            .permits(&["X"]),
        nest(
            nest(open("p/Outer"), PUBLIC | STATIC, "Nest"),
            PROTECTED | STATIC,
            "Kept",
        ),
        nest(open("p/Outer$Nest"), PUBLIC | STATIC, "Nest"),
        nest(open("p/Outer$Kept"), PROTECTED | STATIC, "Kept"),
        ClassSpec::new(PUBLIC, "g/Box")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "put", "(Ljava/lang/Object;)V")
            .signed("(TT;)V")
            .method(PUBLIC, "take", "()Ljava/lang/Object;")
            .signed("()TT;"),
        ClassSpec::new(PUBLIC, "g/Text")
            .extends("g/Box")
            .signed("Lg/Box<Ljava/lang/String;>;")
            .method(PUBLIC, "<init>", "()V"),
        open("g/Raw").extends("g/Box"),
        open("g/Free")
            .method(PUBLIC, "id", "(Ljava/lang/Object;)Ljava/lang/Object;")
            .signed("<T:Ljava/lang/Object;>(TT;)TT;"),
        open("g/Both")
            .extends("p/Base")
            .implements(&["p/Job"])
            .method(PUBLIC, "run", "()V"),
        open("g/Cat").implements(&["java/lang/Cloneable", "java/lang/Runnable"]),
        open("g/Dog").implements(&["java/lang/Cloneable", "java/lang/Runnable"]),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

fn sources(program: &str) -> Vec<&str> {
    program.split(" | ").map(str::trim).collect()
}

/// The classes of a program, whose files are separated by ` | `.
pub(super) fn accept(library: &Library, program: &str) -> Vec<DecodedFullClass> {
    let units =
        compile(library, &sources(program)).unwrap_or_else(|error| panic!("{program}: {error:?}"));
    let classes = units.iter().flat_map(|unit| &unit.classes);
    classes.map(|it| decode_full_class(&it.bytes)).collect()
}

/// Check that each program is refused at its `¦`.
pub(super) fn refuse(library: &Library, rows: &[(DiagnosticCode, &str, &[&str])]) {
    let mut wrong = Vec::new();
    for (code, message, programs) in rows {
        for marked in *programs {
            let files = sources(marked);
            let unit = files.iter().position(|it| it.contains('¦')).expect(marked);
            let position = files[unit].find('¦').unwrap();
            let program = marked.replacen('¦', "", 1);
            match compile(library, &sources(&program)) {
                Err(CompileError::Source(error)) => {
                    let found = error.diagnostic;
                    let actual = (found.code, &*found.message, error.unit, found.span.start);
                    if actual != (*code, *message, unit, position) {
                        wrong.push(format!("{marked}: {actual:?}"));
                    }
                }
                Err(error) => wrong.push(format!("{marked}: {error:?}")),
                Ok(_) => wrong.push(format!("{marked}: accepted")),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

pub(super) fn method<'c>(
    class: &'c DecodedFullClass,
    name: &str,
    descriptor: &str,
) -> &'c DecodedMethod {
    let mut methods = class.methods.iter();
    methods
        .find(|it| it.name == name && it.descriptor == descriptor)
        .unwrap_or_else(|| panic!("no method {name}{descriptor}"))
}

#[test]
fn a_class_names_its_superclass() {
    let (_root, library) = class_files();
    for (program, superclass) in [
        ("class X extends Y {} class Y {}", "Y"),
        (
            "package a; class X extends b.Y {} | package b; public class Y {}",
            "b/Y",
        ),
        (
            "package a; import b.*; class X extends Y {} | package b; public class Y {}",
            "b/Y",
        ),
        ("class X extends p.Base {}", "p/Base"),
        (
            "import p.Outer.Nest; class X extends Nest {}",
            "p/Outer$Nest",
        ),
        ("class X extends Object {}", "java/lang/Object"),
        // The source class wins over the class file, also as the superclass of one.
        (
            "class X extends p.Mid { int m() { return y; } } | package p; public class Low { public int y; }",
            "p/Mid",
        ),
        (
            "class X extends p.Base { int m() { return y; } } | package p; public class Base { public int y; }",
            "p/Base",
        ),
    ] {
        let class = &accept(&library, program)[0];
        assert_eq!(class.super_class, superclass, "{program}");
        let constructor = method(class, "<init>", "()V");
        let index = u16::from_be_bytes([constructor.code[2], constructor.code[3]]);
        assert_eq!(class.pool.methodref(index), (superclass, "<init>", "()V"));
    }
    let class = &accept(&library, "public final class X {}")[0];
    assert_eq!(class.access_flags, PUBLIC | FINAL | 0x0020);
}

#[test]
fn a_class_header_is_checked() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find symbol `None`",
                &[
                    "class X extends ¦None {}",
                    "class X extends Y {} | class Y extends ¦None {}",
                ],
            ),
            (
                SemanticError,
                "`Runnable` is an interface",
                &["class X extends ¦Runnable {}"],
            ),
            (
                SemanticError,
                "`String` is final",
                &["class X extends ¦String {}"],
            ),
            (
                SemanticError,
                "`Y` is final",
                &["class X extends ¦Y {} final class Y {}"],
            ),
            (
                SemanticError,
                "class `X` depends on itself through its supertypes",
                &[
                    "class X extends ¦X {}",
                    "class X extends ¦Y {} class Y extends Z {} class Z extends X {}",
                    "class X extends ¦X.In {}",
                    "class W extends Y {} class X extends ¦Y {} class Y extends X {}",
                    "class V extends Y.In {} | class X extends ¦Y.In {} | class Y extends X.In {}",
                ],
            ),
            (
                SemanticError,
                "class `p.Low` depends on itself through its supertypes",
                &[
                    "package p; public class Low extends ¦p.Mid {}",
                    "package p; import p.Mid.In; public class Low extends ¦In {}",
                ],
            ),
            (
                SemanticError,
                "`Few` is sealed and does not permit this type",
                &["class X extends ¦p.Few {}"],
            ),
            (
                UnsupportedSemantic,
                "extending the sealed class `Mine` is unsupported",
                &["class X extends ¦p.Mine {}"],
            ),
            // Only the body of a subclass has access to it.
            (
                SemanticError,
                "cannot find symbol `Kept`",
                &[
                    "class X extends p.Outer.¦Kept {}",
                    "import p.Outer.¦Kept; class X extends p.Outer {}",
                ],
            ),
            (
                UnsupportedSemantic,
                "extending the generic class `Box` is unsupported",
                &["class X extends ¦g.Box {}"],
            ),
            (
                UnsupportedSyntax,
                "parameterized type is unsupported",
                &["class X extends ¦g.Box<String> {}"],
            ),
            (
                ParseError,
                "repeated modifier `final`",
                &["final ¦final class X {}"],
            ),
            (
                ParseError,
                "repeated modifier `abstract`",
                &["abstract public ¦abstract class X {}"],
            ),
        ],
    );
}

#[test]
fn enums_and_records_need_their_own_declarations() {
    let mut classes = standard_classes();
    for name in ["java/lang/Enum", "java/lang/Record"] {
        let class = ClassSpec::new(PUBLIC | ABSTRACT, name);
        classes.push(class.method(PROTECTED, "<init>", "()V"));
    }
    let library = library_of(&classes);
    for (name, message) in [
        ("Enum", "`Enum` cannot be extended directly"),
        ("Record", "`Record` cannot be extended directly"),
    ] {
        let program = format!("class X extends ¦{name} {{}}");
        refuse(&library, &[(SemanticError, message, &[&program])]);
    }
}

#[test]
fn overriding_and_hiding_are_checked() {
    let (_root, library) = class_files();
    for program in [
        "class X extends Y { void a() {} static void b() {} String c() { return \"\"; } } class Y { private final int a() { return 1; } static void b() {} Object c() { return null; } }",
        // Without access from its package, a method is not overridden.
        "class X extends p.Base { static int close() { return 1; } }",
        "class X extends p.Task { public void run() {} protected String step() { return null; } static int of() { return 1; } }",
        "class X extends g.Text { public void put(String s) {} public String take() { return s; } String s; }",
        "class X extends g.Raw { public void put(Object s) {} public String take() { return null; } }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "method `m` is static and cannot hide the instance method of `Y`",
                &["class X extends Y { static void ¦m() {} } class Y { void m() {} }"],
            ),
            (
                SemanticError,
                "method `m` is not static and cannot override the static method of `Y`",
                &[
                    "class X extends Z { void ¦m() {} } class Z extends Y {} class Y { static void m() {} }",
                ],
            ),
            (
                SemanticError,
                "method `last` cannot override the final method of `p.Base`",
                &["class X extends p.Base { public void ¦last() {} }"],
            ),
            (
                SemanticError,
                "method `none` has weaker access than the method of `p.Base`",
                &["class X extends p.Base { protected void ¦none() {} }"],
            ),
            (
                SemanticError,
                "method `run` has weaker access than the method of `g.Both`",
                &["class X extends g.Both { void ¦run() {} }"],
            ),
            (
                SemanticError,
                "method `m` has another result than the method of `Y`",
                &[
                    "class X extends Y { int ¦m() { return 1; } } class Y { long m() { return 1; } }",
                    "class X extends Y { void ¦m() {} } class Y { Object m() { return null; } }",
                    "class X extends Y { static Object ¦m() { return null; } } class Y { static String m() { return null; } }",
                ],
            ),
            // The class in the other package does not inherit `m`, but `X` overrides it.
            (
                SemanticError,
                "method `m` has another result than the method of `p.Y`",
                &[
                    "package p; class X extends q.Z { long ¦m() { return 1; } } | package q; public class Z extends p.Y {} | package p; public class Y { int m() { return 1; } }",
                ],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `g.Box` that it does not override",
                &["class X extends g.Text { public void ¦put(Object o) {} }"],
            ),
            (
                SemanticError,
                "method `take` has another result than the method of `g.Box`",
                &["class X extends g.Text { public Integer ¦take() { return null; } }"],
            ),
            (
                SemanticError,
                "method `id` has another result than the method of `g.Free`",
                &["class X extends g.Free { public String ¦id(Object o) { return null; } }"],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `step` of `p.Task`",
                &["class ¦X extends p.Task { public void run() {} }"],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `run` of `p.Job`",
                &["class ¦X extends p.Task { protected Object step() { return null; } }"],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `far` of `p.Shut`",
                &["class ¦X extends p.Shut { void far() {} }"],
            ),
        ],
    );
}

#[test]
fn references_name_the_qualifying_class() {
    let (_root, library) = class_files();
    let y = "class Y { int i; static int s; int m() { return 1; } static int t() { return 2; } }";
    for (body, expected) in [
        (
            "int f() { return i + this.i + super.i + s + super.s + Y.s; }",
            &[
                "getfield X.i:I",
                "getfield X.i:I",
                "getfield Y.i:I",
                "getstatic X.s:I",
                "getstatic Y.s:I",
                "getstatic Y.s:I",
            ][..],
        ),
        (
            "int f() { return m() + super.m() + ((Y) this).m() + t() + super.t() + X.t(); }",
            &[
                "virtual X.m:()I",
                "special Y.m:()I",
                "virtual Y.m:()I",
                "static X.t:()I",
                "static Y.t:()I",
                "static X.t:()I",
            ],
        ),
        (
            "int i; void f() { super.i = 1; super.i++; i += super.i; }",
            &[
                "putfield Y.i:I",
                "getfield Y.i:I",
                "putfield Y.i:I",
                "getfield X.i:I",
                "getfield Y.i:I",
                "putfield X.i:I",
            ],
        ),
        // The methods of `Object` keep it, unless a superclass overrides them.
        (
            "int f() { return hashCode() + super.hashCode(); }",
            &[
                "virtual java/lang/Object.hashCode:()I",
                "special java/lang/Object.hashCode:()I",
            ],
        ),
    ] {
        let program = format!("class X extends Y {{ {body} }} {y}");
        assert_eq!(
            references_of(&accept(&library, &program)[0]),
            expected,
            "{body}"
        );
    }
    for (program, expected) in [
        (
            "class X extends Y { int f() { return hashCode() + super.hashCode(); } } class Y { public int hashCode() { return 1; } }",
            &["virtual X.hashCode:()I", "special Y.hashCode:()I"][..],
        ),
        (
            "class X extends p.Base { int f(X x) { return kept + x.kept + super.guard() + shared + p.Base.make(); } }",
            &[
                "getfield X.kept:I",
                "getfield X.kept:I",
                "special p/Base.guard:()I",
                "getstatic X.shared:I",
                "static p/Base.make:()I",
            ],
        ),
        (
            "import static q.Z.s; class X { int f() { return s; } } | package q; public class Z extends Y {} class Y { public static int s; }",
            &["getstatic q/Z.s:I"],
        ),
    ] {
        assert_eq!(
            references_of(&accept(&library, program)[0]),
            expected,
            "{program}"
        );
    }
}

#[test]
fn members_need_access_and_inheritance() {
    let (_root, library) = class_files();
    accept(
        &library,
        "class X extends p.Base { X(int a) { super(a); } int near; void f(Z z) { near = z.kept; z.kept++; p.Base.shared = 1; } } class Z extends X { Z() { super(1); } }",
    );
    // A clause that is only compared can name a class that is missing.
    accept(&library, "class X extends p.Base { public void risk() {} }");
    // A source class can be the exception that a class file declares.
    let call = "class X extends p.Base { void f() { ¦risk(); } }";
    accept(
        &library,
        &format!(
            "{} class Risk extends RuntimeException {{}}",
            call.replace('¦', "")
        ),
    );
    let checked = format!("{call} class Risk extends Exception {{ Risk() {{ super(); }} }}");
    refuse(
        &library,
        &[(
            SemanticError,
            "unreported checked exception thrown by method `risk`",
            &[&checked],
        )],
    );
    refuse(
        &library,
        &[
            (
                SemanticError,
                "field `kept` has protected access in `p.Base`",
                &[
                    "class X extends p.Base { int f(p.Base b) { return b.¦kept; } }",
                    "class X extends p.Base { int f() { return ((p.Base) this).¦kept; } }",
                    "class X extends p.Base { void f(Z z) { z.¦kept = 1; } } class Z extends p.Base {}",
                ],
            ),
            (
                SemanticError,
                "method `guard` has protected access in `p.Base`",
                &["class X extends p.Base { int f(p.Base b) { return b.¦guard(); } }"],
            ),
            // The accessible method of `Y` is hidden and so not a member of `Z`.
            (
                SemanticError,
                "method `m` has protected access in `q.Z`",
                &[
                    "package p; class X { void f() { q.Z.¦m(); } } | package q; public class Z extends p.Y { protected static void m() {} } | package p; public class Y { protected static void m() {} }",
                ],
            ),
            (
                SemanticError,
                "constructor `Guarded` has protected access in `p.Guarded`",
                &[
                    "class X extends p.Guarded { X() { super(1); } Object f() { return new p.¦Guarded(1); } }",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `own`",
                &[
                    "class X extends Y { int f() { return ¦own; } } class Y { private int own; }",
                    "class Y { private int own; int f(X x) { return x.¦own; } } class X extends Y {}",
                ],
            ),
            // The chain through another package is broken.
            (
                SemanticError,
                "cannot find symbol `n`",
                &[
                    "package p; class X extends q.Z { int f() { return ¦n; } } | package q; public class Z extends p.Y {} | package p; public class Y { int n; }",
                ],
            ),
            (
                SemanticError,
                "reference to `K` is ambiguous",
                &["class X extends g.Both { int f() { return ¦K; } }"],
            ),
            (
                SemanticError,
                "cannot assign a value to final variable `fixed`",
                &["class X extends p.Base { X() { super(); ¦fixed = 1; } }"],
            ),
            // Each class declares its field at the same position.
            (
                SemanticError,
                "cannot assign a value to final variable `a`",
                &[
                    "class X extends Y { final int b; X() { ¦a = 2; b = 1; } } class Y { final int a; Y() { a = 1; } }",
                    "class X extends Y { final int b; X() { b = 1; ¦a = 2; } } class Y { final int a; Y() { a = 1; } }",
                ],
            ),
            (
                SemanticError,
                "`super` cannot be referenced from a static context",
                &[
                    "class X extends Y { static int f() { return ¦super.s; } } class Y { static int s; }",
                    "class X extends Y { static int f() { return ¦super.m(); } } class Y { int m() { return 1; } }",
                ],
            ),
            (
                SemanticError,
                "non-static field `kept` cannot be referenced from a static context",
                &["class X extends p.Base { static int f() { return ¦kept; } }"],
            ),
            (
                SemanticError,
                "abstract method `step` cannot be called through `super`",
                &[
                    "class X extends p.Task { public void run() {} protected Object step() { return super.¦step(); } }",
                ],
            ),
            (
                ParseError,
                "expected an expression, found `super`",
                &["class X { Object f() { return ¦super; } }"],
            ),
            // An inherited method hides the imported ones, whatever its parameters are.
            (
                SemanticError,
                "cannot find method `max` with 2 argument(s)",
                &[
                    "import static java.lang.Math.max; class X extends Y { int f() { return ¦max(1, 2); } } class Y { void max(String s) {} }",
                ],
            ),
        ],
    );
    let private = "import static java.lang.Math.max; class X extends Y { int f() { return max(1, 2); } } class Y { private void max(String s) {} }";
    assert_eq!(
        references_of(&accept(&library, private)[0]),
        ["static java/lang/Math.max:(II)I"]
    );
}

#[test]
fn inherited_member_classes_are_in_scope_in_the_body() {
    let (_root, library) = class_files();
    for (program, descriptor) in [
        ("class X extends p.Outer { Nest x; }", "Lp/Outer$Nest;"),
        ("class X extends p.Outer { Kept x; }", "Lp/Outer$Kept;"),
        (
            "class X extends Y { Nest x; } class Y extends p.Outer {} class Nest {}",
            "Lp/Outer$Nest;",
        ),
        (
            "class X { Nest x; } class Y extends p.Outer { } class Nest {}",
            "LNest;",
        ),
        ("class X extends p.Outer { X.Kept x; }", "Lp/Outer$Kept;"),
    ] {
        assert_eq!(
            accept(&library, program)[0].fields[0].descriptor,
            descriptor,
            "{program}"
        );
    }
    refuse(
        &library,
        &[(
            SemanticError,
            "cannot find symbol `Nest`",
            &["class X extends ¦Nest { } class Y extends p.Outer {}"],
        )],
    );
}

#[test]
fn a_constructor_calls_one_of_the_superclass() {
    let (_root, library) = class_files();
    for (program, expected) in [
        (
            "class X extends Y { X() { super('a'); } } class Y { Y(long a) {} Y(int a) {} }",
            "(I)V",
        ),
        (
            "class X extends Y { X() { super(null); } } class Y { Y(Object a) {} Y(String a) {} }",
            "(Ljava/lang/String;)V",
        ),
        ("class X extends p.Base { X() { super(1); } }", "(I)V"),
    ] {
        let class = &accept(&library, program)[0];
        let constructor = method(class, "<init>", "()V");
        let at = constructor.code.iter().position(|it| *it == 0xb7).unwrap();
        let index = u16::from_be_bytes([constructor.code[at + 1], constructor.code[at + 2]]);
        assert_eq!(class.pool.methodref(index).2, expected, "{program}");
    }
    accept(
        &library,
        "class X extends Y { int b; X() { super(s + t()); b = a; } X(X x) { super(x.a = 2); } X(int c) { super(c); a = c; } } class Y { int a; static int s; static int t() { return 1; } Y(int a) {} }",
    );
    // `this` can select a static field, also an inherited one.
    accept(
        &library,
        "class X extends Y { X() { super(this.s = 1); } } class Y { static int s; Y(int a) {} }",
    );
    refuse(
        &library,
        &[
            (
                SemanticError,
                "cannot find constructor `Y` with 0 argument(s)",
                &[
                    "class ¦X extends Y {} class Y { Y(int a) {} }",
                    "class X extends Y { ¦X() {} } class Y { Y(int a) {} }",
                    "class X extends Y { X() { ¦super(); } } class Y { Y(int a) {} }",
                ],
            ),
            (
                SemanticError,
                "constructor `Y` has private access in `Y`",
                &["class ¦X extends Y {} class Y { private Y() {} }"],
            ),
            (
                SemanticError,
                "constructor `p.Near` has package access in `p.Near`",
                &["class ¦X extends p.Near {}"],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by constructor `p.Base`",
                &["class X extends p.Base { X() { ¦super(\"\"); } }"],
            ),
            (
                SemanticError,
                "field `a` cannot be referenced before the constructor call returns",
                &[
                    "class X extends Y { X() { super(¦a); } } class Y { int a; Y(int a) {} }",
                    "class X extends Y { X() { super(¦a = 1); } } class Y { int a; Y(int a) {} }",
                    "class X extends Y { X() { super(this.¦a = 1); } } class Y { int a; Y(int a) {} }",
                    "class X extends Y { X() { this(¦a); } X(int b) { super(b); } } class Y { int a; Y(int a) {} }",
                ],
            ),
            (
                SemanticError,
                "method `m` cannot be called before the constructor call returns",
                &[
                    "class X extends Y { X() { super(¦m()); } } class Y { int m() { return 1; } Y(int a) {} }",
                ],
            ),
            (
                SemanticError,
                "`super` cannot be referenced before the constructor call returns",
                &[
                    "class X extends Y { X() { super(¦super.m()); } } class Y { int m() { return 1; } Y(int a) {} }",
                    "class X extends Y { X() { super(¦super.a); } } class Y { int a; Y(int a) {} }",
                ],
            ),
            (
                SemanticError,
                "`this` cannot be referenced before the constructor call returns",
                &["class X extends Y { X() { super(¦this); } } class Y { Y(Object a) {} }"],
            ),
            (
                UnsupportedSemantic,
                "assigning a final field in the arguments of a constructor call is unsupported",
                &[
                    "class X extends Y { final int b; X() { ¦super(b = 1); } } class Y { Y(int a) {} }",
                ],
            ),
            (
                UnsupportedSemantic,
                "constructor call after another statement is unsupported",
                &["class X extends Y { X() { int b = 1; ¦super(b); } } class Y { Y(int a) {} }"],
            ),
        ],
    );
}

#[test]
fn inherited_constants_are_constants_by_their_simple_and_class_names() {
    let (_root, library) = class_files();
    let y = "class Y { static final int K = 5; final int i = 6; static final String S = \"a\"; }";
    for body in [
        "byte f() { byte b = K; b = X.K; return i; }",
        "int f(int a) { switch (a) { case K: return 1; case X.K + 1: return 2; } return super.K + super.i; }",
        "static final int L = K + 1; int f(int a) { switch (a) { case L: } return 1; }",
        "int f(String a) { switch (a) { case S: return 1; case X.S + 1: } return super.S == \"a\" ? 1 : 2; }",
    ] {
        let class = &accept(&library, &format!("class X extends Y {{ {body} }} {y}"))[0];
        let reads = references_of(class);
        assert!(
            !reads.iter().any(|it| it.starts_with("get")),
            "{body}: {reads:?}"
        );
    }
    let base = "class X extends p.Base { byte f() { byte b = K; return b; } }";
    assert!(references_of(&accept(&library, base)[0]).is_empty());
    refuse(
        &library,
        &[
            (
                SemanticError,
                "switch case label must be a constant expression",
                &[
                    "class X extends Y { void f(int a) { switch (a) { case super¦.K: } } } class Y { static final int K = 5; }",
                ],
            ),
            (
                SemanticError,
                "cannot assign `int` to `byte`",
                &[
                    "class X extends Y { void f() { byte b = super¦.K; } } class Y { static final int K = 5; }",
                ],
            ),
        ],
    );
}

/// The flags of each bridge of the class, its name, and the method that it calls.
pub(super) fn bridges(class: &DecodedFullClass) -> Vec<String> {
    const BRIDGE: u16 = 0x1040;
    let mut found = Vec::new();
    for method in &class.methods {
        if method.access_flags & BRIDGE != BRIDGE {
            continue;
        }
        let mut code = method.code.iter();
        let at = code
            .rposition(|it| matches!(it, 0xb6 | 0xb7 | 0xb9))
            .unwrap();
        let index = u16::from_be_bytes([method.code[at + 1], method.code[at + 2]]);
        let (kind, (owner, name, descriptor)) = match method.code[at] {
            0xb6 => ("virtual", class.pool.methodref(index)),
            0xb7 => ("special", class.pool.methodref(index)),
            _ => ("interface", class.pool.interface_methodref(index)),
        };
        let flags = method.access_flags & !BRIDGE;
        found.push(format!(
            "{flags} {}{} -> {kind} {owner}.{name}{descriptor}",
            method.name, method.descriptor
        ));
    }
    found
}

#[test]
fn bridges_call_the_method_with_the_other_descriptor() {
    let (_root, library) = class_files();
    let y = "class Y { Object m(int a, long b) { return null; } }";
    for (program, expected) in [
        (
            format!("class X extends Y {{ protected final String m(int a, long b) {{ return null; }} }} {y}"),
            &["4 m(IJ)Ljava/lang/Object; -> virtual X.m(IJ)Ljava/lang/String;"][..],
        ),
        (
            format!("class X extends Z {{ X m(int a, long b) {{ return null; }} }} class Z extends Y {{ Z m(int a, long b) {{ return null; }} }} {y}"),
            &[
                "0 m(IJ)LZ; -> virtual X.m(IJ)LX;",
                "0 m(IJ)Ljava/lang/Object; -> virtual X.m(IJ)LX;",
            ],
        ),
        (format!("class X extends Y {{ Object m(int a, long b) {{ return null; }} String m(int a, int b) {{ return null; }} }} {y}"), &[]),
        (
            "class X extends g.Text { public void put(String s) {} public String take() { return null; } }".to_owned(),
            &[
                "1 put(Ljava/lang/Object;)V -> virtual X.put(Ljava/lang/String;)V",
                "1 take()Ljava/lang/Object; -> virtual X.take()Ljava/lang/String;",
            ],
        ),
        // The members of a class that is not public can be called by reflection.
        (
            "public class X extends Y { public void own() {} } class Y { Y() {} public Y(int a) {} public int m() { return 1; } public void own() {} public final void last() {} public static void s() {} protected void p() {} }".to_owned(),
            &["1 m()I -> special Y.m()I"],
        ),
        (
            "public abstract class X extends Y { public abstract String own(); } abstract class Y { public int m() { return 1; } public abstract Object own(); public abstract void far(); }".to_owned(),
            &[
                "1 own()Ljava/lang/Object; -> virtual X.own()Ljava/lang/String;",
                "1 m()I -> special Y.m()I",
            ],
        ),
        // The public class between the two has the bridge.
        ("public class X extends p.Z {} | package p; public class Z extends Y {} class Y { public int m() { return 1; } }".to_owned(), &[]),
        // The class that declares `m` overrides it in spite of the package between them.
        (
            "package p; public class X extends q.Z { public String m() { return null; } } | package q; public class Z extends p.Y {} | package p; public class Y { Object m() { return null; } }".to_owned(),
            &["1 m()Ljava/lang/Object; -> virtual p/X.m()Ljava/lang/String;"],
        ),
    ] {
        assert_eq!(bridges(&accept(&library, &program)[0]), expected, "{program}");
    }
    let program = "class Y { Object m(String a) { return null; } }\nclass X\n    extends Y {\n  String m(String a) { return a; }\n  static int s = 1;\n}";
    let class = &accept(&library, program)[1];
    let names: Vec<_> = class.methods.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["<init>", "m", "m", "<clinit>"]);
    let bridge = method(class, "m", "(Ljava/lang/String;)Ljava/lang/Object;");
    assert_eq!(bridge.lines, Some(vec![(0, 2)]));
}

#[test]
fn class_files_without_a_needed_bridge_are_refused() {
    const OBJECT: &str = "()Ljava/lang/Object;";
    const STRING: &str = "()Ljava/lang/String;";
    let interface = ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "p/Made");
    let root = Root::with(&[
        interface.method(PUBLIC | ABSTRACT, "make", OBJECT),
        ClassSpec::new(PUBLIC, "p/Old")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "make", OBJECT),
        ClassSpec::new(PUBLIC, "p/New")
            .extends("p/Old")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "make", STRING),
        ClassSpec::new(PUBLIC, "p/Bridged")
            .extends("p/New")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC | SYNTHETIC, "make", OBJECT)
            .passes_on(STRING),
        // What the synthetic method does is not known.
        ClassSpec::new(PUBLIC, "p/Unread")
            .extends("p/Old")
            .method(PUBLIC, "make", STRING)
            .method(PUBLIC | SYNTHETIC, "make", OBJECT)
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "p/Above")
            .extends("p/New")
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "p/Text")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "make", STRING),
        ClassSpec::new(PUBLIC | ABSTRACT, "p/Late")
            .extends("p/Text")
            .implements(&["p/Made"])
            .method(PUBLIC, "<init>", "()V"),
    ]);
    let library = root.library(&["d"]);
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                "inheriting the method `make` that overrides that of `p.Old` without a bridge is unsupported",
                &["class ¦X extends p.New {}", "class ¦X extends p.Unread {}"],
            ),
            (
                UnsupportedSemantic,
                "inheriting the method `make` that overrides that of `p.Made` without a bridge is unsupported",
                &[
                    "class ¦X extends p.Late {}",
                    // No check of the source class sees the interface.
                    "class ¦X extends p.Late {} | package p; public class Text { public String make() { return null; } }",
                ],
            ),
        ],
    );
    accept(
        &library,
        "class X extends p.Bridged {} class Y extends X {}",
    );
    // The source class between the two class files gets the bridge.
    let between = "class X extends p.Above {} | package p; public class New extends Old { public String make() { return null; } }";
    let class = &accept(&library, between)[1];
    assert_ne!(method(class, "make", OBJECT).access_flags & SYNTHETIC, 0);
    for own in [
        "class X extends p.New { public String make() { return null; } } class Y extends X {}",
        "abstract class X extends p.New { public abstract String make(); }",
    ] {
        let class = &accept(&library, own)[0];
        assert_ne!(method(class, "make", OBJECT).access_flags & SYNTHETIC, 0);
    }
}

#[test]
fn types_follow_the_superclasses() {
    let (_root, library) = class_files();
    let family = "class Y {} class A extends Y {} class B extends Y {} class C extends A {} class E extends RuntimeException {} class T extends Thread {} class G extends g.Cat {} class H extends g.Dog {}";
    let compile_body = |body: &str| compile(&library, &[&format!("class X {{ {body} }} {family}")]);
    for (body, expected) in [
        ("Y f(C c) { return c; }", true),
        ("Object[] f(C[] c) { A[] a = c; return a; }", true),
        ("Runnable f(T t) { return t; }", true),
        ("C f(Y y) { return (C) y; }", true),
        ("boolean f(A a, C c) { return a == c; }", true),
        ("boolean f(A a, B b) { return a == b; }", false),
        ("B f(A a) { return (B) a; }", false),
        ("B f(A a) { return a; }", false),
        ("boolean f(C[] c) { return c instanceof A[]; }", true),
        ("Y f(boolean b, C c, B d) { return b ? c : d; }", true),
        ("A f(boolean b, C c, B d) { return b ? c : d; }", false),
        (
            "Y[][] f(boolean b, C[][] c, B[][] d) { return b ? c : d; }",
            true,
        ),
        (
            "Object f(boolean b, C[] c, B[][] d) { return b ? c : d; }",
            true,
        ),
        (
            "Object f(boolean b, E e, Error r) { return b ? e : r; }",
            true,
        ),
        (
            "Object f(boolean b, A a, String s) { return b ? a : s; }",
            true,
        ),
        ("void g(Y y) {} void g(A a) {} void f(C c) { g(c); }", true),
        (
            "void g(Y y, A a) {} void g(A a, Y y) {} void f(C c) { g(c, c); }",
            false,
        ),
    ] {
        let found = compile_body(body);
        let is_refused = matches!(&found, Err(CompileError::Source(error)) if error.diagnostic.code == SemanticError);
        assert_eq!(
            (found.is_ok(), is_refused),
            (expected, !expected),
            "{body}: {:?}",
            found.err()
        );
    }
    for body in [
        "Object f(boolean b, G g, H h) { return (Object) (b ? g : h); }",
        "Object f(boolean b, g.Text t, g.Raw r) { return (Object) (b ? t : r); }",
        "Object f(boolean b, E e, String s) { return (Object) (b ? e : s); }",
        "Object f(boolean b, G e, int[] s) { return (Object) (b ? e : s); }",
    ] {
        accept(&library, &format!("class X {{ {body} }} {family}"));
    }
    // No subclass of a final class can implement the interface.
    refuse(
        &library,
        &[(
            SemanticError,
            "incompatible types: `Runnable` cannot be converted to `X`",
            &["final class X { X f(Runnable r) { return (X) ¦r; } }"],
        )],
    );
}

#[test]
fn an_import_through_a_subclass_gives_the_class_to_extend() {
    let nest = |outer: &str, class: ClassSpec| {
        nest_in(outer, class, PUBLIC | STATIC, "In").method(PUBLIC, "<init>", "()V")
    };
    let root = Root::with(&[
        nest_in(
            "q/Nests",
            ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "q/Nests"),
            PUBLIC | STATIC,
            "In",
        ),
        nest("q/Nests", ClassSpec::new(PUBLIC, "q/Nests$In")),
        ClassSpec::new(PUBLIC, "q/Heir")
            .extends("b/B")
            .implements(&["q/Nests"])
            .method(PUBLIC, "<init>", "()V"),
        ClassSpec::new(PUBLIC, "q/Apart")
            .implements(&["q/Nests"])
            .method(PUBLIC, "<init>", "()V"),
        nest("q/Own", ClassSpec::new(PUBLIC, "q/Own").extends("b/B")),
        nest("q/Own", ClassSpec::new(PUBLIC, "q/Own$In")),
    ]);
    let library = root.library(&["d"]);
    for (program, expected) in [
        (
            "package b; import static q.Heir.In; public class B extends In {} | package b; public class In {}",
            "q/Nests$In",
        ),
        (
            "package b; import static q.Heir.*; public class B extends In {}",
            "q/Nests$In",
        ),
        // The importing class has a subclass that the source declares.
        (
            "package b; import static b.Util.*; public class B extends Thread {} | package b; public class Util extends B {}",
            "java/lang/Thread",
        ),
        // The qualified name of the first clause is searched in the import on demand.
        (
            "package b; import static b.B.*; public class A extends q.Apart {} | package b; import static b.A.In; public class B extends In {} | package b; public class In {}",
            "q/Nests$In",
        ),
        (
            "package b; import static b.B.*; public class A extends q.Apart {} | package b; import static b.A.In; public class B extends In {} | package b; public class In extends B {}",
            "q/Nests$In",
        ),
        (
            "package b; import static b.B.*; public class A extends q.Apart {} | package b; import static b.A.In; public class B extends In {}",
            "q/Nests$In",
        ),
        // The class file between the two source classes qualifies the name.
        (
            "package b; import static b.Util.*; public class B extends Thread {} | package b; public class Util extends q.Own.In {}",
            "java/lang/Thread",
        ),
    ] {
        let mut files = sources(program);
        for _ in 0..files.len() {
            files.rotate_left(1);
            let program = files.join(" | ");
            let classes = accept(&library, &program);
            let class = classes.iter().find(|it| it.this_class == "b/B").unwrap();
            assert_eq!(class.super_class, expected, "{program}");
        }
    }
    // Each of the two classes would have to extend the class that the other one inherits.
    let message = "the supertypes of `b.B` depend on imports between classes whose supertypes need each other, which is unsupported";
    let row = "package b; import static b.A.In; public class B extends ¦In { static int In; } | package b; import static b.B.In; public class A extends In { static int In; } | package b; public class In extends q.Apart {}";
    refuse(&library, &[(UnsupportedSemantic, message, &[row])]);
    refuse(
        &library,
        &[
            (
                SemanticError,
                "class `b.B` depends on itself through its supertypes",
                &[
                    "package b; import static q.Own.In; public class B extends ¦In implements Runnable {} | package b; public class In {}",
                ],
            ),
            (
                SemanticError,
                "class `b.Util` depends on itself through its supertypes",
                &[
                    "package b; import static b.Util.*; public class B extends Thread {} | package b; public class Util extends ¦V {} | package b; public class V extends Util {}",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `Zed`",
                // The class `A` is needed after an import whose class is not certain, so its error
                // is not the first one.
                &[
                    "package b; import static b.A.In; public class B extends In.M {} | package b; public class Z extends ¦Zed {} | package b; public class A extends None { public static class In extends Thread { public static class M {} } }",
                ],
            ),
            (
                SemanticError,
                "cannot find symbol `None`",
                &[
                    "package b; import static b.Util.*; public class B extends Thread {} | package b; public class Util extends ¦None {}",
                ],
            ),
        ],
    );
}

#[test]
fn superclasses_do_not_depend_on_the_order_of_the_files() {
    let class = |name: &str| ClassSpec::new(PUBLIC, name).method(PUBLIC, "<init>", "()V");
    let nested = |outer: &str, name: &str, superclass: &str| {
        let inner = class(&format!("{outer}${name}")).extends(superclass);
        [class(outer), inner].map(|it| nest_in(outer, it, PUBLIC | STATIC, name))
    };
    let object = "java/lang/Object";
    let root = Root::with(
        &[
            nested("p/K", "r", "t/R"),
            nested("t/R", "K", object),
            nested("r/K", "p", "t/P"),
            nested("t/P", "K", object),
        ]
        .concat(),
    );
    let library = root.library(&["d"]);
    // The superclass of each class can give the other one a class that obscures the package
    // in its clause.
    let source = |class: &str, other: &str, superclass: &str| {
        format!(
            "package b; import static b.{other}.*; public class {class} extends {superclass} {{}}"
        )
    };
    let [a, b] = [source("A", "B", "p.K"), source("B", "A", "r.K")];
    for (class, first, second) in [("A", &a, &b), ("B", &b, &a)] {
        let message = format!(
            "the supertypes of `b.{class}` depend on imports between classes whose supertypes need each other, which is unsupported"
        );
        let program = format!("{} | {second}", first.replace("extends ", "extends ¦"));
        refuse(&library, &[(UnsupportedSemantic, &message, &[&program])]);
    }
    // The clause of `C` waits longer than those of `A` and `B`, which are still checked at the end.
    let program = "package b; import static b.B.*; public class A extends ¦p.K { public interface J {} } | package b; import static b.A.*; public class B extends r.K {} | package b; import static b.D.*; public class C extends p.K implements A.J {} | package b; public class D extends C {}";
    let message = "the supertypes of `b.A` depend on imports between classes whose supertypes need each other, which is unsupported";
    refuse(&library, &[(UnsupportedSemantic, message, &[program])]);
    // At the end, `p` in the clause of `A` is the class `t.P`, whose member `K` has no member `r`.
    let program = [source("A", "B", "p.K.¦r"), source("B", "A", "r.K")].join(" | ");
    let message = "cannot find symbol `r`";
    refuse(&library, &[(SemanticError, message, &[&program])]);
    // Another name in the clauses, whose class is certain, does not make `r` certain.
    let files = [
        source("B", "A", "r.K implements I"),
        source("A", "C", "p.K"),
        "package b; public class C extends Thread {}".to_owned(),
        "package b; public interface I {}".to_owned(),
    ];
    let classes = accept(&library, &files.join(" | "));
    let found = classes.iter().find(|it| it.this_class == "b/B").unwrap();
    assert_eq!(found.super_class, "t/R$K");

    // `r.R` gives the clause of `B` another meaning than the class `In` of the package
    // `K`, whose superclass is missing.
    let root = Root::with(
        &[
            nested("r/R", "K", "t/R").to_vec(),
            nested("t/R", "In", object).to_vec(),
            vec![class("K/In").extends("m/Missing")],
        ]
        .concat(),
    );
    let library = root.library(&["d"]);
    let [a, b] = [source("A", "C", "r.R"), source("B", "A", "K.In")];
    let c = "package b; public class C extends Thread {}".to_owned();
    for files in [[&b, &a, &c], [&c, &a, &b], [&a, &c, &b]] {
        let program = files.map(String::as_str).join(" | ");
        let classes = accept(&library, &program);
        let class = classes.iter().find(|it| it.this_class == "b/B").unwrap();
        assert_eq!(class.super_class, "t/R$In", "{program}");
    }
    // The import needs the missing class, whose failure does not wait for the class `Z`.
    let files = [
        "package b; import static b.U.In; public class B extends In {}",
        "package b; public class Z extends Zed {}",
        "package b; public class U extends K.In {}",
    ];
    let CompileError::Library(error) = compile(&library, &files).unwrap_err() else {
        panic!("{files:?}");
    };
    assert_eq!(error.reason, "m/Missing: the class is missing");
    // The import of `B` meets the error of `A` before the missing class, so `B` waits.
    let program = "package b; import static b.U.*; public class B extends Thread {} | package b; public class U extends A implements I {} | package b; public class A extends ¦None {} | package b; public interface I extends K.In.J {}";
    let message = "cannot find symbol `None`";
    refuse(&library, &[(SemanticError, message, &[program])]);
}

#[test]
fn a_source_class_is_no_supertype_of_the_jdk() {
    let mut classes = standard_classes();
    classes.push(ClassSpec::new(PUBLIC, "java/lang/Event").extends("hidden/Event"));
    classes.push(ClassSpec::new(PUBLIC, "hidden/Event").method(PUBLIC, "<init>", "()V"));
    let program = "import static java.lang.Event.*; class A extends Thread {} | package hidden; public class Event extends Thread {}";
    accept(&library_of(&classes), program);
}

#[test]
fn a_source_method_can_use_a_source_class_in_a_hidden_package_of_the_jdk() {
    let mut classes = standard_classes();
    classes.push(ClassSpec::new(PUBLIC, "hidden/Event"));
    let program = "package hidden; class A { void f(Own o) { o.take(o); } } class Own { Own take(Own o) { return o; } }";
    assert_eq!(
        references_of(&accept(&library_of(&classes), program)[0]),
        ["virtual hidden/Own.take:(Lhidden/Own;)Lhidden/Own;"]
    );
}

#[test]
fn a_source_class_encloses_no_class_of_the_jdk() {
    let inner = |class| nest_in("hidden/Outer", class, PUBLIC, "In");
    let mut classes = standard_classes();
    classes.push(ClassSpec::new(PUBLIC, "java/lang/Event").extends("hidden/Outer$In"));
    classes.push(
        inner(ClassSpec::new(PUBLIC, "hidden/Outer"))
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
    );
    classes.push(
        inner(ClassSpec::new(PUBLIC, "hidden/Outer$In"))
            .method(PUBLIC, "get", "()Ljava/lang/Object;")
            .signed("()TT;"),
    );
    let program = "class A { Object f(Event event) { return event.get(); } } | package hidden; public class Outer { }";
    accept(&library_of(&classes), program);
}

#[test]
fn generic_methods_of_library_superclasses_are_inherited_once() {
    const PICK: &str = "(Ljava/lang/Object;)Ljava/lang/Object;";
    let open = |name| ClassSpec::new(0, name).method(PUBLIC, "<init>", "()V");
    let pick = |class: ClassSpec, flags| {
        class
            .method(flags, "pick", PICK)
            .signed("<T:Ljava/lang/Object;>(TT;)TT;")
    };
    let sink = |name, extended: &[&str], signature, flags| {
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name)
            .implements(extended)
            .signed(signature)
            .method(PUBLIC | flags, "accept", "(Ljava/lang/Object;)V")
            .signed("(TT;)V")
    };
    let base = |name, interface: &str, signature| {
        ClassSpec::new(PUBLIC | ABSTRACT, name)
            .implements(&[interface])
            .signed(signature)
            .method(PUBLIC, "<init>", "()V")
    };
    let root = Root::with(&[
        pick(open("p/First"), PUBLIC),
        pick(open("p/Second").extends("p/First"), PUBLIC),
        pick(open("p/Last").extends("p/First"), PUBLIC | FINAL),
        sink(
            "r/Sink",
            &[],
            "<T:Ljava/lang/Object;>Ljava/lang/Object;",
            ABSTRACT,
        ),
        sink(
            "r/Quiet",
            &["r/Sink"],
            "<T:Ljava/lang/Object;>Ljava/lang/Object;Lr/Sink<TT;>;",
            0,
        ),
        sink(
            "r/Loud",
            &["r/Quiet"],
            "<T:Ljava/lang/Object;>Ljava/lang/Object;Lr/Quiet<TT;>;",
            ABSTRACT,
        ),
        base(
            "r/Done",
            "r/Quiet",
            "Ljava/lang/Object;Lr/Quiet<Ljava/lang/String;>;",
        ),
        base(
            "r/Open",
            "r/Loud",
            "Ljava/lang/Object;Lr/Loud<Ljava/lang/String;>;",
        ),
    ]);
    let library = root.library(&["d"]);
    for (superclass, expected) in [("Second", 1), ("Last", 0)] {
        let program = format!("package p; public class X extends {superclass} {{}}");
        let class = &accept(&library, &program)[0];
        let bridges = class.methods.iter().filter(|it| it.name == "pick");
        assert_eq!(bridges.count(), expected, "{superclass}");
    }
    accept(&library, "class X extends r.Done {}");
    refuse(
        &library,
        &[(
            SemanticError,
            "class `X` does not implement the abstract method `accept` of `r.Loud`",
            &["class ¦X extends r.Open {}"],
        )],
    );
}

#[test]
fn a_bridge_replaces_no_other_method() {
    const PUT: &str = "(Ljava/lang/Object;)V";
    let open = |name, superclass, signature: &str| {
        let class = ClassSpec::new(PUBLIC, name).extends(superclass);
        class.signed(signature).method(PUBLIC, "<init>", "()V")
    };
    let text_box = "Lq/Box<Ljava/lang/String;>;";
    let root = Root::with(&[
        open(
            "q/Box",
            "java/lang/Object",
            "<T:Ljava/lang/Object;>Ljava/lang/Object;",
        )
        .method(0, "put", PUT)
        .signed("(TT;)V"),
        open(
            "p/Mid",
            "q/Box",
            &format!("<U:Ljava/lang/Object;>{text_box}"),
        )
        .method(PUBLIC, "put", PUT)
        .signed("(TU;)V"),
        open("p/Duo", "p/Mid", "Lp/Mid<Ljava/lang/Integer;>;"),
        open("p/Low", "q/Box", text_box).method(PUBLIC, "put", PUT),
    ]);
    let library = root.library(&["d"]);
    accept(
        &library,
        "class X extends p.Duo { public void put(Integer i) {} public void put(String s) {} }",
    );
    refuse(
        &library,
        &[(
            SemanticError,
            "`put` overrides a method with the erased parameters of another one",
            &[
                "package q; public class X extends p.Duo { public void ¦put(String s) {} public void put(Integer i) {} }",
                "package q; public class X extends p.Low { public void ¦put(String s) {} }",
                // `Box.put` is accessible here and takes a `String`.
                "package q; public class X extends p.Duo { public void ¦put(Integer i) {} }",
            ],
        )],
    );
}

#[test]
fn abstract_classes_and_methods_have_their_flags_and_no_code() {
    let (_root, library) = class_files();
    let classes = accept(
        &library,
        "public abstract class X { public abstract void a(); protected abstract int b(int i, long[] j); abstract String c(); void d() { a(); } }",
    );
    let class = &classes[0];
    // Without ACC_FINAL, and with ACC_SUPER.
    assert_eq!(class.access_flags, PUBLIC | ABSTRACT | 0x0020);
    for (name, descriptor, flags) in [
        ("a", "()V", PUBLIC | ABSTRACT),
        ("b", "(I[J)I", PROTECTED | ABSTRACT),
        ("c", "()Ljava/lang/String;", ABSTRACT),
    ] {
        let method = method(class, name, descriptor);
        assert_eq!(method.access_flags, flags, "{name}");
        assert!(method.code.is_empty(), "{name}");
    }
    assert!(!method(class, "d", "()V").code.is_empty());
}

#[test]
fn abstract_methods_need_an_implementation() {
    let (_root, library) = class_files();
    for program in [
        "abstract class Y { void m() {} } abstract class X extends Y { abstract void m(); } class Z extends X { void m() {} }",
        "abstract class X extends p.Task {} class Y extends X { public void run() {} protected Object step() { return null; } }",
        "abstract class Y { static int n() { return 1; } } class X { int i = Y.n(); Y[] a = new Y[2]; }",
    ] {
        accept(&library, program);
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "class `X` does not implement the abstract method `m` of `Y`",
                &[
                    "abstract class Y { abstract void m(); } class ¦X extends Y {}",
                    "abstract class Y { abstract void m(); } class ¦X extends Y { void m(int i) {} }",
                    "class Z { void m() {} } abstract class Y extends Z { abstract void m(); } class ¦X extends Y {}",
                    "abstract class Y { abstract void m(); } abstract class Z extends Y {} class ¦X extends Z {}",
                ],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `m` of `a.Y`",
                &[
                    "package b; class ¦X extends a.Y { void m() {} } | package a; public abstract class Y { abstract void m(); }",
                ],
            ),
            // `Z.m` overrides no method of another package.
            (
                SemanticError,
                "class `X` does not implement the abstract method `m` of `a.Y`",
                &[
                    "package a; public class ¦X extends b.Z {} | package b; public abstract class Z extends a.Y { public void m() {} } | package a; public abstract class Y { abstract void m(); }",
                ],
            ),
            (
                SemanticError,
                "`Y` is abstract and cannot be instantiated",
                &["abstract class Y { static Y y = new ¦Y(); }"],
            ),
            (
                SemanticError,
                "abstract method `m` cannot be called through `super`",
                &[
                    "abstract class Y { abstract void m(); } class X extends Y { void m() { super.¦m(); } }",
                ],
            ),
            (
                SemanticError,
                "method `m` has weaker access than the method of `Y`",
                &[
                    "class Y { public void m() {} } abstract class X extends Y { abstract void ¦m(); }",
                ],
            ),
            (
                SemanticError,
                "method `m` cannot override the final method of `Y`",
                &[
                    "class Y { final void m() {} } abstract class X extends Y { abstract void ¦m(); }",
                ],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `final`",
                &["abstract ¦final class X {}", "final ¦abstract class X {}"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `private`",
                &["abstract class X { ¦private abstract void m(); }"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `static`",
                &["abstract class X { abstract ¦static void m(); }"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `final`",
                &["abstract class X { ¦final abstract void m(); }"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `native`",
                &["abstract class X { abstract ¦native void m(); }"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `synchronized`",
                &["abstract class X { abstract ¦synchronized void m(); }"],
            ),
            (
                ParseError,
                "illegal combination of modifiers: `abstract` and `strictfp`",
                &["abstract class X { abstract ¦strictfp void m(); }"],
            ),
            (
                ParseError,
                "abstract methods cannot have a body",
                &["abstract class X { ¦abstract void m() {} }"],
            ),
            (
                ParseError,
                "native methods cannot have a body",
                &["class X { static ¦native void m() {} }"],
            ),
            (
                ParseError,
                "missing method body, or declare `abstract` or `native`",
                &["abstract class X { void ¦m(); }"],
            ),
            (
                ParseError,
                "abstract method is not allowed in a non-abstract class",
                &["class X { ¦abstract void m(); }"],
            ),
            (
                ParseError,
                "modifier `abstract` not allowed on constructor",
                &["abstract class X { ¦abstract X(); }"],
            ),
        ],
    );
}
