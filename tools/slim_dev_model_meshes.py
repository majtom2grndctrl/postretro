"""Decimate the dev characters from their art-source originals.

From the checkout root:
    blender -b --factory-startup --python-exit-code 1 -P tools/slim_dev_model_meshes.py

Reads `art-source/models/<name>/model.gltf` and writes
`content/dev/models/<name>/model.{gltf,bin}`. Only the mesh changes: the
document, so joint order, rest pose, sockets, hit zones and every `extras`,
carries over as it was. Blender does the edge collapse; it never imports or
exports the glTF, which would reorient bones and drop tags.
"""

import json
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from mathutils.interpolate import poly_3d_calc

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "art-source" / "models"
MODELS = ROOT / "content" / "dev" / "models"

# Model -> groups of (materials collapsed together, triangle target). A target
# of None keeps those materials as they are.
TARGETS = {
    "exo_red": [
        (("Body_MAT", "Exo_MAT"), 6400),
        (("Eye_Spec_MAT", "Eye_MAT"), 360),
        (("Brows_MAT",), None),
    ],
    "mutant": [(("mutant_M",), 6000)],
}
# The arm cannon is the brute with its right hand cut off and a barrel added.
CANNON_SOURCE, CANNON = "mutant", "mutant_arm_cannon"
# Corner normals closer than this (cosine, about 45 degrees) are one smooth surface.
HARD_EDGE = 0.7
# Joints whose skin keeps more of its triangles, and how strongly.
PROTECTED = ("mixamorig:Head",)
PROTECT = 0.012
PROTECT_HEADS = ("exo_red",)

FLOAT, UBYTE, USHORT, UINT = 5126, 5121, 5123, 5125
DTYPES = {5120: np.int8, UBYTE: np.uint8, 5122: np.int16, USHORT: np.uint16,
          UINT: np.uint32, FLOAT: np.float32}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def read(folder):
    doc = json.loads((folder / "model.gltf").read_text(encoding="utf-8-sig"))
    assert len(doc["buffers"]) == 1
    return doc, (folder / doc["buffers"][0]["uri"]).read_bytes()


def accessor(doc, blob, index):
    acc = doc["accessors"][index]
    assert "sparse" not in acc
    view = doc["bufferViews"][acc["bufferView"]]
    dtype, width = DTYPES[acc["componentType"]], WIDTHS[acc["type"]]
    size = dtype().itemsize * width
    stride = view.get("byteStride", size)
    start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    raw = np.frombuffer(blob, np.uint8, stride * (acc["count"] - 1) + size, start)
    rows = np.lib.stride_tricks.sliding_window_view(raw, size)[::stride]
    return rows.reshape(-1).view(dtype).reshape(acc["count"], width)


def unit(values, component_type):
    """A normalized-integer attribute as floats."""
    if component_type == FLOAT:
        return values.astype(np.float64)
    return values.astype(np.float64) / np.iinfo(DTYPES[component_type]).max


def primitives(doc, blob):
    """Each primitive as arrays, with its indices reshaped to triangles."""
    mesh, = doc["meshes"]
    out = []
    for prim in mesh["primitives"]:
        assert prim.get("mode", 4) == 4 and "targets" not in prim
        data = {}
        for name, index in prim["attributes"].items():
            values = accessor(doc, blob, index)
            kind = doc["accessors"][index]["componentType"]
            data[name] = values.astype(np.int64) if name.startswith("JOINTS") else unit(values, kind)
        tris = accessor(doc, blob, prim["indices"]).reshape(-1, 3).astype(np.int64)
        out.append(dict(material=doc["materials"][prim["material"]]["name"], data=data, tris=tris))
    return out


def nearest_facing(tree, point, facing):
    """The nearest source triangle facing the same way as the new one.

    Lips and eyelids fold within millimetres, so the plain nearest triangle is
    often the inner side, and its normal shades the outer one black.
    """
    near = sorted(tree.find_nearest_range(point, 0.03), key=lambda found: found[3])
    for hit, normal, index, _ in near:
        if normal.dot(facing) > 0.3:
            return hit, index
    hit, _, index, _ = tree.find_nearest(point)
    return hit, index


def collapse(parts, target, joint_count, protect=frozenset()):
    """Collapse `parts` as one surface; return each part's new arrays.

    Vertices mostly skinned to a `protect` joint resist the collapse.
    """
    # Weld the vertices the exporter split at UV and normal seams, so the
    # collapse cannot open them.
    welded, points, weights, faces, corners = {}, [], [], [], []
    for slot, part in enumerate(parts):
        data = part["data"]
        lookup = []
        for i, position in enumerate(data["POSITION"]):
            influence = {}
            for j, w in zip(data["JOINTS_0"][i], data["WEIGHTS_0"][i]):
                if w > 0:
                    influence[int(j)] = influence.get(int(j), 0.0) + float(w)
            key = (position.tobytes(), tuple(sorted(influence.items())))
            if key not in welded:
                welded[key] = len(points)
                points.append(position)
                weights.append(influence)
            lookup.append(welded[key])
        for tri in part["tris"]:
            face = [lookup[i] for i in tri]
            if len(set(face)) == 3:
                faces.append(face)
                corners.append((slot, tri))

    mesh = bpy.data.meshes.new("m")
    mesh.from_pydata([tuple(p) for p in points], [], faces)
    assert len(mesh.polygons) == len(faces)
    for slot in range(len(parts)):
        mesh.materials.append(bpy.data.materials.new(f"slot{slot}"))
    uv = mesh.uv_layers.new(name="uv")
    for poly, (slot, tri) in zip(mesh.polygons, corners):
        poly.material_index = slot
        for loop, vertex in zip(poly.loop_indices, tri):
            uv.data[loop].uv = tuple(parts[slot]["data"]["TEXCOORD_0"][vertex])

    obj = bpy.data.objects.new("o", mesh)
    bpy.context.collection.objects.link(obj)
    groups = [obj.vertex_groups.new(name=str(j)) for j in range(joint_count)]
    for index, influence in enumerate(weights):
        for j, w in influence.items():
            groups[j].add([index], w, "REPLACE")

    if target is not None:
        modifier = obj.modifiers.new("d", "DECIMATE")
        modifier.ratio = target / len(faces)
        modifier.use_collapse_triangulate = True
        if protect:
            kept = obj.vertex_groups.new(name="keep")
            for index, influence in enumerate(weights):
                if sum(w for j, w in influence.items() if j in protect) > 0.5:
                    kept.add([index], 0.9, "REPLACE")
            modifier.vertex_group = kept.name
            modifier.invert_vertex_group = True
            modifier.vertex_group_factor = PROTECT
    result = bpy.data.meshes.new_from_object(obj.evaluated_get(bpy.context.evaluated_depsgraph_get()))

    # Normals are the authored ones, sampled from the nearest source triangle
    # of the same material.
    trees = []
    for slot in range(len(parts)):
        own = [n for n, (s, _) in enumerate(corners) if s == slot]
        trees.append((BVHTree.FromPolygons([tuple(p) for p in points], [faces[n] for n in own]), own))

    out = [dict(rows={}, tris=[], POSITION=[], NORMAL=[], TEXCOORD_0=[], JOINTS_0=[], WEIGHTS_0=[])
           for _ in parts]
    result.calc_loop_triangles()
    uvs = result.uv_layers["uv"].data
    for triangle in result.loop_triangles:
        slot = triangle.material_index
        tree, own = trees[slot]
        part = out[slot]
        centre = sum((result.vertices[v].co for v in triangle.vertices), Vector()) / 3.0
        row = []
        for vertex, loop in zip(triangle.vertices, triangle.loops):
            co = result.vertices[vertex].co
            # Probed just inside the face, so a hard edge picks this side's normal.
            hit, found = nearest_facing(tree, co.lerp(centre, 0.02), triangle.normal)
            source_face = own[found]
            _, source_tri = corners[source_face]
            bary = poly_3d_calc([Vector(points[v]) for v in faces[source_face]], hit)
            normal = sum((Vector(parts[slot]["data"]["NORMAL"][i]) * w
                          for i, w in zip(source_tri, bary)), Vector()).normalized()
            coord = uvs[loop].uv
            # One vertex per position and UV, split again only at a hard edge.
            shared = part["rows"].setdefault((vertex, round(coord.x, 5), round(coord.y, 5)), [])
            index = next((i for i in shared
                          if Vector(part["NORMAL"][i]).normalized().dot(normal) > HARD_EDGE), None)
            if index is not None:
                part["NORMAL"][index] = tuple(Vector(part["NORMAL"][index]) + normal)
            else:
                index = len(part["POSITION"])
                shared.append(index)
                part["POSITION"].append(tuple(co))
                part["NORMAL"].append(tuple(normal))
                part["TEXCOORD_0"].append(tuple(coord))
                best = sorted(((g.weight, int(obj.vertex_groups[g.group].name))
                               for g in result.vertices[vertex].groups
                               if g.weight > 1e-4 and g.group < joint_count),
                              reverse=True)[:4]
                assert best, "every vertex stays skinned"
                total = sum(w for w, _ in best)
                best += [(0.0, 0)] * (4 - len(best))
                part["JOINTS_0"].append([j for _, j in best])
                part["WEIGHTS_0"].append([w / total for w, _ in best])
            row.append(index)
        part["tris"].append(row)

    for part in out:
        part["NORMAL"] = [tuple(Vector(n).normalized()) for n in part["NORMAL"]]
    bpy.data.objects.remove(obj)
    return [dict(material=source["material"],
                 data={k: np.array(v) for k, v in part.items() if k not in ("rows", "tris")},
                 tris=np.array(part["tris"], dtype=np.int64))
            for source, part in zip(parts, out)]


def write(folder, doc, blob, parts):
    """Write `doc` with `parts` as its mesh; every other accessor is copied."""
    views, accessors, buffer = [], [], bytearray()

    def add(values, component_type, kind, target=None, **extra):
        raw = np.ascontiguousarray(values, DTYPES[component_type]).tobytes()
        buffer.extend(b"\0" * (-len(buffer) % 4))
        view = dict(buffer=0, byteOffset=len(buffer), byteLength=len(raw))
        if target:
            view["target"] = target
        buffer.extend(raw)
        views.append(view)
        accessors.append(dict(bufferView=len(views) - 1, componentType=component_type,
                              count=len(values), type=kind, **extra))
        return len(accessors) - 1

    copied = {}

    def keep(index):
        if index not in copied:
            old = doc["accessors"][index]
            extra = {k: old[k] for k in ("min", "max", "normalized", "name") if k in old}
            copied[index] = add(accessor(doc, blob, index), old["componentType"], old["type"], **extra)
        return copied[index]

    for skin in doc.get("skins", []):
        skin["inverseBindMatrices"] = keep(skin["inverseBindMatrices"])
    for animation in doc.get("animations", []):
        for sampler in animation["samplers"]:
            sampler["input"], sampler["output"] = keep(sampler["input"]), keep(sampler["output"])

    materials = {m["name"]: i for i, m in enumerate(doc["materials"])}
    prims = []
    for part in parts:
        data = part["data"]
        position = data["POSITION"].astype(np.float32)
        attributes = dict(
            POSITION=add(position, FLOAT, "VEC3", 34962,
                         min=position.min(0).tolist(), max=position.max(0).tolist()),
            NORMAL=add(data["NORMAL"], FLOAT, "VEC3", 34962),
            TEXCOORD_0=add(data["TEXCOORD_0"], FLOAT, "VEC2", 34962),
            JOINTS_0=add(data["JOINTS_0"], UBYTE, "VEC4", 34962),
            WEIGHTS_0=add(data["WEIGHTS_0"], FLOAT, "VEC4", 34962),
        )
        kind = USHORT if len(position) < 65536 else UINT
        indices = add(part["tris"].reshape(-1, 1), kind, "SCALAR", 34963)
        prims.append(dict(attributes=attributes, indices=indices, material=materials[part["material"]]))
    doc["meshes"][0]["primitives"] = prims
    doc["accessors"], doc["bufferViews"] = accessors, views
    name = doc["buffers"][0]["uri"]
    doc["buffers"] = [dict(uri=name, byteLength=len(buffer))]
    (folder / name).write_bytes(bytes(buffer))
    (folder / "model.gltf").write_text(json.dumps(doc, indent="\t") + "\n", encoding="utf-8", newline="\n")
    total = sum(len(p["tris"]) for p in parts)
    print(f"{folder.name}: {total} triangles " + str({p['material']: len(p['tris']) for p in parts}))


def joint_names(doc):
    return [doc["nodes"][i]["name"] for i in doc["skins"][0]["joints"]]


def slim(name):
    doc, blob = read(SOURCE / name)
    parts = primitives(doc, blob)
    joint_count = len(doc["skins"][0]["joints"])
    done = {}
    for materials, target in TARGETS[name]:
        group = [p for p in parts if p["material"] in materials]
        if target is None:
            done.update((p["material"], p) for p in group)
        else:
            protect = frozenset(i for i, n in enumerate(joint_names(doc)) if n in PROTECTED
                                and name in PROTECT_HEADS)
            done.update((p["material"], p)
                        for p in collapse(group, target, joint_count, protect))
    assert len(done) == len(parts)
    result = [done[p["material"]] for p in parts]
    write(MODELS / name, doc, blob, result)
    return result, joint_names(doc)


def cannon(body, body_joints):
    doc, blob = read(SOURCE / CANNON)
    names = joint_names(doc)
    hand = {i for i, n in enumerate(body_joints) if "RightHand" in n}
    part, = body
    data, tris = part["data"], part["tris"]
    on_hand = (data["WEIGHTS_0"] * np.isin(data["JOINTS_0"], list(hand))).sum(1) > 0.5
    tris = tris[~on_hand[tris].any(1)]
    used, tris = np.unique(tris, return_inverse=True)
    data = {k: v[used] for k, v in data.items()}
    remap = np.array([names.index(n) for n in body_joints])
    data["JOINTS_0"] = remap[data["JOINTS_0"]]
    barrel, = (p for p in primitives(doc, blob) if p["material"] != part["material"])
    write(MODELS / CANNON, doc, blob,
          [dict(part, data=data, tris=tris.reshape(-1, 3)), barrel])


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    results = {name: slim(name) for name in TARGETS}
    cannon(*results[CANNON_SOURCE])


if __name__ == "__main__":
    main()
