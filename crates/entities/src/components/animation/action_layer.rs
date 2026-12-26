// A body's action layer: the clips drawn over its base state this frame.
// See: context/lib/entity_model.md §7b

/// What a mesh's action layer draws this frame, or nothing.
///
/// Presentation writes it once per frame from weapon state and the body samplers
/// read it. The base state's clock, hit zones, posed muzzles and replication never
/// do. Excluded from equality like
/// [`ZeroPhaseStates`](super::ZeroPhaseStates): it is derived every frame, so a
/// component's identity does not change with it.
///
/// Built whole each frame by one of its constructors. A fade that has finished is
/// the pose it led to, whichever constructor describes it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ActionLayer {
    blend: Option<ActionBlend>,
    interrupt: Option<ActionInterrupt>,
}

/// One clip on an action layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionClip {
    /// Index into the model's clip list, resolved from the wielder's own state.
    pub clip_index: usize,
    /// Clip-local seconds.
    pub time: f32,
    /// Whether time past the clip's end repeats it, or holds its last pose.
    pub looping: bool,
}

/// The two poses a layer blends, and how far it has come from the first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionBlend {
    from: ActionFrom,
    to: Option<ActionClip>,
    weight: f32,
}

impl ActionBlend {
    pub fn from(&self) -> ActionFrom {
        self.from
    }

    /// The clip the layer is playing or fading to; `None` is the base pose.
    pub fn to(&self) -> Option<ActionClip> {
        self.to
    }

    /// `0.0` → all [`from`](Self::from), `1.0` → all [`to`](Self::to).
    pub fn weight(&self) -> f32 {
        self.weight
    }
}

/// What a layer fades out of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionFrom {
    Base,
    Clip(ActionClip),
    /// The pose drawn when the fade under `tag` interrupted another. `fallback`
    /// stands in while that pose is not held; `None` is the base pose.
    Snapshot {
        tag: u64,
        fallback: Option<ActionClip>,
    },
}

/// A fade cut short by the one under `tag`, as it was last drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionInterrupt {
    pub tag: u64,
    pub previous: ActionBlend,
}

impl ActionLayer {
    /// `clip` alone, at full weight.
    pub fn playing(clip: ActionClip) -> Self {
        Self::steady(Some(clip))
    }

    /// A fade between two steady layers. `None` on either side is the base pose, so
    /// this also fades an action in or out.
    pub fn fading(from: Option<ActionClip>, to: Option<ActionClip>, weight: f32) -> Self {
        Self::fade(from.map_or(ActionFrom::Base, ActionFrom::Clip), to, weight)
    }

    /// A fade to `to` that began while the layer drew `previous`, itself mid-fade.
    ///
    /// Pass the same `tag` and `previous` for as long as this fade runs: the pose is
    /// frozen on its first drawn frame, and again if the body was out of sight.
    /// `tag` names this fade among one body's; the next interrupt needs another.
    pub fn interrupting(
        tag: u64,
        previous: ActionBlend,
        to: Option<ActionClip>,
        weight: f32,
    ) -> Self {
        let from = ActionFrom::Snapshot {
            tag,
            fallback: previous.to,
        };
        let mut layer = Self::fade(from, to, weight);
        layer.interrupt = layer
            .blend
            .filter(|blend| blend.from == from)
            .map(|_| ActionInterrupt { tag, previous });
        layer
    }

    /// What the layer draws, or `None` for the base pose alone.
    pub fn blend(&self) -> Option<ActionBlend> {
        self.blend
    }

    /// The interrupted fade whose drawn pose [`blend`](Self::blend) fades out of.
    pub fn interrupt(&self) -> Option<ActionInterrupt> {
        self.interrupt
    }

    fn steady(clip: Option<ActionClip>) -> Self {
        Self {
            blend: clip.map(|clip| ActionBlend {
                from: ActionFrom::Base,
                to: Some(clip),
                weight: 1.0,
            }),
            interrupt: None,
        }
    }

    fn fade(from: ActionFrom, to: Option<ActionClip>, weight: f32) -> Self {
        // A weight that is no number comes of a zero-length fade.
        if weight >= 1.0 || weight.is_nan() {
            return Self::steady(to);
        }
        if from == ActionFrom::Base && to.is_none() {
            return Self::default();
        }
        Self {
            blend: Some(ActionBlend {
                from,
                to,
                weight: weight.max(0.0),
            }),
            interrupt: None,
        }
    }
}

impl PartialEq for ActionLayer {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(clip_index: usize) -> ActionClip {
        ActionClip {
            clip_index,
            time: 0.25,
            looping: false,
        }
    }

    fn blend(layer: ActionLayer) -> ActionBlend {
        layer.blend().expect("the layer draws")
    }

    /// A finished fade asks the samplers for neither its outgoing pose nor a
    /// capture, however it is described.
    #[test]
    fn a_finished_fade_is_the_pose_it_led_to() {
        let cut = blend(ActionLayer::fading(None, Some(clip(1)), 0.4));
        let settled = blend(ActionLayer::playing(clip(2)));
        for weight in [1.0, 1.5, f32::NAN] {
            for layer in [
                ActionLayer::fading(Some(clip(1)), Some(clip(2)), weight),
                ActionLayer::interrupting(9, cut, Some(clip(2)), weight),
            ] {
                assert_eq!(layer.blend(), Some(settled), "at {weight}");
                assert_eq!(layer.interrupt(), None, "at {weight}");
            }
            for layer in [
                ActionLayer::fading(Some(clip(1)), None, weight),
                ActionLayer::interrupting(9, cut, None, weight),
            ] {
                assert_eq!(layer.blend(), None, "faded out at {weight}");
                assert_eq!(layer.interrupt(), None, "faded out at {weight}");
            }
        }
        assert_eq!(ActionLayer::fading(None, None, 0.5).blend(), None);
        let early = blend(ActionLayer::fading(None, Some(clip(1)), -0.5));
        assert_eq!(early.weight(), 0.0);
    }

    #[test]
    fn an_interrupting_fade_carries_what_it_cut_and_falls_back_on_where_that_led() {
        let cut = blend(ActionLayer::fading(None, Some(clip(1)), 0.4));
        let layer = ActionLayer::interrupting(9, cut, Some(clip(2)), 0.0);
        let from = ActionFrom::Snapshot {
            tag: 9,
            fallback: Some(clip(1)),
        };
        assert_eq!(blend(layer).from(), from);
        let interrupt = layer.interrupt().expect("captures");
        assert_eq!((interrupt.tag, interrupt.previous), (9, cut));

        // Interrupted again on its way out: the base pose stands in.
        let out = blend(ActionLayer::interrupting(10, blend(layer), None, 0.5));
        let again = ActionLayer::interrupting(11, out, Some(clip(1)), 0.5);
        let from = ActionFrom::Snapshot {
            tag: 11,
            fallback: None,
        };
        assert_eq!(blend(again).from(), from);
    }
}
