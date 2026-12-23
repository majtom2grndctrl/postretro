//! The level's routes on the session's read issuer and decode pool.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use anyhow::Result;

use super::LevelStreaming;
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::load::{LoadRank, StreamLoad};

impl LevelStreaming {
    /// Registers a route for each session that has none yet, under the
    /// level's one load key. A level that streams nothing async starts no
    /// thread.
    pub(super) fn open_reads(&mut self, sh: &mut Option<ShStreamingSession>) -> Result<()> {
        let load = self
            .load
            .get_or_insert_with(|| StreamLoad::new(LoadRank::Running, self.issuer_busy.clone()));
        if let Some(streaming) = sh {
            streaming.open_reads(&mut self.io, load)?;
        }
        if let Some(lightmap) = &mut self.lightmap {
            lightmap.open_reads(&mut self.io, load)?;
        }
        if let Some(probe) = &mut self.probe {
            probe.open_reads(&mut self.io, load)?;
        }
        Ok(())
    }
}
