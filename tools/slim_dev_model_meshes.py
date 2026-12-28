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

SKIN_AND_ARMOUR = ("Body_MAT", "Exo_MAT")
# Model -> groups of (materials collapsed together, triangle target). A target
# of None keeps those materials as they are.
TARGETS = {
    "exo_red": [
        (SKIN_AND_ARMOUR, 7600),
        (("Eye_Spec_MAT", "Eye_MAT"), 360),
        (("Brows_MAT",), None),
    ],
    "mutant": [(("mutant_M",), 6000)],
}
# The arm cannon is the brute with its right hand cut off and a barrel added.
CANNON_SOURCE, CANNON = "mutant", "mutant_arm_cannon"
# Corner normals closer than this (cosine, about 45 degrees) are one smooth surface.
HARD_EDGE = 0.7
# exo_red is seen in close-up, so its head and chest resist the collapse: how
# strongly overall, and the share of that each joint's vertices get.
RESIST = 0.03
HEAD = {"mixamorig:Head": 0.9, "mixamorig:Neck": 0.9}
CHEST = {"mixamorig:Spine1": 0.1, "mixamorig:Spine2": 0.1,
         "mixamorig:LeftShoulder": 0.1, "mixamorig:RightShoulder": 0.1}
# Joints whose buried triangles go before the collapse. The mouth cavity wastes
# the budget, and the skin under the chest plate pokes out through it. Both move
# with what covers them.
BURIED = ("mixamorig:Head", "mixamorig:Spine1", "mixamorig:Spine2")
# A triangle is buried when at most this many of RAYS directions reach open air.
RAYS, BURIED_RAYS = 200, 8
# Faces meeting more sharply than this (cosine, 60 degrees) make a fold.
FOLD = 0.5
# A detached piece of at most this many triangles is a bolt or the like.
SMALL = 50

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


def position_ids(data):
    """One id per distinct position, shared by the vertices split at a seam."""
    return np.unique(data["POSITION"], axis=0, return_inverse=True)[1].reshape(-1)


def held(data, joints):
    """Which vertices are mostly skinned to `joints`."""
    return (data["WEIGHTS_0"] * np.isin(data["JOINTS_0"], list(joints))).sum(1) > 0.5


def rims(part):
    """Which vertices lie on a UV seam or an open edge."""
    ids, tris = position_ids(part["data"]), part["tris"]
    # An edge is whole when two triangles share it with the same UVs.
    corner = np.unique(np.column_stack([ids, part["data"]["TEXCOORD_0"].round(5)]),
                       axis=0, return_inverse=True)[1].reshape(-1)
    edges = np.sort(corner[tris[:, [0, 1, 1, 2, 2, 0]]].reshape(-1, 2), axis=1)
    pairs, uses = np.unique(edges, axis=0, return_counts=True)
    return np.isin(ids, ids[np.isin(corner, pairs[uses == 1])])


def folds(part):
    """Which vertices lie on a sharp fold, such as a lip or a nostril."""
    points, tris = part["data"]["POSITION"], part["tris"]
    ids = position_ids(part["data"])
    a, b, c = points[tris].transpose(1, 0, 2)
    normals = np.cross(b - a, c - a)
    normals /= np.maximum(np.linalg.norm(normals, axis=1), 1e-12)[:, None]
    sides, found = {}, set()
    for tri, normal in zip(ids[tris], normals):
        for edge in ((tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])):
            if normal @ sides.setdefault(tuple(sorted(edge)), normal) < FOLD:
                found.update(edge)
    return np.isin(ids, list(found))


def small_pieces(part):
    """Which vertices belong to a detached piece of a few triangles, such as a bolt."""
    ids = position_ids(part["data"])
    faces, piece = ids[part["tris"]], np.arange(ids.max() + 1)
    while True:
        lowest = piece.copy()
        np.minimum.at(lowest, faces, piece[faces].min(1)[:, None])
        if (lowest == piece).all():
            return (np.bincount(piece[faces[:, 0]], minlength=len(piece)) <= SMALL)[piece[ids]]
        piece = lowest


def drop_buried(parts, joints):
    """Drop the triangles on `joints` that cannot be seen from outside `parts`."""
    points = np.concatenate([p["data"]["POSITION"] for p in parts])
    starts = np.cumsum([0] + [len(p["data"]["POSITION"]) for p in parts])
    faces = np.concatenate([p["tris"] + s for p, s in zip(parts, starts)])
    tree = BVHTree.FromPolygons(points.tolist(), faces.tolist())
    rays = np.random.default_rng(0).normal(size=(RAYS, 3))
    rays /= np.linalg.norm(rays, axis=1)[:, None]

    def seen(tri):
        clear = 0
        a, b, c = points[tri]
        normal = Vector(np.cross(b - a, c - a)).normalized()
        centre = Vector((a + b + c) / 3)
        for ray in map(Vector, rays):
            side = ray.dot(normal)
            # Both sides count: the material is double-sided.
            if abs(side) > 0.02:
                start = centre + normal * (1e-4 if side > 0 else -1e-4)
                clear += tree.ray_cast(start, ray)[0] is None
        return clear > BURIED_RAYS

    out = []
    for part, start in zip(parts, starts):
        tris, ids = part["tris"], position_ids(part["data"])
        shown = ~held(part["data"], joints)[tris].all(1)
        shown[~shown] = [seen(tri + start) for tri in tris[~shown]]
        # Keep one hidden ring as well, so no cut edge shows through a gap.
        edge = np.isin(ids[tris], ids[tris[shown]]).any(1)
        out.append(dict(part, tris=tris[edge]))
    return out


def pinned(part, head, chest):
    """Which vertices the collapse must leave alone.

    It ignores UV borders and does not know which layer lies on top. Without
    this the skin shows through the edge of the forehead patch, the neck picks
    up specks of another UV island, the lips tear and the nostrils close, gaps
    open between the chest pads and the plate, and the bolts crumple.
    """
    rim, tris = rims(part), part["tris"]
    around = np.zeros(len(rim), bool)
    around[tris[(rim | folds(part))[tris].any(1)]] = True
    return (around & held(part["data"], head)
            | (rim | small_pieces(part)) & held(part["data"], chest))


def collapse(parts, target, joint_count, head=None, chest=None):
    """Collapse `parts` as one surface; return each part's new arrays.

    `head` and `chest` map the joints whose skin resists the collapse to how much.
    """
    resist = {**(head or {}), **(chest or {})}
    locked = set()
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
        if resist:
            locked.update(lookup[i] for i in np.flatnonzero(pinned(part, head, chest)))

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
        if resist:
            kept = obj.vertex_groups.new(name="keep")
            for index, influence in enumerate(weights):
                joint = max(influence, key=influence.get)
                # Full weight at both ends is what stops an edge from collapsing.
                share = 1.0 if index in locked else resist.get(joint, 0.0)
                if share:
                    kept.add([index], share, "REPLACE")
            modifier.vertex_group = kept.name
            modifier.invert_vertex_group = True
            modifier.vertex_group_factor = RESIST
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
    index = {n: i for i, n in enumerate(joint_names(doc))}
    done = {}
    for materials, target in TARGETS[name]:
        group = [p for p in parts if p["material"] in materials]
        if target is None:
            done.update((p["material"], p) for p in group)
        else:
            head = chest = None
            if materials == SKIN_AND_ARMOUR:
                group = drop_buried(group, [index[n] for n in BURIED])
                head, chest = ({index[n]: w for n, w in t.items()} for t in (HEAD, CHEST))
            done.update((p["material"], p)
                        for p in collapse(group, target, joint_count, head, chest))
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
