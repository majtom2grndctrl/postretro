// The count of each level's open work, across threads and per level.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::sync::Arc;

use postretro_memory::Lifetime;

use super::level_work::LevelWork;

#[test]
fn a_levels_work_is_open_until_its_last_guard_drops_on_any_thread() {
    const A: Lifetime = Lifetime::LevelSet(3);
    const B: Lifetime = Lifetime::LevelSet(4);
    let work = Arc::new(LevelWork::default());
    let first = work.begin(A);
    let second = work.begin(A);
    let other = work.begin(B);
    assert_eq!((work.open(A), work.open(B)), (2, 1));

    drop(first);
    assert_eq!((work.open(A), work.open(B)), (1, 1));
    std::thread::spawn(move || drop(second)).join().unwrap();
    assert_eq!((work.open(A), work.open(B)), (0, 1));
    drop(other);
    assert_eq!(work.open(B), 0);
}

#[test]
fn work_that_is_no_levels_is_not_counted() {
    let work = Arc::new(LevelWork::default());
    for lifetime in [Lifetime::Device, Lifetime::Retiring] {
        assert!(work.begin(lifetime).is_none());
        assert_eq!(work.open(lifetime), 0);
    }
}
