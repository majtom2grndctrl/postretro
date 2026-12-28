#!/usr/bin/env python3
"""Cut the dev models' runtime textures down from their art-source originals.

Usage: resize_dev_model_textures.py

Reads `art-source/models/<name>/` and writes `content/dev/models/<name>/`.
Then regenerate the derived material maps (gen_dev_model_material_maps.py) and
bake each changed model.
"""
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "art-source" / "models"
MODELS = ROOT / "content" / "dev" / "models"

# Runtime size of every source texture, and how its texels average.
COLOR, NORMAL, DATA = "color", "normal", "data"
TEXTURES = {
    "exo_red/BODY_diffuse.png": ((512, 512), COLOR),
    "exo_red/BODY_normal.png": ((512, 512), NORMAL),
    "exo_red/BODY_specular.png": ((512, 512), DATA),
    "exo_red/EXO_diffuse.png": ((512, 512), COLOR),
    "exo_red/EXO_normal.png": ((512, 512), NORMAL),
    "exo_red/EXO_specular.png": ((512, 512), DATA),
    "exo_red/BROW_diffuse.png": ((256, 256), COLOR),
    "limitator/LimitatorBodyFinalGreyCombinedt1.png": ((512, 256), COLOR),
    "limitator/LimitatorHeadFinalCombined1.png": ((512, 256), COLOR),
    "mutant/Mutant_diffuse.png": ((512, 512), COLOR),
    "mutant_arm_cannon/Mutant_diffuse.png": ((512, 512), COLOR),
    "cyberpunk_warrior_f/warrior_rebaked_baseColor.png": ((512, 512), COLOR),
    "rodin_sci-fi_trooper_m/trooper_rebaked_baseColor.png": ((512, 512), COLOR),
}


def box(plane: np.ndarray, size) -> np.ndarray:
    image = Image.fromarray(plane.astype(np.float32), "F")
    return np.asarray(image.resize(size, Image.Resampling.BOX))


def to_linear(c: np.ndarray) -> np.ndarray:
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c: np.ndarray) -> np.ndarray:
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def resize(image: Image.Image, size, kind: str) -> Image.Image:
    if image.mode == "P":
        image = image.convert("RGBA" if "transparency" in image.info else "RGB")
    data = np.asarray(image).astype(np.float32) / 255.0
    planes = data[..., None] if data.ndim == 2 else data

    def each(values):
        return np.stack([box(values[..., i], size) for i in range(values.shape[-1])], -1)

    if kind == NORMAL:
        vector = each(planes[..., :3] * 2.0 - 1.0)
        length = np.linalg.norm(vector, axis=-1, keepdims=True)
        vector = np.where(length > 1e-4, vector / np.maximum(length, 1e-4), (0.0, 0.0, 1.0))
        out = vector * 0.5 + 0.5
        if planes.shape[-1] == 4:
            out = np.concatenate([out, each(planes[..., 3:])], -1)
    elif kind == COLOR and planes.shape[-1] == 4:
        # Weighted by coverage, so hidden texels never tint an edge.
        alpha = planes[..., 3:]
        linear = to_linear(planes[..., :3])
        small_alpha = each(alpha)
        covered = each(linear * alpha) / np.maximum(small_alpha, 1e-6)
        color = np.where(small_alpha > 1e-6, covered, each(linear))
        out = np.concatenate([to_srgb(np.clip(color, 0, 1)), small_alpha], -1)
    elif kind == COLOR:
        out = to_srgb(np.clip(each(to_linear(planes)), 0, 1))
    else:
        out = each(planes)
    out = np.clip(out * 255.0 + 0.5, 0, 255).astype(np.uint8)
    # Rebuilt from a raw array, so no colour-management chunk survives.
    return Image.fromarray(out[..., 0] if data.ndim == 2 else out, image.mode)


def main() -> None:
    for name, (size, kind) in TEXTURES.items():
        with Image.open(SOURCE / name) as image:
            resize(image, size, kind).save(MODELS / name, optimize=True)
        print(f"wrote {name} {size[0]}x{size[1]} {kind}")


if __name__ == "__main__":
    main()
