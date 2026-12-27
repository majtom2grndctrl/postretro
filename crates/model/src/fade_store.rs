// Captured poses that interrupted fades blend out of, for every drawn body.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use crate::anim::{
    LocalTrs, PosedModel, capture_blend, resolve_action, resolve_base, resolve_clip,
    resolve_composed_locals, resolve_fade_source,
};
use crate::sample_params::{
    ActionCapture, ActionSource, CaptureInstruction, FadeCaptures, FadeSource, MeshSampleParams,
    SnapshotTag,
};

/// The drawn thing a captured pose belongs to. The seed alone would not do: the
/// first-person viewmodel shares its pawn's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FadeOwner {
    /// A world entity, by raw `EntityId`. Its ghost draws share its captures.
    Entity(u32),
    /// The first-person viewmodel, by its pawn's seed.
    Viewmodel(u32),
}

impl FadeOwner {
    pub fn layer(self, layer: FadeLayer) -> FadeKey {
        FadeKey { owner: self, layer }
    }
}

/// Which of a body's two fades a captured pose belongs to. They run at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FadeLayer {
    Base,
    Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FadeKey {
    pub owner: FadeOwner,
    pub layer: FadeLayer,
}

/// One captured pose: per-joint local TRS ahead of the pose modifiers, tagged with
/// the fade it was captured for.
#[derive(Clone, Debug)]
struct StoredPose {
    tag: SnapshotTag,
    pose: Vec<LocalTrs>,
    /// A fade drawn since the last [`FadePoseStore::end_collection`] reads it.
    referenced: bool,
}

/// The poses interrupted fades blend out of.
///
/// The draw collectors fill it before they place anything on a body; the mesh pass
/// and the mount sampler then read the same entries, so a mount stays on the body
/// as drawn. One entry per [`FadeKey`]. An entry lives while a collected body fades
/// out of it, so a culled body's is dropped and captured again when it returns.
///
/// Retired buffers are reused, and a frame that captures nothing allocates nothing.
#[derive(Clone, Debug, Default)]
pub struct FadePoseStore {
    entries: HashMap<FadeKey, StoredPose>,
    spare: Vec<Vec<LocalTrs>>,
}

impl FadePoseStore {
    /// Take in one collected body: capture what it asks for, then keep what its
    /// fades read. Without `model` nothing is captured, and the fades read their
    /// fallbacks.
    ///
    /// Drawing a body twice in a frame captures once, and bodies may come in any
    /// order.
    pub fn collect(
        &mut self,
        owner: FadeOwner,
        params: &MeshSampleParams,
        captures: &FadeCaptures,
        model: Option<PosedModel<'_>>,
    ) {
        if let Some(model) = model.map(|model| model.for_owner(owner)) {
            // The base first: the action captures the pose composed over it.
            if let Some(capture) = &captures.base {
                self.capture_base(owner, capture, model);
            }
            if let Some(capture) = &captures.action {
                self.capture_action(owner, params, capture, model);
            }
        }
        self.keep(owner, params);
    }

    /// Keep the poses `params` fades out of through the next
    /// [`end_collection`](Self::end_collection), for a body redrawn from an earlier
    /// frame's sample.
    pub fn keep(&mut self, owner: FadeOwner, params: &MeshSampleParams) {
        if let Some(fade) = &params.fade
            && let FadeSource::Snapshot { tag, .. } = fade.from
        {
            self.reference(owner.layer(FadeLayer::Base), tag);
        }
        if let Some(action) = &params.action {
            for side in [action.from, action.to] {
                if let ActionSource::Snapshot { tag, .. } = side {
                    self.reference(owner.layer(FadeLayer::Action), tag);
                }
            }
        }
    }

    /// Drop every pose no body collected since the last call fades out of. Call it
    /// once per frame, after the last collector of its last view. A pose the frame's
    /// own draws read outlasts it, so rendering may come before or after.
    pub fn end_collection(&mut self) {
        let spare = &mut self.spare;
        self.entries.retain(|_, stored| {
            let keep = std::mem::take(&mut stored.referenced);
            if !keep {
                spare.push(std::mem::take(&mut stored.pose));
            }
            keep
        });
    }

    /// The pose captured for `key` under `tag`. An entry another fade captured is no
    /// match.
    pub fn matching(&self, key: FadeKey, tag: SnapshotTag) -> Option<&[LocalTrs]> {
        self.entries
            .get(&key)
            .filter(|stored| stored.tag == tag)
            .map(|stored| stored.pose.as_slice())
    }

    /// Empty the store at a level change: entity seeds do not outlive a level.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.spare.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn reference(&mut self, key: FadeKey, tag: SnapshotTag) {
        if let Some(stored) = self.entries.get_mut(&key).filter(|entry| entry.tag == tag) {
            stored.referenced = true;
        }
    }

    /// Freeze the base fade in flight. A clip the model lacks leaves nothing to
    /// capture.
    fn capture_base(
        &mut self,
        owner: FadeOwner,
        capture: &CaptureInstruction,
        model: PosedModel<'_>,
    ) {
        let key = owner.layer(FadeLayer::Base);
        if self.matching(key, capture.tag).is_some() {
            return;
        }
        let mut pose = self.spare.pop().unwrap_or_default();
        let outgoing = resolve_fade_source(&capture.outgoing, owner, model.clips, self);
        let incoming = resolve_clip(&capture.incoming, model.clips);
        if let (Some(outgoing), Some(incoming)) = (outgoing, incoming) {
            capture_blend(
                &outgoing,
                &incoming,
                capture.weight,
                model.skeleton,
                &mut pose,
            );
            self.store(key, capture.tag, pose);
        } else {
            self.spare.push(pose);
        }
    }

    /// Freeze the body's composed pose: this frame's base under the interrupted
    /// action.
    fn capture_action(
        &mut self,
        owner: FadeOwner,
        params: &MeshSampleParams,
        capture: &ActionCapture,
        model: PosedModel<'_>,
    ) {
        let key = owner.layer(FadeLayer::Action);
        if self.matching(key, capture.tag).is_some() {
            return;
        }
        let mut pose = self.spare.pop().unwrap_or_default();
        let base = resolve_base(params, owner, model.clips, self);
        let previous = resolve_action(&capture.previous, owner, model.clips, self);
        resolve_composed_locals(
            &base,
            previous.as_ref(),
            model.action_mask,
            model.skeleton,
            &mut pose,
        );
        self.store(key, capture.tag, pose);
    }

    fn store(&mut self, key: FadeKey, tag: SnapshotTag, pose: Vec<LocalTrs>) {
        let replaced = self.entries.insert(
            key,
            StoredPose {
                tag,
                pose,
                referenced: false,
            },
        );
        self.spare.extend(replaced.map(|stored| stored.pose));
    }
}

#[cfg(test)]
#[path = "fade_store_tests.rs"]
mod tests;
