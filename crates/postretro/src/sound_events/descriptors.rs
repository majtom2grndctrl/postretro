// Descriptor-authored sounds: the weapon sound table, what each gameplay
// emission plays, and the unknown-key check run after the sound registry loads.
// See: context/lib/audio.md §4

use std::collections::{BTreeMap, HashMap};

use postretro_audio::SoundRequest;
use postretro_combat_model::FluidMovementTable;
use postretro_entities::components::brain::activity_at_path;
use postretro_entities::{
    AiCue, AiEmission, ComponentKind, ComponentValue, EntityTypeDescriptor, MovementEmission,
    ReactionDescriptor, ScriptCtx, WeaponEmission,
};
use postretro_foundation::{
    ActivationStepDescriptor, BehaviorActivityDescriptor, BehaviorGraphEnvelope,
    BehaviorLayerDescriptor, BodyClipEntry, FluidRegistry, PlayerMovementComponent, ViewClipEntry,
    WeaponActivationDescriptor, WeaponClipAction, WeaponSounds,
};

use super::anchors::AnchorScene;

/// Weapon sound keys by weapon descriptor canonical name. Built when a level
/// installs and rebuilt on every committed hot reload, so the next event plays
/// the reloaded key.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct DescriptorSoundTable {
    weapons: HashMap<String, WeaponSounds>,
}

impl DescriptorSoundTable {
    pub(crate) fn build(descriptors: &[EntityTypeDescriptor]) -> Self {
        let weapons = descriptors
            .iter()
            .filter_map(|descriptor| {
                let name = descriptor.canonical_name.clone()?;
                let sounds = descriptor.weapon.as_ref()?.sounds.clone()?;
                Some((name, sounds))
            })
            .collect();
        Self { weapons }
    }

    fn weapon(&self, name: Option<&str>) -> Option<&WeaponSounds> {
        self.weapons.get(name?)
    }
}

/// Which of a weapon's sounds an event plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeaponCue {
    Fire,
    DryFire,
    Impact,
    ReloadStart,
    ReloadShell,
    ReloadComplete,
    Overheat,
    ModeSelect,
}

impl WeaponCue {
    /// The cue a weapon event address plays; spawn and the other reload
    /// outcomes play nothing.
    pub(crate) fn for_address(address: &str) -> Option<Self> {
        match address {
            "activate" => Some(Self::Fire),
            "dry_fire" => Some(Self::DryFire),
            "impact" => Some(Self::Impact),
            "reload_started" => Some(Self::ReloadStart),
            "reload_shell_loaded" => Some(Self::ReloadShell),
            "reload_completed" => Some(Self::ReloadComplete),
            "overheat" => Some(Self::Overheat),
            postretro_sim::weapon::MODE_SELECT_ADDRESS => Some(Self::ModeSelect),
            _ => None,
        }
    }

    fn key(self, sounds: &WeaponSounds) -> Option<&str> {
        match self {
            Self::Fire => sounds.fire.as_deref(),
            Self::DryFire => sounds.dry_fire.as_deref(),
            Self::Impact => sounds.impact.as_deref(),
            Self::ReloadStart => sounds.reload_start.as_deref(),
            Self::ReloadShell => sounds.reload_shell.as_deref(),
            Self::ReloadComplete => sounds.reload_complete.as_deref(),
            Self::Overheat => sounds.overheat.as_deref(),
            Self::ModeSelect => sounds.mode_select.as_deref(),
        }
    }
}

/// Whether a weapon event plays one of the reload keys.
pub(crate) fn is_reload_cue(address: &str) -> bool {
    matches!(
        WeaponCue::for_address(address),
        Some(WeaponCue::ReloadStart | WeaponCue::ReloadShell | WeaponCue::ReloadComplete)
    )
}

pub(crate) fn frozen_sound(
    sound: &str,
    emitter: &postretro_entities::Emitter,
    scene: &mut AnchorScene<'_>,
) -> SoundRequest {
    SoundRequest {
        bus: "sfx".to_string(),
        sound: sound.to_string(),
        looping: false,
        anchor: Some(scene.sound_anchor(emitter)),
    }
}

/// The sound a weapon event plays: its weapon's key for the event's cue.
pub(crate) fn weapon_sound(
    table: &DescriptorSoundTable,
    address: &str,
    weapon: Option<&str>,
    emitter: &postretro_entities::Emitter,
    scene: &mut AnchorScene<'_>,
) -> Option<SoundRequest> {
    let cue = WeaponCue::for_address(address)?;
    let key = cue.key(table.weapon(weapon)?)?;
    Some(frozen_sound(key, emitter, scene))
}

/// [`weapon_sound`] for a weapon emission.
pub(crate) fn weapon_emission_sound(
    table: &DescriptorSoundTable,
    emission: &WeaponEmission,
    scene: &mut AnchorScene<'_>,
) -> Option<SoundRequest> {
    let cue = WeaponCue::for_address(emission.address)?;
    if matches!(cue, WeaponCue::Fire | WeaponCue::Impact) {
        if let Some(sounds) = &emission.sounds {
            let key = if cue == WeaponCue::Fire {
                sounds.fire.as_deref()
            } else {
                sounds.impact.as_deref()
            };
            return key.map(|key| frozen_sound(key, &emission.emitter, scene));
        }
        if let Some(sounds) = emission
            .action
            .as_ref()
            .and_then(|action| action.sounds.as_ref())
        {
            let key = if cue == WeaponCue::Fire {
                sounds.fire.as_deref()
            } else {
                sounds.impact.as_deref()
            };
            if let Some(key) = key {
                return Some(frozen_sound(key, &emission.emitter, scene));
            }
        }
    }
    weapon_sound(
        table,
        emission.address,
        emission.weapon.as_deref(),
        &emission.emitter,
        scene,
    )
}

/// What a swim edge resolves its fluid's sounds against: the active fluid
/// table its index points into (the host's, on a connected client) and this
/// machine's own fluid declarations, which supply the keys by name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalFluids<'a> {
    pub(crate) active: &'a FluidMovementTable,
    pub(crate) local: &'a FluidRegistry,
}

/// The sound a movement event plays: the pawn's own movement sounds for a
/// landing or jump, or the swim edge's fluid's local `enterSound` /
/// `exitSound`. A fluid this machine does not declare, or one naming no sound,
/// plays nothing.
pub(crate) fn movement_sound(
    emission: &MovementEmission,
    fluids: LocalFluids<'_>,
    scene: &mut AnchorScene<'_>,
) -> Option<SoundRequest> {
    let postretro_entities::Emitter::Entity { id, .. } = emission.emitter else {
        return None;
    };
    // The registry reference outlives the scene borrow `frozen_sound` takes.
    let registry = scene.registry;
    let key = match emission.address {
        "landed" | "jumped" => {
            let sounds = registry
                .get_component::<PlayerMovementComponent>(id)
                .ok()?
                .sounds
                .as_ref()?;
            if emission.address == "landed" {
                sounds.land.as_deref()?
            } else {
                sounds.jump.as_deref()?
            }
        }
        "swim_started" | "swim_ended" => {
            let fluid = fluids
                .active
                .local_presentation(emission.fluid?, fluids.local)?;
            if emission.address == "swim_started" {
                fluid.enter_sound.as_deref()?
            } else {
                fluid.exit_sound.as_deref()?
            }
        }
        _ => return None,
    };
    Some(frozen_sound(key, &emission.emitter, scene))
}

/// The sounds an enemy event plays. An attack plays its own `sound` and, when
/// it names a weapon, that weapon's fire sound, both at the enemy. An entered
/// activity plays its `sound`.
pub(crate) fn ai_sounds(
    table: &DescriptorSoundTable,
    emission: &AiEmission,
    scene: &mut AnchorScene<'_>,
) -> Vec<SoundRequest> {
    let mut requests = Vec::new();
    match &emission.cue {
        AiCue::Attack { graph, attack } => {
            let Some(params) = graph.attacks.get(attack) else {
                return requests;
            };
            if let Some(sound) = params.sound.as_deref() {
                requests.push(frozen_sound(sound, &emission.emitter, scene));
            }
            if let Some(request) = weapon_emission_sound(
                table,
                &WeaponEmission {
                    sounds: emission.sounds.clone(),
                    action: emission.action.clone(),
                    shot_id: emission.shot_id,
                    address: "activate",
                    weapon: params.weapon.clone(),
                    emitter: emission.emitter.clone(),
                    shooter: None,
                    damage_type: None,
                    origin: None,
                },
                scene,
            ) {
                requests.push(request);
            }
        }
        AiCue::Entered { graph, path } => {
            if let Some(sound) =
                activity_at_path(graph, path).and_then(|(_, activity)| activity.sound.as_deref())
            {
                requests.push(frozen_sound(sound, &emission.emitter, scene));
            }
        }
    }
    requests
}

/// Name each sound the events of the entries at `origin` play, in both views.
fn name_entry_sounds(
    view: Option<&ViewClipEntry>,
    body: Option<&BodyClipEntry>,
    origin: impl Fn(&str) -> String,
    name: &mut impl FnMut(&str, String),
) {
    for (event, played) in view.iter().flat_map(|entry| &entry.events) {
        if let Some(sound) = &played.sound {
            name(sound, format!("{}.events.{event}.sound", origin("view")));
        }
    }
    for (event, played) in body.iter().flat_map(|entry| &entry.events) {
        name(
            &played.sound,
            format!("{}.events.{event}.sound", origin("body")),
        );
    }
}

/// Name each sound that the clips of `action`'s charge and strikes play.
fn name_action_clip_sounds(
    action: &WeaponActivationDescriptor,
    origin: &str,
    name: &mut impl FnMut(&str, String),
) {
    if let Some(charge) = &action.charge {
        let origin = |view: &str| format!("{origin}.charge.{view}");
        name_entry_sounds(charge.view.as_ref(), charge.body.as_ref(), origin, name);
    }
    for step in &action.steps {
        let ActivationStepDescriptor::Strike(strike) = step else {
            continue;
        };
        let origin = |view: &str| format!("{origin} strike `{}` {view}", strike.name);
        name_entry_sounds(strike.view.as_ref(), strike.body.as_ref(), origin, name);
    }
}

/// Warn once for each sound key a descriptor, a mover, or a `playSound`
/// reaction names that `is_loaded` does not know. The level still loads; the
/// play-time drop remains the backstop. Returns the unknown keys, sorted.
pub(crate) fn warn_unknown_sound_keys(
    script_ctx: &ScriptCtx,
    is_loaded: impl Fn(&str) -> bool,
) -> Vec<String> {
    // Key -> first place it is named, for the warning.
    let mut named: BTreeMap<String, String> = BTreeMap::new();
    let mut name = |key: &str, origin: String| {
        named.entry(key.to_string()).or_insert(origin);
    };

    let data_registry = script_ctx.data_registry.borrow();
    for descriptor in &data_registry.entities {
        let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
        if let Some(sounds) = descriptor
            .weapon
            .as_ref()
            .and_then(|weapon| weapon.sounds.as_ref())
        {
            for (field, key) in sounds.keys() {
                name(key, format!("`{owner}` weapon.sounds.{field}"));
            }
        }
        if let Some(clips) = descriptor
            .weapon
            .as_ref()
            .and_then(|weapon| weapon.clips.as_ref())
        {
            for action in WeaponClipAction::ALL {
                let key = action.key();
                name_entry_sounds(
                    clips.view.get(action),
                    clips.body.get(action),
                    |view| format!("`{owner}` weapon.clips.{view}.{key}"),
                    &mut name,
                );
            }
        }
        if let Some(weapon) = &descriptor.weapon {
            for mode in &weapon.modes {
                let Some(clips) = &mode.clips else {
                    continue;
                };
                name_entry_sounds(
                    clips.view.as_ref().and_then(|view| view.idle.as_ref()),
                    clips.body.as_ref().and_then(|body| body.idle.as_ref()),
                    |view| format!("`{owner}` weapon.modes.{}.clips.{view}.idle", mode.name),
                    &mut name,
                );
            }
            // The weapon's own lanes, then each mode's overrides.
            // stat-seam: descriptor walk over every authored action.
            let lanes = std::iter::once(("primary".to_string(), &weapon.primary))
                .chain(
                    weapon
                        .secondary
                        .as_ref()
                        .map(|a| ("secondary".to_string(), a)),
                )
                .chain(weapon.modes.iter().flat_map(|mode| {
                    let at = |lane: &str| format!("modes.{}.{lane}", mode.name);
                    mode.primary
                        .as_ref()
                        .map(|a| (at("primary"), a))
                        .into_iter()
                        .chain(mode.secondary.as_ref().map(|a| (at("secondary"), a)))
                }));
            for (lane, action) in lanes {
                name_action_clip_sounds(action, &format!("`{owner}` weapon.{lane}"), &mut name);
                if let Some(sounds) = &action.sounds {
                    for (field, key) in [
                        ("fire", sounds.fire.as_deref()),
                        ("impact", sounds.impact.as_deref()),
                    ] {
                        if let Some(key) = key {
                            name(key, format!("`{owner}` weapon.{lane}.sounds.{field}"));
                        }
                    }
                }
            }
        }
        if let Some(sounds) = descriptor
            .movement
            .as_ref()
            .and_then(|movement| movement.sounds.as_ref())
        {
            for (field, key) in sounds.keys() {
                name(key, format!("`{owner}` movement.sounds.{field}"));
            }
        }
        if let Some(graph) = descriptor.behavior.as_ref() {
            for (attack, params) in &graph.attacks {
                if let Some(key) = params.sound.as_deref() {
                    name(key, format!("`{owner}` behavior.attacks.{attack}.sound"));
                }
            }
            collect_activity_sounds(&graph.envelope, owner, "behavior", &mut name);
        }
    }
    for fluid in data_registry.fluids.descriptors() {
        for (field, key) in [
            ("enterSound", fluid.enter_sound.as_deref()),
            ("exitSound", fluid.exit_sound.as_deref()),
        ] {
            if let Some(key) = key {
                name(key, format!("fluid `{}` {field}", fluid.name));
            }
        }
    }
    for reaction in &data_registry.reactions {
        let mut play_sound = |primitive: &str, args: &serde_json::Value| {
            if primitive == "playSound"
                && let Some(key) = args.get("sound").and_then(serde_json::Value::as_str)
            {
                name(key, format!("reaction `{}` playSound", reaction.name));
            }
        };
        match &reaction.descriptor {
            ReactionDescriptor::Primitive(primitive) => {
                play_sound(&primitive.primitive, &primitive.args);
            }
            ReactionDescriptor::Sequence(steps) => {
                for step in steps {
                    play_sound(&step.primitive, &step.args);
                }
            }
            ReactionDescriptor::Progress(_) => {}
        }
    }
    drop(data_registry);

    let registry = script_ctx.registry.borrow();
    for (_, value) in registry.iter_with_kind(ComponentKind::KinematicMover) {
        let ComponentValue::KinematicMover(mover) = value else {
            continue;
        };
        for (field, key) in [
            ("open_sound", &mover.open_sound),
            ("close_sound", &mover.close_sound),
            ("blocked_sound", &mover.blocked_sound),
            ("crush_sound", &mover.crush_sound),
        ] {
            if let Some(key) = key {
                name(key, format!("mover {} `{field}`", mover.mover_id));
            }
        }
    }
    super::teleporters::name_arrival_sounds(&registry, &mut name);
    drop(registry);

    let mut unknown = Vec::new();
    for (key, origin) in named {
        if !is_loaded(&key) {
            log::warn!("[Audio] unknown sound key `{key}` (named by {origin}); it will not play");
            unknown.push(key);
        }
    }
    unknown
}

fn collect_activity_sounds(
    envelope: &BehaviorGraphEnvelope,
    owner: &str,
    path: &str,
    name: &mut impl FnMut(&str, String),
) {
    for (activity_name, activity) in &envelope.activities {
        let path = format!("{path}.activities.{activity_name}");
        collect_one_activity(activity, owner, &path, name);
    }
}

fn collect_one_activity(
    activity: &BehaviorActivityDescriptor,
    owner: &str,
    path: &str,
    name: &mut impl FnMut(&str, String),
) {
    if let Some(key) = activity.sound.as_deref() {
        name(key, format!("`{owner}` {path}.sound"));
    }
    for (layer_name, layer) in &activity.layers {
        if let BehaviorLayerDescriptor::Graph(envelope) = layer {
            collect_activity_sounds(
                envelope,
                owner,
                &format!("{path}.layers.{layer_name}"),
                name,
            );
        }
    }
}

/// The named events a weapon emission fires: its address and any authored
/// alias. Builtin and authored alias dispatch share one frozen originating
/// action. The selection cue is presentation only and fires none.
pub(crate) fn weapon_emission_addresses(emission: &WeaponEmission) -> impl Iterator<Item = &str> {
    let alias = emission
        .action
        .as_ref()
        .and_then(|action| action.emits.as_ref())
        .and_then(|emits| match emission.address {
            "activate" => emits.activate.as_deref(),
            "impact" => emits.impact.as_deref(),
            _ => None,
        });
    std::iter::once(emission.address)
        .filter(|address| *address != postretro_sim::weapon::MODE_SELECT_ADDRESS)
        .chain(alias)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::Vec3;
    use postretro_audio::SoundAnchor;
    use postretro_entities::{
        BehaviorGraphDescriptor, Emitter, EntityId, EntityRegistry, ImpactContact,
        KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, NamedReaction,
        PrimitiveDescriptor, Transform,
    };
    use postretro_foundation::FluidDescriptor;
    use postretro_test_log_capture::LogCapture;

    use super::*;
    use crate::runtime_movers::KinematicMoverRenderCollector;
    use crate::sound_events::anchors::entity_key;

    fn weapon_descriptor(name: &str, sounds: WeaponSounds) -> EntityTypeDescriptor {
        let mut weapon: postretro_foundation::WeaponDescriptor =
            serde_json::from_value(serde_json::json!({
                "damage": 5.0, "range": 50.0, "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
                 "resolution": "hitscan"
            }))
            .expect("minimal weapon parses");
        weapon.sounds = Some(sounds);
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: Some(weapon),
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    fn shotgun_sounds() -> WeaponSounds {
        WeaponSounds {
            fire: Some("sfx/shotgun_fire".to_string()),
            dry_fire: Some("sfx/click".to_string()),
            impact: Some("sfx/pellet_hit".to_string()),
            reload_start: Some("sfx/shotgun_open".to_string()),
            reload_shell: Some("sfx/shell_in".to_string()),
            reload_complete: Some("sfx/shotgun_pump".to_string()),
            overheat: Some("sfx/shotgun_vent".to_string()),
            mode_select: Some("sfx/shotgun_select".to_string()),
        }
    }

    fn graph() -> Arc<BehaviorGraphDescriptor> {
        Arc::new(
            serde_json::from_value(serde_json::json!({
                "initial": "idle",
                "moveSpeed": 3.0,
                "attacks": {
                    "bite": { "strike": { "name": "strike", "arc": 90, "reach": 2.0, "damage": 10.0 }, "cooldownMs": 800.0, "sound": "sfx/bite" },
                    "shoot": { "weapon": "enemy.rifle", "sound": "sfx/grunt" }
                },
                "activities": {
                    "idle": { "animation": "idle", "motion": "hold" },
                    "alerted": { "animation": "idle", "motion": "hold", "sound": "sfx/growl" }
                },
                "transitions": { "*": [] }
            }))
            .expect("fixture graph validates"),
        )
    }

    /// A registry holding one pawn at `position`, placed at its origin.
    fn scene_parts(position: Vec3) -> (EntityRegistry, EntityId) {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform {
            position,
            ..Transform::default()
        });
        (registry, pawn)
    }

    fn emitter(registry: &EntityRegistry, id: EntityId) -> Emitter {
        postretro_sim::emission::entity_emitter(registry, id)
    }

    fn entity_anchor(id: EntityId, point: Vec3) -> Option<SoundAnchor> {
        Some(SoundAnchor::Entity {
            key: entity_key(id),
            point: point.to_array(),
        })
    }

    #[test]
    fn each_weapon_event_plays_its_weapons_key_at_its_emitter() {
        let table = DescriptorSoundTable::build(&[weapon_descriptor("shotgun", shotgun_sounds())]);
        let (registry, pawn) = scene_parts(Vec3::new(1.0, 0.0, 2.0));
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let shooter = emitter(&registry, pawn);
        for (address, key) in [
            ("activate", "sfx/shotgun_fire"),
            ("dry_fire", "sfx/click"),
            ("reload_started", "sfx/shotgun_open"),
            ("reload_shell_loaded", "sfx/shell_in"),
            ("reload_completed", "sfx/shotgun_pump"),
            ("overheat", "sfx/shotgun_vent"),
        ] {
            let request = weapon_sound(&table, address, Some("shotgun"), &shooter, &mut scene)
                .unwrap_or_else(|| panic!("{address} plays"));
            assert_eq!(request.sound, key);
            assert_eq!(request.bus, "sfx");
            assert_eq!(
                request.anchor,
                entity_anchor(pawn, Vec3::new(1.0, 0.0, 2.0))
            );
        }
        for silent in ["spawned", "reload_cancelled", "reload_blocked_full"] {
            assert_eq!(
                weapon_sound(&table, silent, Some("shotgun"), &shooter, &mut scene),
                None
            );
        }

        let impact = WeaponEmission {
            sounds: None,
            action: None,
            shot_id: None,
            address: "impact",
            emitter: Emitter::Contacts(vec![
                ImpactContact::new(Vec3::X, Vec3::Z, None),
                ImpactContact::new(Vec3::Y, Vec3::Z, None),
            ]),
            weapon: Some("shotgun".to_string()),
            shooter: None,
            damage_type: None,
            origin: None,
        };
        let request = weapon_emission_sound(&table, &impact, &mut scene).expect("impact plays");
        assert_eq!(request.sound, "sfx/pellet_hit");
        assert_eq!(
            request.anchor,
            Some(SoundAnchor::Contacts(vec![
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0]
            ])),
            "the impact carries every contact; audio picks the nearest",
        );
    }

    #[test]
    fn mode_select_cue_plays_once_for_the_owner() {
        let mut sounds = shotgun_sounds();
        sounds.mode_select = Some("sfx/selector".to_string());
        let unkeyed = WeaponSounds {
            mode_select: None,
            ..shotgun_sounds()
        };
        let table = DescriptorSoundTable::build(&[
            weapon_descriptor("selector", sounds),
            weapon_descriptor("shotgun", unkeyed),
        ]);
        let (registry, pawn) = scene_parts(Vec3::new(1.0, 0.0, 2.0));
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let shooter = emitter(&registry, pawn);
        // The weapon stage's one emission per applied change plays the key at
        // the pawn and fires no script event.
        let cue = postretro_sim::weapon::mode_select_emission(&shooter, Some("selector".into()));
        let request = weapon_emission_sound(&table, &cue, &mut scene).expect("the cue plays");
        assert_eq!(request.sound, "sfx/selector");
        assert_eq!(
            request.anchor,
            entity_anchor(pawn, Vec3::new(1.0, 0.0, 2.0))
        );
        assert_eq!(weapon_emission_addresses(&cue).count(), 0);
        // A weapon with no `modeSelect` key plays nothing.
        let silent = postretro_sim::weapon::mode_select_emission(&shooter, Some("shotgun".into()));
        assert_eq!(weapon_emission_sound(&table, &silent, &mut scene), None);
    }

    #[test]
    fn action_sound_alias_delivery_freezes_primary_secondary_and_common_impact_fallback() {
        use crate::weapon;
        use postretro_foundation::{
            ActivationEmits, ActivationInput, ActivationLane, ActivationSounds, ActivationToken,
            ActivationTrigger, WeaponActivationDescriptor,
        };
        let mut descriptor = weapon_descriptor("shotgun", shotgun_sounds())
            .weapon
            .unwrap();
        descriptor.primary.sounds = Some(ActivationSounds {
            fire: Some("sfx/primary_fire".into()),
            impact: Some("sfx/primary_hit".into()),
        });
        descriptor.primary.emits = Some(ActivationEmits {
            activate: Some("primary_fire".into()),
            impact: Some("primary_hit".into()),
        });
        let mut secondary = WeaponActivationDescriptor::single(ActivationTrigger::Press, 100.0);
        secondary.sounds = Some(ActivationSounds {
            fire: Some("sfx/secondary_fire".into()),
            impact: None,
        });
        secondary.emits = Some(ActivationEmits {
            activate: Some("secondary_fire".into()),
            impact: Some("secondary_hit".into()),
        });
        descriptor.secondary = Some(secondary);
        let replacement = DescriptorSoundTable::build(&[weapon_descriptor(
            "shotgun",
            WeaponSounds {
                fire: Some("sfx/replacement_fire".into()),
                impact: Some("sfx/replacement_hit".into()),
                reload_start: Some("sfx/replacement_reload".into()),
                ..Default::default()
            },
        )]);
        let (registry, pawn) = scene_parts(Vec3::ZERO);
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        for (lane, fire, hit, fire_alias, hit_alias) in [
            (
                ActivationLane::Primary,
                "sfx/primary_fire",
                "sfx/primary_hit",
                "primary_fire",
                "primary_hit",
            ),
            (
                ActivationLane::Secondary,
                "sfx/secondary_fire",
                "sfx/pellet_hit",
                "secondary_fire",
                "secondary_hit",
            ),
        ] {
            let mut component =
                postretro_entities::components::weapon::WeaponComponent::from_descriptor(
                    &descriptor,
                );
            let token = ActivationToken {
                start_tick: 8,
                lane,
            };
            let button = |candidate| weapon::FireButtonState {
                pressed: candidate == lane,
                active: candidate == lane,
            };
            let attempt = weapon::activation_prediction::advance_predicted_weapon_tick(
                &mut component,
                weapon::execution::ActivationCommand {
                    quick: Default::default(),
                    tick: 8,
                    pawn: 1,
                    real_command: true,
                    input: ActivationInput {
                        initiation: Some(token),
                        ..Default::default()
                    },
                    controller_starts: false,
                    primary: button(ActivationLane::Primary),
                    secondary: button(ActivationLane::Secondary),
                },
                false,
                16.0,
                true,
            )
            .shot
            .unwrap();
            let frozen = weapon::freeze_weapon_shot(&component, attempt);
            for (address, key, alias) in
                [("activate", fire, fire_alias), ("impact", hit, hit_alias)]
            {
                let emission = WeaponEmission {
                    sounds: Some(frozen.sounds.clone()),
                    action: Some(frozen.action().clone()),
                    shot_id: Some(frozen.activation.shot_id),
                    address,
                    emitter: emitter(&registry, pawn),
                    weapon: Some("shotgun".into()),
                    shooter: None,
                    damage_type: None,
                    origin: None,
                };
                assert_eq!(
                    weapon_emission_sound(&replacement, &emission, &mut scene)
                        .unwrap()
                        .sound,
                    key,
                    "reloaded common table cannot replace frozen cue"
                );
                assert_eq!(
                    weapon_emission_addresses(&emission).collect::<Vec<_>>(),
                    vec![address, alias],
                    "builtin and alias each dispatch once"
                );
            }
            let reload = WeaponEmission {
                sounds: Some(frozen.sounds.clone()),
                action: None,
                shot_id: None,
                address: "reload_started",
                emitter: emitter(&registry, pawn),
                weapon: Some("shotgun".into()),
                shooter: None,
                damage_type: None,
                origin: None,
            };
            assert_eq!(
                weapon_emission_sound(&replacement, &reload, &mut scene)
                    .unwrap()
                    .sound,
                "sfx/replacement_reload",
                "common reload remains a weapon cue"
            );
        }
    }

    // Pin P3: a committed reload rebuilds the table, so the next event plays
    // the new key.
    #[test]
    fn a_rebuilt_table_plays_the_reloaded_key() {
        let before = DescriptorSoundTable::build(&[weapon_descriptor("shotgun", shotgun_sounds())]);
        let mut reloaded_sounds = shotgun_sounds();
        reloaded_sounds.fire = Some("sfx/shotgun_boom".to_string());
        let after = DescriptorSoundTable::build(&[weapon_descriptor("shotgun", reloaded_sounds)]);
        let (registry, pawn) = scene_parts(Vec3::ZERO);
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let shooter = emitter(&registry, pawn);
        let fire = |table: &DescriptorSoundTable, scene: &mut AnchorScene<'_>| {
            weapon_sound(table, "activate", Some("shotgun"), &shooter, scene).map(|r| r.sound)
        };
        assert_eq!(
            fire(&before, &mut scene).as_deref(),
            Some("sfx/shotgun_fire")
        );
        assert_eq!(
            fire(&after, &mut scene).as_deref(),
            Some("sfx/shotgun_boom")
        );
    }

    // An enemy attack naming a weapon plays that weapon's fire at the enemy,
    // and its own `sound` too; its projectile's impact plays the weapon's
    // impact at the contact.
    #[test]
    fn enemy_weapon_attack_plays_the_weapon_and_the_attack_sound() {
        let table = DescriptorSoundTable::build(&[weapon_descriptor(
            "enemy.rifle",
            WeaponSounds {
                fire: Some("sfx/rifle_fire".to_string()),
                impact: Some("sfx/rifle_hit".to_string()),
                ..WeaponSounds::default()
            },
        )]);
        let (registry, enemy) = scene_parts(Vec3::new(5.0, 0.0, 0.0));
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let attack = AiEmission {
            sounds: None,
            action: None,
            shot_id: None,
            address: Some("enemyAttack".into()),
            emitter: emitter(&registry, enemy),
            cue: AiCue::Attack {
                graph: graph(),
                attack: "shoot".to_string(),
            },
            weapon: None,
            damage_type: None,
        };
        let played: Vec<_> = ai_sounds(&table, &attack, &mut scene)
            .into_iter()
            .map(|request| (request.sound, request.anchor))
            .collect();
        let at_enemy = entity_anchor(enemy, Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(
            played,
            vec![
                ("sfx/grunt".to_string(), at_enemy.clone()),
                ("sfx/rifle_fire".to_string(), at_enemy),
            ],
        );

        let contact = WeaponEmission {
            sounds: None,
            action: None,
            shot_id: None,
            address: "impact",
            emitter: Emitter::Contacts(vec![ImpactContact::new(Vec3::Y, Vec3::Y, None)]),
            weapon: Some("enemy.rifle".to_string()),
            shooter: None,
            damage_type: None,
            origin: None,
        };
        assert_eq!(
            weapon_emission_sound(&table, &contact, &mut scene).map(|request| request.sound),
            Some("sfx/rifle_hit".to_string()),
        );

        let contact_attack = AiEmission {
            sounds: None,
            cue: AiCue::Attack {
                graph: graph(),
                attack: "bite".to_string(),
            },
            ..attack
        };
        let played: Vec<_> = ai_sounds(&table, &contact_attack, &mut scene)
            .into_iter()
            .map(|request| request.sound)
            .collect();
        assert_eq!(
            played,
            ["sfx/bite"],
            "a contact attack plays only its own sound"
        );
    }

    #[test]
    fn entering_an_activity_plays_its_sound_at_the_enemy() {
        let table = DescriptorSoundTable::default();
        let (registry, enemy) = scene_parts(Vec3::new(0.0, 0.0, 3.0));
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let graph = graph();
        let alerted = graph
            .envelope
            .activities
            .keys()
            .position(|name| name == "alerted")
            .expect("fixture declares alerted");
        let entry = AiEmission {
            sounds: None,
            action: None,
            shot_id: None,
            address: None,
            emitter: emitter(&registry, enemy),
            cue: AiCue::Entered {
                graph: graph.clone(),
                path: vec![alerted],
            },
            weapon: None,
            damage_type: None,
        };
        let played = ai_sounds(&table, &entry, &mut scene);
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sound, "sfx/growl");
        assert_eq!(
            played[0].anchor,
            entity_anchor(enemy, Vec3::new(0.0, 0.0, 3.0))
        );

        let idle = AiEmission {
            sounds: None,
            cue: AiCue::Entered {
                graph,
                path: vec![1 - alerted],
            },
            ..entry
        };
        assert!(ai_sounds(&table, &idle, &mut scene).is_empty());
    }

    #[test]
    fn landing_and_jumping_play_the_pawns_movement_sounds_at_its_eye() {
        let mut descriptor = crate::mod_digest::tests::movement_descriptor();
        descriptor.sounds = Some(postretro_foundation::MovementSounds {
            land: Some("sfx/land".to_string()),
            jump: None,
        });
        let eye_height = descriptor.capsule.eye_height;
        let (mut registry, pawn) = scene_parts(Vec3::new(0.0, 1.0, 0.0));
        registry
            .set_component(pawn, PlayerMovementComponent::from_descriptor(&descriptor))
            .expect("movement attaches");
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let event = |address| MovementEmission {
            address,
            emitter: emitter(&registry, pawn),
            fluid: None,
        };
        let (active, local) = (FluidMovementTable::default(), FluidRegistry::default());
        let fluids = LocalFluids {
            active: &active,
            local: &local,
        };
        let landed = movement_sound(&event("landed"), fluids, &mut scene).expect("landing plays");
        assert_eq!(landed.sound, "sfx/land");
        assert_eq!(
            landed.anchor,
            entity_anchor(pawn, Vec3::new(0.0, 1.0 + eye_height, 0.0)),
            "a player pawn sounds from its eye",
        );
        assert_eq!(movement_sound(&event("jumped"), fluids, &mut scene), None);
        assert_eq!(
            movement_sound(&event("dash_started"), fluids, &mut scene),
            None
        );
    }

    fn fluid(name: &str, enter: Option<&str>, exit: Option<&str>) -> FluidDescriptor {
        FluidDescriptor {
            name: name.to_string(),
            viscosity: 2.0,
            view_tint: [0.1, 0.3, 0.4, 0.35],
            muffle: 0.8,
            surface_opacity: 0.6,
            enter_sound: enter.map(str::to_string),
            exit_sound: exit.map(str::to_string),
            fog_distance: None,
            fog_color: None,
            wave_period: None,
            wave_amplitude: 8.0,
            wave_length: [64.0, 80.0],
            surface_reflectivity: 1.0,
            status: None,
        }
    }

    fn fluid_registry(fluids: Vec<FluidDescriptor>) -> FluidRegistry {
        FluidRegistry::from_declarations("test", fluids.into_iter().map(Ok))
    }

    /// The active table a host whose manifest declares `sludge`, then `water`
    /// installs: water is index 1.
    fn host_table() -> FluidMovementTable {
        FluidMovementTable::from_registry(&fluid_registry(vec![
            fluid("sludge", None, None),
            fluid("water", None, None),
        ]))
    }

    /// This machine's own declarations: water in another order, with sounds.
    fn local_water() -> FluidRegistry {
        fluid_registry(vec![
            fluid("water", Some("sfx/splash_in"), Some("sfx/splash_out")),
            fluid("sludge", Some("sfx/gloop"), None),
        ])
    }

    fn sounds_of(
        emissions: &[MovementEmission],
        fluids: LocalFluids<'_>,
        scene: &mut AnchorScene<'_>,
    ) -> Vec<String> {
        emissions
            .iter()
            .filter_map(|emission| movement_sound(emission, fluids, scene))
            .map(|request| request.sound)
            .collect()
    }

    // A swim edge plays its fluid's enter or exit sound at the pawn's eye,
    // resolved by the active table's name in this machine's own manifest. One
    // tick carrying both edges (enter, then a fluid jump out) plays both.
    #[test]
    fn swim_edges_play_the_fluids_local_enter_and_exit_sounds_at_the_pawns_eye() {
        use postretro_foundation::MovementStateKind::{Normal, Swim};
        let descriptor = crate::mod_digest::tests::movement_descriptor();
        let eye_height = descriptor.capsule.eye_height;
        let (mut registry, pawn) = scene_parts(Vec3::new(2.0, 1.0, 0.0));
        registry
            .set_component(pawn, PlayerMovementComponent::from_descriptor(&descriptor))
            .expect("movement attaches");
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let (active, local) = (host_table(), local_water());
        let fluids = LocalFluids {
            active: &active,
            local: &local,
        };
        let pawn_emitter = emitter(&registry, pawn);
        let edge = |from, to| postretro_physics::movement::MovementStateEdge { from, to };

        let mut emissions = Vec::new();
        postretro_sim::emission::append_movement_emissions(
            &postretro_physics::movement::MovementEvents {
                state_edges: vec![edge(Normal, Swim)],
                swim_fluid: Some(1),
                ..Default::default()
            },
            &pawn_emitter,
            &mut emissions,
        );
        let entered = movement_sound(&emissions[0], fluids, &mut scene).expect("entry plays");
        assert_eq!(entered.sound, "sfx/splash_in");
        assert_eq!(
            entered.anchor,
            entity_anchor(pawn, Vec3::new(2.0, 1.0 + eye_height, 0.0)),
            "a swim edge sounds from the pawn's eye",
        );

        emissions.clear();
        postretro_sim::emission::append_movement_emissions(
            &postretro_physics::movement::MovementEvents {
                landed: true,
                state_edges: vec![edge(Normal, Swim), edge(Swim, Normal)],
                swim_fluid: Some(1),
                ..Default::default()
            },
            &pawn_emitter,
            &mut emissions,
        );
        assert_eq!(
            emissions
                .iter()
                .map(|emission| (emission.address, emission.fluid))
                .collect::<Vec<_>>(),
            [
                ("landed", None),
                ("swim_started", Some(1)),
                ("swim_ended", Some(1))
            ],
            "only swim edges carry the fluid",
        );
        assert_eq!(
            sounds_of(&emissions, fluids, &mut scene),
            ["sfx/splash_in", "sfx/splash_out"],
            "both edges of one tick play, once each",
        );
    }

    // A fluid this machine does not declare, a declared fluid naming no
    // sound for the edge, and an edge with no fluid all play nothing, silently.
    #[test]
    fn a_swim_edge_without_a_local_fluid_or_sound_plays_nothing_and_warns_nothing() {
        let (registry, pawn) = scene_parts(Vec3::ZERO);
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let active = host_table();
        let event = |address, fluid| MovementEmission {
            address,
            emitter: emitter(&registry, pawn),
            fluid,
        };
        let capture = LogCapture::start();

        let without_water = fluid_registry(vec![fluid("sludge", Some("sfx/gloop"), None)]);
        let fluids = LocalFluids {
            active: &active,
            local: &without_water,
        };
        assert_eq!(
            movement_sound(&event("swim_started", Some(1)), fluids, &mut scene),
            None,
            "the local manifest lacks water",
        );
        let local = local_water();
        let fluids = LocalFluids {
            active: &active,
            local: &local,
        };
        assert_eq!(
            movement_sound(&event("swim_ended", Some(0)), fluids, &mut scene),
            None,
            "sludge names no exit sound",
        );
        assert_eq!(
            movement_sound(&event("swim_started", None), fluids, &mut scene),
            None
        );
        assert_eq!(
            movement_sound(&event("swim_started", Some(7)), fluids, &mut scene),
            None,
            "an index past the active table",
        );
        capture.assert_not_logged(log::Level::Warn, "");
    }

    // Through the host's local movement seam: one sound per swim transition,
    // none while immersion bobs between the thresholds.
    #[test]
    fn swim_sounds_play_once_per_transition_and_never_while_bobbing_between_thresholds() {
        use postretro_collision::{
            ConvexLeaf, EnvironmentView, EnvironmentVolume, EnvironmentVolumes, LeafPlane,
        };
        const SURFACE: f32 = 0.0;
        let mut descriptor = crate::mod_digest::tests::movement_descriptor();
        descriptor.swim = Some(postretro_foundation::SwimParams {
            speed: 4.5,
            accel: 6.0,
            sink_speed: 0.8,
            enter_depth: 0.5,
            exit_depth: 0.35,
            fluid_jump_velocity: Some(6.5),
        });
        let reach = descriptor.capsule.half_height + descriptor.capsule.radius;
        let (min, max) = (
            Vec3::new(-50.0, -200.0, -50.0),
            Vec3::new(50.0, SURFACE, 50.0),
        );
        let plane = |normal: Vec3, distance: f32| LeafPlane { normal, distance };
        let volumes = EnvironmentVolumes::build(vec![EnvironmentVolume {
            source_entity: 1,
            priority: 0,
            gravity: None,
            push: None,
            force: 1.0,
            fluid: Some(1),
            brushes: vec![ConvexLeaf {
                planes: vec![
                    plane(Vec3::X, max.x),
                    plane(Vec3::NEG_X, -min.x),
                    plane(Vec3::Y, max.y),
                    plane(Vec3::NEG_Y, -min.y),
                    plane(Vec3::Z, max.z),
                    plane(Vec3::NEG_Z, -min.z),
                ],
                aabb_min: min,
                aabb_max: max,
            }],
        }]);
        let view = EnvironmentView::new(-20.0, &volumes, &[6.5, 2.0]);
        let world = crate::collision::CollisionWorld::new();
        let idle = postretro_physics::movement::MovementInput {
            wish_dir: glam::Vec2::ZERO,
            jump_pressed: false,
            dash_pressed: false,
            running: false,
            crouch_intent: false,
            facing_yaw: 0.0,
            facing_pitch: 0.0,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        let (mut registry, pawn) = scene_parts(Vec3::ZERO);
        registry
            .set_component(pawn, PlayerMovementComponent::from_descriptor(&descriptor))
            .expect("movement attaches");
        let (active, local) = (host_table(), local_water());
        let fluids = LocalFluids {
            active: &active,
            local: &local,
        };
        // Wade in, bob between the thresholds, rise out, bob below the entry
        // threshold, wade back in.
        let script = [
            0.2, 0.4, 0.49, 0.6, 0.45, 0.55, 0.4, 0.36, 0.45, 0.3, 0.4, 0.45, 0.49, 0.55,
        ];
        let mut played = Vec::new();
        for immersion in script {
            // Place the pawn at this tick's immersion, as the physics crate's swim
            // hysteresis test does, then run the host's local movement seam.
            let center = SURFACE - immersion * 2.0 * reach + reach;
            registry
                .set_component(
                    pawn,
                    Transform {
                        position: Vec3::new(0.0, center, 0.0),
                        ..Transform::default()
                    },
                )
                .expect("pawn transform");
            let ticks = postretro_sim::sim::run_host_movement_tick(
                &mut registry,
                &world,
                view,
                &[(pawn, idle.clone())],
                1.0 / 60.0,
            );
            let mut emissions = Vec::new();
            for (id, events) in ticks {
                postretro_sim::emission::append_movement_emissions(
                    &events,
                    &emitter(&registry, id),
                    &mut emissions,
                );
            }
            let mut movers = KinematicMoverRenderCollector::new();
            let mut scene = AnchorScene {
                registry: &registry,
                world: None,
                movers: &mut movers,
            };
            for sound in sounds_of(&emissions, fluids, &mut scene) {
                played.push((immersion, sound));
            }
        }
        assert_eq!(
            played,
            [
                (0.6, "sfx/splash_in".to_string()),
                (0.3, "sfx/splash_out".to_string()),
                (0.55, "sfx/splash_in".to_string()),
            ],
        );
    }

    #[test]
    fn an_event_whose_descriptor_names_no_sound_plays_nothing_and_warns_nothing() {
        let table =
            DescriptorSoundTable::build(&[weapon_descriptor("quiet", WeaponSounds::default())]);
        let (registry, pawn) = scene_parts(Vec3::ZERO);
        let mut movers = KinematicMoverRenderCollector::new();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut movers,
        };
        let capture = LogCapture::start();
        let shooter = emitter(&registry, pawn);
        assert_eq!(
            weapon_sound(&table, "activate", Some("quiet"), &shooter, &mut scene),
            None
        );
        assert_eq!(
            weapon_sound(&table, "activate", Some("unknown"), &shooter, &mut scene),
            None
        );
        assert_eq!(
            weapon_sound(&table, "activate", None, &shooter, &mut scene),
            None
        );
        capture.assert_not_logged(log::Level::Warn, "");
    }

    #[test]
    fn an_unknown_sound_of_a_strike_a_charge_or_a_stance_is_named_where_it_stands() {
        let sounding = |entry: &str, name: &str, key: &str| {
            let sound = serde_json::json!({ "sound": key });
            serde_json::json!({ entry: name, "events": { "mark": sound } })
        };
        let weapon: postretro_foundation::WeaponDescriptor =
            serde_json::from_value(serde_json::json!({
                "damage": 5, "range": 2.0, "resolution": "melee",
                "primary": {
                    "trigger": "press", "recoveryMs": 300,
                    "charge": {
                        "minMs": 100, "fullMs": 200,
                        "view": sounding("clip", "windup", "sfx/creak"),
                        "body": sounding("state", "windup", "sfx/grunt"),
                    },
                    "steps": [{
                        "kind": "strike", "name": "slam", "arc": 90, "swingMs": 400,
                        "window": { "startMs": 100, "endMs": 200 },
                        "view": sounding("clip", "slam", "sfx/whoosh"),
                        "body": sounding("state", "slam", "sfx/step"),
                    }],
                },
                "modes": [
                    { "name": "high" },
                    {
                        "name": "low",
                        "clips": { "view": { "idle": sounding("clip", "low", "sfx/hum") } },
                    },
                ],
            }))
            .expect("the weapon parses");
        let mut hammer = weapon_descriptor("hammer", Default::default());
        hammer.weapon = Some(weapon);
        let ctx = ScriptCtx::new();
        ctx.data_registry.borrow_mut().entities = vec![hammer];
        let capture = LogCapture::start();
        assert_eq!(warn_unknown_sound_keys(&ctx, |_| false).len(), 5);
        for (key, origin) in [
            ("creak", "weapon.primary.charge.view.events.mark.sound"),
            ("grunt", "weapon.primary.charge.body.events.mark.sound"),
            (
                "whoosh",
                "weapon.primary strike `slam` view.events.mark.sound",
            ),
            (
                "step",
                "weapon.primary strike `slam` body.events.mark.sound",
            ),
            ("hum", "weapon.modes.low.clips.view.idle.events.mark.sound"),
        ] {
            capture.assert_logged_once(
                log::Level::Warn,
                &format!("unknown sound key `sfx/{key}` (named by `hammer` {origin})"),
            );
        }
    }

    #[test]
    fn unknown_sound_keys_warn_once_and_known_keys_warn_nothing() {
        let ctx = ScriptCtx::new();
        let mut sounds = shotgun_sounds();
        sounds.impact = Some("sfx/missing_hit".to_string());
        sounds.mode_select = Some("sfx/missing_select".to_string());
        let mut shotgun = weapon_descriptor("shotgun", sounds);
        shotgun.weapon.as_mut().unwrap().clips = Some(
            serde_json::from_value(serde_json::json!({
                "view": { "reload": {
                    "clip": "reload",
                    "events": {
                        "mag_in": { "sound": "sfx/missing_mag" },
                        "bolt": { "sound": "sfx/click" },
                    },
                } },
                "body": { "draw": {
                    "state": "draw",
                    "events": { "grab": { "sound": "sfx/missing_grab" } },
                } },
            }))
            .expect("the clips parse"),
        );
        ctx.data_registry.borrow_mut().entities = vec![shotgun];
        ctx.data_registry.borrow_mut().fluids = fluid_registry(vec![fluid(
            "water",
            Some("sfx/missing_splash"),
            Some("sfx/click"),
        )]);
        ctx.data_registry.borrow_mut().populate_level(
            vec![NamedReaction {
                name: "door.open".to_string(),
                unnamed: false,
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "playSound".to_string(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({ "sound": "sfx/missing_hit" }),
                }),
            }],
            Vec::new(),
            &[],
        );
        {
            let mut registry = ctx.registry.borrow_mut();
            let door = registry.spawn(Transform::default());
            let mut mover = KinematicMoverComponent::new(
                3,
                KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO],
                    waypoint_names: vec!["closed".to_string()],
                    speed_mps: 1.0,
                    wait_ms: 0.0,
                    mode: KinematicMoverMode::PingPong,
                    started: false,
                    spin_axis: Vec3::ZERO,
                    initial_spin_rate_rad_s: 0.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: false,
                },
            );
            mover.open_sound = Some("sfx/door_creak".to_string());
            registry.set_component(door, mover).expect("mover attaches");
        }
        let known = [
            "sfx/shotgun_fire",
            "sfx/click",
            "sfx/shotgun_open",
            "sfx/shell_in",
            "sfx/shotgun_pump",
            "sfx/shotgun_vent",
        ];

        let capture = LogCapture::start();
        let unknown = warn_unknown_sound_keys(&ctx, |key| known.contains(&key));
        assert_eq!(
            unknown,
            [
                "sfx/door_creak",
                "sfx/missing_grab",
                "sfx/missing_hit",
                "sfx/missing_mag",
                "sfx/missing_select",
                "sfx/missing_splash"
            ]
        );
        capture.assert_logged_once(log::Level::Warn, "unknown sound key `sfx/missing_hit`");
        capture.assert_logged_once(
            log::Level::Warn,
            "unknown sound key `sfx/missing_select` (named by `shotgun` weapon.sounds.modeSelect)",
        );
        capture.assert_logged_once(
            log::Level::Warn,
            "unknown sound key `sfx/missing_splash` (named by fluid `water` enterSound)",
        );
        for (key, origin) in [
            ("sfx/missing_mag", "view.reload.events.mag_in"),
            ("sfx/missing_grab", "body.draw.events.grab"),
        ] {
            capture.assert_logged_once(
                log::Level::Warn,
                &format!(
                    "unknown sound key `{key}` (named by `shotgun` weapon.clips.{origin}.sound)"
                ),
            );
        }
        capture.assert_logged_once(log::Level::Warn, "unknown sound key `sfx/door_creak`");
        for key in known {
            capture.assert_not_logged(log::Level::Warn, &format!("`{key}`"));
        }
    }
}
