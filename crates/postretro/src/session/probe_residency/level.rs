//! A streamed-probe level's inputs: the loaded section's records and tile
//! source, and the controller's tables built from them, off the main thread.
//! See: context/lib/rendering_pipeline.md §4 (Planned reflection-probe residency)

use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_format::reflection_probes::{ProbeBounds, ReflectionProbesSection};
use postretro_level_loader::{LevelWorld, ReflectionProbeStreamSource};

use crate::probe_streaming::tables::ProbeLevelTables;
use crate::streaming::cluster_hints::ClusterHints;

/// The loaded level's streamed-probe inputs. Present only when the load
/// chose to stream its probes, which needs a usable id 51.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProbeLevelView<'a> {
    pub(crate) source: &'a Arc<ReflectionProbeStreamSource>,
    /// Records, bindings and relation; no tile byte.
    pub(crate) section: &'a ReflectionProbesSection,
    pub(crate) world: &'a LevelWorld,
}

impl<'a> ProbeLevelView<'a> {
    pub(crate) fn of(world: &'a LevelWorld) -> Option<Self> {
        Some(Self {
            source: world.reflection_probe_stream.as_ref()?,
            section: world.reflection_probes.as_ref()?,
            world,
        })
    }
}

/// A streamed-probe level's decoded data: its tile source and the
/// controller's tables, every level-data check passed.
#[derive(Debug)]
pub(crate) struct ProbeLevelData {
    pub(crate) source: Arc<ReflectionProbeStreamSource>,
    pub(crate) tables: ProbeLevelTables,
}

impl ProbeLevelData {
    /// The tables over `view`'s section: each world binding's face box from
    /// the level's id-17 faces, each runtime cell's box, and `hints`' pins and
    /// priorities.
    pub(crate) fn build(view: ProbeLevelView<'_>, hints: Option<&ClusterHints>) -> Result<Self> {
        let world = view.world;
        let faces = postretro_level_loader::reflection_world_face_bounds(
            &world.vertices,
            &world.indices,
            &world.bvh.leaves,
            world.face_meta.len(),
            &view.section.world_bindings,
        )
        .map_err(anyhow::Error::msg)
        .context("[Probe streaming] world face bounds")?;
        let cells = world
            .cells
            .iter()
            .map(|cell| ProbeBounds {
                min: cell.bounds_min,
                max: cell.bounds_max,
            })
            .collect();
        let tables = ProbeLevelTables::from_section(view.section, &faces, cells, hints)
            .context("[Probe streaming] level tables")?;
        Ok(Self {
            source: Arc::clone(view.source),
            tables,
        })
    }
}
