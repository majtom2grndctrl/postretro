// The action prompt as owner-private authority metadata on the local-pawn record.
// See: context/lib/networking.md §Version gates

use std::collections::HashMap;

use crate::wire::{RawEntityRecord, WireActionPrompt};

use super::encode::ClientReplicationState;
use super::owner_delivery::is_own_pawn;
use super::{EntityState, ServerReplication};

impl ServerReplication {
    /// Refresh what each recipient's presses would do, keyed by owner client id.
    /// Like the assist facts they mint no baseline, so a change sends nothing to
    /// any other recipient. A client absent from `prompts` has no prompt, and is
    /// told so.
    pub fn ingest_action_prompts(&mut self, prompts: HashMap<u64, WireActionPrompt>) {
        self.action_prompts = prompts;
    }
}

/// Whether `client`'s own movement pawn must be resent at its held baseline
/// because the client may not hold its current prompt, a cleared one included.
pub(super) fn own_action_prompt_changed(
    current: Option<&WireActionPrompt>,
    client: &ClientReplicationState,
    entity: &EntityState,
    client_id: u64,
) -> bool {
    is_own_pawn(entity, client_id) && !client.action_prompt.holds(current)
}

/// Set the current prompt on every local-pawn record of this snapshot and
/// remember it against its sequence.
pub(super) fn stamp_action_prompt(
    current: Option<&WireActionPrompt>,
    client: &mut ClientReplicationState,
    records: &mut [RawEntityRecord],
    sequence: u32,
) {
    let mut stamped = false;
    for record in records.iter_mut().filter(|record| record.local_player) {
        record.action_prompt = current.copied();
        stamped = true;
    }
    if stamped {
        client.action_prompt.record_sent(sequence, current);
    }
}

#[cfg(test)]
#[path = "action_prompts_tests.rs"]
mod tests;
