// The fixture's target as a body every peer can name: a host descriptor entity
// that replicates, and that the host can remove.
// See: context/lib/networking.md

use std::sync::Arc;

use postretro_entities::presentation_overrides::PresentationOverrides;
use postretro_foundation::defense::{DamageTypeDeclaration, DefenseVocabulary};

use super::*;

/// What the host keeps beside the replicable set.
#[derive(Default)]
pub(super) struct Replicated {
    tracked: HashSet<EntityId>,
    overrides: PresentationOverrides,
}

impl Fixture {
    /// Make the target a placed `name`, and replicate it from the next tick.
    /// The shooter's own copy of it is the one it already aims at.
    pub(super) fn replicate_target(&mut self, name: &str) {
        self.host
            .borrow_mut()
            .set_component(
                self.host_actors.target,
                DescriptorProvenance {
                    canonical_name: name.into(),
                    owned_components: BTreeSet::from([DescriptorComponentKind::Health]),
                    map_overrides: BTreeSet::new(),
                    spawn_path: DescriptorSpawnPath::MapPlacement,
                },
            )
            .unwrap();
        let endpoint = &mut self.receive.as_mut().unwrap().endpoint;
        let netcode::NetEndpoint::Client { replication, .. } = endpoint else {
            unreachable!("the receive endpoint is a client");
        };
        replication.map_remote_entity_for_test(
            self.target_network,
            self.local_actors.target,
            &format!("descriptor:{name}"),
        );
        self.struck = Some(Replicated::default());
    }

    /// Leave the host's target `health` to lose.
    pub(super) fn weaken_target(&mut self, health: f32) {
        let mut registry = self.host.borrow_mut();
        let target = self.host_actors.target;
        let mut weakened = registry
            .get_component::<HealthComponent>(target)
            .unwrap()
            .clone();
        weakened.current = health;
        registry.set_component(target, weakened).unwrap();
    }

    /// Take the target out of the host's world. Its peers learn on their links.
    pub(super) fn remove_target(&mut self) {
        let mut registry = self.host.borrow_mut();
        registry.despawn(self.host_actors.target).unwrap();
    }

    /// The host's end-of-tick membership sweep, once the target replicates.
    pub(super) fn sweep_replicated_target(&mut self) {
        let (Some(struck), Some(receive)) = (self.struck.as_mut(), self.receive.as_mut()) else {
            return;
        };
        netcode::host_register_descriptor_entities(
            &self.host.borrow(),
            &mut self.allocator,
            &mut receive.set,
            &mut struck.tracked,
            &mut struck.overrides,
        );
    }

    /// Declare `names` as damage types on the host and on the shooter.
    pub(super) fn declare_damage_types(&mut self, names: &[&str]) {
        self.declare_damage_types_by_default(names, None);
    }

    /// [`Self::declare_damage_types`], a producer that names none dealing the
    /// one at `default`.
    pub(super) fn declare_damage_types_by_default(
        &mut self,
        names: &[&str],
        default: Option<usize>,
    ) {
        let vocabulary = Arc::new(DefenseVocabulary {
            default_damage_type: default,
            damage_types: names
                .iter()
                .map(|name| DamageTypeDeclaration {
                    name: (*name).into(),
                    matrix: Default::default(),
                })
                .collect(),
            ..Default::default()
        });
        for registry in [&self.host, &self.local] {
            registry
                .borrow_mut()
                .set_defense_vocabulary(Arc::clone(&vocabulary));
        }
    }
}
