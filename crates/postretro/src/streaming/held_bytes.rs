//! Bytes charged to a route's ledger, returned when their holder drops.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::sync::Arc;

/// A ledger that takes back bytes charged to it. Called while dropping, so
/// it must not panic.
pub(crate) trait ByteLedger: Send + Sync {
    fn take_back(&self, bytes: u64);
}

/// A charge that travels with the payload it covers. Whoever drops the
/// payload last returns the charge, so a completion left in the queue of a
/// session that is gone still leaves its ledger exact.
#[derive(Default)]
pub(crate) struct HeldBytes {
    bytes: u64,
    ledger: Option<Arc<dyn ByteLedger>>,
}

impl HeldBytes {
    /// `bytes` the caller has already charged to `ledger`.
    pub(crate) fn charged(ledger: Arc<dyn ByteLedger>, bytes: u64) -> Self {
        Self {
            bytes,
            ledger: Some(ledger),
        }
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Returns the charge now.
    pub(crate) fn release(&mut self) {
        let bytes = std::mem::take(&mut self.bytes);
        if bytes != 0
            && let Some(ledger) = self.ledger.take()
        {
            ledger.take_back(bytes);
        }
    }
}

impl Drop for HeldBytes {
    fn drop(&mut self) {
        self.release();
    }
}

impl std::fmt::Debug for HeldBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HeldBytes").field(&self.bytes).finish()
    }
}
