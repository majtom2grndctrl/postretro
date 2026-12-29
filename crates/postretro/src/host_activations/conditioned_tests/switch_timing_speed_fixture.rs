// A switch fixture whose host evaluates the owner's stats: store writes,
// evaluation, joins and tuning resends run as the listen host runs them.
// See: context/lib/entity_model.md §5 · context/lib/networking.md §Combat authority
use super::fixture::{SlotTimings, SwitchSetup, switch_descriptors};
use super::*;
use postretro_entities::{
    EntityTypeDescriptor, ReplicationScope, ScriptCtx, SlotOwnership, SlotRecord, SlotSchema,
    SlotTable, SlotType, SlotValue,
};
use postretro_foundation::{IrNode, IrValue, NumberOrIr, Seat, WeaponSpeedDescriptor};
use receive_alternate::{HostJoinSeed, HostSession, descriptor_named, dev_mod_descriptors};
use sim::EquipDurations;

pub(in crate::host_activations::conditioned_tests) const HANDS: &str = "skills.quickHands";
pub(in crate::host_activations::conditioned_tests) const LOADER: &str = "skills.quickReload";
/// An owner-private slot the host does replicate, beside the two it keeps.
pub(in crate::host_activations::conditioned_tests) const POINTS: &str = "skills.points";
pub(in crate::host_activations::conditioned_tests) const SEAT: Seat = Seat(1);
pub(in crate::host_activations::conditioned_tests) const TEAMMATE: Seat = Seat(2);
/// The switch speed the client's own descriptors author. Nothing may read it.
pub(in crate::host_activations::conditioned_tests) const CLIENT_OWN_SPEED: f32 = 7.0;
const HANDS_KEY: &str = "hands-id";

/// `read(slot).plus(1)`.
pub(in crate::host_activations::conditioned_tests) fn skill(name: &str) -> Option<NumberOrIr> {
    Some(NumberOrIr::Ir(IrNode::Add {
        a: Box::new(IrNode::Input {
            name: name.to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(1.0),
        }),
    }))
}

pub(in crate::host_activations::conditioned_tests) fn skilled() -> Option<WeaponSpeedDescriptor> {
    Some(WeaponSpeedDescriptor {
        switch: skill(HANDS),
        reload: skill(LOADER),
        attack: None,
    })
}

fn declare(table: &mut SlotTable, name: &str, ownership: SlotOwnership, network: ReplicationScope) {
    let record = SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(0.0)),
        range: None,
        // Only a saved slot takes a join seed's value.
        persist: true,
        readonly: false,
        ownership,
        network,
        per_owner: true,
        accumulate: None,
    });
    table.insert(name.to_string(), record).unwrap();
}

/// The two stats the speeds read: per owner, saved, 0, and never replicated.
pub(in crate::host_activations::conditioned_tests) fn declare_skills(table: &mut SlotTable) {
    for name in [HANDS, LOADER] {
        declare(table, name, SlotOwnership::Mod, ReplicationScope::None);
    }
}

/// [`declare_skills`] beside a slot the host replicates to its owner. It is an
/// engine slot so it needs no identity ledger to replicate.
fn declare_all(table: &mut SlotTable) {
    declare_skills(table);
    declare(
        table,
        POINTS,
        SlotOwnership::Engine,
        ReplicationScope::OwnerPrivatePlayer,
    );
}

pub(in crate::host_activations::conditioned_tests) fn set_seat_skill(
    ctx: &ScriptCtx,
    seat: Seat,
    name: &str,
    value: f32,
) {
    ctx.slot_table
        .borrow_mut()
        .get_mut(name)
        .unwrap()
        .set_per_seat_value(seat, SlotValue::Number(value));
}

/// A join seed that sets the owner's switch stat.
pub(in crate::host_activations::conditioned_tests) fn hands_seed(value: f32) -> HostJoinSeed {
    let mut ledger = postretro_scripting_core::store_identity::StoreIdentityLedger::empty();
    ledger
        .slots
        .insert(HANDS.to_string(), HANDS_KEY.to_string());
    HostJoinSeed {
        ledger,
        committed: BTreeSet::from([HANDS.to_string()]),
        values: BTreeMap::from([(
            HANDS_KEY.to_string(),
            wire::JoinSeedValue::Number(f64::from(value)),
        )]),
    }
}

/// A change to the authored content both peers load.
pub(in crate::host_activations::conditioned_tests) type DescriptorEdit =
    fn(&mut [EntityTypeDescriptor]);

/// How the client of a speed fixture joins.
#[derive(Default)]
pub(in crate::host_activations::conditioned_tests) struct SpeedJoin {
    pub(in crate::host_activations::conditioned_tests) seed: Option<HostJoinSeed>,
    pub(in crate::host_activations::conditioned_tests) payload_after_baseline: bool,
    /// Edits both peers' descriptors before anything spawns.
    pub(in crate::host_activations::conditioned_tests) edit: Option<DescriptorEdit>,
    /// Dev-mod weapons the player carries, as authored, in place of the four
    /// timed rifles. Empty keeps the rifles.
    pub(in crate::host_activations::conditioned_tests) loadout: &'static [&'static str],
    /// The owner's attack speed. Omitted, it swings at 1.
    pub(in crate::host_activations::conditioned_tests) attack: Option<NumberOrIr>,
}

impl Fixture {
    /// The owner switches at `read(HANDS).plus(1)` and reloads at
    /// `read(LOADER).plus(1)`, both evaluated from the host's store alone. The
    /// client's own descriptors author another speed.
    pub(in crate::host_activations::conditioned_tests) fn with_switch_stat(
        timings: SlotTimings,
        link: LinkConfig,
    ) -> Self {
        Self::with_switch_stat_join(timings, link, SpeedJoin::default())
    }

    pub(in crate::host_activations::conditioned_tests) fn with_switch_stat_join(
        timings: SlotTimings,
        link: LinkConfig,
        join: SpeedJoin,
    ) -> Self {
        let (client_ctx, entities) = dev_mod_descriptors();
        let mut descriptors = switch_descriptors(&entities, timings);
        if !join.loadout.is_empty() {
            descriptors[0].inventory.as_mut().unwrap().loadout =
                join.loadout.iter().map(ToString::to_string).collect();
            let carried = join.loadout.iter();
            descriptors.extend(carried.map(|name| descriptor_named(&entities, name)));
        }
        if let Some(edit) = join.edit {
            edit(&mut descriptors);
        }
        let mut client_descriptors = descriptors.clone();
        descriptors[0].weapon_speed = skilled().map(|speed| WeaponSpeedDescriptor {
            attack: join.attack,
            ..speed
        });
        client_descriptors[0].weapon_speed = Some(WeaponSpeedDescriptor {
            switch: Some(NumberOrIr::Literal(CLIENT_OWN_SPEED)),
            reload: Some(NumberOrIr::Literal(CLIENT_OWN_SPEED)),
            attack: Some(NumberOrIr::Literal(CLIENT_OWN_SPEED)),
        });

        // Three tables of one schema: only the host's ever holds a stat.
        let host_ctx = ScriptCtx::new();
        let observer_slots = Rc::new(RefCell::new(SlotTable::new()));
        for table in [&host_ctx.slot_table, &observer_slots] {
            let mut table = table.borrow_mut();
            for (name, record) in client_ctx.slot_table.borrow().iter() {
                if table.get(name).is_none() {
                    table.insert(name.to_string(), record.clone()).unwrap();
                }
            }
        }
        for table in [
            &host_ctx.slot_table,
            &observer_slots,
            &client_ctx.slot_table,
        ] {
            declare_all(&mut table.borrow_mut());
        }
        // The registry stamps life-state ids into the descriptors it commits.
        host_ctx
            .data_registry
            .borrow_mut()
            .replace_entity_types(descriptors);
        let host_descriptors = host_ctx.data_registry.borrow().entities.clone();
        Self::with_switch_setup(SwitchSetup {
            client_ctx,
            host_descriptors,
            client_descriptors,
            observer_slots,
            host: Some(HostSession {
                ctx: host_ctx,
                seat: SEAT,
                seed: join.seed,
            }),
            payload_after_baseline: join.payload_after_baseline,
            link,
        })
    }

    /// Write the owner's switch stat between two host ticks, where a player
    /// event writes it: evaluated at the next tick start, resent that frame.
    pub(in crate::host_activations::conditioned_tests) fn set_switch_stat(&self, value: f32) {
        set_seat_skill(self.host_ctx.as_ref().unwrap(), SEAT, HANDS, value);
    }

    /// The speed the host last evaluated for the owner.
    pub(in crate::host_activations::conditioned_tests) fn host_switch_speed(&self) -> f32 {
        postretro_entities::components::weapon_speed::switch_speed(
            &self.host.borrow(),
            self.host_actors.pawn,
        )
    }

    /// The newest tuning payload the client received, as it arrived.
    pub(in crate::host_activations::conditioned_tests) fn last_received_tuning(&self) -> Vec<u8> {
        let receive = self.receive.as_ref().unwrap();
        receive.received_tuning.last().unwrap().clone()
    }

    /// Seat the second client's own pawn, so the host resends two players'
    /// tuning.
    pub(in crate::host_activations::conditioned_tests) fn seat_teammate(&mut self) {
        let mut set = std::mem::take(&mut self.receive.as_mut().unwrap().set);
        self.enter_participation(&mut set, super::fixture::OBSERVER, Some(TEAMMATE), None);
        self.receive.as_mut().unwrap().set = set;
    }

    /// The speed the client's next press latches.
    pub(in crate::host_activations::conditioned_tests) fn client_switch_speed(&self) -> f32 {
        self.receive
            .as_ref()
            .unwrap()
            .endpoint
            .client_weapon_switch_speed()
    }

    /// Set the stat and step until the client holds the speed it makes.
    pub(in crate::host_activations::conditioned_tests) fn settle_switch_stat(
        &mut self,
        value: f32,
        next: u32,
    ) -> u32 {
        self.set_switch_stat(value);
        for tick in next..next + 60 {
            self.step(tick, neutral());
            if self.client_switch_speed() == value + 1.0 {
                return tick + 1;
            }
        }
        panic!("the client never received speed {}", value + 1.0);
    }
}

pub(in crate::host_activations::conditioned_tests) const fn equip(
    lower_ms: u32,
    raise_ms: u32,
) -> EquipDurations {
    EquipDurations { lower_ms, raise_ms }
}
