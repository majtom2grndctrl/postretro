// Test-only bake cost counters and gather-direction records, per thread over a dedicated pool.
// See: context/lib/testing_guide.md §3 (Resource bounds)

use std::cell::Cell;
use std::ops::Add;

use crate::digest::DigestSubject;

/// What one bake spent, by unit of work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BakeCounts {
    /// Visibility segments traced (`segment_clear` in the SH and lightmap
    /// tracers): every shadow ray, whatever traced it.
    pub(crate) shadow_rays: u64,
    /// Probe gather rays (`sh_bake::gather_hit`).
    pub(crate) gather_rays: u64,
    /// Later-bounce gather rays from patches (`sh_bake::bounce_hit`).
    pub(crate) bounce_rays: u64,
    /// Ray records resolved in the current geometry
    /// (`surface_radiance::ray_record::resolve::reevaluate`), patch and probe.
    pub(crate) record_resolves: u64,
    /// Gather hits that read the surface radiance cache's patches.
    pub(crate) patch_lookups: u64,
    /// Patch-direct light evaluations: one per (patch, light) a layer shades.
    pub(crate) patch_light_evaluations: u64,
    /// Per-light layers shaded (a miss, or no cache).
    pub(crate) layers_shaded: u64,
    /// Per-light layers served from the build cache.
    pub(crate) layers_cached: u64,
    /// Mover pose memo reads failed at their slot by the test seam
    /// (`MoverBounceRequest::fail_read_back`): each such pose bakes there.
    pub(crate) read_backs_failed: u64,
    /// Layer cache reads and writes attempted.
    pub(crate) layer_cache_io: u64,
    /// Layer cache reads and writes attempted on a thread holding a governor
    /// permit: must stay zero.
    pub(crate) layer_cache_io_under_permit: u64,
    /// Gathered-volume (id-34 entry) cache reads and writes attempted.
    pub(crate) volume_cache_io: u64,
    /// Gathered-volume cache reads and writes attempted on a thread holding a
    /// governor permit: must stay zero.
    pub(crate) volume_cache_io_under_permit: u64,
    /// BVH tracing cost of occlusion segments: every bake tracer's
    /// `segment_clear`, the lead-in and embedded-emitter test, and
    /// reflection-probe shadow rays.
    pub(crate) shadow_trace: TraceCounts,
    /// BVH tracing cost of closest-hit rays: SH gather and bounce rays and
    /// reflection-probe primary rays.
    pub(crate) gather_trace: TraceCounts,
    /// Stage-key digests taken (`crate::digest`), by subject.
    pub(crate) digests: DigestCounts,
    /// Probe grids laid out (`sh_bake::probe_grid_layout_of`).
    pub(crate) probe_grid_layouts: u64,
    /// Portal graphs the affinity flood built (`AffinityFlood::new`).
    pub(crate) portal_graphs: u64,
    /// Lights the affinity flood flooded through the portal graph.
    pub(crate) light_floods: u64,
    /// Affinity cells the flood located in the BSP.
    pub(crate) cells_located: u64,
    /// Affinity decompositions run, and the lights they decomposed: what
    /// built a portal graph and flooded each light before the shared flood.
    pub(crate) decompositions: u64,
    pub(crate) decomposed_lights: u64,
    /// SH analysis passes run in full (not served by the memo).
    pub(crate) sh_analyses: u64,
    /// Direct SH (id 35) probe tiles packed (not served by the section memo).
    pub(crate) direct_sh_probe_packs: u64,
}

/// Digests taken, by what they were taken of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DigestCounts([u32; DigestSubject::COUNT]);

impl DigestCounts {
    const ZERO: Self = Self([0; DigestSubject::COUNT]);

    pub(crate) fn add(&mut self, subject: DigestSubject) {
        self.0[subject.slot()] += 1;
    }

    pub(crate) fn of(&self, subject: DigestSubject) -> u32 {
        self.0[subject.slot()]
    }
}

impl Add for DigestCounts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(std::array::from_fn(|slot| self.0[slot] + other.0[slot]))
    }
}

/// What tracing one kind of ray cost, by unit of work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TraceCounts {
    /// Rays traced.
    pub(crate) rays: u64,
    /// BVH node boxes the ray query tested.
    pub(crate) box_tests: u64,
    /// Leaves the traversal yielded.
    pub(crate) leaf_visits: u64,
    /// Triangle hit tests run, the occluder cache's included.
    pub(crate) triangle_tests: u64,
    /// Hit tests rejected on the determinant alone.
    pub(crate) det_rejections: u64,
}

impl TraceCounts {
    const ZERO: Self = Self {
        rays: 0,
        box_tests: 0,
        leaf_visits: 0,
        triangle_tests: 0,
        det_rejections: 0,
    };
}

impl Add for TraceCounts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            rays: self.rays + other.rays,
            box_tests: self.box_tests + other.box_tests,
            leaf_visits: self.leaf_visits + other.leaf_visits,
            triangle_tests: self.triangle_tests + other.triangle_tests,
            det_rejections: self.det_rejections + other.det_rejections,
        }
    }
}

/// Which trace tally a ray's work lands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RayKind {
    Shadow,
    Gather,
}

impl Add for BakeCounts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            shadow_rays: self.shadow_rays + other.shadow_rays,
            gather_rays: self.gather_rays + other.gather_rays,
            bounce_rays: self.bounce_rays + other.bounce_rays,
            record_resolves: self.record_resolves + other.record_resolves,
            patch_lookups: self.patch_lookups + other.patch_lookups,
            patch_light_evaluations: self.patch_light_evaluations + other.patch_light_evaluations,
            layers_shaded: self.layers_shaded + other.layers_shaded,
            layers_cached: self.layers_cached + other.layers_cached,
            read_backs_failed: self.read_backs_failed + other.read_backs_failed,
            layer_cache_io: self.layer_cache_io + other.layer_cache_io,
            layer_cache_io_under_permit: self.layer_cache_io_under_permit
                + other.layer_cache_io_under_permit,
            volume_cache_io: self.volume_cache_io + other.volume_cache_io,
            volume_cache_io_under_permit: self.volume_cache_io_under_permit
                + other.volume_cache_io_under_permit,
            shadow_trace: self.shadow_trace + other.shadow_trace,
            gather_trace: self.gather_trace + other.gather_trace,
            digests: self.digests + other.digests,
            probe_grid_layouts: self.probe_grid_layouts + other.probe_grid_layouts,
            portal_graphs: self.portal_graphs + other.portal_graphs,
            light_floods: self.light_floods + other.light_floods,
            cells_located: self.cells_located + other.cells_located,
            decompositions: self.decompositions + other.decompositions,
            decomposed_lights: self.decomposed_lights + other.decomposed_lights,
            sh_analyses: self.sh_analyses + other.sh_analyses,
            direct_sh_probe_packs: self.direct_sh_probe_packs + other.direct_sh_probe_packs,
        }
    }
}

thread_local! {
    static COUNTS: Cell<BakeCounts> = const {
        Cell::new(BakeCounts {
            shadow_rays: 0,
            gather_rays: 0,
            bounce_rays: 0,
            record_resolves: 0,
            patch_lookups: 0,
            patch_light_evaluations: 0,
            layers_shaded: 0,
            layers_cached: 0,
            read_backs_failed: 0,
            layer_cache_io: 0,
            layer_cache_io_under_permit: 0,
            volume_cache_io: 0,
            volume_cache_io_under_permit: 0,
            shadow_trace: TraceCounts::ZERO,
            gather_trace: TraceCounts::ZERO,
            digests: DigestCounts::ZERO,
            probe_grid_layouts: 0,
            portal_graphs: 0,
            light_floods: 0,
            cells_located: 0,
            decompositions: 0,
            decomposed_lights: 0,
            sh_analyses: 0,
            direct_sh_probe_packs: 0,
        })
    };
    static RAY_KIND: Cell<RayKind> = const { Cell::new(RayKind::Shadow) };
}

/// Add to this thread's tally. Every thread counts; only [`counted`] reads.
pub(crate) fn bump(update: impl FnOnce(&mut BakeCounts)) {
    COUNTS.with(|counts| {
        let mut current = counts.get();
        update(&mut current);
        counts.set(current);
    });
}

/// Start one ray of `kind` on this thread: later [`bump_trace`] calls land
/// in its tally until the next ray starts. Tracers never nest a ray inside
/// another's traversal.
pub(crate) fn begin_ray(kind: RayKind) {
    RAY_KIND.with(|current| current.set(kind));
    bump_trace(|trace| trace.rays += 1);
}

/// Add to the tally of the ray this thread is tracing.
pub(crate) fn bump_trace(update: impl FnOnce(&mut TraceCounts)) {
    let kind = RAY_KIND.with(Cell::get);
    bump(|counts| match kind {
        RayKind::Shadow => update(&mut counts.shadow_trace),
        RayKind::Gather => update(&mut counts.gather_trace),
    });
}

fn take() -> BakeCounts {
    COUNTS.with(Cell::take)
}

/// Run `work` on a fresh pool of `threads` workers and return what it spent,
/// summed over the pool's threads. The pool runs no other test's work, so
/// the sum is exactly this bake's, and integer sums do not depend on which
/// worker ran what.
pub(crate) fn counted<R: Send>(threads: usize, work: impl FnOnce() -> R + Send) -> (R, BakeCounts) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("counting pool");
    pool.broadcast(|_| take());
    let result = pool.install(work);
    let counts = pool
        .broadcast(|_| take())
        .into_iter()
        .fold(BakeCounts::default(), Add::add);
    (result, counts)
}

/// Which gather traced a recorded direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Gather {
    /// The SH probe gather; the index is the probe's.
    Probe,
    /// A later-bounce patch gather; the index is the patch's seed id.
    Patch,
}

/// One traced gather ray: the gather, its probe or patch, the ray's index in
/// the direction set, and the world direction's bits.
pub(crate) type TracedDirection = (Gather, u64, u32, [u32; 3]);

thread_local! {
    static DIRECTIONS: std::cell::RefCell<Option<Vec<TracedDirection>>> =
        const { std::cell::RefCell::new(None) };
}

/// Record one gather ray on this thread, when [`directions_traced`] runs it.
pub(crate) fn record_direction(gather: Gather, index: u64, ray: u32, dir: glam::Vec3) {
    DIRECTIONS.with(|directions| {
        if let Some(directions) = directions.borrow_mut().as_mut() {
            directions.push((gather, index, ray, dir.to_array().map(f32::to_bits)));
        }
    });
}

/// Run `work` on a fresh pool of `threads` workers and return every gather
/// direction it traced, sorted, with repeats (a later bounce re-traces its
/// patch's set) kept.
pub(crate) fn directions_traced<R: Send>(
    threads: usize,
    work: impl FnOnce() -> R + Send,
) -> (R, Vec<TracedDirection>) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("recording pool");
    pool.broadcast(|_| DIRECTIONS.with(|directions| *directions.borrow_mut() = Some(Vec::new())));
    let result = pool.install(work);
    let mut traced: Vec<TracedDirection> = pool
        .broadcast(|_| DIRECTIONS.with(|directions| directions.borrow_mut().take()))
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    traced.sort_unstable();
    (result, traced)
}
