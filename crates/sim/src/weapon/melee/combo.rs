// Which strike of its action a start begins. Host and client run this over the
// same client ticks, so they derive the same strike.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{
    ACTIVATION_TICKS_PER_SECOND, ActivationToken, CompiledActivation, DeclaredStrike, LiveStrike,
    UNIT_SPEED_THOUSANDTHS, clamp_speed_thousandths,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Start {
    /// `None` for an action that shoots.
    pub strike: Option<LiveStrike>,
    /// It continues a chain, so it waits for no recovery.
    pub continues: bool,
}

impl Start {
    pub fn declared(&self) -> DeclaredStrike {
        self.strike
            .map_or(DeclaredStrike::default(), |strike| DeclaredStrike {
                speed_thousandths: strike.speed_thousandths,
                index: strike.index,
            })
    }
}

/// The strike a start of `program` begins, or `None` where a remote start
/// declares another. `controller` starts only supply a speed, 1 when they
/// declare none: the index is theirs to derive.
pub(crate) fn start_of(
    weapon: &WeaponComponent,
    program: &CompiledActivation,
    mode: Option<u8>,
    token: ActivationToken,
    declared: DeclaredStrike,
    controller: bool,
) -> Option<Start> {
    let chain = (!program.strikes.is_empty())
        .then(|| weapon.continued_chain(token.lane, mode, token.start_tick))
        .flatten();
    let index = chain.map_or(0, |chain| chain.next);
    if !controller && declared.index != index {
        return None;
    }
    let Some(strike) = program.strikes.get(usize::from(index)) else {
        // An action that shoots; a chain never names a strike past its action.
        return program.strikes.is_empty().then_some(Start {
            strike: None,
            continues: false,
        });
    };
    let speed_thousandths = if controller && declared.speed_thousandths == 0 {
        UNIT_SPEED_THOUSANDTHS
    } else {
        clamp_speed_thousandths(declared.speed_thousandths)
    };
    Some(Start {
        strike: Some(LiveStrike {
            index,
            speed_thousandths,
            ticks: strike.timing.ticks(
                speed_thousandths,
                ACTIVATION_TICKS_PER_SECOND,
                usize::from(index) + 1 < program.strikes.len(),
            ),
            base_tick: token.start_tick,
            combo_start: chain.map_or(token.start_tick, |chain| chain.combo_start),
        }),
        continues: chain.is_some(),
    })
}
