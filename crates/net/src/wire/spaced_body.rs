// The space an entity takes up: players and living NPCs keep a minimum distance.
// See: context/lib/networking.md §Snapshot apply ordering (Space taken up)

use super::{ComponentPayload, RawEntityRecord, ValidationError};
use bitcode::{Decode, Encode};

/// The body an entity takes up space with, centred on its replicated pose. The
/// host sends the size because a client holds no agent for a replicated NPC and
/// its own copy of a remote player's capsule may differ.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
pub struct WireSpacedBody {
    /// Host order among bodies: when two share a spot it decides which way each
    /// leaves. Opaque; only comparing two of them means anything. Network ids are
    /// allotted at replication, so their order differs from the host's.
    pub order: u32,
    /// The collision capsule's radius.
    pub radius: f32,
    /// How far the head and chest reach from the centre; at least `radius`.
    pub reach: f32,
    /// Centre to end cap tip.
    pub half_extent: f32,
    /// A player; otherwise an NPC.
    pub player: bool,
}

impl RawEntityRecord {
    pub(super) fn validate_spaced_body(
        &self,
        components: &[ComponentPayload],
    ) -> Result<Option<WireSpacedBody>, ValidationError> {
        let Some(body) = self.takes_up_space else {
            return Ok(None);
        };
        let sized = |length: f32| length.is_finite() && length > 0.0;
        let placed = components
            .iter()
            .any(|payload| matches!(payload, ComponentPayload::Transform(_)));
        if placed
            && sized(body.radius)
            && sized(body.reach)
            && body.reach >= body.radius
            && sized(body.half_extent)
        {
            Ok(Some(body))
        } else {
            Err(ValidationError::InvalidSpacedBody)
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::wire) const BODY: WireSpacedBody = WireSpacedBody {
        order: 7,
        radius: 0.35,
        reach: 0.75,
        half_extent: 0.9,
        player: false,
    };
}
