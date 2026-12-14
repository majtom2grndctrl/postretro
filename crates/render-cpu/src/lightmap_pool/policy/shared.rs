// State the frame thread and the planning worker share: read in place on both, written only while unshared.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A model field a plan request lends the planning worker, by reference
/// count and never by copy. The frame thread reads it freely; a write while
/// the worker still holds it panics, so a write the worker could read is a
/// bug the first test that reaches it finds. While a plan is out the level
/// is held, and nothing on the frame thread writes either pool. The reopen
/// log is lent too, and is safe only because of that hold: a drain logs
/// into it only when its targets change, and a held drain changes none; a
/// reset, the one held drain that does, takes the log whole rather than
/// writing it.
#[derive(Debug)]
pub(super) struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    pub(super) fn new(value: T) -> Self {
        Self(Arc::new(value))
    }

    /// State a request lent, read in place by the worker's scratch model.
    pub(super) fn from_arc(lent: Arc<T>) -> Self {
        Self(lent)
    }

    pub(super) fn into_arc(self) -> Arc<T> {
        self.0
    }

    /// A reference for the worker's request.
    pub(super) fn lend(&self) -> Arc<T> {
        Arc::clone(&self.0)
    }

    /// Whether a request still holds this state.
    pub(super) fn is_lent(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }

    /// Put `value` in its place and return what it held, lent or not.
    pub(super) fn replace(&mut self, value: T) -> Arc<T> {
        std::mem::replace(&mut self.0, Arc::new(value))
    }

    /// Put back state [`replace`](Self::replace) returned.
    pub(super) fn restore(&mut self, previous: Arc<T>) -> Arc<T> {
        std::mem::replace(&mut self.0, previous)
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::get_mut(&mut self.0)
            .expect("the frame thread writes no state a plan request still reads")
    }
}
