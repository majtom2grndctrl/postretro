// What one upload thread staged and submitted, for the app's tests (`test-seams`).
// See: context/lib/boot_sequence.md §2 (Upload thread)

use std::sync::atomic::{AtomicU64, Ordering};

/// One upload thread's writes, counted where they are staged and where
/// they are submitted. Test seam: the app's acquire-skip test reads it
/// against the first frame that presents (pin P13).
#[derive(Debug, Default)]
pub struct UploadWriteLedger {
    staged_bytes: AtomicU64,
    submitted_bytes: AtomicU64,
    submits: AtomicU64,
}

/// A reading of an [`UploadWriteLedger`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UploadWrites {
    /// Bytes the writer staged, and bytes of new pools it zeroed.
    pub staged_bytes: u64,
    /// Bytes an upload-thread submit carried.
    pub submitted_bytes: u64,
    /// Upload-thread submits (every job ends with one).
    pub submits: u64,
}

impl UploadWrites {
    /// Bytes staged or zeroed and not yet submitted by the upload thread.
    pub fn unsubmitted_bytes(&self) -> u64 {
        self.staged_bytes - self.submitted_bytes
    }
}

impl UploadWriteLedger {
    pub(super) fn staged(&self, bytes: u64) {
        self.staged_bytes.fetch_add(bytes, Ordering::AcqRel);
    }

    pub(super) fn submitted(&self, bytes: u64) {
        // The submit itself precedes this count, so a reader that sees the
        // bytes counted sees them submitted.
        self.submitted_bytes.fetch_add(bytes, Ordering::AcqRel);
        self.submits.fetch_add(1, Ordering::AcqRel);
    }

    /// What was staged and not submitted never will be. Only the writer's own
    /// thread counts, so nothing is staged in between.
    pub(super) fn abandoned(&self) {
        let submitted = self.submitted_bytes.load(Ordering::Acquire);
        self.staged_bytes.store(submitted, Ordering::Release);
    }

    /// The writer's counts now. Submitted bytes read first, so a write
    /// racing the read never shows as submitted before it is staged.
    pub fn read(&self) -> UploadWrites {
        let submits = self.submits.load(Ordering::Acquire);
        let submitted_bytes = self.submitted_bytes.load(Ordering::Acquire);
        let staged_bytes = self.staged_bytes.load(Ordering::Acquire);
        UploadWrites {
            staged_bytes,
            submitted_bytes,
            submits,
        }
    }
}
