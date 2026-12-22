//! A residency mirror a growth's sizing reads on the stream thread while the
//! pool holds still: the allocators, node slots and storage references.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Growth)
//!
//! Sharing one with the sizing job is a pointer copy, so the frame thread
//! hands the stream thread the live mirror without copying a byte of it.
//! Nothing may change it while the job holds its share: the hold is that
//! promise. Writing through a shared mirror is a contract violation, caught
//! in test builds; elsewhere it copies the mirror first and logs once, so a
//! violation costs time, never a wrong size.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Held<T>(Arc<T>);

impl<T> Held<T> {
    pub(super) fn new(value: T) -> Self {
        Self(Arc::new(value))
    }

    /// A read-only share for the sizing job: the frame thread writes this
    /// mirror again only once the job has dropped it.
    pub(super) fn share(&self) -> Arc<T> {
        Arc::clone(&self.0)
    }
}

impl<T> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

static WRITE_WHILE_HELD_WARNED: AtomicBool = AtomicBool::new(false);

impl<T: Clone> DerefMut for Held<T> {
    fn deref_mut(&mut self) -> &mut T {
        if Arc::get_mut(&mut self.0).is_none() {
            debug_assert!(
                false,
                "an SH residency mirror changed while a growth's sizing held it"
            );
            if !WRITE_WHILE_HELD_WARNED.swap(true, Ordering::Relaxed) {
                log::error!(
                    "[SH streaming] a residency mirror changed while a growth's sizing held \
                     it; copied first"
                );
            }
        }
        Arc::make_mut(&mut self.0)
    }
}

/// A deep copy: a test's snapshot never shares with the live mirror.
impl<T: Clone> Clone for Held<T> {
    fn clone(&self) -> Self {
        Self::new((*self.0).clone())
    }
}

impl<T: PartialEq> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        *self.0 == *other.0
    }
}

impl<T: PartialEq> PartialEq<T> for Held<T> {
    fn eq(&self, other: &T) -> bool {
        *self.0 == *other
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Held<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
