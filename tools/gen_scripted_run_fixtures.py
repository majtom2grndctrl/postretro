#!/usr/bin/env python3
"""Generate the content of the scripted-run capture fixtures.

Writes `content/dev/maps/scripted-run-*.map`, the models in
`content/dev/models/scripted-run/`, the textures in
`content/dev/textures/scripted-run/` and the sprites in
`content/dev/textures/scripted_run_*/`. The scripts in
`content/dev/scripts/scripted-run/` are written by hand.
`content/dev/maps/scripted-run.README.md` says what the content is for.

The output is committed; the tests load it and never run this script. Do not
edit the output by hand.

Usage
-----
    python3 tools/gen_scripted_run_fixtures.py
    python3 tools/gen_scripted_run_fixtures.py --out <another content root>

Needs Pillow (tools/requirements.txt). The same input gives the same maps and
models byte for byte, and the same pixels; PNG bytes can differ between zlib
builds. Its test runs with
`python3 -m unittest discover -s tools/tests -p test_gen_scripted_run_fixtures.py`.
"""

import argparse
import base64
import json
import math
import struct
from pathlib import Path

from PIL import Image

REPO = Path(__file__).resolve().parents[1]

# --- Textures ----------------------------------------------------------------

# World faces. Black takes no light, so what glows or is lit stands out.
WORLD_TEXTURES = {
    "black": (0, 0, 0),
    "grey": (188, 188, 188),
    "glow": (0, 0, 0),
    "glow_e": (255, 255, 255),
    "sheen": (60, 60, 60),
    "sheen_s": (255, 255, 255),
    "red": (0, 0, 0),
    "red_e": (255, 0, 0),
    "blue": (0, 0, 0),
    "blue_e": (0, 0, 255),
}
MODEL_TEXTURES = {
    "body": (120, 120, 120),
    "magenta": (255, 0, 255),
    "red": (255, 0, 0),
    "blue": (0, 0, 255),
}
# Billboards draw white whatever `color` they author, so each hue has a sprite
# of its own.
SPRITES = {
    "scripted_run_green": (0, 255, 0),
    "scripted_run_blue": (0, 0, 255),
}


def write_textures(content):
    for folder, size, textures in (
        ("textures", 64, WORLD_TEXTURES),
        ("models", 4, MODEL_TEXTURES),
    ):
        out = content / folder / "scripted-run"
        out.mkdir(parents=True, exist_ok=True)
        for name, rgb in textures.items():
            image = Image.new("RGBA", (size, size), (*rgb, 255))
            image.save(out / f"{name}.png", optimize=True)
    for name, rgb in SPRITES.items():
        out = content / "textures" / name
        out.mkdir(parents=True, exist_ok=True)
        Image.new("RGBA", (16, 16), (*rgb, 255)).save(out / f"{name}_00.png", optimize=True)


# --- Models ------------------------------------------------------------------

FLOAT, U16, U8 = 5126, 5123, 5121


def box_mesh(lo, hi):
    """Positions, normals, UVs and indices of an axis-aligned box."""
    positions, normals, uvs, indices = [], [], [], []
    for axis in range(3):
        u_axis, v_axis = (axis + 1) % 3, (axis + 2) % 3
        for side in (0, 1):
            normal = [0, 0, 0]
            normal[axis] = 1 if side else -1
            corners = [(0, 0), (1, 0), (1, 1), (0, 1)]
            if not side:
                corners.reverse()
            base = len(positions)
            for u, v in corners:
                point = [0, 0, 0]
                point[axis] = (lo, hi)[side][axis]
                point[u_axis] = (lo, hi)[u][u_axis]
                point[v_axis] = (lo, hi)[v][v_axis]
                positions.append([float(value) for value in point])
                normals.append(normal)
                uvs.append([u, v])
            indices += [base + i for i in (0, 1, 2, 0, 2, 3)]
    return positions, normals, uvs, indices


class Buffer:
    """The one buffer of a glTF, with a view and an accessor for each `add`."""

    def __init__(self):
        self.data = bytearray()
        self.views = []
        self.accessors = []

    def add(self, rows, component, kind, bounds=False):
        """Appends `rows` and returns their accessor's index."""
        rows = [row if isinstance(row, (list, tuple)) else [row] for row in rows]
        flat = [value for row in rows for value in row]
        self.data += bytes(-len(self.data) % 4)
        offset = len(self.data)
        code = {FLOAT: "f", U16: "H", U8: "B"}[component]
        self.data += struct.pack(f"<{len(flat)}{code}", *flat)
        self.views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(self.data) - offset})
        accessor = {
            "bufferView": len(self.views) - 1,
            "componentType": component,
            "count": len(rows),
            "type": kind,
        }
        if bounds:
            accessor["min"] = [min(column) for column in zip(*rows)]
            accessor["max"] = [max(column) for column in zip(*rows)]
        self.accessors.append(accessor)
        return len(self.accessors) - 1


def write_model(content, name, boxes, joints=(), clips=()):
    """Writes one model of solid boxes.

    boxes:  (lo, hi, texture, joint) each.
    joints: (name, translation, parent index or None) each. `hand` is a socket.
    clips:  (name, joint, times, angles in degrees about +Z) each.
    """
    buffer = Buffer()
    images, materials, primitives = [], [], []
    for lo, hi, image, joint in boxes:
        if image not in images:
            images.append(image)
            materials.append({
                "name": image,
                "pbrMetallicRoughness": {
                    "baseColorTexture": {"index": len(images) - 1},
                    "metallicFactor": 0,
                    "roughnessFactor": 1,
                },
            })
        positions, normals, uvs, indices = box_mesh(lo, hi)
        attributes = {
            "POSITION": buffer.add(positions, FLOAT, "VEC3", bounds=True),
            "NORMAL": buffer.add(normals, FLOAT, "VEC3"),
            "TEXCOORD_0": buffer.add(uvs, FLOAT, "VEC2"),
        }
        if joints:
            count = len(positions)
            attributes["JOINTS_0"] = buffer.add([[joint, 0, 0, 0]] * count, U8, "VEC4")
            attributes["WEIGHTS_0"] = buffer.add([[1.0, 0.0, 0.0, 0.0]] * count, FLOAT, "VEC4")
        primitives.append({
            "attributes": attributes,
            "indices": buffer.add(indices, U16, "SCALAR"),
            "material": images.index(image),
        })

    nodes = [{"name": "mesh_node", "mesh": 0}]
    scene = [0]
    skinned = {}
    if joints:
        nodes[0]["skin"] = 0
        first = len(nodes)
        for joint_name, translation, _ in joints:
            node = {"name": joint_name, "translation": list(translation)}
            if joint_name == "hand":
                node["extras"] = {"socket": joint_name}
            nodes.append(node)
        world, inverse_binds = [], []
        for index, (_, translation, parent) in enumerate(joints):
            origin = world[parent] if parent is not None else (0, 0, 0)
            at = [offset + base for offset, base in zip(translation, origin)]
            world.append(at)
            inverse_binds.append(
                [1.0, 0, 0, 0, 0, 1.0, 0, 0, 0, 0, 1.0, 0, -at[0], -at[1], -at[2], 1.0]
            )
            if parent is None:
                scene.append(first + index)
            else:
                nodes[first + parent].setdefault("children", []).append(first + index)
        skinned["skins"] = [{
            "joints": [first + index for index in range(len(joints))],
            "inverseBindMatrices": buffer.add(inverse_binds, FLOAT, "MAT4"),
        }]
        skinned["animations"] = []
        for clip, joint, times, angles in clips:
            halves = [math.radians(angle) / 2 for angle in angles]
            turns = [[0.0, 0.0, math.sin(half), math.cos(half)] for half in halves]
            sampler = {
                "input": buffer.add([float(time) for time in times], FLOAT, "SCALAR", bounds=True),
                "output": buffer.add(turns, FLOAT, "VEC4"),
                "interpolation": "LINEAR",
            }
            channel = {"sampler": 0, "target": {"node": first + joint, "path": "rotation"}}
            skinned["animations"].append(
                {"name": clip, "samplers": [sampler], "channels": [channel]}
            )

    encoded = base64.b64encode(bytes(buffer.data)).decode()
    document = {
        "asset": {"version": "2.0", "generator": "tools/gen_scripted_run_fixtures.py"},
        "scene": 0,
        "scenes": [{"nodes": scene}],
        "nodes": nodes,
        "meshes": [{"primitives": primitives}],
        "materials": materials,
        "textures": [{"source": index} for index in range(len(images))],
        "images": [{"uri": f"{image}.png"} for image in images],
        "accessors": buffer.accessors,
        "bufferViews": buffer.views,
        "buffers": [{
            "byteLength": len(buffer.data),
            "uri": "data:application/octet-stream;base64," + encoded,
        }],
        **skinned,
    }
    path = content / "models" / "scripted-run" / f"{name}.gltf"
    path.write_text(json.dumps(document, separators=(",", ":")) + "\n")


ARM, HAND = 1, 2
SKELETON = [("root", (0, 0, 0), None), ("arm", (0, 1.0, 0), 0), ("hand", (-0.45, 0.6, 0), 0)]


def swinging(paddle):
    """A post whose paddle turns about a point 1 m up. The paddle rests along +X,
    where only the clip `right` puts it."""
    return {
        "boxes": [
            ((-0.15, 0, -0.15), (0.15, 1, 0.15), "body", 0),
            (*paddle, "magenta", ARM),
        ],
        "joints": SKELETON,
        "clips": [
            ("hold", ARM, [0, 1], [90, 90]),
            ("swing", ARM, [0, 0.5, 1], [90, 180, 90]),
            ("right", ARM, [0, 1], [0, 0]),
            ("left", ARM, [0, 1], [150, 150]),
        ],
    }


def cube(half, texture):
    return {"boxes": [((-half,) * 3, (half,) * 3, texture, 0)]}


MODELS = {
    "actor": swinging(((0, 0.9, -0.1), (0.8, 1.1, 0.1))),
    # Its paddle is large enough to read from more than 40 m off.
    "mast": swinging(((0, 0.75, -0.1), (1.5, 1.25, 0.1))),
    # The player's body: a thin post, so a held slab's shadow stands clear of it.
    "player-body": {
        "boxes": [((-0.1, 0, -0.1), (0.1, 1.6, 0.1), "body", 0)],
        "joints": [("root", (0, 0, 0), None), ("hand", (0.7, 1.0, 0), 0)],
        "clips": [("stand", 0, [0, 1], [0, 0])],
    },
    "red-weapon": cube(0.2, "red"),
    "blue-weapon": cube(0.2, "blue"),
    "slab": cube(0.4, "body"),
}

# --- Maps --------------------------------------------------------------------

TEXTURES = "scripted-run/"
MODEL_ROOT = "models/scripted-run/"
# Texture scale of the brushes whose texels must show in a picture, by name.
TEXTURE_SCALE = {"sheen": 8, "pool": 4}
WHITE = "255 255 255"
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


def brush(name, lo, hi, texture):
    """An axis-aligned solid box as a Standard-format brush. `texture` names
    every face, or is a pair for the others and the top."""
    (x0, y0, z0), (x1, y1, z1) = lo, hi
    planes = [
        ((x0, y1, z0), (x0, y0, z1), (x0, y0, z0)),
        ((x0, y0, z1), (x1, y0, z0), (x0, y0, z0)),
        ((x0, y0, z0), (x1, y1, z0), (x0, y1, z0)),
        ((x0, y1, z1), (x1, y0, z1), (x0, y0, z1)),
        ((x1, y1, z1), (x0, y1, z1), (x0, y1, z0)),
        ((x1, y0, z0), (x1, y1, z1), (x1, y1, z0)),
    ]
    sides, top = (texture, texture) if isinstance(texture, str) else texture
    scale = TEXTURE_SCALE.get(name, 1)
    lines = [f"// brush {name}", "{"]
    for index, plane in enumerate(planes):
        points = " ".join("( %g %g %g )" % point for point in plane)
        face = top if index == 3 else sides
        lines.append(f"{points} {TEXTURES}{face} 0 0 0 {scale} {scale}")
    return lines + ["}"]


class Map:
    """One map in the making. `header` becomes its comment, `world` the
    worldspawn's own keys."""

    def __init__(self, name, header, tests, **world):
        self.name = name
        self.header = f"""{header.strip()}
Mod: crates/postretro/tests/fixtures/scripted-run-mod. {tests}
Generated by tools/gen_scripted_run_fixtures.py. Edit that, not this file.
Map units, 1 unit = 0.0254 m. Engine x = -y, y = z, z = -x."""
        self.world = {
            "wad": "",
            "_tb_mod": "dev",
            "_tb_def": "external:../../../sdk/TrenchBroom/postretro.fgd",
            **world,
        }
        self.brushes = []
        self.entities = []

    def solid(self, name, lo, hi, texture="black"):
        self.brushes += brush(name, lo, hi, texture)

    def entity(self, classname, /, **keys):
        self.entities.append((classname, [], keys))

    def volume(self, classname, label, lo, hi, texture="black", /, **keys):
        self.entities.append((classname, brush(label, lo, hi, texture), keys))

    def light(self, origin, light, reach, classname="light", **keys):
        self.entity(
            classname, origin=origin, light=light, _color=WHITE, _falloff_range=reach, **keys
        )

    def prop(self, origin, model, **keys):
        self.entity("prop_mesh", origin=origin, **keys, model=f"{MODEL_ROOT}{model}.gltf")

    def rooms(self, *rooms, wall=16):
        """Boxes in a row along y that share their side walls. Each is
        (name, lo, hi, keys): `floor` and `back` name textures, and `door` cuts
        a crawl hole at the near end of the left wall, outside the view of a
        camera there."""
        for index, (name, lo, hi, keys) in enumerate(rooms):
            (x0, y0, z0), (x1, y1, z1) = lo, hi
            w = wall
            self.solid(f"{name} floor", (x0 - w, y0 - w, z0 - w), (x1 + w, y1 + w, z0), keys.get("floor", "grey"))
            self.solid(f"{name} ceiling", (x0 - w, y0 - w, z1), (x1 + w, y1 + w, z1 + w))
            self.solid(f"{name} near wall", (x0 - w, y0 - w, z0), (x0, y1 + w, z1))
            self.solid(f"{name} far wall", (x1, y0 - w, z0), (x1 + w, y1 + w, z1), keys.get("back", "black"))
            if keys.get("door"):
                self.solid(f"{name} left wall", (x0 + 24, y1, z0), (x1, y1 + w, z1))
                self.solid(f"{name} left lintel", (x0, y1, 64), (x0 + 24, y1 + w, z1))
            else:
                self.solid(f"{name} left wall", (x0, y1, z0), (x1, y1 + w, z1))
            if index == 0:
                self.solid(f"{name} right wall", (x0, y0 - w, z0), (x1, y0, z1))

    def shell(self, name, lo, hi, holes=None, textures=None, pools=()):
        """A box with walls of its own, 8 thick.

        holes:    for a wall (`near`, `far`, `right`, `left`), the span it is
                  open over along the wall, and up it.
        textures: for a wall, `floor` or `bed`, its texture; black by default,
                  the floor grey.
        pools:    (x0, x1, y0, y1, bed) pits in the floor, in a row along y.
        """
        thick = 8
        holes = holes or {}
        textures = textures or {}
        (x0, y0, z0), (x1, y1, z1) = lo, hi
        self.solid(
            f"{name} ceiling",
            (x0 - thick, y0 - thick, z1),
            (x1 + thick, y1 + thick, z1 + thick),
        )
        across = {
            "near": (x0 - thick, x0),
            "far": (x1, x1 + thick),
            "right": (y0 - thick, y0),
            "left": (y1, y1 + thick),
        }
        for wall, (inner, outer) in across.items():
            along_x = wall in ("right", "left")
            start, end = (x0 - thick, x1 + thick) if along_x else (y0, y1)

            def put(part, a0, a1, b0, b1):
                if a1 <= a0 or b1 <= b0:
                    return
                if along_x:
                    low, high = (a0, inner, b0), (a1, outer, b1)
                else:
                    low, high = (inner, a0, b0), (outer, a1, b1)
                self.solid(f"{name} {wall} wall{part}", low, high, textures.get(wall, "black"))

            if wall not in holes:
                put("", start, end, z0, z1)
                continue
            a0, a1, b0, b1 = holes[wall]
            put(" before hole", start, a0, z0, z1)
            put(" past hole", a1, end, z0, z1)
            put(" over hole", a0, a1, b1, z1)
            put(" under hole", a0, a1, z0, b0)

        floor = textures.get("floor", "grey")
        left, right = y1 + thick, y0 - thick
        if not pools:
            self.solid(f"{name} floor", (x0 - thick, right, z0 - thick), (x1 + thick, left, z0), floor)
            return
        # Its cut sides would show through a pool.
        floor = ("black", floor)
        deep = min(pool[4] for pool in pools) - thick
        near, far = pools[0][:2]
        self.solid(f"{name} floor near", (x0 - thick, right, deep), (near, left, z0), floor)
        self.solid(f"{name} floor far", (far, right, deep), (x1 + thick, left, z0), floor)
        for index, (_, _, start, end, bed) in enumerate(pools):
            self.solid(f"{name} floor beside pool {index}", (near, right, deep), (far, start, z0), floor)
            self.solid(f"{name} bed {index}", (near, start, deep), (far, end, bed), textures.get("bed", "black"))
            right = end
        self.solid(f"{name} floor beside pools", (near, right, deep), (far, left, z0), floor)

    def write(self, content):
        lines = ["// Game: Postretro", "// Format: Standard"]
        lines += [f"// {line}" for line in self.header.split("\n")]
        entities = [("worldspawn", self.brushes, self.world), *self.entities]
        for index, (classname, brushes, keys) in enumerate(entities):
            lines += [f"// entity {index}", "{", f'"classname" "{classname}"']
            lines += [f'"{key}" "{value}"' for key, value in keys.items()]
            lines += [*brushes, "}"]
        for line in lines:
            # The parser reads these inside a comment too.
            assert not line.startswith("//") or not set(line) & set('{}"'), line
        path = content / "maps" / f"{self.name}.map"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(lines) + "\n")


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
Room 8, y 1152: a lit block sliding fast, and an actor a shot removes.
Room 9, y 1296: an actor that changes animation state on its own.
The closet, y 1440, holds the level's one baked light and the fuses: one-hit
NPCs a scripted shot kills to run a reaction on a chosen tick. The player stands
in it too, seen by no camera. Fired along +x, it looks at a glowing panel.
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
    for index, tag in enumerate(("fuse_first", "fuse_later", "fuse_store")):
        m.entity("fuse", origin=f"120 {1504 + 64 * index} 0", _tags=f"fuse {tag}", **ENABLED)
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
The closet, y 1008, holds the level's one baked light and the fuses: one-hit NPCs
a scripted shot kills to run a reaction on a chosen tick.
Room 11, y 1584: an actor whose animation state only the fuses change.
Room 12, y 1728: a hall 1760 long. The player stands at its near end, facing a
  mast at the far one, more than 40 m off, whose looping clip never rests.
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
        ("hall", (0, room_y(12), 0), (1760, room_y(12) + 128, 128), {"floor": "black"}),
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
        m.entity("fuse", origin=f"120 {1072 + 64 * index} 0", _tags=f"fuse {tag}", **ENABLED)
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
        "Tests: scripted_run_view.rs,\nscripted_run_continuous.rs.",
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
        "Tests: scripted_run_promotion.rs,\nscripted_run_view.rs, scripted_run_continuous.rs, scripted_run_dump.rs.",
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
        "Tests: scripted_run_isolated.rs,\nscripted_run_continuous.rs.",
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
  once it turns: a mirror pool, a blue panel and an actor under a baked light.
The unseen room, y -448 to -48, on the hall's right: the same with a red panel,
  its actor hung over the pool.
In each room one surface shows by the lightmap alone, one by SH alone and one by
the room's reflection probe alone.
""",
        "Tests: scripted_run_residency.rs.",
        **DARK,
    )
    mouth = (44, 84, 0, 96)
    m.shell("start", (0, 32, 0), (128, 96, 96), holes={"far": mouth})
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
    m.shell(
        "unseen room", (2000, -448, 0), (2280, -48, 240),
        holes={"left": (2100, 2140, 0, 64)}, textures={"far": "grey"},
        pools=[(2072, 2232, -424, -264, -34)],
    )
    m.solid("unseen panel", (2272, -376, 40), (2280, -312, 104), "red")
    m.entity("player_spawn", origin="32 64 24", angles="0 0 0", entity_class="runner")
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


MAPS = (effects, actors, body, profile, player, promotion, pools, approach)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--out", type=Path, default=REPO / "content" / "dev", help="content root to write into")
    content = parser.parse_args().out
    write_textures(content)
    for name, model in MODELS.items():
        write_model(content, name, **model)
    for build in MAPS:
        build().write(content)


if __name__ == "__main__":
    main()
