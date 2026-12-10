//! The level's reflection probe records: which sections build them, that a
//! level without fluid holds them, what the memory ledger meters, and that a
//! level change and an unload leave only the installed level's probes.
//! See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §7.3a

use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_NO_TILE, ReflectionProbeClass, ReflectionProbeClassTiles,
    ReflectionProbeWorldBinding, reflection_probe_colour_chain_bytes,
    reflection_probe_zero_distances,
};
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_SUMS_BYTES, FLUID_PROBE_TABLE_BYTES,
};

use super::*;
use crate::render::Renderer;
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, POOL_X, PROBE_TILE, base_view, mirror, pool,
};
use crate::render::fluid_reflection_sums_frame_test_fixtures::{
    SumsLevel, dispatches, frame_at, probe, probe_section, take,
};
use crate::render::fluid_surface_frame_test::look_draw;
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::level_resource_set::PreviousLevelSet;
use crate::render::reflection_probe_residency::ReflectionProbeResidencyReport;

/// `probe_count` probes bound to the fluid faces `fluid` `(volume, face,
/// probe)` and the id-17 faces `world` `(face, probe)`, as the compiler
/// writes them: a probe a fluid binding names holds a one-mip water tile, one
/// a world binding names a two-mip `Rgba16Float` world-face tile, each class
/// in record order.
fn section(
    probe_count: u32,
    fluid: &[(u32, u32, u32)],
    world: &[(u32, u32)],
) -> ReflectionProbesSection {
    let mut section = probe_section(
        (0..probe_count).map(|layer| probe(layer, &[])).collect(),
        fluid,
    );
    let tile_bytes = reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_RGBA16F, PROBE_TILE, 1)
        .expect("an 8² tile");
    let (mut water, mut world_tiles) = (0, 0);
    for (index, record) in (0u32..).zip(section.probes.iter_mut()) {
        record.water_tile = if fluid.iter().any(|binding| binding.2 == index) {
            water += 1;
            water - 1
        } else {
            REFLECTION_PROBE_NO_TILE
        };
        record.world_tile = if world.iter().any(|binding| binding.1 == index) {
            world_tiles += 1;
            world_tiles - 1
        } else {
            REFLECTION_PROBE_NO_TILE
        };
    }
    section.water = if water > 0 {
        ReflectionProbeClassTiles {
            tile_dimension: PROBE_TILE,
            colour_mip_count: 1,
            colour: vec![0; tile_bytes * water as usize],
            distances: reflection_probe_zero_distances(water as usize, PROBE_TILE),
        }
    } else {
        ReflectionProbeClassTiles::EMPTY
    };
    let chain = reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_RGBA16F, PROBE_TILE, 2)
        .expect("an 8² tile carries two mips");
    section.world = if world_tiles > 0 {
        ReflectionProbeClassTiles {
            tile_dimension: PROBE_TILE,
            colour_mip_count: 2,
            colour: vec![0; chain * world_tiles as usize],
            distances: reflection_probe_zero_distances(world_tiles as usize, PROBE_TILE),
        }
    } else {
        ReflectionProbeClassTiles::EMPTY
    };
    section.world_bindings = world
        .iter()
        .map(|&(face, probe)| ReflectionProbeWorldBinding { face, probe })
        .collect();
    section
}

/// A world-less level with no animated lights, its fluid `volumes` and
/// `probes`.
fn level(volumes: Vec<EnvironmentVolumeRecord>, probes: ReflectionProbesSection) -> SumsLevel {
    SumsLevel {
        roster: Vec::new(),
        volumes,
        probes,
    }
}

/// The bytes the ledger must meter for `section`, per class (water, then
/// world-face): the colour chain as stored (every mip) and one distance tile
/// per tile, or a class's 1×1 dummies (an `Rgba16Float` and an `R16Float`
/// texel) when it holds no tile, and its table at the cap; then the sums at
/// the cap.
fn expected_rows(section: &ReflectionProbesSection) -> [(&'static str, u64); 7] {
    let class = |class: ReflectionProbeClass| {
        let tiles = section.class_tiles(class);
        if section.tile_count(class) > 0 {
            (tiles.colour.len() as u64, tiles.distances.len() as u64)
        } else {
            (8, 2)
        }
    };
    let (water_colour, water_distance) = class(ReflectionProbeClass::Water);
    let (world_colour, world_distance) = class(ReflectionProbeClass::World);
    [
        (REFLECTION_PROBE_COLOUR, water_colour),
        (REFLECTION_PROBE_DISTANCE, water_distance),
        (REFLECTION_PROBE_SHARE_TABLE, FLUID_PROBE_TABLE_BYTES as u64),
        (REFLECTION_PROBE_WORLD_COLOUR, world_colour),
        (REFLECTION_PROBE_WORLD_DISTANCE, world_distance),
        (
            REFLECTION_PROBE_WORLD_SHARE_TABLE,
            FLUID_PROBE_TABLE_BYTES as u64,
        ),
        (REFLECTION_PROBE_SUMS, FLUID_PROBE_SUMS_BYTES as u64),
    ]
}

fn assert_meters(report: &ReflectionProbeResidencyReport, section: &ReflectionProbesSection) {
    let rows = expected_rows(section);
    for (name, bytes) in rows {
        assert_eq!(report.bytes(name), Some(bytes), "{name}");
    }
    assert_eq!(report.allocations.len(), rows.len());
    assert_eq!(
        report.total_bytes,
        rows.iter().map(|(_, bytes)| bytes).sum::<u64>()
    );
}

fn report(renderer: &Renderer) -> ReflectionProbeResidencyReport {
    renderer
        .reflection_probe_residency_report()
        .expect("a full renderer reports")
}

#[test]
fn a_level_probe_section_must_be_installable_and_bind_a_face() {
    let world_only = section(2, &[], &[(5, 1)]);
    let fluid_only = section(2, &[(0, 0, 0)], &[]);
    let unbound = section(2, &[], &[]);
    assert!(level_probe_section(None).is_none());
    assert!(level_probe_section(Some(&world_only)).is_some());
    assert!(level_probe_section(Some(&fluid_only)).is_some());
    assert!(
        level_probe_section(Some(&unbound)).is_none(),
        "a section binding no face allocates nothing"
    );
    let mut torn = world_only.clone();
    torn.world.colour.pop();
    assert!(
        level_probe_section(Some(&torn)).is_none(),
        "an uninstallable section allocates nothing"
    );
}

// a level whose id 54 binds world faces and no fluid
// face, with no fluid volume, installs its probes and sums on both build
// paths, meters every colour mip, and dispatches no sums while nothing draws
// a probe term (no overlay exists yet).
#[test]
fn a_level_with_world_bound_probes_and_no_fluid_installs_and_meters_them() {
    let test = "a_level_with_world_bound_probes_and_no_fluid_installs_and_meters_them";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, FRAME, FRAME) else {
        return;
    };
    let probes = section(3, &[], &[(0, 0), (1, 2), (4, 1)]);
    let world_only = level(Vec::new(), probes.clone());
    world_only.install(&mut renderer);
    assert!(renderer.fluid_surfaces().is_none(), "no fluid installs");
    let installed = renderer
        .reflection_probes()
        .expect("the level's probes install without fluid");
    let world = installed.class(ReflectionProbeClass::World);
    assert_eq!(world.array_size().depth_or_array_layers, 3);
    assert_eq!(world.arrays()[0].mip_level_count(), 2);
    let water = installed.class(ReflectionProbeClass::Water);
    assert_eq!(
        (
            water.array_size().width,
            water.array_size().depth_or_array_layers
        ),
        (1, 1),
        "no water tile: the water class binds its 1×1 dummy"
    );
    for class in ReflectionProbeClass::ALL {
        assert_eq!(
            installed.class(class).table().usage(),
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            "the {class} table takes a slot's row by copy"
        );
    }
    assert_eq!(
        installed.sums_dispatch().map(|(_, count)| count),
        Some(3),
        "the sums pass would evaluate every installed probe"
    );
    let oracle = report(&renderer);
    assert_meters(&oracle, &probes);
    assert_eq!(
        oracle.bytes(REFLECTION_PROBE_WORLD_COLOUR),
        Some(3 * (8 * 8 + 4 * 4) * 8),
        "both colour mips of every probe's world-face tile"
    );

    let before = dispatches(&renderer);
    frame_at(&mut renderer, base_view(), 1.0);
    assert_eq!(
        dispatches(&renderer),
        before,
        "no probe-term draw, no dispatch"
    );

    // Off the main thread: the set holds the probes before it publishes,
    // and the publish swaps them in with the set.
    let id = world_only.build_off_main(&mut renderer);
    let set = renderer.level_set(id).expect("the built set is resident");
    assert!(set.fluid_surfaces.is_none());
    assert_eq!(
        set.reflection_probes
            .as_ref()
            .map(ReflectionProbeResources::residency_report),
        Some(oracle.clone()),
        "the set build meters what the oracle does"
    );
    renderer.publish_level_set(id, PreviousLevelSet::Retire);
    assert_eq!(report(&renderer), oracle);
    eprintln!("[world-only level: {oracle:?}");
}

// A level with neither a
// probe-binding id 54 nor fluid allocates no probe resource; a fluid level
// without probes binds the fluid install's dummies, which are not probes.
#[test]
fn a_level_without_bound_probes_allocates_no_probe_resource() {
    let test = "a_level_without_bound_probes_allocates_no_probe_resource";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, FRAME, FRAME) else {
        return;
    };
    assert_eq!(report(&renderer), ReflectionProbeResidencyReport::EMPTY);
    for (case, volumes, probes) in [
        ("neither", Vec::new(), None),
        (
            "a section binding no face",
            Vec::new(),
            Some(section(2, &[], &[])),
        ),
        ("fluid without probes", vec![pool(0, 0.0, &POOL_X)], None),
    ] {
        renderer.install_empty_level_for_test();
        renderer.install_fluid_surfaces(&volumes, probes.as_ref());
        assert!(renderer.reflection_probes().is_none(), "{case}");
        assert_eq!(
            report(&renderer),
            ReflectionProbeResidencyReport::EMPTY,
            "{case}"
        );
        let fluid = renderer.fluid_test();
        let expected_layers = (!volumes.is_empty()).then_some(1);
        assert_eq!(fluid.probe_array_layers(), expected_layers, "{case}");
    }
}

// Resource half: an unload returns the probe rows to
// zero, and a level change, on either build path, leaves only the new
// level's probes bound and metered.
#[test]
fn a_level_change_replaces_the_probes_and_an_unload_returns_them_to_zero() {
    let test = "a_level_change_replaces_the_probes_and_an_unload_returns_them_to_zero";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, FRAME, FRAME) else {
        return;
    };
    let a_probes = section(3, &[(0, 0, 0)], &[(2, 1)]);
    let a = level(vec![pool(0, 0.0, &POOL_X)], a_probes.clone());
    let b_probes = section(1, &[], &[(0, 0)]);
    let b = level(Vec::new(), b_probes.clone());

    a.install(&mut renderer);
    assert_meters(&report(&renderer), &a_probes);
    renderer.set_fluid_surface_draws(&[look_draw(0, mirror())]);
    let before = dispatches(&renderer);
    frame_at(&mut renderer, base_view(), 1.0);
    assert_eq!(dispatches(&renderer), before + 1, "A's reflecting water");

    renderer.release_level_resources();
    assert_eq!(
        report(&renderer),
        ReflectionProbeResidencyReport::EMPTY,
        "unload"
    );
    assert!(renderer.reflection_probes().is_none());

    b.install(&mut renderer);
    let b_report = report(&renderer);
    assert_meters(&b_report, &b_probes);
    assert_eq!(
        renderer.reflection_probes().map(|probes| {
            probes
                .class(ReflectionProbeClass::World)
                .array_size()
                .depth_or_array_layers
        }),
        Some(1),
        "B's one probe, none of A's three"
    );

    // A level change with no unload between: the oracle retires B's set.
    a.install(&mut renderer);
    assert_meters(&report(&renderer), &a_probes);

    // Off the main thread: B builds beside A, which stays metered until the
    // publish swaps B's set in.
    let mut pending = b.begin_off_main(&mut renderer);
    let id = take(&mut renderer, &mut pending);
    assert_meters(&report(&renderer), &a_probes);
    renderer.publish_level_set(id, PreviousLevelSet::Retire);
    assert_eq!(report(&renderer), b_report);
    renderer.release_level_resources();
    assert_eq!(report(&renderer), ReflectionProbeResidencyReport::EMPTY);
}
