//! A drain's frame-thread time budget: steps that read a clock between their
//! units and stop at the first unit boundary at or past the budget, each step
//! pass taking at least one unit unless the budget is another drain's
//! leftover, under counted ceilings that hold whatever the clock reads.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use std::time::{Duration, Instant};

#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;
#[cfg(any(test, feature = "test-support"))]
use std::sync::atomic::{AtomicU64, Ordering};

/// Units a cheap step takes between two reads of a wall or scripted clock:
/// it stops at most this many units past the budget.
pub const CHEAP_UNITS_PER_CLOCK_READ: u64 = 16;

/// The clock a budget reads. Production reads the wall clock.
#[derive(Debug, Clone)]
pub enum BudgetClock<const N: usize> {
    Wall,
    /// Each read returns the clock's time, then advances it by its step: a
    /// test prices every read, or sets the time between drains.
    #[cfg(any(test, feature = "test-support"))]
    Scripted(Arc<ScriptedClock>),
    /// Elapsed time is the units taken so far, each at its step's fixed
    /// price in nanoseconds. Reads no clock, so a run repeats exactly: the
    /// harnesses' clock.
    #[cfg(any(test, feature = "test-support"))]
    UnitPriced([u64; N]),
}

/// A test's clock: the time it reads, and what each read adds.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub struct ScriptedClock {
    now_ns: AtomicU64,
    step_ns: AtomicU64,
}

#[cfg(any(test, feature = "test-support"))]
impl ScriptedClock {
    /// A clock at 0 that advances `step_ns` per read.
    pub fn new(step_ns: u64) -> Arc<Self> {
        Arc::new(Self {
            now_ns: AtomicU64::new(0),
            step_ns: AtomicU64::new(step_ns),
        })
    }

    pub fn set(&self, now_ns: u64) {
        self.now_ns.store(now_ns, Ordering::Relaxed);
    }

    fn read(&self) -> u64 {
        self.now_ns
            .fetch_add(self.step_ns.load(Ordering::Relaxed), Ordering::Relaxed)
    }
}

/// What a budgeted drain runs under: its time, its clock, and each step's
/// counted ceiling in units (`u64::MAX`: the step's own input bounds it).
#[derive(Debug, Clone)]
pub struct BudgetLimits<const N: usize> {
    pub time: Duration,
    pub clock: BudgetClock<N>,
    pub ceilings: [u64; N],
}

/// One drain's budget over `N` steps, indexed by the caller's step number.
#[derive(Debug, Clone)]
pub struct FrameBudget<const N: usize> {
    /// Nanoseconds from `origin` at which the budget is spent; `None`:
    /// lifted.
    deadline_ns: Option<u64>,
    origin: Instant,
    clock: BudgetClock<N>,
    /// A priced clock's elapsed time.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    priced_ns: u64,
    /// The clock read at or past the deadline: every later boundary stops.
    spent: bool,
    /// A pass's first unit goes whatever the clock reads.
    owes_first: bool,
    units: [u64; N],
    pass_units: [u64; N],
    ceilings: [u64; N],
    at_ceiling: [bool; N],
}

impl<const N: usize> FrameBudget<N> {
    /// No time limit and no ceiling: Settling, capture's synchronous path,
    /// and every model that never opted in.
    pub fn lifted() -> Self {
        Self {
            deadline_ns: None,
            origin: Instant::now(),
            clock: BudgetClock::Wall,
            priced_ns: 0,
            spent: false,
            owes_first: true,
            units: [0; N],
            pass_units: [0; N],
            ceilings: [u64::MAX; N],
            at_ceiling: [false; N],
        }
    }

    /// A budget under `limits`, starting now.
    pub fn open(limits: &BudgetLimits<N>) -> Self {
        let mut budget = Self {
            deadline_ns: None,
            origin: Instant::now(),
            clock: limits.clock.clone(),
            priced_ns: 0,
            spent: false,
            owes_first: true,
            units: [0; N],
            pass_units: [0; N],
            ceilings: limits.ceilings,
            at_ceiling: [false; N],
        };
        let time = u64::try_from(limits.time.as_nanos()).unwrap_or(u64::MAX);
        budget.deadline_ns = Some(budget.elapsed_ns().saturating_add(time));
        budget
    }

    /// [`Self::open`] over what another drain left: a spent clock takes no
    /// unit, a pass's first included.
    pub fn open_leftover(limits: &BudgetLimits<N>) -> Self {
        Self {
            owes_first: false,
            ..Self::open(limits)
        }
    }

    /// Whether the budget has no deadline and no ceiling.
    pub fn is_lifted(&self) -> bool {
        self.deadline_ns.is_none() && self.ceilings.iter().all(|&c| c == u64::MAX)
    }

    /// Whether `step` may take another unit: while its ceiling, counted
    /// over the whole drain, has room, and then always its pass's first
    /// (short of a leftover), otherwise while the clock reads short of the
    /// budget. Reads the clock.
    pub fn may_continue(&mut self, step: usize) -> bool {
        if self.stopped_at_ceiling(step) {
            return false;
        }
        self.owes_unit(step) || !self.time_spent()
    }

    /// [`Self::may_continue`] for a step of cheap units: a wall or scripted
    /// clock is read every [`CHEAP_UNITS_PER_CLOCK_READ`] units of the pass,
    /// a priced one every unit. The ceiling is checked every unit.
    pub fn may_continue_cheap(&mut self, step: usize) -> bool {
        if self.stopped_at_ceiling(step) {
            return false;
        }
        if self.owes_unit(step) {
            return true;
        }
        let units = self.pass_units[step];
        if !self.reads_free() && !units.is_multiple_of(CHEAP_UNITS_PER_CLOCK_READ) {
            return !self.spent;
        }
        !self.time_spent()
    }

    /// A later pass of `step` in this drain: its first unit goes whatever
    /// the clock reads, though never past the step's ceiling, which counts
    /// every pass.
    pub fn begin_pass(&mut self, step: usize) {
        self.pass_units[step] = 0;
    }

    /// `step` took a unit the budget allowed.
    pub fn record(&mut self, step: usize) {
        self.units[step] += 1;
        self.pass_units[step] += 1;
        self.charge(step);
    }

    /// `step` took a unit the budget never refuses, a hold's waiter: it
    /// spends the budget all the same.
    pub fn record_exempt(&mut self, step: usize) {
        self.units[step] += 1;
        self.charge(step);
    }

    /// Units each step took this drain, exempt ones included.
    pub fn units(&self) -> [u64; N] {
        self.units
    }

    /// Steps a ceiling stopped with work left where the clock would not
    /// have stopped them.
    pub fn at_ceiling(&self) -> [bool; N] {
        self.at_ceiling
    }

    /// Whether the clock has been read at or past the budget.
    pub fn spent(&self) -> bool {
        self.spent
    }

    /// Whether `step`'s next unit goes whatever the clock reads.
    fn owes_unit(&self, step: usize) -> bool {
        self.owes_first && self.pass_units[step] == 0
    }

    fn charge(&mut self, step: usize) {
        #[cfg(any(test, feature = "test-support"))]
        if let BudgetClock::UnitPriced(prices) = &self.clock {
            self.priced_ns = self.priced_ns.saturating_add(prices[step]);
        }
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = step;
    }

    /// Whether reading the clock costs nothing: a priced clock's.
    fn reads_free(&self) -> bool {
        match self.clock {
            BudgetClock::Wall => false,
            #[cfg(any(test, feature = "test-support"))]
            BudgetClock::Scripted(_) => false,
            #[cfg(any(test, feature = "test-support"))]
            BudgetClock::UnitPriced(_) => true,
        }
    }

    fn elapsed_ns(&self) -> u64 {
        match &self.clock {
            BudgetClock::Wall => {
                u64::try_from(self.origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
            }
            #[cfg(any(test, feature = "test-support"))]
            BudgetClock::Scripted(clock) => clock.read(),
            #[cfg(any(test, feature = "test-support"))]
            BudgetClock::UnitPriced(_) => self.priced_ns,
        }
    }

    /// Whether the clock reads at or past the budget. Once it has, it stays
    /// so.
    fn time_spent(&mut self) -> bool {
        if self.spent {
            return true;
        }
        let Some(deadline) = self.deadline_ns else {
            return false;
        };
        self.spent = self.elapsed_ns() >= deadline;
        self.spent
    }

    /// Whether `step` has taken its ceiling's units this drain. The stop is
    /// noted as the ceiling's only when the clock would not have stopped the
    /// step there too: a pass's first unit, which the clock never refuses,
    /// or a clock that reads short of the budget. Reads the clock once, at
    /// the stop.
    fn stopped_at_ceiling(&mut self, step: usize) -> bool {
        if self.units[step] < self.ceilings[step] {
            return false;
        }
        let clock_stops = !self.owes_unit(step) && self.time_spent();
        if !clock_stops {
            self.at_ceiling[step] = true;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: usize = 0;
    const B: usize = 1;

    fn priced(time_ns: u64, prices: [u64; 2]) -> FrameBudget<2> {
        FrameBudget::open(&BudgetLimits {
            time: Duration::from_nanos(time_ns),
            clock: BudgetClock::UnitPriced(prices),
            ceilings: [u64::MAX; 2],
        })
    }

    fn take(budget: &mut FrameBudget<2>, step: usize) -> u64 {
        let mut taken = 0;
        while taken < 1_000 && budget.may_continue(step) {
            budget.record(step);
            taken += 1;
        }
        taken
    }

    // P9: a step's first unit goes whatever the clock reads.
    #[test]
    fn a_step_takes_its_first_unit_whatever_the_clock() {
        let mut budget = priced(0, [10, 10]);
        assert_eq!(take(&mut budget, A), 1);
        let clock = ScriptedClock::new(0);
        let mut scripted = FrameBudget::<2>::open(&BudgetLimits {
            time: Duration::from_nanos(5),
            clock: BudgetClock::Scripted(clock.clone()),
            ceilings: [u64::MAX; 2],
        });
        clock.set(1_000);
        assert_eq!(take(&mut scripted, B), 1);
    }

    // P9: a clock that reaches the budget after N units stops at N; one
    // still short of it after N goes on to N+1.
    #[test]
    fn a_budget_reached_after_n_units_stops_at_n_and_one_short_goes_to_n_plus_one() {
        let mut reached = priced(30, [10, 10]);
        assert_eq!(take(&mut reached, A), 3);
        let mut short = priced(31, [10, 10]);
        assert_eq!(take(&mut short, A), 4);
    }

    // P9: the steps share one budget, and a clock spent in an earlier step
    // leaves each later step, and each later pass, its first unit.
    #[test]
    fn a_spent_budget_leaves_each_later_step_its_first_unit() {
        let mut budget = priced(25, [10, 10]);
        assert_eq!(take(&mut budget, A), 3);
        assert_eq!(take(&mut budget, B), 1);
        budget.begin_pass(B);
        assert_eq!(take(&mut budget, B), 1);
        assert!(budget.spent());
        assert_eq!(budget.units(), [3, 2]);
    }

    // What another drain left owes nothing: a spent clock takes no unit of
    // any step, a later pass's first and a cheap step's included, while one
    // with time left goes as any budget does.
    #[test]
    fn a_leftover_with_no_time_takes_no_unit() {
        let open = |time_ns| {
            FrameBudget::<2>::open_leftover(&BudgetLimits {
                time: Duration::from_nanos(time_ns),
                clock: BudgetClock::UnitPriced([10, 10]),
                ceilings: [u64::MAX; 2],
            })
        };
        let mut none = open(0);
        assert_eq!(take(&mut none, A), 0);
        assert!(!none.may_continue_cheap(B));
        let mut some = open(25);
        assert_eq!(take(&mut some, A), 3);
        assert_eq!(take(&mut some, B), 0);
        some.begin_pass(A);
        assert_eq!(take(&mut some, A), 0);
    }

    // P9: an exempt unit is never refused, and spends the budget.
    #[test]
    fn exempt_units_are_never_refused_and_spend_the_budget() {
        let mut budget = priced(25, [10, 10]);
        for _ in 0..5 {
            budget.record_exempt(A);
        }
        assert_eq!(budget.units()[A], 5);
        assert_eq!(take(&mut budget, B), 1, "the budget is spent: one unit");
    }

    // A wall or scripted clock is read every sixteen cheap units; a priced
    // one every unit.
    #[test]
    fn a_cheap_step_reads_a_scripted_clock_every_sixteen_units_and_a_priced_one_every_unit() {
        let clock = ScriptedClock::new(0);
        let mut scripted = FrameBudget::<2>::open(&BudgetLimits {
            time: Duration::from_nanos(50),
            clock: BudgetClock::Scripted(clock.clone()),
            ceilings: [u64::MAX; 2],
        });
        clock.set(1_000);
        let mut units = 0;
        while scripted.may_continue_cheap(A) {
            scripted.record(A);
            units += 1;
        }
        assert_eq!(units, CHEAP_UNITS_PER_CLOCK_READ);
        let mut priced = priced(30, [10, 10]);
        let mut units = 0;
        while priced.may_continue_cheap(A) {
            priced.record(A);
            units += 1;
        }
        assert_eq!(units, 3);
    }

    // P10: a ceiling holds on a clock that never advances, and is noted as
    // the stop only when the clock had not stopped the step first.
    #[test]
    fn a_ceiling_holds_on_a_frozen_clock_and_is_noted_only_before_the_clock() {
        let clock = ScriptedClock::new(0);
        let limits = BudgetLimits {
            time: Duration::from_nanos(100),
            clock: BudgetClock::Scripted(clock.clone()),
            ceilings: [4, u64::MAX],
        };
        let mut frozen = FrameBudget::<2>::open(&limits);
        assert_eq!(take(&mut frozen, A), 4);
        assert_eq!(frozen.at_ceiling(), [true, false]);
        let mut spent = FrameBudget::<2>::open(&limits);
        spent.record(A);
        clock.set(1_000);
        assert!(!spent.may_continue(A));
        spent.record(A);
        spent.record(A);
        spent.record(A);
        assert!(!spent.may_continue(A));
        assert_eq!(
            spent.at_ceiling(),
            [false, false],
            "the clock stopped it first"
        );
    }

    // P10: a ceiling counts every pass of its step. A later pass of a step
    // at its ceiling takes no first unit, so the step stays at the ceiling;
    // the clock read short of the budget, so the stop is the ceiling's.
    #[test]
    fn a_later_pass_of_a_step_at_its_ceiling_takes_no_first_unit() {
        let clock = ScriptedClock::new(0);
        let mut budget = FrameBudget::<2>::open(&BudgetLimits {
            time: Duration::from_nanos(100),
            clock: BudgetClock::Scripted(clock.clone()),
            ceilings: [3, u64::MAX],
        });
        assert_eq!(take(&mut budget, A), 3);
        budget.begin_pass(A);
        assert_eq!(take(&mut budget, A), 0, "no first unit past the ceiling");
        budget.begin_pass(A);
        assert!(!budget.may_continue_cheap(A), "cheap steps alike");
        assert_eq!(budget.units()[A], 3);
        assert_eq!(budget.at_ceiling(), [true, false]);
    }

    // P10: a later pass's first unit stopped at the ceiling on a spent clock
    // is the ceiling's stop, since the clock never refuses a first unit; a
    // stop within a pass on a spent clock is the clock's.
    #[test]
    fn a_ceiling_stop_is_noted_only_where_the_clock_would_not_have_stopped_the_step() {
        let clock = ScriptedClock::new(0);
        let limits = BudgetLimits {
            time: Duration::from_nanos(100),
            clock: BudgetClock::Scripted(clock.clone()),
            ceilings: [2, u64::MAX],
        };
        // The clock is past the budget, unread, when the ceiling is reached
        // within a pass: the clock would have stopped it.
        let mut within = FrameBudget::<2>::open(&limits);
        within.record(A);
        within.record(A);
        clock.set(1_000);
        assert!(!within.may_continue(A));
        assert_eq!(within.at_ceiling(), [false, false], "the clock's stop");
        assert!(within.spent(), "read before the stop was named");

        clock.set(0);
        let mut first = FrameBudget::<2>::open(&limits);
        first.record(A);
        first.record(A);
        clock.set(1_000);
        first.begin_pass(A);
        assert!(!first.may_continue(A));
        assert_eq!(
            first.at_ceiling(),
            [true, false],
            "a first unit: the ceiling's"
        );
    }

    // P13: a lifted budget has no deadline and no ceiling.
    #[test]
    fn a_lifted_budget_has_no_deadline_and_no_ceiling() {
        let mut budget = FrameBudget::<2>::lifted();
        assert!(budget.is_lifted());
        assert_eq!(take(&mut budget, A), 1_000);
        assert_eq!(budget.at_ceiling(), [false, false]);
    }
}
