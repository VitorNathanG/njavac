use std::rc::Rc;

use crate::fxhash::FxHashMap;

use super::CodegenError;
use super::stack::StackValue;

/// Identifier of a stored `LocalTypes`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct LocalTypesId(u32);

/// The verifier type of each local slot at one position, without unused slots at the
/// end. The second slot of a `long` or `double` has no type of its own.
#[derive(Clone, Default, PartialEq, Eq, Hash, Debug)]
pub(super) struct LocalTypes(Vec<Option<StackValue>>);

impl LocalTypes {
    fn get(&self, slot: u16) -> Option<StackValue> {
        self.0.get(usize::from(slot)).copied().flatten()
    }

    /// The types in the order of the slots, with one entry for both slots of a `long` or
    /// `double`, and `None` for a slot without a value.
    pub(super) fn entries(&self) -> impl Iterator<Item = Option<StackValue>> {
        let mut slot = 0;
        std::iter::from_fn(move || {
            let entry = *self.0.get(slot)?;
            slot += entry.map_or(1, |it| usize::from(it.width()));
            Some(entry)
        })
    }

    fn set(&mut self, slot: u16, value: StackValue) {
        let slot = usize::from(slot);
        if self.0.len() <= slot {
            self.0.resize(slot + 1, None);
        }
        self.0[slot] = Some(value);
    }

    /// Forget the slots from `end` on.
    fn truncate(&mut self, end: u16) {
        self.0.truncate(usize::from(end));
        while self.0.last() == Some(&None) {
            self.0.pop();
        }
    }

    /// Keep the slots below `end` that have the same type in `other`.
    fn join(&mut self, other: &Self, end: u16) {
        for (slot, other) in self.0.iter_mut().zip(&other.0) {
            if slot != other {
                *slot = None;
            }
        }
        let shared = u16::try_from(other.0.len()).unwrap_or(u16::MAX);
        self.truncate(end.min(shared));
    }

    /// Whether each typed slot has the same type in `other`.
    fn is_part_of(&self, other: &Self) -> bool {
        self.0.len() <= other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|(slot, other)| slot.is_none() || slot == other)
    }
}

/// The local slots of a method body: which are taken, and which types they have at the
/// current position. Equal types are stored once.
#[derive(Default)]
pub(super) struct Locals {
    first_free: u16,
    max_locals: u16,
    current: LocalTypes,
    /// The identifier of `current`, if it is stored.
    current_id: Option<LocalTypesId>,
    stored: Vec<Rc<LocalTypes>>,
    ids: FxHashMap<Rc<LocalTypes>, LocalTypesId>,
}

impl Locals {
    pub(super) fn first_free(&self) -> u16 {
        self.first_free
    }

    pub(super) fn max_locals(&self) -> u16 {
        self.max_locals
    }

    /// Take the next free slots for a value of `width` slots.
    pub(super) fn take(&mut self, width: u16) -> Result<u16, CodegenError> {
        let slot = self.first_free;
        self.first_free = slot.checked_add(width).ok_or(CodegenError::TooManyLocals)?;
        self.max_locals = self.max_locals.max(self.first_free);
        Ok(slot)
    }

    /// Free the slots from `first_free` on.
    pub(super) fn free_from(&mut self, first_free: u16) {
        assert!(first_free <= self.first_free, "slots freed out of order");
        self.first_free = first_free;
        if self.current.0.len() > usize::from(first_free) {
            self.current.truncate(first_free);
            self.current_id = None;
        }
    }

    pub(super) fn get(&self, slot: u16) -> Option<StackValue> {
        self.current.get(slot)
    }

    /// Give a taken slot, and the next one of a `long` or `double`, the type of a value.
    pub(super) fn set(&mut self, slot: u16, value: StackValue) {
        assert!(
            slot.checked_add(value.width())
                .is_some_and(|end| end <= self.first_free),
            "slot {slot} is free"
        );
        if self.current.get(slot) != Some(value) {
            self.current.set(slot, value);
            self.current_id = None;
        }
    }

    /// Store the current types.
    pub(super) fn id(&mut self) -> LocalTypesId {
        if let Some(id) = self.current_id {
            return id;
        }
        let id = match self.ids.get(&self.current) {
            Some(&id) => id,
            None => self.store(self.current.clone()),
        };
        self.current_id = Some(id);
        id
    }

    pub(super) fn stored(&self, id: LocalTypesId) -> &LocalTypes {
        &self.stored[id.0 as usize]
    }

    /// Whether each typed slot of `part` has the same type in `whole`.
    pub(super) fn is_part_of(&self, part: LocalTypesId, whole: LocalTypesId) -> bool {
        part == whole || self.stored(part).is_part_of(self.stored(whole))
    }

    fn store(&mut self, types: LocalTypes) -> LocalTypesId {
        if let Some(&id) = self.ids.get(&types) {
            return id;
        }
        let id = u32::try_from(self.stored.len()).expect("a method has fewer branches");
        let id = LocalTypesId(id);
        let types = Rc::new(types);
        self.stored.push(Rc::clone(&types));
        self.ids.insert(types, id);
        id
    }

    /// The types below `end` on which the current position and `other` agree.
    pub(super) fn join(&mut self, other: Option<LocalTypesId>, end: u16) -> LocalTypesId {
        let current = self.id();
        let fits = self.current.0.len() <= usize::from(end);
        if fits && other.is_none_or(|other| other == current) {
            return current;
        }
        let mut joined = self.current.clone();
        match other {
            Some(other) => joined.join(self.stored(other), end),
            None => joined.truncate(end),
        }
        self.store(joined)
    }

    /// Continue at a position with the types of `id`.
    pub(super) fn enter(&mut self, id: LocalTypesId) {
        if self.current_id != Some(id) {
            self.current = LocalTypes::clone(self.stored(id));
            self.current_id = Some(id);
        }
        assert!(
            self.current.0.len() <= usize::from(self.first_free),
            "a free slot has a type"
        );
    }

    /// Check a branch back to a position with the types of `head`.
    pub(super) fn assert_loop(&self, head: LocalTypesId) {
        assert!(
            self.current_id == Some(head) || self.stored(head).is_part_of(&self.current),
            "a loop changes the type of a local"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::stack::StackTy;
    use crate::source_type::ClassType;

    const INT: StackValue = StackValue::Primitive(StackTy::Int);
    const LONG: StackValue = StackValue::Primitive(StackTy::Long);
    const STRING: StackValue = StackValue::Class(ClassType::String);

    fn locals(values: &[Option<StackValue>]) -> Locals {
        let mut locals = Locals::default();
        for value in values {
            let slot = locals.take(value.map_or(1, |it| it.width())).unwrap();
            if let Some(value) = value {
                locals.set(slot, *value);
            }
        }
        locals
    }

    fn entries(locals: &Locals, id: LocalTypesId) -> Vec<Option<StackValue>> {
        locals.stored(id).entries().collect()
    }

    #[test]
    fn slots_are_taken_in_order_and_used_again() {
        let mut locals = locals(&[Some(INT), Some(LONG), None]);
        assert_eq!((locals.first_free(), locals.max_locals()), (4, 4));
        locals.free_from(1);
        assert_eq!(locals.get(1), None);
        assert_eq!(locals.take(1), Ok(1));
        assert_eq!((locals.first_free(), locals.max_locals()), (2, 4));
        locals.free_from(0);
        assert_eq!(locals.take(u16::MAX), Ok(0));
        assert_eq!(locals.take(1), Err(CodegenError::TooManyLocals));
        locals.free_from(0);
        locals.take(u16::MAX - 1).unwrap();
        assert_eq!(locals.take(2), Err(CodegenError::TooManyLocals));
        assert_eq!(locals.take(1), Ok(u16::MAX - 1));
    }

    #[test]
    fn entries_skip_the_second_slot_and_unused_slots_at_the_end() {
        let mut locals = locals(&[None, Some(LONG), Some(INT), None]);
        let id = locals.id();
        assert_eq!(entries(&locals, id), [None, Some(LONG), Some(INT)]);
        locals.free_from(1);
        let id = locals.id();
        assert_eq!(entries(&locals, id), []);
    }

    #[test]
    fn a_join_keeps_equal_slots_below_its_end() {
        let cases = [
            (vec![Some(INT), Some(INT)], vec![Some(INT), Some(STRING)], 9),
            (vec![Some(INT), Some(INT)], vec![Some(INT)], 9),
            (vec![Some(INT)], vec![Some(INT), Some(INT)], 9),
            (vec![Some(INT), Some(LONG)], vec![Some(INT), None, None], 9),
            (vec![Some(INT), Some(LONG)], vec![Some(INT), Some(LONG)], 1),
        ];
        for (first, second, end) in cases {
            let mut first = locals(&first);
            let second = first.store(locals(&second).current);
            let joined = first.join(Some(second), end);
            assert_eq!(entries(&first, joined), [Some(INT)]);
        }
        let mut hole = locals(&[Some(INT), Some(INT), Some(INT)]);
        let other = locals(&[Some(INT), None, Some(INT)]).current;
        let other = hole.store(other);
        let joined = hole.join(Some(other), 9);
        assert_eq!(entries(&hole, joined), [Some(INT), None, Some(INT)]);
        let cut = hole.join(None, 2);
        assert_eq!(entries(&hole, cut), [Some(INT), Some(INT)]);
    }

    #[test]
    fn equal_types_are_stored_once() {
        let mut locals = locals(&[Some(INT)]);
        let first = locals.id();
        locals.set(0, INT);
        assert_eq!(locals.id(), first);
        for _ in 0..3 {
            let slot = locals.take(1).unwrap();
            locals.set(slot, STRING);
            let inner = locals.id();
            assert_ne!(inner, first);
            assert_eq!(locals.join(Some(first), 1), first);
            locals.free_from(slot);
            assert_eq!(locals.id(), first);
        }
        assert_eq!(locals.stored.len(), 2);
    }

    #[test]
    fn a_loop_may_add_types_but_not_change_them() {
        let mut locals = locals(&[Some(INT), None]);
        let head = locals.id();
        locals.set(1, STRING);
        locals.assert_loop(head);
    }

    #[test]
    #[should_panic(expected = "a loop changes the type of a local")]
    fn a_loop_that_changes_a_type_is_a_defect() {
        let mut locals = locals(&[Some(INT)]);
        let head = locals.id();
        locals.set(0, STRING);
        locals.assert_loop(head);
    }

    #[test]
    #[should_panic(expected = "a free slot has a type")]
    fn a_type_in_a_free_slot_is_a_defect() {
        let mut locals = locals(&[Some(INT), Some(INT)]);
        let id = locals.id();
        locals.free_from(1);
        locals.enter(id);
    }
}
