// Reflection-probe primary-ray records: what each probe's rays reached, the geometry they were traced against, and the judge and re-shade that reuse them.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)
//
// IP fences (owner, binding): a record names only what a ray reached, its
// outcome kind and triangle, and for a fill the side that set its distance
// and, when different, the side that shaded it. No texture, material,
// normal, colour, distance or per-light value; shadow rays re-trace and are
// never recorded. Re-shade runs only in the compiler and equals a cold
// capture, rewriting a probe's tile whole within one compile. Nothing that
// writes PRL or runs in the engine reads a record, summary or snapshot.

mod cache_line;
mod judge;
mod plan;
mod price;
mod record;
mod resolve;
mod snapshot;
mod source;

pub(super) use cache_line::{PartTally, WorkCounts, log_cache_line};
pub(super) use judge::{Judgement, judge_row};
pub(crate) use plan::{CaptureWhy, ProbeWork};
pub(super) use plan::{Plan, RecordedProbe};
pub(super) use price::RecordAdmission;
pub(super) use record::{ProbeRecordSet, RowRecords, rays_per_row};
pub(super) use resolve::ProbeResolver;
pub(super) use snapshot::{CurrentGeometry, Snapshots, Stamp};
pub(super) use source::{Recorded, Recording, RowWork};
