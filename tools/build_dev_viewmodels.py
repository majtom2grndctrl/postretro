"""Rebuild the dev rifle and first-person arms from the adjacent model.gltf files.

From the checkout root with Blender 5.3:
    blender -b --factory-startup --python-exit-code 1 -P tools/build_dev_viewmodels.py

The rifle's clips are idle, fire, draw, reload and butt. Butt is a 360 ms strike
with the stock that starts and ends at rest; its `hit` span is the contact. The
arms have one clip, hold.

Coordinates here are Blender metres (X right, Y forward, Z up). The rifle uses
reference-rifle.ts placement, arms use up = -0.25. Leave the source models,
their material bundles and the third-person mount untouched.
"""

import json
import math
import struct
import tempfile
from pathlib import Path

import bpy  # First: outside Blender, this is what makes bmesh and mathutils importable.
import bmesh
from mathutils import Euler, Matrix, Quaternion, Vector

MODELS = Path(__file__).resolve().parents[1] / "content/dev/models"
RIFLE = MODELS / "cyberpunk_weapons/rifle"
EXO = MODELS / "exo_red"
# The arms are cut from the full-detail body; the runtime body is decimated.
EXO_SOURCE = Path(__file__).resolve().parents[1] / "art-source/models/exo_red"
FPS = 60
ZERO = (0, 0, 0)


def load(folder):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(folder / "model.gltf"), bone_heuristic="BLENDER")
    scene = bpy.context.scene
    scene.render.fps = FPS
    scene.frame_start = 0
    scene.frame_end = 180
    mesh, = (o for o in scene.objects if o.type == "MESH" and o.data.materials)
    assert mesh.matrix_world.is_identity
    return mesh


def rig_mesh(mesh, bones, sockets):
    # All deform joints start in the same basis, so a pose can be keyed in
    # model axes. Socket rotations are authored relative to that basis.
    rig = bpy.data.objects.new("Rig", bpy.data.armatures.new("Rig"))
    bpy.context.collection.objects.link(rig)
    mesh.parent = rig
    mesh.modifiers.new("Skin", "ARMATURE").object = rig
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    for name, (parent, point) in bones.items():
        bone = rig.data.edit_bones.new(name)
        bone.head = point
        bone.tail = Vector(point) + Vector((0, 0.04, 0))
        if name in sockets:
            # Local -Z points to the fingers and +Y through the back of the hand.
            fingers, back = sockets[name]
            z = -Vector(fingers).normalized()
            x = Vector(back).cross(z).normalized()
            bone.tail = bone.head + .04 * z.cross(x)
            bone.align_roll(z)
        if parent:
            bone.parent = rig.data.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    rig.animation_data_create()
    return rig


def action(rig, name):
    rig.animation_data.action = None
    for bone in rig.pose.bones:
        bone.matrix_basis = Matrix.Identity(4)
    clip = bpy.data.actions.new(name)
    clip.use_fake_user = True
    rig.animation_data.action = clip


def key(rig, name, frame, rotation, offset=None):
    bone = rig.pose.bones[name]
    bone.rotation_quaternion = rotation
    bone.keyframe_insert("rotation_quaternion", frame=frame)
    if offset is not None:
        bone.location = offset
        bone.keyframe_insert("location", frame=frame)


def end_at(doc, data, clip, seconds):
    """Move the last key of `clip`, for a length that falls between two frames."""
    used = {s["input"] for s in clip["samplers"]}
    index, = used
    assert not any(s["input"] in used for a in doc["animations"] if a is not clip
                   for s in a["samplers"])
    times = doc["accessors"][index]
    end = (doc["bufferViews"][times["bufferView"]].get("byteOffset", 0)
           + times.get("byteOffset", 0) + 4 * times["count"])
    assert struct.unpack_from("<f", data, end - 8)[0] < seconds
    times["max"] = [seconds]
    return data[:end - 4] + struct.pack("<f", seconds) + data[end:]


def export(folder, stem, sockets):
    # Keep the original named PNGs. Never export textures back over the
    # originals or let Blender rename their associated material bundles.
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / (stem + ".gltf")
        bpy.ops.export_scene.gltf(
            filepath=str(path), export_format="GLTF_SEPARATE",
            export_materials="EXPORT", export_image_format="NONE", export_tangents=False,
            export_animation_mode="ACTIONS", export_force_sampling=True,
            export_frame_range=False, export_optimize_animation_size=True,
            export_optimize_animation_keep_anim_armature=False,
        )
        doc = json.loads(path.read_text())
        data = path.with_suffix(".bin").read_bytes()
    assert len(doc["meshes"]) == len(doc["skins"]) == 1
    assert doc["buffers"] == [{"uri": stem + ".bin", "byteLength": len(data)}]
    source = json.loads((folder / "model.gltf").read_text())
    materials = {m["name"]: m for m in source["materials"]}
    doc.pop("extensionsUsed", None)
    exported = doc["materials"]
    doc["images"], doc["textures"], doc["materials"] = [], [], []
    for i, prim in enumerate(doc["meshes"][0]["primitives"]):
        mat = materials[exported[prim["material"]]["name"]]
        pbr = mat["pbrMetallicRoughness"]
        texture = source["textures"][pbr["baseColorTexture"]["index"]]
        doc["images"].append(source["images"][texture["source"]])
        doc["textures"].append(dict(texture, source=i))
        pbr["baseColorTexture"]["index"] = i
        mat.pop("extensions", None)
        mat.pop("normalTexture", None)
        doc["materials"].append(mat)
        prim["material"] = i
    if "samplers" in source:
        doc["samplers"] = source["samplers"]
    nodes = {n["name"]: n for n in doc["nodes"]}
    joints = {doc["nodes"][i]["name"] for i in doc["skins"][0]["joints"]}
    for name in sockets:
        assert name in joints and not nodes[name].get("children"), name
        nodes[name]["extras"] = {"socket": name}
    if stem == "view":
        clips = {a["name"]: a for a in doc["animations"]}
        assert clips.keys() == {"idle", "fire", "reload", "draw", "butt"}
        clips["reload"]["extras"] = {"events": [
            {"name": "mag_out", "time": 18 / FPS},
            {"name": "release_l", "time": 34 / FPS, "end": 54 / FPS},
            {"name": "mag_in", "time": 66 / FPS},
        ]}
        clips["butt"]["extras"] = {"events": [{"name": "hit", "time": .11, "end": .17}]}
        data = end_at(doc, data, clips["butt"], .36)
    else:
        assert [a["name"] for a in doc["animations"]] == ["hold"]
        for side in ("Left", "Right"):
            for bone in ("Arm", "ForeArm", "Hand"):
                tag = ("hand" if bone == "Hand" else "arm") + side[0]
                nodes["mixamorig:" + side + bone]["extras"] = {"poseMask": tag}
    (folder / (stem + ".bin")).write_bytes(data)
    (folder / (stem + ".gltf")).write_text(json.dumps(doc, indent="\t") + "\n", newline="\n")


def rifle():
    mesh = load(RIFLE)
    bones = {
        "root": (None, ZERO),
        "receiver": ("root", (0, 0, .17)),
        "magazine": ("receiver", (0, .532, .218)),
        "slide": ("receiver", (-.07, .34, .25)),
        "grip_r": ("receiver", (.049, .005, .141)),
        "grip_l": ("magazine", (-.061, .53, .08)),
        "muzzle": ("receiver", (0, 1.006, .35)),
    }
    bpy.data.objects.remove(bpy.data.objects["muzzle"], do_unlink=True)
    sockets = {
        "grip_r": ((0, 1, .15), (1, 0, 0)),
        # Along the forearm mid-reload, so the wrist stays straight.
        "grip_l": ((.22, .68, .69), (-.96, .03, .28)),
        "muzzle": ((0, 1, 0), (0, 0, 1)),
    }
    rig = rig_mesh(mesh, bones, sockets)
    groups = {n: mesh.vertex_groups.new(name=n) for n in ("receiver", "magazine", "slide")}
    # The pack's magazine and sliding side rail are separate boxes. Include
    # every copy of each corner at UV seams, without taking the mag well.
    for v in mesh.data.vertices:
        x, y, z = v.co
        name = "receiver"
        if .46 < y < .68 and z < .219 and abs(x) < .035:
            name = "magazine"
        elif -.100 < x < -.046 and .34 < y < .606 and .233 < z < .288:
            name = "slide"
        groups[name].add([v.index], 1, "REPLACE")
    for face in mesh.data.polygons:
        assert len({mesh.data.vertices[i].groups[0].group for i in face.vertices}) == 1
    for part in ("magazine", "slide"):
        corners = {tuple(v.co) for v in mesh.data.vertices if v.groups[0].group == groups[part].index}
        assert len(corners) == 8, f"Check the {part} selection against the source rifle"

    def track(joint, keys):
        for frame, x, y, z, pitch, roll, yaw in keys:
            q = Euler(tuple(map(math.radians, (pitch, roll, yaw)))).to_quaternion()
            key(rig, joint, frame, q, (x, y, z))

    rest = (0, 0, 0, 0, 0, 0)
    action(rig, "idle")
    track("receiver", [
        (0, *rest), (42, .004, -.002, .006, .32, -.45, .08),
        (90, 0, .001, 0, 0, .1, 0), (138, -.004, .002, -.005, -.24, .4, -.1),
        (180, *rest),
    ])
    action(rig, "fire")
    track("slide", [(0, *rest), (2, 0, -.116, 0, 0, 0, 0), (6, *rest)])
    action(rig, "draw")
    track("receiver", [
        (0, .055, -.41, -.66, -34, 26, -9),
        (6, .027, -.18, -.31, -12, 19, -6),
        (13, -.009, .008, .019, 1.8, -3, 1), (18, *rest),
    ])
    action(rig, "reload")
    track("receiver", [
        (0, *rest), (8, .022, -.04, -.03, -3, 6, 0),
        (18, -.035, -.125, .054, 6, 48, 14),
        (24, -.02, -.15, .072, 8, 53, 16),
        (41, -.005, -.13, .045, 5, 45, 12),
        (56, -.025, -.14, .065, 7, 51, 16),
        (66, -.04, -.125, .056, 6, 48, 14),
        (68, -.021, -.116, .069, 7, 45, 12),
        (82, .004, .002, -.014, -.9, -2, -.5), (90, *rest),
    ])
    track("magazine", [
        (0, *rest), (18, *rest), (24, 0, .058, -.16, 0, 0, 0),
        (34, .22, -.09, -.58, 14, 4, 8),
        (44, .33, -.26, -.73, 22, 10, 16),
        (54, .18, -.10, -.54, 12, -5, -5),
        (61, 0, .045, -.125, 0, 0, 0), (66, *rest), (90, *rest),
    ])
    action(rig, "butt")
    track("receiver", [
        (0, *rest), (3, .01, -.05, -.02, 6, -4, 12),
        (6, -.25, .03, .22, 38, -8, 88), (8, -.41, .11, .30, 45, -8, 122),
        (10, -.42, .11, .31, 45, -8, 126), (14, -.24, .0, .19, 32, -4, 80),
        (19, .01, -.02, -.02, 4, 0, 8), (22, *rest),
    ])
    export(RIFLE, "view", sockets)


# Each left thumb bone's direction in the bind pose's axes: up the back face of
# the rifle's magazine, then over its far edge. Retune with the rifle's grip_l.
THUMB_L = ((-0.04, 0.99, -0.13), (-0.66, 0.75, -0.06), (-0.82, 0.27, -0.51))


def arms():
    mesh = load(EXO_SOURCE)
    old = mesh.parent
    mesh.parent = None
    mesh.modifiers.clear()
    # Cut across the upper arms. The body also extends out past the
    # shoulders at the hips, so bound the cut to the T-pose sleeves.
    bm = bmesh.new()
    bm.from_mesh(mesh.data)
    discard = [v for v in bm.verts if abs(v.co.x) < .205 or v.co.z < 1.29]
    bmesh.ops.delete(bm, geom=discard, context="VERTS")
    bm.to_mesh(mesh.data)
    bm.free()

    bones = {"root": (None, ZERO)}
    sockets = {}
    for side, sign in [("Left", -1), ("Right", 1)]:
        prefix = "mixamorig:" + side
        upper = old.data.bones[prefix + "Arm"]
        hand = old.data.bones[prefix + "Hand"]
        # First-person perspective cheats. Bring the support shoulder forward
        # and fit the arm span to the oversized rifle without stretching IK.
        shoulder = Vector((-.29, .27, -.17) if sign < 0 else (.36, -.08, -.07))

        def fit(p):
            delta = p - upper.head_local
            reach = hand.head_local.x - upper.head_local.x
            beyond = sign * max(0, sign * (delta.x - reach))
            return shoulder + Vector((1.91 * (delta.x - beyond) + 1.26 * beyond,
                                      1.26 * delta.y, 1.26 * delta.z))

        for v in mesh.data.vertices:
            if v.co.x * sign > 0:
                v.co = fit(v.co)
        bones[upper.name] = ("root", shoulder)
        for b in upper.children_recursive:
            bones[b.name] = (b.parent.name, fit(b.head_local))
        palm = "palm_" + side[0].lower()
        bones[palm] = (hand.name, fit(hand.head_local) + Vector((sign * .083, 0, 0)))
        sockets[palm] = ((sign, 0, 0), (0, 0, 1))

    bpy.data.objects.remove(old, do_unlink=True)
    for group in list(mesh.vertex_groups):
        if group.name not in bones:
            mesh.vertex_groups.remove(group)
    for v in mesh.data.vertices:
        if not any(g.weight > 0 for g in v.groups):
            side = "Left" if v.co.x < 0 else "Right"
            mesh.vertex_groups["mixamorig:" + side + "Arm"].add([v.index], 1, "REPLACE")
    rig = rig_mesh(mesh, bones, sockets)
    action(rig, "hold")
    for side, sign in [("Left", -1), ("Right", 1)]:
        prefix = "mixamorig:" + side
        upper, lower, hand = [prefix + n for n in ("Arm", "ForeArm", "Hand")]
        shoulder, elbow, wrist = [bones[n][1] for n in (upper, lower, hand)]
        # Off the socket the support hand drops out of frame. The elbow's
        # outward/downward bend gives the hand solver its reference plane.
        target = Vector((-.25, .59, -.74) if sign < 0 else (.35, .51, -.05))
        axis = target - shoulder
        pole = Vector((sign * .52, -.15, -1))
        bend = (pole - pole.project(axis)).normalized()
        a, b = (elbow - shoulder).length, (wrist - elbow).length
        along = (a * a - b * b + axis.length_squared) / (2 * axis.length)
        joint = shoulder + along * axis.normalized() + math.sqrt(a * a - along * along) * bend
        rest = Vector((sign, 0, 0))
        arm_q = rest.rotation_difference(joint - shoulder)
        fore_q = rest.rotation_difference(target - joint)
        if sign < 0:
            # Turned as grip_l is mid-reload, so the hand leaves and returns level.
            x = -Vector((.7, .57, .43)).normalized()
            y = Vector((-.32, -.29, .9)).cross(x).normalized()
            hand_q = Matrix((x, y, x.cross(y))).transposed().to_quaternion()
        else:
            hand_q = Euler((math.radians(8), 0, 0)).to_quaternion()
            hand_q @= Quaternion((0, 0, 1), math.pi / 2) @ Quaternion((1, 0, 0), math.pi / 2)
        for frame in (0, FPS):
            key(rig, upper, frame, arm_q)
            key(rig, lower, frame, arm_q.inverted() @ fore_q)
            key(rig, hand, frame, fore_q.inverted() @ hand_q)
            for finger, angles in {
                "Index": (16, 28, 18) if sign > 0 else (39, 56, 30),
                "Middle": (41, 61, 32), "Ring": (44, 63, 34), "Pinky": (49, 65, 36),
                "Thumb": (-24, -9, 4),
            }.items():
                turned = Quaternion()
                for i, angle in enumerate(angles, 1):
                    q = Quaternion((0, sign, 0), math.radians(angle))
                    if finger == "Thumb" and sign > 0:
                        q = Quaternion((0, 0, 1), math.radians(angle))
                    elif finger == "Thumb":
                        joint, tip = (bones[hand + finger + str(n)][1] for n in (i, i + 1))
                        aim = (tip - joint).rotation_difference(Vector(THUMB_L[i - 1]))
                        q = turned.inverted() @ aim
                        turned = aim
                    key(rig, hand + finger + str(i), frame, q)
    export(EXO, "arms", sockets)


if __name__ == "__main__":
    rifle()
    arms()
