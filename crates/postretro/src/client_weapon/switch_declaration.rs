// What a client's switch declaration tells the host, from the switch itself.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)

use crate::netcode;
use crate::sim::{AcceptedSwitch, EquipDurations};
use postretro_net::wire::SwitchDeclarationKind;

/// One declaration as this client makes it, before the endpoint numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SwitchDeclaration {
    pub(crate) slot: u8,
    /// Slot a refusal restores.
    pub(crate) rollback_slot: usize,
    pub(crate) kind: SwitchDeclarationKind,
    pub(crate) durations: EquipDurations,
}

impl SwitchDeclaration {
    /// Declares a switch the equip pass accepted, for the durations that pass
    /// latched. The weapons cannot answer for them: a lower that ended on its
    /// press tick has already cleared its timer, and tuning can change.
    /// `None` for a slot no wire slot names.
    pub(crate) fn accepted(switch: AcceptedSwitch) -> Option<Self> {
        Some(Self {
            slot: u8::try_from(switch.target).ok()?,
            rollback_slot: switch.origin,
            kind: SwitchDeclarationKind::Switch,
            durations: switch.durations,
        })
    }

    /// Re-declares the slot already in hand. It rolls back to itself and starts
    /// no lower or raise, so it has no durations to declare.
    pub(crate) fn resync(slot: usize) -> Option<Self> {
        Some(Self {
            slot: u8::try_from(slot).ok()?,
            rollback_slot: slot,
            kind: SwitchDeclarationKind::Resync,
            durations: EquipDurations::default(),
        })
    }

    /// Returns the id the host answers it by, if it went out.
    pub(crate) fn send(
        self,
        endpoint: &mut netcode::NetEndpoint,
        client_tick: u32,
        rollback_last_weapon_slot: Option<usize>,
    ) -> Option<u32> {
        endpoint.send_client_switch_declaration(
            self.slot,
            client_tick,
            self.rollback_slot,
            rollback_last_weapon_slot,
            self.kind,
            self.durations,
        )
    }
}
