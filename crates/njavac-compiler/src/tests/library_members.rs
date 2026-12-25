use super::class_path::{Root, compile, references};
use super::inheritance::{accept, method, nest_in, refuse};
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::{
    ABSTRACT, ClassSpec, INTERFACE, PRIVATE, PUBLIC, STATIC, SYNTHETIC, VARARGS,
};

const UNDECIDED: &str =
    "class files that leave open which methods `m` a class inherits are unsupported";
const GENERIC: &str = "a generic or inaccessible type in a call of method `m` is unsupported";
const NOT_INHERITED: &str = "a call of method `m` of an interface beside one of a superclass that is not inherited or accessible is unsupported";
const ERASED: &str = "has the erased parameters of a method of";
const OTHER_METHOD: &str = "a call of method `m` for which the JVM finds another method with its descriptor is unsupported";

/// A class path from lines such as these, where `-` is `Object`, the types after `=` are
/// signatures, and a class with `$` in its name is a member class, which the class before it
/// declares. Its constructor takes the enclosing instance unless it is `static`. A class or method
/// is `public` unless it is `package` or `private`, and a method has a body unless it is
/// `abstract`. `bridge` makes it synthetic, and it calls the method with the descriptor after `>`.
/// `{O}`, `{C}`, `{S}`, and `{I}` stand for `Object`, `CharSequence`, `String`, and `Integer`:
///
/// ```text
/// class D : Outer$In I = LOuter<{S}>.In;LI;
///   varargs m([{O})V = ([TE;)V
///   run()V throws java/lang/Exception,java/lang/Error = ()V^TE;^Ljava/lang/Error;
/// ```
pub(super) fn class_path(text: &str) -> (Root, Library) {
    let text = text
        .replace("{O}", "Ljava/lang/Object;")
        .replace("{C}", "Ljava/lang/CharSequence;")
        .replace("{S}", "Ljava/lang/String;")
        .replace("{I}", "Ljava/lang/Integer;");
    let mut classes: Vec<ClassSpec> = Vec::new();
    for line in text.lines().map(str::trim).filter(|it| !it.is_empty()) {
        let (line, signature) = match line.split_once(" = ") {
            Some((line, signature)) => (line, Some(signature)),
            None => (line, None),
        };
        let (line, called) = match line.split_once(" > ") {
            Some((line, called)) => (line, Some(called)),
            None => (line, None),
        };
        let (line, thrown) = match line.split_once(" throws ") {
            Some((line, thrown)) => (line, Some(thrown)),
            None => (line, None),
        };
        let words: Vec<&str> = line.split(' ').collect();
        if let Some(at) = words
            .iter()
            .position(|it| ["class", "interface"].contains(it))
        {
            let name = words[at + 1];
            let mut flags = if words[0] == "package" { 0 } else { PUBLIC };
            if words[at] == "interface" {
                flags |= INTERFACE | ABSTRACT;
            } else if words[0] == "abstract" {
                flags |= ABSTRACT;
            }
            let mut spec = ClassSpec::new(flags, name);
            if let Some((outer, simple)) = name.rsplit_once('$') {
                let is_static = words[0] == "static";
                let flags = flags & PUBLIC | if is_static { STATIC } else { 0 };
                spec = nest_in(outer, spec, flags, simple);
                if let Some(at) = classes.iter().position(|it| it.name == outer) {
                    let declaring = classes.remove(at);
                    classes.insert(at, nest_in(outer, declaring, flags, simple));
                }
            }
            // A colon comes before the supertypes.
            if let Some((superclass, interfaces)) = words.get(at + 3..).and_then(<[_]>::split_first)
            {
                if *superclass != "-" {
                    spec = spec.extends(superclass);
                }
                spec = spec.implements(interfaces);
            }
            if let Some(signature) = signature {
                spec = spec.signed(signature);
            }
            if words[at] == "class" {
                let enclosing = name.rsplit_once('$').filter(|_| words[0] != "static");
                let parameter = enclosing.map(|(outer, _)| format!("L{outer};"));
                let descriptor = format!("({})V", parameter.unwrap_or_default());
                spec = spec.method(PUBLIC, "<init>", &descriptor);
            }
            classes.push(spec);
        } else {
            let (method, modifiers) = words.split_last().unwrap();
            let is_not_public = modifiers.contains(&"package") || modifiers.contains(&"private");
            let mut flags = if is_not_public { 0 } else { PUBLIC };
            for modifier in modifiers {
                flags |= match *modifier {
                    "private" => PRIVATE,
                    "static" => STATIC,
                    "abstract" => ABSTRACT,
                    "varargs" => VARARGS,
                    "bridge" => SYNTHETIC,
                    "package" => 0,
                    other => panic!("{other}"),
                };
            }
            let (name, _) = method.split_once('(').unwrap();
            let mut spec = classes.pop().unwrap();
            spec = spec.method(flags, name, &method[name.len()..]);
            if let Some(signature) = signature {
                spec = spec.signed(signature);
            }
            if let Some(thrown) = thrown {
                spec = spec.throws(&thrown.split(',').collect::<Vec<_>>());
            }
            if let Some(called) = called {
                spec = spec.passes_on(called);
            }
            classes.push(spec);
        }
    }
    let root = Root::with(&classes);
    let library = root.library(&["d"]);
    (root, library)
}

/// The descriptor of the method `m` that the method `f` of a source calls.
fn called(library: &Library, source: &str) -> String {
    let references = references(library, source);
    let [reference] = &references[..] else {
        panic!("{source}: {references:?}");
    };
    reference.split_once(".m:").unwrap().1.to_owned()
}

pub(super) fn refusal(library: &Library, source: &str) -> (DiagnosticCode, String) {
    match compile(library, &[source]) {
        Err(CompileError::Source(error)) => (error.diagnostic.code, error.diagnostic.message),
        other => panic!("{source}: {other:?}"),
    }
}

const OBJECTS: &str = "([Ljava/lang/Object;)V";
const TEXTS: &str = "([Ljava/lang/CharSequence;)V";
const STRINGS: &str = "([Ljava/lang/String;)V";

/// An inner class with an array of the type parameter of its enclosing class.
const OUTER: &str = "
    class Outer = <E:{O}>{O}
    class Outer$In
      m([{O})V = ([TE;)V
      varargs m([{C})V
    interface I
      varargs m([{S})V
    ";
const LIST: &str = "
    interface p/Coll = <E:{O}>{O}
    interface p/List : - p/Coll = <E:{O}>{O}Lp/Coll<TE;>;
    ";

#[test]
fn exact_type_arguments_tell_which_methods_a_class_has() {
    // The superclass has a method with an array and one of variable arity. The first one
    // takes the place of the method of the interface if the signatures are equal.
    for (name, classes, expected) in [
        (
            "argument of the enclosing class",
            "class D : Outer$In I = LOuter<{S}>.In;LI;",
            TEXTS,
        ),
        (
            "another argument",
            "class D : Outer$In I = LOuter<{I}>.In;LI;",
            STRINGS,
        ),
        ("raw enclosing class", "class D : Outer$In I", STRINGS),
        (
            "raw type below the class that has replaced the method",
            "class R : Outer$In I = <X:{O}>LOuter<{S}>.In;LI;
             class D : R",
            TEXTS,
        ),
    ] {
        let (_root, library) = class_path(&format!("{OUTER}{classes}"));
        let source = "class X { void f(D d) { d.m(\"\", \"\"); } }";
        assert_eq!(called(&library, source), expected, "{name}");
    }
    let (_root, library) = class_path(&format!("{OUTER}class D : Outer$In = LOuter<{{S}}>.In;"));
    let source = "class X extends D implements I { void f() { m(\"\", \"\"); } }";
    assert_eq!(called(&library, source), TEXTS);
}

#[test]
fn a_type_variable_belongs_to_the_innermost_declaration() {
    for (name, classes, expected) in [
        (
            "parameter of the inner class",
            "class Outer = <T:{O}>{O}
             class Outer$In = <T:{O}>{O}
               m([{O})V = ([TT;)V
               varargs m([{C})V
             class D : Outer$In I = LOuter<{I}>.In<{S}>;LI;",
            TEXTS,
        ),
        (
            "enclosing class as the superclass",
            "class Outer = <E:{O}>{O}
               m([{O})V = ([TE;)V
               varargs m([{C})V
             class Outer$In : Outer = <T:{O}>LOuter<TT;>;
             class D : Outer$In I = LOuter<{I}>.In<{S}>;LI;",
            TEXTS,
        ),
        (
            "raw class two levels out",
            "class Outer = <E:{C}>{O}
             class Outer$Mid
             class Outer$Mid$In
               m([{C})V = ([TE;)V
               varargs m([{O})V
             class D : Outer$Mid$In J",
            OBJECTS,
        ),
        (
            "parameter of the method inside an argument",
            "class A = <U:{O}>{O}
               m([Lp/List;)V = <U:{O}>([Lp/List<TU;>;)V
               varargs m([{O})V
             class D : A K = LA<{S}>;LK;",
            OBJECTS,
        ),
    ] {
        // `K.m` would make the call unsupported if `D` had it.
        let text = format!(
            "{LIST}{classes}
             interface I
               varargs m([{{S}})V
             interface J
               varargs m([{{C}})V
             interface K
               varargs m([Lp/List;)V = <V:{{O}}>([Lp/List<TV;>;)V"
        );
        let (_root, library) = class_path(&text);
        let source = "class X { void f(D d) { d.m(\"\", \"\"); } }";
        assert_eq!(called(&library, source), expected, "{name}");
    }
}

#[test]
fn arguments_are_compared_at_every_depth() {
    let superclass = |parameter: &str| {
        format!(
            "class A = <S:{{O}}T:{{O}}>{{O}}
               m([Lp/Map;)V = ([{parameter})V
               varargs m([{{O}})V"
        )
    };
    let map = "interface p/Map = <K:{O}V:{O}>{O}
               class p/Box = <E:{O}>{O}
               class p/Box$In";
    for (name, parameter, arguments, other, is_replaced) in [
        (
            "swapped",
            "Lp/Map<TS;TT;>;",
            "{I}{S}",
            "Lp/Map<{S}{I}>;",
            true,
        ),
        (
            "not swapped",
            "Lp/Map<TS;TT;>;",
            "{S}{I}",
            "Lp/Map<{S}{I}>;",
            false,
        ),
        (
            "nested bound that becomes `Object`",
            "Lp/Map<Lp/Map<+TS;*>;TT;>;",
            "{S}{O}",
            "Lp/Map<Lp/Map<**>;{S}>;",
            true,
        ),
        (
            "bound that stays",
            "Lp/Map<+TS;TT;>;",
            "{S}{C}",
            "Lp/Map<*{S}>;",
            false,
        ),
        (
            "lower bound",
            "Lp/Map<-TS;TT;>;",
            "{S}{C}",
            "Lp/Map<-{C}{S}>;",
            true,
        ),
        (
            "array argument",
            "Lp/Map<[TS;TT;>;",
            "{S}[I",
            "Lp/Map<[[I{S}>;",
            true,
        ),
        (
            "argument of an enclosing class",
            "Lp/Map<Lp/Box<{I}>.In;TT;>;",
            "{S}{I}",
            "Lp/Map<Lp/Box<{I}>.In;{S}>;",
            true,
        ),
        (
            "argument of the inner class instead",
            "Lp/Map<Lp/Box<{I}>.In;TT;>;",
            "{S}{I}",
            "Lp/Map<Lp/Box.In<{I}>;{S}>;",
            false,
        ),
    ] {
        // Two arguments that are maps fit both methods of variable arity.
        let text = format!(
            "{map}
             {}
             interface J
               varargs m([Lp/Map;)V = ([{other})V
             class B : A = <S:{{O}}T:{{O}}>LA<TT;TS;>;
             class D : B J = LB<{arguments}>;LJ;",
            superclass(parameter)
        );
        let (_root, library) = class_path(&text);
        let source = "class X { void f(D d, p.Map a) { d.m(a, a); } }";
        if is_replaced {
            assert_eq!(called(&library, source), OBJECTS, "{name}");
        } else {
            // The method of the interface has type arguments in its parameter.
            let expected = (UnsupportedSemantic, GENERIC.to_owned());
            assert_eq!(refusal(&library, source), expected, "{name}");
        }
    }
}

#[test]
fn a_class_does_not_have_what_its_supertypes_replaced() {
    for (name, classes, expected) in [
        (
            "interface that a superclass implements with another method",
            "interface J
               varargs m([{S})V
               varargs m([{O})V
             interface L : - J
               m([{S})V
             class D : - L
             class C : D J",
            OBJECTS,
        ),
        (
            "subinterface named beside the interface",
            "interface J
               varargs m([{S})V
               varargs m([{O})V
             interface L : - J
               m([{S})V
             class C : - J L",
            OBJECTS,
        ),
        (
            "static method of an interface",
            "interface J
               varargs m([{S})V
               varargs m([{O})V
             interface L : - J
               static varargs m([{S})V
             class C : - L",
            OBJECTS,
        ),
        (
            "static method of an interface that the class names again",
            "interface J
               varargs m([{S})V
               varargs m([{O})V
             interface L : - J
               static varargs m([{S})V
             class C : - L J",
            STRINGS,
        ),
        (
            "private method of an interface that the class names again",
            "interface J
               varargs m([{S})V
               varargs m([{O})V
             interface L : - J
               private varargs m([{S})V
             class C : - L J",
            STRINGS,
        ),
        (
            "private method of an interface",
            "interface J
               varargs m([{S})V
               varargs m([{O})V
             interface L : - J
               private varargs m([{S})V
             class C : - L",
            OBJECTS,
        ),
        (
            "raw superclass",
            "class A = <T:{C}>{O}
               m([{C})V = ([TT;)V
               varargs m([{O})V
             interface J
               varargs m([{C})V
             class C : A J",
            OBJECTS,
        ),
        (
            "package access in the package",
            "class p/A = <T:{C}>{O}
               package m([{C})V = ([TT;)V
               varargs m([{O})V
             interface p/J
               varargs m([{S})V
             class p/B : p/A p/J = Lp/A<{S}>;Lp/J;
             class C : p/B",
            OBJECTS,
        ),
        (
            "package access in another package",
            "class p/A = <T:{C}>{O}
               package m([{C})V = ([TT;)V
               varargs m([{O})V
             interface p/J
               varargs m([{S})V
             class C : p/A p/J = Lp/A<{S}>;Lp/J;",
            STRINGS,
        ),
        (
            "public method across packages",
            "class p/A = <T:{C}>{O}
               m([{C})V = ([TT;)V
               varargs m([{O})V
             interface p/J
               varargs m([{S})V
             class C : p/A p/J = Lp/A<{S}>;Lp/J;",
            OBJECTS,
        ),
    ] {
        let (_root, library) = class_path(classes);
        let source = "class X { void f(C c) { c.m(\"\", \"\"); } }";
        assert_eq!(called(&library, source), expected, "{name}");
    }
}

#[test]
fn type_parameters_of_methods_belong_to_the_signature() {
    // The erasures of all these are equal.
    for (name, own, other, is_implementation) in [
        ("equal", "<U:{O}>({S}TU;)V", "<V:{O}>({S}TV;)V", true),
        (
            "another second bound",
            "<U:{O}:{C}>({S}TU;)V",
            "<V:{O}>({S}TV;)V",
            false,
        ),
        (
            "order of the bounds",
            "<U:{O}:{C}:LI;>({S}TU;)V",
            "<V:{O}:LI;:{C}>({S}TV;)V",
            true,
        ),
        (
            "no type parameters below some",
            "({S}{O})V",
            "<V:{O}>({S}TV;)V",
            true,
        ),
        (
            "type parameters below none",
            "<U:{O}>({S}TU;)V",
            "({S}{O})V",
            false,
        ),
    ] {
        let (_root, library) = class_path(&format!(
            "interface I
             interface J
               m({{S}}{{O}})V = {other}
             class A
               m({{S}}{{O}})V = {own}"
        ));
        let source = "class X extends A implements J { }";
        if is_implementation {
            compile(&library, &[source]).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        } else {
            let (code, message) = refusal(&library, source);
            assert_eq!(code, SemanticError, "{name}");
            assert!(message.contains(ERASED), "{name}: {message}");
        }
    }
    // `U` of the method is not `U` of the class, for which `B` names its own.
    let (_root, library) = class_path(
        "class A = <T:{O}>{O}
           m({O}{O})V = <U:{O}>(TU;TT;)V
         class B : A = <U:{O}>LA<TU;>;
         interface J
           m({O}{S})V = <V:{O}>(TV;{S})V
         class D : B = LB<{S}>;",
    );
    compile(&library, &["class X extends D implements J { }"]).unwrap();
}

#[test]
fn a_name_without_an_answer_is_refused_where_the_answer_matters() {
    let unreadable = "
        class A
          m([{S}I)V = ([{S})V
          m({S})V
          n({S})V
        class B : A
          m([{S}I)V
          n({S})V
        class C : B";
    let (_root, library) = class_path(unreadable);
    let undecided = (UnsupportedSemantic, UNDECIDED.to_owned());
    for source in [
        "class X { void f(B b) { b.m(\"\"); } }",
        "class X { void f(C c) { c.m(\"\"); } }",
        "class X extends C { void f() { super.m(\"\"); } }",
        "class X extends C { public void m(String s) { } }",
        // The name of the superclass hides that of the enclosing class.
        "class X { void m(int i) { } class In extends C { void f() { m(1); } } }",
    ] {
        assert_eq!(refusal(&library, source), undecided, "{source}");
    }
    for source in [
        "class X { void f(A a) { a.m(\"\"); } }",
        "class X { void f(C c) { c.n(\"\"); } }",
        "class X extends C { void f() { n(\"\"); } }",
    ] {
        compile(&library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    let (_root, library) = class_path(
        "class p/A
           static m([{S}I)V = ([{S})V
         class p/B : p/A
           static m([{S}I)V",
    );
    let source = "import static p.B.m; class X { void f() { m(null, 1); } }";
    assert_eq!(refusal(&library, source), undecided);
    // The import finds a member, so its name is not an error.
    compile(&library, &["import static p.B.m; class X { }"]).unwrap();
    // The class does not have the method with package access, whatever overrides it.
    let (_root, library) = class_path(
        "class p/A
           package m([{S}I)V = ([{S})V
         class q/M : p/A
         class p/B : q/M
           m([{S}I)V
           m({S})V",
    );
    let source = "class X { void f(p.B b) { b.m(\"\"); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;)V");
    // The class could need a method that calls the one of the superclass.
    let (_root, library) = class_path(
        "class p/A
           m([{S}I)V = ([{S})V
         package class p/B : p/A
           m([{S}I)V",
    );
    // The JVM runs the right method, whichever of the two signatures is meant.
    compile(&library, &["package p; class X extends B { }"]).unwrap();
    let source = "package p; public class X extends B { }";
    assert_eq!(refusal(&library, source), undecided);
}

#[test]
fn ways_with_different_types_leave_only_their_name_open() {
    // The class `R` is raw below `D`, but `Known` is not generic and keeps its argument.
    let (_root, library) = class_path(
        "interface I = <T:{O}>{O}
           varargs m([{O})V = ([TT;)V
           n()V
         class R : - I = <X:{O}>{O}LI<TX;>;
         interface Known : - I = {O}LI<{S}>;
         class D : R Known
         class E : D
           m([{S})V",
    );
    assert_eq!(
        refusal(&library, "class X { void f(E e) { e.m(\"\", \"\"); } }"),
        (UnsupportedSemantic, UNDECIDED.to_owned())
    );
    let references = references(&library, "class X { void f(E e) { e.n(); } }");
    assert_eq!(references, ["virtual E.n:()V"]);
}

#[test]
fn unknown_types_matter_only_where_they_decide() {
    let undecided = (UnsupportedSemantic, UNDECIDED.to_owned());
    // The class file of `Gone` is missing.
    let inner = "
        class Gone$In
          m({O})V = (TE;)V
          m({S}I)V
        class D : Gone$In I = LGone<{S}>.In;LI;
        interface I
          m({S}I)V
        interface J
          m({S})V";
    let (_root, library) = class_path(inner);
    let source = "class X { void f(D d) { d.m(\"\", 1); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;I)V");
    // Both methods have one parameter, and one of them an unknown type.
    let source = "class X extends D implements J { }";
    assert_eq!(refusal(&library, source), undecided);
    let (_root, library) = class_path(
        "interface A
           abstract m({S}I)V = ({S})V
         interface B
           abstract m({O}I)V",
    );
    let source = "abstract class X implements A, B { }";
    let generic = "inheriting the generic method `m` from `B` and `A` is unsupported";
    let expected = (UnsupportedSemantic, generic.to_owned());
    assert_eq!(refusal(&library, source), expected);
    // The second arguments differ, whatever the first one is.
    let (_root, library) = class_path(
        "interface p/Map = <K:{O}V:{O}>{O}
         class Gone$In
           m([Lp/Map;)V = ([Lp/Map<TE;{S}>;)V
           varargs m([{O})V
         interface I
           varargs m([Lp/Map;)V = ([Lp/Map<{S}{I}>;)V
         class D : Gone$In = LGone<{S}>.In;
         class E : D I",
    );
    let source = "class X { void f(E e, p.Map a) { e.m(a, a); } }";
    let expected = (UnsupportedSemantic, GENERIC.to_owned());
    assert_eq!(refusal(&library, source), expected);

    // A supertype has no wildcards as arguments.
    let (_root, library) = class_path(
        "interface I = <T:{O}>{O}
           m({O})V = (TT;)V
           m({S}I)V
         class D : - I = {O}LI<+{S}>;
           m({S})V
         class E : - I = {O}LI<*>;
         interface F : - I = {O}LI<*>;
         interface G : - I = {O}LI<{S}>;",
    );
    // It is not certain that the arguments differ.
    compile(&library, &["abstract class X implements F, G { }"]).unwrap();
    let source = "class X { void f(D d) { d.m(\"\"); } }";
    assert_eq!(refusal(&library, source).1, UNDECIDED);
    let source = "class X { void f(E e) { e.m(\"\", 1); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;I)V");

    // The type of the parameter in `B` would have 300 dimensions.
    let (many, more) = ("[".repeat(200), "[".repeat(100));
    let (_root, library) = class_path(&format!(
        "class A = <T:{{O}}>{{O}}
           m({many}{{O}})V = ({many}TT;)V
         class B : A = <U:{{O}}>LA<{more}TU;>;
           m({{S}})V"
    ));
    let source = "class X { void f(B b) { b.m(\"\"); } }";
    assert_eq!(refusal(&library, source), undecided);
}

#[test]
fn large_types_and_hierarchies_take_no_long_time() {
    // Each class doubles the size of the argument.
    let mut classes = "
        interface p/Pair = <A:{O}B:{O}>{O}
        class C0 = <T:{O}>{O}
          m({O})V = (TT;)V
          m({S}I)V
        "
    .to_owned();
    for level in 1..=40 {
        let below = level - 1;
        classes += &format!("class C{level} : C{below} = <T:{{O}}>LC{below}<Lp/Pair<TT;TT;>;>;\n");
    }
    classes += "
        class D : C40 = LC40<{S}>;
          m({S}I)V
        class E : C40 = LC40<{S}>;
          m(Lp/Pair;)V = (Lp/Pair<{S}{S}>;)V
        ";
    let (_root, library) = class_path(&classes);
    let source = "class X { void f(D d) { d.m(\"\", 1); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;I)V");
    // Types that are too large are unknown.
    let undecided = (UnsupportedSemantic, UNDECIDED.to_owned());
    let source = "class X { void f(E e, p.Pair p) { e.m(p); } }";
    assert_eq!(refusal(&library, source), undecided);

    // The number of types of the method doubles on each level.
    let mut classes = "
        interface p/Box = <T:{O}>{O}
        interface p/Cell = <T:{O}>{O}
        interface P0 = <T:{O}>{O}
          m({O})V = (TT;)V
          m({S}I)V
        "
    .to_owned();
    for level in 1..=40 {
        let below = level - 1;
        for (name, ty) in [("A", "Box"), ("B", "Cell")] {
            classes += &format!(
                "interface {name}{level} : - P{below} = <T:{{O}}>{{O}}LP{below}<Lp/{ty}<TT;>;>;\n"
            );
        }
        classes += &format!(
            "interface P{level} : - A{level} B{level} = <T:{{O}}>{{O}}LA{level}<TT;>;LB{level}<TT;>;\n"
        );
    }
    classes += "interface Q : - P40 = {O}LP40<{S}>;\n  m({S})V\n";
    let (_root, library) = class_path(&classes);
    let source = "class X { void f(P40 p) { p.m(\"\", 1); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;I)V");
    let source = "class X { void f(Q q) { q.m(null); } }";
    assert_eq!(refusal(&library, source), undecided);

    // Each interface extends both of the level above, so the ways double.
    let mut classes = "
        interface A0
          m({S})V
        interface B0
          m({S}I)V
        "
    .to_owned();
    for level in 1..=40 {
        let below = level - 1;
        for name in ["A", "B"] {
            classes += &format!("interface {name}{level} : - A{below} B{below}\n");
        }
    }
    classes += "class D : - A40 B40\n";
    let (_root, library) = class_path(&classes);
    let source = "class X { void f(D d) { d.m(\"\", 1); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;I)V");
}

#[test]
fn a_source_class_checks_exact_types() {
    let (_root, library) = class_path(&format!(
        "{LIST}
         interface Sink = <T:{{O}}>{{O}}
           m()V
         interface Step : - Sink = <S:{{O}}>{{O}}LSink<Lp/List<TS;>;>;
         interface Other : - Sink = <S:{{O}}>{{O}}LSink<Lp/List<TS;>;>;
         interface StepOfString : - Step = {{O}}LStep<{{S}}>;
         interface OtherOfInteger : - Other = {{O}}LOther<{{I}}>;
         interface SinkOfList : - Sink = {{O}}LSink<Lp/List<{{S}}>;>;
         interface Texts
           m(Lp/List;)V = (Lp/List<{{S}}>;)V
         interface Lists
           m(Lp/List;)V
         class Outer = <E:{{O}}>{{O}}
         abstract class Base = <T:{{O}}>{{O}}
           abstract m({{O}})V = (TT;)V
         abstract class Outer$In : Base = LBase<TE;>;
         class Outer$Full : Outer$In = LOuter<TE;>.In;
           m({{O}})V = (TE;)V
         class Filled : Outer$Full = LOuter<{{S}}>.Full;
         class Outer$Sinking : - Sink = {{O}}LSink<Lp/List<TE;>;>;
         class OfInteger : Outer$Sinking = LOuter<{{I}}>.Sinking;
         interface Raw
           abstract make()Lp/List;
         interface Exact
           abstract make()Lp/List; = ()Lp/List<{{S}}>;"
    ));
    for source in [
        // The same supertype on two ways.
        "class X implements StepOfString, SinkOfList { }",
        "class X extends Filled { }",
        // A result without arguments fits one with some.
        "abstract class X implements Raw, Exact { }",
    ] {
        compile(&library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    for source in [
        "class X implements StepOfString, OtherOfInteger { }",
        "class X extends OfInteger implements StepOfString { }",
    ] {
        let expected = "class `X` inherits `Sink` with different type arguments";
        let expected = (SemanticError, expected.to_owned());
        assert_eq!(refusal(&library, source), expected, "{source}");
    }
    // Each interface has another type for `Sink`. That of the first one is not known.
    let types = (1..=9).map(|dims| {
        let dims = "[".repeat(dims);
        format!(
            "interface I{} : - Sink = {{O}}LSink<{dims}{{S}}>;\n",
            dims.len()
        )
    });
    let sink = "interface Sink = <T:{O}>{O}\n interface I0 : - Sink = {O}LSink<*>;\n";
    let (_root, many) = class_path(&(sink.to_owned() + &types.collect::<String>()));
    for count in [2, 9] {
        let all: Vec<String> = (0..=count).map(|it| format!("I{it}")).collect();
        let (code, message) = refusal(
            &many,
            &format!("class X implements {} {{ }}", all.join(", ")),
        );
        assert_eq!(code, SemanticError, "{count}");
        assert!(
            message.contains("inherits `Sink` with different"),
            "{message}"
        );
    }
    // The signature without arguments is a subsignature, but both are `default`.
    for source in [
        "class X implements Texts, Lists { }",
        "class X implements Lists, Texts { }",
    ] {
        let (code, message) = refusal(&library, source);
        assert_eq!(code, SemanticError, "{source}");
        let expected = "class `X` inherits a default method `m` and another one";
        assert!(message.starts_with(expected), "{source}: {message}");
    }
}

#[test]
fn an_abstract_method_can_override_one_with_another_result() {
    let (_root, library) = class_path(
        "class Node
           copy()LNode;
         abstract class Shape : Node
           abstract copy()LShape;",
    );
    compile(&library, &["abstract class X extends Shape { }"]).unwrap();
}

#[test]
fn an_abstract_method_with_package_access_can_be_implemented_by_its_class() {
    let class = |method: &str, bridge: &str| {
        class_path(&format!(
            "abstract class p/A = <T:{{O}}>{{O}}
               package abstract m({{O}})V = (TT;)V
               {method}
             abstract class p/B : p/A = Lp/A<{{S}}>;
               {bridge}"
        ))
    };
    let source = "class X extends p.B { }";
    // Both methods have one signature in `p.B`, which has only the concrete one.
    let (_root, library) = class("m({S})V", "bridge m({O})V > ({S})V");
    compile(&library, &[source]).unwrap();
    // A call of the abstract method would fail.
    let (_root, library) = class("m({S})V", "");
    let bridge =
        "inheriting the method `m` that overrides that of `p.A` without a bridge is unsupported";
    let expected = (UnsupportedSemantic, bridge.to_owned());
    assert_eq!(refusal(&library, source), expected);
    let (_root, library) = class("m({S}I)V", "");
    let missing = "class `X` does not implement the abstract method `m` of `p.A`";
    let expected = (SemanticError, missing.to_owned());
    assert_eq!(refusal(&library, source), expected);
}

#[test]
fn a_method_overrides_from_the_class_that_shows_it() {
    // The raw type `R` erases the parameter of the method of `A`, but not that of `B`.
    let (_root, library) = class_path(
        "abstract class p/A = <T:{O}>{O}
           package abstract m({O})V = (TT;)V
         abstract class p/B : p/A = <U:{O}>Lp/A<{S}>;
           package abstract m({S})V
           package bridge m({O})V > ({S})V
         abstract class p/R : p/B
         interface p/I
           abstract m({O})V",
    );
    let missing = "class `X` does not implement the abstract method `m` of `p.B`";
    let expected = (SemanticError, missing.to_owned());
    assert_eq!(refusal(&library, "class X extends p.R { }"), expected);
    let source = "package p; class X extends R { void m(String s) { } }";
    compile(&library, &[source]).unwrap();
    // The method of `B` has the erasure of that of `A`, too (JLS 25 §8.4.8.3).
    let source = "package p; abstract class X extends R implements I { }";
    let erasure =
        "`m` of `p.B` has the erased parameters of a method of `p.I` that it does not override";
    let expected = (SemanticError, erasure.to_owned());
    assert_eq!(refusal(&library, source), expected);
    // The class gets a bridge with the descriptor of the method of `A`, which that of `B`
    // overrides already.
    let (_root, library) = class_path(
        "class p/A
           package m(){O}
         class p/B : p/A
           m(){S}
         interface p/I
           abstract m(){O}",
    );
    let source = "package p; class X extends B implements I { }";
    compile(&library, &[source]).unwrap();
}

#[test]
fn a_class_checks_what_no_direct_supertype_has() {
    let clash = "class A = <T:{O}>{O}
           m({O})V = (TT;)V
         interface G = <T:{O}>{O}
           m({O})V = (TT;)V
         class C : A G = <T:{O}>LA<TT;>;LG<{S}>;
         class D : C = LC<{C}>;";
    // `R` is raw, and its method keeps a parameter that the one of the interface loses.
    let raw = "interface I = <T:{O}>{O}
           abstract m({O})V = (TT;)V
         class B : - I = <U:{O}>{O}LI<{S}>;
           m({S})V
           bridge m({O})V > ({S})V
         class R : B";
    let generic_result = "class Box = <T:{O}>{O}
         interface I
           abstract m()LBox; = ()LBox<+{C}>;
         class D : - I
           m()LBox; = ()LBox<{S}>;";
    // `C` has both methods, although that of `J` overrides that of `K`.
    let two_raw_ways = "interface K = <T:{O}>{O}
           abstract m({O})V = (TT;)V
         interface J : - K = <U:{O}>{O}LK<{S}>;
           abstract m({S})V
           bridge m({O})V > ({S})V
         interface Below : - J
         abstract class A : - K
         abstract class C : A Below";
    let unreadable = "interface I
           abstract m([{S}I)V = ([{S})V
         abstract class D : - I
           m([{S}I)V";
    for (classes, source, is_accepted) in [
        (clash, "abstract class X extends D { }", false),
        (raw, "class X extends R { }", true),
        (
            generic_result,
            "class X extends D implements Cloneable { }",
            true,
        ),
        (two_raw_ways, "abstract class X extends C { }", true),
        (unreadable, "abstract class X extends D { }", true),
    ] {
        let (_root, library) = class_path(classes);
        if is_accepted {
            compile(&library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
        } else {
            let message = format!("`m` of `A` {ERASED} `G` that it does not override");
            assert_eq!(
                refusal(&library, source),
                (SemanticError, message),
                "{source}"
            );
        }
    }
}

#[test]
fn inherited_methods_are_compared_with_each_other() {
    // The `static` method hides that of the interface (JLS 25 §8.4.8.2).
    let hidden = "class A
           static m()V
         interface I
           m()V
         class D : A I";
    // The signature of `B.m` is equivalent to the two others, which are not to each other.
    let through_third = "interface Collection
         interface List : - Collection = <T:{O}>{O}LCollection;
         interface I = <T:{O}>{O}
           m({O})V = (TT;)V
         interface A : - I = {O}LI<LList<{S}>;>;
         interface B
           abstract m(LList;)V
         interface J = <T:LCollection;>{O}
           abstract m(LCollection;)V = (TT;)V
         interface C : - J = {O}LJ<LList<{C}>;>;";
    let is_static = "the inherited method `m` of `A` is static and cannot hide the instance method";
    let second_default = "inherits a default method `m` and another one from";
    for (classes, source, expected) in [
        (hidden, "class X extends D { }", is_static),
        (hidden, "abstract class X extends D { }", is_static),
        (
            through_third,
            "abstract class X implements A, B, C { }",
            second_default,
        ),
        (
            through_third,
            "abstract class X implements A, C, B { }",
            second_default,
        ),
    ] {
        let (_root, library) = class_path(classes);
        let (code, message) = refusal(&library, source);
        assert_eq!(code, SemanticError, "{source}: {message}");
        assert!(message.contains(expected), "{source}: {message}");
    }
}

#[test]
fn a_bridge_casts_a_result_that_is_outside_the_bound() {
    // `T` got its bound after `J` was compiled.
    let (_root, library) = class_path(
        "interface I = <T::Ljava/lang/Runnable;>{O}
           abstract get()Ljava/lang/Runnable; = ()TT;
         interface J : - I = {O}LI<{S}>;",
    );
    let source = "class X implements J { public String get() { return null; } }";
    let class = &accept(&library, source)[0];
    let code = &method(class, "get", "()Ljava/lang/Runnable;").code;
    let cast = u16::from_be_bytes([code[5], code[6]]);
    assert_eq!((code[4], code[7]), (0xc0, 0xb0));
    assert_eq!(class.pool.class_name(cast), "java/lang/Runnable");
}

#[test]
fn a_bridge_stands_in_for_no_method_with_package_access() {
    // `B.m` does not override `A.m`, but a bridge in the package of `A` does so in the JVM.
    let (_root, library) = class_path(
        "abstract class p/A
           package abstract m(){O}
         abstract class q/B : p/A
           m(){S}
         class p/C : q/B
         interface p/K
           abstract m(){O}",
    );
    let source = "package p; abstract class X extends q.B implements K { }";
    compile(&library, &[source]).unwrap();
    let missing = "class `X` does not implement the abstract method `m` of `p.A`";
    let other = "inheriting the method `m` of `p.A` for which the JVM finds another method with its descriptor is unsupported";
    for (source, code, message) in [
        (
            "package p; class X extends q.B implements K { }",
            SemanticError,
            missing,
        ),
        (
            "package p; class X extends C implements K { }",
            UnsupportedSemantic,
            other,
        ),
    ] {
        let expected = (code, message.to_owned());
        assert_eq!(refusal(&library, source), expected, "{source}");
    }
    // The bridge of `S` may not run for an object of `X` either.
    let (_root, library) = class_path(
        "abstract class p/A
           package abstract m(){O}
         abstract class q/B : p/A
           m(){S}
         abstract class p/S : q/B
         class p/D : p/S
         class p/F : q/B p/K
           bridge m(){O} > (){S}
         interface p/K
           abstract m(){O}",
    );
    let program = "package p; class ¦X extends D { } | package p; public abstract class S extends q.B implements K { }";
    refuse(&library, &[(UnsupportedSemantic, other, &[program])]);
    accept(&library, "package p; class X extends F { }");
    // This bridge leads to the abstract method that the class file does not implement.
    let program = "package p; class X extends D { } | package p; public abstract class S implements K { public abstract String m(); }";
    accept(&library, program);
}

#[test]
fn a_bridge_replaces_a_method_that_only_a_superclass_overrides() {
    let (_root, library) = class_path(
        "class p/A = <T:{O}>{O}
           package m({O}){O} = (TT;){O}
         class q/M : p/A = <T:{O}>Lp/A<TT;>;
         class p/B : q/M = <U:{O}>Lq/M<{S}>;
           m({S}){S}
         class p/R : p/B
         interface p/I = <T:{O}>{O}
           abstract m({O}){O} = (TT;){O}
         interface p/J : - p/I = {O}Lp/I<{S}>;",
    );
    compile(&library, &["package p; class X extends R implements J { }"]).unwrap();
    // Whether `P.m` overrides `Base.m` is unknown, but with one erasure it must.
    let (_root, library) = class_path(
        "class p/Outer = <T:{O}>{O}
         class p/Outer$Base
           package m({O}){O} = (TT;){O}
         class q/M : p/Outer$Base = <T:{O}>Lp/Outer<TT;>.Base;
         class p/P : q/M = Lq/M<{O}>;
           m({O}){S}
         interface p/I
           abstract m({O}){O}",
    );
    let source = "package p; class X extends P implements I { }";
    compile(&library, &[source]).unwrap();
}

#[test]
fn an_error_that_needs_an_unknown_signature_is_unsupported() {
    // Whether the method of `B` overrides that of `A`, which has the erasure of that of `I`, is
    // unknown.
    let overriding = "class p/A
           package m({O}I)V = ({O})V
         class q/M : p/A
         class p/B : q/M
           m({S}I)V
         interface I
           abstract m({O}I)V";
    // Whether the method of `B` implements that of `A` is unknown.
    let implementing = "abstract class A
           abstract m([{S}I)V = ([{S})V
         abstract class B : A
           m([{S}I)V";
    let generic = "inheriting the generic method `m` from `p.B` and `I` is unsupported";
    for (classes, source, message) in [
        (
            overriding,
            "abstract class X extends p.B implements I { }",
            generic,
        ),
        (implementing, "class X extends B { }", UNDECIDED),
    ] {
        let (_root, library) = class_path(classes);
        let expected = (UnsupportedSemantic, message.to_owned());
        assert_eq!(refusal(&library, source), expected, "{source}");
    }
}

#[test]
fn a_static_class_keeps_the_arguments_of_a_nested_superclass() {
    let (_root, library) = class_path(
        "class Outer = <T:{O}>{O}
         static class Outer$Base = <T:{O}>{O}
           m({O})V = (TT;)V
         static class Outer$Nested : Outer$Base = <T:{O}>LOuter$Base<TT;>;
         class D : Outer$Nested = LOuter$Nested<{S}>;
           m({S})V",
    );
    let source = "class X { void f(D d) { d.m(\"\"); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/String;)V");
}

#[test]
fn a_supertype_with_unknown_arguments_is_neither_raw_nor_typed() {
    let (_root, library) = class_path(
        "interface Sink = <T:{O}>{O}
           abstract m({O})V = (TT;)V
           size()I
         class Wrong : - Sink = {O}LSink<{S}{S}>;
           m({S})V
           size()I
         class Below : Wrong
         interface OfString : - Sink = {O}LSink<{S}>;
         interface OfRaw : - Sink
         abstract class Many : - Sink = {O}LSink<{S}{S}>;
         class Outer = <T:{O}>{O}
         class Outer$In
           m({O})V = (TT;)V
         class Raw : Outer$In
         class Typed : Outer$In = LOuter<{S}>.In;",
    );
    // Whether `m` of `Wrong` implements that of `Sink` depends on the arguments.
    for source in [
        "class X { void f(Wrong w) { w.m(\"\"); } }",
        "class X extends Below { }",
    ] {
        let expected = (UnsupportedSemantic, UNDECIDED.to_owned());
        assert_eq!(refusal(&library, source), expected, "{source}");
    }
    for source in [
        "class X { int f(Below b) { return b.size(); } }",
        // No certain contradiction.
        "abstract class X extends Many implements OfString { }",
        "abstract class X extends Many implements OfRaw { }",
    ] {
        compile(&library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    // The class file tells how it names the inner class.
    let source = "class X { void f(Raw r) { r.m(\"\"); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/Object;)V");
    let source = "class X { void f(Typed t) { t.m(\"\"); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/Object;)V");
    let source = "class X { void f(Typed t) { t.m(new Object()); } }";
    assert_eq!(refusal(&library, source).0, SemanticError);
}

#[test]
fn results_with_type_parameters_of_methods_are_compared_only_where_that_is_possible() {
    let source = "abstract class X extends A implements I { }";
    let class = |method: &str| {
        class_path(&format!(
            "class A
               {method}
             interface I
               abstract get(){{O}} = <T:{{O}}>()TT;"
        ))
    };
    // A method without type parameters needs only the erasure of the result, and an equal
    // signature gives an equal result.
    for method in ["get(){O}", "get(){O} = <T:{O}>()TT;"] {
        let (_root, library) = class(method);
        compile(&library, &[source]).unwrap();
    }
    // `Object` is no result for one that returns its type parameter.
    let (_root, library) = class("get(){O} = <T:{O}>(){O}");
    let result = "implementing `get` of `I` with another generic result is unsupported";
    let expected = (UnsupportedSemantic, result.to_owned());
    assert_eq!(refusal(&library, source), expected);

    // The raw supertype removes the type parameter of the implementation.
    let (_root, library) = class_path(
        "class A = <T:{O}>{O}
           get({O}){O} = <U:{O}>(TU;)TU;
         class R : A
         interface I
           abstract get({O}){O} = <U:{O}>(TU;)TU;",
    );
    compile(&library, &["class X extends R implements I { }"]).unwrap();
}

#[test]
fn the_method_that_runs_is_found_across_packages_and_raw_types() {
    // `B` was compiled against an `A` whose method had the same result, or does not get a
    // bridge from the reference compiler.
    let old = "class p/A
           package m(){O}
         class p/B : p/A
           m(){S}
         class q/C : p/B
           m(){S}";
    let across = "class p/A
           package m(){O}
         class q/M : p/A
         class p/B : q/M
           m(){S}";
    // The bridge calls a method that `q.C` does not override.
    let opened = "class p/A = <T:{O}>{O}
           m({O})V = (TT;)V
         class p/B : p/A = Lp/A<{S}>;
           package m({S})V
           package bridge m({O})V > ({S})V
         class q/C : p/B
           m({S})V";
    // The bridge stayed when the method of `A` was no longer generic.
    let separate = "class p/A = <T:{O}>{O}
           package m({O})V
         class p/B : p/A = Lp/A<{S}>;
           m({S})V";
    let overloaded = &*format!("{separate}\n           bridge m({{O}})V > ({{S}})V");
    // The method that a bridge in another package replaces overrides one that became public.
    let taken = "class p/A
           m({O})V
         class p/B : p/A
           package m({O})V
         class q/C : p/B
           m({S})V
           bridge m({O})V > ({S})V";
    // The class inherits neither method.
    let hidden = "class p/A
           package m(){O}
         class p/B : p/A
           package m(){S}";
    // `B` implements the method of `I`, whose parameter the raw type erases.
    let raw = "interface I = <T:{O}>{O}
           m({O})V = (TT;)V
         class A
           m({S})V
         class B : A I = <U:{O}>LA;LI<{S}>;
         class R : B";
    // Whether the method of `In` overrides that of `Base` is unknown.
    let open = "class Outer = <T:{O}>{O}
         class Outer$Base
           m({O})V = (TT;)V
         class Outer$In : Outer$Base = LOuter<TT;>.Base;
           m({S})V
         class D : Outer$In = LOuter<{S}>.In;";
    let other = |class| {
        format!(
            "inheriting the method `m` of `{class}` for which the JVM finds another method with its descriptor is unsupported"
        )
    };
    let (of_a, of_b) = (other("p.A"), other("p.B"));
    let of_interface =
        "inheriting the method `m` that overrides that of `I` without a bridge is unsupported";
    let inherited =
        "inheriting the method `m` that overrides that of `p.A` without a bridge is unsupported";
    let own = "overriding the method `m` of `p.A` for which the JVM finds another method with its descriptor is unsupported";
    for (classes, source, message) in [
        (old, "class X extends q.C { }", inherited),
        (
            old,
            "class X extends p.B { public String m() { return null; } }",
            own,
        ),
        (
            old,
            "class X extends S { public String m() { return null; } } abstract class S extends p.B { public abstract String m(); }",
            own,
        ),
        (across, "class X extends p.B { }", inherited),
        (opened, "class X extends q.C { }", inherited),
        (hidden, "class X extends p.B { }", inherited),
        (taken, "class X extends q.C { }", &of_b),
        (raw, "class X extends R { }", of_interface),
        (open, "class X extends D { }", UNDECIDED),
        (overloaded, "class X extends p.B { }", &of_a),
        (
            overloaded,
            "class X extends p.B { public void m(Object o) { } }",
            &of_a,
        ),
    ] {
        let (_root, library) = class_path(classes);
        let expected = (UnsupportedSemantic, message.to_owned());
        assert_eq!(refusal(&library, source), expected, "{source}");
    }
    // `q.E` does not inherit the method of `A`, so that of `B` does not override it in `F`.
    let across_generic = "class p/A
           package m({S})V
         class p/B : p/A = <T:{O}>Lp/A;
           m({O})V = (TT;)V
         class q/E : p/B = Lp/B<{S}>;";
    let (_root, library) = class_path(across_generic);
    compile(&library, &["class X extends q.E { }"]).unwrap();
    let with_bridge = format!(
        "{across_generic}
         class p/F : q/E
           bridge m({{S}})V > ({{O}})V"
    );
    let (_root, library) = class_path(&with_bridge);
    let expected = (UnsupportedSemantic, of_a.clone());
    assert_eq!(refusal(&library, "class X extends p.F { }"), expected);
    // The class overrides the method that implements that of `I`, which the raw type hides.
    let (_root, library) = class_path(
        "interface I = <T:{O}>{O}
           abstract m({O})V = (TT;)V
         class Base : - I = <T:{C}>{O}LI<TT;>;
           m({C})V = (TT;)V
           bridge m({O})V > ({C})V
         class R : Base",
    );
    let source = "class X extends R { public void m(CharSequence a) { } }";
    compile(&library, &[source]).unwrap();
    // In the JVM, that of `q.C` replaces the one of `A` only because it replaces that of `B`.
    let (_root, library) = class_path(
        "class p/A
           package m()V
         class p/B : p/A
           m()V
         class q/C : p/B
           m()V",
    );
    compile(&library, &["class X extends q.C { }"]).unwrap();
    // The method of `q.D` replaces that of `p.A` through that of `p.B`, but not that of `p.C`.
    let through_class_above = "class p/A
           package m()V
         class p/B : p/A
           m()V
         class p/C : p/B
           package m()V
         class q/D : p/C
           package m()V";
    // Neither method of `p` implements that of `I`.
    let two_with_package_access = "interface I
           abstract m()V
         class p/A
           package m()V
         class p/B : p/A
           package m()V";
    // Both methods have one signature in `C`, which inherits both.
    let two_inherited = "class A
           m({S})V
         class B : A = <T:{O}>LA;
           m({O})V = (TT;)V
         class C : B = LB<{S}>;";
    for (classes, source) in [
        (through_class_above, "class X extends q.D { }"),
        (
            two_with_package_access,
            "abstract class X extends p.B implements I { }",
        ),
        (two_inherited, "class X extends C { }"),
    ] {
        let (_root, library) = class_path(classes);
        compile(&library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    // The bridge for the interface makes the method of `B` run in place of that of `A`.
    let (_root, library) = class_path(
        "class A = <T:{O}>{O}
           m({O})V = (TT;)V
         class B : A = <T:{O}>LA<TT;>;
           m({S})V
         class C : B = LB<{S}>;
         interface I = <T:{O}>{O}
           abstract m({O})V = (TT;)V
         interface J : - I = {O}LI<{S}>;",
    );
    let expected = (UnsupportedSemantic, other("A"));
    assert_eq!(
        refusal(&library, "class X extends C implements J { }"),
        expected
    );
    // Without the bridge, the two classes have separate methods.
    let (_root, library) = class_path(separate);
    compile(
        &library,
        &["class X extends p.B { public void m(Object o) { } }"],
    )
    .unwrap();
}

#[test]
fn classes_whose_objects_run_another_method_are_refused() {
    let superclass = |bridge: &str| {
        format!(
            "class A
               m({{O}}){{S}}
             interface K
               abstract m({{O}}){{O}}
             class B : A K
               m({{S}}){{S}}
               {bridge}"
        )
    };
    // The bridge has the descriptor of the method of `K`, but does not call that of `A`.
    let wrong_bridge = superclass("bridge m({O}){O} > ({S}){S}");
    let default = "inheriting the default method `m` of `J` for which the JVM finds a method of a superclass is unsupported";
    let inherited = "inheriting the method `m` of `A` for which the JVM finds another method with its descriptor is unsupported";
    let package = "inheriting the default method `m` of `q.I` beside one with package access of a superclass is unsupported";
    let without_bridge = |class| {
        format!(
            "inheriting the method `m` that overrides that of `{class}` without a bridge is unsupported"
        )
    };
    let (of_a, of_i, of_k) = (
        without_bridge("A"),
        without_bridge("I"),
        without_bridge("K"),
    );
    let below = "class X extends B { }";
    for (classes, source, message) in [
        // The bridge of `B` is older than the method of `I`, and does not call that of `J`.
        (
            "interface I = <T:{O}>{O}
               abstract m({O})V = (TT;)V
             interface J : - I = {O}LI<{S}>;
               m({S})V
               bridge m({O})V > ({S})V
             abstract class B : - I = {O}LI<{S}>;
               m({C})V
               bridge m({O})V > ({C})V",
            "class X extends B implements J { }",
            default,
        ),
        (&*wrong_bridge, below, &*of_k),
        // For the raw type `B`, its method has another signature than that of `A`.
        (
            "class A = <T:{O}>{O}
               m({O})V = (TT;)V
             class B : A = <T:Ljava/lang/Number;>LA<TT;>;
               m(Ljava/lang/Number;)V = (TT;)V
             class R : B",
            "class X extends R { }",
            &of_a,
        ),
        // The bridges of a malformed class file call each other.
        (
            "class A
               m({O})V
             class B : A
               bridge m({O})V > ({S})V
               bridge m({S})V > ({O})V",
            below,
            inherited,
        ),
        // The class file `C` is below a class of the source, whose bridge the JVM does not
        // reach.
        (
            "interface I = <T:{O}>{O}
               abstract m({O})V = (TT;)V
             interface N : - I = {O}LI<{C}>;
             class A
               m({C})V
             class C : B
               m({S})V
               bridge m({O})V > ({S})V",
            "class X extends C { } class B extends A implements N { }",
            &of_i,
        ),
        // The JVM selects the method with package access for a call through the interface.
        (
            "class p/A
               package m()V
             interface q/I
               m()V
             class q/B : p/A q/I",
            "class X extends q.B { }",
            package,
        ),
        // The abstract method comes first, but the other one of `Base` implements it in `B`.
        (
            "interface K
               m({S}){O}
             abstract class Base = <T:{O}>{O}
               abstract m({O}){S} = (TT;){S}
               m({S}){S}
             class B : Base K = LBase<{S}>;LK;
               bridge m({O}){S} > ({S}){S}",
            below,
            &of_k,
        ),
        // The interface `J` was compiled before `I` had its method.
        (
            "interface I = <T:{O}>{O}
               m({O})V = (TT;)V
             interface J : - I = {O}LI<{S}>;
               m({S})V
             class B : - J",
            below,
            &of_i,
        ),
    ] {
        let (_root, library) = class_path(classes);
        let expected = (UnsupportedSemantic, message.to_owned());
        assert_eq!(refusal(&library, source), expected, "{classes}");
    }
    let (_root, library) = class_path(&superclass("bridge m({O}){O} > ({O}){S}"));
    compile(&library, &[below]).unwrap();
    // In another package, no method with package access implements the abstract one.
    let (_root, library) = class_path(
        "abstract class p/B = <T:{O}>{O}
           abstract m({O})V = (TT;)V
           package m({S})V
         abstract class q/D : p/B = Lp/B<{S}>;",
    );
    compile(&library, &["abstract class X extends q.D { }"]).unwrap();
}

#[test]
fn calls_reach_the_selected_method_beside_members_of_interfaces() {
    let (_root, library) = class_path(
        "abstract class Named
           abstract m()V
         interface Default
           m()V
         interface Object1
           m({O})V
         interface Static : - Object1
           static m({O})V
         interface Below : - Static Object1
         interface Open
           abstract m()V
         abstract class Both : - Open Default",
    );
    // The class has both methods. The call selects one, and the JVM finds the other.
    let source = "class X { void f(Both b) { b.m(); } }";
    assert_eq!(called(&library, source), "()V");
    let accepted = "abstract class X extends Named implements Default { void f() { m(); } }";
    assert_eq!(called(&library, accepted), "()V");
    // The JVM ignores the static method of a superinterface.
    let source = "class X { void f(Below b) { b.m(null); } }";
    assert_eq!(called(&library, source), "(Ljava/lang/Object;)V");

    // The superclass has only the method of the interface, but the JVM finds the other one.
    let (_root, library) = class_path(
        "class p/A
           package m()V
         interface q/I
           m()V
         abstract class q/B : p/A q/I",
    );
    let source = "package p; class X extends q.B { public void m() { } void f() { super.m(); } }";
    let not_inherited = (UnsupportedSemantic, NOT_INHERITED.to_owned());
    assert_eq!(refusal(&library, source), not_inherited);
}

#[test]
fn a_method_with_the_descriptor_of_the_selected_one_can_be_found_first() {
    let (_root, library) = class_path(&format!(
        "{LIST}
         class A
           m([Lp/List;)V = ([Lp/List<{{I}}>;)V
           varargs m([{{O}})V
         interface J
           varargs m([Lp/List;)V
         class Beside : A J
         class Z
           varargs m([Lp/List;)V
         class Below : Z
           m([Lp/List;)V = ([Lp/List<{{I}}>;)V
         class StaticZ
           static varargs m([Lp/List;)V
         class BelowStatic : StaticZ
           m([Lp/List;)V = ([Lp/List<{{I}}>;)V
         interface Named : - J
           static m([Lp/List;)V = ([Lp/List<{{I}}>;)V
         class Accessed
           static access$000({{O}})V
         class Accessing : Accessed
           static bridge access$000({{O}})V
         interface Cloning
           abstract clone(){{O}}
         class Cloned : - Cloning"
    ));
    for source in [
        "class X { void f(Beside b, p.List a) { b.m(a, a); } }",
        "class X { void f(Below b, p.List a) { b.m(a, a); } }",
        "class X { void f(p.List a) { BelowStatic.m(a, a); } }",
        "class X { void f(Named n, p.List a) { n.m(a, a); } }",
    ] {
        let expected = (UnsupportedSemantic, OTHER_METHOD.to_owned());
        assert_eq!(refusal(&library, source), expected, "{source}");
    }
    // The JVM finds the synthetic method that the source cannot name.
    let source = "class X { void f() { Accessing.access$000(null); } }";
    let expected = (
        UnsupportedSemantic,
        OTHER_METHOD.replace("`m`", "`access$000`"),
    );
    assert_eq!(refusal(&library, source), expected);
    // The class has the method of `Object`, and not that of the interface.
    let source = "class X { void f(Cloned c) { c.clone(); } }";
    let expected = "method `clone` has protected access in `java.lang.Object`";
    let expected = (SemanticError, expected.to_owned());
    assert_eq!(refusal(&library, source), expected);
}

#[test]
fn a_type_parameter_in_an_argument_of_an_enclosing_class_is_unknown() {
    // The source can leave out the argument, which can be a parameter of another class then.
    let interface = "interface I
           varargs m([{S})V";
    let undecided = (UnsupportedSemantic, UNDECIDED.to_owned());
    for (name, classes) in [
        (
            "parameter of the inner class",
            "class Outer = <T:{O}>{O}
             class Outer$Base
               m([{O})V = ([TT;)V
               varargs m([{C})V
             class Outer$In : Outer$Base = <T:{O}>LOuter<TT;>.Base;
             class D : Outer$In I = LOuter<{I}>.In<{S}>;LI;",
        ),
        (
            "part of an argument",
            "class p/Box = <E:{O}>{O}
             class Outer = <T:{O}>{O}
             class Outer$Base
               m([Lp/Box;)V = ([TT;)V
               varargs m([{C})V
             class Sub : Outer = <U:{O}>LOuter<Lp/Box<TU;>;>;
             class Sub$In : Outer$Base = <U:{O}>LOuter<Lp/Box<TU;>;>.Base;
             class D : Sub$In J = LSub<{I}>.In<{S}>;LJ;
             interface J
               varargs m([Lp/Box;)V = ([Lp/Box<{S}>;)V",
        ),
        (
            "class inside the same class",
            "class Outer = <T:{O}>{O}
             class Outer$Base
               m([{O})V = ([TT;)V
               varargs m([{C})V
             class Outer$In : Outer$Base I = LOuter<TT;>.Base;LI;
             class D : Outer$In = LOuter<{I}>.In;",
        ),
        (
            "class outside that names an inherited member class",
            "class Outer = <U:{O}>{O}
             class Outer$Base
             class Outer$Base$In
             class A = <E:{O}>{O}
               m([{O})V = ([TE;)V
               varargs m([{C})V
             class P : A = <T:{O}>LA<LOuter<TT;>.Base.In;>;
             class D : P J = LP<{S}>;LJ;
             interface J
               varargs m([LOuter$Base$In;)V = ([LOuter<{S}>.Base.In;)V",
        ),
    ] {
        let (_root, library) = class_path(&format!("{interface}\n{classes}"));
        let source = "class X { void f(D d) { d.m(\"\", \"\"); } }";
        assert_eq!(refusal(&library, source), undecided, "{name}");
    }
    // The same holds for the parameter of a method.
    let (_root, library) = class_path(
        "class Outer = <T:{O}>{O}
           m(LOuter$Base;{O})V = <T:{O}>(LOuter<TT;>.Base;TT;)V
         class Outer$Base
         interface I
           m(LOuter$Base;{O})V = <T:{O}>(LOuter<TT;>.Base;TT;)V
         class D : Outer I = LOuter<{S}>;LI;",
    );
    let source = "class X { void f(D d) { d.m(null, null); } }";
    assert_eq!(refusal(&library, source), undecided);
    // No type argument is a primitive type, and no array of them is a class.
    let (_root, library) = class_path(
        "class Outer = <T:{O}>{O}
         class Outer$Base
           m({O})V = (TT;)V
           n([{O})V = ([TT;)V
         class Outer$In : Outer$Base = LOuter<TT;>.Base;
           m(I)V
           m()V
           n({S})V
           n()V
         class D : Outer$In = LOuter<{S}>.In;",
    );
    let source = "class X { void f(D d) { d.m(); d.n(); } }";
    compile(&library, &[source]).unwrap();
    // The file of the enclosing class is not needed if the inner class has its own arguments.
    let (_root, library) = class_path(
        "class Gone$Base = <E:{O}>{O}
           m()V
         class D : Gone$Base = LGone$Base<{S}>;",
    );
    let source = "class X { void f(D d) { d.m(); } }";
    assert_eq!(called(&library, source), "()V");
}

#[test]
fn an_inherited_implementation_needs_a_subsignature() {
    let (_root, library) = class_path(&format!(
        "{LIST}
         class A
           m(Lp/List;)V = (Lp/List<{{S}}>;)V
         interface I
           abstract m(Lp/List;)V
         interface Default
           m(Lp/List;)V
         class Raw
           m(Lp/List;)V
         interface OfTexts
           abstract m(Lp/List;)V = (Lp/List<{{S}}>;)V
         class NoBound
           m({{S}}{{O}})V = <U:>({{S}}TU;)V
         interface WithObject
           abstract m({{S}}{{O}})V = <U:{{O}}>({{S}}TU;)V"
    ));
    for source in [
        "abstract class X extends A implements I { }",
        "class X extends A implements Default { }",
    ] {
        let (code, message) = refusal(&library, source);
        assert_eq!(code, SemanticError, "{source}");
        assert!(message.contains(ERASED), "{source}: {message}");
    }
    for source in [
        "class X extends Raw implements OfTexts { }",
        "class X extends NoBound implements WithObject { }",
    ] {
        compile(&library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
}

#[test]
fn a_raw_type_erases_the_result_of_a_method_with_type_parameters() {
    let (_root, library) = class_path(
        "interface G = <T:{O}>{O}
           abstract m(){O} = <U:{O}>()TU;
         interface R : - G",
    );
    compile(
        &library,
        &["class X implements R { public String m() { return null; } }"],
    )
    .unwrap();
}

#[test]
fn a_call_through_an_interface_asks_for_the_selected_method() {
    // The private method keeps `K.m` out of `I`, whose method `M` overrides.
    let (_root, library) = class_path(
        "interface J
           m()V
         interface K
           abstract m()V
         interface L : - K
           private m()V
         interface I : - J L
         interface M : - J
           m()V",
    );
    let source = "class X implements I, M { void f() { I.super.m(); } }";
    let (code, message) = refusal(&library, source);
    assert_eq!(code, SemanticError);
    let expected = "another direct supertype overrides";
    assert!(message.starts_with(expected), "{message}");
}

#[test]
fn a_default_method_overrides_one_with_another_erasure() {
    let (_root, library) = class_path(
        "interface S = <T:{O}>{O}
           abstract put({O})V = (TT;)V
         interface J : - S = <T:{C}>{O}LS<TT;>;
           put({C})V = (TT;)V
           bridge put({O})V > ({C})V
         interface K : - J = {O}LJ<{S}>;",
    );
    compile(&library, &["class X implements K { }"]).unwrap();
}
