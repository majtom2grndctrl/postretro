//! The external project `sdk-check` builds, made the way the bundle's own docs
//! tell a game developer to make one.
//!
//! Each step names the doc section it follows, so a doc change that breaks a
//! step points at the paragraph to re-read. The one step no doc covers is the
//! fixture level and its player: the starter declares neither, `dist` refuses a
//! mod that ships no level, and a `player_spawn` spawns nothing until the mod
//! declares a `player` entity with movement.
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

/// The coding-agent guide the starter carries and a project keeps at its root:
/// the tool's `STARTER_AGENTS_FILE`, pinned by a test below.
pub(super) const AGENTS_FILE: &str = "AGENTS.md";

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
    // The same section: copy the agent guide to the project root.
    let agents_template = bundle.join("sdk/templates").join(AGENTS_FILE);
    let agents = project_root.join(AGENTS_FILE);
    fs::copy(&agents_template, &agents).map_err(|error| {
        format!(
            "docs/external-projects.md §Starting the mod: copy {} to {}: {error}",
            agents_template.display(),
            agents.display()
        )
    })?;

    // §Editor setup for TypeScript: copy the tsconfig as it is. Its paths name
    // the project's own copy of the types, which `postretro run` writes.
    let tsconfig = bundle.join("sdk/templates/tsconfig.json");
    let template =
        fs::read(&tsconfig).map_err(|error| format!("read {}: {error}", tsconfig.display()))?;
    write(&mod_root.join("tsconfig.json"), &template)?;

    // The fixture level: a source map and its one texture, plus the catalog
    // entry that makes `dist` ship it (docs/distribution.md §Choose the levels
    // and bake recipes) and the player its `player_spawn` places.
    write(
        &mod_root.join("maps").join(format!("{LEVEL}.map")),
        FIXTURE_MAP.as_bytes(),
    )?;
    write(&mod_root.join(FIXTURE_TEXTURE_PATH), FIXTURE_TEXTURE)?;
    let entry = mod_root.join("start-script.ts");
    let script = fs::read_to_string(&entry)
        .map_err(|error| format!("read the starter's {}: {error}", entry.display()))?;
    write(&entry, add_fixture_declarations(&script)?.as_bytes())?;

    Ok(())
}

/// The agent guide sits at the root of both projects a bundle holder has: the
/// bundle's own starter and the external project.
pub(super) fn check_agent_guides(bundle: &Path, project_root: &Path) -> Result<(), String> {
    for root in [bundle, project_root] {
        let guide = root.join(AGENTS_FILE);
        if !guide.is_file() {
            return Err(format!(
                "the project at {} has no {AGENTS_FILE} at its root",
                root.display()
            ));
        }
    }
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

/// The starter's one import, which the fixture widens to `defineEntity`.
const STARTER_IMPORT: &str = "import { defineMod } from \"postretro\";";

/// The fixture's player: the smallest `player` entity whose pawn spawns, so a
/// headless run has one to report. Mod-init refuses a `movement` component
/// missing `capsule`, `ground` or `air`; the capsule stands its centre
/// `halfHeight + radius` (1 m) above the floor.
const FIXTURE_PLAYER: &str = "  entities: [
    defineEntity({
      canonicalName: \"player\",
      components: {
        movement: {
          capsule: { radius: 0.2, halfHeight: 0.8, eyeHeight: 0.5 },
          ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 15, stepHeight: 0.5, maxSlope: 45 },
          air: { forwardSteer: 0.5, accel: 10, maxControlSpeed: 2, bunnyHop: false, jumps: 0, jumpVelocity: 6.86, jumpCeiling: 0 },
          fall: { terminalVelocity: 40 },
        },
      },
    }),
  ],
";

/// The height of the fixture player's capsule centre above the floor it
/// stands on: `halfHeight + radius` in [`FIXTURE_PLAYER`].
pub(super) const PLAYER_STANDING_CENTRE: f64 = 1.0;

/// Add a one-level `maps` catalog and the fixture player to the starter's
/// `defineMod({ ... })`.
///
/// The catalog `path` is a `maps/<name>.prl` literal because the shipped level
/// set is exactly those literals in the emitted script (`build_pipeline.md`
/// §Shipped level set).
fn add_fixture_declarations(script: &str) -> Result<String, String> {
    if script.contains("maps:") || script.contains("entities:") {
        return Err(
            "the starter already declares a maps catalog or entities; sdk-check expects neither"
                .into(),
        );
    }
    if !script.contains(STARTER_IMPORT) {
        return Err(format!(
            "the starter's entry script no longer imports exactly `{STARTER_IMPORT}`"
        ));
    }
    let script = script.replacen(
        STARTER_IMPORT,
        "import { defineEntity, defineMod } from \"postretro\";",
        1,
    );
    let close = script
        .rfind("});")
        .ok_or("the starter's entry script has no closing `});` for defineMod")?;
    let catalog = format!(
        "  maps: [\n    {{ id: \"{LEVEL}\", path: \"maps/{LEVEL}.prl\", name: \"SDK check\" }},\n  ],\n"
    );
    Ok(format!(
        "{}{catalog}{FIXTURE_PLAYER}{}",
        &script[..close],
        &script[close..]
    ))
}

pub(super) fn write(path: &Path, contents: &[u8]) -> Result<(), String> {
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
        let edited = add_fixture_declarations(&read("sdk/templates/starter/start-script.ts"))
            .expect("the starter takes a catalog");
        let define = edited.find("defineMod({").expect("defineMod call");
        let literal = edited
            .find("\"maps/sdk-check.prl\"")
            .expect("catalog literal");
        let close = edited.rfind("});").expect("closing call");
        assert!(define < literal && literal < close, "{edited}");
    }

    /// The player lands inside the same call, and the import names
    /// `defineEntity` for it.
    #[test]
    fn the_player_lands_inside_the_starters_define_mod() {
        let edited = add_fixture_declarations(&read("sdk/templates/starter/start-script.ts"))
            .expect("the starter takes a player");
        assert!(edited.contains("import { defineEntity, defineMod } from \"postretro\";"));
        let define = edited.find("defineMod({").expect("defineMod call");
        let player = edited.find("canonicalName: \"player\"").expect("player");
        let close = edited.rfind("});").expect("closing call");
        assert!(define < player && player < close, "{edited}");
    }

    #[test]
    fn a_starter_that_already_declares_maps_or_entities_is_refused() {
        let import = STARTER_IMPORT;
        for field in ["maps: []", "entities: []"] {
            let script = format!("{import}\nexport default defineMod({{\n  {field},\n}});\n");
            assert!(add_fixture_declarations(&script).is_err(), "{field}");
        }
    }

    /// The doc tells a developer to move the agent guide, and the constant is
    /// the file the tool's bundle moves.
    #[test]
    fn the_agent_guide_is_the_one_the_doc_and_the_tool_move() {
        assert!(
            read("docs/external-projects.md").contains(&format!("`sdk/templates/{AGENTS_FILE}`")),
            "docs/external-projects.md no longer says where {AGENTS_FILE} goes"
        );
        assert!(read("crates/tool/src/sdk_dist/mod.rs").contains(&format!(
            "pub(crate) const STARTER_AGENTS_FILE: &str = \"{AGENTS_FILE}\";"
        )));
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
