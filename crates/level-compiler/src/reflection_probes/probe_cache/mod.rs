// Reflection-probe per-probe cache: each probe's ray and identity keys, hit-face summary, derived inputs and entry.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

mod derived;
mod entry;
mod fold;
mod identity;
mod lookup;
mod summary;

pub(super) use derived::DerivedScene;
pub(in crate::reflection_probes) use entry::entry_bytes;
pub(in crate::reflection_probes) use fold::Fold;
pub(super) use identity::IdentityScene;
pub(super) use lookup::{Lookup, ProbeCache, Served};
pub(in crate::reflection_probes) use summary::HitFaceSummary;
