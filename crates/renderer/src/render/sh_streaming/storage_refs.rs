//! Storage lifetime counts for shared streamed SH data.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::*;

/// How many installed clusters reference each dense node, probe word and
/// sparse row. The first reference writes the storage and the last frees it.
/// Only install and eviction change these; compose membership is a separate
/// question, answered by `RowRefTable` over what is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StorageRefs {
    /// Indexed by node ordinal (`node_index.rs`).
    nodes: Vec<u32>,
    /// Indexed by dense probe, so a chunk's patch walk never searches.
    words: Vec<u32>,
    sparse_rows: BTreeMap<(u32, u32), u32>,
}

impl StorageRefs {
    pub(super) fn with_counts(probes: usize, nodes: usize) -> Self {
        Self {
            nodes: vec![0; nodes],
            words: vec![0; probes],
            sparse_rows: BTreeMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.nodes.fill(0);
        self.words.fill(0);
        self.sparse_rows.clear();
    }

    pub(super) fn add_node(&mut self, node: u32) -> Result<(), ShResidencyDrainError> {
        let count = self
            .nodes
            .get_mut(node as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        add_ref(count).map(|_| ())
    }

    /// Returns whether that was the last reference.
    pub(super) fn release_node(&mut self, node: u32) -> Result<bool, ShResidencyDrainError> {
        let count = self
            .nodes
            .get_mut(node as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        *count = count
            .checked_sub(1)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        Ok(*count == 0)
    }

    /// Returns whether this is the word's first reference.
    #[cfg(test)]
    pub(super) fn add_word(&mut self, dense: u32) -> Result<bool, ShResidencyDrainError> {
        let count = self
            .words
            .get_mut(dense as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        add_ref(count)
    }

    /// Returns whether that was the last reference.
    #[cfg(test)]
    pub(super) fn release_word(&mut self, dense: u32) -> Result<bool, ShResidencyDrainError> {
        let count = self
            .words
            .get_mut(dense as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        *count = count
            .checked_sub(1)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        Ok(*count == 0)
    }

    /// Release one reference on each of the `len` words from `start`, and
    /// append to `released` the half-open runs of those whose last reference
    /// left, ascending. A word another cluster still holds splits a run.
    pub(super) fn release_word_run(
        &mut self,
        start: u32,
        len: u32,
        released: &mut Vec<(u32, u32)>,
    ) -> Result<(), ShResidencyDrainError> {
        let end = start
            .checked_add(len)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let counts = self
            .words
            .get_mut(start as usize..end as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let mut open: Option<u32> = None;
        for (dense, count) in (start..).zip(counts) {
            *count = count
                .checked_sub(1)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            match (*count == 0, open) {
                (true, None) => open = Some(dense),
                (false, Some(from)) => {
                    released.push((from, dense));
                    open = None;
                }
                _ => {}
            }
        }
        if let Some(from) = open {
            released.push((from, end));
        }
        Ok(())
    }

    /// Add one reference to each of the `len` words from `start`, and
    /// append to `first` the half-open runs of those this reference is the
    /// first on, ascending: a word another cluster already holds splits a
    /// run. Placement's counterpart of [`Self::release_word_run`].
    pub(super) fn add_word_run(
        &mut self,
        start: u32,
        len: u32,
        first: &mut Vec<(u32, u32)>,
    ) -> Result<(), ShResidencyDrainError> {
        let end = start
            .checked_add(len)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let counts = self
            .words
            .get_mut(start as usize..end as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let mut open: Option<u32> = None;
        for (dense, count) in (start..).zip(counts) {
            let was_free = *count == 0;
            *count = count
                .checked_add(1)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            match (was_free, open) {
                (true, None) => open = Some(dense),
                (false, Some(from)) => {
                    first.push((from, dense));
                    open = None;
                }
                _ => {}
            }
        }
        if let Some(from) = open {
            first.push((from, end));
        }
        Ok(())
    }

    /// Take back one reference from each of the `len` words from `start`:
    /// an undone [`Self::add_word_run`].
    pub(super) fn unref_word_run(
        &mut self,
        start: u32,
        len: u32,
    ) -> Result<(), ShResidencyDrainError> {
        let counts = self
            .words
            .get_mut(start as usize..(start as usize).saturating_add(len as usize))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        for count in counts {
            *count = count
                .checked_sub(1)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
        }
        Ok(())
    }

    /// Returns whether this is the row's first reference.
    pub(super) fn add_sparse_row(
        &mut self,
        key: (u32, u32),
    ) -> Result<bool, ShResidencyDrainError> {
        add_ref(self.sparse_rows.entry(key).or_insert(0))
    }

    /// Returns whether that was the last reference.
    pub(super) fn release_sparse_row(
        &mut self,
        key: &(u32, u32),
    ) -> Result<bool, ShResidencyDrainError> {
        release_keyed_ref(&mut self.sparse_rows, key)
    }

    pub(super) fn holds_sparse_row(&self, key: &(u32, u32)) -> bool {
        self.sparse_rows.contains_key(key)
    }

    #[cfg(test)]
    pub(super) fn node_refs(&self, node: u32) -> u32 {
        self.nodes.get(node as usize).copied().unwrap_or(0)
    }

    #[cfg(test)]
    pub(super) fn word_refs(&self, dense: u32) -> u32 {
        self.words[dense as usize]
    }

    #[cfg(test)]
    pub(super) fn sparse_row_refs(&self, key: &(u32, u32)) -> u32 {
        self.sparse_rows.get(key).copied().unwrap_or(0)
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.nodes.iter().all(|&n| n == 0)
            && self.sparse_rows.is_empty()
            && self.words.iter().all(|&n| n == 0)
    }
}

fn add_ref(count: &mut u32) -> Result<bool, ShResidencyDrainError> {
    let first = *count == 0;
    *count = count
        .checked_add(1)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    Ok(first)
}

/// One search: the entry found is the one removed.
fn release_keyed_ref<K: Ord + Clone>(
    refs: &mut BTreeMap<K, u32>,
    key: &K,
) -> Result<bool, ShResidencyDrainError> {
    let std::collections::btree_map::Entry::Occupied(mut entry) = refs.entry(key.clone()) else {
        return Err(ShResidencyDrainError::SlotOverflow);
    };
    *entry.get_mut() -= 1;
    let last = *entry.get() == 0;
    if last {
        entry.remove();
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NODE: u32 = 0;

    #[test]
    fn a_reference_count_cannot_underflow() {
        let mut refs = StorageRefs::with_counts(1, 1);
        assert_eq!(
            refs.release_node(NODE),
            Err(ShResidencyDrainError::SlotOverflow)
        );
        assert_eq!(
            refs.release_word(0),
            Err(ShResidencyDrainError::SlotOverflow)
        );
        assert_eq!(
            refs.release_sparse_row(&(27, 0)),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }

    // A run releases each word once; a word still held splits the released
    // runs, and an underflow anywhere in the run is refused.
    #[test]
    fn a_word_run_releases_the_runs_whose_last_reference_left() {
        let mut refs = StorageRefs::with_counts(8, 0);
        for dense in 1..7 {
            refs.add_word(dense).unwrap();
        }
        refs.add_word(3).unwrap();
        let mut released = Vec::new();
        refs.release_word_run(1, 6, &mut released).unwrap();
        assert_eq!(released, [(1, 3), (4, 7)]);
        assert_eq!(refs.word_refs(3), 1);
        released.clear();
        refs.release_word_run(3, 1, &mut released).unwrap();
        assert_eq!(released, [(3, 4)]);
        assert!(refs.is_empty());
        assert_eq!(
            refs.release_word_run(2, 1, &mut released),
            Err(ShResidencyDrainError::SlotOverflow)
        );
        assert_eq!(
            refs.release_word_run(7, 2, &mut released),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }

    // A run's first references come out as the runs no one held, the
    // counts rise by one each, and an undo takes back exactly that.
    #[test]
    fn a_word_run_reports_the_runs_it_writes_first() {
        let mut refs = StorageRefs::with_counts(8, 0);
        refs.add_word(3).unwrap();
        refs.add_word(5).unwrap();
        let mut first = Vec::new();
        refs.add_word_run(2, 5, &mut first).unwrap();
        assert_eq!(first, [(2, 3), (4, 5), (6, 7)]);
        assert_eq!(
            (2..7)
                .map(|dense| refs.word_refs(dense))
                .collect::<Vec<_>>(),
            [1, 2, 1, 2, 1]
        );
        refs.unref_word_run(2, 5).unwrap();
        assert_eq!(
            (0..8)
                .map(|dense| refs.word_refs(dense))
                .collect::<Vec<_>>(),
            [0, 0, 0, 1, 0, 1, 0, 0]
        );
        assert_eq!(
            refs.add_word_run(7, 2, &mut first),
            Err(ShResidencyDrainError::SlotOverflow)
        );
        assert_eq!(
            refs.unref_word_run(0, 1),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }

    #[test]
    fn first_and_last_are_reported_once_per_lifetime() {
        let mut refs = StorageRefs::with_counts(1, 1);
        assert_eq!(refs.add_word(0), Ok(true));
        assert_eq!(refs.add_word(0), Ok(false));
        assert_eq!(refs.release_word(0), Ok(false));
        assert_eq!(refs.release_word(0), Ok(true));

        assert_eq!(refs.add_sparse_row((27, 4)), Ok(true));
        assert_eq!(refs.add_sparse_row((27, 4)), Ok(false));
        assert_eq!(refs.release_sparse_row(&(27, 4)), Ok(false));
        assert_eq!(refs.release_sparse_row(&(27, 4)), Ok(true));

        refs.add_node(NODE).unwrap();
        refs.add_node(NODE).unwrap();
        assert_eq!(refs.release_node(NODE), Ok(false));
        assert_eq!(refs.release_node(NODE), Ok(true));
        assert!(refs.is_empty());
    }
}
