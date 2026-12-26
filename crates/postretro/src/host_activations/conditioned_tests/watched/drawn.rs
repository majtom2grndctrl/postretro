// What one peer drew of the watched pawn and played for it, frame by frame.
// See: context/lib/testing_guide.md

use postretro_entities::components::mesh::{ActionLayer, MeshComponent};

use super::*;
use crate::weapon_actions::machine_test_fixtures::STATES;

/// One frame.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Drawn {
    /// The tick the pawn is drawn at.
    pub(super) tick: f64,
    /// The weapon whose model is in its hand.
    pub(super) weapon: Option<&'static str>,
    pub(super) layer: ActionLayer,
    /// The sounds this peer began at the pawn this frame.
    pub(super) sounds: Vec<String>,
    /// The reactions its own view's marks raised this frame, at any pawn.
    pub(super) raised: Vec<String>,
}

/// The action `layer` shows, or fades into, and the time in its clip.
pub(super) fn clip_of(layer: &ActionLayer) -> Option<(WeaponClipAction, f32)> {
    let clip = layer.blend()?.to()?;
    Some((STATES[clip.clip_index - 1].1, clip.time))
}

impl Drawn {
    pub(super) fn read(
        registry: &EntityRegistry,
        pawn: EntityId,
        tick: f64,
        sounds: Vec<String>,
        raised: Vec<String>,
    ) -> Self {
        let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
        Self {
            tick,
            weapon: cast::mounted_weapon(mesh),
            layer: mesh.animation.as_ref().unwrap().action,
            sounds,
            raised,
        }
    }

    pub(super) fn clip(&self) -> Option<(WeaponClipAction, f32)> {
        clip_of(&self.layer)
    }

    pub(super) fn action(&self) -> Option<WeaponClipAction> {
        self.clip().map(|(action, _)| action)
    }
}

/// Every frame a peer drew the pawn on.
#[derive(Debug, Default)]
pub(super) struct Log(Vec<Drawn>);

impl Log {
    pub(super) fn push(&mut self, drawn: Drawn) {
        self.0.push(drawn);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn frames(&self) -> &[Drawn] {
        &self.0
    }

    pub(super) fn last(&self) -> &Drawn {
        self.0.last().expect("the peer draws the pawn")
    }

    /// The frame drawn at `tick`, the first where the clock passed it twice.
    pub(super) fn at(&self, tick: impl Into<f64>) -> &Drawn {
        let tick = tick.into();
        let mut frames = self.0.iter();
        frames
            .find(|frame| frame.tick == tick)
            .unwrap_or_else(|| panic!("no frame drew tick {tick}"))
    }

    /// Each change of what is drawn: the tick, the weapon, and the action shown.
    pub(super) fn changes(&self) -> Vec<(f64, Option<&'static str>, Option<WeaponClipAction>)> {
        let mut changes: Vec<(f64, _, _)> = Vec::new();
        for frame in &self.0 {
            let shown = (frame.weapon, frame.action());
            if changes
                .last()
                .is_none_or(|&(_, weapon, action)| (weapon, action) != shown)
            {
                changes.push((frame.tick, shown.0, shown.1));
            }
        }
        changes
    }

    /// Every sound begun, with the tick drawn on its frame.
    pub(super) fn sounds(&self) -> Vec<(f64, &str)> {
        let frames = self.0.iter();
        frames
            .flat_map(|frame| {
                frame
                    .sounds
                    .iter()
                    .map(|sound| (frame.tick, sound.as_str()))
            })
            .collect()
    }

    /// How often `sound` began.
    pub(super) fn count(&self, sound: &str) -> usize {
        self.sounds()
            .iter()
            .filter(|(_, begun)| *begun == sound)
            .count()
    }

    /// The sounds of the kind `part` names, in order, their ticks left out.
    pub(super) fn heard(&self, part: &str) -> Vec<&str> {
        let sounds = self.sounds().into_iter().map(|(_, sound)| sound);
        sounds.filter(|sound| sound.contains(part)).collect()
    }
}
