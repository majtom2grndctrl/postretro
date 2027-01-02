// What a holder's weapon is doing, as its glow reads it: the one place that
// knows whether this machine runs the simulation.
// See: context/lib/networking.md · context/lib/rendering_pipeline.md §7.8, §9

use postretro_ai::AiWeaponControllers;
use postretro_entities::components::inventory::{Inventory, QUICK_MELEE_SLOT};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{AmmoReserve, EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;
use postretro_render_cpu::model_glow::WeaponHeatReading;
use postretro_sim::weapon::held_charge;
use postretro_sim::weapon::{ReplicatedWeaponProjection, SlotSample};

use super::slot_samples::SlotSamples;
use crate::netcode::{self, NetEndpoint};

/// Answers "what are this holder's heat, charge and ammo for this weapon?"
///
/// - A machine that runs the simulation answers for every holder. A pawn's
///   weapons are inventory entities; an NPC's are the AI's to hold.
/// - A connected client answers for its own pawn alone: heat and ammo from the
///   host's owner-private samples, charge from its own prediction.
///
/// A value it cannot answer is unanswered, not absent (`WeaponAnswer`).
pub(crate) struct WeaponStates<'a> {
    registry: &'a EntityRegistry,
    /// The local activation whose charge the HUD has already cleared.
    suppressed: Option<(EntityId, ActivationToken)>,
    source: Source<'a>,
}

/// What this machine can say of one weapon now. Heat and ammo are `None` where
/// it cannot say, and `Some(None)` where the weapon does not run the resource.
/// Charge needs no such difference: it is held or it is not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WeaponAnswer {
    pub(super) heat: Option<Option<WeaponHeatReading>>,
    pub(super) charge: Option<f32>,
    pub(super) ammo: Option<Option<f32>>,
}

enum Source<'a> {
    Simulation(&'a AiWeaponControllers),
    Client(ReplicatedWeaponProjection),
}

impl<'a> WeaponStates<'a> {
    pub(crate) fn new(
        registry: &'a EntityRegistry,
        endpoint: Option<&NetEndpoint>,
        npc_weapons: &'a AiWeaponControllers,
        suppressed: Option<(EntityId, ActivationToken)>,
    ) -> Self {
        match endpoint {
            Some(NetEndpoint::Client { .. }) => Self::for_client(
                registry,
                netcode::client_weapon_projection(endpoint),
                suppressed,
            ),
            _ => Self::for_simulation(registry, npc_weapons, suppressed),
        }
    }

    pub(super) fn for_simulation(
        registry: &'a EntityRegistry,
        npc_weapons: &'a AiWeaponControllers,
        suppressed: Option<(EntityId, ActivationToken)>,
    ) -> Self {
        Self {
            registry,
            suppressed,
            source: Source::Simulation(npc_weapons),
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

    /// Without the host's samples of a weapon that has left its slot.
    pub(super) fn without_outdated(mut self, slots: &mut SlotSamples) -> Self {
        if let Source::Client(host) = &mut self.source {
            slots.drop_outdated(self.registry, host);
        }
        self
    }

    /// `holder`'s heat, charge and ammo for the weapon named `weapon`, in hand
    /// or not. Two weapons of one name share an answer: that of the one in hand,
    /// else of the first carried.
    pub(super) fn answer(&self, holder: EntityId, weapon: &str) -> WeaponAnswer {
        match &self.source {
            Source::Simulation(npc_weapons) => match self.carried(holder, weapon) {
                Some(carried) => WeaponAnswer {
                    charge: self.pawn_charge(holder, &carried),
                    ..resources(self.registry, holder, carried.component)
                },
                None => npc_weapons
                    .weapon(holder, weapon)
                    .map(|component| WeaponAnswer {
                        charge: held_charge::held_charge(component).map(|(_, fraction)| fraction),
                        ..resources(self.registry, holder, component)
                    })
                    .unwrap_or_default(),
            },
            Source::Client(host) => {
                if self.registry.local_player_movement_pawn() != Some(holder) {
                    return WeaponAnswer::default();
                }
                let Some(carried) = self.carried(holder, weapon) else {
                    return WeaponAnswer::default();
                };
                WeaponAnswer {
                    charge: self.pawn_charge(holder, &carried),
                    ..projected(host, carried.slot, carried.component)
                }
            }
        }
    }

    /// The weapon of that name in `holder`'s inventory, the one in hand first and the
    /// quick-melee ones last.
    fn carried(&self, holder: EntityId, weapon: &str) -> Option<Carried<'a>> {
        let inventory = self.registry.get_component::<Inventory>(holder).ok()?;
        let named = |(slot, id): (usize, EntityId)| {
            let component = self.registry.get_component::<WeaponComponent>(id).ok()?;
            (&*component.descriptor_identity == weapon).then_some(Carried {
                inventory,
                slot,
                id,
                component,
            })
        };
        let hand = inventory
            .active_wieldable()
            .map(|id| (inventory.active_slot, id));
        hand.into_iter().chain(inventory.carried()).find_map(named)
    }

    /// The HUD's held fraction, clearing when it does. Only the weapon in hand's
    /// and a quick-melee one's count.
    fn pawn_charge(&self, pawn: EntityId, carried: &Carried<'_>) -> Option<f32> {
        if ![carried.inventory.active_slot, QUICK_MELEE_SLOT].contains(&carried.slot) {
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

/// A simulated weapon's heat and ammo fraction.
fn resources(
    registry: &EntityRegistry,
    holder: EntityId,
    weapon: &WeaponComponent,
) -> WeaponAnswer {
    let ammo = match weapon.effective().ammo {
        Some(ammo_cfg) => match ammo_cfg.capacity {
            Some(capacity) => Some(Some(if capacity > 0 {
                weapon.magazine as f32 / capacity as f32
            } else {
                0.0
            })),
            None => match registry.get_component::<AmmoReserve>(holder).ok() {
                Some(reserve) => {
                    let count = reserve.available(ammo_cfg.ammo_type) as f32;
                    let max = reserve.max_for(ammo_cfg.ammo_type).unwrap_or_else(|| {
                        registry
                            .resources()
                            .resolved_literal_max(ammo_cfg.ammo_type)
                    }) as f32;
                    Some(Some(if max > 0.0 { count / max } else { 0.0 }))
                }
                None => None,
            },
        },
        None => Some(None),
    };
    WeaponAnswer {
        heat: Some(weapon.heat.as_ref().map(|heat| WeaponHeatReading {
            fraction: heat.heat / heat.effective().overheat_at,
            overheated: heat.overheated,
        })),
        ammo,
        charge: None,
    }
}

/// The host's heat and ammo samples for the wieldable slot `slot`. Samples
/// arrive per value, not together, and trail a switch by a round trip, so one
/// that names another slot answers nothing. Heat needs its latch too: answered
/// without it, an overheated weapon would read as cooled for a frame.
fn projected(
    host: &ReplicatedWeaponProjection,
    slot: usize,
    weapon: &WeaponComponent,
) -> WeaponAnswer {
    fn at<T: Copy>(sample: Option<SlotSample<T>>, slot: usize) -> Option<T> {
        sample
            .filter(|sample| sample.slot == slot)
            .map(|sample| sample.value)
    }
    let fraction = |value: Option<SlotSample<Option<f32>>>,
                    whole: Option<SlotSample<Option<f32>>>| {
        let (value, whole) = (at(value, slot)?, at(whole, slot)?);
        Some(value.zip(whole).map(
            |(value, whole)| {
                if whole > 0.0 { value / whole } else { 0.0 }
            },
        ))
    };
    let heat = fraction(host.heat, host.overheat_at).zip(at(host.overheated, slot));
    let ammo = match weapon.effective().ammo {
        Some(ammo_cfg) => match ammo_cfg.capacity {
            Some(capacity) => at(host.magazine, slot).map(|mag| {
                mag.map(|m| {
                    if capacity > 0 {
                        m / capacity as f32
                    } else {
                        0.0
                    }
                })
            }),
            None => fraction(host.reserve, host.reserve_max),
        },
        None => at(host.magazine, slot)
            .filter(Option::is_none)
            .or_else(|| at(host.reserve, slot).filter(Option::is_none))
            .map(|_| None),
    };
    WeaponAnswer {
        heat: heat.map(|(fraction, overheated)| {
            fraction.map(|fraction| WeaponHeatReading {
                fraction,
                overheated,
            })
        }),
        ammo,
        charge: None,
    }
}

#[cfg(test)]
#[path = "weapon_state_tests.rs"]
mod tests;
