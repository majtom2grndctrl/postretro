//! The clip events an attack's `at` names: one event, or a list of them, each
//! a moment the attack fires at.
//! See: context/lib/entity_model.md §7c (Clip-timed attacks).

use std::fmt;

use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::clip_events::is_clip_event_name;

/// Most clip events one `at` may list. The clip clock keeps one bit for each.
pub const MAX_CLIP_MOMENTS: usize = 16;

/// The events in the order they were written; the clip decides the order they
/// fire in. One event is written bare, several as a list, and both round-trip
/// as written, except that a list of one becomes bare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipMoments(Vec<String>);

impl ClipMoments {
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// The one event of a `wield`, whose hand swaps once.
    pub(super) fn only(mut self) -> Result<String, String> {
        match (self.0.pop(), self.0.is_empty()) {
            (Some(event), true) => Ok(event),
            _ => Err("a `wield`'s `at` names one clip event, not a list".into()),
        }
    }

    /// What is wrong with the events `path` names, as one sentence. Checked at
    /// load, where a wrong name would otherwise never match a clip.
    pub fn problem(&self, path: &str) -> Option<String> {
        let events = &self.0;
        if events.is_empty() {
            return Some(format!("`{path}` lists no clip event; name at least one"));
        }
        if events.len() > MAX_CLIP_MOMENTS {
            return Some(format!(
                "`{path}` lists {} clip events; an attack fires at no more than {MAX_CLIP_MOMENTS}",
                events.len()
            ));
        }
        events.iter().enumerate().find_map(|(index, event)| {
            let entry = match events.len() {
                1 => path.to_string(),
                _ => format!("{path}[{index}]"),
            };
            if !is_clip_event_name(event) {
                return Some(format!(
                    "`{entry}` (\"{event}\") must name a clip event matching `[A-Za-z_][A-Za-z0-9_]*`"
                ));
            }
            events[..index].contains(event).then(|| {
                format!("`{entry}` names \"{event}\" again; list each clip event once")
            })
        })
    }
}

impl From<&str> for ClipMoments {
    fn from(event: &str) -> Self {
        Self(vec![event.to_string()])
    }
}

impl<const N: usize> From<[&str; N]> for ClipMoments {
    fn from(events: [&str; N]) -> Self {
        Self(events.map(str::to_string).into())
    }
}

impl From<Vec<String>> for ClipMoments {
    fn from(events: Vec<String>) -> Self {
        Self(events)
    }
}

impl Serialize for ClipMoments {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.as_slice() {
            [event] => event.serialize(serializer),
            events => events.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for ClipMoments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Events;

        impl<'de> Visitor<'de> for Events {
            type Value = ClipMoments;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a clip event name or a list of them")
            }

            fn visit_str<E>(self, event: &str) -> Result<Self::Value, E> {
                Ok(ClipMoments::from(event))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut events = Vec::new();
                while let Some(event) = seq.next_element()? {
                    events.push(event);
                }
                Ok(ClipMoments(events))
            }
        }

        deserializer.deserialize_any(Events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_event_round_trips_bare_and_several_as_a_list() {
        for (json, moments) in [
            (serde_json::json!("hit"), ClipMoments::from("hit")),
            (
                serde_json::json!(["hit_2", "hit"]),
                ClipMoments::from(["hit_2", "hit"]),
            ),
        ] {
            assert_eq!(serde_json::to_value(&moments).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<ClipMoments>(json).unwrap(),
                moments
            );
        }
        for wrong in [
            serde_json::json!(false),
            serde_json::json!(["hit", false]),
            serde_json::json!({ "hit": 1 }),
        ] {
            assert!(serde_json::from_value::<ClipMoments>(wrong).is_err());
        }
    }

    #[test]
    fn a_problem_names_its_entry() {
        let problem = |events: Vec<&str>| {
            ClipMoments::from(events.into_iter().map(str::to_string).collect::<Vec<_>>())
                .problem("release.at")
        };
        assert_eq!(problem(vec!["hit"]), None);
        assert_eq!(problem(vec!["hit", "hit_2"]), None);
        for (events, entry, says) in [
            (vec![], "`release.at`", "no clip event"),
            (vec!["2hit"], "`release.at`", "must name a clip event"),
            (vec!["hit", ""], "`release.at[1]`", "must name a clip event"),
            (vec!["a", "b", "a"], "`release.at[2]`", "again"),
        ] {
            let problem = problem(events).expect("refused");
            assert!(problem.contains(entry), "{problem}");
            assert!(problem.contains(says), "{problem}");
        }
        let many: Vec<String> = (0..=MAX_CLIP_MOMENTS).map(|n| format!("e{n}")).collect();
        let events = |count: usize| ClipMoments::from(many[..count].to_vec());
        assert_eq!(events(MAX_CLIP_MOMENTS).problem("at"), None);
        let over = events(MAX_CLIP_MOMENTS + 1).problem("at").unwrap();
        assert!(over.contains("no more than 16"), "{over}");
    }
}
