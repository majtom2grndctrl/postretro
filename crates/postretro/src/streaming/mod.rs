//! Resource-neutral streaming layer every load and streamed resource shares:
//! one read issuer, one decode pool, one drain budget.
//! See: context/lib/rendering_pipeline.md §"Cluster SH residency"

pub(crate) mod cell_demand;
pub(crate) mod cluster_hints;
pub(crate) mod decode_pool;
pub(crate) mod drain_budget;
pub(crate) mod held_bytes;
pub(crate) mod issuer;
pub(crate) mod issuer_busy;
pub(crate) mod latency_histogram;
pub(crate) mod load;
#[cfg(test)]
pub(crate) mod load_test_fixture;
#[cfg(test)]
mod load_tests;
mod pending_reads;
#[cfg(test)]
pub(crate) mod read_gate_test_fixture;
pub(crate) mod read_route;
pub(crate) mod request;
pub(crate) mod schedule;
pub(crate) mod shared_drain;
pub(crate) mod stream_io;
pub(crate) mod target_set;
