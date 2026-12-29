// A headless frame of the glow stage: the call the frame loop makes, then the
// light bridge's pack, over a registry the test drives.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.8

use std::collections::HashMap;

use postretro_ai::AiRuntime;
use postretro_combat_model::EnvironmentTuning;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::{
    AnimationState, InterruptPolicy, MeshAnimation, MeshAttachment, MeshComponent,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{
    DataRegistry, EntityId, EntityRegistry, EntityTypeDescriptor, MeshDescriptor, Transform,
};
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationToken, GLOW_WHITE, GlowCurve, GlowDescriptor,
    GlowLevel, PlayerMovementComponent, UnchargedGlow, WeaponDescriptor, WeaponGlowDescriptor,
};
use postretro_model::ModelHandle;
use postretro_net::wire::NetworkId;
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use postretro_sim::weapon::activation_prediction::advance_predicted_weapon_tick;
use postretro_sim::weapon::execution::ActivationCommand;
use postretro_sim::weapon::{FireButtonState, ReplicatedWeaponProjection, SlotSample};

use super::{FrameShots, GlowStage, ModelGlow, PresentedGlow};
use crate::netcode::{NetEndpoint, NetRole, tuning_payload_for_pawn};
use crate::scripting::builtins::net_descriptor::materialize_net_descriptor_presentation;
use crate::scripting_systems::light_bridge::LightBridge;
use crate::viewmodel::test_support::weapon_viewmodel_descriptor;

/// The clamp tests' own counter: at most six transitions, three flashes, may
/// fall in any one second.
#[allow(dead_code)]
#[path = "../../../render-cpu/src/flash_clamp/flash_clamp_test_fixtures.rs"]
mod flash_counter;

/// Most transitions `series`, one value a frame, makes in any second.
pub(super) fn worst_transitions(series: &[f32]) -> usize {
    worst_transitions_at(series, DT)
}

/// [`worst_transitions`] for frames `dt` seconds apart.
pub(super) fn worst_transitions_at(series: &[f32], dt: f64) -> usize {
    flash_counter::worst_transitions(series, dt as f32)
}

/// How far `series` moves from its least to its greatest.
pub(super) fn swing(series: &[f32]) -> f32 {
    let max = series.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let min = series.iter().copied().fold(f32::INFINITY, f32::min);
    max - min
}

pub(super) const DT: f64 = 1.0 / 60.0;
/// Glows white at strength 1, unless [`Stage::source`] says otherwise.
pub(super) const MODEL: &str = "models/glowing.gltf";
/// Loaded, with no glowing material.
pub(super) const DARK_MODEL: &str = "models/dark.gltf";
/// Glows far past white.
pub(super) const BRIGHT_MODEL: &str = "models/bright.gltf";
/// Never loads.
pub(super) const UNLOADED_MODEL: &str = "models/unloaded.gltf";

pub(super) struct Stage {
    pub(super) registry: EntityRegistry,
    pub(super) content: DataRegistry,
    pub(super) ai: AiRuntime,
    pub(super) glow: ModelGlow,
    pub(super) lights: LightBridge,
    pub(super) time: f64,
    /// Seconds a frame takes.
    pub(super) dt: f64,
    pub(super) enabled: bool,
    /// What the limiter judges `MODEL` by.
    pub(super) source: EmissiveFlashSource,
    /// This machine's network role; `None` plays alone.
    pub(super) endpoint: Option<NetEndpoint>,
    /// The quick-melee weapon while the view draws it.
    pub(super) quick: Option<EntityId>,
}

impl Stage {
    pub(super) fn new(descriptors: Vec<EntityTypeDescriptor>) -> Self {
        let mut content = DataRegistry::new();
        content.replace_entity_types(descriptors);
        Self {
            registry: EntityRegistry::new(),
            content,
            ai: AiRuntime::new(),
            glow: ModelGlow::default(),
            lights: LightBridge::new(),
            time: 100.0,
            dt: DT,
            enabled: true,
            source: EmissiveFlashSource::new(1.0, [1.0; 3]),
            endpoint: None,
            quick: None,
        }
    }

    /// With the limiter off, so a test reads what a glow asks for.
    pub(super) fn unlimited(descriptors: Vec<EntityTypeDescriptor>) -> Self {
        Self {
            enabled: false,
            ..Self::new(descriptors)
        }
    }

    /// A connected client with the limiter off. It never hears from a host.
    pub(super) fn client(descriptors: Vec<EntityTypeDescriptor>) -> Self {
        let role = NetRole::Connect {
            addr: "127.0.0.1:1".parse().unwrap(),
        };
        Self {
            endpoint: NetEndpoint::from_role(&role, None).expect("an ephemeral endpoint"),
            ..Self::unlimited(descriptors)
        }
    }

    /// This client's display copy of a remote entity of `class`, its tag and
    /// canonical name, built as replication builds a descriptor's.
    pub(super) fn display_copy(&mut self, network_id: u32, class: &str) -> EntityId {
        let (_, name) = class.split_once(':').expect("a tagged class");
        let id = self.registry.spawn(Transform::default());
        assert!(materialize_net_descriptor_presentation(
            name,
            &self.content.entities,
            &mut self.registry,
            id,
            None,
        ));
        let Some(NetEndpoint::Client { replication, .. }) = &mut self.endpoint else {
            panic!("a client");
        };
        replication.map_remote_entity_for_test(NetworkId(network_id), id, class);
        id
    }

    /// Resolve one frame at the current time, as the frame loop does.
    pub(super) fn resolve(&mut self) {
        self.resolve_firing(FrameShots::default());
    }

    /// [`Self::resolve`], on a frame that sounds `shots`.
    pub(super) fn resolve_firing(&mut self, shots: FrameShots<'_>) {
        let limiter = pack_limiter_frame(
            LimiterFrameInput {
                elapsed_seconds: self.dt as f32,
            },
            self.enabled,
            false,
        );
        GlowStage {
            quick: self.quick,
            endpoint: self.endpoint.as_ref(),
            npc_weapons: self.ai.weapons(),
            suppressed: None,
            shots,
            anim_time: self.time,
            limiter: &limiter,
            source_of: &|model| source_of(model, self.source),
        }
        .run(
            &mut self.registry,
            &self.content,
            &mut self.glow,
            &mut self.lights,
        );
    }

    /// One presented frame, after which the clock advances.
    pub(super) fn frame(&mut self) {
        self.frame_firing(FrameShots::default());
    }

    /// [`Self::frame`], on a frame that sounds `shots`.
    pub(super) fn frame_firing(&mut self, shots: FrameShots<'_>) {
        self.resolve_firing(shots);
        self.glow.finish_presentation(true);
        self.time += self.dt;
    }

    pub(super) fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    pub(super) fn body(&self, id: EntityId) -> f32 {
        self.glow.body(id).expect("a declared glow").strength()
    }

    pub(super) fn mount(&self, holder: EntityId, index: usize) -> f32 {
        self.glow
            .mount(holder, index)
            .expect("a declared glow")
            .strength()
    }

    pub(super) fn spawn_mesh(&mut self, mesh: MeshComponent) -> EntityId {
        let id = self.registry.spawn(Transform::default());
        self.registry.set_component(id, mesh).unwrap();
        id
    }

    /// A pawn with movement and an empty inventory. The first is the local one.
    pub(super) fn spawn_pawn(&mut self) -> EntityId {
        let id = self.spawn_mesh(MeshComponent::stateless(DARK_MODEL.to_owned()));
        self.registry
            .set_component(
                id,
                PlayerMovementComponent::from_descriptor(
                    &crate::tests::minimal_player_descriptor(),
                ),
            )
            .unwrap();
        self.registry
            .set_component(id, Inventory::default())
            .unwrap();
        id
    }

    /// Put the weapon named `name` in `pawn`'s slot `slot`.
    pub(super) fn give(&mut self, pawn: EntityId, slot: usize, name: &str) -> EntityId {
        let id = self.registry.spawn(Transform::default());
        let component =
            WeaponComponent::from_descriptor_with_canonical(&self.descriptor(name), Some(name));
        self.registry.set_component(id, component).unwrap();
        self.provenance(id, name, DescriptorSpawnPath::DefaultWeapon);
        self.edit::<Inventory>(pawn, |inventory| inventory.wieldables[slot] = Some(id));
        self.tune(pawn);
        id
    }

    /// Give a client the host tuning of `pawn`, its own: it draws no
    /// first-person weapon the host has not placed.
    fn tune(&mut self, pawn: EntityId) {
        let Some(NetEndpoint::Client { tuning, .. }) = &mut self.endpoint else {
            return;
        };
        *tuning = Some(Box::new(tuning_payload_for_pawn(
            &self.registry,
            pawn,
            &self.content.entities,
            None,
            &EnvironmentTuning {
                level_gravity: 0.0,
                fluids: Default::default(),
                status_names: Vec::new(),
            },
            &[],
            0,
        )));
    }

    pub(super) fn descriptor(&self, name: &str) -> WeaponDescriptor {
        self.content
            .entities
            .iter()
            .find(|entry| entry.canonical_name.as_deref() == Some(name))
            .and_then(|entry| entry.weapon.clone())
            .expect("a weapon of that name")
    }

    pub(super) fn provenance(&mut self, id: EntityId, name: &str, path: DescriptorSpawnPath) {
        self.registry
            .set_component(
                id,
                DescriptorProvenance {
                    canonical_name: name.to_owned(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: path,
                },
            )
            .unwrap();
    }

    pub(super) fn edit<C: postretro_entities::Component + Clone>(
        &mut self,
        id: EntityId,
        edit: impl FnOnce(&mut C),
    ) {
        let mut component = self.registry.get_component::<C>(id).unwrap().clone();
        edit(&mut component);
        self.registry.set_component(id, component).unwrap();
    }

    /// The weapon samples this client last had from its host.
    pub(super) fn host_samples(&mut self, samples: ReplicatedWeaponProjection) {
        let Some(NetEndpoint::Client { state_slots, .. }) = &mut self.endpoint else {
            panic!("a client");
        };
        state_slots.set_weapon_projection_for_test(samples);
    }

    /// The glow of the weapon in hand in the first-person view, the only one it draws.
    pub(super) fn in_hand(&self) -> Option<PresentedGlow> {
        let drawn: Vec<_> = self.glow.first_person.values().copied().collect();
        assert!(drawn.len() <= 1, "{drawn:?}");
        drawn.first().copied()
    }

    /// Show `weapon` in `pawn`'s third-person hand.
    pub(super) fn mount_in_hand(&mut self, pawn: EntityId, weapon: &str) {
        self.edit::<MeshComponent>(pawn, |mesh| {
            mesh.attachments = vec![mounted("hand", MODEL, weapon)];
        });
    }

    pub(super) fn set_heat(&mut self, weapon: EntityId, heat: f32, overheated: bool) {
        self.edit::<WeaponComponent>(weapon, |weapon| {
            let live = weapon.heat.as_mut().expect("a heat weapon");
            live.heat = heat;
            live.overheated = overheated;
        });
    }
}

fn source_of(model: &ModelHandle, own: EmissiveFlashSource) -> Option<EmissiveFlashSource> {
    match &*model.0 {
        MODEL => Some(own),
        BRIGHT_MODEL => Some(EmissiveFlashSource::new(17.0, [1.0; 3])),
        DARK_MODEL => Some(EmissiveFlashSource::DARK),
        _ => None,
    }
}

pub(super) fn level(strength: f32) -> GlowLevel {
    GlowLevel {
        strength,
        color: GLOW_WHITE,
    }
}

pub(super) fn steady(strength: f32) -> GlowDescriptor {
    GlowDescriptor::Steady(level(strength))
}

/// Strength equal to the fraction of `seconds` elapsed.
pub(super) fn ramp(seconds: f32, play_count: Option<u32>) -> GlowDescriptor {
    GlowDescriptor::Curve(GlowCurve {
        period_ms: seconds * 1000.0,
        strength: vec![0.0, 1.0].into(),
        play_count,
        color: GLOW_WHITE,
    })
}

/// An animated mesh of `states`, each with its glow, starting in the first.
pub(super) fn animated(states: &[(&str, Option<GlowDescriptor>)]) -> MeshComponent {
    let table: HashMap<String, AnimationState> = states
        .iter()
        .map(|(name, glow)| {
            (
                (*name).to_owned(),
                AnimationState {
                    clip: (*name).to_owned(),
                    looping: true,
                    crossfade_ms: 0.0,
                    interrupt: InterruptPolicy::Smooth,
                    travel_speed: None,
                    max_playback_rate: None,
                    scale_with_speed: true,
                    playback_rate: None,
                    clip_index: Some(0),
                    glow: glow.clone(),
                },
            )
        })
        .collect();
    let mut mesh = MeshComponent::stateless(MODEL.to_owned());
    mesh.animation = Some(MeshAnimation::new(table, states[0].0.to_owned()));
    mesh
}

/// A `mesh` block that draws `model` and nothing more.
pub(super) fn mesh_descriptor(model: &str) -> MeshDescriptor {
    MeshDescriptor {
        model: model.to_owned(),
        shadow_only: false,
        attachments: Default::default(),
        shadow_bias_scale: 1.0,
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: None,
        glow: None,
    }
}

pub(super) fn weapon(name: &str, glow: Option<WeaponGlowDescriptor>) -> EntityTypeDescriptor {
    let mut descriptor = weapon_viewmodel_descriptor(name, Some(MODEL), None);
    descriptor.weapon.as_mut().unwrap().glow = glow;
    descriptor
}

/// A weapon that overheats at 100 heat.
pub(super) fn heat_weapon(name: &str, overheated: Option<GlowDescriptor>) -> EntityTypeDescriptor {
    let mut descriptor = weapon(
        name,
        Some(
            UnchargedGlow::ByHeat {
                cold: level(0.0),
                hot: level(1.0),
                overheated,
            }
            .into(),
        ),
    );
    descriptor.weapon.as_mut().unwrap().resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind": "heat", "heatPerShot": 25, "overheatAt": 100,
            "coolPerSecond": 20, "coolDelayMs": 500
        }))
        .unwrap(),
    );
    descriptor
}

/// A weapon whose cell holds 20.
pub(super) fn cell_weapon(name: &str) -> EntityTypeDescriptor {
    let mut descriptor = weapon(
        name,
        Some(
            UnchargedGlow::ByCell {
                empty: level(0.0),
                full: level(1.0),
            }
            .into(),
        ),
    );
    descriptor.weapon.as_mut().unwrap().resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind": "cell", "capacity": 20, "costPerShot": 1,
            "regenPerSecond": 5, "regenDelayMs": 500
        }))
        .unwrap(),
    );
    descriptor
}

/// A weapon that takes one second to charge.
pub(super) fn charge_weapon(name: &str) -> EntityTypeDescriptor {
    let idle = UnchargedGlow::Plain(steady(0.0));
    charging(weapon(name, Some(idle.into())), 1.0)
}

/// `descriptor`, a weapon that takes one second to charge, and whose glow
/// builds from its own to `full` as it does.
pub(super) fn charging(mut descriptor: EntityTypeDescriptor, full: f32) -> EntityTypeDescriptor {
    let weapon = descriptor.weapon.as_mut().unwrap();
    weapon.glow.as_mut().expect("a glow").full = Some(level(full));
    weapon.primary = serde_json::from_value(serde_json::json!({
        "trigger": "press", "recoveryMs": 100.0,
        "charge": { "minMs": 200.0, "fullMs": 1000.0 },
        "steps": [{ "kind": "shot" }]
    }))
    .unwrap();
    descriptor
}

pub(super) const CHARGE: ActivationToken = ActivationToken {
    start_tick: 0,
    lane: ActivationLane::Primary,
};

/// Hold `weapon`'s charge for `ticks` fixed ticks.
pub(super) fn hold_charge(weapon: &mut WeaponComponent, ticks: u32) {
    for tick in 0..=ticks {
        charge_tick(
            weapon,
            tick,
            ActivationInput {
                initiation: (tick == 0).then_some(CHARGE),
                ..Default::default()
            },
        );
    }
}

pub(super) fn charge_tick(weapon: &mut WeaponComponent, tick: u32, input: ActivationInput) {
    let button = FireButtonState {
        pressed: input.initiation.is_some(),
        active: input.release.is_none() && input.cancel.is_none(),
    };
    advance_predicted_weapon_tick(
        weapon,
        ActivationCommand {
            quick: Default::default(),
            tick,
            pawn: 1,
            real_command: true,
            input,
            controller_starts: false,
            primary: button,
            secondary: FireButtonState {
                pressed: false,
                active: false,
            },
        },
        false,
        1000.0 / 60.0,
        true,
    );
}

/// The host's samples of a weapon with `heat` of 100 in slot `slot`.
pub(super) fn heat_samples(slot: usize, heat: f32, overheated: bool) -> ReplicatedWeaponProjection {
    ReplicatedWeaponProjection {
        heat: sample(slot, Some(heat)),
        overheat_at: sample(slot, Some(100.0)),
        overheated: sample(slot, overheated),
        cell: sample(slot, None),
        cell_capacity: sample(slot, None),
        ..Default::default()
    }
}

/// The host's samples of a weapon with `cell` of 20 in slot `slot`.
pub(super) fn cell_samples(slot: usize, cell: f32) -> ReplicatedWeaponProjection {
    ReplicatedWeaponProjection {
        heat: sample(slot, None),
        overheat_at: sample(slot, None),
        overheated: sample(slot, false),
        cell: sample(slot, Some(cell)),
        cell_capacity: sample(slot, Some(20.0)),
        ..Default::default()
    }
}

pub(super) fn sample<T>(slot: usize, value: T) -> Option<SlotSample<T>> {
    Some(SlotSample { slot, value })
}

/// `model` mounted at `socket` by the weapon named `weapon`.
pub(super) fn mounted(socket: &str, model: &str, weapon: &str) -> MeshAttachment {
    MeshAttachment::mounted(socket, model, Some(weapon))
}
