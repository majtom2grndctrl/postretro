// Attacks that swing a strike, resolved once for each archetype, body shape and
// reload: the weapon each swings, and the distances its gates and standoff read.
// See: context/lib/entity_model.md §7c

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::{
    ActionVerb, AttackParams, BehaviorGraphDescriptor, WeaponDescriptor, built_in_weapon_name,
};
use postretro_physics::movement::body_spacing::{BodySize, min_body_distance};

use super::archetype_tables::ArchetypeKey;
use super::projectile_attacks::effective_attack;
use crate::weapon::melee::reach::reach_to_box;
use postretro_sim::body_line::{BodyLine, npc_eye};

/// Prefix of the warn-once keys for a strike that can touch no player: one per
/// archetype, attack and descriptor generation.
const STRIKE_REACH_WARNING: &str = "strike-reach:";

#[derive(Debug, Clone)]
pub(crate) enum StrikeWeapon {
    /// Built behind the attack and always ready, whatever the NPC wields.
    BuiltIn(Arc<WeaponDescriptor>),
    /// A melee weapon it carries, under the equipment rules.
    Carried { canonical: String, mode: Option<u8> },
}

/// One strike attack's distances are in metres, measured as its sweep measures.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedStrikeAttack {
    pub(crate) weapon: StrikeWeapon,
    pub(crate) reach: f32,
    /// How far out a row into the attack waits in line for its turn.
    pub(crate) queue_range: f32,
    /// Its place on the ground plane, never nearer than body spacing allows.
    standoff: f32,
    /// At speed 1.
    pub(crate) recovery_ms: f32,
}

/// An archetype's strike attacks by name, and the name their built-in weapons
/// are named after.
#[derive(Debug, Clone, Default)]
pub(crate) struct StrikeAttacks {
    archetype: String,
    attacks: BTreeMap<String, ResolvedStrikeAttack>,
}

impl StrikeAttacks {
    pub(crate) fn get(&self, attack: &str) -> Option<&ResolvedStrikeAttack> {
        self.attacks.get(attack)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.attacks.is_empty()
    }

    /// Each attack that swings its own strike: its name, its weapon's canonical
    /// name and that weapon.
    pub(crate) fn built_in(
        &self,
    ) -> impl Iterator<Item = (&str, String, &Arc<WeaponDescriptor>)> + '_ {
        self.attacks.iter().filter_map(|(name, attack)| {
            let StrikeWeapon::BuiltIn(weapon) = &attack.weapon else {
                return None;
            };
            Some((
                name.as_str(),
                built_in_weapon_name(&self.archetype, name),
                weapon,
            ))
        })
    }
}

impl super::BrainEntityPrograms {
    pub(crate) fn strike_attacks(&self) -> &StrikeAttacks {
        &self.tables.strike_attacks
    }

    /// The combat-slot distance of the path's `action`.
    pub(crate) fn standoff_distance(&self, action: Option<&ActionVerb>) -> f32 {
        match action {
            Some(ActionVerb::Attack { name, .. }) => self.strike_attacks().get(name),
            _ => None,
        }
        .map_or_else(
            || self.graph().standoff_distance_for_action(action),
            |attack| attack.standoff,
        )
    }
}

/// A body's place among others on level ground. NPCs of one archetype differ
/// here only when they spawned with another capsule or hitbox, as one placed
/// before a reload may have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stance {
    line: BodyLine,
    size: BodySize,
}

impl Default for Stance {
    /// A point on the ground.
    fn default() -> Self {
        Self {
            line: BodyLine {
                feet: Vec3::ZERO,
                eye: Vec3::ZERO,
            },
            size: BodySize::npc(0.0),
        }
    }
}

/// The players a mod declares, as they stand on level ground: a strike lands on
/// their hitboxes, and body spacing keeps their capsules away.
fn players(
    descriptors: &[EntityTypeDescriptor],
) -> impl Iterator<Item = (BodySize, Option<(Vec3, Vec3)>)> + '_ {
    descriptors.iter().filter_map(|descriptor| {
        let movement = descriptor.movement.as_ref()?;
        let size =
            BodySize::player(movement.capsule.radius).reaching(movement.shared.spacing_radius);
        let hitbox = descriptor
            .health
            .as_ref()
            .and_then(|health| HealthComponent::from_descriptor(health).hitbox)
            .map(|hitbox| {
                let rise = movement.capsule.half_height + movement.capsule.radius;
                (Vec3::Y * rise + hitbox.offset, hitbox.half_extents)
            });
        Some((size, hitbox))
    })
}

impl Stance {
    /// Reads no position, so bodies alike in shape compare equal wherever they
    /// stand.
    pub(super) fn of(
        registry: &EntityRegistry,
        entity: EntityId,
        descriptor: Option<&EntityTypeDescriptor>,
    ) -> Self {
        let agent = registry.get_component::<AgentComponent>(entity).ok();
        let rise = agent.map_or(0.0, |agent| agent.half_height() + agent.radius);
        let height = agent.map_or(0.0, |agent| agent.height);
        let eye = npc_eye(registry, entity, Vec3::Y * rise, height);
        let spacing = descriptor
            .and_then(|descriptor| descriptor.npc_movement.as_ref())
            .and_then(|movement| movement.shared.spacing_radius);
        Self {
            line: BodyLine {
                feet: Vec3::ZERO,
                eye: Vec3::Y * eye.y,
            },
            size: BodySize::npc(agent.map_or(0.0, |agent| agent.radius)).reaching(spacing),
        }
    }

    /// The farthest body spacing holds any declared player from this body.
    fn spacing(&self, descriptors: &[EntityTypeDescriptor]) -> f32 {
        players(descriptors)
            .map(|(player, _)| player)
            .chain([BodySize::player(0.0)])
            .map(|player| min_body_distance(player, self.size))
            .fold(0.0, f32::max)
    }

    /// The least reach that touches some declared player as near as body spacing
    /// lets it stand. `None` where none is declared with a hitbox.
    fn least_reach(&self, descriptors: &[EntityTypeDescriptor]) -> Option<f32> {
        players(descriptors)
            .filter_map(|(player, hitbox)| {
                let (centre, half_extents) = hitbox?;
                let centre = centre - Vec3::Z * min_body_distance(player, self.size);
                Some(reach_to_box(
                    self.line,
                    centre - half_extents,
                    centre + half_extents,
                ))
            })
            .reduce(f32::min)
    }
}

/// Resolve every attack of `graph` that swings a strike, reading the numbers the
/// archetype's `live` descriptor gives it. Which form an attack takes belongs to
/// the retained graph. A strike that body spacing keeps off every declared
/// player warns.
pub(super) fn resolve_strike_attacks(
    key: ArchetypeKey<'_>,
    graph: &BehaviorGraphDescriptor,
    live: Option<&BehaviorGraphDescriptor>,
    descriptors: &[EntityTypeDescriptor],
    descriptor_generation: u64,
    warned: &mut HashSet<String>,
) -> StrikeAttacks {
    let archetype = key.name.unwrap_or("<unnamed>");
    let mut resolved = StrikeAttacks {
        archetype: archetype.to_string(),
        ..StrikeAttacks::default()
    };
    if graph.attacks.is_empty() {
        return resolved;
    }
    let spacing = key.stance.spacing(descriptors);
    let least_reach = key.stance.least_reach(descriptors);
    for (name, retained) in &graph.attacks {
        let attack = effective_attack(graph, live, name)
            .filter(|attack| attack.strike.is_some() == retained.strike.is_some())
            .unwrap_or(retained);
        let Some((weapon, reach, recovery_ms)) = swing(attack, descriptors) else {
            continue;
        };
        let standoff = attack
            .standoff_distance
            .or(attack.engagement_radius)
            .unwrap_or(reach);
        if let Some(least) = least_reach.filter(|least| reach < *least)
            && warned.insert(format!(
                "{STRIKE_REACH_WARNING}{archetype}:{name}:{descriptor_generation}"
            ))
        {
            log::warn!(
                "[AI] `{archetype}`: attack `{name}` reaches {reach} m, which touches no player: \
                 body spacing keeps them farther away. It needs a reach of at least {:.2} m",
                // Rounded up, so the number it names works.
                (least * 100.0).ceil() / 100.0,
            );
        }
        resolved.attacks.insert(
            name.clone(),
            ResolvedStrikeAttack {
                weapon,
                reach,
                queue_range: attack.queue_range.unwrap_or(reach),
                standoff: standoff.max(spacing),
                recovery_ms,
            },
        );
    }
    resolved
}

/// What `attack` swings, how far it lands and its recovery at speed 1. `None`
/// for an attack that swings nothing, or whose weapon does not resolve.
fn swing(
    attack: &AttackParams,
    descriptors: &[EntityTypeDescriptor],
) -> Option<(StrikeWeapon, f32, f32)> {
    if attack.strike.is_some() {
        let weapon = attack.built_in_weapon()?;
        return Some((
            StrikeWeapon::BuiltIn(Arc::new(weapon)),
            attack.reach()?,
            attack.cooldown_ms?,
        ));
    }
    let canonical = attack.weapon.as_deref()?;
    let weapon =
        crate::scripting::builtins::data_archetype::find_descriptor(descriptors, canonical)?
            .weapon
            .as_ref()?;
    let swing = weapon.resolve_melee_attack_mode(attack.mode.as_deref())?;
    Some((
        StrikeWeapon::Carried {
            canonical: canonical.to_string(),
            mode: swing.index,
        },
        swing.reach,
        swing.recovery_ms,
    ))
}
