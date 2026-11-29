// Resolve a ray record to a triangle of the current geometry, refusing ambiguous ids.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use super::record::{RayRecord, TriangleBox, truncated_triangle_id};

/// Every current triangle by its truncated id. Lookups only: no map
/// iteration reaches any answer.
pub(crate) struct TriangleResolver {
    by_id: HashMap<u32, Slot, BuildHasherDefault<SpreadHasher>>,
}

/// A truncated id is already a mixed hash, so the table needs only its bits
/// spread across the word (Fibonacci hashing), not SipHash's cost per ray.
#[derive(Default)]
struct SpreadHasher(u64);

impl Hasher for SpreadHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(byte)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = u64::from(value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

#[derive(Clone, Copy)]
enum Slot {
    One(u32),
    /// Two or more current triangles fold to this value.
    Ambiguous,
}

/// What a record names in the current geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Resolution {
    /// The ray missed everything.
    Miss,
    /// The triangle at this index-buffer offset.
    Triangle(u32),
    /// No current triangle folds to the record: its triangle is gone.
    Gone,
    /// Several current triangles fold to the record: it names none of them.
    Ambiguous,
}

impl TriangleResolver {
    pub(crate) fn new(current: &[TriangleBox]) -> Self {
        let mut by_id: HashMap<u32, Slot, BuildHasherDefault<SpreadHasher>> =
            HashMap::with_capacity_and_hasher(current.len(), BuildHasherDefault::default());
        for triangle in current {
            by_id
                .entry(truncated_triangle_id(triangle.id))
                .and_modify(|slot| *slot = Slot::Ambiguous)
                .or_insert(Slot::One(triangle.offset));
        }
        Self { by_id }
    }

    pub(crate) fn resolve(&self, record: RayRecord) -> Resolution {
        if record.is_miss() {
            return Resolution::Miss;
        }
        match self.by_id.get(&record.0) {
            None => Resolution::Gone,
            Some(Slot::Ambiguous) => Resolution::Ambiguous,
            Some(&Slot::One(offset)) => Resolution::Triangle(offset),
        }
    }

    /// Truncated ids two or more current triangles share.
    pub(crate) fn ambiguous_ids(&self) -> usize {
        self.by_id
            .values()
            .filter(|slot| matches!(slot, Slot::Ambiguous))
            .count()
    }
}
