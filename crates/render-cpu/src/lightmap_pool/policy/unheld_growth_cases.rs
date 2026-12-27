// The random cases of the late-landing mirror's property tests: a level's blocks and pools, and what each drain's caller does.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use proptest::prelude::*;

use super::*;

pub(super) const BLOCKS: usize = 14;

type Blocks = Vec<((u32, u32), [bool; 2])>;

#[derive(Debug, Clone)]
pub(super) struct Step {
    /// `(block, class, lead)`: class 0 untargets, 1 mandatory, 2 visible, 3
    /// band.
    pub changes: Vec<(u32, u8, u32)>,
    /// Bit `b` makes targeted, non-resident block `b` ready.
    pub ready: u32,
    /// Drains whose jobs land ahead of this one.
    pub lands: usize,
    /// The generations asked for arrive, the retired ones are released, and
    /// the worker's plan is offered.
    pub arrives: bool,
    pub releases: bool,
    pub plans: bool,
    pub permits: bool,
    pub aborts: bool,
    pub ask: Option<(PoolKind, Ask)>,
    pub permits_resize: bool,
    /// The generation asked for is given up, if it has not arrived.
    pub gives_up: bool,
    /// The drain opens a new generation of the level.
    pub resets: bool,
    /// The shrink's generation asked for arrives.
    pub shrink_arrives: bool,
    /// The blocks the last drain's changes untargeted are mandatory again.
    pub returns: bool,
    /// The hold asked for from here on, in a run that switches.
    pub hold: Option<GrowthHold>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Ask {
    Shrink(u32),
    /// To the level's full bound.
    Regrow,
    Withdraw,
}

#[derive(Debug, Clone)]
pub(super) struct Case {
    pub blocks: Blocks,
    pub layers: (u32, u32),
    pub copies_per_drain: usize,
    pub layers_per_drain: u32,
    pub slices_first: bool,
    pub evictions_per_drain: usize,
    pub steps: Vec<Step>,
}

/// With `resizes`, some steps ask for a planned resize, give a generation up
/// or reset the level.
fn step(resizes: bool) -> impl Strategy<Value = Step> {
    let rare = move |weight: f64| prop::bool::weighted(weight).prop_map(move |it| it && resizes);
    let kind = prop_oneof![Just(PoolKind::Lightmap), Just(PoolKind::Mask)];
    let ask = prop_oneof![
        5 => (1u32..4).prop_map(Ask::Shrink),
        4 => Just(Ask::Regrow),
        2 => Just(Ask::Withdraw),
    ];
    let resize = (
        prop::option::weighted(0.25, (kind, ask)).prop_map(move |ask| ask.filter(|_| resizes)),
        prop::bool::weighted(0.8),
        rare(0.03),
        rare(0.02),
        rare(0.15),
        rare(0.75),
        prop::option::weighted(
            0.1,
            prop_oneof![
                Just(GrowthHold::ThroughSwap),
                Just(GrowthHold::OnceBegun),
                Just(GrowthHold::WhilePlanning),
            ],
        ),
    );
    let drain = (
        prop::collection::vec((0..BLOCKS as u32, 0u8..4, 0u32..8), 0..4),
        any::<u32>(),
        prop_oneof![3 => Just(1usize), 2 => Just(0), 1 => 2usize..5],
        prop::bool::weighted(0.5),
        prop::bool::weighted(0.5),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.08),
    );
    (drain, resize).prop_map(
        |(
            (changes, ready, lands, arrives, releases, plans, permits, aborts),
            (ask, permits_resize, gives_up, resets, shrink_arrives, returns, hold),
        )| Step {
            changes,
            ready,
            lands,
            arrives,
            releases,
            plans,
            permits,
            aborts,
            ask,
            permits_resize,
            gives_up,
            resets,
            shrink_arrives,
            returns,
            hold,
        },
    )
}

pub(super) fn case(resizes: bool) -> impl Strategy<Value = Case> {
    let extent = prop_oneof![
        2 => (1u32..=64, 1u32..=64),
        1 => (33u32..=64, 33u32..=64),
    ];
    (
        prop::collection::vec((extent, any::<[bool; 2]>()), BLOCKS),
        (1u32..=5, 1u32..=4),
        1usize..=4,
        1u32..=2,
        any::<bool>(),
        1usize..=2,
        prop::collection::vec(step(resizes), 8..48),
    )
        .prop_map(
            |(
                blocks,
                layers,
                copies_per_drain,
                layers_per_drain,
                slices_first,
                evictions_per_drain,
                steps,
            )| Case {
                blocks,
                layers,
                copies_per_drain,
                layers_per_drain,
                slices_first,
                evictions_per_drain,
                steps,
            },
        )
}
