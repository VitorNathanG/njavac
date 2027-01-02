//! Types with type arguments before a dot (JLS 25 §4.3, §4.5.2, §4.8).

use super::class_path::{compile, references};
use super::decode_full_class;
use super::inheritance::refuse;
use crate::diagnostic::DiagnosticCode::{
    ParseError, SemanticError, UnsupportedSemantic, UnsupportedSyntax,
};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path, nest_in};
use crate::test_library::{ClassSpec, PUBLIC};

const CLASSES: &str = "
    interface List = <E:{O}>{O}
      abstract get(){O} = ()TE;
    interface Pair = <A:{O}B:{O}>{O}
    class Texts : - List = {O}LList<{S}>;
    class Out = <T:{O}>{O}
    class Out$In
      o(){O} = ()TT;
      set({O})V = (TT;)V
    class Out$In$Leaf
      o(){O} = ()TT;
    static class Out$In$Nest
    static class Out$In$NestG = <Q:{O}>{O}
    class Out$In$NestG$Leaf
      q(){O} = ()TQ;
    class Out$Gen = <S:{O}>{O}
      o(){O} = ()TT;
      s(){O} = ()TS;
    class Out$Gen$Leaf
      o(){O} = ()TT;
      s(){O} = ()TS;
    static class Out$Stat = <S:{O}>{O}
    class Out$Stat$In
      s(){O} = ()TS;
    class Out$Res : - java/lang/AutoCloseable
      close()V throws java/lang/Exception
    class Out$ByT = <U:TT;>{O}
    class Out$ByL = <U::LList<TT;>;>{O}
    class Out$Num = <U:LNum;>{O}
    class Num
    class OneNum : Num
    class Non
    class Non$Gen = <S:{O}>{O}
      s(){O} = ()TS;
    class Non$No
    class Non$No$Gen = <S:{O}>{O}
    static class Non$St = <S:{O}>{O}
    class Non$St$In
      s(){O} = ()TS;
    class SubNon : Non = <X:{O}>LNon;
    class RawSub : Out = <X:{O}>LOut;
    class Sub : Out = <X:{O}>LOut<TX;>;
    class SubList : Out = <X:{O}>LOut<LList<TX;>;>;
    class SubText : Out = <X:{O}>LOut<{S}>;
    class Out$Gone$In
    class OfGone : Out = <X:{O}>LOut<LOut<TX;>.Gone.In;>;
    class Misfit : Out = <X:{O}>LOut<TX;TX;>;
    interface One
    static class One$Same
    interface Other
    static class Other$Same
    class Both : - One Other = <X:{O}>{O}LOne;LOther;
    class Use
      in()LOut$In; = ()LOut<{S}>.In;
      numbers()LOut$In; = ()LOut<{I}>.In;
    class Take
      static of({O})V
      static of({S})V
      static of({I})V
      static of(Ljava/lang/Long;)V";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

#[test]
fn each_place_for_a_type_takes_type_arguments_before_a_dot() {
    let (_root, library) = library();
    for member in [
        "static void m(Out<List<Out<?>.In>>.In v) { }",
        "static void m(List<Out<List<String>>.In> v) { }",
        "static void m(Out<List<List<String>>>.In v) { }",
        "void m(Use u) { final Out<String>.In v = u.in(); }",
        "void m(Use u) { for (Out<String>.In v = u.in(); ; ) { } }",
        "void m(Out<String>.Res r) throws Exception { try (Out<String>.Res v = r) { } }",
        "Out<?>.Gen<?>[] a = { };",
    ] {
        references(&library, &format!("class X {{ void f() {{ }} {member} }}"));
    }
    let created = "only the last name of a created class can have type arguments";
    refuse(
        &library,
        &[
            (
                ParseError,
                created,
                &[
                    "class X { Object o = new ¦Out<String>.In(); }",
                    "class X { Object o = new ¦Out<String>.In() { }; }",
                ],
            ),
            (
                UnsupportedSyntax,
                "parameterized type is unsupported",
                &["class X { Object o = new Out<String>.¦In<>(); }"],
            ),
            (
                ParseError,
                "expected `(`, found `.`",
                &["class X { Object o = this.new In<X>¦.B(); }"],
            ),
            (
                ParseError,
                "`var` cannot be used as a type name",
                &["class X { Out<String>.¦var.In v; }"],
            ),
        ],
    );
}

#[test]
fn a_member_class_has_the_type_arguments_before_the_dot() {
    let (_root, library) = library();
    let [object, string, integer, long] =
        ["Object", "String", "Integer", "Long"].map(|it| format!("Ljava/lang/{it};"));
    for (ty, member, parameter) in [
        ("Out<String>.In", "o", &string),
        ("Out<String>.In.Leaf", "o", &string),
        ("Out<String>.Gen<Integer>", "o", &string),
        ("Out<String>.Gen<Integer>", "s", &integer),
        ("Out<String>.Gen<Integer>.Leaf", "o", &string),
        ("Out<String>.Gen<Integer>.Leaf", "s", &integer),
        ("Out<? extends Integer>.In", "o", &integer),
        // The class around is not generic, or the name of the class takes its place.
        ("Out.Stat<String>.In", "s", &string),
        ("SubNon<Integer>.Gen<Long>", "s", &long),
        // A static class of a class without type parameters, which can have a generic one around.
        ("SubNon<Integer>.St<String>.In", "s", &string),
        ("Out<String>.In.NestG<Long>.Leaf", "q", &long),
        // The superclass has its own type arguments.
        ("Sub<Integer>.In", "o", &integer),
        ("Sub<Integer>.Gen<Long>", "o", &integer),
        ("SubList<Integer>.In", "o().get", &integer),
        ("SubText<Integer>.In", "o", &string),
        ("SubText<?>.In", "o", &string),
        ("RawSub<Integer>.In", "o", &object),
        ("RawSub<?>.In.Leaf", "o", &object),
    ] {
        let source = format!("class X {{ void f({ty} v) {{ Take.of(v.{member}()); }} }}");
        let found = references(&library, &source);
        let expected = format!("static Take.of:({parameter})V");
        assert_eq!(found.last(), Some(&expected), "{ty}");
    }
    for valid in [
        "Out<String>.In.Nest v",
        "SubNon<Integer>.No.Gen v",
        "Out<OneNum>.ByT<OneNum> v",
        "Out<?>.Num<OneNum> v",
        "Out<String>.ByL<Texts> v",
    ] {
        references(&library, &format!("class X {{ void f({valid}) {{ }} }}"));
    }
}

#[test]
fn a_wrong_selection_after_type_arguments_is_refused() {
    let (_root, library) = library();
    let refused = |code, message: &str, types: &[&str]| {
        for ty in types {
            refuse(
                &library,
                &[(code, message, &[&format!("class X {{ {ty} v; }}")])],
            );
        }
    };
    refused(
        SemanticError,
        "the static class `Stat` of a generic class cannot be selected from a type with type \
         arguments",
        &["Out<String>.¦Stat<X>", "RawSub<X>.¦Stat", "Sub<?>.¦Stat"],
    );
    let raw = |name| format!("`{name}` needs type arguments as a member of a parameterized type");
    refused(
        SemanticError,
        &raw("Gen"),
        &[
            "Out<String>.¦Gen",
            "Out<?>.¦Gen",
            "Sub<?>.¦Gen",
            "Out<String>.¦Gen.Leaf",
            "RawSub<String>.¦Gen",
            "SubNon<String>.¦Gen",
        ],
    );
    refused(SemanticError, &raw("St"), &["SubNon<String>.¦St"]);
    refused(SemanticError, &raw("NestG"), &["Out<String>.In.¦NestG"]);
    refused(
        SemanticError,
        "`Gen` cannot have type arguments as a member of a raw type",
        &["RawSub<String>.¦Gen<X>"],
    );
    refused(
        SemanticError,
        "cannot find symbol `Lost`",
        &[
            "Out<String>.¦Lost",
            "Out<String>.¦Lost.In",
            "¦Lost<String>.In",
        ],
    );
    refused(
        SemanticError,
        "`Out.Gen` has 1 type parameters, but 2 type arguments are given",
        &["Out<String>.¦Gen<X, X>"],
    );
    let outside = "the type argument is not within the bound of the type parameter `U`";
    refused(
        SemanticError,
        outside,
        &["Out<Num>.ByT<¦String>", "Out<String>.Num<¦X>"],
    );
    // No rule says what the bound means with the wildcard, or what the superclass has.
    refused(
        UnsupportedSemantic,
        "it is not known whether the type argument is within the bound of the type parameter `U`",
        &["Out<?>.ByL<¦Texts>", "Out<? extends Num>.ByT<¦OneNum>"],
    );
    refused(
        UnsupportedSemantic,
        "the type arguments that `In` gets from the class around it are unsupported",
        &[
            "Sub<?>.¦In",
            "SubList<? extends X>.¦In",
            // The class files do not fit together.
            "Misfit<X>.¦In",
        ],
    );
    refused(
        SemanticError,
        "reference to `Same` is ambiguous",
        &["Both<X>.¦Same"],
    );
}

#[test]
fn a_type_of_too_many_parts_has_no_inherited_member() {
    let (_root, library) = library();
    let mut long = "X".to_owned();
    for _ in 0..10 {
        long = format!("Pair<{long}, {long}>");
    }
    compile(&library, &[&format!("class X {{ Out<{long}>.In v; }}")]).unwrap();
    for ty in ["Sub", "SubList"] {
        let source = format!("class X {{ {ty}<{long}>.In v; }}");
        let (code, message) = super::library_members::refusal(&library, &source);
        assert_eq!(code, UnsupportedSemantic, "{message}");
    }
}

#[test]
fn values_differ_in_the_type_arguments_before_the_dot() {
    let (_root, library) = library();
    let source = |code: &str| format!("class X {{ void f(Use u, Out<?>.In any) {{ {code} }} }}");
    references(&library, &source("any = u.in(); any = u.numbers();"));
    for wrong in [
        "Out<String>.In v = u.numbers();",
        "Out<String>.In v = any;",
        "any.set(\"\");",
        "Object o = new Out<String>.In[1];",
        "Object o = u; boolean b = o instanceof Out<String>.In;",
    ] {
        let (code, message) = super::library_members::refusal(&library, &source(wrong));
        assert_eq!(code, SemanticError, "{wrong}: {message}");
    }
}

#[test]
fn a_signature_divides_the_name_after_the_first_type_arguments() {
    let (_root, library) = library();
    for (ty, expected) in [
        ("Out<String>.In.Leaf", Some("LOut<{S}>.In.Leaf;")),
        ("Out<?>.Gen<X>.Leaf[]", Some("[LOut<*>.Gen<LX;>.Leaf;")),
        ("SubList<X>.Gen<X>", Some("LOut<LList<LX;>;>.Gen<LX;>;")),
        ("List<Sub<X>.In>", Some("LList<LOut<LX;>.In;>;")),
        (
            "Out<String>.In.NestG<X>.Leaf",
            Some("LOut$In$NestG<LX;>.Leaf;"),
        ),
        ("Out.Stat<X>.In", Some("LOut$Stat<LX;>.In;")),
        // No class file tells what encloses `Gone$In`.
        ("OfGone<X>.In", Some("LOut<LOut<LX;>.Gone$In;>.In;")),
        // The superclasses have no type arguments.
        ("SubNon<X>.No", None),
        ("RawSub<X>.In.Leaf", None),
    ] {
        let source = format!("class X {{ {ty} v; }}");
        let units = compile(&library, &[&source]).unwrap();
        let class = decode_full_class(&units[0].classes[0].bytes);
        let expected = expected.map(|it| it.replace("{S}", "Ljava/lang/String;"));
        assert_eq!(class.fields[0].signature, expected, "{ty}");
    }
}

#[test]
fn a_signature_needs_binary_names_that_begin_with_the_one_of_the_outer_class() {
    let generic = "<T:Ljava/lang/Object;>Ljava/lang/Object;";
    let root = Root::with(&[
        ClassSpec::new(PUBLIC, "W")
            .signed(generic)
            .inner(PUBLIC, "Z", Some("W"), Some("In")),
        ClassSpec::new(PUBLIC, "Z").inner(PUBLIC, "Z", Some("W"), Some("In")),
    ]);
    let library = root.library(&["d"]);
    references(&library, "class X { void f(W.In v) { } }");
    refuse(
        &library,
        &[(
            UnsupportedSemantic,
            "the type arguments that `In` gets from the class around it are unsupported",
            &["class X { W<X>.¦In v; }"],
        )],
    );
    // A simple name can have a dollar sign.
    let root = Root::with(&[
        nest_in("W", ClassSpec::new(PUBLIC, "W"), PUBLIC, "A$B").signed(generic),
        nest_in("W", ClassSpec::new(PUBLIC, "W$A$B"), PUBLIC, "A$B").signed(generic),
    ]);
    let source = "class X { W<X>.A$B<X> v; }";
    let units = compile(&root.library(&["d"]), &[source]).unwrap();
    let class = decode_full_class(&units[0].classes[0].bytes);
    let expected = Some("LW<LX;>.A$B<LX;>;");
    assert_eq!(class.fields[0].signature.as_deref(), expected);
}
