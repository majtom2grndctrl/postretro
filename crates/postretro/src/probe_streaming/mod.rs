//! App-side reflection-probe residency policy: which compile-time probes each
//! class's pool holds, from cell-graph demand alone. Wgpu-free; it plans, and
//! the session hands its plans to the issuer, the drain and the renderer.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

pub(crate) mod controller;
pub(crate) mod demand;
pub(crate) mod drain;
pub(crate) mod plan_budget;
pub(crate) mod reads;
pub(crate) mod route;
pub(crate) mod tables;

#[cfg(test)]
mod controller_tests;
#[cfg(test)]
mod demand_tests;
#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod plan_budget_tests;
#[cfg(test)]
mod reads_tests;
#[cfg(test)]
mod source_pin_tests;
#[cfg(test)]
mod tables_tests;
#[cfg(test)]
mod test_fixtures;

use thiserror::Error;

use crate::streaming::drain_budget::DrainClass;
use crate::streaming::request::ReadTier;

/// Seconds a planned probe stays after it leaves demand: the SH
/// controller's window, so every streamed resource ages alike. Timed from
/// when the probe left demand, never from when the camera entered a cell.
pub(crate) const PROBE_HYSTERESIS_SECONDS: f64 = 2.0;

/// A permit covers one probe-class read from request until its batch lands,
/// or a drain drops it. One install is a whole record, 14 KiB to 768 KiB by
/// class and tile size, so sixteen keep a drain fed without holding many
/// records, in hand or waiting on the stream thread.
pub(crate) const MAX_PROBE_STREAM_PERMITS: usize = 16;
/// Band (optional) reads stop once this many permits are held: half, as SH's
/// band, so prefetch never keeps a mandatory read from submitting.
pub(crate) const MAX_OPTIONAL_PROBE_STREAM_PERMITS: usize = MAX_PROBE_STREAM_PERMITS / 2;

/// The permits a read of `class` may take: every permit for the mandatory
/// tier, half for the optional band.
pub(crate) const fn probe_permit_limit(class: DrainClass) -> usize {
    match class.tier() {
        ReadTier::Mandatory => MAX_PROBE_STREAM_PERMITS,
        ReadTier::Optional => MAX_OPTIONAL_PROBE_STREAM_PERMITS,
    }
}

#[derive(Debug, Error, PartialEq)]
pub(crate) enum ProbeStreamingError {
    #[error("reflection-probe streaming level data is invalid: {0}")]
    Level(String),
    #[error("reflection-probe streaming time must be finite, nonnegative, and monotonic")]
    NonMonotonicTime,
    #[error("reflection-probe streaming demand frame is invalid: {0}")]
    Frame(String),
}
