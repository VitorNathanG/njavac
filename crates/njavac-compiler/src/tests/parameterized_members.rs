//! Fields, parameters and results with type arguments: their syntax, their use, and their place in
//! class files (JLS 25 §8.3, §8.4.1, §8.4.2, §8.4.5, §8.4.8, §9.3, JVMS 25 §4.7.9).

use super::class_path::{compile, references};
use super::library_members::refusal;
use super::units::assert_refused;
use super::{DecodedFullClass, decode_full_class};
use crate::diagnostic::DiagnosticCode::{self, CodegenError, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface Coll = <E:{O}>{O}
      abstract get(){O} = ()TE;
      abstract add({O})V = (TE;)V
    interface L : - Coll = <E:{O}>{O}LColl<TE;>;
    class Arr : - L = <E:{O}>{O}LL<TE;>;
      get(){O} = ()TE;
      add({O})V = (TE;)V
    class Num = <N:Ljava/lang/Number;>{O}
    interface Map = <K:{O}V:{O}>{O}
    interface Map$Entry = <K:{O}V:{O}>{O}
    class Base
      m(LL;)LL; = (LL<{S}>;)LL<{S}>;
      static s()LL; = ()LL<{S}>;
    class Sink
      static take({S})V
      static take({O})V";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn assert_refusals(code: DiagnosticCode, message: &str, sources: &[&str]) {
    let (_root, library) = library();
    for source in sources {
        let found = refusal(&library, source);
        assert_eq!(found, (code, message.to_owned()), "{source}");
    }
}

fn assert_compiles(library: &Library, source: &str) {
    let units = compile(library, &[source]);
    assert!(units.is_ok(), "{source}: {units:?}");
}

#[test]
fn each_member_takes_type_arguments_that_fit() {
    let (_root, library) = library();
    for (before, after) in [
        ("class X { ", " f; }"),
        ("interface X { ", " F = null; }"),
        ("class X { void f(int n, final ", " x) { } }"),
        ("class X { X(", " x) { } }"),
        ("abstract class X { abstract ", " f(); }"),
    ] {
        let source = |ty| format!("{before}{ty}{after}");
        assert_compiles(&library, &source("L<? extends Num<Integer>>"));
        let found = refusal(&library, &source("Num<String>"));
        let message = "the type argument is not within the bound of the type parameter `N`";
        assert_eq!(found, (SemanticError, message.to_owned()), "{before}");
    }
}

#[test]
fn each_member_takes_an_array_of_a_parameterized_type() {
    let (_root, library) = library();
    let take = "Sink.take(x[0].get())";
    for source in [
        format!("class X {{ L<String>[] x; void f() {{ {take}; }} }}"),
        format!("class X {{ L<String> y, x[]; void f() {{ {take}; }} }}"),
        format!("interface X {{ L<String>[] x = null; default void f() {{ {take}; }} }}"),
        format!("class X {{ void f(L<String>[] x) {{ {take}; }} }}"),
        format!("class X {{ void f(L<String> x[]) {{ {take}; }} }}"),
        format!("class X {{ void f(L<String>... x) {{ {take}; }} }}"),
        format!("class X {{ void f(int n, final L<String>... x) {{ {take}; }} }}"),
        "abstract class X { abstract L<String>[] g(); void f() { Sink.take(g()[0].get()); } }"
            .to_owned(),
        "abstract class X { abstract L<String> g()[]; void f() { Sink.take(g()[0].get()); } }"
            .to_owned(),
    ] {
        let found = references(&library, &source);
        let expected = "static Sink.take:(Ljava/lang/String;)V";
        assert_eq!(found.last().unwrap(), expected, "{source}");
    }
}

#[test]
fn a_call_by_variable_arity_compares_each_argument_with_the_element_type() {
    let (_root, library) = library();
    let source = |args: &str| {
        format!(
            "class X {{ static void g(L<String>... x) {{ }} \
             void f(L<String> a, L<Integer> b, L<String>[] c, L raw) {{ g({args}); }} }}"
        )
    };
    for args in ["", "a", "a, raw, null", "c", "null"] {
        assert_eq!(
            references(&library, &source(args)).last().unwrap(),
            "static X.g:([LL;)V",
            "{args}"
        );
    }
    for args in ["b", "a, b", "a, c"] {
        let found = refusal(&library, &source(args));
        assert_eq!(found.0, SemanticError, "{args}");
    }
}

#[test]
fn a_field_has_its_declared_type() {
    let fields = |code: &str| {
        format!(
            "class P {{ L<String> strings; L<Integer> ints; L<?> any; \
             Comparable<String> text; Comparable<Integer> number; \
             L<?> any() {{ return any; }} }} \
             class X extends P {{ void f() {{ {code} }} }}"
        )
    };
    let (_root, library) = library();
    for code in [
        "any = strings;",
        "this.any = strings;",
        "L<? super String> x = strings;",
        "strings = (L) ints;",
        "text += \"\";",
    ] {
        assert_compiles(&library, &fields(code));
    }
    for code in [
        "strings = ints;",
        "super.strings = this.ints;",
        "any.add(any.get());",
        "this.any.add(this.any.get());",
        "any().add(any().get());",
        "number += \"\";",
        "(any = strings).add(\"\");",
        "strings.get().intValue();",
    ] {
        assert_eq!(refusal(&library, &fields(code)).0, SemanticError, "{code}");
    }
}

#[test]
fn a_value_for_a_member_needs_fitting_type_arguments() {
    let (_root, library) = library();
    let declared = "class P { P(L<String> x) { } static void g(L<String> x) { } }";
    for (ty, is_accepted) in [
        ("L<String>", true),
        ("Arr<String>", true),
        ("L", true),
        ("L<Integer>", false),
        ("L<?>", false),
    ] {
        for code in [
            format!("class X {{ void f({ty} x) {{ P.g(x); }} }}"),
            format!("class X {{ Object f({ty} x) {{ return new P(x); }} }}"),
            format!("class X {{ Object f({ty} x) {{ return new P(x) {{ }}; }} }}"),
            format!("class X extends P {{ X({ty} x) {{ super(x); }} }}"),
            format!("class X {{ L<String> f({ty} x) {{ return x; }} }}"),
        ] {
            let source = format!("{code} {declared}");
            if is_accepted {
                assert_compiles(&library, &source);
            } else {
                assert_eq!(refusal(&library, &source).0, SemanticError, "{source}");
            }
        }
    }
}

#[test]
fn an_unchecked_argument_erases_the_result() {
    let source = |code: &str| {
        format!(
            "class X {{ static L<String> g(L<String> x) {{ return x; }} \
             static L<String> h(L<?> x) {{ return null; }} \
             void f(L raw) {{ L<String> typed = g(raw); {code} }} }}"
        )
    };
    let (_root, library) = library();
    for (code, expected) in [
        ("Sink.take(g(typed).get());", "(Ljava/lang/String;)V"),
        ("Sink.take(g(raw).get());", "(Ljava/lang/Object;)V"),
        ("Sink.take(g(g(raw)).get());", "(Ljava/lang/Object;)V"),
        // The conversion to a type whose argument is `?` is unchecked, too.
        ("Sink.take(h(typed).get());", "(Ljava/lang/String;)V"),
        ("Sink.take(h(raw).get());", "(Ljava/lang/Object;)V"),
    ] {
        let found = references(&library, &source(code));
        assert!(
            found.last().unwrap().ends_with(expected),
            "{code}: {found:?}"
        );
    }
}

#[test]
fn type_arguments_decide_which_method_is_called() {
    let (_root, library) = library();
    let source = |ty: &str| {
        format!(
            "class X {{ void f({ty} x) {{ g(x); }} static void g(Object x) {{ }} \
             static void g(Coll<String> x) {{ }} static void g(L<Integer> x) {{ }} }}"
        )
    };
    for (ty, expected) in [
        ("L<String>", "static X.g:(LColl;)V"),
        ("Arr<Integer>", "static X.g:(LL;)V"),
        ("L<Object>", "static X.g:(Ljava/lang/Object;)V"),
    ] {
        assert_eq!(references(&library, &source(ty)), [expected], "{ty}");
    }
}

#[test]
fn a_left_out_bound_has_the_same_method_of_the_source() {
    let (_root, library) = class_path(
        "interface L = <E:{O}>{O}
         interface Top
         interface Left : - Top
         class Hold = <T::LLeft;>{O}
           get()LLeft; = ()TT;",
    );
    let source = "class X { void f(Hold<? extends Right> x, L<String> y) { x.get().m(y); } } \
        interface Right extends Left { } interface Top { L<String> m(L<String> x); }";
    let found = references(&library, source);
    assert!(found.last().unwrap().ends_with(".m:(LL;)LL;"), "{found:?}");
}

#[test]
fn methods_of_one_class_differ_in_their_erasure() {
    assert_refused(
        SemanticError,
        "duplicate method signature `m`",
        &["class X { void m(Comparable<String> x) { } void ¦m(Comparable<Integer> x) { } }"],
    );
    assert_refused(
        SemanticError,
        "duplicate method signature `m`",
        &["class X { void m(Comparable<String>[] x) { } void ¦m(Comparable<Integer>... x) { } }"],
    );
    assert_refused(
        SemanticError,
        "duplicate constructor signature",
        &["class X { X(Comparable<String> x) { } ¦X(Comparable x) { } }"],
    );
}

#[test]
fn a_method_overrides_one_with_its_signature_or_the_erasure() {
    let over_strings = |own: &str| {
        format!(
            "class P {{ void m(L<String> x) {{ }} static void s(L<String> x) {{ }} \
             void m(L<String>... x) {{ }} }} \
             class X extends P {{ {own} }}"
        )
    };
    let clash = "`m` has the erased parameters of a method of `P` that it does not override";
    for own in [
        "void m(L<Integer> x) { }",
        "void m(L<?> x) { }",
        "void m(L<Integer>[] x) { }",
    ] {
        assert_refusals(SemanticError, clash, &[&over_strings(own)]);
    }
    assert_refusals(
        SemanticError,
        "`s` has the erased parameters of a method of `P` that it does not override",
        &[&over_strings("static void s(L<Integer> x) { }")],
    );
    assert_refusals(
        SemanticError,
        clash,
        &["class P { void m(L x) { } } class X extends P { void m(L<String> x) { } }"],
    );
    assert_refusals(
        SemanticError,
        "`m` has the erased parameters of a method of `Base` that it does not override",
        &["class X extends Base { public L<String> m(L<Integer> x) { return null; } }"],
    );
    let (_root, library) = library();
    for own in [
        "@Override void m(L<String> x) { } static void s(L<String> x) { }",
        "@Override void m(L x) { }",
        "@Override void m(L<String>[] x) { }",
        "@Override void m(L... x) { }",
    ] {
        assert_compiles(&library, &over_strings(own));
    }
    // The erased method in the middle hides the type arguments of the one above.
    assert_refusals(
        SemanticError,
        "`m` has the erased parameters of a method of `Y` that it does not override",
        &[
            "class P { void m(L<String> x) { } } class Y extends P { void m(L x) { } } \
           class X extends Y { void m(L<String> x) { } }",
        ],
    );
}

#[test]
fn a_result_can_take_the_place_of_the_overridden_one() {
    let source = |modifier: &str, own: &str| {
        format!(
            "class P {{ {modifier} L<String> m() {{ return null; }} }} \
             class X extends P {{ {modifier} {own} m() {{ return null; }} }}"
        )
    };
    let message = "method `m` has another result than the method of `P`";
    let (_root, library) = library();
    for modifier in ["", "static"] {
        for own in ["L<Integer>", "Arr<Integer>", "L<?>"] {
            assert_refusals(SemanticError, message, &[&source(modifier, own)]);
        }
        for own in ["L<String>", "Arr<String>", "L", "Arr"] {
            assert_compiles(&library, &source(modifier, own));
        }
        let arrays = |own| source(modifier, own).replace("L<String> m()", "L<String>[] m()");
        assert_refusals(
            SemanticError,
            message,
            &[&arrays("Arr<Integer>[]"), &arrays("L")],
        );
        for own in ["Arr<String>[]", "L[]"] {
            assert_compiles(&library, &arrays(own));
        }
    }
}

#[test]
fn inherited_methods_with_one_erasure_fit_together() {
    let (_root, library) = library();
    for source in [
        // Each order of the signatures is allowed between abstract methods.
        "abstract class X implements I, J { } \
         interface I { void m(L x); } interface J { void m(L<String> x); }",
        "abstract class X implements J, I { } \
         interface I { void m(L x); } interface J { void m(L<String> x); }",
        "class X extends P implements I { } class P { public void m(L x) { } } \
         interface I { void m(L<String> x); }",
    ] {
        assert_compiles(&library, source);
    }
    assert_refusals(
        SemanticError,
        "`m` of `P` has the erased parameters of a method of `I` that it does not override",
        &[
            "class X extends P implements I { } class P { public void m(L<String> x) { } } \
           interface I { void m(L x); }",
        ],
    );
    for (first, second, message) in [
        (
            "void m(L<Integer> x);",
            "void m(L<String> x);",
            "`m` of `J` has the erased parameters of a method of `I` that it does not override",
        ),
        (
            "default void m(L x) { }",
            "void m(L<String> x);",
            "class `X` inherits a default method `m` and another one from `J` and `I`",
        ),
        (
            "L<Integer> m();",
            "L<String> m();",
            "the methods `m` of `J` and `I` have incompatible results",
        ),
    ] {
        let source = format!(
            "abstract class X implements I, J {{ }} \
             interface I {{ {first} }} interface J {{ {second} }}"
        );
        let found = refusal(&library, &source);
        assert_eq!(found, (SemanticError, message.to_owned()), "{source}");
    }
}

#[test]
fn a_call_is_refused_if_the_jvm_finds_a_private_method_for_it() {
    assert_refusals(
        UnsupportedSemantic,
        "a call of method `m` of an interface beside one of a superclass that is not inherited or \
         accessible is unsupported",
        &[
            "class X { static class P { private void m(L<String> x) { } } \
           interface I { default void m(L<Integer> x) { } } \
           static class Q extends P implements I { } \
           void f(Q q, L<Integer> x) { q.m(x); } }",
        ],
    );
}

fn class_named(library: &Library, source: &str, name: &str) -> DecodedFullClass {
    let units = compile(library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    let class = units[0].classes.iter().find(|it| it.binary_name == name);
    decode_full_class(&class.unwrap().bytes)
}

#[test]
fn a_member_with_type_arguments_has_a_signature() {
    let (_root, library) = library();
    for (ty, expected) in [
        ("L<String>", "LL<Ljava/lang/String;>;"),
        ("L<?>", "LL<*>;"),
        ("L<? extends Object>", "LL<*>;"),
        ("L<? extends X>", "LL<+LX;>;"),
        ("L<? super String[][]>", "LL<-[[Ljava/lang/String;>;"),
        ("L<int[]>", "LL<[I>;"),
        ("L<L<String>[]>", "LL<[LL<Ljava/lang/String;>;>;"),
        ("L<String>[][]", "[[LL<Ljava/lang/String;>;"),
        ("Map<L<L<?>>, X.In>", "LMap<LL<LL<*>;>;LX$In;>;"),
        (
            "Map.Entry<String, L<X>[]>",
            "LMap$Entry<Ljava/lang/String;[LL<LX;>;>;",
        ),
    ] {
        let source = format!(
            "abstract class X {{ class In {{ }} {ty} f; int n; \
             abstract {ty} m(int a, {ty} b, String[] c) throws Exception; \
             X({ty} a) {{ }} abstract void none(L a); X() {{ }} }}"
        );
        let class = class_named(&library, &source, "X");
        let fields: Vec<_> = class
            .fields
            .iter()
            .map(|it| it.signature.as_deref())
            .collect();
        assert_eq!(fields, [Some(expected), None]);
        let method = format!("(I{expected}[Ljava/lang/String;){expected}");
        let methods = class.methods.iter();
        let methods: Vec<_> = methods.map(|it| it.signature.as_deref()).collect();
        let constructor = format!("({expected})V");
        assert_eq!(methods, [Some(&*method), Some(&*constructor), None, None]);
    }
}

#[test]
fn only_declared_parameters_are_in_a_signature() {
    let (_root, library) = library();
    let source = "class X { \
        class In { In(int a, L<String> b) { } } \
        void m(L<String> captured) { \
            class Local { Local(L<Integer> own) { } Object g() { return captured; } } \
            class Plain { Object g() { return captured; } } \
            new In(1, captured) { Object g() { return captured; } }; \
        } }";
    for (name, descriptor, expected) in [
        ("X$In", "(LX;ILL;)V", Some("(ILL<Ljava/lang/String;>;)V")),
        (
            "X$1Local",
            "(LX;LL;LL;)V",
            Some("(LL<Ljava/lang/Integer;>;)V"),
        ),
        ("X$1Plain", "(LX;LL;)V", None),
        ("X$1", "(LX;ILL;LL;)V", None),
    ] {
        let class = class_named(&library, source, name);
        let constructor = class.methods.iter().find(|it| it.name == "<init>").unwrap();
        assert_eq!(constructor.descriptor, descriptor, "{name}");
        assert_eq!(constructor.signature.as_deref(), expected, "{name}");
        let synthetic = class
            .fields
            .iter()
            .filter(|it| it.access_flags & 0x1000 != 0);
        assert!(synthetic.clone().all(|it| it.signature.is_none()), "{name}");
    }
}

#[test]
fn a_signature_has_a_greatest_length() {
    let (_root, library) = library();
    let source = |doublings| {
        let mut ty = "X".to_owned();
        for _ in 0..doublings {
            ty = format!("Map<{ty}, {ty}>");
        }
        format!("class X {{ {ty} f; }}")
    };
    // `X` takes 3 bytes, and each `Map` 7 bytes beside its arguments.
    assert_compiles(&library, &source(12));
    assert_eq!(refusal(&library, &source(13)).0, CodegenError);
}
