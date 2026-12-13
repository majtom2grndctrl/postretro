//! Stage 5 for the SDK bundle: the tree, the binaries, and the completion sweep.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging (§SDK bundle)

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::binaries::binary_name;
use crate::dist::payload::{is_junk_name, replace_payload_root};
use crate::dist::resolve::guard_payload_root;
use crate::project::MARKER_FILE;

use super::copy::{BundleFilter, copy_bundle_tree, is_tagged_cache_dir};
use super::readme::{render_bundle_manifest, render_readme};
use super::{
    AGENTS_TEMPLATE, BIN_DIR, SDK_BUNDLE_NAME, STARTER_AGENTS_FILE, STARTER_MOD, STARTER_TEMPLATE,
    TSCONFIG_TEMPLATE,
};
use crate::binaries::{ENGINE_STEM, RELEASE_ENGINE_STEM, TOOL_STEM};

/// The binaries a bundle ships. Each is built elsewhere and named by a flag.
pub(super) struct BundleBinaries {
    /// Debug, with `dev-tools`, `observability`, `observe-live` and `capture`:
    /// the engine every authoring run launches.
    pub(super) authoring_engine: PathBuf,
    /// Optimized, default features: the engine `bin/postretro dist` copies
    /// into every player payload built with this bundle.
    pub(super) release_engine: PathBuf,
    pub(super) prl_build: PathBuf,
    pub(super) scripts_build: PathBuf,
    pub(super) mint_identity: PathBuf,
    pub(super) tool: PathBuf,
}

pub(super) struct BundleTarget<'a> {
    /// The project whose `dist/` the bundle is written under. Assembly uses it
    /// only as the containment anchor; no project content enters a bundle.
    pub(super) project_root: &'a Path,
    pub(super) output_root: &'a Path,
    pub(super) bundle_root: &'a Path,
    /// Where the engine-owned trees and the starter come from — never the
    /// project.
    pub(super) install_root: &'a Path,
}

/// The starter mod's root inside the bundle: `content/<STARTER_MOD>`.
fn starter_mod_root(bundle_root: &Path) -> PathBuf {
    bundle_root.join("content").join(STARTER_MOD)
}

pub(super) fn assemble_bundle(
    target: &BundleTarget<'_>,
    binaries: &BundleBinaries,
    starter_script: &Path,
) -> Result<(), String> {
    println!("Stage 5: assemble the SDK bundle tree");
    guard_payload_root(target.bundle_root, target.project_root)
        .map_err(|error| format!("sdk-dist stage 5: {error}"))?;
    // Resolved before the delete below. Each is one filesystem check, and a
    // wrong or missing install root would otherwise cost the previous good
    // bundle before anything diagnosed it.
    let trees: Vec<(&str, PathBuf)> = crate::engine_trees::BUNDLE_TREES
        .iter()
        .map(|name| {
            crate::engine_trees::resolve(target.install_root, name).map(|tree| (*name, tree))
        })
        .collect::<Result<_, _>>()?;
    let starter = crate::engine_trees::resolve(target.install_root, STARTER_TEMPLATE)?;
    let tsconfig = target.install_root.join(TSCONFIG_TEMPLATE);
    let agents_template = target.install_root.join(AGENTS_TEMPLATE);
    if !tsconfig.is_file() {
        return Err(format!(
            "sdk-dist stage 5: engine-owned template {} not found",
            tsconfig.display()
        ));
    }

    // Built before the delete, like the checks above. One listing covers every
    // tree and the starter, which lives under `sdk/`.
    let filter = BundleFilter::for_install(target.install_root, &crate::engine_trees::BUNDLE_TREES);

    // The bundle bakes no levels, so the completion marker lists none: its
    // status line alone records that assembly has not finished.
    replace_payload_root(target.output_root, target.bundle_root, SDK_BUNDLE_NAME, &[])?;

    install_binaries(target.bundle_root, binaries)?;

    // These trees ship as the working tree holds them, minus caches, junk and
    // git-ignored paths (`copy.rs`): they are not mod source, so no stale-output
    // drop. All four are engine-owned, so all four come from the install
    // and never from the project — a developer's content repository carries none
    // of them, and a project that happens to have a directory of the same name
    // does not get to stand in for the engine's.
    for (name, tree) in &trees {
        let copied = copy_bundle_tree(tree, &target.bundle_root.join(name), &filter, false)?;
        println!("  copied {copied} files from {name}/ ({})", tree.display());
    }

    // The starter mod: the template's sources, the engine's editor config, the
    // freshly emitted entry script, and an empty `maps/` for the first level.
    // A stale `.js` committed beside the template is dropped in favour of the
    // one stage 2 just compiled.
    let mod_root = starter_mod_root(target.bundle_root);
    let copied = copy_bundle_tree(&starter, &mod_root, &filter, true)?;
    println!(
        "  copied {copied} starter files into content/{STARTER_MOD} ({})",
        starter.display()
    );
    for (source, name) in [
        (tsconfig.as_path(), "tsconfig.json"),
        (starter_script, "start-script.js"),
    ] {
        let destination = mod_root.join(name);
        fs::copy(source, &destination).map_err(|error| {
            format!(
                "sdk-dist stage 5: install {} as {}: {error}",
                source.display(),
                destination.display()
            )
        })?;
    }
    // The agent guide is the project's, not the mod's: it sits beside the
    // marker, where a coding agent started at the project root looks for it.
    let agents_at_root = target.bundle_root.join(STARTER_AGENTS_FILE);
    fs::copy(&agents_template, &agents_at_root).map_err(|error| {
        format!(
            "sdk-dist stage 5: install {} as {}: {error}",
            agents_template.display(),
            agents_at_root.display()
        )
    })?;
    let maps = mod_root.join("maps");
    fs::create_dir_all(&maps).map_err(|error| {
        format!(
            "sdk-dist stage 5: create starter maps directory {}: {error}",
            maps.display()
        )
    })?;

    write_bundle_file(target.bundle_root, MARKER_FILE, &render_bundle_manifest()?)?;
    write_bundle_file(target.bundle_root, "README.md", &render_readme())?;

    // The bundle root is the starter's project, so its editor types are filled
    // in now, from the `sdk/` just copied: a freshly unpacked bundle resolves
    // `content/base/tsconfig.json` before its first `bin/postretro run`.
    crate::script_types::refresh(target.bundle_root, target.bundle_root)
        .map_err(|error| format!("sdk-dist stage 5: {error}"))?;
    Ok(())
}

/// Copy the bundle's binaries into `bin/`, where the tool's own sibling search
/// looks. The debug engine's TS auto-compile and hot reload find
/// `scripts-build` beside the engine's own executable
/// (`crates/scripting-core/src/watcher.rs`), which `bin/` also satisfies.
fn install_binaries(bundle_root: &Path, binaries: &BundleBinaries) -> Result<(), String> {
    let bin_dir = bundle_root.join(BIN_DIR);
    fs::create_dir_all(&bin_dir).map_err(|error| {
        format!(
            "sdk-dist stage 5: create bin directory {}: {error}",
            bin_dir.display()
        )
    })?;
    for (source, stem) in [
        (&binaries.authoring_engine, ENGINE_STEM),
        (&binaries.release_engine, RELEASE_ENGINE_STEM),
        (&binaries.prl_build, "prl-build"),
        (&binaries.scripts_build, "scripts-build"),
        (&binaries.mint_identity, "mint-identity"),
        (&binaries.tool, TOOL_STEM),
    ] {
        copy_binary(source, &bin_dir.join(binary_name(stem)))?;
    }
    Ok(())
}

fn copy_binary(source: &Path, destination: &Path) -> Result<(), String> {
    fs::copy(source, destination).map_err(|error| {
        format!(
            "sdk-dist stage 5: copy {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })?;
    Ok(())
}

fn write_bundle_file(bundle_root: &Path, name: &str, contents: &str) -> Result<(), String> {
    let path = bundle_root.join(name);
    fs::write(&path, contents)
        .map_err(|error| format!("sdk-dist stage 5: write {}: {error}", path.display()))
}

/// Completion check for the bundle. It confirms the required entries exist —
/// the engines, the compilers, the tool, the project marker and its agent guide,
/// every engine-owned tree (`sdk/`, `docs/`, `tools/`, and each `core/` subtree
/// in its own right), and the starter mod — and refuses the two ways game content could reach a
/// bundle: a mod under `content/` other than the starter, and a `baked/` tree.
pub(super) fn sweep_sdk_bundle(bundle_root: &Path) -> Result<(), String> {
    let mod_dir = starter_mod_root(bundle_root);
    let bin_dir = bundle_root.join(BIN_DIR);

    let required_files = [
        bundle_root.join(MARKER_FILE),
        bundle_root.join(STARTER_AGENTS_FILE),
        bin_dir.join(binary_name(ENGINE_STEM)),
        bin_dir.join(binary_name(RELEASE_ENGINE_STEM)),
        bin_dir.join(binary_name("prl-build")),
        bin_dir.join(binary_name("scripts-build")),
        bin_dir.join(binary_name("mint-identity")),
        bin_dir.join(binary_name(TOOL_STEM)),
        // The author edits the `.ts`; the `.js` is the output of the compile
        // check that ran before the bundle shipped.
        mod_dir.join("start-script.ts"),
        mod_dir.join("start-script.js"),
        mod_dir.join("tsconfig.json"),
    ]
    .into_iter()
    // Every project's `postretro run` copies these from `sdk/types/`, and the
    // starter's tsconfig reads the copy already in place.
    .chain(crate::script_types::DECLARATIONS.iter().flat_map(|name| {
        [
            bundle_root.join("sdk").join("types").join(name),
            bundle_root.join(crate::script_types::TYPES_DIR).join(name),
        ]
    }));
    for file in required_files {
        if !file.is_file() {
            return Err(format!(
                "sdk-dist sweep: required bundle file missing: {}",
                file.display()
            ));
        }
    }

    let core = bundle_root.join(crate::engine_trees::CORE_TREE);
    for dir in [
        bundle_root.join("sdk"),
        bundle_root.join("docs"),
        bundle_root.join("tools"),
        // Each `core/` subtree separately, not the tree as a whole: every one of
        // them degrades to a warning at runtime rather than a failure, so a
        // half-copied `core/` is exactly what a sweep over the parent would let
        // through. `licenses/` is a shipping obligation rather than a runtime
        // one — the two default typefaces are compiled into the engine, and SIL
        // OFL 1.1 requires their licence to travel with the binary that embeds
        // them, which this tree is the only copy of.
        core.join("ui"),
        core.join("textures"),
        core.join("licenses"),
        mod_dir.join("maps"),
    ] {
        if !dir.is_dir() {
            return Err(format!(
                "sdk-dist sweep: required bundle directory missing: {}",
                dir.display()
            ));
        }
    }

    refuse_game_content(bundle_root)?;
    // Publication locks, compiler scratch, cache directories and junk are build
    // scaffolding rather than content; refusing them keeps a later change from
    // quietly shipping them.
    refuse_build_scaffolding(bundle_root)
}

/// The bundle ships no game content: `content/` holds the starter alone, and
/// nothing baked travels with it.
fn refuse_game_content(bundle_root: &Path) -> Result<(), String> {
    let content = bundle_root.join("content");
    for entry in fs::read_dir(&content)
        .map_err(|error| format!("sdk-dist sweep: read {}: {error}", content.display()))?
    {
        let entry = entry.map_err(|error| format!("sdk-dist sweep: read entry: {error}"))?;
        if entry.file_name() != OsStr::new(STARTER_MOD) {
            return Err(format!(
                "sdk-dist sweep: the bundle ships no game content, but {} is beside the \
                 starter mod",
                entry.path().display()
            ));
        }
    }
    let baked = bundle_root.join("baked");
    if baked.exists() {
        return Err(format!(
            "sdk-dist sweep: the bundle ships no game content, but it carries {}",
            baked.display()
        ));
    }
    Ok(())
}

fn refuse_build_scaffolding(directory: &Path) -> Result<(), String> {
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("sdk-dist sweep: read {}: {error}", directory.display()))?
    {
        let entry = entry.map_err(|error| format!("sdk-dist sweep: read entry: {error}"))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_str().unwrap_or_default();
        // A cache tag means a build directory came along with its tree; junk
        // means a copy bypassed the filter. Both are megabytes of someone's
        // machine, and neither fails anything at runtime to announce itself.
        let is_dir = path.is_dir();
        if is_junk_name(name) || (is_dir && is_tagged_cache_dir(&path)) {
            return Err(format!(
                "sdk-dist sweep: build output or junk left in the bundle: {}. It got past the \
                 copy filter: remove it from the install tree it was copied from and re-run.",
                path.display()
            ));
        }
        if is_dir {
            refuse_build_scaffolding(&path)?;
            continue;
        }
        if crate::dist::payload::is_pack_lock(name) {
            return Err(format!(
                "sdk-dist sweep: publication lock left in the bundle: {}",
                path.display()
            ));
        }
        if crate::dist::payload::is_build_scratch(name) {
            return Err(format!(
                "sdk-dist sweep: compiler scratch file left in the bundle: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal complete bundle tree the sweep should accept, so a test
    /// can knock one entry out, or add a forbidden one, and prove the sweep
    /// notices.
    fn assemble_swept_bundle(root: &Path) {
        let mod_dir = starter_mod_root(root);
        fs::create_dir_all(mod_dir.join("maps")).unwrap();
        fs::create_dir_all(root.join(BIN_DIR)).unwrap();
        for tree in crate::engine_trees::BUNDLE_TREES {
            fs::create_dir_all(root.join(tree)).unwrap();
        }
        let core = root.join(crate::engine_trees::CORE_TREE);
        for subtree in ["ui", "textures", "licenses"] {
            fs::create_dir_all(core.join(subtree)).unwrap();
        }
        fs::write(root.join(MARKER_FILE), "[package]\n").unwrap();
        fs::write(root.join(STARTER_AGENTS_FILE), "# agents").unwrap();
        for types in ["sdk/types", crate::script_types::TYPES_DIR] {
            fs::create_dir_all(root.join(types)).unwrap();
            for name in crate::script_types::DECLARATIONS {
                fs::write(root.join(types).join(name), "// declarations").unwrap();
            }
        }
        for stem in [
            ENGINE_STEM,
            RELEASE_ENGINE_STEM,
            "prl-build",
            "scripts-build",
            "mint-identity",
            TOOL_STEM,
        ] {
            fs::write(root.join(BIN_DIR).join(binary_name(stem)), stem).unwrap();
        }
        for name in ["start-script.ts", "start-script.js", "tsconfig.json"] {
            fs::write(mod_dir.join(name), name).unwrap();
        }
    }

    fn unique_temp_dir() -> PathBuf {
        // Tests run in parallel and macOS clocks tick in microseconds, so the
        // timestamp alone collides; the counter keeps names unique in-process.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time follows Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "postretro_sdk_dist_{}_{}_{}",
            std::process::id(),
            unique,
            sequence
        ));
        fs::create_dir_all(&path).expect("temporary tree created");
        path
    }

    /// A completed `sdk-dist` removes its completion marker, so the next run
    /// must still prove the swept bundle is its own before replacing it.
    #[test]
    fn a_swept_bundle_without_its_marker_passes_the_payload_guard() {
        let project = unique_temp_dir();
        let bundle = project.join("dist").join("postretro-sdk");
        fs::create_dir_all(&bundle).unwrap();
        assemble_swept_bundle(&bundle);
        assert!(sweep_sdk_bundle(&bundle).is_ok());
        assert!(!bundle.join(".dist-incomplete").exists());
        assert!(guard_payload_root(&bundle, &project).is_ok());
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn sweep_accepts_an_install_with_only_the_starter_mod() {
        let root = unique_temp_dir();
        assemble_swept_bundle(&root);
        assert!(sweep_sdk_bundle(&root).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    /// The bundle ships no game content, so a second mod or a baked tree means
    /// content reached it.
    #[test]
    fn sweep_refuses_game_content_beside_the_starter() {
        let root = unique_temp_dir();
        assemble_swept_bundle(&root);
        fs::create_dir_all(root.join("content").join("dev")).unwrap();
        let error = sweep_sdk_bundle(&root).expect_err("a second mod is refused");
        assert!(error.contains("no game content"), "{error}");
        fs::remove_dir_all(root.join("content").join("dev")).unwrap();

        fs::create_dir_all(root.join("baked").join("materials")).unwrap();
        let error = sweep_sdk_bundle(&root).expect_err("a baked tree is refused");
        assert!(error.contains("baked"), "{error}");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sweep_refuses_a_bundle_that_still_carries_a_publication_lock() {
        let root = unique_temp_dir();
        assemble_swept_bundle(&root);
        fs::write(
            starter_mod_root(&root)
                .join("maps")
                .join(".arena.prl.pack.lock"),
            "lock",
        )
        .unwrap();
        let error = sweep_sdk_bundle(&root).expect_err("a lock in the bundle is refused");
        assert!(error.contains("arena.prl.pack.lock"), "{error}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sweep_refuses_a_bundle_that_still_carries_build_scratch() {
        let root = unique_temp_dir();
        assemble_swept_bundle(&root);
        fs::write(
            starter_mod_root(&root)
                .join("maps")
                .join(".arena.prl.pack-a1B2c3.tmp"),
            "scratch",
        )
        .unwrap();
        let error = sweep_sdk_bundle(&root).expect_err("scratch in the bundle is refused");
        assert!(error.contains("compiler scratch"), "{error}");
        let _ = fs::remove_dir_all(&root);
    }

    /// The copy filter keeps a nested cargo target directory and junk out; the
    /// sweep is what stops a later copy path bringing them back unnoticed.
    #[test]
    fn sweep_refuses_a_bundle_that_carries_a_cache_directory_or_junk() {
        for relative in [
            "tools/texture-tool/target/CACHEDIR.TAG",
            "tools/__pycache__/gen_normal.cpython-314.pyc",
            "sdk/node_modules/left-pad/index.js",
            "core/textures/.DS_Store",
        ] {
            let root = unique_temp_dir();
            assemble_swept_bundle(&root);
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            // The tag carries its real signature; the rest are caught by name.
            fs::write(&path, super::super::copy::CACHE_TAG_SIGNATURE).unwrap();
            let error = sweep_sdk_bundle(&root).expect_err("build output in the bundle is refused");
            assert!(
                error.contains("build output or junk"),
                "{relative}: {error}"
            );
            let _ = fs::remove_dir_all(&root);
        }
    }

    /// `core/ui` holds the pause menu, frontend menu and keyboard. A bundle
    /// without it boots with those screens gone and only warnings to say so, so
    /// the sweep treats its absence as a failure rather than a gap.
    #[test]
    fn sweep_requires_every_engine_owned_tree_and_core_subtree() {
        let root = unique_temp_dir();
        assemble_swept_bundle(&root);

        let core = root.join(crate::engine_trees::CORE_TREE);
        for subtree in ["ui", "textures", "licenses"] {
            let path = core.join(subtree);
            fs::remove_dir_all(&path).unwrap();
            let error = sweep_sdk_bundle(&root)
                .expect_err("a bundle missing an engine-owned subtree is rejected");
            assert!(error.contains(subtree), "{error}");
            fs::create_dir_all(&path).unwrap();
        }

        // Each tree is moved aside and back whole: `sdk/` also holds files the
        // sweep requires by name, so an emptied tree would fail on those.
        let aside = root.join("aside");
        for tree in ["sdk", "docs", "tools"] {
            fs::rename(root.join(tree), &aside).unwrap();
            let error = sweep_sdk_bundle(&root)
                .expect_err("a bundle missing an engine-owned tree is rejected");
            assert!(error.contains(tree), "{error}");
            fs::rename(&aside, root.join(tree)).unwrap();
        }

        let _ = fs::remove_dir_all(&root);
    }

    /// The starter is what lets `bin/postretro run` boot on arrival. The
    /// author edits the `.ts` against the `tsconfig.json`; the `.js` is the
    /// output of the compile check that ran before the bundle shipped.
    #[test]
    fn sweep_requires_the_whole_starter_mod() {
        for name in ["start-script.ts", "start-script.js", "tsconfig.json"] {
            let root = unique_temp_dir();
            assemble_swept_bundle(&root);
            fs::remove_file(starter_mod_root(&root).join(name)).unwrap();
            let error = sweep_sdk_bundle(&root).expect_err("a partial starter is rejected");
            assert!(error.contains(name), "{error}");
            let _ = fs::remove_dir_all(&root);
        }
    }

    /// The bundle's recipient runs the tool against their own project. That
    /// needs the tool, the binaries the tool drives, and — for the starter —
    /// the project marker that tells the tool where it is.
    #[test]
    fn sweep_requires_everything_the_bundles_own_tool_runs_need() {
        for required in [
            PathBuf::from(MARKER_FILE),
            PathBuf::from(STARTER_AGENTS_FILE),
            PathBuf::from(BIN_DIR).join(binary_name(TOOL_STEM)),
            PathBuf::from(BIN_DIR).join(binary_name(ENGINE_STEM)),
            PathBuf::from(BIN_DIR).join(binary_name(RELEASE_ENGINE_STEM)),
            PathBuf::from(BIN_DIR).join(binary_name("prl-build")),
            PathBuf::from(BIN_DIR).join(binary_name("scripts-build")),
            PathBuf::from(BIN_DIR).join(binary_name("mint-identity")),
            PathBuf::from("sdk/types/postretro.d.ts"),
            PathBuf::from("sdk/types/postretro.d.luau"),
            PathBuf::from(crate::script_types::TYPES_DIR).join("postretro.d.ts"),
            PathBuf::from(crate::script_types::TYPES_DIR).join("postretro.d.luau"),
        ] {
            let root = unique_temp_dir();
            assemble_swept_bundle(&root);
            fs::remove_file(root.join(&required)).unwrap();

            let error = sweep_sdk_bundle(&root).expect_err(&format!(
                "a bundle missing {} cannot run the tool",
                required.display()
            ));
            assert!(
                error.contains(&required.file_name().unwrap().to_string_lossy().to_string()),
                "{error}"
            );
            let _ = fs::remove_dir_all(&root);
        }
    }
}
