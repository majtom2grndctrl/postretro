// Loading-screen tree choice, slot lifecycle, the whole load's progress, and the developer bar.
// See: context/lib/boot_sequence.md §1 · context/lib/ui.md §1

use std::collections::HashSet;
use std::path::PathBuf;

use postretro_entities::slot_table::SlotValue;
use postretro_scripting_core::runtime::ModLoading;
use postretro_scripting_core::store_bridge::read_store_slot;
use postretro_ui::descriptor::{AnchoredTree, BarMax, Widget};
use postretro_ui::modal_stack::ScopeTier;

use super::*;
use crate::startup::lifecycle::tests::test_app;
use crate::startup::{BootState, LevelSource};
use postretro_level_loader::LOAD_PHASE_WEIGHT_PARSE;

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn workspace_core_root() -> postretro_ui::CoreRoot {
    postretro_ui::CoreRoot::at(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("crates/postretro has a workspace root two levels up")
            .join("core"),
    )
}

fn fallback_tree() -> AnchoredTree {
    let path = workspace_core_root().ui_asset_path("loadingScreen.json");
    postretro_ui::tree_asset::load_named_tree(&path)
        .expect("loadingScreen.json loads through the wire path")
}

fn register(app: &mut App, name: &str, tier: ScopeTier) {
    let session = app.session.as_mut().unwrap();
    session
        .modal_stack
        .registry_mut()
        .register(name, fallback_tree(), tier, false);
}

fn slot(app: &App, name: &str) -> SlotValue {
    read_store_slot(&app.session.as_ref().unwrap().scripting.script_ctx, name)
        .unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn active_tree(app: &App) -> Option<String> {
    app.session
        .as_ref()
        .unwrap()
        .loading_screen
        .active
        .as_ref()
        .expect("a load is showing")
        .tree
        .clone()
}

fn entry(name: &str, loading_tree: &[&str]) -> LevelLoadEntry {
    LevelLoadEntry {
        catalog_id: Some("e1m1".to_string()),
        path: "maps/e1m1.prl".to_string(),
        name: name.to_string(),
        tags: Vec::new(),
        loading_tree: names(loading_tree),
    }
}

#[test]
fn loading_tree_resolution_prefers_catalog_then_mod_then_fallback() {
    let registered: HashSet<&str> = ["catA", "modA", "modB", LOADING_SCREEN_NAME].into();
    let is_registered = |name: &str| registered.contains(name);
    let mut warned = HashSet::new();

    let catalog = choose_loading_tree(
        &names(&["catA"]),
        &names(&["modA"]),
        is_registered,
        &mut warned,
        |_| 0,
    );
    assert_eq!(catalog.as_deref(), Some("catA"));

    let modwide = choose_loading_tree(
        &[],
        &names(&["modA", "modB"]),
        is_registered,
        &mut warned,
        |n| n - 1,
    );
    assert_eq!(
        modwide.as_deref(),
        Some("modB"),
        "the pick indexes the registered names"
    );

    let fallback = choose_loading_tree(&[], &[], is_registered, &mut warned, |_| 0);
    assert_eq!(fallback.as_deref(), Some(LOADING_SCREEN_NAME));

    let nothing = choose_loading_tree(&[], &[], |_| false, &mut warned, |_| 0);
    assert_eq!(
        nothing, None,
        "no registered tree leaves the splash to paint"
    );
}

#[test]
fn loading_tree_resolution_skips_unregistered_names_and_warns_once_each() {
    let registered: HashSet<&str> = ["modA", LOADING_SCREEN_NAME].into();
    let is_registered = |name: &str| registered.contains(name);
    let mut warned = HashSet::new();
    let capture = postretro_test_log_capture::LogCapture::start();

    // Every catalog name is unregistered, so the mod pool decides; within it
    // the unregistered name is never picked.
    for _ in 0..2 {
        let picked = choose_loading_tree(
            &names(&["ghostCatalog"]),
            &names(&["ghostMod", "modA"]),
            is_registered,
            &mut warned,
            |_| 0,
        );
        assert_eq!(picked.as_deref(), Some("modA"));
    }
    capture.assert_logged_once(log::Level::Warn, "loading tree `ghostCatalog`");
    capture.assert_logged_once(log::Level::Warn, "loading tree `ghostMod`");
}

#[test]
fn loading_tree_pick_covers_every_registered_candidate() {
    let pool = names(&["a", "b", "c"]);
    let mut seen = HashSet::new();
    for index in 0..3 {
        let picked = choose_loading_tree(
            &[],
            &pool,
            |_| true,
            &mut HashSet::new(),
            |n| {
                assert_eq!(n, 3);
                index
            },
        );
        seen.insert(picked.unwrap());
    }
    assert_eq!(seen.len(), 3);
    assert!(random_index(3) < 3);
}

#[test]
fn raw_path_load_shows_a_tree_from_the_mod_pool() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    register(&mut app, "modLoading", ScopeTier::Mod);
    app.commit_loading_manifest(
        Default::default(),
        ModLoading {
            tree: names(&["modLoading"]),
        },
        Default::default(),
    );

    let load = app
        .resolve_level_source(LevelSource::Path(PathBuf::from("maps/does-not-exist.prl")))
        .expect("raw paths always resolve");
    assert!(
        load.entry.loading_tree.is_empty(),
        "a raw path has no catalog pool"
    );
    app.begin_level_load(load);

    assert_eq!(active_tree(&app).as_deref(), Some("modLoading"));
    assert_eq!(
        slot(&app, LEVEL_NAME_SLOT),
        SlotValue::String("does-not-exist".to_string())
    );
}

#[test]
fn a_mod_tree_named_loading_screen_shadows_the_engine_fallback() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Mod);
    app.begin_loading_screen(&entry("Entryway", &[]));
    let snapshot = app.loading_screen_snapshot().expect("the tree resolves");
    assert_eq!(
        snapshot.trees.len(),
        1,
        "the loading tree is the only layer"
    );
    assert_eq!(snapshot.trees[0].tier, ScopeTier::Mod);
}

#[test]
fn loading_slots_are_set_at_begin_and_reset_at_end() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    app.begin_loading_screen(&entry("Entryway", &[]));
    assert_eq!(
        slot(&app, LEVEL_NAME_SLOT),
        SlotValue::String("Entryway".to_string())
    );
    assert_eq!(slot(&app, PROGRESS_SLOT), SlotValue::Number(0.0));

    let counter = app
        .loading_screen_progress()
        .expect("the load shows its counter");
    counter.phase(LoadPhase::Parse).finish();
    app.advance_loading_screen(0.016);
    assert_eq!(
        slot(&app, PROGRESS_SLOT),
        SlotValue::Number(LOAD_PHASE_WEIGHT_PARSE as f32)
    );

    app.end_loading_screen();
    assert_eq!(
        slot(&app, LEVEL_NAME_SLOT),
        SlotValue::String(String::new())
    );
    assert_eq!(slot(&app, PROGRESS_SLOT), SlotValue::Number(0.0));
    assert!(
        app.loading_screen_progress().is_none(),
        "ending drops the load"
    );
}

/// Install hands the level to Settling with the loading screen still active;
/// the reveal and the failure route end it. These need an event loop to run,
/// so the routes are pinned in source. Every entry (boot map, catalog load,
/// restart, backdrop, relevel) installs through `finish_level_payload`, so
/// none reaches Running without Settling.
#[test]
fn loading_screen_ends_at_reveal_and_on_failure() {
    use crate::startup::lifecycle::lifecycle_test_fixtures::method_source;
    let success =
        method_source(include_str!("lifecycle_finish.rs"), "finish_level_payload").unwrap();
    let installed = success.find("self.install_level_payload(").unwrap();
    let settling = success
        .find("self.enter_installed_level_settling();")
        .unwrap();
    assert!(installed < settling);
    // A level load's commit ends the same way, after its install stages.
    let commit = method_source(include_str!("lifecycle_commit.rs"), "commit_level_bundle").unwrap();
    let committed = commit.find("self.install_level_world_stages(").unwrap();
    let commit_settling = commit
        .find("self.enter_installed_level_settling();")
        .unwrap();
    assert!(committed < commit_settling);
    let tail = method_source(
        include_str!("lifecycle_finish.rs"),
        "enter_installed_level_settling",
    )
    .unwrap();
    assert!(tail.contains("self.enter_settling("));
    for source in [success, commit, tail] {
        assert!(
            !source.contains("self.end_loading_screen();"),
            "the loading tree stays active through Settling"
        );
        assert!(
            !source.contains("BootState::Running"),
            "install never enters Running directly"
        );
    }

    let reveal_source = include_str!("settle_reveal.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    let reveal = reveal_source.split("fn reveal_level(").nth(1).unwrap();
    let ended = reveal.find("self.end_loading_screen();").unwrap();
    let running = reveal
        .find("self.boot_state = BootState::Running;")
        .unwrap();
    assert!(ended < running);

    let failure = method_source(include_str!("lifecycle.rs"), "finish_level_failure").unwrap();
    let ended = failure.find("self.end_loading_screen();").unwrap();
    let boot_exit = failure.find("if was_boot_load {").unwrap();
    assert!(
        ended < boot_exit,
        "a failed boot load resets before it exits"
    );
}

#[test]
fn loading_progress_follows_the_whole_load_counter_and_never_falls() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    let progress = app.begin_loading_screen(&entry("Entryway", &[]));
    progress.phase(LoadPhase::Parse).begin(100);

    progress.phase(LoadPhase::Parse).advance(50);
    app.advance_loading_screen(0.016);
    let half_parse = (LOAD_PHASE_WEIGHT_PARSE * 0.5) as f32;
    assert_eq!(slot(&app, PROGRESS_SLOT), SlotValue::Number(half_parse));
    // The parse finishing moves the bar to the parse's share and no further:
    // prep, upload and Settling remain (pin P15).
    progress.phase(LoadPhase::Parse).finish();
    app.advance_loading_screen(0.016);
    let SlotValue::Number(after_parse) = slot(&app, PROGRESS_SLOT) else {
        panic!("progress is a number");
    };
    assert!(
        after_parse > half_parse && after_parse < 1.0,
        "{after_parse}"
    );

    // A shown value is a floor even if the published counter reads lower.
    let session = app.session.as_mut().unwrap();
    let load = session.loading_screen.active.as_mut().unwrap();
    load.progress = std::sync::Arc::new(postretro_level_loader::LevelLoadProgress::new());
    app.advance_loading_screen(0.016);
    assert_eq!(slot(&app, PROGRESS_SLOT), SlotValue::Number(after_parse));
}

// A superseding load keeps the showing tree and its UI clock, takes the new
// name, and restarts the bar at 0 on its own counter: the superseded
// counter's later credit never reaches the bar.
#[test]
fn a_superseding_load_keeps_the_tree_and_clock_and_restarts_the_bar() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    let old = app.begin_loading_screen(&entry("Entryway", &[]));
    old.phase(LoadPhase::Parse).finish();
    app.advance_loading_screen(0.5);
    let before = app.loading_screen_snapshot().unwrap();

    let new = app
        .supersede_loading_screen(&entry("Next", &[]))
        .expect("a loading screen is showing");
    assert_eq!(
        slot(&app, LEVEL_NAME_SLOT),
        SlotValue::String("Next".to_string())
    );
    assert_eq!(slot(&app, PROGRESS_SLOT), SlotValue::Number(0.0));
    old.phase(LoadPhase::Prep).finish();
    old.phase(LoadPhase::Upload).finish();
    app.advance_loading_screen(0.25);
    assert_eq!(
        slot(&app, PROGRESS_SLOT),
        SlotValue::Number(0.0),
        "the superseded load's stages credit nothing"
    );
    let after = app.loading_screen_snapshot().unwrap();
    assert_eq!(after.trees[0].name, before.trees[0].name, "same tree");
    assert!(
        (after.time_seconds - before.time_seconds - 0.25).abs() < 1e-9,
        "the UI clock runs on: {} then {}",
        before.time_seconds,
        after.time_seconds
    );
    new.phase(LoadPhase::Parse).finish();
    app.advance_loading_screen(0.0);
    assert_eq!(
        slot(&app, PROGRESS_SLOT),
        SlotValue::Number(LOAD_PHASE_WEIGHT_PARSE as f32)
    );

    app.end_loading_screen();
    assert!(
        app.supersede_loading_screen(&entry("None", &[])).is_none(),
        "nothing to supersede once the screen ended"
    );
}

// A load waits queued, painting, while nothing can dispatch it: no
// renderer here, so no stage work ever starts and every Loading step
// paints. The load still counts as in flight.
#[test]
fn a_queued_load_paints_until_it_can_dispatch() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    app.boot_state = BootState::Frontend;
    app.enqueue_level_request(crate::startup::LevelRequest::Load(LevelSource::Path(
        PathBuf::from("content/dev/maps/queued.prl"),
    )));
    app.drain_level_requests();
    assert_eq!(app.boot_state, BootState::Loading);
    for _ in 0..3 {
        assert!(matches!(app.next_loading_step(), LoadingStep::Paint));
        assert!(app.level_load_in_flight());
        assert!(!app.level_loads.is_staged(), "no stage work while queued");
        let snapshot = app
            .loading_screen_snapshot()
            .expect("the queued load's frame paints its tree");
        assert_eq!(snapshot.trees[0].name, LOADING_SCREEN_NAME);
    }
    assert!(app.load_pool.built().is_none(), "nothing ran on the pool");
    crate::startup::lifecycle::tests::drop_in_flight_load(&mut app);
}

#[test]
fn level_tier_trees_are_never_loading_candidates() {
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    register(&mut app, "levelLoading", ScopeTier::Level);
    app.commit_loading_manifest(
        Default::default(),
        ModLoading {
            tree: names(&["levelLoading"]),
        },
        Default::default(),
    );
    app.begin_loading_screen(&entry("Entryway", &["levelLoading"]));
    assert_eq!(active_tree(&app).as_deref(), Some(LOADING_SCREEN_NAME));
}

#[test]
fn staged_loading_fields_commit_only_with_a_committed_generation() {
    use postretro_scripting_core::runtime::StagedManifestCommitOutcome;
    use postretro_scripting_core::staged_manifest::{
        StagedManifestBuildResult, StagedManifestBuildStatus,
    };
    let result = |status| StagedManifestBuildResult {
        generation: 2,
        mod_root: PathBuf::from("content/dev"),
        status,
        diagnostics: Vec::new(),
    };
    let committed = StagedManifestCommitOutcome::Committed {
        generation: 2,
        descriptor_count: 0,
        applied_actions: 0,
        dropped_missing_targets: 0,
        changed_movement_entities: Vec::new(),
    };
    let mod_pool = |app: &App| {
        app.session
            .as_ref()
            .unwrap()
            .loading_screen
            .mod_pool
            .clone()
    };
    let mut app = test_app();
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    app.commit_loading_manifest(
        Default::default(),
        ModLoading {
            tree: names(&["committed"]),
        },
        Default::default(),
    );
    app.begin_loading_screen(&entry("Entryway", &[]));

    // A failed or stale generation leaves the committed pool alone.
    let manifest = dev_manifest();
    let built = result(StagedManifestBuildStatus::Built(Box::new(manifest.clone())));
    app.commit_staged_loading_manifest(
        &built,
        &StagedManifestCommitOutcome::FailedBuild { generation: 2 },
    );
    app.commit_staged_loading_manifest(
        &built,
        &StagedManifestCommitOutcome::DiscardedStale {
            generation: 2,
            latest_requested: Some(3),
        },
    );
    app.commit_staged_loading_manifest(&result(StagedManifestBuildStatus::Failed), &committed);
    assert_eq!(mod_pool(&app), names(&["committed"]));

    // A committed generation replaces it; the load already showing keeps its tree.
    app.commit_staged_loading_manifest(&built, &committed);
    assert_eq!(mod_pool(&app), manifest.loading.tree);
    assert_eq!(active_tree(&app).as_deref(), Some(LOADING_SCREEN_NAME));

    // A committed generation without a start script clears it.
    app.commit_staged_loading_manifest(
        &result(StagedManifestBuildStatus::NoStartScript),
        &committed,
    );
    assert!(mod_pool(&app).is_empty());
}

/// The fallback draws the splash logo and no bar. The renderer's splash pass
/// tests check the logo's rect against the splash's own.
#[test]
fn engine_loading_screen_tree_draws_only_the_splash_logo() {
    let tree = fallback_tree();
    let Widget::Image(logo) = &tree.root else {
        panic!("the fallback is the logo alone, so it binds no progress");
    };
    assert_eq!(logo.asset, crate::app::ui_images::SPLASH_LOGO_IMAGE);
    assert_eq!(tree.background, None);
}

/// Give the app the loading screen a developer or a player build starts with.
fn use_build(app: &mut App, developer: bool) {
    app.session.as_mut().unwrap().loading_screen =
        LoadingScreenState::new(&workspace_core_root(), developer);
}

#[test]
fn developer_bar_gate_follows_the_build_flags() {
    assert_eq!(
        draws_developer_bar(),
        cfg!(debug_assertions) || cfg!(feature = "dev-tools")
    );
}

#[test]
fn player_build_draws_only_the_chosen_tree_and_a_developer_build_adds_the_bar_on_top() {
    for developer in [false, true] {
        let mut app = test_app();
        use_build(&mut app, developer);
        register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
        register(&mut app, "modLoading", ScopeTier::Mod);
        for (pool, chosen, tier) in [
            (&[][..], LOADING_SCREEN_NAME, ScopeTier::Engine),
            (&["modLoading"][..], "modLoading", ScopeTier::Mod),
        ] {
            app.begin_loading_screen(&entry("Entryway", pool));
            let snapshot = app.loading_screen_snapshot().expect("the tree resolves");
            let drawn: Vec<_> = snapshot
                .trees
                .iter()
                .map(|layer| (layer.name.as_str(), layer.tier))
                .collect();
            let mut expected = vec![(chosen, tier)];
            if developer {
                expected.push((DEVELOPER_BAR_NAME, ScopeTier::Engine));
            }
            assert_eq!(drawn, expected, "developer build: {developer}");
        }
    }
}

#[test]
fn a_mod_tree_under_the_developer_bars_name_never_replaces_the_bar() {
    let mut app = test_app();
    use_build(&mut app, true);
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    // Unregistered, the name is no loading candidate.
    app.begin_loading_screen(&entry("Entryway", &[DEVELOPER_BAR_NAME]));
    assert_eq!(active_tree(&app).as_deref(), Some(LOADING_SCREEN_NAME));

    register(&mut app, DEVELOPER_BAR_NAME, ScopeTier::Mod);
    let snapshot = app.loading_screen_snapshot().expect("the tree resolves");
    let bar = snapshot.trees.last().unwrap();
    assert_eq!(bar.tier, ScopeTier::Engine);
    assert!(matches!(bar.descriptor.root, Widget::Bar(_)));
}

#[test]
fn developer_bar_binds_load_progress_and_takes_no_input() {
    let state = LoadingScreenState::new(&workspace_core_root(), true);
    let tree = state.developer_bar.expect("the bar's asset loads");
    let Widget::Bar(bar) = &tree.root else {
        panic!("the developer bar is one bar");
    };
    assert!(matches!(
        &bar.bind.source,
        postretro_ui::descriptor::BindSource::Slot { slot } if slot == PROGRESS_SLOT
    ));
    assert_eq!(bar.max, BarMax::Literal(1.0));
    assert_eq!(
        tree.capture_mode,
        postretro_ui::descriptor::CaptureMode::Passthrough
    );
}

#[test]
fn engine_loading_screen_registers_with_the_built_in_trees() {
    let mut stack = postretro_ui::modal_stack::ModalStack::new();
    postretro_ui::tree_asset::register_tree_from_disk(
        stack.registry_mut(),
        &workspace_core_root(),
        LOADING_SCREEN_NAME,
        "loadingScreen.json",
        false,
    );
    let (tier, _) = stack
        .resolve_with_tier(LOADING_SCREEN_NAME)
        .expect("the fallback registers");
    assert_eq!(tier, ScopeTier::Engine);
    assert!(
        stack.always_on_layers().is_empty(),
        "the loading screen is never a HUD layer"
    );
}

fn workspace_root() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/postretro has a workspace root two levels up")
        .to_path_buf()
}

/// The dev mod's manifest, built from its TypeScript start script through the
/// same bundler and staged build the engine uses.
fn dev_manifest() -> postretro_scripting_core::staged_manifest::StagedManifest {
    use postretro_scripting_core::staged_manifest::{
        StagedManifestBuildConfig, StagedManifestBuildStatus, build_staged_manifest,
    };
    let entry = workspace_root().join("content/dev/start-script.ts");
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the dev mod bundles");
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("start-script.js"), bundled).unwrap();
    let result = build_staged_manifest(root.path(), 1, &StagedManifestBuildConfig::default());
    match result.status {
        StagedManifestBuildStatus::Built(manifest) => *manifest,
        other => panic!(
            "dev manifest did not build: {other:?}: {:?}",
            result.diagnostics
        ),
    }
}

#[test]
fn dev_mod_declares_per_map_screenshot_trees_plain_pool_and_images() {
    let manifest = dev_manifest();
    let trees: std::collections::HashMap<&str, &AnchoredTree> = manifest
        .ui_trees
        .iter()
        .map(|tree| (tree.name.as_str(), &tree.tree))
        .collect();

    // Path loads with no catalog entry fall back to one plain tree.
    let pool = &manifest.loading.tree;
    assert_eq!(pool, &names(&["dev.loading.plain"]));
    let plain = trees
        .get("dev.loading.plain")
        .expect("the plain pool tree is registered");
    assert_eq!(plain.background, None, "the plain tree draws no imagery");

    // Maps without captured screenshots use the shared plain loading tree.
    const NO_SCREENSHOT_YET: [&str; 3] = ["seam-pair-a", "seam-pair-b", "e10-enemy-death-horde"];
    assert!(!manifest.maps.is_empty());
    for map in &manifest.maps {
        if NO_SCREENSHOT_YET.contains(&map.id.as_str()) {
            assert!(map.loading_tree.is_empty(), "{}", map.id);
            continue;
        }
        let expected = format!("dev.loading.{}", map.id);
        assert_eq!(map.loading_tree, vec![expected.clone()], "{}", map.id);
        let tree = trees
            .get(expected.as_str())
            .unwrap_or_else(|| panic!("`{expected}` is a registered dev tree"));
        let image = &tree
            .background
            .as_ref()
            .unwrap_or_else(|| panic!("`{expected}` draws a background"))
            .image;
        assert_eq!(image, &format!("dev/loading/{}", map.id));
        assert_eq!(
            manifest.ui_images.get(image).map(String::as_str),
            Some(format!("ui/loading/{}.png", map.id).as_str()),
            "`{image}` maps to the map's screenshot"
        );
    }
    // Loading screens draw no world textures.
    for (key, path) in &manifest.ui_images {
        assert!(!path.starts_with("textures/"), "{key} -> {path}");
    }
    let decoded = crate::app::ui_images::decode_mod_ui_images(
        &workspace_root().join("content/dev"),
        &manifest.ui_images,
    );
    assert_eq!(
        decoded.len(),
        manifest.ui_images.len(),
        "every dev uiImages entry decodes"
    );
    assert!(!manifest.ui_images.is_empty());
}

/// Renders a Loading frame offscreen through the real snapshot and the
/// windowed UI + resolve passes, with and without the developer bar. Self-skips without a GPU adapter. With
/// `POSTRETRO_LOADING_CAPTURE_DIR` set, writes the frames there as PNGs.
#[test]
fn loading_frames_render_the_tree_over_the_splash_or_its_background() {
    const SIZE: [u32; 2] = [1280, 720];
    let Some(mut renderer) = crate::level_load::test_support::offscreen_renderer_sized_or_skip(
        "loading_frames_render_the_tree_over_the_splash_or_its_background",
        SIZE[0],
        SIZE[1],
    ) else {
        return;
    };
    let logo = crate::render::splash::load_splash(
        &crate::startup::SplashSource::Base,
        &workspace_core_root(),
    )
    .expect("the splash logo decodes");
    renderer
        .register_ui_image(
            crate::app::ui_images::SPLASH_LOGO_IMAGE,
            logo.data,
            logo.width,
            logo.height,
        )
        .expect("the splash logo fits a texture");
    // Art the device cannot hold is refused, never a validation failure.
    assert!(
        renderer
            .register_ui_image("zero", Vec::new(), 0, 4)
            .is_err()
    );
    assert!(
        renderer
            .register_ui_image("oversized", Vec::new(), 1, u32::MAX)
            .is_err()
    );
    let manifest = dev_manifest();
    let dev_tree = manifest
        .maps
        .iter()
        .find_map(|map| map.loading_tree.first().cloned())
        .unwrap();
    let dev_background = manifest
        .ui_trees
        .iter()
        .find(|tree| tree.name == dev_tree)
        .and_then(|tree| tree.tree.background.as_ref())
        .map(|background| background.image.clone())
        .expect("the catalog loading tree draws a background");
    // The screenshot's top-left texels, which a cover fit at the image's own
    // aspect lands on the frame's corner.
    let mut background_corner = None;
    for image in crate::app::ui_images::decode_mod_ui_images(
        &workspace_root().join("content/dev"),
        &manifest.ui_images,
    ) {
        if image.key == dev_background {
            assert_eq!(
                image.width * SIZE[1],
                image.height * SIZE[0],
                "the corner check assumes the screenshot matches the frame's aspect"
            );
            let scale = image.width as f32 / SIZE[0] as f32;
            let texel = (4.5 * scale) as u32;
            let at = ((texel * image.width + texel) * 4) as usize;
            background_corner = Some([image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]);
        }
        renderer
            .register_ui_image(&image.key, image.rgba, image.width, image.height)
            .expect("every dev image fits a texture");
    }
    let background_corner = background_corner.expect("the background image decodes");
    // The dev theme, merged as mod init installs it, so tokens resolve as in play.
    renderer.set_ui_theme(
        postretro_ui::theme::UiTheme::engine_default()
            .with_override(&manifest.theme.clone().into()),
    );

    let mut app = test_app();
    use_build(&mut app, true);
    register(&mut app, LOADING_SCREEN_NAME, ScopeTier::Engine);
    app.session
        .as_mut()
        .unwrap()
        .modal_stack
        .register_script_trees(manifest.ui_trees.clone(), ScopeTier::Mod);
    let mut font_system = postretro_ui::text::build_embedded_font_system();
    let out_dir = std::env::var_os("POSTRETRO_LOADING_CAPTURE_DIR").map(PathBuf::from);

    for (label, pool) in [
        ("engine-fallback", Vec::new()),
        ("dev-mod", vec![dev_tree.clone()]),
    ] {
        let progress = app.begin_loading_screen(&LevelLoadEntry {
            catalog_id: Some("combat-demo".to_string()),
            path: "maps/combat-demo.prl".to_string(),
            name: "Combat + Emissive Test".to_string(),
            tags: Vec::new(),
            loading_tree: pool,
        });
        progress.phase(LoadPhase::Parse).begin(100);
        progress.phase(LoadPhase::Parse).advance(60);
        // Two frames a second apart, so the bar's tween settles.
        let mut render = |snapshot: postretro_ui::UiReadSnapshot| {
            let time = snapshot.time_seconds;
            renderer.set_ui_snapshot(snapshot);
            let pixels = renderer
                .capture_world_less_frame(&mut font_system, crate::render::SPLASH_CLEAR_COLOR, time)
                .expect("the world-less frame renders");
            image::RgbaImage::from_raw(SIZE[0], SIZE[1], pixels).unwrap()
        };
        app.advance_loading_screen(0.016);
        render(app.loading_screen_snapshot().expect("a tree resolves"));
        app.advance_loading_screen(1.0);
        let snapshot = app.loading_screen_snapshot().expect("a tree resolves");
        let mut player_snapshot = snapshot.clone();
        player_snapshot.trees.pop();
        let developer_image = render(snapshot);
        let image = render(player_snapshot);
        app.end_loading_screen();

        // The developer bar redraws the window's bottom edge and nothing else,
        // filled as far as the load has come.
        let bar_top = SIZE[1] - 4;
        for (x, y, pixel) in developer_image.enumerate_pixels() {
            let changed = pixel != image.get_pixel(x, y);
            assert_eq!(changed, y >= bar_top, "{label}: ({x}, {y})");
        }
        let filled = (progress.fraction() * SIZE[0] as f32) as u32;
        let fill = developer_image.get_pixel(0, bar_top);
        assert_eq!(developer_image.get_pixel(filled - 2, bar_top), fill);
        assert_ne!(developer_image.get_pixel(filled + 2, bar_top), fill);
        // The engine fallback shows the splash background, sRGB 8-bit
        // (28, 33, 39), within rounding. The dev tree's full-window background
        // covers it with the screenshot, within filtering.
        let corner = image.get_pixel(4, 4).0;
        let (expected, tolerance) = match label {
            "engine-fallback" => ([28u8, 33, 39], 1),
            _ => (background_corner, 24),
        };
        for (channel, want) in corner.iter().zip(expected) {
            assert!(
                channel.abs_diff(want) <= tolerance,
                "{label}: corner {corner:?} is not {expected:?}"
            );
        }
        let drawn = image
            .pixels()
            .filter(|pixel| {
                pixel.0[..3]
                    .iter()
                    .zip([28u8, 33, 39])
                    .any(|(c, e)| c.abs_diff(e) > 8)
            })
            .count();
        assert!(drawn > 1000, "{label}: the loading tree draws ({drawn} px)");
        if let Some(dir) = &out_dir {
            std::fs::create_dir_all(dir).unwrap();
            for (build, image) in [("player", &image), ("developer", &developer_image)] {
                image
                    .save(dir.join(format!("loading-{label}-{build}.png")))
                    .unwrap();
            }
        }
    }
}

/// Every catalog screenshot is named only by its map's loading tree, so mod
/// init decodes none of the dev mod's `uiImages`; each waits for its load.
#[test]
fn dev_mod_defers_every_loading_screenshot_and_loads_no_image_eagerly() {
    let manifest = dev_manifest();
    let mut images = crate::app::ui_images::ModUiImages::default();
    images.commit(
        manifest.ui_images.clone(),
        crate::app::ui_images::ManifestImageRefs::from_manifest(
            &manifest.ui_trees,
            &manifest.presentation_templates,
            &manifest.maps,
            &manifest.loading.tree,
        ),
    );
    assert!(!manifest.ui_images.is_empty());
    for (key, path) in &manifest.ui_images {
        assert_eq!(
            images.deferred_path(key),
            Some(path.as_str()),
            "{key} is loading-only"
        );
    }
}

/// Reveal, failure, abandon (unload during Settling, which a network relevel
/// takes too) and suspend all end the loading screen through the one path
/// that releases its images. These need an event loop to run, so the routes
/// are pinned in source.
#[test]
fn every_loading_screen_end_path_goes_through_the_releasing_end() {
    fn body<'a>(source: &'a str, function: &str) -> &'a str {
        // Production code precedes each file's tests, so the first match is it.
        let start = source
            .find(&format!("fn {function}("))
            .unwrap_or_else(|| panic!("`{function}` exists"));
        let rest = &source[start + 3..];
        // Methods sit at four-space indent: the first closing brace there ends
        // this one, so the check reads its body and nothing after it.
        &rest[..rest.find("\n    }\n").unwrap_or(rest.len())]
    }
    for (file, source, function) in [
        (
            "settle_reveal.rs",
            include_str!("settle_reveal.rs"),
            "reveal_level",
        ),
        (
            "lifecycle.rs",
            include_str!("lifecycle.rs"),
            "finish_level_failure",
        ),
        (
            "lifecycle_net.rs",
            include_str!("lifecycle_net.rs"),
            "unload_level_crossing",
        ),
        (
            "lifecycle_boot_state.rs",
            include_str!("lifecycle_boot_state.rs"),
            "reset_boot_state_after_suspend",
        ),
        // An unload request cancelling a load in flight.
        (
            "lifecycle_load.rs",
            include_str!("lifecycle_load.rs"),
            "abandon_level_load_for_frontend",
        ),
    ] {
        assert!(
            body(source, function).contains("self.end_loading_screen();"),
            "{file}: `{function}` ends the loading screen"
        );
    }
    // A load that replaces one still showing releases it before choosing.
    let begin = body(include_str!("loading_screen.rs"), "begin_loading_screen");
    assert!(begin.contains("self.end_active_load();"));
    let end = body(include_str!("loading_screen.rs"), "end_loading_screen");
    assert!(end.contains("self.end_active_load()"));
}

/// The real renderer: a loading-only image is not uploaded at mod init,
/// arrives from the decode worker while its tree shows, and is gone when the
/// load ends, by reveal-style end and by suspend. Self-skips without a GPU
/// adapter.
#[test]
fn loading_only_images_upload_while_the_tree_shows_and_release_when_it_ends() {
    const SHOT: &str = "shots/e1m1";
    const TREE: &str = "load.e1m1";
    let Some(renderer) = crate::level_load::test_support::offscreen_renderer_or_skip(
        "loading_only_images_upload_while_the_tree_shows_and_release_when_it_ends",
    ) else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("ui")).unwrap();
    image::RgbaImage::from_pixel(8, 4, image::Rgba([200, 100, 50, 255]))
        .save(root.path().join("ui/e1m1.png"))
        .unwrap();

    let mut app = test_app();
    app.renderer = Some(renderer);
    app.content_root = root.path().to_path_buf();
    let tree = crate::app::ui_images::tests::tree(TREE, Some(SHOT), &[]);
    app.session
        .as_mut()
        .unwrap()
        .modal_stack
        .register_script_trees(vec![tree.clone()], ScopeTier::Mod);
    app.commit_loading_manifest(
        [(SHOT.to_string(), "ui/e1m1.png".to_string())].into(),
        ModLoading {
            tree: names(&[TREE]),
        },
        crate::app::ui_images::ManifestImageRefs::from_manifest(&[tree], &[], &[], &[TREE.into()]),
    );
    let registered = |app: &App| app.renderer.as_ref().unwrap().has_ui_image(SHOT);

    app.sync_glyph_art();
    assert!(
        !registered(&app),
        "mod init leaves a loading-only image alone"
    );

    let show_until_uploaded = |app: &mut App| {
        app.begin_loading_screen(&entry("Entryway", &[]));
        assert_eq!(active_tree(app).as_deref(), Some(TREE));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !registered(app) {
            assert!(
                std::time::Instant::now() < deadline,
                "the image never uploaded"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.poll_loading_images();
        }
    };

    show_until_uploaded(&mut app);
    app.end_loading_screen();
    assert!(!registered(&app), "the end of the load releases it");

    show_until_uploaded(&mut app);
    app.reset_boot_state_after_suspend();
    assert!(!registered(&app), "suspend releases it");
}
