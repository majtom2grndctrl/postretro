// A held level's streamed SH compose: its rows, from its own light and mover
// state, on frames that draw another level or none.
// See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::cpu_stages::RenderStage;
use super::renderer_light_slots::upload_promoted_static_weights;
use super::sh_streaming::{ComposeInputs, ShResidencyState};
use super::*;

/// What a held level's rows compose from, beside the lights its build
/// authored: the animation clock, and its movers where they spawn. A running
/// level's come from its own frames.
pub(in crate::render) struct HeldLight {
    pub(in crate::render) time: f32,
    movers: mover_travel::MoverTravelTable,
    /// The last compose failed, and said so.
    failing: bool,
}

impl HeldLight {
    /// A compose ended in `composed`: its error if it is the first since one
    /// that did not fail. Every frame tries again, and each may fail.
    fn first_failure<E>(&mut self, composed: std::result::Result<(), E>) -> Option<E> {
        let was_failing = std::mem::replace(&mut self.failing, composed.is_err());
        composed.err().filter(|_| !was_failing)
    }
}

/// What a frame that carries a held level's compose shows besides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeldFrame {
    /// Another level, whose passes go first.
    BesideWorld,
    /// No world: a Loading frame.
    WorldLess,
}

impl HeldFrame {
    /// Row-passes a held level may take here. Beside a running level, the
    /// `running` its own streaming made it compose come out of the share, so
    /// the two never add up to more than one cap unless the running level's
    /// alone do.
    fn row_passes(self, running: usize) -> usize {
        match self {
            Self::BesideWorld => HELD_ROW_PASSES_BESIDE.saturating_sub(running).max(1),
            Self::WorldLess => HELD_ROW_PASSES_LOADING,
        }
    }
}

impl Renderer {
    /// Say what the unpublished `set` is lit by now: the animation clock at
    /// `time`, and each present mover's spawn travel. From here on every frame
    /// composes rows of it, until it is published. The published set ignores
    /// this.
    pub fn set_held_level_light(
        &mut self,
        set: LevelSetId,
        time: f32,
        movers: &[MoverTravel],
    ) -> std::result::Result<(), LevelSetMiss> {
        if self.active_level_set() == Some(set) {
            return Ok(());
        }
        let level = self.level_set_mut(set)?;
        let Some(streaming) = level.sh_streaming.as_mut() else {
            return Ok(());
        };
        streaming.frame_held();
        let light = level.held_light.get_or_insert_with(|| HeldLight {
            time,
            movers: Default::default(),
            failing: false,
        });
        light.time = time;
        light.movers.replace(movers);
        Ok(())
    }

    /// Whether a frame has a held level's compose to record.
    pub(super) fn composes_held_level(&self) -> bool {
        self.full.as_ref().is_some_and(|full| {
            full.resident_levels
                .iter()
                .any(|level| level.held_light.is_some())
        })
    }

    /// What `scene` leaves the frame to show.
    pub(super) fn held_frame(&self, scene: FrameScene<'_>) -> HeldFrame {
        if scene.draws_world() && self.full().level.is_some() {
            HeldFrame::BesideWorld
        } else {
            HeldFrame::WorldLess
        }
    }

    /// Record each held level's share of the frame, after everything the
    /// running level recorded. A compose that fails leaves its rows uncomposed
    /// and unsampled, and the next frame tries them again: a run of failures is
    /// logged once.
    pub(super) fn record_held_sh_compose(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: HeldFrame,
    ) {
        if !self.composes_held_level() {
            return;
        }
        let cpu = std::rc::Rc::clone(&self.cpu_frame);
        let _scope = cpu.scope(RenderStage::ShCompose);
        let light_term_mask = self.frame_light_term_mask();
        #[cfg(feature = "dev-tools")]
        let (promotion_override, animated_override) = (
            self.full().direct_sh_debug_override,
            self.full().animated_direct_sh_debug_override,
        );
        #[cfg(not(feature = "dev-tools"))]
        let (promotion_override, animated_override) = (
            DirectShDebugOverride::default(),
            AnimatedDirectShDebugOverride::default(),
        );
        let Self { queue, full, .. } = self;
        let full = full.as_mut().expect("a held level has a full renderer");
        let running = full
            .level
            .as_ref()
            .and_then(|level| level.sh_streaming.as_ref())
            .map_or(0, ShResidencyState::residency_row_passes);
        let row_passes = frame.row_passes(running);
        debug_assert!(
            full.resident_levels
                .iter()
                .filter(|level| level.held_light.is_some())
                .count()
                <= 1,
            "one level is held at a time: two would each take the whole cap, and share a uniform"
        );
        for level in &mut full.resident_levels {
            if level.held_light.is_some() {
                // As they were last predicted.
                upload_promoted_static_weights(queue, level);
            }
            let (Some(light), Some(streaming)) =
                (level.held_light.as_mut(), level.sh_streaming.as_mut())
            else {
                continue;
            };
            let animation = &level.sh_volume_resources.animation;
            let indirect_active = streaming.indirect_has_active_animation(animation);
            let animated_direct_active =
                streaming.direct_has_active_animation(animation) || animated_override.active();
            let movers = &mut level.sh_volume_resources.mover_channel;
            movers.set_states(light.movers.states());
            let planned = streaming.prepare_held_compose(
                row_passes,
                &ComposeInputs {
                    indirect_active,
                    animated_direct_active,
                    light_term_mask,
                    promotion_override,
                    animated_override,
                    promoted_static_weights: &level.promoted_static_weights,
                    promoted_animated_states: &level.promoted_animated_states,
                    mover_changes: movers.observe_t_changes(),
                },
            );
            let composed = planned.and_then(|()| {
                movers.commit_t_changes();
                movers.upload_t(queue);
                let uniforms = postretro_render_cpu::frame_uniforms::compose_uniform_data(
                    light.time,
                    light_term_mask,
                );
                queue.write_buffer(&full.held_compose_uniform_buffer, 0, &uniforms);
                let indirect = streaming.dispatch_indirect_compose(
                    queue,
                    encoder,
                    &full.held_compose_uniform_bind_group,
                    indirect_active,
                    light_term_mask,
                    None,
                );
                let direct = streaming.dispatch_direct_compose(
                    queue,
                    encoder,
                    &full.held_compose_uniform_bind_group,
                    true,
                    light_term_mask,
                    promotion_override,
                    animated_override,
                    &level.promoted_animated_states,
                    None,
                    None,
                );
                indirect.and(direct)
            });
            if let Some(error) = light.first_failure(composed) {
                log::error!("[Renderer] a held level's SH compose failed: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_levels_share_yields_to_the_running_levels_own_rows() {
        let beside = |running| HeldFrame::BesideWorld.row_passes(running);
        assert_eq!(beside(0), HELD_ROW_PASSES_BESIDE);
        assert_eq!(beside(HELD_ROW_PASSES_BESIDE - 9), 9);
        assert_eq!(beside(HELD_ROW_PASSES_BESIDE * 2), 1, "never stalled");
        let loading = HeldFrame::WorldLess.row_passes(HELD_ROW_PASSES_BESIDE);
        assert_eq!(loading, HELD_ROW_PASSES_LOADING);
    }

    // Regression: a compose that kept failing logged an error every frame.
    #[test]
    fn a_run_of_failed_composes_is_told_once() {
        let mut light = HeldLight {
            time: 0.0,
            movers: Default::default(),
            failing: false,
        };
        let told = [Err(1), Err(2), Ok(()), Err(3), Err(4)]
            .map(|composed: std::result::Result<(), u32>| light.first_failure(composed));
        assert_eq!(told, [Some(1), None, None, Some(3), None]);
    }
}
