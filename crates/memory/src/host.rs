// Host rows: host memory an owner holds reserved, declared by the owner and read by snapshots.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use serde::{Deserialize, Serialize};

/// One owner's host reservation: the bytes a scratch vector, a streaming
/// buffer or retained level data holds now, capacity and not length.
///
/// The owner makes the row (any crate can: it names no renderer type) and
/// keeps it beside what it measures. Making it reports it: host memory is
/// the process's, so every row joins one process-wide list that every
/// snapshot reads ([`host_readings`]), with no attach step to forget. The
/// owner moves the figure where it already changes what it measures
/// ([`HostRow::set_reserved`], [`HostRow::add_reserved`],
/// [`HostRow::release_reserved`]): a plain atomic, so an update allocates
/// nothing and a snapshot reads the value as of its read, never a copy.
/// The row leaves the list when its last clone drops.
#[derive(Clone, Debug)]
pub struct HostRow {
    cell: Arc<HostCell>,
}

#[derive(Debug)]
struct HostCell {
    owner: &'static str,
    name: &'static str,
    reserved: AtomicU64,
}

/// Every row made and not yet dropped, held weakly.
static ROWS: Mutex<Vec<Weak<HostCell>>> = Mutex::new(Vec::new());

fn rows() -> MutexGuard<'static, Vec<Weak<HostCell>>> {
    ROWS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HostRow {
    /// A row at zero bytes, reported from now until its last clone drops.
    /// `owner` names the subsystem holding the memory, `name` what it is.
    /// Allocates (it joins the list): make rows when the owner is made,
    /// never per frame.
    pub fn new(owner: &'static str, name: &'static str) -> HostRow {
        let cell = Arc::new(HostCell {
            owner,
            name,
            reserved: AtomicU64::new(0),
        });
        let mut rows = rows();
        rows.retain(|held| held.strong_count() > 0);
        rows.push(Arc::downgrade(&cell));
        HostRow { cell }
    }

    /// The bytes the owner holds reserved now.
    pub fn set_reserved(&self, bytes: u64) {
        self.cell.reserved.store(bytes, Ordering::Relaxed);
    }

    /// The owner reserved `bytes` more; safe from several threads at once.
    pub fn add_reserved(&self, bytes: u64) {
        self.cell.reserved.fetch_add(bytes, Ordering::Relaxed);
    }

    /// The owner gave `bytes` back; safe from several threads at once.
    /// Never reads below zero.
    pub fn release_reserved(&self, bytes: u64) {
        let _ = self
            .cell
            .reserved
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                Some(held.saturating_sub(bytes))
            });
    }

    pub fn reserved(&self) -> u64 {
        self.cell.reserved.load(Ordering::Relaxed)
    }

    /// A handle that says whether this row is still reported, without
    /// keeping it reported.
    pub fn watch(&self) -> HostRowWatch {
        HostRowWatch {
            cell: Arc::downgrade(&self.cell),
        }
    }

    fn reading(&self) -> HostReading {
        HostReading {
            owner: self.cell.owner.to_owned(),
            name: self.cell.name.to_owned(),
            reserved_bytes: self.reserved(),
        }
    }
}

/// Whether a row is still reported; see [`HostRow::watch`].
#[derive(Clone, Debug)]
pub struct HostRowWatch {
    cell: Weak<HostCell>,
}

impl HostRowWatch {
    /// True while some clone of the row is held, so snapshots read it.
    pub fn is_reported(&self) -> bool {
        self.cell.strong_count() > 0
    }
}

/// One host row as a snapshot reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostReading {
    pub owner: String,
    pub name: String,
    pub reserved_bytes: u64,
}

/// Every row still held, in the order they were made, each at its value
/// now. Allocates: a snapshot's read, never a frame's.
pub fn host_readings() -> Vec<HostReading> {
    let mut rows = rows();
    rows.retain(|held| held.strong_count() > 0);
    rows.iter()
        .filter_map(Weak::upgrade)
        .map(|cell| HostRow { cell }.reading())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test's rows by owner: other tests make rows in parallel.
    fn readings_of(owner: &str) -> Vec<HostReading> {
        host_readings()
            .into_iter()
            .filter(|reading| reading.owner == owner)
            .collect()
    }

    #[test]
    fn host_rows_track_reserved_scratch_growth() {
        let owner = "test: scratch growth";
        let row = HostRow::new(owner, "upload scratch");
        // An owner's scratch vector, its row set from its capacity.
        let mut scratch: Vec<u8> = Vec::new();
        row.set_reserved(scratch.capacity() as u64);
        assert_eq!(readings_of(owner)[0].reserved_bytes, 0);

        scratch.reserve(1 << 20);
        let grown = scratch.capacity() as u64;
        row.set_reserved(grown);
        assert_eq!(
            readings_of(owner),
            vec![HostReading {
                owner: owner.into(),
                name: "upload scratch".into(),
                reserved_bytes: grown,
            }]
        );

        // Cleared, not freed: the reservation stays while the scratch holds it.
        scratch.clear();
        row.set_reserved(scratch.capacity() as u64);
        assert_eq!(readings_of(owner)[0].reserved_bytes, grown);
    }

    #[test]
    fn a_dropped_row_leaves_and_a_clone_reads_once() {
        let owner = "test: dropped rows";
        let kept = HostRow::new(owner, "data");
        let clone = kept.clone();
        let dropped = HostRow::new(owner, "buffers");
        let watch = dropped.watch();
        assert_eq!(readings_of(owner).len(), 2);
        drop(dropped);
        assert!(!watch.is_reported());
        let readings = readings_of(owner);
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].name, "data");
        drop(kept);
        assert_eq!(readings_of(owner).len(), 1, "a clone keeps the row");
        drop(clone);
        assert!(readings_of(owner).is_empty());
    }

    #[test]
    fn charges_from_several_threads_sum_and_never_read_below_zero() {
        let row = HostRow::new("test: charges", "in flight");
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let row = row.clone();
                scope.spawn(move || {
                    for _ in 0..1000 {
                        row.add_reserved(3);
                    }
                });
            }
        });
        assert_eq!(row.reserved(), 12_000);
        row.release_reserved(11_999);
        assert_eq!(row.reserved(), 1);
        row.release_reserved(5);
        assert_eq!(row.reserved(), 0);
    }
}
