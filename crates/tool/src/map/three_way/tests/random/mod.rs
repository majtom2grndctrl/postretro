//! Pairs of edit runs made at random, merged, and judged by what the same
//! runs leave one after the other.
//!
//! A step of a run is an edit verb over objects named by tags, so that the
//! run works on any version of the map. What the steps of two runs leave of
//! one map, in some order, is what their merge may hold. Each pair is merged
//! twice: with the tags on, which tell what a report has to list, and
//! without, as maps are, where like things are told apart by nothing else.
//!
//! See: context/lib/testing_guide.md

mod judge;
mod listed;
mod overlaps;
mod steps;
mod tags;
mod world;

use judge::Case;

/// Checks `count` cases from `first`, a few at a time, each told by its seed.
fn check(first: u64, count: u64, apart: bool) {
    let workers = 4;
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..workers)
            .map(|worker| {
                scope.spawn(move || {
                    let mut told = judge::Told::default();
                    for seed in (first..first + count).skip(worker).step_by(workers) {
                        let case = || Case::new(seed, apart).check();
                        told.take(seed, std::panic::catch_unwind(case));
                    }
                    told
                })
            })
            .collect();
        let told = workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|fault| std::panic::resume_unwind(fault))
            })
            .fold(judge::Told::default(), judge::Told::and);
        told.expect(apart);
    });
}

#[test]
fn a_merge_of_random_runs_loses_nothing_it_does_not_list() {
    check(1, 120, false);
}

#[test]
fn random_runs_that_share_nothing_always_merge() {
    check(1, 60, true);
}

/// `SEEDS=5000..6000` picks the cases, and `APART=1` runs that share nothing.
/// `DUMP=<folder>` keeps the three maps of the last.
#[test]
#[ignore = "a long run, by hand"]
fn random_runs_of_the_seeds_asked_for() {
    let seeds = std::env::var("SEEDS").unwrap_or_else(|_| "1000..3000".to_string());
    let (first, last) = seeds.split_once("..").expect("SEEDS=<first>..<last>");
    let [first, last] = [first, last].map(|seed| seed.parse::<u64>().expect("a seed"));
    check(first, last - first, std::env::var_os("APART").is_some());
}
