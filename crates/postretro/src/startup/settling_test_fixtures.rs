// Shared by the Settling tests: an app holding a level, and settle reports.
// See: context/lib/boot_sequence.md §1 (Settling)

use std::time::Instant;

use postretro_entities::slot_table::SlotValue;
use postretro_level_loader::LoadPhase;
use postretro_scripting_core::store_bridge::read_store_slot;

use crate::App;
use crate::session::level_streaming::settle::{ResourceSettle, SettleReport, SettleSetSize};
use crate::startup::LevelLoadEntry;
use crate::startup::lifecycle::tests::test_app;
use crate::startup::settle_hold::SettleRelease;
use crate::streaming::request::PerResource;

pub(super) fn report(sh: ResourceSettle, lightmap: ResourceSettle) -> SettleReport {
    PerResource([sh, lightmap, ResourceSettle::NotStreamed])
}

pub(super) const TIMEOUT_WARNING: &str = "settle timeout";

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

/// What a committed bundle's load shows entering Settling: parse, prep
/// and upload done, Settling's share to come.
pub(super) const BUNDLE_SHARE: f32 =
    (1.0 - postretro_level_loader::LOAD_PHASE_WEIGHT_SETTLING) as f32;

/// An app holding a level in Settling since `started`, its loading
/// screen active with every phase before Settling finished, as a
/// committed bundle leaves it.
pub(super) fn settling_app(started: Instant) -> App {
    let mut app = test_app();
    let counter = app.begin_loading_screen(&entry());
    for phase in [LoadPhase::Parse, LoadPhase::Prep, LoadPhase::Upload] {
        counter.phase(phase).finish();
    }
    app.advance_loading_screen(0.0);
    app.level = Some(crate::runtime_movers::tests::single_cell_world(
        Default::default(),
    ));
    app.enter_settling(started);
    app
}

pub(super) fn unsettled(count: usize) -> SettleReport {
    report(
        ResourceSettle::Unsettled(count),
        ResourceSettle::NotStreamed,
    )
}

pub(super) fn release(app: &App) -> Option<SettleRelease> {
    app.settle.as_ref().and_then(|settle| settle.release)
}

pub(super) fn has_mark(app: &App, mark: &str) -> bool {
    app.level_timings
        .entries
        .iter()
        .any(|(stage, _)| *stage == mark)
}

pub(super) const SETTLE_LINE: &str = "[Settling] entry outcome=";

pub(super) fn observe(
    app: &mut App,
    path: postretro_visibility::VisibilityPath,
    report: SettleReport,
) {
    let settle = app.settle.as_mut().unwrap();
    settle
        .log
        .observe_frame(Some(path), report, SettleSetSize::default());
}
