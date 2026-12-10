// Bounded reload endpoint stream shared by the HUD and owner-private projection.
// See: context/lib/entity_model.md §Components (Weapon resources)

use std::collections::VecDeque;

use super::WeaponComponent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadFeedback {
    Started,
    Completed,
}

pub(super) const RELOAD_FEEDBACK_STREAM_CAPACITY: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadFeedbackConsumer {
    Hud,
    OwnerProjection,
}

/// Endpoint metadata exposed to frame-rate consumers.
///
/// Consecutive equal endpoints produced in one simulation tick share one
/// observation. `occurrences` reports how many endpoints it represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReloadFeedbackObservation {
    pub feedback: ReloadFeedback,
    pub producer_tick: u64,
    pub occurrences: u32,
    pub coalesced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReloadFeedbackSample {
    pub progress: f32,
    pub active: bool,
    pub endpoint: Option<ReloadFeedbackObservation>,
    /// Endpoints evicted before this consumer acknowledged them.
    pub lost_endpoints: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReloadFeedbackEntry {
    sequence: u64,
    feedback: ReloadFeedback,
    producer_tick: u64,
    occurrences: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct ReloadFeedbackCursor {
    next_sequence: u64,
    lost_endpoints: u64,
    last_endpoint: Option<ReloadFeedback>,
}

/// One bounded endpoint stream shared by HUD and owner-private projection.
///
/// Equal adjacent endpoints coalesce only when one machine tick produced them
/// and neither consumer has consumed the run. When 32 retained runs are full,
/// the oldest run is evicted; affected cursors report its occurrence count as
/// loss. Retained runs always remain FIFO, so a new endpoint never bypasses an
/// older separator or endpoint. Occurrence and loss counters saturate at their
/// integer maxima. Consumers acknowledge independently.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReloadFeedbackStream {
    entries: VecDeque<ReloadFeedbackEntry>,
    next_sequence: u64,
    producer_tick: u64,
    hud: ReloadFeedbackCursor,
    owner_projection: ReloadFeedbackCursor,
}

impl ReloadFeedbackStream {
    fn begin_producer_tick(&mut self) -> u64 {
        self.producer_tick = self.producer_tick.wrapping_add(1);
        self.producer_tick
    }

    fn push(&mut self, feedback: ReloadFeedback, producer_tick: u64) {
        let tail_is_unread = self.entries.back().is_some_and(|tail| {
            self.hud.next_sequence <= tail.sequence
                && self.owner_projection.next_sequence <= tail.sequence
        });
        if tail_is_unread
            && let Some(tail) = self.entries.back_mut()
            && tail.feedback == feedback
            && tail.producer_tick == producer_tick
        {
            tail.occurrences = tail.occurrences.saturating_add(1);
            return;
        }

        if self.entries.len() == RELOAD_FEEDBACK_STREAM_CAPACITY {
            self.evict_oldest();
        }
        if self.entries.is_empty() {
            self.entries.reserve(RELOAD_FEEDBACK_STREAM_CAPACITY);
        }
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.entries.push_back(ReloadFeedbackEntry {
            sequence,
            feedback,
            producer_tick,
            occurrences: 1,
        });
    }

    fn evict_oldest(&mut self) {
        let Some(entry) = self.entries.pop_front() else {
            return;
        };
        Self::record_eviction(&mut self.hud, entry);
        Self::record_eviction(&mut self.owner_projection, entry);
    }

    fn record_eviction(cursor: &mut ReloadFeedbackCursor, entry: ReloadFeedbackEntry) {
        if cursor.next_sequence <= entry.sequence {
            cursor.next_sequence = entry.sequence.wrapping_add(1);
            cursor.lost_endpoints = cursor
                .lost_endpoints
                .saturating_add(u64::from(entry.occurrences));
        }
    }

    fn cursor(&self, consumer: ReloadFeedbackConsumer) -> &ReloadFeedbackCursor {
        match consumer {
            ReloadFeedbackConsumer::Hud => &self.hud,
            ReloadFeedbackConsumer::OwnerProjection => &self.owner_projection,
        }
    }

    fn cursor_mut(&mut self, consumer: ReloadFeedbackConsumer) -> &mut ReloadFeedbackCursor {
        match consumer {
            ReloadFeedbackConsumer::Hud => &mut self.hud,
            ReloadFeedbackConsumer::OwnerProjection => &mut self.owner_projection,
        }
    }

    fn next_entry(&self, consumer: ReloadFeedbackConsumer) -> Option<ReloadFeedbackEntry> {
        let next_sequence = self.cursor(consumer).next_sequence;
        self.entries
            .iter()
            .copied()
            .find(|entry| entry.sequence >= next_sequence)
    }

    fn retain_same_tick_completion(&mut self, producer_tick: u64) {
        self.entries.retain(|entry| {
            entry.feedback == ReloadFeedback::Completed && entry.producer_tick == producer_tick
        });
        self.reseat_after_filter(ReloadFeedbackConsumer::Hud);
        self.reseat_after_filter(ReloadFeedbackConsumer::OwnerProjection);
    }

    fn reseat_after_filter(&mut self, consumer: ReloadFeedbackConsumer) {
        let current = self.cursor(consumer).next_sequence;
        let next = self
            .entries
            .iter()
            .find(|entry| entry.sequence >= current)
            .map_or(self.next_sequence, |entry| entry.sequence);
        self.cursor_mut(consumer).next_sequence = next;
    }

    fn acknowledge(&mut self, consumer: ReloadFeedbackConsumer) -> bool {
        let next = self.next_entry(consumer);
        let cursor = self.cursor_mut(consumer);
        let had_last_endpoint = cursor.last_endpoint.is_some();
        if let Some(entry) = next {
            if cursor.last_endpoint == Some(entry.feedback) {
                // A consumed endpoint value needs a live-state separator before an
                // identical endpoint can be consumed. Wait for the next publication.
                cursor.last_endpoint = None;
            } else {
                cursor.next_sequence = entry.sequence.wrapping_add(1);
                cursor.last_endpoint = Some(entry.feedback);
            }
        } else {
            cursor.last_endpoint = None;
        }
        let advanced = next.is_some() || cursor.lost_endpoints > 0 || had_last_endpoint;
        cursor.lost_endpoints = 0;
        self.discard_fully_consumed();
        advanced
    }

    fn discard_fully_consumed(&mut self) {
        let consumed_before = self
            .hud
            .next_sequence
            .min(self.owner_projection.next_sequence);
        while self
            .entries
            .front()
            .is_some_and(|entry| entry.sequence < consumed_before)
        {
            self.entries.pop_front();
        }
    }
}

impl WeaponComponent {
    pub fn reload_status(&self) -> (f32, bool) {
        let sample = self.reload_feedback_sample(ReloadFeedbackConsumer::Hud);
        (sample.progress, sample.active)
    }

    pub fn owner_reload_status(&self) -> (f32, bool) {
        let sample = self.reload_feedback_sample(ReloadFeedbackConsumer::OwnerProjection);
        (sample.progress, sample.active)
    }

    pub fn begin_reload_feedback_tick(&mut self) -> u64 {
        self.reload_feedback.begin_producer_tick()
    }

    pub fn publish_reload_feedback(&mut self, feedback: ReloadFeedback, producer_tick: u64) {
        self.reload_feedback.push(feedback, producer_tick);
    }

    pub fn acknowledge_reload_feedback(&mut self, consumer: ReloadFeedbackConsumer) -> bool {
        self.reload_feedback.acknowledge(consumer)
    }

    pub fn clear_cancelled_reload_feedback(&mut self, producer_tick: u64) {
        self.reload_feedback
            .retain_same_tick_completion(producer_tick);
    }

    /// Discard every reload endpoint when an equip transition takes ownership
    /// of this instance. Unlike cancellation, a switch must not preserve a
    /// same-tick completion: the next active weapon needs a fresh endpoint
    /// observation even when it publishes the same value.
    pub fn clear_equip_reload_feedback(&mut self) {
        self.reload_feedback.entries.clear();
        self.reload_feedback
            .reseat_after_filter(ReloadFeedbackConsumer::Hud);
        self.reload_feedback
            .reseat_after_filter(ReloadFeedbackConsumer::OwnerProjection);
        self.reload_feedback.hud.last_endpoint = None;
        self.reload_feedback.owner_projection.last_endpoint = None;
        self.reload_feedback.hud.lost_endpoints = 0;
        self.reload_feedback.owner_projection.lost_endpoints = 0;
    }

    /// The weapon's reload progress and flag right now, from its state timer
    /// alone. Frame-rate consumers read [`Self::reload_feedback_sample`]
    /// instead, so an endpoint shorter than their cadence still shows; a
    /// per-tick reader such as a player-event condition reads this.
    pub fn reload_state(&self) -> (f32, bool) {
        if !self.state.is_reload_activity() {
            return (0.0, false);
        }
        if self.state_remaining_ms > 0 && self.state_total_ms > 0 {
            let progress =
                (1.0 - self.state_remaining_ms as f32 / self.state_total_ms as f32).clamp(0.0, 1.0);
            return (progress, true);
        }
        (0.0, true)
    }

    pub fn reload_feedback_sample(&self, consumer: ReloadFeedbackConsumer) -> ReloadFeedbackSample {
        let cursor = self.reload_feedback.cursor(consumer);
        let endpoint = self.reload_feedback.next_entry(consumer);
        if let Some(entry) = endpoint
            && cursor.last_endpoint != Some(entry.feedback)
        {
            let (progress, active) = match entry.feedback {
                ReloadFeedback::Started => (0.0, true),
                ReloadFeedback::Completed => (1.0, true),
            };
            return ReloadFeedbackSample {
                progress,
                active,
                endpoint: Some(ReloadFeedbackObservation {
                    feedback: entry.feedback,
                    producer_tick: entry.producer_tick,
                    occurrences: entry.occurrences,
                    coalesced: entry.occurrences > 1,
                }),
                lost_endpoints: cursor.lost_endpoints,
            };
        }

        let (progress, active) = self.reload_state();
        ReloadFeedbackSample {
            progress,
            active,
            endpoint: None,
            lost_endpoints: cursor.lost_endpoints,
        }
    }
}
