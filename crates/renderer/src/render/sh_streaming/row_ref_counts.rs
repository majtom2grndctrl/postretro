//! One affinity-row contributor table, dense over the rows, so install and
//! eviction count a row without a search.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::ShResidencyDrainError;

/// Contributors per affinity row. A row with none is absent: it is no key,
/// as a removed map entry was.
#[derive(Debug, Clone, Default)]
pub(super) struct RowRefCounts {
    /// Indexed by row, grown on demand; zero is absent.
    counts: Vec<u32>,
    /// Rows with a contributor.
    present: usize,
}

impl RowRefCounts {
    pub(super) fn contains_key(&self, row: &u32) -> bool {
        self.counts
            .get(*row as usize)
            .is_some_and(|&count| count > 0)
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.present == 0
    }

    pub(super) fn clear(&mut self) {
        self.counts.fill(0);
        self.present = 0;
    }

    /// Add `count` contributors to `row`; returns whether it was absent.
    pub(super) fn add(&mut self, row: u32, count: u32) -> Result<bool, ShResidencyDrainError> {
        let index = row as usize;
        if index >= self.counts.len() {
            self.counts.resize(index + 1, 0);
        }
        let current = &mut self.counts[index];
        let joins = *current == 0 && count > 0;
        *current = current
            .checked_add(count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        self.present += usize::from(joins);
        Ok(joins)
    }

    /// Remove `count` of `row`'s contributors; returns whether that was its
    /// last. A row it does not hold that many of is refused.
    pub(super) fn release(&mut self, row: u32, count: u32) -> Result<bool, ShResidencyDrainError> {
        let current = self
            .counts
            .get_mut(row as usize)
            .filter(|current| **current > 0)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        *current = current
            .checked_sub(count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let last = *current == 0;
        self.present -= usize::from(last);
        Ok(last)
    }

    /// Each present row with its count, ascending.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        (0u32..)
            .zip(&self.counts)
            .filter(|&(_, &count)| count > 0)
            .map(|(row, &count)| (row, count))
    }

    /// Present rows, ascending.
    #[cfg(test)]
    pub(super) fn keys(&self) -> impl Iterator<Item = u32> + '_ {
        self.iter().map(|(row, _)| row)
    }

    #[cfg(test)]
    pub(super) fn get(&self, row: u32) -> Option<u32> {
        self.counts
            .get(row as usize)
            .copied()
            .filter(|&count| count > 0)
    }

    /// Set `row`'s count outright.
    #[cfg(test)]
    pub(super) fn insert(&mut self, row: u32, count: u32) {
        let before = self.get(row).unwrap_or(0);
        if count >= before {
            self.add(row, count - before).unwrap();
        } else {
            self.release(row, before - count).unwrap();
        }
    }

    #[cfg(test)]
    pub(super) fn from_pairs(pairs: impl IntoIterator<Item = (u32, u32)>) -> Self {
        let mut counts = Self::default();
        for (row, count) in pairs {
            counts.insert(row, count);
        }
        counts
    }
}

/// Equal when the same rows hold the same counts, however far each grew.
impl PartialEq for RowRefCounts {
    fn eq(&self, other: &Self) -> bool {
        self.present == other.present && self.iter().eq(other.iter())
    }
}

impl Eq for RowRefCounts {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_ref_count_cannot_underflow() {
        let mut refs = RowRefCounts::from_pairs([(4, 2)]);
        assert_eq!(refs.release(4, 3), Err(ShResidencyDrainError::SlotOverflow));
        assert_eq!(refs.release(9, 1), Err(ShResidencyDrainError::SlotOverflow));
        assert_eq!(refs.release(4, 2), Ok(true));
        assert!(refs.is_empty());
        assert_eq!(refs.release(4, 0), Err(ShResidencyDrainError::SlotOverflow));
    }

    #[test]
    fn rows_join_once_and_compare_by_what_they_hold() {
        let mut refs = RowRefCounts::default();
        assert_eq!(refs.add(7, 2), Ok(true));
        assert_eq!(refs.add(7, 1), Ok(false));
        assert_eq!(refs.add(2, 1), Ok(true));
        assert_eq!(refs.release(7, 3), Ok(true));
        assert_eq!(refs, RowRefCounts::from_pairs([(2, 1)]));
        assert_eq!(refs.keys().collect::<Vec<_>>(), [2]);
        assert!(!refs.contains_key(&7) && refs.contains_key(&2));
    }
}
