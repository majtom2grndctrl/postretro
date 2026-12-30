// Ghost draw collection: mapped-cell culling, holder + weapon groups at the mapped
// transform, fading ghosts after despawn, and the per-ghost flash clamp's wiring.
// See: context/lib/rendering_pipeline.md §7.9, §7.8 · context/lib/entity_model.md §7d

use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};
use postretro_entities::components::mesh::{
    ActionClip, ActionLayer, AnimationState, AttachmentBinding, BodyFrame, InterruptPolicy,
    MeshAnimation, MeshAttachment, MeshComponent, capsule_center_to_feet_origin_offset,
    resolve_pending_animation_stamps,
};
use postretro_entities::{EntityRegistry, PoseInputs, SlotTable, SlotValue, Transform};
use postretro_foundation::{
    DescriptorError, GhostStyle, GhostStyleDescriptor, GhostStyleRegistry, SET_GHOST_LINK_MEMBERS,
    SeamlessMapping,
};
use postretro_level_format::ghost_links::GhostMembers;
use postretro_level_loader::{CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld};
use postretro_model::anim::ActionLayerMask;
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_model::pose_modifier::{JointMask, ModifierEntry, PoseModifier, PoseModifierStack};
use postretro_model::skeleton::{
    AnimationClip, Interp, Joint, JointTracks, RestLocal, Skeleton, Track,
};
use postretro_render_cpu::flash_clamp::INTENSITY_RATE_PER_SECOND;
use postretro_render_cpu::flash_limiter::{
    FLASH_LIMITER_SLOT, HITCH_CEILING_SECONDS, LimiterFrameInput, pack_limiter_frame,
};
use postretro_render_data::cone_frustum::Aabb;
use postretro_visibility::VisibleCells;
use serde_json::json;

use super::*;

use crate::ghost_links::app_test_fixtures::{FRAME_SECONDS, LinkedApp, box_link};
use crate::ghost_links::{GhostCategory, GhostLook};
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
use crate::scripting_systems::mesh_render::MeshRenderCollector;

/// Cell 0 holds the real copy (x >= 0), cell 1 the other copy (x < 0).
const REAL_CELL: usize = 0;
const MAPPED_CELL: usize = 1;
const SOURCE: Vec3 = Vec3::new(12.0, 0.0, 2.0);
const STYLE: GhostLook = GhostLook {
    tint: [0.6, 0.8, 1.0],
    opacity: 0.5,
    saturation: 0.25,
};
const SOCKET: Vec3 = Vec3::new(0.3, 1.2, 0.1);

fn cell(min: Vec3, max: Vec3) -> CellData {
    CellData {
        bounds_min: min,
        bounds_max: max,
        face_start: 0,
        face_count: 0,
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: false,
        is_exterior: false,
        is_drawable: false,
    }
}

fn two_copy_world() -> LevelWorld {
    LevelWorld::new_visibility_only(
        vec![
            cell(Vec3::new(0.0, -100.0, -100.0), Vec3::splat(100.0)),
            cell(Vec3::splat(-100.0), Vec3::new(0.0, 100.0, 100.0)),
        ],
        Vec::new(),
        CellLocatorChild::Node(0),
        vec![CellLocatorNodeData {
            plane_normal: Vec3::X,
            plane_distance: 0.0,
            front: CellLocatorChild::Cell(REAL_CELL),
            back: CellLocatorChild::Cell(MAPPED_CELL),
        }],
        Vec::new(),
        false,
    )
    .unwrap()
}

/// Landmark in the real copy, target in the other, a quarter turn apart.
fn mapping() -> SeamlessMapping {
    SeamlessMapping::new(
        Vec3::new(10.0, 0.0, 0.0),
        0.0,
        Vec3::new(-20.0, 0.0, 0.0),
        std::f32::consts::FRAC_PI_2,
    )
}

/// A player pawn with a rigidly mounted third-person weapon. Its transform
/// stays in the view frame, so its body is marked [`BodyFrame::View`] as every
/// player materialization marks it.
fn spawn_pawn(registry: &mut EntityRegistry, at: Vec3) -> EntityId {
    let id = registry.spawn(Transform {
        position: at,
        ..Default::default()
    });
    let mut mesh =
        MeshComponent::stateless("models/pawn.gltf".to_string()).with_body_frame(BodyFrame::View);
    mesh.attachments = vec![MeshAttachment {
        socket: "hand".to_string(),
        model: "models/gun.gltf".to_string(),
        binding: AttachmentBinding::Rigid(Mat4::from_translation(SOCKET)),
        weapon: None,
    }];
    registry.set_component(id, mesh).unwrap();
    id
}

fn source_pose() -> Transform {
    Transform {
        position: SOURCE,
        rotation: Quat::from_rotation_y(0.4),
        scale: Vec3::ONE,
    }
}

/// `members` each carrying the look `look` gives it, as membership hands them
/// to the draw.
fn with_looks(
    members: &[GhostMember],
    look: impl Fn(&GhostMember) -> GhostLook,
) -> Vec<GhostMember> {
    members
        .iter()
        .map(|member| GhostMember {
            look: look(member),
            ..*member
        })
        .collect()
}

fn member(entity: EntityId, membership: f32, frozen: bool) -> GhostMember {
    let mapping = mapping();
    let source = source_pose();
    GhostMember {
        link: 0,
        entity,
        category: GhostCategory::Players,
        membership,
        frozen,
        mapping,
        source,
        mapped: Transform {
            position: mapping.point(source.position),
            rotation: mapping.rotation() * source.rotation,
            scale: source.scale,
        },
        look: STYLE,
    }
}

struct Fixture {
    world: LevelWorld,
    tables: MeshClipTables,
    collector: GhostRenderCollector,
}

impl Fixture {
    fn new() -> Self {
        Self {
            world: two_copy_world(),
            tables: MeshClipTables::new(),
            collector: GhostRenderCollector::new(),
        }
    }

    fn collect_with(
        &mut self,
        registry: &EntityRegistry,
        members: &[GhostMember],
        visible: &VisibleCells,
        look: impl Fn(&GhostMember) -> GhostLook,
        limiter: Option<LimiterFrameUniform>,
    ) {
        self.judge_with(registry, members, look, limiter);
        self.view(visible);
    }

    fn view(&mut self, visible: &VisibleCells) {
        self.collector.collect(&GhostView {
            world: &self.world,
            visible,
            camera_pos: Vec3::ZERO,
        });
    }

    fn judge_with(
        &mut self,
        registry: &EntityRegistry,
        members: &[GhostMember],
        look: impl Fn(&GhostMember) -> GhostLook,
        limiter: Option<LimiterFrameUniform>,
    ) {
        let socket_poses = SocketPoseResolver::empty();
        let members = with_looks(members, look);
        self.collector.judge(
            registry,
            &members,
            &mut FadePoseStore::default(),
            &GhostJudgeFrame {
                anim_time: 0.0,
                tables: &self.tables,
                socket_poses: &socket_poses,
                force_resample_model: &|_| false,
                limiter,
                transparency: Default::default(),
            },
        );
    }

    fn collect(&mut self, registry: &EntityRegistry, members: &[GhostMember]) {
        self.collect_with(registry, members, &VisibleCells::DrawAll, |_| STYLE, None);
    }

    /// The emitted holder's presented opacity, 0 when nothing drew.
    fn presented(&self) -> (f32, [f32; 3]) {
        match self.collector.instances().first().map(|i| i.presentation) {
            Some(MeshPresentation::Ghost(look)) => (look.opacity, look.tint),
            Some(other) => panic!("ghost collector emitted {other:?}"),
            None => (0.0, [0.0; 3]),
        }
    }
}

/// The real draw's holder transform for the source pose: what the ghost maps.
/// A player body (`View`) draws its model front along the view forward, so its
/// holder takes the half turn; a model-bodied member (`Model`) draws at its
/// rotation unturned.
fn real_holder_transform(frame: BodyFrame) -> Mat4 {
    let source = source_pose();
    Mat4::from_scale_rotation_translation(
        source.scale,
        frame.model_rotation(source.rotation),
        source.position,
    )
}

#[test]
fn ghost_draws_when_its_mapped_cell_is_visible_whatever_the_real_cell() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    let members = [member(pawn, 1.0, false)];
    assert_eq!(
        fixture.world.locate_cell(members[0].mapped.position),
        MAPPED_CELL,
        "fixture: the mapping lands in the other copy"
    );

    for (visible, draws) in [
        (vec![REAL_CELL as u32, MAPPED_CELL as u32], true),
        (vec![MAPPED_CELL as u32], true),
        (vec![REAL_CELL as u32], false),
        (vec![], false),
    ] {
        fixture.collect_with(
            &registry,
            &members,
            &VisibleCells::Culled(visible.clone()),
            |_| STYLE,
            None,
        );
        assert_eq!(
            fixture.collector.instances().len(),
            if draws { 2 } else { 0 },
            "visible cells {visible:?}"
        );
    }
}

/// A ghost standing on the mapped copy's floor culls above it, as the real
/// draw does: its mapped origin lies on the floor plane, which a downward-facing
/// splitter would hand to the cell beneath (here, the real copy's cell). One
/// sunk past the lift still culls there.
#[test]
fn ghost_on_a_downward_facing_floor_plane_draws_in_the_mapped_room() {
    use postretro_render_cpu::mesh_pass::MESH_CULL_LIFT;
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    fixture.world.cell_locator_nodes[0] = CellLocatorNodeData {
        plane_normal: Vec3::NEG_Y,
        plane_distance: 0.0,
        front: CellLocatorChild::Cell(REAL_CELL),
        back: CellLocatorChild::Cell(MAPPED_CELL),
    };
    let drawn = |fixture: &mut Fixture, feet_y: f32| {
        let mut ghost = member(pawn, 1.0, false);
        ghost.source.position.y = feet_y;
        fixture.collect_with(
            &registry,
            &[ghost],
            &VisibleCells::Culled(vec![MAPPED_CELL as u32]),
            |_| STYLE,
            None,
        );
        fixture
            .collector
            .instances()
            .first()
            .map(|holder| holder.transform.w_axis.truncate())
    };

    let feet = drawn(&mut fixture, 0.0).expect("a ghost standing on the floor draws");
    assert_eq!(
        feet.y, 0.0,
        "fixture: its mapped feet lie on the floor plane"
    );
    assert_eq!(
        fixture.world.locate_cell(feet),
        REAL_CELL,
        "fixture: the bare mapped origin ties into the cell beneath"
    );
    assert_eq!(
        fixture.collector.instances().len(),
        2,
        "holder and weapon draw"
    );
    assert_eq!(
        drawn(&mut fixture, -2.0 * MESH_CULL_LIFT),
        None,
        "a ghost sunk past the lift stays culled in the cell beneath",
    );
}

/// A ghost of a prop hung upright from the mapped copy's ceiling, pivoted at
/// its top, locates as the real draw does: its lift enters the solid above, so
/// its pivot decides, and the pivot ties into the room below the ceiling.
#[test]
fn ghost_hung_from_a_ceiling_falls_back_to_its_mapped_pivot() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    // The ceiling brush's downward-facing bottom face at y = 0: the room below
    // is the front, the solid above the back.
    fixture.world.cell_locator_nodes[0] = CellLocatorNodeData {
        plane_normal: Vec3::NEG_Y,
        plane_distance: 0.0,
        front: CellLocatorChild::Cell(MAPPED_CELL),
        back: CellLocatorChild::Cell(REAL_CELL),
    };
    fixture.world.cells[REAL_CELL].is_solid = true;

    fixture.collect_with(
        &registry,
        &[member(pawn, 1.0, false)],
        &VisibleCells::Culled(vec![MAPPED_CELL as u32]),
        |_| STYLE,
        None,
    );
    assert_eq!(
        fixture.collector.instances().len(),
        2,
        "holder and weapon draw"
    );
}

/// The room above the solid, and the solid's own cell.
const ROOM: u32 = MAPPED_CELL as u32;
const SOLID: usize = REAL_CELL;
const BODY_HEIGHT: f32 = 1.8;

/// The ghost of a capsule-centred pawn, its mapped feet at y = 0.
fn standing_ghost(registry: &mut EntityRegistry) -> GhostMember {
    let pawn = spawn_pawn(registry, SOURCE);
    let mesh = registry
        .get_component::<MeshComponent>(pawn)
        .unwrap()
        .clone()
        .with_origin_offset(capsule_center_to_feet_origin_offset(0.35, BODY_HEIGHT));
    registry.set_component(pawn, mesh).unwrap();
    let mut ghost = member(pawn, 1.0, false);
    ghost.source.position.y += BODY_HEIGHT * 0.5;
    ghost.mapped.position.y += BODY_HEIGHT * 0.5;
    ghost
}

/// A solid filling the mapped copy up to `top`, the room above it.
fn sink_in_solid(fixture: &mut Fixture, top: f32) {
    fixture.world.cell_locator_nodes[0] = CellLocatorNodeData {
        plane_normal: Vec3::Y,
        plane_distance: top,
        front: CellLocatorChild::Cell(ROOM as usize),
        back: CellLocatorChild::Cell(SOLID),
    };
    fixture.world.cells[SOLID].is_solid = true;
}

// Regression: a pawn's ghost vanished while its feet were inside a solid only
// the copy it is shown in has, such as a fallen slab its squad walks through.
#[test]
fn ghost_with_its_feet_in_a_solid_draws_by_the_part_of_its_body_above() {
    let mut registry = EntityRegistry::new();
    let ghost = standing_ghost(&mut registry);
    let mut fixture = Fixture::new();
    let mut drawn = |top: f32, closed: bool, visible: Vec<u32>| {
        sink_in_solid(&mut fixture, top);
        fixture.world.cells[SOLID].is_solid = closed;
        fixture.collect_with(
            &registry,
            &[ghost],
            &VisibleCells::Culled(visible),
            |_| STYLE,
            None,
        );
        fixture.collector.instances().len()
    };

    for top in [0.127, 0.5, 1.2] {
        assert_eq!(
            drawn(top, true, vec![ROOM]),
            2,
            "holder and weapon draw above a solid {top} m high"
        );
        assert_eq!(
            drawn(top, true, vec![]),
            0,
            "above a solid {top} m high, but its room is out of view"
        );
    }
    assert_eq!(
        drawn(BODY_HEIGHT + 0.2, true, vec![ROOM]),
        0,
        "a ghost wholly inside a solid stays culled"
    );
    assert_eq!(
        drawn(0.5, false, vec![ROOM]),
        0,
        "feet in an open cell out of view cull the whole ghost, as they do a real body"
    );
}

/// A ghost sunk in a slab 10 cm short of the next room belongs to the room its
/// body stands in, however near the other is.
#[test]
fn ghost_with_its_feet_in_a_solid_never_draws_by_the_room_past_a_near_wall() {
    const FAR_ROOM: u32 = 2;
    let mut registry = EntityRegistry::new();
    let ghost = standing_ghost(&mut registry);
    let mut fixture = Fixture::new();
    sink_in_solid(&mut fixture, 0.5);
    let far = fixture.world.cells[ROOM as usize].clone();
    fixture.world.cells.push(far);
    let slab = fixture.world.cell_locator_nodes[0].clone();
    fixture.world.cell_locator_nodes = vec![
        CellLocatorNodeData {
            plane_normal: Vec3::X,
            plane_distance: ghost.mapped.position.x + 0.1,
            front: CellLocatorChild::Cell(FAR_ROOM as usize),
            back: CellLocatorChild::Node(1),
        },
        slab,
    ];

    for (visible, draws) in [(ROOM, 2), (FAR_ROOM, 0)] {
        fixture.collect_with(
            &registry,
            &[ghost],
            &VisibleCells::Culled(vec![visible]),
            |_| STYLE,
            None,
        );
        assert_eq!(
            fixture.collector.instances().len(),
            draws,
            "cell {visible} visible"
        );
    }
}

#[test]
fn pawn_ghost_group_carries_its_weapon_attachment_at_the_mapped_transform() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();

    fixture.collect(&registry, &[member(pawn, 0.5, false)]);

    let instances = fixture.collector.instances();
    assert_eq!(instances.len(), 2, "holder then its weapon, one group");
    let mapped = mapping().matrix();
    let holder = mapped * real_holder_transform(BodyFrame::View);
    let weapon = holder * Mat4::from_translation(SOCKET);
    assert!(instances[0].transform.abs_diff_eq(holder, 1e-5));
    assert!(instances[1].transform.abs_diff_eq(weapon, 1e-5));
    let ghost_view_forward = mapping().rotation() * source_pose().rotation * Vec3::NEG_Z;
    assert!(
        instances[0]
            .transform
            .transform_vector3(Vec3::Z)
            .abs_diff_eq(ghost_view_forward, 1e-5),
        "the ghost body fronts model +Z along the mapped view forward"
    );
    assert_eq!(instances[0].model.as_str(), "models/pawn.gltf");
    assert_eq!(instances[1].model.as_str(), "models/gun.gltf");
    let seed = pawn.to_raw();
    assert_eq!(
        instances[0].palette_cache_key,
        MeshPaletteCacheKey::Ghost {
            link: 0,
            holder: seed,
            attachment_index: None
        }
    );
    assert_eq!(
        instances[1].palette_cache_key,
        MeshPaletteCacheKey::Ghost {
            link: 0,
            holder: seed,
            attachment_index: Some(0)
        }
    );
    let expected = MeshPresentation::Ghost(GhostInstanceLook {
        opacity: STYLE.opacity * 0.5,
        saturation: STYLE.saturation,
        tint: STYLE.tint,
    });
    for instance in instances {
        assert_eq!(
            instance.presentation, expected,
            "one look for the whole group"
        );
        assert!(instance.forward_visible);
        assert!(!instance.dynamic_shadow_visible, "a ghost casts no shadow");
    }
}

const AIMING_HOLDER: &str = "models/aiming_pawn.gltf";

/// [`AIMING_HOLDER`]'s pose data: two joints, the child (the weapon socket) 2 m
/// up its root and bent by the aim pitch, an idle clip carrying the root 3 m
/// along +x, and an action clip holding the child 1 m up it.
fn aim_pitch_socket_store() -> HitZoneStore {
    let skeleton = Skeleton {
        joints: vec![
            Joint {
                parent: None,
                inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
                rest_local: RestLocal::default(),
            },
            Joint {
                parent: Some(0),
                inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
                rest_local: RestLocal {
                    translation: Vec3::new(0.0, 2.0, 0.0),
                    ..RestLocal::default()
                },
            },
        ],
    };
    let clip = AnimationClip {
        name: "idle".to_string(),
        duration: 0.0,
        joints: vec![
            JointTracks {
                translation: Track::new(vec![0.0], vec![Vec3::new(3.0, 0.0, 0.0)], Interp::Linear)
                    .expect("one finite key builds"),
                ..JointTracks::default()
            },
            JointTracks::default(),
        ],
        travel_speed: None,
        events: Vec::new(),
    };
    let action = AnimationClip {
        name: "action".to_string(),
        joints: vec![
            JointTracks::default(),
            JointTracks {
                translation: Track::new(vec![0.0], vec![Vec3::Y], Interp::Linear)
                    .expect("one finite key builds"),
                ..JointTracks::default()
            },
        ],
        ..AnimationClip::default()
    };
    let mut socket = JointMask::new();
    assert!(socket.insert(1));
    let mut store = HitZoneStore::new();
    store.insert_for_test(
        ModelHandle::from(AIMING_HOLDER),
        ModelHitZones::for_test(
            Arc::new(skeleton),
            Arc::new(vec![clip, action]),
            vec![None, None],
            HashMap::new(),
            None,
            Vec::new(),
            Arc::new(PoseModifierStack::new(vec![ModifierEntry {
                mask: socket,
                modifier: PoseModifier::AimPitchBend {
                    bend_weights: vec![1.0],
                },
            }])),
        )
        .with_action_mask(ActionLayerMask::from_upper_body(socket)),
    );
    store
}

/// A player pawn of [`AIMING_HOLDER`] at the source pose aiming at
/// `aim_pitch`, its third-person weapon on the socket the pitch bends.
fn aiming_pawn(registry: &mut EntityRegistry, aim_pitch: f32) -> EntityId {
    let id = registry.spawn(source_pose());
    let mut states = HashMap::new();
    states.insert(
        "idle".to_string(),
        AnimationState {
            clip: "idle".into(),
            looping: true,
            crossfade_ms: 0.0,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: Some(0),
            glow: None,
        },
    );
    let mut mesh = MeshComponent::animated(
        AIMING_HOLDER.to_string(),
        MeshAnimation::new(states, "idle".to_string()),
    );
    // A player's pose inputs stay in the view frame: aim and heading are its
    // view yaw, and the body takes the turn at the draw.
    let (view_yaw, _, _) = source_pose().rotation.to_euler(glam::EulerRot::YXZ);
    mesh.pose_inputs = Some(PoseInputs {
        aim_pitch,
        aim_yaw: view_yaw,
        heading_yaw: view_yaw,
        ..Default::default()
    });
    mesh.body_frame = BodyFrame::View;
    mesh.attachments = vec![MeshAttachment {
        socket: "hand".to_string(),
        model: "models/gun.gltf".to_string(),
        binding: AttachmentBinding::Skinned(1),
        weapon: None,
    }];
    registry.set_component(id, mesh).unwrap();
    resolve_pending_animation_stamps(registry, 0.0);
    id
}

/// The clips [`AIMING_HOLDER`] states name.
fn aiming_tables() -> MeshClipTables {
    let mut tables = MeshClipTables::new();
    tables.insert_with_bounds(
        ModelHandle::from(AIMING_HOLDER),
        &[postretro_model::ClipMetadata {
            name: "idle".to_string(),
            duration: 0.0,
        }],
        Aabb::default(),
    );
    tables
}

/// One frame of `pawn` over [`aim_pitch_socket_store`]: its real draw and its
/// ghost's, both capturing into `fades`.
fn draw_real_and_ghost(
    registry: &EntityRegistry,
    pawn: EntityId,
    fades: &mut FadePoseStore,
) -> (Vec<MeshInstanceInput>, Vec<MeshInstanceInput>) {
    let store = aim_pitch_socket_store();
    let tables = aiming_tables();
    let mut fixture = Fixture::new();
    let mut real = MeshRenderCollector::new();
    real.collect_with_mirror(
        registry,
        &fixture.world,
        &VisibleCells::DrawAll,
        None,
        1.0,
        0.0,
        &tables,
        Vec3::ZERO,
        &store,
        fades,
        &crate::model_glow::ModelGlow::default(),
    );
    let socket_poses = SocketPoseResolver::new(&store);
    fixture.collector.judge(
        registry,
        &[member(pawn, 1.0, false)],
        fades,
        &GhostJudgeFrame {
            anim_time: 0.0,
            tables: &tables,
            socket_poses: &socket_poses,
            force_resample_model: &|_| false,
            limiter: None,
            transparency: Default::default(),
        },
    );
    fixture.view(&VisibleCells::DrawAll);
    (
        real.instances().to_vec(),
        fixture.collector.instances().to_vec(),
    )
}

// A ghost pawn presents its real draw carried through the mapping: the body
// turned to front model +Z along its view, the aim pitch its pose modifiers
// bend by, and the third-person weapon on the socket that pitch bends. The
// mapping turns yaw only, so the pitch passes through: the weapon sits on the
// ghost holder as the source's aim pitch places it. The ghost composes the
// mapping onto the real turned draw and never turns the body a second time.
#[test]
fn a_ghost_pawn_presents_its_mapped_real_draw_aim_pitch_and_weapon_included() {
    let mapped = mapping().matrix();
    for aim_pitch in [0.0, 0.5] {
        let mut registry = EntityRegistry::new();
        let pawn = aiming_pawn(&mut registry, aim_pitch);
        let (real, ghost) = draw_real_and_ghost(&registry, pawn, &mut Default::default());
        assert_eq!(ghost.len(), 2, "pitch {aim_pitch}: holder then its weapon");
        assert_eq!(real.len(), ghost.len());
        for (real, ghost) in real.iter().zip(&ghost) {
            assert_eq!(ghost.model, real.model);
            assert!(
                ghost.transform.abs_diff_eq(mapped * real.transform, 1e-4),
                "pitch {aim_pitch}: {} at the mapped real transform",
                ghost.model.as_str()
            );
            assert_eq!(ghost.pose_inputs, real.pose_inputs);
        }
        assert_eq!(
            ghost[0].pose_inputs.map(|inputs| inputs.aim_pitch),
            Some(aim_pitch),
            "the aim pitch passes through the mapping"
        );
        let ghost_view_forward = mapping().rotation() * source_pose().rotation * Vec3::NEG_Z;
        assert!(
            ghost[0]
                .transform
                .transform_vector3(Vec3::Z)
                .abs_diff_eq(ghost_view_forward, 1e-4),
            "pitch {aim_pitch}: the ghost body fronts model +Z along the mapped view forward"
        );
        let socket = ghost[0].transform.inverse() * ghost[1].transform;
        let bent = Mat4::from_translation(Vec3::new(3.0, 0.0, 0.0))
            * Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0))
            * Mat4::from_rotation_x(-aim_pitch);
        assert!(
            socket.abs_diff_eq(bent, 1e-4),
            "pitch {aim_pitch}: the weapon rides the pitch-bent socket: {socket:?}"
        );
    }
}

fn set_action(registry: &mut EntityRegistry, pawn: EntityId, action: ActionLayer) {
    let mut mesh = registry
        .get_component::<MeshComponent>(pawn)
        .unwrap()
        .clone();
    mesh.animation.as_mut().unwrap().action = action;
    registry.set_component(pawn, mesh).unwrap();
}

#[test]
fn a_ghost_pawn_plays_the_action_its_real_draw_plays() {
    let aim_pitch = 0.5;
    let mut registry = EntityRegistry::new();
    let pawn = aiming_pawn(&mut registry, aim_pitch);
    let action = ActionClip {
        clip_index: 1,
        time: 0.0,
        looping: false,
    };
    set_action(&mut registry, pawn, ActionLayer::playing(action));

    let (real, ghost) = draw_real_and_ghost(&registry, pawn, &mut Default::default());
    assert!(real[0].sample.action.is_some());
    assert_eq!(ghost[0].sample, real[0].sample);
    // The base clip's root, the action's socket, then the aim bend over both.
    let socket = ghost[0].transform.inverse() * ghost[1].transform;
    let composed =
        Mat4::from_translation(Vec3::new(3.0, 1.0, 0.0)) * Mat4::from_rotation_x(-aim_pitch);
    assert!(socket.abs_diff_eq(composed, 1e-4), "{socket}");
}

/// The action cut off halfway in and just now starting back out: both draws show
/// the pose frozen at the cut, out of the one capture, with the weapon on it.
#[test]
fn a_ghost_pawn_shares_its_real_draws_captured_fade() {
    let mut registry = EntityRegistry::new();
    let pawn = aiming_pawn(&mut registry, 0.0);
    let action = ActionClip {
        clip_index: 1,
        time: 0.0,
        looping: false,
    };
    let halfway = ActionLayer::fading(None, Some(action), 0.5);
    set_action(&mut registry, pawn, halfway);
    let mut fades = FadePoseStore::default();
    let (before, _) = draw_real_and_ghost(&registry, pawn, &mut fades);
    assert!(fades.is_empty(), "nothing was interrupted yet");

    let cut = ActionLayer::interrupting(1, halfway.blend().unwrap(), None, 0.0);
    set_action(&mut registry, pawn, cut);
    let (real, ghost) = draw_real_and_ghost(&registry, pawn, &mut fades);
    fades.end_collection();
    assert_eq!(fades.len(), 1);
    let weapon = |drawn: &[MeshInstanceInput]| drawn[0].transform.inverse() * drawn[1].transform;
    for (drawn, name) in [(&real, "the real draw"), (&ghost, "its ghost")] {
        assert!(
            weapon(drawn).abs_diff_eq(weapon(&before), 1e-4),
            "{name} goes on from the drawn pose"
        );
        assert_eq!(drawn[0].fade_owner, FadeOwner::Entity(pawn.to_raw()));
    }
}

/// Its body is gone, so a pose dropped while the ghost is out of sight could never be
/// captured again.
#[test]
fn a_fading_ghost_out_of_sight_keeps_its_captured_fade() {
    let mut registry = EntityRegistry::new();
    let pawn = aiming_pawn(&mut registry, 0.0);
    let action = ActionClip {
        clip_index: 1,
        time: 0.0,
        looping: false,
    };
    let halfway = ActionLayer::fading(None, Some(action), 0.5);
    let cut = ActionLayer::interrupting(1, halfway.blend().unwrap(), None, 0.0);
    set_action(&mut registry, pawn, cut);
    let store = aim_pitch_socket_store();
    let socket_poses = SocketPoseResolver::new(&store);
    let tables = aiming_tables();
    let mut fixture = Fixture::new();
    let mut fades = FadePoseStore::default();
    let elsewhere = VisibleCells::Culled(vec![REAL_CELL as u32]);
    for (frozen, visible, drawn) in [
        (false, &VisibleCells::DrawAll, 2),
        (true, &elsewhere, 0),
        (true, &VisibleCells::DrawAll, 2),
    ] {
        fixture.collector.judge(
            &registry,
            &[member(pawn, 1.0, frozen)],
            &mut fades,
            &GhostJudgeFrame {
                anim_time: 0.0,
                tables: &tables,
                socket_poses: &socket_poses,
                force_resample_model: &|_| false,
                limiter: None,
                transparency: Default::default(),
            },
        );
        fixture.view(visible);
        fades.end_collection();
        assert_eq!(fixture.collector.instances().len(), drawn);
        assert_eq!(fades.len(), 1, "the pose its fade reads");
        registry.despawn(pawn).ok();
    }
}

#[test]
fn fading_ghost_re_emits_its_cached_group_after_despawn_and_never_its_live_pose() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    fixture.collect(&registry, &[member(pawn, 1.0, false)]);
    let live: Vec<Mat4> = fixture
        .collector
        .instances()
        .iter()
        .map(|instance| instance.transform)
        .collect();

    // The entity walks out of the volume: a fading ghost holds its last
    // in-volume group even though the entity still exists elsewhere.
    registry
        .set_component(
            pawn,
            Transform {
                position: Vec3::new(50.0, 0.0, 0.0),
                ..Default::default()
            },
        )
        .unwrap();
    let mut fading = member(pawn, 0.6, true);
    fading.source.position = Vec3::new(50.0, 0.0, 0.0);
    fixture.collect(&registry, &[fading]);
    let held: Vec<Mat4> = fixture
        .collector
        .instances()
        .iter()
        .map(|instance| instance.transform)
        .collect();
    assert_eq!(held, live);

    // Then it despawns mid-fade: the cached group still draws, posed as
    // last sampled, at the fading opacity.
    registry.despawn(pawn).unwrap();
    fixture.collect(&registry, &[member(pawn, 0.3, true)]);
    let instances = fixture.collector.instances();
    assert_eq!(instances.len(), 2);
    assert_eq!(
        instances.iter().map(|i| i.transform).collect::<Vec<_>>(),
        live
    );
    assert!(instances.iter().all(|i| !i.resample));
    let (opacity, _) = fixture.presented();
    assert!((opacity - STYLE.opacity * 0.3).abs() < 1e-6);

    // Faded out: the ghost leaves the member set and its group is dropped, so a
    // stale frozen key could never draw it again.
    fixture.collect(&registry, &[]);
    assert!(fixture.collector.instances().is_empty());
    fixture.collect(&registry, &[member(pawn, 0.3, true)]);
    assert!(fixture.collector.instances().is_empty());
}

/// 0 ↔ 1 at `hz`, starting low.
fn square(hz: f32, t: f32) -> f32 {
    if (t * hz).fract() >= 0.5 { 1.0 } else { 0.0 }
}

/// Presented membership behind the ramp: linear at the limiter's rate cap.
fn ramp(presented: f32, target: f32, dt: f32) -> f32 {
    let step = INTENSITY_RATE_PER_SECOND * dt.min(HITCH_CEILING_SECONDS);
    presented + (target - presented).clamp(-step, step)
}

fn limiter(dt: f32, enabled: bool) -> LimiterFrameUniform {
    pack_limiter_frame(
        LimiterFrameInput {
            elapsed_seconds: dt,
        },
        enabled,
        false,
    )
}

/// Present a 10 Hz arm/disarm strobe of a style at opacity 1 for two seconds
/// at 60 Hz through the collector; return each frame's presented opacity and
/// the membership-times-opacity it was handed.
fn strobe(limiter_frame: Option<LimiterFrameUniform>) -> Vec<(f32, f32)> {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    let opaque = GhostLook {
        opacity: 1.0,
        ..STYLE
    };
    let dt = 1.0 / 60.0;
    let mut membership = 0.0;
    (0..120)
        .map(|n| {
            membership = ramp(membership, square(10.0, n as f32 * dt), dt);
            fixture.collect_with(
                &registry,
                &[member(pawn, membership, false)],
                &VisibleCells::DrawAll,
                |_| opaque,
                limiter_frame,
            );
            (fixture.presented().0, membership)
        })
        .collect()
}

/// Counted transitions in the worst one-second window, WCAG-style from the
/// last extremum: the judge `render-cpu`'s clamp tests use, restated for a
/// series that reaches the screen through the ghost collector.
fn worst_transitions(series: &[f32], dt: f32) -> usize {
    let mut times = Vec::new();
    let (mut ext, mut peak, mut dir, mut counted) = (series[0], series[0], 0.0f32, false);
    for (n, &v) in series.iter().enumerate().skip(1) {
        let beyond = (v - peak) * dir;
        if dir == 0.0 {
            if v != peak {
                dir = (v - peak).signum();
                peak = v;
            }
        } else if beyond > 0.0 {
            peak = v;
        } else if -beyond >= 0.1 {
            ext = peak;
            peak = v;
            dir = -dir;
            counted = false;
        }
        if !counted && (v - ext).abs() >= 0.1 && v.min(ext) < 0.8 {
            counted = true;
            times.push(n as f32 * dt);
        }
    }
    (0..times.len())
        .map(|i| {
            times[i..]
                .iter()
                .take_while(|&&t| t < times[i] + 1.0)
                .count()
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn ghost_pack_routes_presented_opacity_through_the_keyed_clamp() {
    let dt = 1.0 / 60.0;
    // Limiter on: a 10 Hz arm/disarm strobe presents at most 3 flashes (6
    // transitions) in any second, and the clamp actually held some frames.
    let limited = strobe(Some(limiter(dt, true)));
    let presented: Vec<f32> = limited.iter().map(|&(presented, _)| presented).collect();
    assert!(worst_transitions(&presented, dt) <= 6, "{presented:?}");
    assert!(
        limited
            .iter()
            .any(|&(presented, handed)| presented < handed - 0.05)
    );

    // Limiter off by the player, and capture (no limiter): unclamped, the
    // membership ramp still applies, and the strobe exceeds the budget.
    for unlimited in [strobe(Some(limiter(dt, false))), strobe(None)] {
        for &(presented, handed) in &unlimited {
            assert_eq!(presented, handed);
        }
        let presented: Vec<f32> = unlimited.iter().map(|&(presented, _)| presented).collect();
        assert!(worst_transitions(&presented, dt) > 6);
    }
}

/// The link volume over the real copy, which [`mapping`] carries into the other.
const LINK_VOLUME: (Vec3, Vec3) = (Vec3::new(10.0, -5.0, -5.0), Vec3::new(20.0, 5.0, 5.0));
/// A swing the judge counts as a transition.
const FLASH_SWING: f32 = 0.1;
/// A presented opacity at or under this has not left its rest.
const AT_REST: f32 = 0.02;

/// A windowless App with one link over [`LINK_VOLUME`], armed on spawn,
/// showing `members` under a style at opacity 1, with `wraith` opted in.
fn opaque_link_app(members: GhostMembers) -> LinkedApp {
    let mut world = two_copy_world();
    world.ghost_links.links = vec![box_link(
        4,
        LINK_VOLUME,
        (Vec3::new(10.0, 0.0, 0.0), 0.0),
        (Vec3::new(-20.0, 0.0, 0.0), std::f32::consts::FRAC_PI_2),
        true,
        members,
        "opaque",
    )];
    let styles = GhostStyleRegistry::from_declarations(
        "test",
        [Ok::<_, DescriptorError>(GhostStyleDescriptor {
            name: "opaque".to_string(),
            style: GhostStyle {
                opacity: 1.0,
                ..GhostStyle::FLOOR
            },
        })],
    );
    LinkedApp::new(&world, styles, &["wraith"])
}

/// Present 3 s of a 10 Hz strobe at 60 Hz through the App's membership update
/// and the collector, the limiter `enabled` or not. Before each frame's tick,
/// `drive` sets the strobe's side for that frame (`true` the shown side). A
/// wraith starts inside the volume. Returns each frame's presented opacity and
/// the link opacity times membership the ghost was handed (0 with no ghost).
fn membership_strobe(
    members: GhostMembers,
    enabled: bool,
    mut drive: impl FnMut(&LinkedApp, EntityId, bool),
) -> Vec<(f32, f32)> {
    let mut linked = opaque_link_app(members);
    let wraith = linked.entity("wraith", SOURCE);
    let mut fixture = Fixture::new();
    let dt = FRAME_SECONDS as f32;
    (0..180)
        .map(|n| {
            drive(&linked, wraith, square(10.0, n as f32 * dt) > 0.5);
            linked.tick_and_frame();
            let members = linked.members().to_vec();
            let handed = members
                .iter()
                .find(|member| member.entity == wraith)
                .map_or(0.0, |member| member.look.opacity * member.membership);
            let registry = linked.ctx.registry.borrow();
            fixture.collect_with(
                &registry,
                &members,
                &VisibleCells::DrawAll,
                |member| member.look,
                Some(limiter(
                    linked.app.presentation.ghost_links.presented_elapsed(),
                    enabled,
                )),
            );
            (fixture.presented().0, handed)
        })
        .collect()
}

/// A strobe the membership code produced: with the limiter off it presents as
/// handed and exceeds the budget; with it on it presents at most 3 flashes (6
/// transitions) in any second, judged as the arm/disarm strobe is, and over
/// budget most frames handed a flash's worth present nothing, its pre-flash
/// level.
fn assert_limited_membership_strobe(what: &str, run: impl Fn(bool) -> Vec<(f32, f32)>) {
    let dt = FRAME_SECONDS as f32;
    let unlimited = run(false);
    for &(presented, handed) in &unlimited {
        assert_eq!(presented, handed, "{what}: the limiter off passes it");
    }
    let handed: Vec<f32> = unlimited.iter().map(|&(_, handed)| handed).collect();
    assert!(
        worst_transitions(&handed, dt) > 6,
        "{what}: membership strobes: {handed:?}"
    );

    let limited = run(true);
    let presented: Vec<f32> = limited.iter().map(|&(presented, _)| presented).collect();
    assert!(
        worst_transitions(&presented, dt) <= 6,
        "{what}: {presented:?}"
    );
    let onsets = limited
        .iter()
        .filter(|&&(_, handed)| handed >= FLASH_SWING)
        .count();
    let held = limited
        .iter()
        .filter(|&&(presented, handed)| handed >= FLASH_SWING && presented <= AT_REST)
        .count();
    assert!(
        held * 2 > onsets,
        "{what}: {held} of {onsets} onset frames rest at the pre-flash level"
    );
}

// A script toggling a category with `setMembers` at 10 Hz, through the real
// steps, link history and membership ramp, presents at most 3 flashes a second
// and rests at its pre-flash level over budget.
#[test]
fn a_10hz_set_members_toggle_presents_at_most_three_flashes_and_rests_at_its_pre_flash_level() {
    let hidden = GhostMembers::PLAYERS | GhostMembers::PROJECTILES | GhostMembers::MOVERS;
    assert_limited_membership_strobe("setMembers", |enabled| {
        let mut shown = false;
        membership_strobe(hidden, enabled, |linked, _, on| {
            if on != shown {
                linked.step(
                    linked.link(0),
                    SET_GHOST_LINK_MEMBERS,
                    json!({ "entities": on }),
                );
                shown = on;
            }
        })
    });
}

// A member oscillating across the volume boundary at 10 Hz, through the real
// membership point query and ramp, presents at most 3 flashes a second and
// rests at its pre-flash level over budget.
#[test]
fn a_member_crossing_the_volume_boundary_at_10hz_presents_at_most_three_flashes_and_rests() {
    let just_inside = Vec3::new(LINK_VOLUME.0.x + 0.05, 0.0, 2.0);
    let just_outside = Vec3::new(LINK_VOLUME.0.x - 0.05, 0.0, 2.0);
    assert_limited_membership_strobe("boundary", |enabled| {
        membership_strobe(GhostMembers::all(), enabled, |linked, wraith, on| {
            linked.place(wraith, if on { just_inside } else { just_outside });
        })
    });
}

#[test]
fn red_tint_strobe_desaturates_the_drawn_tint_over_budget_only_with_the_limiter() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let dt = 1.0 / 60.0;
    let red_or_white = |n: usize| -> GhostLook {
        GhostLook {
            tint: if square(10.0, n as f32 * dt) > 0.5 {
                [1.0, 0.0, 0.0]
            } else {
                [1.0, 1.0, 1.0]
            },
            opacity: 1.0,
            saturation: 1.0,
        }
    };
    for enabled in [true, false] {
        let mut fixture = Fixture::new();
        let mut last_red_tint = None;
        for n in 0..120 {
            fixture.collect_with(
                &registry,
                &[member(pawn, 1.0, false)],
                &VisibleCells::DrawAll,
                |_| red_or_white(n),
                Some(limiter(dt, enabled)),
            );
            if red_or_white(n).tint == [1.0, 0.0, 0.0] {
                last_red_tint = Some(fixture.presented().1);
            }
        }
        let tint = last_red_tint.expect("the strobe presents red frames");
        if enabled {
            let share = tint[0] / (tint[0] + tint[1] + tint[2]);
            assert!(
                share < 0.8,
                "over budget the red tint desaturates: {tint:?}"
            );
        } else {
            assert_eq!(tint, [1.0, 0.0, 0.0], "limiter off: the tint passes");
        }
    }
}

#[test]
fn ghost_limiter_frame_reads_the_fail_safe_flag_and_the_ramp_frame_time() {
    let mut slots = SlotTable::new();
    let on = ghost_limiter_frame(&slots, 0.02);
    assert!(on.enabled, "the default leaves the limiter on");
    slots
        .get_mut(FLASH_LIMITER_SLOT)
        .expect("the engine declares the limiter slot")
        .write_value(None);
    assert!(
        ghost_limiter_frame(&slots, 0.02).enabled,
        "an absent value leaves the limiter on"
    );
    assert_eq!(on.dt_window, 0.02);
    assert!(!on.init, "the keyed clamp starts fresh on its own");

    slots
        .get_mut(FLASH_LIMITER_SLOT)
        .unwrap()
        .write_value(Some(SlotValue::Boolean(false)));
    let off = ghost_limiter_frame(&slots, 0.5);
    assert!(!off.enabled, "only an explicit false turns it off");
    assert_eq!(off.dt_window, 0.5);
    assert_eq!(
        off.dt_rate, HITCH_CEILING_SECONDS,
        "a hitch clamps the rate step"
    );
}

#[test]
fn zero_opacity_ghost_draws_nothing_and_meshless_members_are_skipped() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let meshless = registry.spawn(Transform::default());
    let mut fixture = Fixture::new();

    fixture.collect(
        &registry,
        &[member(pawn, 0.0, false), member(meshless, 1.0, false)],
    );

    assert!(fixture.collector.instances().is_empty());
}

// A model-bodied projectile ghosts through this collector like any meshed
// member: its mesh at the mapped transform, presented as a ghost. Its rotation
// already faces its model front, so the ghost draws it unturned; only a
// player body takes the body seam's turn. A sprite body ghosts through the
// billboard ghost collector instead.
#[test]
fn a_model_bodied_projectile_ghosts_through_the_skinned_ghost_path() {
    let mut registry = EntityRegistry::new();
    let shot = registry.spawn(Transform {
        position: SOURCE,
        ..Default::default()
    });
    registry
        .set_component(shot, MeshComponent::stateless("models/rocket.glb".into()))
        .unwrap();
    let mut fixture = Fixture::new();
    let ghost = GhostMember {
        category: GhostCategory::Projectiles,
        ..member(shot, 1.0, false)
    };
    fixture.collect(&registry, &[ghost]);
    let instances = fixture.collector.instances();
    assert_eq!(instances.len(), 1);
    assert!(matches!(
        instances[0].presentation,
        MeshPresentation::Ghost(_)
    ));
    assert!(instances[0].transform.abs_diff_eq(
        mapping().matrix() * real_holder_transform(BodyFrame::Model),
        1e-4
    ));
}

// Wiring: a ghost's tint strobing white and black at 10 Hz at steady
// opacity is limited on its tint luminance and over budget rests at a held
// state; with the limiter off it passes through.
#[test]
fn a_white_black_tint_strobe_is_limited_on_its_tint_luminance() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_pawn(&mut registry, SOURCE);
    let dt = 1.0 / 60.0;
    let tint_at = |n: usize| -> [f32; 3] { [square(10.0, n as f32 * dt); 3] };
    for enabled in [true, false] {
        let mut fixture = Fixture::new();
        let mut luminance = Vec::new();
        for n in 0..180 {
            fixture.collect_with(
                &registry,
                &[member(pawn, 1.0, false)],
                &VisibleCells::DrawAll,
                |_| GhostLook {
                    tint: tint_at(n),
                    opacity: 1.0,
                    saturation: 1.0,
                },
                Some(limiter(dt, enabled)),
            );
            let (opacity, tint) = fixture.presented();
            assert_eq!(opacity, 1.0, "opacity steady");
            luminance.push(tint[0] * 0.2126 + tint[1] * 0.7152 + tint[2] * 0.0722);
        }
        if enabled {
            assert!(worst_transitions(&luminance, dt) <= 6, "{luminance:?}");
            // Held for at least 0.3 s, three periods of the strobe.
            let mut held = (1, 1);
            for pair in luminance.windows(2) {
                held.0 = if pair[0] == pair[1] { held.0 + 1 } else { 1 };
                held.1 = held.1.max(held.0);
            }
            assert!(held.1 >= 18, "rests at a held state: {luminance:?}");
        } else {
            assert!(worst_transitions(&luminance, dt) > 6);
        }
    }
}

// AC 16 (coop--remote-presentation-timeline): a member whose entity turns
// undrawn drops out of membership on that frame, with no fade at its cached
// pose, and the ghost collector draws nothing for it on any hidden frame;
// shown again it ghosts anew.
#[test]
fn ghost_membership_drops_undrawn_member_without_fade_and_draws_nothing() {
    let mut linked = opaque_link_app(GhostMembers::all());
    let wraith = linked.entity("wraith", SOURCE);
    let ghosted = |linked: &LinkedApp| linked.members().iter().any(|m| m.entity == wraith);
    for _ in 0..30 {
        linked.tick_and_frame();
    }
    assert!(ghosted(&linked), "a drawn member inside the volume ghosts");

    linked
        .ctx
        .registry
        .borrow_mut()
        .set_drawn(wraith, false)
        .unwrap();
    let mut fixture = Fixture::new();
    for _ in 0..10 {
        linked.tick_and_frame();
        assert!(
            !ghosted(&linked),
            "an undrawn member never ghosts, not even fading"
        );
        let members = linked.members().to_vec();
        let registry = linked.ctx.registry.borrow();
        fixture.collect(&registry, &members);
        assert!(fixture.collector.instances().is_empty());
    }

    linked
        .ctx
        .registry
        .borrow_mut()
        .set_drawn(wraith, true)
        .unwrap();
    linked.tick_and_frame();
    assert!(ghosted(&linked), "shown again, it ghosts");
}

#[path = "ghost_judging_tests.rs"]
mod judging;
