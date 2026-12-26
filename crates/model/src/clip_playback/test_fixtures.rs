use crate::clip_events::ClipEvent;

/// Deterministic xorshift sampler for the sweep tests.
pub(super) struct TestRng(u64);

impl TestRng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A value in `lo..hi`.
    pub(super) fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let unit = (self.0 >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }

    pub(super) fn pick(&mut self, count: usize) -> usize {
        (self.range(0.0, count as f32) as usize).min(count - 1)
    }
}

pub(super) fn events(authored: &[(&str, f32)]) -> Vec<ClipEvent> {
    authored
        .iter()
        .map(|&(name, time)| ClipEvent {
            name: name.to_string(),
            time,
            end: None,
        })
        .collect()
}
