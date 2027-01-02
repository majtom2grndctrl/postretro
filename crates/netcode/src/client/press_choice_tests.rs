use std::collections::HashMap;

use postretro_foundation::NumberOrIr;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_net::replication::{EntitySnapshot, ServerReplication};
use postretro_net::wire::{self, ComponentPayload, RawSnapshotMessage, WireTransform};

use super::*;
use crate::client::NoPresentationBindings;

const CLIENT: u64 = 7;
const PAWN: u32 = 3;
const ITEM: u32 = 9;

fn snapshot_of(network_id: u32) -> EntitySnapshot {
    EntitySnapshot::unowned(
        network_id,
        vec![ComponentPayload::Transform(WireTransform {
            position: [network_id as f32, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        })],
    )
}

/// A host whose client plays [`PAWN`].
struct Host(ServerReplication);

impl Host {
    fn new(items: &[u32]) -> Self {
        let mut server = ServerReplication::new();
        server.register_client(CLIENT);
        let mut host = Self(server);
        host.tick(items);
        host
    }

    fn tick(&mut self, items: &[u32]) {
        let pawn = EntitySnapshot {
            owner_client_id: Some(CLIENT),
            ..snapshot_of(PAWN)
        };
        let items = items.iter().map(|&id| snapshot_of(id));
        self.0
            .ingest_tick([pawn].into_iter().chain(items).collect());
    }

    fn send(&mut self, tick: u32, prompt: Option<WireActionPrompt>) -> RawSnapshotMessage {
        let prompts: HashMap<u64, WireActionPrompt> =
            prompt.map(|prompt| (CLIENT, prompt)).into_iter().collect();
        self.0.ingest_action_prompts(prompts);
        self.0.encode_for_client(CLIENT, tick).unwrap()
    }
}

fn apply(client: &mut ClientReplication, registry: &mut EntityRegistry, raw: &RawSnapshotMessage) {
    let snapshot = crate::decode_snapshot(&wire::encode(raw)).expect("a valid snapshot");
    client.apply_snapshot_with_presentation(
        registry,
        &snapshot,
        raw.server_tick,
        1.0 / 60.0,
        &mut NoPresentationBindings,
        100.0,
    );
}

fn priced(item: u32, resource: u16) -> WireActionPrompt {
    WireActionPrompt {
        use_item: Some(item),
        use_trades: true,
        price: Some(WirePrice {
            resource,
            amount: 50,
        }),
        world_use: false,
        trade_item: Some(item),
        trade_price: Some(WirePrice {
            resource,
            amount: 50,
        }),
    }
}

/// A registry whose mod declares one resource.
fn registry() -> EntityRegistry {
    let mut registry = EntityRegistry::new();
    let cash = ResourceDeclaration {
        name: "cash".into(),
        max: NumberOrIr::Literal(999.0),
        refill: None,
    };
    registry.set_resource_vocabulary(std::sync::Arc::new(ResourceVocabulary {
        resources: vec![cash],
    }));
    registry
}

#[test]
fn a_client_offers_what_its_host_chose_until_the_host_says_otherwise() {
    let mut host = Host::new(&[ITEM]);
    let (mut client, mut registry) = (ClientReplication::new(), registry());
    assert_eq!(client.press_choice(), PressChoice::default());

    apply(
        &mut client,
        &mut registry,
        &host.send(1, Some(priced(ITEM, 0))),
    );
    let item = client.entity_for_network_id(NetworkId(ITEM)).unwrap();
    let price = Some(Price {
        amount: 50,
        resource: 0,
    });
    let offered = Some(ItemChoice {
        item,
        trades: true,
        price,
    });
    let expected = PressChoice {
        by_use: offered,
        world_use: false,
        by_trade: offered,
    };
    assert_eq!(client.press_choice(), expected);

    apply(&mut client, &mut registry, &host.send(2, None));
    assert_eq!(client.press_choice(), PressChoice::default());
}

#[test]
fn an_item_this_client_does_not_have_is_not_offered() {
    let mut host = Host::new(&[ITEM]);
    let (mut client, mut registry) = (ClientReplication::new(), registry());
    apply(
        &mut client,
        &mut registry,
        &host.send(1, Some(priced(77, 0))),
    );
    assert_eq!(client.press_choice(), PressChoice::default());

    apply(
        &mut client,
        &mut registry,
        &host.send(2, Some(priced(ITEM, 0))),
    );
    assert!(client.press_choice().by_use.is_some());
    host.tick(&[]);
    apply(
        &mut client,
        &mut registry,
        &host.send(3, Some(priced(ITEM, 0))),
    );
    assert_eq!(client.press_choice(), PressChoice::default(), "just lost");
}

#[test]
fn a_price_in_a_resource_the_mod_does_not_have_refuses_the_whole_snapshot() {
    let mut host = Host::new(&[ITEM]);
    let (mut client, mut registry) = (ClientReplication::new(), registry());
    apply(
        &mut client,
        &mut registry,
        &host.send(1, Some(priced(ITEM, 1))),
    );
    assert_eq!(client.entity_for_network_id(NetworkId(PAWN)), None);
    assert_eq!(client.press_choice(), PressChoice::default());
}
