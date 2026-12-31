//! The SH drain's per-drain limits: one time budget that promotion, eviction,
//! placement and a replacement clear share, and a counted ceiling for each
//! that holds whatever the clock reads.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Bounded SH pool)

use std::time::{Duration, Instant};

use postretro_render_cpu::streaming_ledger::SH_DRAIN_SHARE;

/// The frame-thread time a play drain's promotion, eviction and placement
/// share, out of SH's 1 ms CPU share; targets, send, landing and release
/// take the rest. The base: while a mandatory cluster waits, the waiting
/// budget raises it, and scales [`DrainCeilings`] with it
/// (`waiting_budget.rs`). Provisional, the owner's to change.
pub(super) const SH_DRAIN_TIME_BUDGET: Duration = SH_DRAIN_SHARE.budget;

/// How often a step that works in cheap records (probe patches, promoted
/// probes) reads the clock: it stops at most this many records past the
/// budget, a few microseconds.
pub(super) const CHEAP_RECORDS_PER_CLOCK_READ: u64 = 16;

/// The most probe words one record of a run takes: an eviction's run piece,
/// a placement's write piece and so the undo record that piece leaves. The
/// clock is read only between records, and a cluster's probes can be one
/// run of consecutive words, so without a cap one record could take a whole
/// ceiling: 18,432 words, about 1.2 ms of eviction on the GTX 1660 Super,
/// twice the budget. Eviction released about 66 ns a word there (543,059
/// words in about 36 ms), so 1,024 words is about 0.07 ms, a ninth of the
/// base budget: the most one record carries a drain past its budget. A
/// replacement clear's record is the same 1,024 probes (`CLEAR_RECORD`).
/// Provisional, the owner's to change.
///
/// [`CLEAR_RECORD`]: super::session_clear::CLEAR_RECORD
pub(super) const RUN_PIECE_WORDS: u32 = 1_024;

/// A cheap step's run piece longer than this reads the clock at the next
/// record boundary ([`DrainBudget::may_continue_run`]): between two reads go
/// at most fifteen pieces this long and one capped piece, about 2,000
/// words, rather than sixteen capped pieces.
const RUN_WORDS_PER_CLOCK_READ: u32 = RUN_PIECE_WORDS / CHEAP_RECORDS_PER_CLOCK_READ as u32;

/// One step of a drain that the limits bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitedStep {
    Promotion,
    Eviction,
    Placement,
    /// A replacement clear's records (`session_clear.rs`).
    Clear,
}

impl LimitedStep {
    pub const COUNT: usize = 4;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Promotion,
        Self::Eviction,
        Self::Placement,
        Self::Clear,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Promotion => "promotion",
            Self::Eviction => "eviction",
            Self::Placement => "placement",
            Self::Clear => "clear",
        }
    }
}

/// Each step's counted ceilings, in records.
///
/// Provisional, the owner's to change. Each is about twice what the GTX 1660
/// Super does in [`SH_DRAIN_TIME_BUDGET`], so on a fast machine the clock
/// stops a drain first and the ceiling bounds what one drain hands the
/// stream. From measured replays on the 1660 and a Mac:
///
/// - Eviction. The burst route's 146-cluster cohort released 543,059 probe
///   words and cleared 10,376 sparse rows in about 36 ms of eviction on the
///   1660 once eviction works per run. 0.6 ms is 1/60 of that: about 9,051
///   words and 173 rows. Twice: 18,102 words, rounded up to 18,432, and 346
///   rows, rounded up to 352. Walked records (probe patches, stored nodes and
///   sparse rows, released or not) take the words' ceiling plus the rows' and
///   1,696 for nodes: 20,480. Requested writes count one per released word
///   (its compose word, sampled word and moment texel, captured once) and
///   one per cleared row pair or mover cell: 18,784.
/// - Placement. Each kind of record gets its own count, from what the
///   budget buys in that kind, never from a MiB's average mix: a cluster
///   richer than average in rows or nodes would otherwise stop at a ceiling
///   with most of the budget unspent, so a large cluster places over more
///   drains than its time needs. (Earlier counts of 128 row and 128 node
///   records did just that: on the Mac's burst route about 30% of placement
///   drains stopped under 0.2 ms with no other step using the budget, 36–43
///   µs on the drain after each placement, so placement averaged 0.31–0.41
///   ms a drain.) The cheapest record of each kind on the Mac's showcase
///   burst replay, with the 1660 taken at twice the Mac's per-record speed
///   (it placed a MiB 1.7–4× faster than the Mac):
///   - row records: a row header about 0.24 µs (128 in about 30 µs past the
///     drain's fixed cost), about 2,500 in the budget; the 1660's 5,000
///     twice is 10,000, rounded down to 8,192;
///   - node records: a node checked in closure order about 0.33 µs (128 in
///     about 42 µs), about 1,800 in the budget; the 1660's 3,600 twice is
///     7,200, rounded up to 8,192;
///   - probe-patch records: a patch walked for its closure about 41 ns
///     (10,240 in about 420 µs), about 14,600 in the budget; the 1660's
///     29,000 twice is 58,000, rounded up to 65,536.
///
///   The heavier record of each kind (a row allocated, a node referenced, a
///   patch rewritten, 2–3× the cost) meets the clock sooner still. Since
///   placement works in runs a patch is two records, its walk and
///   its run's write, each cheaper than a closure-walk record was, so a fast
///   machine may meet the patch ceiling before the clock: the replay refits
///   it.
/// - Promotion copies a probe's word and captures its texel, as eviction
///   releases one: the eviction words' ceiling, 18,432 probe words.
/// - A replacement clear zeroes a probe's compose and sampled words and
///   captures its texel, a promotion's work: the same 18,432 probes. Its row
///   pairs and mover base words are a zero or a "not resident" each, cheaper
///   than an eviction's cleared row, which also releases references: the
///   probes' count again, 18,432. Its records are [`CLEAR_RECORD`]-sized
///   ranges (`session_clear.rs`), so a drain stops at a ceiling within one
///   record of it. Not measured: a replacement clear comes only with a
///   streaming-mode change, and its waiters count in the wait's bucket.
///
/// [`CLEAR_RECORD`]: super::session_clear::CLEAR_RECORD
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DrainCeilings {
    /// Probe patches, stored nodes and sparse rows an eviction walked,
    /// whether or not their last reference left.
    pub(super) evict_walked: u64,
    pub(super) evict_released_words: u64,
    /// Sparse rows (mover-channel cells included) whose last reference left.
    pub(super) evict_cleared_rows: u64,
    /// Words, texels and row pairs the drain's eviction requests write.
    pub(super) evict_requested_writes: u64,
    /// Stored-node records a placement walked: referenced, then ordered.
    pub(super) place_nodes: u64,
    /// Probe-patch records a placement walked: decoded once in its walk,
    /// then referenced and written as runs.
    pub(super) place_patches: u64,
    /// Sparse-row records a placement walked: header, then allocation.
    pub(super) place_rows: u64,
    pub(super) promote_words: u64,
    /// Probes a replacement clear reset: words zeroed, texel captured.
    pub(super) clear_words: u64,
    /// Row pairs and mover base words a replacement clear reset.
    pub(super) clear_rows: u64,
}

impl DrainCeilings {
    /// A play drain's ceilings (see the type).
    pub(super) const PLAY: Self = Self {
        evict_walked: 20_480,
        evict_released_words: 18_432,
        evict_cleared_rows: 352,
        evict_requested_writes: 18_432 + 352,
        place_nodes: 8_192,
        place_patches: 65_536,
        place_rows: 8_192,
        promote_words: 18_432,
        clear_words: 18_432,
        clear_rows: 18_432,
    };

    /// No ceiling: Settling, capture's synchronous path, and work outside a
    /// drain (tests that evict or place by hand).
    pub(super) const UNLIMITED: Self = Self {
        evict_walked: u64::MAX,
        evict_released_words: u64::MAX,
        evict_cleared_rows: u64::MAX,
        evict_requested_writes: u64::MAX,
        place_nodes: u64::MAX,
        place_patches: u64::MAX,
        place_rows: u64::MAX,
        promote_words: u64::MAX,
        clear_words: u64::MAX,
        clear_rows: u64::MAX,
    };
}

/// What one drain's limited steps did, counted against [`DrainCeilings`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct DrainWork {
    pub(super) evict_walked: u64,
    pub(super) evict_released_words: u64,
    pub(super) evict_cleared_rows: u64,
    pub(super) evict_requested_writes: u64,
    pub(super) place_nodes: u64,
    pub(super) place_patches: u64,
    pub(super) place_rows: u64,
    pub(super) promote_words: u64,
    pub(super) clear_words: u64,
    pub(super) clear_rows: u64,
    /// Records each step processed: promotion, eviction, placement, clear.
    pub(super) records: [u64; LimitedStep::COUNT],
}

/// The clock the budget reads. Production reads the wall clock. A test
/// build's default never moves, so no test meets the time budget unless it
/// installs a clock that does.
#[derive(Debug, Clone, Default)]
pub(super) enum LimitClock {
    #[cfg_attr(not(test), default)]
    #[cfg_attr(test, allow(dead_code))]
    Wall,
    #[cfg(test)]
    #[default]
    Frozen,
    /// Each read returns the time and then advances it by `step_ns`: a test
    /// prices every clock read.
    #[cfg(test)]
    Test(std::sync::Arc<TestClock>),
}

#[cfg(test)]
#[derive(Debug, Default)]
pub(super) struct TestClock {
    pub(super) now_ns: std::sync::atomic::AtomicU64,
    pub(super) step_ns: std::sync::atomic::AtomicU64,
    /// What looking at one of a cluster's rows costs, zero unless a test sets it.
    pub(super) row_ns: std::sync::atomic::AtomicU64,
}

#[cfg(test)]
impl TestClock {
    pub(super) fn set(&self, now_ns: u64) {
        self.now_ns
            .store(now_ns, std::sync::atomic::Ordering::Relaxed);
    }
}

impl LimitClock {
    /// One of a cluster's rows was looked at, on a clock a test may price it by.
    #[cfg(test)]
    pub(super) fn charge_row(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        if let Self::Test(clock) = self {
            clock.now_ns.fetch_add(clock.row_ns.load(Relaxed), Relaxed);
        }
    }

    fn read(&self, origin: Instant) -> u64 {
        match self {
            Self::Wall => u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX),
            #[cfg(test)]
            Self::Frozen => 0,
            #[cfg(test)]
            Self::Test(clock) => {
                use std::sync::atomic::Ordering::Relaxed;
                clock.now_ns.fetch_add(clock.step_ns.load(Relaxed), Relaxed)
            }
        }
    }
}

/// The limits a state drains under: ceilings, a time budget and the clock.
/// Tests set their own.
#[derive(Debug, Clone)]
pub(super) struct DrainLimits {
    pub(super) ceilings: DrainCeilings,
    pub(super) time: Option<Duration>,
    pub(super) clock: LimitClock,
}

impl Default for DrainLimits {
    /// Production drains under [`DrainCeilings::PLAY`] and
    /// [`SH_DRAIN_TIME_BUDGET`] on the wall clock. A test state drains
    /// unlimited unless its test sets limits, so a fixture of any size keeps
    /// its one-drain placements.
    fn default() -> Self {
        if cfg!(test) {
            Self {
                ceilings: DrainCeilings::UNLIMITED,
                time: None,
                clock: LimitClock::default(),
            }
        } else {
            Self::play()
        }
    }
}

impl DrainLimits {
    /// A play drain's limits.
    pub(super) fn play() -> Self {
        Self {
            ceilings: DrainCeilings::PLAY,
            time: Some(SH_DRAIN_TIME_BUDGET),
            clock: LimitClock::default(),
        }
    }
}

/// One drain's budget. Every limited step processes at least one record a
/// drain when it has work, unless the budget is another drain's leftover,
/// then stops at the first record boundary where its ceiling is reached or
/// the shared clock is past the budget.
#[derive(Debug, Clone)]
pub(super) struct DrainBudget {
    ceilings: DrainCeilings,
    /// Nanoseconds from `origin` the budget ends; `None`: no time limit.
    deadline_ns: Option<u64>,
    origin: Instant,
    clock: LimitClock,
    /// The clock was read past the deadline: every later boundary stops.
    spent: bool,
    /// Each step's first record goes whatever the clock reads.
    owes_first: bool,
    /// Steps a counted ceiling stopped, work left, before any clock read
    /// passed the budget: where a fast machine meets a count first.
    pub(super) at_ceiling: [bool; LimitedStep::COUNT],
    pub(super) work: DrainWork,
}

impl Default for DrainBudget {
    fn default() -> Self {
        Self::unlimited()
    }
}

impl DrainBudget {
    /// No limit at all.
    pub(super) fn unlimited() -> Self {
        Self {
            ceilings: DrainCeilings::UNLIMITED,
            deadline_ns: None,
            origin: Instant::now(),
            clock: LimitClock::default(),
            spent: false,
            owes_first: true,
            at_ceiling: [false; LimitedStep::COUNT],
            work: DrainWork::default(),
        }
    }

    /// A play drain's budget under `limits`, starting now.
    pub(super) fn play(limits: &DrainLimits) -> Self {
        let origin = Instant::now();
        let clock = limits.clock.clone();
        let deadline_ns = limits.time.map(|time| {
            clock
                .read(origin)
                .saturating_add(u64::try_from(time.as_nanos()).unwrap_or(u64::MAX))
        });
        Self {
            ceilings: limits.ceilings,
            deadline_ns,
            origin,
            clock,
            spent: false,
            owes_first: true,
            at_ceiling: [false; LimitedStep::COUNT],
            work: DrainWork::default(),
        }
    }

    /// [`Self::play`] on the time another drain left: with none, no step
    /// takes a record.
    pub(super) fn leftover(limits: &DrainLimits) -> Self {
        Self {
            spent: limits.time.is_some_and(|time| time.is_zero()),
            owes_first: false,
            ..Self::play(limits)
        }
    }

    /// Whether `step`'s next record goes whatever the clock reads.
    fn owes_record(&self, step: LimitedStep) -> bool {
        self.owes_first && self.work.records[step as usize] == 0
    }

    /// Whether `step` may begin another record: always for its first record
    /// of the drain (short of a leftover), else while its ceilings have room and the clock is
    /// within the budget. Reads the clock.
    pub(super) fn may_continue(&mut self, step: LimitedStep) -> bool {
        if self.owes_record(step) {
            return true;
        }
        !self.stopped_at_ceiling(step) && !self.time_spent()
    }

    /// [`Self::may_continue`] for a step working in cheap records: the clock
    /// is read only every [`CHEAP_RECORDS_PER_CLOCK_READ`] records; the
    /// ceilings are checked every record.
    pub(super) fn may_continue_cheap(&mut self, step: LimitedStep) -> bool {
        if self.owes_record(step) {
            return true;
        }
        let records = self.work.records[step as usize];
        if self.stopped_at_ceiling(step) {
            return false;
        }
        if !records.is_multiple_of(CHEAP_RECORDS_PER_CLOCK_READ) {
            return !self.spent;
        }
        !self.time_spent()
    }

    /// [`Self::may_continue_cheap`] for a step whose records are run pieces
    /// of probe words, `last_words` the size of the piece it took last this
    /// drain: a long piece costs what the records between clock reads do,
    /// so the clock is read after one ([`RUN_WORDS_PER_CLOCK_READ`]).
    pub(super) fn may_continue_run(&mut self, step: LimitedStep, last_words: u32) -> bool {
        if last_words > RUN_WORDS_PER_CLOCK_READ {
            self.may_continue(step)
        } else {
            self.may_continue_cheap(step)
        }
    }

    /// How many cheap records `step` may take before it must ask again:
    /// what [`Self::may_continue_cheap`] would allow record by record, up to
    /// the next clock read and at most `room` (its ceiling's room, at least
    /// one), so a step checks once per group. Zero once it must stop. The
    /// caller records each record it took.
    pub(super) fn cheap_group(&mut self, step: LimitedStep, room: u64) -> u64 {
        let records = self.work.records[step as usize];
        let into_group = records % CHEAP_RECORDS_PER_CLOCK_READ;
        if !self.owes_record(step) {
            if self.stopped_at_ceiling(step) {
                return 0;
            }
            let stopped = if into_group == 0 {
                self.time_spent()
            } else {
                self.spent
            };
            if stopped {
                return 0;
            }
        }
        (CHEAP_RECORDS_PER_CLOCK_READ - into_group).min(room.max(1))
    }

    /// `step` processed `count` more records.
    pub(super) fn record_many(&mut self, step: LimitedStep, count: u64) {
        self.work.records[step as usize] += count;
    }

    /// `step` processed one more record.
    pub(super) fn record(&mut self, step: LimitedStep) {
        self.work.records[step as usize] += 1;
    }

    /// Probe patches an eviction may walk before a ceiling, at least one:
    /// what one run piece may take.
    pub(super) fn eviction_walk_room(&self) -> u64 {
        let ceilings = &self.ceilings;
        let work = &self.work;
        ceilings
            .evict_walked
            .saturating_sub(work.evict_walked)
            .min(
                ceilings
                    .evict_released_words
                    .saturating_sub(work.evict_released_words),
            )
            .min(
                ceilings
                    .evict_requested_writes
                    .saturating_sub(work.evict_requested_writes),
            )
            .max(1)
    }

    /// Probe patches a placement may take before its ceiling, at least
    /// one: what one run piece, or one group of the walk, may take.
    pub(super) fn place_patch_room(&self) -> u32 {
        let room = self
            .ceilings
            .place_patches
            .saturating_sub(self.work.place_patches)
            .max(1);
        u32::try_from(room).unwrap_or(u32::MAX)
    }

    /// Whether work no [`LimitedStep`] counts may take another record: its
    /// `first` of the drain always, short of a leftover, else while the clock
    /// is within the budget.
    pub(super) fn may_take(&mut self, first: bool) -> bool {
        (first && self.owes_first) || !self.time_spent()
    }

    /// Whether the clock reads past the budget. Once it has, it stays so.
    pub(super) fn time_spent(&mut self) -> bool {
        if self.spent {
            return true;
        }
        let Some(deadline) = self.deadline_ns else {
            return false;
        };
        self.spent = self.clock.read(self.origin) > deadline;
        self.spent
    }

    /// [`Self::ceiling_reached`], noted when the clock had not stopped the
    /// step first. Most steps ask it only with another record to take;
    /// eviction and its victim picks ask before knowing whether one is left.
    fn stopped_at_ceiling(&mut self, step: LimitedStep) -> bool {
        let reached = self.ceiling_reached(step);
        if reached && !self.spent {
            self.at_ceiling[step as usize] = true;
        }
        reached
    }

    fn ceiling_reached(&self, step: LimitedStep) -> bool {
        let (c, w) = (&self.ceilings, &self.work);
        match step {
            LimitedStep::Promotion => w.promote_words >= c.promote_words,
            LimitedStep::Eviction => {
                w.evict_walked >= c.evict_walked
                    || w.evict_released_words >= c.evict_released_words
                    || w.evict_cleared_rows >= c.evict_cleared_rows
                    || w.evict_requested_writes >= c.evict_requested_writes
            }
            LimitedStep::Placement => {
                w.place_nodes >= c.place_nodes
                    || w.place_patches >= c.place_patches
                    || w.place_rows >= c.place_rows
            }
            LimitedStep::Clear => w.clear_words >= c.clear_words || w.clear_rows >= c.clear_rows,
        }
    }
}

#[cfg(test)]
impl DrainLimits {
    /// `ceilings` with a test clock that advances `step_ns` per read and a
    /// budget of `time`.
    pub(super) fn on_test_clock(
        ceilings: DrainCeilings,
        time: Duration,
        step_ns: u64,
    ) -> (Self, std::sync::Arc<TestClock>) {
        let clock = std::sync::Arc::new(TestClock::default());
        clock
            .step_ns
            .store(step_ns, std::sync::atomic::Ordering::Relaxed);
        (
            Self {
                ceilings,
                time: Some(time),
                clock: LimitClock::Test(clock.clone()),
            },
            clock,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The first record of each step always goes; later ones stop at a
    // ceiling, or once the clock reads past the budget, and stay stopped.
    #[test]
    fn a_step_takes_one_record_then_stops_at_its_ceiling_or_the_clock() {
        let ceilings = DrainCeilings {
            place_nodes: 2,
            ..DrainCeilings::UNLIMITED
        };
        let (limits, clock) = DrainLimits::on_test_clock(ceilings, Duration::from_micros(10), 0);
        let mut budget = DrainBudget::play(&limits);
        assert!(budget.may_continue(LimitedStep::Placement));
        budget.record(LimitedStep::Placement);
        budget.work.place_nodes = 2;
        assert!(budget.at_ceiling == [false; LimitedStep::COUNT]);
        assert!(!budget.may_continue(LimitedStep::Placement), "ceiling");
        let placement_only = LimitedStep::ALL.map(|step| step == LimitedStep::Placement);
        assert_eq!(budget.at_ceiling, placement_only);
        assert!(budget.may_continue(LimitedStep::Eviction), "first record");
        budget.record(LimitedStep::Eviction);
        assert!(budget.may_continue(LimitedStep::Eviction));
        clock.set(10_001);
        assert!(!budget.may_continue(LimitedStep::Eviction), "clock");
        clock.set(0);
        assert!(!budget.may_continue(LimitedStep::Eviction), "stays spent");
        assert!(
            budget.may_continue(LimitedStep::Promotion),
            "a step's first record goes whatever the clock"
        );
        assert_eq!(
            budget.at_ceiling, placement_only,
            "a stop by the clock is not a ceiling's"
        );
        let mut unlimited = DrainBudget::unlimited();
        unlimited.record(LimitedStep::Eviction);
        assert!(unlimited.may_continue(LimitedStep::Eviction));
    }

    // What another drain left owes no first record: with no time every step
    // stops before it, however it asks, and with some it goes until the clock
    // stops it as any budget does.
    #[test]
    fn a_leftover_with_no_time_takes_no_record() {
        let limits =
            |ns| DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(ns), 0);
        let mut none = DrainBudget::leftover(&limits(0).0);
        for step in LimitedStep::ALL {
            assert!(!none.may_continue(step), "{step:?}");
            assert!(!none.may_continue_cheap(step), "{step:?}");
            assert!(!none.may_continue_run(step, 0), "{step:?}");
            assert_eq!(none.cheap_group(step, 100), 0, "{step:?}");
        }
        let (some, clock) = limits(50);
        let mut some = DrainBudget::leftover(&some);
        assert!(some.may_continue(LimitedStep::Placement));
        some.record(LimitedStep::Placement);
        clock.set(51);
        assert!(!some.may_continue(LimitedStep::Placement));
        assert!(
            !some.may_continue(LimitedStep::Eviction),
            "not even its first"
        );
    }

    // A group takes what record-by-record checks would: up to the next clock
    // read and the ceiling's room, the first record of a drain whatever the
    // clock, nothing once the clock or a ceiling stops the step.
    #[test]
    fn a_cheap_group_ends_where_record_by_record_checks_would() {
        let ceilings = DrainCeilings {
            place_patches: 40,
            ..DrainCeilings::UNLIMITED
        };
        let (limits, clock) = DrainLimits::on_test_clock(ceilings, Duration::from_nanos(50), 0);
        let mut grouped = DrainBudget::play(&limits);
        let mut taken = Vec::new();
        loop {
            let room = 40 - grouped.work.place_patches;
            let group = grouped.cheap_group(LimitedStep::Placement, room);
            if group == 0 {
                break;
            }
            let group = group.min(5);
            taken.push(group);
            grouped.work.place_patches += group;
            grouped.record_many(LimitedStep::Placement, group);
        }
        assert_eq!(grouped.work.place_patches, 40, "{taken:?}");
        assert!(
            taken
                .iter()
                .all(|&group| group <= CHEAP_RECORDS_PER_CLOCK_READ)
        );
        let mut spent = DrainBudget::play(&limits);
        clock.set(1_000);
        assert_eq!(
            spent.cheap_group(LimitedStep::Placement, 100),
            16,
            "the first group"
        );
        spent.record_many(LimitedStep::Placement, 16);
        assert_eq!(
            spent.cheap_group(LimitedStep::Placement, 100),
            0,
            "the clock"
        );
    }

    // A cheap step reads the clock once per 16 records, so it stops within
    // 16 records of the budget.
    #[test]
    fn a_cheap_step_reads_the_clock_every_sixteen_records() {
        let (limits, clock) =
            DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(50), 0);
        let mut budget = DrainBudget::play(&limits);
        clock.set(1_000);
        let mut records = 0;
        while budget.may_continue_cheap(LimitedStep::Promotion) {
            budget.record(LimitedStep::Promotion);
            records += 1;
        }
        assert_eq!(records, CHEAP_RECORDS_PER_CLOCK_READ);
    }

    // A step working in run pieces reads the clock every sixteen records
    // after short pieces, and at the next boundary after a long one.
    #[test]
    fn a_long_run_piece_reads_the_clock_at_the_next_boundary() {
        let (limits, clock) =
            DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(50), 0);
        let mut budget = DrainBudget::play(&limits);
        clock.set(1_000);
        assert!(
            budget.may_continue_run(LimitedStep::Placement, 0),
            "first record"
        );
        budget.record(LimitedStep::Placement);
        assert!(
            budget.may_continue_run(LimitedStep::Placement, RUN_WORDS_PER_CLOCK_READ),
            "a short piece reads no clock"
        );
        budget.record(LimitedStep::Placement);
        assert!(
            !budget.may_continue_run(LimitedStep::Placement, RUN_PIECE_WORDS),
            "a long piece reads it"
        );
    }
}
