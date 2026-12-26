// A connected client's side of the sky controls: the host's record, moved onto this client's script clock.
// See: context/plans/in-progress/living-sky/index.md (Decisions, Control) · context/lib/networking.md §Current contract

use postretro_foundation::{SkyControlMove, SkyControlPath};

use super::state::{Control, SkyControls, map_of_play};

impl SkyControls {
    /// One frame's intake at this client's script time `now`: the newest
    /// received record, if one landed. `offset` is this client's script clock
    /// minus the host's, `None` until it is known; a ramp waits for it, and a
    /// control keeps what it shows until then. A name this level lacks is
    /// ignored.
    pub(crate) fn intake_received(
        &mut self,
        record: Option<Vec<(String, SkyControlMove)>>,
        offset: Option<f64>,
        now: f64,
    ) {
        if self.controls.is_empty() {
            return;
        }
        if let Some(record) = record {
            // A play already under way when this client joined is not drawn.
            let joining = !std::mem::replace(&mut self.has_heard, true);
            for control in &mut self.controls {
                let heard = record
                    .iter()
                    .find(|(name, _)| *name == control.name)
                    .map(|&(_, moved)| moved);
                control.hear(heard, joining, now);
            }
        }
        let Some(offset) = offset else {
            return;
        };
        for control in &mut self.controls {
            if std::mem::take(&mut control.waiting)
                && let Some(heard) = control.heard
            {
                control.take(Some(started(heard, heard.start_time + offset)), 0);
            }
        }
    }

    /// Demotion: every control returns to its start value, and the next record
    /// is heard as a joiner hears its first.
    pub(crate) fn reset_received(&mut self) {
        self.pending.clear();
        self.has_heard = false;
        for control in &mut self.controls {
            control.heard = None;
            control.waiting = false;
            if control.moved.is_some() {
                control.take(None, 0);
            }
        }
        self.write_record();
    }
}

impl Control {
    /// Takes the host's entry where it is a new one: the record repeats in
    /// every snapshot, and a repeat must not start anything over.
    fn hear(&mut self, heard: Option<SkyControlMove>, joining: bool, now: f64) {
        if heard == self.heard {
            return;
        }
        self.heard = heard;
        self.waiting = false;
        let Some(moved) = heard else {
            return self.take(None, 0);
        };
        match moved.path {
            SkyControlPath::Play if joining => self.take(Some(rested(now)), 0),
            // A play is drawn whole from when this client hears of it, however
            // late that is, on the map its host start names.
            SkyControlPath::Play => {
                self.take(Some(started(moved, now)), map_of_play(moved.start_time));
            }
            SkyControlPath::Set { .. } if moved.period_ms <= 0.0 => {
                self.take(Some(started(moved, now)), 0);
            }
            SkyControlPath::Set { .. } => self.waiting = true,
        }
    }
}

fn started(moved: SkyControlMove, start_time: f64) -> SkyControlMove {
    SkyControlMove {
        start_time,
        ..moved
    }
}

/// A play that is over.
fn rested(now: f64) -> SkyControlMove {
    SkyControlMove {
        path: SkyControlPath::Set { from: 0.0, to: 0.0 },
        start_time: now,
        period_ms: 0.0,
    }
}

#[cfg(test)]
#[path = "intake_tests.rs"]
mod tests;
