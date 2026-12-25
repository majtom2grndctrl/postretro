// A room of map-group copies as map text, compiled by the real `prl-build`.
// See: context/lib/build_pipeline.md §Map groups

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use glam::Vec3;
use postretro_entities::{ComponentKind, EntityId, Transform};
use postretro_level_loader::LevelWorld;

use super::level_host::{Level, SETTLE};
use super::teleporters_surface_tests::{prl_build, run_prl_build_on};

/// How far apart along the room copies stand, in map units.
pub(super) const COPY_PITCH: i32 = 128;
pub(super) const METRES_PER_MAP_UNIT: f32 = 0.0254;
/// How far north of its door each copy's button stands, in map units.
pub(super) const BUTTON_Y: i32 = 96;

/// A closed room holding whatever the test puts on its floor (z 0). Copy `n`
/// has the ground around `x = n * COPY_PITCH` to itself.
pub(super) struct RoomMap {
    text: String,
    /// The level script's file name and source.
    script: Option<(&'static str, String)>,
}

impl RoomMap {
    pub(super) fn for_copies(copies: i32) -> Self {
        let mut map = Self {
            text: String::from("// Format: Standard\n"),
            script: None,
        };
        let (min, max) = ([-64, -192, 0], [copies * COPY_PITCH, 192, 192]);
        let slab = |axis: usize, at_max: bool| {
            let (mut low, mut high) = (min.map(|v| v - 16), max.map(|v| v + 16));
            if at_max {
                low[axis] = max[axis];
            } else {
                high[axis] = min[axis];
            }
            box_brush(low, high)
        };
        let shell: String = (0..3)
            .flat_map(|axis| [slab(axis, false), slab(axis, true)])
            .collect();
        map.entity(&[("classname", "worldspawn")], &shell);
        map.entity(
            &[("classname", "player_spawn"), ("origin", "-32 -160 32")],
            "",
        );
        map.entity(
            &[
                ("classname", "light"),
                ("origin", "0 0 160"),
                ("light", "300"),
                ("_color", "255 255 255"),
                ("_falloff_range", "900"),
            ],
            "",
        );
        map
    }

    /// A blank `_tb_group` leaves the entity in no group.
    pub(super) fn entity(&mut self, keys: &[(&str, &str)], brushes: &str) {
        self.text.push_str("{\n");
        for (key, value) in keys {
            if *key == "_tb_group" && value.is_empty() {
                continue;
            }
            writeln!(self.text, "\"{key}\" \"{value}\"").unwrap();
        }
        writeln!(self.text, "{brushes}}}").unwrap();
    }

    /// Have the level run `source`, saved as `file`.
    pub(super) fn script(&mut self, file: &'static str, source: &str) {
        self.script = Some((file, source.to_owned()));
    }

    pub(super) fn group(&mut self, id: &str, name: &str, link: &str) {
        self.group_in("", id, name, link);
    }

    /// A group inside group `parent`.
    pub(super) fn group_in(&mut self, parent: &str, id: &str, name: &str, link: &str) {
        self.entity(
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_id", id),
                ("_tb_name", name),
                ("_tb_linked_group_id", link),
                ("_tb_group", parent),
            ],
            "",
        );
    }

    /// A door in group `id`, tagged `tag`, that rises `rise` map units.
    pub(super) fn door(&mut self, copy: i32, id: &str, tag: &str, starts: bool, rise: i32) {
        let x = copy * COPY_PITCH;
        self.entity(
            &[
                ("classname", "kinematic_mover"),
                ("name", "door"),
                ("path", "closed"),
                ("speed", "4"),
                ("move_mode", "once"),
                ("start_on_spawn", if starts { "1" } else { "0" }),
                ("_tags", tag),
                ("_tb_group", id),
            ],
            &box_brush([x - 16, -32, 0], [x + 16, 32, 48]),
        );
        for (name, next, z) in [("closed", "open", 24), ("open", "", 24 + rise)] {
            self.entity(
                &[
                    ("classname", "kinematic_waypoint"),
                    ("name", name),
                    ("next", next),
                    ("origin", &format!("{x} 0 {z}")),
                    ("_tb_group", id),
                ],
                "",
            );
        }
    }

    /// A pressure plate, tagged `plate`, at the copy's button spot.
    pub(super) fn plate(&mut self, copy: i32, id: &str) {
        let x = copy * COPY_PITCH;
        self.entity(
            &[
                ("classname", "trigger_volume"),
                ("activation", "touch"),
                ("fire_mode", "multiple"),
                ("rearm_ms", "0"),
                ("_tags", "plate"),
                ("_tb_group", id),
            ],
            &box_brush([x - 16, BUTTON_Y - 16, 0], [x + 16, BUTTON_Y + 16, 16]),
        );
    }

    /// A trap, tagged `launcher`, that shoots away from the copy's plate.
    pub(super) fn launcher(&mut self, copy: i32, id: &str) {
        let origin = format!("{} -96 48", copy * COPY_PITCH);
        self.entity(
            &[
                ("classname", "projectile_trap"),
                ("origin", &origin),
                ("angle", "270"),
                ("weapon", "enemy_rifle"),
                ("_tags", "launcher"),
                ("_tb_group", id),
            ],
            "",
        );
    }

    /// A baked light, tagged `warning`, that is dark until a script lights it.
    pub(super) fn lamp(&mut self, copy: i32, id: &str) {
        let origin = format!("{} 32 128", copy * COPY_PITCH);
        self.entity(
            &[
                ("classname", "light"),
                ("origin", &origin),
                ("light", "200"),
                ("_color", "255 64 32"),
                ("_falloff_range", "192"),
                ("_start_inactive", "1"),
                ("_tags", "warning"),
                ("_tb_group", id),
            ],
            "",
        );
    }

    fn write_to(&self, dir: &Path) -> PathBuf {
        let mut text = self.text.clone();
        if let Some((file, source)) = &self.script {
            std::fs::write(dir.join(file), source).unwrap();
            let worldspawn = "\"classname\" \"worldspawn\"\n";
            text = text.replacen(
                worldspawn,
                &format!("{worldspawn}\"data_script\" \"{file}\"\n"),
                1,
            );
        }
        let map = dir.join("map-groups.map");
        std::fs::write(&map, text).unwrap();
        map
    }

    /// Whether the map compiles, and everything `prl-build` says about it.
    pub(super) fn build(&self) -> (bool, String) {
        let dir = tempfile::tempdir().unwrap();
        let map = self.write_to(dir.path());
        let output = prl_build(&map, &dir.path().join("map-groups.prl"), &[]);
        let said = [output.stdout, output.stderr].concat();
        (
            output.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    pub(super) fn compile_bytes(&self) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        run_prl_build_on(&self.write_to(dir.path()), &[])
    }

    pub(super) fn compile(&self) -> LevelWorld {
        load(&self.compile_bytes())
    }
}

pub(super) fn load(prl_bytes: &[u8]) -> LevelWorld {
    let dir = tempfile::tempdir().unwrap();
    let prl = dir.path().join("map-groups.prl");
    std::fs::write(&prl, prl_bytes).unwrap();
    postretro_level_loader::load_prl(prl.to_str().unwrap()).expect("compiled PRL loads")
}

pub(super) fn box_brush([x0, y0, z0]: [i32; 3], [x1, y1, z1]: [i32; 3]) -> String {
    let mut brush = String::from("{\n");
    for plane in [
        format!("( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 )"),
        format!("( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 )"),
        format!("( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 )"),
        format!("( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 )"),
        format!("( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} )"),
        format!("( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} )"),
    ] {
        writeln!(brush, "{plane} DebugTextures/debug_ceiling_grey 0 0 0 1 1").unwrap();
    }
    brush.push_str("}\n");
    brush
}

/// Each door's position, by how far along the room it stands.
pub(super) fn doors(level: &Level) -> Vec<Transform> {
    let registry = level.ctx.registry.borrow();
    let mut doors: Vec<Transform> = registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .map(|(id, _)| *registry.get_component::<Transform>(id).unwrap())
        .collect();
    // Map +x is engine -z.
    doors.sort_by(|a, b| b.position.z.total_cmp(&a.position.z));
    doors
}

/// Which copy has the ground at engine `z`.
pub(super) fn copy_at(z: f32) -> i32 {
    // Map +x is engine -z.
    (-z / METRES_PER_MAP_UNIT / COPY_PITCH as f32).round() as i32
}

/// Which copy an entity stands in.
pub(super) fn copy_of(level: &Level, id: EntityId) -> i32 {
    let registry = level.ctx.registry.borrow();
    copy_at(registry.get_component::<Transform>(id).unwrap().position.z)
}

/// Put the pawn down on copy `copy`'s plate and let it land.
pub(super) fn step_on(level: &mut Level, copy: i32) {
    let (x, y) = ((copy * COPY_PITCH) as f32, BUTTON_Y as f32);
    let grounded = level.position().y;
    level.place(Vec3::new(-y, 0.0, -x) * METRES_PER_MAP_UNIT, grounded);
    level.run(SETTLE);
}
