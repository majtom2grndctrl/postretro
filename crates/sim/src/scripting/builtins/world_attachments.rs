//! What an item shows while it lies in the world: taken away when it is picked
//! up and put back when it is dropped.
//! See: context/lib/entity_model.md §2 (Held ownership)

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::provenance::DescriptorComponentKind;
use postretro_entities::{DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor};

use super::MapEntity;
use super::data_archetype::{
    apply_emitter_kvp_overrides, apply_light_kvp_overrides, descriptor_light_component,
};

/// Leave nothing of `item` in the world for a player to see or touch.
pub(crate) fn remove_world_attachments(registry: &mut EntityRegistry, item: EntityId) {
    let _ = registry.remove_component::<TouchableComponent>(item);
    let _ = registry.remove_component::<MeshComponent>(item);
    let _ = registry.remove_component::<LightComponent>(item);
    let _ = registry.remove_component::<BillboardEmitterComponent>(item);
}

/// Put back the light and the emitter `descriptor` gives `item`, at `origin`
/// and as its own placement in the map tuned them.
pub(crate) fn restore_light_and_emitter(
    registry: &mut EntityRegistry,
    item: EntityId,
    descriptor: &EntityTypeDescriptor,
    origin: Vec3,
) {
    let placement = placement_overrides(registry, item, origin);
    if let Some(mut light) = descriptor.light.clone() {
        apply_light_kvp_overrides(&mut light, &placement);
        let _ = registry.set_component(item, descriptor_light_component(&light, origin));
    }
    if let Some(mut emitter) = descriptor.emitter.clone() {
        apply_emitter_kvp_overrides(&mut emitter, &placement);
        let _ = registry.set_component(item, emitter);
    }
}

/// The keys of the item's placement that landed on its light or its emitter.
fn placement_overrides(registry: &EntityRegistry, item: EntityId, origin: Vec3) -> MapEntity {
    let provenance = registry.get_component::<DescriptorProvenance>(item).ok();
    let landed = [
        DescriptorComponentKind::Light,
        DescriptorComponentKind::Emitter,
    ]
    .into_iter()
    .flat_map(|kind| provenance.iter().flat_map(move |it| it.overrides_for(kind)));
    MapEntity {
        map_ordinal: None,
        classname: provenance.map_or_else(String::new, |it| it.canonical_name.clone()),
        origin,
        angles: Vec3::ZERO,
        key_values: landed
            .filter_map(|field| {
                let key = field.key();
                let raw = registry.get_map_kvp(item, key).ok()??;
                Some((key.to_string(), raw))
            })
            .collect(),
        tags: Vec::new(),
    }
}
