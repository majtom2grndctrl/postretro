// What a level build reports: each part as it completes, and the one reason
// it produced no set.
// See: context/plans/done/level-load-pipeline/index.md (Staged pipeline, The commit cannot fail on level data)

use crate::render::LevelInstallError;
use crate::render::upload_thread::UploadError;

/// Why a level build produced no set. Every variant is one load failure:
/// the build reports it once, its later jobs do nothing, and its partial
/// resources drop without reaching the frame path.
#[derive(Debug)]
pub enum LevelBuildError {
    /// A captured wgpu validation or out-of-memory error, a write that could
    /// not be staged, a job panic, or the upload thread gone.
    Upload(UploadError),
    /// A GPU half rejected the level's data (the streamed-SH residency plan
    /// or its first pool generation).
    LevelData(LevelInstallError),
    /// The install pipelines failed to build, so no set can.
    PipelinesUnavailable,
    /// `finish` ran with no geometry part.
    MissingGeometry,
    /// A part that belongs once per set arrived twice.
    DuplicatePart(&'static str),
    /// Every builder dropped before `finish`.
    Abandoned,
    /// The set was built against a renderer that is gone (a suspend).
    StaleRenderer,
    /// The caller cancelled the build ([`LevelSetBuilder::cancel`]): never a
    /// load failure of its own.
    Cancelled,
}

impl std::fmt::Display for LevelBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Upload(error) => write!(f, "level upload failed: {error}"),
            Self::LevelData(error) => write!(f, "level upload rejected the level: {error}"),
            Self::PipelinesUnavailable => write!(f, "install-time pipelines are unavailable"),
            Self::MissingGeometry => write!(f, "level build finished without geometry"),
            Self::DuplicatePart(part) => write!(f, "level build received {part} twice"),
            Self::Abandoned => write!(f, "level build was abandoned before it finished"),
            Self::StaleRenderer => write!(f, "level build belongs to a renderer that is gone"),
            Self::Cancelled => write!(f, "level build was cancelled"),
        }
    }
}

impl std::error::Error for LevelBuildError {}

/// One kind of build part, as [`LevelBuildEvent`] names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LevelBuildPart {
    Textures,
    Geometry,
    /// A model uploaded on a cache miss.
    Model,
    /// A model the shared cache already held: the set takes its entry and
    /// creates nothing.
    CachedModel,
    Smoke,
    Finish,
}

/// What a build reports to its [`LevelSetBuilder::on_event`] hook, on the
/// upload thread (or the thread that ended the build).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelBuildEvent {
    /// The part's job begins. A part that finds the build already ended
    /// reports nothing.
    PartStarted(LevelBuildPart),
    /// The part's job ran, and the last of its writes was submitted just now.
    /// The GPU may still have them to do.
    PartDone(LevelBuildPart),
    /// The build failed: reported once, before the failure is delivered,
    /// including after the hook itself panicked on a part (any part,
    /// `Finish` too). A cancel ([`LevelSetBuilder::cancel`]) reports nothing.
    Failed,
}

pub(super) type LevelBuildEventHook = Box<dyn Fn(LevelBuildEvent) + Send + Sync>;
