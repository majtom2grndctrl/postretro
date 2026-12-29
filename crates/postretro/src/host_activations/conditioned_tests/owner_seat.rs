// The shooter's own screen and speakers: its first-person weapon, its HUD's reload
// meter and its own drawn body, through the client's shipped presentation steps.
// See: context/lib/networking.md §Combat authority · §What gates, and what replicates
// instead

//! A fixture with one attached observes each predicted tick as the frame loop does.
//! [`Fixture::draw_owner`] is one of its frames, at any share of a tick, so a test
//! picks its own frame rate.

use std::collections::HashMap;

use glam::Mat4;
use postretro_entities::components::mesh::{ActionLayer, MeshComponent};
use postretro_entities::{DescriptorProvenance, EntityTypeDescriptor, ScriptCtx, SlotValue};

use super::*;
use crate::sound_events::{ClientReloadEdges, ReloadReading};
use crate::viewmodel::motion::layer::ViewmodelMotion;
use crate::viewmodel::motion::{FrameClock, FrameInputs, ResolvedClips};
use crate::weapon_actions::{HostAnswers, HostView, PredictedTick, WeaponActions};

pub(super) struct OwnerSeat {
    pub(super) actions: WeaponActions,
    motion: ViewmodelMotion,
    pub(super) content: ScriptCtx,
    reload_edges: ClientReloadEdges,
    ticks_since_frame: u32,
    /// Reload cues the weapon's own keys play.
    keys: Vec<&'static str>,
}

/// One frame of the owner's.
#[derive(Debug, Clone)]
pub(super) struct OwnerFrame {
    /// The host tick the own body and the reload meter are drawn at.
    pub(super) tick: Option<f64>,
    /// The archetype in the first-person hand.
    pub(super) weapon: Option<String>,
    pub(super) view: ActionLayer,
    pub(super) view_sounds: Vec<String>,
    pub(super) view_emits: Vec<String>,
    pub(super) resolved: ResolvedClips,
    /// Cues the weapon's own reload keys played.
    pub(super) keys: Vec<&'static str>,
    /// `player.reloadProgress` and `player.reloadActive` as the HUD reads them.
    pub(super) meter: (f32, bool),
    /// Where the motion layer moved the weapon.
    pub(super) moved: Mat4,
    pub(super) body: ActionLayer,
    pub(super) body_sounds: usize,
}

impl OwnerSeat {
    fn new(client_descriptors: &[EntityTypeDescriptor]) -> Self {
        let content = ScriptCtx::new();
        content
            .data_registry
            .borrow_mut()
            .replace_entity_types(client_descriptors.to_vec());
        Self {
            actions: WeaponActions::default(),
            motion: ViewmodelMotion::default(),
            content,
            reload_edges: ClientReloadEdges::default(),
            ticks_since_frame: 0,
            keys: Vec::new(),
        }
    }
}

impl Fixture {
    pub(super) fn attach_owner(&mut self) {
        let owner = OwnerSeat::new(self.client_descriptors());
        self.owner = Some(owner);
    }

    /// What the client's level unload does to the seat.
    pub(super) fn owner_leaves_the_level(&mut self) {
        let owner = self.owner.as_mut().expect("the fixture has an owner seat");
        owner.actions.clear_level();
        owner.motion = ViewmodelMotion::default();
    }

    /// Note what the tick just predicted, ahead of whatever drains its pulls.
    pub(super) fn observe_owner_tick(
        &mut self,
        switch: Option<sim::AcceptedSwitch>,
        declaration: Option<u32>,
    ) {
        let Some(owner) = self.owner.as_mut() else {
            return;
        };
        owner.ticks_since_frame += 1;
        let registry = self.local.borrow();
        owner.actions.observe_predicted_tick(
            &registry,
            &owner.content.data_registry.borrow(),
            &self.zones,
            registry.local_player_movement_pawn(),
            DT,
            PredictedTick {
                switch,
                declaration,
                quick_start: self.frame.quick_start,
                pulls: &self.frame.due,
            },
        );
    }

    /// One frame `alpha` of a tick after the latest, `frame_dt` after the last one.
    pub(super) fn draw_owner(&mut self, alpha: f32, frame_dt: f32) -> OwnerFrame {
        self.present_owner(alpha, frame_dt);
        let owner = self.owner.as_mut().expect("the fixture has an owner seat");
        let body_sounds = owner.actions.drain_body_sounds().count();
        let owner = &*owner;
        let registry = self.local.borrow();
        let pawn = registry.local_player_movement_pawn();
        // The quick-melee one while the view draws it.
        let weapon = crate::local_active_wieldable(&registry).map(|(_, weapon)| weapon);
        let quick = owner.actions.swing_in_view().quick;
        let weapon = quick.map(|quick| quick.weapon).or(weapon);
        let strings = |marks: Vec<(EntityId, &str)>| -> Vec<String> {
            let marks = marks.into_iter();
            marks
                .map(|(at, does)| {
                    assert_eq!(Some(at), pawn);
                    does.to_owned()
                })
                .collect()
        };
        let mut values: HashMap<String, SlotValue> = HashMap::from([
            ("player.reloadProgress".into(), SlotValue::Number(0.0)),
            ("player.reloadActive".into(), SlotValue::Boolean(false)),
        ]);
        let netcode::NetEndpoint::Client {
            state_slots,
            replication,
            ..
        } = &self.receive.as_ref().unwrap().endpoint
        else {
            unreachable!("the owner is a client")
        };
        state_slots.apply_timed_slot_targets(&mut values);
        let meter = match (
            &values["player.reloadProgress"],
            &values["player.reloadActive"],
        ) {
            (SlotValue::Number(progress), SlotValue::Boolean(active)) => (*progress, *active),
            other => panic!("the meter's slots changed type: {other:?}"),
        };
        let mesh = pawn.and_then(|pawn| registry.get_component::<MeshComponent>(pawn).ok());
        let body = mesh.and_then(|mesh| mesh.animation.as_ref());
        OwnerFrame {
            tick: replication
                .presented_own_weapon()
                .map(|own| own.timeline.tick()),
            weapon: weapon.and_then(|weapon| {
                let provenance = registry.get_component::<DescriptorProvenance>(weapon);
                Some(provenance.ok()?.canonical_name.clone())
            }),
            view: weapon.map_or_else(ActionLayer::default, |weapon| {
                owner.actions.view_layer(weapon)
            }),
            view_sounds: strings(owner.actions.view_sounds().collect()),
            view_emits: strings(owner.actions.view_emits().collect()),
            resolved: owner.actions.view_clips(),
            keys: owner.keys.clone(),
            meter,
            moved: owner.motion.offset().apply(Mat4::IDENTITY),
            body: body.map_or_else(ActionLayer::default, |animation| animation.action),
            body_sounds,
        }
    }

    /// The steps of the client's frame that show its own weapon, in the frame loop's
    /// order.
    pub(super) fn present_owner(&mut self, alpha: f32, frame_dt: f32) {
        let owner = self.owner.as_mut().expect("the fixture has an owner seat");
        let clock = FrameClock {
            tick_dt: DT,
            ticks: std::mem::take(&mut owner.ticks_since_frame),
            alpha,
            frame_dt,
        };
        let content = owner.content.data_registry.borrow();
        let netcode::NetEndpoint::Client {
            state_slots,
            replication,
            time_sync,
            pending_switch_declarations,
            ..
        } = &mut self.receive.as_mut().unwrap().endpoint
        else {
            unreachable!("the owner is a client")
        };
        // The link's clock steps once a tick; a frame between two reads it there.
        let sample_tick = time_sync
            .estimated_server_tick()
            .zip(time_sync.rtt_micros())
            .map(|(tick, rtt)| {
                tick - 0.5 * rtt / postretro_net::timesync::DEFAULT_MICROS_PER_TICK as f64
                    + f64::from(alpha)
            });
        state_slots.advance_timed_slot_targets(sample_tick, f64::from(frame_dt));
        netcode::client_present_pawn_weapons(
            &mut self.local.borrow_mut(),
            replication,
            state_slots,
            &content.entities,
            &self.zones,
            &Default::default(),
        );
        owner.actions.advance_peers(
            replication.presented_pawn_weapons(),
            &content,
            &self.zones,
            DT,
        );
        let registry = self.local.borrow();
        let reading = ReloadReading::for_local_pawn(&self.projection, &registry);
        owner.keys.clear();
        let edges = owner.reload_edges.observe_reading(reading);
        if let ReloadReading::Sample(sample) = reading
            && !edges.is_empty()
            && !owner.actions.view_voices_reload_of(
                &registry,
                &content,
                &self.zones,
                sample.weapon,
                |_| true,
            )
        {
            owner.keys.extend(edges);
        }
        owner.actions.present_view(
            &registry,
            &content,
            &self.zones,
            registry.local_player_movement_pawn(),
            Some(HostView {
                own: replication.presented_own_weapon(),
                reading,
                answers: HostAnswers {
                    accepts: &time_sync.accepts,
                    switches: pending_switch_declarations,
                    starts: &self.frame.records,
                },
            }),
            clock,
        );
        let pawn = registry.local_player_movement_pawn();
        owner.motion.advance(
            &registry,
            &content,
            FrameInputs {
                host_reload: owner.actions.host_reload(),
                resolved_clips: owner.actions.view_clips(),
                swing: owner.actions.swing_in_view(),
                ..FrameInputs::quiet(pawn, clock)
            },
        );
        drop(registry);
        owner.actions.present(
            &mut self.local.borrow_mut(),
            &content,
            &self.zones,
            pawn,
            true,
            clock,
        );
    }
}
