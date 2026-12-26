// The host's own screen and speakers: a client's pawn, drawn late so its steps blend.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use postretro_entities::EntityTypeDescriptor;

use super::*;
use crate::pawn_weapons;
use crate::runtime_movers::KinematicMoverRenderCollector;
use crate::sound_events::{AnchorScene, DescriptorSoundTable, weapon_emission_sound};
use crate::viewmodel::motion::FrameClock;

pub(super) struct HostSeat {
    pub(super) actions: WeaponActions,
    pub(super) weapons: netcode::HostPawnWeapons,
    pub(super) content: postretro_entities::ScriptCtx,
    pub(super) log: Log,
    /// The weapon events of the ticks since the last frame.
    events: Vec<postretro_entities::WeaponEmission>,
    table: DescriptorSoundTable,
}

impl HostSeat {
    pub(super) fn new(descriptors: &[EntityTypeDescriptor]) -> Self {
        let content = postretro_entities::ScriptCtx::new();
        content
            .data_registry
            .borrow_mut()
            .replace_entity_types(descriptors.to_vec());
        Self {
            actions: WeaponActions::default(),
            weapons: Default::default(),
            content,
            log: Log::default(),
            events: Vec::new(),
            table: DescriptorSoundTable::build(descriptors),
        }
    }

    /// What the frame loop does with the fixed tick that ran on counter `in_tick`.
    pub(super) fn observe_tick(&mut self, fixture: &mut Fixture, in_tick: u32) {
        pawn_weapons::hold_client_shots(
            &mut self.actions,
            &fixture.owners,
            in_tick,
            &fixture.weapon_events,
        );
        self.events.extend_from_slice(&fixture.weapon_events);
        netcode::host_record_pawn_weapons(
            &fixture.host.borrow(),
            &fixture.owners,
            &fixture.receive.as_ref().unwrap().set,
            &mut self.weapons,
            in_tick,
        );
    }

    /// One frame on the tick just run.
    pub(super) fn draw(&mut self, fixture: &mut Fixture) {
        let mut registry = fixture.host.borrow_mut();
        let content = self.content.data_registry.borrow();
        let (models, tables) = (&fixture.zones, Default::default());
        netcode::host_present_pawn_weapons(
            &mut registry,
            &mut self.weapons,
            &content.entities,
            models,
            &tables,
            fixture.tick,
            0.0,
        );
        let peers = self.weapons.presented(&registry);
        self.actions.advance_peers(peers, &content, models, DT);
        let seat = crate::followed_player_pawn(&registry);
        self.actions
            .present_view(&registry, &content, models, seat, None, FRAME);
        let mut movers = KinematicMoverRenderCollector::new();
        let mut sounds = Vec::new();
        for event in &std::mem::take(&mut self.events) {
            let on_body = pawn_weapons::body_sounds_reload(
                event,
                &fixture.owners,
                &mut self.actions,
                &registry,
                &content,
                models,
                |_| true,
            );
            if !on_body {
                let mut scene = scene(&registry, &mut movers);
                sounds.extend(weapon_emission_sound(&self.table, event, &mut scene));
            }
        }
        let mut sounds: Vec<_> = sounds.into_iter().map(|request| request.sound).collect();
        sounds.extend(at_the_pawn(pawn_weapons::body_sounds(
            &mut self.actions,
            &mut scene(&registry, &mut movers),
        )));
        sounds.extend(asked(self.actions.view_sounds()));
        let raised = asked(self.actions.view_emits());
        // Its frame ends by mounting what no client's pawn's delay covers.
        netcode::synchronize_weapon_owner_attachments(
            &mut registry,
            &mut fixture.weapon_owners,
            &self.weapons,
            &content.entities,
            models,
        );
        self.actions
            .present(&mut registry, &content, models, seat, false, FRAME);

        let pawn = fixture.host_actors.pawn;
        let drawn = self
            .weapons
            .presented(&registry)
            .find(|presented| presented.pawn == pawn)
            .map(|presented| presented.timeline.tick());
        if let Some(tick) = drawn {
            self.log
                .push(Drawn::read(&registry, pawn, tick, sounds, raised));
        }
    }
}

/// A frame that ends on the tick it ran.
pub(super) const FRAME: FrameClock = FrameClock {
    tick_dt: DT,
    ticks: 1,
    alpha: 0.0,
    frame_dt: DT,
};

pub(super) fn scene<'a>(
    registry: &'a EntityRegistry,
    movers: &'a mut KinematicMoverRenderCollector,
) -> AnchorScene<'a> {
    AnchorScene {
        registry,
        world: None,
        movers,
    }
}

/// What a view's marks ask for, at whatever pawn.
pub(super) fn asked<'a>(marks: impl Iterator<Item = (EntityId, &'a str)>) -> Vec<String> {
    marks.map(|(_, does)| does.to_owned()).collect()
}

/// The keys of `requests`, each of which some entity's position carries.
pub(super) fn at_the_pawn(
    requests: impl Iterator<Item = postretro_audio::SoundRequest>,
) -> impl Iterator<Item = String> {
    requests.map(|request| {
        assert!(
            matches!(
                request.anchor,
                Some(postretro_audio::SoundAnchor::Entity { .. })
            ),
            "{request:?} sounds on its pawn"
        );
        request.sound
    })
}
