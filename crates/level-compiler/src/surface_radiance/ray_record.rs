// SH ray records: each fixed later-bounce and gather ray's hit triangle, and the re-trace test.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Ray traversal
//
// A record is a memoised ray cast, (sample, fixed ray index, baseline
// geometry digest) → hit triangle, 4 B per ray. It names no patch, sample or
// light, and never chooses or weights a ray: the rays are the cold bake's own
// fixed sets. Nothing that writes PRL reads one.

mod baseline;
mod driver;
mod record;
mod resolve;
mod retrace;

pub(crate) use driver::run_ray_record_probe;

#[cfg(test)]
mod tests;
