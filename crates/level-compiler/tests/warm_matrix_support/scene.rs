// The warm matrix's fixture family as map text: brushes with plane-point and side-order
// re-saves, TrenchBroom linked groups and their transform-and-reclone path, and the two-room
// scene every edit starts from.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

pub const WALL: &str = "50-free-textures/concrete_stone_021";
pub const PAVING: &str = "50-free-textures/concrete_pavement_036";

/// Room B's offset along x from room A, in map units: past every room-A
/// light's reach, so the rooms' edits never share a ray or a texel.
pub const ROOM_B: i64 = 1024;

/// The map file name every build of the family uses: a map-scoped cache
/// identity is the input's file name.
pub const MAP_NAME: &str = "warm-matrix.map";

// ---- brushes ----

/// One brush side: three plane points, wound so the plane faces out, and
/// a texture.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub points: [[i64; 3]; 3],
    pub texture: &'static str,
}

/// A brush: its sides in file order.
#[derive(Clone, Debug, PartialEq)]
pub struct Brush(pub Vec<Side>);

impl Brush {
    /// An axis-aligned box over `min..max`, sides −x, +x, −y, +y, −z, +z.
    pub fn cuboid(min: [i64; 3], max: [i64; 3], texture: &'static str) -> Self {
        let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
        let side = |points| Side { points, texture };
        Self(vec![
            side([[x0, 0, 0], [x0, 1, 0], [x0, 0, 1]]),
            side([[x1, 0, 0], [x1, 0, 1], [x1, 1, 0]]),
            side([[0, y0, 0], [0, y0, 1], [1, y0, 0]]),
            side([[0, y1, 0], [1, y1, 0], [0, y1, 1]]),
            side([[0, 0, z0], [1, 0, z0], [0, 1, z0]]),
            side([[0, 0, z1], [0, 1, z1], [1, 0, z1]]),
        ])
    }

    /// The same brush, every side's plane points rotated one place.
    pub fn plane_points_rotated(&self) -> Self {
        Self(
            self.0
                .iter()
                .map(|side| {
                    let [a, b, c] = side.points;
                    Side {
                        points: [b, c, a],
                        texture: side.texture,
                    }
                })
                .collect(),
        )
    }

    /// The same brush, sides written in reverse order.
    pub fn sides_reversed(&self) -> Self {
        Self(self.0.iter().rev().cloned().collect())
    }

    /// The brush through `transform`, as TrenchBroom writes a linked
    /// instance: each plane point mapped, side order kept.
    pub fn transformed(&self, transform: &Transform) -> Self {
        Self(
            self.0
                .iter()
                .map(|side| Side {
                    points: side.points.map(|p| transform.apply(p)),
                    texture: side.texture,
                })
                .collect(),
        )
    }

    pub fn text(&self) -> String {
        let lines: Vec<String> = self
            .0
            .iter()
            .map(|side| {
                let [a, b, c] = side.points.map(|[x, y, z]| format!("( {x} {y} {z} )"));
                format!("{a} {b} {c} {} 0 0 0 1 1", side.texture)
            })
            .collect();
        format!("{{\n{}\n}}", lines.join("\n"))
    }
}

/// A TrenchBroom linked-instance transformation: a quarter-turn count about
/// +z (each one `x' = y, y' = −x`, as stress-street's lamps write it) then a
/// translation. Integer matrices keep plane points integral.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub quarter_turns: u8,
    pub offset: [i64; 3],
}

impl Transform {
    pub fn translation(offset: [i64; 3]) -> Self {
        Self {
            quarter_turns: 0,
            offset,
        }
    }

    pub fn apply(&self, [mut x, mut y, z]: [i64; 3]) -> [i64; 3] {
        for _ in 0..self.quarter_turns % 4 {
            (x, y) = (y, -x);
        }
        [x + self.offset[0], y + self.offset[1], z + self.offset[2]]
    }

    /// A light origin through the transform the way an editor computing the
    /// rotation in floating point writes it: the quarter-turn from `cos` and
    /// `sin` of its angle, printed shortest round-trip. A rotated instance's
    /// origin drifts by an ulp or so; an unrotated one stays integral.
    // An editor's maths, not the bake's: std's `sin_cos` on purpose
    // (development_guide.md §3.7).
    #[allow(clippy::disallowed_methods)]
    pub fn apply_origin(&self, [x, y, z]: [i64; 3], drift: f64) -> String {
        let angle = -f64::from(self.quarter_turns % 4) * std::f64::consts::FRAC_PI_2;
        let (sin, cos) = angle.sin_cos();
        let (x, y) = (x as f64, y as f64);
        let rx = cos * x - sin * y + self.offset[0] as f64 + drift;
        let ry = sin * x + cos * y + self.offset[1] as f64;
        let rz = (z + self.offset[2]) as f64;
        format!("{rx:?} {ry:?} {rz:?}")
            .replace(".0 ", " ")
            .trim_end_matches(".0")
            .to_owned()
    }

    /// `_tb_transformation`'s sixteen numbers, row-major.
    pub fn matrix_text(&self) -> String {
        let (mut ux, mut vx) = ([1i64, 0], [0i64, 1]);
        for _ in 0..self.quarter_turns % 4 {
            ux = [ux[1], -ux[0]];
            vx = [vx[1], -vx[0]];
        }
        let [tx, ty, tz] = self.offset;
        format!(
            "{} {} 0 {tx} {} {} 0 {ty} 0 0 1 {tz} 0 0 0 1",
            ux[0], vx[0], ux[1], vx[1]
        )
    }
}

// ---- the fixture family ----

/// A point light's authored keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub origin: String,
    pub brightness: u32,
    pub range: u32,
    pub colour: &'static str,
}

impl Light {
    pub fn at([x, y, z]: [i64; 3], range: u32) -> Self {
        Self {
            origin: format!("{x} {y} {z}"),
            brightness: 300,
            range,
            colour: "255 255 255",
        }
    }

    fn entity(&self, extra: &str) -> String {
        format!(
            "{{\n\"classname\" \"light\"\n\"origin\" \"{}\"\n\"light\" \"{}\"\n\
             \"_falloff_range\" \"{}\"\n\"_light_size\" \"4\"\n\"_color\" \"{}\"\n{extra}}}",
            self.origin, self.brightness, self.range, self.colour
        )
    }
}

/// A linked group's local content: its brushes and, optionally, a light,
/// in group-local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupContent {
    pub brushes: Vec<Brush>,
    pub light: Option<([i64; 3], u32)>,
}

/// One instance of a linked group: its transform, and the brushes as the
/// map file writes them (normally the content through the transform; an
/// instance written another way models an earlier, differently ordered
/// save).
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub transform: Transform,
    pub written: Option<Vec<Brush>>,
}

/// A TrenchBroom linked group: a `func_group` per instance sharing one
/// `_tb_linked_group_id`, each with its own `_tb_id` and
/// `_tb_transformation`, brushes in world space, and the group's light as
/// a sibling entity naming the instance through `_tb_group`.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkedGroup {
    pub name: &'static str,
    pub linked_id: &'static str,
    pub content: GroupContent,
    pub instances: Vec<Instance>,
    /// The group light's `light` value.
    pub light_brightness: u32,
    /// Added to a rotated instance's light x as the editor rewrites it:
    /// TrenchBroom's lower-precision origin rewrite moving the light a
    /// little (assumed size; the brief's non-goal).
    pub light_drift: f64,
}

impl LinkedGroup {
    /// Re-clone every instance from the content, as TrenchBroom's
    /// transform-and-reclone path rewrites them after an edit.
    pub fn recloned(mut self) -> Self {
        for instance in &mut self.instances {
            instance.written = None;
        }
        self
    }

    fn entities(&self, first_id: usize) -> Vec<String> {
        let mut out = Vec::new();
        for (index, instance) in self.instances.iter().enumerate() {
            let id = first_id + index;
            let brushes: Vec<String> = instance
                .written
                .clone()
                .unwrap_or_else(|| {
                    self.content
                        .brushes
                        .iter()
                        .map(|brush| brush.transformed(&instance.transform))
                        .collect()
                })
                .iter()
                .map(Brush::text)
                .collect();
            out.push(format!(
                "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\
                 \"_tb_name\" \"{}\"\n\"_tb_id\" \"{id}\"\n\"_tb_linked_group_id\" \"{{{}}}\"\n\
                 \"_tb_transformation\" \"{}\"\n{}\n}}",
                self.name,
                self.linked_id,
                instance.transform.matrix_text(),
                brushes.join("\n")
            ));
            if let Some((origin, range)) = self.content.light {
                let mut light = Light::at([0, 0, 0], range);
                light.brightness = self.light_brightness;
                let drift = if instance.transform.quarter_turns % 4 == 0 {
                    0.0
                } else {
                    self.light_drift
                };
                light.origin = instance.transform.apply_origin(origin, drift);
                out.push(light.entity(&format!("\"_tb_group\" \"{id}\"\n")));
            }
        }
        out
    }
}

/// The base map and every edit's knobs. Room A spans x −256..256, room B
/// the same at [`ROOM_B`]; both 256 u tall.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// World brushes written ahead of every other brush.
    pub ahead: Vec<Brush>,
    /// Room B's east wall's inner face, normally 256 past its centre.
    pub room_b_east: i64,
    /// Room B's north wall left out: the hull leaks.
    pub leak: bool,
    /// Room A's crate's low corner.
    pub crate_at: [i64; 3],
    /// Room A's doorway wall's x.
    pub divider_x: i64,
    /// Every room brush's plane points rotated.
    pub rotate_plane_points: bool,
    /// Every world brush's sides written in reverse.
    pub sides_reversed: bool,
    /// The world brushes written in reverse order.
    pub brushes_reversed: bool,
    pub table: LinkedGroup,
    pub lamp: LinkedGroup,
    pub bench: LinkedGroup,
    /// Room A's and room B's lights, then any added one.
    pub lights: Vec<Light>,
    /// The sun's `angles`, or none.
    pub sun: Option<&'static str>,
    pub sun_brightness: u32,
    /// A `lightmap_scale_region` around the crate at this scale.
    pub crate_scale: Option<&'static str>,
    /// Further `lightmap_scale_region`s: each box's low and high corners
    /// and its scale.
    pub scale_regions: Vec<([i64; 3], [i64; 3], &'static str)>,
}

impl Default for Scene {
    fn default() -> Self {
        let table_top = Brush::cuboid([-48, -32, 40], [48, 32, 48], WALL);
        let table_leg = Brush::cuboid([-8, -8, 0], [8, 8, 40], WALL);
        let pole = Brush::cuboid([-4, -4, 0], [4, 4, 160], WALL);
        let arm = Brush::cuboid([-4, -4, 152], [4, 48, 160], WALL);
        let bench = Brush::cuboid([-40, -12, 0], [40, 12, 24], WALL);
        let bench_b = Transform {
            quarter_turns: 1,
            offset: [ROOM_B + 200, 0, 0],
        };
        Self {
            ahead: Vec::new(),
            room_b_east: 256,
            leak: false,
            crate_at: [96, -176, 0],
            divider_x: -96,
            rotate_plane_points: false,
            sides_reversed: false,
            brushes_reversed: false,
            table: LinkedGroup {
                name: "Table",
                linked_id: "0b8e7d1a-1111-4c8e-9a6f-2d4b8e1c0a71",
                content: GroupContent {
                    brushes: vec![table_top, table_leg],
                    light: None,
                },
                instances: vec![Instance {
                    transform: Transform::translation([ROOM_B + 96, 128, 0]),
                    written: None,
                }],
                light_brightness: 300,
                light_drift: 0.0,
            },
            lamp: LinkedGroup {
                name: "Lamp",
                linked_id: "5f0c3e2a-7b1d-4c8e-9a6f-2d4b8e1c0a71",
                content: GroupContent {
                    brushes: vec![pole, arm],
                    light: Some(([0, 40, 136], 160)),
                },
                instances: vec![
                    Instance {
                        transform: Transform::translation([-200, 160, 0]),
                        written: None,
                    },
                    Instance {
                        transform: Transform {
                            quarter_turns: 1,
                            offset: [ROOM_B - 160, -160, 0],
                        },
                        written: None,
                    },
                ],
                light_brightness: 300,
                light_drift: 0.0,
            },
            bench: LinkedGroup {
                name: "Bench",
                linked_id: "9a6f2d4b-2222-4c8e-9a6f-2d4b8e1c0a71",
                content: GroupContent {
                    brushes: vec![bench.clone()],
                    light: None,
                },
                instances: vec![
                    Instance {
                        transform: Transform::translation([0, 200, 0]),
                        written: None,
                    },
                    Instance {
                        transform: bench_b,
                        // An earlier save wrote this instance's plane
                        // points rotated and its sides in reverse: the
                        // same geometry, which a re-clone rewrites (L6).
                        written: Some(vec![
                            bench
                                .transformed(&bench_b)
                                .plane_points_rotated()
                                .sides_reversed(),
                        ]),
                    },
                ],
                light_brightness: 300,
                light_drift: 0.0,
            },
            lights: vec![
                Light::at([64, 64, 200], 288),
                Light::at([ROOM_B - 64, 32, 200], 288),
            ],
            sun: Some("-75 200 0"),
            sun_brightness: 120,
            crate_scale: None,
            scale_regions: Vec::new(),
        }
    }
}

/// A sealed room at x offset `ox`: floor, ceiling, west, east, south and
/// north walls, the east wall's inner face at `ox + east`.
fn room(ox: i64, east: i64, leak: bool) -> Vec<Brush> {
    let mut brushes = vec![
        Brush::cuboid([ox - 272, -272, -16], [ox + east + 16, 272, 0], WALL),
        Brush::cuboid([ox - 272, -272, 256], [ox + east + 16, 272, 272], WALL),
        Brush::cuboid([ox - 272, -272, 0], [ox - 256, 272, 256], WALL),
        Brush::cuboid([ox + east, -272, 0], [ox + east + 16, 272, 256], WALL),
        Brush::cuboid([ox - 256, -272, 0], [ox + east, -256, 256], WALL),
    ];
    if !leak {
        brushes.push(Brush::cuboid(
            [ox - 256, 256, 0],
            [ox + east, 272, 256],
            WALL,
        ));
    }
    brushes
}

impl Scene {
    pub fn text(&self) -> String {
        let rotate = |brushes: Vec<Brush>| -> Vec<Brush> {
            if self.rotate_plane_points {
                brushes.iter().map(Brush::plane_points_rotated).collect()
            } else {
                brushes
            }
        };
        let mut world: Vec<Brush> = self.ahead.clone();
        world.extend(rotate(room(0, 256, false)));
        world.extend(rotate(room(ROOM_B, self.room_b_east, self.leak)));
        let d = self.divider_x;
        world.extend(rotate(vec![
            Brush::cuboid([d - 8, -256, 0], [d + 8, -64, 256], WALL),
            Brush::cuboid([d - 8, 64, 0], [d + 8, 256, 256], WALL),
            Brush::cuboid([d - 8, -64, 128], [d + 8, 64, 256], WALL),
        ]));
        let [cx, cy, cz] = self.crate_at;
        world.push(Brush::cuboid(
            [cx, cy, cz],
            [cx + 64, cy + 64, cz + 64],
            WALL,
        ));
        // Two overlapping boxes in room B whose tops are coincident faces
        // with different textures (RW-5).
        world.push(Brush::cuboid(
            [ROOM_B - 32, -200, 0],
            [ROOM_B + 32, -136, 48],
            WALL,
        ));
        world.push(Brush::cuboid(
            [ROOM_B, -200, 0],
            [ROOM_B + 64, -136, 48],
            PAVING,
        ));

        if self.sides_reversed {
            world = world.iter().map(Brush::sides_reversed).collect();
        }
        if self.brushes_reversed {
            world.reverse();
        }
        let world: Vec<String> = world.iter().map(Brush::text).collect();
        let mut entities = vec![
            format!("{{\n\"classname\" \"worldspawn\"\n{}\n}}", world.join("\n")),
            "{\n\"classname\" \"player_spawn\"\n\"origin\" \"0 0 32\"\n}".to_owned(),
        ];
        entities.extend(self.table.entities(1));
        entities.extend(self.lamp.entities(2));
        entities.extend(self.bench.entities(4));
        entities.extend(self.lights.iter().map(|light| light.entity("")));
        if let Some(angles) = self.sun {
            entities.push(format!(
                "{{\n\"classname\" \"light_sun\"\n\"origin\" \"0 0 200\"\n\"light\" \"{}\"\n\
                 \"_color\" \"255 240 220\"\n\"angles\" \"{angles}\"\n}}",
                self.sun_brightness
            ));
        }
        if let Some(scale) = self.crate_scale {
            let [cx, cy, cz] = self.crate_at;
            let region = Brush::cuboid([cx - 4, cy - 4, cz + 4], [cx + 68, cy + 68, cz + 68], WALL);
            entities.push(format!(
                "{{\n\"classname\" \"lightmap_scale_region\"\n\"_lightmap_scale\" \"{scale}\"\n{}\n}}",
                region.text()
            ));
        }
        for &(min, max, scale) in &self.scale_regions {
            entities.push(format!(
                "{{\n\"classname\" \"lightmap_scale_region\"\n\"_lightmap_scale\" \"{scale}\"\n{}\n}}",
                Brush::cuboid(min, max, WALL).text()
            ));
        }
        entities.join("\n") + "\n"
    }
}
