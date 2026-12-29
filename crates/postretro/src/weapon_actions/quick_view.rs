// The quick-melee weapon in the first-person view, drawn beside the weapon in hand for as
// long as it charges or swings, where it has a model of its own.
// See: context/lib/entity_model.md §Components (Weapon clips)

use super::track::{
    ActionFact, ActionTrack, FadePolicy, FittedAction, FittedBegin, HeldCharge, Swing, WeaponKey,
};

/// What the first-person view knows of a weapon before it draws it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KnownWeapon {
    pub(crate) key: WeaponKey,
    /// The viewmodel it draws, by the first weapon known to draw that one.
    pub(crate) model: Option<WeaponKey>,
}

impl KnownWeapon {
    /// Whether the view draws this, the quick-melee weapon, beside `hand`. One with that
    /// weapon's own model is that weapon, struck another way: its clips play there.
    pub(super) fn is_beside(&self, hand: Option<Self>) -> bool {
        self.model.is_some() && self.model != hand.and_then(|hand| hand.model)
    }
}

#[derive(Clone, Debug)]
pub(super) struct QuickView {
    pub(super) track: ActionTrack,
    /// What the track was last told is out.
    out: Option<WeaponKey>,
}

impl Default for QuickView {
    fn default() -> Self {
        Self {
            track: ActionTrack::new(FadePolicy::WithinOneWeapon),
            out: None,
        }
    }
}

impl QuickView {
    pub(super) fn reset(&mut self) {
        self.track.reset();
        self.out = None;
    }

    /// `begin`, an activation of `weapon`, as one of the weapon this draws.
    pub(super) fn begin(&mut self, at: f64, weapon: WeaponKey, begin: FittedBegin) {
        let (action, mode) = match begin.action {
            FittedAction::Strike(swing) => {
                let own = Swing {
                    quick: None,
                    ..swing
                };
                (FittedAction::Strike(own), swing.strike.mode)
            }
            FittedAction::Charge(held) => {
                let own = HeldCharge {
                    quick: None,
                    ..held
                };
                (FittedAction::Charge(own), held.charge.mode)
            }
            FittedAction::PutAway | FittedAction::Draw | FittedAction::Reload => return,
        };
        // One that is out already goes from pose to pose; any other comes up in its own.
        let taken = match self.out.replace(weapon) {
            Some(out) if out == weapon => ActionFact::Mode(mode),
            _ => ActionFact::Weapon(Some(weapon), mode),
        };
        self.track.push(at, taken);
        self.track
            .push(at, ActionFact::Begin(FittedBegin { action, ..begin }));
    }

    pub(super) fn end(&mut self, at: f64) {
        if self.out.take().is_some() {
            self.track.push(at, ActionFact::Weapon(None, None));
        }
    }

    /// End its charge, and leave the swing that began under to play on.
    pub(super) fn end_charge(&mut self, at: f64) {
        if self.out.is_some() {
            self.track.push(at, ActionFact::ChargeEnd);
        }
    }

    /// Whether the view draws it.
    pub(super) fn is_out(&self) -> bool {
        self.track.swings() || self.track.charges()
    }
}
