//! Values whose type is a type variable of a capture with an array as its bound (JLS 25 §4.4,
//! §5.1.10, §10.7).

use super::class_path::{compile, references};
use super::decode_full_class;
use super::inheritance::accept;
use super::library_members::refusal;
use super::library_rules::references_and_arrays;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface List = <E:{O}>{O}
    interface Run
    interface Sub : - Run
    package interface p/Hidden
    class Box = <T:{O}>{O}
      field v {O} = TT;
      get(){O} = ()TT;
      put({O})V = (TT;)V
      array()[{O} = ()[TT;
      varargs all([{O}){O} = ([TT;){O}
    class In = <A:{O}T:TA;>{O}
      get(){O} = ()TT;
      varargs many([{O}){O} = ([TT;){O}
      varargs same([{O})[{O} = ([TT;)[TT;
    class Paths = <U:Ljava/lang/Number;B:{O}T:TB;>{O}
      get(){O} = ()TT;
      set({O})V = (TT;)V
    class Copied = <T::Ljava/lang/Cloneable;>{O}
      get()Ljava/lang/Cloneable; = ()TT;
    class Same = <T:{O}>{O}
      twice()LIn; = ()LIn<[TT;+[TT;>;
    class Use
      ints()LBox; = ()LBox<+[I>;
      grid()LBox; = ()LBox<+[[I>;
      strs()LBox; = ()LBox<+[{S}>;
      lists()LBox; = ()LBox<+[LList<{S}>;>;
      hidden()LBox; = ()LBox<+[Lp/Hidden;>;
      onlyArray()LIn; = ()LIn<[{S}*>;
      nearer()LIn; = ()LIn<[LRun;+[LSub;>;
      farther()LIn; = ()LIn<[LSub;+[LRun;>;
      objects()LIn; = ()LIn<{O}+[{S}>;
      crossed()LIn; = ()LIn<[LRun;+[Ljava/lang/Number;>;
      crossedInts()LIn; = ()LIn<LRun;+[I>;
      copied()LCopied; = ()LCopied<+[I>;
      same()LSame; = ()LSame<{S}>;
      cloneables()LIn; = ()LIn<[I+Ljava/lang/Cloneable;>;
      sup()LIn; = ()LIn<[{S}-{S}>;
      supInts()LIn; = ()LIn<[I-{S}>;
      paths()LPaths; = ()LPaths<-{S}[Ljava/lang/Number;-[Ljava/lang/Number;>;";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(code: &str) -> String {
    format!(
        "class X {{ static void o(Object o) {{}} static void o(int[] a) {{}} \
         static void o(Object[] a) {{}} static void o(String[] a) {{}} \
         static void o(Run[] a) {{}} static void o(Sub[] a) {{}} \
         static void f(Use u, boolean c) {{ {code} }} }}"
    )
}

/// The members to which `code` refers, without those that only produce its values.
fn uses(library: &Library, code: &str) -> Vec<String> {
    let mut found = references(library, &in_method(code));
    found.retain(|it| !it.contains(" Use.") && !it.contains(" Box.") && !it.contains(" In."));
    found
}

#[test]
fn the_value_has_the_members_of_the_array() {
    let (_root, library) = library();
    for code in [
        "int n = u.ints().v.length;",
        "int n = (c ? u.ints().get() : null).length;",
        "int n = u.ints().array()[0].length;",
        "int n = u.grid().get().clone()[0][0];",
        "int[] a = (c ? u.ints().get() : null).clone();",
        "String s = u.strs().get().clone()[0];",
        "u.ints().get().hashCode();",
        "u.ints().get().toString().length();",
        "for (int i : u.ints().get()) { }",
        "for (long i : u.ints().get()) { }",
        "for (int[] row : u.grid().get()) { }",
        "for (String s : c ? u.strs().get() : null) { }",
        "for (List l : u.lists().get()) { }",
    ] {
        accept(&library, &in_method(code));
    }
}

#[test]
fn the_value_converts_to_the_supertypes_of_the_array() {
    let (_root, library) = library();
    for code in [
        "int[] a = u.ints().get();",
        "Cloneable a = u.ints().get();",
        "java.io.Serializable a = u.ints().get();",
        "Object[] a = u.strs().get();",
        "Object[] a = u.grid().get();",
        "int[][] a = {u.ints().get()};",
        "int[] a = c ? u.ints().get() : new int[1];",
        "int n = (c ? u.ints().get() : new int[1])[0];",
        "int[] a = (int[]) u.ints().get();",
        "boolean b = u.ints().get() instanceof int[];",
        "boolean b = u.ints().get() == new int[1];",
        "synchronized (u.ints().get()) { }",
        "u.ints().v = null;",
        "u.ints().put(null);",
    ] {
        accept(&library, &in_method(code));
    }
}

/// An array access requires an array type (JLS 25 §15.10.3), which a type variable is not. Only
/// `null` converts to one that has no lower bound.
#[test]
fn the_type_variable_is_no_array_type() {
    let (_root, library) = library();
    for (code, message) in [
        ("int n = u.ints().get()[0];", "array required"),
        ("int n = u.ints().v[0];", "array required"),
        ("u.ints().v[0] = 1;", "array required"),
        ("int n = u.ints().array()[0][0];", "array required"),
        ("int n = (c ? u.ints().get() : null)[0];", "array required"),
        ("u.ints().put(new int[1]);", "no suitable overload"),
        ("u.ints().put(u.ints().get());", "no suitable overload"),
        ("u.ints().v = new int[1];", "to a field whose type"),
        ("Object[] a = u.ints().get();", "cannot assign `int[]`"),
        ("long[] a = u.ints().get();", "cannot assign `int[]`"),
        ("String s = (String) u.ints().get();", "incompatible types"),
        ("for (String s : u.ints().get()) { }", "cannot assign `int`"),
        ("u.ints().get().length = 1;", "final variable `length`"),
        ("u.ints().get().size = 1;", "cannot assign to member"),
        ("int n = u.ints().get().size;", "cannot access member"),
        ("u.ints().get().clone(1);", "cannot find method `clone`"),
        ("u.ints().get().finalize();", "protected access"),
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, SemanticError, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
}

#[test]
fn each_use_casts_the_value_to_the_array() {
    let (_root, library) = library();
    for (code, expected) in [
        ("int n = u.ints().get().length;", &["checkcast [I"][..]),
        (
            "int[] a = u.ints().get().clone();",
            &[
                "checkcast [I",
                "virtual [I.clone:()Ljava/lang/Object;",
                "checkcast [I",
            ],
        ),
        ("o(u.ints().get());", &["checkcast [I", "static X.o:([I)V"]),
        (
            "o(u.ints().get().clone());",
            &[
                "checkcast [I",
                "virtual [I.clone:()Ljava/lang/Object;",
                "checkcast [I",
                "static X.o:([I)V",
            ],
        ),
        (
            "o(u.objects().get());",
            &[
                "checkcast [Ljava/lang/String;",
                "static X.o:([Ljava/lang/String;)V",
            ],
        ),
        (
            "o(u.copied().get());",
            &[
                "virtual Copied.get:()Ljava/lang/Cloneable;",
                "checkcast [I",
                "static X.o:([I)V",
            ],
        ),
        // An array that the call creates has the leftmost bound as its element.
        ("int n = u.farther().same().length;", &["checkcast [[LRun;"]),
        (
            "u.cloneables().same().hashCode();",
            &[
                "checkcast [Ljava/lang/Cloneable;",
                "virtual java/lang/Object.hashCode:()I",
            ],
        ),
        // The nearer one of two arrays is the type, on either side.
        (
            "o(u.nearer().get());",
            &["checkcast [LSub;", "static X.o:([LSub;)V"],
        ),
        (
            "o(u.farther().get());",
            &["checkcast [LSub;", "static X.o:([LSub;)V"],
        ),
        // The type parameter of another class has the array as its argument.
        (
            "o(u.same().twice().get());",
            &[
                "virtual Same.twice:()LIn;",
                "checkcast [Ljava/lang/String;",
                "static X.o:([Ljava/lang/String;)V",
            ],
        ),
        (
            "o(u.onlyArray().get());",
            &[
                "checkcast [Ljava/lang/String;",
                "static X.o:([Ljava/lang/String;)V",
            ],
        ),
    ] {
        assert_eq!(uses(&library, code), expected, "{code}");
    }
}

#[test]
fn a_call_with_variable_arity_creates_an_array_of_arrays() {
    let (_root, library) = library();
    for (code, created) in [
        ("u.ints().all();", "anewarray [I"),
        ("u.grid().all();", "anewarray [[I"),
        ("u.strs().all();", "anewarray [Ljava/lang/String;"),
        // The leftmost bound counts, and not the one that gives a value its type (§4.6).
        ("u.nearer().many();", "anewarray [LSub;"),
        ("u.farther().many();", "anewarray [LRun;"),
        ("u.cloneables().many();", "anewarray java/lang/Cloneable"),
    ] {
        let units = compile(&library, &[&in_method(code)]).unwrap();
        let class = decode_full_class(&units[0].classes[0].bytes);
        let method = class.methods.iter().find(|it| it.name == "f").unwrap();
        let found = references_and_arrays(&class, method);
        assert!(found.iter().any(|it| it == created), "{code}: {found:?}");
    }
}

/// By a path through a lower bound, an object that is no instance of the array has the type (JLS 25
/// §4.10.2, §4.10.3).
#[test]
fn a_lower_bound_outside_the_array_keeps_its_paths() {
    let (_root, library) = library();
    let lengths = uses(&library, "int n = u.supInts().get().length;");
    assert_eq!(lengths, ["checkcast [I"]);
    let hash = uses(&library, "u.sup().get().hashCode();");
    assert_eq!(hash, ["virtual java/lang/Object.hashCode:()I"]);
    // `String` is a subtype of `T`, of `String[]`, and so of `T[]`. The argument is the array.
    let call = uses(&library, "u.sup().many(\"a\");");
    assert_eq!(call, ["checkcast [Ljava/lang/Object;"]);
    // The path leads from `String[]` to `Number[]` between the components.
    accept(&library, &in_method("u.paths().set(new String[1]);"));
    let lengths = uses(&library, "int n = u.paths().get().length;");
    assert_eq!(
        lengths,
        [
            "virtual Paths.get:()Ljava/lang/Object;",
            "checkcast [Ljava/lang/Object;"
        ]
    );
    let test = uses(&library, "boolean b = u.paths().get() instanceof Number[];");
    assert_eq!(
        test,
        [
            "virtual Paths.get:()Ljava/lang/Object;",
            "instanceof java/lang/Object"
        ]
    );
}

#[test]
fn unsupported_uses_are_refused() {
    let (_root, library) = library();
    for (code, message) in [
        ("u.crossed().get();", "a type without support in the result"),
        (
            "u.crossedInts().get();",
            "a type without support in the result",
        ),
        (
            "Object o = u.hidden().get();",
            "inaccessible type `p.Hidden[]`",
        ),
        // By the path of the lower bound, the value has the members of another array type.
        ("int n = u.sup().get().length;", "members of another class"),
        // By the path of the lower bound, the array can be an `Iterable`.
        ("for (Object o : u.sup().get()) { }", "over an `Iterable`"),
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, UnsupportedSemantic, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
}
