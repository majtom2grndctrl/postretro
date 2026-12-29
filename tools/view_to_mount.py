"""Bake a rigid first-person weapon view into a static third-person mount.

Usage:
    python tools/view_to_mount.py <view.gltf> --out <rig>.gltf \
        [--barrel X Y Z --up X Y Z] [--rotate-euler X Y Z]

The dev melee views (tools/build_dev_melee.py) are skinned to a grip joint, a moving
part or two on joints below it, which prop_to_gltf.py cannot take. This writes their
rest pose about the grip joint, over the view's own textures. With no axes given it prints the ones it measures: the longest
axis away from the grip, and the widest across it. Solve the rotation with
`postretro solve-weapon-mount` (docs/weapon-mounts.md) and pass it back here.
"""

import argparse
import json
import math
from pathlib import Path

import numpy as np

COMPONENTS = {5121: "<u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def reader(gltf, folder):
    data = (folder / gltf["buffers"][0]["uri"]).read_bytes()

    def read(index):
        accessor = gltf["accessors"][index]
        view = gltf["bufferViews"][accessor["bufferView"]]
        width = WIDTHS[accessor["type"]]
        start = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        values = np.frombuffer(
            data, COMPONENTS[accessor["componentType"]], accessor["count"] * width, start
        )
        return values.reshape(-1, width)

    return read


def rotation(euler_degrees):
    """Blender's XYZ Euler, as the glTF-frame matrix its exporter would bake."""
    x, y, z = (math.radians(angle) for angle in euler_degrees)
    rx = np.array([[1, 0, 0], [0, math.cos(x), -math.sin(x)], [0, math.sin(x), math.cos(x)]])
    ry = np.array([[math.cos(y), 0, math.sin(y)], [0, 1, 0], [-math.sin(y), 0, math.cos(y)]])
    rz = np.array([[math.cos(z), -math.sin(z), 0], [math.sin(z), math.cos(z), 0], [0, 0, 1]])
    to_blender = np.array([[1, 0, 0], [0, 0, -1], [0, 1, 0]])
    return to_blender.T @ rz @ ry @ rx @ to_blender


def measured_axes(points):
    """The longest axis, away from the origin, and the widest across it."""
    centered = points - points.mean(axis=0)
    _, _, axes = np.linalg.svd(centered, full_matrices=False)
    barrel, up = axes[0], axes[1]
    if points.mean(axis=0) @ barrel < 0:
        barrel = -barrel
    if up[1] < 0:
        up = -up
    return barrel, up


def below(gltf, skin, joint):
    """The skin's joints at or under `joint`, as indices into its joint list."""
    nodes, found = [skin["joints"][joint]], set()
    while nodes:
        node = nodes.pop()
        nodes += gltf["nodes"][node].get("children", [])
        if node in skin["joints"]:
            found.add(skin["joints"].index(node))
    return found


def bake(source, out, barrel, up, euler):
    gltf = json.loads(source.read_text())
    read = reader(gltf, source.parent)
    primitive = gltf["meshes"][0]["primitives"][0]
    attributes = primitive["attributes"]
    skin = gltf["skins"][0]
    joints, weights = read(attributes["JOINTS_0"]), read(attributes["WEIGHTS_0"])
    bound = set(joints[weights > 0].tolist())
    grips = [joint for joint in bound if bound <= below(gltf, skin, joint)]
    if len(grips) != 1:
        raise SystemExit(f"{source}: no one joint holds every bound joint {sorted(bound)}")
    inverse_bind = read(skin["inverseBindMatrices"])[grips[0]].reshape(4, 4).T
    grip = np.linalg.inv(inverse_bind.astype(np.float64))[:3, 3]

    points = read(attributes["POSITION"]) - grip
    if barrel is None:
        barrel, up = measured_axes(points)
        print("measured --barrel", *np.round(barrel, 6), "--up", *np.round(up, 6))
    turn = rotation(euler)
    arrays = [
        ((points @ turn.T).astype("<f4"), "VEC3", 34962),
        ((read(attributes["NORMAL"]) @ turn.T).astype("<f4"), "VEC3", 34962),
        (read(attributes["TEXCOORD_0"]), "VEC2", 34962),
        (read(primitive["indices"]), "SCALAR", 34963),
    ]
    data, views, accessors = b"", [], []
    for index, (values, kind, target) in enumerate(arrays):
        chunk = values.tobytes()
        views.append(
            {"buffer": 0, "byteOffset": len(data), "byteLength": len(chunk), "target": target}
        )
        code = next(code for code, name in COMPONENTS.items() if np.dtype(name) == values.dtype)
        accessor = {
            "bufferView": index,
            "componentType": code,
            "count": len(values),
            "type": kind,
        }
        if index == 0:
            accessor["min"] = values.min(axis=0).tolist()
            accessor["max"] = values.max(axis=0).tolist()
        accessors.append(accessor)
        data += chunk + b"\0" * (-len(chunk) % 4)

    mount = {
        "barrel": [round(float(v), 6) for v in barrel],
        "up": [round(float(v), 6) for v in up],
        "euler": list(euler),
    }
    name = source.parent.name
    baked = {
        "asset": {"version": "2.0", "generator": "tools/view_to_mount.py"},
        "scene": 0,
        "scenes": [{"name": "Scene", "nodes": [0]}],
        "nodes": [{"mesh": 0, "name": name, "extras": {"mount": mount}}],
        "meshes": [
            {
                "name": name,
                "primitives": [
                    {
                        "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                        "indices": 3,
                        "material": 0,
                    }
                ],
            }
        ],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(data), "uri": out.with_suffix(".bin").name}],
        **{key: gltf[key] for key in ("materials", "textures", "images", "samplers")},
    }
    out.write_text(json.dumps(baked, indent=2) + "\n")
    out.with_suffix(".bin").write_bytes(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("view", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--barrel", type=float, nargs=3)
    parser.add_argument("--up", type=float, nargs=3)
    parser.add_argument("--rotate-euler", type=float, nargs=3, default=[0.0, 0.0, 0.0])
    options = parser.parse_args()
    if (options.barrel is None) != (options.up is None):
        parser.error("--barrel and --up go together")
    bake(options.view, options.out, options.barrel, options.up, options.rotate_euler)


if __name__ == "__main__":
    main()
