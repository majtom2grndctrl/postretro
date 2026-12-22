//! The probe pools' wgpu-free halves: slot choice, the map entry encoding and
//! its resolve, the ordering of one batch's writes against every submission
//! split, the world pool's 2×2 placement and snapped tap, and the
//! all-resident plan.
//! See: context/lib/resource_management.md §5.3

use glam::Vec2;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_WORLD_FIRST_MIP, ReflectionProbeClass,
    ReflectionProbeLightShare, ReflectionProbeRecord, ReflectionProbesSection, WATER_PROBE_CEILING,
    WORLD_PROBE_CEILING, reflection_probe_full_colour_mip_count,
};

use super::*;
use crate::fluid_surface::reflection::FLUID_REFLECTION_NO_PROBE;
use ProbeInstallMode::Settled;

/// The `SetEntry` a settled install of `probe` into `slot` writes.
fn set_entry(probe: u32, slot: u32) -> ProbePoolWrite {
    ProbePoolWrite::SetEntry {
        probe,
        entry: ProbeSlotEntry::resident(slot, PROBE_INSTALL_SETTLED_TIME),
    }
}

/// What the GPU holds after some prefix of a batch's writes: each slot's
/// tiles and row, by the probe written there, and the map.
#[derive(Clone)]
pub(super) struct Gpu {
    tiles: Vec<Option<u32>>,
    pub(super) rows: Vec<Option<u32>>,
    pub(super) map: Vec<ProbeSlotEntry>,
}

impl Gpu {
    pub(super) fn new(probes: usize, slots: usize) -> Self {
        Self {
            tiles: vec![None; slots],
            rows: vec![None; slots],
            map: vec![ProbeSlotEntry::NON_RESIDENT; probes],
        }
    }

    pub(super) fn apply(&mut self, write: ProbePoolWrite) {
        match write {
            ProbePoolWrite::ClearEntry { probe } => {
                self.map[probe as usize] = ProbeSlotEntry::NON_RESIDENT
            }
            ProbePoolWrite::FreeRow { slot } => self.rows[slot as usize] = None,
            ProbePoolWrite::Tiles { probe, slot } => self.tiles[slot as usize] = Some(probe),
            ProbePoolWrite::Row { probe, slot } => self.rows[slot as usize] = Some(probe),
            ProbePoolWrite::SetEntry { probe, entry } => self.map[probe as usize] = entry,
        }
    }

    /// Whether a frame reading this state samples, for every probe a reader
    /// resolves, the tiles and row of that same probe: no entry names a slot
    /// holding another probe's data.
    pub(super) fn consistent(&self) -> Result<(), String> {
        for probe in 0..self.map.len() as u32 {
            let slot = resolve_probe_slot(&self.map, probe);
            if slot == FLUID_REFLECTION_NO_PROBE {
                continue;
            }
            let (tiles, row) = (self.tiles[slot as usize], self.rows[slot as usize]);
            if tiles != Some(probe) || row != Some(probe) {
                return Err(format!(
                    "probe {probe}'s entry names slot {slot}, which holds tiles {tiles:?} and \
                     row {row:?}"
                ));
            }
        }
        Ok(())
    }
}

/// Apply `batch` to `gpu`, checking the state after every write: a
/// submission boundary, and a frame, may fall after any of them.
fn apply_checked(gpu: &mut Gpu, batch: &ProbePoolBatch) {
    gpu.consistent().expect("consistent before the batch");
    for (index, &write) in batch.writes.iter().enumerate() {
        gpu.apply(write);
        if let Err(error) = gpu.consistent() {
            panic!(
                "after write {index} ({write:?}) of {:?}: {error}",
                batch.writes
            );
        }
    }
}

// An install takes the lowest free slot, whatever the probe; a resident
// probe installs nothing; a full pool refuses; an eviction frees its slot for
// the next install. Slot choice reads only which slots are free.
#[test]
fn an_install_takes_the_lowest_free_slot_and_a_full_pool_refuses() {
    let mut pool = ProbeSlotMap::new(8, 3);
    let batch = pool.plan(&[], &[5, 2, 7], Settled);
    assert!(batch.refused.is_empty());
    assert_eq!(pool.slot_of(5), Some(0));
    assert_eq!(pool.slot_of(2), Some(1));
    assert_eq!(pool.slot_of(7), Some(2));
    assert_eq!(pool.resident(), 3);
    assert_eq!(
        batch.writes[..3],
        [
            ProbePoolWrite::Tiles { probe: 5, slot: 0 },
            ProbePoolWrite::Row { probe: 5, slot: 0 },
            set_entry(5, 0),
        ]
    );

    let full = pool.plan(&[], &[1, 5, 99], Settled);
    assert_eq!(
        full.refused,
        [1],
        "the full pool refuses; resident and unknown probes are no-ops"
    );
    assert!(full.writes.is_empty());

    let reuse = pool.plan(&[2], &[1], Settled);
    assert_eq!(pool.slot_of(2), None);
    assert_eq!(
        pool.slot_of(1),
        Some(1),
        "the evicted slot is the lowest free"
    );
    assert_eq!(
        reuse.writes,
        [
            ProbePoolWrite::ClearEntry { probe: 2 },
            ProbePoolWrite::FreeRow { slot: 1 },
            ProbePoolWrite::Tiles { probe: 1, slot: 1 },
            ProbePoolWrite::Row { probe: 1, slot: 1 },
            set_entry(1, 1),
        ]
    );
    assert_eq!(pool.holder(1), Some(1));
    assert_eq!(pool.entries()[2], ProbeSlotEntry::NON_RESIDENT);
    assert_eq!(pool.entries()[1].slot, PROBE_SLOT_RESIDENT | 1);

    // The same free set gives the same slot, whichever probe asks.
    let mut a = ProbeSlotMap::new(8, 4);
    let mut b = ProbeSlotMap::new(8, 4);
    a.plan(&[], &[0, 1, 2], Settled);
    b.plan(&[], &[6, 4, 3], Settled);
    a.plan(&[1], &[], Settled);
    b.plan(&[4], &[], Settled);
    a.plan(&[], &[7], Settled);
    b.plan(&[], &[0], Settled);
    assert_eq!(a.slot_of(7), b.slot_of(0));
}

// Slot reuse: across every batch of evictions and installs,
// with a submission boundary and a frame after any single write, no frame
// resolves A's entry to B's tiles or row, or B's entry to A's.
#[test]
fn no_split_of_a_batch_lets_an_entry_name_another_probes_slot() {
    let (probes, slots) = (12usize, 4usize);
    let mut pool = ProbeSlotMap::new(probes, slots);
    let mut gpu = Gpu::new(probes, slots);
    // A deterministic churn: each batch evicts some residents and installs
    // others, reusing freed slots in the same batch.
    let mut state = 0x2545_f491_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for _ in 0..400 {
        let evict: Vec<u32> = (0..probes as u32)
            .filter(|&probe| pool.slot_of(probe).is_some() && next().is_multiple_of(3))
            .collect();
        let install: Vec<u32> = (0..1 + next() % 4)
            .map(|_| next() % probes as u32)
            .collect();
        let batch = pool.plan(&evict, &install, Settled);
        apply_checked(&mut gpu, &batch);
        assert_eq!(gpu.map, pool.entries(), "the planned map is what lands");
    }
}

// The map entry's encoding and its resolve: resident names the slot; a
// cleared entry, the unbound face's no-probe id and an id past the map all
// resolve to no probe, which every reader's gate drops whole.
#[test]
fn a_map_entry_resolves_to_its_slot_only_while_resident() {
    let map = [
        ProbeSlotEntry::resident(3, 0.0),
        ProbeSlotEntry::NON_RESIDENT,
        ProbeSlotEntry::resident(0, 0.0),
    ];
    assert_eq!(resolve_probe_slot(&map, 0), 3);
    assert_eq!(resolve_probe_slot(&map, 2), 0, "slot 0 is a resident slot");
    assert_eq!(resolve_probe_slot(&map, 1), FLUID_REFLECTION_NO_PROBE);
    assert_eq!(resolve_probe_slot(&map, 3), FLUID_REFLECTION_NO_PROBE);
    assert_eq!(
        resolve_probe_slot(&map, FLUID_REFLECTION_NO_PROBE),
        FLUID_REFLECTION_NO_PROBE
    );
    assert_eq!(probe_slot_entry(5) & PROBE_SLOT_MASK, 5);
    assert_eq!(PROBE_SLOT_RESIDENT & PROBE_SLOT_MASK, 0);
    // The largest world slot fits beside the flag.
    assert_eq!(
        probe_slot_entry(WORLD_PROBE_CEILING as u32 - 1) & PROBE_SLOT_MASK,
        WORLD_PROBE_CEILING as u32 - 1
    );
}

// The world pool's layer holds four slots in a 2×2 grid, places in slot
// order, row-major, each mip of the layer the grid at that mip's tile size.
#[test]
fn world_slots_fill_each_layer_in_a_row_major_two_by_two_grid() {
    let places: Vec<(u32, [u32; 2])> = (0..9)
        .map(|slot| (world_slot_layer(slot), world_slot_position(slot)))
        .collect();
    assert_eq!(
        places,
        [
            (0, [0, 0]),
            (0, [1, 0]),
            (0, [0, 1]),
            (0, [1, 1]),
            (1, [0, 0]),
            (1, [1, 0]),
            (1, [0, 1]),
            (1, [1, 1]),
            (2, [0, 0]),
        ]
    );
    assert_eq!(world_slot_origin(3, 16), [16, 16]);
    assert_eq!(world_slot_origin(5, 4), [4, 0]);
    assert_eq!(world_layer_edge(64), 128);
    assert_eq!(world_pool_layers(0), 0);
    assert_eq!(world_pool_layers(5), 2);
    assert_eq!(world_pool_layers(WORLD_PROBE_CEILING), 256);
}

// BC6H alignment: at every authored edge (128, 256, 512) the world class's
// tiles (the authored edge halved per minimum-blur mip, chained to one
// block) put every mip's quarter on whole 4×4 blocks; a mip under one block
// or of partial blocks would not.
#[test]
fn every_world_mip_quarter_lands_on_whole_blocks_at_every_authored_edge() {
    for authored in [128, 256, 512] {
        let edge = authored >> REFLECTION_PROBE_WORLD_FIRST_MIP;
        let mips =
            reflection_probe_full_colour_mip_count(authored) - REFLECTION_PROBE_WORLD_FIRST_MIP;
        assert_eq!(
            mips,
            reflection_probe_full_colour_mip_count(edge),
            "{authored}"
        );
        assert!(world_tiles_block_aligned(edge, mips), "{authored}");
        let edges: Vec<u32> = (0..mips).map(|mip| edge >> mip).collect();
        assert_eq!(
            *edges.last().unwrap(),
            4,
            "{authored}: the chain ends at one block"
        );
    }
    assert!(
        !world_tiles_block_aligned(64, 6),
        "a 2² mip is under one block"
    );
    assert!(
        world_tiles_block_aligned(24, 2),
        "24² and 12² are whole blocks"
    );
    assert!(!world_tiles_block_aligned(24, 3), "a 6² mip is not");
    assert!(!world_tiles_block_aligned(64, 0));
}

// CPU half: a world tap reads the same tile-local texel position at
// every slot, bit for bit, and keeps every bilinear tap inside the slot's
// own bordered rect, at every mip of every authored size.
#[test]
fn a_world_tap_reads_the_same_tile_texels_at_every_slot() {
    for authored in [128u32, 256, 512] {
        let edge0 = authored >> REFLECTION_PROBE_WORLD_FIRST_MIP;
        let mips = reflection_probe_full_colour_mip_count(edge0);
        for mip in 0..mips {
            let edge = edge0 >> mip;
            // Tile UVs across the bordered interior, edges included.
            let border = 1.0 / edge as f32;
            let samples = (0..=20).flat_map(|i| {
                (0..=20).map(move |j| {
                    Vec2::new(
                        border + (1.0 - 2.0 * border) * i as f32 / 20.0,
                        border + (1.0 - 2.0 * border) * j as f32 / 20.0 + 1.0e-7 * i as f32,
                    )
                })
            });
            for uv in samples {
                let local = snapped_tile_texel(uv, edge);
                for slot in 0..8 {
                    let layer_uv = world_slot_uv(uv, edge, slot);
                    // The sampler's texel position in the layer.
                    let texel = layer_uv * world_layer_edge(edge) as f32;
                    let origin = Vec2::from(world_slot_origin(slot, edge).map(|t| t as f32));
                    assert_eq!(
                        texel - origin,
                        local,
                        "{authored} mip {mip} slot {slot} {uv}"
                    );
                    let low = (texel - Vec2::splat(0.5)).floor();
                    assert!(
                        low.cmpge(origin).all(),
                        "{authored} mip {mip} slot {slot} {uv}"
                    );
                    assert!(
                        (low + Vec2::ONE)
                            .cmplt(origin + Vec2::splat(edge as f32))
                            .all(),
                        "{authored} mip {mip} slot {slot} {uv}"
                    );
                }
            }
        }
    }
}

fn record(water: bool, world: bool, index: u32) -> ReflectionProbeRecord {
    ReflectionProbeRecord {
        source_entity: index,
        box_min: [0.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.5; 3],
        water_tile: if water {
            index
        } else {
            REFLECTION_PROBE_NO_TILE
        },
        world_tile: if world {
            index
        } else {
            REFLECTION_PROBE_NO_TILE
        },
        lights: [ReflectionProbeLightShare::UNUSED; 4],
    }
}

fn records_section(probes: Vec<ReflectionProbeRecord>) -> ReflectionProbesSection {
    ReflectionProbesSection {
        tile_border: 1,
        atlas_format: 0,
        distance_format: 0,
        water: Default::default(),
        world: Default::default(),
        water_pool_bound: 0,
        world_pool_bound: 0,
        reflection_distance: 24.0,
        probes,
        fluid_bindings: Vec::new(),
        world_bindings: Vec::new(),
        relation: Default::default(),
    }
}

// The all-resident plan sizes each pool to its class's probes in record
// order; a probe binding both classes installs in both; a class past its
// ceiling installs the first `ceiling` and names its count.
#[test]
fn the_all_resident_plan_installs_each_class_in_record_order_within_its_ceiling() {
    let section = records_section(vec![
        record(true, false, 0),
        record(false, true, 1),
        record(true, true, 2),
        record(false, true, 3),
    ]);
    let water = all_resident_plan(&section, ReflectionProbeClass::Water);
    assert_eq!(
        water,
        AllResidentPlan {
            slots: 2,
            installs: vec![0, 2],
            past_ceiling: None,
        }
    );
    let world = all_resident_plan(&section, ReflectionProbeClass::World);
    assert_eq!(world.slots, 3);
    assert_eq!(world.installs, [1, 2, 3]);

    let over = records_section(
        (0..WATER_PROBE_CEILING as u32 + 3)
            .map(|index| record(true, false, index))
            .collect(),
    );
    let water = all_resident_plan(&over, ReflectionProbeClass::Water);
    assert_eq!(water.slots, WATER_PROBE_CEILING);
    assert_eq!(water.past_ceiling, Some(WATER_PROBE_CEILING + 3));
    assert_eq!(
        water.installs,
        (0..WATER_PROBE_CEILING as u32).collect::<Vec<_>>()
    );
    let none = all_resident_plan(&over, ReflectionProbeClass::World);
    assert_eq!((none.slots, none.installs.len()), (0, 0));
    assert_eq!(
        class_ceiling(ReflectionProbeClass::World),
        WORLD_PROBE_CEILING
    );
}
