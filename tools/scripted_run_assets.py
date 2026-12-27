"""The textures, sprites and models of the scripted-run capture fixtures.

Imported by `gen_scripted_run_fixtures.py`, which is the script to run.
"""

import base64
import json
import math
import struct

from PIL import Image

# --- Textures ----------------------------------------------------------------

# World faces. Black takes no light, so what glows or is lit stands out.
WORLD_TEXTURES = {
    "black": (0, 0, 0),
    "grey": (188, 188, 188),
    "glow": (0, 0, 0),
    "glow_e": (255, 255, 255),
    "sheen": (60, 60, 60),
    "sheen_s": (255, 255, 255),
    # A mirror for its room's reflection probe, which is all it shows.
    "gloss": (0, 0, 0),
    "gloss_s": (255, 255, 255),
    "gloss_p": (255, 255, 255),
    "gloss_t": (255, 255, 255),
    "red": (0, 0, 0),
    "red_e": (255, 0, 0),
    "blue": (0, 0, 0),
    "blue_e": (0, 0, 255),
    "green": (0, 0, 0),
    "green_e": (0, 255, 0),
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

# What a joint of each name is to the engine.
JOINT_EXTRAS = {
    "hand": {"socket": "hand"},
    "grip_r": {"socket": "grip_r"},
    "palm_r": {"socket": "palm_r"},
    "upper_arm": {"poseMask": "armR"},
    "forearm": {"poseMask": "armR"},
    "arm_hand": {"poseMask": "handR"},
}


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
    joints: (name, translation, parent index or None) each; `JOINT_EXTRAS` tags some.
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
            if joint_name in JOINT_EXTRAS:
                node["extras"] = JOINT_EXTRAS[joint_name]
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
    # Its reload clip alone takes the cube from the right of its origin to the left,
    # with the grip behind it.
    "clip-weapon": {
        "boxes": [((0.1, -0.2, -0.2), (0.5, 0.2, 0.2), "blue", 1)],
        "joints": [
            ("weapon", (0, 0, 0), None),
            ("receiver", (0, 0, 0), 0),
            ("grip_r", (0.3, 0, 0.2), 1),
        ],
        "clips": [("reload", 1, [0, 0.5, 1], [0, 170, 0])],
    },
    # One right arm, reaching ahead from beside the eye.
    "arms": {
        "boxes": [
            ((0.15, -0.35, -0.8), (0.25, -0.25, 0), "magenta", 1),
            ((0.15, -0.35, -1.6), (0.25, -0.25, -0.8), "magenta", 2),
        ],
        "joints": [
            ("shoulders", (0, 0, 0), None),
            ("upper_arm", (0.2, -0.3, 0), 0),
            ("forearm", (0, 0, -0.8), 1),
            ("arm_hand", (0, 0, -0.8), 2),
            ("palm_r", (0, 0, -0.05), 3),
        ],
        "clips": [("hold", 0, [0, 1], [0, 0])],
    },
    "slab": cube(0.4, "body"),
}
