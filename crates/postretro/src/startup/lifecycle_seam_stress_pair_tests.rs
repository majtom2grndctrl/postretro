//! The baked stress pair crossed at the engine's own memory target: two levels
//! that do not fit it whole, on an offscreen renderer, from the first alone to
//! the second alone. The only levels whose mask pools stand above the smallest
//! the engine makes, so the only ones a mask shrink can be seen on. Every step
//! and every pool change prints what it held.
//! See: content/dev/maps/stress-seam.README.md · context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use std::collections::BTreeMap;

use postretro_level_format::cell_residency_set::DEFAULT_LEAD;
use postretro_level_format::memory_target::{GPU_MEMORY_TARGET_BYTES, SHARED_DEVICE_BYTES};
use postretro_memory::{Family, HighWaterRead, Lifetime, MemorySnapshot};
use postretro_renderer::WeighedChange;

use super::super::pair::LevelStaging;
use super::walk::{SeamSizes, whole_map, window, windowed};
use super::*;
use crate::render::{GuardedPools, MemoryReads};

/// Far past what any step takes: the levels hold hundreds of megabytes each.
const STEP_PATIENCE: Duration = Duration::from_secs(300);

/// Frames a level stays held, and a level entered stays in its seam's region.
const HOLD: usize = 120;

/// `name` as last baked from its map. A missing or an older bake fails here:
/// skipped, the crossing would read as proved.
fn baked(name: &'static str) -> CommitCase {
    let maps = dev_content_root().join("maps");
    let [source, map] = ["map", "prl"].map(|kind| maps.join(format!("{name}.{kind}")));
    let bake = format!(
        "bake it with `cargo run --release -p postretro-level-compiler --bin prl-build -- \
         content/dev/maps/{name}.map --no-tui -o content/dev/maps/{name}.prl`"
    );
    let changed = |file: &Path| std::fs::metadata(file).and_then(|found| found.modified());
    let source = changed(&source).unwrap_or_else(|error| panic!("{name}.map: {error}"));
    let built = changed(&map).unwrap_or_else(|error| panic!("{name}.prl: {error}; {bake}"));
    assert!(
        built >= source,
        "{name}.prl is older than its map, so it may lack what the map has now; {bake}"
    );
    CommitCase {
        label: name,
        map,
        prm_root: dev_prm_root(),
        content_root: dev_content_root(),
        edit_world: None,
        edit_hand_out: None,
        models: &[],
        frame: false,
        _keep: Box::new(()),
    }
}

/// Layers of the lightmap and mask pools, and dense SH slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PoolSizes {
    lightmap: u32,
    mask: u32,
    sh: u32,
}

/// What a level's file says of the crossing: its one seam, the cells an eye is
/// put in, each the neediest of its kind, and the sizes its pools take.
#[derive(Debug, Clone)]
struct Side {
    seam: String,
    /// Where the level beyond the seam is wanted.
    region: u32,
    /// In the window, a hop past the region.
    hop_ring: u32,
    /// Past the window.
    far: u32,
    whole: PoolSizes,
    window: PoolSizes,
}

impl Side {
    fn of_level(world: &LevelWorld, sizes: fn(&LevelWorld, &str) -> SeamSizes) -> Self {
        let windows = world.seam_windows.as_ref();
        let windows = windows.expect("its bake stores its seam's window: bake it again");
        let [record] = &windows.records[..] else {
            panic!("one seam, not {}", windows.records.len());
        };
        let seam = world.seams.seams[record.seam_index as usize].name.clone();
        let residency = world.cell_residency_set.as_ref().expect("it stores id 51");
        let needs = |cell: u32| {
            let needed = residency.entries_for(cell as usize).iter();
            needed.filter(|entry| entry.lead <= DEFAULT_LEAD).count()
        };
        let neediest = |what: &str, holds: &dyn Fn(u32) -> bool| {
            let open = (0..world.cells.len() as u32).filter(|&cell| {
                let data = &world.cells[cell as usize];
                data.is_drawable && !data.is_solid && !data.is_exterior && holds(cell)
            });
            open.max_by_key(|&cell| needs(cell))
                .unwrap_or_else(|| panic!("no open cell {what}"))
        };
        let in_region = |cell: u32| record.region_cells.contains(&cell);
        let in_window = |cell: u32| record.window_cells.contains(&cell);
        let region = neediest("in the region", &in_region);
        let hop_ring = neediest("in the hop ring", &|cell| {
            in_window(cell) && !in_region(cell)
        });
        let far = neediest("past the window", &|cell| !in_window(cell));
        assert!(needs(far) > needs(region), "the hall is the dense place");

        let sizes = sizes(world, &seam);
        let lightmap = windowed(world).lightmap.unwrap();
        let whole_masks = lightmap.layers_at(whole_map(world).0).mask;
        let window_masks = lightmap.layers_at(window(world, &seam).0).mask;
        let with_masks = |(lightmap, sh), mask| PoolSizes { lightmap, mask, sh };
        Self {
            region,
            hop_ring,
            far,
            whole: with_masks(sizes.whole, whole_masks),
            window: with_masks(sizes.window, window_masks),
            seam,
        }
    }
}

/// `sizes` go from one to the other with nothing between: the lightmap's two
/// pools each at once, and SH only after both.
fn assert_in_turn(sizes: &[PoolSizes], from: PoolSizes, to: PoolSizes) {
    assert_eq!((sizes.first(), sizes.last()), (Some(&from), Some(&to)));
    for now in sizes {
        let lightmaps = [now.lightmap, now.mask];
        assert!(
            [from.lightmap, to.lightmap].contains(&now.lightmap)
                && [from.mask, to.mask].contains(&now.mask)
                && (now.sh == from.sh || (now.sh == to.sh && lightmaps == [to.lightmap, to.mask])),
            "{sizes:?}"
        );
    }
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

/// When a step or a change began, and what the ledger held just before.
#[derive(Debug, Clone, Copy)]
struct Begun {
    held: u64,
    at: Instant,
    frames: usize,
    /// The most held since, by the ledger's own peak.
    peak: u64,
}

impl Begun {
    fn at(held: u64) -> Self {
        Self {
            held,
            at: Instant::now(),
            frames: 0,
            peak: held,
        }
    }

    fn see(&mut self, peak: u64) {
        self.frames += 1;
        self.peak = self.peak.max(peak);
    }

    fn took(&self) -> String {
        let seconds = self.at.elapsed().as_secs_f64();
        format!("{} frames, {seconds:.2} s", self.frames)
    }
}

struct Stress {
    pair: Pair,
    /// The levels as printed, in the order they came.
    named: Vec<(LevelSetId, &'static str)>,
    /// The load beside, as printed, and whether its first pools are over.
    beside: Option<(&'static str, bool)>,
    /// What the ledger held as the last frame ended.
    now: MemorySnapshot,
    /// The change under way.
    change: Option<Begun>,
    /// The running level's pool sizes since last cleared, repeats left out.
    sizes: Vec<PoolSizes>,
    /// Nothing the eye draws may be missing: it has stood where it is since
    /// all of its needs were in.
    in_place: bool,
    /// Frames of this step that drew without something.
    missed: usize,
    most: Most,
}

/// The most of each figure the whole crossing saw.
#[derive(Debug, Default)]
struct Most {
    held: u64,
    /// With all that levels share on a screen.
    held_shared: u64,
    /// How far a change's peak went past its projection; under it, below 0.
    past_projection: Option<i64>,
    /// Each level's own streaming staging.
    staging: BTreeMap<&'static str, u64>,
}

impl Most {
    fn see_staging(&mut self, level: &'static str, bytes: u64) {
        let most = self.staging.entry(level).or_default();
        *most = bytes.max(*most);
    }
}

impl Stress {
    /// `case` alone and settled, the eye in its neediest cell, at the engine's
    /// own target.
    fn start(test: &str, case: &CommitCase) -> Option<(Self, Side)> {
        let mut pair = Pair::start_in(test, case, 0)?;
        pair.set_target(GPU_MEMORY_TARGET_BYTES);
        pair.staging = Some(LevelStaging::since(&pair.level_staging()));
        let side = Side::of_level(pair.app.level.as_ref().unwrap(), SeamSizes::left);
        let mut stress = Self {
            named: vec![(pair.running(), case.label)],
            beside: None,
            now: read(&pair),
            pair,
            change: None,
            sizes: Vec::new(),
            in_place: false,
            missed: 0,
            most: Most::default(),
        };
        stress.look_from(side.far);
        Some((stress, side))
    }

    fn begin(&mut self, seam: &str, beside: &CommitCase) {
        assert!(self.pair.begin_through(seam, beside));
        self.beside = Some((beside.label, false));
    }

    fn look_from(&mut self, cell: u32) {
        self.pair.eye = cell;
        self.in_place = false;
    }

    fn held(&self) -> u64 {
        self.now.families.iter().map(|row| row.bytes()).sum()
    }

    /// All `set` holds, `family`'s alone where one is named.
    fn level_bytes(&self, set: LevelSetId, family: Option<Family>) -> u64 {
        let rows = self.now.families.iter();
        let rows = rows.filter(|row| row.lifetime == set.lifetime());
        let rows = rows.filter(|row| family.is_none_or(|family| row.family == family));
        rows.map(|row| row.bytes()).sum()
    }

    fn sizes_of(&self, set: LevelSetId) -> PoolSizes {
        let renderer = self.pair.renderer();
        let layers = renderer.lightmap_stream_counters(set).unwrap().pool_layers;
        PoolSizes {
            lightmap: layers.lightmap,
            mask: layers.mask,
            sh: renderer
                .sh_residency_snapshot(set)
                .unwrap()
                .dense_slot_capacity,
        }
    }

    fn sizes_now(&self) -> PoolSizes {
        self.sizes_of(self.pair.running())
    }

    /// The running level at `sizes`, with no pool it replaced left.
    fn stands_at(&self, sizes: PoolSizes) -> bool {
        self.sizes_now() == sizes && !self.changing()
    }

    /// Any pool being made, or replaced and not gone.
    fn changing(&self) -> bool {
        let running = self.pair.running();
        let beside = held(&self.pair.app).then(|| held_set(&self.pair.app));
        let of_level = |set| self.pair.changing(set) > 0;
        of_level(running) || beside.is_some_and(of_level) || self.makes_first_pools()
    }

    fn loading_set(&self) -> Option<LevelSetId> {
        let stages = self.pair.app.level_loads.staged()?;
        stages.set()
    }

    /// The load beside has begun to make its pools.
    fn makes_first_pools(&self) -> bool {
        let made = self.beside.is_none_or(|(_, made)| made);
        let pools = |set| self.level_bytes(set, Some(Family::Lightmap));
        !made && self.loading_set().is_some_and(|set| pools(set) > 0)
    }

    /// `set` holds all its latest view needs.
    fn settled(&self, set: LevelSetId) -> bool {
        self.pair.app.settle_answer(Some(set)).0.settled()
    }

    /// Whether the last frame drew a block or a cluster that was not in.
    fn missing(&self) -> bool {
        let session = self.pair.app.session.as_ref().unwrap();
        let load = session.streaming.load(self.pair.running()).unwrap();
        let missed = [
            load.last_frame_lightmap_misses(),
            load.last_frame_sh_misses(),
        ];
        missed.iter().any(|missed| missed.expect("it streams") > 0)
    }

    fn frame(&mut self) {
        let held = self.held();
        let ended = self.pair.ended.len();
        self.pair.frame();
        self.now = read(&self.pair);
        if let Some((set, (name, _))) = self.loading_set().zip(self.beside)
            && self.named.iter().all(|(named, _)| *named != set)
        {
            self.named.push((set, name));
        }
        if self.pair.ended.len() > ended
            && self.pair.ended[ended].cause == ChangeCause::FirstAllocation
            && let Some((_, made)) = &mut self.beside
        {
            *made = true;
        }
        let peak = self.now.peaks.total_bytes;
        let changing = self.changing();
        if self.change.is_none() && (changing || self.pair.ended.len() > ended) {
            self.change = Some(Begun::at(held));
        }
        if let Some(change) = &mut self.change {
            change.see(peak);
        }
        if self.pair.ended.len() > ended {
            self.tell_weighed();
            // The next may have begun in this very frame.
            self.change = changing.then(|| Begun::at(self.held()));
        } else if !changing
            // Beside another level, the guard says so in its next frame.
            && !self.pair.renderer().guards_residency()
            && let Some(alone) = self.change.take()
        {
            self.tell_unweighed(alone);
        }
        for &(set, name) in &self.named {
            let staging = self.level_bytes(set, Some(Family::Staging));
            self.most.see_staging(name, staging);
        }

        let sizes = self.sizes_now();
        if self.sizes.last() != Some(&sizes) {
            self.sizes.push(sizes);
        }
        let missing = self.missing();
        assert!(
            !(self.in_place && missing),
            "what the eye draws in cell {} went missing at {sizes:?}",
            self.pair.eye
        );
        self.missed += usize::from(missing);
        self.in_place |= self.settled(self.pair.running());
    }

    /// What the guard let start and says is over. That it held no more than its
    /// projection, levels' own staging aside, `Pair::frame` has asserted.
    fn tell_weighed(&mut self) {
        let change = *self.pair.ended.last().unwrap();
        let during = self.pair.staged.last().expect("a staging for every change");
        let grown = during.unpriced_growth(&change);
        let levels: Vec<String> = during
            .bytes
            .iter()
            .map(|(level, (least, most))| {
                let name = self.name_of(*level);
                let grew = mib(most - least);
                format!("{name} {:.1} to {:.1}, +{grew:.1}", mib(*least), mib(*most))
            })
            .collect();
        let WeighedChange {
            projected_bytes,
            peak_bytes,
            ..
        } = change;
        let begun = self.change.expect("it was seen under way");
        println!(
            "  {:?} of {}'s {:?} pools: held {:.1} before, projected {:.1}, peak {:.1} of {:.1} \
             MiB; {:.1} past its projection, with {:.1} more in levels' own streaming staging \
             ({}); {}",
            change.cause,
            self.name_of(change.change.set.lifetime()),
            change.change.pools,
            mib(begun.held),
            mib(projected_bytes),
            mib(peak_bytes),
            mib(GPU_MEMORY_TARGET_BYTES),
            mib(peak_bytes.saturating_sub(projected_bytes)),
            mib(grown),
            levels.join(", "),
            begun.took(),
        );
        // Seen within its frames too, where a drain gives back what it took.
        let levels = during.bytes.iter();
        let seen: Vec<_> = levels
            .map(|(&level, &(_, most))| (self.name_of(level), most))
            .collect();
        for (level, most) in seen {
            self.most.see_staging(level, most);
        }
        let past = peak_bytes as i64 - projected_bytes as i64;
        self.most.past_projection = Some(past).max(self.most.past_projection);
        assert!(peak_bytes <= GPU_MEMORY_TARGET_BYTES, "{change:?}");
    }

    /// A change of a level alone, which nothing weighs.
    fn tell_unweighed(&self, begun: Begun) {
        println!(
            "  unweighed, to {:?}: held {:.1} before, peak {:.1} MiB; {}",
            self.sizes_now(),
            mib(begun.held),
            mib(begun.peak),
            begun.took(),
        );
    }

    fn name_of(&self, level: Lifetime) -> &'static str {
        let named = self.named.iter().find(|(set, _)| set.lifetime() == level);
        named.map_or("another level", |(_, name)| name)
    }

    /// Frames, one at least, until `done`: one line of what they held.
    fn step(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let mut begun = Begun::at(self.held());
        self.missed = 0;
        loop {
            self.frame();
            begun.see(self.now.peaks.total_bytes);
            if done(self) {
                break;
            }
            assert!(
                begun.at.elapsed() < STEP_PATIENCE,
                "{what}: never happened; eye in {}, at {:?}, settle {}, {:?}",
                self.pair.eye,
                self.sizes_now(),
                self.pair
                    .app
                    .settle_answer(Some(self.pair.running()))
                    .0
                    .describe(),
                self.pair.app.level_loads,
            );
        }
        let device: u64 = {
            let rows = self.now.families.iter();
            let rows = rows.filter(|row| row.lifetime == Lifetime::Device);
            rows.map(|row| row.bytes()).sum()
        };
        // The offscreen target is small and few lights cast: on a screen the
        // levels share more.
        let shared_whole = begun.peak + SHARED_DEVICE_BYTES.saturating_sub(device);
        self.most.held = self.most.held.max(begun.peak);
        self.most.held_shared = self.most.held_shared.max(shared_whole);
        println!(
            "{what}: {}; held {:.1} before and {:.1} after, peak {:.1} of {:.1} MiB ({:.1} with \
             all that levels share); {} frames drew without something",
            begun.took(),
            mib(begun.held),
            mib(self.held()),
            mib(begun.peak),
            mib(GPU_MEMORY_TARGET_BYTES),
            mib(shared_whole),
            self.missed,
        );
        for &(set, name) in &self.named {
            let all = self.level_bytes(set, None);
            if all > 0 {
                let of = |family| mib(self.level_bytes(set, Some(family)));
                println!(
                    "    {name}: {:.1} MiB, of it lightmap and masks {:.1}, SH {:.1}, its own \
                     streaming staging {:.1}",
                    mib(all),
                    of(Family::Lightmap),
                    of(Family::Sh),
                    of(Family::Staging),
                );
            }
        }
        assert!(
            begun.peak <= GPU_MEMORY_TARGET_BYTES,
            "{what}: past the target"
        );
    }

    fn tell_most(&self) {
        let staging = self.most.staging.iter();
        let staging = staging.map(|(name, &bytes)| format!("{name} {:.1}", mib(bytes)));
        let signed = |bytes: i64| bytes as f64 / f64::from(1 << 20);
        println!(
            "over the crossing: {:.1} MiB left under the target at the least ({:.1} with all that \
             levels share); a change's peak against its projection, {:+.1} at the most; levels' \
             own streaming staging, {}",
            signed(GPU_MEMORY_TARGET_BYTES as i64 - self.most.held as i64),
            signed(GPU_MEMORY_TARGET_BYTES as i64 - self.most.held_shared as i64),
            signed(self.most.past_projection.expect("the guard let some start")),
            staging.collect::<Vec<_>>().join(", "),
        );
    }

    fn hold(&mut self, what: &str) {
        let left = std::cell::Cell::new(HOLD);
        self.step(what, |_| {
            left.set(left.get() - 1);
            left.get() == 0
        });
    }

    /// Every change the guard has ended since the last look.
    fn ended(&mut self) -> Vec<(ChangeCause, LevelSetId, GuardedPools)> {
        let ended = std::mem::take(&mut self.pair.ended);
        self.pair.staged.clear();
        ended
            .into_iter()
            .map(|over| (over.cause, over.change.set, over.change.pools))
            .collect()
    }

    /// Planned resizes of the running level's lightmap and mask pools, down and
    /// up. No demand grew either.
    fn resizes(&self) -> [PerPool<u64>; 2] {
        let counters = self.pair.renderer();
        let counters = counters
            .lightmap_stream_counters(self.pair.running())
            .unwrap();
        assert_eq!(counters.growths, PerPool::default());
        [counters.shrinks, counters.regrows]
    }
}

/// What the ledger holds, and its peak since the last read. No playback runs
/// here, whose windows these reads would otherwise close.
fn read(pair: &Pair) -> MemorySnapshot {
    pair.renderer().memory_snapshot_with(MemoryReads {
        high_water: HighWaterRead::TakeWindow,
        ..MemoryReads::default()
    })
}

// The eye draws its own cell alone, which leaves nothing out: a cell's baked
// residency set holds all it can see, and all that streaming's lead reaches.
#[test]
#[ignore = "needs both stress maps baked: cargo run --release -p postretro-level-compiler \
            --bin prl-build -- content/dev/maps/stress-seam-a.map --no-tui -o \
            content/dev/maps/stress-seam-a.prl, then the same for stress-seam-b"]
fn two_levels_too_big_to_hold_whole_cross_within_the_engines_own_target() {
    let test = "two_levels_too_big_to_hold_whole_cross_within_the_engines_own_target";
    let (case_a, case_b) = (baked("stress-seam-a"), baked("stress-seam-b"));
    let Some((mut stress, a)) = Stress::start(test, &case_a) else {
        return;
    };
    let capture = LogCapture::start();
    let level_a = stress.pair.running();
    assert!(a.window.lightmap < a.whole.lightmap && a.window.mask < a.whole.mask);
    assert!(a.window.sh < a.whole.sh);
    println!("stress-seam-a: {a:?}");
    stress.step("A whole, the eye in its hall", |stress| {
        stress.settled(level_a)
    });
    assert!(stress.stands_at(a.whole));
    let whole_a = stress.level_bytes(level_a, None);

    stress.look_from(a.region);
    stress.step("the eye into A's region", |stress| stress.settled(level_a));
    stress.sizes.clear();
    stress.begin(&a.seam, &case_b);
    stress.step("B made beside A at window size", |stress| {
        let loads = &stress.pair.app.level_loads;
        assert!(loads.beside_active(), "nothing lets go of the load");
        held(&stress.pair.app)
    });
    let level_b = held_set(&stress.pair.app);
    assert_in_turn(&stress.sizes, a.whole, a.window);
    assert_eq!(
        stress.ended(),
        [
            // The lightmap pool, then the mask pool, each a change of its own.
            (ChangeCause::Shrink, level_a, GuardedPools::Lightmap),
            (ChangeCause::Shrink, level_a, GuardedPools::Lightmap),
            (ChangeCause::Shrink, level_a, GuardedPools::Sh),
            (ChangeCause::FirstAllocation, level_b, GuardedPools::First),
        ]
    );
    let once = PerPool::from_fn(|_| 1);
    assert_eq!(stress.resizes(), [once, PerPool::default()]);
    let b = {
        let bundle = stress.pair.app.level_loads.held_bundle().unwrap();
        Side::of_level(&bundle.world, SeamSizes::entered)
    };
    println!("stress-seam-b: {b:?}");
    assert_eq!(b.seam, a.seam, "one seam, in both maps");
    assert_eq!(stress.sizes_of(level_b), b.window);

    stress.pair.settled_on = Some(b.region);
    stress.step("B settles beside", |stress| stress.settled(level_b));
    stress.hold("B held");
    assert!(held(&stress.pair.app));
    assert_eq!(stress.sizes_of(level_b), b.window);
    assert_eq!(stress.sizes_now(), a.window);
    assert_eq!(stress.ended(), [], "B settles in the pools it was given");

    commit_held(&mut stress.pair.app);
    assert_eq!(stress.pair.running(), level_b);
    stress.pair.settled_on = None;
    stress.look_from(b.region);
    stress.sizes.clear();
    stress.step("B runs and A leaves", |stress| {
        !stress.pair.renderer().guards_residency() && stress.level_bytes(level_a, None) == 0
    });
    stress.hold("the eye stays in B's region");
    assert_eq!(stress.sizes, [b.window]);

    stress.look_from(b.hop_ring);
    stress.step("the eye out of B's region, B whole again", |stress| {
        stress.stands_at(b.whole) && stress.settled(level_b)
    });
    assert_in_turn(&stress.sizes, b.window, b.whole);
    assert_eq!(stress.resizes(), [PerPool::default(), once]);
    stress.look_from(b.far);
    stress.step("the eye in B's hall", |stress| stress.settled(level_b));
    stress.hold("B alone");
    assert!(stress.stands_at(b.whole));
    assert_eq!(stress.resizes(), [PerPool::default(), once]);
    // A wait counted in drains is short time on a fast machine and long work on a
    // busy one: levels this dense pass its ceiling with no seam at all.
    let mut warned = warnings(&capture);
    warned.retain(|line| !line.contains("drains on the write stream"));
    assert_eq!(warned, NONE);

    stress.tell_most();
    let whole_b = stress.level_bytes(level_b, None);
    assert!(
        whole_a + whole_b + SHARED_DEVICE_BYTES > GPU_MEMORY_TARGET_BYTES,
        "both fit whole, so no window was needed"
    );
}
