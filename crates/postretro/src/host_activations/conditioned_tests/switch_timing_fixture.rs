// Client switch settlement and a second peer's received selection under conditioning.
// See: context/lib/networking.md §Combat authority

use super::*;
use receive_alternate::{
    HostSession, ReceiveSetup, descriptor_named, dev_mod_descriptors, host_environment,
};

pub(in crate::host_activations::conditioned_tests) const OBSERVER: u64 = 8;

/// Each slot's authored lower and raise, in loadout order.
pub(in crate::host_activations::conditioned_tests) type SlotTimings = [sim::EquipDurations; 4];

pub(in crate::host_activations::conditioned_tests) const SLOT_NAMES: [&str; 4] = [
    "switch-origin",
    "switch-target",
    "switch-third",
    "switch-fourth",
];

fn time_descriptors(
    descriptors: &mut [postretro_entities::EntityTypeDescriptor],
    timings: SlotTimings,
) {
    for (name, timing) in SLOT_NAMES.into_iter().zip(timings) {
        let weapon = descriptors
            .iter_mut()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            .and_then(|descriptor| descriptor.weapon.as_mut())
            .expect("the fixture registers every slot's weapon");
        weapon.lower_ms = timing.lower_ms;
        weapon.raise_ms = timing.raise_ms;
    }
}

/// The dev player carrying four copies of the dev rifle, each timed on its own.
pub(in crate::host_activations::conditioned_tests) fn switch_descriptors(
    entities: &[postretro_entities::EntityTypeDescriptor],
    timings: SlotTimings,
) -> Vec<postretro_entities::EntityTypeDescriptor> {
    let mut player = descriptor_named(entities, "player");
    player.inventory.as_mut().unwrap().loadout = SLOT_NAMES.map(String::from).to_vec();
    let rifle = descriptor_named(entities, "reference_rifle");
    let mut descriptors = vec![player];
    descriptors.extend(SLOT_NAMES.map(|name| {
        let mut weapon = rifle.clone();
        weapon.canonical_name = Some(name.into());
        weapon.touchable = Some(postretro_foundation::TouchableDescriptor {
            mode: postretro_foundation::TouchMode::Press,
            radius: 0.3,
            ..postretro_foundation::TouchableDescriptor::default()
        });
        weapon
    }));
    time_descriptors(&mut descriptors, timings);
    descriptors
}

/// What a switch fixture's peers hold when the client joins.
pub(in crate::host_activations::conditioned_tests) struct SwitchSetup {
    pub(in crate::host_activations::conditioned_tests) client_ctx: postretro_entities::ScriptCtx,
    pub(in crate::host_activations::conditioned_tests) host_descriptors:
        Vec<postretro_entities::EntityTypeDescriptor>,
    pub(in crate::host_activations::conditioned_tests) client_descriptors:
        Vec<postretro_entities::EntityTypeDescriptor>,
    pub(in crate::host_activations::conditioned_tests) observer_slots:
        Rc<RefCell<postretro_entities::SlotTable>>,
    pub(in crate::host_activations::conditioned_tests) host: Option<HostSession>,
    /// The client's first payload lands after its pawn's baseline armed.
    pub(in crate::host_activations::conditioned_tests) payload_after_baseline: bool,
    pub(in crate::host_activations::conditioned_tests) link: LinkConfig,
}

pub(in crate::host_activations::conditioned_tests) struct SwitchReceive {
    pub(in crate::host_activations::conditioned_tests) latch: crate::input::GameplayInputLatch,
    pub(in crate::host_activations::conditioned_tests) hold_declarations: bool,
    /// The lower and raise every resend names for each slot, once the host's
    /// own rows were forced apart from them.
    pub(in crate::host_activations::conditioned_tests) client_equip: Option<SlotTimings>,
    pub(in crate::host_activations::conditioned_tests) last_tuning: netcode::SentTuning,
    pub(in crate::host_activations::conditioned_tests) raw_outcomes: Vec<(u32, u32, bool)>,
    pub(in crate::host_activations::conditioned_tests) resolutions:
        Vec<netcode::CurrentSwitchResolution>,
    pub(in crate::host_activations::conditioned_tests) observer: Observer,
    pub(in crate::host_activations::conditioned_tests) owner_slots: Vec<(u32, Option<usize>)>,
}

pub(in crate::host_activations::conditioned_tests) struct Observer {
    pub(in crate::host_activations::conditioned_tests) client: NetClient,
    pub(in crate::host_activations::conditioned_tests) up: PacketConditioner,
    pub(in crate::host_activations::conditioned_tests) down: PacketConditioner,
    pub(in crate::host_activations::conditioned_tests) registry: EntityRegistry,
    pub(in crate::host_activations::conditioned_tests) slots:
        Rc<RefCell<postretro_entities::SlotTable>>,
    pub(in crate::host_activations::conditioned_tests) replication: netcode::ClientReplication,
    pub(in crate::host_activations::conditioned_tests) state: netcode::ClientStateApply,
    pub(in crate::host_activations::conditioned_tests) prediction: netcode::ClientPrediction,
    pub(in crate::host_activations::conditioned_tests) selections: Vec<(u32, String)>,
    /// Every Control message the second client received, in order.
    pub(in crate::host_activations::conditioned_tests) control: Vec<wire::ServerControlMessage>,
}

impl Observer {
    /// A second client with no pawn of its own, connecting now. Its handshake runs
    /// over `link`, so it enters participation some exchanges later.
    pub(in crate::host_activations::conditioned_tests) fn connect(
        server: &mut NetServer,
        client_id: u64,
        link: LinkConfig,
        slots: Rc<RefCell<postretro_entities::SlotTable>>,
    ) -> Self {
        let address = server.local_addr()[0];
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = NetClient::new(
            socket,
            address,
            client_id,
            Duration::from_secs(1),
            Some([0x5a; 32]),
            None,
        )
        .unwrap();
        client.set_mod_identity("test.mod".into(), "1.0.0".into());
        client.set_mod_digest(Some([0x5a; 32]));
        client.set_level_parity(Some(("test-level".into(), [0x5a; 32])));
        postretro_net::harness::reveal_both(server, &mut client, "test-level");
        server.add_relay_connection(client_id, None);
        client.set_connected();
        Self {
            client,
            up: PacketConditioner::new(link),
            down: PacketConditioner::new(link),
            registry: EntityRegistry::new(),
            slots,
            replication: Default::default(),
            state: Default::default(),
            prediction: Default::default(),
            selections: Vec::new(),
            control: Vec::new(),
        }
    }
}

impl Fixture {
    /// All inventory changes originate in host composition and arrive through
    /// production tuning installation. Existing zero-duration fixtures opt out.
    pub(in crate::host_activations::conditioned_tests) fn with_switch_timing(
        lower_ms: u32,
        raise_ms: u32,
        link: LinkConfig,
    ) -> Self {
        Self::with_slot_timings([sim::EquipDurations { lower_ms, raise_ms }; 4], link)
    }

    /// The same, on a client whose own content differs from the host's as
    /// `edit_client` leaves it.
    pub(in crate::host_activations::conditioned_tests) fn with_switch_timing_and_client_content(
        lower_ms: u32,
        raise_ms: u32,
        link: LinkConfig,
        edit_client: impl FnOnce(&mut [postretro_entities::EntityTypeDescriptor]),
    ) -> Self {
        Self::with_timings_and_client_content(
            [sim::EquipDurations { lower_ms, raise_ms }; 4],
            link,
            edit_client,
        )
    }

    /// [`Self::with_switch_timing`] with each slot's weapon timed on its own.
    pub(in crate::host_activations::conditioned_tests) fn with_slot_timings(
        timings: SlotTimings,
        link: LinkConfig,
    ) -> Self {
        Self::with_timings_and_client_content(timings, link, |_| {})
    }

    fn with_timings_and_client_content(
        timings: SlotTimings,
        link: LinkConfig,
        edit_client: impl FnOnce(&mut [postretro_entities::EntityTypeDescriptor]),
    ) -> Self {
        let (ctx, entities) = dev_mod_descriptors();
        let descriptors = switch_descriptors(&entities, timings);
        let mut client_descriptors = descriptors.clone();
        edit_client(&mut client_descriptors);
        Self::with_switch_setup(SwitchSetup {
            client_ctx: ctx,
            host_descriptors: descriptors,
            client_descriptors,
            observer_slots: dev_mod_descriptors().0.slot_table,
            host: None,
            payload_after_baseline: false,
            link,
        })
    }

    pub(in crate::host_activations::conditioned_tests) fn with_switch_setup(
        setup: SwitchSetup,
    ) -> Self {
        let link = setup.link;
        let weapon = descriptor_named(&setup.host_descriptors, SLOT_NAMES[0])
            .weapon
            .unwrap();
        let mut fixture = Self::with_snapshot_receive(
            setup.client_ctx,
            ReceiveSetup {
                host_descriptors: setup.host_descriptors,
                client_descriptors: setup.client_descriptors,
                carried: None,
                weapon,
                hold_tuning: setup.payload_after_baseline,
                host: setup.host,
            },
        );
        if setup.payload_after_baseline {
            fixture.release_tuning();
        }
        fixture.attach_conditioned_observer(link, setup.observer_slots);
        fixture.up = PacketConditioner::new(link);
        let mut down = link;
        down.seed ^= 0x5a5a;
        fixture.down = PacketConditioner::new(down);
        let floor = {
            let registry = fixture.host.borrow();
            let center = registry
                .get_component::<Transform>(fixture.host_actors.pawn)
                .unwrap()
                .position
                .y;
            let capsule = &registry
                .get_component::<PlayerMovementComponent>(fixture.host_actors.pawn)
                .unwrap()
                .capsule;
            center - capsule.radius - capsule.half_height - 0.05
        };
        fixture.world = crate::collision::CollisionWorld::from_triangles_for_test(
            vec![
                Vec3::new(-100.0, floor, -100.0),
                Vec3::new(100.0, floor, -100.0),
                Vec3::new(100.0, floor, 100.0),
                Vec3::new(-100.0, floor, 100.0),
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        );
        fixture.idle(0, 90);
        fixture
    }

    /// [`Self::with_switch_timing`] for the client alone: every weapon the host
    /// holds is timed by `host`, and no resend tells the client so.
    pub(in crate::host_activations::conditioned_tests) fn with_host_timed_apart(
        client: sim::EquipDurations,
        host: sim::EquipDurations,
        link: LinkConfig,
    ) -> Self {
        Self::with_host_slots_timed_apart([client; 4], [host; 4], link)
    }

    /// [`Self::with_host_timed_apart`] with each slot's weapon timed on its own.
    pub(in crate::host_activations::conditioned_tests) fn with_host_slots_timed_apart(
        client: SlotTimings,
        host: SlotTimings,
        link: LinkConfig,
    ) -> Self {
        let mut fixture = Self::with_slot_timings(client, link);
        fixture.time_host_apart(client, host);
        fixture
    }

    /// Hot-reload the host's own weapon descriptors: its live weapons refresh
    /// through the staged-reload plan, and the next host tick's tuning resend
    /// tells the client.
    pub(in crate::host_activations::conditioned_tests) fn hot_reload_host_timings(
        &mut self,
        timings: SlotTimings,
    ) {
        use postretro_scripting_core::refresh_plan::{
            apply_descriptor_refresh_plan, plan_descriptor_refresh,
        };
        let mut reloaded = self.descriptors.clone();
        time_descriptors(&mut reloaded, timings);
        let mut registry = self.host.borrow_mut();
        let plan = plan_descriptor_refresh(&self.descriptors, &reloaded, &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        self.descriptors = reloaded;
    }

    fn time_host_apart(&mut self, client: SlotTimings, host: SlotTimings) {
        self.switch_receive.as_mut().unwrap().client_equip = Some(client);
        let mut registry = self.host.borrow_mut();
        let held = registry
            .get_component::<Inventory>(self.host_actors.pawn)
            .unwrap()
            .wieldables;
        for (weapon, host) in held.into_iter().flatten().zip(host) {
            let Ok(ComponentValue::Weapon(weapon)) =
                registry.get_component_value_mut(weapon, ComponentKind::Weapon)
            else {
                panic!("the host pawn carries weapons")
            };
            weapon.lower_ms = host.lower_ms;
            weapon.raise_ms = host.raise_ms;
        }
    }

    pub(in crate::host_activations::conditioned_tests) fn attach_conditioned_observer(
        &mut self,
        link: LinkConfig,
        slots: Rc<RefCell<postretro_entities::SlotTable>>,
    ) {
        let observer = Observer::connect(&mut self.server, OBSERVER, link, slots);
        self.switch_receive = Some(SwitchReceive {
            latch: Default::default(),
            hold_declarations: false,
            client_equip: None,
            last_tuning: Default::default(),
            resolutions: Vec::new(),
            raw_outcomes: Vec::new(),
            owner_slots: Vec::new(),
            observer,
        });
    }

    pub(in crate::host_activations::conditioned_tests) fn register_switch_pending(
        &mut self,
        slot: u8,
        rollback_slot: usize,
    ) {
        let Some(switch) = self.switch_receive.as_mut() else {
            return;
        };
        let last_weapon = switch.latch.wieldable_selection_mut().last_weapon_slot();
        let netcode::NetEndpoint::Client {
            pending_switch_declarations,
            ..
        } = &mut self.receive.as_mut().unwrap().endpoint
        else {
            unreachable!()
        };
        pending_switch_declarations.push_back(netcode::PendingSwitchDeclaration {
            declaration_id: self.next_switch_id,
            target_slot: slot,
            held_origin_slot: rollback_slot,
            rollback_slot,
            rollback_last_weapon_slot: last_weapon,
        });
    }

    /// Adversarial declaration latency, independent of the ordinary Input stream.
    pub(in crate::host_activations::conditioned_tests) fn release_switch_declarations(&mut self) {
        self.switch_receive.as_mut().unwrap().hold_declarations = false;
        for (_, declaration) in std::mem::take(&mut self.unsent_switches) {
            self.send_switch_declaration(declaration);
        }
    }

    pub(in crate::host_activations::conditioned_tests) fn receive_switch_messages(
        &mut self,
    ) -> Vec<wire::ServerMessage> {
        let Some(switch) = self.switch_receive.as_mut() else {
            return self
                .client
                .drain_input()
                .into_iter()
                .map(|bytes| wire::decode(&bytes).unwrap())
                .collect();
        };
        let netcode::NetEndpoint::Client {
            time_sync,
            pending_switch_declarations,
            ..
        } = &mut self.receive.as_mut().unwrap().endpoint
        else {
            unreachable!()
        };
        let facts = netcode::client_drive_time_sync(&mut self.client, time_sync, self.tick);
        for outcome in time_sync.switch_outcomes_for_test() {
            let (id, accepted) = match outcome {
                netcode::SwitchOutcome::Accepted(outcome) => (outcome.declaration_id, true),
                netcode::SwitchOutcome::Refused(outcome) => (outcome.declaration_id, false),
            };
            switch.raw_outcomes.push((self.tick, id, accepted));
        }

        for resolution in
            netcode::client_resolve_switch_outcomes(time_sync, pending_switch_declarations)
        {
            crate::client_weapon::settle_switch_resolution(
                &mut self.local.borrow_mut(),
                &mut switch.latch,
                resolution,
            );
            switch.resolutions.push(resolution);
        }
        let mut messages = vec![wire::ServerMessage::ActivationOutcomes(
            time_sync.drain_activation_outcomes().collect(),
        )];
        for fact in facts {
            messages.push(match fact {
                netcode::ClientShotFact::Verdict(verdict) => {
                    wire::ServerMessage::ShotVerdicts(wire::ShotVerdictsMessage {
                        verdicts: vec![verdict],
                    })
                }
                netcode::ClientShotFact::HitRefused(shot) => {
                    wire::ServerMessage::HitRefused(netcode::wire_convert::shot_id_to_wire(shot))
                }
            });
        }
        messages
    }

    pub(in crate::host_activations::conditioned_tests) fn resend_switch_tuning(&mut self) {
        if !self.server.is_participating(self.shooter_client_id)
            || !self.host.borrow().exists(self.host_actors.pawn)
        {
            return;
        }
        // The table the client already holds: a resend that named another would
        // leave it treating a declared pawn as undeclared.
        let (life_state_names, life_state_revision) = self.host_life_state_table();
        let Some(switch) = self.switch_receive.as_mut() else {
            return;
        };
        let Some(equip) = switch.client_equip else {
            // The production frame's own resend.
            netcode::host_resend_changed_tuning(
                &mut self.server,
                &self.slot_pawns,
                &mut switch.last_tuning,
                &self.host.borrow(),
                &self.descriptors,
                None,
                &host_environment(),
                &life_state_names,
                life_state_revision,
                self.tick,
            );
            return;
        };
        let mut payload = netcode::tuning_payload_for_pawn(
            &self.host.borrow(),
            self.host_actors.pawn,
            &self.descriptors,
            None,
            &host_environment(),
            &life_state_names,
            life_state_revision,
        );
        for (row, equip) in payload.wieldables.iter_mut().zip(equip) {
            if let Some(row) = row {
                row.lower_ms = equip.lower_ms;
                row.raise_ms = equip.raise_ms;
            }
        }
        netcode::host_send_tuning_if_changed(
            &mut self.server,
            &mut switch.last_tuning,
            self.shooter_client_id,
            payload,
            self.tick,
        );
    }

    pub(in crate::host_activations::conditioned_tests) fn receive_switch_observer(&mut self) {
        let Some(mut switch) = self.switch_receive.take() else {
            return;
        };
        self.exchange_with(OBSERVER, &mut switch.observer);
        self.switch_receive = Some(switch);
    }

    /// Carry `observer`'s packets both ways for one tick and apply what arrived, as
    /// a client's receive step does.
    pub(in crate::host_activations::conditioned_tests) fn exchange_with(
        &mut self,
        client_id: u64,
        observer: &mut Observer,
    ) {
        let network = wire::NetworkId(self.pawn_network());
        observer
            .client
            .update_connections(Duration::from_millis(17));
        observer.up.enqueue_all(observer.client.packets_to_send());
        let downlink = self.server.packets_to_send(client_id);
        if let Some(tap) = self.downlink_tap.as_mut() {
            tap.extend(downlink.iter().map(|packet| (client_id, packet.to_vec())));
        }
        observer.down.enqueue_all(downlink);
        observer.up.advance(17);
        observer.down.advance(17);
        for packet in observer.up.take_ready() {
            self.server.process_packet_from(&packet, client_id);
        }
        for packet in observer.down.take_ready() {
            observer.client.process_packet(&packet);
        }
        observer.control.extend(observer.client.drain_control());
        netcode::host_handle_client_messages(
            &mut self.server,
            &mut self.replication,
            &mut self.slots,
            &mut self.queues,
            &self.owners,
            &mut self.pending,
            &mut self.open,
            client_id,
            self.tick,
            u64::from(self.tick) * 16_667,
        );
        let outcome = netcode::client_receive_and_apply(
            &mut observer.registry,
            &mut observer.slots.borrow_mut(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &mut observer.client,
            &mut observer.replication,
            &mut observer.state,
            &mut observer.prediction,
            &self.descriptors,
            &self.zones,
            &Default::default(),
            None,
            &self.world,
            &postretro_collision::EnvironmentVolumes::empty(),
            DT,
            Duration::from_secs_f32(DT),
            None,
            None,
            false,
            &mut receive_alternate::NoBindings,
            f64::from(self.tick) * f64::from(DT),
            Some(0.0),
            &Default::default(),
        );
        self.life_observed.extend(
            outcome
                .observed_teleports
                .into_iter()
                .map(|cue| (self.tick, cue)),
        );
        if let Some(selected) = observer
            .replication
            .observed_active_weapon_archetype(network)
            && observer
                .selections
                .last()
                .is_none_or(|(_, previous)| previous != selected)
        {
            observer.selections.push((self.tick, selected.to_owned()));
        }
    }
}

// Regression: begin repointed the host early, so dropping during a nonzero lower
// released the incoming weapon while the owner was still holding the outgoing one.

impl Fixture {
    pub(in crate::host_activations::conditioned_tests) fn assert_settled_selection(
        &self,
        slot: usize,
        observer_changes: &[&str],
    ) {
        for (registry, pawn) in [
            (&self.host, self.host_actors.pawn),
            (&self.local, self.local_actors.pawn),
        ] {
            let registry = registry.borrow();
            let inventory = registry.get_component::<Inventory>(pawn).unwrap();
            assert_eq!(inventory.active_slot, slot);
            assert_eq!(inventory.switch_target, None);
        }
        assert!(
            !self
                .receive
                .as_ref()
                .unwrap()
                .endpoint
                .has_pending_switch_declarations()
        );
        let observed: Vec<_> = self
            .switch_receive
            .as_ref()
            .unwrap()
            .observer
            .selections
            .iter()
            .map(|(_, selected)| selected.as_str())
            .collect();
        assert_eq!(
            observed, observer_changes,
            "the second client's actual received selections"
        );
    }

    /// The weapon the host's copy of the pawn holds in `slot`.
    pub(in crate::host_activations::conditioned_tests) fn host_weapon(
        &self,
        slot: usize,
    ) -> EntityId {
        self.host
            .borrow()
            .get_component::<Inventory>(self.host_actors.pawn)
            .unwrap()
            .wieldables[slot]
            .unwrap()
    }

    /// Whether the host's equip gates refuse a start of the weapon in `slot`
    /// stamped `tick`.
    pub(in crate::host_activations::conditioned_tests) fn host_refuses_start(
        &self,
        slot: usize,
        tick: u32,
    ) -> bool {
        self.queues
            .switch_start_refused(CLIENT, self.host_weapon(slot), tick)
    }

    /// Whether they refuse a reload of it stamped `tick`.
    pub(in crate::host_activations::conditioned_tests) fn host_refuses_reload(
        &self,
        slot: usize,
        tick: u32,
    ) -> bool {
        self.queues
            .remote_equip_gate(CLIENT, self.host_weapon(slot), tick)
            .reload_refused
    }

    pub(in crate::host_activations::conditioned_tests) fn host_selection_changes(
        &self,
    ) -> Vec<(u32, usize)> {
        self.host_active
            .windows(2)
            .filter(|pair| pair[0].1 != pair[1].1)
            .map(|pair| {
                let (host_tick, slot) = pair[1];
                let resolved = self
                    .resolved_commands
                    .iter()
                    .find(|(tick, _)| *tick == host_tick)
                    .unwrap();
                (resolved.1.client_tick, slot)
            })
            .collect()
    }
}

impl Fixture {
    /// Connected owners receive reload state as a projection, so seed only the
    /// host's authoritative machine; subsequent switching uses the real lanes.
    pub(in crate::host_activations::conditioned_tests) fn seed_origin_reload(
        &mut self,
        remaining_ms: u32,
        blocking: bool,
    ) {
        let mut registry = self.host.borrow_mut();
        let mut weapon = registry
            .get_component::<WeaponComponent>(self.host_actors.weapon)
            .unwrap()
            .clone();
        let ammo_type = weapon.ammo.as_ref().unwrap().ammo_type.clone();
        weapon.magazine = 20;
        weapon.state = postretro_entities::components::wieldable_state::WieldableState::Reloading;
        weapon.state_remaining_ms = remaining_ms;
        weapon.state_total_ms = remaining_ms;
        weapon.state_elapsed_sub_ms = 0.0;
        weapon.reload_credited = 0;
        weapon.block_during_reload = Some(blocking);
        registry
            .set_component(self.host_actors.weapon, weapon)
            .unwrap();
        let mut reserve = registry
            .get_component::<postretro_entities::AmmoReserve>(self.host_actors.pawn)
            .unwrap()
            .clone();
        reserve.take_without_spend(&ammo_type, u32::MAX);
        registry
            .set_component(self.host_actors.pawn, reserve)
            .unwrap();
        assert_eq!(
            postretro_entities::components::grant::grant_resource(
                &mut registry,
                self.host_actors.pawn,
                &ammo_type,
                100.0,
            ),
            postretro_entities::components::grant::GrantOutcome::Applied
        );
    }

    pub(in crate::host_activations::conditioned_tests) fn origin_reload_balance(
        &self,
    ) -> (u32, u32) {
        let registry = self.host.borrow();
        let weapon = registry
            .get_component::<WeaponComponent>(self.host_actors.weapon)
            .unwrap();
        let reserve = registry
            .get_component::<postretro_entities::AmmoReserve>(self.host_actors.pawn)
            .unwrap();
        (
            weapon.magazine,
            reserve.available(&weapon.ammo.as_ref().unwrap().ammo_type),
        )
    }
}
