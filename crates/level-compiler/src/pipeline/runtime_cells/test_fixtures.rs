// Harness for the runtime-cell rows: fixture maps authored as `.map` text in
// Quake units, their runtime cells built in process by the production
// functions, the pre-change build beside them, and full compiles loaded
// through the runtime loader.
// See: context/plans/done/occluder-first-partition/index.md §Acceptance

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, Mat4, Vec3};
use postretro_level_format::cell_locator::CellLocatorSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_level_loader::LevelWorld;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::{OccluderPartition, RuntimeCells, ShippedCells};
use crate::map_data::MapData;
use crate::map_format::MapFormat;
use crate::partition::{self, Aabb, BspTree, OccluderTier, find_leaf_for_point};
use crate::portals::{self, Portal};
use crate::{pack, visibility};

/// Texture on every fixture brush; any name compiles, a missing file bakes
/// a placeholder.
const TEXTURE: &str = "debug_wall_grey";

/// Slab thickness of a fixture hall, Quake units.
const HALL_SLAB_Q: f64 = 16.0;

/// Engine-space metres of a Quake-unit point.
pub(super) fn engine(q: [f64; 3]) -> DVec3 {
    crate::parse::quake_to_engine(DVec3::from_array(q)) * MapFormat::IdTech2.units_to_meters()
}

/// A fixture map: worldspawn brushes, then entities, in Quake units.
#[derive(Clone, Default)]
pub(crate) struct MapText {
    world_keys: Vec<(String, String)>,
    world_brushes: Vec<String>,
    entities: Vec<String>,
}

impl MapText {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A worldspawn key.
    pub(super) fn world_key(&mut self, key: &str, value: &str) -> &mut Self {
        self.world_keys.push((key.to_owned(), value.to_owned()));
        self
    }

    /// A worldspawn axis-aligned box brush.
    pub(crate) fn solid(&mut self, min: [f64; 3], max: [f64; 3]) -> &mut Self {
        self.world_brushes.push(box_brush(min, max));
        self
    }

    /// A sealed hall of 16-unit slabs overlapping at the corners, interior
    /// `[0, size]`.
    pub(crate) fn hall(&mut self, size: [f64; 3]) -> &mut Self {
        let t = HALL_SLAB_Q;
        let [x, y, z] = size;
        self.solid([-t, -t, -t], [x + t, y + t, 0.0])
            .solid([-t, -t, z], [x + t, y + t, z + t])
            .solid([-t, -t, 0.0], [0.0, y + t, z])
            .solid([x, -t, 0.0], [x + t, y + t, z])
            .solid([0.0, -t, 0.0], [x, 0.0, z])
            .solid([0.0, y, 0.0], [x, y + t, z])
    }

    /// A static point light.
    pub(crate) fn light(&mut self, origin: [f64; 3], range: f64) -> &mut Self {
        self.point_entity(
            "light",
            &[
                ("origin", &quake_triple(origin)),
                ("light", "300"),
                ("_falloff_range", &format!("{range}")),
            ],
        )
    }

    pub(crate) fn point_entity(&mut self, classname: &str, keys: &[(&str, &str)]) -> &mut Self {
        self.entities.push(entity(classname, keys, &[]));
        self
    }

    pub(crate) fn brush_entity(
        &mut self,
        classname: &str,
        keys: &[(&str, &str)],
        boxes: &[([f64; 3], [f64; 3])],
    ) -> &mut Self {
        let brushes: Vec<String> = boxes.iter().map(|&(a, b)| box_brush(a, b)).collect();
        self.entities.push(entity(classname, keys, &brushes));
        self
    }

    /// A `kinematic_mover` of axis-aligned boxes, authored closed where it
    /// stands, with a second waypoint `rise` units above to slide open to.
    pub(crate) fn mover(
        &mut self,
        name: &str,
        boxes: &[([f64; 3], [f64; 3])],
        rise: f64,
    ) -> &mut Self {
        let (mut min, mut max) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        for &(a, b) in boxes {
            min = min.min(DVec3::from_array(a));
            max = max.max(DVec3::from_array(b));
        }
        let closed = (min + max) * 0.5;
        let brushes: Vec<String> = boxes.iter().map(|&(a, b)| box_brush(a, b)).collect();
        self.mover_brushes(name, &brushes, [closed, closed + DVec3::Z * rise])
    }

    /// A `kinematic_mover` of the brush texts `brushes`, standing at its
    /// first waypoint, `path[0]`, with its second at `path[1]`.
    pub(crate) fn mover_brushes(
        &mut self,
        name: &str,
        brushes: &[String],
        path: [DVec3; 2],
    ) -> &mut Self {
        let (closed_name, open_name) = (format!("{name}_closed"), format!("{name}_open"));
        self.entities.push(entity(
            "kinematic_mover",
            &[
                ("name", name),
                ("path", &closed_name),
                ("speed", "4"),
                ("move_mode", "once"),
                ("start_on_spawn", "0"),
            ],
            brushes,
        ));
        self.point_entity(
            "kinematic_waypoint",
            &[
                ("name", &closed_name),
                ("next", &open_name),
                ("origin", &quake_triple(path[0].to_array())),
            ],
        )
        .point_entity(
            "kinematic_waypoint",
            &[
                ("name", &open_name),
                ("origin", &quake_triple(path[1].to_array())),
            ],
        )
    }

    /// Worldspawn brushes given as brush texts.
    pub(crate) fn solid_brushes(&mut self, brushes: Vec<String>) -> &mut Self {
        self.world_brushes.extend(brushes);
        self
    }

    pub(super) fn text(&self) -> String {
        let world_keys: Vec<(&str, &str)> = self
            .world_keys
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let mut entities = vec![entity("worldspawn", &world_keys, &self.world_brushes)];
        entities.extend(self.entities.iter().cloned());
        entities.join("\n") + "\n"
    }

    /// Parse the map as `prl-build` does, through unit scale.
    pub(crate) fn parse(&self) -> MapData {
        let dir = tempfile::tempdir().expect("temporary map directory");
        let path = write_map(dir.path(), self);
        crate::parse::parse_map_file(&path, MapFormat::IdTech2).expect("fixture map parses")
    }
}

/// `"x y z"`, as map keys spell a point.
pub(super) fn quake_triple([x, y, z]: [f64; 3]) -> String {
    format!("{x} {y} {z}")
}

fn entity(classname: &str, keys: &[(&str, &str)], brushes: &[String]) -> String {
    let mut text = format!("{{\n\"classname\" \"{classname}\"\n");
    for (key, value) in keys {
        text.push_str(&format!("\"{key}\" \"{value}\"\n"));
    }
    for brush in brushes {
        text.push_str(brush);
        text.push('\n');
    }
    text.push('}');
    text
}

fn box_brush(min: [f64; 3], max: [f64; 3]) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    format!(
        "{{\n\
         ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {TEXTURE} 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {TEXTURE} 0 0 0 1 1\n\
         }}"
    )
}

/// The brush text of an upright prism over the counter-clockwise convex
/// `plan`, from `z0` to `z1`, its corners placed by `place`, a turn about the
/// vertical. Each side's three points are its bottom edge and a corner lifted
/// by one unit, so its normal is exactly horizontal.
pub(crate) fn prism_brush(
    plan: &[[f64; 2]],
    [z0, z1]: [f64; 2],
    place: impl Fn([f64; 2]) -> [f64; 2],
) -> String {
    let mut faces: Vec<String> = (0..plan.len())
        .map(|i| {
            let [ax, ay] = place(plan[i]);
            let [bx, by] = place(plan[(i + 1) % plan.len()]);
            format!("( {ax} {ay} 0 ) ( {ax} {ay} 1 ) ( {bx} {by} 0 ) {TEXTURE} 0 0 0 1 1")
        })
        .collect();
    faces.push(format!(
        "( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {TEXTURE} 0 0 0 1 1"
    ));
    faces.push(format!(
        "( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {TEXTURE} 0 0 0 1 1"
    ));
    format!("{{\n{}\n}}", faces.join("\n"))
}

/// `<dir>/maps/fixture.map`, so the content root resolves inside `dir`.
fn write_map(dir: &Path, map: &MapText) -> PathBuf {
    let maps = dir.join("maps");
    std::fs::create_dir_all(&maps).expect("create fixture maps directory");
    let path = maps.join("fixture.map");
    std::fs::write(&path, map.text()).expect("write fixture map");
    path
}

// ---- in process ----

/// A fixture's runtime cells, built in process by the production stages:
/// the occluder partition, the full tree's portals and exterior flood, and
/// the cell view with its portals.
pub(super) struct Cells {
    pub(super) map_data: MapData,
    /// The partition before the collapse.
    pub(super) partition: OccluderPartition,
    /// The collapsed tier the runtime cells group by.
    pub(super) tier: OccluderTier,
    pub(super) full_exterior: HashSet<usize>,
    pub(super) runtime: RuntimeCells,
}

impl Cells {
    pub(super) fn of(map: &MapText) -> Self {
        Self::of_map_data(map.parse())
    }

    /// The map's cells at the pitch its `cell_grid_pitch_m` resolves to, as
    /// the pipeline resolves it: the Quake pitch for a parsed `.map`.
    pub(super) fn of_map_data(map_data: MapData) -> Self {
        let pitch_m = crate::partition::resolve_cell_pitch(map_data.cell_grid_pitch_m)
            .expect("cell-grid pitch resolves");
        let ShippedCells {
            partition,
            tier,
            full_exterior,
            runtime,
        } = ShippedCells::of_map(&map_data, pitch_m).expect("occluder partition builds");
        Self {
            map_data,
            partition,
            tier,
            full_exterior,
            runtime,
        }
    }

    pub(super) fn full_tree(&self) -> &BspTree {
        &self.partition.result.tree
    }

    pub(super) fn cell_tree(&self) -> &BspTree {
        &self.runtime.cells.tree
    }

    /// Cell of a Quake-unit point.
    pub(super) fn cell_at(&self, q: [f64; 3]) -> usize {
        find_leaf_for_point(self.cell_tree(), engine(q))
    }

    /// Full-tree leaf of a Quake-unit point.
    pub(super) fn leaf_at(&self, q: [f64; 3]) -> usize {
        find_leaf_for_point(self.full_tree(), engine(q))
    }

    pub(super) fn is_interior_cell(&self, cell: usize) -> bool {
        !self.cell_tree().leaves[cell].is_solid
            && !self.runtime.cells.exterior_cells.contains(&cell)
    }

    /// The full-tree leaves grouped into `cell`, ascending.
    pub(super) fn members(&self, cell: usize) -> Vec<usize> {
        (0..self.runtime.cells.leaf_cell.len())
            .filter(|&leaf| self.runtime.cells.leaf_cell[leaf] == cell)
            .collect()
    }

    /// Per mover, the runtime portal ids its closed pose seals, as the
    /// KinematicGeometry encoder records them.
    pub(super) fn sealed_portals(&self) -> Vec<Vec<u32>> {
        let mut texture_names = TextureNamesSection { names: Vec::new() };
        crate::kinematic_geometry::encode_kinematic_geometry_section(
            &self.map_data.kinematic_movers,
            &Default::default(),
            &[],
            &self.runtime.portals,
            &mut texture_names,
        )
        .map(|section| {
            section
                .movers
                .into_iter()
                .map(|mover| mover.sealed_portal_ids)
                .collect()
        })
        .unwrap_or_default()
    }

    /// Cells, Portals and CellLocator as the pack stage encodes them.
    pub(super) fn sections(&self) -> (CellsSection, PortalsSection, CellLocatorSection) {
        encode_sections(
            self.cell_tree(),
            &self.runtime.portals,
            &self.runtime.cells.exterior_cells,
        )
    }

    /// The visibility world the runtime loader builds from these sections.
    pub(super) fn visibility_world(&self) -> LevelWorld {
        let (cells, portals, locator) = self.sections();
        LevelWorld::visibility_only_from_sections(&cells, &portals, &locator)
            .expect("loader accepts the runtime cells")
    }
}

// ---- reading cells ----

/// One Quake cell-grid pitch in Quake units: 1024.
pub(super) const P: f64 = 1024.0;

/// Interior cell bounds, engine space.
pub(super) fn interior_cell_bounds(cells: &Cells) -> Vec<Aabb> {
    (0..cells.cell_tree().leaves.len())
        .filter(|&cell| cells.is_interior_cell(cell))
        .map(|cell| cells.cell_tree().leaves[cell].bounds.clone())
        .collect()
}

/// Interior cells, runtime portals, and the first 16 hex digits of a blake3
/// digest over the encoded Cells, Portals and CellLocator sections: what a
/// row compares across builds of one map.
pub(super) fn key(cells: &Cells) -> (usize, usize, String) {
    let (cells_section, portals, locator) = cells.sections();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&cells_section.to_bytes());
    hasher.update(&portals.to_bytes());
    hasher.update(&locator.to_bytes());
    (
        cells.runtime.cells.interior_cell_count(),
        cells.runtime.portals.len(),
        hasher.finalize().to_hex()[..16].to_owned(),
    )
}

/// True when `value` lies on a whole multiple of `pitch`.
pub(super) fn on_grid(value: f64, pitch: f64) -> bool {
    let lines = value / pitch;
    (lines - lines.round()).abs() < 1e-9
}

/// True when the plane is a vertical world-grid plane on a whole multiple of
/// `pitch`. The axis test allows rounding in a normalised normal rather
/// than demanding an exact unit component.
pub(super) fn on_a_grid_line(normal: DVec3, distance: f64, pitch: f64) -> bool {
    const AXIS_TOLERANCE: f64 = 1e-9;
    let unit = |component: f64| (component.abs() - 1.0).abs() < AXIS_TOLERANCE;
    let axis_aligned = (unit(normal.x) || unit(normal.z)) && normal.y.abs() < AXIS_TOLERANCE;
    axis_aligned && on_grid(distance, pitch)
}

/// True when the plane is a world-grid line at `pitch` strictly inside the
/// Quake-unit box `min_q..max_q`, not on one of its faces. A hall's inner
/// faces sit on grid lines too, so a row proving grid first took a line
/// reads one inside the hall. Only the box's horizontal span is read.
pub(super) fn a_grid_line_inside(
    normal: DVec3,
    distance: f64,
    pitch: f64,
    min_q: [f64; 3],
    max_q: [f64; 3],
) -> bool {
    if !on_a_grid_line(normal, distance, pitch) {
        return false;
    }
    let axis = if normal.x.abs() > normal.z.abs() {
        0
    } else {
        2
    };
    let coordinate = distance / normal[axis];
    let (a, b) = (engine(min_q), engine(max_q));
    let (lo, hi) = (a.min(b)[axis], a.max(b)[axis]);
    coordinate > lo + 1e-6 && coordinate < hi - 1e-6
}

/// The pre-change build: today's one-tier tree, each leaf a cell, and its
/// full portal set. The untiered builder equals main's
/// (`unclassified_build_keeps_todays_tree`).
pub(super) struct Untiered {
    pub(super) tree: BspTree,
    pub(super) portals: Vec<Portal>,
    pub(super) exterior: HashSet<usize>,
}

impl Untiered {
    pub(super) fn of(map_data: &MapData) -> Self {
        let result = partition::partition(&map_data.brush_volumes).expect("untiered partition");
        let portals = portals::generate_portals(&result.tree);
        let exterior = visibility::find_exterior_leaves(&result.tree, &portals);
        Self {
            tree: result.tree,
            portals,
            exterior,
        }
    }

    pub(super) fn cell_at(&self, q: [f64; 3]) -> usize {
        find_leaf_for_point(&self.tree, engine(q))
    }

    pub(super) fn visibility_world(&self) -> LevelWorld {
        let (cells, portals, locator) = encode_sections(&self.tree, &self.portals, &self.exterior);
        LevelWorld::visibility_only_from_sections(&cells, &portals, &locator)
            .expect("loader accepts today's cells")
    }
}

fn encode_sections(
    tree: &BspTree,
    portals: &[Portal],
    exterior: &HashSet<usize>,
) -> (CellsSection, PortalsSection, CellLocatorSection) {
    let vis = visibility::encode_vis(tree, exterior);
    let portals = pack::encode_portals(portals).expect("portals encode");
    let cells = pack::encode_cells(&vis.leaves_section, &portals, exterior).expect("cells encode");
    let locator = pack::encode_cell_locator(tree).expect("locator encodes");
    (cells, portals, locator)
}

// ---- full compile ----

/// A fixture compiled by the production pipeline and loaded by the runtime
/// loader. The temporary directory holding the PRL lives as long as this.
pub(crate) struct Compiled {
    _dir: tempfile::TempDir,
    pub(super) prl: PathBuf,
    pub(super) world: LevelWorld,
}

/// Compile `map` with `prl-build`'s pipeline (`--no-cache`, 4 m probes, plus
/// `extra_args`) and load it. Every loaded portal must carry orientation
/// evidence (guard C2).
pub(crate) fn compile(map: &MapText, extra_args: &[&str]) -> Compiled {
    let dir = tempfile::tempdir().expect("temporary build directory");
    let input = write_map(dir.path(), map);
    compile_into(dir, &input, extra_args)
}

/// `compile` for a map file already on disk, such as a committed fixture.
pub(super) fn compile_path(input: &Path, extra_args: &[&str]) -> Compiled {
    let dir = tempfile::tempdir().expect("temporary build directory");
    compile_into(dir, input, extra_args)
}

/// `compile` on the stage cache in `cache`, which a later build of the same map
/// reads.
pub(crate) fn compile_cached(map: &MapText, extra_args: &[&str], cache: &Path) -> Compiled {
    let dir = tempfile::tempdir().expect("temporary build directory");
    let input = write_map(dir.path(), map);
    let cache = cache.to_str().expect("cache path is UTF-8");
    let cached: Vec<&str> = [extra_args, &["--cache-dir", cache]].concat();
    compile_into(dir, &input, &cached)
}

fn compile_into(dir: tempfile::TempDir, input: &Path, extra_args: &[&str]) -> Compiled {
    let prl = dir.path().join("fixture.prl");
    run_pipeline(input, &prl, extra_args).expect("fixture compiles");
    let world = load(&prl).expect("runtime loader accepts the compiled fixture");
    let unoriented = world
        .portal_planes()
        .iter()
        .filter(|plane| !plane.oriented)
        .count();
    assert_eq!(unoriented, 0, "every portal carries orientation evidence");
    Compiled {
        _dir: dir,
        prl,
        world,
    }
}

/// Compile `map` with `prl-build`'s pipeline as `compile` does and return
/// the build's result, for fixtures the compiler must refuse.
pub(super) fn try_compile(map: &MapText) -> anyhow::Result<()> {
    let dir = tempfile::tempdir().expect("temporary build directory");
    let input = write_map(dir.path(), map);
    run_pipeline(&input, &dir.path().join("fixture.prl"), &[])
}

fn run_pipeline(input: &Path, prl: &Path, extra_args: &[&str]) -> anyhow::Result<()> {
    let mut args = vec![
        input.to_str().expect("fixture path is UTF-8").to_owned(),
        "--sh-probe-spacing".to_owned(),
        "4".to_owned(),
        "-o".to_owned(),
        prl.to_str().expect("fixture path is UTF-8").to_owned(),
    ];
    if !extra_args.contains(&"--cache-dir") {
        args.push("--no-cache".to_owned());
    }
    args.extend(extra_args.iter().map(|arg| (*arg).to_owned()));
    let args = crate::parse_args_from(args.into_iter()).expect("fixture arguments parse");
    let started = Instant::now();
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(started, crate::logger::LogSink::default()),
    );
    crate::pipeline::run(
        &args,
        crate::construct_stage_cache(&args),
        started,
        reporter,
        Arc::new(crate::governor::Governor::new(1, false)),
    )
}

pub(super) fn load(prl: &Path) -> Result<LevelWorld, postretro_level_loader::PrlLoadError> {
    postretro_level_loader::load_prl(prl.to_str().expect("PRL path is UTF-8"))
}

// ---- the walk ----

/// The walk's visible cells and path from a Quake-unit eye looking along a
/// Quake-unit direction, 90° square view.
pub(super) fn walk(
    world: &LevelWorld,
    eye_q: [f64; 3],
    dir_q: [f64; 3],
) -> (Vec<u32>, VisibilityPath) {
    walk_blocked(world, eye_q, dir_q, &[])
}

/// `walk` with the portals whose ids `blocked` lists closed, as a closed
/// mover blocks them at runtime.
pub(super) fn walk_blocked(
    world: &LevelWorld,
    eye_q: [f64; 3],
    dir_q: [f64; 3],
    blocked: &[u32],
) -> (Vec<u32>, VisibilityPath) {
    let mut blocked_portals = vec![false; world.portals.len()];
    for &portal in blocked {
        blocked_portals[portal as usize] = true;
    }
    let eye = engine(eye_q).as_vec3();
    let dir = (engine(dir_q) - engine([0.0; 3])).as_vec3().normalize();
    let view = glam::camera::rh::view::look_at_mat4(eye, eye + dir, Vec3::Y);
    let projection: Mat4 =
        glam::camera::rh::proj::directx::perspective(std::f32::consts::FRAC_PI_2, 1.0, 0.01, 200.0);
    let (result, _) = postretro_visibility::determine_visible_cells(
        eye,
        projection * view,
        world,
        &blocked_portals,
        false,
        &mut postretro_visibility::PortalWalkScratch::new(),
        postretro_visibility::TimingGate::OFF,
    );
    let cells = match result.visible_cells {
        VisibleCells::Culled(ids) => ids,
        VisibleCells::DrawAll => (0..world.cells.len() as u32).collect(),
    };
    (cells, result.stats.path)
}
