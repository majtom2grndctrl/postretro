// Test-only ordered markers the SH stage boundaries leave on the compiling thread, and a hook that hears them.
// See: context/lib/testing_guide.md §3 (Resource bounds)

use std::cell::RefCell;

pub(crate) const PATCH_CACHE_DROPPED: &str = "surface radiance patch cache dropped";
pub(crate) const MOVER_BOUNCE_DONE: &str = "mover probe channel bounce done";
/// The SH base stage is about to open its ray records and run the later
/// bounces.
pub(crate) const LATER_BOUNCES_START: &str = "SH base later bounces start";
/// The later bounces have returned; the probe gather has not begun.
pub(crate) const LATER_BOUNCES_DONE: &str = "SH base later bounces done";

type Hook = Box<dyn FnMut(&str)>;

thread_local! {
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

pub(crate) fn record(event: impl Into<String>) {
    let event = event.into();
    // Taken out while it runs, so a hook may record events itself.
    if let Some(mut hook) = HOOK.with(|hook| hook.borrow_mut().take()) {
        hook(&event);
        HOOK.with(|slot| *slot.borrow_mut() = Some(hook));
    }
    EVENTS.with(|events| events.borrow_mut().push(event));
}

/// Run `work` with `hook` hearing every event this thread records, at
/// the moment it is recorded.
pub(crate) fn with_hook<R>(hook: impl FnMut(&str) + 'static, work: impl FnOnce() -> R) -> R {
    HOOK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    let result = work();
    HOOK.with(|slot| slot.borrow_mut().take());
    result
}

pub(crate) fn take() -> Vec<String> {
    EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}
