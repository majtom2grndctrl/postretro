// Connected-client overheat cue, from the rising edge of the replicated
// owner-private overheat latch. Presentation only; it lags the host by one round trip.
// See: context/lib/audio.md §4 · context/lib/networking.md §Combat authority

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_sim::weapon::ReplicatedWeaponProjection;

/// What this client holds in the host wieldable slot the replicated latch
/// names: a weapon that runs heat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProjectedHeatWeapon {
    pub(crate) weapon: EntityId,
    /// Whether that slot is the client's own active slot.
    pub(crate) wielded: bool,
}

/// One frame's replicated heat state, as the tracker reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum OverheatReading {
    Sample(OverheatSample),
    /// Nothing is replicated yet, or the named slot holds no heat weapon,
    /// here or on the host.
    Absent,
    /// The heat values name different host slots. State records arrive per
    /// slot, not atomically, so such a frame is held rather than read.
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OverheatSample {
    pub(crate) weapon: EntityId,
    pub(crate) wielded: bool,
    /// `player.overheated`.
    pub(crate) overheated: bool,
}

impl OverheatReading {
    /// The active wieldable's heat, against what this client holds in its slot.
    fn in_hand(projection: &ReplicatedWeaponProjection, registry: &EntityRegistry) -> Self {
        Self::from_projection(projection, |slot| {
            let (inventory, weapon, component) = super::local_weapon_in_slot(registry, slot)?;
            component.heat?;
            Some(ProjectedHeatWeapon {
                weapon,
                wielded: inventory.active_slot == slot,
            })
        })
    }

    /// The heat of the quick-melee weapon its host speaks of. No switch puts one away,
    /// so it is always the client's own to hear, the gun that names it in hand or not.
    fn quick_melee(projection: &ReplicatedWeaponProjection, registry: &EntityRegistry) -> Self {
        let sample = projection.quick_melee.and_then(|quick| {
            let weapon =
                crate::client_weapon::local_quick_weapon_of_host(registry, quick.instance)?;
            let component = registry.get_component::<WeaponComponent>(weapon).ok()?;
            component.heat?;
            Some(OverheatSample {
                weapon,
                wielded: true,
                overheated: quick.overheated,
            })
        });
        sample.map_or(Self::Absent, Self::Sample)
    }

    /// Read the projection against the weapon its latch's host slot holds.
    /// The heat value, and the threshold once replicated, must describe that
    /// slot too.
    pub(crate) fn from_projection(
        projection: &ReplicatedWeaponProjection,
        weapon_at: impl FnOnce(usize) -> Option<ProjectedHeatWeapon>,
    ) -> Self {
        let Some(latch) = projection.overheated else {
            return Self::Absent;
        };
        let slot = latch.slot;
        let Some(projected) = weapon_at(slot) else {
            return Self::Absent;
        };
        let Some(heat) = projection.heat else {
            return Self::Absent;
        };
        if heat.slot != slot
            || projection
                .overheat_at
                .is_some_and(|overheat_at| overheat_at.slot != slot)
        {
            return Self::Mixed;
        }
        // The host names this slot's weapon heat-less.
        if heat.value.is_none() {
            return Self::Absent;
        }
        Self::Sample(OverheatSample {
            weapon: projected.weapon,
            wielded: projected.wielded,
            overheated: latch.value,
        })
    }
}

/// Turns successive replicated heat samples into the host's `overheat` cue:
/// the latch rising on the weapon the client wields. The host raises it on the
/// shot that crosses the threshold, and the latch holds until heat reaches 0,
/// so one rise is one overheat.
///
/// Samples follow the weapon the host projects. A change of projected weapon
/// resets the baseline without a cue, so a switch back to a weapon still
/// locked out reads as a held latch. A rise while the client wields another
/// slot plays nothing; its baseline still advances.
#[derive(Debug, Default)]
pub(crate) struct ClientOverheatEdge {
    previous: Option<OverheatSample>,
}

impl ClientOverheatEdge {
    /// Observe this frame's reading and return whether it completes an
    /// overheat. A mixed reading leaves the tracker as it was.
    pub(crate) fn observe_reading(&mut self, reading: OverheatReading) -> bool {
        match reading {
            OverheatReading::Sample(current) => {
                let previous = self.previous.replace(current);
                current.wielded
                    && current.overheated
                    && previous.is_some_and(|previous| {
                        previous.weapon == current.weapon && !previous.overheated
                    })
            }
            OverheatReading::Absent => {
                self.previous = None;
                false
            }
            OverheatReading::Mixed => false,
        }
    }
}

/// The overheat cues of a client's own weapons. A quick swing can overheat
/// while the weapon in hand is locked out, so each keeps its own baseline.
#[derive(Debug, Default)]
pub(crate) struct ClientOverheatEdges {
    in_hand: ClientOverheatEdge,
    quick_melee: ClientOverheatEdge,
}

impl ClientOverheatEdges {
    /// Observe this frame's projection and return the weapons that overheated.
    pub(crate) fn observe(
        &mut self,
        projection: &ReplicatedWeaponProjection,
        registry: &EntityRegistry,
    ) -> impl Iterator<Item = EntityId> + use<> {
        let rise = |edge: &mut ClientOverheatEdge, reading| {
            let rose = edge.observe_reading(reading);
            match reading {
                OverheatReading::Sample(sample) if rose => Some(sample.weapon),
                _ => None,
            }
        };
        [
            rise(
                &mut self.in_hand,
                OverheatReading::in_hand(projection, registry),
            ),
            rise(
                &mut self.quick_melee,
                OverheatReading::quick_melee(projection, registry),
            ),
        ]
        .into_iter()
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_sim::weapon::SlotSample;

    fn rifle() -> EntityId {
        EntityId::from_raw(1)
    }

    fn pistol() -> EntityId {
        EntityId::from_raw(2)
    }

    fn reading(weapon: EntityId, overheated: bool) -> OverheatReading {
        OverheatReading::Sample(OverheatSample {
            weapon,
            wielded: true,
            overheated,
        })
    }

    /// Feed each reading for two frames, as a frame loop between snapshots
    /// does, and count the cues.
    fn cues(readings: &[OverheatReading]) -> usize {
        let mut edge = ClientOverheatEdge::default();
        readings
            .iter()
            .flat_map(|reading| [*reading, *reading])
            .filter(|reading| edge.observe_reading(*reading))
            .count()
    }

    #[test]
    fn a_rising_latch_plays_one_overheat_cue() {
        assert_eq!(
            cues(&[
                reading(rifle(), false),
                reading(rifle(), true),
                reading(rifle(), true),
                reading(rifle(), false),
                reading(rifle(), true),
            ]),
            2
        );
    }

    #[test]
    fn a_held_latch_plays_nothing() {
        // First seen already latched: a join, a reset, or a switch back.
        assert_eq!(cues(&[reading(rifle(), true), reading(rifle(), true)]), 0);
        assert_eq!(
            cues(&[
                reading(rifle(), true),
                OverheatReading::Absent,
                reading(rifle(), true),
            ]),
            0,
            "an absent frame resets the baseline without a cue"
        );
    }

    #[test]
    fn a_switch_to_a_latched_weapon_plays_nothing() {
        assert_eq!(
            cues(&[reading(pistol(), false), reading(rifle(), true)]),
            0,
            "the latch belongs to another weapon than the last sample's"
        );
        assert_eq!(
            cues(&[
                reading(rifle(), false),
                reading(pistol(), false),
                reading(rifle(), true),
            ]),
            0,
            "a switch away and back seen between samples"
        );
    }

    #[test]
    fn a_mixed_frame_plays_nothing_and_holds_the_baseline() {
        assert_eq!(
            cues(&[
                reading(rifle(), false),
                OverheatReading::Mixed,
                reading(rifle(), true),
            ]),
            1,
            "the held unlatched sample still frames the rise"
        );
        assert_eq!(cues(&[OverheatReading::Mixed]), 0);
    }

    #[test]
    fn a_rise_on_a_weapon_the_client_no_longer_wields_plays_nothing() {
        let holstered = |overheated| {
            OverheatReading::Sample(OverheatSample {
                weapon: rifle(),
                wielded: false,
                overheated,
            })
        };
        assert_eq!(cues(&[holstered(false), holstered(true)]), 0);
        assert_eq!(
            cues(&[holstered(false), holstered(true), reading(rifle(), true)]),
            0,
            "returning to it later reads a held latch"
        );
    }

    fn slot_sample<T>(slot: usize, value: T) -> Option<SlotSample<T>> {
        Some(SlotSample { slot, value })
    }

    fn held_in(slot: usize) -> Option<ProjectedHeatWeapon> {
        (slot == 1).then_some(ProjectedHeatWeapon {
            weapon: rifle(),
            wielded: true,
        })
    }

    #[test]
    fn a_reading_attributes_every_value_to_the_latchs_slot() {
        let latched_on = |slot| ReplicatedWeaponProjection {
            heat: slot_sample(slot, Some(80.0)),
            overheat_at: slot_sample(slot, Some(80.0)),
            overheated: slot_sample(slot, true),
            ..ReplicatedWeaponProjection::default()
        };
        assert_eq!(
            OverheatReading::from_projection(&latched_on(1), held_in),
            reading(rifle(), true)
        );
        assert_eq!(
            OverheatReading::from_projection(&latched_on(0), held_in),
            OverheatReading::Absent,
            "the client holds no heat weapon in the named slot"
        );
        for mixed in [
            ReplicatedWeaponProjection {
                heat: slot_sample(0, None),
                ..latched_on(1)
            },
            ReplicatedWeaponProjection {
                overheat_at: slot_sample(0, None),
                ..latched_on(1)
            },
        ] {
            assert_eq!(
                OverheatReading::from_projection(&mixed, held_in),
                OverheatReading::Mixed
            );
        }
        assert_eq!(
            OverheatReading::from_projection(
                &ReplicatedWeaponProjection {
                    heat: slot_sample(1, None),
                    overheat_at: None,
                    ..latched_on(1)
                },
                held_in
            ),
            OverheatReading::Absent,
            "the host names this slot's weapon heat-less"
        );
        assert_eq!(
            OverheatReading::from_projection(
                &ReplicatedWeaponProjection {
                    heat: None,
                    ..latched_on(1)
                },
                held_in
            ),
            OverheatReading::Absent,
            "heat not replicated yet"
        );
        assert_eq!(
            OverheatReading::from_projection(&ReplicatedWeaponProjection::default(), held_in),
            OverheatReading::Absent
        );
    }

    #[test]
    fn a_quick_melee_weapon_that_overheats_is_heard_beside_a_locked_out_hand() {
        use postretro_entities::Transform;
        use postretro_entities::components::inventory::Inventory;
        use postretro_foundation::{HeatResource, PlayerMovementComponent, WeaponResource};
        use postretro_sim::weapon::QuickMeleeProjection;

        let mut registry = EntityRegistry::new();
        let [pawn, rifle, saw] = [(); 3].map(|()| registry.spawn(Transform::default()));
        let mut hot = postretro_foundation::fists_weapon();
        hot.resource = Some(WeaponResource::Heat(HeatResource {
            heat_per_shot: 40.0,
            overheat_at: 80.0,
            cool_per_second: 10.0,
            cool_delay_ms: 0.0,
            overheat_behavior: Default::default(),
        }));
        for weapon in [rifle, saw] {
            let mut component = WeaponComponent::from_descriptor(&hot);
            component.host_instance = Some(weapon.to_raw());
            registry.set_component(weapon, component).unwrap();
        }
        let mut inventory = Inventory {
            own_quick_melee: Some(saw),
            ..Inventory::default()
        };
        inventory.wieldables[0] = Some(rifle);
        registry.set_component(pawn, inventory).unwrap();
        let movement = crate::mod_digest::tests::movement_descriptor();
        let movement = PlayerMovementComponent::from_descriptor(&movement);
        registry.set_component(pawn, movement).unwrap();

        let mut edges = ClientOverheatEdges::default();
        let mut heard = |spoken_of: EntityId, rifle_locked, saw_locked| {
            let projection = ReplicatedWeaponProjection {
                heat: slot_sample(0, Some(80.0)),
                overheated: slot_sample(0, rifle_locked),
                quick_melee: Some(QuickMeleeProjection {
                    instance: spoken_of.to_raw(),
                    cooldown_ms: 0.0,
                    overheated: saw_locked,
                    cell: None,
                }),
                ..ReplicatedWeaponProjection::default()
            };
            edges.observe(&projection, &registry).collect::<Vec<_>>()
        };
        assert!(heard(saw, false, false).is_empty());
        assert_eq!(heard(saw, true, false), [rifle]);
        assert_eq!(
            heard(saw, true, true),
            [saw],
            "the rifle is still locked out"
        );
        assert!(
            heard(saw, true, true).is_empty(),
            "a held latch is one overheat"
        );
        assert!(
            heard(pawn, true, false).is_empty() && heard(saw, true, true).is_empty(),
            "word of a weapon this client has not got is no word of the saw"
        );
    }
}
