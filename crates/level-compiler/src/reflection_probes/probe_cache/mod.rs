// Reflection-probe per-probe cache: each probe's identity key, hit-face summary, derived inputs and entry.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

mod derived;
mod entry;
mod fold;
mod identity;
mod lookup;
mod summary;

pub(super) use derived::DerivedScene;
pub(super) use identity::IdentityScene;
pub(super) use lookup::{Lookup, ProbeCache, Served};
