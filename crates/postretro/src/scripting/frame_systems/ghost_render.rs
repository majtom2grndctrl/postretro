// Ghost render collector: each ghost's mesh group at its mapped pose and its link's look
// through the per-ghost flash clamp once a frame, then culled at the mapped cell per view.
// See: context/lib/rendering_pipeline.md §7.9, §7.8 · context/lib/entity_model.md §7d

use std::collections::HashMap;

use glam::{Mat4, Vec3};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityId, EntityRegistry, SlotTable};
use postretro_level_loader::LevelWorld;
use postretro_model::ModelHandle;
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_model::sample_params::FadeCaptures;
use postretro_render_cpu::flash_clamp::GhostLookClamp;
use postretro_render_cpu::flash_limiter::{
    FLASH_LIMITER_SLOT, LimiterFrameInput, LimiterFrameUniform, flash_limiter_enabled_value,
    pack_limiter_frame,
};
use postretro_render_cpu::ghost_instance::GhostInstanceLook;
use postretro_render_cpu::ghost_transparency::GhostTransparency;
use postretro_render_cpu::mesh_instances::{
    MeshInstanceInput, MeshPaletteCacheKey, MeshPresentation, MirrorReach,
};
use postretro_render_cpu::mesh_pass::{locate_mesh_cell, mesh_model_visible, mesh_visible};
use postretro_visibility::VisibleCells;

use super::attachments::{self, HolderPose, SocketPoseResolver};
use super::mesh_anim::MeshClipTables;
use super::mesh_render::{resolve_sample, state_fingerprint};
use super::resample::ResampleClock;
use crate::ghost_links::GhostMember;

/// One ghost: a member entity seen through one link. Generation-checked, so a
/// re-tenanted slot is a new ghost, and a mover in two links is two ghosts.
pub(crate) type GhostDrawKey = (u16, EntityId);

/// The look `member` presents this frame through `clamp`: its link look as the
/// member reads it ([`GhostMember::look`]) at the member's presented opacity
/// (link opacity times membership), limited with its opacity, tint redness
/// and drawn brightness sharing one flash window. The one place a ghost draw
/// collector turns a link look into a drawn look; the skinned, mover and
/// billboard ghost collectors each call it (or [`presented_body_look`]) as
/// they judge a frame, for every presented ghost, whatever any view sees,
/// between their clamp's `begin_frame` and `end_frame`.
pub(crate) fn presented_look(
    clamp: &mut GhostLookClamp<GhostDrawKey>,
    member: &GhostMember,
) -> GhostInstanceLook {
    presented_body_look(clamp, member, 1.0)
}

/// [`presented_look`] for a body that draws at an opacity of its own, a
/// projectile sprite's: `body_opacity` folds into the opacity the limiter
/// judges, so a script animating it is limited like the link look and the
/// capped value is the one that draws.
pub(crate) fn presented_body_look(
    clamp: &mut GhostLookClamp<GhostDrawKey>,
    member: &GhostMember,
    body_opacity: f32,
) -> GhostInstanceLook {
    let link = member.look;
    clamp.present(
        (member.link, member.entity),
        GhostInstanceLook {
            opacity: link.opacity * member.membership * body_opacity,
            saturation: link.saturation,
            tint: link.tint,
        },
    )
}

/// The last instance group built for a ghost: the holder then its attachments,
/// at mapped transforms under ghost palette keys. A fading ghost re-emits it
/// unchanged, since its entity may be gone and its live pose may be outside
/// the volume.
#[derive(Clone, Debug, Default)]
struct GhostGroup {
    instances: Vec<MeshInstanceInput>,
    /// The holder's palette must resample this frame, however far the view.
    force_resample: bool,
    /// Still a ghost this frame; groups of departed ghosts are dropped.
    seen: bool,
}

/// One ghost as this frame presents it, before any view culls it.
#[derive(Debug, Clone, Copy)]
struct JudgedGhost {
    key: GhostDrawKey,
    look: GhostInstanceLook,
    /// Fading at its last in-volume pose ([`GhostMember::frozen`]).
    frozen: bool,
    /// The mapped entity position: a capsule-centred pawn's body centre, and
    /// the model's origin for a member with no mesh origin offset.
    centre: Vec3,
}

/// One frame's read-only inputs beside the members and their looks.
pub(crate) struct GhostJudgeFrame<'a> {
    /// The accumulated animation clock the real mesh draw samples by.
    pub anim_time: f64,
    pub tables: &'a MeshClipTables,
    pub socket_poses: &'a SocketPoseResolver<'a>,
    /// Models whose palette must resample every visible frame (precise hit
    /// zones, pose modifiers), as for the real draw.
    pub force_resample_model: &'a dyn Fn(&ModelHandle) -> bool,
    /// This presented frame's limiter input, or `None` for a capture, which
    /// never involves the limiter.
    pub limiter: Option<LimiterFrameUniform>,
    /// How ghosts draw translucent (`Renderer::ghost_transparency`), so the
    /// limiter judges a dithered ghost on the coverage it presents.
    pub transparency: GhostTransparency,
}

/// What one view culls the judged ghosts against.
pub(crate) struct GhostView<'a> {
    pub world: &'a LevelWorld,
    pub visible: &'a VisibleCells,
    pub camera_pos: Vec3,
}

impl GhostView<'_> {
    /// Whether this view draws a ghost whose holder stands at `holder`, its
    /// body centred on `centre`.
    ///
    /// It culls as its real draw does until its feet are in a closed (solid or
    /// exterior) cell. No real body stands there, but the copy a ghost is shown
    /// in may hold a solid its own copy lacks, and no view draws a closed cell.
    /// The ghost then draws by the cells of its body's centre and top. Both lie
    /// on the body's own axis, so a room it only stands near never draws it,
    /// and one wholly inside the solid stays culled. The posed bounds are no
    /// help here: an animated model's are a cube round its feet that reaches
    /// well past the body.
    fn draws(&self, holder: &Mat4, centre: Vec3) -> bool {
        if mesh_model_visible(self.world, self.visible, holder) {
            return true;
        }
        let foot_cell = locate_mesh_cell(self.world, holder) as usize;
        let feet_closed = self
            .world
            .cells
            .get(foot_cell)
            .is_some_and(|cell| cell.is_solid || cell.is_exterior);
        let top = centre * 2.0 - holder.w_axis.truncate();
        feet_closed
            && [centre, top]
                .into_iter()
                .any(|point| mesh_visible(self.world, self.visible, point))
    }
}

/// Game-side ghost draw collection. Owns no wgpu: it hands the renderer
/// [`MeshPresentation::Ghost`] instances through `set_ghost_mesh_draws`.
///
/// [`Self::judge`] runs once per presented frame or tick. Per ghost member with
/// a mesh: rebuild its group from the presented pose while it is a live member
/// (the same sample, pose inputs and attachment emission as the real draw,
/// under `mapping.matrix()`), or keep the cached group while it fades; limit
/// its presented opacity and tint on the ghost's one flash window, which
/// opacity, tint redness and drawn brightness share. [`Self::collect`] runs
/// once per drawn view: cull each judged group at its mapped pose against the
/// view's visible cells ([`GhostView::draws`]), whatever the real position's
/// visibility.
///
/// Palette caching: ghost instances take [`MeshPaletteCacheKey::Ghost`] keys,
/// never the real entity's. A live ghost samples the same pose as its real
/// draw, but a fading ghost must keep showing its last in-volume pose while
/// the real entity moves on; a shared key would serve it the live pose. The
/// captured fades, keyed by entity and tag, are shared safely: the first
/// of a ghost and its real draw to come captures, and the other samples the same fade.
#[derive(Clone, Debug, Default)]
pub(crate) struct GhostRenderCollector {
    instances: Vec<MeshInstanceInput>,
    /// The last judged frame's ghosts, in member order.
    judged: Vec<JudgedGhost>,
    groups: HashMap<GhostDrawKey, GhostGroup>,
    clamp: GhostLookClamp<GhostDrawKey>,
    /// Entered-state fingerprints per ghost, for the resample policy's
    /// state-change force; rebuilt each judged frame into the scratch and
    /// swapped.
    last_state: HashMap<GhostDrawKey, u64>,
    last_state_scratch: HashMap<GhostDrawKey, u64>,
    /// The resample stride's phase, advanced once per collection.
    resample: ResampleClock,
    world_pose: Vec<Mat4>,
    holder_handles: HashMap<String, ModelHandle>,
    attachment_handles: HashMap<String, ModelHandle>,
}

impl GhostRenderCollector {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Drop every ghost group and the clamp's history: level unload.
    pub(crate) fn clear(&mut self) {
        *self = Self::new();
    }

    /// Settle what each ghost presents this frame: its group and its limited
    /// look. `members` is the frame's ghost set (`GhostLinks::members`), each
    /// carrying its own look. `fades` takes in the poses every ghost fades out
    /// of, a frozen one's kept. Reads no view, so what a ghost shows never
    /// depends on which views draw it, or how many. No allocation once every
    /// ghost's group and model handle exist.
    pub(crate) fn judge(
        &mut self,
        registry: &EntityRegistry,
        members: &[GhostMember],
        fades: &mut FadePoseStore,
        frame: &GhostJudgeFrame<'_>,
    ) {
        self.judged.clear();
        self.last_state_scratch.clear();
        self.clamp.set_transparency(frame.transparency);
        self.clamp.begin_frame(frame.limiter.as_ref());
        for member in members {
            let key = (member.link, member.entity);
            if !member.frozen {
                self.rebuild_group(registry, member, fades, frame);
            }
            // A ghost whose entity draws no mesh has no group: another kind's
            // collector presents it, or nothing does.
            let Some(group) = self.groups.get_mut(&key) else {
                continue;
            };
            group.seen = true;
            if member.frozen {
                // No live body captures the poses again for it.
                for instance in &group.instances {
                    fades.keep(instance.fade_owner, &instance.sample);
                }
            }
            self.judged.push(JudgedGhost {
                key,
                look: presented_look(&mut self.clamp, member),
                frozen: member.frozen,
                centre: member.mapped.position,
            });
        }
        self.clamp.end_frame();
        self.groups
            .retain(|_, group| std::mem::take(&mut group.seen));
        std::mem::swap(&mut self.last_state, &mut self.last_state_scratch);
    }

    /// Collect the judged ghosts `view` sees. Steps no clamp and no fade. No
    /// allocation once the instance list has grown to the view's ghosts.
    pub(crate) fn collect(&mut self, view: &GhostView<'_>) {
        self.instances.clear();
        for ghost in &self.judged {
            let Some(group) = self.groups.get(&ghost.key) else {
                continue;
            };
            let holder = &group.instances[0].transform;
            if ghost.look.opacity <= 0.0 || !view.draws(holder, ghost.centre) {
                continue;
            }
            // The real draw's time-slicing policy, by the ghost's own distance.
            let resample_holder = self.resample.resamples(
                holder.w_axis.truncate().distance(view.camera_pos),
                ghost.key.1.to_raw(),
                group.force_resample,
            );
            for (index, instance) in group.instances.iter().enumerate() {
                let mut drawn = instance.clone();
                drawn.presentation = MeshPresentation::Ghost(ghost.look);
                if index == 0 {
                    drawn.resample = resample_holder;
                }
                if ghost.frozen {
                    // Hold the cached pose: never resample a departed pose. One
                    // out of the cache reads the fade its group was built on.
                    drawn.resample = false;
                }
                self.instances.push(drawn);
            }
        }
        self.resample.advance();
    }

    /// Holds each distant ghost's pose: see [`ResampleClock::hold`].
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(crate) fn hold_distant_poses(&mut self) {
        self.resample.hold();
    }

    /// The ghost instances to hand the renderer for the view last collected.
    pub(crate) fn instances(&self) -> &[MeshInstanceInput] {
        &self.instances
    }

    /// Settle this frame's look clamp once the renderer knows whether the
    /// frame presented: one that presented nothing leaves the clamp as if it
    /// never ran and carries its time into the next frame.
    pub(crate) fn finish_presentation(&mut self, presented: bool) {
        self.clamp.finish_presentation(presented);
    }

    /// Rebuild a live member's group from its presented pose: the holder at
    /// `mapping.matrix() * holder_transform`, then its attachments sampled from
    /// the holder's modifier-applied pose, all mapped as one rigid group. An
    /// entity with no mesh drops any group it had.
    fn rebuild_group(
        &mut self,
        registry: &EntityRegistry,
        member: &GhostMember,
        fades: &mut FadePoseStore,
        frame: &GhostJudgeFrame<'_>,
    ) {
        let key = (member.link, member.entity);
        let Ok(mesh) = registry.get_component::<MeshComponent>(member.entity) else {
            self.groups.remove(&key);
            return;
        };
        let Self {
            groups,
            last_state,
            last_state_scratch,
            world_pose,
            holder_handles,
            attachment_handles,
            ..
        } = self;
        let handle = intern_handle(holder_handles, &mesh.model);
        let source = member.source;
        let holder_transform = Mat4::from_scale_rotation_translation(
            source.scale,
            mesh.presentation_rotation(source.rotation),
            source.position + mesh.origin_offset,
        );
        let seed = member.entity.to_raw();
        let (sample, captures) = resolve_sample(
            mesh.animation.as_ref(),
            &handle,
            frame.tables,
            frame.anim_time,
            seed,
        );
        let fade_owner = FadeOwner::Entity(seed);
        let posed = frame.socket_poses.posed(&handle);
        fades.collect(fade_owner, &sample, &captures, posed);
        let state_changed = state_fingerprint(mesh.animation.as_ref()).is_some_and(|stamp| {
            last_state_scratch.insert(key, stamp);
            last_state.get(&key) != Some(&stamp)
        });

        let group = groups.entry(key).or_default();
        group.instances.clear();
        group.instances.push(MeshInstanceInput {
            model: handle.clone(),
            transform: holder_transform,
            shadow_bias_scale: mesh.shadow_bias_scale,
            fade_owner,
            palette_cache_key: MeshPaletteCacheKey::Entity(seed),
            sample,
            pose_inputs: mesh.pose_inputs,
            resample: false,
            forward_visible: true,
            dynamic_shadow_visible: false,
            // Ghosts never draw in the mirror (`rendering_pipeline.md` §7.3a
            // Content).
            mirror: MirrorReach::Hidden,
            glow: None,
            presentation: MeshPresentation::World,
        });
        let has_skinned_attachment = attachments::emit_for_holder(
            &mut group.instances,
            world_pose,
            attachment_handles,
            frame.socket_poses,
            HolderPose {
                model: &handle,
                sample,
                pose_inputs: mesh.pose_inputs,
                owner: fade_owner,
                fades,
            },
            holder_transform,
            mesh.shadow_bias_scale,
            seed,
            true,
            false,
            MirrorReach::Hidden,
            &mesh.attachments,
            |_| None,
        );

        let mapping = member.mapping.matrix();
        for instance in &mut group.instances {
            instance.transform = mapping * instance.transform;
            instance.palette_cache_key = instance.palette_cache_key.ghost_through(member.link);
        }

        group.force_resample = state_changed
            || sample.fade.is_some()
            || captures != FadeCaptures::default()
            || has_skinned_attachment
            || (frame.force_resample_model)(&handle);
    }
}

/// Returns this frame's limiter input: the presented-frame time from the ghost
/// membership ramp (`GhostLinks::presented_elapsed`, the clock the ramp stepped
/// by) and the `accessibility.flashLimiter` enable flag, read from the slot store
/// this frame's resolve snapshot copies. The ghost clamps, the emissive-volume
/// flash clamps and the model glow clamps share this one clock and one flag; the
/// keyed clamps start fresh on their own when the limiter turns on.
pub(crate) fn ghost_limiter_frame(slots: &SlotTable, elapsed_seconds: f32) -> LimiterFrameUniform {
    let enabled = flash_limiter_enabled_value(
        slots
            .get(FLASH_LIMITER_SLOT)
            .and_then(|record| record.value.as_ref()),
    );
    pack_limiter_frame(LimiterFrameInput { elapsed_seconds }, enabled, false)
}

fn intern_handle(handles: &mut HashMap<String, ModelHandle>, model: &str) -> ModelHandle {
    if let Some(handle) = handles.get(model) {
        return handle.clone();
    }
    let handle = ModelHandle::from(model);
    handles.insert(model.to_owned(), handle.clone());
    handle
}

#[cfg(test)]
#[path = "ghost_render_tests.rs"]
mod tests;
