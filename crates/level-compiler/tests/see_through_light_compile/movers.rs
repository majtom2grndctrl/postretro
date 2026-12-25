//! Movers in a doorway between a lit room and a dark one: a see-through door
//! leaves every light section of the room without it, an opaque one darkens
//! the far room, and a class flip over a warm cache re-bakes both.
//! See: context/lib/build_pipeline.md §Compiler pipeline step 12

use std::collections::BTreeMap;

use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::*;

/// The doorway, which a door of these bounds fills while shut.
const DOORWAY: [[i32; 3]; 2] = [[-8, -24, 0], [8, 24, 64]];
/// A shut door with a gap round it. It seals nothing, so it adds no planes to
/// the partition and the static faces are those of the rooms without it.
const LOOSE: [[i32; 3]; 2] = [[-8, -20, 0], [8, 20, 60]];
/// The top of the door's opaque frame where it has a panel over it.
const SILL: i32 = 24;

const CRATE_ID: u32 = 0;
const DOOR_ID: u32 = 1;

/// Every section that holds light a door could block.
const LIGHT: [SectionId; 6] = [
    SectionId::OctahedralShVolume,
    SectionId::DirectShVolume,
    SectionId::ProbeDepthTiles,
    SectionId::MoverProbeChannel,
    SectionId::EntityShadowLights,
    SectionId::SdfAtlas,
];

fn mover(name: &str, brushes: &[String], from: [i32; 3], to: [i32; 3]) -> String {
    let waypoint = |suffix: &str, next: &str, [x, y, z]: [i32; 3]| {
        entity(
            "kinematic_waypoint",
            &format!("\"name\" \"{name}_{suffix}\"\n{next}\"origin\" \"{x} {y} {z}\"\n"),
            &[],
        )
    };
    entity(
        "kinematic_mover",
        &format!(
            "\"name\" \"{name}\"\n\"path\" \"{name}_a\"\n\"speed\" \"1\"\n\
             \"move_mode\" \"once\"\n\"start_on_spawn\" \"0\"\n"
        ),
        brushes,
    ) + &waypoint("a", &format!("\"next\" \"{name}_b\"\n"), from)
        + &waypoint("b", "", to)
}

/// Two rooms of y ±64 and z 0..96 either side of a wall at x ±8, joined by
/// [`DOORWAY`]. A static light in the west room reaches the east one through
/// it. `movers` hold the doorway; mover ids follow their order.
fn rooms(movers: &[String]) -> String {
    let mut world = shell([-136, -64, 0], [136, 64, 96]);
    world.extend([
        box_brush([-8, -64, 0], [8, -24, 96], WHITE),
        box_brush([-8, 24, 0], [8, 64, 96], WHITE),
        box_brush([-8, -24, 64], [8, 24, 96], WHITE),
    ]);
    entity("worldspawn", "", &world)
        + &entity("player_spawn", "\"origin\" \"-60 40 32\"\n", &[])
        + &light("-96 0 48", "")
        + &movers.concat()
}

/// An opaque crate that slides across the west room, so every level holds a
/// mover that blocks light.
fn crate_mover() -> String {
    let brush = box_brush([-64, -56, 0], [-40, -32, 40], WHITE);
    mover("crate", &[brush], [-52, -44, 20], [-52, 0, 20])
}

/// A door of `leaves` that rises out of the doorway.
fn door(leaves: &[String]) -> String {
    mover("door", leaves, [0, 0, 32], [0, 0, 96])
}

fn pane_door([min, max]: [[i32; 3]; 2]) -> String {
    // One side wears the walls' opaque texture; the brush is glass all the
    // same.
    door(&[box_brush_sides(
        min,
        max,
        [PANE, PANE, WHITE, PANE, PANE, PANE],
    )])
}

/// The light sections that differ between two levels.
fn differing_light(a: &Level, b: &Level) -> Vec<SectionId> {
    let [a, b] = [a, b].map(|level| &level.bake.sections);
    LIGHT
        .into_iter()
        .filter(|&id| a.get(&(id as u32)) != b.get(&(id as u32)))
        .collect()
}

fn channel(level: &Level) -> MoverProbeChannelSection {
    MoverProbeChannelSection::from_bytes(level.bake.section(SectionId::MoverProbeChannel)).unwrap()
}

fn movers_of(sections: &BTreeMap<u32, Vec<u8>>) -> KinematicGeometrySection {
    KinematicGeometrySection::from_bytes(&sections[&(SectionId::KinematicGeometry as u32)]).unwrap()
}

/// How many portals the door seals while shut.
fn sealed_by_door(sections: &BTreeMap<u32, Vec<u8>>) -> usize {
    movers_of(sections).movers[DOOR_ID as usize]
        .sealed_portal_ids
        .len()
}

/// The share of the light `mover`, at its first pose, lets reach the probe
/// nearest the map point `at`: 1 where the channel holds nothing of it.
fn let_through(level: &Level, mover: u32, at: [f32; 3]) -> f32 {
    let volume =
        OctahedralShVolumeSection::from_bytes(level.bake.section(SectionId::OctahedralShVolume))
            .unwrap();
    let point = engine(at).to_array();
    let probe = [0, 1, 2].map(|axis| {
        let along = (point[axis] - volume.grid_origin[axis]) / volume.cell_size[axis];
        (along.round().max(0.0) as u32).min(volume.grid_dimensions[axis] - 1)
    });
    let channel = channel(level);
    let factor = u32::from(channel.affinity_factor);
    let flat = |at: [u32; 3], dims: [u32; 3]| at[0] + dims[0] * (at[1] + dims[1] * at[2]);
    let cell = flat(probe.map(|p| p / factor), channel.affinity_dims);
    let local = flat(probe.map(|p| p % factor), [factor; 3]);
    let mut share = 1.0;
    for record in channel.direct_record_views() {
        let mask = record.record.probe_mask;
        if record.cell != cell || mask >> local & 1 == 0 {
            continue;
        }
        let slot = (mask & ((1u64 << local) - 1)).count_ones() as usize;
        for view in record.movers().filter(|view| view.mover_id == mover) {
            share *= f32::from(view.q(slot, 0)) / 255.0;
        }
    }
    share
}

/// In the east room, on the line from the light through the doorway.
const BEHIND_THE_DOOR: [f32; 3] = [59.0, 19.7, 19.7];

#[test]
fn a_see_through_door_bakes_the_mover_light_of_the_rooms_without_it() {
    let bake = |movers: &[String], panels| compile(&rooms(movers), &materials(panels), &[]);
    let deleted = bake(&[crate_mover()], Panels::Deleted);
    let bare = channel(&deleted);
    assert_eq!(bare.mover_ids(), [CRATE_ID]);

    for bounds in [LOOSE, DOORWAY] {
        let movers = [crate_mover(), pane_door(bounds)];
        let see_through = bake(&movers, Panels::SeeThrough);
        let opaque = bake(&movers, Panels::Opaque);

        if bounds == LOOSE {
            assert_eq!(differing_light(&see_through, &deleted), []);
        }
        // A door that fills the doorway splits the static faces at its
        // planes, which moves where bounce is sampled in every light section.
        // What movers block is still what it was.
        let glass = channel(&see_through);
        assert_eq!(glass.mover_ids(), [CRATE_ID]);
        assert_eq!(glass.direct_records, bare.direct_records);
        assert_eq!(glass.visibility, bare.visibility);
        assert_eq!(glass.depth_records, bare.depth_records);
        assert_eq!(glass.depth_tiles, bare.depth_tiles);

        assert_eq!(channel(&opaque).mover_ids(), [CRATE_ID, DOOR_ID]);
        let dark = let_through(&opaque, DOOR_ID, BEHIND_THE_DOOR);
        assert!(
            dark < 0.05,
            "an opaque door lets {dark} of the light through"
        );

        // The runtime keeps the door beside a section that never names it.
        assert_eq!(movers_of(&see_through.bake.sections).movers.len(), 2);
        assert_eq!(sealed_by_door(&see_through.bake.sections), 0);
        let world = load_prl(&see_through.bake.prl.to_string_lossy()).expect("the level loads");
        let loaded = world.mover_probe_channel().expect("the crate gates light");
        assert!(loaded.mover_record(DOOR_ID).is_none());
    }
}

#[test]
fn a_level_whose_one_mover_is_glass_holds_no_mover_light() {
    let level = compile(
        &rooms(&[pane_door(DOORWAY)]),
        &materials(Panels::SeeThrough),
        &[],
    );
    let id = SectionId::MoverProbeChannel as u32;
    assert!(!level.bake.sections.contains_key(&id));
    let world = load_prl(&level.bake.prl.to_string_lossy()).expect("the level loads");
    assert!(world.mover_probe_channel().is_none());
}

#[test]
fn a_glass_panel_in_an_opaque_frame_blocks_no_light_beside_it() {
    let [[x0, y0, z0], [x1, y1, z1]] = DOORWAY;
    let frame = box_brush([x0, y0, z0], [x1, y1, SILL], WHITE);
    let panel = box_brush([x0, y0, SILL], [x1, y1, z1], PANE);
    let bake = |leaves: &[String]| {
        let map = rooms(&[door(leaves)]);
        compile(&map, &materials(Panels::SeeThrough), &[])
    };
    // The panel comes first, so the frame's brush index moves with it.
    let [panelled, frame_alone] = [bake(&[panel, frame.clone()]), bake(&[frame])];
    assert!(!channel(&frame_alone).direct_records.is_empty());
    assert_eq!(differing_light(&panelled, &frame_alone), []);
}

/// An opaque door with a glass band across its middle, so flipping the band's
/// class keeps the bounds of what blocks light.
fn banded_door() -> String {
    let [[x0, y0, z0], [x1, y1, z1]] = DOORWAY;
    door(&[
        box_brush([x0, y0, z0], [x1, y1, 16], WHITE),
        box_brush([x0, y0, 16], [x1, y1, 48], PANE),
        box_brush([x0, y0, 48], [x1, y1, z1], WHITE),
    ])
}

// The map stays and only a door's class changes, both ways over one cache.
#[test]
fn flipping_a_doors_class_over_a_warm_cache_bakes_what_a_cold_build_does() {
    for door in [pane_door(DOORWAY), banded_door()] {
        let map = rooms(&[crate_mover(), door]);
        let mut warm = fixture(&map, &materials(Panels::Opaque));
        // Verify mode reads no lightmap cache, so a stale entry would hide.
        warm.reach_verify = false;
        let cache = warm.root().join("cache").to_string_lossy().into_owned();
        let mut flags = vec!["--jobs", "2", "--whole-load-sh", "--cache-dir", &cache];
        flags.extend(FOUR_SHADOW_SAMPLES);
        let build = |panels: Panels| {
            std::fs::write(warm.root().join("materials.toml"), materials(panels)).unwrap();
            warm.bake(&current_compiler(), "warm", "info", &flags)
                .sections
        };
        let first = build(Panels::Opaque);
        for panels in [Panels::SeeThrough, Panels::Opaque] {
            let warm = build(panels);
            let cold = compile(&map, &materials(panels), &[]);
            let differing: Vec<_> = cold
                .bake
                .sections
                .keys()
                .chain(warm.keys())
                .filter(|&id| cold.bake.sections.get(id) != warm.get(id))
                .map(|&id| SectionId::from_u32(id))
                .collect();
            assert!(differing.is_empty(), "stale: {differing:?}");

            // The flip moves both sections, so a stale one would differ.
            for id in [SectionId::MoverProbeChannel, SectionId::KinematicGeometry] {
                let id = id as u32;
                let same = warm.get(&id) == first.get(&id);
                assert_eq!(same, panels == Panels::Opaque, "section {id}");
            }
            // A see-through brush seals nothing; the door's opaque ones still do.
            assert_eq!(
                sealed_by_door(&warm) < sealed_by_door(&first),
                panels == Panels::SeeThrough
            );
        }
    }
}
