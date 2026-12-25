//! The `see-through-fence` dev map: a brush wearing a cutout or translucent
//! texture keeps its faces and joins no tree, so the two rooms its doorway
//! joins stay open and water shows against it. The same map with an opaque
//! texture in the fence's place seals the doorway and hides that water.
//! See: context/lib/build_pipeline.md §Compiler pipeline

#[path = "see_through_compile/gates.rs"]
mod gates;
mod prl_build_support;

use std::io::Cursor;
use std::path::{Path, PathBuf};

use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::geometry::GeometrySection;
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::surface_class::{
    SurfaceClass, SurfaceClassSection, SurfaceRule, TextureSurface,
};
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_level_format::trigger_volumes::{TriggerVolumeRecord, TriggerVolumesSection};
use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{BuildDir, link_dev_textures, prl_build};

const UNIT: f32 = 0.0254;
const FENCE: &str = "test/metal_fence_cutout";
/// An opaque texture for the fence's brush.
const OPAQUE: &str = "test/metal_polished";

struct Level {
    names: Vec<String>,
    classes: SurfaceClassSection,
    geometry: GeometrySection,
    bvh: BvhSection,
    cells: CellsSection,
    portals: PortalsSection,
    environment: EnvironmentVolumesSection,
    /// Empty where the map has none.
    triggers: Vec<TriggerVolumeRecord>,
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `materials.toml` making [`OPAQUE`] translucent.
const POLISHED_GLASS: &str = "[\"test/metal_polished\"]\nsurface = \"translucent\"\n";

/// Water in the far room, 40 units deep, standing against the fence.
const TANK: &str = "{
\"classname\" \"fluid_volume\"
\"fluid\" \"water\"
{
( 96 0 0 ) ( 96 1 0 ) ( 96 0 1 ) test/concrete_grimey 0 0 0 1 1
( 160 0 0 ) ( 160 0 1 ) ( 160 1 0 ) test/concrete_grimey 0 0 0 1 1
( 0 268 0 ) ( 0 268 1 ) ( 1 268 0 ) test/concrete_grimey 0 0 0 1 1
( 0 400 0 ) ( 1 400 0 ) ( 0 400 1 ) test/concrete_grimey 0 0 0 1 1
( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) test/concrete_grimey 0 0 0 1 1
( 0 0 40 ) ( 0 1 40 ) ( 1 0 40 ) test/concrete_grimey 0 0 0 1 1
}
}
";

/// A console in the near room, 16 units before the fence and wearing
/// `texture`. A switch in the open reaches 24.
fn switch(texture: &str) -> String {
    format!(
        "{{
\"classname\" \"switch\"
\"name\" \"gate_switch\"
\"on_fire\" \"open_gate\"
{{
( 112 0 0 ) ( 112 1 0 ) ( 112 0 1 ) {texture} 0 0 0 1 1
( 144 0 0 ) ( 144 0 1 ) ( 144 1 0 ) {texture} 0 0 0 1 1
( 0 236 0 ) ( 0 236 1 ) ( 1 236 0 ) {texture} 0 0 0 1 1
( 0 244 0 ) ( 1 244 0 ) ( 0 244 1 ) {texture} 0 0 0 1 1
( 0 0 32 ) ( 1 0 32 ) ( 0 1 32 ) {texture} 0 0 0 1 1
( 0 0 64 ) ( 0 1 64 ) ( 1 0 64 ) {texture} 0 0 0 1 1
}}
}}
"
    )
}

/// Compile the fixture with the fence brush wearing `texture`.
fn compile_wearing(texture: &str) -> Level {
    compile(texture, "", "")
}

/// Compile the fixture with the fence brush wearing `texture`, `materials` as
/// the mod's `materials.toml` and `entities` after the map's own.
fn compile(texture: &str, materials: &str, entities: &str) -> Level {
    let map = fixture().replace(FENCE, texture) + entities;
    let (_dir, prl) = build(&map, materials);
    read_level(&prl)
}

/// The fixture's map text.
fn fixture() -> String {
    let source = workspace().join("content/dev/maps/see-through-fence.map");
    let map = std::fs::read_to_string(&source).expect("read the fixture");
    assert_eq!(map.matches(&format!(") {FENCE} ")).count(), 6, "one brush");
    map
}

/// Compile `map` with `materials` as the mod's `materials.toml`: the PRL, in a
/// directory that lasts as long as the guard beside it.
fn build(map: &str, materials: &str) -> (BuildDir, PathBuf) {
    let dir = BuildDir::temp();
    link_dev_textures(dir.path());
    let maps = dir.path().join("maps");
    std::fs::create_dir(&maps).unwrap();
    let input = maps.join("fence.map");
    std::fs::write(&input, map).unwrap();
    if !materials.is_empty() {
        std::fs::write(dir.path().join("materials.toml"), materials).unwrap();
    }
    let output = dir.path().join("fence.prl");
    let run = prl_build()
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--baked-root")
        .arg(dir.path().join("baked"))
        .args(["--no-tui", "--no-cache"])
        .output()
        .expect("spawn prl-build");
    assert!(
        run.status.success(),
        "prl-build failed:\n{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    (dir, output)
}

fn read_level(prl: &Path) -> Level {
    let mut cursor = Cursor::new(std::fs::read(prl).expect("read PRL"));
    let meta = read_container(&mut cursor).expect("container");
    let triggers = read_section_data(&mut cursor, &meta, SectionId::TriggerVolumes as u32)
        .expect("read section")
        .map_or_else(Vec::new, |bytes| {
            TriggerVolumesSection::from_bytes(&bytes).unwrap().triggers
        });
    let mut section = |id: SectionId| {
        read_section_data(&mut cursor, &meta, id as u32)
            .expect("read section")
            .unwrap_or_else(|| panic!("no {id:?} section"))
    };
    Level {
        names: TextureNamesSection::from_bytes(&section(SectionId::TextureNames))
            .unwrap()
            .names,
        classes: SurfaceClassSection::from_bytes(&section(SectionId::SurfaceClass)).unwrap(),
        geometry: GeometrySection::from_bytes(&section(SectionId::Geometry)).unwrap(),
        bvh: BvhSection::from_bytes(&section(SectionId::Bvh)).unwrap(),
        cells: CellsSection::from_bytes(&section(SectionId::Cells)).unwrap(),
        portals: PortalsSection::from_bytes(&section(SectionId::Portals)).unwrap(),
        environment: EnvironmentVolumesSection::from_bytes(&section(SectionId::EnvironmentVolumes))
            .unwrap(),
        triggers,
    }
}

/// A map-space point (TrenchBroom units, Z up) in engine metres.
fn engine([x, y, z]: [f32; 3]) -> [f32; 3] {
    [-y * UNIT, z * UNIT, -x * UNIT]
}

impl Level {
    fn texture(&self, name: &str) -> usize {
        self.names
            .iter()
            .position(|candidate| candidate == name)
            .unwrap_or_else(|| panic!("no texture `{name}` in {:?}", self.names))
    }

    /// The open cells whose bounds hold the map-space point `at`.
    fn cells_at(&self, at: [f32; 3]) -> Vec<u32> {
        let at = engine(at);
        let found: Vec<u32> = (0..self.cells.cells.len() as u32)
            .filter(|&id| {
                let cell = &self.cells.cells[id as usize];
                !cell.is_solid()
                    && !cell.is_exterior()
                    && (0..3).all(|axis| {
                        (cell.bounds_min[axis]..=cell.bounds_max[axis]).contains(&at[axis])
                    })
            })
            .collect();
        assert!(!found.is_empty(), "no open cell holds {at:?}");
        found
    }

    /// Whether a chain of portals joins the two rooms.
    fn rooms_join(&self) -> bool {
        let mut reached = self.cells_at([128.0, 96.0, 104.0]);
        let far = self.cells_at([128.0, 432.0, 104.0]);
        let mut next = 0;
        while next < reached.len() {
            let cell = reached[next];
            next += 1;
            for portal in &self.portals.portals {
                let across = match cell {
                    cell if cell == portal.front_leaf => portal.back_leaf,
                    cell if cell == portal.back_leaf => portal.front_leaf,
                    _ => continue,
                };
                if !reached.contains(&across) {
                    reached.push(across);
                }
            }
        }
        far.iter().any(|cell| reached.contains(cell))
    }
}

#[test]
fn a_cutout_fence_emits_its_charted_faces_and_leaves_its_doorway_open() {
    let level = compile_wearing(FENCE);
    let fence = level.texture(FENCE);
    let surface = level.classes.texture(fence);
    assert_eq!(surface.class(), SurfaceClass::Cutout);
    assert_eq!(
        (surface.shots(), surface.sight()),
        (SurfaceRule::Pass, SurfaceRule::Pass)
    );
    assert_eq!(level.classes.textures.len(), level.names.len());
    assert_eq!(
        level
            .classes
            .textures
            .iter()
            .filter(|&&entry| entry != TextureSurface::Opaque)
            .count(),
        1,
        "no other texture is see-through"
    );

    // Two: the fence fills its doorway, so its other four sides lie flush on
    // the jambs, the lintel and the floor, which bury them. Neither broad face
    // is split, because nothing in the doorway cuts it.
    let faces: Vec<usize> = (0..level.geometry.faces.len())
        .filter(|&face| level.geometry.faces[face].texture_index as usize == fence)
        .collect();
    assert_eq!(faces.len(), 2, "one face per side of the fence");
    let mut planes = Vec::new();
    for face in faces {
        let leaf = level
            .bvh
            .leaves
            .iter()
            .filter(|leaf| leaf.material_bucket_id as usize == fence)
            .nth(planes.len())
            .expect("the BVH draws the face");
        let cell = &level.cells.cells[level.geometry.faces[face].leaf_index as usize];
        assert!(cell.is_drawable() && !cell.is_solid() && !cell.is_exterior());
        assert!(level.cells.cells[leaf.cell_id as usize].is_drawable());

        let range = leaf.index_offset as usize..(leaf.index_offset + leaf.index_count) as usize;
        let vertices: Vec<_> = level.geometry.indices[range]
            .iter()
            .map(|&index| &level.geometry.vertices[index as usize])
            .collect();
        let span = |of: &dyn Fn(usize) -> f32| {
            let values = (0..vertices.len()).map(of);
            values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
        };
        // The doorway is 64 by 96 units; its normal runs along map y.
        let size = [0, 1, 2].map(|axis| span(&|at| vertices[at].position[axis]) / UNIT);
        for (got, want) in size.into_iter().zip([0.0, 96.0, 64.0]) {
            assert!((got - want).abs() < 0.01, "face spans {size:?} units");
        }
        // A chart covers an area of its lightmap block; no vertex pair of an
        // uncharted face does.
        for axis in 0..2 {
            assert!(
                span(&|at| vertices[at].decode_lightmap_uv()[axis]) > 0.0,
                "the face has no lightmap chart"
            );
        }
        planes.push(-vertices[0].position[0] / UNIT);
    }
    planes.sort_by(f32::total_cmp);
    assert!((planes[0] - 260.0).abs() < 0.01 && (planes[1] - 268.0).abs() < 0.01);

    assert!(level.rooms_join(), "a cutout fence seals no doorway");
}

#[test]
fn a_translucent_pane_filling_the_doorway_leaves_it_open() {
    let level = compile(OPAQUE, POLISHED_GLASS, "");
    let pane = level.texture(OPAQUE);
    assert_eq!(
        level.classes.texture(pane).class(),
        SurfaceClass::Translucent
    );
    let faces = level.geometry.faces.iter();
    assert_eq!(
        faces
            .filter(|face| face.texture_index as usize == pane)
            .count(),
        2,
        "one face per side of the pane"
    );
    assert!(level.rooms_join(), "a pane seals no doorway");
}

#[test]
fn water_against_a_pane_keeps_the_face_an_opaque_brush_hides() {
    // Area of the water's surface on the pane's far side, in square units.
    let against_the_brush = |materials: &str| -> f32 {
        let level = compile(OPAQUE, materials, TANK);
        assert_eq!(level.environment.volumes.len(), 1);
        level.environment.volumes[0]
            .surface_faces
            .iter()
            .map(|face| {
                let at: Vec<[f32; 3]> = face
                    .vertices
                    .iter()
                    .map(|vertex| vertex.position.map(|v| v / UNIT))
                    .collect();
                // Map y runs along engine -x.
                if at.iter().any(|v| (v[0] + 268.0).abs() > 0.01) {
                    return 0.0;
                }
                let twice: f32 = (0..at.len())
                    .map(|i| {
                        let (a, b) = (at[i], at[(i + 1) % at.len()]);
                        a[1] * b[2] - b[1] * a[2]
                    })
                    .sum();
                twice.abs() / 2.0
            })
            .sum()
    };
    let behind_glass = against_the_brush(POLISHED_GLASS);
    assert!(
        (behind_glass - 64.0 * 40.0).abs() < 1.0,
        "the water shows through the pane: {behind_glass}"
    );
    assert_eq!(against_the_brush(""), 0.0, "an opaque brush hides it");
}

#[test]
fn an_opaque_texture_in_the_fences_place_seals_the_doorway() {
    let level = compile_wearing(OPAQUE);
    let brush = level.texture(OPAQUE);
    assert!(
        level
            .classes
            .textures
            .iter()
            .all(|&entry| entry == TextureSurface::Opaque)
    );
    assert_eq!(
        level
            .geometry
            .faces
            .iter()
            .filter(|face| face.texture_index as usize == brush)
            .count(),
        2,
        "the same two sides face open space"
    );
    assert!(!level.rooms_join(), "a solid brush seals the doorway");
}

#[test]
fn a_switch_reaches_a_pane_or_a_fence_and_no_further_as_it_does_an_opaque_brush() {
    let plain = switch("test/concrete_grimey");
    let opaque = compile(OPAQUE, "", &plain).triggers;
    assert_eq!(opaque.len(), 1);
    // Map y runs along engine -x, and the brush's near side is at y 260.
    let reached = -opaque[0].aabb_min[0] / UNIT;
    assert!((reached - 260.0).abs() < 0.01, "reaches y {reached}");

    let pane = compile(OPAQUE, POLISHED_GLASS, &plain);
    let brush = pane.classes.texture(pane.texture(OPAQUE));
    assert_eq!(brush.class(), SurfaceClass::Translucent);
    assert_eq!(pane.triggers, opaque, "a pane across the doorway");

    let fence = compile(FENCE, "", &plain);
    let brush = fence.classes.texture(fence.texture(FENCE));
    assert_eq!(brush.class(), SurfaceClass::Cutout);
    assert_eq!(fence.triggers, opaque, "a fence across the doorway");
}

#[test]
fn a_switch_wearing_a_cutout_keeps_its_trigger_and_passes_shots_on_every_side() {
    let opaque = compile(OPAQUE, "", &switch("test/concrete_grimey"));
    let cutout = compile(OPAQUE, "", &switch(FENCE));
    assert_eq!(cutout.triggers.len(), 1);
    assert_eq!(cutout.triggers, opaque.triggers);

    let texture = cutout.texture(FENCE);
    let surface = cutout.classes.texture(texture);
    assert_eq!(
        (surface.class(), surface.shots()),
        (SurfaceClass::Cutout, SurfaceRule::Pass)
    );
    // Collision takes each triangle's rule from the leaf that draws it.
    let leaves = cutout.bvh.leaves.iter();
    let triangles: u32 = leaves
        .filter(|leaf| leaf.material_bucket_id as usize == texture)
        .map(|leaf| leaf.index_count / 3)
        .sum();
    assert_eq!(triangles, 12, "two triangles on each of the switch's sides");
}
