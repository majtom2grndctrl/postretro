// Shared by the settle and commit-edge tests: an app whose load holds a checked bundle, and settle reports.
// See: context/lib/boot_sequence.md §1 (Settling)

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use postretro_entities::slot_table::SlotValue;
use postretro_level_loader::{LevelWorld, LoadPhase};
use postretro_scripting_core::store_bridge::read_store_slot;

use crate::App;
use crate::level_load::{CheckedLevelBundle, EntryPoints, LevelCollision, SeamLoad};
use crate::session::level_streaming::settle::{ResourceSettle, SettleReport, SettleSetSize};
use crate::startup::level_loads::ActivePhase;
use crate::startup::lifecycle::tests::test_app;
use crate::startup::settle_decision::SettleRelease;
use crate::startup::settle_hold::SettleHold;
use crate::startup::{BootState, InFlightLevelLoad, LevelLoadEntry};
use crate::streaming::request::PerResource;

pub(super) fn report(sh: ResourceSettle, lightmap: ResourceSettle) -> SettleReport {
    PerResource([sh, lightmap, ResourceSettle::NotStreamed])
}

/// What a settle check reports for a level whose streams all settled.
pub(super) const SETTLED: SettleReport = PerResource([
    ResourceSettle::Settled,
    ResourceSettle::Settled,
    ResourceSettle::NotStreamed,
]);

pub(super) fn unsettled(count: usize) -> SettleReport {
    report(
        ResourceSettle::Unsettled(count),
        ResourceSettle::NotStreamed,
    )
}

pub(super) const TIMEOUT_WARNING: &str = "settle timeout";
pub(super) const SETTLE_LINE: &str = "[Settling] entry outcome=";

pub(super) fn progress(app: &App) -> SlotValue {
    read_store_slot(
        &app.session.as_ref().unwrap().scripting.script_ctx,
        "loading.progress",
    )
    .unwrap()
}

pub(super) fn entry() -> LevelLoadEntry {
    LevelLoadEntry {
        catalog_id: Some("e1m1".to_string()),
        path: "maps/e1m1.prl".to_string(),
        name: "Entryway".to_string(),
        tags: Vec::new(),
        loading_tree: Vec::new(),
    }
}

/// The load of [`entry`]'s level.
pub(crate) fn load() -> InFlightLevelLoad {
    InFlightLevelLoad {
        map_path: PathBuf::from("content/dev/maps/e1m1.prl"),
        content_root: PathBuf::from("content/dev"),
        entry: entry(),
        host_named: false,
    }
}

/// What a ready bundle's load shows as its hold starts: parse, prep and upload
/// done, the settle's share to come.
pub(super) const BUNDLE_SHARE: f32 =
    (1.0 - postretro_level_loader::LOAD_PHASE_WEIGHT_SETTLING) as f32;

/// `app` holds `world` as `load`'s checked bundle since `started`, behind its
/// loading screen with every phase before the settle done, as the frame its
/// bundle was ready leaves it. No renderer built it: it has no set.
pub(crate) fn hold_level(
    app: &mut App,
    load: InFlightLevelLoad,
    world: LevelWorld,
    started: Instant,
) {
    let counter = app.begin_loading_screen(&load.entry);
    for phase in [LoadPhase::Parse, LoadPhase::Prep, LoadPhase::Upload] {
        counter.phase(phase).finish();
    }
    app.advance_loading_screen(0.0);
    app.level_loads
        .start(load.map_path.clone(), load.content_root.clone(), counter);
    let bundle = checked_bundle(world, None);
    app.level_load = Some(load);
    app.boot_state = BootState::Loading;
    let held = app.settle_checked_bundle(bundle, started);
    app.level_loads.active_mut().unwrap().phase = ActivePhase::Ready(Box::new(held));
}

/// `world` as the checks pass it, read through `seam`. No renderer built it: it
/// has no set.
pub(crate) fn checked_bundle(world: LevelWorld, seam: Option<Arc<SeamLoad>>) -> CheckedLevelBundle {
    let collision = LevelCollision::from_level(&world).expect("fixture collision is valid");
    CheckedLevelBundle {
        entry: EntryPoints::of_level(&world, &collision.spawn_state),
        collision,
        seam,
        world,
        presentation: Default::default(),
        tiers: crate::level_load::test_support::default_tiers(),
        prm_cache_root: PathBuf::new(),
        set: None,
        view: Default::default(),
    }
}

/// An app holding a one-cell level since `started`.
pub(crate) fn held_app(started: Instant) -> App {
    let mut app = test_app();
    hold_level(
        &mut app,
        load(),
        crate::runtime_movers::tests::single_cell_world(Default::default()),
        started,
    );
    app
}

/// The commit edge at `now`, the instant the held level's commit ended.
pub(crate) fn enter_running_at(app: &mut App, now: Instant) {
    let active = app.level_loads.take_active().expect("a load");
    let ActivePhase::Ready(held) = active.phase else {
        panic!("the load holds its bundle");
    };
    app.enter_running(held.settle, now);
}

pub(super) fn release(app: &App) -> Option<SettleRelease> {
    app.level_loads.settle_hold().and_then(SettleHold::release)
}

pub(super) fn has_mark(app: &App, mark: &str) -> bool {
    app.level_timings
        .entries
        .iter()
        .any(|(stage, _)| *stage == mark)
}

/// One held frame's record.
pub(super) fn observe(
    app: &mut App,
    path: postretro_visibility::VisibilityPath,
    report: SettleReport,
) {
    let hold = app.level_loads.settle_hold_mut().unwrap();
    hold.log
        .observe_frame(Some(path), report, SettleSetSize::default());
}

/// A recorder in place of the event loop.
#[derive(Default)]
pub(super) struct ExitFlag(std::cell::Cell<bool>);

impl ExitFlag {
    pub(super) fn exited(&self) -> bool {
        self.0.get()
    }
}

impl crate::startup::LoopExit for ExitFlag {
    fn exit(&self) {
        self.0.set(true);
    }
}
