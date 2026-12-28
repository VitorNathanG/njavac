//! The chain of types before an unchecked conversion.
//!
//! A chain of conversions with two parameterized types of which neither is a subtype of the other
//! is not permitted (JLS 25 §5.3). Before an unchecked conversion, each type of the chain is a
//! direct supertype of the one before it (§4.10.2). None is a subtype of the type at the end, as
//! the first one would be one, too. So the type at the end has to be a subtype of each that is
//! parameterized.
//!
//! A type can have many chains to a supertype. The search tells only that one is certainly
//! permitted, or that no type on the way can be before the raw type at the end. Else the answer
//! is open.

use super::{Pair, Relation, Search, erased};
use crate::library::{LibraryError, View};
use crate::sema::relation::{Left, wildcard};
use crate::sema::subtyping::{is_reference_subtype, parts};
use crate::source_type::{
    ClassUse, SourceElement, SourceType, TypeArgument, TypeArguments, Unknown, UpperType,
    arguments_of, take_work,
};
use crate::types::ClassTable;

impl Search<'_, '_> {
    /// Whether a chain of permitted types certainly leads from `from` to its supertype `to`, which
    /// are both in it. `target` is the type at the end, after the unchecked conversion. If
    /// `is_value`, `from` is the type of a value, whose wildcards are captured (JLS 25 §5.1.10).
    pub(super) fn has_chain(
        &mut self,
        from: SourceType,
        to: SourceType,
        target: SourceType,
        is_value: bool,
    ) -> bool {
        // An array of a type with type arguments has none itself, so a chain can lead through the
        // array of the raw type. That is not followed.
        if from.is_array()
            || to.is_array()
            || take_work(&mut self.question.work).is_err()
            || self.question.step(from, to, Left::Other).is_subtype() != Ok(true)
        {
            return false;
        }
        let classes = self.classes;
        let is_captured = is_value && from.arguments() != TypeArguments::None;
        if !is_captured && self.question.are_equal(from, to) == Ok(true) {
            return self.is_permitted(from, target);
        }
        // Nothing is between a lower bound and its type variable, or between that and its bounds.
        if let Some((capture, position)) = self.question.variable(to)
            && let Ok(TypeArgument::Super(lower)) = wildcard(classes, &capture, position)
            && self.has_chain(from, lower, target, is_value)
        {
            return true;
        }
        if let Some((capture, position)) = self.question.variable(from) {
            let bounds = self.question.upper_bounds(&capture, position);
            let mut bounds = bounds.into_iter().flatten();
            return bounds.any(|it| self.has_chain(it, to, target, false));
        }
        if let Some(parts) = UpperType::of(from).and_then(|it| parts(classes, it)) {
            let mut parts = parts.iter();
            return parts.any(|it| self.has_chain(it.ty(), to, target, false));
        }
        match (from.element().0, to.element().0) {
            (SourceElement::Class(from), SourceElement::Class(to)) => {
                let found = self.has_chain_of_classes(from, to, target, is_value);
                found.unwrap_or(false)
            }
            _ => false,
        }
    }

    /// `has_chain` for a class and the class of one of its supertypes.
    fn has_chain_of_classes(
        &mut self,
        from: ClassUse,
        to: ClassUse,
        target: SourceType,
        is_value: bool,
    ) -> Result<bool, LibraryError> {
        let classes = self.classes;
        classes.read(from.class)?;
        let types = classes.supertypes(from.class)?;
        let name = to.class.internal_name(classes);
        // Whether a chain leads to each type. A subtype comes before each supertype, and `Object`
        // is the last one.
        let mut has_chain = vec![false; types.len()];
        has_chain[0] = true;
        for (position, ty) in types.iter().enumerate() {
            if !has_chain[position]
                || !self.is_supertype_permitted(from, position, target, is_value)?
            {
                continue;
            }
            if ty.record.name == name {
                return Ok(true);
            }
            // `Object` is a direct supertype of an interface without a superinterface.
            let is_top = ty.parents.is_empty() && ty.record.is_interface();
            let object = is_top.then_some(types.len() - 1);
            for parent in ty.parents.iter().copied().chain(object) {
                has_chain[parent] = true;
            }
        }
        Ok(false)
    }

    /// Whether the supertype of `from` at `position` can certainly be in the chain. The first one
    /// is `from` itself.
    fn is_supertype_permitted(
        &mut self,
        from: ClassUse,
        position: usize,
        target: SourceType,
        is_value: bool,
    ) -> Result<bool, LibraryError> {
        let classes = self.classes;
        if position == 0 && !is_value {
            return Ok(self.is_permitted(from.into(), target));
        }
        let ty = &classes.supertypes(from.class)?[position];
        let class = classes.class_type(&ty.record.name)?;
        if !classes.has_raw_type(class)? {
            return Ok(true);
        }
        let view = if position == 0 {
            classes.own_view(from)?
        } else {
            classes.seen(from, position)?.0
        };
        if view != View::NotRaw {
            return Ok(view == View::Raw);
        }
        let Ok(types) = self.question.types_for_supertype(from, position)? else {
            return Ok(false);
        };
        let Ok(arguments) = ty.arguments_with(classes.types(), &types) else {
            return Ok(false);
        };
        let own = ClassUse { class, arguments };
        Ok(self.is_permitted(own.into(), target))
    }

    /// Whether `ty` can certainly be in the chain: it has no type arguments, or `target` is a
    /// subtype of it.
    fn is_permitted(&mut self, ty: SourceType, target: SourceType) -> bool {
        match ty.arguments() {
            TypeArguments::None => true,
            TypeArguments::Known(_) => {
                self.question.step(target, ty, Left::Other).is_subtype() == Ok(true)
            }
            TypeArguments::Given(_) | TypeArguments::Perhaps(_) => false,
        }
    }

    /// Note whether the raw type of the class of `target` can come after `ty` in a chain. It comes
    /// after a type that sees the class as raw, or after one of which `target` is a subtype. For
    /// a value, that needs a path from `target`, as its type variables are new.
    pub(super) fn add_to_chains(&mut self, ty: SourceType, target: SourceType, is_value: bool) {
        if !target.has_arguments() || self.can_convert {
            return;
        }
        let variable = self.question.variable(ty).filter(|_| !ty.is_array());
        let is_written = !is_value || variable.is_some();
        let types = match variable {
            Some((capture, position)) => self.question.written_bounds(&capture, position),
            None => Ok(vec![ty]),
        };
        let Ok(types) = types else {
            self.can_convert = true;
            return;
        };
        for ty in types {
            match UpperType::of(ty).and_then(|it| parts(self.classes, it)) {
                Some(parts) => {
                    for part in parts.iter() {
                        self.add_type_to_chains(part.ty(), target, true);
                    }
                }
                None => self.add_type_to_chains(ty, target, is_written),
            }
        }
    }

    fn add_type_to_chains(&mut self, ty: SourceType, target: SourceType, is_written: bool) {
        let classes = self.classes;
        let (Ok(Ok(own)), Ok(Ok(end))) = (erased(classes, ty), erased(classes, target)) else {
            self.can_convert = true;
            return;
        };
        self.is_below_target =
            self.is_below_target || is_reference_subtype(classes, own, end) != Ok(false);
        // If `target` is a subtype of a type of a subclass, that is the class itself.
        self.can_convert = self.can_convert
            || self.question.step(ty, target, Left::Other).converts() != Ok(false)
            || is_written && own == end && self.can_step(target, [ty]);
    }

    /// Whether the raw type of the class of `target` can be in a chain of the types that were
    /// added, or this is not known. The lower bound of a type variable can make `target` a subtype
    /// of one of them, or of a type between that and the raw type.
    pub(super) fn can_have_chain(&mut self, target: SourceType) -> bool {
        if self.can_convert || !self.is_below_target {
            return self.can_convert;
        }
        let is_unknown = |it: &Pair| matches!(it, Pair::Unknown);
        let mut lower_bounds: Vec<_> = self.pairs().lower_bounds().collect();
        // The type variables of one type often have equal ones.
        lower_bounds.dedup();
        self.has_more_in(target)
            || self.pairs().found.iter().any(is_unknown)
            || self.can_step(target, lower_bounds)
    }

    /// Whether an unchecked conversion to `target` can certainly follow after a supertype of the
    /// type at the start, without a path.
    pub(super) fn is_unchecked(&mut self, target: SourceType) -> bool {
        raw_type(self.classes, target)
            .is_some_and(|raw_type| self.has_chain(self.from, raw_type, target, true))
    }

    /// The unchecked conversion to `target` if no path leads from the type at the start.
    pub(super) fn unchecked_conversion(mut self, target: SourceType) -> Relation {
        if self.is_unchecked(target) {
            return Relation::UNCHECKED;
        }
        self.add_to_chains(self.from, target, true);
        if self.can_have_chain(target) {
            Relation::with_open_conversion(Unknown::LowerBound)
        } else {
            Relation::NO
        }
    }

    /// Whether `from` can be a subtype of one of `types` without a path between them. One that a
    /// type argument needs counts.
    fn can_step(&mut self, from: SourceType, types: impl IntoIterator<Item = SourceType>) -> bool {
        let mark = self.question.add_pairs([from]);
        let mut types = types.into_iter();
        let found =
            types.any(|it| self.question.step(from, it, Left::Other).is_subtype() != Ok(false));
        self.question.reset_pairs(mark);
        found
    }
}

/// The raw type of the class of `target`, if an unchecked conversion leads from there to `target`.
/// That needs a class with type parameters of its own (JLS 25 §5.1.9).
pub(super) fn raw_type(classes: &ClassTable<'_>, target: SourceType) -> Option<SourceType> {
    let class = match target.element() {
        (SourceElement::Class(class), 0) => class,
        _ => return None,
    };
    let levels = classes.types().levels_of(class.arguments).ok()?;
    let length = class.class.internal_name(classes).len();
    let is_generic = levels.iter().any(|it| it.name_length == length);
    is_generic.then(|| target.with_arguments(TypeArguments::None))
}

/// Whether a type argument of `ty` is a wildcard, or this is not known.
pub(super) fn has_wildcard(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    let levels = classes.types().levels_of(ty.arguments());
    levels.map_or(true, |levels| {
        arguments_of(&levels).any(|it| !matches!(it, TypeArgument::Exact(_)))
    })
}
