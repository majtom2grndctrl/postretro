// The swing a weapon shows, from the tick its strike began to the end of that
// strike's whole swing.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::{
    ActivationToken, CompiledStrike, LiveStrike, UNIT_SPEED_THOUSANDTHS, activation_duration_ticks,
    composed_duration_ms,
};

use super::WeaponComponent;

/// A strike's swing goes on past the state that began it: a chained strike is
/// over for the weapon once its chain opens, and what is drawn swings on. This
/// keeps what the drawing needs. It decides nothing: no start, hit or recovery
/// reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownSwing {
    /// The start that swung it.
    pub token: ActivationToken,
    /// The mode the start took, which a selection may have left since.
    pub mode: Option<u8>,
    /// The strike's index in its action.
    pub index: u8,
    /// The swing's length at the speed the start latched. 0 shows nothing.
    pub length_ms: u32,
    /// The client tick it began on. The host may run it later.
    pub base_tick: u32,
    /// The weapon's own clock at the end of the swing's first tick.
    began: u32,
}

impl ShownSwing {
    pub fn new(
        token: ActivationToken,
        mode: Option<u8>,
        strike: &CompiledStrike,
        live: LiveStrike,
        clock: u32,
    ) -> Self {
        let speed = f32::from(live.speed_thousandths) / f32::from(UNIT_SPEED_THOUSANDTHS);
        Self {
            token,
            mode,
            index: live.index,
            length_ms: composed_duration_ms(strike.timing.swing_ms, speed, u32::MAX),
            base_tick: live.base_tick,
            began: clock,
        }
    }

    /// Every tick the swing touches.
    fn ticks(&self) -> u32 {
        activation_duration_ticks(self.length_ms as f32)
    }
}

impl WeaponComponent {
    /// The swing this weapon shows and how many ticks ago it began, 0 on its
    /// first. `None` from the tick its length has run out.
    pub fn swing_shown(&self) -> Option<(ShownSwing, u32)> {
        let (swing, age) = self.last_swing()?;
        (age < swing.ticks()).then_some((swing, age))
    }

    /// [`Self::swing_shown`], a swing of no length included on the tick it
    /// began: it draws nothing, and its strike still happened.
    pub fn swing_begun(&self) -> Option<(ShownSwing, u32)> {
        let (swing, age) = self.last_swing()?;
        (age == 0 || age < swing.ticks()).then_some((swing, age))
    }

    fn last_swing(&self) -> Option<(ShownSwing, u32)> {
        let swing = self.swing?;
        Some((swing, self.activation_clock.wrapping_sub(swing.began)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_foundation::{ActivationLane, WeaponDescriptor};

    fn swung(length_ms: u32) -> WeaponComponent {
        let descriptor: WeaponDescriptor = postretro_foundation::fists_weapon();
        let mut weapon = WeaponComponent::from_descriptor(&descriptor);
        weapon.activation_clock = 41;
        weapon.swing = Some(ShownSwing {
            token: ActivationToken {
                start_tick: 40,
                lane: ActivationLane::Primary,
            },
            mode: None,
            index: 0,
            length_ms,
            base_tick: 40,
            began: 41,
        });
        weapon
    }

    #[test]
    fn a_swing_shows_on_every_tick_its_length_touches() {
        // 100 ms is six ticks, 101 ms touches a seventh.
        for (length_ms, ticks) in [(100, 6), (101, 7), (1, 1)] {
            let mut weapon = swung(length_ms);
            let mut shown = 0;
            while weapon.swing_shown().is_some() {
                shown += 1;
                weapon.activation_clock += 1;
            }
            assert_eq!(shown, ticks, "{length_ms} ms");
        }
    }

    #[test]
    fn a_swing_of_no_length_shows_nothing_and_is_told_of_once() {
        let mut weapon = swung(0);
        assert_eq!(weapon.swing_shown(), None);
        assert!(weapon.swing_begun().is_some());
        weapon.activation_clock += 1;
        assert_eq!(weapon.swing_begun(), None);
    }

    // A lower, a vault, a death and a tuning change all cut through here.
    #[test]
    fn cancelling_a_weapons_work_cuts_a_swing_its_strike_has_outlived() {
        let mut weapon = swung(500);
        assert_eq!(weapon.state.activation_cursor(), None);
        weapon.cancel_activation();
        assert_eq!(weapon.swing, None);
    }

    #[test]
    fn a_refused_start_takes_back_its_own_swing_alone() {
        let mut weapon = swung(500);
        let own = weapon.swing.unwrap().token;
        weapon.end_refused_combo(ActivationToken {
            start_tick: 12,
            ..own
        });
        assert!(weapon.swing.is_some());
        weapon.end_refused_combo(own);
        assert_eq!(weapon.swing, None);
    }
}
