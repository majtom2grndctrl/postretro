//! `show`: everything a map says about one object.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::alignment::alignment;
use super::diff::textures::TextureSizes;
use super::{
    bounds_of, container_descriptor, direct_members, kind_name, link_of, regions_json, volume_of,
    warnings_json,
};
use crate::map::document::Entity;
use crate::map::index::Index;
use crate::map::index::number;
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::{Container, ObjectId, Owner};

fn keys(entity: &Entity) -> Json {
    Json::Object(
        entity
            .properties
            .iter()
            .map(|(key, value)| (key.clone(), Json::Str(value.clone())))
            .collect(),
    )
}

fn members(index: &Index<'_>, container: Container) -> Json {
    let (entities, brushes, groups) = direct_members(index, container);
    Fields::new()
        .with("entities", entities)
        .with("brushes", brushes)
        .with("groups", groups)
        .build()
}

/// The fields `show` prints for `object`, after `file`. `sizes` gives the
/// textures of the map's content tree; only a face reads them.
pub(crate) fn show<'s>(
    index: &Index<'_>,
    object: ObjectId,
    sizes: impl FnOnce() -> &'s TextureSizes,
) -> Fields {
    let view = &index.view;
    let descriptor = |object: ObjectId| Json::descriptor(index.descriptor(object));
    let mut fields = Fields::new()
        .with("descriptor", descriptor(object))
        .with("kind", kind_name(object));
    match object {
        ObjectId::Worldspawn => {
            let entity = view.worldspawn_entity().expect("worldspawn exists");
            fields.push("keys", keys(entity));
            let count = view
                .brushes
                .iter()
                .filter(|brush| brush.source.0 == view.worldspawn.unwrap_or(usize::MAX))
                .count();
            fields.push("brushes", count);
        }
        ObjectId::Entity(index_of) => {
            let entity = view.entity(index_of);
            let held = &view.entities[index_of];
            fields.push("classname", entity.classname());
            fields.push("keys", keys(entity));
            match held.origin {
                Some(origin) => fields.push("origin", Json::point(origin)),
                None => {
                    fields.push("bounds", Json::bounds(&held.bounds));
                    fields.push("volume", Json::measure(volume_of(index, object)));
                    let brushes: Vec<Json> = held
                        .brushes
                        .clone()
                        .map(|brush| descriptor(ObjectId::Brush(brush)))
                        .collect();
                    fields.push("brushes", Json::Array(brushes));
                }
            }
            fields.push("container", container_descriptor(index, held.container));
            fields.push("layer", layer(index, object));
            fields.push("link", link(index, object));
            fields.push("regions", regions_json(index, object));
            if let Some(region) = index.meta.region_for(object) {
                fields.push("locked", index.meta.regions[region].locked);
            }
        }
        ObjectId::Region(region) => {
            let held = &index.meta.regions[region];
            fields.push("name", held.name.clone());
            let entities: Vec<Json> = held
                .entities
                .iter()
                .map(|&entity| descriptor(ObjectId::Entity(entity)))
                .collect();
            fields.push("entities", Json::Array(entities));
            fields.push("bounds", Json::bounds(&held.bounds));
            fields.push("volume", Json::measure(volume_of(index, object)));
            fields.push("regions", regions_json(index, object));
            fields.push("locked", held.locked);
        }
        ObjectId::Brush(brush) => {
            let held = &view.brushes[brush];
            let owner = match held.owner {
                Owner::World => Json::descriptor("worldspawn"),
                Owner::Entity(entity) => descriptor(ObjectId::Entity(entity)),
            };
            fields.push("owner", owner);
            fields.push("bounds", Json::bounds(&held.bounds));
            fields.push(
                "volume",
                held.hull.as_ref().map(|hull| Json::measure(hull.volume)),
            );
            let faces: Vec<Json> = held
                .faces
                .clone()
                .map(|face| {
                    Fields::new()
                        .with("descriptor", descriptor(ObjectId::Face(face)))
                        .with("texture", index.face_texture(face))
                        .with("normal", number::normal(view.faces[face].normal()))
                        .build()
                })
                .collect();
            fields.push("faces", Json::Array(faces));
            fields.push("container", container_descriptor(index, held.container));
            fields.push("regions", regions_json(index, object));
        }
        ObjectId::Face(face) => {
            let held = &view.faces[face];
            let (entity, number) = view.brushes[held.brush].source;
            let line = &view.document.entities[entity].brushes[number].faces[held.line];
            fields.push("brush", descriptor(ObjectId::Brush(held.brush)));
            fields.push("normal", number::normal(held.normal()));
            fields.push("texture", index.face_texture(face));
            fields.push("surface", surface_text(line));
            fields.push("alignment", alignment(index, face, sizes()));
            if let Some(bounds) = bounds_of(index, object) {
                fields.push("bounds", Json::bounds(&bounds));
            }
            fields.push("regions", regions_json(index, object));
        }
        ObjectId::Group(group) => {
            let held = &view.groups[group];
            fields.push("name", held.name.as_str());
            fields.push("id", usize::try_from(held.id).unwrap_or(usize::MAX));
            fields.push("link_id", held.link_id.clone());
            fields.push("linked", held.linked);
            fields.push("members", members(index, Container::Group(group)));
            fields.push("bounds", held.bounds.as_ref().map(Json::bounds));
            fields.push("container", container_descriptor(index, held.parent));
        }
        ObjectId::Layer(layer) => {
            let held = &view.layers[layer];
            fields.push("name", held.name.as_str());
            fields.push(
                "id",
                held.id.map(|id| usize::try_from(id).unwrap_or(usize::MAX)),
            );
            fields.push("members", members(index, Container::Layer(layer)));
        }
    }
    fields.push("warnings", warnings_json(index));
    fields
}

fn layer(index: &Index<'_>, object: ObjectId) -> Json {
    index.layer_of(object).map_or(Json::Null, |layer| {
        Json::descriptor(index.descriptor(ObjectId::Layer(layer)))
    })
}

fn link(index: &Index<'_>, object: ObjectId) -> Json {
    match link_of(index, object) {
        Some((id, group)) => Fields::new()
            .with("id", id)
            .with(
                "instance",
                Json::descriptor(index.descriptor(ObjectId::Group(group))),
            )
            .build(),
        None => Json::Null,
    }
}

/// The text after a face line's three points: texture and alignment as
/// written.
fn surface_text(line: &crate::map::document::Face) -> String {
    let printed;
    let raw = match &line.source.text {
        Some(text) => text.trim(),
        None => {
            printed = crate::map::style::face_line(line, "\n");
            printed.trim()
        }
    };
    let mut rest = raw;
    for _ in 0..3 {
        if let Some(close) = rest.find(')') {
            rest = &rest[close + 1..];
        }
    }
    rest.trim().to_string()
}
