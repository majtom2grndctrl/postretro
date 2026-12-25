#!/usr/bin/env python3
"""Regenerate the material sibling maps of every model under content/dev/models.

Usage: gen_dev_model_material_maps.py [--only <name>] [--previews <dir>]

Paths resolve from this file, so it runs from any directory. Three sources,
by what the model shipped with:

  painted   A flat-painted texture and nothing else: every map comes from its
            material classes (gen_model_material_maps.py). Weapons take drawn
            panel seams as relief. A character's texture is too fine for
            that, so it takes no `_n`.
  surfaces  A character's shaded texture, read as what each part is made of:
            cloth matte, armour polished, skin soft (SURFACES below).
            The decraniated model also keeps its own normal map; its
            metallic-roughness map says nothing useful.
  exo_red   Authored normal and specular maps plus a fabric mask.

After a run, bake each changed model: `postretro bake-model-textures <gltf>`.
"""
import argparse
from pathlib import Path

import numpy as np
from PIL import Image

import gen_model_material_maps as painted

MODELS = Path(__file__).resolve().parents[1] / "content" / "dev" / "models"

# Painted textures that take relief: drawn at a texel scale where a panel
# seam is a line or a step, never grain.
WEAPONS = sorted(
    path.relative_to(MODELS).as_posix()
    for path in (MODELS / "cyberpunk_weapons").glob("*/texture.png")
)

# Painted textures that take highlight and glow only.
FLAT = [
    "ar_4/Black.png",
    "ar_4/Grey.png",
    "ar_4/Main.png",
    "ar_4/White.png",
    "mutant_arm_cannon/ArmCannon_diffuse.png",
]

# The shotgun's glow predates the general rule and was tuned by eye: every
# green texel, every bright blue one, whatever the region's size.
GLOW_OVERRIDES = {
    "cyberpunk_weapons/shotgun/texture.png": dict(
        glow_max_area=1.0,
        glow_peak={painted.GREEN: 0, painted.BLUE: 200},
        glow_saturation=0.0,
    ),
}

# Glow no paint shows: dark slots lit from inside. Each entry is the slots'
# texel rectangles (left, top, right, bottom; the last two exclusive) and the
# light's colour in sRGB bytes. The darker the paint, the brighter the slot.
# The plasma rifle's top vents take the hue its bolts and their light share.
LIT_SLOTS = {
    "cyberpunk_weapons/rpg/texture.png": (
        [(7, row, 15, row + 1) for row in (9, 11, 13)],
        (80, 206, 255),
    ),
}


def ramp(value: np.ndarray, low: float, high: float) -> np.ndarray:
    """0 below `low`, 1 above `high`, smooth between."""
    x = np.clip((value - low) / (high - low), 0.0, 1.0)
    return x * x * (3.0 - 2.0 * x)


# A character's texture, read as what each part is made of. The first entry
# is the base material; each later surface is laid over it by a weight from
# 0 to 1, so a material fades in across painted shading and never speckles.
# A weight sees the texel's brightness `v` (largest channel), saturation `s`
# and channels `r`, `g`, `b`, all 0-1. Values are (highlight brightness,
# smoothness, tint) bytes: tint 0 glints white, 255 in the paint's own hue.
def neutral(f, low, high):
    return ramp(f["v"], low, high) * (1.0 - ramp(f["s"], 0.2, 0.4))


SURFACES = {
    "cyberpunk_warrior_f/warrior_rebaked_baseColor.png": [
        ("bodysuit fabric", None, (14, 70, 0)),
        ("silver armour plate", lambda f: neutral(f, 0.42, 0.62), (150, 205, 0)),
        ("skin", lambda f: ramp(f["s"], 0.12, 0.25) * ramp(f["v"], 0.35, 0.5)
            * (f["r"] >= f["g"]) * (f["g"] >= f["b"]), (22, 95, 0)),
        ("neon trim", lambda f: ramp(f["s"], 0.45, 0.6) * ramp(f["v"], 0.55, 0.7), (90, 190, 255)),
    ],
    "rodin_sci-fi_trooper_m/trooper_rebaked_baseColor.png": [
        ("undersuit", None, (16, 75, 0)),
        ("white armour shell", lambda f: neutral(f, 0.5, 0.75), (110, 215, 0)),
        ("blue plate", lambda f: ramp(f["s"], 0.2, 0.35) * (f["b"] > f["r"])
            * ramp(f["v"], 0.2, 0.35), (70, 160, 190)),
    ],
    "limitator/LimitatorBodyFinalGreyCombinedt1.png": [
        ("combat cloth", None, (12, 60, 0)),
        ("pads and webbing", lambda f: ramp(f["v"], 0.14, 0.24), (45, 120, 0)),
    ],
    "limitator/LimitatorHeadFinalCombined1.png": [
        ("mask rubber", None, (30, 110, 0)),
        ("fittings and hose ribs", lambda f: ramp(f["v"], 0.2, 0.4), (90, 180, 0)),
    ],
    "mutant/Mutant_diffuse.png": [
        ("hide in shadow", None, (12, 110, 0)),
        ("moist hide", lambda f: ramp(f["v"], 0.2, 0.7), (60, 135, 0)),
        ("bone", lambda f: neutral(f, 0.6, 0.8), (70, 150, 0)),
        ("denim", lambda f: ramp(f["s"], 0.2, 0.35) * (f["b"] > f["r"])
            * (1.0 - ramp(f["v"], 0.4, 0.55)), (8, 50, 0)),
        ("crystal", lambda f: ramp(f["s"], 0.45, 0.6) * ramp(f["v"], 0.55, 0.7)
            * (f["g"] > f["r"]), (170, 225, 220)),
    ],
}
SURFACES["mutant_arm_cannon/Mutant_diffuse.png"] = SURFACES["mutant/Mutant_diffuse.png"]

# Dead skin dries out; what lies open under it stays wet. Wet surfaces carry
# a water film: bright, sharp, and white whatever colour is underneath.
DECRANIATED = "decraniated_low_poly_retro_pixel/textures/Scene_-_Root_baseColor.png"
SURFACES[DECRANIATED] = [
    ("dried hide", None, (10, 55, 0)),
    ("raw membrane", lambda f: ramp(f["v"], 0.45, 0.6), (75, 165, 0)),
    ("open flesh", lambda f: (1.0 - ramp(f["v"], 0.14, 0.26)) * ramp(f["s"], 0.3, 0.5),
        (180, 190, 0)),
]

# The trooper's only bright saturated texels are stray specks.
NO_GLOW = {"rodin_sci-fi_trooper_m/trooper_rebaked_baseColor.png"}

GLOW_CLASSES = [painted.GREEN, painted.BLUE]


def load_rgb(path: Path, size=None) -> np.ndarray:
    image = Image.open(path).convert("RGB")
    if size is not None and image.size != size:
        image = image.resize(size, Image.BILINEAR)
    return np.asarray(image).astype(np.float32)


def save(path: Path, array: np.ndarray, mode: str) -> None:
    # Rebuilt from a raw array, so no colour-management chunk survives.
    Image.fromarray(np.clip(array + 0.5, 0, 255).astype(np.uint8), mode).save(path)
    print(f"wrote {path} {mode}")


def flip_green(normal: np.ndarray) -> np.ndarray:
    """glTF normal map to the engine's: +Y runs down the image."""
    out = normal.copy()
    out[..., 1] = 255.0 - out[..., 1]
    return out


def gen_painted(name: str, normal: bool, previews: Path | None) -> None:
    preview = None
    if previews is not None and normal:
        preview = previews / (name.replace("/", "_").removesuffix(".png") + "_preview.png")
    options = dict(glow_max_area=painted.GLOW_MAX_AREA)
    options.update(GLOW_OVERRIDES.get(name, {}))
    painted.generate(MODELS / name, normal, GLOW_CLASSES, preview=preview, **options)
    if name in LIT_SLOTS:
        light_slots(name)


def light_slots(name: str) -> None:
    """Add a sheet's LIT_SLOTS to its `_e` sibling, or start one."""
    texture = MODELS / name
    emissive = Path(f"{texture.with_suffix('')}_e.png")
    paint = load_rgb(texture)
    glow = load_rgb(emissive) if emissive.exists() else np.zeros_like(paint)
    slots, color = LIT_SLOTS[name]
    for left, top, right, bottom in slots:
        area = np.s_[top:bottom, left:right]
        dark = 1.0 - ramp(paint[area].max(axis=-1), 13.0, 100.0)
        glow[area] = np.maximum(glow[area], dark[..., None] * np.array(color, dtype=np.float32))
    save(emissive, glow, "RGB")


def gen_surfaces(name: str) -> None:
    texture = MODELS / name
    rgba = np.asarray(Image.open(texture).convert("RGBA"))
    rgb = rgba[..., :3].astype(np.float32) / 255.0
    features = dict(v=rgb.max(axis=-1), s=painted.saturation(rgb),
                    r=rgb[..., 0], g=rgb[..., 1], b=rgb[..., 2])
    surfaces = SURFACES[name]
    planes = [np.full(rgb.shape[:2], value, dtype=np.float32) for value in surfaces[0][2]]
    for label, weight, values in surfaces[1:]:
        w = weight(features).astype(np.float32)
        print(f"  {label}: {float(w.mean()) * 100.0:.1f}% of the sheet")
        planes = [plane * (1.0 - w) + value * w for plane, value in zip(planes, values)]
    mapped = rgba[..., 3] > 0
    stem = texture.with_suffix("")
    save(Path(f"{stem}_s.png"), np.where(mapped, planes[0], 0.0), "L")
    save(Path(f"{stem}_p.png"), planes[1], "L")
    save(Path(f"{stem}_t.png"), planes[2], "L")

    cls = painted.classify(rgba)
    classes = [] if name in NO_GLOW else GLOW_CLASSES
    glow = painted.glow_mask(rgba, cls, classes, painted.GLOW_MAX_AREA)
    emissive = Path(f"{stem}_e.png")
    if glow.any():
        save(emissive, np.where(glow[..., None], rgba[..., :3], 0).astype(np.float32), "RGB")
    else:
        emissive.unlink(missing_ok=True)


def gen_gltf_normal(base: Path, normal: Path) -> None:
    """A glTF normal map to the `_n` sibling of `base`."""
    size = Image.open(base).size
    save(Path(f"{base.with_suffix('')}_n.png"), flip_green(load_rgb(normal, size)), "RGB")


def gen_exo_red() -> None:
    src = MODELS / "exo_red"

    # Body: normal and specular intensity only.
    body_size = Image.open(src / "BODY_diffuse.png").size
    save(src / "BODY_diffuse_n.png", flip_green(load_rgb(src / "BODY_normal.png", body_size)), "RGB")
    save(src / "BODY_diffuse_s.png", load_rgb(src / "BODY_specular.png", body_size)[..., 0], "L")

    # Exo armour: the full set.
    exo_size = Image.open(src / "EXO_diffuse.png").size
    diffuse = load_rgb(src / "EXO_diffuse.png")
    save(src / "EXO_diffuse_n.png", flip_green(load_rgb(src / "EXO_normal.png", exo_size)), "RGB")
    spec = load_rgb(src / "EXO_specular.png", exo_size)[..., 0]

    peak = diffuse.max(axis=-1)
    trough = diffuse.min(axis=-1)
    saturation = np.where(peak > 1.0, (peak - trough) / np.maximum(peak, 1.0), 0.0)
    blue = diffuse[..., 2]
    # Fabric: the saturated blue weave. Metal: everything else.
    fabric = (saturation > 0.25) & (blue >= diffuse[..., 0]) & (blue > 40.0)
    metal = ~fabric

    # The source map is authored for a brighter specular model: scale it.
    save(src / "EXO_diffuse_s.png", spec * np.where(metal, 0.6, 0.3), "L")
    # Metal polished, fabric satin.
    save(src / "EXO_diffuse_p.png", np.where(metal, 170.0, 100.0), "L")
    # Metal glints in its own hue; fabric's glint is nearly white.
    save(src / "EXO_diffuse_t.png", np.where(metal, 200.0, 40.0), "L")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--only", default="", help="models whose path contains this")
    parser.add_argument("--previews", type=Path, default=None,
                        help="write a lit preview of each relief sheet here")
    args = parser.parse_args()
    if args.previews is not None:
        args.previews.mkdir(parents=True, exist_ok=True)

    for name in WEAPONS:
        if args.only in name:
            gen_painted(name, True, args.previews)
    for name in FLAT:
        if args.only in name:
            gen_painted(name, False, args.previews)
    for name in SURFACES:
        if args.only in name:
            gen_surfaces(name)
    if args.only in DECRANIATED:
        # Its metallic-roughness map is fully rough with speckled metal, so
        # only the normal map is taken from the model.
        base = MODELS / DECRANIATED
        gen_gltf_normal(base, base.with_name("Scene_-_Root_normal.png"))
    if args.only in "exo_red":
        gen_exo_red()


if __name__ == "__main__":
    main()
