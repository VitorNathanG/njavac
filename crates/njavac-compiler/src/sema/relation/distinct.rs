//! Whether two types have provably distinct type arguments, which no narrowing reference conversion
//! permits (JLS 25 §4.5, §4.5.1, §5.1.6.1).

use super::super::subtyping::{class_of, is_reference_subtype, parts};
use super::{Question, class_use, known_erasure, lower_bound, shared_positions, written_erasures};
use crate::library::{LibraryError, View};
use crate::source_type::{ClassType, ClassUse, SourceType, UpperType};
use crate::types::ClassTable;

/// What the type arguments say about a conversion between two types. The greatest answer for a pair
/// of them counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::sema) enum Distinctness {
    /// No two are provably distinct.
    Compatible,
    /// A type argument or a class file is not known.
    NotKnown,
    /// The specification permits two answers.
    Open,
    /// Two are provably distinct.
    Distinct,
}

/// Compare the type arguments that `a` and `b` give each class or interface that is a supertype of
/// both. Their wildcards stand for the type variables of a capture. A raw type gives none.
#[inline(never)]
pub(in crate::sema) fn compare_parameterizations(
    classes: &ClassTable<'_>,
    a: UpperType,
    b: UpperType,
) -> Distinctness {
    let has_none = |ty| ty == UpperType::NULL || class_of(ty) == Some(ClassType::Object);
    if has_none(a) || has_none(b) {
        return Distinctness::Compatible;
    }
    let parts_of = |ty| parts(classes, ty).unwrap_or_else(|| vec![ty]);
    let mut question = Question::new(classes);
    let mut found = Distinctness::Compatible;
    let others = parts_of(b);
    for a in parts_of(a) {
        for &b in &others {
            let of_parts = question.compare_parameterizations(a, b, &Question::compare);
            found = found.max(of_parts.unwrap_or(Distinctness::NotKnown));
        }
    }
    found
}

impl Question<'_, '_> {
    /// The function `compare_parameterizations` for two types without parts. `compare` gives the
    /// answer for two type arguments.
    pub(super) fn compare_parameterizations(
        &mut self,
        a: UpperType,
        b: UpperType,
        compare: &impl Fn(&mut Self, SourceType, SourceType) -> Distinctness,
    ) -> Result<Distinctness, LibraryError> {
        let (Some(a_class), Some(b_class)) = (class_of(a), class_of(b)) else {
            return Ok(Distinctness::Compatible);
        };
        let (a, b) = (a.ty(), b.ty());
        // The supertypes that both have are then `Object`, `Cloneable`, `Serializable` and arrays of
        // them.
        if a.dims() != b.dims() {
            return Ok(Distinctness::Compatible);
        }
        let classes = self.classes;
        let (a, b) = (class_use(a_class, a), class_use(b_class, b));
        let mut found = Distinctness::Compatible;
        for positions in shared_positions(classes, a_class, b_class)? {
            let answer =
                positions.and_then(|(a_at, b_at)| self.compare_at((a, a_at), (b, b_at), compare));
            found = found.max(answer.unwrap_or(Distinctness::NotKnown));
        }
        Ok(found)
    }

    /// Compare the type arguments that two types give their supertypes at two positions, which are
    /// of one class.
    fn compare_at(
        &mut self,
        (a, a_at): (ClassUse, usize),
        (b, b_at): (ClassUse, usize),
        compare: &impl Fn(&mut Self, SourceType, SourceType) -> Distinctness,
    ) -> Result<Distinctness, LibraryError> {
        let (a_view, a_seen) = self.classes.seen(a, a_at)?;
        let (b_view, b_seen) = self.classes.seen(b, b_at)?;
        if a_view == View::Raw || b_view == View::Raw {
            return Ok(Distinctness::Compatible);
        }
        let types = (
            self.types_through(a, a_seen)?,
            self.types_through(b, b_seen)?,
        );
        Ok(match types {
            (Ok(a), Ok(b)) => {
                let answers = a.types().zip(b.types()).map(|(a, b)| compare(self, a, b));
                answers.max().unwrap_or(Distinctness::Compatible)
            }
            _ => Distinctness::NotKnown,
        })
    }

    /// Compare two type arguments, of which one that is a type variable stands for its bounds.
    fn compare(&mut self, a: SourceType, b: SourceType) -> Distinctness {
        let has_variable = a.is_type_variable() || b.is_type_variable();
        match self.are_equal(a, b) {
            Ok(true) => Distinctness::Compatible,
            _ if has_variable => {
                let answer = self.compare_bounds(a, b);
                answer.unwrap_or(Distinctness::NotKnown)
            }
            Ok(false) => Distinctness::Distinct,
            Err(_) => Distinctness::NotKnown,
        }
    }

    /// Compare the erasures of two types, or of their bounds. That of several bounds is the one of
    /// the leftmost bound (JLS 25 §4.6), or an intersection type (§4.9, §4.10.4). If the two
    /// readings give different answers, the text permits both. Nothing if a bound that
    /// decides is not known.
    fn compare_bounds(&self, a: SourceType, b: SourceType) -> Option<Distinctness> {
        let (a_bounds, b_bounds) = (self.erased_bounds(a), self.erased_bounds(b));
        // Each type is a subtype of `Object`, also one that is not known.
        let is_object = |bounds: &Option<Vec<_>>| {
            let bounds = bounds.as_ref();
            bounds.is_some_and(|it| it.iter().all(|&bound| bound == UpperType::object()))
        };
        if is_object(&a_bounds) || is_object(&b_bounds) {
            return Some(Distinctness::Compatible);
        }
        let (a_bounds, b_bounds) = (a_bounds?, b_bounds?);
        let leftmost = self.are_related(&a_bounds[..1], &b_bounds[..1])?;
        let intersection = self.are_related(&a_bounds, &b_bounds)?;
        if leftmost && intersection {
            return Some(Distinctness::Compatible);
        }
        // A lower bound that is not below the bounds can make each of them a supertype of the other
        // type (§4.10.2).
        let has_other = [
            self.has_other_lower_bound(a, &a_bounds),
            self.has_other_lower_bound(b, &b_bounds),
        ];
        if leftmost != intersection || has_other.contains(&Some(true)) {
            return Some(Distinctness::Open);
        }
        (!has_other.contains(&None)).then_some(Distinctness::Distinct)
    }

    /// The erasures of the upper bounds of a type variable, or that of another type.
    fn erased_bounds(&self, ty: SourceType) -> Option<Vec<UpperType>> {
        match self.variable(ty).filter(|_| !ty.is_array()) {
            Some((capture, at)) => written_erasures(self.classes, &capture, at).ok(),
            None => Some(vec![known_erasure(self.classes, ty)?]),
        }
    }

    /// Whether the intersection of the types `a` is a subtype of that of `b`, or the reverse.
    fn are_related(&self, a: &[UpperType], b: &[UpperType]) -> Option<bool> {
        Some(self.are_below(a, b)? || self.are_below(b, a)?)
    }

    fn are_below(&self, types: &[UpperType], others: &[UpperType]) -> Option<bool> {
        for &other in others {
            let mut is_below = false;
            for &ty in types {
                is_below |= is_reference_subtype(self.classes, ty, other).ok()?;
            }
            if !is_below {
                return Some(false);
            }
        }
        Some(true)
    }

    /// Whether `ty` is a type variable with a lower bound that is no subtype of its upper `bounds`.
    fn has_other_lower_bound(&self, ty: SourceType, bounds: &[UpperType]) -> Option<bool> {
        let Some((capture, position)) = self.variable(ty).filter(|_| !ty.is_array()) else {
            return Some(false);
        };
        match lower_bound(self.classes, &capture, position).ok()? {
            Some(lower) => Some(!self.are_below(&self.erased_bounds(lower)?, bounds)?),
            None => Some(false),
        }
    }
}
