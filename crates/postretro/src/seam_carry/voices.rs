//! The sounds a player hears as they cross: their own play on, one inside the
//! seam goes with it, and the rest of the level left fades.
//! See: context/lib/audio.md §5

use glam::Vec3;
use postretro_sim::seam_stage::{SeamCapsule, SeamStage};

use crate::App;

impl App {
    /// Before the seams go: what sounds inside `seam` plays on where that spot
    /// lies in the level held beside this one.
    pub(crate) fn take_voices_through(&mut self, seam: &str) {
        let mapping = self.mapping_through(seam);
        let inside = points_inside(&self.seam_stage, seam);
        let Some(audio) = self.session.as_mut().and_then(|it| it.audio.as_mut()) else {
            return;
        };
        match mapping {
            Some(mapping) => audio.carry_positional(
                |point| mapping.point(point.into()).into(),
                |point| inside(point.into()),
            ),
            None => audio.fade_out_positional(),
        }
    }
}

/// Whether a point lies inside `seam`. None does in a seam that is not there.
pub(crate) fn points_inside<'a>(stage: &'a SeamStage, seam: &str) -> impl Fn(Vec3) -> bool + 'a {
    let index = stage.index_by_name(seam);
    move |center| {
        let point = SeamCapsule {
            center,
            radius: 0.0,
            half_height: 0.0,
        };
        index.is_some_and(|index| stage.contains(index, point))
    }
}
