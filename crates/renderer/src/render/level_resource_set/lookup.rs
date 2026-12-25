// Finding a built level set by its key, published or not: what every per-set
// entry point asks, and its answer when there is nothing to work on.
// See: context/lib/rendering_pipeline.md §3 (Per-load sets, Stream by key)

use std::fmt;

use super::{LevelResourceSet, LevelSetId};
use crate::render::Renderer;
use crate::render::renderer_types::FullRenderer;
use crate::render::stream_thread::StreamThread;
use crate::render::upload_thread::UploadThread;

/// Why a request that names a level set found nothing to work on. The two
/// are apart so a caller never takes a set that is merely gone for a level
/// that streams nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelSetMiss {
    /// No built set holds the key: it was released, or never built.
    UnknownSet(LevelSetId),
    /// The set is built and streams none of the resource asked for.
    NotStreaming(LevelSetId),
}

impl fmt::Display for LevelSetMiss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSet(set) => write!(f, "no built level set holds {set:?}"),
            Self::NotStreaming(set) => {
                write!(f, "level set {set:?} does not stream this resource")
            }
        }
    }
}

impl std::error::Error for LevelSetMiss {}

/// A built set, with the renderer's threads its streamed resources open their
/// lanes on.
pub(in crate::render) struct StreamingLevelSet<'a> {
    pub(in crate::render) level: &'a mut LevelResourceSet,
    pub(in crate::render) stream_thread: &'a StreamThread,
    pub(in crate::render) uploads: &'a UploadThread,
}

impl FullRenderer {
    /// The built set `id`, published or not.
    pub(in crate::render) fn level_set(&self, id: LevelSetId) -> Option<&LevelResourceSet> {
        self.level
            .iter()
            .chain(&self.resident_levels)
            .find(|level| level.id == id)
    }

    /// [`Self::level_set`], to stream into.
    pub(in crate::render) fn streaming_level_set(
        &mut self,
        id: LevelSetId,
    ) -> Option<StreamingLevelSet<'_>> {
        let level = self
            .level
            .iter_mut()
            .chain(&mut self.resident_levels)
            .find(|level| level.id == id)?;
        Some(StreamingLevelSet {
            level,
            stream_thread: &self.stream_thread,
            uploads: &self.upload_thread,
        })
    }
}

impl Renderer {
    /// The built set `id`, published or not.
    pub(in crate::render) fn level_set(
        &self,
        id: LevelSetId,
    ) -> Result<&LevelResourceSet, LevelSetMiss> {
        self.full
            .as_ref()
            .and_then(|full| full.level_set(id))
            .ok_or(LevelSetMiss::UnknownSet(id))
    }

    pub(in crate::render) fn level_set_mut(
        &mut self,
        id: LevelSetId,
    ) -> Result<&mut LevelResourceSet, LevelSetMiss> {
        self.full
            .as_mut()
            .and_then(|full| full.streaming_level_set(id))
            .map(|set| set.level)
            .ok_or(LevelSetMiss::UnknownSet(id))
    }

    /// Whether a level's renderer resources are installed (a published set).
    pub fn has_level_resources(&self) -> bool {
        self.active_level_set().is_some()
    }

    /// The published set's key, `None` with no level published.
    pub fn active_level_set(&self) -> Option<LevelSetId> {
        self.full
            .as_ref()
            .and_then(|full| full.level.as_ref())
            .map(|level| level.id)
    }

    /// Every built, unpublished set's key, oldest first.
    pub fn resident_level_sets(&self) -> Vec<LevelSetId> {
        self.full.as_ref().map_or_else(Vec::new, |full| {
            full.resident_levels.iter().map(|level| level.id).collect()
        })
    }
}
