// How a capture run streams its level: as its runspec says, never as the
// environment does.
// See: context/lib/rendering_pipeline.md §4, §7.8

use postretro_level_loader::{
    LIGHTMAP_STREAMING_VAR, LevelWorld, LightmapStreamingMode, PrlLoadError,
    REFLECTION_PROBE_STREAMING_VAR, ReflectionProbeStreamingMode, SH_STREAMING_VAR,
    ShStreamingMode, StreamingModes, load_prl_with_streaming_modes,
};

use super::CaptureSection;
use super::section::{CaptureMode, CaptureResidency};
use crate::session::level_streaming::PLAY_DRAIN_CAP_SEED_ENV;

/// What steers streaming in play, and nothing here.
const IGNORED_VARIABLES: [&str; 4] = [
    SH_STREAMING_VAR,
    LIGHTMAP_STREAMING_VAR,
    REFLECTION_PROBE_STREAMING_VAR,
    PLAY_DRAIN_CAP_SEED_ENV,
];

/// Loads the run's level to stream as `capture` asks, warning once for each
/// variable that is set and ignored.
pub(crate) fn load_capture_level(
    path: &str,
    capture: &CaptureSection,
) -> Result<LevelWorld, PrlLoadError> {
    for variable in ignored(|variable| std::env::var_os(variable).is_some()) {
        log::warn!(
            "[Capture] {variable} is set and ignored: a capture run streams as its runspec's \
             `capture` section says"
        );
    }
    load_prl_with_streaming_modes(path, streaming_modes(capture.mode))
}

fn ignored(is_set: impl Fn(&str) -> bool) -> impl Iterator<Item = &'static str> {
    IGNORED_VARIABLES
        .into_iter()
        .filter(move |variable| is_set(variable))
}

/// Everything streams, so a level too large to load whole still captures. SH
/// reads in the drain that asks wherever the capture's bytes must repeat.
fn streaming_modes(mode: CaptureMode) -> StreamingModes {
    let sh = match mode {
        CaptureMode::Continuous {
            residency: CaptureResidency::Streamed,
        } => ShStreamingMode::Async,
        CaptureMode::Isolated
        | CaptureMode::Continuous {
            residency: CaptureResidency::Settled,
        } => ShStreamingMode::SyncProof,
    };
    StreamingModes {
        sh,
        lightmap: LightmapStreamingMode::Stream,
        probes: ReflectionProbeStreamingMode::Stream,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_set_variable_is_named_once_and_an_unset_one_never() {
        let named: Vec<_> = ignored(|_| true).collect();
        assert_eq!(
            named,
            [
                "POSTRETRO_SH_STREAMING",
                "POSTRETRO_LIGHTMAP_STREAMING",
                "POSTRETRO_REFLECTION_PROBE_STREAMING",
                "POSTRETRO_PLAY_DRAIN_CAP_MIB",
            ]
        );
        let one: Vec<_> = ignored(|variable| variable == LIGHTMAP_STREAMING_VAR).collect();
        assert_eq!(one, [LIGHTMAP_STREAMING_VAR]);
        assert_eq!(ignored(|_| false).count(), 0);
    }

    #[test]
    fn only_a_streamed_run_reads_sh_in_the_background() {
        let sh = |mode| streaming_modes(mode).sh;
        assert_eq!(sh(CaptureMode::Isolated), ShStreamingMode::SyncProof);
        for (residency, expected) in [
            (CaptureResidency::Settled, ShStreamingMode::SyncProof),
            (CaptureResidency::Streamed, ShStreamingMode::Async),
        ] {
            assert_eq!(sh(CaptureMode::Continuous { residency }), expected);
        }
    }
}
