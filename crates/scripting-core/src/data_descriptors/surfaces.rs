// `surfaces` manifest drain: both runtimes convert each surface handle to JSON
// and parse it here. Which texture a surface claims lives on `SurfaceRegistry`
// in foundation.
// See: context/lib/scripting.md §2 · context/lib/resource_management.md §3

use super::declaration_list::{
    ConvertedEntry, DeclarationList, EntryPath, convert_declaration_list_js,
    convert_declaration_list_lua, shape,
};
use super::impact_block::{IMPACT_KEY, impact_block_from_json};
use super::particles::list;
use super::*;
use serde_json::Value;

const SURFACES: DeclarationList = DeclarationList {
    field: "surfaces",
    entries: "surfaces",
};

const SURFACE_KIND: &str = "surface";

/// Drain `surfaces` from a QuickJS manifest object, by the rule of
/// [`drain_particles_js`].
pub fn drain_surfaces_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
    scope: &str,
) -> Result<SurfaceRegistry, DescriptorError> {
    let converted = convert_declaration_list_js(ctx, obj, SURFACES, scope)?;
    Ok(registry_from(scope, converted))
}

/// Drain `surfaces` from a Luau manifest table: the twin of
/// [`drain_surfaces_js`].
pub fn drain_surfaces_lua(table: &Table, scope: &str) -> Result<SurfaceRegistry, DescriptorError> {
    let converted = convert_declaration_list_lua(table, SURFACES, scope)?;
    Ok(registry_from(scope, converted))
}

fn registry_from(scope: &str, converted: Vec<ConvertedEntry>) -> SurfaceRegistry {
    SurfaceRegistry::from_declarations(
        scope,
        converted
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry.and_then(|entry| surface_from_json(index, &entry))),
    )
}

/// Parse one converted handle's shape:
/// `{ kind: "surface", name, textures, impact }`.
fn surface_from_json(index: usize, entry: &Value) -> Result<SurfaceDescriptor, DescriptorError> {
    let path = EntryPath::new(SURFACES.field, index);
    let entry = path.open(entry, "surface", &["kind", "name", "textures", IMPACT_KEY])?;
    if entry.get("kind").and_then(Value::as_str) != Some(SURFACE_KIND) {
        return Err(shape(format!(
            "`{}` must be \"{SURFACE_KIND}\", as `defineSurface` writes it",
            path.field("kind")
        )));
    }
    path.required(entry, "name")?;
    let textures = list(path.required(entry, "textures")?)
        .and_then(|textures| {
            textures
                .iter()
                .map(|texture| texture.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| {
            shape(format!(
                "`{}` must be a list of strings",
                path.field("textures")
            ))
        })?;
    Ok(SurfaceDescriptor {
        name: path.optional_string(entry, "name")?.unwrap_or_default(),
        textures,
        impact: impact_block_from_json(&path.field(IMPACT_KEY), path.required(entry, IMPACT_KEY)?)?,
    })
}
