// Effective-binding refresh: relevance facts from the entity registry and
// co-op host tuning, rebuilt into the input system when either changes.
// See: context/lib/input.md §2 (Relevance) · context/lib/networking.md §What gates

use postretro_combat_model::TuningPayload;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::QuickMeleeChoice;
use postretro_foundation::PlayerMovementDescriptor;

use crate::input::{BindingSources, RelevanceFacts};
use crate::*;

fn movement_facts(movement: &PlayerMovementDescriptor) -> RelevanceFacts {
    RelevanceFacts {
        dash: movement.dash.is_some(),
        crouch: movement.crouch.is_some(),
        ..RelevanceFacts::default()
    }
}

/// Relevance facts from the mod's registered entity types.
pub(crate) fn registry_facts(entities: &[EntityTypeDescriptor]) -> RelevanceFacts {
    entities
        .iter()
        .fold(RelevanceFacts::default(), |facts, entity| {
            let mut entity_facts = entity
                .movement
                .as_ref()
                .map(movement_facts)
                .unwrap_or_default();
            if let Some(weapon) = &entity.weapon {
                entity_facts.magazine = weapon
                    .ammo
                    .as_ref()
                    .is_some_and(|ammo| ammo.magazine.is_some());
                // stat-seam: descriptor read; any mode's secondary, or a route
                // that can select, makes alt-fire relevant.
                entity_facts.secondary = weapon.secondary.is_some()
                    || weapon.modes.iter().any(|mode| mode.secondary.is_some())
                    || weapon.alt_fire_route_can_act();
                entity_facts.attack_modes = u8::try_from(weapon.modes.len()).unwrap_or(u8::MAX);
                entity_facts.quick_melee = weapon.quick_melee.over(None).is_some();
                entity_facts.weapon_pickup = entity.touchable.is_some();
            }
            entity_facts.quick_melee |= entity
                .inventory
                .as_ref()
                .is_some_and(|inventory| inventory.quick_melee_weapon().is_some());
            entity_facts.assistable = entity.life_states.as_ref().is_some_and(|states| {
                states
                    .states
                    .values()
                    .any(|profile| profile.assistable.is_some())
            });
            facts.union(entity_facts)
        })
}

/// Relevance facts from installed host tuning: the pawn's movement, its
/// life-state profiles, its quick-melee weapons and its carried wieldables.
/// Tuning sites keep no local fallback, so a host value the local registry
/// lacks must still bind its command.
pub(crate) fn tuning_facts(tuning: &TuningPayload) -> RelevanceFacts {
    let movement = RelevanceFacts {
        quick_melee: !tuning.quick_weapons.is_empty(),
        assistable: tuning
            .life_state_profiles
            .iter()
            .any(|(_, profile)| profile.assistable.is_some()),
        ..tuning
            .movement
            .as_ref()
            .map(movement_facts)
            .unwrap_or_default()
    };
    tuning
        .wieldables
        .iter()
        .flatten()
        .fold(movement, |facts, wieldable| {
            // stat-seam: tuning row read; the host's modes and route decide
            // alt-fire and the selector commands as local content's would.
            let weapon = wieldable.weapon_descriptor();
            facts.union(RelevanceFacts {
                magazine: wieldable
                    .ammo
                    .as_ref()
                    .is_some_and(|ammo| ammo.magazine.is_some()),
                secondary: wieldable.secondary.is_some()
                    || wieldable.modes.iter().any(|mode| mode.secondary.is_some())
                    || weapon.alt_fire_route_can_act(),
                attack_modes: u8::try_from(wieldable.modes.len()).unwrap_or(u8::MAX),
                ..RelevanceFacts::default()
            })
        })
}

/// A joined client's facts: what its own content or the host's needs, except that
/// the host equips this pawn, so its word alone says whether anything it carries has a
/// quick weapon to swing.
fn joined_facts(local: RelevanceFacts, host: RelevanceFacts) -> RelevanceFacts {
    RelevanceFacts {
        quick_melee: host.quick_melee,
        ..local.union(host)
    }
}

/// Whether the mod itself gave a player or a weapon a quick-melee weapon, rather than
/// leaving the engine's.
fn authors_quick_melee(entities: &[EntityTypeDescriptor]) -> bool {
    let players = entities
        .iter()
        .filter_map(|entity| entity.inventory.as_ref());
    let weapons = entities.iter().filter_map(|entity| entity.weapon.as_ref());
    players
        .map(|inventory| &inventory.quick_melee)
        .chain(weapons.map(|weapon| &weapon.quick_melee))
        .any(|choice| matches!(choice, QuickMeleeChoice::Weapon(_)))
}

impl App {
    /// Validate the mod's `input` block into the author layer. `None` (no
    /// block) leaves the engine table in place. Runs after the entity registry
    /// commits: a quick-melee weapon a player cannot swing is worth a warning.
    pub(crate) fn load_author_bindings(
        &mut self,
        block: Option<&postretro_scripting_core::runtime::ModInputBlock>,
    ) {
        let layer = crate::input::author_layer_from_block(block);
        if let Some(session) = self.session.as_mut() {
            if authors_quick_melee(&session.scripting.script_ctx.data_registry.borrow().entities) {
                crate::input::warn_unbound_quick_melee(block);
            }
            session.bindings.set_author_layer(layer);
        }
    }

    /// Load the player's saved binding rows for the committed mod id into the
    /// binding layers. Runs at mod init, before the first table build.
    pub(crate) fn load_player_bindings(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some((mod_id, _)) = session.scripting.script_runtime.committed_mod_identity() else {
            return;
        };
        let rows = session.player_options.game_binding_rows(mod_id);
        let layer = crate::input::player_layer_from_rows(rows.iter().map(|row| {
            (
                row.class_key.as_str(),
                row.command_id.as_str(),
                row.inputs.as_slice(),
            )
        }));
        session.bindings.set_player_layer(layer);
    }

    /// Rebuild the effective binding table when the registry, the layers, or
    /// participation tuning changed since the last build. Cheap when nothing
    /// did: one generation read and a key compare. Runs before each frame's
    /// input snapshot, gameplay and frontend alike, so the controls panel
    /// never reads a table derived before mod init committed.
    pub(crate) fn refresh_effective_bindings(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let registry = session.scripting.script_ctx.data_registry.borrow();
        let tuning = match session.net_endpoint.as_ref() {
            Some(netcode::NetEndpoint::Client {
                tuning,
                tuning_generation,
                ..
            }) => tuning.as_deref().map(|tuning| (tuning, *tuning_generation)),
            _ => None,
        };
        let sources = BindingSources {
            entity_types_generation: registry.entity_types_generation(),
            tuning: tuning.map(|(_, generation)| generation),
        };
        if !session.bindings.needs_rebuild(sources) {
            return;
        }
        let local = registry_facts(&registry.entities);
        let facts = match tuning {
            Some((tuning, _)) => joined_facts(local, tuning_facts(tuning)),
            None => local,
        };
        drop(registry);
        session
            .bindings
            .rebuild(sources, facts, &mut session.input_system);
    }
}

#[cfg(test)]
#[path = "bindings_tests.rs"]
mod tests;
