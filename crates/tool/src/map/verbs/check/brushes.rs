//! `check`'s rules on brushes: each a closed solid, each drawn face's
//! texture found, and no light inside one.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::BTreeMap;
use std::path::Path;

use glam::DVec3;
use postretro_level_compiler::format::quake_map::light::is_light_classname;

use super::finding::{Findings, Rule};
use crate::map::carried_lights::carried_lights;
use crate::map::exact::{Solid, Unsound};
use crate::map::fgd::did_you_mean;
use crate::map::index::Index;
use crate::map::query::diff::textures::{Lookup, TextureSizes, is_built, textures_folder};
use crate::map::select::suggest::close_matches;
use crate::map::view::{ObjectId, Owner, View};

/// Entity classes whose brushes the build draws, beside the world's own and
/// its groups'. Any other class's brushes bound a region or are dropped.
const DRAWN: [&str; 5] = [
    "func_group",
    "light_area",
    "switch",
    "kinematic_mover",
    "fluid_volume",
];

/// Of those, the ones whose brushes are part of the world's solid.
const STATIC: [&str; 3] = ["func_group", "light_area", "switch"];

/// Lights drawn as the game runs, which the build keeps wherever they are.
const DYNAMIC_LIGHTS: [&str; 2] = ["light_dynamic", "light_dynamic_spot"];

/// How deep a light must lie to count as inside, in map units: the
/// compiler's slack, a millimetre. A light flush with a wall is no fault.
const DEPTH: f64 = 0.04;

/// Whether a brush is part of the world's solid.
pub(super) fn is_static(view: &View<'_>, brush: usize) -> bool {
    match view.brushes[brush].owner {
        Owner::World => true,
        Owner::Entity(entity) => STATIC.contains(&view.entity(entity).classname()),
    }
}

pub(super) fn solids(view: &View<'_>, findings: &mut Findings) {
    for (at, brush) in view.brushes.iter().enumerate() {
        // Exact arithmetic is slow, and a solid with a face on every line
        // needs none.
        if brush
            .hull
            .is_some_and(|hull| hull.faces.len() == brush.faces.len())
        {
            continue;
        }
        let (entity, held) = brush.source;
        let unsound = match Solid::of_brush(&view.document.entities[entity].brushes[held]) {
            Ok(_) => continue,
            Err(unsound) => unsound,
        };
        // A plane that adds no face leaves the solid the others bound.
        let spare = matches!(unsound, Unsound::Repeated { .. } | Unsound::NoFace { .. });
        if spare && brush.hull.is_some() {
            continue;
        }
        findings.add(
            Rule::NotSolid,
            ObjectId::Brush(at),
            format!(
                "the brush is no closed convex solid: {unsound}; remove it and make it again with \
                 `brush`"
            ),
        );
    }
}

pub(super) fn textures(index: &Index<'_>, file: &Path, findings: &mut Findings) {
    let view = &index.view;
    let drawn = |owner: Owner| match owner {
        Owner::World => true,
        Owner::Entity(entity) => DRAWN.contains(&view.entity(entity).classname()),
    };
    let mut faces: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for brush in view.brushes.iter().filter(|brush| drawn(brush.owner)) {
        for face in brush.faces.clone() {
            faces
                .entry(index.face_texture(face))
                .or_default()
                .push(face);
        }
    }
    if faces.is_empty() {
        return;
    }
    let folder = textures_folder(file);
    if !folder.is_dir() {
        findings.push(
            Rule::MissingTexture,
            Vec::new(),
            faces.len(),
            format!(
                "the map's textures folder, {}, does not exist, so no texture is found; the map \
                 belongs in `maps/` beside it",
                folder.display()
            ),
            None,
        );
        return;
    }
    let sizes = TextureSizes::for_map(file);
    for (texture, faces) in faces {
        let message = match sizes.built(texture) {
            Lookup::Found(_) => continue,
            Lookup::Missing => match sizes.at_any_depth(texture) {
                Some(path) => format!(
                    "the build finds no texture `{texture}`: it reads \
                     `textures/<folder>/<name>.png`, one folder deep; move {} there and \
                     `rename-texture`",
                    path.display()
                ),
                None => {
                    let usable = |name: &&str| is_built(name) && sizes.knows(name);
                    let close = close_matches(texture, sizes.names().filter(usable));
                    let mend = did_you_mean(&close)
                        .unwrap_or_else(|| "retexture these faces, or add the file".to_string());
                    format!(
                        "texture `{texture}` has no PNG under {}; {mend}",
                        folder.display()
                    )
                }
            },
            Lookup::Unreadable(path) => format!(
                "texture `{texture}`: {} cannot be read as a PNG",
                path.display()
            ),
        };
        for object in whole_brushes(view, &faces) {
            findings.add(Rule::MissingTexture, object, message.clone());
        }
    }
}

/// `faces`, in view order, with a brush standing for its faces where all of
/// them are there.
fn whole_brushes(view: &View<'_>, faces: &[usize]) -> Vec<ObjectId> {
    faces
        .chunk_by(|a, b| view.faces[*a].brush == view.faces[*b].brush)
        .flat_map(|held| {
            let brush = view.faces[held[0]].brush;
            if held.len() == view.brushes[brush].faces.len() {
                vec![ObjectId::Brush(brush)]
            } else {
                held.iter().map(|&face| ObjectId::Face(face)).collect()
            }
        })
        .collect()
}

/// Point and spot lights inside the world's solid. A light a mover carries
/// may start in a recess, and a sun has no place.
pub(super) fn buried_lights(index: &Index<'_>, findings: &mut Findings) {
    let view = &index.view;
    let mut lights: Vec<(usize, DVec3)> = carried_lights(view)
        .into_iter()
        .filter(|(light, ride)| {
            let class = view.entity(*light).classname();
            ride.is_err() && is_light_classname(class) && class != "light_sun"
        })
        .filter_map(|(light, _)| Some((light, view.entities[light].origin?)))
        .filter(|(_, at)| at.is_finite())
        .collect();
    lights.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
    let mut buried: BTreeMap<usize, usize> = BTreeMap::new();
    for (at, brush) in view.brushes.iter().enumerate() {
        let Some(hull) = brush.hull.filter(|_| is_static(view, at)) else {
            continue;
        };
        let from = lights.partition_point(|(_, light)| light.x < brush.bounds.min.x);
        let across = lights[from..]
            .iter()
            .take_while(|(_, light)| light.x <= brush.bounds.max.x);
        for &(light, point) in across {
            let inside = hull
                .faces
                .iter()
                .all(|face| face.plane.offset(point) < -DEPTH);
            if inside {
                buried.entry(light).or_insert(at);
            }
        }
    }
    for (light, brush) in buried {
        let effect = if DYNAMIC_LIGHTS.contains(&view.entity(light).classname()) {
            "it shines through the brush and casts no shadow"
        } else {
            "the build drops it and it lights nothing"
        };
        findings.add(
            Rule::BuriedLight,
            ObjectId::Entity(light),
            format!(
                "the light lies inside {}, so {effect}; `move` it into the open",
                index.shell_descriptor(ObjectId::Brush(brush))
            ),
        );
    }
}
