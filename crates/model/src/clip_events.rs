// Clip events: named moments and spans a glTF animation carries in `extras.events`.
// See: context/lib/resource_management.md §7 (Clip events)

use serde_json::Value;

// One name rule for the loader and descriptor `action.at` alike.
pub use postretro_foundation::is_clip_event_name;

/// A named moment in a clip, or a named span of one. Either fires at `time`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipEvent {
    /// Unique within its clip; matches [`is_clip_event_name`].
    pub name: String,
    /// Seconds from the clip's start, within `0..=duration`.
    pub time: f32,
    /// Where a span ends, in seconds from the clip's start: after `time`, at most
    /// `duration`. `None` for a moment.
    pub end: Option<f32>,
}

impl ClipEvent {
    /// How far through this span `time` is, `0..=1`. `None` outside it, and always
    /// for a moment. Both ends count as inside, so a span that runs to the clip's
    /// end reads 1 on the last frame.
    pub fn span_progress(&self, time: f32) -> Option<f32> {
        let end = self.end?;
        (self.time..=end)
            .contains(&time)
            .then_some((time - self.time) / (end - self.time))
    }
}

/// Slack on the `time ≤ duration` and `end ≤ duration` bounds: exporters write
/// key times through `f32`, and an event on a clip's last key must not read as
/// past its end.
const DURATION_SLACK: f32 = 1.0e-4;

/// Read an animation's `extras.events`: a list of `{ name, time }`, or
/// `{ name, time, end }` for a span, both in seconds from the clip's start.
///
/// Events are author metadata, not load-critical data. Any malformed list warns
/// once and the clip loads with its keys and no events: not a list, an entry
/// without a valid name or a finite time, a time outside `0..=duration`, an `end`
/// that is not finite, not after `time` or past the clip, or a duplicate name.
pub(crate) fn read_clip_events(
    extras: &gltf::json::Extras,
    duration: f32,
    clip_name: &str,
    path_str: &str,
) -> Vec<ClipEvent> {
    let Some(raw) = extras.as_ref() else {
        return Vec::new();
    };
    let Ok(Value::Object(extras)) = serde_json::from_str::<Value>(raw.get()) else {
        return Vec::new();
    };
    let Some(events) = extras.get("events") else {
        return Vec::new();
    };
    match parse_events(events, duration) {
        Ok(events) => events,
        Err(reason) => {
            log::warn!(
                "[Model] malformed extras.events on clip '{clip_name}' in {path_str}: {reason}; \
                 loading the clip without events"
            );
            Vec::new()
        }
    }
}

fn parse_events(events: &Value, duration: f32) -> Result<Vec<ClipEvent>, String> {
    let Value::Array(entries) = events else {
        return Err("expected a list".to_string());
    };
    let mut parsed: Vec<ClipEvent> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| is_clip_event_name(name))
            .ok_or_else(|| format!("event {index} needs a name matching [A-Za-z_][A-Za-z0-9_]*"))?;
        let time = entry
            .get("time")
            .and_then(finite_seconds)
            .ok_or_else(|| format!("event '{name}' needs a numeric time"))?;
        if time < 0.0 || time > duration + DURATION_SLACK {
            return Err(format!(
                "event '{name}' at {time} s is outside the clip (0 to {duration} s)"
            ));
        }
        if parsed.iter().any(|event| event.name == name) {
            return Err(format!("event '{name}' is named twice"));
        }
        let time = time.min(duration);
        let end = entry
            .get("end")
            .map(|end| parse_span_end(end, name, time, duration))
            .transpose()?;
        parsed.push(ClipEvent {
            name: name.to_string(),
            time,
            end,
        });
    }
    Ok(parsed)
}

fn parse_span_end(end: &Value, name: &str, time: f32, duration: f32) -> Result<f32, String> {
    let end = finite_seconds(end).ok_or_else(|| format!("event '{name}' needs a numeric end"))?;
    if end > duration + DURATION_SLACK {
        return Err(format!(
            "event '{name}' ends at {end} s, outside the clip (0 to {duration} s)"
        ));
    }
    // Checked as it will be stored, so no span loads empty.
    let end = end.min(duration);
    if end <= time {
        return Err(format!(
            "event '{name}' ends at {end} s, not after its start at {time} s"
        ));
    }
    Ok(end)
}

fn finite_seconds(value: &Value) -> Option<f32> {
    value
        .as_f64()
        .map(|seconds| seconds as f32)
        .filter(|seconds| seconds.is_finite())
}

#[cfg(test)]
mod tests {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    use super::*;

    fn extras(json: &str) -> gltf::json::Extras {
        Some(serde_json::from_str(json).expect("test raw JSON parses"))
    }

    #[test]
    fn read_clip_events_keeps_a_span_end() {
        let events = read_clip_events(
            &extras(
                r#"{"events":[
                    {"name":"hit","time":0.3},
                    {"name":"lift","time":0.1,"end":0.4},
                    {"name":"rest","time":0.6,"end":1.00001}
                ]}"#,
            ),
            1.0,
            "punch",
            "lib.gltf",
        );
        let event = |name: &str, time, end| ClipEvent {
            name: name.into(),
            time,
            end,
        };
        assert_eq!(
            events,
            vec![
                event("hit", 0.3, None),
                event("lift", 0.1, Some(0.4)),
                event("rest", 0.6, Some(1.0)),
            ]
        );
    }

    #[test]
    fn a_bad_span_end_drops_the_clips_events() {
        for (label, time, end) in [
            ("at its start", "0.5", "0.5"),
            ("before its start", "0.5", "0.4"),
            ("past the clip", "0.5", "1.5"),
            ("empty once held to the clip", "1.0", "1.00005"),
            ("not finite as f32", "0.5", "1e300"),
            ("not a number", "0.5", "\"late\""),
            ("null", "0.5", "null"),
        ] {
            let capture = LogCapture::start();
            let events = read_clip_events(
                &extras(&format!(
                    r#"{{"events":[
                        {{"name":"hit","time":0.3}},
                        {{"name":"lift","time":{time},"end":{end}}}
                    ]}}"#
                )),
                1.0,
                "punch",
                "lib.gltf",
            );
            assert!(events.is_empty(), "{label}: no events load");
            capture.assert_logged_once(Level::Warn, "malformed extras.events on clip 'punch'");
        }
    }

    #[test]
    fn read_clip_events_accepts_an_event_on_the_last_key() {
        let events = read_clip_events(
            &extras(r#"{"events":[{"name":"done","time":0.50001}]}"#),
            0.5,
            "punch",
            "lib.gltf",
        );
        assert_eq!(
            events,
            vec![ClipEvent {
                name: "done".into(),
                time: 0.5,
                end: None,
            }]
        );
    }

    #[test]
    fn span_progress_runs_from_its_start_to_its_end_and_is_none_elsewhere() {
        let span = ClipEvent {
            name: "release_l".into(),
            time: 0.5,
            end: Some(1.5),
        };
        for (time, expected) in [
            (0.49, None),
            (0.5, Some(0.0)),
            (0.75, Some(0.25)),
            (1.5, Some(1.0)),
            (1.51, None),
        ] {
            let progress = span.span_progress(time);
            assert_eq!(progress.is_some(), expected.is_some(), "at {time} s");
            if let (Some(progress), Some(expected)) = (progress, expected) {
                assert!((progress - expected).abs() < 1.0e-6, "at {time} s");
            }
        }

        let moment = ClipEvent { end: None, ..span };
        assert_eq!(moment.span_progress(0.5), None);
    }
}
