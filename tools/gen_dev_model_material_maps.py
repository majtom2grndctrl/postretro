#!/usr/bin/env python3
"""Regenerate the material sibling maps of every model under content/dev/models.

Usage: gen_dev_model_material_maps.py [--only <name>] [--previews <dir>]

Paths resolve from this file, so it runs from any directory. Three sources,
by what the model shipped with:

  painted   A flat-painted texture and nothing else: every map comes from its
            material classes (gen_model_material_maps.py). Weapons take drawn
            panel seams as relief. A character's texture is too fine for
            that, so it takes no `_n`. The mutant's is photo detail, so its
            highlight follows brightness (`--shaded`).
  pbr       glTF normal and metallic-roughness maps, converted by the table in
            docs/level_design.md, Model Materials.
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
    "cyberpunk_warrior_f/warrior_rebaked_baseColor.png",
    "limitator/LimitatorBodyFinalGreyCombinedt1.png",
    "limitator/LimitatorHeadFinalCombined1.png",
    "mutant/Mutant_diffuse.png",
    "mutant_arm_cannon/ArmCannon_diffuse.png",
    "mutant_arm_cannon/Mutant_diffuse.png",
    "rodin_sci-fi_trooper_m/trooper_rebaked_baseColor.png",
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

# Photo-detail textures: classes would speckle.
SHADED = {
    "mutant/Mutant_diffuse.png",
    "mutant_arm_cannon/Mutant_diffuse.png",
}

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
    classes = [] if name in NO_GLOW else GLOW_CLASSES
    painted.generate(MODELS / name, normal, classes, preview=preview,
                     shaded=name in SHADED, **options)


def gen_pbr(base: Path, normal: Path, metallic_roughness: Path) -> None:
    """glTF maps to siblings of `base`. The glTF set carries no highlight
    brightness, so `_s` is built from the other two: smooth and metallic
    texels glint."""
    stem = base.with_suffix("")
    size = Image.open(base).size
    save(Path(f"{stem}_n.png"), flip_green(load_rgb(normal, size)), "RGB")
    packed = load_rgb(metallic_roughness, size)
    smoothness = 255.0 - packed[..., 1]
    metallic = packed[..., 2]
    save(Path(f"{stem}_p.png"), smoothness, "L")
    save(Path(f"{stem}_t.png"), metallic, "L")
    save(Path(f"{stem}_s.png"), 0.35 * smoothness + 0.45 * metallic, "L")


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
    # Metal's glint is half white, half the albedo's hue; fabric's is mostly
    # the albedo's hue, like the painted blue class.
    save(src / "EXO_diffuse_t.png", np.where(metal, 120.0, 220.0), "L")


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
    if args.only in "decraniated_low_poly_retro_pixel":
        textures = MODELS / "decraniated_low_poly_retro_pixel" / "textures"
        gen_pbr(
            textures / "Scene_-_Root_baseColor.png",
            textures / "Scene_-_Root_normal.png",
            textures / "Scene_-_Root_metallicRoughness.png",
        )
    if args.only in "exo_red":
        gen_exo_red()


if __name__ == "__main__":
    main()
