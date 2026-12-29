// Per-recipient quick-melee record: what the host's copy of the recipient's own
// quick weapon stands at, beside the state slots that describe its active one.
// See: context/lib/networking.md §Combat authority

use bitcode::{Decode, Encode};

/// The owner-private state of one of a pawn's quick-melee weapons: the one for the
/// weapon in its host's hand. It names no wieldable slot, since it sits in none.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
pub struct WireQuickMelee {
    /// The host instance, as its row in the owner's tuning names it. Host and client
    /// switch guns a round trip apart, so the record may be of another than the
    /// client's present one.
    pub instance: u32,
    /// Recovery left, in milliseconds.
    pub cooldown_ms: f32,
    pub overheated: bool,
    /// Cell charge; `None` for a weapon that runs none.
    pub cell: Option<f32>,
}

impl WireQuickMelee {
    /// Whether every value is a finite, non-negative amount.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let amount = |value: f32| value.is_finite() && value >= 0.0;
        amount(self.cooldown_ms) && self.cell.is_none_or(amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_round_trips_and_an_impossible_amount_is_refused() {
        let record = WireQuickMelee {
            instance: 41,
            cooldown_ms: 125.5,
            overheated: true,
            cell: Some(3.0),
        };
        let decoded: WireQuickMelee = crate::wire::decode(&crate::wire::encode(&record)).unwrap();
        assert_eq!(decoded, record);
        assert!(record.is_valid());
        for amount in [f32::NAN, f32::INFINITY, -1.0] {
            let cooldown = WireQuickMelee {
                cooldown_ms: amount,
                ..record
            };
            let cell = WireQuickMelee {
                cell: Some(amount),
                ..record
            };
            assert!(!cooldown.is_valid() && !cell.is_valid(), "{amount}");
        }
    }
}
