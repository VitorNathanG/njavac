use std::sync::LazyLock;

use super::inheritance::{accept, method};
use super::{DecodedFullClass, DecodedMethod, decode_full_class, source_error};
use crate::classfile::DecodedEntry;
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::Root;
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PRIVATE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, VARARGS,
    Value, library_of, library_of_file, standard_classes,
};

/// The standard classes and some with the members that single rules need.
static MEMBERS: LazyLock<Library> = LazyLock::new(|| {
    let class = |name: &str| ClassSpec::new(PUBLIC, name);
    let interface = |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name);
    let constant = PUBLIC | STATIC | FINAL;
    let mut classes = standard_classes();
    classes.extend([
        interface("java/lang/Left").field(constant, "BOTH", "I"),
        interface("java/lang/Right").field(constant, "BOTH", "I"),
        interface("java/lang/Low")
            .implements(&["java/lang/Left"])
            .method(PUBLIC, "greet", "()I")
            .method(PUBLIC | STATIC, "hiddenStatic", "()I"),
        ClassSpec::new(0, "java/lang/Base")
            .field(PUBLIC | STATIC, "shared", "I")
            .field(PUBLIC | FINAL, "limit", "I")
            .field(PUBLIC, "count", "J")
            .method(PUBLIC | STATIC, "make", "()I")
            .method(PUBLIC, "size", "()I"),
        class("java/lang/Sub")
            .extends("java/lang/Base")
            .implements(&["java/lang/Left", "java/lang/Low"])
            .inner(
                PUBLIC | STATIC,
                "java/lang/Sub$Kind",
                Some("java/lang/Sub"),
                Some("Kind"),
            )
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "own", "(D)V")
            .method(PUBLIC | SYNTHETIC, "synthetic", "()V")
            .method(PROTECTED, "guarded", "()V")
            .method(PUBLIC, "secret", "(Lhidden/Stream;)V")
            .method(PUBLIC, "generic", "(Ljava/lang/Object;)V")
            .signed("<T:Ljava/lang/Object;>(TT;)V")
            .method(PUBLIC, "wild", "(Ljava/lang/Comparable;)V")
            .signed("(Ljava/lang/Comparable<*>;)V")
            .method(PUBLIC, "result", "()Ljava/lang/Object;")
            .signed("()TT;")
            .method(PUBLIC, "soon", "()V")
            .preview()
            .method(PUBLIC, "unchecked", "()V")
            .throws(&["java/lang/ArithmeticException", "java/lang/Error"])
            .method(PUBLIC, "pick", "(Ljava/lang/Object;)V")
            .method(PUBLIC, "pick", "(Ljava/lang/Exception;)V")
            .method(PUBLIC, "many", "([Ljava/lang/Exception;)V")
            .method(PUBLIC, "mixed", "(Ljava/lang/String;)V")
            .method(PUBLIC, "mixed", "(Ljava/lang/Object;)V")
            .signed("<T:Ljava/lang/Object;>(TT;)V")
            .method(PUBLIC, "tail", "(Ljava/lang/String;)V")
            .method(
                PUBLIC | VARARGS,
                "tail",
                "(Ljava/lang/String;[Ljava/lang/Object;)V",
            )
            .signed("<T:Ljava/lang/Object;>(Ljava/lang/String;[TT;)V")
            .method(PUBLIC, "save", "(Ljava/io/Serializable;)V")
            .method(PUBLIC, "arity", "(I)V")
            .method(PUBLIC, "arity", "(ILjava/lang/Object;)V")
            .signed("(ITT;)V")
            .method(PUBLIC, "added", "(ILjava/lang/Object;)V")
            .signed("(TT;)V")
            .method(PUBLIC, "addedPlain", "(ILjava/lang/String;)V")
            .signed("(Ljava/lang/String;)V")
            .method(PUBLIC, "addedWild", "(ILjava/lang/Comparable;)V")
            .signed("(Ljava/lang/Comparable<*>;)V")
            .method(PUBLIC, "addedKnown", "(ILjava/lang/Comparable;)V")
            .signed("(Ljava/lang/Comparable<Ljava/lang/String;>;)V")
            .method(PUBLIC, "secrets", "([Lhidden/Stream;)V")
            .method(PUBLIC, "resultAndException", "()Ljava/lang/Object;")
            .signed("()TT;")
            .throws(&["java/lang/Exception"])
            .field(PRIVATE, "closed", "I")
            .field(PUBLIC, "variable", "Ljava/lang/Object;")
            .signed("TT;")
            .field(PUBLIC, "stream", "Lhidden/Stream;")
            .field(PUBLIC, "streams", "[Lhidden/Stream;")
            .field(PUBLIC, "newest", "I")
            .preview(),
        class("java/lang/Below")
            .extends("java/lang/Sub")
            .field(PUBLIC | STATIC, "shared", "J")
            .field(0, "count", "J")
            .method(PUBLIC | STATIC, "make", "()I"),
        class("java/lang/Partial").field(STATIC, "BOTH", "J"),
        class("java/lang/Partly")
            .extends("java/lang/Partial")
            .implements(&["java/lang/Left"]),
        class("java/lang/NearBase").method(0, "greet", "()I"),
        class("java/lang/Near")
            .extends("java/lang/NearBase")
            .implements(&["java/lang/Low"]),
        class("hidden/FarBase").method(0, "greet", "()I"),
        class("java/lang/Far")
            .extends("hidden/FarBase")
            .implements(&["java/lang/Low"]),
        class("java/lang/OpenBase").method(PUBLIC, "greet", "()I"),
        class("java/lang/Open")
            .extends("java/lang/OpenBase")
            .implements(&["java/lang/Low"]),
        class("java/lang/ShutBase").method(PRIVATE, "greet", "()I"),
        class("java/lang/Shut")
            .extends("java/lang/ShutBase")
            .implements(&["java/lang/Low"]),
        interface("java/lang/OtherLow").method(PUBLIC | ABSTRACT, "greet", "()I"),
        interface("java/lang/SoonLow")
            .method(PUBLIC | ABSTRACT, "greet", "()I")
            .preview(),
        interface("java/lang/LowOrSoon").implements(&["java/lang/OtherLow", "java/lang/SoonLow"]),
        interface("java/lang/Lower").implements(&["java/lang/Low", "java/lang/OtherLow"]),
        class("java/lang/Twice").implements(&["java/lang/Low", "java/lang/OtherLow"]),
        class("java/lang/AbstractGreeter").method(PUBLIC | ABSTRACT, "greet", "()I"),
        class("java/lang/TwiceByClass")
            .extends("java/lang/AbstractGreeter")
            .implements(&["java/lang/Low"]),
        class("java/lang/Reopened")
            .extends("java/lang/OpenBase")
            .method(PUBLIC | ABSTRACT, "greet", "()I"),
        class("java/lang/TwiceReopened")
            .extends("java/lang/Reopened")
            .implements(&["java/lang/Low"]),
        class("java/lang/Maker")
            .implements(&["java/lang/Cloneable", "java/io/Serializable"])
            .method(PUBLIC, "<init>", "(I)V")
            .throws(&["java/lang/Exception"])
            .method(PUBLIC, "<init>", "(Ljava/lang/String;)V")
            .preview()
            .method(PUBLIC, "<init>", "(Z)V")
            .throws(&["java/lang/Exception"])
            .preview()
            .method(PUBLIC, "clone", "()Ljava/lang/Object;"),
        interface("java/lang/Holder")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC | ABSTRACT, "put", "([Ljava/lang/Object;)V")
            .signed("([TT;)V"),
        // The parameter of `put` in the interface would have 256 dimensions here.
        class("java/lang/Deepest")
            .implements(&["java/lang/Holder"])
            .signed(&format!(
                "Ljava/lang/Object;Ljava/lang/Holder<{}I>;",
                "[".repeat(255)
            ))
            .method(PUBLIC, "put", "([Ljava/lang/Object;)V"),
        interface("java/lang/Equal").method(PUBLIC | ABSTRACT, "equals", "(Ljava/lang/Object;)Z"),
        interface("java/lang/Same")
            .method(PUBLIC, "equals", "(Ljava/lang/Object;)Z")
            .method(PUBLIC | ABSTRACT, "toString", "()Ljava/lang/String;")
            .method(PUBLIC | ABSTRACT, "clone", "()Ljava/lang/Object;"),
        class("java/lang/Plain").implements(&["java/lang/Equal", "java/lang/Same"]),
        class("java/lang/OwnEquals")
            .implements(&["java/lang/Equal", "java/lang/Same"])
            .method(PUBLIC, "equals", "(Ljava/lang/Object;)Z"),
        interface("java/lang/Ordered")
            .implements(&["java/lang/Comparable"])
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;Ljava/lang/Comparable<TT;>;"),
        class("java/lang/Rank")
            .implements(&["java/lang/Ordered"])
            .signed("Ljava/lang/Object;Ljava/lang/Ordered<Ljava/lang/String;>;")
            .method(PUBLIC, "compareTo", "(Ljava/lang/String;)I"),
        class("java/lang/Half").implements(&["java/lang/Cloneable"]),
        class("java/lang/Clash").implements(&["java/lang/Left", "java/lang/Right"]),
        class("java/lang/Values")
            .field(constant, "Z", "Z")
            .constant(Value::Int(1))
            .field(constant, "B", "B")
            .constant(Value::Int(-3))
            .field(constant, "C", "C")
            .constant(Value::Int(0xe9))
            .field(constant, "J", "J")
            .constant(Value::Long(1 << 40))
            .field(constant, "S", "Ljava/lang/String;")
            .constant(Value::Text(vec![u16::from(b'k')]))
            .field(PUBLIC | FINAL, "each", "I")
            .constant(Value::Int(9))
            // Only a `final` field is a constant.
            .field(PUBLIC | STATIC, "open", "I")
            .constant(Value::Int(4)),
    ]);
    library_of(&classes)
});

fn compile(source: &str) -> Result<Vec<u8>, crate::diagnostic::Diagnostic> {
    crate::compile(source, "C.java", &MEMBERS)
        .map(|mut classes| classes.pop().expect("a class").bytes)
        .map_err(source_error)
}

/// The instructions of the method `f` that use a constant pool entry, as `javap` names
/// them, but without the entries of `Object.<init>`.
fn references(members: &str) -> Vec<String> {
    let source = format!("class C {{ {members} }}");
    let bytes = compile(&source).unwrap_or_else(|error| panic!("{members}: {}", error.message));
    references_of(&decode_full_class(&bytes))
}

/// The members that the method `f` of `class` refers to.
pub(super) fn references_of(class: &DecodedFullClass) -> Vec<String> {
    let method = class.methods.iter().find(|it| it.name == "f").unwrap();
    method_references(class, method)
}

/// The members and classes that `method` of `class` refers to, in the order of the code, without
/// the classes of the elements of new arrays.
pub(super) fn method_references(class: &DecodedFullClass, method: &DecodedMethod) -> Vec<String> {
    let mut found = references_and_arrays(class, method);
    found.retain(|it| !it.starts_with("anewarray "));
    found
}

/// The members and classes that `method` of `class` refers to, in the order of the code.
pub(super) fn references_and_arrays(
    class: &DecodedFullClass,
    method: &DecodedMethod,
) -> Vec<String> {
    let mut found = Vec::new();
    for (pc, _) in decode_instructions_with_pc(&method.code).unwrap() {
        let pc = usize::from(pc);
        let opcode = method.code[pc];
        let name = match opcode {
            0xb2 => "getstatic",
            0xb3 => "putstatic",
            0xb4 => "getfield",
            0xb5 => "putfield",
            0xb6 => "virtual",
            0xb7 => "special",
            0xb8 => "static",
            0xb9 => "interface",
            0xbd => "anewarray",
            0xc0 => "checkcast",
            0xc1 => "instanceof",
            _ => continue,
        };
        let index = u16::from_be_bytes([method.code[pc + 1], method.code[pc + 2]]);
        if opcode > 0xb9 {
            found.push(format!("{name} {}", class.pool.class_name(index)));
            continue;
        }
        let of_interface = matches!(class.pool.get(index), DecodedEntry::InterfaceMethodref(..));
        let name = if of_interface && opcode != 0xb9 {
            format!("{name} interface")
        } else {
            name.to_owned()
        };
        let (owner, member, descriptor) = if opcode < 0xb6 {
            class.pool.fieldref(index)
        } else if of_interface {
            class.pool.interface_methodref(index)
        } else {
            class.pool.methodref(index)
        };
        found.push(format!("{name} {owner}.{member}:{descriptor}"));
    }
    found
}

/// Check that each class body is refused at its `¦` with a code and message.
fn assert_refused(rows: &[(DiagnosticCode, &str, &[&str])]) {
    let mut wrong = Vec::new();
    for (code, message, bodies) in rows {
        for body in *bodies {
            let marked = format!("class C {{ {body} }}");
            let position = marked.find('¦').expect("the body marks its position");
            let mut source = marked.replacen('¦', "", 1);
            let error = compile(&source).expect_err(body);
            let found = (error.code, error.message.as_str(), error.span.start);
            if found != (*code, *message, position) {
                source.insert(error.span.start, '¦');
                wrong.push(format!("{source}: {:?}: {}", error.code, error.message));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn references_name_the_qualifying_type() {
    for (members, expected) in [
        // Declared in the class itself, in a superclass that is not accessible, in a
        // superinterface, and in `Object`.
        (
            "void f(Sub s) { s.own(1); }",
            &["virtual java/lang/Sub.own:(D)V"][..],
        ),
        (
            "int f(Sub s) { return s.size(); }",
            &["virtual java/lang/Sub.size:()I"],
        ),
        (
            "int f(Sub s) { return s.greet(); }",
            &["virtual java/lang/Sub.greet:()I"],
        ),
        (
            "int f(Sub s) { return s.hashCode(); }",
            &["virtual java/lang/Object.hashCode:()I"],
        ),
        (
            "String f(String s) { return s.toString(); }",
            &["virtual java/lang/String.toString:()Ljava/lang/String;"],
        ),
        // Declared in an accessible superclass.
        (
            "byte f(Integer i) { return i.byteValue(); }",
            &["virtual java/lang/Integer.byteValue:()B"],
        ),
        (
            "int f(StringBuilder s) { return s.length(); }",
            &["virtual java/lang/StringBuilder.length:()I"],
        ),
        (
            "int f() { return Sub.make() + Sub.shared; }",
            &[
                "static java/lang/Sub.make:()I",
                "getstatic java/lang/Sub.shared:I",
            ],
        ),
        (
            "int f() { return Sub.BOTH; }",
            &["getstatic java/lang/Sub.BOTH:I"],
        ),
        (
            "void f(Sub s) { s.count = 1; }",
            &["putfield java/lang/Sub.count:J"],
        ),
        (
            "void f(Sub s) { s.count++; s.count += 2; }",
            &[
                "getfield java/lang/Sub.count:J",
                "putfield java/lang/Sub.count:J",
                "getfield java/lang/Sub.count:J",
                "putfield java/lang/Sub.count:J",
            ],
        ),
        (
            "void f() { Sub.shared -= 1; }",
            &[
                "getstatic java/lang/Sub.shared:I",
                "putstatic java/lang/Sub.shared:I",
            ],
        ),
        // A static member through an expression.
        (
            "static Sub g() { return null; } int f() { return g().make() + g().shared; }",
            &[
                "static C.g:()Ljava/lang/Sub;",
                "static java/lang/Sub.make:()I",
                "static C.g:()Ljava/lang/Sub;",
                "getstatic java/lang/Sub.shared:I",
            ],
        ),
        (
            "Object f() { return new Sub(); }",
            &["special java/lang/Sub.<init>:()V"],
        ),
        (
            "Object f(char[] c) { return new String(c); }",
            &["special java/lang/String.<init>:([C)V"],
        ),
        (
            "void f() { System.err.println('a'); }",
            &[
                "getstatic java/lang/System.err:Ljava/io/PrintStream;",
                "virtual java/io/PrintStream.println:(C)V",
            ],
        ),
        (
            "void f(Sub s) { s.unchecked(); s.wild(\"a\"); }",
            &[
                "virtual java/lang/Sub.unchecked:()V",
                "virtual java/lang/Sub.wild:(Ljava/lang/Comparable;)V",
            ],
        ),
        (
            "void f(Sub s, RuntimeException e) { s.pick(e); s.pick(s); s.pick(null); }",
            &[
                "virtual java/lang/Sub.pick:(Ljava/lang/Exception;)V",
                "virtual java/lang/Sub.pick:(Ljava/lang/Object;)V",
                "virtual java/lang/Sub.pick:(Ljava/lang/Exception;)V",
            ],
        ),
        (
            "void f(Sub s, ArithmeticException[] e) { s.many(e); }",
            &["virtual java/lang/Sub.many:([Ljava/lang/Exception;)V"],
        ),
        (
            "long f() { return Below.shared + Partly.BOTH; }",
            &[
                "getstatic java/lang/Below.shared:J",
                "getstatic java/lang/Partly.BOTH:I",
            ],
        ),
        (
            "int f(Far a) { return a.greet(); }",
            &["virtual java/lang/Far.greet:()I"],
        ),
        (
            "Object f(Maker m) { return m.clone(); }",
            &["virtual java/lang/Maker.clone:()Ljava/lang/Object;"],
        ),
        (
            "void f(Sub s) { s.arity(1); s.addedPlain(1, null); s.addedWild(1, \"a\"); }",
            &[
                "virtual java/lang/Sub.arity:(I)V",
                "virtual java/lang/Sub.addedPlain:(ILjava/lang/String;)V",
                "virtual java/lang/Sub.addedWild:(ILjava/lang/Comparable;)V",
            ],
        ),
        (
            "int f(String s) { return (true ? null : s).length(); }",
            &["virtual java/lang/String.length:()I"],
        ),
        // A public method of a superclass removes the one of an interface, and a
        // private one does not.
        (
            "int f(Open o) { return o.greet(); }",
            &["virtual java/lang/Open.greet:()I"],
        ),
        (
            "int f(Shut s) { return s.greet(); }",
            &["virtual java/lang/Shut.greet:()I"],
        ),
        // Several inherited methods with one signature are called as one.
        (
            "int f(Twice t, TwiceByClass c, TwiceReopened r, Lower l) { return t.greet() + c.greet() + r.greet() + l.greet(); }",
            &[
                "virtual java/lang/Twice.greet:()I",
                "virtual java/lang/TwiceByClass.greet:()I",
                "virtual java/lang/TwiceReopened.greet:()I",
                "interface java/lang/Lower.greet:()I",
            ],
        ),
        // The array of a variable-arity method.
        (
            "String f(String s, Object[] a) { return String.format(s, a); }",
            &[
                "static java/lang/String.format:(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;",
            ],
        ),
        (
            "void f(String s, Object[] a) { System.out.printf(s, a); }",
            &[
                "getstatic java/lang/System.out:Ljava/io/PrintStream;",
                "virtual java/io/PrintStream.printf:(Ljava/lang/String;[Ljava/lang/Object;)Ljava/io/PrintStream;",
            ],
        ),
        // The type of a conditional selects the method.
        (
            "void f(boolean c) { System.out.print(c ? null : \"a\"); }",
            &[
                "getstatic java/lang/System.out:Ljava/io/PrintStream;",
                "virtual java/io/PrintStream.print:(Ljava/lang/String;)V",
            ],
        ),
        (
            "void f(boolean c, Object o) { System.out.print(c ? o : \"a\"); }",
            &[
                "getstatic java/lang/System.out:Ljava/io/PrintStream;",
                "virtual java/io/PrintStream.print:(Ljava/lang/Object;)V",
            ],
        ),
        // A numeric conditional has its own type, also as an argument.
        (
            "void g(Object o) {} void f(boolean b) { g(b ? 1 : 2L); }",
            &[
                "static java/lang/Long.valueOf:(J)Ljava/lang/Long;",
                "virtual C.g:(Ljava/lang/Object;)V",
            ],
        ),
        // The condition has a type of its own.
        (
            "void g(Object o) {} void f(boolean b, Boolean z) { g((b ? z : null) ? \"a\" : \"b\"); }",
            &[
                "virtual java/lang/Boolean.booleanValue:()Z",
                "virtual C.g:(Ljava/lang/Object;)V",
            ],
        ),
        // Interfaces that redeclare methods of `Object` do not hide them.
        (
            "boolean f(Plain p) { p.toString(); return p.equals(p); }",
            &[
                "virtual java/lang/Object.toString:()Ljava/lang/String;",
                "virtual java/lang/Object.equals:(Ljava/lang/Object;)Z",
            ],
        ),
        (
            "boolean f(OwnEquals p) { return p.equals(p); }",
            &["virtual java/lang/OwnEquals.equals:(Ljava/lang/Object;)Z"],
        ),
        // The type argument passes through two interfaces.
        (
            "int f(Rank r) { return r.compareTo(\"a\"); }",
            &["virtual java/lang/Rank.compareTo:(Ljava/lang/String;)I"],
        ),
        (
            "void f(Sub s, int[] a) { s.save(a); }",
            &["virtual java/lang/Sub.save:(Ljava/io/Serializable;)V"],
        ),
        // A static method hides one of a superclass.
        (
            "int f() { return Below.make(); }",
            &["static java/lang/Below.make:()I"],
        ),
        // `compareTo` of the class overrides the generic one of `Comparable`.
        (
            "int f(String s) { return s.compareTo(s); }",
            &["virtual java/lang/String.compareTo:(Ljava/lang/String;)I"],
        ),
        // An interface has its members, those of its superinterfaces, and the public
        // methods of `Object`, but no static method of a superinterface.
        (
            "int f(CharSequence s) { return s.length() + s.hashCode(); }",
            &[
                "interface java/lang/CharSequence.length:()I",
                "interface java/lang/CharSequence.hashCode:()I",
            ],
        ),
        (
            "int f(Low l) { return l.greet() + l.BOTH + Low.BOTH + Low.hiddenStatic(); }",
            &[
                "interface java/lang/Low.greet:()I",
                "getstatic java/lang/Low.BOTH:I",
                "getstatic java/lang/Low.BOTH:I",
                "static interface java/lang/Low.hiddenStatic:()I",
            ],
        ),
        (
            "boolean f(Same s) { s.clone(); return s.equals(s.toString()); }",
            &[
                "interface java/lang/Same.clone:()Ljava/lang/Object;",
                "interface java/lang/Same.toString:()Ljava/lang/String;",
                "interface java/lang/Same.equals:(Ljava/lang/Object;)Z",
            ],
        ),
        (
            "double f() { return Math.max(1, 2.5f); }",
            &["static java/lang/Math.max:(DD)D"],
        ),
        (
            "String f(Math m) { return \"a\" + m; }",
            &["static java/lang/String.valueOf:(Ljava/lang/Object;)Ljava/lang/String;"],
        ),
    ] {
        assert_eq!(references(members), expected, "{members}");
    }
}

#[test]
fn names_follow_scopes_and_imports() {
    assert_refused(&[
        (
            SemanticError,
            "cannot find symbol `List`",
            &[
                "¦List a;",
                "void f() { ¦List.of(); }",
                "int f() { return ¦List.x; }",
                "void f() { ¦List.x = 1; }",
                "Object f() { return new ¦List(); }",
            ],
        ),
        (SemanticError, "cannot find symbol `Base`", &["¦Base a;"]),
        (
            SemanticError,
            "cannot find symbol `Thread$State`",
            &["¦Thread$State a;"],
        ),
        (SemanticError, "cannot find symbol `math`", &["¦math a;"]),
        (
            SemanticError,
            "cannot find symbol `java.x`",
            &[
                "int f() { return ¦java.x.y; }",
                "void f() { ¦java.x.y = 1; }",
                "void f() { ¦java.x.y(); }",
            ],
        ),
        (
            UnsupportedSemantic,
            "`java.lang.Object` method `getClass` is unsupported",
            &[
                "void f(Sub s) { s.¦getClass(); }",
                "void f(Low l) { l.¦getClass(); }",
            ],
        ),
        // Only a field can follow an expression.
        (
            SemanticError,
            "cannot find symbol `Kind`",
            &[
                "Object f(Sub s) { return s.¦Kind; }",
                "void f(Sub s) { s.¦Kind = null; }",
            ],
        ),
        // A class is no variable.
        (
            SemanticError,
            "cannot find symbol `State`",
            &["void f() { Thread.¦State = null; }"],
        ),
        (
            UnsupportedSemantic,
            "`StableValue` is a preview class, which is unsupported",
            &["¦StableValue a;", "void f() { ¦StableValue.of(); }"],
        ),
    ]);
    for (members, expected) in [
        (
            "int[] Math; int f() { return Math.length; }",
            &["getfield C.Math:[I"][..],
        ),
        (
            "int f(String Math) { return Math.length(); }",
            &["virtual java/lang/String.length:()I"],
        ),
    ] {
        assert_eq!(references(members), expected);
    }
    // A source class hides its namesake.
    let source = "class C { int f() { return Math.max; } } class Math { static int max; }";
    assert!(crate::compile(source, "C.java", &MEMBERS).is_ok());
}

#[test]
fn members_that_cannot_be_selected_are_refused() {
    assert_refused(&[
        (
            SemanticError,
            "field `closed` has private access in `java.lang.Sub`",
            &["int f(Sub s) { return s.¦closed; }"],
        ),
        // The field hides an accessible one of a superclass.
        (
            SemanticError,
            "field `count` has package access in `java.lang.Below`",
            &["long f(Below b) { return b.¦count; }"],
        ),
        (
            UnsupportedSemantic,
            "a candidate with type parameters in a call of method `tail` is unsupported",
            &[
                "void f(Sub s) { s.¦tail(\"a\"); }",
                "void f(Sub s) { s.¦tail(\"a\", s, s); }",
            ],
        ),
        (
            UnsupportedSemantic,
            "a type argument whose effect is not known in the type of field `variable` is unsupported",
            &["void f(Sub s) { Object o = s.¦variable; }"],
        ),
        (
            UnsupportedSemantic,
            "a type without support in the type of field `stream` is unsupported",
            &["void f(Sub s) { Object o = s.¦stream; }"],
        ),
        (
            UnsupportedSemantic,
            "a type without support in the type of field `streams` is unsupported",
            &["void f(Sub s) { Object o = s.¦streams; }"],
        ),
        (
            UnsupportedSemantic,
            "the preview field `newest` is unsupported",
            &["void f(Sub s) { Object o = s.¦newest; }"],
        ),
        (
            UnsupportedSemantic,
            "a candidate with type parameters in a call of method `mixed` is unsupported",
            &["void f(Sub s) { s.¦mixed(\"a\"); }"],
        ),
        (
            UnsupportedSemantic,
            "a mismatch in the class files in a call of method `added` is unsupported",
            &["void f(Sub s) { s.¦added(1, null); }"],
        ),
        (
            UnsupportedSemantic,
            "a mismatch in the class files in a call of method `addedKnown` is unsupported",
            &["void f(Sub s) { s.¦addedKnown(1, null); }"],
        ),
        (
            UnsupportedSemantic,
            "a type whose methods `put` depend on a type argument whose effect is not known is unsupported",
            &["void f(Deepest d) { d.¦put(null); }"],
        ),
        (
            UnsupportedSemantic,
            "a type without support in a call of method `secrets` is unsupported",
            &["void f(Sub s) { s.¦secrets(null); }"],
        ),
        (
            UnsupportedSemantic,
            "a type argument whose effect is not known in the result of method `resultAndException` is unsupported",
            &["void f(Sub s) { s.¦resultAndException(); }"],
        ),
        (
            SemanticError,
            "method `greet` has package access in `java.lang.NearBase`",
            &["void f(Near n) { n.¦greet(); }"],
        ),
        (
            SemanticError,
            "method `clone` has protected access in `java.lang.Object`",
            &["void f(Sub s) { s.¦clone(); }"],
        ),
        (
            SemanticError,
            "cannot find method `clone` with 0 argument(s)",
            &["void f(Low l) { l.¦clone(); }"],
        ),
        (
            SemanticError,
            "unreported checked exception thrown by constructor `Maker`",
            &["void f() { new ¦Maker(1); }"],
        ),
        (
            UnsupportedSemantic,
            "the preview constructor `Maker` is unsupported",
            &[
                "void f() { new ¦Maker(\"a\"); }",
                // It throws a checked exception, too.
                "void f() { new ¦Maker(true); }",
            ],
        ),
        (
            SemanticError,
            "cannot find symbol `none`",
            &[
                "int f() { return Math.¦none; }",
                "int f(Sub s) { return s.¦none; }",
                "void f(String s) { s.¦none = 1; }",
                "int f() { return Object.¦none; }",
            ],
        ),
        (
            SemanticError,
            "reference to `BOTH` is ambiguous",
            &["int f() { return Clash.¦BOTH; }"],
        ),
        (
            SemanticError,
            "non-static field `count` cannot be referenced through the class name",
            &["long f() { return Sub.¦count; }"],
        ),
        (
            SemanticError,
            "cannot find method `synthetic` with 0 argument(s)",
            &["void f(Sub s) { s.¦synthetic(); }"],
        ),
        (
            SemanticError,
            "method `guarded` has protected access in `java.lang.Sub`",
            &["void f(Sub s) { s.¦guarded(); }"],
        ),
        (
            SemanticError,
            "cannot find method `hiddenStatic` with 0 argument(s)",
            &[
                "void f(Sub s) { s.¦hiddenStatic(); }",
                "void f() { Sub.¦hiddenStatic(); }",
                "void f() { Lower.¦hiddenStatic(); }",
            ],
        ),
        (
            SemanticError,
            "static method `hiddenStatic` of an interface can be called only through its name",
            &["void f(Low l) { l.¦hiddenStatic(); }"],
        ),
        (
            SemanticError,
            "non-static method `own` cannot be referenced from a static context",
            &["void f() { Sub.¦own(1); }"],
        ),
        (
            SemanticError,
            "non-static method `toString` cannot be referenced from a static context",
            &[
                "void f() { Object.¦toString(); }",
                "void f() { Sub.¦toString(); }",
            ],
        ),
        (
            SemanticError,
            "no suitable overload found for method `max`",
            &[
                "void f() { Math.¦max(1, true); }",
                "void f() { Math.¦max(null, 1); }",
            ],
        ),
        (
            SemanticError,
            "no suitable overload found for method `format`",
            &["void f() { String.¦format(5); }"],
        ),
        (
            SemanticError,
            "unreported checked exception thrown by method `sleep`",
            &["void f() { Thread.¦sleep(1); }"],
        ),
        (
            SemanticError,
            "unreported checked exception thrown by method `write`",
            &["void f(byte[] b) { System.out.¦write(b); }"],
        ),
        (
            SemanticError,
            "unreported checked exception thrown by method `wait`",
            &["void f(Sub s) { s.¦wait(); }"],
        ),
        (
            SemanticError,
            "constructor `Math` has private access in `java.lang.Math`",
            &["void f() { new ¦Math(); }"],
        ),
        (
            SemanticError,
            "no suitable overload found for constructor `RuntimeException`",
            &["void f() { new ¦RuntimeException(1); }"],
        ),
        (
            SemanticError,
            "`Number` is abstract and cannot be instantiated",
            &["void f() { new ¦Number(); }"],
        ),
        (
            SemanticError,
            "`Runnable` is abstract and cannot be instantiated",
            &["void f() { new ¦Runnable(); }"],
        ),
        (
            UnsupportedSemantic,
            "a type without support in a call of method `secret` is unsupported",
            &["void f(Sub s) { s.¦secret(null); }"],
        ),
        (
            UnsupportedSemantic,
            "a candidate with type parameters in a call of method `generic` is unsupported",
            &["void f(Sub s) { s.¦generic(s); }"],
        ),
        (
            UnsupportedSemantic,
            "a type argument whose effect is not known in the result of method `result` is unsupported",
            &["void f(Sub s) { s.¦result(); }"],
        ),
        (
            UnsupportedSemantic,
            "the preview method `soon` is unsupported",
            &["void f(Sub s) { s.¦soon(); }", "void f() { Sub.¦soon(); }"],
        ),
        (
            UnsupportedSemantic,
            "several methods with equivalent signatures in a call of method `greet` is unsupported",
            &["void f(LowOrSoon s) { s.¦greet(); }"],
        ),
        (
            UnsupportedSemantic,
            "a type without support in the result of method `chars` is unsupported",
            &["void f(String s) { s.¦chars(); }"],
        ),
        (
            SemanticError,
            "cannot assign a value to final variable `BOTH`",
            &["void f() { Left¦.BOTH = 1; }"],
        ),
        (
            SemanticError,
            "cannot assign a value to final variable `out`",
            &["void f() { System¦.out = null; }"],
        ),
        (
            SemanticError,
            "cannot assign a value to final variable `limit`",
            &["void f(Sub s) { s¦.limit = 1; }"],
        ),
        (
            SemanticError,
            "cannot assign a value to final variable `PI`",
            &["void f() { Math¦.PI += 1; }", "void f() { Math¦.PI++; }"],
        ),
    ]);
}

#[test]
fn nested_classes_in_the_constant_pool_are_listed() {
    let nested = |name: &str, chain: &[(&str, Option<&str>, &str)]| {
        let class = ClassSpec::new(PUBLIC, name).method(PUBLIC, "act", "()V");
        chain.iter().fold(class, |class, &(inner, outer, simple)| {
            class.inner(PUBLIC | STATIC | FINAL, inner, outer, Some(simple))
        })
    };
    let middle = ("java/lang/Top$Middle", Some("java/lang/Top"), "Middle");
    let leaf = ("java/lang/Top$Middle$Leaf", Some(middle.0), "Leaf");
    let mut classes = standard_classes();
    classes.extend([
        ClassSpec::new(PUBLIC, "java/lang/Top")
            .method(PUBLIC, "middle", "()Ljava/lang/Top$Middle;")
            .method(PUBLIC, "leaf", "()Ljava/lang/Top$Middle$Leaf;"),
        nested(middle.0, &[middle]),
        // The entry of the enclosing class comes second here.
        nested(leaf.0, &[leaf, middle]),
    ]);
    let library = library_of(&classes);
    let listed = |members: &str| -> Vec<(String, Option<String>, Option<String>, u16)> {
        let source = format!("package p; class C {{ {members} }}");
        let mut classes = crate::compile(&source, "C.java", &library).unwrap();
        let compiled = library_of_file("p/C", classes.pop().unwrap().bytes);
        let class = compiled.find("p/C").unwrap().unwrap();
        let entries = class.inner_classes.iter();
        entries
            .map(|it| {
                (
                    it.class.clone(),
                    it.outer.clone(),
                    it.name.clone(),
                    it.flags,
                )
            })
            .collect()
    };
    let entry = |(class, outer, name): (&str, Option<&str>, &str)| {
        let owned = |it: &str| it.to_owned();
        (
            class.to_owned(),
            outer.map(owned),
            Some(name.to_owned()),
            PUBLIC | STATIC | FINAL,
        )
    };
    // A descriptor names the class, but no entry of the pool does.
    assert_eq!(listed("void f(Top t) { t.leaf(); }"), []);
    assert_eq!(
        listed("void f(Top t) { t.middle().act(); }"),
        [entry(middle)]
    );
    assert_eq!(
        listed("void f(Top t) { t.leaf().act(); t.leaf().act(); }"),
        [entry(middle), entry(leaf)]
    );
    assert_eq!(
        listed("void f(Top t) { t.leaf().act(); t.middle().act(); }"),
        [entry(middle), entry(leaf)]
    );
    // Only a stack map frame names the class.
    let below_conditional = "static void g(Object o, int i) { }
        void f(Top t, boolean c) { g(t.middle(), c ? 1 : 2); }";
    assert_eq!(listed(below_conditional), [entry(middle)]);
}

#[test]
fn arguments_are_boxed_only_if_no_method_applies_without() {
    let called = |members: &str| references(members).pop().expect("a method is called");
    for (members, descriptor) in [
        (
            "void g(long l) {} void g(Integer i) {} void f() { g(1); }",
            "(J)V",
        ),
        (
            "void g(Object o) {} void g(int i) {} void f(Integer i) { g(i); }",
            "(Ljava/lang/Object;)V",
        ),
        (
            "void g(Object o) {} void g(Number n) {} void f() { g(1); }",
            "(Ljava/lang/Number;)V",
        ),
        (
            "void g(long l) {} void g(int i) {} void f(Integer i) { g(i); }",
            "(I)V",
        ),
        (
            "void g(int i) {} void g(Object o) {} void f(boolean b) { g(b ? 1 : null); }",
            "(Ljava/lang/Object;)V",
        ),
        (
            "void g(CharSequence s) {} void g(Object o) {} void f(boolean b, StringBuilder s) { g(b ? \"a\" : s); }",
            "(Ljava/lang/CharSequence;)V",
        ),
    ] {
        let method = called(members);
        assert_eq!(method, format!("virtual C.g:{descriptor}"), "{members}");
    }
    assert_refused(&[
        (
            SemanticError,
            "no suitable overload found for method `g`",
            &[
                "void g(byte b) {} void f() { ¦g(1); }",
                "void g(short s) {} void f(Integer i) { ¦g(i); }",
                "void g(int i) {} void f() { ¦g(null); }",
                "void g(int i) {} void f(boolean b, Integer i) { ¦g(b ? i : null); }",
                "void g(Number n) {} void f(boolean b) { ¦g(b ? 1 : \"a\"); }",
            ],
        ),
        (
            SemanticError,
            "reference to method `g` is ambiguous",
            &[
                "void g(Number n) {} void g(Comparable c) {} void f() { ¦g(1); }",
                "void g(Object o, Integer i) {} void g(Comparable c, int i) {} void f(boolean b, Integer i) { ¦g(b ? 1 : \"a\", i); }",
            ],
        ),
    ]);
}

#[test]
fn boxing_and_unboxing_follow_the_context() {
    for members in [
        "void f(Object o, Object[] a) { o = 1; a[0] = 1; Integer i = 1; Number n = 1; Comparable c = 1; Object[] b = {1, \"x\"}; }",
        "void f() { Byte b = 1; Short s = 'a'; Character c = 97; Long l = 1L; Boolean z = true; }",
        "void f(int x, long y, boolean z, Integer i, Boolean b) { x += i; y <<= i; z &= b; x = i; y = i; x = (int) i; }",
        "Object f() { return 1; }",
        "int f(Object o, Number n, Comparable c) { return (int) o + (int) n + (int) c; }",
        "Object f(int i) { Object x = (Object) i; return (Integer) i; }",
        "void f(Boolean b) { if (b) {} while (b) {} do {} while (b); for (; b; ) {} b = !b && b || b ? b : b; }",
        "void f(Integer i, int[] a) { a[i] = 1; Object o = new int[i]; i++; --i; i += 1; i -= 1; i <<= 2L; }",
        "void f(Byte b, Short s, Character c, Long l, Float g, Double d) { int x = -b + -s + -c; long y = -l; float z = -g; double w = -d; }",
        "void f(Boolean b, Long l) { b &= true; b = true & b; l += 1; l++; }",
        "boolean f(Integer i, Long l) { return i < 1 | i == 1 | i < l | i != 'a'; }",
        "void f(Integer i, Character c) { switch (i) { case 1: } switch (c) { case 'a': case 98: } }",
        "Object f(boolean b, Integer i, Long l) { return b ? i : l; }",
        "Object f(boolean b, String s) { Comparable c = b ? 1 : s; return b ? 1 : null; }",
        "Integer f(boolean b, Integer i) { return b ? b ? i : null : 1; }",
        "void f(boolean b, int[] i, long[] l, Half h) { Object o = b ? b ? i : l : h; }",
    ] {
        references(members);
    }
    assert_refused(&[
        (
            SemanticError,
            "cannot assign `int` to `Long`",
            &["void f() { Long l = ¦1; }"],
        ),
        (
            SemanticError,
            "cannot assign `char` to `Integer`",
            &["void f() { Integer i = ¦'a'; }"],
        ),
        (
            SemanticError,
            "cannot assign `Integer` to `byte`",
            &["void f() { final Integer k = 5; byte b = ¦k; }"],
        ),
        (
            SemanticError,
            "incompatible types: `int` cannot be converted to `Byte`",
            &[
                "void f() { Object o = (Byte) ¦1; }",
                "void f(Byte b) { b += ¦1; }",
            ],
        ),
        (
            SemanticError,
            "missing return statement",
            &["¦int f() { while ((Boolean) true) {} }"],
        ),
        (
            SemanticError,
            "cannot assign `int` to `Byte`",
            &[
                "void f() { Byte b = ¦128; }",
                "void f(int i) { Byte b = ¦i; }",
            ],
        ),
        (
            SemanticError,
            "cannot assign `Long` to `int`",
            &["void f(Long l) { int i = ¦l; }"],
        ),
        (
            SemanticError,
            "cannot assign `Object` to `int`",
            &["void f(Object o) { int i = ¦o; }"],
        ),
        (
            SemanticError,
            "cannot assign `null` to `int`",
            &["void f(boolean b, Integer i) { int x = b ? i : ¦null; }"],
        ),
        (
            SemanticError,
            "cannot assign `int[]` to `int`",
            &[
                "void f(boolean b, int[] i, long[] l) { int x = b ? ¦i : l; }",
                "static int[] a; static final int N = true ? 1 : ¦a;",
            ],
        ),
        (
            SemanticError,
            "cannot assign `int` to `String`",
            &["static final String S = true ? \"a\" : ¦1;"],
        ),
        (
            SemanticError,
            "incompatible types: `int` cannot be converted to `Long`",
            &["void f(int i) { Object o = (Long) ¦i; }"],
        ),
        (
            SemanticError,
            "incompatible types: `Integer` cannot be converted to `short`",
            &["void f(Integer i) { short s = (short) ¦i; }"],
        ),
        (
            SemanticError,
            "incompatible types: `String` cannot be converted to `int`",
            &["void f(String s) { int i = (int) ¦s; }"],
        ),
        (
            SemanticError,
            "incompatible types: `null` cannot be converted to `int`",
            &["void f() { int i = (int) ¦null; }"],
        ),
        (
            SemanticError,
            "invalid equality operands",
            &[
                "boolean f(Object o) { return o ¦== 1; }",
                "boolean f(Boolean b) { return b ¦== 1; }",
                "boolean f() { return null ¦== 1; }",
            ],
        ),
        (
            SemanticError,
            "switch case constant for an `Integer` must have type int",
            &["void f(Integer i) { switch (i) { case ¦'a': } }"],
        ),
        (
            SemanticError,
            "if condition requires boolean operands",
            &["void f(Integer i) { if (¦i) {} }"],
        ),
    ]);
}

#[test]
fn reference_conversions_follow_the_class_files() {
    for members in [
        "Object f(Integer i) { Number n = i; java(n); Comparable c = i; return c; } void java(Object o) {}",
        "void f(int[] a) { Cloneable c = a; }",
        "void f(Integer[] a) { Number[] n = a; Object[] o = n; Cloneable[] c = new int[1][]; }",
        "void f(boolean b, int[] a, long[] c) { Cloneable x = b ? a : c; }",
        "boolean f(Integer i, Number n) { return i == n; }",
        "void f(boolean b, int[] i, long[] l, Maker m, Cloneable c) { Cloneable x = b ? b ? i : l : m; x = b ? b ? i : l : c; }",
        "boolean f(Integer i) { return i == null; }",
        "Object f(boolean b, int[] i, Long l) { return (Object) (b ? i : l); }",
        "void f(boolean b, int[] i, long[] l, Half h) { Object o = (Object) (b ? b ? i : l : h); }",
        "boolean f(Comparable c, Class k) { return c == null | k != null; }",
        "boolean f(Integer[] i, Number[] n, Object o) { return i == n && i == o; }",
        "Number f(boolean b, Integer i, Number n) { return b ? i : n; }",
        "void f(StringBuilder b, String s) { s += b; s = b + s; Object o = s; o += s; }",
    ] {
        references(members);
    }
    assert_refused(&[
        (
            SemanticError,
            "cannot assign `int` to `Integer`",
            &["void f() { Integer i = ¦1; } } class Integer {"],
        ),
        (
            SemanticError,
            "increment/decrement operator requires numeric operands",
            &["void f(StringBuilder s) { s¦++; }"],
        ),
        (
            SemanticError,
            "invalid compound assignment operands",
            &[
                "void f(StringBuilder s) { s ¦-= 1; }",
                "void f(StringBuilder s) { s ¦+= \"b\"; }",
                "void f(Integer[] a) { a ¦+= \"b\"; }",
                "void f(CharSequence s, Object o) { s ¦+= o; }",
                "void f(CharSequence s) { s ¦+= 1; }",
                "void f(CharSequence s) { s ¦-= \"a\"; }",
                "void f(Object o, Integer i) { o ¦+= i; }",
                "void f(Integer i) { i ¦+= \"a\"; }",
            ],
        ),
        (
            SemanticError,
            "cannot assign `Number` to `Integer`",
            &["void f(Number n) { Integer i = ¦n; }"],
        ),
        (
            SemanticError,
            "cannot assign `int` to `StringBuilder`",
            &["void f() { StringBuilder s = ¦1; }"],
        ),
        (
            SemanticError,
            "incomparable types: `Class` and `Class` with distinct type arguments",
            &["boolean f() { return Integer.TYPE ¦== Long.TYPE; }"],
        ),
        (
            SemanticError,
            "incomparable types: `Integer` and `Long`",
            &["boolean f(Integer i, Long l) { return i ¦== l; }"],
        ),
        (
            UnsupportedSemantic,
            "a switch over this type is unsupported",
            &[
                "void f(Long i) { switch (¦i) { default: } }",
                "void f(Thread t) { switch (t.getState¦()) {} }",
                "void f(Thread t) { switch (t.getState¦()) { case NEW: break; default: } }",
                "void f(Object o) { switch (¦o) { case Sub.NONE: } }",
                "void f(boolean b) { switch (b ¦? \"a\" : new int[1]) { case Sub.NONE: } }",
            ],
        ),
    ]);
}

#[test]
fn a_field_with_a_type_variable_as_type_is_not_constant() {
    let root = Root::with(&[ClassSpec::new(PUBLIC, "l/Box")
        .signed("<T:Ljava/lang/String;>Ljava/lang/Object;")
        .field(PUBLIC | FINAL, "text", "Ljava/lang/String;")
        .signed("TT;")
        .constant(Value::Text("k".encode_utf16().collect()))]);
    let library = root.library(&["d"]);
    let source = "class X { Object f(l.Box box) { return box.text; } }";
    let classes = accept(&library, source);
    let method = method(&classes[0], "f", "(Ll/Box;)Ljava/lang/Object;");
    let read = "getfield l/Box.text:Ljava/lang/String;";
    assert_eq!(method_references(&classes[0], method), [read]);
}

#[test]
fn constants_replace_reads() {
    for members in [
        "int f(int x) { switch (x) { case Values.B: return 1; default: } byte b = Values.B; return b; }",
        "static final long K = Values.J + 1; long f() { return K; }",
        "String f() { return Values.S + 'x'; }",
        "void f() { while (Values.Z) {} }",
        "int f(Values v) { return v.B; }",
    ] {
        assert!(references(members).is_empty(), "{members}");
    }
    let class = compile("class C { long f() { return Values.J; } }").unwrap();
    let owner = b"java/lang/Values";
    assert!(!class.windows(owner.len()).any(|it| it == owner));
    // An instance field needs an object.
    assert_eq!(
        references("int f(Values v) { return v.each; }"),
        ["static java/util/Objects.requireNonNull:(Ljava/lang/Object;)Ljava/lang/Object;"]
    );
    let class = compile("class C { int f(Values v) { return v.each; } }").unwrap();
    let class = decode_full_class(&class);
    let method = class.methods.iter().find(|it| it.name == "f").unwrap();
    // `pop`, `bipush 9`, and `ireturn` follow the null check.
    assert_eq!(method.code[method.code.len() - 4..], [0x57, 0x10, 9, 0xac]);
    let class = "class C { static final long K = Values.J + 1; static final String T = Values.S; \
        static final String U = \"\" + Values.C; }";
    let class = decode_full_class(&compile(class).unwrap());
    let values: Vec<_> = class
        .fields
        .iter()
        .map(
            |field| match class.pool.get(field.constant_value.unwrap()) {
                DecodedEntry::Long(value) => value.to_string(),
                DecodedEntry::StringConst(text) => class.pool.utf8(*text).to_owned(),
                _ => panic!("unexpected constant"),
            },
        )
        .collect();
    assert_eq!(
        values,
        [
            ((1_i64 << 40) + 1).to_string(),
            "k".to_owned(),
            "é".to_owned()
        ]
    );
    assert_refused(&[
        (
            SemanticError,
            "cannot assign `int` to `byte`",
            &["byte f(Values v) { return v¦.each; }"],
        ),
        (
            SemanticError,
            "switch case label must be a constant expression",
            &[
                "void f(int x) { switch (x) { case Values¦.open: } }",
                "void f(int x, Values v) { switch (x) { case v¦.B: } }",
            ],
        ),
        (
            SemanticError,
            "duplicate case label `-3`",
            &["void f(int x) { switch (x) { case Values.B: case ¦-3: } }"],
        ),
    ]);
}
