//! The external project `sdk-check` builds, made the way the bundle's own docs
//! tell a game developer to make one.
//!
//! Each step names the doc section it follows, so a doc change that breaks a
//! step points at the paragraph to re-read. The one step no doc covers is the
//! fixture level: the starter declares none, and `dist` refuses a mod that
//! ships no level.
//!
//! See: docs/external-projects.md · docs/distribution.md

use std::fs;
use std::path::Path;

use super::copy_tree;

/// The marker `docs/external-projects.md` §Laying out the project shows,
/// verbatim.
pub(super) const MARKER: &str = "[package]\nname = \"my-game\"\nmod = \"base\"\n";
pub(super) const PACKAGE: &str = "my-game";
pub(super) const MOD: &str = "base";

/// The fixture level's stem: `maps/<stem>.map` in, `maps/<stem>.prl` shipped.
pub(super) const LEVEL: &str = "sdk-check";

const FIXTURE_MAP: &str = include_str!("../../fixtures/sdk-check/sdk-check.map");
const FIXTURE_TEXTURE: &[u8] = include_bytes!("../../fixtures/sdk-check/sdk_check_grey.png");
/// Where the map's faces look for their one texture, under the mod root.
const FIXTURE_TEXTURE_PATH: &str = "textures/sdk-check/sdk_check_grey.png";

/// Create `project_root` as a game project against the install at `bundle`.
pub(super) fn create(bundle: &Path, project_root: &Path) -> Result<(), String> {
    let mod_root = project_root.join("content").join(MOD);

    // §Laying out the project: the marker.
    fs::create_dir_all(project_root)
        .map_err(|error| format!("create project {}: {error}", project_root.display()))?;
    write(&project_root.join("postretro.toml"), MARKER.as_bytes())?;

    // §Starting the mod: copy the starter template to `content/base/`.
    let starter = bundle.join("sdk/templates/starter");
    if !starter.is_dir() {
        return Err(format!(
            "docs/external-projects.md §Starting the mod: the bundle has no {}",
            starter.display()
        ));
    }
    copy_tree(&starter, &mod_root)?;

    // §Editor setup for TypeScript: copy the tsconfig as it is. Its paths name
    // the project's own copy of the types, which `postretro run` writes.
    let tsconfig = bundle.join("sdk/templates/tsconfig.json");
    let template =
        fs::read(&tsconfig).map_err(|error| format!("read {}: {error}", tsconfig.display()))?;
    write(&mod_root.join("tsconfig.json"), &template)?;

    // The fixture level: a source map and its one texture, plus the catalog
    // entry that makes `dist` ship it (docs/distribution.md §Choose the levels
    // and bake recipes).
    write(
        &mod_root.join("maps").join(format!("{LEVEL}.map")),
        FIXTURE_MAP.as_bytes(),
    )?;
    write(&mod_root.join(FIXTURE_TEXTURE_PATH), FIXTURE_TEXTURE)?;
    let entry = mod_root.join("start-script.ts");
    let script = fs::read_to_string(&entry)
        .map_err(|error| format!("read the starter's {}: {error}", entry.display()))?;
    write(&entry, add_catalog_entry(&script)?.as_bytes())?;

    Ok(())
}

/// After `bin/postretro types`, every module id the mod's `tsconfig.json`
/// maps must resolve to a declaration file, as an editor resolves it: relative
/// to the mod root.
pub(super) fn check_editor_types(project_root: &Path) -> Result<(), String> {
    let mod_root = project_root.join("content").join(MOD);
    let tsconfig = mod_root.join("tsconfig.json");
    let config: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&tsconfig)
            .map_err(|error| format!("read {}: {error}", tsconfig.display()))?,
    )
    .map_err(|error| format!("parse {}: {error}", tsconfig.display()))?;
    let paths = config["compilerOptions"]["paths"]
        .as_object()
        .filter(|paths| !paths.is_empty())
        .ok_or_else(|| format!("{} maps no module ids", tsconfig.display()))?;
    for (id, targets) in paths {
        for target in targets.as_array().into_iter().flatten() {
            let target = target
                .as_str()
                .ok_or_else(|| format!("{}: `{id}` maps a non-string", tsconfig.display()))?;
            let declarations = mod_root.join(target);
            if !declarations.is_file() {
                return Err(format!(
                    "docs/external-projects.md §Editor setup: after `postretro types`, \
                     `{id}` in {} names {}, which does not exist",
                    tsconfig.display(),
                    declarations.display()
                ));
            }
        }
    }
    Ok(())
}

/// Add a one-level `maps` catalog to the starter's `defineMod({ ... })`.
///
/// The catalog `path` is a `maps/<name>.prl` literal because the shipped level
/// set is exactly those literals in the emitted script (`build_pipeline.md`
/// §Shipped level set).
fn add_catalog_entry(script: &str) -> Result<String, String> {
    if script.contains("maps:") {
        return Err("the starter already declares a maps catalog; sdk-check expects none".into());
    }
    let close = script
        .rfind("});")
        .ok_or("the starter's entry script has no closing `});` for defineMod")?;
    let catalog = format!(
        "  maps: [\n    {{ id: \"{LEVEL}\", path: \"maps/{LEVEL}.prl\", name: \"SDK check\" }},\n  ],\n"
    );
    Ok(format!("{}{catalog}{}", &script[..close], &script[close..]))
}

fn write(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    fs::write(path, contents).map_err(|error| format!("write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_root;

    fn read(relative: &str) -> String {
        let root = workspace_root().expect("workspace root");
        fs::read_to_string(root.join(relative)).expect(relative)
    }

    /// The real template resolves once the tool's copy is in place, and not
    /// before.
    #[test]
    fn editor_types_resolve_only_once_the_project_copy_exists() {
        let project = std::env::temp_dir().join(format!(
            "postretro-sdk-check-editor-types-{}",
            std::process::id()
        ));
        let mod_root = project.join("content").join(MOD);
        fs::create_dir_all(&mod_root).unwrap();
        fs::write(
            mod_root.join("tsconfig.json"),
            read("sdk/templates/tsconfig.json"),
        )
        .unwrap();
        assert!(check_editor_types(&project).is_err());

        let types = project.join(".postretro/types");
        fs::create_dir_all(&types).unwrap();
        fs::write(types.join("postretro.d.ts"), "// declarations").unwrap();
        assert_eq!(check_editor_types(&project), Ok(()));
        let _ = fs::remove_dir_all(&project);
    }

    /// Drift guard against the real template: the catalog lands inside
    /// `defineMod({ ... })` as the `maps/<name>.prl` literal `dist` scans for.
    #[test]
    fn the_catalog_lands_inside_the_starters_define_mod() {
        let edited = add_catalog_entry(&read("sdk/templates/starter/start-script.ts"))
            .expect("the starter takes a catalog");
        let define = edited.find("defineMod({").expect("defineMod call");
        let literal = edited
            .find("\"maps/sdk-check.prl\"")
            .expect("catalog literal");
        let close = edited.rfind("});").expect("closing call");
        assert!(define < literal && literal < close, "{edited}");
    }

    #[test]
    fn a_starter_that_already_declares_maps_is_refused() {
        let script = "export default defineMod({\n  maps: [],\n});\n";
        assert!(add_catalog_entry(script).is_err());
    }

    /// The marker is the doc's own example, so the doc and the check cannot
    /// drift apart silently.
    #[test]
    fn the_marker_is_the_one_the_external_projects_doc_shows() {
        assert!(
            read("docs/external-projects.md").contains(&format!("```toml\n{MARKER}```")),
            "docs/external-projects.md no longer shows this marker"
        );
    }
}
