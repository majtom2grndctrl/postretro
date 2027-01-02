// Postretro's shippable content tool.
//
// It ships inside SDK bundles, so it resolves nothing at compile time and
// compiles nothing at run time: a command that works on a project finds it by
// walking up for `postretro.toml`, and the helper binaries it drives are ones
// somebody else built.
//
// See: context/lib/build_pipeline.md §Distribution packaging

use std::ffi::OsString;

mod binaries;
mod camera_route;
mod dist;
mod editor_process;
mod engine_trees;
mod flag;
mod manifest;
mod map;
mod measure_memory;
mod mint;
mod model_textures;
mod mount;
mod prl_sections;
mod project;
mod run;
mod script_types;
mod sdk_dist;
mod trenchbroom;

fn main() {
    let code = match try_main() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("postretro: {error}");
            1
        }
    };
    std::process::exit(code);
}

fn try_main() -> Result<i32, String> {
    let mut args = std::env::args_os();
    let _program = args.next();
    let Some(command) = args.next() else {
        print_help();
        return Ok(1);
    };

    if command == "help" || command == "--help" || command == "-h" {
        print_help();
        return Ok(0);
    }

    let rest: Vec<OsString> = args.collect();
    match command.to_str().unwrap_or_default() {
        "dist" => dist::run(rest),
        "sdk-dist" => sdk_dist::run(rest),
        "run" => run::run(rest),
        "types" => script_types::run(rest),
        "bake-model-textures" => model_textures::run(rest),
        "solve-weapon-mount" => mount::run(rest),
        "mint-identity" => mint::run(rest),
        "prl-sections" => prl_sections::run(rest),
        "generate-camera-route" => camera_route::run(rest),
        "map" => map::run(rest),
        "trenchbroom" => trenchbroom::run(rest),
        "measure-memory" => measure_memory::run(rest),
        _ => Err(format!(
            "unknown command `{}`\n\nRun `postretro --help` for usage.",
            command.to_string_lossy()
        )),
    }
}

/// A raw literal rather than an escaped one: `\<newline>` in a Rust string also
/// eats the next line's leading whitespace, which silently flattens every
/// indented usage line a reader relies on.
const HELP: &str = r"Postretro content tool

A command that works on a project finds it by walking up from the working
directory for `postretro.toml`, the way cargo finds `Cargo.toml`. Pass
--project <dir> or --manifest <path> to name one instead. A command that works
on one file needs no project: solve-weapon-mount, prl-sections,
generate-camera-route and map. A map edit still reads the postretro.toml
above the map, when there is one, for the alignment a new face takes, map new
for the game the map is made for, and map check for the project's own FGDs.

The engine-owned trees (core/, sdk/, docs/, tools/) are a separate lookup that
never consults the project: they resolve under the install root, which defaults
to this executable's own directory (its parent, from a bundle's bin/). Name it
with --install-root <dir> when that derivation cannot see it.

USAGE:
  postretro dist [--project <dir> | --manifest <path>] [--install-root <dir>] [--out <dir>]
  postretro sdk-dist [--project <dir> | --manifest <path>] [--install-root <dir>] [--out <dir>]
  postretro run [--project <dir> | --manifest <path>] [--install-root <dir>] [engine args...]
  postretro types [--project <dir> | --manifest <path>] [--install-root <dir>]
  postretro bake-model-textures <scene.gltf> [--project <dir> | --manifest <path>]
  postretro solve-weapon-mount --read-muzzle-offset <viewmodel.gltf>
  postretro solve-weapon-mount <skeleton.gltf> --weapon <weapon.gltf> [--check] [options]
  postretro mint-identity <mod> [--project <dir> | --manifest <path>]
  postretro prl-sections <level.prl>
  postretro generate-camera-route <level.prl> --kind far-point|random|smoothed
                [--seed <u64>] [--steps <n>] [--pitch <degrees>] [--hfov <degrees>]
                [--walk far-point|random] [--speed <m/s>] [--turn-cap <deg/s>]
                -o|--out <out-file>
  postretro map <command> <file.map> [args...]
  postretro trenchbroom install [--project <dir> | --manifest <path>]
                [--install-root <dir>] [--trenchbroom-dir <dir>] [--force] [--dry-run]
  postretro measure-memory <map.prl> [--route <poses> | --route-steps <n>]
                [--out <dir>] [--sample-every <s>] [--install-root <dir>]
                [--project <dir> | --manifest <path>] [--engine <path>]

COMMANDS:
  dist                 Assemble a runnable player distribution payload
  sdk-dist             Assemble the SDK bundle: engine, tools, sdk/docs/tools/core
                       and an empty starter mod; ships no game content
  run                  Launch the engine against this project, with its mod
                       and baked materials root already correct, from the
                       project root; a level path is relative to it
                       (content/<mod>/maps/<name>.prl); first refreshes
                       .postretro/types/ as `types` does
  types                Copy the install's script type declarations into the
                       project's .postretro/types/, which the mod's
                       tsconfig.json reads; launches nothing, for CI and
                       headless tsc
  bake-model-textures  Bake a glTF's base-color sidecars into baked/materials
  solve-weapon-mount   Read a viewmodel muzzle offset, solve a rigid weapon mount
                       and print the Blender bake command, or --check a baked mount
  mint-identity        Mint a mod's durable state-slot identity ledger; <mod> is
                       its name, the directory under the project's content/
  prl-sections         Print a compiled level's sections, largest first: id,
                       name, version, bytes and share of the file; needs no
                       project
  generate-camera-route
                       Write a level's seeded camera route as a pose file:
                       the residency walk's exact frames (far-point tour or
                       random walk), or a smoothed flight through the walk's
                       cells; needs no project, GPU or engine. Defaults:
                       --steps 2000, --pitch 0, --hfov 100, --speed 8,
                       --turn-cap 270, --seed 0x5eedb10c. --seed takes
                       decimal or hex (0x...); --pitch -89 to 89; --hfov 60
                       to 130. --walk, --speed and --turn-cap apply only to
                       --kind smoothed.
  map                  Read, check, edit and create TrenchBroom .map files;
                       needs no project. Read, writing no map: ls, find,
                       show, get, textures, stats, measure, notes, refs,
                       diff, changes, render, leaks, which finds where the
                       void outside a map reaches into it, check, which
                       reports a map's faults before it is handed back, and
                       accept, which ends the warning over a lost edit. Write
                       an empty map: new. Edit one map in place: set, unset,
                       add, remove, move, rotate, mirror, clone, group,
                       layer, put, ungroup, unlink, place, extract, protect,
                       unprotect, retexture, face set, face align, face
                       copy, brush, push, clip, carve, intersect,
                       merge-brushes. Run a file of these edits,
                       merge-brushes aside, as one write: apply. Rename a
                       texture across maps: rename-texture. Bring
                       prefab instances up to date across maps:
                       update-prefabs. Finish a merge git stopped over a
                       map, or join three versions of one: merge.
                       `postretro map --help` gives each command's usage;
                       `postretro map --agent-guide` prints the guide for
                       agents and scripts.
  trenchbroom install  Set up TrenchBroom for this project: its game, from the
                       SDK's and the project's [trenchbroom] settings in
                       postretro.toml, and the game path. Run it again
                       after an SDK update or a postretro.toml change.
                       `postretro trenchbroom --help` gives its options.
  measure-memory       Measure what uses GPU and host memory on a map, with no
                       one watching: checks the content, the install, the
                       engine, python3 and the first-launch panel before
                       launch; plays the given route, or generates the
                       far-point route (--route-steps <n> walk steps,
                       default 2000); samples the engine's process memory;
                       and prints the reducer's memory summary. Each launch
                       writes its own run folder under --out (default: the
                       working directory). <map.prl> is inside the mod
                       folder, as for `run`. --sample-every defaults to 1 s.

HELPER BINARIES:
  The tool compiles nothing. Each helper defaults to a conventional path beside
  this executable and can be named explicitly:
";

fn print_help() {
    eprintln!("{HELP}{}", binaries::HELPER_USAGE);
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// `postretro` ships inside distributions, so no path may be resolved
    /// at compile time: `env!("CARGO_MANIFEST_DIR")` would bake this build
    /// machine's absolute path into a stranger's binary. That is precisely why
    /// `xtask` cannot be shipped (`ui.md` §5), and the rule is easier to hold by
    /// checking than by remembering.
    ///
    /// The test reads the variable cargo sets at *run* time rather than baking
    /// it in, so it obeys the rule it enforces.
    #[test]
    fn no_source_file_resolves_a_path_at_compile_time() {
        let source_root = PathBuf::from(
            std::env::var("CARGO_MANIFEST_DIR")
                .expect("cargo sets CARGO_MANIFEST_DIR for its own test runs"),
        )
        .join("src");

        let mut offenders = Vec::new();
        collect_compile_time_path_macros(&source_root, &mut offenders);
        assert!(
            offenders.is_empty(),
            "compile-time path resolution in a shippable binary: {offenders:?}"
        );
    }

    fn collect_compile_time_path_macros(directory: &Path, offenders: &mut Vec<String>) {
        for entry in std::fs::read_dir(directory).expect("the crate's own sources are readable") {
            let path = entry.expect("directory entry reads").path();
            if path.is_dir() {
                collect_compile_time_path_macros(&path, offenders);
                continue;
            }
            if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
                continue;
            }
            let contents = std::fs::read_to_string(&path).expect("a source file is valid UTF-8");
            for (number, line) in contents.lines().enumerate() {
                let code = line.trim_start();
                // Prose about the rule is how the rule gets remembered; only
                // code can break it.
                if code.starts_with("//") {
                    continue;
                }
                if code.contains("env!(\"CARGO_MANIFEST_DIR\")")
                    || code.contains("env!(\"OUT_DIR\")")
                {
                    offenders.push(format!("{}:{}", path.display(), number + 1));
                }
            }
        }
    }
}
