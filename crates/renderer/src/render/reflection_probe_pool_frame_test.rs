//! Adapter-backed gates for the slot-indexed reflection probe pools, over a
//! glossy room whose floor and wall probes are mixed (each also holds a water
//! tile) and whose floor probe binds a pool of water: probes moved to other
//! slots in both pools draw pixel-identical at 128² and 512² captures; an
//! evicted probe draws exactly as an unbound face on water, a glossy wall and
//! a glossy floor with its screen-space layer; the sums cover exactly the
//! resident slots and a light switch shows on the next frame; and the
//! level-id streams are written once at install, never by an install or
//! eviction.
//! See: context/lib/rendering_pipeline.md §7.3a (Glossy world faces, Live lighting)

use glam::Vec3;
use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LOBE_COUNT, REFLECTION_PROBE_WORLD_FIRST_MIP, ReflectionProbeClass,
    ReflectionProbeClassTiles, ReflectionProbeFluidBinding, ReflectionProbesSection,
    reflection_probe_full_colour_mip_count, reflection_probe_zero_distances,
};
use postretro_render_cpu::fluid_surface::FluidSurfaceLook;
use postretro_render_cpu::fluid_surface::reflection::volume_has_bound_face;
use postretro_render_cpu::reflection_probe_pool::{ProbeInstallMode, ProbeSlotEntry, ProbeSlotMap};

use super::Renderer;
use super::fluid_reflection_frame_test_fixtures::{View, mirror, pool, read_scene};
use super::fluid_reflection_sums_frame_test_fixtures::{descriptor_record, frame_at, probe_colour};
use super::fluid_surface_frame_test::look_draw;
use super::glossy_overlay_frame_test_fixtures::renderer;
use super::glossy_overlay_room_frame_test_fixtures::{
    Face, Room, RoomMaterial, flat, room_floor_view, room_view, set_room_material, stored,
};
use super::gpu_create::gpu_creation_counts;

/// The frames' animation clock.
const T: f32 = 1.0;
/// A sums prefill no resident slot's sums can equal.
const POISON: f32 = 1.0e6;
/// The sums' relative tolerance against the CPU reference.
const SUMS_TOLERANCE: f32 = 1.0e-4;

use ProbeInstallMode::Settled;
use ReflectionProbeClass::{Water, World};

fn floor_colour(d: Vec3, mip: u32) -> Vec3 {
    Vec3::new(0.2 + 0.15 * d.x, 0.35 + 0.1 * d.y, 0.25 + 0.15 * d.z) * (1.0 - 0.03 * mip as f32)
}

fn wall_colour(d: Vec3, mip: u32) -> Vec3 {
    Vec3::new(0.4 + 0.2 * d.z, 0.2 + 0.1 * d.x, 0.3 - 0.1 * d.y) * (1.0 - 0.03 * mip as f32)
}

fn ceiling_colour(d: Vec3, mip: u32) -> Vec3 {
    Vec3::new(0.25 - 0.1 * d.y, 0.3 + 0.15 * d.z, 0.4 + 0.2 * d.x) * (1.0 - 0.03 * mip as f32)
}

/// Rough enough that a face blends two colour mips.
pub(super) const SOFT: RoomMaterial = RoomMaterial {
    slot: |_, _| [255, 127, 150, 255],
    ..RoomMaterial::WHITE_SHARP
};

/// The room, its id 54 and its water.
#[derive(Clone)]
pub(super) struct Scene {
    pub(super) room: Room,
    pub(super) section: ReflectionProbesSection,
    volumes: Vec<EnvironmentVolumeRecord>,
}

impl Scene {
    /// The room of an `authored`-edge capture: each face's probe stores
    /// lights of a two-light roster; the floor's and wall's probes also hold
    /// a water tile at the authored edge, and the floor's binds the face of a
    /// pool over the room's middle.
    pub(super) fn mixed(authored: u32) -> Self {
        let first = REFLECTION_PROBE_WORLD_FIRST_MIP;
        let mut room = Room::new([floor_colour, wall_colour, ceiling_colour]);
        room.tile = authored >> first;
        room.mips = reflection_probe_full_colour_mip_count(authored) - first;
        room.roster = vec![flat([1.0; 3], true), flat([0.8, 0.6, 0.4], true)];
        room.lights = [
            vec![stored(0, [1.0; 3], [0.3, 0.2, 0.2, 0.2, 0.2, 0.1])],
            vec![stored(1, [0.8, 0.6, 0.4], [0.2, 0.3, 0.1, 0.25, 0.15, 0.2])],
            vec![
                stored(0, [1.0; 3], [0.1, 0.2, 0.3, 0.1, 0.2, 0.3]),
                stored(1, [0.8, 0.6, 0.4], [0.2; 6]),
            ],
        ];
        let mut section = room.section();
        for (tile, probe) in section.probes.iter_mut().take(2).enumerate() {
            probe.water_tile = tile as u32;
        }
        section.water = ReflectionProbeClassTiles {
            tile_dimension: authored,
            colour_mip_count: 1,
            colour: (0..2)
                .flat_map(|index| {
                    let [r, g, b] = probe_colour(index).map(f32_to_f16_bits);
                    let texel: Vec<u8> = [r, g, b, 0x3C00]
                        .into_iter()
                        .flat_map(u16::to_le_bytes)
                        .collect();
                    texel.repeat((authored * authored) as usize)
                })
                .collect(),
            distances: reflection_probe_zero_distances(2, authored),
        };
        section.fluid_bindings = vec![ReflectionProbeFluidBinding {
            volume: 0,
            face: 0,
            probe: 0,
        }];
        Self {
            room,
            section,
            volumes: vec![pool(0, 0.3, &[-1.0, 1.0])],
        }
    }

    /// The same scene with face `face`'s world binding removed.
    pub(super) fn without_world_binding(&self, face: Face) -> Self {
        let mut scene = self.clone();
        scene
            .section
            .world_bindings
            .retain(|binding| binding.face != face.index() as u32);
        scene
    }

    /// The same scene with the pool's face bound to no probe.
    fn without_water_binding(&self) -> Self {
        let mut scene = self.clone();
        scene.section.fluid_bindings.clear();
        scene
    }

    /// The pool's look as the app resolves it: reflecting where id 54 binds
    /// the volume's face, which reads bindings alone.
    fn look(&self) -> FluidSurfaceLook {
        FluidSurfaceLook {
            has_bound_face: volume_has_bound_face(Some(&self.section), 0),
            ..mirror()
        }
    }

    /// Install on the main thread: the room's geometry and roster, then its
    /// probes and water, `material` on every face, the pool drawn.
    pub(super) fn install(&self, renderer: &mut Renderer, material: &RoomMaterial) {
        self.install_in(
            renderer,
            material,
            postretro_level_loader::ReflectionProbeStreamingMode::AllResident,
        );
    }

    /// [`Self::install`] with the level's resolved probe residency: `Stream`
    /// builds the pools at their streamed size and installs nothing.
    pub(super) fn install_in(
        &self,
        renderer: &mut Renderer,
        material: &RoomMaterial,
        mode: postretro_level_loader::ReflectionProbeStreamingMode,
    ) {
        let sh = self.room.sh();
        self.room.with_geometry(&self.section, &sh, |geometry| {
            renderer
                .install_level_geometry(geometry, Default::default())
                .expect("level resources install");
        });
        renderer.install_fluid_surfaces_in_mode(&self.volumes, Some(&self.section), mode);
        set_room_material(renderer, material);
        renderer.set_fluid_surface_draws(&[look_draw(0, self.look())]);
    }

    /// Evict then install probes in `class`'s pool, as the drain will,
    /// installs settled.
    fn reside(
        &self,
        renderer: &mut Renderer,
        class: ReflectionProbeClass,
        evict: &[u32],
        install: &[u32],
    ) {
        self.reside_as(renderer, class, evict, install, Settled);
    }

    /// [`Self::reside`] with the installs' fade start `mode`.
    pub(super) fn reside_as(
        &self,
        renderer: &mut Renderer,
        class: ReflectionProbeClass,
        evict: &[u32],
        install: &[u32],
        mode: ProbeInstallMode,
    ) {
        let batch = renderer.reside_reflection_probes(&self.section, class, evict, install, mode);
        assert!(batch.refused.is_empty(), "{class}: {:?}", batch.refused);
    }
}

/// A frame's presented bytes and its HDR scene colour.
pub(super) struct Frame {
    pub(super) pixels: Vec<u8>,
    pub(super) scene: Vec<Vec3>,
}

pub(super) fn frame(renderer: &mut Renderer, view: View) -> Frame {
    frame_at_time(renderer, view, T)
}

/// A frame drawn at scene clock `time`.
pub(super) fn frame_at_time(renderer: &mut Renderer, view: View, time: f32) -> Frame {
    let pixels = frame_at(renderer, view, time);
    Frame {
        pixels,
        scene: read_scene(renderer).colour,
    }
}

pub(super) fn differing(a: &Frame, b: &Frame) -> usize {
    a.scene.iter().zip(&b.scene).filter(|(a, b)| a != b).count()
}

pub(super) fn assert_identical(a: &Frame, b: &Frame, case: &str) {
    assert_eq!(differing(a, b), 0, "{case}: HDR scene pixels differ");
    assert!(a.pixels == b.pixels, "{case}: presented frames differ");
}

pub(super) fn slots(renderer: &Renderer, class: ReflectionProbeClass) -> ProbeSlotMap {
    renderer
        .reflection_probes()
        .expect("the level's probes install")
        .class(class)
        .slots()
        .clone()
}

/// `buffer`'s bytes as the GPU holds them.
pub(super) fn read_buffer(renderer: &Renderer, buffer: &wgpu::Buffer) -> Vec<u8> {
    let size = buffer.size();
    let staging = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Probe pool proof readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = renderer
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Probe pool proof readback"),
        });
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    renderer
        .queue
        .submit_unbatched([encoder.finish()], "probe pool proof readback");
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        tx.send(result).ok();
    });
    renderer
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    rx.recv().expect("map callback").expect("map");
    let bytes = slice.get_mapped_range().expect("mapped").to_vec();
    staging.unmap();
    bytes
}

/// `class`'s pool buffer `index` (table, sums, map).
pub(super) fn pool_buffer(
    renderer: &Renderer,
    class: ReflectionProbeClass,
    index: usize,
) -> wgpu::Buffer {
    wgpu::Buffer::clone(
        renderer
            .reflection_probes()
            .expect("the level's probes install")
            .class(class)
            .buffers()[index],
    )
}

/// `class`'s sums, one `[f32; 4]` per lobe per slot.
fn read_pool_sums(renderer: &Renderer, class: ReflectionProbeClass) -> Vec<[f32; 4]> {
    read_buffer(renderer, &pool_buffer(renderer, class, 1))
        .as_chunks::<16>()
        .0
        .iter()
        .map(|lobe| {
            [0, 1, 2, 3].map(|c| f32::from_le_bytes(lobe[4 * c..4 * c + 4].try_into().unwrap()))
        })
        .collect()
}

fn prefill_pool_sums(renderer: &Renderer, class: ReflectionProbeClass, value: f32) {
    let buffer = pool_buffer(renderer, class, 1);
    let bytes: Vec<u8> = std::iter::repeat_n(value.to_le_bytes(), buffer.size() as usize / 4)
        .flatten()
        .collect();
    renderer.queue.raw().write_buffer(&buffer, 0, &bytes);
}

/// Assert `class`'s sums hold, at each resident slot, its holder's CPU sums
/// over `roster` and, at each free slot, `free` (the prefill) untouched.
/// Returns the worst relative deviation.
fn assert_sums_by_slot(
    renderer: &Renderer,
    scene: &Scene,
    class: ReflectionProbeClass,
    roster: &[postretro_level_format::sh_volume::AnimationDescriptor],
    free: Option<f32>,
) -> f32 {
    let gpu = read_pool_sums(renderer, class);
    let map = slots(renderer, class);
    let expected = scene.room.cpu_sums(roster, T);
    let mut worst = 0.0f32;
    for slot in 0..map.slot_count() as u32 {
        let lobes =
            &gpu[slot as usize * REFLECTION_PROBE_LOBE_COUNT..][..REFLECTION_PROBE_LOBE_COUNT];
        match map.holder(slot) {
            Some(probe) => {
                for (lobe, (got, want)) in lobes.iter().zip(&expected[probe as usize]).enumerate() {
                    for channel in 0..3 {
                        let deviation =
                            (got[channel] - want[channel]).abs() / want[channel].abs().max(1.0);
                        assert!(
                            deviation <= SUMS_TOLERANCE,
                            "{class} slot {slot} (probe {probe}) lobe {lobe}: {got:?} vs {want}"
                        );
                        worst = worst.max(deviation);
                    }
                }
            }
            None => {
                if let Some(value) = free {
                    assert!(
                        lobes.iter().flatten().all(|&lane| lane == value),
                        "{class} free slot {slot} was written: {lobes:?}"
                    );
                }
            }
        }
    }
    worst
}

/// Assert `class`'s map buffer holds exactly the CPU slot map's entries.
fn assert_map_matches(renderer: &Renderer, class: ReflectionProbeClass) {
    let bytes = read_buffer(renderer, &pool_buffer(renderer, class, 2));
    let gpu: &[ProbeSlotEntry] = bytemuck::cast_slice(&bytes);
    let map = slots(renderer, class);
    assert_eq!(&gpu[..map.entries().len()], map.entries(), "{class} map");
}

// AC 16 (reflection-probe-streaming): at a 128² and a 512² capture, every
// probe moved to another slot (world probes reversed and rotated, the mixed
// floor probe to the other water slot) draws the frame bit for bit, through
// both views, the floor's screen-space layer included. The map on the GPU
// holds what the CPU plan wrote.
#[test]
fn probes_moved_to_other_slots_draw_pixel_identical_at_128_and_512() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    for authored in [128, 512] {
        let scene = Scene::mixed(authored);
        scene.install(&mut renderer, &SOFT);
        assert_eq!(slots(&renderer, Water).slot_of(0), Some(0));
        let before = [room_view(), room_floor_view()].map(|view| frame(&mut renderer, view));

        scene.reside(&mut renderer, World, &[0, 1, 2], &[2, 0, 1]);
        scene.reside(&mut renderer, Water, &[0, 1], &[1, 0]);
        assert_eq!(slots(&renderer, World).slot_of(0), Some(1));
        assert_eq!(slots(&renderer, World).slot_of(2), Some(0));
        assert_eq!(
            slots(&renderer, Water).slot_of(0),
            Some(1),
            "the mixed probe moved"
        );
        for class in [Water, World] {
            assert_map_matches(&renderer, class);
        }
        for (view, before) in [room_view(), room_floor_view()].into_iter().zip(&before) {
            let after = frame(&mut renderer, view);
            assert_identical(before, &after, &format!("{authored}² after slot reuse"));
        }
        eprintln!("[probe pools] {authored}²: identical after slot reuse in both pools");
    }
}

// AC 17: an evicted probe draws exactly as a face its id 54 does not bind:
// the pool's water, the glossy wall, and the glossy floor with its
// screen-space layer (the floor view). Each eviction is visible (the frame
// moves from the resident one), so the comparison is not vacuous.
#[test]
fn an_evicted_probe_draws_exactly_as_an_unbound_face() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    let cases = [
        (
            "water",
            Water,
            0,
            scene.without_water_binding(),
            room_view(),
        ),
        (
            "glossy wall",
            World,
            Face::Wall.index() as u32,
            scene.without_world_binding(Face::Wall),
            room_view(),
        ),
        (
            "glossy floor with its screen-space layer",
            World,
            Face::Floor.index() as u32,
            scene.without_world_binding(Face::Floor),
            room_floor_view(),
        ),
    ];
    for (case, class, probe, unbound, view) in cases {
        scene.install(&mut renderer, &SOFT);
        let resident = frame(&mut renderer, view);
        scene.reside(&mut renderer, class, &[probe], &[]);
        assert_eq!(slots(&renderer, class).slot_of(probe), None);
        let evicted = frame(&mut renderer, view);
        unbound.install(&mut renderer, &SOFT);
        let unbound = frame(&mut renderer, view);
        assert_identical(&evicted, &unbound, case);
        let moved = differing(&resident, &evicted);
        assert!(moved > 0, "{case}: the eviction changed nothing");
        eprintln!("[probe pools] evicted {case} = unbound ({moved} pixels lost the probe)");
    }
}

// AC 24: every dispatching frame the sums pass covers each pool's slots,
// writing every resident slot's sums and none for a free slot; its work
// follows the pools' slot counts. After a slot is reused, a scripted light
// switch shows in that frame's sums and pixels.
#[test]
fn the_sums_cover_exactly_the_resident_slots_and_a_light_switch_shows_on_the_next_frame() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    scene.install(&mut renderer, &SOFT);
    let mut roster = scene.room.roster.clone();
    frame(&mut renderer, room_view());

    // Free the world slot of the ceiling's probe and the water slot of the
    // wall's; poison both pools' sums.
    scene.reside(&mut renderer, World, &[2], &[]);
    scene.reside(&mut renderer, Water, &[1], &[]);
    for class in [Water, World] {
        prefill_pool_sums(&renderer, class, POISON);
    }
    let pass = &renderer.full().reflection_probe_sums;
    let (dispatches, covered) = (pass.dispatches(), pass.dispatched_slots());
    frame(&mut renderer, room_view());
    let pass = &renderer.full().reflection_probe_sums;
    assert_eq!(pass.dispatches(), dispatches + 1, "one sums pass a frame");
    assert_eq!(
        pass.dispatched_slots() - covered,
        2 + 3,
        "both pools' slots, resident or free, and nothing past them"
    );
    for class in [Water, World] {
        assert_sums_by_slot(&renderer, &scene, class, &roster, Some(POISON));
    }

    // Reuse the freed slots, the ceiling's probe back in, then switch a
    // light: the next frame's sums and pixels carry it.
    scene.reside(&mut renderer, World, &[], &[2]);
    scene.reside(&mut renderer, Water, &[], &[1]);
    let lit = frame(&mut renderer, room_view());
    let lit_worst =
        [Water, World].map(|class| assert_sums_by_slot(&renderer, &scene, class, &roster, None));
    roster[0] = flat([1.0; 3], false);
    renderer.write_animated_compose_descriptor(0, &descriptor_record(&roster[0]));
    let switched = frame(&mut renderer, room_view());
    let switched_worst =
        [Water, World].map(|class| assert_sums_by_slot(&renderer, &scene, class, &roster, None));
    let moved = differing(&lit, &switched);
    assert!(moved > 0, "the switched light shows on the frame");
    eprintln!(
        "[probe pools] sums worst deviation (water, world) {lit_worst:?} then {switched_worst:?}; \
         the switch moved {moved} pixels"
    );
}

// AC 25: the fluid mesh's probe ids and the overlay's world probe stream are
// written once at install (vertex-only buffers, no `COPY_DST`) and stay the
// same buffers through installs, evictions and frames; an install or
// eviction creates no GPU object.
#[test]
fn the_level_id_streams_are_written_once_and_never_by_an_install_or_eviction() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    scene.install(&mut renderer, &SOFT);
    let streams = |renderer: &Renderer| -> [wgpu::Buffer; 2] {
        [
            wgpu::Buffer::clone(
                renderer
                    .fluid_surfaces()
                    .expect("the pool installs")
                    .probe_index_buffer(),
            ),
            wgpu::Buffer::clone(
                renderer
                    .level()
                    .glossy
                    .as_ref()
                    .expect("the room binds world faces")
                    .world_probes(),
            ),
        ]
    };
    let before = streams(&renderer);
    for stream in &before {
        assert_eq!(
            stream.usage(),
            wgpu::BufferUsages::VERTEX,
            "a stream no install can write"
        );
    }
    frame(&mut renderer, room_view());
    let created = gpu_creation_counts();
    scene.reside(&mut renderer, World, &[0, 1, 2], &[1, 2, 0]);
    scene.reside(&mut renderer, Water, &[0], &[]);
    scene.reside(&mut renderer, Water, &[], &[0]);
    let new = gpu_creation_counts().since(created);
    assert_eq!(
        (new.buffers, new.textures, new.bind_groups),
        (0, 0, 0),
        "installs and evictions write into the pools; they create nothing"
    );
    frame(&mut renderer, room_view());
    assert_eq!(streams(&renderer), before, "the same streams");
}
