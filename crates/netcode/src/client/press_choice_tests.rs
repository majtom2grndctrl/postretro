use std::collections::HashMap;

use postretro_foundation::NumberOrIr;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_net::replication::{EntitySnapshot, ServerReplication};
use postretro_net::wire::{self, ComponentPayload, WireTransform};

use super::*;
use crate::client::NoPresentationBindings;
use crate::client::assist_facts_tests::components;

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
            ..EntitySnapshot::unowned(PAWN, components())
        };
        let items = items.iter().map(|&id| snapshot_of(id));
        self.0
            .ingest_tick([pawn].into_iter().chain(items).collect());
    }

    /// Tell `client` of `prompt`, and hear what it has now.
    fn tell(
        &mut self,
        client: &mut ClientReplication,
        registry: &mut EntityRegistry,
        tick: u32,
        prompt: Option<WireActionPrompt>,
    ) {
        let prompts: HashMap<u64, WireActionPrompt> =
            prompt.map(|prompt| (CLIENT, prompt)).into_iter().collect();
        self.0.ingest_action_prompts(prompts);
        let raw = self.0.encode_for_client(CLIENT, tick).unwrap();
        let snapshot = crate::decode_snapshot(&wire::encode(&raw)).expect("a valid snapshot");
        let outcome = client.apply_snapshot_with_presentation(
            registry,
            &snapshot,
            tick,
            1.0 / 60.0,
            &mut NoPresentationBindings,
            100.0,
        );
        if let Some(ack) = outcome.ack {
            self.0.apply_ack(
                CLIENT,
                ack.latest_snapshot_sequence,
                &ack.entity_baselines,
                &ack.despawn_tombstones,
            );
        }
    }
}

fn priced(item: u32, resource: &str) -> WireActionPrompt {
    let price = Some(WirePrice {
        resource: resource.into(),
        amount: 50,
    });
    WireActionPrompt {
        use_item: Some(item),
        use_trades: true,
        price: price.clone(),
        world_use: false,
        trade_item: Some(item),
        trade_price: price,
    }
}

/// A registry whose mod lists `resources`.
fn listing(resources: &[&str]) -> EntityRegistry {
    let mut registry = EntityRegistry::new();
    let resources = resources.iter().map(|&name| ResourceDeclaration {
        name: name.into(),
        max: NumberOrIr::Literal(999.0),
        refill: None,
    });
    registry.set_resource_vocabulary(std::sync::Arc::new(ResourceVocabulary {
        resources: resources.collect(),
    }));
    registry
}

fn registry() -> EntityRegistry {
    listing(&["cash"])
}

#[test]
fn a_client_offers_what_its_host_chose_until_the_host_says_otherwise() {
    let mut host = Host::new(&[ITEM]);
    let (mut client, mut registry) = (ClientReplication::new(), registry());
    assert_eq!(client.press_choice(&registry), PressChoice::default());

    host.tell(&mut client, &mut registry, 1, Some(priced(ITEM, "cash")));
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
    assert_eq!(client.press_choice(&registry), expected);

    host.tell(&mut client, &mut registry, 2, None);
    assert_eq!(client.press_choice(&registry), PressChoice::default());
}

#[test]
fn an_item_this_client_does_not_have_is_not_offered() {
    let mut host = Host::new(&[ITEM]);
    let (mut client, mut registry) = (ClientReplication::new(), registry());
    host.tell(&mut client, &mut registry, 1, Some(priced(77, "cash")));
    assert_eq!(client.press_choice(&registry), PressChoice::default());

    host.tell(&mut client, &mut registry, 2, Some(priced(ITEM, "cash")));
    assert!(client.press_choice(&registry).by_use.is_some());
    host.tick(&[]);
    host.tell(&mut client, &mut registry, 3, Some(priced(ITEM, "cash")));
    assert_eq!(
        client.press_choice(&registry),
        PressChoice::default(),
        "just lost"
    );
}

#[test]
fn a_price_is_in_the_resource_the_host_means_wherever_this_mod_lists_it() {
    for (listed, place) in [
        (&["cash", "shells"][..], Some(0)),
        (&["shells", "cash"][..], Some(1)),
        (&["shells"][..], None),
    ] {
        let mut host = Host::new(&[ITEM]);
        let (mut client, mut registry) = (ClientReplication::new(), listing(listed));
        host.tell(&mut client, &mut registry, 1, Some(priced(ITEM, "cash")));
        assert!(
            client.entity_for_network_id(NetworkId(PAWN)).is_some(),
            "the snapshot counts, whatever the price is in"
        );
        let offered = client.press_choice(&registry).by_use;
        let resource = offered.map(|choice| choice.price.expect("no free item").resource);
        assert_eq!(resource, place, "{listed:?}");
    }
}
