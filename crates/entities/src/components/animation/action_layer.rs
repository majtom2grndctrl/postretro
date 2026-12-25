// A body's action layer: the clip drawn over its base state this frame.
// See: context/lib/entity_model.md §7b

/// What a mesh's action layer draws this frame, or nothing.
///
/// Presentation writes it once per frame from weapon state and the body samplers
/// read it. The base state's clock, hit zones, posed muzzles and replication never
/// do. Excluded from equality like
/// [`ZeroPhaseStates`](super::ZeroPhaseStates): it is derived every frame, so a
/// component's identity does not change with it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ActionLayer {
    pub clip: Option<ActionClip>,
}

/// One clip on an action layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionClip {
    /// Index into the model's clip list, resolved from the wielder's own state.
    pub clip_index: usize,
    /// Clip-local seconds.
    pub time: f32,
    /// The layer's weight over the base pose, 0..=1.
    pub weight: f32,
}

impl PartialEq for ActionLayer {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
