//! Sets of variables.

/// The position of a variable among those in scope.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct VariableIndex(pub(super) usize);

/// A set of variables, with a bit for each. Words that are missing at the end are zero.
#[derive(Default, Clone, Debug)]
pub(super) struct VariableSet {
    words: Vec<u64>,
}

impl VariableSet {
    /// The first `len` variables.
    pub(super) fn first(len: usize) -> Self {
        let mut set = Self {
            words: vec![u64::MAX; len.div_ceil(64)],
        };
        set.truncate(len);
        set
    }

    pub(super) fn is_empty(&self) -> bool {
        self.words.iter().all(|&it| it == 0)
    }

    pub(super) fn contains(&self, index: VariableIndex) -> bool {
        let word = self.words.get(index.0 / 64);
        word.is_some_and(|it| it & bit(index) != 0)
    }

    pub(super) fn insert(&mut self, index: VariableIndex) {
        let word = index.0 / 64;
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= bit(index);
    }

    pub(super) fn remove(&mut self, index: VariableIndex) {
        if let Some(word) = self.words.get_mut(index.0 / 64) {
            *word &= !bit(index);
        }
    }

    pub(super) fn insert_all(&mut self, other: &Self) {
        if self.words.len() < other.words.len() {
            self.words.resize(other.words.len(), 0);
        }
        for (word, &other) in self.words.iter_mut().zip(&other.words) {
            *word |= other;
        }
    }

    pub(super) fn remove_all(&mut self, other: &Self) {
        for (word, &other) in self.words.iter_mut().zip(&other.words) {
            *word &= !other;
        }
    }

    pub(super) fn intersect_with(&mut self, other: &Self) {
        self.words.truncate(other.words.len());
        for (word, &other) in self.words.iter_mut().zip(&other.words) {
            *word &= other;
        }
    }

    /// Keep only the first `len` variables.
    pub(super) fn truncate(&mut self, len: usize) {
        self.words.truncate(len.div_ceil(64));
        if let Some(word) = self.words.get_mut(len / 64) {
            *word &= bit(VariableIndex(len)) - 1;
        }
    }
}

/// The bit of the variable in its word.
fn bit(index: VariableIndex) -> u64 {
    1 << (index.0 % 64)
}

#[cfg(test)]
mod tests {
    use super::{VariableIndex, VariableSet};

    fn set_of(ids: &[usize]) -> VariableSet {
        let mut set = VariableSet::default();
        for &id in ids {
            set.insert(VariableIndex(id));
        }
        set
    }

    /// The variables of `set` among the first 640.
    fn ids(set: &VariableSet) -> Vec<usize> {
        let all = 0..640;
        all.filter(|&it| set.contains(VariableIndex(it))).collect()
    }

    #[test]
    fn sets_keep_variables_of_every_word() {
        let known = [0, 63, 64, 65, 127, 128, 500];
        let mut set = set_of(&known);
        assert_eq!(ids(&set), known);
        for absent in [1, 501, 639] {
            set.remove(VariableIndex(absent));
        }
        assert_eq!(ids(&set), known);
        for id in known {
            assert!(!set.is_empty());
            set.remove(VariableIndex(id));
        }
        assert!(set.is_empty() && VariableSet::default().is_empty());
    }

    #[test]
    fn the_first_variables_end_at_the_length() {
        for len in [0, 1, 63, 64, 65, 127, 128, 129] {
            let expected = Vec::from_iter(0..len);
            assert_eq!(ids(&VariableSet::first(len)), expected);
            let mut longer = VariableSet::first(200);
            longer.truncate(len);
            assert_eq!(ids(&longer), expected);
            let mut shorter = set_of(&[0]);
            shorter.truncate(len);
            assert_eq!(ids(&shorter), Vec::from_iter(0..len.min(1)));
        }
    }

    #[test]
    fn operations_take_sets_of_different_lengths() {
        let (short, long) = (set_of(&[0, 2]), set_of(&[0, 1, 64, 128]));
        let apply = |operation: fn(&mut VariableSet, &VariableSet), a: &VariableSet, b| {
            let mut result = a.clone();
            operation(&mut result, b);
            ids(&result)
        };
        for (a, b) in [(&short, &long), (&long, &short)] {
            assert_eq!(apply(VariableSet::insert_all, a, b), [0, 1, 2, 64, 128]);
            assert_eq!(apply(VariableSet::intersect_with, a, b), [0]);
        }
        assert_eq!(apply(VariableSet::remove_all, &short, &long), [2]);
        assert_eq!(apply(VariableSet::remove_all, &long, &short), [1, 64, 128]);
        assert_eq!(
            apply(VariableSet::intersect_with, &long, &set_of(&[64, 129])),
            [64]
        );
    }
}
