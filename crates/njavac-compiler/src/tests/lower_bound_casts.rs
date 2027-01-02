//! Casts and comparisons of values that only a lower bound outside the bound of its type parameter
//! makes a subtype (JLS 25 §4.10.2, §5.5, §15.20.2, §15.21.3): `Num<? super Object>` is below
//! `Number`.

use super::class_path::{compile, references};
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

/// `{N}` stands for `Number`.
const CLASSES: &str = "
    interface Runs
      abstract run()V
    interface Mark
    class Num = <T:{N}>{O}
      field integer {I}
      get(){N} = ()TT;
    class Of = <T:{I}>{O}
      field all [{O} = [TT;
      field rows [[{O} = [[TT;
    class Sub : X Runs
    class Twin : X Runs
    class Subs = <T:LSub;>{O}
      field all [{O} = [TT;
    class Task = <T::LRuns;>{O}
    class Both = <T:{N}:LRuns;>{O}
      field value {O} = TT;
      field values [{N} = [TT;
    class Items = <T:{N}>{O}
      field all [{O} = [TT;
      field rows [[{O} = [[TT;
    class OfString = <T:{S}>{O}
    class Strings : Holds = <T:{S}>LHolds<TT;>;
    class Keep = <E:{O}>{O}
      field kept {O} = TE;
      put({O})V = (TE;)V
    class Kept : Keep = LKeep<{N}>;
    class Amount = <T:{N}>{O}
      field value {N} = TT;
    class Count : Amount = <T:{I}>LAmount<TT;>;
    class Limit = <T:{N}>{O}
      set({N})V = (TT;)V
    class Value = <T::LRuns;>{O}
      field value LRuns; = TT;
      field values [LRuns; = [TT;
    class Views = <T::LRuns;>{O}
      view()LHolds; = ()LHolds<+TT;>;
    class Base = <X:{O}>{O}
      last(){O} = ()TX;
    class Late : Base = <A::LMark;B::LRuns;>LBase<TA;>;
    class Lost = <T:LGone;>{O}
      field number {N}
    class Holds = <T:{O}>{O}
      field v {O} = TT;
    class Nums : Holds = <T:{N}>LHolds<TT;>;
    interface Gen = <T:{O}>{O}
    class Gens : Holds = <T::LGen;>LHolds<TT;>;
    class RunsGen : Holds = <T::LRuns;:LGen;>LHolds<TT;>;
    class GenRuns : Holds = <T::LGen;:LRuns;>LHolds<TT;>;
    class ThroughVariable : Holds = <A::LGen;T:TA;>LHolds<TT;>;
    class ObjectGen : Holds = <T:{O}:LGen;>LHolds<TT;>;
    class GenText : Holds = <T::LGen<{S}>;>LHolds<TT;>;
    interface Few = <T:{N}>{O}
    class RawFew : Holds = <T::LFew;>LHolds<TT;>;
    class Lib : Gone
    interface Tag
    interface Low : - Tag
    class Held : Holds Low = <T::LTag;>LHolds<TT;>;LLow;
    class Outer : Holds = <X:LHeld<-LLow;>;>LHolds<TX;>;
    class Dual : Holds = <A:{N}B:TA;>LHolds<TA;>;
    class Deep : Holds = <A:{O}B:TA;T:{N}>LHolds<[TT;>;
    class Next : Holds = <T:{N}>LHolds<TT;>;
      next()LNext; = ()LNext<-TT;>;
    class Step = <A:{N}S:{O}>{O}
      dual()LDual; = ()LDual<TA;-TS;>;
    class Duo = <A:{O}B:{I}>{O}
      a(){O} = ()TA;
    class Two = <A:{I}B:Ljava/lang/Short;>{O}
      a(){I} = ()TA;
    class Loop = <T::Ljava/lang/Iterable;>{O}
    class Open = <T::Ljava/lang/AutoCloseable;>{O}
    class Table = <T:{O}>{O}
      row()LTable$Row; = ()LTable<TLost;>.Row;
    class Table$Row
      duo()LDuo; = ()LDuo<*-TT;>;
    class Use
      table()LTable; = ()LTable<{O}>;
      final field open LOpen; = LOpen<-{O}>;
      field texts LNums; = LNums<-{S}>;
      field dual LDual; = LDual<*-{S}>;
      both()LBoth; = ()LBoth<-{I}>;
      keep()LKeep; = ()LKeep<{N}>;
      kept()LKept;
      count()LCount; = ()LCount<-{O}>;
      limit()LLimit; = ()LLimit<{I}>;
      runsAboveInteger()LValue; = ()LValue<-{I}>;
      deep()LDeep; = ()LDeep<[{N}-{S}-{N}>;
      deepText()LDeep; = ()LDeep<{O}*-{S}>;
      ints()LDeep; = ()LDeep<[I-{O}-{N}>;
      texted()LNext; = ()LNext<-{S}>;
      within()LNext; = ()LNext<-{I}>;
      gone()LValue; = ()LValue<-LGone;>;
      field integers LNums; = LNums<-{I}>;
      lib()LLib;
      field gens LGens; = LGens<-{S}>;
      field runsGen LRunsGen; = LRunsGen<-{S}>;
      field genRuns LGenRuns; = LGenRuns<-{S}>;
      field throughVariable LThroughVariable; = LThroughVariable<*-{S}>;
      field objectGen LObjectGen; = LObjectGen<-{S}>;
      field genText LGenText; = LGenText<-{S}>;
      field rawFew LRawFew; = LRawFew<-{S}>;
      field libs LNums; = LNums<-LLib;>;
      field outer LOuter; = LOuter<-{O}>;
      step()LStep; = ()LStep<*{S}>;
      duo()LDuo; = ()LDuo<*-{O}>;
      two()LTwo; = ()LTwo<-{O}-{O}>;
      extending()LNums; = ()LNums<+{I}>;
      static varargs many([{N})V
      static varargs sum([I)V
      static one({N})V
      num()LNum; = ()LNum<-{O}>;
      items()LItems; = ()LItems<-{S}>;
      textNum()LNum; = ()LNum<-{S}>;
      of()LOf; = ()LOf<-{O}>;
      ofString()LOfString; = ()LOfString<-{O}>;
      string()LStrings; = ()LStrings<-{S}>;
      marked()LOf; = ()LOf<-LMark;>;
      twin()LKeep; = ()LKeep<LTwin;>;
      subs()LSubs; = ()LSubs<-LMark;>;
      task()LTask; = ()LTask<-{O}>;
      runs()LValue; = ()LValue<-{S}>;
      loops()[LLoop; = ()[LLoop<-{O}>;
      views()LViews; = ()LViews<-{S}>;
      late()LLate; = ()LLate<*-LMark;>;
      loop()LLoop; = ()LLoop<-{O}>;
      lost()LLost; = ()LLost<-{O}>;";

fn library() -> (Root, Library) {
    class_path(&CLASSES.replace("{N}", "Ljava/lang/Number;"))
}

fn in_method(code: &str) -> String {
    format!("class X {{ void f(Use u, Number n, Object o, boolean b) {{ {code} }} }}")
}

/// The classes in the casts and `instanceof` instructions of the code, in their order.
fn checks(library: &Library, code: &str) -> Vec<String> {
    let found = references(library, &in_method(code));
    let is_check = |it: &String| it.starts_with("checkcast ") || it.starts_with("instanceof ");
    found.into_iter().filter(is_check).collect()
}

fn assert_refused(rows: &[(&str, DiagnosticCode, &str)]) {
    let (_root, library) = library();
    for &(code, expected, message) in rows {
        let found = refusal(&library, &in_method(code));
        assert_eq!(found.0, expected, "{code}: {}", found.1);
        assert!(found.1.contains(message), "{code}: {}", found.1);
    }
}

#[test]
fn a_cast_to_a_type_above_a_lower_bound_checks_only_what_a_use_needs() {
    let (_root, library) = library();
    let number = "checkcast java/lang/Number";
    let integer = "checkcast java/lang/Integer";
    let runs = "checkcast Runs";
    let string = "checkcast java/lang/String";
    for (code, expected) in [
        ("o = (Number) u.num();", vec![]),
        ("o = (Runs) u.task();", vec![]),
        // The value of a call has a type variable that is below `Runs` through another one.
        ("o = (Runs) u.late().last();", vec![]),
        // Another cast to a supertype checks nothing either.
        ("o = (java.io.Serializable) (Number) u.num();", vec![]),
        // An unchecked conversion checks nothing, and a checked one does (§5.1.6.3).
        ("o = (Gen<String>) u.gens.v;", vec![]),
        ("o = (Gen<?>) u.gens.v;", vec!["checkcast Gen"]),
        // The erasure of the operand is that of the leftmost bound.
        ("o = (Gen<String>) u.genRuns.v;", vec![]),
        ("o = (Gen<String>) u.throughVariable.v;", vec![]),
        ("o = (Gen<String>) u.runsGen.v;", vec!["checkcast Gen"]),
        ("o = (Gen<String>) u.objectGen.v;", vec!["checkcast Gen"]),
        // These uses take each object. The store to an array checks it itself.
        ("Number[] a = { b ? (Number) u.num() : n };", vec![]),
        ("u.many((Number) u.num());", vec![]),
        ("b = (b ? (Number) u.num() : n) == n;", vec![]),
        ("o = (Number) (b ? (Number) u.num() : n);", vec![]),
        ("synchronized ((Number) u.num()) { }", vec![]),
        ("assert b : (Number) u.num();", vec![]),
        // The other operand has the class of its type, and keeps its cast.
        (
            "Number[] a = { b ? (Number) u.num() : u.keep().kept };",
            vec![number],
        ),
        (
            "b = (b ? (Number) u.num() : u.keep().kept) == n;",
            vec![number],
        ),
        // This conditional expression is a numeric one.
        (
            "Integer i = 1; b = (b ? (Integer) u.of() : i) == i;",
            vec![],
        ),
        ("Integer i = 1; o = b ? (Integer) u.of() : i;", vec![]),
        ("Integer i = 1; u.many(b ? (Integer) u.of() : i);", vec![]),
        (
            "Integer i = 1; Integer[] a = { b ? (Integer) u.of() : i };",
            vec![],
        ),
        // The store checks an object only for the class of the array, and gives the object.
        (
            "int i = (((Number[][]) u.items().rows)[0] = (Number[]) u.items().all).length;",
            vec!["checkcast [Ljava/lang/Object;"],
        ),
        (
            "Integer i = 1; Integer[] a = { i }; o = b ? (a[0] = (Integer) u.of()) : i;",
            vec![],
        ),
        (
            "Number[] a = { n }; int i = (a[0] = (Number) u.num()).intValue();",
            vec![number],
        ),
        (
            "u.keep().kept = ((Number[]) u.items().all)[0] = (Number) u.num();",
            vec![number],
        ),
        // A clone has the class of the array.
        (
            "b = (b ? (Integer[][]) u.marked().rows : new String[1][])[0].clone()[0] \
             instanceof java.io.Serializable;",
            vec![
                "checkcast [Ljava/lang/Object;",
                "checkcast [Ljava/lang/Object;",
                "instanceof java/lang/Object",
            ],
        ),
        // An object or operand that can lack its class is cast only to the class that the call
        // names. Another operand keeps its cast.
        (
            "(b ? ((Sub[]) u.subs().all)[0] : u.twin().kept).run();",
            vec!["checkcast Runs", "checkcast Twin"],
        ),
        (
            "(b ? u.both().values[0] : null).run();",
            vec!["checkcast Runs"],
        ),
        ("u.both().value.run();", vec!["checkcast Runs"]),
        (
            "(b ? (b ? ((Integer[]) u.marked().all)[0] : null) : n).intValue();",
            vec![number],
        ),
        (
            "o = (b ? (Integer[]) u.marked().all : new Long[1]).clone();",
            vec!["checkcast [Ljava/lang/Number;"],
        ),
        // The type of the parameter in the declaration decides, whatever gives that in the call.
        ("u.kept().put((Number) u.num());", vec![]),
        ("u.limit().set((Integer) u.of());", vec![number]),
        (
            "Integer i = 1; u.limit().set(b ? (Integer) u.of() : i);",
            vec![number],
        ),
        ("u.limit().set(b ? (Integer) u.of() : null);", vec![number]),
        // So does that of a field whose type is a type variable of a capture.
        (
            "u.count().value = b ? (Integer) u.of() : null;",
            vec![number],
        ),
        // A primitive value needs its wrapper class, also as an element.
        ("u.sum((Integer) u.of());", vec![integer]),
        (
            "Integer i = 1; u.sum(b ? (Integer) u.of() : i);",
            vec![integer],
        ),
        (
            "Integer i = 1; int k = b ? (Integer) u.of() : i;",
            vec![integer],
        ),
        // Each other use casts to the class, that of the variable or parameter.
        (
            "Integer i = 1; java.io.Serializable s = b ? (Integer) u.of() : i;",
            vec!["checkcast java/io/Serializable"],
        ),
        (
            "Integer i = 1; u.runsAboveInteger().value = b ? (Integer) u.of() : i;",
            vec![runs],
        ),
        (
            "Integer i = 1; u.keep().kept = b ? (Integer) u.of() : i;",
            vec![number],
        ),
        ("n = (Number) u.num();", vec![number]),
        ("n = (Number) (b ? (Number) u.num() : n);", vec![number]),
        ("Runs r = (Runs) u.runs().value;", vec![runs]),
        ("Runs[] a = u.runs().values;", vec!["checkcast [LRuns;"]),
        ("int i = ((Number) u.num()).intValue();", vec![number]),
        ("int i = ((Number) u.num()).hashCode();", vec![]),
        ("int i = ((Number[]) u.items().all).length;", vec![]),
        ("o = \"a\" + ((Number[]) u.items().all)[0];", vec![]),
        ("int i = ((Number[]) u.items().all)[0].hashCode();", vec![]),
        ("n = ((Number[]) u.items().all)[0];", vec![number]),
        ("for (Object e : (Number[]) u.items().all) { }", vec![]),
        (
            "for (Number e : (Number[]) u.items().all) { }",
            vec![number],
        ),
        ("int i = ((Number[][]) u.items().rows)[0].length;", vec![]),
        // The virtual machine requires an array.
        (
            "int i = u.deepText().v.length;",
            vec!["checkcast [Ljava/lang/Object;"],
        ),
        ("int i = ((int[]) u.ints()).length;", vec!["checkcast [I"]),
        // The other operand has the class of its type, and keeps its cast.
        (
            "int i = (b ? (Number) u.num() : u.keep().kept).hashCode();",
            vec![number],
        ),
        ("u.one((Number) u.num());", vec![number]),
        ("((Runs) u.late().last()).run();", vec![runs]),
        (
            "long l = (long) u.of();",
            vec!["checkcast java/lang/Integer"],
        ),
        ("u.keep().kept = (Number) u.num();", vec![number]),
        (
            "long l = (long) (b ? u.texts.v : n);",
            vec!["checkcast java/lang/Long"],
        ),
        // A narrowing conversion checks the class.
        ("o = (Runs) u.num();", vec![runs]),
        // A subtype of `Integer` cannot be cast to `Long`.
        (
            "long l = (long) u.duo().a();",
            vec!["checkcast java/lang/Integer"],
        ),
        // The bound `Integer` of the value does not convert, but a path leads to `Short`.
        (
            "short s = (short) u.two().a();",
            vec!["checkcast java/lang/Short"],
        ),
        // A field and an array of an interface type can have each object.
        ("o = (Runs) u.runs().value;", vec![]),
        ("Runs r = u.runs().value;", vec![runs]),
        // The call itself needs the interface.
        ("u.runs().value.run();", vec!["checkcast Runs"]),
        ("for (Runs r : u.runs().values) { }", vec![runs]),
        // These uses need no object of the interface.
        ("int i = u.runs().values.length;", vec![]),
        ("o = u.runs().values[0];", vec![]),
        ("Runs r = u.runs().values[0];", vec![runs]),
        // The array only has the class of the first bound.
        ("for (Runs r : u.both().values) { }", vec![runs]),
        // A value of a type variable whose lower bound is outside the bound, and one within it.
        ("o = (Number) u.texts.v;", vec![]),
        (
            "o = (java.io.Serializable) u.integers.v;",
            vec!["checkcast java/io/Serializable"],
        ),
        // A conversion that narrows, also after one that widens.
        (
            "o = (Few<? extends Number>) u.rawFew.v;",
            vec!["checkcast Few"],
        ),
        (
            "o = (Few<? extends Number>) (Few) u.rawFew.v;",
            vec!["checkcast Few"],
        ),
        // A value with a lower bound is outside of the cast.
        ("Object c = u.num(), a = (Number) o;", vec![number]),
        ("Object a = (Number) o, c = u.num();", vec![number]),
        (
            "Object c = u.of(), a = (long) o;",
            vec!["checkcast java/lang/Long"],
        ),
        ("Object c = u.two(), a = (long) u.duo().a();", vec![integer]),
        // The value of an `Integer` does not widen to `char`.
        (
            "char c = (char) (u.of() == null ? o : null);",
            vec!["checkcast java/lang/Character"],
        ),
        // A value of a wrapper class is unboxed, whatever paths there are.
        (
            "Integer i = 1; long l = (long) (u.two() == null ? i : null);",
            vec![],
        ),
        // A value that has the class of its bound keeps its cast if the capture that leads to the
        // value from another class is outside of the use.
        ("o = u.ofString() + (\"\" + u.string().v);", vec![string]),
        ("o = u.ofString() + \"\" + u.string().v;", vec![]),
        ("o = u.ofString() + (\"\" + 1) + u.string().v;", vec![]),
        ("assert u.ofString() == null : u.string().v;", vec![string]),
    ] {
        assert_eq!(checks(&library, code), expected, "{code}");
    }
}

#[test]
fn instanceof_is_true_for_each_object_whose_cast_checks_nothing() {
    let (_root, library) = library();
    for (code, expected) in [
        (
            "b = u.num() instanceof Number;",
            "instanceof java/lang/Object",
        ),
        (
            "b = u.task() instanceof Runs;",
            "instanceof java/lang/Object",
        ),
        (
            "b = (b ? n : ((Number) u.num())) instanceof Number;",
            "instanceof java/lang/Object",
        ),
        (
            "b = u.texts.v instanceof Number;",
            "instanceof java/lang/Object",
        ),
        // The lower bound is in the capture of a later selection.
        (
            "b = u.step().dual().v instanceof Number;",
            "instanceof java/lang/Object",
        ),
        // A field of an interface type can have each object.
        (
            "b = u.runs().value instanceof Runs;",
            "instanceof java/lang/Object",
        ),
        // The lower bound of another type variable leads to that of the value.
        (
            "b = u.dual.v instanceof Number;",
            "instanceof java/lang/Object",
        ),
        (
            "b = u.texted().next().v instanceof Number;",
            "instanceof java/lang/Object",
        ),
        // The type variable of the value is below the one with the lower bound.
        (
            "b = u.views().view().v instanceof Runs;",
            "instanceof java/lang/Object",
        ),
        // The lower bound is below an array of another type variable, without being an array.
        (
            "b = u.deep().v instanceof Number[];",
            "instanceof java/lang/Object",
        ),
        // The class of the lower bound is not known.
        (
            "b = u.gone().value instanceof Runs;",
            "instanceof java/lang/Object",
        ),
        // The field permits each object, although the bounds of its type permit only a `Number`.
        (
            "b = (u.integers.v = (Integer) u.of()) instanceof Number;",
            "instanceof java/lang/Object",
        ),
        (
            "b = (u.integers.v = u.of()) instanceof Number;",
            "instanceof java/lang/Object",
        ),
        (
            "b = (u.integers.v = 1) instanceof Number;",
            "instanceof java/lang/Number",
        ),
        // The superclass of the value cannot be read.
        (
            "b = (u.libs.v = u.lib()) instanceof Number;",
            "instanceof java/lang/Object",
        ),
        // The common type of the elements has only interfaces.
        (
            "b = (b ? (Integer[]) u.marked().all : new String[1])[0] instanceof java.io.Serializable;",
            "instanceof java/lang/Object",
        ),
        (
            "b = ((b ? (Integer[]) u.marked().all : new String[1])[0] = ((Integer[]) u.marked().all)[0]) \
             instanceof java.io.Serializable;",
            "instanceof java/lang/Object",
        ),
        (
            "b = (b ? new Integer[1] : new String[1])[0] instanceof java.io.Serializable;",
            "instanceof java/io/Serializable",
        ),
        // The bound has the type arguments.
        (
            "b = u.genText.v instanceof Gen<String>;",
            "instanceof java/lang/Object",
        ),
        // The lower bound is within the bound, or the conversion narrows.
        (
            "b = (Few) u.rawFew.v instanceof Few<? extends Number>;",
            "instanceof Few",
        ),
        (
            "b = u.within().next().v instanceof Number;",
            "instanceof java/lang/Number",
        ),
        (
            "b = (Number) u.num() instanceof Integer;",
            "instanceof java/lang/Integer",
        ),
        ("b = u.num() instanceof Runs;", "instanceof Runs"),
        // A capture outside of the test, and one in an operand of its value.
        (
            "Object c = u.of(), a = u.within().next().v instanceof Number;",
            "instanceof java/lang/Number",
        ),
        (
            "b = (u.of() == null ? u.within().next().v : null) instanceof Number;",
            "instanceof java/lang/Object",
        ),
    ] {
        assert_eq!(checks(&library, code), [expected], "{code}");
    }
    // Only the lower bound of the object that has the field permits the value.
    for code in [
        "b = (u.outer.v.v = b ? 1 : null) instanceof Tag;",
        "b = (u.outer.v.v += \"x\") instanceof Tag;",
    ] {
        assert_eq!(
            checks(&library, code),
            ["checkcast Held", "instanceof java/lang/Object"],
            "{code}"
        );
    }
}

#[test]
fn a_lower_bound_makes_operands_comparable() {
    let (_root, library) = library();
    for code in [
        "b = u.num() == n;",
        "b = n != u.num();",
        // The `String` is below the type variable.
        "b = u.textNum().get() == \"x\";",
        // The lower bound is that of another type variable.
        "b = u.dual.v == \"x\";",
    ] {
        assert_eq!(checks(&library, code), [""; 0], "{code}");
    }
}

#[test]
fn a_conversion_that_no_lower_bound_permits_is_refused() {
    assert_refused(&[
        ("o = (String) u.num();", SemanticError, "incompatible types"),
        (
            "o = (Number) u.textNum();",
            SemanticError,
            "incompatible types",
        ),
        (
            "int i = (int) u.num();",
            SemanticError,
            "incompatible types",
        ),
        // The capture that permits it is outside of the use.
        (
            "Object c = u.of(), a = (int) u.num();",
            SemanticError,
            "incompatible types",
        ),
        (
            "o = u.textNum() + (\"\" + (n == \"x\"));",
            SemanticError,
            "incomparable types",
        ),
        (
            "Number c = u.num().hashCode(), d = o;",
            SemanticError,
            "cannot assign",
        ),
        (
            "Number d = o, c = u.num().hashCode();",
            SemanticError,
            "cannot assign",
        ),
        (
            "Number[] a = { u.num().hashCode(), o };",
            SemanticError,
            "cannot assign",
        ),
        (
            "Number[] a = { o, u.num().hashCode() };",
            SemanticError,
            "cannot assign",
        ),
        (
            "b = u.num() instanceof String;",
            SemanticError,
            "incompatible types",
        ),
        ("b = u.num() == \"x\";", SemanticError, "incomparable types"),
        ("u.textNum().integer += \"x\";", SemanticError, "operands"),
        (
            "for (Object e : u.num()) { }",
            SemanticError,
            "cannot iterate",
        ),
        // The type variable has no lower bound.
        (
            "b = u.extending().v == \"x\";",
            SemanticError,
            "incomparable types",
        ),
    ]);
}

/// A `protected` method needs an object of the class of the code (JVMS 25 §4.10.1.8), and a field
/// needs one of the class that declares the field.
#[test]
fn an_operand_has_the_class_that_the_use_of_a_member_needs() {
    let (_root, library) = library();
    let object = "(b ? ((Sub[]) u.subs().all)[0] : new Twin())";
    let method = |code: &str| format!("void f(Use u, boolean b) throws Throwable {{ {code} }}");
    for code in [
        format!("{object}.clone();"),
        format!("{object}.v++;"),
        "int i = (b ? (b ? ((Sub[]) u.subs().all)[0] : null) : this).v;".to_owned(),
    ] {
        let found = references(&library, &format!("class X {{ int v; {} }}", method(&code)));
        let casts: Vec<_> = found
            .iter()
            .filter(|it| it.starts_with("checkcast "))
            .collect();
        assert_eq!(casts, ["checkcast X"], "{code}");
    }
}

/// The virtual machine lets each class widen to an interface (JVMS 25 §4.10.1.2), also `String`.
#[test]
fn an_operand_can_be_a_string_where_a_call_names_an_interface_of_the_source() {
    let source = "interface Right { void m(); }
        class X { void f(Use u, boolean b) {
            (b ? ((Low[]) u.lows().all)[0] : u.words().value).m(); } }";
    let (_root, library) = class_path(
        "
        class Low : - Right java/io/Serializable
        class Lows = <T:LLow;>{O}
          field all [{O} = [TT;
        class Words = <T:{S}:LRight;>{O}
          field value {S} = TT;
        class Use
          lows()LLows; = ()LLows<-Ljava/lang/Thread;>;
          words()LWords; = ()LWords<*>;",
    );
    compile(&library, &[source]).unwrap();
}

#[test]
fn a_conversion_whose_path_is_not_known_or_not_used_yet_is_unsupported() {
    let cause = "a lower bound whose effect is not known in a conversion of";
    assert_refused(&[
        // The classes alone permit the cast to `Runs`.
        ("o = (Runs) u.lost();", UnsupportedSemantic, cause),
        ("b = u.lost() instanceof Runs;", UnsupportedSemantic, cause),
        ("b = u.lost() == n;", UnsupportedSemantic, "this comparison"),
        // `Integer` and `Short` are supertypes, and no rule gives them an order.
        ("int i = (int) u.two().a();", UnsupportedSemantic, cause),
        // The value in the condition can make `Object` a subtype of `Integer`.
        (
            "long l = (long) (u.of() == null ? o : null);",
            UnsupportedSemantic,
            cause,
        ),
        (
            "b = (u.of() == null ? o : null) instanceof Number;",
            UnsupportedSemantic,
            cause,
        ),
        // That in the index can make `Object` a subtype of `Number`.
        (
            "Number[] a = { n }; a[u.num().hashCode()] = o;",
            UnsupportedSemantic,
            cause,
        ),
        (
            "Number[] a = { n }; a[u.num().hashCode()] = b ? o : n;",
            UnsupportedSemantic,
            cause,
        ),
        // The type arguments of the value are not known.
        (
            "int i = (int) u.table().row().duo().a();",
            UnsupportedSemantic,
            cause,
        ),
        // The type `String` names no type variable of the value on which it is selected.
        (
            "o = (Number) u.textNum().toString();",
            UnsupportedSemantic,
            cause,
        ),
        // An equal capture is outside of the cast.
        (
            "Object c = u.textNum(), a = (Number) u.textNum().toString();",
            UnsupportedSemantic,
            cause,
        ),
        (
            "b = u.textNum().toString() == n;",
            UnsupportedSemantic,
            "this comparison",
        ),
        (
            "u.lost().number += \"x\";",
            UnsupportedSemantic,
            "field `number`",
        ),
        (
            "for (Object e : u.lost()) { }",
            UnsupportedSemantic,
            "over an `Iterable`",
        ),
        (
            "try (u.open) { }",
            UnsupportedSemantic,
            "only a lower bound can make an `AutoCloseable`",
        ),
        (
            "for (Object e : u.loop()) { }",
            UnsupportedSemantic,
            "over an `Iterable`",
        ),
        // The array is below `Iterable`, too.
        (
            "for (Object e : u.loops()) { }",
            UnsupportedSemantic,
            "over an `Iterable`",
        ),
    ]);
}
