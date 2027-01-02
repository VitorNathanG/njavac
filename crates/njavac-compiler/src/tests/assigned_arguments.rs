//! Assignments to fields and array elements whose type has type arguments (JLS 25 §4.5.1, §5.1.9,
//! §5.2).

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::SemanticError;
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{P}` stands for `Comparable`, before its type arguments.
const CLASSES: &str = "
    interface List = <E:{O}>{O}
    class Texts : - List = {O}LList<{S}>;
    class Raws : - List = {O}LList;
    class Mid : - List = <T:{O}>{O}LList;
    class Holder = <T::{P}<*>;>{O}
      get()Ljava/lang/Comparable; = ()TT;
    class Num = <T:Ljava/lang/Number;>{O}
      field list LList; = LList<TT;>;
      field wide LList; = LList<+Ljava/lang/Number;>;
    class Cap = <T::{P}<{I}>;>{O}
    class Above = <T::{P}<*>;>{O}
      field string Ljava/lang/Comparable; = {P}<{S}>;
    class Outer = <T:{O}>{O}
    class Outer$In
    class Use
      field strings LList; = LList<{S}>;
      field typeOfLists Ljava/lang/Class; = Ljava/lang/Class<LList<{S}>;>;
      field integers LList; = LList<{I}>;
      field any LList; = LList<*>;
      field chars LList; = LList<+{C}>;
      field raw LList;
      field nested LList; = LList<LList<{S}>;>;
      field anyNested LList; = LList<LList<*>;>;
      field anyNums LList; = LList<LNum<*>;>;
      field boundedNums LList; = LList<LNum<+Ljava/lang/Number;>;>;
      field number LNum; = LNum<+Ljava/lang/Number;>;
      field gone LList; = LList<LGone;>;
      field texts LTexts;
      field raws LRaws;
      field mid LMid; = LMid<{I}>;
      field integer Ljava/lang/Comparable; = {P}<{I}>;
      field string Ljava/lang/Comparable; = {P}<{S}>;
      field type Ljava/lang/Class; = Ljava/lang/Class<{S}>;
      field array [LList; = [LList<{S}>;
      field integerValues [Ljava/lang/Comparable; = [{P}<{I}>;
      field integerArray [LList; = [LList<{I}>;
      field ofText LOuter$In; = LOuter<{S}>.In;
      field ofInteger LOuter$In; = LOuter<{I}>.In;
      field ofTexts [LOuter$In; = [LOuter<{S}>.In;
      field ofIntegers [LOuter$In; = [LOuter<{I}>.In;
      holder()LHolder; = ()LHolder<*>;
      anyNum()LNum; = ()LNum<*>;
      textNum()LNum; = ()LNum<-{S}>;
      aboveInteger()LAbove; = ()LAbove<-{I}>;
      anyAbove()LAbove; = ()LAbove<*>;
      textCap()LCap; = ()LCap<-{S}>;
      two({O}{O})V";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{P}", "Ljava/lang/Comparable"))
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, boolean b) {{ {code} }} }}")
}

#[test]
fn a_value_whose_type_arguments_can_fit_is_assigned_without_a_cast() {
    let (_root, library) = library();
    for code in [
        "u.any = u.strings;",
        "u.chars = u.strings;",
        "u.strings = u.texts;",
        "u.strings = null;",
        // The capture of `?` has the bound `Number` of the type parameter.
        "u.number = u.anyNum();",
        // An unchecked conversion is permitted from a raw type.
        "u.strings = u.raw;",
        "u.strings = u.raws;",
        "u.raw = u.strings;",
        "u.array[0] = u.strings;",
        "u.integer = 5;",
        "u.strings = b ? u.texts : u.raw;",
        // The raw type of the bound `Comparable<?>` comes before the unchecked conversion.
        "u.integer = u.holder().get();",
        // `String` is a subtype of the type variable, and this of its bound `Number`.
        "u.textNum().wide = u.strings;",
        // `Integer` is a subtype of the type variable, and this of raw `Comparable`.
        "u.aboveInteger().string = 5;",
        // The class of the type argument is missing.
        "u.chars = u.gone;",
        // The array of the raw type is between them.
        "u.array = u.integerArray;",
        // `String` could be a subtype of the type variable in the index, and so of its bound
        // `Comparable<Integer>`.
        "u.integerValues[u.textCap().hashCode()] = \"a\";",
        "u.integerValues[u.textCap().hashCode()] = b ? \"a\" : \"b\";",
        "u.integerValues[u.textCap().hashCode()] = (b ? (b ? \"a\" : \"b\") : \"c\");",
        "u.integer = b ? (u.textCap() == null ? null : null) : (b ? \"a\" : null);",
    ] {
        let found = references(&library, &in_method(code));
        let has_cast = found.iter().any(|it| it.starts_with("checkcast"));
        assert!(!has_cast, "{code}: {found:?}");
    }
}

#[test]
fn a_value_with_other_type_arguments_is_refused() {
    let (_root, library) = library();
    for code in [
        "u.strings = u.integers;",
        "u.type = Integer.class;",
        // The literal has the raw type `List` as its type argument.
        "u.typeOfLists = List.class;",
        "u.ofTexts = u.ofIntegers;",
        "u.integers = u.texts;",
        "u.chars = u.integers;",
        "u.strings = u.any;",
        // The value of an assignment has the type of the field.
        "u.strings = u.any = u.strings;",
        // A type argument inside another one has to be equal.
        "u.anyNested = u.nested;",
        "u.boundedNums = u.anyNums;",
        // The type variables of two captures differ.
        "u.anyNum().list = u.anyNum().list;",
        "u.array[0] = u.integerArray[0];",
        "u.string = 5;",
        "u.anyAbove().string = 5;",
        "u.integer = \"a\";",
        // The type variable of a capture outside the assignment does not count.
        "u.two(u.textCap(), u.integer = \"a\");",
        "u.two(u.integer = \"a\", u.textCap());",
        // Nor does one of an operand that comes after the conversion of this one.
        "u.integer = b ? (b ? \"a\" : null) : (u.textCap() == null ? null : null);",
        "u.strings = b ? u.strings : u.integers;",
        // No chain of conversions can have both `Mid<Integer>` and `List<String>`.
        "u.strings = u.mid;",
        "u.ofText = u.ofInteger;",
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, SemanticError, "{code}: {message}");
        let has_reason = message.ends_with(" with other type arguments");
        assert!(has_reason, "{code}: {message}");
    }
    // The classes do not permit this one.
    let (_, message) = refusal(&library, &in_method("u.strings = u.type;"));
    assert!(message.starts_with("cannot assign"), "{message}");
    assert!(!message.contains("type arguments"), "{message}");
}
