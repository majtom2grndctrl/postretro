"""The scripted-run capture maps, one builder each.

Imported by `gen_scripted_run_fixtures.py`, which is the script to run. Each
map's header text says what it holds; `content/dev/maps/scripted-run.README.md`
says which tests use it.
"""

from scripted_run_brushwork import WHITE, Map

ENABLED = {"enabled_on_spawn": 1}
# Every spawner of a map in content/dev must give its spawns this tag
# (tools/tests/test_dev_map_enemy_tags.py). The fixture mod ignores it.
DEV_ENEMY = "enemy"

# Lit by nothing but its floor, `min_brightness`, which `glow` lets it show: only
# its tint and density make it differ.
FOG = {
    "glow": 1,
    "edge_softness": 0,
    "falloff": 1,
    "min_brightness": 0.5,
    "ambient_scatter": 0,
}

DARK = {"ambient_color": "0 0 0", "_lightmap_density": "0.25"}


def room_y(index):
    """Where room `index` of the effects and actors maps starts."""
    return 144 * index


def middle_y(index):
    return room_y(index) + 64


def effects():
    m = Map(
        "scripted-run-effects",
        """
Scripted-run capture fixture: things without a skeleton that change on a known
tick of a headless run. Ten dark rooms in a row along y, one subject each, joined
only by a crawl hole beside each camera, out of its view, so the level has
portals and streams. No runtime light reaches past its own room. Each is x 0 to
160, 128 wide in y, 144 apart, z 0 to 128, and its camera stands at x 8, z 64,
facing +x.
Room 0, y 0: three glow panels, each in its emissive volume. South to north:
  glow_first, glow_later, glow_pulse.
Room 1, y 144: a lantern spawned while the level installs.
Room 2, y 288: a lantern spawned mid-run.
Room 3, y 432: a fog volume with no density until a script gives it some.
Room 4, y 576: an animated fog volume, and a map light whose one-shot
  animation ends during the run.
Room 5, y 720: a lit steady emitter.
Room 6, y 864: a lit one-shot burst.
Room 7, y 1008: a sliding block that carries a light, and nothing else to see by.
Room 8, y 1152: a lit block sliding fast, and an actor a fuse removes.
Room 9, y 1296: an actor that changes animation state on its own.
The closet, y 1440, holds the level's one baked light and the fuses: one-hit
NPCs the player shoots to run a reaction on a chosen tick. The player stands in
it too, seen by no camera, and sees every fuse past the others. From the first of them a glowing panel is in its view.
fog_pixel_scale 8 is not the default, so a capture that ignores it shows.
""",
        "Tests: scripted_run_*.rs.",
        data_script="../scripts/scripted-run/effects.luau",
        fog_pixel_scale=8,
        **DARK,
    )
    names = [
        "panels", "install lantern", "late lantern", "late fog", "animated",
        "emitter", "burst", "carried light", "mover", "changer",
    ]
    m.rooms(
        *(
            (
                name,
                (0, room_y(i), 0),
                (160, room_y(i) + 128, 128),
                {"door": True, "back": "grey" if i in (1, 2) else "black"},
            )
            for i, name in enumerate(names)
        ),
        ("closet", (0, 1440, 0), (160, 1696, 128), {}),
    )
    panels = (("glow_first", 8), ("glow_later", 48), ("glow_pulse", 88))
    for tag, y in panels:
        m.solid(tag, (152, y, 48), (160, y + 32, 80), "glow")
    m.solid("closet panel", (152, 1456, 40), (160, 1488, 72), "glow")
    m.entity("player_spawn", origin="32 1472 24", angles="0 90 0")
    for tag, y in panels:
        m.volume("emissive_volume", f"{tag} volume", (144, y - 4, 44), (160, y + 36, 84), _tags=tag)
    for index, tag in ((1, "lantern_install"), (2, "lantern_late")):
        m.entity("entity_spawner", origin=f"96 {middle_y(index)} 0", archetype="lantern", count=1, spawned_tags=DEV_ENEMY, _tags=tag)
    for index, name, keys in (
        (3, "late fog", {"tint": "255 0 0", "_tags": "fog_late"}),
        (4, "animated fog", {"_tags": "fog_animated"}),
    ):
        y = room_y(index)
        m.volume("fog_volume", name, (64, y + 16, 0), (144, y + 112, 112), density=0, **FOG, **keys)
    m.light(f"80 {middle_y(4)} 64", 200, 79, "light_dynamic", _tags="one_shot")
    m.entity(
        "billboard_emitter", origin=f"96 {middle_y(5)} 24", sprite="scripted_run_green", rate=30, lifetime=1.0,
        spread=0.3, initial_velocity_y=1.0,
    )
    m.entity("burst", origin=f"96 {middle_y(6)} 56", _tags="burst")
    for index, name, speed in ((7, "carrier", 2), (8, "slider", 8)):
        y = room_y(index)
        m.volume(
            "kinematic_mover", name, (128, y + 88, 48), (144, y + 104, 64), "grey",
            name=name, path=f"{name}_a", speed=speed, move_mode="ping_pong", start_on_spawn=1, _tags=name,
        )
        m.entity("kinematic_waypoint", origin=f"136 {y + 96} 56", name=f"{name}_a", next=f"{name}_b")
        m.entity("kinematic_waypoint", origin=f"136 {y + 32} 56", name=f"{name}_b")
    m.light(f"120 {room_y(7) + 96} 56", 200, 48, "light_dynamic", carrier="carrier")
    for index in (5, 6, 8, 9):
        m.light(f"96 {middle_y(index)} 96", 200, 79, "light_dynamic")
    m.entity("statue", origin=f"112 {room_y(8) + 24} 0", angles="0 180 0", _tags="vanishes", **ENABLED)
    m.entity("changer", origin=f"112 {middle_y(9)} 0", angles="0 180 0", _tags="changer", **ENABLED)
    m.light("80 1680 112", 100, 60)
    for tag, x, y in (
        ("fuse_first", 120, 1504), ("fuse_later", 120, 1568), ("fuse_store", 120, 1632), ("fuse_vanish", 64, 1632),
    ):
        m.entity("fuse", origin=f"{x} {y} 0", _tags=f"fuse {tag}", **ENABLED)
    # The bake only prepares the textures of models that the map itself places.
    for index, model in enumerate(("red-weapon", "blue-weapon", "slab", "actor")):
        m.prop(f"16 {1520 + 40 * index} 24", model)
    return m


def actors():
    m = Map(
        "scripted-run-actors",
        """
Scripted-run capture fixture: skinned things on known ticks of a headless run.
Dark rooms in a row along y, one subject each, joined only by a crawl hole beside
each camera, out of its view. No runtime light reaches past its own room. Each is
128 wide in y, 144 apart, z 0 to 128 and, but for the hall, x 0 to 160. Its camera
stands at x 8, z 64, facing +x.
Room 0, y 0: an actor whose looping clip never rests.
Room 1, y 144: such an actor, spawned mid-run.
Room 2, y 288: a guard who holds a red weapon until a reaction equips a blue one.
Room 3, y 432: a statue in the region of ghost link ramped, disarmed at first.
Room 4, y 576: where link ramped draws its ghosts. Nothing else is in it.
Room 5, y 720: the region of ghost link armed, armed on spawn, empty at first.
Room 6, y 864: where link armed draws its ghosts. Nothing else is in it.
The closet, y 1008, holds the level's one baked light.
Room 11, y 1584: an actor whose animation state only the fuses change.
Room 12, y 1728: a hall 1760 long. The player stands at its near end, facing a
  mast at the far one, more than 40 m off, whose looping clip never rests.
The gallery, x -176 to -16, opens onto the hall's near end, behind the player and
every camera. In it stand the fuses: one-hit NPCs the player shoots to run a
reaction on a chosen tick. The player sees each past the others.
""",
        "Tests: scripted_run_*.rs.",
        data_script="../scripts/scripted-run/actors.luau",
        **DARK,
    )
    names = [
        "swinger", "late statue", "guard", "ramped region", "ramped ghosts", "armed region", "armed ghosts",
    ]
    open_dark = {"floor": "black", "door": True}
    m.rooms(
        *(
            (name, (0, room_y(i), 0), (160, room_y(i) + 128, 128), open_dark)
            for i, name in enumerate(names)
        ),
        ("closet", (0, 1008, 0), (160, 1568, 128), open_dark),
        ("turner", (0, room_y(11), 0), (160, room_y(11) + 128, 128), open_dark),
        ("hall", (0, room_y(12), 0), (1760, room_y(12) + 128, 128), {"floor": "black", "mouth": True}),
    )
    m.shell(
        "gallery", (-176, 1600, 0), (-16, 1984, 128),
        holes={"far": (room_y(12), room_y(12) + 128, 0, 128)}, textures={"floor": "black"},
    )
    m.solid("hall right wall past the turner", (176, room_y(12) - 16, 0), (1760, room_y(12), 128))
    m.entity("player_spawn", origin=f"32 {middle_y(12)} 24", angles="0 0 0")
    for x, index in ((56, 0), (56, 1), (56, 2), (56, 11), (1652, 12)):
        m.light(f"{x} {middle_y(index)} 72", 200, 79, "light_dynamic")
    facing = {"angles": "0 180 0"}
    m.entity("swinger", origin=f"112 {middle_y(0)} 0", **facing, _tags="swinger", **ENABLED)
    m.entity("turner", origin=f"112 {middle_y(11)} 0", **facing, _tags="turner")
    m.entity("mast", origin=f"1708 {middle_y(12)} 0", **facing, _tags="mast", **ENABLED)
    m.entity(
        "entity_spawner", origin=f"112 {middle_y(1)} 0", **facing, archetype="swinger", count=1,
        spawned_tags=f"late_swinger {DEV_ENEMY}", _tags="swinger_late",
    )
    m.entity("guard", origin=f"112 {middle_y(2)} 0", **facing, equipment="red_kit", _tags="guard", **ENABLED)
    m.entity("statue", origin=f"112 {middle_y(3)} 0", **facing, _tags="ghosted", **ENABLED)
    m.entity(
        "entity_spawner", origin=f"112 {middle_y(5)} 0", **facing, archetype="statue", count=1,
        spawned_tags=f"late_ghosted {DEV_ENEMY}", _tags="ghosted_late",
    )
    for index, name, armed in ((3, "ramped", 0), (5, "armed", 1)):
        y = room_y(index)
        m.volume(
            "ghost_link", f"{name} region", (0, y, 0), (160, y + 128, 128), name=name, _tags=name,
            landmark=f"{name}_from", target=f"{name}_to", enabled_on_spawn=armed, ghost_style="plain",
        )
        for end, room in (("from", index), ("to", index + 1)):
            m.entity("teleport_destination", origin=f"80 {middle_y(room)} 40", name=f"{name}_{end}", angles="0 0 0")
    m.light("80 1312 112", 100, 60)
    fuses = ("fuse_spawn", "fuse_equip", "fuse_arm", "fuse_ghost", "fuse_fade", "fuse_cut", "fuse_recut")
    for index, tag in enumerate(fuses):
        m.entity("fuse", origin=f"-128 {middle_y(12) + 48 * (index - 3)} 0", _tags=f"fuse {tag}", **ENABLED)
    # The bake only prepares the textures of models that the map itself places.
    # The mast shares the actor's.
    for index, model in enumerate(("red-weapon", "blue-weapon", "actor")):
        m.prop(f"16 {1088 + 40 * index} 24", model)
    return m


def body():
    m = Map(
        "scripted-run-body",
        """
Scripted-run capture fixture: the shadow of the player's own body. One dark room
under a dynamic spotlight that points straight down. The player's body only
casts shadows, and the slab it holds throws one clear of the body's own. Where
the mod variant spawns the player empty-handed, walking along +x picks the slab
up from the floor. A second room, behind a crawl hole, holds the level's one
baked light, so the level has portals and streams.
""",
        "Test: scripted_run_actors.rs.",
        **DARK,
    )
    m.rooms(
        ("stage", (0, 0, 0), (256, 256, 208), {"door": True}),
        ("side room", (0, 272, 0), (256, 336, 208), {}),
    )
    m.entity("player_spawn", origin="64 128 24", angles="0 0 0", entity_class="shadow_player")
    m.entity(
        "light_dynamic_spot", origin="112 128 200", angles="-90 0 0", light=500, _color=WHITE,
        _falloff_range=400, _cone=40, _cone2=50,
    )
    m.entity("slab", origin="152 128 16")
    m.light("200 312 112", 100, 60)
    m.prop("224 304 24", "slab")
    return m


def profile():
    m = Map(
        "scripted-run-profile",
        """
Scripted-run capture fixture: one view in which every render setting a mod
chooses shows, and the planar mirror a player option chooses.
From left to right behind the pool: a sheen wall for the specular style, a glow
panel past the bloom threshold, a half-opaque ghost. Over the pool, above the
camera's view, hangs an actor only the planar mirror can show in the water.
Camera: 8 128 72, facing +x, pitched 25 degrees down.
The closet, y 272, holds the ghost's member.
""",
        "Test: scripted_run_profile.rs.",
        **DARK,
    )
    # The room's floor is open over the pool, at x 56 to 208, y 32 to 224.
    for name, lo, hi, texture in (
        ("floor near", (-16, -16, -48), (56, 272, 0), "grey"),
        ("floor far", (208, -16, -48), (272, 272, 0), "grey"),
        ("floor right", (56, -16, -48), (208, 32, 0), "grey"),
        ("floor left", (56, 224, -48), (208, 272, 0), "grey"),
        ("pool bed", (56, 32, -48), (208, 224, -32), "black"),
        ("ceiling", (-16, -16, 240), (272, 272, 256), "black"),
        ("near wall", (-16, -16, 0), (0, 272, 240), "black"),
        ("far wall", (256, -16, 0), (272, 272, 240), "black"),
        ("right wall", (0, -16, 0), (256, 0, 240), "black"),
        ("left wall", (24, 256, 0), (256, 272, 240), "black"),
        ("left lintel", (0, 256, 64), (24, 272, 240), "black"),
        ("sheen", (248, 168, 0), (256, 248, 80), "sheen"),
        ("panel", (248, 112, 16), (256, 144, 48), "glow"),
    ):
        m.solid(name, lo, hi, texture)
    w = 16
    x1, y0, y1, z1 = 256, 272, 400, 240
    for name, lo, hi, texture in (
        ("closet floor", (-w, y0 - w, -w), (x1 + w, y1 + w, 0), "grey"),
        ("closet ceiling", (-w, y0 - w, z1), (x1 + w, y1 + w, z1 + w), "black"),
        ("closet near wall", (-w, y0 - w, 0), (0, y1 + w, z1), "black"),
        ("closet far wall", (x1, y0 - w, 0), (x1 + w, y1 + w, z1), "black"),
        ("closet left wall", (0, y1, 0), (x1, y1 + w, z1), "black"),
    ):
        m.solid(name, lo, hi, texture)
    m.entity("player_spawn", origin="32 24 24", angles="0 0 0")
    m.volume("emissive_volume", "panel volume", (240, 108, 12), (256, 148, 52), emissive_max=2)
    m.volume("fluid_volume", "pool", (56, 32, -32), (208, 224, -2), fluid="mirror")
    # Baked: only such lights throw highlights of the specular style.
    m.light("160 176 72", 200, 160)
    m.light("160 128 200", 300, 160, "light_dynamic")
    m.prop("224 128 140", "actor", angles="0 180 0")
    m.entity("statue", origin="224 336 0", angles="0 180 0", **ENABLED)
    m.volume(
        "ghost_link", "region", (160, 280, 0), (256, 392, 128), name="half", landmark="half_from",
        target="half_to", enabled_on_spawn=1, ghost_style="half",
    )
    m.entity("teleport_destination", origin="224 336 40", name="half_from", angles="0 0 0")
    m.entity("teleport_destination", origin="232 56 40", name="half_to", angles="0 0 0")
    m.light("40 384 112", 100, 60)
    return m


def player():
    m = Map(
        "scripted-run-player",
        """
Scripted-run capture fixture: the player's own view and the weapon in it.
The stage, y 0 to 256: the player spawns on a dais, turned toward the left wall,
where an actor throws a shadow of a baked light the renderer promotes. Walking
along +x takes it off the dais, onto the floor, then into a teleporter that turns
it and puts it in the arrival room. What stands in either room differs from any
one place to the next, so no two poses give one picture. A crawl hole joins the
rooms, so the level has portals and streams.
""",
        "Tests: scripted_run_view.rs,\nscripted_run_continuous.rs, scripted_run_video_frames.rs,\nscripted_run_video_poses.rs, scripted_run_video_cuts.rs.",
        **DARK,
    )
    m.shell(
        "stage", (0, 0, 0), (320, 256, 160),
        holes={"left": (256, 304, 0, 64)}, textures={"far": "grey", "left": "grey"},
    )
    m.solid("dais", (0, 0, 0), (96, 256, 32), "grey")
    m.solid("stage panel", (312, 40, 48), (320, 104, 112), "red")
    m.solid("stage block", (208, 208, 0), (240, 240, 56), "grey")
    m.solid("stage panel by the spawn", (24, 248, 72), (64, 256, 96), "glow")
    m.shell(
        "arrival", (0, 272, 0), (320, 464, 160),
        holes={"right": (256, 304, 0, 64)}, textures={"far": "grey", "left": "grey", "right": "grey"},
    )
    m.solid("arrival panel", (96, 456, 40), (144, 464, 104), "red")
    m.solid("arrival block", (40, 416, 0), (72, 448, 72), "black")
    m.entity("player_spawn", origin="48 128 56", angles="0 60 0", entity_class="viewer")
    m.volume("trigger_teleport", "teleporter", (208, 80, 0), (248, 176, 96), name="turnstile", target="arrival")
    m.entity("teleport_destination", origin="200 352 42", angles="0 120 0", name="arrival")
    m.entity("swinger", origin="280 48 0", angles="0 180 0", _tags="swinger", **ENABLED)
    m.prop("144 184 0", "actor", angles="0 180 0")
    # The compiler bakes the textures of placed models alone, so the gun in the
    # player's hand needs one. It hangs in the corner behind the player.
    m.prop("16 16 48", "blue-weapon")
    m.light("160 100 136", 300, 400, _tags="stage_light")
    m.light("100 340 136", 300, 400)
    return m


def promotion():
    m = Map(
        "scripted-run-promotion",
        """
Scripted-run capture fixture: baked lights the renderer promotes to runtime
shadows, each with a skinned receiver throwing one onto a lightmapped face. The
map has no player_spawn, so a run of it has no player.
The pair, y 0 to 192: two lights, as many as may be promoted at once.
The rival, y 208 to 400: one light, which ranks below either of the pair by less
  than the margin a held shadow slot is defended by. Neither of the pair reaches
  this room.
The mirror room, y 416 to 608: a pool, and a light throwing its receiver's shadow
  on the far wall. Its door leads to the side room, y 624 to 800, whose light and
  receiver only a camera at the near end sees.
""",
        "Tests: scripted_run_promotion.rs,\nscripted_run_view.rs, scripted_run_continuous.rs, scripted_run_dump.rs,\nscripted_run_video_camera.rs.",
        **{**DARK, "_lightmap_density": "0.5"},
        entity_shadow_min_range=2,
    )
    crawl = (0, 24, 0, 64)
    m.shell("pair", (0, 0, 0), (256, 192, 128), holes={"left": crawl})
    m.shell("rival", (0, 208, 0), (320, 400, 128), holes={"right": crawl, "left": crawl})
    m.shell(
        "mirror room", (0, 416, 0), (360, 608, 128),
        holes={"right": crawl, "left": (110, 150, 0, 96)}, textures={"far": "grey"},
        pools=[(72, 264, 432, 592, -34)],
    )
    m.shell("side room", (80, 624, 0), (200, 800, 128), holes={"right": (110, 150, 0, 96)})
    for tag, light, reach, receiver in (
        ("pair_near", "100 40 90", 130, "100 76 0"),
        ("pair_far", "170 40 90", 130, "170 76 0"),
        ("rival", "250 248 90", 130, "250 284 0"),
        ("mirrored", "250 560 30", 160, "300 530 0"),
        ("side", "130 760 60", 90, "130 730 0"),
    ):
        m.light(light, 800, reach, _tags=tag)
        m.prop(receiver, "actor", angles="0 0 0")
    m.volume("fluid_volume", "pool", (72, 432, -34), (264, 592, -2), fluid="mirror")
    return m


def pools():
    m = Map(
        "scripted-run-pools",
        """
Scripted-run capture fixture: fluid surfaces, and a promoted light out of view.
The twin room, y 0 to 400: two mirror pools side by side, the left one 8 units
  lower, with an actor hung over each, above every camera's view, that only a
  planar mirror can show. Its right door leads to the fog room, y -184 to -8.
The deep room, y 416 to 608: the player spawns on the near ledge, facing +x, and
  a pool of murk deep enough to cover its eye starts ahead of it.
  A blue panel under the murk is all the player sees from there.
The room behind, x -294 to -16, which the player sees into once it turns: a baked
  light the renderer promotes, whose receiver throws a shadow on the near wall.
  The light reaches no other room.
The corridor leads from the deep room to the far room, x 2016 to 2296, with a
  mirror pool of its own. The twin room has a red panel and the far room a blue one.
""",
        "Tests: scripted_run_isolated.rs,\nscripted_run_continuous.rs, scripted_run_video.rs, scripted_run_video_frames.rs.",
        **DARK,
    )
    m.shell(
        "twin room", (0, 0, 0), (280, 400, 240),
        holes={"right": (130, 180, 0, 96), "left": (0, 24, 0, 64)}, textures={"far": "grey"},
        pools=[(72, 232, 24, 184, -34), (72, 232, 216, 376, -42)],
    )
    m.shell("fog room", (100, -184, 0), (220, -16, 128), holes={"left": (130, 180, 0, 96)})
    m.solid("twin panel", (272, 72, 40), (280, 136, 104), "red")
    m.shell(
        "deep room", (0, 416, 0), (320, 608, 160),
        holes={
            "near": (464, 560, 0, 96),
            "far": (480, 544, 0, 96),
            "right": (0, 24, 0, 64),
        },
        textures={"bed": "grey"},
        pools=[(96, 288, 432, 592, -84)],
    )
    m.shell(
        "room behind", (-294, 408, 0), (-16, 600, 128),
        holes={"far": (464, 560, 0, 96)}, textures={"near": "grey"},
    )
    m.solid("sunk panel", (280, 500, -64), (288, 524, -40), "blue")
    m.shell(
        "corridor", (336, 480, 0), (2000, 544, 96),
        holes={"near": (480, 544, 0, 96), "far": (480, 544, 0, 96)},
    )
    m.shell(
        "far room", (2016, 416, 0), (2296, 608, 240),
        holes={"near": (480, 544, 0, 96)}, textures={"far": "grey"}, pools=[(2088, 2248, 432, 592, -34)],
    )
    m.solid("far panel", (2288, 480, 40), (2296, 544, 104), "blue")
    m.entity("player_spawn", origin="40 512 24", angles="0 0 0")
    for name, lo, hi, fluid in (
        ("right pool", (72, 24, -34), (232, 184, -2), "mirror"),
        ("left pool", (72, 216, -42), (232, 376, -10), "mirror"),
        ("deep pool", (96, 432, -84), (288, 592, -4), "murk"),
        ("far pool", (2088, 432, -34), (2248, 592, -2), "mirror"),
    ):
        m.volume("fluid_volume", name, lo, hi, fluid=fluid)
    m.volume("fog_volume", "fog", (108, -176, 0), (212, -24, 112), density=1, **FOG, tint="0 255 0")
    for y in (104, 296):
        m.prop(f"230 {y} 100", "actor")
    m.prop("-234 482 0", "actor", angles="0 180 0")
    m.light("150 200 150", 1500, 150)
    m.light("160 512 130", 400, 400)
    m.light("-184 452 30", 800, 160, _tags="turned")
    m.light("2150 512 200", 100, 300)
    return m


def approach():
    m = Map(
        "scripted-run-approach",
        """
Scripted-run capture fixture: two rooms a level at rest has not streamed in. The
bake lists for each cell what a player sees from anywhere within 32 m of it, and
both rooms lie past that from the start. Two legs lead there along +x, 36 m and
12 m, through mouths too narrow to see into either room from the first.
The start, x 0 to 128: the player spawns facing +x. As a runner it is in the hall
within 70 ticks.
The hall, x 2076 to 2244: a post stops the player at x 2168.
The entered room, y 176 to 400, on the hall's left, where the player sees into it
  once it turns: a mirror pool, a blue panel and an actor under a baked light. A
  glow panel on its far wall is dark until the fuse blows.
The unseen room, y -448 to -48, on the hall's right: the same with a red panel,
  its actor hung over the pool, and a gloss panel on the right wall, past the
  light, that mirrors the red one.
In each room one surface shows by the lightmap alone, one by SH alone and one by
the room's reflection probe alone.
The closet, y 112 to 240, beside the start and joined to it by a crawl hole, holds
the fuse: a one-hit NPC. The player sees it through the hole, behind them.
""",
        "Tests: scripted_run_residency.rs,\nscripted_run_limiter.rs, scripted_run_video_camera.rs.",
        data_script="../scripts/scripted-run/approach.luau",
        **DARK,
    )
    mouth = (44, 84, 0, 96)
    crawl = (0, 24, 0, 64)
    m.shell("start", (0, 32, 0), (128, 96, 96), holes={"far": mouth, "left": crawl})
    m.shell("closet", (-64, 112, 0), (128, 240, 96), holes={"right": crawl})
    m.shell("first leg", (144, 32, 0), (1560, 96, 96), holes={"near": mouth, "far": mouth})
    m.shell("second leg", (1576, 32, 0), (2060, 96, 96), holes={"near": mouth, "far": mouth})
    m.shell(
        "hall", (2076, -32, 0), (2244, 160, 160),
        holes={"near": mouth, "left": (2128, 2232, 0, 128), "right": (2100, 2140, 0, 64)},
    )
    m.solid("post", (2176, 24, 0), (2192, 104, 32))
    m.shell(
        "entered room", (2088, 176, 0), (2296, 400, 160),
        holes={"right": (2128, 2232, 0, 128)}, textures={"left": "grey"},
        pools=[(2112, 2264, 192, 352, -34)],
    )
    m.solid("entered panel", (2136, 392, 24), (2200, 400, 88), "blue")
    m.solid("glow panel", (2288, 216, 40), (2296, 248, 72), "glow")
    m.shell(
        "unseen room", (2000, -448, 0), (2280, -48, 240),
        holes={"left": (2100, 2140, 0, 64)}, textures={"far": "grey"},
        pools=[(2072, 2232, -424, -264, -34)],
    )
    m.solid("unseen panel", (2272, -376, 40), (2280, -312, 104), "red")
    m.solid("unseen gloss", (2060, -448, 24), (2256, -440, 120), "gloss")
    m.entity("player_spawn", origin="32 64 24", angles="0 0 0", entity_class="runner")
    m.entity("fuse", origin="-20 176 0", _tags="fuse fuse_glow", **ENABLED)
    m.volume("emissive_volume", "glow volume", (2280, 212, 36), (2296, 252, 76), _tags="glow_entered")
    for name, lo, hi in (
        ("entered pool", (2112, 192, -34), (2264, 352, -2)),
        ("unseen pool", (2072, -424, -34), (2232, -264, -2)),
    ):
        m.volume("fluid_volume", name, lo, hi, fluid="mirror")
    m.prop("2238 376 0", "actor", angles="0 90 0")
    m.prop("2230 -344 100", "actor")
    m.light("2188 282 140", 400, 220)
    m.light("2150 -248 150", 1500, 150)
    return m


def range_():
    m = Map(
        "scripted-run-range",
        """
Scripted-run capture fixture: a firing range, for videos of a rocket. The player
stands at the near end facing the far wall, 11 m off, with a launcher in hand. Its
rocket is a green sprite with a blue light, and a hit flashes red; nothing else in
the room has a colour. A crawl hole behind the player leads to a dark closet, so
the level has a portal and streams.
""",
        "Tests: scripted_run_video.rs,\nscripted_run_video_frames.rs, scripted_run_video_camera.rs,\nscripted_run_video_outputs.rs.",
        **DARK,
    )
    grey = {wall: "grey" for wall in ("near", "far", "right", "left")}
    crawl = (0, 24, 0, 64)
    m.shell("range", (0, 0, 0), (480, 256, 160), holes={"left": crawl}, textures=grey)
    m.shell("closet", (0, 272, 0), (96, 336, 96), holes={"right": crawl})
    m.entity("player_spawn", origin="32 128 24", angles="0 0 0", entity_class="rocketeer")
    m.light("160 128 144", 200, 500)
    m.light("400 128 144", 200, 500)
    return m


def slow():
    m = Map(
        "scripted-run-slow",
        """
Scripted-run capture fixture: things in even motion, for videos in slow motion.
The gallery, y 0 to 192: two traps fire along +x, one after the other. The rocket is
  a green sprite with a blue light, flies level and is spent after 3 m. The first
  ends in the open. The second meets the far wall, with a red flash. All along
  their way a ghost link draws them a second time, 60 units up. A camera by the left
  wall, facing -y, sees the flight side on. The player spawns facing the near wall,
  where a green panel that camera does not see shows how their eye moves.
The stage, y 208 to 496, seen from x 8, z 64, facing +x: a red block that slides, a
  magenta enemy that walks to and fro, and one blue particle that rises.
The closet, y 512 to 576, holds the level's one baked light. Crawl holes join the
three, out of every view, so the level has portals and streams.
""",
        "Tests: scripted_run_video_rocket.rs,\nscripted_run_video_poses.rs.",
        **DARK,
    )
    crawl = (0, 24, 0, 64)
    grey = {wall: "grey" for wall in ("far", "right")}
    m.shell("gallery", (0, 0, 0), (320, 192, 160), holes={"left": crawl}, textures=grey)
    m.shell("stage", (0, 208, 0), (256, 496, 160), holes={"right": crawl, "left": crawl})
    m.shell("closet", (0, 512, 0), (96, 576, 96), holes={"right": crawl})
    m.solid("landmark", (0, 56, 52), (8, 72, 68), "green")
    m.entity("player_spawn", origin="64 64 24", angles="0 180 0", entity_class="croucher")
    # A trap that starts with the level fires after its phase, then on each interval.
    for x, tag, phase in ((100, "spent", 0), (240, "striking", 500)):
        m.entity(
            "projectile_trap", origin=f"{x} 64 60", angles="0 0 0", weapon="trap_launcher",
            start_on_spawn=1, phase_ms=phase, interval_ms=60000, _tags=tag,
        )
    m.volume(
        "ghost_link", "flight", (64, 40, 44), (320, 88, 76), name="flight", landmark="flight_from",
        target="flight_to", enabled_on_spawn=1, ghost_style="plain",
    )
    for end, z in (("from", 40), ("to", 100)):
        m.entity("teleport_destination", origin=f"192 64 {z}", name=f"flight_{end}", angles="0 0 0")
    m.volume(
        "kinematic_mover", "slider", (136, 248, 104), (152, 264, 120), "red",
        name="slider", path="slider_a", speed=3, move_mode="ping_pong", start_on_spawn=1, _tags="slider",
    )
    m.entity("kinematic_waypoint", origin="144 256 112", name="slider_a", next="slider_b")
    m.entity("kinematic_waypoint", origin="144 440 112", name="slider_b")
    m.entity("walker", origin="128 440 4", angles="0 -90 0", _tags="walker", **ENABLED)
    m.entity("riser", origin="96 296 8")
    m.light("48 352 100", 400, 300, "light_dynamic")
    m.light("48 544 72", 100, 60)
    # The bake only prepares the textures of models that the map itself places.
    m.prop("72 552 24", "actor")
    return m


MAPS = (effects, actors, body, profile, player, promotion, pools, approach, range_, slow)
