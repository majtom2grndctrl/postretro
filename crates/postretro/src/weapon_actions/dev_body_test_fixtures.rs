// The dev player's body as a level spawns it, from the dev mod's own descriptors
// and model files, holding the reference rifle.
// See: context/lib/testing_guide.md

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::{
    ActionLayer, BodyFrame, MeshAnimation, MeshAttachment, MeshComponent,
    resolve_pending_animation_stamps,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{AmmoReserve, EntityId, EntityRegistry, PoseInputs, ScriptCtx, Transform};
use postretro_foundation::{
    MovementState, PlayerMovementComponent, WeaponClipSet, WeaponDescriptor,
};
use postretro_model::fade_store::FadePoseStore;
use postretro_model::gltf_loader::{LoadedModel, SocketBinding, load_model};
use postretro_model::{ClipMetadata, ModelHandle};
use postretro_render_cpu::mesh_instances::MeshInstanceInput;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_visibility::VisibleCells;

use super::machine_test_fixtures::{MachineRig, provenance};
use super::{TickOutcome, WeaponActions};
use crate::coop_fixture_tests::initialize_dev_mod;
use crate::model_glow::ModelGlow;
use crate::scripting::builtins::net_descriptor::materialize_net_mesh_presentation;
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelLoadWarningOwner};
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::scripting_systems::mesh_render::MeshRenderCollector;
use crate::startup::lifecycle::tests::{script_ctx, test_app};
use crate::viewmodel::motion::FrameClock;

const GUN: &str = "models/cyberpunk_weapons/rifle/exo_red.gltf";
/// The rifle as its player sees it.
pub(crate) const RIFLE_VIEW: &str = "models/cyberpunk_weapons/rifle/view.gltf";
const REFERENCE_RIFLE: &str = "reference_rifle";
pub(super) const TICK: f32 = 1.0 / 60.0;

/// A frame showing the latest tick itself, so a timer reads as its tick left it.
pub(super) const AT_TICK: FrameClock = FrameClock {
    tick_dt: TICK,
    ticks: 1,
    alpha: 1.0,
    frame_dt: TICK,
};

/// How the pawn moves, as its movement component says it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Move {
    Stand,
    Run,
    StrafeBack,
    CrouchWalk,
    Fall,
}

pub(crate) struct DevBody {
    /// The dev mod's content.
    pub(super) ctx: ScriptCtx,
    pub(super) actions: WeaponActions,
    pub(super) registry: EntityRegistry,
    pub(super) store: HitZoneStore,
    pub(crate) tables: MeshClipTables,
    pub(crate) model: LoadedModel,
    /// The poses the last [`draw`](Self::draw) left its fades to blend out of.
    pub(super) fades: FadePoseStore,
    pub(super) pawn: EntityId,
    pub(crate) rifle: EntityId,
}

impl DevBody {
    pub(crate) fn new() -> Self {
        let content = dev_content();
        let mut app = test_app();
        let ctx = script_ctx(&app);
        let mut primitives = PrimitiveRegistry::new();
        crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
        initialize_dev_mod(&mut app, &primitives);
        let data = ctx.data_registry.borrow();
        let entities = &data.entities;
        let named = |name: &str| {
            entities
                .iter()
                .find(|entity| entity.canonical_name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("the dev mod defines `{name}`"))
        };
        let player = named("player");
        let body = player.mesh.as_ref().expect("the dev player has a mesh");
        let model = load_model(&content.join(&body.model)).expect("the dev player model loads");

        let mut store = HitZoneStore::new();
        for path in [body.model.as_str(), GUN] {
            store.insert_from_load(path, &content, ModelLoadWarningOwner::GameSide);
        }
        let mut tables = MeshClipTables::new();
        let clips: Vec<ClipMetadata> = model
            .clips
            .iter()
            .map(|clip| ClipMetadata {
                name: clip.name.clone(),
                duration: clip.duration,
            })
            .collect();
        tables.insert_with_bounds(
            ModelHandle::from(body.model.as_str()),
            &clips,
            model.mesh.bounds(),
        );

        let mut registry = EntityRegistry::new();
        let rifle = spawn_weapon(
            &mut registry,
            named(REFERENCE_RIFLE).weapon.as_ref().unwrap(),
        );
        let pawn = registry.spawn(Transform::default());
        let movement = PlayerMovementComponent::from_descriptor(player.movement.as_ref().unwrap());
        registry.set_component(pawn, movement).unwrap();
        registry
            .set_component(pawn, provenance("player", DescriptorSpawnPath::PlayerSpawn))
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(rifle);
        registry.set_component(pawn, inventory).unwrap();
        assert!(materialize_net_mesh_presentation(
            "player",
            entities,
            &mut registry,
            pawn,
            None
        ));
        let mut mesh = registry
            .get_component::<MeshComponent>(pawn)
            .unwrap()
            .clone();
        mesh.body_frame = BodyFrame::View;
        mesh.attachments = vec![MeshAttachment::unresolved("hand_r".into(), GUN.into())];
        registry.set_component(pawn, mesh).unwrap();
        crate::resolve_mesh_entity_bindings(&mut registry, &tables, &store);
        resolve_pending_animation_stamps(&mut registry, 0.0);
        drop(data);
        Self {
            ctx,
            actions: WeaponActions::default(),
            registry,
            store,
            tables,
            model,
            fades: FadePoseStore::default(),
            pawn,
            rifle,
        }
    }

    /// Load what its first-person view draws, the rifle and the arms that hold it, and
    /// name the arms model.
    pub(crate) fn load_view(&mut self) -> String {
        let arms = {
            let content = self.ctx.data_registry.borrow();
            let mut arms = content.entities.iter().filter_map(|it| it.arms.as_ref());
            arms.next().expect("the dev player has arms").model.clone()
        };
        for model in [RIFLE_VIEW, &arms] {
            self.store
                .insert_from_load(model, &dev_content(), ModelLoadWarningOwner::GameSide);
        }
        arms
    }

    /// Its weapon's clips but for the reload's: at rest the body plays no action.
    pub(super) fn reloading_only() -> Self {
        let body = Self::new();
        body.edit_rifle(|rifle| {
            let clips = rifle.clips.as_mut().unwrap();
            clips.body = WeaponClipSet {
                reload: clips.body.reload.take(),
                ..Default::default()
            };
        });
        body
    }

    /// Change the reference rifle's archetype, as a reload of the mod would.
    pub(super) fn edit_rifle(&self, edit: impl FnOnce(&mut WeaponDescriptor)) {
        let mut content = self.ctx.data_registry.borrow_mut();
        let mut entities = content.entities.clone();
        let rifle = entities
            .iter_mut()
            .find(|entity| entity.canonical_name.as_deref() == Some(REFERENCE_RIFLE));
        edit(rifle.unwrap().weapon.as_mut().unwrap());
        content.replace_entity_types(entities);
    }

    pub(super) fn joint(&self, socket: &str) -> usize {
        match self.model.sockets.get(socket) {
            Some(SocketBinding::SkinnedJoint(joint)) => *joint,
            other => panic!("`{socket}` is a skinned socket, not {other:?}"),
        }
    }

    pub(super) fn animation(&self) -> &MeshAnimation {
        let mesh = self.registry.get_component::<MeshComponent>(self.pawn);
        mesh.unwrap().animation.as_ref().unwrap()
    }

    /// Put the rifle `elapsed_ms` into a timed `state` latched at `total_ms`.
    pub(super) fn weapon_state(&mut self, state: WieldableState, total_ms: u32, elapsed_ms: u32) {
        let mut weapon = self
            .registry
            .get_component::<WeaponComponent>(self.rifle)
            .unwrap()
            .clone();
        weapon.state = state;
        weapon.state_total_ms = total_ms;
        weapon.state_remaining_ms = total_ms - elapsed_ms;
        weapon.state_elapsed_sub_ms = 0.0;
        self.registry.set_component(self.rifle, weapon).unwrap();
    }

    /// The ticks since the last frame, in which nothing but the weapon's own timer
    /// spoke, then the frame.
    pub(super) fn present(&mut self, connected_client: bool, clock: FrameClock) {
        let content = self.ctx.data_registry.borrow();
        let pawn = Some(self.pawn);
        for _ in (0..clock.ticks).filter(|_| !connected_client) {
            self.actions.observe_tick(
                &self.registry,
                &content,
                &self.store,
                pawn,
                clock.tick_dt,
                TickOutcome::default(),
            );
        }
        self.actions.present(
            &mut self.registry,
            &content,
            &self.store,
            pawn,
            connected_client,
            clock,
        );
    }

    /// The same pawn and content on the real weapon machine, with rounds to spare.
    pub(crate) fn into_machine(mut self) -> MachineRig {
        self.registry.mark_local_player_pawn(self.pawn).unwrap();
        let mut reserve = AmmoReserve::new();
        reserve.credit("bullets.rifle", 100);
        self.registry.set_component(self.pawn, reserve).unwrap();
        *self.ctx.registry.borrow_mut() = self.registry;
        MachineRig::over(self.ctx, self.store, self.pawn)
    }

    pub(super) fn pose(&mut self, inputs: Option<PoseInputs>) {
        let mut mesh = self
            .registry
            .get_component::<MeshComponent>(self.pawn)
            .unwrap()
            .clone();
        mesh.pose_inputs = inputs;
        self.registry.set_component(self.pawn, mesh).unwrap();
    }

    /// One tick of the body's locomotion selection, as the sim runs it.
    pub(super) fn walk(&mut self, how: Move, now: f64) {
        let mut movement = self
            .registry
            .get_component::<PlayerMovementComponent>(self.pawn)
            .unwrap()
            .clone();
        let forward = Vec3::NEG_Z;
        let grounded = how != Move::Fall;
        movement.set_grounded(grounded);
        movement.air_ticks = if grounded { 0 } else { 60 };
        movement.movement_state = match how {
            Move::CrouchWalk => MovementState::Crouching { eye_current: 0.2 },
            _ => MovementState::Normal,
        };
        movement.velocity = match how {
            Move::Stand => Vec3::ZERO,
            Move::Run => forward * 11.0,
            Move::StrafeBack => (Vec3::X - forward * 2.0).normalize() * 11.0,
            Move::CrouchWalk => forward * 3.0,
            Move::Fall => forward * 7.0 + Vec3::NEG_Y * 4.0,
        };
        self.registry.set_component(self.pawn, movement).unwrap();
        crate::sim::update_player_animation_locomotion(&mut self.registry, &self.store, now);
        resolve_pending_animation_stamps(&mut self.registry, now);
    }

    /// Put `action` on the body in place of what the driver wrote.
    pub(super) fn act(&mut self, action: ActionLayer) {
        let mut mesh = self
            .registry
            .get_component::<MeshComponent>(self.pawn)
            .unwrap()
            .clone();
        mesh.animation.as_mut().unwrap().action = action;
        self.registry.set_component(self.pawn, mesh).unwrap();
    }

    /// The body, then the gun in its hand, as one frame's world collection draws
    /// them.
    pub(super) fn draw(&mut self, now: f64) -> Vec<MeshInstanceInput> {
        let mut collector = MeshRenderCollector::new();
        collector.collect_with_mirror(
            &self.registry,
            &crate::runtime_movers::tests::single_cell_world(Default::default()),
            &VisibleCells::DrawAll,
            None,
            1.0,
            now,
            &self.tables,
            Vec3::ZERO,
            &self.store,
            &mut self.fades,
            &ModelGlow::default(),
        );
        self.fades.end_collection();
        collector.instances().to_vec()
    }

    /// Each joint where the renderer's palette for `body` puts it, in model space.
    pub(super) fn drawn_joints(&self, body: &MeshInstanceInput) -> Vec<Mat4> {
        postretro_renderer::sample_palette_for_test(
            &self.model,
            &body.sample,
            body.pose_inputs.as_ref(),
            body.fade_owner,
            &self.fades,
        )
        .iter()
        .zip(&self.model.skeleton.joints)
        .map(|(entry, joint)| {
            Mat4::from_cols_array_2d(&entry.matrix)
                * Mat4::from_cols_array_2d(&joint.inverse_bind).inverse()
        })
        .collect()
    }
}

fn dev_content() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/dev")
}

fn spawn_weapon(registry: &mut EntityRegistry, weapon: &WeaponDescriptor) -> EntityId {
    let id = registry.spawn(Transform::default());
    registry
        .set_component(id, WeaponComponent::from_descriptor(weapon))
        .unwrap();
    registry
        .set_component(
            id,
            provenance(REFERENCE_RIFLE, DescriptorSpawnPath::DefaultWeapon),
        )
        .unwrap();
    id
}

/// Aiming up and across the heading, with the ground risen under one foot.
pub(super) fn aiming_on_a_step() -> PoseInputs {
    let mut inputs = PoseInputs {
        aim_pitch: 0.5,
        aim_yaw: 0.4,
        heading_yaw: -0.2,
        foot_count: 2,
        ..PoseInputs::default()
    };
    for (foot, contact_height) in inputs.feet.iter_mut().zip([0.15, 0.0]) {
        foot.contact_height = contact_height;
        foot.normal = Vec3::Y;
        foot.hit = true;
    }
    inputs
}
