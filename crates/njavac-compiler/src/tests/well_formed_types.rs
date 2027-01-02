//! Which parameterized types a local variable can have (JLS 25 §4.5, §4.8, §4.9, §5.1.10).

use super::class_path::{compile, references};
use crate::diagnostic::CompileError;
use crate::diagnostic::DiagnosticCode::{self, SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const CLASSES: &str = "
    interface Runs
    interface Comp = <T:{O}>{O}
    interface Coll = <T:{O}>{O}
    interface Seq : - Coll = <T:{O}>{O}LColl<TT;>;
    interface Supply = <T:{O}>{O}
    class Base
    class Mid : Base
    class Leaf : Mid Runs
    final class Last : Base
    class Text : - Comp = {O}LComp<LText;>;
    class Color : Enm = LEnm<LColor;>;
    class Enm : - Comp = <E:LEnm<TE;>;>{O}LComp<TE;>;
    class Box = <T:{O}>{O}
    class RawBox : Box
    class Texts : Rows = LRows<LText;>;
    class Rows : - Seq = <T:{O}>{O}LSeq<TT;>;
    class OfTexts : Texts
    class Orphan : Gone
    class OfOrphan = <T:LOrphan;>{O}
    class Plain = <T:{O}>{O}
    class One = <T:LBase;>{O}
    class Two = <A:LBase;B:LBase;>{O}
    class Near = <A:{O}B:TA;>{O}
    class NearBase = <A:LBase;B:TA;>{O}
    class Same = <A::LComp<TA;>;B::LComp<TA;>;>{O}
    class List1 = <A:{O}B::LSeq<TA;>;>{O}
    class Above = <A:{O}B::LComp<-TA;>;>{O}
    class Both = <T:LBase;:LRuns;>{O}
    class Self = <T::LComp<TT;>;>{O}
    class OfEnm = <E:LEnm<TE;>;>{O}
    class RawSeq = <T::LSeq;>{O}
    class OfBase = <T:LBase;:LComp<LBase;>;>{O}
    class Held = <T:LBox<LText;>;>{O}
    class HeldSeq = <T::LSeq<LText;>;>{O}
    class HeldWild = <T::LSeq<+LBase;>;>{O}
    class Pair = <A::LSupply<LBase;>;B:TA;>{O}
    class Cm = <A:{O}B::LComp<TA;>;>{O}
    class Outer = <E:{O}>{O}
    class Outer$In = <F:{O}>{O}
    class Outer$Pl
    static class Outer$St = <F:{O}>{O}
    class Outer$St$Deep = <G:{O}>{O}
    class Ext : Outer = LOuter<LText;>;
    class Top
    class Top$Gen = <F:{O}>{O}
    class OfGone : Gone = <T:{O}>{O}
    class Beside = <A:{O}B:LBase;>{O}";

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

fn in_method(ty: &str) -> String {
    format!("class X {{ void f() {{ class Local extends Base {{ }} {ty} x; }} }}")
}

#[track_caller]
fn accept(library: &Library, types: &[&str]) {
    for ty in types {
        references(library, &in_method(ty));
    }
}

/// Check that each type is refused at the part of it between the marks `¦`.
#[track_caller]
fn refuse(library: &Library, code: DiagnosticCode, message: &str, types: &[&str]) {
    for ty in types {
        let marked = in_method(ty);
        let parts: Vec<&str> = marked.split('¦').collect();
        let [before, part, _] = parts[..] else {
            panic!("{ty} has not two marks");
        };
        match compile(library, &[&parts.concat()]) {
            Err(CompileError::Source(error)) => {
                let found = error.diagnostic;
                let span = (found.span.start, found.span.end);
                assert_eq!(found.code, code, "{ty}: {}", found.message);
                assert!(found.message.contains(message), "{ty}: {}", found.message);
                assert_eq!(span, (before.len(), before.len() + part.len()), "{ty}");
            }
            other => panic!("{ty}: {other:?}"),
        }
    }
}

const OUTSIDE: &str = "is not within the bound of the type parameter";
const TWO: &str = "a wildcard whose bounds give one type different type arguments";

#[test]
fn the_class_needs_as_many_type_parameters() {
    let (_root, library) = library();
    accept(
        &library,
        &["Plain<Text>", "Near<Base, Mid>", "Top.Gen<Text>"],
    );
    for (message, ty) in [
        ("`Base` has no type parameters", "¦Base<Text>¦"),
        ("`X` has no type parameters", "¦X<Text>¦"),
        ("`Outer.Pl` has no type parameters", "¦Outer.Pl<Text>¦"),
        (
            "`Near` has 2 type parameters, but 1 type arguments are given",
            "¦Near<Text>¦",
        ),
        (
            "`Plain` has 1 type parameters, but 2 type arguments are given",
            "¦Plain<Text, Text>¦",
        ),
        // The inner type comes first.
        (
            "`Near` has 2 type parameters, but 1 type arguments are given",
            "Base<¦Near<Text>¦>",
        ),
        // The number is checked before the kind of the class.
        ("`Outer.In` has 1 type parameters", "¦Outer.In<Text, Text>¦"),
        // The span ends inside a `>>` or `>>>`.
        ("`Near` has 2 type parameters", "Plain<Plain<¦Near<Text>¦>>"),
        (
            "`Near` has 2 type parameters",
            "Plain<Plain<Plain<¦Near<Text>¦>>>",
        ),
    ] {
        refuse(&library, SemanticError, message, &[ty]);
    }
}

#[test]
fn an_inner_class_of_a_generic_class_takes_no_type_arguments_yet() {
    let (_root, library) = library();
    accept(&library, &["Outer.St<Text>", "Ext.St<Text>", "Outer.St"]);
    refuse(
        &library,
        UnsupportedSemantic,
        "an inner class of a generic class",
        &[
            "¦Ext.In<Text>¦",
            "¦Outer.In<Text>¦",
            "¦Outer.St.Deep<Text>¦",
        ],
    );
}

#[test]
fn a_type_is_a_subtype_of_each_bound() {
    let (_root, library) = library();
    accept(
        &library,
        &[
            "One<Mid>",
            "One<Local>",
            "Both<Leaf>",
            "Near<Runs, Leaf>",
            "Self<Text>",
            "OfEnm<Color>",
            // The superclass of a class without type parameters has type arguments.
            "List1<Text, OfTexts>",
            "List1<Base[], Seq<Base[]>>",
            // `Object` is above the type variable of `?`.
            "Above<?, Comp<Object>>",
            // `Text` is below the type variable of `? super Text`, and so below its bound.
            "Near<? super Text, Text>",
            "Near<? super Mid, Mid>",
            "Same<? super Text, Text>",
        ],
    );
    refuse(
        &library,
        SemanticError,
        OUTSIDE,
        &[
            "One<¦Text¦>",
            "One<¦Object¦>",
            "One<¦Base[]¦>",
            "One<¦X¦>",
            "Two<Mid, ¦Text¦>",
            "Near<Mid, ¦Base¦>",
            "Both<¦Mid¦>",
            "Self<¦Base¦>",
            // No unchecked conversion counts.
            "List1<Text, ¦Rows¦>",
            "List1<Base, ¦OfTexts¦>",
            // The type variable of a wildcard is no type that the source can name.
            "List1<?, ¦Seq<Text>¦>",
            "List1<?, ¦Seq<?>¦>",
            "Two<? super Mid, ¦Text¦>",
            "Near<?, ¦Object¦>",
        ],
    );
}

#[test]
fn a_type_inside_another_one_is_checked() {
    let (_root, library) = library();
    accept(&library, &["Plain<Plain<One<Mid>>>", "Plain<One<Mid>[]>"]);
    refuse(
        &library,
        SemanticError,
        OUTSIDE,
        &[
            "Plain<One<¦Text¦>>",
            "Plain<? extends One<¦Text¦>>",
            "Plain<? super One<¦Text¦>>",
            "Plain<One<¦Text¦>[]>",
            "One<One<¦Text¦>>",
        ],
    );
}

#[test]
fn a_lower_bound_is_not_compared() {
    let (_root, library) = library();
    accept(
        &library,
        &[
            "One<? super Leaf>",
            "One<? super Text>",
            "One<? super Runs>",
        ],
    );
}

#[test]
fn two_classes_need_a_common_subclass() {
    let (_root, library) = library();
    accept(
        &library,
        &[
            "One<?>",
            "One<? extends Object>",
            "One<? extends Mid>",
            "One<? extends Runs>",
            "RawSeq<? extends Last>",
            "RawSeq<? extends int[]>",
            "Near<Base[], ? extends Mid[]>",
            "Near<?, ? extends Base>",
        ],
    );
    for (bounds, ty) in [
        ("`Text` and `Base`", "One<¦? extends Text¦>"),
        ("`Mid[]` and `Base`", "One<¦? extends Mid[]¦>"),
        ("`int[]` and `Base[]`", "Near<Base[], ¦? extends int[]¦>"),
        ("`Text` and `Base`", "NearBase<?, ¦? extends Text¦>"),
        ("`Text` and `Base`", "Two<? super Text, ¦? extends Text¦>"),
    ] {
        refuse(&library, SemanticError, bounds, &[ty]);
    }
}

#[test]
fn two_bounds_can_give_one_type_different_type_arguments() {
    let (_root, library) = library();
    accept(
        &library,
        &[
            // The bound is itself a permitted type argument.
            "OfEnm<? extends Color>",
            "Self<? extends Text>",
            "Above<?, ? extends Comp<Object>>",
            // The declared bound says more than that of the wildcard.
            "HeldSeq<? extends Coll<? extends Text>>",
            // One of them is raw.
            "RawSeq<? extends Coll<Text>>",
            "Held<? extends RawBox>",
            "Near<Seq<Text>[], ? extends Rows[]>",
            // They share only types without type arguments.
            "Self<? extends Text[]>",
        ],
    );
    refuse(
        &library,
        UnsupportedSemantic,
        TWO,
        &[
            "Held<¦? extends Box<Base>¦>",
            "HeldWild<¦? extends Coll<? extends Runs>¦>",
            // The second bound counts, too.
            "OfBase<¦? extends Comp<Text>¦>",
            "Near<Box<Text>[], ¦? extends Box<Base>[]¦>",
            // The bounds of another type variable stand in its place.
            "Pair<?, ¦? extends Supply<Text>¦>",
            // The bound takes only its own place, and not that of the other type variable.
            "Cm<?, ¦? extends Text¦>",
        ],
    );
}

#[test]
fn an_answer_that_is_not_known_is_refused() {
    let (_root, library) = library();
    refuse(
        &library,
        UnsupportedSemantic,
        "it is not known whether",
        &[
            // `Text` can be a subtype of `Base` through the lower bound.
            "NearBase<? super Text, ¦? extends Text¦>",
            // `Mid[]` can be a subtype of `Base` through the lower bound.
            "Beside<? super Text, ¦? extends Mid[]¦>",
            "OfOrphan<¦? extends Base¦>",
            "One<¦Orphan¦>",
            // The first answer that is no "yes" counts.
            "Two<¦Orphan¦, Text>",
        ],
    );
    let message = "of which a class file is missing";
    refuse(&library, UnsupportedSemantic, message, &["¦OfGone<Text>¦"]);
}

#[test]
fn types_are_checked_before_wildcards() {
    let (_root, library) = library();
    refuse(
        &library,
        SemanticError,
        OUTSIDE,
        &["Two<? extends Text, ¦Text¦>"],
    );
}
