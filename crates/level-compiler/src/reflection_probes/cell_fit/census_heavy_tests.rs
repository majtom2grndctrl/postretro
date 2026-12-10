// Probe-fit census runner, heavy: for each map in `POSTRETRO_PROBE_FIT_CENSUS_MAPS` (comma-separated absolute `.map` paths), an in-process build with `--glossy-reflections`, the level cap and the class ceilings raised, stopped after placement, then the census as markdown on stdout.
// The probe stage files its placement and captures no tile; every other stage runs as production. `POSTRETRO_PROBE_FIT_CENSUS_WORK` names a directory kept between runs (cache, baked materials, output); `POSTRETRO_PROBE_FIT_CENSUS_JOBS` sets the worker count (default 6), else a temporary one. `#[ignore]`d; run on demand with
// `POSTRETRO_PROBE_FIT_CENSUS_MAPS=<abs.map,…> nice -n 10 cargo test -p postretro-level-compiler --bin prl-build -j 6 -- --ignored probe_fit_census --nocapture --test-threads=1`
// See: context/lib/resource_management.md §5.3

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::census::{FitCensus, FitCensusInputs};
use super::census_tap::{arm_fit_census, take_fit_census};

const MAPS_VAR: &str = "POSTRETRO_PROBE_FIT_CENSUS_MAPS";
const WORK_VAR: &str = "POSTRETRO_PROBE_FIT_CENSUS_WORK";
/// Past every probe a census map derives, so neither the level cap nor the
/// per-cell fit drops one: the census reads placement uncapped.
const RAISED_CAP: usize = 1 << 20;
const JOBS_VAR: &str = "POSTRETRO_PROBE_FIT_CENSUS_JOBS";
/// The owner's machine runs heavy work at six workers while they are at it;
/// `POSTRETRO_PROBE_FIT_CENSUS_JOBS` raises it when they are away.
const DEFAULT_WORKERS: usize = 6;

fn workers() -> usize {
    std::env::var(JOBS_VAR)
        .ok()
        .and_then(|jobs| jobs.parse().ok())
        .filter(|&jobs| jobs > 0)
        .unwrap_or(DEFAULT_WORKERS)
}

/// One in-process build of `map` under `work`, its probe stage stopped after
/// placement: the census inputs it filed, `None` when it placed no probe.
fn place(map: &Path, work: &Path) -> Option<FitCensusInputs> {
    let path = |name: &str| work.join(name).to_string_lossy().into_owned();
    let argv = vec![
        map.to_string_lossy().into_owned(),
        "--baked-root".to_owned(),
        path("baked"),
        "-o".to_owned(),
        path("out.prl"),
        "--cache-dir".to_owned(),
        path("cache"),
        "--glossy-reflections".to_owned(),
        "--jobs".to_owned(),
        workers().to_string(),
    ];
    let mut args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    args.reflection_probe_cap = RAISED_CAP;
    args.reflection_probe_ceilings = crate::reflection_probes::ClassCeilings {
        water: RAISED_CAP,
        world: RAISED_CAP,
    };
    let cache = crate::construct_stage_cache(&args).expect("a cache directory is named");
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
    );
    arm_fit_census();
    let result = crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            Some(cache),
            Instant::now(),
            reporter,
            Arc::new(crate::governor::Governor::new(workers(), false)),
        )
    });
    let filed = take_fit_census();
    if let Err(error) = result {
        panic!("{}: the build failed: {error:#}", map.display());
    }
    filed.expect("the build reached the census hook")
}

#[test]
#[ignore = "heavy: a cold build of each named map up to probe placement; see the file header for the run command and its variables"]
fn probe_fit_census() {
    let maps = std::env::var(MAPS_VAR)
        .unwrap_or_else(|_| panic!("set {MAPS_VAR} to comma-separated absolute .map paths"));
    let kept = std::env::var_os(WORK_VAR).map(PathBuf::from);
    let temporary = tempfile::tempdir().unwrap();
    let work_root = kept
        .clone()
        .unwrap_or_else(|| temporary.path().to_path_buf());
    for map in maps.split(',').map(str::trim).filter(|m| !m.is_empty()) {
        let map = PathBuf::from(map);
        assert!(
            map.is_absolute() && map.is_file(),
            "{} is not an absolute .map path",
            map.display()
        );
        let name = map
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let work = work_root.join(&name);
        std::fs::create_dir_all(&work).unwrap();
        let started = Instant::now();
        let inputs = place(&map, &work);
        let built_s = started.elapsed().as_secs_f32();
        let report = match inputs {
            Some(inputs) => {
                let started = Instant::now();
                let census = FitCensus::take(&inputs).expect("the census takes");
                let mut report = census.markdown(&name);
                report.push_str(&format!(
                    "Build to placement {built_s:.1} s; census {:.1} s.\n",
                    started.elapsed().as_secs_f32()
                ));
                report
            }
            None => format!("### {name}\n\nNo probe placed (build {built_s:.1} s).\n"),
        };
        println!("{report}");
    }
}
