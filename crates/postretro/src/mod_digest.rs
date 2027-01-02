//! Compatibility digest for mod-global content that can affect peer simulation.
//!
//! The recipe covers committed faction relationships and the mod-global trigger
//! lanes. Entity descriptors are replicated as tuning values, while per-level
//! declarations, reactions, and events stay outside this digest by design.

use postretro_entities::{
    CROSS_FACTION_DEFAULT_SENTIMENT, CrossingCondition, CrossingDescriptor,
    DEFAULT_ENEMY_FACTION_INDEX, DataRegistry, FactionDescriptor, FactionRegistry,
    FactionRelationship, FriendlyFireCompatibility, FriendlyFireDispatch, FriendlyFireRow,
    FriendlyFireShots, PLAYER_FACTION_INDEX, SAME_FACTION_DEFAULT_SENTIMENT, ScopedCrossing,
    TriggerEventDescriptor, TriggerPoolArm, TriggerPoolDescriptor,
};

use crate::content_hash::{hash_f32, hash_f64, hash_ir_node, hash_len, hash_str, hash_u32};
use postretro_ai::DEFAULT_RETALIATION_TOLERANCE;

/// Produce a deterministic digest over factions and the mod-global trigger lanes.
///
/// Faction declaration order remains significant because it assigns runtime
/// indices. Every trigger entry receives an independent canonical hash before
/// its lane ordering is erased. The exhaustive walks below are a denylist:
/// adding a field or enum variant in the reached domain fails compilation until
/// its representation is chosen here.
pub(crate) fn mod_compatibility_digest(
    factions: &FactionRegistry,
    trigger_events: &[TriggerEventDescriptor],
    trigger_pools: &[TriggerPoolDescriptor],
    crossings: &[ScopedCrossing],
) -> [u8; 32] {
    const MOD_DIGEST_EPOCH: u32 = 4;

    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro-mod-compatibility");
    hasher.update(&MOD_DIGEST_EPOCH.to_le_bytes());
    hash_faction_registry(&mut hasher, factions);
    hash_lane(&mut hasher, trigger_events, hash_trigger_event_descriptor);
    hash_lane(&mut hasher, trigger_pools, hash_trigger_pool_descriptor);
    hash_lane(&mut hasher, crossings, hash_scoped_crossing);
    *hasher.finalize().as_bytes()
}

/// Produce the compatibility digest from committed mod-global registry state.
///
/// Named skip: `registry.fluids`. A client resolves fluid names only against
/// the host's table from the tuning payload, never its own declarations, so
/// fluids that differ from the host's must not demote participation.
///
/// Named skip: `registry.ghost_styles`. Each peer resolves a link's style
/// locally by name and styles never ride the wire, so peers whose styles
/// differ each present their own and stay admitted.
///
/// Named skip: `registry.particles`, `registry.surfaces`,
/// `registry.impact_defaults`, `health.impact` and weapon `impact`. The last two
/// are never serialized either. Each peer throws a hit's particles from its own
/// content, so peers whose effects or answers differ see different debris and
/// stay admitted.
///
/// Named skip: descriptor `ghost` and weapon `projectile.ghost`. Entity
/// descriptors are outside this recipe altogether, and these two opt-ins are
/// also stripped from the tuning payload: each peer resolves them from its own
/// descriptors, so peers whose opt-ins differ see different ghosts and stay
/// admitted.
///
/// Named skip: `registry.attack_budgets` (`attackTokens`, `attackBudgets`) and
/// attack `draws`. The attack budget is host-only: clients never arbitrate
/// turns or read a budget, so peers whose budgets differ stay admitted.
///
/// Named skip: `registry.default_viewmodel_motion` and weapon
/// `viewmodelMotion`. First-person motion is local presentation the tuning
/// payload never carries: each peer resolves it from its own content, so peers
/// whose profiles differ stay admitted.
///
/// Named skip: `glow` on a mesh, animation state, weapon and projectile body,
/// and `light.followGlow`. A glow is local presentation the tuning payload
/// never carries: each peer reads it from its own content, so peers whose glows
/// differ stay admitted.
///
/// Named skip: the `clips` of a weapon and of an attack mode, the `view` and `body` of a
/// strike and of a charge, and descriptor `arms`. Clips and first-person arms
/// are local presentation the tuning payload never carries: each peer reads them
/// from its own content, so peers whose clips or arms differ stay admitted.
///
/// Named skip: `registry.resources` (`defineMod({ resources })`). Carried
/// resource counts and limits are host-authoritative and project to each
/// player through owner-private state slots, outside the mod digest.
///
/// Named skip: `registry.transactions` (`defineMod({ transactions })`). The
/// host alone settles a sale, by its own list.
///
/// Named skip: `registry.player_requests` (`defineMod({ playerRequests })`). A
/// guest asks by name, and the host drops a name it does not know.
pub(crate) fn mod_compatibility_digest_from_registry(registry: &DataRegistry) -> [u8; 32] {
    mod_compatibility_digest(
        &registry.factions,
        &registry.global_trigger_events,
        &registry.global_trigger_pools,
        &registry.global_crossings,
    )
}

fn hash_faction_registry(hasher: &mut blake3::Hasher, factions: &FactionRegistry) {
    // Bind the compatibility identities and fallback rule separately from
    // authored content. Their values are fixed runtime semantics, not entries
    // in the authored declaration list.
    hash_str(hasher, "player-faction-index");
    hash_faction_scalar(hasher, PLAYER_FACTION_INDEX);
    hash_str(hasher, "default-enemy-faction-index");
    hash_faction_scalar(hasher, DEFAULT_ENEMY_FACTION_INDEX);
    hash_str(hasher, "same-faction-default-sentiment");
    hash_faction_scalar(hasher, SAME_FACTION_DEFAULT_SENTIMENT);
    hash_str(hasher, "cross-faction-default-sentiment");
    hash_faction_scalar(hasher, CROSS_FACTION_DEFAULT_SENTIMENT);
    hash_str(hasher, "default-retaliation-tolerance");
    hash_faction_scalar(hasher, DEFAULT_RETALIATION_TOLERANCE);

    let compatibility = factions.compatibility_snapshot();
    hash_str(hasher, "faction-sentiment-decay-default");
    hash_faction_scalar(hasher, compatibility.faction_sentiment_decay());
    let descriptors = compatibility.descriptors();
    hash_len(hasher, descriptors.len());
    for (offset, descriptor) in descriptors.iter().enumerate() {
        hash_len(hasher, offset + 2);
        hash_faction_descriptor(hasher, descriptor);
    }

    let override_count = compatibility
        .relationships()
        .filter_map(|relationship| {
            canonical_faction_override(relationship, compatibility.faction_sentiment_decay())
        })
        .count();
    hash_len(hasher, override_count);
    for (from, to, sentiment, tolerance, decay) in
        compatibility.relationships().filter_map(|relationship| {
            canonical_faction_override(relationship, compatibility.faction_sentiment_decay())
        })
    {
        hash_len(hasher, from);
        hash_len(hasher, to);
        hash_faction_scalar(hasher, sentiment);
        hash_faction_scalar(hasher, tolerance);
        hash_faction_scalar(hasher, decay);
    }

    hash_friendly_fire(hasher, compatibility.friendly_fire());
}

/// Rows are canonical, and a pair row equal to the default row its pair would
/// take is dropped, so encodings that behave alike hash alike. A table equal
/// to the engine's adds nothing, which keeps the digest of a mod that authors
/// no rows unchanged.
fn hash_friendly_fire(hasher: &mut blake3::Hasher, friendly_fire: FriendlyFireCompatibility<'_>) {
    let same_faction = friendly_fire.same_faction();
    let cross_faction = friendly_fire.cross_faction();
    let rows = || {
        friendly_fire.rows().filter(move |(from, to, row)| {
            *row != if from == to {
                same_faction
            } else {
                cross_faction
            }
        })
    };
    let row_count = rows().count();
    if row_count == 0
        && *same_faction == FriendlyFireRow::ENGINE_SAME_FACTION
        && *cross_faction == FriendlyFireRow::ENGINE_CROSS_FACTION
    {
        return;
    }
    hash_str(hasher, "friendly-fire");
    hash_friendly_fire_row(hasher, same_faction);
    hash_friendly_fire_row(hasher, cross_faction);
    hash_len(hasher, row_count);
    for (from, to, row) in rows() {
        hash_len(hasher, from);
        hash_len(hasher, to);
        hash_friendly_fire_row(hasher, row);
    }
}

fn hash_friendly_fire_row(hasher: &mut blake3::Hasher, row: &FriendlyFireRow) {
    hash_faction_scalar(hasher, row.damage());
    hash_faction_scalar(hasher, row.knockback());
    match row.dispatch() {
        FriendlyFireDispatch::All => {
            hasher.update(&[0]);
        }
        FriendlyFireDispatch::None => {
            hasher.update(&[1]);
        }
        FriendlyFireDispatch::Types(names) => {
            hasher.update(&[2]);
            hash_strings(hasher, names);
        }
    }
    hasher.update(&[match row.shots() {
        FriendlyFireShots::Pass => 0,
        FriendlyFireShots::Stop => 1,
        FriendlyFireShots::Derived => 2,
    }]);
}

fn hash_faction_descriptor(hasher: &mut blake3::Hasher, descriptor: &FactionDescriptor) {
    let FactionDescriptor { name } = descriptor;
    hash_str(hasher, name);
}

fn canonical_faction_override(
    (from, to, relationship): (usize, usize, FactionRelationship),
    faction_sentiment_decay: f32,
) -> Option<(usize, usize, f32, f32, f32)> {
    let FactionRelationship {
        sentiment,
        tolerance,
        decay,
    } = relationship;
    let sentiment = canonical_faction_scalar(sentiment);
    let tolerance = canonical_faction_scalar(tolerance.unwrap_or(DEFAULT_RETALIATION_TOLERANCE));
    let decay = canonical_faction_scalar(decay.unwrap_or(faction_sentiment_decay));
    let default_sentiment = if from == to {
        SAME_FACTION_DEFAULT_SENTIMENT
    } else {
        CROSS_FACTION_DEFAULT_SENTIMENT
    };
    if sentiment == default_sentiment
        && tolerance == DEFAULT_RETALIATION_TOLERANCE
        && decay == canonical_faction_scalar(faction_sentiment_decay)
    {
        None
    } else {
        Some((from, to, sentiment, tolerance, decay))
    }
}

fn canonical_faction_scalar(value: f32) -> f32 {
    if value == 0.0 {
        return 0.0;
    }
    value
}

fn hash_faction_scalar(hasher: &mut blake3::Hasher, value: f32) {
    hash_f32(hasher, canonical_faction_scalar(value));
}

fn hash_lane<T>(
    hasher: &mut blake3::Hasher,
    entries: &[T],
    hash_entry: fn(&mut blake3::Hasher, &T),
) {
    let mut digests: Vec<[u8; 32]> = entries
        .iter()
        .map(|entry| {
            let mut entry_hasher = blake3::Hasher::new();
            hash_entry(&mut entry_hasher, entry);
            *entry_hasher.finalize().as_bytes()
        })
        .collect();
    digests.sort_unstable();

    hash_len(hasher, digests.len());
    for digest in digests {
        hasher.update(&digest);
    }
}

fn hash_trigger_event_descriptor(hasher: &mut blake3::Hasher, descriptor: &TriggerEventDescriptor) {
    let TriggerEventDescriptor {
        tag,
        event,
        fire,
        levels,
    } = descriptor;
    hash_str(hasher, tag);
    hash_str(hasher, event);
    hash_strings(hasher, fire);
    hash_strings(hasher, levels);
}

fn hash_trigger_pool_descriptor(hasher: &mut blake3::Hasher, descriptor: &TriggerPoolDescriptor) {
    let TriggerPoolDescriptor { tag, arm, levels } = descriptor;
    hash_str(hasher, tag);
    hash_trigger_pool_arm(hasher, arm);
    hash_strings(hasher, levels);
}

fn hash_trigger_pool_arm(hasher: &mut blake3::Hasher, arm: &TriggerPoolArm) {
    match arm {
        TriggerPoolArm::Count(count) => {
            hasher.update(&[0]);
            hash_u32(hasher, *count);
        }
        TriggerPoolArm::Percentage(percentage) => {
            hasher.update(&[1]);
            hash_f64(hasher, *percentage);
        }
    }
}

fn hash_scoped_crossing(hasher: &mut blake3::Hasher, scoped: &ScopedCrossing) {
    let ScopedCrossing { crossing, levels } = scoped;
    hash_crossing_descriptor(hasher, crossing);
    hash_strings(hasher, levels);
}

fn hash_crossing_descriptor(hasher: &mut blake3::Hasher, descriptor: &CrossingDescriptor) {
    let CrossingDescriptor {
        slot,
        condition,
        max,
        edge,
        fire,
    } = descriptor;
    hash_option_string(hasher, slot);
    hash_crossing_condition(hasher, condition);
    hash_f32(hasher, *max);
    hash_option_string(hasher, edge);
    hash_strings(hasher, fire);
}

fn hash_crossing_condition(hasher: &mut blake3::Hasher, condition: &CrossingCondition) {
    match condition {
        CrossingCondition::Below { threshold } => {
            hasher.update(&[0]);
            hash_f32(hasher, *threshold);
        }
        CrossingCondition::Above { threshold } => {
            hasher.update(&[1]);
            hash_f32(hasher, *threshold);
        }
        CrossingCondition::Ir(node) => {
            hasher.update(&[2]);
            hash_ir_node(hasher, node);
        }
    }
}

fn hash_option_string(hasher: &mut blake3::Hasher, value: &Option<String>) {
    match value {
        Some(value) => {
            hasher.update(&[1]);
            hash_str(hasher, value);
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn hash_strings(hasher: &mut blake3::Hasher, values: &[String]) {
    hash_len(hasher, values.len());
    for value in values {
        hash_str(hasher, value);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::fmt::Write as _;
    use std::fs;
    use std::path::PathBuf;

    use postretro_entities::slot_table::StoreDeclarationSet;
    use postretro_entities::{
        AirParams, BehaviorActivityDescriptor, BehaviorGraphDescriptor, BehaviorGraphEnvelope,
        CapsuleParams, EntityTypeDescriptor, FactionRegistry, FactionSentimentDescriptor,
        FactionSentimentState, FallParams, FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor,
        FriendlyFireRowDescriptor, GroundParams, HealthDescriptor, ImpactEventDescriptor,
        MeshDescriptor, MotionVerb, PlayerMovementDescriptor, PrimitiveDescriptor,
        ReactionDescriptor, ScopedReaction, SlopeParams, SpeedParams, WeaponDescriptor,
    };
    use postretro_foundation::ir::{IrNode, IrValue};
    use postretro_scripting_core::data_descriptors::{ModFontAssets, ModThemeTokens};
    use postretro_scripting_core::runtime::{ModManifestResult, ModRenderProfile};

    use super::*;

    const BLESS_ENV: &str = "POSTRETRO_BLESS_COMPATIBILITY_FIXTURES";
    const FIXTURE_DIGEST_HEX: &str =
        "24415e7b59960ace6b8768ed2009a4ee4ccc3a3d6f2538f4f015319e1401ff40";

    fn events() -> Vec<TriggerEventDescriptor> {
        vec![
            TriggerEventDescriptor {
                tag: "level-start".to_string(),
                event: "entered".to_string(),
                fire: vec!["raise-gate".to_string(), "play-sting".to_string()],
                levels: vec!["arena".to_string()],
            },
            TriggerEventDescriptor {
                tag: "level-start".to_string(),
                event: "after-entered".to_string(),
                fire: vec!["arm-pool".to_string()],
                levels: Vec::new(),
            },
        ]
    }

    fn pools() -> Vec<TriggerPoolDescriptor> {
        vec![
            TriggerPoolDescriptor {
                tag: "ambushes".to_string(),
                arm: TriggerPoolArm::Percentage(0.125),
                levels: vec!["arena".to_string()],
            },
            TriggerPoolDescriptor {
                tag: "rewards".to_string(),
                arm: TriggerPoolArm::Count(3),
                levels: Vec::new(),
            },
        ]
    }

    fn crossing(condition: CrossingCondition) -> ScopedCrossing {
        ScopedCrossing {
            crossing: CrossingDescriptor {
                slot: Some("player.shield".to_string()),
                condition,
                max: 100.0,
                edge: Some("both".to_string()),
                fire: vec!["shield-warning".to_string()],
            },
            levels: vec!["arena".to_string()],
        }
    }

    fn crossings() -> Vec<ScopedCrossing> {
        vec![
            crossing(CrossingCondition::Below { threshold: 0.25 }),
            crossing(CrossingCondition::Ir(IrNode::Gt {
                a: Box::new(IrNode::Input {
                    name: "player.speed".to_string(),
                    owner: None,
                }),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(3.5),
                }),
            })),
        ]
    }

    fn digest() -> [u8; 32] {
        mod_compatibility_digest(
            &FactionRegistry::default(),
            &events(),
            &pools(),
            &crossings(),
        )
    }

    fn manifest() -> ModManifestResult {
        ModManifestResult {
            name: "Digest fixture".to_string(),
            id: "com.postretro.digest-fixture".to_string(),
            version: "1.0.0".to_string(),
            input: None,
            render: ModRenderProfile::default(),
            movers: Default::default(),
            audio: Default::default(),
            switching: Default::default(),
            default_viewmodel_motion: None,
            default_weapon_placement: None,
            dropped_wieldables: Default::default(),
            item_spawns: Default::default(),
            entities: vec![entity_descriptor()],
            factions: FactionRegistry::default(),
            sentiment: Vec::new(),
            faction_sentiment_decay: 0.0,
            entity_faction_names: vec![None],
            fluids: Default::default(),
            ghost_styles: Default::default(),
            particles: Default::default(),
            surfaces: Default::default(),
            impact_defaults: Default::default(),
            ui_trees: Vec::new(),
            presentation_templates: Vec::new(),
            presentation_overlays: Vec::new(),
            theme: ModThemeTokens::default(),
            frontend: None,
            ui_images: Default::default(),
            loading: Default::default(),
            saves: Default::default(),
            fonts: ModFontAssets::default(),
            maps: Vec::new(),
            reactions: Vec::new(),
            crossings: crossings(),
            events: Vec::new(),
            trigger_events: events(),
            trigger_pools: pools(),
            default_npc_life_states: None,
            corpse_budget: None,
            npc_events: Vec::new(),
            player_events: Vec::new(),
            store_declarations: StoreDeclarationSet::default(),
            defense: Default::default(),
            attack_budgets: Default::default(),
            resources: Default::default(),
            transactions: Default::default(),
            player_requests: Default::default(),
        }
    }

    fn manifest_digest(manifest: &ModManifestResult) -> [u8; 32] {
        let mut registry = DataRegistry::new();
        for entity in manifest.entities.clone() {
            registry.upsert_entity_type(entity);
        }
        registry.replace_factions(
            manifest.factions.clone(),
            &mut FactionSentimentState::default(),
            &mut postretro_entities::FriendlyFireState::default(),
        );
        registry.replace_global_reactions(manifest.reactions.clone());
        registry.replace_global_crossings(manifest.crossings.clone());
        registry.replace_global_trigger_events(manifest.trigger_events.clone());
        registry.replace_global_trigger_pools(manifest.trigger_pools.clone());
        registry.replace_fluids(manifest.fluids.clone());
        registry.replace_ghost_styles(manifest.ghost_styles.clone());
        registry.replace_particles(manifest.particles.clone());
        registry.replace_surfaces(manifest.surfaces.clone());
        registry.replace_impact_defaults(manifest.impact_defaults.clone());
        registry.attack_budgets = std::sync::Arc::new(manifest.attack_budgets.clone());
        registry.default_npc_life_states = manifest.default_npc_life_states.clone();
        registry.corpse_budget = manifest.corpse_budget;
        registry.rebuild_life_state_table();
        mod_compatibility_digest_from_registry(&registry)
    }

    pub(crate) fn entity_descriptor() -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("fixture-entity".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    /// A complete player movement descriptor; shared with the sound tests.
    pub(crate) fn movement_descriptor() -> PlayerMovementDescriptor {
        PlayerMovementDescriptor {
            sounds: None,
            shared: SlopeParams::footing_only(48.0).into(),
            capsule: CapsuleParams {
                radius: 0.4,
                half_height: 0.8,
                eye_height: 0.5,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 4.0,
                    run: 7.0,
                    crouch: 2.0,
                },
                accel: 18.0,
                step_height: 0.35,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 0.25,
                accel: 3.0,
                max_control_speed: 8.0,
                bunny_hop: true,
                jumps: 2,
                jump_velocity: 5.5,
                climb_jump_cap: 5.5,
                jump_ceiling: 1.5,
            },
            fall: FallParams {
                terminal_velocity: 42.0,
            },
            stuck_stop_enabled: true,
            stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
            dash: None,
            forgiveness: None,
            crouch: None,
            slide: None,
            swim: None,
            vault: None,
            view_feel: None,
        }
    }

    fn behavior_descriptor() -> BehaviorGraphDescriptor {
        BehaviorGraphDescriptor {
            ai: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "idle".to_string(),
                activities: BTreeMap::from([(
                    "idle".to_string(),
                    BehaviorActivityDescriptor {
                        pose: None,
                        flinch_to: None,
                        staggered: false,
                        passes: None,
                        sound: None,
                        animation: Some("idle".to_string()),
                        motion: Some(MotionVerb::Hold),
                        action: None,
                        on_enter: None,
                        facing: None,
                        reposition: None,
                        attack_turn: None,
                        speed: None,
                        layers: BTreeMap::new(),
                    },
                )]),
                transitions: BTreeMap::new(),
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: Default::default(),
            engagement_radius: None,
            move_speed: 3.0,
        }
    }

    fn entity_descriptor_edits() -> Vec<(&'static str, EntityTypeDescriptor)> {
        use postretro_entities::data_descriptors::{
            EquipmentEntryDescriptor, EquipmentSetDescriptor, QuickMeleeChoice,
        };

        let mut movement = entity_descriptor();
        movement.movement = Some(movement_descriptor());

        let mut weapon = entity_descriptor();
        weapon.weapon = Some(WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage: 10.0,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range: 64.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                100.0,
            ),
            secondary: None,
            resolution: postretro_entities::ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: None,
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            quick_melee: Default::default(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            ammo: None,
            heat: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        });

        let mut weapon_quick_melee = weapon.clone();
        weapon_quick_melee.weapon.as_mut().unwrap().quick_melee = QuickMeleeChoice::Off;

        let mut weapon_speed = entity_descriptor();
        weapon_speed.movement = Some(movement_descriptor());
        weapon_speed.weapon_speed = Some(postretro_foundation::WeaponSpeedDescriptor {
            switch: Some(postretro_foundation::NumberOrIr::Literal(1.25)),
            reload: None,
            attack: None,
        });

        let mut inventory = entity_descriptor();
        inventory.inventory = Some(postretro_entities::InventoryDescriptor {
            quick_melee: Default::default(),
            loadout: vec!["fixture-weapon".to_string()],
            slots: None,
            when_full: Default::default(),
        });

        let mut quick_melee = inventory.clone();
        quick_melee.inventory.as_mut().unwrap().quick_melee = QuickMeleeChoice::Off;

        let mut health = entity_descriptor();
        health.health = Some(HealthDescriptor {
            max: 100.0,
            hitbox: None,
            zone_multipliers: HashMap::new(),
            ..Default::default()
        });

        let mut behavior = entity_descriptor();
        behavior.behavior = Some(std::sync::Arc::new(behavior_descriptor()));

        let kit = EquipmentEntryDescriptor {
            set: EquipmentSetDescriptor {
                name: "rifleKit".to_string(),
                weapons: vec!["fixture-weapon".to_string()],
                wield: None,
                gear: Vec::new(),
                layers: Vec::new(),
            },
            weight: 1.0,
        };
        let mut equipment = behavior.clone();
        equipment.equipment = Some(vec![kit]);

        let mut canonical_name = entity_descriptor();
        canonical_name.canonical_name = Some("changed-fixture-entity".to_string());

        let mut presentation = entity_descriptor();
        presentation.mesh = Some(MeshDescriptor {
            model: "models/fixture.glb".to_string(),
            shadow_only: false,
            attachments: HashMap::new(),
            shadow_bias_scale: 1.0,
            animations: HashMap::new(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow: None,
        });

        vec![
            ("movement", movement),
            ("weapon", weapon),
            ("weapon_quick_melee", weapon_quick_melee),
            ("weapon_speed", weapon_speed),
            ("inventory", inventory),
            ("quick_melee", quick_melee),
            ("health", health),
            ("behavior", behavior),
            ("equipment", equipment),
            ("canonical_name", canonical_name),
            ("presentation", presentation),
        ]
    }

    #[test]
    fn digest_is_order_independent_within_each_lane() {
        let events = events();
        let pools = pools();
        let crossings = crossings();
        let factions = FactionRegistry::default();
        let expected = mod_compatibility_digest(&factions, &events, &pools, &crossings);

        let mut reversed_events = events;
        let mut reversed_pools = pools;
        let mut reversed_crossings = crossings;
        reversed_events.reverse();
        reversed_pools.reverse();
        reversed_crossings.reverse();

        assert_eq!(
            expected,
            mod_compatibility_digest(
                &factions,
                &reversed_events,
                &reversed_pools,
                &reversed_crossings,
            )
        );
    }

    #[test]
    fn digest_changes_for_faction_identity_order_and_relationship_edits() {
        fn factions(names: [&str; 2], sentiment: f32, tolerance: f32) -> FactionRegistry {
            FactionRegistry::from_descriptors(
                names
                    .into_iter()
                    .map(|name| FactionDescriptor {
                        name: name.to_string(),
                    })
                    .collect(),
            )
            .and_then(|registry| {
                registry.with_sentiments([FactionSentimentDescriptor {
                    from_faction: "cabal".to_string(),
                    to_faction: "resistance".to_string(),
                    sentiment,
                    tolerance: Some(tolerance),
                    decay: None,
                }])
            })
            .expect("valid faction digest fixture")
        }

        let mut baseline = manifest();
        baseline.factions = factions(["cabal", "resistance"], -1.0, 0.25);
        let expected = manifest_digest(&baseline);

        let mut changed = baseline.clone();
        changed.factions = factions(["cabal", "resistance"], -0.5, 0.25);
        assert_ne!(expected, manifest_digest(&changed));

        let mut changed = baseline.clone();
        changed.factions = factions(["cabal", "resistance"], -1.0, 0.5);
        assert_ne!(expected, manifest_digest(&changed));

        let mut changed = baseline;
        changed.factions = factions(["resistance", "cabal"], -1.0, 0.25);
        assert_ne!(expected, manifest_digest(&changed));
    }

    #[test]
    fn digest_tracks_resolved_faction_sentiment_decay_content() {
        fn factions(pair_decay: Option<f32>) -> FactionRegistry {
            FactionRegistry::from_descriptors(vec![
                FactionDescriptor {
                    name: "cabal".to_string(),
                },
                FactionDescriptor {
                    name: "resistance".to_string(),
                },
            ])
            .expect("valid factions")
            .with_sentiment_decay(0.1)
            .expect("valid global decay")
            .with_sentiments([FactionSentimentDescriptor {
                from_faction: "cabal".to_string(),
                to_faction: "resistance".to_string(),
                sentiment: -1.0,
                tolerance: Some(f32::MAX),
                decay: pair_decay,
            }])
            .expect("valid pair decay")
        }

        assert_ne!(
            mod_compatibility_digest(&FactionRegistry::default(), &[], &[], &[]),
            mod_compatibility_digest(
                &FactionRegistry::default()
                    .with_sentiment_decay(0.1)
                    .expect("valid global decay"),
                &[],
                &[],
                &[],
            ),
            "the global decay default is baseline content"
        );
        assert_ne!(
            mod_compatibility_digest(&factions(None), &[], &[], &[]),
            mod_compatibility_digest(&factions(Some(0.25)), &[], &[], &[]),
            "a pair override changes the resolved decay policy"
        );
        assert_eq!(
            mod_compatibility_digest(&factions(None), &[], &[], &[]),
            mod_compatibility_digest(&factions(Some(0.1)), &[], &[], &[]),
            "an override equal to the global default is semantically identical"
        );
    }

    fn faction_registry(
        names: &[&str],
        relationships: &[(&str, &str, f32, f32)],
    ) -> FactionRegistry {
        FactionRegistry::from_descriptors(
            names
                .iter()
                .map(|name| FactionDescriptor {
                    name: (*name).to_string(),
                })
                .collect(),
        )
        .and_then(|registry| {
            registry.with_sentiments(
                relationships
                    .iter()
                    .map(
                        |(from, to, sentiment, tolerance)| FactionSentimentDescriptor {
                            from_faction: (*from).to_string(),
                            to_faction: (*to).to_string(),
                            sentiment: *sentiment,
                            tolerance: Some(*tolerance),
                            decay: None,
                        },
                    )
                    .collect::<Vec<_>>(),
            )
        })
        .expect("valid faction digest fixture")
    }

    #[test]
    fn digest_constructs_from_large_sparse_faction_registry() {
        // Regression: hashing the resolved N x N relationship matrix made a
        // valid large sparse registry impractical to digest during startup.
        let descriptors = (0..16_384)
            .map(|index| FactionDescriptor {
                name: format!("faction-{index}"),
            })
            .collect();
        let baseline = FactionRegistry::from_descriptors(descriptors)
            .expect("large faction registry remains within exact f32 indices");
        let changed = baseline
            .clone()
            .with_sentiments([FactionSentimentDescriptor {
                from_faction: "faction-16383".to_string(),
                to_faction: "faction-0".to_string(),
                sentiment: 0.5,
                tolerance: Some(2.0),
                decay: None,
            }])
            .expect("one sparse override resolves");

        assert_ne!(
            mod_compatibility_digest(&baseline, &[], &[], &[]),
            mod_compatibility_digest(&changed, &[], &[], &[]),
        );
    }

    #[test]
    fn digest_canonicalizes_sparse_relationship_declaration_order() {
        let first = faction_registry(
            &["cabal", "resistance", "wild"],
            &[
                ("cabal", "resistance", -0.75, 4.0),
                ("wild", "cabal", 0.25, 8.0),
            ],
        );
        let reversed = faction_registry(
            &["cabal", "resistance", "wild"],
            &[
                ("wild", "cabal", 0.25, 8.0),
                ("cabal", "resistance", -0.75, 4.0),
            ],
        );

        assert_eq!(
            mod_compatibility_digest(&first, &[], &[], &[]),
            mod_compatibility_digest(&reversed, &[], &[], &[]),
        );
    }

    #[test]
    fn digest_treats_signed_zero_relationship_scalars_as_equivalent() {
        let positive = faction_registry(
            &["cabal", "resistance"],
            &[("cabal", "resistance", 0.0, 0.0)],
        );
        let negative = faction_registry(
            &["cabal", "resistance"],
            &[("cabal", "resistance", -0.0, -0.0)],
        );

        assert_eq!(
            mod_compatibility_digest(&positive, &[], &[], &[]),
            mod_compatibility_digest(&negative, &[], &[], &[]),
        );
    }

    #[test]
    fn digest_omits_explicit_semantic_default_relationships() {
        let omitted = faction_registry(&["cabal", "resistance"], &[]);
        let explicit = faction_registry(
            &["cabal", "resistance"],
            &[
                ("cabal", "cabal", 0.0, f32::MAX),
                ("cabal", "resistance", -1.0, f32::MAX),
            ],
        );

        assert_eq!(
            mod_compatibility_digest(&omitted, &[], &[], &[]),
            mod_compatibility_digest(&explicit, &[], &[], &[]),
        );
    }

    fn friendly_fire_registry(
        rows: &[(&str, &str, FriendlyFireRowDescriptor)],
        defaults: FriendlyFireDefaultsDescriptor,
    ) -> FactionRegistry {
        faction_registry(&["drones", "raiders"], &[])
            .with_friendly_fire(
                rows.iter()
                    .map(|(from, to, row)| FriendlyFireDescriptor {
                        from_faction: (*from).to_string(),
                        to_faction: (*to).to_string(),
                        row: row.clone(),
                    })
                    .collect::<Vec<_>>(),
                &defaults,
            )
            .expect("valid friendly-fire digest fixture")
    }

    fn faction_digest(factions: &FactionRegistry) -> [u8; 32] {
        mod_compatibility_digest(factions, &[], &[], &[])
    }

    #[test]
    fn digest_is_byte_stable_for_a_friendly_fire_table_equal_to_the_engines() {
        let omitted = faction_registry(&["drones", "raiders"], &[]);
        let written_out = friendly_fire_registry(
            &[
                ("drones", "drones", FriendlyFireRowDescriptor::damage(0.0)),
                ("drones", "raiders", FriendlyFireRowDescriptor::damage(1.0)),
            ],
            FriendlyFireDefaultsDescriptor {
                same_faction: Some(FriendlyFireRowDescriptor::damage(0.0)),
                cross_faction: Some(FriendlyFireRowDescriptor::damage(1.0)),
            },
        );
        assert_eq!(faction_digest(&omitted), faction_digest(&written_out));
        assert_eq!(
            faction_digest(&FactionRegistry::default()),
            faction_digest(
                &FactionRegistry::default()
                    .with_friendly_fire(
                        Vec::<FriendlyFireDescriptor>::new(),
                        &FriendlyFireDefaultsDescriptor::default(),
                    )
                    .expect("an empty table is valid")
            ),
            "a mod that authors no rows keeps its digest"
        );
    }

    #[test]
    fn digest_canonicalizes_friendly_fire_encodings() {
        let half = |knockback: Option<f32>| {
            friendly_fire_registry(
                &[(
                    "drones",
                    "raiders",
                    FriendlyFireRowDescriptor {
                        knockback,
                        ..FriendlyFireRowDescriptor::damage(0.5)
                    },
                )],
                FriendlyFireDefaultsDescriptor::default(),
            )
        };
        assert_eq!(
            faction_digest(&half(None)),
            faction_digest(&half(Some(0.5)))
        );

        let dispatch = |dispatch: FriendlyFireDispatch| {
            friendly_fire_registry(
                &[(
                    "raiders",
                    "raiders",
                    FriendlyFireRowDescriptor {
                        knockback: Some(1.0),
                        dispatch: Some(dispatch),
                        ..FriendlyFireRowDescriptor::damage(0.0)
                    },
                )],
                FriendlyFireDefaultsDescriptor::default(),
            )
        };
        assert_eq!(
            faction_digest(&dispatch(FriendlyFireDispatch::Types(Vec::new()))),
            faction_digest(&dispatch(FriendlyFireDispatch::None)),
        );

        let pair_equal_to_mod_default = friendly_fire_registry(
            &[("drones", "raiders", FriendlyFireRowDescriptor::damage(0.5))],
            FriendlyFireDefaultsDescriptor {
                same_faction: None,
                cross_faction: Some(FriendlyFireRowDescriptor::damage(0.5)),
            },
        );
        let mod_default_only = friendly_fire_registry(
            &[],
            FriendlyFireDefaultsDescriptor {
                same_faction: None,
                cross_faction: Some(FriendlyFireRowDescriptor::damage(0.5)),
            },
        );
        assert_eq!(
            faction_digest(&pair_equal_to_mod_default),
            faction_digest(&mod_default_only),
        );
    }

    #[test]
    fn digest_changes_for_friendly_fire_rows_and_default_rows() {
        let baseline = faction_digest(&faction_registry(&["drones", "raiders"], &[]));
        let changed = [
            friendly_fire_registry(
                &[("raiders", "raiders", FriendlyFireRowDescriptor::damage(1.0))],
                FriendlyFireDefaultsDescriptor::default(),
            ),
            friendly_fire_registry(
                &[("drones", "raiders", FriendlyFireRowDescriptor::damage(0.5))],
                FriendlyFireDefaultsDescriptor::default(),
            ),
            friendly_fire_registry(
                &[(
                    "drones",
                    "drones",
                    FriendlyFireRowDescriptor {
                        dispatch: Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
                        ..FriendlyFireRowDescriptor::damage(0.0)
                    },
                )],
                FriendlyFireDefaultsDescriptor::default(),
            ),
            friendly_fire_registry(
                &[],
                FriendlyFireDefaultsDescriptor {
                    same_faction: Some(FriendlyFireRowDescriptor {
                        shots: Some(FriendlyFireShots::Stop),
                        ..FriendlyFireRowDescriptor::damage(0.0)
                    }),
                    cross_faction: None,
                },
            ),
            friendly_fire_registry(
                &[],
                FriendlyFireDefaultsDescriptor {
                    same_faction: None,
                    cross_faction: Some(FriendlyFireRowDescriptor::damage(0.5)),
                },
            ),
        ];
        let digests: Vec<_> = changed.iter().map(faction_digest).collect();
        for (index, digest) in digests.iter().enumerate() {
            assert_ne!(*digest, baseline, "table {index} must change the digest");
            for other in &digests[index + 1..] {
                assert_ne!(digest, other, "distinct tables must hash apart");
            }
        }
    }

    #[test]
    fn digest_changes_for_crossing_event_and_pool_edits() {
        let baseline = digest();

        let mut changed_crossings = crossings();
        changed_crossings[0].crossing.condition = CrossingCondition::Below { threshold: 0.5 };
        assert_ne!(
            baseline,
            mod_compatibility_digest(
                &FactionRegistry::default(),
                &events(),
                &pools(),
                &changed_crossings,
            )
        );

        let mut changed_crossings = crossings();
        changed_crossings[0].crossing.edge = None;
        assert_ne!(
            baseline,
            mod_compatibility_digest(
                &FactionRegistry::default(),
                &events(),
                &pools(),
                &changed_crossings,
            )
        );

        let mut changed_crossings = crossings();
        changed_crossings[1].crossing.condition = CrossingCondition::Ir(IrNode::Ge {
            a: Box::new(IrNode::Input {
                name: "player.speed".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(3.5),
            }),
        });
        assert_ne!(
            baseline,
            mod_compatibility_digest(
                &FactionRegistry::default(),
                &events(),
                &pools(),
                &changed_crossings,
            )
        );

        let mut changed_events = events();
        changed_events[0].event = "entered-late".to_string();
        assert_ne!(
            baseline,
            mod_compatibility_digest(
                &FactionRegistry::default(),
                &changed_events,
                &pools(),
                &crossings(),
            )
        );

        let mut changed_pools = pools();
        changed_pools[0].arm = TriggerPoolArm::Percentage(0.25);
        assert_ne!(
            baseline,
            mod_compatibility_digest(
                &FactionRegistry::default(),
                &events(),
                &changed_pools,
                &crossings(),
            )
        );
    }

    #[test]
    fn digest_ignores_declared_entity_descriptor_lanes() {
        let baseline = manifest();
        let expected = manifest_digest(&baseline);

        for (field, entity) in entity_descriptor_edits() {
            let mut changed = baseline.clone();
            changed.entities = vec![entity];
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "entity descriptor {field} is intentionally outside the mod digest"
            );
        }
    }

    #[test]
    fn compatibility_digest_ignores_npc_life_states_and_corpse_budget() {
        use std::{
            collections::BTreeSet,
            net::{Ipv4Addr, UdpSocket},
            time::Duration,
        };

        use postretro_entities::{LifeStatesDescriptor, NpcBody, NpcLifeStateProfile};
        use postretro_net::{
            transport::{HandshakeOutcome, NetClient, NetServer},
            wire::{ConnectClaim, PlayerClaimId, RevealedLevel, encode_connect_claim},
        };

        let mut baseline = manifest();
        let mut npc = entity_descriptor();
        npc.behavior = Some(std::sync::Arc::new(behavior_descriptor()));
        baseline.entities = vec![npc];
        let life_states = LifeStatesDescriptor {
            initial: "alive".into(),
            states: Default::default(),
            npc_states: std::collections::BTreeMap::from([
                ("alive".into(), NpcLifeStateProfile::default()),
                (
                    "dead".into(),
                    NpcLifeStateProfile {
                        body: NpcBody::Corpse,
                        shots_pass: true,
                        splash_pass: false,
                    },
                ),
            ])
            .into(),
            rejoin: Default::default(),
            state_ids: Default::default(),
            table_revision: 0,
        };
        let mut budget = baseline.clone();
        budget.corpse_budget = Some(1);
        let mut descriptor = baseline.clone();
        descriptor.entities[0].life_states = Some(life_states.clone());
        let mut defaults = baseline.clone();
        defaults.default_npc_life_states = Some(life_states);

        let level = "e10-compatibility";
        let level_digest = [7; 32];
        let start = Duration::from_secs(1);
        let step = Duration::from_millis(16);
        let host_socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = host_socket.local_addr().unwrap();
        let digest = manifest_digest(&baseline);
        let mut server = NetServer::new(host_socket, address, 3, start, None).unwrap();
        server.set_mod_identity(baseline.id, baseline.version);
        server.set_mod_digest(Some(digest));
        server.set_level_parity(Some((level.into(), level_digest)));
        server.set_revealed_level(Some(level.into()));
        let mut clients = [
            (1_u8, "corpse budget", budget),
            (2, "descriptor NPC life states", descriptor),
            (3, "mod default NPC life states", defaults),
        ]
        .map(|(id, lane, manifest)| {
            let client_digest = manifest_digest(&manifest);
            assert_eq!(digest, client_digest, "{lane} is host-only");
            let mut client = NetClient::new(
                UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap(),
                address,
                u64::from(id),
                start,
                None,
                Some(encode_connect_claim(&ConnectClaim {
                    player_id: PlayerClaimId([id; 16]),
                    display_name: format!("Runner {id}"),
                })),
            )
            .unwrap();
            client.set_mod_identity(manifest.id, manifest.version);
            client.set_mod_digest(Some(client_digest));
            client.set_level_parity(Some((level.into(), level_digest)));
            client.set_revealed_level(Some(RevealedLevel::new(level, None)));
            (u64::from(id), lane, client)
        });

        let mut admitted = BTreeSet::new();
        for _ in 0..128 {
            for (_, _, client) in &mut clients {
                client.update(step).unwrap();
            }
            let poll = server.update(step).unwrap();
            for outcome in poll.handshakes {
                match outcome {
                    HandshakeOutcome::Admitted { client_id } => {
                        admitted.insert(client_id);
                    }
                    HandshakeOutcome::Rejected { client_id, cause } => {
                        panic!("peer {client_id} was rejected: {cause:?}");
                    }
                    HandshakeOutcome::ParityHeld { .. } => {}
                }
            }
            if clients
                .iter()
                .all(|(id, _, _)| server.is_participating(*id))
            {
                break;
            }
        }
        for (id, lane, _) in clients {
            assert!(admitted.contains(&id), "peer differs only in {lane}");
            assert!(server.is_participating(id), "parity holds despite {lane}");
        }
    }

    // B39: two manifests differing only in `attackTokens`, `attackBudgets`
    // or an attack's `draws` produce the same compatibility digest.
    #[test]
    fn compatibility_digest_ignores_attack_budget_fields() {
        use postretro_foundation::attack_budget::{AttackBudgetVocabulary, TokenDraw};

        let baseline = manifest_digest(&manifest());
        let melee = serde_json::json!({ "kind": "attackToken", "name": "melee" });
        let mut budgeted = manifest();
        budgeted.attack_budgets = AttackBudgetVocabulary::from_manifest(
            Some(&serde_json::json!([
                { "kind": "attackToken", "name": "melee", "budget": { "limit": 1, "refreshMs": 4000 } }
            ])),
            Some(&serde_json::json!({ "arena": [{ "token": melee, "limit": 2 }] })),
        )
        .expect("a valid registration");
        assert_eq!(
            baseline,
            manifest_digest(&budgeted),
            "attackTokens and attackBudgets"
        );

        let mut drawing = manifest();
        let mut behaved = entity_descriptor();
        let slam = |draws: Option<Vec<TokenDraw>>| postretro_foundation::AttackParams {
            draws,
            ..postretro_sim::scripting::builtins::data_archetype_test_fixtures::body_strike_attack(
                14.0, 3.0, 1800.0,
            )
        };
        let mut behavior = behavior_descriptor();
        behavior.attacks.insert(
            "slam".to_string(),
            slam(Some(vec![TokenDraw(
                serde_json::json!({ "token": melee, "cost": 2 }),
            )])),
        );
        behaved.behavior = Some(std::sync::Arc::new(behavior.clone()));
        let mut undrawn = entity_descriptor();
        behavior.attacks.insert("slam".to_string(), slam(None));
        undrawn.behavior = Some(std::sync::Arc::new(behavior));
        drawing.entities = vec![behaved];
        let mut plain = manifest();
        plain.entities = vec![undrawn];
        assert_eq!(
            manifest_digest(&plain),
            manifest_digest(&drawing),
            "attack draws"
        );
    }

    // Flipping a descriptor's `ghost` or a weapon's
    // `projectile.ghost` leaves the compatibility digest unchanged, so a peer
    // whose opt-ins differ is never demoted.
    #[test]
    fn digest_ignores_descriptor_and_projectile_ghost_opt_ins() {
        fn digest_with(ghost: bool, projectile_ghost: bool) -> [u8; 32] {
            let mut player = entity_descriptor();
            player.canonical_name = Some("player".to_string());
            player.ghost = ghost;
            let mut launcher = entity_descriptor();
            launcher.canonical_name = Some("rocket_launcher".to_string());
            let (_, weapon) = entity_descriptor_edits()
                .into_iter()
                .find(|(field, _)| *field == "weapon")
                .expect("weapon fixture");
            let mut weapon = weapon.weapon.expect("weapon fixture declares a weapon");
            weapon.resolution = postretro_entities::ResolutionMode::Projectile;
            weapon.projectile = Some(postretro_foundation::ProjectileDescriptor {
                speed: 30.0,
                radius: 0.1,
                lifetime_ms: 2_000.0,
                visual: postretro_foundation::ProjectileVisual {
                    body: postretro_foundation::ProjectileBodyVisual::Model {
                        model: "models/rocket.glb".to_string(),
                        glow: None,
                    },
                    trail: None,
                    light: None,
                    impact_light: None,
                },
                ghost: projectile_ghost,
            });
            launcher.weapon = Some(weapon);
            let mut manifest = manifest();
            manifest.entities = vec![player, launcher];
            manifest_digest(&manifest)
        }
        let baseline = digest_with(false, false);
        assert_eq!(baseline, digest_with(true, false), "descriptor ghost");
        assert_eq!(baseline, digest_with(false, true), "projectile.ghost");
        assert_eq!(baseline, digest_with(true, true), "both opt-ins");
    }

    #[test]
    fn digest_ignores_viewmodel_motion_on_a_weapon_and_as_the_mod_default() {
        let motion = Some(postretro_foundation::ViewmodelMotionDescriptor {
            lowered: Some(postretro_foundation::ViewmodelMotionGroup::Off),
            ..Default::default()
        });
        let digest_with = |weapon_motion, default_motion| {
            let (_, mut entity) = entity_descriptor_edits()
                .into_iter()
                .find(|(field, _)| *field == "weapon")
                .expect("weapon fixture");
            entity.weapon.as_mut().unwrap().viewmodel_motion = weapon_motion;
            let mut registry = DataRegistry::new();
            registry.replace_entity_types(vec![entity]);
            registry.set_default_viewmodel_motion(default_motion);
            mod_compatibility_digest_from_registry(&registry)
        };
        let baseline = digest_with(None, None);
        assert_eq!(baseline, digest_with(motion, None), "weapon profile");
        assert_eq!(baseline, digest_with(None, motion), "mod default");
    }

    #[test]
    fn digest_ignores_the_visual_heat_a_weapon_shows() {
        use postretro_foundation::{
            GLOW_WHITE, GlowLevel, PresentationEasing, UnchargedGlow, VisualHeat,
        };
        let level = |strength| GlowLevel {
            strength,
            color: GLOW_WHITE,
        };
        let digest_with = |heat_per_shot: Option<f32>| {
            let (_, mut entity) = entity_descriptor_edits()
                .into_iter()
                .find(|(field, _)| *field == "weapon")
                .expect("weapon fixture");
            entity.weapon.as_mut().unwrap().glow = heat_per_shot.map(|heat_per_shot| {
                UnchargedGlow::ByVisualHeat {
                    cold: level(0.05),
                    hot: level(1.0),
                    visual_heat: VisualHeat {
                        heat_per_shot,
                        hot_at: 100.0,
                        cool_per_second: 67.0,
                        cool_delay_ms: 250.0,
                        easing: PresentationEasing::EaseOut,
                    },
                }
                .into()
            });
            let mut registry = DataRegistry::new();
            registry.replace_entity_types(vec![entity]);
            mod_compatibility_digest_from_registry(&registry)
        };
        let baseline = digest_with(None);
        assert_eq!(baseline, digest_with(Some(12.5)));
        assert_eq!(baseline, digest_with(Some(50.0)));
    }

    fn fluid(name: &str, viscosity: f32) -> postretro_foundation::FluidDescriptor {
        postretro_foundation::FluidDescriptor {
            name: name.to_string(),
            viscosity,
            view_tint: [0.1, 0.3, 0.4, 0.35],
            muffle: 0.8,
            surface_opacity: 0.6,
            enter_sound: None,
            exit_sound: None,
            fog_distance: None,
            fog_color: None,
            wave_period: None,
            wave_amplitude: 8.0,
            wave_length: [64.0, 80.0],
            surface_reflectivity: 1.0,
            status: None,
        }
    }

    fn fluids(
        entries: Vec<postretro_foundation::FluidDescriptor>,
    ) -> postretro_foundation::FluidRegistry {
        postretro_foundation::FluidRegistry::from_declarations(
            "digest",
            entries.into_iter().map(Ok),
        )
    }

    fn ghost_styles(entries: Vec<(&str, f32, bool)>) -> postretro_foundation::GhostStyleRegistry {
        postretro_foundation::GhostStyleRegistry::from_declarations(
            "digest",
            entries.into_iter().map(|(name, opacity, audio)| {
                Ok(postretro_foundation::GhostStyleDescriptor {
                    name: name.to_string(),
                    style: postretro_foundation::GhostStyle {
                        opacity,
                        audio,
                        ..postretro_foundation::GhostStyle::FLOOR
                    },
                })
            }),
        )
    }

    // Ghost styles and `render.ghosts` are local presentation: peers whose
    // declarations differ agree on the digest, so the session admits both.
    #[test]
    fn digest_ignores_adding_removing_and_retuning_ghost_styles_and_render_ghosts() {
        let mut baseline = manifest();
        baseline.ghost_styles = ghost_styles(vec![("echo", 0.45, true), ("veil", 0.5, false)]);
        let expected = manifest_digest(&baseline);
        assert_eq!(
            expected,
            manifest_digest(&manifest()),
            "declaring styles at all leaves the digest unchanged"
        );

        for (edit, edited) in [
            (
                "added",
                vec![
                    ("echo", 0.45, true),
                    ("veil", 0.5, false),
                    ("shade", 0.2, false),
                ],
            ),
            ("removed", vec![("echo", 0.45, true)]),
            (
                "reordered",
                vec![("veil", 0.5, false), ("echo", 0.45, true)],
            ),
            ("retuned", vec![("echo", 0.9, false), ("veil", 0.5, false)]),
            ("cleared", Vec::new()),
        ] {
            let mut changed = baseline.clone();
            changed.ghost_styles = ghost_styles(edited);
            assert_ne!(changed.ghost_styles, baseline.ghost_styles, "{edit}");
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "{edit} ghost styles are intentionally outside the mod digest"
            );
        }

        let mut dithered = baseline.clone();
        dithered.render.ghosts = postretro_scripting_core::runtime::ModGhostTransparency::Dither;
        assert_eq!(expected, manifest_digest(&dithered), "render.ghosts");
    }

    // What a hit throws is local presentation: a client whose effects, surfaces
    // and answers differ from the host's still joins.
    #[test]
    fn digest_ignores_particles_surfaces_and_every_impact_answer() {
        use postretro_foundation::{
            DrawRange, ImpactBlock, ImpactDefaults, ParticleBlend, ParticleEffect,
            ParticleEffectRegistry, ParticleLayer, SurfaceDescriptor, SurfaceRegistry,
            WeaponImpactBlock, WeaponImpactThrow,
        };

        let mut plain = manifest();
        plain.entities = entity_descriptor_edits()
            .into_iter()
            .map(|(_, entity)| entity)
            .collect();
        let expected = manifest_digest(&plain);

        let mut thrown = plain.clone();
        thrown.particles = ParticleEffectRegistry::new(vec![ParticleEffect {
            name: "sparks".to_string(),
            layers: vec![ParticleLayer {
                burst: [4, 4],
                ..ParticleLayer::new(ParticleBlend::Additive, "spark", DrawRange::fixed(200.0))
            }]
            .into(),
        }]);
        thrown.surfaces = SurfaceRegistry::new(vec![SurfaceDescriptor {
            name: "metal".to_string(),
            textures: vec!["metal".to_string()],
            impact: ImpactBlock::throwing("sparks"),
        }]);
        thrown.impact_defaults = ImpactDefaults {
            surface: Some(ImpactBlock::throwing("sparks")),
            body: None,
        };
        thrown.render.particles.pixels_per_meter = 64.0;
        let mut answered = 0;
        for entity in &mut thrown.entities {
            if let Some(health) = &mut entity.health {
                health.impact = Some(ImpactBlock::throwing("sparks"));
                answered += 1;
            }
            if let Some(weapon) = &mut entity.weapon {
                weapon.impact = Some(WeaponImpactBlock {
                    particles: WeaponImpactThrow::Add("sparks".to_string()),
                });
                answered += 1;
            }
        }
        assert!(answered >= 2, "the fixture holds a body and a weapon");
        assert_eq!(expected, manifest_digest(&thrown));
    }

    // Fluid declarations never demote a client whose fluids differ from the host's.
    #[test]
    fn digest_ignores_adding_removing_reordering_and_retuning_fluids() {
        let mut baseline = manifest();
        baseline.fluids = fluids(vec![fluid("water", 2.0), fluid("sludge", 6.0)]);
        let expected = manifest_digest(&baseline);

        let mut retinted = fluid("water", 2.0);
        retinted.view_tint = [1.0, 0.0, 0.0, 1.0];
        retinted.enter_sound = Some("sfx/splash_in".to_string());
        for (edit, edited) in [
            (
                "added",
                vec![
                    fluid("water", 2.0),
                    fluid("sludge", 6.0),
                    fluid("lava", 9.0),
                ],
            ),
            ("removed", vec![fluid("water", 2.0)]),
            ("reordered", vec![fluid("sludge", 6.0), fluid("water", 2.0)]),
            ("retuned", vec![fluid("water", 3.5), fluid("sludge", 6.0)]),
            ("restyled", vec![retinted, fluid("sludge", 6.0)]),
            ("cleared", Vec::new()),
        ] {
            let mut changed = baseline.clone();
            changed.fluids = fluids(edited);
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "{edit} fluids are intentionally outside the mod digest"
            );
        }
    }

    // Fog, wave and reflectivity fields are local presentation: two
    // manifests that differ only there agree on the digest.
    #[test]
    fn digest_ignores_fluid_fog_and_wave_fields() {
        let murky = postretro_foundation::FluidDescriptor {
            fog_distance: Some(1.0),
            fog_color: Some([0.16, 0.22, 0.19]),
            wave_period: Some(63.0),
            wave_amplitude: 6.0,
            wave_length: [48.0, 80.0],
            ..fluid("water", 2.0)
        };
        let mut clear = manifest();
        clear.fluids = fluids(vec![fluid("water", 2.0), fluid("sludge", 2.0)]);
        let mut fogged = manifest();
        fogged.fluids = fluids(vec![murky, fluid("sludge", 2.0)]);
        assert_ne!(clear.fluids, fogged.fluids, "the manifests differ");
        assert_eq!(manifest_digest(&clear), manifest_digest(&fogged));

        // Acceptance row 28: only `surfaceReflectivity` differs.
        for reflectivity in [0.0, 2.0, 50.0] {
            let mut mirrored = manifest();
            mirrored.fluids = fluids(vec![
                postretro_foundation::FluidDescriptor {
                    surface_reflectivity: reflectivity,
                    ..fluid("water", 2.0)
                },
                fluid("sludge", 2.0),
            ]);
            assert_ne!(clear.fluids, mirrored.fluids, "the manifests differ");
            assert_eq!(
                manifest_digest(&clear),
                manifest_digest(&mirrored),
                "reflectivity {reflectivity}"
            );
        }
    }

    // Regression: cosmetic overlay edits keep participation, so their ordering cannot reset on reload.
    #[test]
    fn digest_ignores_overlay_template_cap_linger_and_disable() {
        let baseline = manifest();
        let expected = manifest_digest(&baseline);
        for (template_id, cap, linger) in [("first", 1, 500), ("restyled", 2, 2_000)] {
            let mut changed = baseline.clone();
            changed.presentation_templates = vec![serde_json::from_value(serde_json::json!({
                "id": template_id,
                "root": { "kind": "text", "content": "enemy", "fontSize": 12, "color": [1,1,1,1] },
                "lifetimeMs": 500, "motion": { "rise": 0, "easing": "linear" },
                "fade": { "startMs": 0 }, "spawnScatter": { "radius": 0 },
                "worldAnchor": { "socket": "head", "offsetY": 0 },
            })).unwrap()];
            changed.presentation_overlays =
                vec![serde_json::from_value(serde_json::json!({
                "over": { "kind": "damagedEnemies", "lingerMs": linger, "hideAtFull": true },
                "template": template_id, "maxVisible": cap,
            })).unwrap()];
            changed.presentation_overlays[0].validate().unwrap();
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "compatible cosmetic configuration"
            );
            changed.presentation_overlays.push(
                serde_json::from_value(serde_json::json!({
                    "over": { "kind": "assistableTeammates" },
                    "template": template_id, "maxVisible": cap,
                }))
                .unwrap(),
            );
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "adding the assistable-teammate marker remains compatible"
            );
            changed.presentation_overlays.remove(0);
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "the marker alone remains compatible"
            );
            changed.presentation_overlays.clear();
            assert_eq!(
                expected,
                manifest_digest(&changed),
                "disabling an overlay remains compatible"
            );
        }
    }

    #[test]
    fn digest_ignores_declared_reaction_and_impact_event_lanes() {
        let baseline = manifest();
        let expected = manifest_digest(&baseline);

        let mut reaction_changed = baseline.clone();
        reaction_changed.reactions.push(ScopedReaction {
            reaction: postretro_entities::NamedReaction {
                name: "fixture-reaction".to_string(),
                unnamed: false,
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "playSound".to_string(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({ "sound": "fixture" }),
                }),
            },
            levels: vec!["arena".to_string()],
        });
        assert_eq!(expected, manifest_digest(&reaction_changed));

        let mut impact_event_changed = baseline;
        impact_event_changed.events.push(ImpactEventDescriptor {
            id: "fixture-impact".to_string(),
            is_override: false,
            levels: vec!["arena".to_string()],
            filter_tag: Some("enemy".to_string()),
            policy: vec![serde_json::json!({ "kind": "damage", "amount": 5 })],
        });
        assert_eq!(expected, manifest_digest(&impact_event_changed));
    }

    #[test]
    fn digest_ir_is_structural() {
        let first = crossing(CrossingCondition::Ir(IrNode::Add {
            a: Box::new(IrNode::Input {
                name: "player.speed".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
        }));
        let equal = first.clone();
        let different = crossing(CrossingCondition::Ir(IrNode::Sub {
            a: Box::new(IrNode::Input {
                name: "player.speed".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
        }));

        assert_eq!(
            mod_compatibility_digest(&FactionRegistry::default(), &[], &[], &[first],),
            mod_compatibility_digest(&FactionRegistry::default(), &[], &[], &[equal],)
        );
        assert_ne!(
            mod_compatibility_digest(
                &FactionRegistry::default(),
                &[],
                &[],
                &[crossing(CrossingCondition::Ir(IrNode::Add {
                    a: Box::new(IrNode::Input {
                        name: "player.speed".to_string(),
                        owner: None,
                    }),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(1.0),
                    }),
                }))]
            ),
            mod_compatibility_digest(&FactionRegistry::default(), &[], &[], &[different],)
        );
    }

    #[test]
    fn committed_digest_fixture_is_stable() {
        let actual = hex(digest());
        if std::env::var_os(BLESS_ENV).is_some() {
            bless_digest_constant(&actual);
            return;
        }

        assert_eq!(
            actual, FIXTURE_DIGEST_HEX,
            "mod digest changed; if intentional, bump MOD_DIGEST_EPOCH and re-bless with {BLESS_ENV}=1"
        );
    }

    fn hex(digest: [u8; 32]) -> String {
        let mut output = String::with_capacity(64);
        for byte in digest {
            write!(output, "{byte:02x}").expect("writing to a String cannot fail");
        }
        output
    }

    fn bless_digest_constant(actual: &str) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/mod_digest.rs");
        let source = fs::read_to_string(&path).expect("read mod digest source for bless");
        let old = format!("const FIXTURE_DIGEST_HEX: &str = \"{FIXTURE_DIGEST_HEX}\";");
        let new = format!("const FIXTURE_DIGEST_HEX: &str = \"{actual}\";");
        assert!(
            source.contains(&old),
            "digest bless marker missing from {}",
            path.display()
        );
        fs::write(&path, source.replacen(&old, &new, 1)).expect("write mod digest bless result");
    }

    // This is deliberately inert. It breaks when a reached descriptor field or
    // enum variant is added; update the recipe and this sentinel together, never
    // widen either destructuring pattern with `..` or a wildcard arm.
    #[allow(dead_code)]
    #[allow(clippy::too_many_arguments)]
    fn exhaustive_domain_sentinel(
        scoped: ScopedCrossing,
        crossing: CrossingDescriptor,
        condition: CrossingCondition,
        event: TriggerEventDescriptor,
        pool: TriggerPoolDescriptor,
        arm: TriggerPoolArm,
        node: IrNode,
        value: IrValue,
    ) {
        let ScopedCrossing {
            crossing: _,
            levels: _,
        } = scoped;
        let CrossingDescriptor {
            slot: _,
            condition: _,
            max: _,
            edge: _,
            fire: _,
        } = crossing;
        let TriggerEventDescriptor {
            tag: _,
            event: _,
            fire: _,
            levels: _,
        } = event;
        let TriggerPoolDescriptor {
            tag: _,
            arm: _,
            levels: _,
        } = pool;
        match condition {
            CrossingCondition::Below { threshold: _ } => {}
            CrossingCondition::Above { threshold: _ } => {}
            CrossingCondition::Ir(_) => {}
        }
        match arm {
            TriggerPoolArm::Count(_) => {}
            TriggerPoolArm::Percentage(_) => {}
        }
        match node {
            IrNode::Const { value: _ } => {}
            IrNode::Input { name: _, owner: _ } => {}
            IrNode::Add { a: _, b: _ } => {}
            IrNode::Sub { a: _, b: _ } => {}
            IrNode::Mul { a: _, b: _ } => {}
            IrNode::Div { a: _, b: _ } => {}
            IrNode::Clamp { x: _, lo: _, hi: _ } => {}
            IrNode::Lerp { a: _, b: _, t: _ } => {}
            IrNode::Lt { a: _, b: _ } => {}
            IrNode::Le { a: _, b: _ } => {}
            IrNode::Gt { a: _, b: _ } => {}
            IrNode::Ge { a: _, b: _ } => {}
            IrNode::Eq { a: _, b: _ } => {}
            IrNode::Ne { a: _, b: _ } => {}
            IrNode::And { a: _, b: _ } => {}
            IrNode::Or { a: _, b: _ } => {}
            IrNode::Not { x: _ } => {}
            IrNode::Select {
                cond: _,
                a: _,
                b: _,
            } => {}
        }
        match value {
            IrValue::Bool(_) => {}
            IrValue::Number(_) => {}
        }
    }
}
