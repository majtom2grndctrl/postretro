//! A small on-disk PRL whose reflection probes stream, loaded through the
//! real loader, and a renderer stand-in that applies probe drains to the
//! same slot maps the renderer's pools place with, under the stream's landing
//! rule, checking install ordering after every write.
//! See: context/lib/testing_guide.md

use std::collections::VecDeque;

use postretro_level_format::SectionId;
use postretro_level_format::environment_volumes::{
    EnvironmentBrush, EnvironmentPlane, EnvironmentSurfaceFace, EnvironmentSurfaceVertex,
    EnvironmentVolumeRecord, EnvironmentVolumesSection,
};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_TILE_BORDER,
    ReflectionProbeClass, ReflectionProbeClassTiles, ReflectionProbeFluidBinding,
    ReflectionProbeLightShare, ReflectionProbeRecord, ReflectionProbeRelation,
    ReflectionProbesSection,
};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::reflection_probe_pool::{
    ProbeEviction, ProbeInstallMode, ProbePlacement, ProbePoolWrite, ProbeSlotMap,
    resolve_probe_slot,
};
use postretro_renderer::{
    LevelSetId, ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeDrainOutcome, ReflectionProbeDrainReport, ReflectionProbeLanded,
};

use crate::lightmap_streaming::prl_test_fixture::{FIXTURE_CELLS, StreamedLightmapPrl};
use crate::probe_streaming::tables::PerClass;

/// One water probe per cell; probe c binds fluid face c in cell c.
pub(crate) const PROBES: u32 = FIXTURE_CELLS;
pub(super) const EDGE: u32 = 8;

/// Probe `p`'s stored colour tile and distance tile, distinct per probe so a
/// slot holding another probe's bytes shows.
pub(super) fn stored_tiles(probe: u32) -> (Vec<u8>, Vec<u8>) {
    let texels = (EDGE * EDGE) as usize;
    let colour = (0..texels)
        .map(|i| (probe as usize * 37 + i) as u8)
        .collect();
    let distance = (0..texels)
        .flat_map(|i| (0x3000u16 + (probe as u16) * 64 + (i % 64) as u16).to_le_bytes())
        .collect();
    (colour, distance)
}

/// `count` water probes: probe p binds fluid face p and sits in cell
/// p mod the fixture's cells, so the first [`PROBES`] are one per cell.
pub(crate) fn section_of(count: u32, bound: u32) -> ReflectionProbesSection {
    let tiles: Vec<_> = (0..count).map(stored_tiles).collect();
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: ReflectionProbeClassTiles {
            tile_dimension: EDGE,
            colour_mip_count: 1,
            colour: tiles
                .iter()
                .flat_map(|(colour, _)| colour.clone())
                .collect(),
            distances: tiles
                .iter()
                .flat_map(|(_, distance)| distance.clone())
                .collect(),
        },
        world: ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: bound,
        world_pool_bound: 0,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: (0..count)
            .map(|probe| ReflectionProbeRecord {
                source_entity: 1,
                box_min: [probe as f32, 0.0, 0.0],
                box_max: [probe as f32 + 1.0, 1.0, 1.0],
                capture_point: [probe as f32 + 0.5, 0.5, 0.5],
                water_tile: probe,
                world_tile: REFLECTION_PROBE_NO_TILE,
                lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
            })
            .collect(),
        fluid_bindings: (0..count)
            .map(|probe| ReflectionProbeFluidBinding {
                volume: 0,
                face: probe,
                probe,
            })
            .collect(),
        world_bindings: Vec::new(),
        relation: ReflectionProbeRelation {
            offsets: (0..=count).collect(),
            cells: (0..count).map(|probe| probe % FIXTURE_CELLS).collect(),
        },
    }
}

pub(crate) fn environment(faces: u32) -> EnvironmentVolumesSection {
    let plane = |normal: [f32; 3], distance: f32| EnvironmentPlane { normal, distance };
    let extent = FIXTURE_CELLS as f32;
    let face = |x: f32| EnvironmentSurfaceFace {
        texture_index: 0,
        vertices: [(x, 0.0), (x, 1.0), (x + 1.0, 1.0)]
            .map(|(x, z)| EnvironmentSurfaceVertex {
                position: [x, 0.5, z],
                uv: [x, z],
            })
            .to_vec(),
    };
    EnvironmentVolumesSection {
        level_gravity: -9.81,
        ai_wake_lead: None,
        corpse_budget: None,
        volumes: vec![EnvironmentVolumeRecord {
            source_entity: 1,
            priority: 0,
            gravity: None,
            push: None,
            fluid: "water".into(),
            brushes: vec![EnvironmentBrush {
                aabb_min: [0.0; 3],
                aabb_max: [extent, 0.5, 1.0],
                planes: vec![
                    plane([1.0, 0.0, 0.0], extent),
                    plane([-1.0, 0.0, 0.0], 0.0),
                    plane([0.0, 1.0, 0.0], 0.5),
                    plane([0.0, -1.0, 0.0], 0.0),
                    plane([0.0, 0.0, 1.0], 1.0),
                    plane([0.0, 0.0, -1.0], 0.0),
                ],
            }],
            surface_faces: (0..faces)
                .map(|face_index| face((face_index % FIXTURE_CELLS) as f32))
                .collect(),
        }],
    }
}

/// The streamed-lightmap fixture's five cells and id 51, with one water probe
/// per cell whose pool bound is `bound`. Loads with probes streamed.
pub(crate) struct StreamedProbePrl(StreamedLightmapPrl);

impl StreamedProbePrl {
    pub(crate) fn write(bound: u32) -> Self {
        Self::write_of(PROBES, bound)
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        self.0.path()
    }

    /// The fixture with [`section_of`]'s `count` probes.
    pub(super) fn write_of(count: u32, bound: u32) -> Self {
        Self(StreamedLightmapPrl::write_edited(|sections| {
            sections.retain(|blob| blob.section_id != SectionId::EnvironmentVolumes as u32);
            for (id, data) in [
                (SectionId::EnvironmentVolumes, environment(count).to_bytes()),
                (
                    SectionId::ReflectionProbes,
                    section_of(count, bound).to_bytes(),
                ),
            ] {
                sections.push(postretro_level_format::SectionBlob {
                    section_id: id as u32,
                    version: 1,
                    data,
                });
            }
        }))
    }

    pub(super) fn load(&self) -> LevelWorld {
        let world = self.0.load();
        assert!(
            world.reflection_probe_stream.is_some(),
            "the fixture streams its probes"
        );
        world
    }

    /// The fixture loaded under probe residency request `mode`.
    pub(super) fn load_in(
        &self,
        mode: postretro_level_loader::ReflectionProbeStreamingMode,
    ) -> LevelWorld {
        let path = self.path().to_str().expect("a utf-8 path");
        postretro_level_loader::load_prl_with_reflection_probe_streaming(path, mode)
            .expect("the fixture loads")
    }
}

/// One write the stand-in landed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Written {
    /// The drain that landed it, counting from 1.
    pub(super) drain: u32,
    pub(super) class: ReflectionProbeClass,
    pub(super) write: ProbePoolWrite,
}

/// A slot's held record: its probe, colour tile and distance tile.
pub(super) type SlotTiles = (u32, Vec<u8>, Vec<u8>);

/// One request out on the stand-in's queue.
enum Request {
    Evictions(Vec<(ReflectionProbeClass, ProbeEviction)>),
    /// Each placement with its tiles.
    Installs(Vec<(ReflectionProbeClass, ProbePlacement, SlotTiles)>),
}

/// The renderer's probe drain on CPU: the same slot maps the renderer's
/// pools place with, its landing rule (a batch lands at least a drain after
/// the one that asks; in play one batch a drain, with the evictions ahead of
/// it and right behind it; while settling every ready one), the tile bytes
/// each slot holds, and after every single write a check that no entry names
/// a slot holding another probe's record.
pub(super) struct PoolStandIn {
    pub(super) set: LevelSetId,
    pub(super) maps: PerClass<ProbeSlotMap>,
    /// Per class and slot: the probe whose tiles it holds and the bytes.
    pub(super) slot_tiles: PerClass<Vec<Option<SlotTiles>>>,
    pub(super) journal: Vec<Written>,
    /// Set to make the next drain that carries a batch refuse it whole, and
    /// release `held`, so the drain that refuses lands too.
    pub(super) refuse_next: Option<ReflectionProbeDrainError>,
    /// The builds are held back: no batch is ready to land.
    pub(super) held: bool,
    /// Every batch lands in the drain that asks, as capture's do.
    pub(super) synchronous: bool,
    /// Drains so far, one a frame, and those that carried a batch.
    pub(super) drains: u32,
    pub(super) batches: u32,
    /// What readers see: per class and probe, the slot its entry names.
    seen: PerClass<Vec<Option<u32>>>,
    /// Requests out, each with the drain that asked.
    out: VecDeque<(u32, Request)>,
    probes: u32,
}

impl PoolStandIn {
    pub(super) fn new(set: LevelSetId, slots: PerClass<usize>) -> Self {
        Self::with_probes(set, slots, PROBES)
    }

    /// The stand-in over a level of `probes` probes.
    pub(super) fn with_probes(set: LevelSetId, slots: PerClass<usize>, probes: u32) -> Self {
        Self {
            probes,
            set,
            maps: PerClass {
                water: ProbeSlotMap::new(probes as usize, slots.water),
                world: ProbeSlotMap::new(probes as usize, slots.world),
            },
            slot_tiles: PerClass {
                water: vec![None; slots.water],
                world: vec![None; slots.world],
            },
            journal: Vec::new(),
            refuse_next: None,
            held: false,
            synchronous: false,
            drains: 0,
            batches: 0,
            seen: PerClass {
                water: vec![None; probes as usize],
                world: vec![None; probes as usize],
            },
            out: VecDeque::new(),
        }
    }

    /// One frame's drain, in the renderer's order: the batch refused or
    /// placed, then what is due landed.
    pub(super) fn drain(&mut self, batch: ReflectionProbeDrainBatch) -> ReflectionProbeDrainReport {
        self.drains += 1;
        let ReflectionProbeDrainBatch {
            set, mode, classes, ..
        } = batch;
        let carries = !classes.is_empty();
        self.batches += u32::from(carries);
        if set != self.set {
            return ReflectionProbeDrainReport {
                outcome: Err(ReflectionProbeDrainError::UnknownSet(set)),
                landed: Vec::new(),
            };
        }
        let outcome = match self.refuse_next.take_if(|_| carries) {
            Some(error) => {
                self.held = false;
                Err(error)
            }
            None => Ok(self.place(classes)),
        };
        ReflectionProbeDrainReport {
            outcome,
            landed: self.land(mode),
        }
    }

    /// The level declined: every request out drops, none lands.
    pub(super) fn drop_out(&mut self) {
        self.out.clear();
    }

    /// Batches out: asked for and not landed.
    pub(super) fn out(&self) -> usize {
        let batch = |request: &Request| matches!(request, Request::Installs(_));
        self.out
            .iter()
            .filter(|(_, request)| batch(request))
            .count()
    }

    /// Tile bytes of the batches out.
    pub(super) fn out_tile_bytes(&self) -> u64 {
        self.out
            .iter()
            .map(|(_, request)| match request {
                Request::Evictions(_) => 0u64,
                Request::Installs(installs) => installs
                    .iter()
                    .map(|(_, _, (_, colour, distance))| (colour.len() + distance.len()) as u64)
                    .sum::<u64>(),
            })
            .sum()
    }

    fn place(&mut self, classes: Vec<ReflectionProbeClassDrain>) -> ReflectionProbeDrainOutcome {
        let mut outcome = ReflectionProbeDrainOutcome::default();
        let (mut evictions, mut installs) = (Vec::new(), Vec::new());
        for drain in classes {
            let class = drain.class;
            let probes: Vec<u32> = drain.installs.iter().map(|install| install.probe).collect();
            let placed = self.maps[class].place(&drain.evict, &probes);
            outcome.evicted += placed.evictions.len();
            outcome.installed += placed.placed.len();
            outcome
                .refused
                .extend(placed.refused.iter().map(|&probe| (class, probe)));
            evictions.extend(placed.evictions.iter().map(|&eviction| (class, eviction)));
            for install in drain.installs {
                if let Some(&placement) = placed
                    .placed
                    .iter()
                    .find(|placement| placement.probe == install.probe)
                {
                    let tiles = (install.probe, install.colour, install.distance);
                    installs.push((class, placement, tiles));
                }
            }
        }
        if !evictions.is_empty() {
            self.out
                .push_back((self.drains, Request::Evictions(evictions)));
        }
        if !installs.is_empty() {
            self.out
                .push_back((self.drains, Request::Installs(installs)));
        }
        outcome
    }

    fn land(&mut self, mode: ProbeInstallMode) -> Vec<ReflectionProbeLanded> {
        let one_batch = !self.synchronous && mode != ProbeInstallMode::Settled;
        let mut batches = 0;
        let mut landed = Vec::new();
        while let Some((asked, request)) = self.out.front() {
            let builds = matches!(request, Request::Installs(_));
            let due = self.synchronous || *asked < self.drains;
            if !due || (builds && (self.held || (one_batch && batches == 1))) {
                break;
            }
            batches += u32::from(builds);
            match self.out.pop_front().expect("checked front").1 {
                Request::Evictions(evictions) => {
                    for (class, eviction) in evictions {
                        for write in self.maps[class].land_eviction(eviction) {
                            self.write(class, write);
                        }
                    }
                }
                Request::Installs(installs) => {
                    for (class, ProbePlacement { probe, slot, .. }, tiles) in &installs {
                        let (class, probe, slot) = (*class, *probe, *slot);
                        self.slot_tiles[class][slot as usize] = Some(tiles.clone());
                        self.write(class, ProbePoolWrite::Tiles { probe, slot });
                        self.write(class, ProbePoolWrite::Row { probe, slot });
                    }
                    for (class, placement, _) in installs {
                        let entry = self.maps[class].land_placement(placement, mode);
                        if let Some(write) = entry {
                            self.write(class, write);
                        }
                        landed.push(ReflectionProbeLanded {
                            class,
                            probe: placement.probe,
                            shown: entry.is_some(),
                        });
                    }
                }
            }
        }
        landed
    }

    /// One write reaches the pools: journal it, and check that no entry a
    /// reader sees names a slot freed or holding another probe's record.
    fn write(&mut self, class: ReflectionProbeClass, write: ProbePoolWrite) {
        match write {
            ProbePoolWrite::ClearEntry { probe } => self.seen[class][probe as usize] = None,
            ProbePoolWrite::FreeRow { slot } => {
                assert!(
                    !self.seen[class].contains(&Some(slot)),
                    "{class}: slot {slot} freed under an entry that names it"
                );
            }
            ProbePoolWrite::Tiles { .. } | ProbePoolWrite::Row { .. } => {}
            ProbePoolWrite::SetEntry { probe, entry } => {
                self.seen[class][probe as usize] = Some(resolve_probe_slot(&[entry], 0));
            }
        }
        self.journal.push(Written {
            drain: self.drains,
            class,
            write,
        });
        for (probe, slot) in (0u32..).zip(&self.seen[class]) {
            let Some(slot) = *slot else { continue };
            let holder = self.slot_tiles[class][slot as usize]
                .as_ref()
                .map(|(probe, _, _)| *probe);
            assert_eq!(
                holder,
                Some(probe),
                "{class}: after {write:?}, probe {probe}'s entry names slot {slot}, which holds \
                 {holder:?}"
            );
        }
    }

    /// `class`'s probes readers draw and the stored bytes their slots hold.
    pub(super) fn resident(&self, class: ReflectionProbeClass) -> Vec<SlotTiles> {
        (0..self.probes)
            .filter_map(|probe| {
                let slot = self.maps[class].slot_of(probe)?;
                let held = self.slot_tiles[class][slot as usize]
                    .clone()
                    .expect("a resident slot holds tiles");
                assert_eq!(
                    held.0, probe,
                    "probe {probe}'s slot {slot} holds {}'s tiles",
                    held.0
                );
                Some(held)
            })
            .collect()
    }
}
