"""Append the dev knockdown and reveal clips to the Mutant rig's shared library.

After the Mixamo import or to retune the clips, run from the checkout root:
    blender -b --factory-startup --python-exit-code 1 -P tools/mutant_stagger.py

Author in glTF metres (+Y up, +Z forward). The idle clip supplies the starting
pose, wrist curls and joint axes. Only the hips translate. Leave both mesh
files, all earlier animations, their events and their binary ranges intact.
"""

import json
import math
import struct
from pathlib import Path

from mathutils import Euler, Quaternion, Vector


LIBRARY = Path(__file__).resolve().parents[1] / "content/dev/models/clip_libraries/mixamo_brute/library.gltf"
FPS = 30

# Frame, hip height, pelvis pitch, chest pitch, roll, head pitch, gaze yaw,
# leg extension, arm pose. Angles are offsets from the hunched idle in degrees.
# Impact happens at frame 15. The cannon lags the chest on the rebound.
UP = (.805, 0, 0, 0, 0, 0, 0, "idle")
SIT = (.219, -24, -10, 6, 17, -7, 1, "sit")
CROUCH = (.54, 9, 20, -4, 14, -14, 0, "guard")
CLIPS = {
    "knocked_back": [
        (0, *UP), (3, .824, -6, -24, -5, -17, 9, 0, "hit"),
        (7, .762, -16, -41, -9, -12, 16, .12, "wide"),
        (11, .56, -27, -42, -7, -4, 11, .61, "wide"),
        (15, .223, -31, -37, -4, 3, 5, 1, "catch"),
        (18, .238, -23, -12, 4, 21, -5, .99, "catch"),
        (21, .224, -22, -5, 8, 24, -10, 1, "slump"), (24, *SIT),
    ],
    "sit_dazed": [
        (0, *SIT), (10, .219, -24, -13, 3, 12, 1, 1, "breath"),
        (21, .219, -24, -8, -1, 22, 8, 1, "slump"),
        (30, .219, -24, -9, 4, 19, -4, 1, "sit"), (36, *SIT),
    ],
    "get_up": [
        (0, *SIT), (4, .219, -24, -17, 4, -3, 2, 1, "breath"),
        (9, .241, -7, 2, -5, 6, 6, .68, "brace"),
        (14, .342, 8, 19, -7, 4, 7, .28, "push"),
        (19, .54, 12, 22, -4, 7, 0, 0, "guard"),
        (25, .746, 4, 3, 2, -6, -3, 0, "recover"),
        (29, .823, -2, -6, 1, -3, 0, 0, "recover"), (33, *UP),
    ],
    "reveal_hold": [
        (0, *CROUCH), (20, .558, 8, 17, -3, 10, -10, 0, "guard"),
        (37, .538, 9, 21, -4, 15, -13, 0, "guard"), (54, *CROUCH),
    ],
}

# World directions for upper arm and forearm, left then right. Keep the
# cannon outboard and use the bare left hand to push up off the ground.
ARMS = {
    "hit": ((5,-6,-3), (1,-3,9), (-6,-6,-3), (-2,1,9)),
    "wide": ((9,-2,-2), (5,3,8), (-9,-1,-2), (-4,4,8)),
    "catch": ((7,-6,-1), (2,-4,8), (-8,-5,-2), (-3,-2,9)),
    "slump": ((6,-7,-1), (-1,-5.5,7), (-7,-6,-2), (-2,-3,9)),
    "sit": ((6,-7,-2), (-1,-5.5,7), (-7,-6,-2), (-2,-3,9)),
    "breath": ((6,-7,-2), (-2,-5.5,7), (-7,-6,-2), (-2,-2,9)),
    "brace": ((6,-6,-4), (3,-4.93,8), (-8,-6,0), (-2,0,9)),
    "push": ((6,-5,-7), (2,-5.82,8), (-8,-4,3), (-1,2,9)),
    "guard": ((6,-6,-3), (-1,-5,7), (-7,-6,0), (3,-2,9)),
    "recover": ((6,-7,-3), (1,-8,4), (-7,-6,-1), (-2,-6,7)),
}


def rotation(x, y=0, z=0):
    return Euler(tuple(map(math.radians, (x, y, z)))).to_quaternion()


def idle_frame(doc, data, names):
    idle = next(a for a in doc["animations"] if a["name"] == "idle")
    local = {}
    for c in idle["channels"]:
        node, path = c["target"]["node"], c["target"]["path"]
        acc = doc["accessors"][idle["samplers"][c["sampler"]]["output"]]
        view = doc["bufferViews"][acc["bufferView"]]
        off = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
        if path == "rotation":
            x, y, z, w = struct.unpack_from("<4f", data, off)
            local[names[node]] = Quaternion((w, x, y, z))
        if path == "translation" and names[node] == "Hips":
            origin = Vector(struct.unpack_from("<3f", data, off))
    return origin, local


class Mutant:
    def __init__(self, doc, data):
        self.names = [n["name"].split(":")[-1] for n in doc["nodes"]]
        self.parent = {self.names[c]: self.names[i] for i, n in enumerate(doc["nodes"])
                       for c in n.get("children", [])}
        self.offset = {name: Vector(n.get("translation", (0, 0, 0)))
                       for name, n in zip(self.names, doc["nodes"])}
        self.origin, self.local = idle_frame(doc, data, self.names)
        self.idle = {"Armature": Quaternion()}
        self.points = {"Hips": self.origin}
        def visit(parent):
            for n, p in self.parent.items():
                if p == parent:
                    self.idle[n] = self.idle[p] @ self.local[n]
                    if n != "Hips":
                        self.points[n] = self.points[p] + self.idle[p] @ self.offset[n]
                    visit(n)

        visit("Armature")

    def legs(self, world, hip, extension, side, sign):
        thigh, shin, foot = [side + n for n in ("UpLeg", "Leg", "Foot")]
        start = hip + world["Hips"] @ self.offset[thigh]
        ankle = self.points[foot]
        reach = .645 if sign > 0 else .56
        end = ankle.lerp(Vector((sign * .37, .174, reach)), extension)
        end.y += .013 * math.sin(math.pi * extension)
        delta = end - start
        a, b = self.offset[shin].length, self.offset[foot].length
        assert abs(a - b) < delta.length < a + b, (side, delta.length)
        # Keep knees outside the torso. As the heels slide forward, the bend
        # turns up, leaving a little flex in both legs even on impact.
        upright = self.points[shin] - self.points[thigh]
        tuck = min(1, max(0, (self.origin.y - hip.y) / .36))
        pole = upright.lerp(Vector((sign * .19, delta.z, -delta.y)), tuck)
        bend = (pole - pole.project(delta)).normalized()
        along = (a * a - b * b + delta.length_squared) / (2 * delta.length)
        knee = start + along * delta.normalized() + math.sqrt(a * a - along * along) * bend
        for n, child, direction in [(thigh, shin, knee-start), (shin, foot, end-knee)]:
            world[n] = self.aim(n, child, direction)
        world[foot] = rotation(-48*extension, sign*9*extension) @ self.idle[foot]

    def aim(self, name, child, direction):
        return (self.idle[name] @ self.offset[child]).rotation_difference(direction) @ self.idle[name]

    def sample(self, first, last, u):
        y, pelvis, pitch, roll, nod, yaw, extension = [
            a + (b-a)*u for a, b in zip(first[1:-1], last[1:-1])
        ]
        hip = self.origin.copy()
        hip.y = y
        world = {"Armature": Quaternion()}
        for name, weight in [("Hips", 0), ("Spine", .4), ("Spine1", .8), ("Spine2", 1)]:
            world[name] = rotation(pelvis + weight*(pitch-pelvis), 0, roll*weight) @ self.idle[name]
        for n, scale in [("Neck", .45), ("Head", 1)]:
            world[n] = rotation(pitch + nod*scale, yaw*scale, roll*1.4) @ self.idle[n]
        for side, sign, index in [("Left", 1, 0), ("Right", -1, 2)]:
            self.legs(world, hip, extension, side, sign)
            shoulder = side + "Shoulder"
            world[shoulder] = world["Spine2"] @ self.local[shoulder]
            for j, (bone, child) in enumerate([("Arm", "ForeArm"), ("ForeArm", "Hand")]):
                n = side + bone
                def direction(key):
                    if key == "idle":
                        return (self.idle[n] @ self.offset[side + child]).normalized()
                    return Vector(ARMS[key][index+j]).normalized()
                target = direction(first[-1]).lerp(direction(last[-1]), u)
                world[n] = self.aim(n, side + child, target)
                if n == 'LeftForeArm':
                    # Swing the long blade outside the shin as the legs extend.
                    world[n] = rotation(0, 38 * extension) @ world[n]
        pose = self.local.copy()
        for n in world:
            if n != "Armature":
                pose[n] = world[self.parent[n]].inverted() @ world[n]
        return hip, pose


def add_clip(doc, data, rig, name, keys):
    clip = {"name": name, "channels": [], "samplers": []}
    doc["animations"].append(clip)
    frames = []
    for a, b in zip(keys, keys[1:]):
        for frame in range(a[0], b[0]):
            u = (frame-a[0]) / (b[0]-a[0])
            frames.append(rig.sample(a, b, u*u*(3-2*u)))
    frames.append(rig.sample(keys[-1], keys[-1], 0))

    def store(rows, kind):
        start = len(data)
        for row in rows:
            data.extend(struct.pack("<" + "f"*len(row), *row))
        view = {"buffer": 0, "byteOffset": start, "byteLength": len(data)-start}
        acc = {"bufferView": len(doc["bufferViews"]), "componentType": 5126,
               "count": len(rows), "type": kind}
        if kind == "SCALAR":
            acc.update(min=[0], max=[rows[-1][0]])
        doc["bufferViews"].append(view)
        doc["accessors"].append(acc)
        return len(doc["accessors"]) - 1

    times = store([(i / FPS,) for i in range(len(frames))], "SCALAR")
    still = None
    tracks = [("Hips", "translation")] + [(n, "rotation") for n in rig.local]
    for n, path in tracks:
        if path == "translation":
            values = [p for p, _ in frames]
        else:
            values = []
            for _, pose in frames:
                q = pose[n].normalized()
                if values and q.dot(prev) < 0:
                    q.negate()
                values.append((q.x, q.y, q.z, q.w))
                prev = q
        if all(v == values[0] for v in values):
            if still is None:
                still = store([(0,), ((len(frames)-1)/FPS,)], "SCALAR")
            time, values = still, [values[0], values[-1]]
        else:
            time = times
        target = {"node": rig.names.index(n), "path": path}
        clip["channels"].append({"sampler": len(clip["samplers"]), "target": target})
        out = store(values, "VEC3" if path == "translation" else "VEC4")
        clip["samplers"].append({"input": time, "output": out, "interpolation": "LINEAR"})


def main():
    doc = json.loads(LIBRARY.read_text())
    data = bytearray(LIBRARY.with_suffix(".bin").read_bytes())
    clips = doc["animations"]
    if any(c["name"] in CLIPS for c in clips):
        # Only replace our own contiguous suffix on subsequent exports.
        assert [c["name"] for c in clips[-len(CLIPS):]] == list(CLIPS)
        first = clips[-len(CLIPS)]["samplers"][0]["input"]
        view = doc["accessors"][first]["bufferView"]
        del data[doc["bufferViews"][view]["byteOffset"]:]
        del doc["bufferViews"][view:]
        del doc["accessors"][first:]
        del clips[-len(CLIPS):]
    rig = Mutant(doc, data)
    for name, keys in CLIPS.items():
        add_clip(doc, data, rig, name, keys)
    doc["buffers"][0]["byteLength"] = len(data)
    LIBRARY.write_text(json.dumps(doc, indent="\t"), newline="\n")
    LIBRARY.with_suffix(".bin").write_bytes(data)


if __name__ == "__main__":
    main()
