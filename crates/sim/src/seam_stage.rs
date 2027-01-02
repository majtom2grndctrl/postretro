//! Level seam inside test, latches, activation, occupancy and arrival queue.
//! See: context/lib/entity_model.md §7e

use std::collections::{BTreeSet, HashMap, HashSet};

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, SeamComponent, Transform};
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord, SeamsSection};

use crate::sim::player_life::TriggerStageCapabilities;
use crate::trigger_occupants::{Crossing, Occupants, PlayerCapsules};
use crate::trigger_system::{AuthoritativePlayer, PlayerId, canonical_player_capsules};

/// An installed seam's landmark: the record's resolved origin and yaw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeamLandmark {
    pub origin: Vec3,
    pub yaw: f32,
}

/// The upright capsule one inside test reads: centre, radius and the half
/// height of its axis segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeamCapsule {
    pub center: Vec3,
    pub radius: f32,
    pub half_height: f32,
}

/// A level's seams, indexed in map order, with the host-side state the
/// trigger stage keeps for them. Latches never leave the host: no wire field
/// mirrors them, unlike teleporter latches.
#[derive(Debug, Default)]
pub struct SeamStage {
    records: Vec<SeamRecord>,
    entities: Vec<Option<EntityId>>,
    occupants: Occupants,
    /// Who came into, left and is inside each seam this tick, from
    /// [`Self::settle`] until [`Self::run_tick`] takes it.
    settled: Vec<(u16, Crossing)>,
    /// Touch seams armed from disarmed since the last stage run.
    reactivation: Vec<bool>,
    /// `(pawn, seam)` latches: set at spawn, cleared when the capsule leaves.
    latches: BTreeSet<(EntityId, u16)>,
    /// Seams activated since their mode's taker last took them, each once. A
    /// taker orders them by index, so the first in map order wins.
    activated: Vec<u16>,
    /// Arrivals spawned since the last stage run, each firing `arrive` once.
    arrivals: Vec<(u16, EntityId)>,
    /// A frontend backdrop's seams never activate.
    inert: bool,
    /// Seams whose unknown target already warned this level.
    warned_unknown_target: BTreeSet<u16>,
    warned_duplicate_players: HashSet<PlayerId>,
}

impl SeamStage {
    /// Install a level's seams. `inert` marks a frontend backdrop.
    pub fn install(section: &SeamsSection, inert: bool) -> Self {
        let n = section.seams.len();
        Self {
            records: section.seams.clone(),
            entities: vec![None; n],
            reactivation: vec![false; n],
            inert,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn is_inert(&self) -> bool {
        self.inert
    }

    pub fn records(&self) -> &[SeamRecord] {
        &self.records
    }

    pub fn record(&self, index: u16) -> Option<&SeamRecord> {
        self.records.get(usize::from(index))
    }

    /// The seam of `name`, which the compiler keeps unique per map.
    pub fn index_by_name(&self, name: &str) -> Option<u16> {
        self.records
            .iter()
            .position(|record| record.name == name)
            .and_then(|index| u16::try_from(index).ok())
    }

    pub fn landmark(&self, index: u16) -> Option<SeamLandmark> {
        self.record(index).map(|record| SeamLandmark {
            origin: Vec3::from(record.landmark_origin),
            yaw: record.landmark_yaw,
        })
    }

    pub fn entity(&self, index: u16) -> Option<EntityId> {
        self.entities.get(usize::from(index)).copied().flatten()
    }

    pub fn bind_entity(&mut self, index: u16, entity: EntityId) {
        if let Some(binding) = self.entities.get_mut(usize::from(index)) {
            *binding = Some(entity);
        }
    }

    /// Whether seam `index` is armed now: its bound component, else its
    /// authored spawn state.
    pub fn armed(&self, registry: &EntityRegistry, index: u16) -> bool {
        self.entity(index)
            .and_then(|id| registry.get_component::<SeamComponent>(id).ok())
            .map_or_else(
                || {
                    self.record(index)
                        .is_some_and(|record| record.enabled_on_spawn)
                },
                |seam| seam.armed,
            )
    }

    /// The one inside test: the upright capsule against the union of the
    /// seam's convex brushes. Each brush's planes inflate by the radius and
    /// clip the capsule's axis segment, which over-includes near edges by at
    /// most the radius.
    pub fn contains(&self, index: u16, capsule: SeamCapsule) -> bool {
        self.record(index)
            .is_some_and(|record| record_contains(record, capsule))
    }

    /// Every seam the capsule overlaps, in map order.
    pub fn containing(&self, capsule: SeamCapsule) -> impl Iterator<Item = u16> + '_ {
        (0..self.records.len())
            .filter_map(|index| u16::try_from(index).ok())
            .filter(move |index| self.contains(*index, capsule))
    }

    /// Latch a just-spawned pawn against every seam its capsule overlaps,
    /// armed or not, before any stage run sees it. Every spawn and respawn
    /// calls this; a teleport never does.
    pub fn latch_spawned(&mut self, pawn: EntityId, capsule: SeamCapsule) {
        self.latches.retain(|(latched, _)| *latched != pawn);
        let overlapped: Vec<u16> = self.containing(capsule).collect();
        self.latches
            .extend(overlapped.into_iter().map(|index| (pawn, index)));
    }

    /// `latch_spawned` from the pawn's registry pose; a pawn without a
    /// movement capsule latches nothing.
    pub fn latch_spawned_in(&mut self, registry: &EntityRegistry, pawn: EntityId) {
        if let Some(capsule) = pawn_capsule(registry, pawn) {
            self.latch_spawned(pawn, capsule);
        }
    }

    pub fn is_latched(&self, pawn: EntityId, index: u16) -> bool {
        self.latches.contains(&(pawn, index))
    }

    /// Queue `arrive` for a pawn spawned at seam `index`'s arrival, firing
    /// inside the next stage run.
    pub fn queue_arrival(&mut self, index: u16, pawn: EntityId) {
        self.arrivals.push((index, pawn));
    }

    /// Arrivals to dispatch this tick, in spawn order.
    pub fn take_arrivals(&mut self) -> Vec<(u16, EntityId)> {
        std::mem::take(&mut self.arrivals)
    }

    /// Record seams armed from disarmed at this tick's start: a touch seam
    /// then admits its unlatched standing occupants, as a trigger does.
    pub fn note_newly_armed(&mut self, newly_armed: &[u16]) {
        for index in newly_armed {
            if let Some(pending) = self.reactivation.get_mut(usize::from(*index)) {
                *pending = true;
            }
        }
    }

    /// True the first time seam `index`'s unknown target is reported.
    pub fn warn_unknown_target_once(&mut self, index: u16) -> bool {
        self.warned_unknown_target.insert(index)
    }

    /// Seams of `mode` activated since the last take of that mode: seamless ones
    /// for the evaluation after a frame's ticks, classic ones for the frame-end
    /// pick.
    pub fn take_activations(&mut self, mode: SeamMode) -> Vec<u16> {
        let records = &self.records;
        let is_of_mode = |index: &mut u16| {
            let record = records.get(usize::from(*index));
            record.is_some_and(|record| record.mode == mode)
        };
        self.activated.extract_if(.., is_of_mode).collect()
    }

    /// Whether an NPC that has not died overlaps seam `index`. One that is down
    /// counts. A dead one counts until a death sweep settled its death, so
    /// nobody loses the kill.
    pub fn holds_an_npc(&self, registry: &EntityRegistry, index: u16) -> bool {
        registry
            .iter_with_kind(ComponentKind::Brain)
            .filter(|&(npc, _)| registry.is_npc(npc) && !registry.npc_death_has_settled(npc))
            .filter_map(|(npc, _)| npc_capsule(registry, npc))
            .any(|capsule| self.contains(index, capsule))
    }

    /// Whether a press of `use` by `pawn` would work a seam on the next run.
    pub(crate) fn answers_use(
        &self,
        registry: &EntityRegistry,
        pawn: EntityId,
        capsule: SeamCapsule,
    ) -> bool {
        !self.inert
            && !self.records.is_empty()
            && !registry.is_level_held()
            && self.containing(capsule).any(|index| {
                self.record(index)
                    .is_some_and(|record| record.activation == SeamActivation::Use)
                    && self.armed(registry, index)
                    && !self.is_latched(pawn, index)
            })
    }

    /// Settle who is inside each seam, armed or not, and clear the latches of
    /// those who left. It runs before the trigger stage: a trigger that fires
    /// may ask who is inside a seam.
    ///
    /// While the level is held it clears latches and does no more: nobody is
    /// inside, so whoever stands in a seam unlatched when the hold ends has
    /// just entered it. A seam whose entity never spawned holds nobody.
    pub fn settle(&mut self, registry: &mut EntityRegistry, players: &[AuthoritativePlayer]) {
        self.settled.clear();
        // Most levels have no seam: the stage costs nothing there.
        if self.records.is_empty() {
            return;
        }
        let capsules =
            canonical_player_capsules(registry, players, &mut self.warned_duplicate_players);
        self.latches.retain(|(pawn, _)| registry.exists(*pawn));
        self.clear_left_latches(&capsules);
        if registry.is_level_held() {
            return;
        }
        let bound = self.records.iter().zip(&self.entities).enumerate();
        let (indices, volumes): (Vec<u16>, Vec<_>) = bound
            .filter_map(|(slot, (record, entity))| {
                let is_inside = move |center, radius, half_height| {
                    record_contains(
                        record,
                        SeamCapsule {
                            center,
                            radius,
                            half_height,
                        },
                    )
                };
                Some((u16::try_from(slot).ok()?, ((*entity)?, is_inside)))
            })
            .unzip();
        let crossings = self.occupants.settle(registry, &capsules, volumes);
        let crossings = crossings.into_iter().map(|(_, crossing)| crossing);
        self.settled.extend(indices.into_iter().zip(crossings));
    }

    /// Record which seams this tick's players activate, from what
    /// [`Self::settle`] found.
    pub fn run_tick(
        &mut self,
        registry: &EntityRegistry,
        capabilities: &TriggerStageCapabilities,
        use_pressed: &HashMap<PlayerId, bool>,
    ) {
        for (index, crossing) in std::mem::take(&mut self.settled) {
            let slot = usize::from(index);
            let activation = self.records[slot].activation;
            let reactivate =
                std::mem::take(&mut self.reactivation[slot]) && activation == SeamActivation::Touch;
            if self.inert || !self.armed(registry, index) {
                continue;
            }
            let fires = crossing.inside.iter().any(|&player| {
                let pawn = self.occupants.pawn(player);
                if pawn.is_none_or(|pawn| self.is_latched(pawn, index)) {
                    return false;
                }
                match activation {
                    SeamActivation::Touch => {
                        (crossing.entered.contains(&player) || reactivate)
                            && capabilities.permits_seam_touch(player)
                    }
                    SeamActivation::Use => {
                        use_pressed.get(&player).copied().unwrap_or(false)
                            && capabilities.permits_seam_use(player)
                    }
                }
            });
            if fires && !self.activated.contains(&index) {
                self.activated.push(index);
            }
        }
    }

    /// Clear each latch whose capsule left its seam.
    fn clear_left_latches(&mut self, capsules: &PlayerCapsules) {
        let mut latches = std::mem::take(&mut self.latches);
        latches.retain(|(pawn, index)| {
            capsules
                .values()
                .find(|(latched, ..)| latched == pawn)
                .is_none_or(|&(_, center, radius, half_height)| {
                    self.contains(
                        *index,
                        SeamCapsule {
                            center,
                            radius,
                            half_height,
                        },
                    )
                })
        });
        self.latches = latches;
    }
}

fn record_contains(record: &SeamRecord, capsule: SeamCapsule) -> bool {
    record
        .brushes
        .iter()
        .any(|brush| capsule_overlaps_brush(capsule, brush))
}

/// A movement pawn's upright capsule at its registry pose.
pub fn pawn_capsule(registry: &EntityRegistry, pawn: EntityId) -> Option<SeamCapsule> {
    let movement = registry
        .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
        .ok()?;
    let transform = registry.get_component::<Transform>(pawn).ok()?;
    Some(SeamCapsule {
        center: transform.position,
        radius: movement.capsule.radius,
        half_height: movement.capsule.half_height,
    })
}

/// An NPC's upright capsule at its registry pose. One that steers nowhere has
/// no size: its centre stands for it.
fn npc_capsule(registry: &EntityRegistry, npc: EntityId) -> Option<SeamCapsule> {
    let center = registry.get_component::<Transform>(npc).ok()?.position;
    let agent = registry.get_component::<AgentComponent>(npc);
    let (radius, half_height) =
        agent.map_or((0.0, 0.0), |agent| (agent.radius, agent.half_height()));
    Some(SeamCapsule {
        center,
        radius,
        half_height,
    })
}

/// The capsule's axis segment clipped by every plane of the brush, each moved
/// out by the radius: a non-empty remainder overlaps.
fn capsule_overlaps_brush(capsule: SeamCapsule, brush: &EnvironmentBrush) -> bool {
    let r = capsule.radius;
    let c = capsule.center;
    let min = Vec3::from(brush.aabb_min) - Vec3::splat(r);
    let max = Vec3::from(brush.aabb_max) + Vec3::splat(r);
    let axis = Vec3::Y * capsule.half_height;
    if c.x < min.x
        || c.x > max.x
        || c.z < min.z
        || c.z > max.z
        || c.y + capsule.half_height < min.y
        || c.y - capsule.half_height > max.y
    {
        return false;
    }
    let (start, end) = (c - axis, c + axis);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for plane in &brush.planes {
        let normal = Vec3::from(plane.normal);
        let distance = plane.distance + r;
        let d0 = normal.dot(start) - distance;
        let d1 = normal.dot(end) - distance;
        if d0 > 0.0 && d1 > 0.0 {
            return false;
        }
        if d0 > 0.0 {
            t0 = t0.max(d0 / (d0 - d1));
        } else if d1 > 0.0 {
            t1 = t1.min(d0 / (d0 - d1));
        }
        if t0 > t1 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;
