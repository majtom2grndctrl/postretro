//! Reflection-probe residency mode: the developer/test gate selecting
//! streamed probe pools or the all-resident parity baseline.
//! See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use crate::prl::PrlLoadError;

/// A reflection-probe residency mode: requested through
/// `POSTRETRO_REFLECTION_PROBE_STREAMING` (unset resolves to `Stream`), and
/// resolved per level at load (`select_reflection_probe_residency`), which
/// is what `LevelWorld::reflection_probe_streaming` holds. Residency is local
/// presentation state: it reaches no wire or digest.
///
/// The type's `Default` is `AllResident`, the resolved residency of a level
/// with no stream source; the variable's default is `Stream`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReflectionProbeStreamingMode {
    /// Pools sized from the compiled bound, probes streamed by demand.
    Stream,
    /// Every probe of each class within its ceiling resident from install:
    /// the parity baseline, as the lightmap's `all-resident`.
    #[default]
    AllResident,
}

impl ReflectionProbeStreamingMode {
    /// The variable's spelling of this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::AllResident => "all-resident",
        }
    }
}

impl std::fmt::Display for ReflectionProbeStreamingMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The variable naming the mode.
pub const REFLECTION_PROBE_STREAMING_VAR: &str = "POSTRETRO_REFLECTION_PROBE_STREAMING";

/// Resolve the mode from the environment: unset, or `stream`, streams;
/// `all-resident` keeps every probe resident; anything else, or a value
/// that is not unicode, fails the load. Mirrors
/// `requested_lightmap_streaming_mode`.
pub fn requested_reflection_probe_streaming_mode()
-> Result<ReflectionProbeStreamingMode, PrlLoadError> {
    reflection_probe_streaming_mode_from(std::env::var(REFLECTION_PROBE_STREAMING_VAR))
}

/// [`requested_reflection_probe_streaming_mode`] over one read of the
/// variable, so tests need not mutate the process environment.
pub fn reflection_probe_streaming_mode_from(
    value: Result<String, std::env::VarError>,
) -> Result<ReflectionProbeStreamingMode, PrlLoadError> {
    match value {
        Err(std::env::VarError::NotPresent) => Ok(ReflectionProbeStreamingMode::Stream),
        Ok(value) if value == "stream" => Ok(ReflectionProbeStreamingMode::Stream),
        Ok(value) if value == "all-resident" => Ok(ReflectionProbeStreamingMode::AllResident),
        Ok(value) => Err(mode_error(format!(
            "{REFLECTION_PROBE_STREAMING_VAR} must be `all-resident` or `stream`, got `{value}`"
        ))),
        Err(std::env::VarError::NotUnicode(_)) => Err(mode_error(format!(
            "{REFLECTION_PROBE_STREAMING_VAR} is not unicode"
        ))),
    }
}

fn mode_error(message: String) -> PrlLoadError {
    PrlLoadError::SectionValidation {
        section: "reflection probe streaming",
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Unset resolves to stream; each spelling resolves to its mode; any other
    // value, or one that is not unicode, is a load error naming the variable.
    #[test]
    fn the_probe_mode_resolves_unset_to_stream_and_refuses_unknown_values() {
        use ReflectionProbeStreamingMode::*;
        let resolve = |value| reflection_probe_streaming_mode_from(value);
        assert_eq!(
            resolve(Err(std::env::VarError::NotPresent)).unwrap(),
            Stream
        );
        assert_eq!(resolve(Ok("stream".into())).unwrap(), Stream);
        assert_eq!(resolve(Ok("all-resident".into())).unwrap(), AllResident);
        for bad in ["", "off", "All-Resident", "stream "] {
            let error = resolve(Ok(bad.into())).expect_err(bad).to_string();
            assert!(error.contains(REFLECTION_PROBE_STREAMING_VAR), "{error}");
            assert!(error.contains(&format!("`{bad}`")), "{error}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let raw = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
            let error = resolve(Err(std::env::VarError::NotUnicode(raw)))
                .expect_err("not unicode")
                .to_string();
            assert!(error.contains("not unicode"), "{error}");
        }
        assert_eq!(ReflectionProbeStreamingMode::default(), AllResident);
        assert_eq!(AllResident.to_string(), "all-resident");
    }
}
