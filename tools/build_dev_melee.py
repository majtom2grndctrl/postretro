"""Generate the dev melee viewmodels with Blender 5.3 from the checkout root.

blender -b --factory-startup --python-exit-code 1 -P tools/build_dev_melee.py

After changing textures, bake each view with the checkout CLI, for example
    cargo run -p postretro-cli -- bake-model-textures content/dev/models/blade/view.gltf

It writes models/<name>/view.gltf. Milliseconds are at attack speed 1. "Hit" is
the span the clip's `hit` event covers.

    model   clip       length  hit      starts, ends
    blade   high_idle  1800             loops
            low_idle   1800             loops
            slash       400    120-200  high_idle    right to left
            backslash   400    120-200  high_idle    left to right
            overhead    600    250-330  high_idle    a chop downward
            thrust      320     80-140  low_idle     a stab straight ahead
            rising      420    110-190  low_idle     low right to high left
    hammer  idle       2200             loops
            slam        800    340-430  idle
            sweep       700             idle
            windup      900             idle, then raised
            crush       760    170-270  raised, then idle
    fists   idle       1600             loops
            jab         300     90-140  idle         the left
            cross       420    160-230  idle         the right
            cock        700             idle, then drawn
            haymaker    460    110-190  drawn, then idle
            punch       360    110-170  out of view  the left alone

`windup` and `cock` end in the pose a held charge keeps, and `crush` and
`haymaker` start in it. `slash` stays on the left until 290 ms, so a `backslash`
chained from it starts there. `sweep` has no hit event on purpose, to exercise
timing by the script. `punch` is the quick melee, drawn over a lowered gun: its
right glove stays behind the eye.

The blade and the hammer carry grip_r for the shared arms. The fists have their
own sleeves and no grip sockets. `slam` and `crush` also drive the hammer's ram.

The glTF stores seconds in animation.extras.events. Parts and keys use
millimetres, X right, Y forward, Z up. Key positions are relative to the eye at
the engine's default placement, which the export subtracts. The clips are framed
for the dev scripts' placement: 70 mm left of that, 20 below and 120 nearer.
"""
import json
import sys
from math import cos, radians, sin, tau
from pathlib import Path

import bpy  # First: outside Blender, this is what makes bmesh and mathutils importable.
import bmesh
import numpy as np
from mathutils import Matrix, Quaternion, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build_dev_viewmodels import MODELS, ZERO, action, key, rig_mesh
from gen_specular_texel_fixtures import png_bytes

PLACEMENT = Vector((320, 620, -280))
DARK, RUBBER, IRON, STEEL, WHITE, PAINT, GLOW, BRASS = range(8)

# How far the hammer's shoe is pushed into its head, in the clips that strike with it.
RAM = {
    "slam": [(0, 0), (370, 0), (390, -53), (420, -49), (500, 0), (800, 0)],
    "crush": [(0, 0), (190, 0), (210, -53), (240, -49), (320, 0), (760, 0)],
}


def atlas(folder, paint, light):
    # Two rows of lightly brushed swatches. UV islands stay inside the
    # gutters so small bevels still read as metal in the first few mips.
    colors = ["151826", "282b37", "434c64", "92a4b5", "e3ebed", paint, light, "ce8141"]
    rgb = np.array([list(bytes.fromhex(c)) for c in colors], dtype=float)
    y, x = np.indices((128, 256))
    tile = (y // 64) * 4 + x // 64
    spec = np.array([48, 12, 106, 175, 145, 75, 0, 135])[tile]
    polish = np.array([89, 34, 120, 153, 169, 104, 0, 140])[tile]
    rng = np.random.default_rng(16)
    grain = rng.normal(0, 3, y.shape) + rng.normal(0, 4, (128, 1))
    # Woven grips and directional grinding marks on the cutting surfaces.
    weave = ((x + y) % 10 < 2) | ((x - y) % 10 < 2)
    grain[weave & (tile == RUBBER)] -= 16
    ground = (tile == STEEL) | (tile == WHITE)
    grain += ground * (((x + 2*y) % 26) - 13) * 1.35
    albedo = rgb[tile] + grain[:, :, None]
    # Expose bare metal on chipped enamel. Keep both highlight maps in sync.
    u, v = x % 64, y % 64
    edge = np.minimum.reduce((u - 9, 54 - u, v - 9, 54 - v))
    fleck = rng.random((64, 128)).repeat(2, axis=0).repeat(2, axis=1)
    wear = (tile == PAINT) & (fleck < .015 + .24 * np.exp(-abs(edge) / 2))
    albedo[wear] = rgb[STEEL] + grain[wear, None]
    spec[wear], polish[wear] = 175, 153
    # Blender tags even non-color image saves as sRGB. Use the same untagged
    # PNG encoding as the material fixtures so the specular map stays linear.
    for suffix, kind, pixels in [
        ("", "rgb", albedo),
        ("_e", "rgb", rgb[tile] * (tile == GLOW)[:, :, None]),
        ("_s", "grey", spec),
        ("_p", "grey", polish),
    ]:
        data = png_bytes(kind, pixels.clip(0, 255).round().astype(np.uint8))
        (folder / f"metal{suffix}.png").write_bytes(data)


def turn(axis, angle):
    return Quaternion({"X": (1, 0, 0), "Y": (0, 1, 0), "Z": (0, 0, 1)}[axis], radians(angle))


class Parts:
    """A single flat-shaded mesh, with rigid weights for each moving part."""

    def __init__(self):
        self.mesh = bmesh.new()
        self.uv = self.mesh.loops.layers.uv.new()
        self.weights = self.mesh.verts.layers.deform.new()
        self.groups = []
        self.binds = {}
        self.solids = {}

    def joint(self, name, pose):
        self.name = name
        self.groups.append(name)
        self.origin, self.rotation = pose
        self.binds[name] = pose

    def solid(self, color, center, points, faces, bevel, rotation=None):
        bm = bmesh.new()
        verts = [bm.verts.new(p) for p in points]
        for face in faces:
            bm.faces.new([verts[i] for i in face])
        bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
        # A bevel on every edge of a box costs 44 triangles instead of 12.
        # Keep the silhouette chamfers on large parts. Small fittings, inlays
        # and already faceted cylinders use the original extruded profile.
        if bevel >= 6:
            bmesh.ops.bevel(bm, geom=list(bm.edges), offset=bevel, segments=1,
                            affect="EDGES", clamp_overlap=True)
        bm.normal_update()
        mapped = {}
        for v in bm.verts:
            p = rotation @ v.co if rotation else v.co
            q = self.origin + self.rotation @ (Vector(center) + p)
            target = self.mesh.verts.new(q / 1000)
            target[self.weights][self.groups.index(self.name)] = 1
            mapped[v] = target
        solid = []
        for face in bm.faces:
            target = self.mesh.faces.new([mapped[v] for v in face.verts])
            solid.append(target)
            # Project along the dominant normal, then fit to one atlas tile.
            i, j, _ = sorted(range(3), key=lambda k: abs(face.normal[k]))
            uv = [(v.co[i], v.co[j]) for v in face.verts]
            u0, v0 = map(min, zip(*uv))
            u1, v1 = map(max, zip(*uv))
            for loop, (u, v) in zip(target.loops, uv):
                s = .14 + .72 * (u - u0) / (u1 - u0)
                t = .14 + .72 * (v - v0) / (v1 - v0)
                loop[self.uv].uv = ((color % 4 + s) / 4, 1 - (color // 4 + t) / 2)
        self.solids.setdefault(self.name, []).append(solid)
        bm.free()

    def remove_buried_faces(self):
        # Cull only inside a single convex part on the same rigid joint.
        # A part's inward half-spaces give a conservative interior even for
        # a concave outline. Leave coplanar and partially visible faces alone.
        self.mesh.normal_update()
        self.mesh.verts.index_update()
        positions = np.array([v.co for v in self.mesh.verts])
        hidden = set()
        for solids in self.solids.values():
            for solid in solids:
                normals = np.array([f.normal for f in solid])
                points = np.array([f.verts[0].co for f in solid])
                offsets = (normals * points).sum(axis=1)
                inside = (positions @ normals.T < offsets - 1e-5).all(axis=1)
                if not inside.any():
                    continue
                for other in solids:
                    if other is solid:
                        continue
                    for face in other:
                        if all(inside[v.index] for v in face.verts):
                            hidden.add(face)
        bmesh.ops.delete(self.mesh, geom=list(hidden), context="FACES")

    def plate(self, color, width, outline, bevel=0, center=ZERO, rot=None):
        # Extrude a YZ silhouette along X.
        n = len(outline)
        vertices = [(x, y, z) for x in (-width / 2, width / 2) for y, z in outline]
        faces = [range(n), range(n, 2 * n)]
        for i in range(n):
            j = (i + 1) % n
            faces.append((i, j, j + n, i + n))
        self.solid(color, center, vertices, faces, bevel, rot)

    def box(self, color, center, size, bevel=0, rot=None):
        w, y, z = size[0], size[1] / 2, size[2] / 2
        self.plate(color, w, [(-y, -z), (y, -z), (y, z), (-y, z)], bevel, center, rot)

    def disc(self, color, center, radius, thickness, sides=12):
        angles = [(i + .5) * tau / sides for i in range(sides)]
        ring = [(radius * cos(a), radius * sin(a)) for a in angles]
        self.plate(color, thickness, ring, min(2, thickness / 4), center)

    def bolt(self, x, y, z, r):
        ring = [(r, 0), (.5*r, .866*r), (-.5*r, .866*r),
                (-r, 0), (-.5*r, -.866*r), (.5*r, -.866*r)]
        self.plate(STEEL, 4, ring, 0.8, (x, y, z))
        self.box(DARK, (x, y, z), (5, r, .32*r), rot=turn("X", 30))

    def rig(self, sockets, parents):
        self.remove_buried_faces()
        data = bpy.data.meshes.new("Weapon")
        self.mesh.to_mesh(data)
        self.mesh.free()
        obj = bpy.data.objects.new("Weapon", data)
        bpy.context.collection.objects.link(obj)
        for name in self.groups:
            obj.vertex_groups.new(name=name)
        bones = {"root": (None, ZERO)}
        for name, (point, _) in self.binds.items():
            bones[name] = (parents.get(name, "root"), point / 1000)
        frames = {}
        for name, (parent, point) in sockets.items():
            origin, q = self.binds[parent]
            bones[name] = (parent, (origin + q @ Vector(point)) / 1000)
            frames[name] = (q @ Vector((0, 1, .12)), q @ Vector((1, 0, 0)))
        return rig_mesh(obj, bones, frames)


def handle(p, long=False):
    p.box(RUBBER, (0, 0, 0), (44, 50, 208), 9)
    # Leave a dark recess between wraps and a continuous lit strip on the butt.
    for i in range(-4, 5):
        p.box(IRON, (0, 0, i*20), (48, 54, 15), 4, turn("X", -9 if long else 9))
    for z in (-106, 106):
        p.box(STEEL, (0, 0, z), (55, 60, 14), 4)
    p.box(DARK, (0, 0, -127), (60, 67, 33), 7)
    p.box(GLOW, (0, 0, -140), (56, 63, 9), 2)
    p.box(IRON, (0, 0, -151), (58, 65, 16), 5)
    p.box(DARK, (0, 0, -159), (38, 44, 5), 2)
    p.box(GLOW, (0, 0, -162), (9, 30, 3), 1)
    if long:
        p.box(IRON, (0, 0, 225), (41, 58, 226), 8)
        p.box(PAINT, (0, 0, 219), (49, 63, 125), 8)
        p.box(DARK, (0, -31, 218), (26, 6, 96), 2)
        for z in range(190, 258, 19):
            p.box(GLOW, (0, -35, z), (14, 3, 9), 1)
        for z in (135, 305):
            p.box(DARK, (0, 0, z), (60, 78, 36), 7)
            p.box(BRASS, (0, 0, z), (62, 80, 11), 4)


def blade(p):
    handle(p)
    # Offset the chisel tip over the spine. A raised, bright cutting bevel
    # keeps the silhouette readable in the foreshortened low stance.
    p.plate(STEEL, 16, [(-37, 132), (77, 132), (62, 662), (-18, 884), (-38, 720)], 3)
    p.plate(WHITE, 12, [(60, 176), (92, 197), (75, 664), (-18, 884), (55, 640)], 2)
    p.plate(IRON, 21, [(-41, 165), (48, 169), (40, 632), (-18, 841), (-41, 698)], 3)
    p.plate(DARK, 24, [(-26, 196), (33, 202), (27, 620), (-15, 788)], 2)
    p.plate(GLOW, 26, [(-12, 221), (18, 223), (15, 617), (-13, 739)], 1)
    for i in range(3):
        p.box(DARK, (0, 0, 280 + 25*i), (28, 48, 9), 1, turn("X", 30))
    for z, length in [(389, 256), (576, 94), (662, 54)]:
        p.box(RUBBER, (0, -37, z), (30, 26, length), 5)
    p.box(GLOW, (0, -50, 397), (14, 4, 193), 1)
    # Split guard with a bright undercut visible from the player's eye.
    p.plate(DARK, 63, [(-106, 75), (-42, 110), (108, 108), (158, 185),
                       (69, 153), (-34, 166), (-113, 125)], 7)
    p.plate(PAINT, 49, [(-50, 136), (81, 136), (81, 208), (13, 263), (-50, 219)], 6)
    p.box(BRASS, (0, -50, 187), (27, 8, 49), 3)
    p.plate(IRON, 68, [(-114, 74), (-44, 107), (-57, 128), (-111, 119)], 4)
    p.box(GLOW, (0, -80, 91), (40, 54, 6), 2, turn("X", 25))
    p.plate(IRON, 68, [(63, 104), (111, 103), (142, 154), (96, 141)], 5)
    p.box(GLOW, (0, 92, 104), (37, 36, 5), 1)
    for sign in (-1, 1):
        p.disc(DARK, (sign*25, -10, 191), 29, 6, 8)
        p.disc(GLOW, (sign*29, -10, 191), 22, 4)
        p.disc(IRON, (sign*31, -10, 191), 16, 5, 8)
        p.bolt(sign*34, -10, 191, 10)
        for y in (30, 46, 62):
            p.box(WHITE, (sign*24, y, 172), (4, 8, 34), 1, turn("X", -21))


def hammer(p):
    handle(p, long=True)
    p.box(DARK, (0, -7, 411), (143, 296, 174), 26)
    p.box(IRON, (0, -112, 411), (160, 80, 188), 14)
    p.box(BRASS, (0, -155, 411), (145, 20, 158), 6)
    p.box(RUBBER, (0, -184, 411), (131, 55, 141), 15)
    for z in range(375, 450, 24):
        p.box(GLOW, (0, -212, z), (84, 6, 10), 2)
    p.plate(PAINT, 178, [(-88, 354), (-55, 300), (59, 300), (101, 385),
                         (90, 487), (54, 518), (-54, 518), (-88, 461)], 13)
    p.box(DARK, (0, 102, 411), (172, 53, 184), 10)
    p.box(GLOW, (0, 104, 411), (176, 12, 189), 5)
    p.box(IRON, (0, 0, 515), (122, 98, 21), 7)
    for sign in (-1, 1):
        # Caged pressure gauge. Keep the bar exposed from the back and side.
        p.disc(DARK, (sign*89, 3, 411), 78, 15, 8)
        p.disc(STEEL, (sign*97, 3, 411), 68, 7)
        p.disc(RUBBER, (sign*102, 3, 411), 59, 7)
        p.disc(GLOW, (sign*106, 3, 411), 51, 5)
        p.disc(DARK, (sign*109, 3, 411), 37, 7)
        p.disc(BRASS, (sign*114, 3, 411), 25, 8, 6)
        p.bolt(sign*119, 3, 411, 15)
        for i in range(6):
            a = i * tau / 6
            p.box(IRON, (sign*109, 3 + 45*cos(a), 411 + 45*sin(a)),
                  (6, 25, 7), rot=turn("X", i*60))
        for z in (351, 471):
            p.bolt(sign*81, -111, z, 10)
        for z in (385, 411, 437):
            p.box(DARK, (sign*80, -112, z), (5, 44, 13), 2, turn("X", -28))
    # The front shoe slides back into the housing on impact.
    p.joint("ram", p.binds["handle"])
    p.box(STEEL, (0, 161, 411), (126, 100, 142), 13)
    for y in (144, 164, 184):
        p.box(BRASS, (0, y, 411), (134, 11, 150), 4)
    p.box(IRON, (0, 226, 411), (195, 73, 208), 16)
    p.box(STEEL, (0, 263, 411), (189, 20, 199), 8)
    for sign in (-1, 1):
        p.box(DARK, (sign*97, 226, 411), (6, 50, 162), 2)
        for z in (357, 393, 429, 465):
            p.box(PAINT, (sign*101, 226, z), (4, 49, 18), 1, turn("X", 29))
    for x in (-60, 0, 60):
        for z in (350, 411, 472):
            p.box(RUBBER, (x, 275, z), (51, 16, 51), 5)


def bracer(p):
    p.box(RUBBER, (0, -177, -12), (109, 273, 105), 22)
    # Flare the sleeve down toward the elbow, past the bottom of the view.
    p.box(RUBBER, (0, -395, -73), (136, 355, 128), 26, turn("X", 21))
    for y in (-270, -304, -338):
        p.box(IRON, (0, y, (y + 203)*.38), (143, 18, 135), 7, turn("X", 21))
    p.box(IRON, (0, -165, -6), (130, 190, 126), 25)
    p.box(PAINT, (0, -172, 44), (115, 166, 55), 17)
    p.box(DARK, (0, -170, 71), (62, 98, 7), 3)
    for y in (-198, -171, -144):
        p.box(GLOW, (0, y, 76), (44, 12, 4), 1)
    p.box(STEEL, (0, -82, 0), (134, 24, 127), 10)
    p.box(GLOW, (0, -61, 0), (114, 11, 110), 4)
    p.box(DARK, (0, -42, 0), (126, 29, 116), 11)


def gauntlet(p, side):
    p.plate(RUBBER, 132, [(-33, -35), (38, -55), (91, -49), (104, 27),
                          (53, 58), (-33, 38)], 14)
    p.plate(PAINT, 141, [(-30, 22), (58, 34), (85, 63), (34, 72), (-24, 57)], 9)
    # The raised spine leaves the knuckle joints free to curl.
    p.box(IRON, (0, 18, 64), (65, 78, 14), 6, turn("X", 13))
    for i in (-1, 0, 1):
        p.box(GLOW, (0, 17 + i*19, 71 + i*4), (42 - i*9, 8, 5), 1, turn("X", 13))
    for sign in (-1, 1):
        p.disc(DARK, (sign*66, 8, 16), 26, 10)
        p.disc(STEEL, (sign*72, 8, 16), 19, 6, 8)
        p.bolt(sign*76, 8, 16, 12)
    for i, (length, height) in enumerate(((0, 2), (7, 6), (2, 0), (-12, -8))):
        x = side * (i - 1.5) * 37
        p.box(DARK, (x, 86 + length, height), (35, 69, 105), 10)
        p.box(STEEL, (x, 91 + length, 37 + height), (34, 63, 53), 8, turn("X", -12))
        p.box(BRASS, (x, 119 + length, 21 + height), (33, 22, 52), 6)
        p.box(IRON, (x, 110 + length, -27 + height), (32, 31, 42), 7)
        p.box(RUBBER, (x, 81 + length, -43 + height), (32, 44, 28), 6, turn("X", -14))
        p.box(DARK, (x, 89 + length, 64 + height), (25, 35, 6), 2, turn("X", -12))
        p.box(GLOW, (x, 89 + length, 67 + height), (12, 23, 4), 1, turn("X", -12))
    # Two thumb segments fold across the index and middle fingers.
    p.box(IRON, (-side*67, 44, -22), (49, 93, 54), 12, turn("X", -35))
    p.box(PAINT, (-side*83, 42, -19), (28, 73, 45), 9, turn("X", -35))
    p.disc(DARK, (-side*96, 52, -26), 16, 7, 8)
    p.bolt(-side*100, 52, -26, 10)
    p.box(PAINT, (-side*44, 78, -56), (78, 44, 40), 10, turn("Z", -side*21))


def pose(x, y, z, yaw, lean, twist):
    q = turn("Z", yaw) @ turn("X", -lean) @ turn("Z", twist)
    return Vector((x, y, z)) - PLACEMENT, q


def aim(x, y, z, point, edge):
    """Hold the grip at x, y, z with the blade along `point`, edge toward `edge`."""
    up = Vector(point).normalized()
    side = Vector(edge).cross(up).normalized()
    q = Matrix((side, up.cross(side), up)).transposed().to_quaternion()
    return Vector((x, y, z)) - PLACEMENT, q


def cut(x, y, z, normal, degrees, roll=0):
    """A point on a cut that turns about `normal`, the edge leading.

    At 0 the blade points as nearly straight ahead as the plane allows. A greater
    angle is further on: with `normal` up, that is from right to left. `roll`
    turns the edge that far off the plane, about the blade's own length.
    """
    normal = Vector(normal).normalized()
    ahead = Vector((0, 1, 0))
    ahead -= ahead.project(normal)
    point = Quaternion(normal, radians(degrees)) @ ahead
    place, q = aim(x, y, z, point, normal.cross(point))
    return place, q @ turn("Z", roll)


def track(rig, parts, joint, keys):
    # The raw mesh is already posed for engines showing only the bind pose.
    # Animate about the grip, never the locomotion root.
    point, rest = parts.binds[joint]
    previous = Quaternion()
    for ms, (position, rotation) in keys:
        q = rotation @ rest.inverted()
        if previous.dot(q) < 0:
            q.negate()
        key(rig, joint, ms // 10, q, (position - point) / 1000)
        previous = q


def export(folder, spans, sockets):
    scene = bpy.context.scene
    scene.render.fps = 100
    scene.frame_start = 0
    path = folder / "view.gltf"
    bpy.ops.export_scene.gltf(
        filepath=str(path), export_format="GLTF_SEPARATE", export_materials="NONE",
        export_animation_mode="ACTIONS", export_force_sampling=True,
        export_frame_range=False, export_optimize_animation_size=True,
        export_optimize_animation_keep_anim_armature=False,
    )
    doc = json.loads(path.read_text())
    prim, = doc["meshes"][0]["primitives"]
    assert len(doc["meshes"]) == len(doc["skins"]) == 1
    assert {"JOINTS_0", "WEIGHTS_0", "TEXCOORD_0"} <= prim["attributes"].keys()
    prim["material"] = 0
    doc["images"] = [{"uri": "metal.png"}]
    doc["samplers"] = [{"magFilter": 9728, "minFilter": 9984}]
    doc["textures"] = [{"source": 0, "sampler": 0}]
    doc["materials"] = [{
        "name": "Enamel", "extras": {"emissive": 1.6},
        "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0}, "metallicFactor": .45, "roughnessFactor": .39,
        },
    }]
    nodes = {doc["nodes"][i]["name"]: doc["nodes"][i] for i in doc["skins"][0]["joints"]}
    for name in sockets:
        nodes[name]["extras"] = {"socket": name}
    clips = {a["name"]: a for a in doc["animations"]}
    for name, (start, end) in spans.items():
        clip = clips[name]
        duration = max(doc["accessors"][s["input"]]["max"][0] for s in clip["samplers"])
        assert 0 <= start < end <= duration * 1000
        clip["extras"] = {"events": [{"name": "hit", "time": start/1000, "end": end/1000}]}
    path.write_text(json.dumps(doc, indent="\t") + "\n", newline="\n")


def weapon(name, paint, light, rest, build, clips, spans):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    folder = MODELS / name
    folder.mkdir(exist_ok=True)
    p = Parts()
    p.joint("handle", rest)
    build(p)
    sockets = {"grip_r": ("handle", (30, -4, 0))}
    rig = p.rig(sockets, {"ram": "handle"})
    for clip, keys in clips.items():
        action(rig, clip)
        track(rig, p, "handle", keys)
        if clip in RAM:
            axis = rest[1] @ Vector((0, 1, 0))
            for ms, travel in RAM[clip]:
                key(rig, "ram", ms // 10, Quaternion(), axis * (travel / 1000))
    atlas(folder, paint, light)
    export(folder, spans, sockets)


def fists():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    folder = MODELS / "fists"
    folder.mkdir(exist_ok=True)
    p = Parts()

    def arm(side, x, y, z, yaw, lift, roll):
        q = turn("Z", side*yaw) @ turn("X", lift) @ turn("Y", side*roll)
        return Vector((x*side, y, z)) - PLACEMENT, q

    # Offset the lead glove. The wrist hinges at the end of its bracer, so
    # cocking the hand doesn't also swing the whole sleeve across the view.
    parents = {}
    for joint, side in [("left", -1), ("right", 1)]:
        if side < 0:
            guard = arm(side, 201, 497, -110, 27, 36, -9)
        else:
            guard = arm(side, 214, 439, -133, 30, 32, -6)
        parents[joint] = joint + "_arm"
        p.joint(parents[joint], guard)
        bracer(p)
        p.joint(joint, guard)
        gauntlet(p, side)
    rig = p.rig({}, parents)

    def fist(side, *glove):
        # Centres the guard at the dev script's placement.
        point, q = arm(side, *glove)
        return point + Vector((60, 0, 0)), q

    # Each key is a time, the glove's pose, then how far the wrist bends down.
    guard_l, guard_r = (201, 497, -110, 27, 36, -9), (214, 439, -133, 30, 32, -6)
    drawn_l, drawn_r = (150, 540, -95, 34, 42, -6), (255, 384, -192, 14, 26, 12)
    # Below the bottom edge, and behind the eye.
    below_l, behind = (420, 150, -640, 30, 40, 0), (400, -700, -700, 0, 0, 0)
    clips = {
        "idle": (
            [(0, guard_l, 0), (740, (197, 503, -101, 27, 38, -9), -1), (1600, guard_l, 0)],
            [(0, guard_r, 0), (900, (210, 445, -124, 30, 34, -6), -1), (1600, guard_r, 0)]),
        "jab": (
            [(0, guard_l, 0), (40, (210, 457, -121, 27, 33, -4), 9),
             (100, (38, 717, -32, 18, 16, -8), 1), (120, (20, 757, -22, 18, 15, -9), -4),
             (150, (27, 728, -26, 18, 16, -8), 1), (220, (174, 550, -102, 23, 26, -4), 6),
             (300, guard_l, 0)],
            [(0, guard_r, 0), (150, (216, 426, -117, 32, 33, 6), 7), (300, guard_r, 0)]),
        "cross": (
            [(0, guard_l, 0), (210, (216, 426, -117, 32, 33, 6), 7), (420, guard_l, 0)],
            [(0, guard_r, 0), (80, (248, 397, -119, 32, 29, 9), 10),
             (150, (81, 700, -48, 24, 19, -7), 0), (190, (9, 793, -22, 23, 15, -12), -5),
             (220, (-17, 783, -26, 25, 15, -10), 1), (300, (135, 606, -99, 27, 20, -6), 5),
             (370, (220, 429, -138, 31, 31, -2), 3), (420, guard_r, 0)]),
        "cock": (
            [(0, guard_l, 0), (350, (156, 535, -98, 33, 41, -7), -2), (700, drawn_l, -3)],
            [(0, guard_r, 0), (180, (240, 408, -162, 22, 29, 4), 7),
             (350, (252, 389, -186, 15, 27, 11), 10), (700, drawn_r, 12)]),
        "haymaker": (
            [(0, drawn_l, -3), (120, (260, 400, -210, 26, 32, 4), 6),
             (260, (264, 396, -216, 26, 32, 4), 6), (460, guard_l, 0)],
            [(0, drawn_r, 12), (60, (380, 430, -150, 42, 22, 6), 8),
             (110, (210, 680, -60, 52, 14, -8), 0), (150, (20, 770, -30, 64, 10, -14), -5),
             (190, (-140, 730, -40, 76, 8, -16), -3), (240, (-190, 640, -80, 80, 10, -12), 2),
             (360, (120, 500, -160, 45, 24, -6), 5), (460, guard_r, 0)]),
        # The quick melee: the left glove alone, while the gun is lowered.
        "punch": (
            [(0, below_l, 8), (50, (330, 370, -330, 34, 38, 0), 9),
             (100, (105, 700, -65, 24, 20, -8), 2), (130, (45, 800, -22, 20, 14, -10), -5),
             (160, (52, 785, -26, 20, 14, -9), -2), (230, (170, 560, -170, 26, 26, -4), 5),
             (320, (400, 250, -520, 30, 38, 0), 8), (360, below_l, 8)],
            [(0, behind, 0), (360, behind, 0)]),
    }
    for clip, sides in clips.items():
        action(rig, clip)
        for joint, side, keys in zip(("left", "right"), (-1, 1), sides):
            track(rig, p, parents[joint], [(ms, fist(side, *glove)) for ms, glove, _ in keys])
            # rig_mesh uses model-aligned rest axes even on the hand joint.
            hinge = p.binds[joint][1] @ Vector((1, 0, 0))
            for ms, _, bend in keys:
                key(rig, joint, ms // 10, Quaternion(hinge, radians(bend)))
    atlas(folder, "bb284c", "ff7949")
    export(folder, {"jab": (90, 140), "cross": (160, 230),
                    "haymaker": (110, 190), "punch": (110, 170)}, {})


def main():
    # Only the mesh is built in this pose. The third-person mount is baked from it.
    rest = pose(246, 560, -209, 10, 53, 38)
    high = aim(305, 575, -190, (-.26, -.12, .95), (-.75, .66, 0))
    low = aim(310, 480, -250, (-.21, .97, .13), (-.95, -.20, .22))
    # The normal of the plane each cut stays in, named for the way it goes.
    down_left, down_right = (-.40, -.52, .75), (-.40, .52, -.75)
    down, up_left = (-.88, -.42, -.20), (.48, -.31, .82)
    weapon("blade", "e54132", "21f6ee", rest, blade, {
        "high_idle": [(0, high), (900, aim(301, 579, -181, (-.27, -.13, .95), (-.75, .66, 0))),
                      (1800, high)],
        "low_idle": [(0, low), (900, aim(308, 488, -242, (-.21, .97, .12), (-.95, -.20, .22))),
                     (1800, low)],
        "slash": [(0, high), (80, cut(360, 560, -120, down_left, -58)),
                  (120, cut(330, 680, -90, down_left, -35)),
                  (160, cut(170, 740, -110, down_left, 15)),
                  (200, cut(0, 690, -140, down_left, 65)),
                  (240, cut(-90, 640, -170, down_left, 88)),
                  (290, cut(-100, 610, -190, down_left, 94)),
                  (350, cut(140, 540, -330, down_left, 30)), (400, high)],
        "backslash": [(0, high), (80, cut(-80, 600, -160, down_right, -70)),
                      (120, cut(-30, 700, -120, down_right, -40)),
                      (160, cut(120, 740, -110, down_right, 10)),
                      (200, cut(290, 690, -120, down_right, 60)),
                      (240, cut(380, 640, -150, down_right, 84)),
                      (290, cut(400, 600, -190, down_right, 90)), (400, high)],
        "overhead": [(0, high), (130, cut(230, 500, 60, down, -100)),
                     (200, cut(220, 520, 90, down, -110)),
                     (250, cut(190, 640, 50, down, -75)),
                     (290, cut(170, 740, -60, down, -30)),
                     (330, cut(160, 720, -150, down, 4)),
                     (400, cut(160, 700, -175, down, 11)),
                     (500, cut(250, 590, -260, down, -12)), (600, high)],
        "thrust": [(0, low), (40, aim(335, 400, -270, (-.21, .97, .13), (-.95, -.20, .22))),
                   (90, aim(180, 860, -215, (-.12, .96, .24), (-.95, -.12, .22))),
                   (110, aim(165, 905, -205, (-.11, .96, .24), (-.95, -.12, .22))),
                   (140, aim(168, 890, -207, (-.11, .96, .24), (-.95, -.12, .22))),
                   (240, aim(285, 560, -248, (-.19, .97, .15), (-.95, -.18, .22))),
                   (320, low)],
        "rising": [(0, low), (70, cut(345, 500, -295, up_left, -27, -7)),
                   (110, cut(305, 620, -260, up_left, -14, -7)),
                   (150, cut(225, 730, -165, up_left, 18, -7)),
                   (190, cut(140, 720, -75, up_left, 52, -7)),
                   (230, cut(108, 690, -48, up_left, 68, -7)),
                   (270, cut(110, 680, -52, up_left, 69, -7)),
                   (420, low)],
    }, {"slash": (120, 200), "backslash": (120, 200), "overhead": (250, 330),
        "thrust": (80, 140), "rising": (110, 190)})

    raised = aim(245, 600, -185, (.34, -.22, .91), (-.12, 1, .28))
    ready = pose(240, 562, -237, -14, 51, 52)
    weapon("hammer", "f5ab27", "a8ff3a", ready, hammer, {
        "idle": [(0, ready), (1100, pose(236, 562, -228, -12, 52, 51)), (2200, ready)],
        "slam": [(0, ready), (180, pose(231, 494, 12, -16, 3, 36)),
                 (260, pose(201, 531, 48, -13, -6, 33)),
                 (330, pose(145, 639, -28, 2, 32, 21)),
                 (370, pose(97, 699, -79, 6, 58, 14)),
                 (390, pose(81, 719, -89, 7, 60, 13)),
                 (420, pose(80, 714, -91, 7, 61, 13)),
                 (490, pose(-24, 649, -180, 14, 89, 9)),
                 (560, pose(7, 603, -226, 15, 97, 16)),
                 (640, pose(163, 554, -266, -9, 92, 31)),
                 (710, pose(219, 521, -242, -6, 62, 42)), (800, ready)],
        # No hit span here, to exercise the authored milliseconds fallback.
        "sweep": [(0, ready), (170, pose(308, 502, -156, -34, 55, 69)),
                  (280, pose(28, 661, -125, -21, 72, 72)),
                  (410, pose(-231, 495, -134, 40, 84, 80)),
                  (560, pose(82, 503, -293, 24, 91, 67)),
                  (640, pose(213, 530, -245, -11, 72, 59)), (700, ready)],
        "windup": [(0, ready), (200, aim(252, 580, -205, (.02, .20, .98), (-.45, .88, -.15))),
                   (450, aim(246, 598, -188, (.28, -.14, .94), (-.18, .98, .20))), (900, raised)],
        "crush": [(0, raised), (70, aim(225, 590, -110, (.30, -.32, .90), (-.10, .95, .33))),
                  (130, aim(170, 640, -10, (.06, .12, .99), (0, .99, -.12))),
                  (190, aim(95, 740, -95, (-.06, .94, .30), (0, .30, -.95))),
                  (220, aim(92, 740, -102, (-.06, .95, .26), (0, .26, -.95))),
                  (300, aim(80, 700, -170, (-.04, .99, .02), (0, .02, -1))),
                  (420, aim(90, 640, -225, (-.02, .99, -.06), (0, -.06, -1))),
                  (560, pose(160, 554, -266, -6, 90, 30)),
                  (670, pose(219, 525, -248, -8, 64, 42)), (760, ready)],
    }, {"slam": (340, 430), "crush": (170, 270)})
    fists()


if __name__ == "__main__":
    main()
