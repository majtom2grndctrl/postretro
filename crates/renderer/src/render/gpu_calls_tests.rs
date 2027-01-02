// Which calls the log tells: long ones off the frame thread, marks of any
// length on any thread, and none until something listens.
// See: context/lib/testing_guide.md

use std::sync::mpsc::channel;

use postretro_sim::alloc_probe::AllocSnapshot;

use super::*;

/// What `log`'s listener was told, by name and thread.
fn told(calls: &TimedCalls) -> Vec<(&'static str, String)> {
    let mut told = Vec::new();
    calls.take(|call| told.push((call.what, call.thread)));
    told
}

/// Runs `work` on a thread of `name` to its end.
fn on_thread(name: &str, work: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name(name.to_owned());
        thread.spawn_scoped(scope, work).unwrap().join().unwrap();
    });
}

#[test]
fn a_call_is_long_from_a_millisecond_up() {
    let start = Instant::now();
    let after = |micros| is_long(start, start + Duration::from_micros(micros));
    assert_eq!(
        [after(0), after(999), after(1_000), after(6_000)],
        [false, false, true, true]
    );
}

#[test]
fn a_long_call_off_the_frame_thread_is_told_once_with_its_own_line() {
    let log = CallLog::default();
    let slow = || std::thread::sleep(LONG_CALL);
    // Nobody listens yet.
    on_thread("early", || log.time("submit", slow));
    let calls = log.listen().unwrap();
    assert!(log.clone().listen().is_none(), "one listener a device");

    let before = Instant::now();
    // The frame thread's own is the frame's.
    log.time("submit", slow);
    let mut line = 0;
    on_thread("render-upload", || {
        assert_eq!(log.time("poll", || 7), 7, "too short to tell");
        line = line!() + 1;
        log.time("encoder_finish", slow);
    });
    let mut made = Vec::new();
    calls.take(|call| made.push(call));
    let [call] = made.as_slice() else {
        panic!("{made:?}");
    };
    assert_eq!(
        (call.what, call.thread.as_str()),
        ("encoder_finish", "render-upload")
    );
    assert!(call.site.file().ends_with("gpu_calls_tests.rs"));
    assert_eq!(call.site.line(), line);
    assert!(before < call.start && is_long(call.start, call.end) && call.end < Instant::now());
    assert!(told(&calls).is_empty(), "taken once");
}

#[test]
fn a_mark_is_told_however_short_and_from_the_frame_thread_too() {
    let log = CallLog::default();
    assert!(log.mark("load_dispatch").is_none(), "nobody listens");
    let calls = log.listen().unwrap();
    drop(log.mark("load_dispatch"));
    on_thread("load-pool-0", || drop(log.mark("free_left_level")));
    let frame_thread = std::thread::current().name().unwrap().to_owned();
    let expected = [
        ("load_dispatch", frame_thread),
        ("free_left_level", "load-pool-0".to_owned()),
    ];
    assert_eq!(told(&calls), expected);
}

#[test]
fn a_call_with_no_room_is_counted_lost_and_no_caller_waits() {
    let log = CallLog::default();
    let calls = log.listen().unwrap();
    // A log that waited for room would never send this.
    let (done, is_done) = channel();
    on_thread("render-stream", || {
        (0..UNTAKEN + 3).for_each(|_| drop(log.mark("submit")));
        done.send(()).unwrap();
    });
    is_done.recv().unwrap();
    assert_eq!((told(&calls).len(), calls.lost()), (UNTAKEN, 3));
    // One that hung up loses nothing.
    let lost = Arc::clone(&calls.lost);
    drop(calls);
    drop(log.mark("submit"));
    assert_eq!(lost.load(Ordering::Relaxed), 3);
}

#[test]
fn a_call_too_short_to_tell_allocates_nothing_heard_or_not() {
    let log = CallLog::default();
    let made = |log: &CallLog| {
        let probe = AllocSnapshot::arm();
        (0..100).for_each(|_| log.time("poll", || ()));
        probe.allocs_since()
    };
    on_thread("render-stream", || {
        assert_eq!(made(&log), 0, "nobody listens")
    });
    let _calls = log.listen().unwrap();
    assert_eq!(made(&log), 0, "the frame thread's own");
    on_thread("render-stream", || {
        // A thread's first look at its own id is not the log's to pay for.
        log.time("poll", || ());
        assert_eq!(made(&log), 0);
    });
}
