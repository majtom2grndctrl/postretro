//! The level's reflection probe records: which sections build them, that a
//! level without fluid holds them, what the memory ledger meters, and that a
//! level change and an unload leave only the installed level's probes.
//! See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §7.3a

use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_level_format::level_load_cost::{LevelLoad, LoadTerm, price_level_load};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_NO_TILE, ReflectionProbeClass, ReflectionProbeClassTiles,
    ReflectionProbeWorldBinding, reflection_probe_colour_chain_bytes,
    reflection_probe_zero_distances,
};
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_SUMS_BYTES, FLUID_PROBE_TABLE_BYTES, world_probe_sums_bytes,
    world_probe_table_bytes,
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
use crate::render::level_load_price_tests::no_assets;
use crate::render::level_resource_set::PreviousLevelSet;
use crate::render::reflection_probe_residency::{
    REFLECTION_PROBE_COLOUR, REFLECTION_PROBE_DISTANCE, REFLECTION_PROBE_SHARE_TABLE,
    REFLECTION_PROBE_SLOT_MAP, REFLECTION_PROBE_SUMS, REFLECTION_PROBE_WORLD_COLOUR,
    REFLECTION_PROBE_WORLD_DISTANCE, REFLECTION_PROBE_WORLD_SHARE_TABLE,
    REFLECTION_PROBE_WORLD_SLOT_MAP, REFLECTION_PROBE_WORLD_SUMS, ReflectionProbeResidencyReport,
};
use postretro_render_cpu::reflection_probe_pool::PROBE_SLOT_ENTRY_BYTES;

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

/// The bytes the ledger must meter for `section` installed all-resident,
/// per pool (water, then world-face): the colour chain of every slot (one
/// tile per water layer; four per world layer, a 2×2 grid, so a part-filled
/// world layer meters four tiles) and one distance tile per tile place, or a
/// pool's 1×1 dummies (an `Rgba16Float` and an `R16Float` texel) when it
/// holds no tile; its table (water at the ceiling, world at its slots), its
/// sums (likewise) and its map, a `u32` per level probe.
fn expected_rows(section: &ReflectionProbesSection) -> [(&'static str, u64); 10] {
    let pool = |class: ReflectionProbeClass, places_per_slot: fn(usize) -> usize| {
        let tiles = section.class_tiles(class);
        let count = section.tile_count(class);
        if count > 0 {
            let places = places_per_slot(count) as u64;
            (
                places * (tiles.colour.len() / count) as u64,
                places * (tiles.distances.len() / count) as u64,
            )
        } else {
            (8, 2)
        }
    };
    let (water_colour, water_distance) = pool(ReflectionProbeClass::Water, |slots| slots);
    let (world_colour, world_distance) =
        pool(ReflectionProbeClass::World, |slots| slots.div_ceil(4) * 4);
    let world_slots = section.tile_count(ReflectionProbeClass::World);
    let map = (section.probes.len().max(1) * PROBE_SLOT_ENTRY_BYTES) as u64;
    [
        (REFLECTION_PROBE_COLOUR, water_colour),
        (REFLECTION_PROBE_DISTANCE, water_distance),
        (REFLECTION_PROBE_SHARE_TABLE, FLUID_PROBE_TABLE_BYTES as u64),
        (REFLECTION_PROBE_SUMS, FLUID_PROBE_SUMS_BYTES as u64),
        (REFLECTION_PROBE_SLOT_MAP, map),
        (REFLECTION_PROBE_WORLD_COLOUR, world_colour),
        (REFLECTION_PROBE_WORLD_DISTANCE, world_distance),
        (
            REFLECTION_PROBE_WORLD_SHARE_TABLE,
            world_probe_table_bytes(world_slots) as u64,
        ),
        (
            REFLECTION_PROBE_WORLD_SUMS,
            world_probe_sums_bytes(world_slots) as u64,
        ),
        (REFLECTION_PROBE_WORLD_SLOT_MAP, map),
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
    assert_eq!(report.total_bytes, priced(section), "the price of the load");
}

/// What `level-format` prices `section` at.
fn priced(section: &ReflectionProbesSection) -> u64 {
    let mut assets = no_assets();
    price_level_load(
        &LevelLoad {
            reflection_probes: Some(section),
            ..LevelLoad::default()
        },
        &mut assets,
    )
    .bytes(LoadTerm::ReflectionProbes)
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
    // Tiles no pool can install leave the records readable: the level
    // builds its pools (that class's empty) and the faces draw as unbound.
    let mut torn = world_only.clone();
    torn.world.colour.pop();
    assert!(level_probe_section(Some(&torn)).is_some());
    let mut unreadable = world_only.clone();
    unreadable.probes[1].world_tile = 5;
    assert!(
        level_probe_section(Some(&unreadable)).is_none(),
        "unreadable records allocate nothing"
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
    assert_eq!(
        (
            world.array_size().width,
            world.array_size().depth_or_array_layers
        ),
        (2 * PROBE_TILE, 1),
        "three world slots in one 2×2 layer"
    );
    assert_eq!(world.arrays()[0].mip_level_count(), 2);
    assert_eq!(world.slots().slot_count(), 3);
    assert_eq!(world.slots().resident(), 3);
    let water = installed.class(ReflectionProbeClass::Water);
    assert_eq!(
        (
            water.array_size().width,
            water.array_size().depth_or_array_layers
        ),
        (1, 1),
        "no water tile: the water class binds its 1×1 dummy"
    );
    // `COPY_SRC` aside: test builds alone add it, to read the rows back.
    assert_eq!(
        installed.class(ReflectionProbeClass::Water).buffers()[0].usage()
            - wgpu::BufferUsages::COPY_SRC,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        "the water table: the fluid uniform, the sums pass's storage, a row per install"
    );
    assert_eq!(
        installed.class(ReflectionProbeClass::World).buffers()[0].usage()
            - wgpu::BufferUsages::COPY_SRC,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        "the world table: storage sized to the pool, a row per install"
    );
    assert_eq!(
        installed
            .sums_dispatches()
            .map(|(_, count)| count)
            .collect::<Vec<_>>(),
        [3],
        "the sums pass would evaluate the world pool's three slots, and no water pool"
    );
    let oracle = report(&renderer);
    assert_meters(&oracle, &probes);
    assert_eq!(
        oracle.bytes(REFLECTION_PROBE_WORLD_COLOUR),
        Some(4 * (8 * 8 + 4 * 4) * 8),
        "both colour mips of one 2×2 layer of world-face tiles"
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
                .slots()
                .slot_count()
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

// The interim over-ceiling rule, for a level that cannot stream: a
// class past its ceiling warns once naming the class and its count, and its
// pool holds the first `ceiling` probes of the class in record order; the
// rest stay non-resident and draw as unbound.
#[test]
fn a_class_past_its_ceiling_warns_once_and_installs_the_first_ceiling_probes() {
    use postretro_level_format::reflection_probes::WATER_PROBE_CEILING;
    let count = WATER_PROBE_CEILING as u32 + 1;
    let fluid: Vec<(u32, u32, u32)> = (0..count).map(|probe| (0, probe, probe)).collect();
    let section = section(count, &fluid, &[]);
    let logs = postretro_test_log_capture::LogCapture::start();
    let plan = class_plan(&section, ReflectionProbeClass::Water);
    assert_eq!(plan.slots, WATER_PROBE_CEILING);
    assert_eq!(
        plan.installs,
        (0..WATER_PROBE_CEILING as u32).collect::<Vec<_>>(),
        "the first ceiling probes in record order"
    );
    assert_eq!(plan.past_ceiling, Some(count as usize));
    logs.assert_logged_once(
        log::Level::Warn,
        &format!("{count} water probes pass the {WATER_PROBE_CEILING} water ceiling"),
    );
    let world = class_plan(&section, ReflectionProbeClass::World);
    assert_eq!((world.slots, world.past_ceiling), (0, None));
}

// A stream pool allocates the colour and distance bytes the Build
// Summary reports (level-format `probe_pool_tile_bytes`), at a world slot
// count off a multiple of four, whose last 2×2 layer is allocated whole.
// Records only: a streamed level's section holds no tile byte.
#[test]
fn a_stream_pool_allocates_the_tile_bytes_the_build_summary_reports() {
    use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
    use postretro_level_format::reflection_probes::{
        REFLECTION_PROBE_WORLD_FIRST_MIP, ReflectionProbeFluidBinding, probe_pool_tile_bytes,
        reflection_probe_full_colour_mip_count, stream_pool_slots,
    };
    use postretro_level_loader::ReflectionProbeStreamingMode;
    let test = "a_stream_pool_allocates_the_tile_bytes_the_build_summary_reports";
    let Some(renderer) = offscreen_renderer_or_skip(test, FRAME, FRAME) else {
        return;
    };
    const AUTHORED: u32 = 128;
    let world_edge = AUTHORED >> REFLECTION_PROBE_WORLD_FIRST_MIP;
    // Three water probes, then six world probes; bounds of 2 and 4.
    let (water, world) = (3u32, 6u32);
    let mut section = probe_section(
        (0..water + world).map(|index| probe(index, &[])).collect(),
        &(0..water)
            .map(|probe| (0, probe, probe))
            .collect::<Vec<_>>(),
    );
    for (index, record) in (0u32..).zip(section.probes.iter_mut()) {
        (record.water_tile, record.world_tile) = if index < water {
            (index, REFLECTION_PROBE_NO_TILE)
        } else {
            (REFLECTION_PROBE_NO_TILE, index - water)
        };
    }
    section.fluid_bindings = (0..water)
        .map(|probe| ReflectionProbeFluidBinding {
            volume: 0,
            face: probe,
            probe,
        })
        .collect();
    section.world_bindings = (water..water + world)
        .map(|probe| ReflectionProbeWorldBinding { face: probe, probe })
        .collect();
    section.atlas_format = IRRADIANCE_FORMAT_BC6H;
    section.water = ReflectionProbeClassTiles {
        tile_dimension: AUTHORED,
        colour_mip_count: 1,
        ..ReflectionProbeClassTiles::EMPTY
    };
    section.world = ReflectionProbeClassTiles {
        tile_dimension: world_edge,
        colour_mip_count: reflection_probe_full_colour_mip_count(world_edge),
        ..ReflectionProbeClassTiles::EMPTY
    };
    (section.water_pool_bound, section.world_pool_bound) = (2, 4);
    let slots = |class, bound| {
        stream_pool_slots(
            bound,
            postretro_render_cpu::reflection_probe_pool::class_ceiling(class),
            section.tile_count(class),
        )
    };
    let (water_slots, world_slots) = (
        slots(ReflectionProbeClass::Water, 2),
        slots(ReflectionProbeClass::World, 4),
    );
    assert_eq!((water_slots, world_slots), (3, 5));

    let pools = renderer
        .full()
        .reflection_probe_sums
        .level_layout()
        .build(
            &renderer.device,
            renderer.queue.raw(),
            Some(&section),
            ReflectionProbeStreamingMode::Stream,
        )
        .expect("the section builds pools");
    assert!(pools.is_streamed());
    assert_eq!(
        pools
            .class(ReflectionProbeClass::World)
            .slots()
            .slot_count(),
        world_slots
    );
    let report = pools.residency_report();
    let allocated = |colour, distance| {
        report.bytes(colour).expect("colour row") + report.bytes(distance).expect("distance row")
    };
    assert_eq!(
        allocated(
            REFLECTION_PROBE_WORLD_COLOUR,
            REFLECTION_PROBE_WORLD_DISTANCE
        ),
        probe_pool_tile_bytes(ReflectionProbeClass::World, world_slots, AUTHORED) as u64,
        "five world slots allocate two whole 2×2 layers, as the Build Summary reports"
    );
    assert_eq!(
        allocated(REFLECTION_PROBE_COLOUR, REFLECTION_PROBE_DISTANCE),
        probe_pool_tile_bytes(ReflectionProbeClass::Water, water_slots, AUTHORED) as u64
    );
    // Its relation is empty, which alone would mean an all-resident level; the
    // bounds say otherwise.
    assert_eq!(
        report.total_bytes,
        priced(&section),
        "the price of the load"
    );
}
