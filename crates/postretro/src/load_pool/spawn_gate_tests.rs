// Grep gate: load stages start no threads of their own; the load pool is the
// one load-stage module that may.

/// Every source file of the load and commit stages, relative to `src/`. A
/// stage's file cannot stay off it: see
/// [`every_load_and_commit_stage_file_is_listed`].
const LOAD_STAGE_MODULES: &[&str] = &[
    LOAD_POOL_MODULE,
    "app/level_retirement.rs",
    "level_load/arrival_cells.rs",
    "level_load/arrival_cells_tests.rs",
    "level_load/cell_row_test_fixture.rs",
    "level_load/collision.rs",
    "level_load/commit.rs",
    "level_load/coordinator.rs",
    "level_load/coordinator/seam.rs",
    "level_load/entry.rs",
    "level_load/failure.rs",
    "level_load/failure_tests.rs",
    "level_load/first_light.rs",
    "level_load/gpu_gate_tests.rs",
    "level_load/inputs.rs",
    "level_load/mod.rs",
    "level_load/model_cache.rs",
    "level_load/model_cache_tests.rs",
    "level_load/model_key.rs",
    "level_load/model_prediction.rs",
    "level_load/model_tests.rs",
    "level_load/mount_rename_gate_tests.rs",
    "level_load/oracle_tests.rs",
    "level_load/products.rs",
    "level_load/seam_load.rs",
    "level_load/seam_load_tests.rs",
    "level_load/sound_tests.rs",
    "level_load/stages.rs",
    "level_load/stages_tests.rs",
    "level_load/tasks.rs",
    "level_load/test_support.rs",
    "level_load/tests.rs",
    "level_load/upload.rs",
    "level_load/weapon_mount_content_tests.rs",
    "session/level_streaming/hooks.rs",
    "session/level_streaming/level_data.rs",
    "startup/level_loads.rs",
    "startup/lifecycle.rs",
    "startup/lifecycle_beside.rs",
    "startup/lifecycle_beside_tests.rs",
    "startup/lifecycle_boot_state.rs",
    "startup/lifecycle_bundle_ready.rs",
    "startup/lifecycle_bundle_ready_tests.rs",
    "startup/lifecycle_commit.rs",
    "startup/lifecycle_commit_crowd_fixtures.rs",
    "startup/lifecycle_commit_registration_tests.rs",
    "startup/lifecycle_commit_run.rs",
    "startup/lifecycle_commit_run_fixtures.rs",
    "startup/lifecycle_commit_run_tests.rs",
    "startup/lifecycle_commit_stage_tests.rs",
    "startup/lifecycle_commit_stages.rs",
    "startup/lifecycle_commit_tests.rs",
    "startup/lifecycle_commit_units.rs",
    "startup/lifecycle_commit_watch.rs",
    "startup/lifecycle_convert.rs",
    "startup/lifecycle_finish.rs",
    "startup/lifecycle_first_draw_tests.rs",
    "startup/lifecycle_held_script_vm.rs",
    "startup/lifecycle_hold_test_fixtures.rs",
    "startup/lifecycle_hold_tests.rs",
    "startup/lifecycle_install.rs",
    "startup/lifecycle_install_presentation.rs",
    "startup/lifecycle_install_world.rs",
    "startup/lifecycle_level_data.rs",
    "startup/lifecycle_level_name.rs",
    "startup/lifecycle_level_name_tests.rs",
    "startup/lifecycle_load.rs",
    "startup/lifecycle_net.rs",
    "startup/lifecycle_reaction_rebuild.rs",
    "startup/lifecycle_script_view.rs",
    "startup/lifecycle_seam_stress_pair_report.rs",
    "startup/lifecycle_settle_tests.rs",
    "startup/lifecycle_spawn_residency.rs",
    "startup/lifecycle_spawners.rs",
    "startup/lifecycle_sprite_collections.rs",
    "startup/lifecycle_swap.rs",
    "startup/lifecycle_swap_doors.rs",
    "startup/lifecycle_swap_edge_tests.rs",
    "startup/lifecycle_swap_report.rs",
    "startup/lifecycle_swap_test_fixtures.rs",
    "startup/lifecycle_swap_tests.rs",
    "startup/lifecycle_world_archetypes.rs",
    "startup/lifecycle_world_cpu.rs",
    "startup/lifecycle_world_data_script.rs",
    "startup/lifecycle_world_entities.rs",
    "startup/lifecycle_world_handles.rs",
    "startup/lifecycle_world_level_load.rs",
    "startup/lifecycle_world_models.rs",
    "startup/lifecycle_world_placements.rs",
    "startup/loading_screen.rs",
    "startup/loading_screen_images.rs",
    "startup/loading_screen_tests.rs",
    "startup/lifecycle_model_sweep.rs",
    "startup/commit_edge.rs",
    "startup/commit_edge_tests.rs",
    "startup/held_frame.rs",
    "startup/held_frame_tests.rs",
    "startup/held_planar_tests.rs",
    "startup/settle_decision.rs",
    "startup/settle_decision_tests.rs",
    "startup/settle_hold.rs",
    "startup/settle_hold_tests.rs",
    "startup/settle_log.rs",
    "startup/settle_test_fixtures.rs",
];

/// Load-stage modules whose own tests start stand-in threads: only their
/// production half (before the inline test module) is scanned. The app's one
/// retirement list polls every load's stages.
const LOAD_STAGE_PRODUCTION_HALVES: &[&str] = &["app/stage_retirements.rs"];

/// The marker that starts a module's inline tests.
const INLINE_TESTS: &str = "\n#[cfg(test)]\nmod tests";

/// The one load-stage module allowed to start threads.
const LOAD_POOL_MODULE: &str = "load_pool/mod.rs";

const THREAD_STARTS: &[&str] = &["thread::spawn", "thread::Builder", "thread::scope"];

/// 1-based lines of `source` that start a thread, ignoring line comments.
fn thread_start_lines(source: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.split("//").next().unwrap_or("");
            THREAD_STARTS.iter().any(|start| code.contains(start))
        })
        .map(|(index, _)| index + 1)
        .collect()
}

/// `module`'s stray thread starts: every one, unless it is the pool.
fn stray_thread_starts(module: &str, source: &str) -> Vec<usize> {
    if module == LOAD_POOL_MODULE {
        Vec::new()
    } else {
        thread_start_lines(source)
    }
}

fn read_module(module: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(module);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("load-stage module {} unreadable: {err}", path.display()))
}

#[test]
fn load_stages_spawn_no_threads() {
    let strays: Vec<String> = LOAD_STAGE_MODULES
        .iter()
        .flat_map(|module| {
            stray_thread_starts(module, &read_module(module))
                .into_iter()
                .map(move |line| format!("{module}:{line}"))
        })
        .collect();
    assert!(
        strays.is_empty(),
        "load stages start threads outside the load pool: {strays:?}"
    );
}

// The production halves of load-stage modules whose own tests spawn
// stand-ins start no thread either.
#[test]
fn load_stage_production_halves_spawn_no_threads() {
    let strays: Vec<String> = LOAD_STAGE_PRODUCTION_HALVES
        .iter()
        .flat_map(|module| {
            let source = read_module(module);
            let production = source
                .split(INLINE_TESTS)
                .next()
                .expect("split yields the production prefix")
                .to_string();
            assert!(
                production.len() < source.len(),
                "{module} has the inline test module the split expects"
            );
            stray_thread_starts(module, &production)
                .into_iter()
                .map(move |line| format!("{module}:{line}"))
        })
        .collect();
    assert!(
        strays.is_empty(),
        "load stages start threads outside the load pool: {strays:?}"
    );
}

/// Every Rust file under `src/`, relative to it, its parts joined by `/`.
fn source_files() -> Vec<String> {
    fn collect(dir: &std::path::Path, module: &str, files: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("src/ is readable").flatten() {
            let module = format!("{module}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                collect(&entry.path(), &format!("{module}/"), files);
            } else if module.ends_with(".rs") {
                files.push(module);
            }
        }
    }
    let mut files = Vec::new();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    collect(&src, "", &mut files);
    files
}

/// Whether `module` holds a stage: a file of `level_load/`, a level lifecycle
/// file that ships, or one that gives the load pool work.
fn holds_a_stage(module: &str) -> bool {
    if module.starts_with("level_load/") {
        return true;
    }
    let tests = ["_test", "_fixture", "_measurement", "/tests.rs"];
    if tests.iter().any(|mark| module.contains(mark)) {
        return false;
    }
    module.starts_with("startup/lifecycle") || read_module(module).contains("TaskGroup")
}

// The list alone would let a new stage file escape the gate.
#[test]
fn every_load_and_commit_stage_file_is_listed() {
    let unlisted: Vec<String> = source_files()
        .into_iter()
        .filter(|module| holds_a_stage(module))
        .filter(|module| !LOAD_STAGE_MODULES.contains(&module.as_str()))
        .collect();
    assert!(
        unlisted.is_empty(),
        "stage files missing from LOAD_STAGE_MODULES: {unlisted:?}"
    );
}

#[test]
fn load_stages_spawn_gate_catches_a_stray_spawn() {
    let fixture = "fn decode() {\n    // thread::spawn in a comment is fine\n    let worker = std::thread::spawn(|| {});\n    std::thread::Builder::new().name(\"x\".into());\n    std::thread::scope(|_| {});\n}\n";
    assert_eq!(
        stray_thread_starts("startup/loading_screen_images.rs", fixture),
        [3, 4, 5]
    );
}

#[test]
fn load_stages_spawn_gate_passes_the_pool_module() {
    let pool = read_module(LOAD_POOL_MODULE);
    assert!(
        !thread_start_lines(&pool).is_empty(),
        "the pool starts its workers, so its allowance is not vacuous"
    );
    assert!(stray_thread_starts(LOAD_POOL_MODULE, &pool).is_empty());
}
