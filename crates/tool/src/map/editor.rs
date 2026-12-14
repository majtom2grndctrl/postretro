//! The notice a map write prints while TrenchBroom may hold the map open.
//! Detection itself is shared with the game install (`editor_process`).
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(crate) use crate::editor_process::{Detection, Detector, System};

/// The line a write prints for `detection`, if any, without the
/// `postretro map: <file>: ` prefix.
pub(crate) fn write_notice(detection: Detection) -> Option<String> {
    match detection {
        Detection::Running => Some(
            "warning: TrenchBroom is running, and it does not reload a map changed on disk. \
             If it has this map open, reopen the map there before saving, or that save \
             undoes this write."
                .to_string(),
        ),
        Detection::NotRunning => None,
        Detection::Unavailable => Some(
            "note: TrenchBroom detection is unavailable on this system. If TrenchBroom has \
             this map open, reopen the map there before saving."
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A detector with a fixed answer: the seam a write's tests use.
    struct Fixed(Detection);

    impl Detector for Fixed {
        fn detect(&self) -> Detection {
            self.0
        }
    }

    #[test]
    fn write_notice_warns_while_trenchbroom_runs_and_notes_unavailable_detection() {
        let running = write_notice(Fixed(Detection::Running).detect()).expect("a warning");
        assert!(
            running.starts_with("warning: TrenchBroom is running"),
            "{running}"
        );
        assert!(running.contains("does not reload"), "{running}");

        assert_eq!(write_notice(Fixed(Detection::NotRunning).detect()), None);

        let unavailable = write_notice(Fixed(Detection::Unavailable).detect()).expect("a note");
        assert!(unavailable.starts_with("note: "), "{unavailable}");
        assert!(
            unavailable.contains("detection is unavailable"),
            "{unavailable}"
        );
    }
}
