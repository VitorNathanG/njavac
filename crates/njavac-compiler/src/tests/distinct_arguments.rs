//! Casts, `instanceof`, `==`, `!=` and `+=` with a `String` between types whose type arguments can
//! be provably distinct (JLS 25 §4.5, §4.5.1, §5.1.6.1, §5.5, §15.20.2, §15.21.3, §15.26.2).

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{N}` stands for `Number`, and `{P}` for `Comparable`, before its type arguments.
const CLASSES: &str = "
    interface Runs
    interface Box = <T:{O}>{O}
    interface Duo = <A:{O}B:{O}>{O}
    class TextBox : - Box = {O}LBox<{S}>;
    class IntBox : - Box = {O}LBox<{I}>;
    class NumBox : - Box = <T:{N}>{O}LBox<TT;>;
    class CompareBox : - Box = {O}LBox<{P}<{S}>;>;
    class ListBox : - Box = {O}LBox<LList<{S}>;>;
    class Plain
    class PlainBox : - Box = {O}LBox<LPlain;>;
    class IntDuo : - Duo = {O}LDuo<{I}{I}>;
    class CompareDuo : - Duo = {O}LDuo<{I}{P}<{S}>;>;
    interface IntFace : - Box = {O}LBox<{I}>;
    interface KeepsArguments : - IntFace = <X:{O}>{O}LIntFace;
    interface LosesArguments : - Box = <X:{O}>{O}LBox<{I}>;
    interface List = <E:{O}>{O}
    interface Nested : - Box = <T:{O}>{O}LBox<LList<TT;>;>;
    class TextNested : - Nested = {O}LNested<{S}>;
    interface Self : - Box = {O}LBox<LList<LSelf;>;>;
    class Keep = <T::LBox<LList<TT;>;>;>{O}
      get()LBox; = ()TT;
    class Keeps = <S:{O}>{O}
      keep()LKeep; = ()LKeep<+TS;>;
    class Sorted = <T::{P}<TT;>;>{O}
      get()Ljava/lang/Comparable; = ()TT;
    class Two = <A:{O}B:TA;>{O}
      second()Ljava/lang/Comparable; = (){P}<TB;>;
    class Num = <T:{N}>{O}
      field compared Ljava/lang/Comparable; = {P}<TT;>;
      box()LBox; = ()LBox<TT;>;
    class Held = <T::{P}<{I}>;>{O}
      field v Ljava/lang/Comparable; = TT;
      field array [Ljava/lang/Comparable; = [TT;
    class Hold = <A:{N}:{P}<TA;>;>{O}
      box()LBox; = ()LBox<TA;>;
      duo()LDuo; = ()LDuo<+LGone;TA;>;
      mixed()LDuo; = ()LDuo<{S}TA;>;
    class Runner = <T:{N}:LRuns;>{O}
      compared()Ljava/lang/Comparable; = (){P}<TT;>;
    class Both = <T::LBox<{I}>;:LRuns;>{O}
      get()LBox; = ()TT;
    interface Rows : - Box = <T:{O}>{O}LBox<[TT;>;
    class TextRows : - Rows = {O}LRows<{S}>;
    class Above = <A:{N}>{O}
      num()LNum; = ()LNum<-TA;>;
    class Numbers = <A:{N}:{P}<TA;>;>{O}
      array()[LBox; = ()[LBox<TA;>;
    class Ints = <T::LBox<{I}>;>{O}
      get()LBox; = ()TT;
    class Near = <A:{N}B::{P}<TA;>;>{O}
      field v Ljava/lang/Comparable; = TB;
    class Pair = <A:{N}B::{P}<+TA;>;>{O}
      field v Ljava/lang/Comparable; = TB;
    class Slot = <T:{O}>{O}
      field v {O} = TT;
    class Table = <T:{O}>{O}
      row()LTable$Row; = ()LTable<TT;>.Row;
      lost()LTable$Row; = ()LTable<TLost;>.Row;
    class Table$Row
      field compared Ljava/lang/Comparable; = {P}<TT;>;
      ints()LInts; = ()LInts<-TT;>;
    class RawRuns : - Box Runs
    class TextRuns : - Box Runs = {O}LBox<{S}>;LRuns;
    class Use
      field integer Ljava/lang/Comparable; = {P}<{I}>;
      field text Ljava/lang/Comparable; = {P}<{S}>;
      field above Ljava/lang/Comparable; = {P}<-{I}>;
      field integers [Ljava/lang/Comparable; = [{P}<{I}>;
      field texts [Ljava/lang/Comparable; = [{P}<{S}>;
      held()LHeld; = ()LHeld<*>;
      heldAboveText()LHeld; = ()LHeld<-{S}>;
      near()LNear; = ()LNear<-{S}*>;
      nearAboveText()LNear; = ()LNear<-{S}-{S}>;
      pair()LPair; = ()LPair<-{S}*>;
      goneSlot()LSlot; = ()LSlot<+{P}<+LGone;>;>;
      rawRuns()LRawRuns;
      textRuns()LTextRuns;
      listBox()LListBox;
      intNumBox()LNumBox; = ()LNumBox<{I}>;
      anyNumBox()LNumBox; = ()LNumBox<*>;
      intBoxes()LBox; = ()LBox<{I}>;
      any()LBox; = ()LBox<*>;
      aboveInteger()LBox; = ()LBox<-{I}>;
      textNested()LTextNested;
      textBox()LTextBox;
      intBox()LIntBox;
      aboveIntegerType()Ljava/lang/Class; = ()Ljava/lang/Class<-{I}>;
      textType()Ljava/lang/Class; = ()Ljava/lang/Class<{S}>;
      comparables()[LBox; = ()[LBox<+{P}<*>;>;
      numberArrays()LNumbers; = ()LNumbers<*>;
      ints()LInts; = ()LInts<-LTextBox;>;
      table()LTable; = ()LTable<LTextBox;>;
      serialNum()LNum; = ()LNum<+Ljava/io/Serializable;>;
      intNum()LNum; = ()LNum<-{I}>;
      runner()LRunner; = ()LRunner<*>;
      intFace()LIntFace;
      losesText()LLosesArguments; = ()LLosesArguments<{S}>;
      losesInt()LLosesArguments; = ()LLosesArguments<{I}>;
      rows()LRows; = ()LRows<*>;
      above()LAbove; = ()LAbove<*>;
      both()LBoth; = ()LBoth<*>;
      numbers()Ljava/lang/Comparable; = (){P}<{N}>;
      integers()Ljava/lang/Comparable; = (){P}<{I}>;
      aboveText()Ljava/lang/Comparable; = (){P}<-{S}>;
      array()[Ljava/lang/Comparable; = ()[{P}<{S}>;
      sorted()LSorted; = ()LSorted<*>;
      two()LTwo; = ()LTwo<{S}*>;
      nums()LBox; = ()LBox<+{N}>;
      runs()LBox; = ()LBox<+LRuns;>;
      strings()LBox; = ()LBox<{S}>;
      lists()LBox; = ()LBox<+LList<{I}>;>;
      raw()LBox;
      nested()LNested; = ()LNested<*>;
      keeps()LKeeps; = ()LKeeps<LSelf;>;
      textNum()LNum; = ()LNum<-{S}>;
      hold()LHold; = ()LHold<*>;
      gone()LBox; = ()LBox<+LGone;>;
      goneText()LDuo; = ()LDuo<+LGone;{S}>;";

fn library() -> (Root, Library) {
    let classes = CLASSES.replace("{N}", "Ljava/lang/Number;");
    class_path(&classes.replace("{P}", "Ljava/lang/Comparable"))
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, Object o, boolean b) {{ {code} }} }}")
}

#[test]
fn a_cast_between_types_without_distinct_arguments_is_valid() {
    let (_root, library) = library();
    for (code, class) in [
        ("o = (Integer) u.integers();", "java/lang/Integer"),
        // A lower bound is not compared.
        ("o = (Integer) u.aboveText();", "java/lang/Integer"),
        // The bound `Comparable<T>` of the type variable is compared without its type argument.
        ("o = (Integer) u.sorted().get();", "java/lang/Integer"),
        ("o = (String[]) u.array();", "[Ljava/lang/String;"),
        ("o = (IntBox) u.nums();", "IntBox"),
        ("o = (IntBox) u.raw();", "IntBox"),
        // The raw type has no parameterized supertype through its type parameter.
        ("o = (NumBox) u.runs();", "NumBox"),
        ("o = (LosesArguments) u.strings();", "LosesArguments"),
        // The type arguments of the upper bound `List<Integer>` are not compared.
        ("o = (ListBox) u.lists();", "ListBox"),
        // Both bounds of the type variable permit `Integer`.
        ("o = (IntBox) u.hold().box();", "IntBox"),
        // The class of the bound is missing.
        ("o = (IntBox) u.gone();", "IntBox"),
        // The type arguments of the conditional expression are not known.
        ("o = (IntBox) (b ? u.nums() : u.strings());", "IntBox"),
    ] {
        let found = references(&library, &in_method(code));
        let check = format!("checkcast {class}");
        assert!(found.contains(&check), "{code}: {found:?}");
    }
    // The value is a `Self`, so its type arguments are not compared with those of `Self`.
    references(&library, &in_method("o = (Self) u.keeps().keep().get();"));
    let found = references(&library, &in_method("b = u.nums() instanceof IntBox;"));
    assert!(found.contains(&"instanceof IntBox".to_owned()), "{found:?}");
}

#[test]
fn a_cast_between_types_with_distinct_arguments_is_refused() {
    let (_root, library) = library();
    for code in [
        "o = (Integer) u.numbers();",
        "o = (Integer[]) u.array();",
        // The bound of `B` is `A`, which is `String`.
        "o = (Integer) u.two().second();",
        "long l = (long) u.integers();",
        "o = (TextBox) u.nums();",
        // One part of the bound is enough.
        "o = (TextBox) u.both().get();",
        // `IntFace` has no type parameter, so its supertype keeps the type argument.
        "o = (KeepsArguments) u.strings();",
        // `Plain` is not final, but no subtype of `Runs`.
        "o = (PlainBox) u.runs();",
        // Neither `List<X>` nor `List<String>` is a type variable, and they are not the same type.
        "o = (TextNested) u.nested();",
        // The same holds for arrays.
        "o = (TextRows) u.rows();",
        // The lower bound is a type variable below `Number`.
        "o = (TextBox) u.above().num().box();",
        "o = (TextBox) u.hold().box();",
        // One type argument decides, whatever the others are.
        "o = (IntDuo) u.goneText();",
        "o = (CompareDuo) u.hold().mixed();",
        // Neither type is a supertype of the other.
        "o = (TextBox) u.intFace();",
        // The lower bound `Integer` is below the bound `Number`.
        "o = (TextBox) u.intNum().box();",
        // The supertype needs none of the type arguments that are not known.
        "o = (TextBox) (b ? u.losesText() : u.losesInt());",
        "b = u.nums() instanceof TextBox;",
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, SemanticError, "{code}: {message}");
        assert!(message.contains("incompatible types"), "{code}: {message}");
    }
}

#[test]
fn a_cast_whose_type_arguments_the_text_leaves_open_is_unsupported() {
    let (_root, library) = library();
    for code in [
        // The leftmost bound `Number` is distinct, and the bound `Comparable` is not.
        "o = (CompareBox) u.hold().box();",
        // The leftmost bound `Serializable` is not distinct, and the intersection with `Number` is.
        "o = (TextBox) u.serialNum().box();",
        // `Integer` is a `Number`, but no `Runs`.
        "int i = (int) u.runner().compared();",
        // `String` is a subtype of the type variable, and this of its bound `Number`.
        "o = (TextBox) u.textNum().box();",
        // The class of the other type argument is missing.
        "o = (CompareDuo) u.hold().duo();",
    ] {
        let (found, message) = refusal(&library, &in_method(code));
        assert_eq!(found, UnsupportedSemantic, "{code}: {message}");
        let cause = "a type argument whose effect is not known in a conversion";
        assert!(message.contains(cause), "{code}: {message}");
    }
}

/// The code of `==` and `!=` for two operands in both orders.
fn comparisons([a, b]: [&str; 2]) -> [String; 2] {
    [format!("b = {a} == {b};"), format!("b = {b} != {a};")]
}

#[test]
fn a_comparison_of_types_without_distinct_arguments_is_valid() {
    let (_root, library) = library();
    for operands in [
        // Only the erased bounds are compared, and neither type is a subtype of the other.
        ["u.lists()", "u.listBox()"],
        // A lower bound is not compared.
        ["u.aboveInteger()", "u.strings()"],
        // `TextNested` is a subtype of `Nested<?>`, whose wildcard is taken as written. That of its
        // capture would make the type arguments of `Box` distinct.
        ["u.nested()", "u.textNested()"],
        ["u.textType()", "String.class"],
        // A literal of a primitive type has the class that boxes it as its type argument.
        ["int.class", "Integer.class"],
        ["void.class", "Void.class"],
        // The upper bound `Object` permits each type argument, also one that is not known.
        ["u.aboveIntegerType()", "(b ? String.class : Integer.class)"],
        // It is not known whether the part `Box` is raw.
        ["(b ? u.rawRuns() : u.textRuns())", "u.intBoxes()"],
        // The type argument is not known, and neither class is a supertype of the other.
        ["(b ? u.intNumBox() : u.anyNumBox())", "u.intFace()"],
        // No class declares the type parameter that the signature names.
        ["u.table().lost()", "u.table().lost()"],
        // The class of the bound is missing, but the types are equal.
        ["u.gone()", "u.gone()"],
        // The bounds leave the comparison open, but one type is a subtype of the other.
        ["u.numberArrays().array()", "u.comparables()"],
        // `TextBox` is a subtype of the type variable, whose bound is `Box<Integer>`.
        ["u.ints().get()", "u.textBox()"],
        // No path through a lower bound is needed, so an open one does not matter.
        ["u.table().lost().ints().get()", "u.intBox()"],
    ] {
        for code in comparisons(operands) {
            references(&library, &in_method(&code));
        }
    }
}

#[test]
fn a_comparison_of_types_with_distinct_arguments_is_refused() {
    let (_root, library) = library();
    let invalid = (SemanticError, "incomparable types");
    let open = (UnsupportedSemantic, "this comparison of library types");
    for (operands, (code, message)) in [
        (["u.strings()", "u.intBoxes()"], invalid),
        (["u.nums()", "u.strings()"], invalid),
        // Neither class is a supertype of the other.
        (["u.intFace()", "u.textBox()"], invalid),
        (["u.textType()", "Integer.class"], invalid),
        (["long.class", "int.class"], invalid),
        (["int[].class", "long[].class"], invalid),
        // The type argument of a `?:` over two parameterizations is not known.
        (["u.textType()", "(b ? String.class : Integer.class)"], open),
        (["u.textNum().box()", "u.strings()"], open),
        // It is not known whether the lower bound is `TextBox`.
        (["u.table().lost().ints().get()", "u.textBox()"], open),
    ] {
        for source in comparisons(operands) {
            let found = refusal(&library, &in_method(&source));
            assert_eq!(found.0, code, "{source}: {}", found.1);
            assert!(found.1.contains(message), "{source}: {}", found.1);
        }
    }
}

#[test]
fn a_concatenation_is_cast_like_another_string() {
    let (_root, library) = library();
    for code in [
        "u.text += \"a\";",
        "u.texts[0] += \"a\";",
        // A lower bound is not compared.
        "u.above += \"a\";",
        // No class declares the type parameter that the signature names.
        "u.table().lost().compared += \"a\";",
        // The bound `Comparable<Integer>` is distinct, but `String` is the lower bound.
        "u.heldAboveText().v += \"a\";",
        "u.heldAboveText().array[0] += \"a\";",
        // The bound leaves the cast open, but `String` is the lower bound.
        "u.nearAboveText().v += \"a\";",
        // `String` is a subtype of `A`, and so of the bound `Comparable<? extends A>`.
        "u.pair().v += \"a\";",
        // The class of the bound in the type argument is missing.
        "u.goneSlot().v += \"a\";",
    ] {
        references(&library, &in_method(code));
    }
    let operands = (SemanticError, "invalid compound assignment operands");
    let cast = (SemanticError, "incompatible types");
    let open = (UnsupportedSemantic, "an assignment to field");
    for (code, (expected, message)) in [
        ("u.integer += \"a\";", operands),
        ("u.integers[0] += \"a\";", operands),
        ("u.table().row().compared += \"a\";", operands),
        ("u.held().v += \"a\";", cast),
        ("u.held().array[0] += \"a\";", cast),
        // `String` is a subtype of the type variable, and this of its bound `Number`.
        ("u.textNum().compared += \"a\";", open),
        ("u.near().v += \"a\";", open),
    ] {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, expected, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
}
