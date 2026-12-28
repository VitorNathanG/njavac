use super::class_path::compile;
use super::inheritance::{accept, bridges, method, refuse};
use super::library_rules::references_of;
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic, UnsupportedSyntax};
use crate::library::Library;
use crate::test_library::class_files::{Root, nest_in};
use crate::test_library::{
    ABSTRACT, ClassSpec, Code, FINAL, INTERFACE, PRIVATE, PUBLIC, STATIC, SYNTHETIC, Value,
};

const VOID: &str = "()V";
const OBJECT: &str = "()Ljava/lang/Object;";
const STRING: &str = "()Ljava/lang/String;";
const PUT_OBJECT: &str = "(Ljava/lang/Object;)Ljava/lang/String;";
const PUT_STRING: &str = "(Ljava/lang/String;)Ljava/lang/String;";
const PUT_TEXT: &str = "(Ljava/lang/CharSequence;)Ljava/lang/String;";

fn interface(name: &str) -> ClassSpec {
    ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name)
}

fn open(name: &str) -> ClassSpec {
    ClassSpec::new(PUBLIC, name).method(PUBLIC, "<init>", VOID)
}

/// Interfaces and classes in the package `l`.
fn class_files() -> (Root, Library) {
    const DECLARED: u16 = PUBLIC | ABSTRACT;
    let constant = PUBLIC | STATIC | FINAL;
    let generic = "<T:Ljava/lang/Object;>Ljava/lang/Object;";
    let one = |name: &str, descriptor| interface(name).method(DECLARED, "m", descriptor);
    let default = |name: &str, descriptor| interface(name).method(PUBLIC, "m", descriptor);
    let root = Root::with(&[
        one("l/Void", VOID),
        one("l/Obj", OBJECT),
        one("l/Str", STRING),
        one("l/Int", "()I"),
        one("l/Narrow", STRING).implements(&["l/Obj"]),
        default("l/Default", VOID),
        default("l/Other", VOID),
        default("l/Again", VOID).implements(&["l/Default"]),
        default("l/DefaultObj", OBJECT),
        interface("l/Left").implements(&["l/Default"]),
        interface("l/Right").implements(&["l/Default"]),
        default("l/Bridged", STRING)
            .implements(&["l/Obj"])
            .method(PUBLIC | SYNTHETIC, "m", OBJECT)
            .passes_on(STRING),
        interface("l/Secret").method(PRIVATE, "m", VOID),
        interface("l/NarrowBridged")
            .implements(&["l/Obj"])
            .method(DECLARED, "m", STRING)
            .method(PUBLIC | SYNTHETIC, "m", OBJECT)
            .passes_on(STRING),
        one("l/Task", "()Ljava/lang/Runnable;"),
        ClassSpec::new(PUBLIC, "l/Mixed")
            .method(PUBLIC, "<init>", VOID)
            .method(0, "m", STRING)
            .method(SYNTHETIC, "m", OBJECT),
        nest_in("l/Outer", interface("l/Outer"), PUBLIC | STATIC, "In"),
        nest_in("l/Outer", open("l/Outer$In"), PUBLIC | STATIC, "In"),
        default("l/Unbridged", STRING).implements(&["l/Obj"]),
        // A public class has a bridge for a method of a superclass that is not public.
        ClassSpec::new(0, "l/Inner")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "size", "()I"),
        open("l/Sized")
            .extends("l/Inner")
            .implements(&["l/Left"])
            .method(PRIVATE, "size", "(I)I")
            .method(PUBLIC | SYNTHETIC, "size", "()I")
            .code(Code {
                loads: vec![0x2a],
                opcode: 0xb7,
                is_of_interface: false,
                target: ["l/Inner", "size", "()I"].map(str::to_owned),
                end: vec![0xac],
            }),
        // Exceptions.
        ClassSpec::new(PUBLIC, "l/Failure").extends("java/lang/Exception"),
        ClassSpec::new(PUBLIC, "l/Fault").extends("java/lang/Exception"),
        one("l/Fails", VOID).throws(&["l/Failure"]),
        one("l/Faults", VOID).throws(&["l/Fault"]),
        one("l/Throws", VOID).throws(&["java/lang/Exception"]),
        open("l/Failing")
            .method(PUBLIC, "m", VOID)
            .throws(&["l/Failure"]),
        open("l/Unchecked")
            .method(PUBLIC, "m", VOID)
            .throws(&["java/lang/RuntimeException"]),
        // Methods of `Object`.
        interface("l/Copy").method(DECLARED, "clone", OBJECT),
        interface("l/CopyTo").method(DECLARED, "clone", "(I)Ljava/lang/Object;"),
        interface("l/End").method(DECLARED, "finalize", VOID),
        interface("l/Wait").method(DECLARED, "wait0", "(J)V"),
        // Fields.
        interface("l/One")
            .field(constant, "F", "I")
            .constant(Value::Int(1)),
        interface("l/Two")
            .field(constant, "F", "I")
            .constant(Value::Int(2))
            .field(constant, "G", "I"),
        interface("l/OneMore").implements(&["l/One"]),
        // Type parameters.
        interface("l/Sink")
            .signed(generic)
            .method(DECLARED, "put", PUT_OBJECT)
            .signed("(TT;)Ljava/lang/String;"),
        interface("l/Strings")
            .implements(&["l/Sink"])
            .signed("Ljava/lang/Object;Ll/Sink<Ljava/lang/String;>;"),
        interface("l/Texts")
            .implements(&["l/Sink"])
            .signed("Ljava/lang/Object;Ll/Sink<Ljava/lang/CharSequence;>;"),
        interface("l/RawSink").implements(&["l/Sink"]),
        interface("l/MoreStrings").implements(&["l/Strings"]),
        ClassSpec::new(PUBLIC, "l/Base")
            .signed(generic)
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "get", OBJECT)
            .signed("()TT;")
            .method(PUBLIC, "put", PUT_OBJECT)
            .signed("(TT;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "l/Names")
            .extends("l/Base")
            .signed("Ll/Base<Ljava/lang/String;>;")
            .method(PUBLIC, "<init>", VOID),
        interface("l/Named").method(DECLARED, "get", STRING),
        ClassSpec::new(PUBLIC, "l/TextBase")
            .extends("l/Base")
            .signed("Ll/Base<Ljava/lang/CharSequence;>;")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", PUT_TEXT)
            .method(PUBLIC | SYNTHETIC, "put", PUT_OBJECT)
            .passes_on(PUT_TEXT),
        ClassSpec::new(PUBLIC, "l/TextBaseWithString")
            .extends("l/Base")
            .signed("Ll/Base<Ljava/lang/CharSequence;>;")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", PUT_TEXT)
            .method(PUBLIC, "put", PUT_STRING)
            .method(PUBLIC | SYNTHETIC, "put", PUT_OBJECT)
            .passes_on(PUT_TEXT),
        interface("l/Quiet")
            .signed(generic)
            .method(PUBLIC, "put", PUT_OBJECT)
            .signed("(TT;)Ljava/lang/String;"),
        interface("l/QuietStrings")
            .implements(&["l/Quiet"])
            .signed("Ljava/lang/Object;Ll/Quiet<Ljava/lang/String;>;"),
        interface("l/Generic")
            .method(DECLARED, "put", PUT_OBJECT)
            .signed("<U:Ljava/lang/Object;>(TU;)Ljava/lang/String;"),
        one("l/ToStrings", "()Ll/Sink;").signed("()Ll/Sink<Ljava/lang/String;>;"),
        one("l/ToTexts", "()Ll/Sink;").signed("()Ll/Sink<Ljava/lang/CharSequence;>;"),
        open("l/MakesStrings")
            .method(PUBLIC, "m", "()Ll/Sink;")
            .signed("()Ll/Sink<Ljava/lang/String;>;"),
        ClassSpec::new(PUBLIC, "l/Numbers")
            .extends("l/Base")
            .signed("<T:Ljava/lang/Number;>Ll/Base<TT;>;")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", "(Ljava/lang/Number;)Ljava/lang/String;")
            .signed("(TT;)Ljava/lang/String;")
            .method(PUBLIC | SYNTHETIC, "put", PUT_OBJECT)
            .passes_on("(Ljava/lang/Number;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "l/NumbersOnly")
            .extends("l/Numbers")
            .signed("Ll/Numbers<Ljava/lang/Number;>;")
            .method(PUBLIC, "<init>", VOID),
        interface("l/PutsNumber").method(DECLARED, "put", "(Ljava/lang/Number;)Ljava/lang/String;"),
        // Methods with type parameters of their own.
        interface("l/Same")
            .method(DECLARED, "same", "(Ljava/lang/Object;)Ljava/lang/Object;")
            .signed("<U:Ljava/lang/Object;>(TU;)TU;"),
        ClassSpec::new(PUBLIC, "l/WithValue")
            .signed(generic)
            .method(PUBLIC, "<init>", VOID)
            .method(
                PUBLIC,
                "put",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/String;",
            )
            .signed("<U:Ljava/lang/Object;>(TT;TU;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "l/WithString")
            .extends("l/WithValue")
            .signed("Ll/WithValue<Ljava/lang/String;>;")
            .method(PUBLIC, "<init>", VOID),
        interface("l/OfString")
            .method(
                PUBLIC,
                "put",
                "(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;",
            )
            .signed("<U:Ljava/lang/Object;>(Ljava/lang/String;TU;)Ljava/lang/String;"),
        nest_in(
            "l/Outer2",
            ClassSpec::new(PUBLIC, "l/Outer2").signed(generic),
            PUBLIC,
            "In",
        ),
        nest_in(
            "l/Outer2",
            open("l/Outer2$In")
                .method(PUBLIC, "put", PUT_OBJECT)
                .signed("(TT;)Ljava/lang/String;"),
            PUBLIC,
            "In",
        ),
        ClassSpec::new(PUBLIC, "l/OfOuter")
            .extends("l/Outer2$In")
            .signed("Ll/Outer2<Ljava/lang/String;>.In;")
            .method(PUBLIC, "<init>", VOID),
        // An inner class of a raw type is raw, unlike one that is static.
        nest_in(
            "l/Outer2",
            ClassSpec::new(PUBLIC, "l/Outer2$Names")
                .extends("l/Base")
                .signed("Ll/Base<Ljava/lang/String;>;")
                .method(PUBLIC, "<init>", VOID),
            PUBLIC,
            "Names",
        ),
        nest_in(
            "l/Outer2",
            ClassSpec::new(PUBLIC, "l/Outer2$Static")
                .extends("l/Base")
                .signed("Ll/Base<Ljava/lang/String;>;")
                .method(PUBLIC, "<init>", VOID),
            PUBLIC | STATIC,
            "Static",
        ),
        open("l/RawNames").extends("l/Outer2$Names"),
        open("l/StaticNames").extends("l/Outer2$Static"),
        ClassSpec::new(PUBLIC, "l/OuterNames")
            .extends("l/Outer2$Names")
            .signed("Ll/Outer2<Ljava/lang/Integer;>.Names;")
            .method(PUBLIC, "<init>", VOID),
        interface("l/DefaultPut").method(PUBLIC, "put", PUT_STRING),
        // The bound of the type parameter of the method is that of the class.
        interface("l/Keep")
            .signed(generic)
            .method(PUBLIC, "put", PUT_OBJECT)
            .signed("<U::TT;>(TU;)Ljava/lang/String;"),
        interface("l/KeepStrings")
            .implements(&["l/Keep"])
            .signed("Ljava/lang/Object;Ll/Keep<Ljava/lang/String;>;"),
        ClassSpec::new(PUBLIC, "l/KeepBase")
            .signed(generic)
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", PUT_OBJECT)
            .signed("<V:TT;U:TV;>(TU;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "l/KeepNames")
            .extends("l/KeepBase")
            .signed("Ll/KeepBase<Ljava/lang/String;>;")
            .method(PUBLIC, "<init>", VOID),
        interface("l/KeepText")
            .method(PUBLIC, "put", PUT_STRING)
            .signed("<U:Ljava/lang/String;>(TU;)Ljava/lang/String;"),
        interface("l/Makes")
            .signed(generic)
            .method(DECLARED, "m", OBJECT)
            .signed("<U:TT;>()TU;"),
        interface("l/MakesString")
            .implements(&["l/Makes"])
            .signed("Ljava/lang/Object;Ll/Makes<Ljava/lang/String;>;"),
        // A cycle of bounds is malformed.
        interface("l/Cycle")
            .method(DECLARED, "put", PUT_OBJECT)
            .signed("<U:TV;V:TU;>(TU;)Ljava/lang/String;"),
        interface("l/PutsTwo").method(PUBLIC, "put", "(Ljava/lang/String;I)Ljava/lang/String;"),
        interface("l/PutsWith")
            .method(
                DECLARED,
                "put",
                "(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;",
            )
            .signed("<U:Ljava/lang/Object;>(Ljava/lang/String;TU;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "l/PutsWithString")
            .extends("l/WithValue")
            .signed("Ll/WithValue<Ljava/lang/String;>;Ll/PutsWith;")
            .implements(&["l/PutsWith"])
            .method(PUBLIC, "<init>", VOID)
            .method(
                PUBLIC | SYNTHETIC,
                "put",
                "(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;",
            )
            .passes_on("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/String;"),
        // Implementations with known type arguments.
        interface("l/PutsString").method(DECLARED, "put", PUT_STRING),
        interface("l/PutsObject").method(DECLARED, "put", PUT_OBJECT),
        ClassSpec::new(PUBLIC, "p/Words")
            .signed(generic)
            .method(PUBLIC, "<init>", VOID)
            .method(0, "put", PUT_OBJECT)
            .signed("(TT;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "p/Texts")
            .extends("p/Words")
            .signed("Lp/Words<Ljava/lang/CharSequence;>;")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", PUT_TEXT)
            .method(PUBLIC | SYNTHETIC, "put", PUT_OBJECT)
            .passes_on(PUT_TEXT),
        ClassSpec::new(PUBLIC, "q/Hidden")
            .signed(generic)
            .method(PUBLIC, "<init>", VOID)
            .method(0, "put", PUT_OBJECT)
            .signed("(TT;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "q/OwnTexts")
            .extends("q/Hidden")
            .signed("Lq/Hidden<Ljava/lang/CharSequence;>;")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", PUT_STRING)
            .method(0, "put", PUT_TEXT)
            .method(SYNTHETIC, "put", PUT_OBJECT)
            .passes_on(PUT_TEXT),
        ClassSpec::new(PUBLIC, "q/Words")
            .extends("p/Words")
            .signed("Lp/Words<Ljava/lang/String;>;")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "put", PUT_STRING),
        open("l/UsesUnbridged").implements(&["l/Unbridged"]),
        ClassSpec::new(PUBLIC, "l/Closed")
            .signed(generic)
            .method(PUBLIC, "<init>", VOID)
            .method(PRIVATE, "m", "()I"),
        open("l/RawClosed").extends("l/Closed"),
        interface("l/Hiddens")
            .implements(&["l/Sink"])
            .signed("Ljava/lang/Object;Ll/Sink<Ll/Hidden;>;"),
        open("l/Store").method(PUBLIC, "put", "(Ll/Hidden;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC, "l/Bounded").signed("<T::Ll/Hidden;>Ljava/lang/Object;"),
        open("l/Gives")
            .method(PUBLIC, "give", "()Ll/Bounded;")
            .signed("()Ll/Bounded<-Ll/Bounded<*>;>;"),
        interface("l/GivesHidden").method(PUBLIC | ABSTRACT, "give", "()Ll/Hidden;"),
        // Permission and access.
        interface("l/Sealed").permits(&["l/Only"]),
        interface("l/Mine").permits(&["X"]),
        ClassSpec::new(INTERFACE | ABSTRACT, "l/Hidden"),
    ]);
    let library = root.library(&["d"]);
    (root, library)
}

#[test]
fn a_class_lists_its_interfaces_in_order() {
    let (_root, library) = class_files();
    for (program, expected) in [
        (
            "class X implements l.Void, Runnable { public void m() {} public void run() {} }",
            &["l/Void", "java/lang/Runnable"][..],
        ),
        (
            "abstract class X implements Runnable, l.Void {}",
            &["java/lang/Runnable", "l/Void"],
        ),
        // One that a supertype has can be repeated.
        (
            "abstract class X extends Y implements l.Obj, l.Narrow {} abstract class Y implements l.Obj {}",
            &["l/Obj", "l/Narrow"],
        ),
    ] {
        let class = &accept(&library, program)[0];
        assert_eq!(class.interfaces, expected, "{program}");
    }
}

#[test]
fn the_clause_names_interfaces() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`Y` is a class, but an interface is expected",
                &["class X implements ¦Y {} class Y {}"],
            ),
            (
                SemanticError,
                "`Object` is a class, but an interface is expected",
                &["class X implements ¦Object {}"],
            ),
            (
                SemanticError,
                "`Thread` is a class, but an interface is expected",
                &["class X implements ¦Thread {}"],
            ),
            (
                SemanticError,
                "`Runnable` is named twice",
                &["abstract class X implements Runnable, ¦java.lang.Runnable {}"],
            ),
            (
                SemanticError,
                "`Sealed` is sealed and does not permit this type",
                &["class X implements ¦l.Sealed {}"],
            ),
            (
                UnsupportedSemantic,
                "implementing the sealed interface `Mine` is unsupported",
                &["class X implements ¦l.Mine {}"],
            ),
            (
                UnsupportedSemantic,
                "implementing the generic interface `Sink` is unsupported",
                &["abstract class X implements ¦l.Sink {}"],
            ),
            (
                SemanticError,
                "cannot find symbol `l.None`",
                &["class X implements ¦l.None {}"],
            ),
            (
                SemanticError,
                "class `l.Hidden` is not public in its package",
                &["class X implements l.¦Hidden {}"],
            ),
            (
                SemanticError,
                "cannot find symbol `X`",
                &["class X implements l.Void.¦X {}"],
            ),
            (
                SemanticError,
                "class `X` inherits `l.Sink` with different type arguments",
                &[
                    "abstract class ¦X implements l.Strings, l.Texts {}",
                    "abstract class ¦X implements l.Strings, l.Texts { public String put(String s) { return s; } }",
                    "abstract class ¦X implements l.RawSink, l.Strings {}",
                    "abstract class ¦X extends Y implements l.Texts {} abstract class Y implements l.Strings {}",
                ],
            ),
        ],
    );
    accept(
        &library,
        "abstract class X implements l.Strings, l.MoreStrings {}",
    );
    let error = compile(&library, &["class X implements l.Sink<String> {}"]).unwrap_err();
    let error = crate::test_library::source_error(error);
    assert_eq!(error.code, UnsupportedSyntax);
}

#[test]
fn an_import_of_the_own_members_leaves_the_names_of_the_clauses_known() {
    let (_root, library) = class_files();
    for (names, expected) in [
        (
            "Runnable, Cloneable",
            ["java/lang/Runnable", "java/lang/Cloneable"],
        ),
        (
            "Cloneable, Runnable",
            ["java/lang/Cloneable", "java/lang/Runnable"],
        ),
        ("Runnable, l.Void", ["java/lang/Runnable", "l/Void"]),
        ("l.Void, Runnable", ["l/Void", "java/lang/Runnable"]),
    ] {
        let one = format!(
            "package a; import static a.A.*; public abstract class A implements {names} {{}}"
        );
        let two = format!(
            "package a; import static b.B.*; public abstract class A implements {names} {{}} | package b; import static a.A.*; public abstract class B implements {names} {{}}"
        );
        for program in [one, two] {
            for class in accept(&library, &program) {
                assert_eq!(class.interfaces, expected, "{program}");
            }
        }
    }
}

#[test]
fn methods_of_interfaces_are_implemented() {
    let (_root, library) = class_files();
    for program in [
        "class X extends Y implements l.Void {} class Y { public void m() {} }",
        "abstract class X implements l.Void {} class Z extends X { public void m() {} }",
        // A method that the class does not inherit implements nothing.
        "abstract class X extends Y implements l.Void {} class Y { private int m() { return 1; } }",
        "package q; public abstract class X extends p.Y implements l.Void {} | package p; public class Y { int m() { return 1; } }",
        // The inherited abstract method is no implementation.
        "package p; public abstract class X extends Y implements l.Void {} abstract class Y { protected abstract void m(); }",
        "class X extends Y implements l.Copy {} class Y { public Object clone() { return null; } }",
        "class X implements l.Copy { public Object clone() { return null; } }",
        "class X extends l.Failing implements l.Fails, l.Throws {}",
        "class X extends l.Unchecked implements l.Void {}",
        // The erasure of the signature of a method with type parameters.
        "class X implements l.Generic { public String put(Object o) { return null; } }",
        "class X extends Y implements l.Generic {} class Y { public String put(Object o) { return null; } }",
        "class X extends Y implements l.Same {} class Y { public Object same(Object o) { return o; } }",
        // The superclass is not abstract.
        "class X extends l.PutsWithString implements l.One {}",
        "abstract class X implements l.CopyTo {}",
        // `q.Words.put` does not override the method with package access of `p.Words`.
        "abstract class X extends q.Words implements l.PutsObject {}",
        "class X extends Y implements l.Secret {} class Y { void m() {} }",
        "class X extends l.RawClosed implements l.Default {}",
        "abstract class X implements l.ToStrings { public abstract l.Sink m(); }",
        "abstract class X implements l.Narrow, l.Str, l.Obj {}",
        // Conflicts between default methods that something resolves.
        "class X implements l.Default, l.Other { public void m() {} }",
        "class X extends Y implements l.Default, l.Other {} class Y { public void m() {} }",
        "abstract class X extends Y implements l.Default {} abstract class Y { public abstract void m(); }",
        "class X implements l.Left, l.Right {}",
        "class X implements l.Default, l.Again {}",
        "class X implements l.Bridged {}",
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
                    // The `default` method does not implement the one of the superclass.
                    "class ¦X extends Y implements l.Default {} abstract class Y { public abstract void m(); }",
                ],
            ),
            (
                SemanticError,
                "class `X` does not implement the abstract method `m` of `l.Void`",
                &[
                    "class ¦X implements l.Void {}",
                    "class ¦X implements l.Void { public void m(int i) {} }",
                    "class ¦X extends Y {} abstract class Y implements l.Void {}",
                    "class ¦X extends Y implements l.Void {} class Y { private void m() {} }",
                    "package q; public class ¦X extends p.Y implements l.Void {} | package p; public class Y { void m() {} }",
                ],
            ),
            (
                SemanticError,
                "method `m` has weaker access than the method of `l.Void`",
                &[
                    "class X implements l.Void { void ¦m() {} }",
                    "abstract class X implements l.Void { protected abstract void ¦m(); }",
                ],
            ),
            (
                SemanticError,
                "method `m` has another result than the method of `l.Void`",
                &["class X implements l.Void { public int ¦m() { return 1; } }"],
            ),
            (
                SemanticError,
                "method `m` has another result than the method of `l.Str`",
                &["class X implements l.Obj, l.Str { public Object ¦m() { return null; } }"],
            ),
            (
                SemanticError,
                "method `m` is static and cannot hide the instance method of `l.Void`",
                &["abstract class X implements l.Void { public static void ¦m() {} }"],
            ),
            (
                SemanticError,
                "the inherited method `m` of `Y` has weaker access than the method of `l.Void`",
                &[
                    "class ¦X extends Y implements l.Void {} class Y { void m() {} }",
                    "abstract class ¦X extends Y implements l.Void {} class Y { protected void m() {} }",
                ],
            ),
            (
                SemanticError,
                "the inherited method `m` of `Y` has another result than the method of `l.Void`",
                &[
                    "abstract class ¦X extends Y implements l.Void {} class Y { public int m() { return 1; } }",
                ],
            ),
            (
                SemanticError,
                "the inherited method `m` of `Y` is static and cannot hide the instance method of `l.Void`",
                &[
                    "abstract class ¦X extends Y implements l.Void {} class Y { public static void m() {} }",
                ],
            ),
            (
                SemanticError,
                "the inherited method `m` of `l.Failing` throws a checked exception that is not permitted by the method of `l.Void`",
                &["class ¦X extends l.Failing implements l.Void {}"],
            ),
            (
                SemanticError,
                "the inherited method `clone` of `java.lang.Object` has weaker access than the method of `l.Copy`",
                &[
                    "class ¦X implements l.Copy {}",
                    "abstract class ¦X implements l.Copy {}",
                    "abstract class ¦X extends Y implements l.Copy {} class Y {}",
                ],
            ),
            (
                SemanticError,
                "the inherited method `finalize` of `java.lang.Object` has weaker access than the method of `l.End`",
                &["abstract class ¦X implements l.End {}"],
            ),
            (
                SemanticError,
                "the inherited method `m` of `Y` has another result than the method of `l.Str`",
                &[
                    "abstract class ¦X extends Y implements l.Str {} class Y { public Object m() { return null; } }",
                ],
            ),
            (
                SemanticError,
                "the methods `m` of `l.Task` and `l.Str` have incompatible results",
                &["abstract class ¦X implements l.Str, l.Task {}"],
            ),
            (
                SemanticError,
                "the methods `m` of `l.Void` and `Y` have incompatible results",
                &[
                    "abstract class ¦X extends Y implements l.Void {} abstract class Y { public abstract int m(); }",
                ],
            ),
            (
                SemanticError,
                "the inherited method `same` of `Y` has another result than the method of `l.Same`",
                &[
                    "class ¦X extends Y implements l.Same {} class Y { public String same(Object o) { return null; } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting `same` with different generic results from `l.Same` and `Y` is unsupported",
                &[
                    "abstract class ¦X extends Y implements l.Same {} abstract class Y { public abstract String same(Object o); }",
                ],
            ),
            (
                SemanticError,
                "the inherited method `m` of `l.MakesStrings` has another result than the method of `l.ToTexts`",
                &["class ¦X extends l.MakesStrings implements l.ToTexts {}"],
            ),
            (
                SemanticError,
                "the methods `m` of `l.ToTexts` and `l.ToStrings` have incompatible results",
                &["abstract class ¦X implements l.ToStrings, l.ToTexts {}"],
            ),
            (
                SemanticError,
                "the methods `m` of `l.Int` and `l.Void` have incompatible results",
                &["abstract class ¦X implements l.Void, l.Int {}"],
            ),
            (
                SemanticError,
                "class `X` inherits a default method `m` and another one from `l.Other` and `l.Default`",
                &["class ¦X implements l.Default, l.Other {}"],
            ),
            (
                SemanticError,
                "class `X` inherits a default method `m` and another one from `l.Void` and `l.Default`",
                &["abstract class ¦X implements l.Default, l.Void {}"],
            ),
            (
                SemanticError,
                "class `X` inherits a default method `m` and another one from `l.Default` and `l.Void`",
                &[
                    "abstract class ¦X extends Y implements l.Default {} abstract class Y implements l.Void {}",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting the method `m` that overrides that of `l.Obj` without a bridge is unsupported",
                &[
                    "class ¦X implements l.Unbridged {}",
                    "class ¦X extends l.UsesUnbridged implements l.One {}",
                ],
            ),
        ],
    );
}

#[test]
fn a_method_with_the_erased_parameters_of_an_interface_method_must_override_it() {
    let (_root, library) = class_files();
    refuse(
        &library,
        &[
            (
                SemanticError,
                "`put` of `l.TextBase` has the erased parameters of a method of `l.Sink` that it does not override",
                &["abstract class ¦X extends l.TextBase implements l.Strings {}"],
            ),
            (
                SemanticError,
                "`put` of `l.TextBase` has the erased parameters of a method of `l.Quiet` that it does not override",
                &["class ¦X extends l.TextBase implements l.QuietStrings {}"],
            ),
            (
                SemanticError,
                "`put` of `l.TextBaseWithString` has the erased parameters of a method of `l.Sink` that it does not override",
                &["class ¦X extends l.TextBaseWithString implements l.Strings {}"],
            ),
            (
                SemanticError,
                "`put` of `Y` has the erased parameters of a method of `l.Quiet` that it does not override",
                &[
                    "class ¦X extends Y implements l.QuietStrings {} class Y { public String put(Object o) { return null; } }",
                ],
            ),
            // `Y.put` overrides the method with package access through that of `p.Texts`.
            (
                SemanticError,
                "`put` of `Y` has the erased parameters of a method of `l.PutsObject` that it does not override",
                &[
                    "abstract class ¦X extends Y implements l.PutsObject {} class Y extends p.Texts { public String put(CharSequence s) { return null; } }",
                ],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `p.Words` that it does not override",
                &["class X extends p.Texts { public String ¦put(Object o) { return null; } }"],
            ),
            (
                SemanticError,
                "`put` overrides a method with the erased parameters of another one",
                &[
                    "class X extends p.Texts implements l.Strings { public String put(CharSequence s) { return null; } public String ¦put(String s) { return null; } }",
                ],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `l.Keep` that it does not override",
                &[
                    "class X implements l.KeepStrings { public String ¦put(Object o) { return null; } }",
                ],
            ),
            (
                SemanticError,
                "method `m` has another result than the method of `l.Makes`",
                &["class X implements l.MakesString { public Object ¦m() { return null; } }"],
            ),
            (
                UnsupportedSemantic,
                "a type whose methods `put` depend on a mismatch in the class files is unsupported",
                &["class X implements l.Cycle { public String ¦put(Object o) { return null; } }"],
            ),
            (
                SemanticError,
                "`put` of `Y` has the erased parameters of a method of `l.Quiet` that it does not override",
                &[
                    "abstract class ¦X extends Z implements l.QuietStrings {} abstract class Z extends Y implements l.Texts {} class Y { public String put(CharSequence s) { return null; } public String put(String s) { return null; } }",
                    "class ¦X extends Y implements l.Texts, l.QuietStrings {} class Y { public String put(CharSequence s) { return null; } public String put(String s) { return null; } }",
                ],
            ),
            (
                SemanticError,
                "`put` has the erased parameters of a method of `l.Sink` that it does not override",
                &[
                    "class X implements l.Strings { public String put(String s) { return s; } public String ¦put(Object o) { return null; } }",
                ],
            ),
        ],
    );
}

#[test]
fn bridges_have_the_descriptors_of_the_interface_methods() {
    let (_root, library) = class_files();
    let text = "class Y { public String m() { return null; } }";
    for (program, expected) in [
        (
            "class X implements l.Obj { public String m() { return null; } }".to_owned(),
            &["1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/String;"][..],
        ),
        // The package gives access to the class of the parameter.
        (
            "package l; class X extends Store implements Hiddens {}".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> special l/Store.put(Ll/Hidden;)Ljava/lang/String;"],
        ),
        // One bridge for two interfaces, and one for a default method.
        (
            "class X implements l.Obj, l.Narrow, l.DefaultObj { public String m() { return null; } }"
                .to_owned(),
            &["1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/String;"],
        ),
        ("class X implements l.Str { public String m() { return null; } }".to_owned(), &[]),
        // The implementation is inherited, and two interfaces need the same bridge.
        (
            format!("class X extends Y implements l.Narrow, l.DefaultObj {{}} {text}"),
            &["1 m()Ljava/lang/Object; -> special Y.m()Ljava/lang/String;"],
        ),
        (
            format!("class X extends Z implements l.DefaultObj {{}} class Z extends Y {{}} {text}"),
            &["1 m()Ljava/lang/Object; -> special Z.m()Ljava/lang/String;"],
        ),
        // A class above has the bridge.
        (
            format!("class X extends Z implements l.DefaultObj {{}} class Z extends Y implements l.Obj {{}} {text}"),
            &[],
        ),
        ("class X extends l.TextBase implements l.Texts {}".to_owned(), &[]),
        (
            "package p; public class X extends B implements l.Obj {} | package p; public class B extends A { public String m() { return null; } } | package p; public class A { Object m() { return null; } }".to_owned(),
            &[],
        ),
        (
            "class X extends Y implements l.Obj {} class Y implements l.Obj { public String m() { return null; } }".to_owned(),
            &[],
        ),
        // The class overrides the method that the bridge above calls directly.
        (
            format!("class X extends Z {{ public String m() {{ return null; }} }} class Z extends Y implements l.Obj {{}} {text}"),
            &["1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/String;"],
        ),
        // The subclass that implements an abstract method has the bridge.
        (
            "abstract class X extends Y implements l.Obj {} abstract class Y { public abstract String m(); }".to_owned(),
            &[],
        ),
        (
            "class X extends Z { public String m() { return null; } } abstract class Z extends Y implements l.Obj {} abstract class Y { public abstract String m(); }".to_owned(),
            &["1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/String;"],
        ),
        // Type arguments give the parameters.
        (
            "class X implements l.Strings { public String put(String s) { return s; } }".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> virtual X.put(Ljava/lang/String;)Ljava/lang/String;"],
        ),
        (
            "class X extends Y implements l.Strings {} class Y { public String put(String s) { return s; } }".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> special Y.put(Ljava/lang/String;)Ljava/lang/String;"],
        ),
        // The method that has a bridge in its class overrides the one of `l.Base`.
        (
            "class X extends l.NumbersOnly implements l.PutsNumber {}".to_owned(),
            &[],
        ),
        // The type argument of the enclosing class gives the parameter.
        (
            "class X extends l.OfOuter implements l.DefaultPut {}".to_owned(),
            &["1 put(Ljava/lang/String;)Ljava/lang/String; -> special l/OfOuter.put(Ljava/lang/Object;)Ljava/lang/String;"],
        ),
        // Methods with type parameters of their own.
        (
            "class X extends l.WithString implements l.OfString {}".to_owned(),
            &["1 put(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String; -> special l/WithString.put(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/String;"],
        ),
        ("class X extends l.KeepNames implements l.KeepText {}".to_owned(), &[]),
        // The interface has a bridge, which one of another interface could replace.
        (
            "class X extends A implements l.NarrowBridged {} class A { public String m() { return null; } }".to_owned(),
            &["1 m()Ljava/lang/Object; -> special A.m()Ljava/lang/String;"],
        ),
        (
            "class X implements l.KeepStrings { public String put(String s) { return s; } }".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> virtual X.put(Ljava/lang/String;)Ljava/lang/String;"],
        ),
        (
            "class X extends l.RawNames { public String put(String s) { return s; } }".to_owned(),
            &[],
        ),
        (
            "class X extends l.RawNames { public String put(Object o) { return null; } }".to_owned(),
            &[],
        ),
        (
            "class X extends l.StaticNames { public String put(String s) { return s; } }".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> virtual X.put(Ljava/lang/String;)Ljava/lang/String;"],
        ),
        (
            "class X extends l.OuterNames { public String put(String s) { return s; } }".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> virtual X.put(Ljava/lang/String;)Ljava/lang/String;"],
        ),
        (
            "class X implements l.MakesString { public String m() { return null; } }".to_owned(),
            &["1 m()Ljava/lang/Object; -> virtual X.m()Ljava/lang/String;"],
        ),
        // The bridge of the superclass has package access and calls another method.
        (
            "class X extends q.OwnTexts implements l.Strings {}".to_owned(),
            &["1 put(Ljava/lang/Object;)Ljava/lang/String; -> special q/OwnTexts.put(Ljava/lang/String;)Ljava/lang/String;"],
        ),
        // `W.m` overrides the method with package access through that of `Y`, whose bridge
        // calls it.
        (
            "package p; public class X extends q.W implements l.Obj {} | package q; public class W extends p.Y { public String m() { return null; } } | package p; public class Y extends Z { public String m() { return null; } } | package p; public class Z { Object m() { return null; } }".to_owned(),
            &[],
        ),
        (
            "class X extends l.Names implements l.PutsString {}".to_owned(),
            &["1 put(Ljava/lang/String;)Ljava/lang/String; -> special l/Names.put(Ljava/lang/Object;)Ljava/lang/String;"],
        ),
        (
            "class X extends l.Names implements l.Named {}".to_owned(),
            &["1 get()Ljava/lang/String; -> special l/Names.get()Ljava/lang/Object;"],
        ),
    ] {
        let class = &accept(&library, &program)[0];
        assert_eq!(bridges(class), expected, "{program}");
    }
    // The result of the inherited method is cast.
    let class = &accept(&library, "class X extends l.Names implements l.Named {}")[0];
    let code = &method(class, "get", STRING).code;
    let cast = u16::from_be_bytes([code[5], code[6]]);
    assert_eq!((code[4], code[7]), (0xc0, 0xb0));
    assert_eq!(class.pool.class_name(cast), "java/lang/String");
}

#[test]
fn calls_name_the_class_or_the_interface() {
    let (_root, library) = class_files();
    let whole = "abstract class X implements l.Obj, l.Str, Runnable {}";
    for (program, expected) in [
        (
            format!("class C {{ void f(X x) {{ x.m(); x.run(); }} }} {whole}"),
            &[
                "virtual X.m:()Ljava/lang/String;",
                "virtual X.run:()V",
            ][..],
        ),
        (
            format!("class C {{ void f(X x) {{ l.Obj o = x; o.m(); Runnable r = x; r.run(); }} }} {whole}"),
            &[
                "interface l/Obj.m:()Ljava/lang/Object;",
                "interface java/lang/Runnable.run:()V",
            ],
        ),
        // The order of the clause does not select the result.
        (
            "class C { void f(X x) { x.m(); } } abstract class X implements l.Str, l.Obj {}".to_owned(),
            &["virtual X.m:()Ljava/lang/String;"],
        ),
        // An abstract method of the superclass beside a default method.
        (
            "class C { void f(X x) { x.m(); } } abstract class X extends Y implements l.DefaultObj {} abstract class Y { public abstract String m(); }".to_owned(),
            &["virtual X.m:()Ljava/lang/String;"],
        ),
        // Only the default method accepts the arguments, and each class overrides both.
        (
            "class C { void f(X x) { x.m(null, null); } } abstract class X extends Y implements I {} interface I { default void m(String... a) {} } abstract class Y { public abstract void m(String[] a); }".to_owned(),
            &["virtual X.m:([Ljava/lang/String;)V"],
        ),
        (
            "class C implements l.Default { void f() { m(); this.m(); } }".to_owned(),
            &[
                "virtual C.m:()V",
                "virtual C.m:()V",
            ],
        ),
        (
            "class C implements l.Two { int f() { return F + G + l.One.F; } }".to_owned(),
            &["getstatic C.G:I"],
        ),
        // The bridge is public, unlike the other method with its name.
        (
            "class C extends l.Sized { int f() { return size(); } }".to_owned(),
            &["virtual C.size:()I"],
        ),
        // Two superclasses redeclare the method.
        (
            "abstract class C extends Y implements l.Void { void f() { m(); } } abstract class Y extends Z { public abstract void m(); } abstract class Z { public abstract void m(); }".to_owned(),
            &["virtual C.m:()V"],
        ),
    ] {
        let class = &accept(&library, &program)[0];
        assert_eq!(references_of(class), expected, "{program}");
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "abstract method `m` cannot be called through `super`",
                &[
                    "class Z extends X { public void m() { super.¦m(); } } abstract class X extends Y implements l.Default {} abstract class Y { public abstract void m(); }",
                    "class Z extends X { public void m() { super.¦m(); } } abstract class X implements l.Void {}",
                ],
            ),
            (
                SemanticError,
                "unreported checked exception thrown by method `m`",
                &[
                    "abstract class X implements l.Fails, l.Throws { void f() { ¦m(); } }",
                    "abstract class X implements l.Fails { void f() { ¦m(); } }",
                ],
            ),
            (
                SemanticError,
                "reference to `F` is ambiguous",
                &[
                    "abstract class X implements l.One, l.Two { int f() { return ¦F; } }",
                    "abstract class X extends Y implements l.One { int f() { return ¦F; } } class Y { static int F; }",
                    "abstract class X extends Y implements l.One { int f() { return X.¦F; } } class Y { static int F; }",
                ],
            ),
        ],
    );
    for program in [
        "abstract class X implements l.Fails, l.Faults { void f() { m(); } }",
        "abstract class X implements l.Throws, l.Void { void f() { m(); } }",
        "abstract class X implements l.One, l.OneMore { int f() { return F; } }",
        // Only one of the fields is accessible.
        "package q; class C { int f() { return p.X.F; } } | package p; public abstract class X extends Y implements l.One {} | package p; public class Y { protected static int F; }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn calls_for_which_the_jvm_finds_another_method_are_refused() {
    const ANY: &str = "(Ljava/lang/Object;)V";
    const TEXT: &str = "(Ljava/lang/String;)V";
    let passes_on = |class, is_of_interface| Code {
        loads: vec![0x2a],
        opcode: 0xb7,
        is_of_interface,
        target: [class, "m", VOID].map(str::to_owned),
        end: vec![0xb1],
    };
    let root = Root::with(&[
        // Methods with the descriptors of bridges that are older than they are.
        open("p/Any").method(PUBLIC, "m", ANY),
        open("p/Static").method(PUBLIC | STATIC, "m", ANY),
        open("p/Final").method(PUBLIC | FINAL, "n", OBJECT),
        open("p/FinalSynthetic").method(PUBLIC | FINAL | SYNTHETIC, "n", OBJECT),
        open("p/BelowFinal")
            .extends("p/Final")
            .method(PUBLIC, "n", STRING),
        open("p/Bridged")
            .method(PUBLIC, "m", TEXT)
            .method(PUBLIC | SYNTHETIC, "m", ANY)
            .passes_on(TEXT),
        open("p/AnyBridged")
            .extends("p/Any")
            .method(PUBLIC, "m", TEXT)
            .method(PUBLIC | SYNTHETIC, "m", ANY)
            .passes_on(TEXT),
        open("p/StaticBridged")
            .extends("p/Static")
            .method(PUBLIC, "m", TEXT)
            .method(PUBLIC | SYNTHETIC, "m", ANY)
            .passes_on(TEXT),
        interface("p/Default").method(PUBLIC, "m", ANY),
        interface("p/DefaultBridged")
            .implements(&["p/Default"])
            .method(PUBLIC, "m", TEXT)
            .method(PUBLIC | SYNTHETIC, "m", ANY)
            .passes_on(TEXT),
        // Bridges that make methods of other classes accessible.
        ClassSpec::new(0, "p/Hidden")
            .method(PUBLIC, "<init>", VOID)
            .method(PUBLIC, "m", VOID),
        open("p/Shown")
            .extends("p/Hidden")
            .method(PUBLIC | SYNTHETIC, "m", VOID)
            .code(passes_on("p/Hidden", false)),
        open("p/Below").extends("p/Shown"),
        ClassSpec::new(INTERFACE | ABSTRACT, "p/HiddenDefault").method(PUBLIC, "m", VOID),
        open("p/ShownDefault")
            .implements(&["p/HiddenDefault"])
            .method(PUBLIC | SYNTHETIC, "m", VOID)
            .code(passes_on("p/HiddenDefault", true)),
        // The method became static after the bridge was compiled.
        ClassSpec::new(0, "p/HiddenStatic").method(PUBLIC | STATIC, "m", VOID),
        open("p/ShownStatic")
            .extends("p/HiddenStatic")
            .method(PUBLIC | SYNTHETIC, "m", VOID)
            .code(passes_on("p/HiddenStatic", false)),
        interface("p/StaticOfInterface").method(PUBLIC | STATIC, "m", VOID),
        interface("p/DefaultVoid").method(PUBLIC, "m", VOID),
    ]);
    let library = root.library(&["d"]);
    refuse(
        &library,
        &[(
            UnsupportedSemantic,
            "a call of method `m` for which the JVM finds another method with its descriptor is unsupported",
            &[
                "class X { void f(p.AnyBridged x, Object o) { x.¦m(o); } }",
                "class X extends p.AnyBridged { public void m(Object o) { super.¦m(o); } }",
                "class X implements p.DefaultBridged { public void m(Object o) { p.DefaultBridged.super.¦m(o); } public void m(String s) { } }",
                "class X { void f(Object o) { p.StaticBridged.¦m(o); } }",
                "class X { void f() { p.ShownStatic.¦m(); } }",
                "import static p.StaticBridged.m; class X { void f(Object o) { ¦m(o); } }",
                "class X { void f(p.DefaultBridged x, Object o) { x.¦m(o); } }",
                "class X extends Y { public void m(String[] a) {} void f() { super.¦m(null, null); } } abstract class Y extends Z implements I {} interface I { default void m(String... a) {} } abstract class Z { public abstract void m(String[] a); }",
            ],
        )],
    );
    // The same methods, inherited by a class of the source.
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                "inheriting the default method `m` of `p.Default` for which the JVM finds a method of a superclass is unsupported",
                &[
                    "class ¦X extends p.Bridged implements p.Default { }",
                    "class ¦X extends Y { } abstract class Y extends p.Bridged implements p.Default { }",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting the method `m` of `p.Any` for which the JVM finds another method with its descriptor is unsupported",
                &["class ¦X extends p.AnyBridged { }"],
            ),
            (
                UnsupportedSemantic,
                "inheriting the method `m` of `p.Default` for which the JVM finds another method with its descriptor is unsupported",
                &["class ¦X implements p.DefaultBridged { }"],
            ),
            // The method became final after its subclass was compiled.
            (
                UnsupportedSemantic,
                "overriding the final method `n` of `p.Final` only in the JVM is unsupported",
                &["class ¦X extends p.BelowFinal implements I { } interface I { Object n(); }"],
            ),
            (
                UnsupportedSemantic,
                "overriding the final method `n` of `p.FinalSynthetic` only in the JVM is unsupported",
                &["class ¦X extends p.FinalSynthetic { public Object n() { return null; } }"],
            ),
            // The bridge that makes `m` accessible is in the package of `A`.
            (
                UnsupportedSemantic,
                "inheriting the method `m` of `p.A` for which the JVM finds another method with its descriptor is unsupported",
                &[
                    "package p; public class Host extends q.Outer { public static class ¦X extends S { } } | package p; public class A { void m() { } } | package q; public class Outer { protected static class S extends p.A { public S() { } public void m() { } } }",
                ],
            ),
        ],
    );
    accept(
        &library,
        "class X extends p.Shown implements p.DefaultVoid { }",
    );
    accept(
        &library,
        "abstract class X extends p.Bridged implements p.Default { }",
    );
    for (program, expected) in [
        (
            "class X { void f(p.AnyBridged x) { x.m(\"\"); } }",
            "virtual p/AnyBridged.m:(Ljava/lang/String;)V",
        ),
        (
            "import static p.Static.m; class X { void f(Object o) { m(o); } }",
            "static p/Static.m:(Ljava/lang/Object;)V",
        ),
        (
            "class X { void f(p.Shown x) { x.m(); } }",
            "virtual p/Shown.m:()V",
        ),
        (
            "class X extends p.Shown { void f() { super.m(); } }",
            "special p/Shown.m:()V",
        ),
        (
            "class X extends p.Below { void f() { super.m(); } }",
            "special p/Below.m:()V",
        ),
        (
            "class X { void f(p.ShownDefault x) { x.m(); } }",
            "virtual p/ShownDefault.m:()V",
        ),
        (
            "class X implements p.StaticOfInterface, p.DefaultVoid { void f() { m(); } }",
            "virtual X.m:()V",
        ),
    ] {
        let class = &accept(&library, program)[0];
        assert_eq!(references_of(class), [expected], "{program}");
    }
}

#[test]
fn methods_that_the_jvm_would_not_find_are_refused() {
    let (_root, library) = class_files();
    let call = "a call of method `m` of an interface beside one of a superclass that is not inherited or accessible is unsupported";
    let default = "inheriting the default method `m` of `l.Default` beside one with package access of a superclass is unsupported";
    refuse(
        &library,
        &[
            (
                UnsupportedSemantic,
                call,
                &[
                    "abstract class X extends Y implements l.Void {} class Y { private void m() {} static void f(X x) { x.¦m(); } }",
                    "abstract class X extends Y implements l.Void { void f() { ¦m(); } } class Y { private void m() {} }",
                    "abstract class X extends Y implements l.Void { void f() { this.¦m(); } } class Y { private void m() {} }",
                    "class Z extends X { void f() { super.¦m(); } } class X extends Y implements l.Default {} class Y { private void m() {} }",
                    "abstract class X extends l.Mixed implements l.Obj { void f() { ¦m(); } }",
                    "package q; public abstract class X extends p.Y implements l.Void {} | package p; public class Y { void m() {} static void f(q.X x) { x.¦m(); } }",
                    "package p; public abstract class X extends Y implements l.Void {} abstract class Y { protected abstract void m(); } | package q; class Q { void f(p.X x) { x.¦m(); } }",
                    // Only the class around the call inherits the `protected` method.
                    "package q; public abstract class X extends p.Y implements l.Void { class In { void f() { ¦m(); } } } | package p; public abstract class Y { protected abstract void m(); }",
                ],
            ),
            (
                UnsupportedSemantic,
                "a call of method `wait0` of an interface beside one of a superclass that is not inherited or accessible is unsupported",
                &["abstract class X implements l.Wait { void f() { ¦wait0(1L); } }"],
            ),
            (
                UnsupportedSemantic,
                default,
                &[
                    "package q; public class ¦X extends p.Y implements l.Default {} | package p; public class Y { void m() {} }",
                    "package q; public class ¦X extends Z {} abstract class Z extends p.Y implements l.Left {} | package p; public class Y { void m() {} }",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting the default method `m` of `l.Bridged` beside one with package access of a superclass is unsupported",
                &[
                    "package q; public class ¦X extends p.Y implements l.Bridged {} | package p; public class Y { Object m() { return null; } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "a bridge for the inherited method `put` that needs an inaccessible class is unsupported",
                &["class ¦X extends l.Store implements l.Hiddens {}"],
            ),
            // Only a lower bound makes the result an `l.Hidden`, so the bridge casts it.
            (
                UnsupportedSemantic,
                "a bridge for the inherited method `give` that needs an inaccessible class is unsupported",
                &["class ¦X extends l.Gives implements l.GivesHidden {}"],
            ),
            (
                UnsupportedSemantic,
                "inheriting the method `put` of `p.Z` for which the JVM finds another method with its descriptor is unsupported",
                // `Y.put` overloads the method with package access.
                &[
                    "package p; public class ¦X extends q.W implements l.Strings {} | package q; public class W extends p.Y {} | package p; public class Y extends Z { public String put(String s) { return s; } } | package p; public class Z { String put(Object o) { return null; } }",
                ],
            ),
            (
                UnsupportedSemantic,
                "inheriting the default method `m` of `l.DefaultObj` beside one with package access of a superclass is unsupported",
                &["class ¦X extends l.Mixed implements l.DefaultObj {}"],
            ),
            (
                UnsupportedSemantic,
                "inheriting the method `m` of `p.Z` for which the JVM finds another method with its descriptor is unsupported",
                &[
                    "package p; public class ¦X extends q.Y implements l.Obj {} | package q; public class Y extends p.Z { public String m() { return null; } } | package p; public class Z { Object m() { return null; } }",
                ],
            ),
        ],
    );
    for program in [
        "abstract class X extends Y implements l.Void {} class Y { private void m() {} } class Z extends X { public void m() {} void f(X x, l.Void v) { m(); v.m(); } }",
        "package q; public abstract class X extends p.Y implements l.Default {} | package p; public class Y { void m() {} }",
        "package q; public class X extends p.Y implements l.Default { public void m() {} } | package p; public class Y { void m() {} }",
        // The JVM selects neither static nor private methods.
        "package q; public class X extends p.Y implements l.Default {} | package p; public class Y { static void m() {} }",
        "class X extends Y implements l.Default {} class Y { private void m() {} }",
    ] {
        accept(&library, program);
    }
}

#[test]
fn a_class_is_converted_to_its_interfaces() {
    let (_root, library) = class_files();
    let family = "class A implements Runnable { public void run() {} } final class B {} class O {}";
    for (body, expected) in [
        ("Runnable f(A a) { return a; }", true),
        ("Runnable[] f(A[] a) { return a; }", true),
        ("A f(Runnable r) { return (A) r; }", true),
        ("Runnable f(O o) { return (Runnable) o; }", true),
        ("boolean f(A a, Runnable r) { return a == r; }", true),
        (
            "Runnable f(boolean c, A a, Runnable r) { return c ? a : r; }",
            true,
        ),
        (
            "void g(Runnable r) {} void g(Object o) {} void f(A a) { g(a); }",
            true,
        ),
        ("Runnable f(O o) { return o; }", false),
        ("Runnable f(B b) { return (Runnable) b; }", false),
        ("B f(Runnable r) { return (B) r; }", false),
        ("boolean f(B b, Runnable r) { return b == r; }", false),
    ] {
        let program = format!("class X {{ {body} }} {family}");
        let found = compile(&library, &[&program]);
        let is_refused = matches!(&found, Err(CompileError::Source(error)) if error.diagnostic.code == SemanticError);
        assert_eq!(
            (found.is_ok(), is_refused),
            (expected, !expected),
            "{body}: {:?}",
            found.err()
        );
    }
    accept(
        &library,
        "class X { Object f(boolean c, A a, B b) { return (Object) (c ? a : b); } } class A implements Runnable { public void run() {} } class B implements Runnable { public void run() {} }",
    );
}

#[test]
fn member_classes_of_interfaces_are_inherited() {
    let (_root, library) = class_files();
    let class = &accept(&library, "class X implements l.Outer { In in; }")[0];
    assert_eq!(class.fields[0].descriptor, "Ll/Outer$In;");
    // The interface is a member of a class that extends the one which implements it.
    let own = |class| nest_in("q/Own", class, PUBLIC | STATIC | INTERFACE | ABSTRACT, "In");
    let root = Root::with(&[
        own(open("q/Own").extends("b/B")),
        own(interface("q/Own$In")),
    ]);
    refuse(
        &root.library(&["d"]),
        &[(
            SemanticError,
            "class `b.B` depends on itself through its supertypes",
            &["package b; import q.Own.In; public class B implements ¦In {}"],
        )],
    );
}

#[test]
fn a_source_class_can_replace_the_one_that_encloses_a_supertype() {
    let inner = |class, flags, name| nest_in("p/Outer", class, flags, name);
    let deep = |class| nest_in("p/Outer$Inner", class, PUBLIC | STATIC, "Deep");
    let root = Root::with(&[
        inner(open("p/Outer"), PUBLIC, "Inner"),
        deep(inner(open("p/Outer$Inner"), PUBLIC, "Inner")),
        deep(open("p/Outer$Inner$Deep")),
        open("p/Lib").extends("p/Outer$Inner"),
    ]);
    let library = root.library(&["d"]);
    for program in [
        "package p; import p.Lib.*; public class Outer extends Thread {}",
        "package p; class A extends Lib.Deep {} | package p; public class Outer extends Thread {}",
        "package p; public class Outer extends Thread {} | package p; class A extends Lib.Deep {}",
    ] {
        accept(&library, program);
    }
}
