//! What starts an activation, which of a weapon's actions it runs, and which of
//! a pawn's two weapons runs it.

use super::{ActivationInput, ActivationToken};

/// The button that starts an activation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[repr(u8)]
pub enum ActivationLane {
    #[default]
    Primary = 0,
    Secondary = 1,
    /// Quick melee, on the pawn's quick-melee weapon.
    Quick = 2,
}

/// The action an activation runs, as a weapon authors it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationAction {
    Primary,
    Secondary,
}

/// The two weapons a pawn can run at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ActivatedWeapon {
    InHand = 0,
    Quick = 1,
}

impl ActivationLane {
    pub const ALL: [Self; 3] = [Self::Primary, Self::Secondary, Self::Quick];
    pub const COUNT: usize = Self::ALL.len();

    pub fn from_tag(tag: u8) -> Option<Self> {
        Self::ALL.get(usize::from(tag)).copied()
    }

    /// Place in an array with one entry per lane.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The one place a lane becomes an action: quick melee runs its weapon's
    /// main one.
    pub const fn action(self) -> ActivationAction {
        match self {
            Self::Primary | Self::Quick => ActivationAction::Primary,
            Self::Secondary => ActivationAction::Secondary,
        }
    }

    pub const fn weapon(self) -> ActivatedWeapon {
        match self {
            Self::Primary | Self::Secondary => ActivatedWeapon::InHand,
            Self::Quick => ActivatedWeapon::Quick,
        }
    }
}

impl ActivatedWeapon {
    pub const ALL: [Self; 2] = [Self::InHand, Self::Quick];
    pub const COUNT: usize = Self::ALL.len();

    /// Place in an array with one entry per weapon.
    pub const fn index(self) -> usize {
        self as usize
    }
}

impl ActivationInput {
    /// The part of a pawn's input that `weapon` runs on.
    pub fn for_weapon(self, weapon: ActivatedWeapon) -> Self {
        let own = |token: &ActivationToken| token.lane.weapon() == weapon;
        Self {
            initiation: self.initiation.filter(own),
            release: self.release.filter(|release| own(&release.token)),
            cancel: self.cancel.filter(own),
            strike: self.strike,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActivationRelease, DeclaredStrike};

    #[test]
    fn a_lane_tag_reads_back_and_one_past_the_last_names_none() {
        for lane in ActivationLane::ALL {
            assert_eq!(ActivationLane::from_tag(lane as u8), Some(lane));
        }
        assert_eq!(ActivationLane::from_tag(3), None);
    }

    #[test]
    fn each_weapon_takes_only_its_own_edges() {
        let token = |lane, start_tick| ActivationToken { start_tick, lane };
        let input = ActivationInput {
            initiation: Some(token(ActivationLane::Quick, 9)),
            release: None,
            cancel: Some(token(ActivationLane::Secondary, 4)),
            strike: DeclaredStrike {
                index: 1,
                speed_thousandths: 1500,
            },
        };
        let hand = input.for_weapon(ActivatedWeapon::InHand);
        assert_eq!((hand.initiation, hand.cancel), (None, input.cancel));
        let quick = input.for_weapon(ActivatedWeapon::Quick);
        assert_eq!((quick.initiation, quick.cancel), (input.initiation, None));
        assert_eq!(quick.strike, input.strike);

        let released = ActivationInput {
            release: Some(ActivationRelease {
                token: token(ActivationLane::Primary, 3),
                release_tick: 8,
            }),
            ..Default::default()
        };
        assert!(
            released
                .for_weapon(ActivatedWeapon::InHand)
                .release
                .is_some()
        );
        assert!(
            released
                .for_weapon(ActivatedWeapon::Quick)
                .release
                .is_none()
        );
    }
}
