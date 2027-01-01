//! Test-only per-thread counts of streaming upload work, inside a streaming
//! scope: payload bytes read, bytes staged, staging buffers created, copies
//! and span fills recorded, encoders finished, slices built. The SH drain
//! opens a scope on the frame thread and the stream thread one per build, so a
//! test proves which thread did the byte work.
//! See: context/lib/testing_guide.md §Resource bounds

use std::cell::Cell;

/// One thread's counted streaming work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StreamWork {
    /// Payload tile-body bytes parsed out of a decoded chunk.
    pub(crate) payload_bytes_read: u64,
    pub(crate) staged_bytes: u64,
    pub(crate) buffers_created: u64,
    pub(crate) copies_recorded: u64,
    /// Span-fill dispatches recorded (each also counts its list's copy).
    pub(crate) dispatches_recorded: u64,
    pub(crate) encoders_finished: u64,
    /// Slices recorded, each in one encoder or more.
    pub(crate) slices_built: u64,
}

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static SUSPENDED: Cell<u32> = const { Cell::new(0) };
    static WORK: Cell<StreamWork> = const { Cell::new(StreamWork {
        payload_bytes_read: 0,
        staged_bytes: 0,
        buffers_created: 0,
        copies_recorded: 0,
        dispatches_recorded: 0,
        encoders_finished: 0,
        slices_built: 0,
    }) };
}

/// Counts this thread's work until dropped. Scopes nest.
pub(crate) struct Scope(());

impl Drop for Scope {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

/// Open a streaming scope on this thread.
pub(crate) fn scope() -> Scope {
    DEPTH.with(|depth| depth.set(depth.get() + 1));
    Scope(())
}

/// Stops counting until dropped: frame work inside a streaming scope (the
/// per-frame batch the queue flushes, the mover-driven texels).
pub(crate) struct Suspended(());

impl Drop for Suspended {
    fn drop(&mut self) {
        SUSPENDED.with(|suspended| suspended.set(suspended.get() - 1));
    }
}

pub(crate) fn suspend() -> Suspended {
    SUSPENDED.with(|suspended| suspended.set(suspended.get() + 1));
    Suspended(())
}

fn counting() -> bool {
    DEPTH.with(Cell::get) > 0 && SUSPENDED.with(Cell::get) == 0
}

fn add(update: impl FnOnce(&mut StreamWork)) {
    if counting() {
        WORK.with(|work| {
            let mut value = work.get();
            update(&mut value);
            work.set(value);
        });
    }
}

pub(crate) fn read(bytes: u64) {
    add(|work| work.payload_bytes_read += bytes);
}

pub(crate) fn staged(bytes: u64) {
    add(|work| work.staged_bytes += bytes);
}

pub(crate) fn created() {
    add(|work| work.buffers_created += 1);
}

pub(crate) fn recorded(copies: u64) {
    add(|work| work.copies_recorded += copies);
}

pub(crate) fn dispatched() {
    add(|work| work.dispatches_recorded += 1);
}

pub(crate) fn finished() {
    add(|work| work.encoders_finished += 1);
}

pub(crate) fn built() {
    add(|work| work.slices_built += 1);
}

/// This thread's counts, zeroed.
pub(crate) fn take() -> StreamWork {
    WORK.with(|work| work.replace(StreamWork::default()))
}
