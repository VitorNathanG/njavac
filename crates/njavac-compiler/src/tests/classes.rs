use super::{DecodedFullClass, decode_full_class};
use crate::CompiledClass;
use crate::codegen::decode_instructions_with_pc;
use crate::diagnostic::CompileResult;
use crate::diagnostic::DiagnosticCode::{self, CodegenError, ParseError, SemanticError};
use crate::test_library::{source_error, standard};

const FILE: &str = "Main.java";

fn compile(source: &str, source_file: &str) -> CompileResult<Vec<CompiledClass>> {
    crate::compile(source, source_file, standard()).map_err(source_error)
}

/// Check that each program is refused at its `¦`, with the code and message of
/// its row.
fn assert_refused(rows: &[(DiagnosticCode, &str, &[&str])]) {
    for (code, message, programs) in rows {
        for marked in *programs {
            let position = marked.find('¦').expect("program marks its position");
            let source = marked.replacen('¦', "", 1);
            let err = compile(&source, FILE).expect_err(&source);
            assert_eq!(
                (err.code, err.message.as_str(), err.span.start),
                (*code, *message, position),
                "{marked}"
            );
        }
    }
}

fn compile_classes(source: &str) -> Vec<(String, Vec<u8>)> {
    compile(source, FILE)
        .unwrap_or_else(|err| panic!("{source}: {:?}: {}", err.code, err.message))
        .into_iter()
        .map(|class| (class.binary_name, class.bytes))
        .collect()
}

fn compile_class(source: &str, name: &str) -> DecodedFullClass {
    let (_, bytes) = compile_classes(source)
        .into_iter()
        .find(|(class, _)| class == name)
        .unwrap_or_else(|| panic!("{source}: no class {name}"));
    decode_full_class(&bytes)
}

#[test]
fn class_declarations_are_checked_in_textual_order() {
    let file_name = "class `Other` is public, should be declared in a file named `Other.java`";
    assert_refused(&[
        (
            SemanticError,
            file_name,
            &[
                "public class Main {} public class ¦Other {}",
                "class Main {} public class ¦Other {}",
                // The first of these errors, whatever its kind.
                "class A {} public class ¦Other {} class A {}",
                // A duplicate `public` class that also has a wrong name.
                "public class ¦Other {} public class Other {}",
            ],
        ),
        (
            SemanticError,
            "duplicate class `A`",
            &[
                "class A {} class B {} class ¦A {}",
                "class A {} class ¦A {} public class Other {}",
            ],
        ),
        (
            ParseError,
            "expected `class`, found `}`",
            &["class A {} ¦}"],
        ),
    ]);
    for source in [
        "class A {}",
        "class A {} class B {}",
        "class A {} public class Main {} class B {}",
        "; class A {};; class B {} ;",
        "",
        ";;",
    ] {
        compile_classes(source);
    }
    for file in ["Main.jav", "Main.java.txt"] {
        let err = compile("class A {} class A {}", file).unwrap_err();
        assert_eq!((err.code, err.span.start), (SemanticError, 6), "{file}");
        assert!(err.message.contains("does not end in `.java`"), "{file}");
    }
}

#[test]
fn the_first_error_follows_the_order_of_the_steps() {
    assert_refused(&[
        (
            SemanticError,
            "duplicate field `x`",
            &[
                // The member headers come before any body, except those after a qualified `new`.
                "class A { int y = true; } class B { int x; int ¦x; }",
                "class A { int x; int ¦x; } class B { int y; int y; }",
            ],
        ),
        (
            SemanticError,
            "cannot assign `boolean` to `int`",
            &[
                // The bodies of a class, with its constructor cycles, come before the next class.
                "class A { int x = ¦true; } class B { int y = false; }",
                // A bad initializer that a constant of an earlier class names.
                "class A { static final int K = B.K; } class B { static final int K = ¦true; }",
            ],
        ),
        (
            SemanticError,
            "recursive constructor invocation",
            &["class A { A() { ¦this(); } } class B { int y = true; }"],
        ),
    ]);
}

#[test]
fn private_members_are_accessible_only_in_their_class() {
    assert_refused(&[
        (
            SemanticError,
            "field `x` has private access in `B`",
            &[
                "class A { int f(B b) { return b.¦x; } } class B { private int x; }",
                "class A { void f(B b) { b.¦x = 1; } } class B { private int x; }",
                "class A { void f() { B.¦x++; } } class B { private static int x; }",
                "class A { static final int K = B.¦x; } class B { private static final int x = 1; }",
            ],
        ),
        (
            SemanticError,
            "method `m` has private access in `B`",
            &[
                "class A { void f(B b) { b.¦m(); } } class B { private void m() {} }",
                "class A { void f() { B.¦m(1); } } class B { private static void m(int x) {} static void m() {} }",
                // An inaccessible member is not reported as unsuitable for a static context.
                "class A { static void f() { B.¦m(); } } class B { private void m() {} }",
            ],
        ),
        (
            SemanticError,
            "constructor `B` has private access in `B`",
            &[
                "class A { void f() { new ¦B(); } } class B { private B() {} }",
                "class A { void f() { new ¦B(1); } } class B { private B(int x) {} B() {} }",
            ],
        ),
    ]);
    compile_classes(
        "class A { int f(B b) { return b.x + b.y + b.z + b.m() + new B(1).x; } } \
         class B { int x; protected int y; public int z; protected int m() { return p; } protected B(int x) {} \
                   private int p; int g(B b) { return b.p; } }",
    );
}

#[test]
fn inaccessible_members_take_no_part_in_overload_selection() {
    let source = "class A { \
            static void f() { B.f(1); } \
            static Object g() { return new B(1); } \
         } \
         class B { \
            private static void f(int x) {} static void f(long x) {} \
            static void g() { f(1); } \
            private B(int x) {} B(long x) {} \
         }";
    let a = compile_class(source, "A");
    assert_eq!(member_operands(&a, "f"), ["B.f(J)V"]);
    assert_eq!(member_operands(&a, "g"), ["B", "B.<init>(J)V"]);
    let b = compile_class(source, "B");
    assert_eq!(member_operands(&b, "g"), ["B.f(I)V"]);
}

#[test]
fn protected_object_methods_are_accessible_only_in_their_class() {
    let clone = "method `clone` has protected access in `java.lang.Object`";
    assert_refused(&[
        (
            SemanticError,
            clone,
            &[
                "class A { void f(B b) { b.¦clone(); } } class B {}",
                "class A { void f(B b) { b.¦clone(); } } class B { Object clone(int x) { return null; } }",
                "class A { void f() { B.¦clone(); } } class B {}",
            ],
        ),
        (
            SemanticError,
            "method `finalize` has protected access in `java.lang.Object`",
            &["class A { void f(B b) { b.¦finalize(); } } class B {}"],
        ),
        (
            SemanticError,
            "unreported checked exception thrown by method `clone`",
            &["class A { void f(A a) { a.¦clone(); } } class B {}"],
        ),
    ]);
    let source = "class A { \
            static Object f(B b) { return b.clone(); } \
            static Object g(B b) { return b.clone(1); } \
         } \
         class B { protected Object clone() { return this; } Object clone(int x) { return this; } }";
    let a = compile_class(source, "A");
    assert_eq!(member_operands(&a, "f"), ["B.clone()Ljava/lang/Object;"]);
    assert_eq!(member_operands(&a, "g"), ["B.clone(I)Ljava/lang/Object;"]);
}

#[test]
fn rules_on_fields_of_the_current_class_do_not_cover_other_classes() {
    let final_x = "cannot assign a value to final variable `x`";
    assert_refused(&[
        (
            SemanticError,
            final_x,
            &[
                "class A { A(B b) { b¦.x = 1; } } class B { final int x; B() { x = 1; } }",
                "class A { static { B¦.x = 1; } } class B { static final int x; static { x = 1; } }",
                "class A { static void f() { B¦.x += 1; } } class B { static final int x = 1; }",
            ],
        ),
        (
            SemanticError,
            "variable `x` might not have been initialized",
            &[
                // The field of `A` at the same position is assigned, and that of `B` is not.
                "class A { final int x; A() { x = 1; } } class B { final int ¦x; }",
            ],
        ),
        (
            SemanticError,
            "cannot find method `missing` with 0 argument(s)",
            &["class A { void missing() {} } class B { void f() { ¦missing(); } }"],
        ),
        (
            SemanticError,
            "cannot find symbol `x`",
            &["class A { static int x; } class B { int f() { return ¦x; } }"],
        ),
    ]);
    // Neither forward references nor early construction restrict another class.
    compile_classes(
        "class A { final int a; int i = B.s; static int s = B.s + new B(1).i; A() { this(new B(2).i, B.f()); } A(int x, int y) { a = x + B.s; } } \
         class B { int i = s; static int s = A.s; B(int x) { i = x + new A().a; } static int f() { return s; } }",
    );
}

#[test]
fn different_classes_do_not_convert_to_each_other() {
    assert_refused(&[
        (
            SemanticError,
            "cannot assign `String` to `int`",
            &[
                "class A { void f(C B) { int x = B¦.k; } } class B { static int k; } class C { String k; }",
            ],
        ),
        (
            SemanticError,
            "cannot assign `B` to `A`",
            &["class A { void f(B b) { A a = ¦b; } } class B {}"],
        ),
        (
            SemanticError,
            "cannot assign `B[]` to `A[]`",
            &["class A { void f(B[] b) { A[] a = ¦b; } } class B {}"],
        ),
        (
            SemanticError,
            "incomparable types: `A` and `B`",
            &["class A { boolean f(B b) { return this ¦== b; } } class B {}"],
        ),
        (
            SemanticError,
            "incomparable types: `A[]` and `B[]`",
            &["class A { boolean f(A[] a, B[] b) { return a ¦!= b; } } class B {}"],
        ),
        (
            SemanticError,
            "cannot assign `B` to `A`",
            &["class A { void f(boolean c, B b) { A a = c ? this : ¦b; } } class B {}"],
        ),
        (
            SemanticError,
            "cannot assign `B[]` to `A[]`",
            &["class A { void f(boolean c, A[] a, B[] b) { a = c ? a : ¦b; } } class B {}"],
        ),
        (
            SemanticError,
            "cannot assign `B[]` to `Object[][]`",
            &[
                "class A { void f(boolean c, A[][] a, B[] b) { Object[][] o = c ? a : ¦b; } } class B {}",
            ],
        ),
    ]);
    compile_classes(
        "class A { void f(boolean c, A[] a, B[] b, B[][] d) { \
            Object[] o = c ? a : b; o = c ? a : d; Object[][] p = c ? new A[1][] : d; Object q = c ? this : new B(); \
         } } class B {}",
    );
}

#[test]
fn a_constant_of_another_class_is_selected_through_the_class_name() {
    assert_refused(&[
        (
            SemanticError,
            "cannot assign `int` to `byte`",
            &[
                "class A { byte b = B¦.K; } class B { static final int K = B.K; }",
                "class A { static final int K = B.K; byte b = ¦K; } class B { static final int K = A.K; }",
                "class A { byte b = new B()¦.K; } class B { static final int K = 1; }",
                // `B` is a field of `A`, not the class.
                "class A { static C B; static final int K = B.K; byte b = ¦K; } class B { static final int K = 1; } class C { static final int K = 1; }",
            ],
        ),
        (
            SemanticError,
            "non-static field `K` cannot be referenced through the class name",
            &["class A { byte b = B.¦K; } class B { final int K = 1; }"],
        ),
    ]);
    // The initializer of `B.K` is resolved in `B`, where `A` is the class.
    compile_classes(
        "class A { static C B; static final int K = 1; } class D { byte b = B.K; void f(int x) { switch (x) { case B.K: case B.L: } } } \
         class B { static final int K = A.K + 1; static final int L = B.M; static final int M = 1; } \
         class C { static final int K = 1; }",
    );
}

#[test]
fn source_classes_hide_the_implicitly_imported_ones_in_every_class() {
    assert_refused(&[
        (
            SemanticError,
            "cannot invoke `println` on a value of type `int`",
            &["class A { void f() { System.out.¦println(1); } } class System { static int out; }"],
        ),
        (
            SemanticError,
            "cannot assign `String` to `String`",
            &["class A { String s = ¦\"\"; } class String {}"],
        ),
        (
            SemanticError,
            "method `toString` has another result than the method of `java.lang.Object`",
            &["class A { public String ¦toString() { return null; } } class String {}"],
        ),
    ]);
    compile_classes(
        "class A { int f() { return Object.x + String.x; } } class Object { static int x; } class String { static int x; }",
    );
    let class = compile_class(
        "class A { static boolean equals(Object o) { return true; } String f() { new Object(); return new String(); } } class Object {} class String {}",
        "A",
    );
    let descriptors: Vec<_> = class.methods.iter().map(|it| &*it.descriptor).collect();
    assert_eq!(descriptors, ["()V", "(LObject;)Z", "()LString;"]);
}

/// The members and classes that the code of `method` names, in order.
pub(super) fn member_operands(class: &DecodedFullClass, method: &str) -> Vec<String> {
    let method = class
        .methods
        .iter()
        .find(|candidate| candidate.name == method)
        .unwrap_or_else(|| panic!("no method {method}"));
    decode_instructions_with_pc(&method.code)
        .expect("well-formed method code")
        .iter()
        .filter_map(|&(pc, _)| {
            let at = usize::from(pc);
            let index = || u16::from_be_bytes([method.code[at + 1], method.code[at + 2]]);
            match method.code[at] {
                0xb2..=0xb5 => {
                    let (owner, name, descriptor) = class.pool.fieldref(index());
                    Some(format!("{owner}.{name}:{descriptor}"))
                }
                0xb6..=0xb8 => {
                    let (owner, name, descriptor) = class.pool.methodref(index());
                    Some(format!("{owner}.{name}{descriptor}"))
                }
                0x12 => Some(class.pool.class_name(method.code[at + 1].into()).to_owned()),
                0xbb | 0xbd => Some(class.pool.class_name(index()).to_owned()),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn references_name_the_class_that_declares_the_member() {
    let source = "class A { \
            int own; \
            static int fields(B b) { b.i = 1; b.i += 2; b.i++; B.s = B.s + b.i; return B.s--; } \
            static int calls(B b) { b.m(); return B.f() + b.hashCode() + b.toString().hashCode(); } \
            static Object creation() { B[] b = new B[1]; return new B(); } \
         } \
         class B { int a; int c; int i; static int s; void m() {} static int f() { return 1; } public int hashCode() { return 1; } }";
    let a = compile_class(source, "A");
    assert_eq!(
        member_operands(&a, "fields"),
        [
            "B.i:I", "B.i:I", "B.i:I", "B.i:I", "B.i:I", "B.s:I", "B.i:I", "B.s:I", "B.s:I",
            "B.s:I",
        ]
    );
    assert_eq!(
        member_operands(&a, "calls"),
        [
            "B.m()V",
            "B.f()I",
            "B.hashCode()I",
            "java/lang/Object.toString()Ljava/lang/String;",
            "java/lang/String.hashCode()I",
        ]
    );
    assert_eq!(member_operands(&a, "creation"), ["B", "B", "B.<init>()V"]);
}

#[test]
fn a_constant_of_another_class_replaces_its_field() {
    let source = "class A { static final int K = 1; final int I = 2; \
            static int f(B b) { return K + B.K + b.I; } } \
         class B { static final int K = 1000; final int I = 2000; }";
    let a = compile_class(source, "A");
    assert_eq!(
        member_operands(&a, "f"),
        ["java/util/Objects.requireNonNull(Ljava/lang/Object;)Ljava/lang/Object;"]
    );
    let code = &a.methods.iter().find(|m| m.name == "f").unwrap().code;
    // SIPUSH 1001 and SIPUSH 2000
    assert!(code.windows(3).any(|w| w == [0x11, 0x03, 0xe9]), "{code:?}");
    assert!(code.windows(3).any(|w| w == [0x11, 0x07, 0xd0]), "{code:?}");
}

#[test]
fn each_class_has_its_own_flags_pool_and_bytes() {
    let main =
        "public class Main { static int x = 1; static String f(int a) { return a + \"m\" + x; } }";
    let zeta = "class Zeta { static int y = 2; static String f(int a, int b) { return a + \"z\" + b + Main.x; } }";
    let alpha = "class Alpha { private static final long K = 5000000000L; long k() { return K; } String s = \"alpha\" + this; }";
    let compiled = compile_classes(&format!("{main}{zeta}{alpha}"));
    let names: Vec<&str> = compiled.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Main", "Zeta", "Alpha"]);
    assert_eq!(compiled, compile_classes(&format!("{main}{zeta}{alpha}")));
    let mut reversed = compile_classes(&format!("{alpha}{zeta}{main}"));
    reversed.reverse();
    assert_eq!(compiled, reversed);

    for (name, bytes) in &compiled {
        let class = decode_full_class(bytes);
        let access = if name == "Main" { 0x0001 } else { 0 };
        assert_eq!(class.access_flags, access | 0x0020, "{name}");
        let constructor = class.methods.iter().find(|m| m.name == "<init>").unwrap();
        assert_eq!(constructor.access_flags, access, "{name}");
        assert_eq!(class.this_class, *name);
        assert_eq!(class.source_file.as_deref(), Some(FILE), "{name}");
    }
}

#[test]
fn a_class_file_limit_names_its_class_and_yields_no_class() {
    let mut fields = String::new();
    for index in 0..=u16::MAX {
        fields.push_str(&format!("int f{index};"));
    }
    let source = format!("class A {{}} class B {{ {fields} }} class C {{ {fields} }}");
    let err = compile(&source, FILE).unwrap_err();
    assert_eq!((err.code, err.span.start), (CodegenError, 17));

    // The bodies of all classes come before any class file.
    let err = compile(&format!("{source} class D {{ int x = true; }}"), FILE).unwrap_err();
    assert_eq!(err.code, SemanticError);
}

#[test]
fn a_limit_in_a_field_initializer_is_reported_at_the_declarator() {
    let (a, b) = ("a".repeat(40_000), "b".repeat(40_000));
    for modifier in ["", "static "] {
        let declarator = "s = A + B";
        let source = format!(
            "class C {{ static final String A = \"{a}\", B = \"{b}\"; \
             {modifier}Object r, {declarator}, t; }}"
        );
        let err = compile(&source, "C.java").expect_err("the text has 80,000 bytes");
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(&source[err.span.start..err.span.end], declarator);
    }
}
