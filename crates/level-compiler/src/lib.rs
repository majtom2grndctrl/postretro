// Public compiler helpers used by workspace tools and cross-crate bake tests.
// The compiler pipeline itself remains owned by the `prl-build` binary target.

// Test code may compare against std's maths: the ban on platform transcendentals
// (clippy.toml, development_guide.md §3.7) guards what bakes bytes.
#![cfg_attr(test, allow(clippy::disallowed_methods))]

/// Only the area-light emitter shape, which `map_data::MapLight` carries; the
/// maths that bakes it needs ray traversal, which only the binary builds.
// The library compiles the type but runs no stage that builds or reads one.
#[allow(dead_code)]
pub(crate) mod area_light {
    pub(crate) mod emitter;
}
/// Deterministic transcendentals; the library's modules call a few of them.
#[allow(dead_code)]
pub(crate) mod bake_math;
pub mod bc5;
/// BC6H block decode, so cross-bake tests read the colour tiles a build emits.
pub mod bc6h;
pub mod cache;
/// The part of `format` this library exposes: the Quake angle and point-origin
/// converters, so placement tests in other crates build entity poses through
/// the compiler's own conversion points, and the point, spot and sun light
/// translation.
pub mod format {
    pub mod quake_map {
        pub mod angles;
        pub mod entity_origin;
        /// The build's own per-light translation. The map tool runs each point,
        /// spot and sun light it writes through it, so the tool and the build
        /// cannot diverge (`context/lib/build_pipeline.md` §Edit verbs).
        pub mod light;
    }
}
pub mod geometry;
pub mod geometry_utils;
pub mod map_data;
pub mod map_format;
/// The parser fills it, and only the binary builds the parser.
#[allow(dead_code)]
pub(crate) mod member_groups;
pub(crate) mod mover_pose;
/// Public so that the map tool can judge a reference by the build's own rule.
pub mod name_scope;
pub mod navmesh_bake;
pub mod partition;
pub mod texture_mips;
/// The model bake checks its siblings' colour space; only the binary walks a
/// texture root.
#[allow(dead_code)]
pub(crate) mod texture_validation;

// `texture_mips` derives bounce stats while it bakes, so the library needs this
// module; the parent's footprint sampler serves reflection capture, which only
// the binary builds.
pub mod surface_materials {
    pub mod stats;
}

#[cfg(test)]
mod planar_map_key_gate_tests;
