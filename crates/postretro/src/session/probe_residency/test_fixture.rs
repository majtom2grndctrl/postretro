//! A small on-disk PRL whose reflection probes stream, loaded through the
//! real loader, and a renderer stand-in that applies probe drains to the
//! same slot maps the renderer's pools plan with, checking install ordering
//! after every write.
//! See: context/lib/testing_guide.md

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
    ProbePoolWrite, ProbeSlotMap, resolve_probe_slot,
};
use postretro_renderer::{
    LevelSetId, ReflectionProbeDrainBatch, ReflectionProbeDrainError, ReflectionProbeDrainOutcome,
};

use crate::lightmap_streaming::prl_test_fixture::{FIXTURE_CELLS, StreamedLightmapPrl};
use crate::probe_streaming::tables::PerClass;

/// One water probe per cell; probe c binds fluid face c in cell c.
pub(super) const PROBES: u32 = FIXTURE_CELLS;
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
pub(super) fn section_of(count: u32, bound: u32) -> ReflectionProbesSection {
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

fn environment(faces: u32) -> EnvironmentVolumesSection {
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
pub(super) struct StreamedProbePrl(StreamedLightmapPrl);

impl StreamedProbePrl {
    pub(super) fn write(bound: u32) -> Self {
        Self::write_of(PROBES, bound)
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
        let path = self.0.path().to_str().expect("a utf-8 path");
        postretro_level_loader::load_prl_with_reflection_probe_streaming(path, mode)
            .expect("the fixture loads")
    }
}

/// One write the stand-in issued.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Written {
    /// The drain that issued it, counting from 1.
    pub(super) drain: u32,
    pub(super) class: ReflectionProbeClass,
    pub(super) write: ProbePoolWrite,
}

/// A slot's held record: its probe, colour tile and distance tile.
pub(super) type SlotTiles = (u32, Vec<u8>, Vec<u8>);

/// The renderer's probe drain on CPU: the same slot maps and plan the
/// renderer's pools issue writes from, the tile bytes each slot holds, and
/// after every single write a check that no resident entry names a slot
/// holding another probe's record (S1, invariant 7).
pub(super) struct PoolStandIn {
    pub(super) set: LevelSetId,
    pub(super) maps: PerClass<ProbeSlotMap>,
    /// Per class and slot: the probe whose tiles it holds and the bytes.
    pub(super) slot_tiles: PerClass<Vec<Option<SlotTiles>>>,
    pub(super) journal: Vec<Written>,
    /// Set to make the next drain fail whole.
    pub(super) refuse_next: Option<ReflectionProbeDrainError>,
    pub(super) drains: u32,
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
            drains: 0,
        }
    }

    pub(super) fn drain(
        &mut self,
        batch: &ReflectionProbeDrainBatch,
    ) -> Result<ReflectionProbeDrainOutcome, ReflectionProbeDrainError> {
        self.drains += 1;
        if batch.set != self.set {
            return Err(ReflectionProbeDrainError::StaleSet {
                batch: batch.set,
                active: Some(self.set),
            });
        }
        if let Some(error) = self.refuse_next.take() {
            return Err(error);
        }
        let mut outcome = ReflectionProbeDrainOutcome::default();
        for drain in &batch.classes {
            let class = drain.class;
            let install: Vec<u32> = drain.installs.iter().map(|install| install.probe).collect();
            let planned = self.maps[class].plan(&drain.evict, &install, batch.mode);
            let mut held: Vec<ProbeSlotMapEntry> = (0..self.probes)
                .map(|probe| ProbeSlotMapEntry { slot: None, probe })
                .collect();
            // The entries as they stood before this class's writes.
            for entry in &mut held {
                entry.slot = self.slot_before(class, entry.probe, &drain.evict, &install);
            }
            for &write in &planned.writes {
                match write {
                    ProbePoolWrite::ClearEntry { probe } => held[probe as usize].slot = None,
                    ProbePoolWrite::FreeRow { .. } | ProbePoolWrite::Row { .. } => {}
                    ProbePoolWrite::Tiles { probe, slot } => {
                        let install = drain
                            .installs
                            .iter()
                            .find(|install| install.probe == probe)
                            .expect("a planned install carries its tiles");
                        self.slot_tiles[class][slot as usize] =
                            Some((probe, install.colour.clone(), install.distance.clone()));
                    }
                    ProbePoolWrite::SetEntry { probe, entry } => {
                        held[probe as usize].slot = Some(resolve_probe_slot(&[entry], 0));
                    }
                }
                self.journal.push(Written {
                    drain: self.drains,
                    class,
                    write,
                });
                for entry in &held {
                    if let Some(slot) = entry.slot {
                        let holder = self.slot_tiles[class][slot as usize]
                            .as_ref()
                            .map(|(probe, _, _)| *probe);
                        assert_eq!(
                            holder,
                            Some(entry.probe),
                            "{class}: after {write:?}, probe {}'s entry names slot {slot}, \
                             which holds {holder:?}",
                            entry.probe
                        );
                    }
                }
            }
            outcome.installed += install.len() - planned.refused.len();
            outcome
                .refused
                .extend(planned.refused.iter().map(|&probe| (class, probe)));
        }
        Ok(outcome)
    }

    /// `probe`'s slot before a batch that evicts `evict` and installs
    /// `install`: its slot now unless the batch installed it.
    fn slot_before(
        &self,
        class: ReflectionProbeClass,
        probe: u32,
        evict: &[u32],
        install: &[u32],
    ) -> Option<u32> {
        let now = self.maps[class].slot_of(probe);
        if install.contains(&probe) && !evict.contains(&probe) {
            // Installed by this batch: not resident before it.
            return None;
        }
        if evict.contains(&probe) {
            // Evicted by this batch: its slot before is the one its tiles hold.
            return self.slot_tiles[class]
                .iter()
                .position(|held| held.as_ref().is_some_and(|(p, _, _)| *p == probe))
                .map(|slot| slot as u32);
        }
        now
    }

    /// `class`'s resident probes and the stored bytes their slots hold.
    pub(super) fn resident(&self, class: ReflectionProbeClass) -> Vec<SlotTiles> {
        let mut resident: Vec<_> = (0..self.probes)
            .filter_map(|probe| {
                let slot = self.maps[class].slot_of(probe)?;
                let (holder, colour, distance) = self.slot_tiles[class][slot as usize]
                    .clone()
                    .expect("a resident slot holds tiles");
                assert_eq!(
                    holder, probe,
                    "probe {probe}'s slot {slot} holds {holder}'s tiles"
                );
                Some((probe, colour, distance))
            })
            .collect();
        resident.sort_by_key(|(probe, _, _)| *probe);
        resident
    }
}

#[derive(Debug, Clone, Copy)]
struct ProbeSlotMapEntry {
    slot: Option<u32>,
    probe: u32,
}
