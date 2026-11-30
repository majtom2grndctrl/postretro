// The direct half's production bake: q against the joint sample set,
// the enclosing-terminus rule, suns and spinners, bake-only lights in
// namespace 2, the own-tile flag against ids 41 and 45 as emitted, term
// records (one tile per cell and light, masked to the probes movers change),
// the per-light memo and worker-count determinism.

use std::collections::HashSet;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DEFAULT_DELTA_PROBE_F16_STRIDE;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::mover_probe_channel::{
    DirectRecordView, MoverLightNamespace, MoverProbeChannelSection,
};
use postretro_level_format::texture_names::TextureNamesSection;

use super::blocks::BounceBlocks;
use super::cost::direct_entry_bound;
use super::direct::{
    ChannelLight, DirectEntry, DirectScene, LightEntries, LightMover, MoverDirectBake, ProbeCells,
    bake_direct, light_movers, memo_key,
};
use super::direct_memo::{CellFrame, decode, encode};
use super::lights::{ChannelLightSources, channel_lights};
use super::posed_solid::PosedMovers;
use super::section::{EmittedDirectEntries, MoverRecords, channel_section};
use super::visibility::{PosedOccluder, joint_soft_visibility};
use crate::affinity_grid::{AffinityReachInputs, AffinityReachPolicy};
use crate::bake_control::BakeControl;
use crate::bake_counters::counted;
use crate::bvh_build::{BvhPrimitive, build_bvh};
use crate::cache::StageCache;
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::light_seed_axis::light_seed_axis;
use crate::lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT;
use crate::map_data::{
    BrushVolume, FalloffModel, KinematicMoveMode, LightType, MapKinematicMover,
    MapKinematicWaypoint, MapLight, ShadowType,
};
use crate::mover_light_gate::{MoverPoses, Terminus};
use crate::partition::{Aabb, BspLeaf, BspTree};
use crate::sh_bake::{
    ProbeGridLayout, ProbeLattice, ProbeLatticeCoord, RaytracingCtx, ShBakeCtx, ShConfig,
    bake_probe_direct_rgb_posed, incident_radiance_at_point, probe_grid_layout, segment_clear,
    soft_visibility_seed, vec3_from,
};
use crate::texel_footprint::ProbeEarlyOut;

/// Where the world lattice puts 1 m probe coordinate 0. Every fixture point
/// here is written as if probes stood on whole meters and is shifted by
/// this, so each probe keeps its place against the brushes, lights and
/// geometry whatever the lattice's phase.
fn phase() -> DVec3 {
    ProbeLattice::span([0; 3], [1; 3], 1.0).position_of(ProbeLatticeCoord([0; 3]))
}

/// An axis-aligned box brush over `[min, max]`, shifted by [`phase`].
fn box_brush(min: DVec3, max: DVec3) -> BrushVolume {
    super::posed_solid::box_brush(min + phase(), max + phase())
}

/// Mover `id`, holding `brushes` at its first waypoint, the origin; its path
/// is [`waypoints`]'.
fn mover(id: u32, brushes: Vec<BrushVolume>, spin: bool) -> MapKinematicMover {
    MapKinematicMover {
        mover_id: id,
        name: format!("mover{id}"),
        tags: Vec::new(),
        origin: phase(),
        authored_origin: None,
        path: format!("first{id}"),
        speed: 1.0,
        wait_ms: 0.0,
        spin_axis: if spin { [0.0, 1.0, 0.0] } else { [0.0; 3] },
        spin_speed_deg_s: 0.0,
        spin_accel_deg_s2: 0.0,
        carry_yaw: false,
        block_policy: "displace".to_string(),
        crush_damage: 0.0,
        crush_interval_ms: 0.0,
        auto_close_ms: None,
        open_event: None,
        close_event: None,
        blocked_event: None,
        crush_event: None,
        open_sound: None,
        close_sound: None,
        blocked_sound: None,
        crush_sound: None,
        move_mode: KinematicMoveMode::Once,
        start_on_spawn: false,
        brush_volumes: brushes,
        crush_damage_type: None,
        light_ramp_start: 0.25,
        light_ramp_end: 0.75,
        light_bounces: None,
        light_poses: None,
    }
}

fn waypoints(id: u32, last: DVec3) -> [MapKinematicWaypoint; 2] {
    [
        MapKinematicWaypoint {
            name: format!("first{id}"),
            next: format!("last{id}"),
            origin: phase(),
        },
        MapKinematicWaypoint {
            name: format!("last{id}"),
            next: String::new(),
            origin: last + phase(),
        },
    ]
}

fn point_light(origin: DVec3, range: f32, size: f32) -> MapLight {
    MapLight {
        origin: origin + phase(),
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 1.0,
        color: [1.0, 0.5, 0.25],
        falloff_model: FalloffModel::Linear,
        falloff_range: range,
        light_size: size,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: vec![],
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

fn sun() -> MapLight {
    MapLight {
        light_type: LightType::Directional,
        cone_direction: Some([0.0, -1.0, 0.0]),
        angular_diameter: 0.5,
        ..point_light(DVec3::ZERO, 0.0, 0.0)
    }
}

/// An 8 m box of probes, 1 m apart, around one static triangle at y 2 that
/// hides the −x side of the world from above. Every probe is valid.
fn geometry() -> GeometryResult {
    let vertex = |position| {
        Vertex::new(
            position,
            [0.0; 2],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            true,
            [0.0; 2],
            0,
        )
    };
    let mut positions: Vec<[f32; 3]> =
        vec![[-0.1, 2.0, -50.0], [-0.1, 2.0, 50.0], [-50.0, 2.0, 0.0]];
    // Corners that span the grid but join no triangle.
    for corner in 0..8 {
        positions.push([
            if corner & 1 == 0 { -4.0 } else { 4.0 },
            if corner & 2 == 0 { -4.0 } else { 4.0 },
            if corner & 4 == 0 { -4.0 } else { 4.0 },
        ]);
    }
    let shift = phase().as_vec3().to_array();
    GeometryResult {
        geometry: GeometrySection {
            vertices: positions
                .into_iter()
                .map(|p| vertex(std::array::from_fn(|a| p[a] + shift[a])))
                .collect(),
            indices: vec![0, 1, 2],
            faces: vec![FaceMeta {
                leaf_index: 0,
                texture_index: 0,
            }],
        },
        texture_names: TextureNamesSection {
            names: vec!["base".into()],
        },
        face_index_ranges: vec![FaceIndexRange {
            index_offset: 0,
            index_count: 3,
        }],
        face_ids: Vec::new(),
    }
}

fn open_tree() -> BspTree {
    BspTree {
        nodes: Vec::new(),
        leaves: vec![BspLeaf {
            face_indices: Vec::new(),
            bounds: Aabb {
                min: DVec3::splat(-100.0),
                max: DVec3::splat(100.0),
            },
            is_solid: false,
            defining_planes: Vec::new(),
        }],
    }
}

/// The slab under the light at y 1.5–1.6, covering z ≥ 0.05, plus a block
/// around the probe at (2, 0, 2); the last waypoint parks both 100 m up.
fn slab_mover() -> MapKinematicMover {
    mover(
        0,
        vec![
            box_brush(DVec3::new(-5.0, 1.5, 0.05), DVec3::new(5.0, 1.6, 5.0)),
            box_brush(DVec3::new(1.5, -0.5, 1.5), DVec3::new(2.5, 0.5, 2.5)),
        ],
        false,
    )
}

const LAST: DVec3 = DVec3::new(0.0, 100.0, 0.0);

struct World {
    geometry: GeometryResult,
    bvh: bvh::bvh::Bvh<f32, 3>,
    primitives: Vec<BvhPrimitive>,
    tree: BspTree,
    exterior: HashSet<usize>,
    layout: ProbeGridLayout,
    cells: ProbeCells,
}

fn world() -> World {
    world_of(geometry())
}

fn world_of(geometry: GeometryResult) -> World {
    let (bvh, primitives, _) = build_bvh(&geometry).expect("bvh");
    let tree = open_tree();
    let exterior = HashSet::new();
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&[]);
    let animated_lights = crate::light_namespaces::AnimatedBakedLights::from_lights(&[]);
    let layout = probe_grid_layout(
        &ShBakeCtx {
            bounce_materials: None,
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geometry,
            tree: &tree,
            exterior_leaves: &exterior,
            static_lights: &static_lights,
            animated_lights: &animated_lights,
            total_light_count: 0,
        },
        &ShConfig { probe_spacing: 1.0 },
    );
    let cells = ProbeCells::of_layout(&layout);
    World {
        geometry,
        bvh,
        primitives,
        tree,
        exterior,
        layout,
        cells,
    }
}

impl World {
    fn ctx(&self) -> RaytracingCtx<'_> {
        RaytracingCtx {
            bounce_materials: None,
            bvh: &self.bvh,
            primitives: &self.primitives,
            geometry: &self.geometry,
        }
    }

    fn scene<'a>(&'a self, vertices: &'a [[f32; 3]]) -> DirectScene<'a> {
        DirectScene {
            ctx: self.ctx(),
            layout: &self.layout,
            cells: &self.cells,
            reach: AffinityReachInputs {
                geometry_vertices: vertices,
                tree: &self.tree,
                exterior_leaves: &self.exterior,
                portals: &[],
                probe_spacing: 1.0,
            },
        }
    }

    fn vertices(&self) -> Vec<[f32; 3]> {
        self.geometry
            .geometry
            .vertices
            .iter()
            .map(|vertex| vertex.position)
            .collect()
    }

    fn probe_at(&self, point: [f64; 3]) -> usize {
        self.layout
            .probe_positions
            .iter()
            .position(|position| position.distance(DVec3::from(point) + phase()) < 1.0e-6)
            .expect("a probe at that point")
    }

    fn bake(&self, poses: &PosedMovers, lights: &[ChannelLight<'_>]) -> MoverDirectBake {
        let vertices = self.vertices();
        bake_direct(
            poses,
            lights,
            &self.scene(&vertices),
            None,
            &BakeControl::unrestricted(),
        )
        .expect("direct bake")
    }
}

fn static_light(light: &MapLight, index: u32) -> ChannelLight<'_> {
    ChannelLight {
        namespace: MoverLightNamespace::StaticLight,
        light_index: index,
        baked: light.clone(),
        authored: light,
        source_index: index as usize,
        seed_axis: u64::from(index) + 3,
        early_out: ProbeEarlyOut::Agreed,
        policy: AffinityReachPolicy::DIRECT,
    }
}

fn poses_of(movers: &[MapKinematicMover]) -> PosedMovers {
    let waypoints: Vec<MapKinematicWaypoint> = movers
        .iter()
        .flat_map(|mover| {
            waypoints(
                mover.mover_id,
                if mover.mover_id == 0 {
                    LAST
                } else {
                    DVec3::X * 40.0
                },
            )
        })
        .collect();
    posed(movers, &waypoints)
}

/// `movers` posed along `waypoints` as solids.
fn posed(movers: &[MapKinematicMover], waypoints: &[MapKinematicWaypoint]) -> PosedMovers {
    let poses = MoverPoses::resolve(movers, waypoints);
    PosedMovers::resolve(&poses, movers, &TextureNamesSection { names: Vec::new() })
        .expect("every analysed mover is a map mover")
}

/// The probe's entry payload for `mover`: `(q₀, q₁)` and the probe's own tile.
fn probe_payload<'e>(
    world: &World,
    light: &'e LightEntries,
    mover_id: u32,
    probe: usize,
) -> Option<([u8; 2], &'e [u16])> {
    light.entries.iter().find_map(|entry| {
        if entry.mover_id != mover_id {
            return None;
        }
        let slot = world
            .cells
            .valid_probes(entry.cell as usize)
            .iter()
            .position(|&candidate| candidate == probe)?;
        Some((
            [entry.visibility[2 * slot], entry.visibility[2 * slot + 1]],
            &entry.tiles[slot * DEFAULT_DELTA_PROBE_F16_STRIDE
                ..(slot + 1) * DEFAULT_DELTA_PROBE_F16_STRIDE],
        ))
    })
}

/// The slot dense `probe` takes in `view`'s payload, if the record masks it.
fn masked_slot(world: &World, view: &DirectRecordView<'_>, probe: usize) -> Option<usize> {
    let valid_slot = world
        .cells
        .valid_probes(view.cell as usize)
        .iter()
        .position(|&candidate| candidate == probe)?;
    let mut bits = view.valid_probe_mask;
    for _ in 0..valid_slot {
        bits &= bits - 1;
    }
    let local = bits.trailing_zeros();
    let mask = view.record.probe_mask;
    (mask & (1 << local) != 0).then(|| (mask & ((1u64 << local) - 1)).count_ones() as usize)
}

fn entry(cell: u32, mover_id: u32) -> DirectEntry {
    DirectEntry {
        cell,
        mover_id,
        pose_count: 2,
        visibility: vec![7; 2],
        tiles: vec![cell as u16 + 1; DEFAULT_DELTA_PROBE_F16_STRIDE],
    }
}

/// A two-cell grid whose cells hold one valid probe each.
fn two_cells() -> ProbeCells {
    ProbeCells {
        dims: [8, 4, 4],
        affinity_dims: [2, 1, 1],
        valid_masks: vec![1, 1],
    }
}

mod light_scope_tests;
mod memo_tests;
mod mid_pose_tests;
mod q_tests;
mod record_tests;
