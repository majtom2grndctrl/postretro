//! Step 4 of `sdk-check`: bake the fixture level and boot it headless, the
//! way a game developer holding only the bundle would.
//!
//! The bake is the direct `prl-build` call `docs/external-projects.md` gives
//! for recompiling one level, since the tool compiles levels only inside
//! `dist`. The boot goes through `bin/postretro run`, which forwards
//! `--headless` to the authoring engine untouched and pins its working
//! directory to the project root. A headless run ignores `--mod`: it derives
//! the content root from the runspec's `map`, which it resolves against that
//! working directory, so the map path is project-relative rather than
//! mod-relative.
//!
//! This runspec asks for no capture, so the run opens no window and touches no
//! GPU, and passes on a CI runner with no adapter.
//!
//! See: context/lib/build_pipeline.md §SDK bundle · docs/external-projects.md

use std::path::Path;
use std::process::Stdio;

use serde_json::Value;

use super::project::{LEVEL, MOD, PLAYER_STANDING_CENTRE, write};
use super::{PRL_BUILD_STEM, bundle_command, bundle_tool};
use crate::dist::binary_name;
use crate::run_checked;

/// The runspec's file name in the project root, passed to the engine relative
/// to that root.
const RUNSPEC: &str = "sdk-check.runspec.json";
/// Fixed ticks the headless run advances: long enough for the spawned pawn to
/// settle on the floor, short enough to cost nothing.
const TICKS: u32 = 30;
/// How far the settled pawn's capsule centre may sit from
/// [`PLAYER_STANDING_CENTRE`] above the fixture's floor, which is at height 0:
/// room for the character controller's skin, not for a pawn that fell through
/// the floor or never reached it.
const STANDING_TOLERANCE: f64 = 0.1;

/// The fixture level's source and baked output, both project-relative with
/// `/` separators, which every platform's engine and compiler accept.
fn level_source() -> String {
    format!("content/{MOD}/maps/{LEVEL}.map")
}

pub(super) fn level_output() -> String {
    format!("content/{MOD}/maps/{LEVEL}.prl")
}

/// Bake the fixture level into the mod's `maps/` with the `prl-build` of the
/// bundle at `installed`, passing the project's `baked/` and stage cache and the
/// bundle's `core/` exactly as the doc's one-level command does.
pub(super) fn bake_fixture(installed: &Path, project_root: &Path) -> Result<(), String> {
    let prl_build = installed.join("bin").join(binary_name(PRL_BUILD_STEM));
    run_checked(
        bundle_command(&prl_build, project_root)
            .arg(level_source())
            .arg("--no-tui")
            .args(["--baked-root", "baked"])
            .arg("--core-root")
            .arg(installed.join("core"))
            .args(["--cache-dir", ".build-caches/prl-cache"])
            .arg("-o")
            .arg(level_output()),
        "sdk-check: bundle prl-build of the fixture level",
    )
}

/// What a passing headless run reported, for the step's summary line.
#[derive(Debug, PartialEq)]
pub(super) struct HeadlessReport {
    pub(super) entities: usize,
    pub(super) player: [f64; 3],
}

/// Run the fixture level headless through `bin/postretro run` and check the
/// document it prints.
pub(super) fn boot(tool: &Path, project_root: &Path) -> Result<HeadlessReport, String> {
    let runspec = serde_json::json!({ "map": level_output(), "ticks": TICKS });
    write_runspec(project_root, RUNSPEC, &runspec)?;

    let label = "sdk-check: bundle postretro run --headless";
    let output = bundle_tool(tool, project_root, "run")
        .args(["--headless", RUNSPEC])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("{label}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{label}: exited with {}", output.status));
    }
    parse_document(&output.stdout)
        .and_then(|document| check_document(&document, &level_output(), TICKS))
        .map_err(|problem| format!("{label}: {problem}"))
}

/// Write `runspec` at `relative` under the project root, folder included.
pub(super) fn write_runspec(
    project_root: &Path,
    relative: &str,
    runspec: &Value,
) -> Result<(), String> {
    write(
        &project_root.join(relative),
        format!("{runspec:#}\n").as_bytes(),
    )
}

/// The one JSON document a headless run prints.
pub(super) fn parse_document(stdout: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(stdout).map_err(|error| {
        format!(
            "stdout is not one JSON document ({error}):\n{}",
            String::from_utf8_lossy(stdout)
        )
    })
}

/// The document names the map it was given, ran every tick, and holds the
/// pawn the fixture's `player_spawn` places, standing on the baked floor —
/// which takes the level's collision, the mod's compiled entry script and its
/// `player` entity all working.
pub(super) fn check_document(
    document: &Value,
    map: &str,
    ticks: u32,
) -> Result<HeadlessReport, String> {
    if document["map"].as_str() != Some(map) {
        return Err(format!(
            "document names map {}, expected `{map}`",
            document["map"]
        ));
    }
    if document["ticks_run"].as_u64() != Some(u64::from(ticks)) {
        return Err(format!(
            "document ran {} ticks, expected {ticks}",
            document["ticks_run"]
        ));
    }
    let entities = document["entities"]
        .as_array()
        .ok_or("document has no `entities` array")?
        .len();
    let position = document["player"]["position"]
        .as_array()
        .ok_or("document has no player pawn; the fixture's player_spawn spawned nothing")?;
    let player: Vec<f64> = position.iter().filter_map(Value::as_f64).collect();
    match <[f64; 3]>::try_from(player) {
        Ok(player) if (player[1] - PLAYER_STANDING_CENTRE).abs() <= STANDING_TOLERANCE => {
            Ok(HeadlessReport { entities, player })
        }
        Ok(player) => Err(format!(
            "player stands at height {}, expected {PLAYER_STANDING_CENTRE} ± {STANDING_TOLERANCE} \
             on the fixture's floor",
            player[1]
        )),
        Err(_) => Err(format!(
            "player position {} is not three numbers",
            document["player"]["position"]
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn document(player: Value) -> Value {
        json!({
            "map": "content/base/maps/sdk-check.prl",
            "ticks_run": 30,
            "entities": [{}, {}],
            "player": player,
        })
    }

    #[test]
    fn a_document_with_the_map_ticks_and_a_pawn_passes() {
        let report = check_document(
            &document(json!({ "position": [0.0, 1.02, -2.5] })),
            "content/base/maps/sdk-check.prl",
            30,
        );
        assert_eq!(
            report,
            Ok(HeadlessReport {
                entities: 2,
                player: [0.0, 1.02, -2.5]
            })
        );
    }

    #[test]
    fn a_document_without_a_pawn_fails() {
        let mut doc = document(Value::Null);
        doc.as_object_mut().unwrap().remove("player");
        assert!(check_document(&doc, "content/base/maps/sdk-check.prl", 30).is_err());
    }

    #[test]
    fn a_short_run_or_another_map_fails() {
        let doc = document(json!({ "position": [0.0, 1.0, 0.0] }));
        assert!(check_document(&doc, "content/base/maps/sdk-check.prl", 31).is_err());
        assert!(check_document(&doc, "content/base/maps/other.prl", 30).is_err());
    }

    #[test]
    fn a_pawn_off_the_floor_fails() {
        for height in [-5.0, 0.2, 3.0] {
            let doc = document(json!({ "position": [0.0, height, 0.0] }));
            assert!(
                check_document(&doc, "content/base/maps/sdk-check.prl", 30).is_err(),
                "{height}"
            );
        }
    }

    #[test]
    fn a_malformed_position_fails() {
        let doc = document(json!({ "position": [0.0, "1", 0.0] }));
        assert!(check_document(&doc, "content/base/maps/sdk-check.prl", 30).is_err());
    }
}
