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
      field damaged LList; = LList<Lgone/C<{S}>;>;
      nested()LList; = ()LList<LList<-{S}>;>;
      g()LG; = ()LG<{S}>;
      ints()LG; = ()LG<[I>;
      thrown()LThrows; = ()LThrows<LX$1Own;>;
      inner()LThrows; = ()LThrows<LX$1$Own;>;
      deepFirst()LMap; = ()LMap<LDeep<{S}>;{I}>;
      deepLast()LMap; = ()LMap<{I}LDeep<{S}>;>;
    class Take
      static own(LList;)V = (LList<LX$1Own;>;)V
      static lost(LList;)V = (LList<Lgone/C;>;)V
      static hidden(LList;)V = (LList<Llogging/internal/Other;>;)V
      static objects(LList;)V = (LList<{O}>;)V
      static any(LList;)V = (LList<*>;)V
      static row(LList;)V = (LList<LOuter<[I>.Base;>;)V
      static row({O})V
      static deepFirst(LMap;)V = (LMap<+LMap<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;{S}>;)V
      static deepLast(LMap;)V = (LMap<{S}+LMap<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;>;)V
    ";

const MISMATCH: &str = "a mismatch in the class files in";
const TYPE_ARGUMENT: &str = "a type argument whose effect is not known in a call of";

/// `CLASSES` and `classes` with a damaged class file for `gone.C`.
fn library(classes: &str) -> (Root, Library) {
    let (root, _) = class_path(&format!("{CLASSES}{classes}"));
    root.write("d/gone/C.class", b"damaged");
    let library = root.library(&["d"]);
    (root, library)
}

/// The declarations of `count` type parameters.
fn parameters(count: usize) -> String {
    (0..count).map(|it| format!("T{it}:{{O}}")).collect()
}

/// A class `name` with `count` type parameters.
fn with_parameters(name: &str, count: usize) -> String {
    format!("class {name} = <{}>{{O}}\n", parameters(count))
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{
            static void list(List x) {{ }}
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
    // The class is the type of a value, or its type parameters are counted.
    for code in ["u.lost().get();", "Object o = u.damaged;"] {
        let (path, _) = library_failure(&library, &in_method(code));
        assert!(path.unwrap().ends_with("d/gone/C.class"), "{code}");
    }
}

#[test]
fn a_damaged_file_of_an_enclosing_class_is_named() {
    let (root, _) = class_path(
        "class Outer = <T:{O}>{O}
         class Outer$In
         class Use
           field inner LOuter$In; = LOuter<{S}>.In;",
    );
    let path = root.write("d/Outer.class", &[]);
    let source = "class X { Object f(Use u) { return u.inner; } }";
    let expected = (Some(path), "the class file is cut off".to_owned());
    assert_eq!(library_failure(&root.library(&["d"]), source), expected);
}

#[test]
fn a_type_needs_the_type_parameters_for_its_arguments() {
    let classes = |class: &str| {
        class_path(&format!(
            "{class}
             class Old : Foo = LFoo<{{S}}>;
             class OfFoo : Box = LBox<LFoo<{{S}}>;>;
             class BelowOfFoo : OfFoo
             class Gone$Sub : Foo = LFoo<{{S}}>;
             class OfInner : Outer$In = LOuter<{{S}}{{S}}>.In;
             class Deep = <T:LBox<LFoo<{{S}}>;>;U:{{I}}>{{O}}
               get()LBox; = ()TT;
               other(){{I}} = ()TU;
               take(LFoo;)V = (LFoo<{{S}}>;)V
             class Box = <T:{{O}}>{{O}}
               field value {{O}} = TT;
             class Outer = <T:{{O}}>{{O}}
             class Outer$In
             static class Outer$Trait
             class Use
               one(LFoo;)V = (LFoo<*>;)V
               one({{O}})V
               pair(LFoo;)V = (LFoo<**>;)V
               pair({{O}})V
               nested(LBox;)V = (LBox<+LBox<-LFoo<*>;>;>;)V
               nested({{O}})V
               static array([LFoo;)V = ([LFoo<*>;)V
               static array({{O}})V
               inner(LOuter$In;)V = (LOuter<**>.In;)V
               inner({{O}})V
               levels(LOuter$In;)V = (LOuter<*>.In<*>;)V
               level(LOuter$In;)V = (LOuter.In<*>;)V
               ofOuter(LOuter$In;)V = (LOuter<*>.In;)V
               ofOuter({{O}})V
               box(LBox;)V = (LBox<*>;)V
               box({{O}})V
               lists(LBox;)V = (LBox<Lgone/C<{{S}}>;>;)V
               field typed LFoo; = LFoo<{{S}}>;
               boxed()LBox; = ()LBox<LFoo<{{S}}>;>;
               raw()LFoo;
               pairs()LFoo; = ()LFoo<{{S}}{{I}}>;
               sub()LGone$Sub;
               source(LOwn;)V = (LOwn<{{S}}>;)V
               old()LOld;
               ofFoo()LOfFoo;
               belowOfFoo()LBelowOfFoo;
               lost(LGone$Sub;)V = (LGone$Sub<*>;)V
               lost({{O}})V
               ofInner()LOfInner;
               deep()LDeep; = ()LDeep<**>;
               bound(LDeep;)V = (LDeep<+LBox<*>;*>;)V
               bound({{O}})V
               sub(LGone$Sub;)V = (LGone<{{S}}>.Sub;)V
               trait(LOuter$Trait;)V = (LOuter<*>.Trait;)V
               field ints LBox; = LBox<{{I}}>;
               rawDeep()LDeep;
               any()LBox; = ()LBox<*>;"
        ))
    };
    let in_class = |code: &str| format!("class X {{ void f(Use u) {{ {code} }} }}");
    let refuse_in = |library: &Library, code: &str, place: &str| {
        let (found, message) = refusal(library, &in_class(code));
        assert_eq!(found, UnsupportedSemantic, "{code}: {message}");
        let expected = format!("{MISMATCH} {place} is unsupported");
        assert_eq!(message, expected, "{code}");
    };
    let (_root, lost) = classes("class Foo");
    let (_root_of_more, more) = classes("class Foo = <A:{O}B:{O}>{O}");
    for library in [&lost, &more] {
        for (code, place) in [
            ("Object o = u.typed;", "the type of field `typed`"),
            ("u.boxed();", "the result of method `boxed`"),
            ("u.one(u.raw());", "a call of method `one`"),
            ("u.nested(u.any());", "a call of method `nested`"),
            ("Use.array(null);", "a call of method `array`"),
            ("Object o = u.ofFoo().value;", "the type of field `value`"),
            ("u.box(u.belowOfFoo());", "a call of method `box`"),
            ("u.deep().get();", "the result of method `get`"),
            // All bounds of the class count.
            ("u.deep().other();", "the result of method `other`"),
            ("u.bound(u.deep());", "a call of method `bound`"),
        ] {
            refuse_in(library, code, place);
        }
    }
    // The class of the source has no type parameters.
    let source = "class Own { } class X { void f(Use u) { u.source(null); } }";
    let expected = format!("{MISMATCH} a call of method `source` is unsupported");
    assert_eq!(refusal(&more, source), (UnsupportedSemantic, expected));
    // The arguments that the superclass gets are for other type parameters, too.
    refuse_in(&more, "u.pair(u.old());", "a call of method `pair`");
    for (code, place) in [
        // That counts more than the missing file of an enclosing class.
        ("u.pair(u.sub());", "a call of method `pair`"),
        // The class has no type parameters, whatever its missing enclosing class has.
        ("u.lost(u.sub());", "a call of method `lost`"),
        ("u.inner(null);", "a call of method `inner`"),
        ("u.levels(null);", "a call of method `levels`"),
        ("u.level(null);", "a call of method `level`"),
        ("u.trait(null);", "a call of method `trait`"),
        ("u.ofOuter(u.ofInner());", "a call of method `ofOuter`"),
    ] {
        refuse_in(&more, code, place);
    }
    for (code, method) in [
        ("u.pair(u.pairs());", "virtual Use.pair:(LFoo;)V"),
        // A class that is missing decides nothing.
        ("u.lists(null);", "virtual Use.lists:(LBox;)V"),
        ("u.sub(null);", "virtual Use.sub:(LGone$Sub;)V"),
        // An assignment is not refused for type arguments that are not known.
        ("u.ints = u.ofFoo();", "putfield Use.ints:LBox;"),
        // A raw type has erased bounds.
        ("u.rawDeep().get();", "virtual Deep.get:()LBox;"),
        ("u.rawDeep().take(null);", "virtual Deep.take:(LFoo;)V"),
        // No array takes the argument, whatever its type arguments are.
        ("Use.array(1);", "static Use.array:(Ljava/lang/Object;)V"),
    ] {
        let found = references(&more, &in_class(code));
        assert!(found.contains(&method.to_owned()), "{code}: {found:?}");
    }
}

#[test]
fn a_conditional_keeps_arguments_with_equal_parts() {
    let (_root, library) = library("");
    let nested = "list((c ? u.nested() : u.nested()).get());";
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
        // Two lists, and the class and its arguments.
        ("", "take(u.lost())", 1021),
        // A capture counts for its type variable and for its type arguments.
        ("+", "take(u.lost())", 1020),
        // `Map` and twice the argument, a class with its arguments. One type more would add two.
        ("", "twice(u.deepFirst())", 510),
    ] {
        let method = |name: &str, count: usize| {
            let arguments = "{S}".repeat(count);
            format!("{name}()LSame; = ()LSame<{start}L{name}<{arguments}>;>;\n")
        };
        let classes = format!(
            "{}{}class Sizes\n{}{}",
            with_parameters("most", most),
            with_parameters("more", most + 1),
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

/// The type argument of `List`, which has twice 512 types, is only known as its class.
#[test]
fn a_class_with_more_than_1024_types_keeps_its_name() {
    let arguments = "{S}".repeat(511);
    let (_root, library) = library(&format!(
        "interface Both : - List = <A:{{O}}B:{{O}}>{{O}}LList<TA;>;
         interface Twice : - List = <T:{{O}}>{{O}}LList<LBoth<TT;TT;>;>;
         interface Vast : - List = <{vast}>{{O}}LList<{{S}}>;
         interface Huge : - List = {{O}}LList<LVast<{more}>;>;
         class Large
           huge()LHuge;
           twice()LTwice; = ()LTwice<LMany<{arguments}>;>;
         {many}",
        many = with_parameters("Many", 511),
        vast = parameters(1100),
        more = "{S}".repeat(1100),
    ));
    select(&library, "list(new Large().huge().get());", "(LList;)V");
    select(&library, "list(new Large().twice().get());", "(LList;)V");
}

#[test]
fn arguments_are_compared_in_order_until_the_limit() {
    let (_root, library) = library("");
    let (code, message) = refusal(&library, &in_method("Take.deepLast(u.deepLast());"));
    assert_eq!(code, SemanticError, "{message}");
    let limit = "a limit of the compiler on types in a call of";
    refuse(&library, "Take.deepFirst(u.deepFirst());", limit);
}

/// The 50 types that `Wide` gives its supertype count for each value of the type `Wide`.
#[test]
fn a_comparison_has_4096_steps() {
    for (count, is_compared) in [(123, true), (124, false)] {
        let nested =
            |wide: &str, text: &str| format!("LAll<{}{}>;", wide.repeat(70), text.repeat(count));
        let from = nested("LWide;", "{S}");
        let to = nested("+LShort<+LBig;>;", "+{C}");
        let (_root, library) = library(&format!(
            "{}{}class Short = <T:{{O}}>{{O}}
             class Wide : Short = LShort<LBig<{}>;>;
             class Values
               static give()LAll; = (){from}
               static take(LAll;)V = ({to})V",
            with_parameters("All", 70 + count),
            with_parameters("Big", 50),
            "{S}".repeat(50),
        ));
        let code = "Values.take(Values.give());";
        if is_compared {
            select(&library, code, "(LAll;)V");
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

/// The supertypes of `Own` are known only after the expression around it.
#[test]
fn a_class_after_a_qualified_new_with_the_name_from_a_class_file_is_thrown() {
    let (_root, library) = library("");
    let own = "Object g() { return this.new In() { class Own extends RuntimeException { } }; }";
    let class = |members: &str| format!("class X {{ class In {{ }} {members} }}");
    let call = "void f(Use u) { u.inner().run(); }";
    let caught = "void f(Use u) { try { u.inner().run(); } catch (Exception e) { } }";
    let (code, message) = refusal(&library, &class(&format!("{call} {own}")));
    assert_eq!(code, UnsupportedSemantic, "{message}");
    assert!(
        message.contains("an exception of an unknown type"),
        "{message}"
    );
    for members in [format!("{caught} {own}"), format!("{own} {call}")] {
        let accepted = compile(&library, &[&class(&members)]);
        assert!(accepted.is_ok(), "{members}: {accepted:?}");
    }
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
