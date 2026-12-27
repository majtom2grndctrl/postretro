// One emitter from frame to frame: its effect's run and where it last stood.
// See: context/lib/entity_model.md §8

use glam::Vec3;
use postretro_sim::particle_pool::{EffectRun, EffectSource, RunStep};

use super::EmitterFrame;

/// An emitter the bridge holds, shown or not.
#[derive(Clone)]
pub(super) struct Emitter {
    /// Tells its draws from another emitter's of the same effect.
    id: u64,
    /// Its place in its effect, from the first frame that showed it.
    run: Option<EffectRun>,
    /// Its source on the frame before this one, unless it was hidden then.
    before: Option<EffectSource>,
    now: Option<EffectSource>,
    /// The way a trail's projectile was last known to fly.
    pub(super) flight: Option<Vec3>,
}

impl Emitter {
    pub(super) fn new(id: u64) -> Self {
        Self {
            id,
            run: None,
            before: None,
            now: None,
            flight: None,
        }
    }

    /// Start a frame that has shown it nowhere yet.
    pub(super) fn begin_frame(&mut self) {
        self.before = self.now.take();
    }

    /// How far it has come since the frame before; `None` if that hid it.
    pub(super) fn moved_to(&self, point: Vec3) -> Option<Vec3> {
        self.before.map(|before| point - before.point)
    }

    /// Start afresh from where it now is, throwing nothing on the way there.
    pub(super) fn jump(&mut self) {
        self.before = None;
    }

    /// Stand at `source` without its time moving on.
    pub(super) fn wait(&mut self, source: EffectSource) {
        self.now = Some(source);
    }

    /// Throw what falls due in the frame, on the way to `to`. Time stands still
    /// for an effect this machine lacks. One that is swapped or reloaded goes on
    /// where it was, so a burst that is spent stays spent.
    pub(super) fn run(
        &mut self,
        frame: &mut EmitterFrame<'_>,
        particles: &str,
        rate_scale: f32,
        to: EffectSource,
    ) {
        // A map emitter that names none was warned of at load.
        if particles.is_empty() {
            return;
        }
        let Some(effect) = frame.effects.resolve(particles) else {
            return;
        };
        let id = self.id;
        let collector = &mut *frame.collector;
        let mut collection_of = |sprite: &str| collector.resolve_sprite(sprite);
        let run = self
            .run
            .get_or_insert_with(|| EffectRun::new(effect, id, &mut collection_of));
        run.adopt(effect, &mut collection_of);
        let from = self.before.map_or(to, |before| EffectSource {
            velocity: to.velocity,
            ..before
        });
        run.advance(
            frame.pool,
            &RunStep {
                from,
                to,
                delta: frame.delta,
                rate_scale,
            },
        );
        self.now = Some(to);
    }
}
