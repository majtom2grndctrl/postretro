// `at: on.emitter`: where the event that fired a reaction happened.
// See: context/lib/scripting.md §10.4, §12

use std::cell::RefCell;
use std::collections::HashSet;

use postretro_entities::{EMITTER_AT_TOKEN, Emitter, SystemCommandQueue};
use postretro_scripting_core::reaction_registry::ReactionError;

/// Reads a reaction's `at`, and remembers what it has warned about: one warning
/// for each source that publishes no emitter and each thing asked for there.
#[derive(Default)]
pub(super) struct EventEmitters {
    warned: RefCell<HashSet<(String, String)>>,
}

impl EventEmitters {
    /// The emitter `primitive` presents `subject` at. `None`, warned about once,
    /// when the firing source publishes none: the step is skipped, never run
    /// somewhere else.
    pub(super) fn resolve(
        &self,
        primitive: &str,
        subject: &str,
        at: &str,
        queue: &SystemCommandQueue,
    ) -> Result<Option<Emitter>, ReactionError> {
        if at != EMITTER_AT_TOKEN {
            return Err(ReactionError::InvalidArgument {
                reason: format!("{primitive}: `at` must be `on.emitter`, got `{at}`"),
            });
        }
        let context = queue.fire_context();
        if context.emitter.is_none()
            && self
                .warned
                .borrow_mut()
                .insert((context.source.clone(), subject.to_owned()))
        {
            // Trigger residuals carry their trigger source; this fallback
            // labels other contexts with no source.
            let source = if context.source.is_empty() {
                "an unnamed source".to_string()
            } else {
                format!("source `{}`", context.source)
            };
            log::warn!(
                "[Scripting] {primitive} `{subject}` reads `on.emitter`, but {source} publishes no emitter; skipping"
            );
        }
        Ok(context.emitter)
    }
}
