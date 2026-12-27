// A windowless host whose reactions, waits and frame-end drain move its level's sky controls.
// See: context/lib/testing_guide.md

use postretro_entities::NamedReaction;
use postretro_foundation::SkyControlMove;
use postretro_level_format::sky::SkySection;
use postretro_scripting_core::reaction_dispatch::{
    dispatch_deferred_named_events_with_sequences, fire_named_event_with_sequences,
};

use super::test_fixtures::FRAME;
use crate::App;
use crate::scripting_systems::reaction_scheduler::{
    SchedulerRole, register_reaction_control_primitives,
};
use crate::startup::lifecycle::tests::{level_world, script_ctx, test_app};

pub(super) struct HostApp {
    pub(super) app: App,
}

impl HostApp {
    /// A single player's or a host's session, with no level.
    pub(super) fn new() -> Self {
        let mut app = test_app();
        let scripting = &mut app.session.as_mut().unwrap().scripting;
        crate::scripting::reactions::system_commands::register_system_reaction_primitives(
            &mut scripting.system_registry,
        );
        register_reaction_control_primitives(
            &mut scripting.sequence_registry,
            scripting.scheduler.clone(),
        );
        scripting.scheduler.set_role(SchedulerRole::Host);
        Self { app }
    }

    /// Installs a level with `sky` and `reactions`, its script clock at 0.
    pub(super) fn load(&mut self, sky: Option<SkySection>, reactions: Vec<NamedReaction>) {
        let ctx = script_ctx(&self.app);
        ctx.presentation_script_time.set(0.0);
        ctx.data_registry
            .borrow_mut()
            .populate_level(reactions, Vec::new(), &[]);
        let mut world = level_world("sky", 1);
        world.sky = sky;
        self.app.level = Some(world);
        self.app.install_level_sky_controls();
    }

    pub(super) fn fire(&self, event: &str) {
        let ctx = script_ctx(&self.app);
        let scripting = &self.app.session.as_ref().unwrap().scripting;
        let data = ctx.data_registry.borrow();
        let chained = fire_named_event_with_sequences(
            event,
            &data,
            &scripting.sequence_registry,
            &scripting.reaction_registry,
            &scripting.system_registry,
            &ctx,
            None,
        );
        dispatch_deferred_named_events_with_sequences(
            chained,
            &data,
            &scripting.sequence_registry,
            &scripting.reaction_registry,
            &scripting.system_registry,
            &ctx,
        );
    }

    /// One frame of one tick: queued calls, the tick, landed waits, the drain.
    pub(super) fn frame(&mut self) {
        let ctx = script_ctx(&self.app);
        ctx.presentation_script_time.set(self.time() + FRAME);
        self.app.apply_pending_sky_controls();
        let scripting = &self.app.session.as_ref().unwrap().scripting;
        scripting.scheduler.begin_frame();
        scripting.scheduler.evaluate(&[]);
        scripting.scheduler.drain_landings(
            &ctx.data_registry.borrow(),
            &scripting.sequence_registry,
            &scripting.reaction_registry,
            &scripting.system_registry,
            &ctx,
        );
        self.app.dispatch_system_commands();
    }

    pub(super) fn frames(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            self.frame();
        }
    }

    pub(super) fn time(&self) -> f64 {
        script_ctx(&self.app).presentation_script_time.get()
    }

    pub(super) fn value(&self, control: &str) -> f32 {
        let controls = &self.app.presentation.sky_controls.controls;
        controls
            .iter()
            .find(|held| held.name == control)
            .expect("the level uses the control")
            .value_at(self.time())
    }

    pub(super) fn record(&self) -> &[(String, SkyControlMove)] {
        self.app.presentation.sky_controls.record()
    }
}
