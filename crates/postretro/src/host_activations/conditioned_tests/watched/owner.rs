// The shooter's own machine in the run: its view, its HUD and its own body, frame by
// frame at the frame rate the test asks for.

use postretro_entities::components::mesh::ActionLayer;

use super::owner_seat::OwnerFrame;
use super::*;
use crate::weapon_actions::machine_test_fixtures::STATES;

/// One frame of the owner's.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    /// The command tick it presents, with the share of the next.
    pub(super) at: f64,
    /// The stamp of the host's last tick by then.
    pub(super) now: u32,
    pub(super) frame: OwnerFrame,
}

fn clip_of(layer: &ActionLayer) -> Option<(WeaponClipAction, f32)> {
    let clip = layer.blend()?.to()?;
    Some((STATES[clip.clip_index - 1].1, clip.time))
}

impl Seen {
    /// The view's clip, or the one it fades into, and the time in it.
    pub(super) fn clip(&self) -> Option<(WeaponClipAction, f32)> {
        clip_of(&self.frame.view)
    }

    pub(super) fn body_action(&self) -> Option<WeaponClipAction> {
        clip_of(&self.frame.body).map(|(action, _)| action)
    }

    pub(super) fn action(&self) -> Option<WeaponClipAction> {
        self.clip().map(|(action, _)| action)
    }

    /// Whether the view is part way from another pose.
    pub(super) fn fades(&self) -> bool {
        let blend = self.frame.view.blend();
        blend.is_some_and(|blend| blend.weight() < 1.0)
    }
}

/// When the owner draws, and all it drew.
#[derive(Debug, Default)]
pub(super) struct Owner {
    /// Frames a tick, on average. 0 stands for one, on the tick.
    pub(super) fps: f64,
    /// When the next is due, in command ticks.
    due: f64,
    pub(super) seen: Vec<Seen>,
    /// The own body, as the log of any other peer's.
    pub(super) body: Log,
}

impl Owner {
    /// Draw the frames due from the command tick `tick`, just run, until the next.
    pub(super) fn draw(&mut self, fixture: &mut Fixture, tick: u32, now: u32, period: u32) {
        let apart = if self.fps > 0.0 {
            60.0 / self.fps
        } else {
            f64::from(period)
        };
        let ran = f64::from(tick);
        if self.fps == 0.0 && !tick.is_multiple_of(period) {
            return;
        }
        self.due = self.due.max(ran);
        while self.due < ran + 1.0 {
            let alpha = (self.due - ran) as f32;
            let frame = fixture.draw_owner(alpha, apart as f32 * DT);
            assert_eq!(
                frame.body_sounds, 0,
                "the player never hears their own body"
            );
            let pawn = fixture.local.borrow().local_player_movement_pawn();
            if let (Some(pawn), Some(tick)) = (pawn, frame.tick) {
                let body = Drawn::read(&fixture.local.borrow(), pawn, tick, Vec::new());
                self.body.push(body);
            }
            self.seen.push(Seen {
                at: self.due,
                now,
                frame,
            });
            self.due += apart;
        }
    }

    pub(super) fn clear(&mut self) {
        self.seen.clear();
        self.body.clear();
    }

    pub(super) fn last(&self) -> &Seen {
        self.seen.last().expect("the owner drew a frame")
    }

    /// Every view sound whose key has `part`, in order.
    pub(super) fn heard(&self, part: &str) -> Vec<&str> {
        let sounds = self.seen.iter().flat_map(|seen| &seen.frame.view_sounds);
        let sounds = sounds.map(String::as_str);
        sounds.filter(|sound| sound.contains(part)).collect()
    }

    pub(super) fn keys(&self) -> Vec<&'static str> {
        let frames = self.seen.iter();
        frames.flat_map(|seen| seen.frame.keys.clone()).collect()
    }

    /// Each change of the weapon in the first-person hand and what its view shows, with
    /// the frame it came on.
    pub(super) fn changes(&self) -> Vec<(f64, &str, Option<WeaponClipAction>)> {
        let mut changes: Vec<(f64, &str, _)> = Vec::new();
        for seen in &self.seen {
            let shown = (seen.frame.weapon.as_deref().unwrap_or(""), seen.action());
            if changes
                .last()
                .is_none_or(|&(_, weapon, action)| (weapon, action) != shown)
            {
                changes.push((seen.at, shown.0, shown.1));
            }
        }
        changes
    }

    /// The actions of [`Self::changes`] alone.
    pub(super) fn actions(&self) -> Vec<Option<WeaponClipAction>> {
        let changes = self.changes().into_iter();
        changes.map(|(_, _, action)| action).collect()
    }

    /// The frames the view shows `action` on.
    pub(super) fn showing(&self, action: WeaponClipAction) -> Vec<&Seen> {
        let seen = self.seen.iter();
        seen.filter(|seen| seen.action() == Some(action)).collect()
    }
}
