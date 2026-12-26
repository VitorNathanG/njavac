//! Type arguments that class files name in signatures, where only their names or their number count
//! (JLS 25 §4.5).

use super::class_path::{compile, library_failure, references};
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface Coll = <E:{O}>{O}
    interface List : - Coll = <E:{O}>{O}LColl<TE;>;
      abstract get(){O} = ()TE;
      abstract size()I
    interface Names : - List = {O}LList<{S}>;
    interface Map = <K:{O}V:{O}>{O}
    class Outer = <T:{O}>{O}
    class Outer$Base
    interface G = <T:{O}>{O}
      abstract inner()LList; = ()LList<LOuter<TT;>.Base;>;
      abstract grid()LList; = ()LList<[TT;>;
    interface Same = <T:{O}>{O}
      abstract take(LList;)V = (LList<LList<TT;>;>;)V
      abstract take({O})V
      abstract twice(LMap;)V = (LMap<TT;TT;>;)V
      abstract twice({O})V
    interface Throws = <E:Ljava/lang/Exception;>{O}
      abstract run()V throws java/lang/Exception = ()V^TE;
    class Base
      m()LX$1Own;
    class Deep : - Map = <X:{O}>{O}LMap<LMap<-LDeep<LDeep<TX;>;>;-LDeep<LDeep<TX;>;>;>;LMap<-LDeep<LDeep<TX;>;>;-LDeep<LDeep<TX;>;>;>;>;
    class Use
      local()LList; = ()LList<LX$1Own;>;
      lost()LList; = ()LList<Lgone/C;>;
      hidden()LList; = ()LList<Llogging/internal/Other;>;
      typed()LList; = ()LList<LNames<{I}>;>;
      plain()LList; = ()LList<LNames;>;
      one()LList; = ()LList<LMap<{S}>;>;
      nested()LList; = ()LList<LList<-{S}>;>;
      g()LG; = ()LG<{S}>;
      ints()LG; = ()LG<[I>;
      thrown()LThrows; = ()LThrows<LX$1Own;>;
      deepFirst()LMap; = ()LMap<LDeep<{S}>;{I}>;
      deepLast()LMap; = ()LMap<{I}LDeep<{S}>;>;
    class Take
      static own(LList;)V = (LList<LX$1Own;>;)V
      static lost(LList;)V = (LList<Lgone/C;>;)V
      static hidden(LList;)V = (LList<Llogging/internal/Other;>;)V
      static names(LList;)V = (LList<LNames;>;)V
      static names({O})V
      static bounded(LList;)V = (LList<+LNames<{I}>;>;)V
      static map(LList;)V = (LList<LMap<{S}{S}>;>;)V
      static map({O})V
      static objects(LList;)V = (LList<{O}>;)V
      static any(LList;)V = (LList<*>;)V
      static row(LList;)V = (LList<LOuter<[I>.Base;>;)V
      static row({O})V
      static deepFirst(LMap;)V = (LMap<+LMap<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;{S}>;)V
      static deepLast(LMap;)V = (LMap<{S}+LMap<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;>;)V
    ";

const MISMATCH: &str = "a mismatch in the class files in a call of";
const TYPE_ARGUMENT: &str = "a type argument whose effect is not known in a call of";

/// `CLASSES` and `classes` with a damaged class file for `gone.C`.
fn library(classes: &str) -> (Root, Library) {
    let (root, _) = class_path(&format!("{CLASSES}{classes}"));
    root.write("d/gone/C.class", b"damaged");
    let library = root.library(&["d"]);
    (root, library)
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{
            static void o(Object x) {{ }} static void o(List x) {{ }}
            static void o(Outer.Base x) {{ }}
            void f(Use u, boolean c) {{ {code} }}
        }}"
    )
}

/// The last call of `code` has the descriptor.
fn select(library: &Library, code: &str, descriptor: &str) {
    let found = references(library, &in_method(code));
    let (_, last) = found.last().unwrap().split_once(':').unwrap();
    assert_eq!(last, descriptor, "{code}");
}

fn refuse(library: &Library, code: &str, reason: &str) {
    let (found, message) = refusal(library, &in_method(code));
    assert_eq!(found, UnsupportedSemantic, "{code}: {message}");
    assert!(message.contains(reason), "{code}: {message}");
}

#[test]
fn equal_names_need_no_class() {
    let (_root, library) = library("");
    for code in [
        // The name of a local class, which a class file cannot mean.
        "class Own { } Take.own(u.local());",
        "Take.lost(u.lost());",
        "Take.any(u.lost());",
        // A class of the JDK that is not exported.
        "Take.hidden(u.hidden());",
    ] {
        select(&library, code, "(LList;)V");
    }
    select(&library, "u.lost().size();", "()I");
    // The class is the type of a value.
    let (path, _) = library_failure(&library, &in_method("u.lost().get();"));
    assert!(path.unwrap().ends_with("d/gone/C.class"));
}

#[test]
fn a_class_keeps_arguments_that_do_not_fit_its_type_parameters_inside_another_type() {
    let (_root, library) = library("");
    select(&library, "Take.names(u.plain());", "(LList;)V");
    select(&library, "Take.names(u.typed());", "(Ljava/lang/Object;)V");
    refuse(&library, "Take.bounded(u.plain());", MISMATCH);
    refuse(&library, "Take.map(u.one());", MISMATCH);
}

#[test]
fn a_conditional_keeps_arguments_with_equal_parts() {
    let (_root, library) = library("");
    // The argument of `Outer` is not known.
    let inner = "o((c ? u.g().inner() : u.g().inner()).get());";
    select(&library, inner, "(LOuter$Base;)V");
    let nested = "o((c ? u.nested() : u.nested()).get());";
    select(&library, nested, "(LList;)V");
}

/// The argument of `Outer` is not known, but it is a reference type.
#[test]
fn an_unknown_argument_can_be_an_array_of_a_primitive_type() {
    let (_root, library) = library("");
    refuse(&library, "Take.row(u.ints().inner());", TYPE_ARGUMENT);
}

#[test]
fn an_array_with_too_many_dimensions_is_an_unknown_argument() {
    let classes = format!("class Cubes\n g()LG; = ()LG<{}{{S}}>;", "[".repeat(255));
    let (_root, library) = library(&classes);
    let of = |method: &str, value: &str| format!("Take.{method}({value}.g().grid());");
    let (code, message) = refusal(&library, &in_method(&of("objects", "u")));
    assert_eq!(code, SemanticError, "{message}");
    refuse(&library, &of("objects", "new Cubes()"), TYPE_ARGUMENT);
    select(&library, &of("any", "new Cubes()"), "(LList;)V");
}

/// The type of the receiver never has more than 1,024 types itself.
#[test]
fn a_parameter_can_have_1024_types() {
    for (start, call, most) in [
        // Two lists, `Map` and its arguments, whose number is not that of its type parameters.
        ("", "take(u.lost())", 1021),
        // A capture counts for its type variable and for its type arguments.
        ("+", "take(u.lost())", 1020),
        // `Map` and twice the argument. One type more would add two.
        ("", "twice(u.deepFirst())", 510),
    ] {
        let method = |name: &str, count: usize| {
            let arguments = "{S}".repeat(count);
            format!("{name}()LSame; = ()LSame<{start}LMap<{arguments}>;>;\n")
        };
        let classes = format!(
            "class Sizes\n{}{}",
            method("most", most),
            method("more", most + 1)
        );
        let (_root, library) = library(&classes);
        let most = format!("new Sizes().most().{call};");
        select(&library, &most, "(Ljava/lang/Object;)V");
        refuse(
            &library,
            &format!("new Sizes().more().{call};"),
            TYPE_ARGUMENT,
        );
    }
}

/// The type argument of `List`, which has twice 512 types, is only known as a `List`.
#[test]
fn a_class_with_more_than_1024_types_keeps_its_name() {
    let arguments = "{S}".repeat(511);
    let (_root, library) = library(&format!(
        "interface Twice : - List = <T:{{O}}>{{O}}LList<LList<TT;TT;>;>;
         interface Huge : - List = {{O}}LList<LList<{more}>;>;
         class Large
           huge()LHuge;
           twice()LTwice; = ()LTwice<LMap<{arguments}>;>;",
        more = "{S}".repeat(1100),
    ));
    select(&library, "o(new Large().huge().get());", "(LList;)V");
    select(&library, "o(new Large().twice().get());", "(LList;)V");
}

#[test]
fn arguments_are_compared_in_order_until_the_limit() {
    let (_root, library) = library("");
    let (code, message) = refusal(&library, &in_method("Take.deepLast(u.deepLast());"));
    assert_eq!(code, SemanticError, "{message}");
    let limit = "a limit of the compiler on types in a call of";
    refuse(&library, "Take.deepFirst(u.deepFirst());", limit);
}

/// The equal arguments of `Big` count for each of the 13 levels, and `count` more once.
#[test]
fn a_comparison_has_4096_steps() {
    let parameters: String = (0..39).map(|it| format!("P{it}:{{O}}")).collect();
    let big = format!("LBig<{}>;", "{S}".repeat(39));
    for (count, is_compared) in [(352, true), (353, false)] {
        let more = "{S}".repeat(count);
        let nested = |innermost: &str| {
            let inner = (1..13).fold(innermost.to_owned(), |ty, _| format!("LMap<+{ty}{big}>;"));
            format!("LMap<+{inner}{big}{more}>;")
        };
        let (from, to) = (nested("{S}"), nested("Ljava/lang/CharSequence;"));
        let (_root, library) = library(&format!(
            "class Big = <{parameters}>{{O}}
             class Levels
               static give()LMap; = (){from}
               static take(LMap;)V = ({to})V"
        ));
        let code = "Levels.take(Levels.give());";
        if is_compared {
            select(&library, code, "(LMap;)V");
        } else {
            let limit = "a limit of the compiler on types in a call of";
            refuse(&library, code, limit);
        }
    }
}

/// Only the names of exceptions are compared, so the local class counts here.
#[test]
fn a_local_class_with_the_name_from_a_class_file_is_thrown() {
    let (_root, library) = library("");
    let code = "class Own extends Exception { } try { u.thrown().run(); } catch (Own e) { }";
    select(&library, code, "()V");
}

/// Only the names of equal results are compared, so the local class counts here.
#[test]
fn a_local_class_with_the_name_from_a_class_file_is_the_result() {
    let (_root, library) = library("");
    let class = |result: &str| {
        in_method(&format!(
            "class Own {{ }} class D extends Base {{ public {result} m() {{ return null; }} }}"
        ))
    };
    let accepted = compile(&library, &[&class("Own")]);
    assert!(accepted.is_ok(), "{accepted:?}");
    let (code, message) = refusal(&library, &class("Object"));
    assert_eq!(code, SemanticError, "{message}");
    assert!(message.contains("has another result than"), "{message}");
}
