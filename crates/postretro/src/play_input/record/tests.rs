// The record's lines: each frame once, what it cost, its own GPU time, and the
// end of the run.
// See: context/lib/testing_guide.md · context/lib/development_guide.md §6.4

use std::io::Write;
use std::panic::Location;
use std::sync::{Arc, Mutex};

use postretro_renderer::{ClockDoubt, FrameGpuTime, TimedCall};
use serde_json::{Value, json};

use super::super::tests::launch_with;
use super::*;
use crate::alloc_probe::AllocSnapshot;
use crate::cpu_timing::{CpuFrameTimer, FrameStage, TimingGate, WaitSource};
use crate::startup::lifecycle::tests::test_app;

/// What a record wrote, kept to read back.
#[derive(Clone, Default)]
pub(crate) struct Kept(Arc<Mutex<Vec<u8>>>);

impl Kept {
    pub(crate) fn lines(&self) -> Vec<Value> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        let lines = text.lines().map(serde_json::from_str);
        lines.collect::<Result<_, _>>().unwrap()
    }
}

impl Write for Kept {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `app` in play with a timeline to its end, a record of its next frames begun.
pub(crate) fn record_frames(app: &mut App) -> Kept {
    let kept = Kept::default();
    let writer = RecordWriter::writing_to(kept.clone()).unwrap();
    launch_with(app, json!({ "ticks": 9, "commands": [] }));
    app.play_input.record = Some(FrameRecord::new("frames.jsonl".into(), writer));
    app.boot_state = BootState::Running;
    app.start_frame_record();
    kept
}

/// Every line of `app`'s record, which ends here.
pub(crate) fn lines(app: &mut App, kept: &Kept) -> Vec<Value> {
    app.finish_frame_record().unwrap();
    kept.lines()
}

/// `key` of every line.
pub(crate) fn column(lines: &[Value], key: &str) -> Vec<Value> {
    lines.iter().map(|line| line[key].clone()).collect()
}

fn surface_wait(start: Instant, nanos: u64) -> Option<SurfaceWait> {
    Some(SurfaceWait { start, nanos })
}

fn row(frame: u64, presented: bool) -> Message {
    let row = FrameRow {
        frame,
        at_ms: 0.0,
        kind: FrameKind::Ordinary,
        load: None,
        ticks: 1,
        presented,
        interval_ms: None,
        work_ms: Some(1.0),
        wait_ms: Some(0.0),
        acquire_ms: None,
        acquire_at_ms: None,
        present_ms: None,
        present_at_ms: None,
        rows_composed: None,
        held_rows_composed: None,
        lights_promoted: 0,
    };
    let split = CpuSplit::Unasked;
    Message::Frame { row, split }
}

#[test]
fn a_gpu_time_lands_on_its_own_frame_however_late_and_every_frame_has_one_line() {
    let kept = Kept::default();
    let mut writer = RecordWriter::writing_to(kept.clone()).unwrap();
    writer.send(Message::Clock(FrameGpuClock::SubmitToDone));
    writer.send(Message::Level("first".to_string()));
    let frames = 600;
    // Frame 5 had no surface. The time of frame 7 never comes, and each other
    // one's comes three frames later.
    for frame in 0..frames {
        if frame == 300 {
            writer.send(Message::Level("second".to_string()));
        }
        writer.send(row(frame, frame != 5));
        if let Some(timed) = frame.checked_sub(3).filter(|timed| ![5, 7].contains(timed)) {
            writer.send(Message::Gpu(FrameGpuTime {
                frame: timed,
                nanos: timed * 1_000_000,
                doubt: None,
            }));
        }
    }
    let written = writer.finish().unwrap();
    assert_eq!((written.frames, written.without_gpu_time), (frames, 5));

    let lines = kept.lines();
    for (frame, line) in lines.iter().enumerate() {
        assert_eq!(line["frame"], json!(frame));
        let level = if frame < 300 { "first" } else { "second" };
        assert_eq!(line["level"], json!(level), "{line}");
        let (gpu_ms, gpu) = match frame {
            5 => (Value::Null, "not_drawn"),
            7 | 597.. => (Value::Null, "never_came"),
            _ => (json!(frame as f64), "submit_to_done"),
        };
        assert_eq!((&line["gpu_ms"], &line["gpu"]), (&gpu_ms, &json!(gpu)));
    }
}

#[test]
fn a_clock_that_stopped_says_so_on_every_later_frame_and_why_on_the_last_line() {
    let kept = Kept::default();
    let mut writer = RecordWriter::writing_to(kept.clone()).unwrap();
    writer.send(Message::Clock(FrameGpuClock::SubmitToDone));
    for frame in 0..6 {
        writer.send(row(frame, frame != 4));
        if frame < 2 {
            writer.send(Message::Gpu(FrameGpuTime {
                frame,
                nanos: 1_000_000,
                doubt: None,
            }));
        }
        // Frame 2's time was still out.
        if frame == 3 {
            writer.send(Message::ClockStopped("the fault".to_string()));
        }
    }
    let written = writer.finish().unwrap();
    assert_eq!((written.frames, written.without_gpu_time), (6, 4));
    assert!(written.clock_stopped);
    let mut lines = kept.lines();
    let last = json!({ "kind": "gpu_clock_stopped", "why": "the fault", "last_timed": 1 });
    assert_eq!(lines.pop(), Some(last));
    let stopped = "clock_stopped";
    let told = [
        "submit_to_done",
        "submit_to_done",
        stopped,
        stopped,
        "not_drawn",
        stopped,
    ];
    assert_eq!(column(&lines, "gpu"), told);
}

#[test]
fn a_line_tells_the_ticks_both_waits_and_the_time_since_the_last_present() {
    let mut app = test_app();
    app.active_level_source = Some(LevelSource::Catalog("first".to_string()));
    let kept = record_frames(&mut app);
    let ago = |ms| Instant::now() - Duration::from_millis(ms);
    // No surface on the second frame, no time in play on the last.
    for frame in 0..4 {
        app.open_recorded_frame(ago(100));
        for _ in 0..frame {
            app.play_input.record.as_mut().unwrap().tick_ran();
        }
        app.play_input
            .note_surface_wait(surface_wait(ago(60), 30_000_000));
        if frame != 1 {
            app.play_input.note_present(ago(20));
        }
        if frame == 3 {
            app.boot_state = BootState::Loading;
        }
        app.close_recorded_frame();
    }
    let lines = lines(&mut app, &kept);
    let told = |key| column(&lines, key);
    assert_eq!(told("frame"), [0, 1, 2, 3]);
    assert_eq!(told("ticks"), [0, 1, 2, 3]);
    assert_eq!(told("presented"), [true, false, true, true]);
    assert_eq!(told("gpu"), ["off"; 4]);
    assert_eq!(told("level"), ["first"; 4]);
    let last = "loading_screen";
    assert_eq!(told("kind"), ["ordinary", "ordinary", "ordinary", last]);
    let near = |value: &Value, ms: f64| (ms..ms + 15.0).contains(&value.as_f64().unwrap());
    assert!(near(&lines[0]["wait_ms"], 50.0) && near(&lines[0]["work_ms"], 50.0));
    assert!(near(&lines[1]["wait_ms"], 30.0) && near(&lines[1]["work_ms"], 70.0));
    // The wait in its two parts, each from where it began: 40 and 80 ms in.
    for (line, present) in lines.iter().zip([true, false, true]) {
        let start = line["at_ms"].as_f64().unwrap();
        let is = |key: &str, ms: f64| near(&line[key], ms);
        assert_eq!(line["acquire_ms"], 30.0);
        assert!(is("acquire_at_ms", start + 40.0), "{line}");
        let present_ms = line["present_ms"].as_f64();
        assert_eq!(present_ms.is_some(), present, "{line}");
        if present {
            assert!(is("present_ms", 20.0) && is("present_at_ms", start + 80.0));
        }
        let whole = 30.0 + present_ms.unwrap_or(0.0);
        let wait = line["wait_ms"].as_f64().unwrap();
        assert!((wait - whole).abs() < 1.0e-6, "nothing else counts: {line}");
    }
    let timed = [
        "work",
        "wait",
        "acquire",
        "acquire_at",
        "present",
        "present_at",
    ];
    for key in timed {
        assert_eq!(lines[3][format!("{key}_ms")], Value::Null, "{key}");
    }
    // From present to present, over the frame that made none.
    let presented = told("interval_ms");
    assert_eq!(presented[..2], [Value::Null, Value::Null]);
    assert!(presented[2].as_f64().unwrap() >= 0.0);
}

#[test]
fn a_reading_in_doubt_carries_its_bounds_and_one_that_is_not_carries_none() {
    let kept = Kept::default();
    let mut writer = RecordWriter::writing_to(kept.clone()).unwrap();
    writer.send(Message::Clock(FrameGpuClock::SubmitToDone));
    let doubt = ClockDoubt {
        late: 6_000_000,
        least: 9_000_000,
        most: 15_500_000,
    };
    for (frame, doubt) in [(0, Some(doubt)), (1, None)] {
        writer.send(row(frame, true));
        writer.send(Message::Gpu(FrameGpuTime {
            frame,
            nanos: 15_000_000,
            doubt,
        }));
    }
    writer.finish().unwrap();
    let lines = kept.lines();
    let doubted = |line: &Value| {
        let keys = ["gpu_late_ms", "gpu_least_ms", "gpu_most_ms"];
        keys.map(|key| line.get(key).and_then(Value::as_f64))
    };
    // The reading stands as it was read.
    assert_eq!(column(&lines, "gpu_ms"), [15.0, 15.0]);
    assert_eq!(doubted(&lines[0]), [Some(6.0), Some(9.0), Some(15.5)]);
    assert_eq!(doubted(&lines[1]), [None; 3]);
}

#[test]
fn a_long_call_has_a_line_of_its_own_kind_by_the_records_clock() {
    let mut app = test_app();
    let kept = record_frames(&mut app);
    let first = Instant::now();
    let record = app.play_input.record.as_mut().unwrap();
    record.first = Some(first);
    let ms = |ms| Duration::from_millis(ms);
    let site = Location::caller();
    let call = |thread: &str, start, end| TimedCall {
        what: "submit",
        thread: thread.to_owned(),
        site,
        start,
        end,
    };
    record.write_call(first, call("render-upload", first + ms(20), first + ms(26)));
    // One under way as the record's first frame began.
    record.write_call(first, call("render-stream", first - ms(3), first + ms(1)));
    let lines = lines(&mut app, &kept);
    assert_eq!(column(&lines, "kind"), ["call"; 2]);
    assert_eq!(column(&lines, "what"), ["submit"; 2]);
    assert_eq!(column(&lines, "thread"), ["render-upload", "render-stream"]);
    assert_eq!(
        column(&lines, "site"),
        [json!(site.to_string()), json!(site.to_string())]
    );
    assert_eq!(column(&lines, "start_ms"), [20.0, -3.0]);
    assert_eq!(column(&lines, "end_ms"), [26.0, 1.0]);
    assert!(lines.iter().all(|line| line.get("frame").is_none()));
}

#[test]
fn a_record_that_lost_a_call_is_an_error() {
    let mut writer = RecordWriter::writing_to(Kept::default()).unwrap();
    writer.send(row(0, true));
    writer.lose(3);
    let reason = writer.finish().unwrap_err().to_string();
    assert!(reason.contains("lost 3"), "{reason}");
}

#[test]
fn a_warm_frame_allocates_nothing() {
    for gate in [TimingGate::OFF, TimingGate::ON] {
        let mut app = test_app();
        app.active_level_source = Some(LevelSource::Catalog("first".to_string()));
        app.cpu_timer = CpuFrameTimer::new(gate);
        let kept = record_frames(&mut app);
        // Begun ahead of the clock, it does no work however busy the machine is.
        let frame = |app: &mut App| {
            let start = Instant::now() + Duration::from_secs(60);
            app.cpu_timer.begin_frame(start);
            app.open_recorded_frame(start);
            app.play_input.note_present(Instant::now());
            app.cpu_timer.commit_frame(Instant::now());
            app.close_recorded_frame();
        };
        (0..8).for_each(|_| frame(&mut app));
        let probe = AllocSnapshot::arm();
        (0..100).for_each(|_| frame(&mut app));
        assert_eq!(probe.allocs_since(), 0, "{gate:?}");
        let lines = lines(&mut app, &kept);
        assert_eq!(lines.len(), 108);
        assert!(lines.iter().all(|line| line.get("cpu").is_none()));
    }
}

/// Frames of `gate`'s timer: one over the limit, one whose time went to the
/// display, and one over it that returned before its end.
fn slow_quick_and_cut_short(gate: TimingGate) -> Vec<Value> {
    let mut app = test_app();
    app.cpu_timer = CpuFrameTimer::new(gate);
    let kept = record_frames(&mut app);
    let ms = |ms: u64| ms * 1_000_000;
    for (waited, ends) in [(ms(20), true), (ms(3_600_000), true), (ms(20), false)] {
        let start = Instant::now() - Duration::from_millis(200);
        app.cpu_timer.begin_frame(start);
        app.open_recorded_frame(start);
        let stages = app.cpu_timer.stages();
        stages.add_nanos(FrameStage::FixedStep, ms(90));
        stages.add_nanos(FrameStage::Render, ms(50));
        stages.add_count(FrameStage::Ticks, 2);
        let nested = app.cpu_timer.nested_mut();
        nested.push_time("sim_tick", Some("fixed_step"), ms(80));
        let (render, acquire) = (FrameStage::Render, WaitSource::Acquire);
        app.cpu_timer.add_wait_within(render, acquire, ms(20));
        app.play_input
            .note_surface_wait(surface_wait(start, waited));
        if ends {
            app.cpu_timer.commit_frame(Instant::now());
        }
        app.close_recorded_frame();
    }
    lines(&mut app, &kept)
}

#[test]
fn a_frame_over_the_limit_carries_its_cpu_by_stage_and_one_under_it_none() {
    let lines = slow_quick_and_cut_short(TimingGate::ON);
    let slow = &lines[0];
    assert_eq!(slow["cpu"], "stages");
    let stages = slow["cpu_stages"].as_array().unwrap();
    let told: Vec<_> = stages
        .iter()
        .map(|stage| (stage["stage"].as_str().unwrap(), &stage["parent"]))
        .collect();
    let (none, nested) = (Value::Null, json!("fixed_step"));
    let expected = [
        ("unattributed", &none),
        ("fixed_step", &none),
        ("render", &none),
        ("sim_tick", &nested),
    ];
    assert_eq!(told, expected, "work alone, by stage: no wait and no total");
    let time = |stage: &Value| stage["ms"].as_f64().unwrap();
    let times: Vec<_> = stages[1..].iter().map(time).collect();
    assert_eq!(times, [90.0, 30.0, 80.0], "the wait is out of its stage");
    let whole = stages.iter().filter(|stage| stage["parent"].is_null());
    let (whole, work) = (whole.map(time).sum::<f64>(), slow["work_ms"].as_f64());
    // The recorder closes the frame a moment after its timer does.
    assert!(whole >= 180.0 && whole <= work.unwrap() + 1.0e-3, "{slow}");

    for key in ["cpu", "cpu_stages"] {
        assert!(lines[1].get(key).is_none(), "{}", lines[1]);
    }
    assert_eq!(lines[2]["cpu"], "cut_short");
    assert!(lines[2].get("cpu_stages").is_none());
}

#[test]
fn a_frame_over_the_limit_with_the_timer_off_says_so_and_changes_nothing_else() {
    let on = slow_quick_and_cut_short(TimingGate::ON);
    let off = slow_quick_and_cut_short(TimingGate::OFF);
    let split = |line: &Value| (line.get("cpu").cloned(), line.get("cpu_stages").cloned());
    let missing = (Some(json!("timer_off")), None);
    assert_eq!(split(&off[0]), missing);
    assert_eq!(split(&off[1]), (None, None));
    assert_eq!(split(&off[2]), missing);
    let others = |line: &Value| {
        let keys = line.as_object().unwrap().keys();
        let mut keys: Vec<_> = keys
            .filter(|key| !key.starts_with("cpu"))
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    for (on, off) in on.iter().zip(&off) {
        assert_eq!(others(on), others(off));
    }
}

#[test]
fn a_record_opens_with_its_timeline_and_is_whole_when_the_run_ends() {
    let dir = tempfile::tempdir().unwrap();
    for (hold, name) in [(false, "exits.jsonl"), (true, "holds.jsonl")] {
        let path = dir.path().join(name);
        let mut app = test_app();
        app.boot_state = BootState::Running;
        launch_with(
            &mut app,
            json!({ "ticks": 9, "hold": hold, "commands": [] }),
        );
        app.play_input.record = Some(FrameRecord::at(&path).unwrap());
        let frame = |app: &mut App| {
            app.open_recorded_frame(Instant::now());
            app.play_input_begin_frame();
            app.close_recorded_frame();
        };
        (0..3).for_each(|_| frame(&mut app));
        if hold {
            app.play_input.run = None;
            (0..2).for_each(|_| frame(&mut app));
        } else {
            app.play_input_session_exits();
            assert!(app.exit_result.is_err(), "the timeline was cut short");
        }
        assert!(app.play_input.record.is_none());
        let text = std::fs::read_to_string(&path).unwrap();
        // Not the frame that started it; of the frames past its end, the one
        // that saw it over.
        assert_eq!(text.lines().count(), if hold { 3 } else { 2 }, "{name}");
        let refused = FrameRecord::at(&path).err().unwrap();
        assert!(refused.contains(name), "{refused}");
    }
}

#[test]
fn a_frame_is_named_for_its_swap_first_then_for_the_load_beside_it() {
    use FrameKind::*;
    let kind =
        |before, after, load, last| FrameKind::of(SwapSeen { before, after }, load, last, true);
    let returning = Some(LoadPhase::Loading);
    assert_eq!(kind(None, Some(2), None, Some(Held)), Swap);
    assert_eq!(kind(Some(2), Some(2), returning, Some(Swap)), Stepper);
    assert_eq!(kind(Some(2), None, returning, Some(Stepper)), LastStepper);
    assert_eq!(kind(None, None, returning, Some(LastStepper)), FirstAfter);
    assert_eq!(kind(None, None, returning, Some(FirstAfter)), Loading);
    assert_eq!(kind(None, None, Some(LoadPhase::Queued), None), Queued);
    assert_eq!(kind(None, None, Some(LoadPhase::Settling), None), Settling);
    assert_eq!(kind(None, None, Some(LoadPhase::Held), None), Held);
    assert_eq!(kind(None, None, None, None), Ordinary);
}
