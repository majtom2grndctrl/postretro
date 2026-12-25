//! Several loads on one issuer and decode pool: order across loads, retiring
//! a load, and what one route's failure leaves alone.
//! See: context/lib/testing_guide.md

use std::sync::Arc;

use super::drain_budget::DrainClass::{self, Lead, Prefetch, Visible};
use super::issuer::READ_ISSUER_THREAD_NAME;
use super::issuer_busy::IssuerBusyLog;
use super::load::LoadRank::{self, Beside, Running};
use super::load_test_fixture::{Fault, Journal, LEN, Load, offset, wait_until};
use super::request::StreamResource::{LightmapBlock, ReflectionProbe, Sh};
use super::stream_io::StreamIo;

const L: i64 = LEN as i64;

fn loads<const N: usize>(names: [(&'static str, LoadRank); N]) -> (Arc<Journal>, [Load; N]) {
    let journal = Arc::new(Journal::default());
    let loads = names.map(|(name, rank)| Load::new(name, rank, &journal));
    (journal, loads)
}

fn wait_for(journal: &Journal, what: &str, count: usize) {
    wait_until(what, || journal.all(what).len() >= count);
}

// P77 (read half): mandatory work goes first across loads, the running
// load's ahead of the other's whatever its class or offset; then optional
// work in the same load order.
#[test]
fn reads_go_by_tier_then_load_never_by_offset_or_class_across_loads() {
    let mut io = StreamIo::with_decode_threads(1);
    // B is older than A, so only their ranks can put A first.
    let (journal, [b, a]) = loads([("B", Beside), ("A", Running)]);
    let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
    b.reads.hold(offset(Sh, 9));
    b_sh.submit(9, Prefetch);
    wait_for(&journal, "read", 1);
    b_sh.submit(1, Prefetch);
    b_sh.submit(2, Visible);
    a_sh.submit(5, Prefetch);
    a_sh.submit(8, Lead);
    a_sh.submit(7, Lead);
    b.reads.release_all();
    wait_for(&journal, "delivered", 6);
    assert_eq!(
        journal.all("read"),
        ["B.s9", "A.s7", "A.s8", "B.s2", "A.s5", "B.s1"]
    );
}

// P77: A's mandatory decode is taken before every queued decode of B's, of
// any class; a running one finishes, and a departed job still goes first.
#[test]
fn decodes_go_departed_first_then_by_tier_then_load() {
    let mut io = StreamIo::with_decode_threads(1);
    let (journal, [b, a]) = loads([("B", Beside), ("A", Running)]);
    let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
    let a_lightmap = a.open(&mut io, LightmapBlock);
    b.decodes.hold(9);
    b_sh.submit(9, Prefetch);
    wait_for(&journal, "decode", 1);
    b_sh.submit(1, Visible);
    b_sh.submit(2, Prefetch);
    b_sh.submit(3, Prefetch);
    a_sh.submit(4, Prefetch);
    a_lightmap.submit(5, Lead);
    wait_for(&journal, "queued", 6);
    b_sh.targets.set(3, None);
    b.decodes.release_all();
    wait_for(&journal, "delivered", 5);
    assert_eq!(journal.all("departed"), ["B.s3"]);
    assert_eq!(
        journal.all("delivered"),
        ["B.s9", "A.b5", "B.s1", "A.s4", "B.s2"]
    );
}

// The frame thread changes a load's rank with no message: the next read
// planned and the next decode taken already follow it.
#[test]
fn a_rank_flip_mid_queue_changes_the_next_read_and_the_next_decode() {
    let mut io = StreamIo::with_decode_threads(1);
    let (journal, [a, b]) = loads([("A", Running), ("B", Beside)]);
    let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
    // The one decode thread holds A.s0; every later decode queues behind it.
    a.decodes.hold(0);
    a_sh.submit(0, Visible);
    wait_for(&journal, "decode", 1);
    a.reads.hold(offset(Sh, 1));
    a_sh.submit(1, Visible);
    wait_for(&journal, "read", 2);
    for key in [2, 3] {
        a_sh.submit(key, Visible);
        b_sh.submit(key, Visible);
    }
    a.load.set_rank(Beside);
    b.load.set_rank(Running);
    a.reads.release_all();
    wait_for(&journal, "read", 6);
    assert_eq!(
        journal.all("read")[2..],
        ["B.s2", "B.s3", "A.s2", "A.s3"],
        "B ranks first from the next plan on"
    );
    wait_for(&journal, "queued", 6);
    a.load.set_rank(Running);
    b.load.set_rank(Beside);
    a.decodes.release_all();
    wait_for(&journal, "delivered", 6);
    assert_eq!(
        journal.all("decode"),
        ["A.s0", "A.s1", "A.s2", "A.s3", "B.s2", "B.s3"],
        "A ranks first again from the next pickup on"
    );
}

// Two loads of one map ask for the same items at the same offsets.
#[test]
fn equal_requests_of_two_loads_are_neither_absorbed_nor_coalesced() {
    let mut io = StreamIo::with_decode_threads(1);
    let (journal, [a, b]) = loads([("A", Running), ("B", Running)]);
    let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
    a.reads.hold(offset(Sh, 9));
    a_sh.submit(9, Visible);
    wait_for(&journal, "read", 1);
    assert_eq!(a_sh.request(1, Visible), b_sh.request(1, Visible));
    for route in [&a_sh, &b_sh, &a_sh] {
        route.submit(1, Visible);
    }
    a.reads.release_all();
    wait_for(&journal, "delivered", 3);
    assert_eq!(journal.all("read"), ["A.s9", "A.s1", "B.s1"]);
    assert_eq!(journal.all("delivered"), ["A.s9", "A.s1", "B.s1"]);
}

// P24: A retires with a read in flight, reads queued, decodes running and a
// decode queued. B's reads and decodes go on while A's read is still
// blocked, nothing of A starts or is delivered, each charge returns to its
// own ledger, and A's file closes off the frame thread.
#[test]
fn a_load_retired_mid_everything_delivers_nothing_and_holds_nothing_up() {
    let mut io = StreamIo::with_decode_threads(3);
    let (journal, [a, b]) = loads([("A", Running), ("B", Beside)]);
    let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
    // Three decodes run, one of each load's queued behind them.
    for key in [0, 1] {
        a.decodes.hold(key);
        a_sh.submit(key as u32, Visible);
    }
    b.decodes.hold(0);
    b_sh.submit(0, Visible);
    wait_for(&journal, "decode", 3);
    a_sh.submit(2, Visible);
    b_sh.submit(1, Visible);
    wait_until("one decode of each queued", || {
        journal.all("read").len() == 5 && (a.charged(), b.charged()) == (3 * L, 2 * L)
    });
    a.reads.hold(offset(Sh, 5));
    a_sh.submit(5, Visible);
    wait_until("A.s5 in flight", || {
        journal.all("read").last().unwrap() == "A.s5"
    });
    a_sh.submit(6, Visible);
    a_sh.submit(7, Prefetch);

    a.drop_source();
    drop(a_sh);
    wait_until("A's queued decode discarded", || {
        journal.of("A", "discarded") == ["A.s2"]
    });
    b_sh.submit(3, Visible);
    b.decodes.release_all();
    wait_until("B's reads and decodes", || {
        journal.of("B", "delivered").len() == 3
    });
    assert_eq!(b.charged(), 0);
    assert_eq!(
        a.charged(),
        3 * L,
        "two decodes running, one read in flight"
    );

    a.decodes.release_all();
    wait_until("A's running decodes", || {
        journal.of("A", "released").len() == 2
    });
    assert_eq!(a.charged(), L, "the blocked read's own bytes");
    assert!(journal.all("source dropped").is_empty());
    a.reads.release_all();
    wait_for(&journal, "source dropped", 1);
    assert_eq!(a.charged(), 0);
    assert_eq!(
        journal.all("source dropped"),
        [format!("A.{READ_ISSUER_THREAD_NAME}")]
    );
    assert!(journal.of("A", "delivered").is_empty());
    assert_eq!(
        journal.of("A", "read").len(),
        4,
        "no queued read of A's started"
    );
}

// A session's mid-level change of one resource: only its own route retires.
#[test]
fn replacing_one_resources_route_leaves_the_others_reads_undisturbed() {
    let mut io = StreamIo::with_decode_threads(1);
    let (journal, [a]) = loads([("A", Running)]);
    let old_sh = a.open(&mut io, Sh);
    let lightmap = a.open(&mut io, LightmapBlock);
    let probe = a.open(&mut io, ReflectionProbe);
    a.reads.hold(offset(LightmapBlock, 1));
    lightmap.submit(1, Visible);
    wait_for(&journal, "read", 1);
    old_sh.submit(2, Visible);
    lightmap.submit(3, Visible);
    probe.submit(4, Visible);
    drop(old_sh);
    let new_sh = a.open(&mut io, Sh);
    new_sh.submit(5, Visible);
    a.reads.release_all();
    wait_for(&journal, "delivered", 4);
    assert_eq!(
        journal.all("read"),
        ["A.b1", "A.b3", "A.p4", "A.s5"],
        "the read in flight and both queues stand; the old route's read never starts"
    );
    assert_eq!(journal.all("delivered").len(), 4);
    assert_eq!(a.charged(), 0);
}

// Each fault ends its own route; its load's other route, the other load, and
// both threads go on.
#[test]
fn a_gone_receiver_or_a_panicking_route_ends_only_itself() {
    use Fault::*;
    for fault in [
        ReceiverGone,
        PanicOnTargets,
        PanicOnClass,
        PanicOnCharge,
        PanicOnRead,
        PanicOnRecord,
        PanicOnDeliver,
    ] {
        let mut io = StreamIo::with_decode_threads(1);
        let (journal, [a, b]) = loads([("A", Running), ("B", Beside)]);
        let faulty = a.open_with(&mut io, Sh, Some(fault));
        let lightmap = a.open(&mut io, LightmapBlock);
        let b_sh = b.open(&mut io, Sh);
        b.reads.hold(offset(Sh, 9));
        b_sh.submit(9, Visible);
        wait_for(&journal, "read", 1);
        faulty.submit(1, Visible);
        faulty.submit(2, Visible);
        lightmap.submit(3, Visible);
        b_sh.submit(4, Visible);
        b.reads.release_all();
        wait_for(&journal, "delivered", 3);
        let mut delivered = journal.all("delivered");
        delivered.sort_unstable();
        assert_eq!(delivered, ["A.b3", "B.s4", "B.s9"], "{fault:?}");
        assert!(faulty.handle.check().is_err(), "{fault:?} is not silent");
        assert!(
            faulty.handle.submit(faulty.request(5, Visible)).is_err(),
            "{fault:?}"
        );
        assert!(lightmap.handle.check().is_ok(), "{fault:?}");
        drop(io);
        assert_eq!((a.charged(), b.charged()), (0, 0), "{fault:?}");
    }
}

// A playback run's busy log covers the level it measures: every read of that
// load, one sample each, and no other load's.
#[test]
fn a_loads_busy_log_times_each_of_its_own_reads() {
    let mut io = StreamIo::with_decode_threads(1);
    let journal = Arc::new(Journal::default());
    let busy = Arc::new(IssuerBusyLog::default());
    let a = Load::timed("A", Running, &journal, Some(Arc::clone(&busy)));
    let b = Load::new("B", Beside, &journal);
    let (a_sh, b_sh) = (a.open(&mut io, Sh), b.open(&mut io, Sh));
    let submit = |route: &super::load_test_fixture::Resource, keys: std::ops::Range<u32>| {
        keys.for_each(|key| route.submit(key, DrainClass::Visible));
    };
    submit(&a_sh, 0..3);
    submit(&b_sh, 0..2);
    wait_for(&journal, "delivered", 5);
    drop(io);
    assert_eq!(busy.samples().len(), 3);
}
