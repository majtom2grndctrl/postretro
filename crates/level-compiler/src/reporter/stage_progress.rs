//! Display-only progress counters for one quantifiable stage.
//! See: `context/lib/build_pipeline.md`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Shared, display-only progress state for one quantifiable stage.
///
/// Publication is tracked separately from the value, so a late-published zero
/// means a present stage completed without work rather than indeterminate.
#[derive(Clone, Debug)]
pub struct StageProgress {
    completed: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    total_published: Arc<AtomicBool>,
}

impl StageProgress {
    pub fn indeterminate() -> Self {
        Self {
            completed: Arc::new(AtomicUsize::new(0)),
            total: Arc::new(AtomicUsize::new(0)),
            total_published: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn with_total(total: usize) -> Self {
        let progress = Self::indeterminate();
        progress.publish_total(total);
        progress
    }

    pub fn completed_handle(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.completed)
    }

    pub fn total_handle(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.total)
    }

    pub fn total_published_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.total_published)
    }

    pub fn publish_total(&self, total: usize) {
        self.total.store(total, Ordering::Release);
        self.total_published.store(true, Ordering::Release);
    }

    pub fn completed(&self) -> usize {
        self.completed.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> Option<usize> {
        if self.total_published.load(Ordering::Acquire) {
            Some(self.total.load(Ordering::Acquire))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_supports_late_total_publication() {
        let progress = StageProgress::indeterminate();
        assert_eq!(progress.total(), None);
        progress.completed_handle().store(3, Ordering::Relaxed);
        progress.publish_total(8);
        assert_eq!(progress.completed(), 3);
        assert_eq!(progress.total(), Some(8));
    }

    #[test]
    fn progress_distinguishes_published_zero_from_indeterminate() {
        let progress = StageProgress::indeterminate();
        assert_eq!(progress.total(), None);
        progress.publish_total(0);
        assert_eq!(progress.total(), Some(0));
    }
}
