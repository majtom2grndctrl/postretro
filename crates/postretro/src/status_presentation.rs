// Status presentation on every machine, from each entity's status presence:
// a particle effect that follows the afflicted entity (never this machine's own
// pawn) and a one-shot tick sound every status tick from when presence appears.
// Neither crosses the wire; each machine attaches its own.
// See: context/lib/scripting.md §2 (Status declarations) · context/lib/audio.md §4

use std::sync::Arc;

use glam::Vec3;
use postretro_audio::{SoundAnchor, SoundRequest};
use postretro_entities::{ComponentKind, EntityId, EntityRegistry};
use postretro_foundation::defense::DefenseVocabulary;
use postretro_sim::emission::body_centre;

use crate::seam_carry::Heirs;

/// Most tick sounds one track requests in one frame, so a long stall never
/// floods the mixer with a backlog.
const MAX_TICK_SOUNDS_PER_FRAME: u32 = 2;

/// One fixed tick in milliseconds. Tick sounds space by the status's whole
/// fixed ticks, the period its damage ticks on, not by raw `tickMs`.
const FIXED_TICK_MS: f32 = crate::frame_timing::TICK_DURATION.as_secs_f32() * 1000.0;

/// One status emitter shown on one afflicted entity this frame, at the entity's
/// body centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AttachedEmitter {
    /// The affliction it belongs to, hidden or shown: a status that ends and
    /// comes back is another.
    pub(crate) track: u64,
    pub(crate) entity: EntityId,
    pub(crate) status: u16,
    pub(crate) origin: Vec3,
}

/// One (entity, status) whose presence holds: the time since presence
/// appeared and when its next tick sound is due.
#[derive(Debug, Clone, Copy)]
struct Track {
    id: u64,
    entity: EntityId,
    status: u16,
    elapsed_ms: f32,
    next_sound_ms: f32,
    live: bool,
}

/// Per-machine status presentation state. Tracks and scratch are reused
/// frame to frame; they grow only when more entities are afflicted.
#[derive(Clone, Default)]
pub(crate) struct StatusPresentation {
    tracks: Vec<Track>,
    next_track: u64,
    attached: Vec<AttachedEmitter>,
    candidates: Vec<EntityId>,
    /// The committed statuses the tracks' indices are into.
    vocabulary: Arc<DefenseVocabulary>,
}

impl StatusPresentation {
    /// The emitters attached this frame.
    pub(crate) fn attached(&self) -> &[AttachedEmitter] {
        &self.attached
    }

    /// Whether an affliction still holds, on a hidden entity too.
    pub(crate) fn is_tracked(&self, track: u64) -> bool {
        self.tracks.iter().any(|held| held.id == track)
    }

    /// The first affliction followed on `entity`.
    #[cfg(test)]
    pub(crate) fn track_of(&self, entity: EntityId) -> Option<u64> {
        let track = self.tracks.iter().find(|held| held.entity == entity)?;
        Some(track.id)
    }

    /// The name of the effect a status shows, by status index.
    pub(crate) fn particles(&self, status: u16) -> Option<&str> {
        let status = self.vocabulary.statuses.get(usize::from(status))?;
        status.presentation.particles.as_deref()
    }

    /// Past a seam: what `heirs` stand in for goes on being afflicted as them,
    /// so no tick sound starts its count over. Everyone else stayed behind.
    pub(crate) fn pass_to(&mut self, heirs: &Heirs) {
        self.tracks.retain_mut(|track| {
            let heir = heirs.of(track.entity);
            track.entity = heir.unwrap_or(track.entity);
            heir.is_some()
        });
    }

    /// Advance one rendered frame of `dt_ms`. Presence is read through
    /// [`EntityRegistry::shows_status`]: the host's live instances, or a
    /// connected client's replicated presence mapped by name. A track starts
    /// when presence appears, requests its first tick sound one status tick
    /// (`tickMs` rounded up to whole fixed ticks) later and every status tick
    /// after, and ends when presence clears; presence reappearing restarts the
    /// count. `local_pawn` gets no emitter, nor does an entity the registry's
    /// presentation surface does not draw.
    pub(crate) fn update(
        &mut self,
        registry: &EntityRegistry,
        local_pawn: Option<EntityId>,
        dt_ms: f32,
        sounds: &mut Vec<SoundRequest>,
    ) {
        self.adopt_vocabulary(registry.defense_vocabulary());
        let vocabulary = Arc::clone(&self.vocabulary);
        self.attached.clear();
        for track in &mut self.tracks {
            track.live = false;
        }
        if vocabulary.statuses.is_empty() {
            self.tracks.clear();
            return;
        }

        self.candidates.clear();
        self.candidates
            .extend(registry.statuses().sets().iter().map(|set| set.entity));
        self.candidates.extend(
            registry
                .iter_with_kind(ComponentKind::StatusPresence)
                .map(|(entity, _)| entity),
        );
        for &entity in &self.candidates {
            for (index, status) in vocabulary.statuses.iter().enumerate() {
                let presented = status.presentation.particles.is_some()
                    || status.presentation.tick_sound.is_some();
                if !presented || !registry.shows_status(entity, &status.name) {
                    continue;
                }
                let index = index as u16;
                match self
                    .tracks
                    .iter_mut()
                    .find(|track| track.entity == entity && track.status == index)
                {
                    Some(track) => track.live = true,
                    None => {
                        self.tracks.push(Track {
                            id: self.next_track,
                            entity,
                            status: index,
                            elapsed_ms: 0.0,
                            next_sound_ms: tick_period_ms(status.tick_ticks),
                            live: true,
                        });
                        self.next_track += 1;
                    }
                }
            }
        }
        self.tracks.retain(|track| track.live);

        for track in &mut self.tracks {
            let Some(status) = vocabulary.statuses.get(usize::from(track.status)) else {
                continue;
            };
            let origin = body_centre(registry, track.entity);
            track.elapsed_ms += dt_ms.max(0.0);
            if let Some(sound) = &status.presentation.tick_sound {
                let mut played = 0;
                while track.elapsed_ms >= track.next_sound_ms {
                    track.next_sound_ms += tick_period_ms(status.tick_ticks);
                    if played < MAX_TICK_SOUNDS_PER_FRAME {
                        sounds.push(SoundRequest {
                            bus: "sfx".to_string(),
                            sound: sound.clone(),
                            looping: false,
                            anchor: Some(SoundAnchor::Entity {
                                key: crate::sound_events::entity_key(track.entity),
                                point: origin.to_array(),
                            }),
                        });
                        played += 1;
                    }
                }
            }
            // The emitter is a draw path: an undrawn entity attaches none,
            // though its track and tick sounds run on.
            if Some(track.entity) != local_pawn
                && registry.presentation().draws(track.entity)
                && status.presentation.particles.is_some()
            {
                self.attached.push(AttachedEmitter {
                    track: track.id,
                    entity: track.entity,
                    status: track.status,
                    origin,
                });
            }
        }
    }

    /// Follow a reload to the new table. A status it still declares, by name,
    /// goes on: its effect does not start again, and its next sound comes no
    /// later than one of its new ticks from now.
    fn adopt_vocabulary(&mut self, current: &Arc<DefenseVocabulary>) {
        if Arc::ptr_eq(&self.vocabulary, current) {
            return;
        }
        let previous = std::mem::replace(&mut self.vocabulary, Arc::clone(current));
        self.tracks.retain_mut(|track| {
            let Some(name) = previous
                .statuses
                .get(usize::from(track.status))
                .map(|status| &status.name)
            else {
                return false;
            };
            let Some(index) = current
                .statuses
                .iter()
                .position(|status| status.name == *name)
            else {
                return false;
            };
            track.status = index as u16;
            let tick_ms = tick_period_ms(current.statuses[index].tick_ticks);
            track.next_sound_ms = track.next_sound_ms.min(track.elapsed_ms + tick_ms);
            true
        });
    }
}

/// A status's tick period: its whole fixed ticks, at least one.
fn tick_period_ms(tick_ticks: u32) -> f32 {
    tick_ticks.max(1) as f32 * FIXED_TICK_MS
}

#[cfg(test)]
#[path = "status_presentation_tests.rs"]
mod tests;
