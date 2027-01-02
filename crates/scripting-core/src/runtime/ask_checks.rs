// Load checks of what a mod's players may ask for: every button, dialog commit
// and `fire` that names a transaction or a player request, and every `requested`.
// See: context/lib/items.md §5

use crate::data_descriptors::{PlayerEventDescriptor, PlayerEventTrigger, RegisteredUiTree};
use crate::data_registry::ScopedReaction;
use crate::ui::press_rules::{button_sources, commit_sources, fired_asks};
use postretro_foundation::asks::AskVocabulary;

/// A manifest's buttons, reactions and player events, and what it registers for
/// them to name.
pub(crate) struct IncomingAsks<'a> {
    pub(crate) registered: AskVocabulary<'a>,
    pub(crate) trees: &'a [RegisteredUiTree],
    pub(crate) reactions: &'a [ScopedReaction],
    pub(crate) player_events: &'a [PlayerEventDescriptor],
}

impl IncomingAsks<'_> {
    /// Check every reference, naming what holds the failing one.
    pub(crate) fn check(&self) -> Result<(), String> {
        let trees = self.trees.iter();
        let buttons = trees
            .flat_map(|registered| button_sources(&registered.name, &registered.tree))
            .map(|source| ("onPress", source));
        let commits = commit_sources(self.reactions.iter().map(|scoped| &scoped.reaction))
            .into_iter()
            .map(|source| ("onCommit", source));
        for (key, source) in buttons.chain(commits) {
            if let Some(ask) = source.target.ask() {
                self.registered
                    .check(key, ask)
                    .map_err(|reason| format!("{}: {reason}", source.control))?;
            }
        }
        for (index, scoped) in self.reactions.iter().enumerate() {
            for (position, ask) in fired_asks(&scoped.reaction) {
                let path = format!("reactions[{index}].steps[{position}].args.ask");
                self.registered.check(&path, &ask)?;
            }
        }
        for event in self.player_events {
            if let PlayerEventTrigger::Requested { request, .. } = &event.trigger {
                let path = format!("playerEvents[{}].request", event.authored_index);
                self.registered.requests.check_name(&path, request)?;
            }
        }
        Ok(())
    }
}
