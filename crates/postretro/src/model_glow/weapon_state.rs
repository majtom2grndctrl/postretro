// What a holder's weapon is doing, as its glow reads it: the one place that
// knows whether this machine runs the simulation.
// See: context/lib/networking.md · context/lib/rendering_pipeline.md §7.8, §9

use postretro_ai::AiRuntime;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;
use postretro_render_cpu::model_glow::{WeaponGlowReading, WeaponHeatReading};
use postretro_sim::weapon::held_charge;
use postretro_sim::weapon::{ReplicatedWeaponProjection, SlotSample};

use crate::netcode::{self, NetEndpoint};

/// Answers "what are this holder's heat, charge and cell for this weapon?"
///
/// - A machine that runs the simulation answers for every holder. A pawn's
///   weapons are inventory entities; an NPC's live in the AI runtime.
/// - A connected client answers for its own pawn alone: heat and cell from the
///   host's owner-private samples, charge from its own prediction.
///
/// A value it cannot answer is absent, and the glow shows rest.
pub(crate) struct WeaponStates<'a> {
    registry: &'a EntityRegistry,
    /// The local activation whose charge the HUD has already cleared.
    suppressed: Option<(EntityId, ActivationToken)>,
    source: Source<'a>,
}

enum Source<'a> {
    Simulation(&'a AiRuntime),
    Client(ReplicatedWeaponProjection),
}

impl<'a> WeaponStates<'a> {
    pub(crate) fn new(
        registry: &'a EntityRegistry,
        endpoint: Option<&NetEndpoint>,
        ai: &'a AiRuntime,
        suppressed: Option<(EntityId, ActivationToken)>,
    ) -> Self {
        match endpoint {
            Some(NetEndpoint::Client { .. }) => Self::for_client(
                registry,
                netcode::client_weapon_projection(endpoint),
                suppressed,
            ),
            _ => Self::for_simulation(registry, ai, suppressed),
        }
    }

    pub(super) fn for_simulation(
        registry: &'a EntityRegistry,
        ai: &'a AiRuntime,
        suppressed: Option<(EntityId, ActivationToken)>,
    ) -> Self {
        Self {
            registry,
            suppressed,
            source: Source::Simulation(ai),
        }
    }

    pub(super) fn for_client(
        registry: &'a EntityRegistry,
        projection: ReplicatedWeaponProjection,
        suppressed: Option<(EntityId, ActivationToken)>,
    ) -> Self {
        Self {
            registry,
            suppressed,
            source: Source::Client(projection),
        }
    }

    /// `holder`'s heat, charge and cell for the weapon named `weapon`, in hand
    /// or not. A resource the weapon does not run is absent. Two weapons of one
    /// name share a reading: that of the one in hand, else of the first carried.
    pub(crate) fn reading(&self, holder: EntityId, weapon: &str) -> WeaponGlowReading {
        match &self.source {
            Source::Simulation(ai) => match self.carried(holder, weapon) {
                Some(carried) => WeaponGlowReading {
                    charge: self.pawn_charge(holder, &carried),
                    ..resources(carried.component)
                },
                None => ai
                    .weapon(holder, weapon)
                    .map(|component| WeaponGlowReading {
                        charge: held_charge::held_charge(component).map(|(_, fraction)| fraction),
                        ..resources(component)
                    })
                    .unwrap_or_default(),
            },
            Source::Client(host) => {
                if self.registry.local_player_movement_pawn() != Some(holder) {
                    return WeaponGlowReading::default();
                }
                let Some(carried) = self.carried(holder, weapon) else {
                    return WeaponGlowReading::default();
                };
                WeaponGlowReading {
                    charge: self.pawn_charge(holder, &carried),
                    ..projected(host, carried.slot)
                }
            }
        }
    }

    /// The weapon of that name in `holder`'s inventory, the one in hand first.
    fn carried(&self, holder: EntityId, weapon: &str) -> Option<Carried<'a>> {
        let inventory = self.registry.get_component::<Inventory>(holder).ok()?;
        let at = |slot: usize| {
            let id = inventory.wieldables.get(slot).copied().flatten()?;
            let component = self.registry.get_component::<WeaponComponent>(id).ok()?;
            (&*component.descriptor_identity == weapon).then_some(Carried {
                inventory,
                slot,
                id,
                component,
            })
        };
        at(inventory.active_slot).or_else(|| (0..inventory.wieldables.len()).find_map(at))
    }

    /// The HUD's held fraction, clearing when it does. Only the weapon in hand
    /// can hold a charge.
    fn pawn_charge(&self, pawn: EntityId, carried: &Carried<'_>) -> Option<f32> {
        if carried.inventory.active_slot != carried.slot {
            return None;
        }
        held_charge::pawn_held_charge(self.registry, pawn, carried.inventory, carried.component)
            .filter(|(token, _)| !held_charge::is_suppressed(self.suppressed, carried.id, *token))
            .map(|(_, fraction)| fraction)
    }
}

struct Carried<'a> {
    inventory: &'a Inventory,
    slot: usize,
    id: EntityId,
    component: &'a WeaponComponent,
}

/// A simulated weapon's heat and cell.
fn resources(weapon: &WeaponComponent) -> WeaponGlowReading {
    WeaponGlowReading {
        heat: weapon.heat.as_ref().map(|heat| WeaponHeatReading {
            fraction: heat.heat / heat.effective().overheat_at,
            overheated: heat.overheated,
        }),
        cell: weapon
            .cell
            .as_ref()
            .map(|cell| cell.charge / cell.effective().capacity),
        charge: None,
    }
}

/// The host's heat and cell samples for the wieldable slot `slot`. Samples
/// arrive per value, not together, and trail a switch by a round trip, so one
/// that names another slot answers nothing.
fn projected(host: &ReplicatedWeaponProjection, slot: usize) -> WeaponGlowReading {
    fn at<T: Copy>(sample: Option<SlotSample<T>>, slot: usize) -> Option<T> {
        sample
            .filter(|sample| sample.slot == slot)
            .map(|sample| sample.value)
    }
    let fraction = |value: Option<SlotSample<Option<f32>>>,
                    whole: Option<SlotSample<Option<f32>>>| {
        Some(at(value, slot)?? / at(whole, slot)??)
    };
    WeaponGlowReading {
        heat: fraction(host.heat, host.overheat_at).map(|fraction| WeaponHeatReading {
            fraction,
            overheated: at(host.overheated, slot) == Some(true),
        }),
        cell: fraction(host.cell, host.cell_capacity),
        charge: None,
    }
}

#[cfg(test)]
#[path = "weapon_state_tests.rs"]
mod tests;
