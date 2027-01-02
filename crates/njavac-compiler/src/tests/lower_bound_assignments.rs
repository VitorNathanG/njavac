//! Values that only a lower bound outside the bound of its type parameter makes assignable (JLS 25
//! §4.10.2, §5.2): `Num<? super Object>` is below the type variable of its capture, and that is
//! below `Number`.

use super::class_path::references;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{N}` stands for `Number`.
const CLASSES: &str = "
    interface Mark
    interface Runs
    interface List = <E:{O}>{O}
    package class p/Hidden
    class p/Holder
      field hidden Lp/Hidden;
    class Num = <T:{N}>{O}
      get(){N} = ()TT;
      self()LNum; = ()LNum<TT;>;
      field number {N}
      field numbers [{N}
      field character Ljava/lang/Character;
    class Of = <T:{I}>{O}
      field value I
    class Task = <T::LRuns;>{O}
      field runs LRuns;
    class Keep = <E:{O}>{O}
      field kept {O} = TE;
    class NumKeep : Keep = <T:{N}>LKeep<{N}>;
    class Pair = <A::LMark;B::LRuns;>{O}
      first()LMark; = ()TA;
    class Base = <X:{O}>{O}
      last(){O} = ()TX;
    class Late : Base = <A::LMark;B::LRuns;>LBase<TA;>;
    class Lists = <T::LList<{I}>;>{O}
    class Self = <T:LSelf;>{O}
    package interface p/Hid
    interface Red : - p/Hid
    interface Blue
    class Apple : - Red Blue
    class Berry : - Red Blue
    class Mixed : - Mark = <T::LRed;:LBlue;>{O}LMark;
    class Takes = <T::Lp/Hid;>{O}
      set(Lp/Hid;)V = (TT;)V
    class Reds = <T::LRed;>{O}
      field value LRed; = TT;
    class Nested = <T::LList<TT;>;>{O}
      lists()[LList; = ()[LList<TT;>;
    class Raws = <T::LList;>{O}
    class RawPair = <A::LMark;B::LList;>{O}
      first()LMark; = ()TA;
    class MarkLists : - Mark = <T::LList<{I}>;>{O}LMark;
    class Lost = <T:LGone;>{O}
    class OfHidden = <T:Lp/Hidden;>{O}
      field value Lp/Hidden;
    class BelowSource : Src = <T:{N}>LSrc;
    class Path = <A:{O}B:TA;>{O}
      field lists [LList; = [LList<{S}>;
      field orders [Ljava/lang/Comparable; = [Ljava/lang/Comparable<{S}>;
    class Use
      path()LPath; = ()LPath<[LList<{I}>;-{I}>;
      belowSource()LBelowSource; = ()LBelowSource<-{S}>;
      field number {N}
      field ints LList; = LList<{I}>;
      field texts LList; = LList<{S}>;
      holder()Lp/Holder;
      field lowSelf LSelf; = LSelf<-{S}>;
      num()LNum; = ()LNum<-{O}>;
      textNum()LNum; = ()LNum<-{S}>;
      anyNum()LNum; = ()LNum<*>;
      numKeep()LNumKeep; = ()LNumKeep<-{O}>;
      nums()[LNum; = ()[LNum<-{O}>;
      grid()[[LNum; = ()[[LNum<-{O}>;
      of()LOf; = ()LOf<-{O}>;
      ofs()[LOf; = ()[LOf<-{O}>;
      task()LTask; = ()LTask<-{O}>;
      textOf()LOf; = ()LOf<-{S}>;
      intTask()LTask; = ()LTask<-{I}>;
      keptRuns()LKeep; = ()LKeep<LRuns;>;
      apples()[LApple;
      berries()[LBerry;
      mixed()LMixed; = ()LMixed<-LMark;>;
      takes()LTakes; = ()LTakes<LRed;>;
      reds()LReds; = ()LReds<-{S}>;
      nested()LNested; = ()LNested<-{S}>;
      late()LLate; = ()LLate<*-LMark;>;
      pair()LPair; = ()LPair<*-LMark;>;
      lists()LLists; = ()LLists<-{O}>;
      raws()LRaws; = ()LRaws<-{O}>;
      rawPair()LRawPair; = ()LRawPair<*-LMark;>;
      markLists()LMarkLists; = ()LMarkLists<-LMark;>;
      lost()LLost; = ()LLost<-{O}>;
      hiddenInt()LOfHidden; = ()LOfHidden<-{I}>;
      ofHidden()LOfHidden; = ()LOfHidden<-{O}>;";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", "Ljava/lang/Number;"))
}

fn in_method(code: &str) -> String {
    format!("class X {{ Number f(Use u, Number n, boolean b) {{ {code} }} }}")
}

#[test]
fn a_value_is_cast_to_the_type_to_which_a_lower_bound_leads() {
    let (_root, library) = library();
    let number = "java/lang/Number";
    let integer = "java/lang/Integer";
    for (code, casts) in [
        ("Number m = u.num(); return m;", vec![number]),
        ("n = u.num().self(); return n;", vec![number]),
        ("u.number = u.num(); return n;", vec![number]),
        ("u.textNum().number += \"x\"; return n;", vec![number]),
        // The declaration of the field gives `Object`, and its type is `Number`.
        ("u.numKeep().kept += \"x\"; return n;", vec![number]),
        (
            "Number[] a = new Number[1]; Number m = a[0] = u.num(); return m;",
            vec![number],
        ),
        (
            "Number[] a = new Number[1]; Number m = a[0] = (b ? u.num() : n); return m;",
            vec![number],
        ),
        // The virtual machine checks an element when it is stored, with an exception of its own
        // (JLS 25 §15.26.1).
        (
            "Number[] a = new Number[1]; a[0] = u.num(); return n;",
            vec![],
        ),
        (
            "Number[] a = new Number[1]; a[0] = b ? n : (b ? u.num() : n); return n;",
            vec![],
        ),
        ("Number[] a = { n, b ? u.num() : n }; return n;", vec![]),
        (
            "Runs[] a = new Runs[1]; a[0] = u.late().last(); return n;",
            vec![],
        ),
        ("return (u.num());", vec![number]),
        // Each operand converts on its own.
        ("return b ? u.num() : u.of();", vec![number, number]),
        // An array is a subtype if its component type is one (JLS 25 §4.10.3).
        (
            "Number[] a = u.nums(); return n;",
            vec!["[Ljava/lang/Number;"],
        ),
        ("for (Number m : u.nums()) { } return n;", vec![number]),
        // The array is an `Object`, and that is the lower bound inside its own type.
        ("for (Number m : u.grid()) { } return n;", vec![number]),
        ("for (int i : u.ofs()) { } return n;", vec![integer]),
        // The virtual machine does not check the class of an interface.
        ("Runs r = u.task(); return n;", vec!["Runs"]),
        // A value of the first type variable, which need not be a `Runs`.
        ("Runs r = u.pair().first(); return n;", vec!["Runs"]),
        ("int i = u.of(); return n;", vec![integer]),
        // An element of a primitive type takes the unboxed value.
        ("long[] a = { u.of() }; return n;", vec![integer]),
        ("u.ints = u.lists(); return n;", vec!["List"]),
        // An unchecked conversion can follow the path from a type variable.
        ("u.texts = u.rawPair().first(); return n;", vec!["List"]),
        // Another one can follow the path to an array.
        ("u.path().lists = 5; return n;", vec!["[LList;"]),
        // The capture of the type of the object counts, too.
        (
            "u.textNum().number = b ? \"x\" : n; return n;",
            vec![number],
        ),
        ("u.textOf().value = \"x\"; return n;", vec![integer]),
        ("u.intTask().runs = 5; return n;", vec!["Runs"]),
        // The type of the array names the type variable.
        ("u.nested().lists()[0] = \"x\"; return n;", vec![]),
        ("u.nested().lists()[0] += \"x\"; return n;", vec![]),
        // The value of the assignment is cast only where its use needs the class.
        (
            "synchronized (u.nested().lists()[0] += \"x\") { } return n;",
            vec![],
        ),
        (
            "List l = u.nested().lists()[0] += \"x\"; return n;",
            vec!["List"],
        ),
        // The element has the type `Red & Blue`.
        (
            "(b ? u.apples() : u.berries())[0] = u.mixed(); return n;",
            vec![],
        ),
        (
            "Object o = (Red) ((b ? u.apples() : u.berries())[0] = u.mixed()); return n;",
            vec![],
        ),
        // The code cannot access the type of the parameter in the declaration.
        (
            "u.takes().set((b ? u.apples() : u.berries())[0] = u.mixed()); return n;",
            vec!["Red"],
        ),
        ("u.takes().set(u.reds().value); return n;", vec![]),
        // The declaration has the type `Object`, but the field has the type `Runs`.
        (
            "u.keptRuns().kept = u.late().last(); return n;",
            vec!["Runs"],
        ),
        // The value has no other cast.
        ("u.task().runs = u.late().last(); return n;", vec!["Runs"]),
        // No path is needed.
        ("Object o = u.num(); return n;", vec![]),
    ] {
        let found = references(&library, &in_method(code));
        let found: Vec<_> = found
            .iter()
            .filter_map(|it| it.strip_prefix("checkcast "))
            .collect();
        assert_eq!(found, casts, "{code}");
    }
}

/// The type of the object has a capture, although no class of the source has type parameters.
#[test]
fn a_lower_bound_counts_for_a_field_of_the_source() {
    let (_root, library) = library();
    for code in [
        "u.belowSource().number = \"x\";",
        "u.belowSource().number = b ? \"x\" : n;",
        "u.belowSource().number += \"x\";",
    ] {
        let program = in_method(&format!("{code} return n;"));
        let found = references(
            &library,
            &format!("{program} class Src {{ Number number; }}"),
        );
        let casts = found.iter().filter(|it| it.starts_with("checkcast"));
        assert_eq!(
            casts.collect::<Vec<_>>(),
            ["checkcast java/lang/Number"],
            "{code}"
        );
        let fields = found.iter().filter(|it| it.contains(".number:"));
        let mut fields = fields.peekable();
        assert!(fields.peek().is_some(), "{code}: {found:?}");
        for field in fields {
            assert!(field.contains("BelowSource.number:"), "{code}: {field}");
        }
    }
}

#[test]
fn a_value_that_no_lower_bound_makes_assignable_is_refused() {
    let (_root, library) = library();
    for code in [
        // The path ends at `Number`.
        "u.textNum().character = \"x\";",
        // `Num` is no subtype of `String`, and without a lower bound there is no path.
        "return u.textNum();",
        "return u.anyNum();",
        // The path ends at `Number`, `Runs` or `List<Integer>`.
        "Integer i = u.num();",
        "u.texts = u.markLists();",
        "int i = u.num();",
        // The path ends at `List<Integer>[]`.
        "u.path().orders = 5;",
        // An unboxing conversion narrows nothing.
        "byte b2 = u.of();",
        // The type variable is no array.
        "Number[] a = u.num();",
        // A capture in the condition is outside of the statement.
        "if (u.textNum() == null) return \"x\";",
    ] {
        let (code_found, message) = refusal(&library, &in_method(&format!("{code} return n;")));
        assert_eq!(code_found, SemanticError, "{code}: {message}");
        assert!(message.starts_with("cannot assign"), "{code}: {message}");
    }
}

#[test]
fn an_assignment_whose_path_is_not_known_or_not_accessible_is_unsupported() {
    let (_root, library) = library();
    for (code, expected) in [
        (
            "return u.lost();",
            "a lower bound whose effect is not known in a conversion of `Lost` to `Number` is unsupported",
        ),
        (
            "int i = u.lost(); return n;",
            "a lower bound whose effect is not known in a conversion of `Lost` to `int` is unsupported",
        ),
        // The type `Number[]` names no type variable, and it is not known whether the capture of
        // the object that has the array counts.
        (
            "u.textNum().numbers[0] = \"x\"; return n;",
            "a lower bound whose effect is not known in a conversion of `String` to `Number` is unsupported",
        ),
        // Nor is it known whether the capture of the assigned variable counts.
        (
            "u.lowSelf = \"x\"; return n;",
            "a lower bound whose effect is not known in a conversion of `String` to `Self` is unsupported",
        ),
        // Two types with type arguments would be in the chain of conversions, which is an error.
        (
            "u.texts = u.raws(); return n;",
            "a lower bound whose effect is not known in a conversion of `Raws` to `List` is unsupported",
        ),
        (
            "u.hiddenInt().value = 5; return n;",
            "a cast to the inaccessible type `p.Hidden` is unsupported",
        ),
        (
            "u.holder().hidden = u.ofHidden(); return n;",
            "a cast to the inaccessible type `p.Hidden` is unsupported",
        ),
    ] {
        let (code_found, message) = refusal(&library, &in_method(code));
        assert_eq!(code_found, UnsupportedSemantic, "{code}: {message}");
        assert_eq!(message, expected, "{code}");
    }
}
