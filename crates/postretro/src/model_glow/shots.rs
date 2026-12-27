// The shots a frame presents, each once, by who fired which weapon.
// See: context/lib/networking.md §Presentation events vs. replicated state

use std::collections::HashSet;

use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_sim::emission::{AiCue, AiEmission, Emitter, WeaponEmission};

use crate::netcode::weapon_cues::{ObserverWeaponCueDelivery, WeaponCueKind};
use crate::netcode::{ClientReplication, ReplicatedDescriptorClass};

/// The events that sound this frame's shots. Each shot is in one of them, once,
/// whatever its pellets: prediction and reconciliation never raise it again,
/// and a dry pull raises no shot.
#[derive(Clone, Copy, Default)]
pub(crate) struct FrameShots<'a> {
    /// Every pawn's on a machine that simulates; a client's own on a client.
    pub(crate) weapon: &'a [WeaponEmission],
    /// NPCs', on a machine that simulates.
    pub(crate) ai: &'a [AiEmission],
    /// Other holders', on a connected client.
    pub(crate) observed: &'a [ObserverWeaponCueDelivery],
}

impl FrameShots<'_> {
    /// Call `fired` with the holder and weapon of each shot. One whose holder
    /// or weapon this machine cannot name is left out. `hand_firers` was read
    /// from `content`.
    pub(super) fn each(
        &self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        hand_firers: &HandFirers,
        replication: Option<&ClientReplication>,
        mut fired: impl FnMut(EntityId, &str),
    ) {
        for shot in self.weapon.iter().filter(|shot| shot.is_shot()) {
            if let (Some(holder), Some(weapon)) = (entity(&shot.emitter), &shot.weapon) {
                fired(holder, weapon);
            }
        }
        for shot in self.ai.iter().filter(|shot| shot.shot_id.is_some()) {
            if let AiCue::Attack { graph, attack } = &shot.cue
                && let Some(holder) = entity(&shot.emitter)
                && let Some(weapon) = graph
                    .attacks
                    .get(attack)
                    .and_then(|attack| attack.weapon.as_ref())
            {
                fired(holder, weapon);
            }
        }
        for cue in self
            .observed
            .iter()
            .filter(|cue| cue.kind == WeaponCueKind::Activate)
        {
            if let Some(holder) = entity(&cue.emitter)
                && let Some(weapon) =
                    weapon_in_hand(registry, content, hand_firers, replication, holder)
            {
                fired(holder, weapon);
            }
        }
    }
}

/// The shots a glow counts for `holder` in what the sim, or prediction,
/// emitted.
#[cfg(test)]
pub(crate) fn shots_of(holder: EntityId, weapon: &[WeaponEmission]) -> u32 {
    let shots = FrameShots {
        weapon,
        ..Default::default()
    };
    let (registry, content) = (EntityRegistry::new(), DataRegistry::new());
    let mut count = 0;
    shots.each(
        &registry,
        &content,
        &HandFirers::default(),
        None,
        |shooter, _| {
            count += u32::from(shooter == holder);
        },
    );
    count
}

fn entity(emitter: &Emitter) -> Option<EntityId> {
    match emitter {
        Emitter::Entity { id, .. } => Some(*id),
        Emitter::Contacts(_) => None,
    }
}

/// The weapon a remote holder's shot came from, which its cue does not name:
/// the one drawn in its hand. `None` where another could have fired it.
fn weapon_in_hand<'a>(
    registry: &'a EntityRegistry,
    content: &DataRegistry,
    hand_firers: &HandFirers,
    replication: Option<&ClientReplication>,
    holder: EntityId,
) -> Option<&'a str> {
    let mesh = registry.get_component::<MeshComponent>(holder).ok()?;
    let mut drawn = mesh.attachments.iter().filter_map(|attachment| {
        Some((
            attachment.weapon.as_deref()?,
            &attachment.socket,
            &attachment.model,
        ))
    });
    match replication?.remote_class_of(holder)? {
        // A pawn draws only the weapon it holds.
        ReplicatedDescriptorClass::Pawn(_) => drawn.next().map(|(weapon, ..)| weapon),
        ReplicatedDescriptorClass::Descriptor(class) => {
            if !hand_firers.0.contains(class) {
                return None;
            }
            let npc = content
                .entities
                .iter()
                .find(|entry| entry.canonical_name.as_deref() == Some(class))?;
            // A holstered weapon is drawn too, at its entry's other models.
            let mounts = npc.mesh.as_ref()?;
            drawn
                .find(|(weapon, socket, model)| {
                    mounts
                        .mount(weapon)
                        .and_then(|entry| entry.attachments.as_ref())
                        .and_then(|in_hand| in_hand.get(*socket))
                        .is_some_and(|in_hand| in_hand == *model)
                })
                .map(|(weapon, ..)| weapon)
        }
        ReplicatedDescriptorClass::Projectile(_) => None,
    }
}

/// The NPC classes whose every shot comes from the weapon in their hand.
#[derive(Clone, Debug, Default)]
pub(super) struct HandFirers(HashSet<String>);

impl HandFirers {
    /// Judged once for a descriptor snapshot, not at each shot.
    pub(super) fn of(content: &DataRegistry) -> Self {
        let firers = content
            .entities
            .iter()
            .filter(|entry| fires_only_from_hand(entry))
            .filter_map(|entry| entry.canonical_name.clone());
        Self(firers.collect())
    }
}

/// Whether every shot `npc` takes comes from the weapon in its hand. A weapon
/// built into its body fires beside the one it holds, and without an
/// `equipment` block it fires each of its attacks' weapons while one stays
/// drawn.
fn fires_only_from_hand(npc: &EntityTypeDescriptor) -> bool {
    let (Some(behavior), Some(mesh)) = (&npc.behavior, &npc.mesh) else {
        return false;
    };
    let weapons = behavior.attack_weapons();
    !weapons.iter().any(|weapon| mesh.is_builtin_weapon(weapon))
        && (npc.equipment.is_some() || weapons.len() == 1)
}
