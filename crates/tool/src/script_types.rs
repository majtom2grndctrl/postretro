//! The project's own copy of the engine's script type declarations.
//!
//! An editor reads the declarations through the mod root's `tsconfig.json`,
//! whose `paths` point at `<project>/.postretro/types/`. `run` refreshes that
//! folder from the install's `sdk/types/` on every launch, so one template
//! works in an SDK bundle, the engine checkout and a project in its own
//! repository, and installing a newer bundle updates the types on the next
//! run. The declarations describe the engine, not the game: every project on
//! one install gets the same files.
//!
//! See: context/lib/build_pipeline.md §Authoring launch · context/lib/scripting.md §7

use std::fs;
use std::path::Path;

/// The tool-owned folder at the project root.
pub(crate) const TOOL_DIR: &str = ".postretro";

/// The folder holding the declarations, relative to the project root.
pub(crate) const TYPES_DIR: &str = ".postretro/types";

/// Where the install keeps the declarations, relative to the install root.
const INSTALL_TYPES_DIR: &str = "sdk/types";

/// The declaration files copied: TypeScript and Luau.
const DECLARATIONS: [&str; 2] = ["postretro.d.ts", "postretro.d.luau"];

/// Keeps the folder out of git with no step on the author's side.
const SELF_IGNORE: &str = "# Written by `postretro run`; regenerated on every launch.\n*\n";

/// Copy the install's declarations into the project's [`TYPES_DIR`].
///
/// A file whose contents already match is left untouched, so an editor's
/// TypeScript server sees no change on a launch that changed nothing.
pub(crate) fn refresh(install_root: &Path, project_root: &Path) -> Result<(), String> {
    let source = install_root.join(INSTALL_TYPES_DIR);
    let destination = project_root.join(TYPES_DIR);
    fs::create_dir_all(&destination)
        .map_err(|error| format!("create {}: {error}", destination.display()))?;
    write_if_changed(
        &project_root.join(TOOL_DIR).join(".gitignore"),
        SELF_IGNORE.as_bytes(),
    )?;
    for name in DECLARATIONS {
        let from = source.join(name);
        let contents =
            fs::read(&from).map_err(|error| format!("read {}: {error}", from.display()))?;
        write_if_changed(&destination.join(name), &contents)?;
    }
    Ok(())
}

fn write_if_changed(path: &Path, contents: &[u8]) -> Result<(), String> {
    if fs::read(path).is_ok_and(|existing| existing == contents) {
        return Ok(());
    }
    fs::write(path, contents).map_err(|error| format!("write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "postretro-script-types-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn install_with_types(label: &str, ts: &str) -> PathBuf {
        let install = temp_dir(label);
        let types = install.join(INSTALL_TYPES_DIR);
        fs::create_dir_all(&types).unwrap();
        fs::write(types.join("postretro.d.ts"), ts).unwrap();
        fs::write(types.join("postretro.d.luau"), "-- luau").unwrap();
        install
    }

    #[test]
    fn the_install_declarations_land_in_the_project_folder_and_git_ignores_it() {
        let install = install_with_types("install", "// v1");
        let project = temp_dir("project");

        refresh(&install, &project).expect("refresh");
        let types = project.join(TYPES_DIR);
        assert_eq!(
            fs::read_to_string(types.join("postretro.d.ts")).unwrap(),
            "// v1"
        );
        assert_eq!(
            fs::read_to_string(types.join("postretro.d.luau")).unwrap(),
            "-- luau"
        );
        let ignore = fs::read_to_string(project.join(TOOL_DIR).join(".gitignore")).unwrap();
        assert!(ignore.lines().any(|line| line == "*"), "{ignore}");

        // A newer install replaces the copy on the next run.
        fs::write(
            install.join(INSTALL_TYPES_DIR).join("postretro.d.ts"),
            "// v2",
        )
        .unwrap();
        refresh(&install, &project).expect("refresh again");
        assert_eq!(
            fs::read_to_string(types.join("postretro.d.ts")).unwrap(),
            "// v2"
        );

        let _ = fs::remove_dir_all(&install);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn an_install_without_declarations_is_an_error_naming_the_file() {
        let install = temp_dir("bare-install");
        let project = temp_dir("bare-project");
        let error = refresh(&install, &project).expect_err("no sdk/types");
        assert!(error.contains("postretro.d.ts"), "{error}");
        let _ = fs::remove_dir_all(&install);
        let _ = fs::remove_dir_all(&project);
    }

    /// The template every mod root copies points where `refresh` writes, from
    /// `content/<mod>/`. Read at run time: the tool bakes no path in.
    #[test]
    fn the_tsconfig_template_points_at_the_project_types() {
        let workspace = PathBuf::from(
            std::env::var("CARGO_MANIFEST_DIR")
                .expect("cargo sets CARGO_MANIFEST_DIR for its own test runs"),
        )
        .join("../..");
        let template: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(workspace.join(crate::sdk_dist::TSCONFIG_TEMPLATE))
                .expect("read the template"),
        )
        .expect("the template is JSON");
        let expected = format!("../../{TYPES_DIR}/postretro.d.ts");
        let paths = template["compilerOptions"]["paths"]
            .as_object()
            .expect("the template maps module ids");
        assert!(!paths.is_empty());
        for (id, targets) in paths {
            assert_eq!(targets, &serde_json::json!([expected]), "{id}");
        }
    }
}
