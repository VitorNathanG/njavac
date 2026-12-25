//! How reference types convert to types with type arguments (JLS 25 §4.5.1, §4.10.2, §5.1.9).

use super::SourceType;
use super::library_member::{can_be_in_class_file, declared_type};
use super::subtyping::{class_of, is_reference_subtype, parts};
use crate::ast::{ClassTable, ClassType, ClassUse, TypeArguments};
use crate::library::{
    GenericElement, GenericType, LevelArguments, LibraryError, Substitution, TypeArgument, View,
    all_hold, any_holds, arguments_in_scope, arguments_of_supertype, bounds_of_parameter,
};

/// How many types one question can compare and produce. The supertypes of a class can have ever
/// larger type arguments, so that a comparison need not end.
const MAX_WORK: usize = 4096;

/// How many questions about supertypes can be open inside each other.
const MAX_DEPTH: usize = 50;

/// How a reference type converts to another one without a cast (JLS 25 §5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relation {
    /// It is a subtype.
    Subtype,
    /// It is no subtype, and an unchecked conversion of a raw type is needed.
    Unchecked,
    /// It is a subtype or needs an unchecked conversion.
    Either,
    No,
    /// The known parts of the types do not tell, or the comparison is too large.
    Undecided,
}

impl Relation {
    /// Whether the type is a subtype, if this is known.
    pub(super) fn is_subtype(self) -> Option<bool> {
        match self {
            Relation::Subtype => Some(true),
            Relation::Unchecked | Relation::No => Some(false),
            Relation::Either | Relation::Undecided => None,
        }
    }

    /// Whether the type converts, if this is known.
    pub(super) fn converts(self) -> Option<bool> {
        match self {
            Relation::Subtype | Relation::Unchecked | Relation::Either => Some(true),
            Relation::No => Some(false),
            Relation::Undecided => None,
        }
    }

    /// That of an intersection type of which two parts convert like this. One part is enough.
    fn or(self, other: Self) -> Self {
        use Relation::{Either, No, Subtype, Unchecked, Undecided};
        match (self, other) {
            (Subtype, _) | (_, Subtype) => Subtype,
            (Either, _) | (_, Either) | (Unchecked, Undecided) | (Undecided, Unchecked) => Either,
            (Unchecked, _) | (_, Unchecked) => Unchecked,
            (Undecided, _) | (_, Undecided) => Undecided,
            (No, No) => No,
        }
    }
}

/// How the reference or `null` type `from` converts to the reference type `to`.
pub(super) fn relation(
    classes: &ClassTable<'_>,
    from: SourceType,
    to: SourceType,
) -> Result<Relation, LibraryError> {
    if !is_reference_subtype(classes, from, to)? {
        return Ok(Relation::No);
    }
    // The type is raw or not generic. The parts of an intersection are not compared.
    if to.arguments() == TypeArguments::None || from == SourceType::Null {
        return Ok(Relation::Subtype);
    }
    relation_to_arguments(classes, from, to)
}

/// `relation` to a type with type arguments, or that can have some, of whose erasure `from` is a
/// subtype.
#[inline(never)]
fn relation_to_arguments(
    classes: &ClassTable<'_>,
    from: SourceType,
    to: SourceType,
) -> Result<Relation, LibraryError> {
    let known = |arguments| match arguments {
        TypeArguments::Known(id) => Some(classes.arguments(id)),
        TypeArguments::None | TypeArguments::Given | TypeArguments::Perhaps => None,
    };
    let to_list = known(to.arguments());
    let to_use = Use::of(to, to_list.as_ref().map(|it| it.as_slice()));
    let of_part = |part: SourceType| {
        let list = known(part.arguments());
        let mut question = Question {
            classes,
            work: MAX_WORK,
            depth: 0,
        };
        question.of_classes(Use::of(part, list.as_ref().map(|it| it.as_slice())), to_use)
    };
    let Some(parts) = parts(classes, from) else {
        return of_part(from);
    };
    let mut found = Relation::No;
    for part in parts {
        if is_reference_subtype(classes, part, to)? {
            found = found.or(of_part(part)?);
        }
    }
    Ok(found)
}

/// A class with the type arguments of a type that names it.
#[derive(Clone, Copy)]
struct Use<'a> {
    class: ClassType,
    arguments: TypeArguments,
    /// The type arguments, if they are known.
    list: Option<&'a [LevelArguments]>,
}

impl<'a> Use<'a> {
    fn of(ty: SourceType, list: Option<&'a [LevelArguments]>) -> Self {
        Self {
            class: class_of(ty).expect("a class or an array of one can have type arguments"),
            arguments: ty.arguments(),
            list,
        }
    }

    fn of_generic(class: ClassType, ty: &'a GenericType) -> Self {
        let list = ty.arguments();
        Self {
            class,
            arguments: if list.is_some_and(<[_]>::is_empty) {
                TypeArguments::None
            } else {
                TypeArguments::Given
            },
            list,
        }
    }

    fn with_arguments(self, arguments: TypeArguments) -> ClassUse {
        ClassUse {
            class: self.class,
            arguments,
        }
    }
}

/// The comparison of two types, with the work that is left for it. An answer is missing if the
/// types do not tell it or the work is too much.
struct Question<'c, 'l> {
    classes: &'c ClassTable<'l>,
    work: usize,
    depth: usize,
}

impl Question<'_, '_> {
    /// How a type of the class `from` converts to one of `to`, which is the same class or a
    /// supertype of it and can have type arguments. Arrays of them with as many dimensions
    /// convert in the same way.
    fn of_classes(&mut self, from: Use<'_>, to: Use<'_>) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let position = if from.class == to.class {
            None
        } else {
            let name = to.class.internal_name(classes);
            let mut types = classes.supertypes(from.class)?.iter();
            let position = types.position(|it| it.record.name == name);
            Some(position.expect("the class is a supertype"))
        };
        let seen = from.with_arguments(from.arguments);
        let view = match position {
            None => classes.own_view(seen)?,
            Some(position) => classes.seen(seen, position)?.0,
        };
        Ok(match view {
            View::Raw if to.arguments == TypeArguments::Perhaps => Relation::Either,
            View::Raw => Relation::Unchecked,
            View::NotRaw => match self.has_contained_arguments(from, position, to)? {
                Some(true) => Relation::Subtype,
                Some(false) => Relation::No,
                None => Relation::Undecided,
            },
            View::Undecided => match self.has_contained_arguments(from, position, to)? {
                Some(true) => Relation::Either,
                Some(false) | None => Relation::Undecided,
            },
        })
    }

    /// Whether the type `from`, if it is not raw, has type arguments for the class `to` that those
    /// of `to` contain. The class is at `position` of the supertypes, or is that of `from`.
    fn has_contained_arguments(
        &mut self,
        from: Use<'_>,
        position: Option<usize>,
        to: Use<'_>,
    ) -> Result<Option<bool>, LibraryError> {
        // The type is raw or has `?` for all type arguments.
        if to.arguments == TypeArguments::Perhaps {
            return Ok(Some(true));
        }
        let Some(to_levels) = to.list else {
            return Ok(None);
        };
        let mut all = to_levels.iter().flat_map(|it| &it.arguments);
        if all.all(|it| *it == TypeArgument::Unbounded) {
            return Ok(Some(true));
        }
        let Some(position) = position else {
            let Some(from_levels) = from.list else {
                return Ok(None);
            };
            let Some(pairs) = paired(from_levels, to_levels) else {
                return Ok(None);
            };
            let classes = self.classes;
            let answers = pairs.enumerate().map(|(nth, (own, other))| {
                let bounds = || {
                    let types = classes.supertypes(from.class).ok()?;
                    bounds_of_parameter(&types[0], from_levels, nth)
                };
                self.contains(other, own, &bounds)
            });
            return Ok(all_hold(answers));
        };
        let types = self.classes.supertypes(from.class)?;
        let given = from.with_arguments(TypeArguments::Given);
        let (_, seen) = self.classes.seen(given, position)?;
        let own = arguments_of_supertype(&types[0], from.list, seen, &mut self.work);
        let others = arguments_in_scope(&types[position], to_levels);
        let (Some(own), Some(others)) = (own, others) else {
            return Ok(None);
        };
        let pairs = own.iter().zip(others);
        Ok(all_hold(pairs.map(|((own, bounds), other)| {
            self.contains(other, own, &|| Some(*bounds))
        })))
    }

    /// Whether the type argument `argument` contains `other` (JLS 25 §4.5.1). A wildcard as
    /// `other` stands for the type variable of its capture (§5.1.10). `bounds` gives those of the
    /// type parameter for which it was written. This can read class files, and gives nothing if
    /// one is missing or damaged.
    fn contains<'b>(
        &mut self,
        argument: &TypeArgument,
        other: &TypeArgument,
        bounds: &dyn Fn() -> Option<&'b [GenericType]>,
    ) -> Option<bool> {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (argument, other) {
            (Unbounded, _) => Some(true),
            (Exact(ty), Exact(other)) => self.are_equal(other, ty),
            (Exact(_), Extends(_) | Unbounded) | (Super(_), Extends(_) | Unbounded) => Some(false),
            (Exact(ty), Super(bound)) => self.is_only_type_above(bound, ty),
            (Extends(bound), Exact(other)) => self.is_subtype(other, bound),
            (Extends(bound), Extends(other)) => match self.is_subtype(other, bound) {
                Some(true) => Some(true),
                found => any_holds([found, self.has_subtype(bounds(), bound)]),
            },
            (Extends(bound), Unbounded | Super(_)) => self.has_subtype(bounds(), bound),
            (Super(bound), Exact(other) | Super(other)) => self.is_subtype(bound, other),
        }
    }

    /// Whether one of the bounds of a type parameter is a subtype of `ty`, so that a type variable
    /// with these bounds is one (JLS 25 §4.10.2). The type parameters in them are not known.
    fn has_subtype(&mut self, bounds: Option<&[GenericType]>, ty: &GenericType) -> Option<bool> {
        any_holds(bounds?.iter().map(|bound| {
            let bound = bound.produce(&Substitution::new(), &mut self.work)?;
            self.is_subtype(&bound, ty)
        }))
    }

    /// Whether `? super` with this bound is `ty`. The reference compiler takes both as one type if
    /// the type parameter has no other type above the bound, which JLS 25 §4.5.1 does not permit.
    fn is_only_type_above(&mut self, bound: &GenericType, ty: &GenericType) -> Option<bool> {
        self.are_equal(bound, ty).filter(|it| !*it)
    }

    /// Whether `ty` is a subtype of `other`. It is not known if a class file is missing or damaged.
    fn is_subtype(&mut self, ty: &GenericType, other: &GenericType) -> Option<bool> {
        // This needs no class file.
        if self.are_equal(ty, other) == Some(true) {
            return Some(true);
        }
        if self.depth == MAX_DEPTH {
            self.work = 0;
        }
        self.work = self.work.checked_sub(1)?;
        self.depth += 1;
        let found = self.of_types(ty, other);
        self.depth -= 1;
        found.map_or(None, Relation::is_subtype)
    }

    fn of_types(&mut self, from: &GenericType, to: &GenericType) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let Some(to_erased) = erased(classes, to)? else {
            return Ok(Relation::Undecided);
        };
        let Some(from_erased) = erased(classes, from)? else {
            // An unknown reference type is certainly a subtype only of what `Object` is one of, and
            // an array of it only of what an array of `Object` is one of.
            let objects = SourceType::with_dims(ClassType::Object.into(), from.dims);
            return Ok(if is_reference_subtype(classes, objects, to_erased)? {
                Relation::Subtype
            } else {
                Relation::Undecided
            });
        };
        if !is_reference_subtype(classes, from_erased, to_erased)? {
            return Ok(Relation::No);
        }
        if !to.has_arguments() {
            return Ok(Relation::Subtype);
        }
        // A class file can give a class type arguments that has no type parameters.
        let (Some(from_class), Some(to_class)) = (class_of(from_erased), class_of(to_erased))
        else {
            return Ok(Relation::Undecided);
        };
        if !classes.has_raw_type(to_class)? {
            return Ok(Relation::Undecided);
        }
        let from = Use::of_generic(from_class, from);
        self.of_classes(from, Use::of_generic(to_class, to))
    }

    /// Whether both are one type. The answer is missing also for some different types with
    /// wildcards that the reference compiler takes as one, against JLS 25 §4.5.1.
    fn are_equal(&mut self, a: &GenericType, b: &GenericType) -> Option<bool> {
        self.work = self.work.checked_sub(1)?;
        let (
            GenericElement::Class { name, arguments },
            GenericElement::Class {
                name: other_name,
                arguments: other_arguments,
            },
        ) = (&a.element, &b.element)
        else {
            return a.equals(b);
        };
        if a.dims != b.dims || name != other_name {
            return Some(false);
        }
        let (levels, others) = (arguments.as_ref()?, other_arguments.as_ref()?);
        if levels.is_empty() != others.is_empty() {
            return Some(false);
        }
        all_hold(paired(levels, others)?.map(|(a, b)| self.are_equal_arguments(a, b)))
    }

    fn are_equal_arguments(&mut self, a: &TypeArgument, b: &TypeArgument) -> Option<bool> {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (a, b) {
            (Exact(a), Exact(b)) | (Super(a), Super(b)) => self.are_equal(a, b),
            (Unbounded, Unbounded) => Some(true),
            // The type parameter can have the bound.
            (Extends(a), Extends(b)) => self.are_equal(a, b).filter(|it| *it),
            (Unbounded, Extends(_)) | (Extends(_), Unbounded) => None,
            (Super(bound), Exact(ty)) | (Exact(ty), Super(bound)) => {
                self.is_only_type_above(bound, ty)
            }
            (Exact(_) | Super(_), Unbounded | Extends(_))
            | (Unbounded | Extends(_), Exact(_) | Super(_)) => Some(false),
        }
    }
}

/// The type arguments of two types of one class in pairs. Nothing if they do not belong to the same
/// type parameters, as for class files of different versions.
fn paired<'a>(
    own: &'a [LevelArguments],
    others: &'a [LevelArguments],
) -> Option<impl Iterator<Item = (&'a TypeArgument, &'a TypeArgument)>> {
    let has_same_parameters = own.len() == others.len()
        && own
            .iter()
            .zip(others)
            .all(|(a, b)| a.name_length == b.name_length && a.arguments.len() == b.arguments.len());
    let own = own.iter().flat_map(|it| &it.arguments);
    let others = others.iter().flat_map(|it| &it.arguments);
    has_same_parameters.then(|| own.zip(others))
}

/// The type without its type arguments. Nothing if its class is not known.
fn erased(classes: &ClassTable<'_>, ty: &GenericType) -> Result<Option<SourceType>, LibraryError> {
    let Some(erasure) = ty.erasure(&[]) else {
        return Ok(None);
    };
    let found = declared_type(classes, &erasure)?;
    Ok(match class_of(found) {
        Some(ClassType::Source(class)) if !can_be_in_class_file(classes, class)? => None,
        _ => Some(found),
    })
}

#[cfg(test)]
mod tests {
    use super::Relation::{self, Either, No, Subtype, Unchecked, Undecided};
    use super::relation;
    use crate::ast::{ClassTable, ClassUse, Intersection, TypeArguments};
    use crate::library::Library;
    use crate::sema::SourceType;
    use crate::sema::library_member::{MemberView, parameter_types};
    use crate::test_library::class_files::class_path;

    const CLASSES: &str = "
        interface Coll = <E:{O}>{O}
        interface List : - Coll = <E:{O}>{O}LColl<TE;>;
        class Names : - List = {O}LList<{S}>;
        class RawNames : - List
        class Mid : - List = <T:{O}>{O}LList;
        class Fixed : - Coll = <T:{O}>{O}LColl<{S}>;
        class Rows : - Coll = <E:{O}>{O}LColl<LList<TE;>;>;
        class Grid : - Coll = <E:{O}>{O}LColl<[TE;>;
        class Outer = <T:{O}>{O}
        class Outer$In
        class OfIn : Outer$In = LOuter<{S}>.In;
        class RawIn : Outer$In
        class Outer$Gen = <U:{O}>{O}
        class OfGen : Outer$Gen = LOuter<{S}>.Gen<{I}>;
        class Lost : gone/Base
        interface N = <A:{O}B:{O}>{O}
        class Swap : - N = <A:{O}B:{O}>{O}LN<TB;TA;>;
        class TwoWays : - Coll List = {O}LColl<{I}>;LList<{S}>;
        class Deep : - N = <X:{O}>{O}LN<LN<-LDeep<LDeep<TX;>;>;-LDeep<LDeep<TX;>;>;>;LN<-LDeep<LDeep<TX;>;>;-LDeep<LDeep<TX;>;>;>;>;
        class Num = <T:Ljava/lang/Number;>{O}
        class Two = <T:Ljava/lang/Number;:{C}>{O}
        class Recs : - Coll = <T::Ljava/lang/Comparable<TT;>;>{O}LColl<TT;>;
        class Par = <A:Ljava/lang/Number;B:TA;>{O}
        class Lists = <T::LList<{S}>;>{O}
        class Flip : - N = <A:Ljava/lang/Number;B::{C}>{O}LN<TB;TA;>;
        class Wide : Num = <T:{O}>LNum<TT;>;
        class Out = <A:Ljava/lang/Number;B::{C}>{O}
        class Out$In = <U::LList<*>;>{O}
        class Broken : gone/Base = <T:{O}>Lgone/Base;
        class Far = <T:LGone;>{O}
        class Sink = <T:{O}U::LList<-LColl<+TT;>;>;>{O}
        class Loop = <T::Ljava/lang/Comparable<-LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;>;>{O}
        class Use";

    /// The library with a class `Use` that has one method for each of `pairs` of signatures, and
    /// the types of the parameters of each.
    fn with_types(
        pairs: &[(&str, &str)],
        check: impl Fn(&ClassTable<'_>, &[(SourceType, SourceType)]),
    ) {
        let mut text = CLASSES.to_owned();
        for (position, (from, to)) in pairs.iter().enumerate() {
            let erased = format!("{}{}", erased(from), erased(to));
            text += &format!("\n m{position}({erased})V = ({from}{to})V");
        }
        let (_root, library): (_, Library) = class_path(&text);
        let classes = ClassTable::new(&library);
        let class = classes.class_type("Use").unwrap();
        let methods = &classes.record(class).unwrap().methods;
        let methods = methods.iter().filter(|it| it.name != "<init>");
        let types = methods.map(|method| {
            let types = parameter_types(&classes, method, MemberView::DECLARED).unwrap();
            let [from, to] = types.expect("the types are known")[..] else {
                panic!("{}: two parameters", method.name);
            };
            (from, to)
        });
        check(&classes, &types.collect::<Vec<_>>());
    }

    /// The descriptor for a signature of a class type or an array of one.
    fn erased(signature: &str) -> String {
        let mut depth = 0;
        let mut erased = String::new();
        for it in signature.replace(">.", ">$").chars() {
            match it {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ if depth == 0 => erased.push(it),
                _ => {}
            }
        }
        erased
    }

    #[test]
    fn type_arguments_decide_how_a_type_converts() {
        let rows = [
            // Each cell of containment.
            ("LList<{S}>;", "LList<*>;", Subtype),
            ("LList<+{S}>;", "LList<*>;", Subtype),
            ("LList<-{S}>;", "LList<*>;", Subtype),
            ("LList<{S}>;", "LList<{S}>;", Subtype),
            ("LList<{S}>;", "LList<{I}>;", No),
            ("LList<{S}>;", "LList<{C}>;", No),
            ("LList<+{S}>;", "LList<{S}>;", No),
            ("LList<*>;", "LList<{S}>;", No),
            ("LList<-{S}>;", "LList<{S}>;", Undecided),
            ("LList<-{S}>;", "LList<{C}>;", No),
            ("LList<{S}>;", "LList<+{C}>;", Subtype),
            ("LList<{I}>;", "LList<+{C}>;", No),
            ("LList<+{S}>;", "LList<+{C}>;", Subtype),
            ("LList<+{I}>;", "LList<+{C}>;", No),
            ("LList<*>;", "LList<+{C}>;", No),
            ("LList<-{S}>;", "LList<+{C}>;", No),
            ("LList<{C}>;", "LList<-{S}>;", Subtype),
            ("LList<{I}>;", "LList<-{S}>;", No),
            ("LList<+{C}>;", "LList<-{S}>;", No),
            ("LList<*>;", "LList<-{S}>;", No),
            ("LList<-{S}>;", "LList<-{S}>;", Subtype),
            ("LList<-{C}>;", "LList<-{S}>;", Subtype),
            ("LList<-{S}>;", "LList<-{C}>;", No),
            // A wildcard also has the bounds of the type parameter.
            ("LNum<*>;", "LNum<+Ljava/lang/Number;>;", Subtype),
            ("LNum<-{I}>;", "LNum<+Ljava/lang/Number;>;", Subtype),
            ("LNum<+{C}>;", "LNum<+Ljava/lang/Number;>;", Subtype),
            ("LNum<*>;", "LNum<+Ljava/io/Serializable;>;", Subtype),
            ("LNum<*>;", "LNum<+{I}>;", No),
            ("LTwo<*>;", "LTwo<+Ljava/lang/Number;>;", Subtype),
            ("LTwo<*>;", "LTwo<+{C}>;", Subtype),
            ("LTwo<*>;", "LTwo<+{S}>;", No),
            ("LLists<*>;", "LLists<+LColl<+{C}>;>;", Subtype),
            ("LLists<+LList<*>;>;", "LLists<+LList<{S}>;>;", Subtype),
            ("LLists<*>;", "LLists<+LList<{I}>;>;", No),
            // Type parameters in a bound are not known.
            ("LRecs<*>;", "LRecs<+Ljava/lang/Comparable<*>;>;", Subtype),
            (
                "LRecs<*>;",
                "LRecs<+Ljava/lang/Comparable<{I}>;>;",
                Undecided,
            ),
            ("LRecs<*>;", "LRecs<+{I}>;", No),
            ("LPar<**>;", "LPar<*+{I}>;", Undecided),
            ("LSink<{O}*>;", "LSink<{O}+LList<-LColl<*>;>;>;", Undecided),
            // The bounds are those of the class that names the wildcard.
            ("LFlip<**>;", "LN<+{C}+Ljava/lang/Number;>;", Subtype),
            ("LFlip<**>;", "LN<+Ljava/lang/Number;*>;", No),
            ("LWide<*>;", "LNum<+Ljava/lang/Number;>;", No),
            (
                "LOut<**>.In<*>;",
                "LOut<+Ljava/lang/Number;+{C}>.In<+LList<*>;>;",
                Subtype,
            ),
            ("LOut<**>.In<*>;", "LOut<+{C}*>.In<*>;", No),
            // Each nested type and each element of an array is captured.
            (
                "LList<LNum<*>;>;",
                "LList<+LNum<+Ljava/lang/Number;>;>;",
                Subtype,
            ),
            (
                "LList<LNum<+Ljava/lang/Number;>;>;",
                "LList<-LNum<*>;>;",
                Subtype,
            ),
            ("[LNum<*>;", "[LNum<+Ljava/lang/Number;>;", Subtype),
            // The bound repeats the question.
            (
                "LLoop<*>;",
                "LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;",
                Undecided,
            ),
            // Equal types inside an argument.
            ("LList<LList<{S}>;>;", "LList<LList<{S}>;>;", Subtype),
            ("LList<LList<{S}>;>;", "LList<LList<*>;>;", No),
            ("LList<LList<*>;>;", "LList<LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<LColl<{S}>;>;", No),
            ("LList<LList<+{S}>;>;", "LList<LList<+{S}>;>;", Subtype),
            ("LList<LList<+{S}>;>;", "LList<LList<+{C}>;>;", Undecided),
            ("LList<LList<*>;>;", "LList<LList<+{C}>;>;", Undecided),
            ("LList<LList<+{C}>;>;", "LList<LList<*>;>;", Undecided),
            ("LList<LList<*>;>;", "LList<LList<-{S}>;>;", No),
            ("LList<LList<-{S}>;>;", "LList<LList<-{C}>;>;", No),
            ("LList<LList<-{S}>;>;", "LList<LList<{S}>;>;", Undecided),
            ("LList<LList<{S}>;>;", "LList<LList<-{S}>;>;", Undecided),
            ("LList<LList<{I}>;>;", "LList<LList<-{S}>;>;", No),
            ("LList<LList;>;", "LList<LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<LList;>;", No),
            // Subtypes inside an argument. An unchecked conversion does not count.
            ("LList<LNames;>;", "LList<+LColl<{S}>;>;", Subtype),
            ("LList<LNames;>;", "LList<+LColl<{I}>;>;", No),
            ("LList<LList;>;", "LList<+LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<+LList;>;", Subtype),
            ("LList<LColl<{S}>;>;", "LList<-LNames;>;", Subtype),
            ("LList<[I>;", "LList<+[I>;", Subtype),
            ("LList<[{S}>;", "LList<+[{C}>;", Subtype),
            ("LList<[{S}>;", "LList<+[I>;", No),
            // Supertypes name, pass on, and wrap type arguments.
            ("LNames;", "LColl<{S}>;", Subtype),
            ("LNames;", "LColl<{I}>;", No),
            ("LList<{S}>;", "LColl<{S}>;", Subtype),
            ("LList<+{S}>;", "LColl<+{C}>;", Subtype),
            ("LList<-{C}>;", "LColl<-{S}>;", Subtype),
            ("LList<*>;", "LColl<{S}>;", No),
            ("LFixed<{I}>;", "LColl<{S}>;", Subtype),
            ("LRows<{S}>;", "LColl<LList<{S}>;>;", Subtype),
            ("LRows<{S}>;", "LColl<LList<{I}>;>;", No),
            ("LRows<+{S}>;", "LColl<LList<{S}>;>;", Undecided),
            ("LRows<+{S}>;", "LColl<LColl<{S}>;>;", No),
            ("LRows<+{S}>;", "LColl<+LColl<*>;>;", Subtype),
            ("LGrid<{S}>;", "LColl<[{S}>;", Subtype),
            ("LGrid<+{S}>;", "LColl<+[{C}>;", Undecided),
            ("LGrid<+{S}>;", "LColl<+[{O}>;", Subtype),
            ("LGrid<+{S}>;", "LColl<+Ljava/io/Serializable;>;", Subtype),
            ("LSwap<{S}{I}>;", "LN<{I}{S}>;", Subtype),
            ("LSwap<{S}{I}>;", "LN<{S}{I}>;", No),
            // Every type argument counts.
            ("LN<{I}{S}>;", "LN<*{S}>;", Subtype),
            ("LN<{S}{S}>;", "LN<{S}{I}>;", No),
            ("LN<+{I}{S}>;", "LN<+{C}{I}>;", No),
            // Two ways give one supertype different type arguments.
            ("LTwoWays;", "LColl<{S}>;", Undecided),
            ("LTwoWays;", "LColl<*>;", Subtype),
            // Raw types.
            ("LList;", "LList<{S}>;", Unchecked),
            ("LList;", "LList<*>;", Unchecked),
            ("LList;", "LColl<{S}>;", Unchecked),
            ("LRawNames;", "LColl<{S}>;", Unchecked),
            ("LMid<{I}>;", "LColl<{S}>;", Unchecked),
            ("LFixed;", "LColl<{S}>;", Unchecked),
            ("LList<{S}>;", "LList;", Subtype),
            ("LColl;", "LList<{S}>;", No),
            // Arrays.
            ("[LNames;", "[LColl<{S}>;", Subtype),
            ("[LList<{I}>;", "[LList<{S}>;", No),
            ("[LList;", "[LList<{S}>;", Unchecked),
            ("[[LList<{S}>;", "[LList<{S}>;", No),
            // Inner classes.
            ("LOuter<{S}>.In;", "LOuter<{S}>.In;", Subtype),
            ("LOuter<{I}>.In;", "LOuter<{S}>.In;", No),
            ("LOuter$In;", "LOuter<{S}>.In;", Unchecked),
            ("LOfIn;", "LOuter<{S}>.In;", Subtype),
            ("LOfIn;", "LOuter<{I}>.In;", No),
            ("LRawIn;", "LOuter<{S}>.In;", Unchecked),
            ("LOuter<{S}>.Gen<{I}>;", "LOuter<{S}>.Gen<{I}>;", Subtype),
            ("LOuter<{S}>.Gen<{I}>;", "LOuter<{S}>.Gen<{S}>;", No),
            ("LOfGen;", "LOuter<{S}>.Gen<{I}>;", Subtype),
            ("LOfGen;", "LOuter<{I}>.Gen<{S}>;", No),
            // A class file is needed only if the types are not equal.
            ("LList<LGone;>;", "LList<LGone;>;", Subtype),
            ("LList<LGone;>;", "LList<+LGone;>;", Subtype),
            ("LList<LGone;>;", "LList<{S}>;", No),
            ("LList<LGone;>;", "LList<+{C}>;", Undecided),
            ("LList<LLost;>;", "LList<+{C}>;", Undecided),
            // The bounds are needed only if that of the wildcard is no subtype.
            ("LBroken<{S}>;", "LBroken<{S}>;", Subtype),
            ("LBroken<+{S}>;", "LBroken<+{C}>;", Subtype),
            ("LBroken<*>;", "LBroken<+{C}>;", Undecided),
            ("LFar<+{S}>;", "LFar<+{C}>;", Subtype),
            ("LFar<*>;", "LFar<+{C}>;", Undecided),
            ("LNum<**>;", "LNum<+Ljava/lang/Number;*>;", Undecided),
            // The class has two larger types as supertypes in each step.
            (
                "LDeep<{S}>;",
                "LN<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;",
                Undecided,
            ),
        ];
        let pairs = rows.map(|(from, to, _)| (from, to));
        with_types(&pairs, |classes, types| {
            let mut wrong = Vec::new();
            for (row, &(from, to)) in rows.iter().zip(types) {
                let found = relation(classes, from, to).unwrap();
                if found != row.2 {
                    wrong.push((row, found));
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        });
    }

    #[test]
    fn types_without_known_arguments_convert_as_far_as_it_is_certain() {
        use TypeArguments::{Given, None as Raw, Perhaps};
        let pairs = [
            ("LList<{S}>;", "LList<{S}>;"),
            ("LList<{S}>;", "LList<*>;"),
            ("LFixed<{S}>;", "LColl<{S}>;"),
            ("LFixed<{S}>;", "LColl<{I}>;"),
        ];
        with_types(&pairs, |classes, types| {
            for (at, own, other, expected) in [
                (0, Given, None, Undecided),
                (0, Given, Some(Perhaps), Subtype),
                (0, Given, Some(Raw), Subtype),
                (0, Raw, Some(Perhaps), Either),
                (0, Raw, Some(Given), Unchecked),
                (0, Perhaps, None, Undecided),
                (0, Perhaps, Some(Given), Undecided),
                (0, Perhaps, Some(Perhaps), Either),
                (0, Perhaps, Some(Raw), Subtype),
                (1, Given, None, Subtype),
                (1, Perhaps, None, Either),
                // The raw type sees a raw supertype, and each other one `Coll<String>`.
                (2, Given, None, Subtype),
                (2, Perhaps, None, Either),
                (3, Given, None, No),
                (3, Perhaps, None, Undecided),
            ] {
                let (from, to) = types[at];
                let to = other.map_or(to, |it| to.with_arguments(it));
                let found = relation(classes, from.with_arguments(own), to).unwrap();
                assert_eq!(found, expected, "{at}: {own:?} {other:?}");
            }
            assert_eq!(
                relation(classes, SourceType::Null, types[0].1).unwrap(),
                Subtype
            );
        });
    }

    #[test]
    fn one_part_of_an_intersection_is_enough() {
        let raw = "LRawNames;";
        let integers = "LColl<+Ljava/lang/Comparable<{I}>;>;";
        let rows: &[(&str, &str, &str, Relation)] = &[
            (raw, "LNames;", "LColl<{S}>;", Subtype),
            (raw, "LNames;", "LColl<{I}>;", Unchecked),
            (raw, "LRecs<*>;", integers, Either),
            ("LNames;", "LRecs<*>;", integers, Undecided),
            ("LNames;", "LList<{I}>;", "LColl<{C}>;", No),
        ];
        let pairs: Vec<_> = rows
            .iter()
            .flat_map(|(a, b, to, _)| [(*a, *to), (*b, *to)])
            .collect();
        with_types(&pairs, |classes, types| {
            for (row, types) in rows.iter().zip(types.chunks(2)) {
                let part = |ty: SourceType| -> ClassUse { ty.as_class().unwrap() };
                for (a, b) in [(0, 1), (1, 0)] {
                    let intersection = Intersection {
                        class: part(types[a].0),
                        interfaces: vec![part(types[b].0)],
                    };
                    let id = classes.add_intersection(intersection).unwrap();
                    let from = SourceType::Intersection(id);
                    let found = relation(classes, from, types[0].1).unwrap();
                    assert_eq!(found, row.3, "{row:?}");
                }
            }
        });
    }

    #[test]
    fn the_answers_for_two_parts_give_one() {
        for (a, b, expected) in [
            (Subtype, Unchecked, Subtype),
            (Subtype, Either, Subtype),
            (Subtype, Undecided, Subtype),
            (Subtype, No, Subtype),
            (Either, Unchecked, Either),
            (Either, Undecided, Either),
            (Either, No, Either),
            (Unchecked, Undecided, Either),
            (Unchecked, No, Unchecked),
            (Undecided, No, Undecided),
        ] {
            assert_eq!(a.or(b), expected, "{a:?} {b:?}");
            assert_eq!(b.or(a), expected, "{b:?} {a:?}");
        }
    }
}
