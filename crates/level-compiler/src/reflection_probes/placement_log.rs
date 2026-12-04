// Reflection-probe placement warnings, logged as placement finds them and kept, so a placement memo hit replays a cold build's text.
// See: context/lib/build_pipeline.md §Build Cache

use std::sync::Mutex;

/// One placement warning as it was logged: its record's target (the module
/// that found it) and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlacementWarning {
    pub(crate) target: String,
    pub(crate) message: String,
}

/// Every warning one placement logs, in order. Placement warns only on its
/// caller's thread; the lock lets the scene that carries it cross into the
/// box fits' workers, which never warn.
#[derive(Debug, Default)]
pub(crate) struct PlacementLog {
    warnings: Mutex<Vec<PlacementWarning>>,
}

impl PlacementLog {
    /// Log `message` at warn under `target`, and keep it.
    pub(crate) fn warn(&self, target: &str, message: String) {
        log::warn!(target: target, "{message}");
        self.warnings
            .lock()
            .expect("placement warnings are only pushed, never held across a panic")
            .push(PlacementWarning {
                target: target.to_owned(),
                message,
            });
    }

    pub(crate) fn into_warnings(self) -> Vec<PlacementWarning> {
        self.warnings
            .into_inner()
            .expect("placement warnings are only pushed, never held across a panic")
    }
}

/// Log `warnings` again, each under its own target, as the placement that
/// found them did.
pub(crate) fn replay(warnings: &[PlacementWarning]) {
    for warning in warnings {
        log::warn!(target: &warning.target, "{}", warning.message);
    }
}

/// `log.warn` under this module's path, with `format!` arguments.
macro_rules! placement_warn {
    ($log:expr, $($arg:tt)+) => {
        $log.warn(module_path!(), format!($($arg)+))
    };
}
pub(crate) use placement_warn;
