//! The sounds a player hears as they cross: their own play on, one inside the
//! seam goes with it, and the rest of the level left fades.
//! See: context/lib/audio.md §5

use postretro_foundation::SeamlessMapping;
use postretro_sim::seam_stage::{SeamCapsule, SeamStage};

use crate::App;

impl App {
    /// Before the seams go: what sounds inside `seam` plays on where that spot
    /// lies in the level held beside this one.
    pub(crate) fn take_voices_through(&mut self, seam: &str) {
        let mapping = self.mapping_through(seam);
        let Some(audio) = self.session.as_mut().and_then(|it| it.audio.as_mut()) else {
            return;
        };
        match mapping {
            Some(mapping) => {
                audio.carry_positional(past(mapping), comes_along(&self.seam_stage, seam));
            }
            None => audio.fade_out_positional(),
        }
    }
}

/// Where each point lies past the seam that `mapping` crosses.
pub(crate) fn past(mapping: SeamlessMapping) -> impl Fn([f32; 3]) -> [f32; 3] {
    move |point| mapping.point(point.into()).into()
}

/// Whether a sound at each point comes along through `seam`: it lies inside.
/// None does in a seam that is not there.
pub(crate) fn comes_along<'a>(stage: &'a SeamStage, seam: &str) -> impl Fn([f32; 3]) -> bool + 'a {
    let index = stage.index_by_name(seam);
    move |center| {
        let point = SeamCapsule {
            center: center.into(),
            radius: 0.0,
            half_height: 0.0,
        };
        index.is_some_and(|index| stage.contains(index, point))
    }
}
