// The static stage's embedded-emitter warnings, merged with the probe-point bakes' flags.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Embedded emitters)

use crate::light_namespaces::StaticBakedLights;
use crate::texel_footprint::EmbeddedEmitters;

/// Warn each static light flagged by this stage's emitter test (`texels`,
/// keyed by source index) or by the probe-point bakes' test (`probes`, keyed
/// by position in `static_lights`,
/// [`crate::direct_sh_bake::probe_point_emitters`]), once, on the caller
/// thread. The probe stages run first and do not warn, so
/// a light only they flag still warns here.
pub(super) fn warn_embedded_emitters(
    texels: &EmbeddedEmitters,
    probes: &EmbeddedEmitters,
    static_lights: &StaticBakedLights<'_>,
    light_source_labels: &[String],
) {
    let entries = static_lights.entries();
    // Source indices ascend with position in the static namespace.
    let probes = probes.rekeyed(|position| entries[position].source_index);
    EmbeddedEmitters::warn(
        "static",
        texels,
        &probes,
        |source| {
            entries
                .binary_search_by_key(&source, |entry| entry.source_index)
                .ok()
                .map(|at| entries[at].light)
        },
        |source| light_source_labels.get(source).map(String::as_str),
    );
}
