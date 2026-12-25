// Where an encode's text time goes, for the checkpoint measurement. Outside
// tests a probe is empty and marking it does nothing.
// See: context/lib/ui.md §5

/// The CPU stages of an encode's text, in order.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::ui) enum Stage {
    /// Compare spans with their keys and shape the changed ones.
    Shape,
    /// Walk shaped letters, find the new ones and hand them to the worker.
    Gather,
    /// glyphon's prepare.
    Prepare,
    /// Draw the letters the worker did not.
    Join,
    /// Take atlas tiles and write shadow instances.
    Place,
    /// Copy coverage into scratch pages.
    Pages,
    /// Write the build's buffers and record its passes.
    Record,
}

#[cfg(not(test))]
#[derive(Default)]
pub(in crate::render::ui) struct Probe {}

#[cfg(not(test))]
impl Probe {
    #[inline(always)]
    pub(in crate::render::ui) fn restart(&mut self) {}

    #[inline(always)]
    pub(in crate::render::ui) fn mark(&mut self, _: Stage) {}
}

#[cfg(test)]
pub(in crate::render::ui) use self::measured::Probe;

#[cfg(test)]
mod measured {
    use std::time::{Duration, Instant};

    use super::Stage;

    #[derive(Default)]
    pub(in crate::render::ui) struct Probe {
        last: Option<Instant>,
        spent: [Duration; Stage::Record as usize + 1],
    }

    impl Probe {
        pub(in crate::render::ui) fn restart(&mut self) {
            self.spent = Default::default();
            self.last = Some(Instant::now());
        }

        /// Charge the time since the last mark to `stage`.
        pub(in crate::render::ui) fn mark(&mut self, stage: Stage) {
            let now = Instant::now();
            if let Some(last) = self.last.replace(now) {
                self.spent[stage as usize] += now - last;
            }
        }

        pub(in crate::render::ui) fn spent(&self, stage: Stage) -> Duration {
            self.spent[stage as usize]
        }
    }
}
