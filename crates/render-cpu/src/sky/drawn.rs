// The level's sky controls as one frame draws them, which a limiter may hold back from what a script asked.
// See: context/plans/in-progress/living-sky/index.md (Limits)

/// Every list is in the order of the level's controls. One left short reads as
/// a control at rest.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawnControls {
    /// What texels, lights and speeds a control drives read.
    pub values: Vec<f32>,
    /// What its streaks read: a streak refused, or cut short, stays dark while
    /// everything else the control drives goes on.
    pub streaks: Vec<f32>,
    /// Which of a streak's maps shows, counted round them.
    pub plays: Vec<u32>,
    /// Whether texels it drives switch once, as a `cut`'s do, and never relight.
    pub cut: Vec<bool>,
    /// Whether its streaks throw no light on the cloud round them.
    pub unlit: Vec<bool>,
    /// The limiter is on, so every layer is held to what its own blinks leave.
    pub limited: bool,
}

impl DrawnControls {
    /// Drawn exactly as asked, on each streak's first map.
    pub fn standing_at(values: Vec<f32>) -> Self {
        Self {
            plays: vec![0; values.len()],
            cut: vec![false; values.len()],
            unlit: vec![false; values.len()],
            limited: false,
            streaks: values.clone(),
            values,
        }
    }

    /// Moves the controls `values` reaches; any past it keep theirs.
    pub fn set_values(&mut self, values: &[f32]) {
        for drawn in [&mut self.values, &mut self.streaks] {
            for (control, &value) in drawn.iter_mut().zip(values) {
                *control = value;
            }
        }
    }

    pub(super) fn plays_of(&self, control: u8) -> usize {
        self.plays
            .get(usize::from(control))
            .map_or(0, |&plays| plays as usize)
    }

    pub(super) fn cuts(&self, control: u8) -> bool {
        is_set(&self.cut, control)
    }

    pub(super) fn is_unlit(&self, control: u8) -> bool {
        is_set(&self.unlit, control)
    }
}

fn is_set(flags: &[bool], control: u8) -> bool {
    flags.get(usize::from(control)).is_some_and(|&set| set)
}
