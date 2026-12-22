#!/usr/bin/env python3
"""Generate a model's material sibling maps from its painted diffuse texture.

Usage:
    gen_model_material_maps.py <texture.png> [--no-normal] [--glow-max-area F]
                               [--glow-classes green,blue] [--glow-peak N]
                               [--glow-saturation F] [--shaded]
                               [--preview out.png]

Writes `<stem>_s.png`, `_p.png`, `_t.png` beside the texture, `_e.png` when
some texel glows, and `_n.png` when some texel tilts. Every sibling it does
not write is deleted, a hand-painted one included, so the files on disk are
always this run's: `_e` when nothing glows, `_n` when nothing tilts or with
`--no-normal`, `_t` with `--shaded`.

The texture is read as flat painted material classes: black furniture, grey
metal, white casing, warm paint, green and blue parts. Each class takes one
specular intensity, smoothness and tint.

`--shaded` is for a texture with painted shading or photo detail, where
classes would speckle: highlight brightness follows the texel's brightness,
smoothness is one satin value, and no `_t` is written.

Relief is drawn on a grid SS times finer than the texel grid, a groove
narrower than one texel, and each texel takes the area average of the fine
normals inside it. A seam arrives as a pale tilt on the texels beside it.
Grooves follow two things: hard steps between painted regions, and drawn
linework one texel wide. A drawn line is found by shape, not by contrast, so
a faint outline takes a groove along its whole length or none of it.

Normal encoding is the engine's: +X along increasing U, +Y along increasing V
(image down).
"""
import argparse
from pathlib import Path

import numpy as np
from PIL import Image

SS = 8                 # fine samples per texel edge
GROOVE_WIDTH = 0.6     # texels, full width
GROOVE_DEPTH = 0.3     # texels
SEAM_STEP = 0.22       # channel step, 0-1, that makes a hard seam
LINE_STEP = 0.09       # channel step, 0-1, on both sides of a drawn line
LINE_MIN_TEXELS = 4    # shorter line fragments are grain, not linework

UNMAPPED, BLACK, GREY, WHITE, WARM, GREEN, BLUE = range(7)
CLASS_NAMES = ("unmapped", "black", "grey", "white", "warm", "green", "blue")

# class: (specular intensity, smoothness, tint) as bytes.
MATERIAL = {
    UNMAPPED: (0, 48, 0),
    BLACK: (10, 100, 0),
    GREY: (120, 160, 0),
    WHITE: (70, 200, 0),
    WARM: (50, 140, 160),
    GREEN: (30, 120, 0),
    BLUE: (90, 175, 220),
}

SHADED_SPECULAR = 0.3  # highlight brightness per unit of texel brightness
SHADED_SMOOTHNESS = 120

GLOW_PEAK = 200        # a glowing texel's brightest channel, 0-255
GLOW_SATURATION = 0.5
GLOW_MAX_AREA = 0.0025  # largest glowing region, as a fraction of the texture


def saturation(rgb: np.ndarray) -> np.ndarray:
    peak = rgb.max(axis=-1)
    trough = rgb.min(axis=-1)
    return np.where(peak > 0.0, (peak - trough) / np.maximum(peak, 1e-6), 0.0)


def classify(rgba: np.ndarray) -> np.ndarray:
    rgb = rgba[..., :3].astype(np.float32) / 255.0
    peak = rgb.max(axis=-1)
    sat = saturation(rgb)
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    cls = np.zeros(peak.shape, dtype=np.int32)
    mapped = rgba[..., 3] > 0
    grey = sat < 0.25
    cls[mapped & grey & (peak < 0.10)] = BLACK
    cls[mapped & grey & (peak >= 0.10) & (peak < 0.70)] = GREY
    cls[mapped & grey & (peak >= 0.70)] = WHITE
    colour = mapped & ~grey
    cls[colour & (peak < 0.10)] = BLACK
    cls[colour & (peak >= 0.10) & (r >= g) & (g >= b)] = WARM
    cls[colour & (peak >= 0.10) & (g > r) & (g >= b)] = GREEN
    cls[colour & (peak >= 0.10) & (b > r) & (b > g)] = BLUE
    cls[colour & (cls == UNMAPPED)] = WARM
    return cls


def components(mask: np.ndarray) -> tuple[np.ndarray, list[int]]:
    """Label 8-connected regions of `mask`; returns labels (0 = none) and sizes."""
    labels = np.zeros(mask.shape, dtype=np.int32)
    sizes = [0]
    h, w = mask.shape
    for sy, sx in zip(*np.nonzero(mask)):
        if labels[sy, sx]:
            continue
        label = len(sizes)
        labels[sy, sx] = label
        stack = [(sy, sx)]
        count = 0
        while stack:
            y, x = stack.pop()
            count += 1
            for ny in range(max(y - 1, 0), min(y + 2, h)):
                for nx in range(max(x - 1, 0), min(x + 2, w)):
                    if mask[ny, nx] and not labels[ny, nx]:
                        labels[ny, nx] = label
                        stack.append((ny, nx))
        sizes.append(count)
    return labels, sizes


def line_texels(rgb: np.ndarray, mapped: np.ndarray) -> np.ndarray:
    """Texels of drawn linework: darker or lighter than both neighbours across
    one axis by LINE_STEP, in runs of at least LINE_MIN_TEXELS."""
    luma = rgb.max(axis=-1)
    line = np.zeros(luma.shape, dtype=bool)
    for axis in (0, 1):
        before = np.roll(luma, 1, axis=axis)
        after = np.roll(luma, -1, axis=axis)
        both = np.roll(mapped, 1, axis=axis) & np.roll(mapped, -1, axis=axis)
        dip = (before - luma > LINE_STEP) & (after - luma > LINE_STEP)
        peak = (luma - before > LINE_STEP) & (luma - after > LINE_STEP)
        found = (dip | peak) & both & mapped
        # np.roll wraps: the border row and column have no neighbour there.
        edge = [slice(None), slice(None)]
        for index in (0, -1):
            edge[axis] = index
            found[tuple(edge)] = False
        line |= found
    labels, sizes = components(line)
    keep = np.array(sizes) >= LINE_MIN_TEXELS
    return keep[labels]


def seam_edges(rgb: np.ndarray, mapped: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Texel edges that take a groove: `step_x[y, x]` lies between texels x and
    x + 1, `step_y[y, x]` between y and y + 1.

    Seams against unmapped texels do not count: an island's edge is a mesh
    edge, which the geometry already turns.
    """
    line = line_texels(rgb, mapped)
    diff_x = np.abs(rgb[:, 1:] - rgb[:, :-1]).max(axis=-1)
    diff_y = np.abs(rgb[1:, :] - rgb[:-1, :]).max(axis=-1)
    # A hard step is a seam on its own: painted gradients and grain stay
    # below it. A drawn line's own edges count at the lower line step.
    step_x = diff_x > SEAM_STEP
    step_x |= (diff_x > LINE_STEP) & (line[:, 1:] ^ line[:, :-1])
    step_x &= mapped[:, 1:] & mapped[:, :-1]
    step_y = diff_y > SEAM_STEP
    step_y |= (diff_y > LINE_STEP) & (line[1:, :] ^ line[:-1, :])
    step_y &= mapped[1:, :] & mapped[:-1, :]
    return step_x, step_y


def distance_to_seam(step_x: np.ndarray, step_y: np.ndarray, shape) -> np.ndarray:
    """Distance, in texels, from each fine sample to the nearest seam, exact
    out to the groove's half width and no smaller than it beyond."""
    th, tw = shape
    dist = np.full((th * SS, tw * SS), 1e6, dtype=np.float32)
    fine_x = np.repeat(np.repeat(step_x, SS, axis=0), SS, axis=1)
    # The two fine columns, or rows, that straddle each marked texel edge.
    last_x = fine_x & (np.arange(fine_x.shape[1]) % SS == SS - 1)
    seam = np.zeros(dist.shape, dtype=bool)
    seam[:, :last_x.shape[1]] |= last_x
    seam[:, 1:last_x.shape[1] + 1] |= last_x
    fine_y = np.repeat(np.repeat(step_y, SS, axis=0), SS, axis=1)
    last_y = fine_y & (np.arange(fine_y.shape[0]) % SS == SS - 1)[:, None]
    seam[:last_y.shape[0], :] |= last_y
    seam[1:last_y.shape[0] + 1, :] |= last_y
    dist[seam] = 0.5
    # Chamfer relaxation. The groove's half width is under three fine
    # samples, so three rounds reach every sample the profile reads.
    for _ in range(3):
        padded = np.pad(dist, 1, constant_values=1e6)
        orth = np.minimum.reduce([
            padded[:-2, 1:-1], padded[2:, 1:-1], padded[1:-1, :-2], padded[1:-1, 2:],
        ]) + np.float32(1.0)
        diag = np.minimum.reduce([
            padded[:-2, :-2], padded[:-2, 2:], padded[2:, :-2], padded[2:, 2:],
        ]) + np.float32(1.4142)
        dist = np.minimum.reduce([dist, orth, diag])
    return dist / SS


def panel_normal(rgba: np.ndarray, cls: np.ndarray) -> np.ndarray:
    """Unit normals per texel, shape (h, w, 3), engine convention."""
    rgb = rgba[..., :3].astype(np.float32) / 255.0
    step_x, step_y = seam_edges(rgb, cls != UNMAPPED)
    dist = distance_to_seam(step_x, step_y, cls.shape)

    # Groove profile: smooth dip of half-width GROOVE_WIDTH / 2.
    t = np.clip(dist / (GROOVE_WIDTH / 2.0), 0.0, 1.0)
    height = -GROOVE_DEPTH * (1.0 - t * t * (3.0 - 2.0 * t))    # texels

    # Fine-grid slopes, in texels per texel.
    nx = -np.gradient(height, axis=1) * SS
    ny = -np.gradient(height, axis=0) * SS
    nz = np.ones_like(height)
    inv = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)

    def area(a: np.ndarray) -> np.ndarray:
        h, w = a.shape
        return a.reshape(h // SS, SS, w // SS, SS).mean(axis=(1, 3))

    normal = np.stack([area(nx * inv), area(ny * inv), area(nz * inv)], axis=-1)
    return normal / np.linalg.norm(normal, axis=-1, keepdims=True)


def glow_mask(rgba: np.ndarray, cls: np.ndarray, classes, max_area: float,
              peak=GLOW_PEAK, min_saturation: float = GLOW_SATURATION) -> np.ndarray:
    """Texels that emit: bright, saturated paint of a glowing class, in
    regions no larger than `max_area` of the texture. A larger region is a painted
    panel, and a glowing panel washes the model out. `peak` is one byte for
    every class, or a map from class to byte."""
    rgb = rgba[..., :3].astype(np.float32) / 255.0
    floor = np.full(len(CLASS_NAMES), 256, dtype=np.int32)
    for key in classes:
        floor[key] = peak[key] if isinstance(peak, dict) else peak
    bright = rgba[..., :3].max(axis=-1) >= floor[cls]
    lit = bright & (saturation(rgb) >= min_saturation)
    labels, sizes = components(lit)
    keep = np.array(sizes) <= max_area * cls.size
    keep[0] = False
    return keep[labels]


def save(path: Path, array: np.ndarray, mode: str) -> None:
    # Rebuilt from a raw array, so no colour-management chunk survives.
    Image.fromarray(array.astype(np.uint8), mode).save(path)


def generate(texture: Path, normal: bool, glow_classes, glow_max_area: float,
             preview: Path | None = None, glow_peak=GLOW_PEAK,
             glow_saturation: float = GLOW_SATURATION, shaded: bool = False) -> None:
    rgba = np.asarray(Image.open(texture).convert("RGBA"))
    cls = classify(rgba)
    stem = texture.with_suffix("")

    if shaded:
        mapped = cls != UNMAPPED
        brightness = rgba[..., :3].max(axis=-1) * SHADED_SPECULAR
        save(Path(f"{stem}_s.png"), np.where(mapped, brightness, 0), "L")
        save(Path(f"{stem}_p.png"), np.full(cls.shape, SHADED_SMOOTHNESS), "L")
        Path(f"{stem}_t.png").unlink(missing_ok=True)
    else:
        for index, suffix in enumerate(("_s", "_p", "_t")):
            plane = np.zeros(cls.shape, dtype=np.uint8)
            for key, values in MATERIAL.items():
                plane[cls == key] = values[index]
            save(Path(f"{stem}{suffix}.png"), plane, "L")

    glow = glow_mask(rgba, cls, glow_classes, glow_max_area, glow_peak, glow_saturation)
    emissive_path = Path(f"{stem}_e.png")
    if glow.any():
        save(emissive_path, np.where(glow[..., None], rgba[..., :3], 0), "RGB")
    else:
        emissive_path.unlink(missing_ok=True)

    normal_path = Path(f"{stem}_n.png")
    tilted = 0
    normals = None
    if normal:
        normals = panel_normal(rgba, cls)
        tilt = np.degrees(np.arccos(np.clip(normals[..., 2], -1.0, 1.0)))
        tilted = int((tilt > 0.5).sum())
    if tilted:
        save(normal_path, np.clip((normals * 0.5 + 0.5) * 255.0 + 0.5, 0, 255), "RGB")
    else:
        normal_path.unlink(missing_ok=True)

    counts = ", ".join(
        f"{CLASS_NAMES[key]} {int((cls == key).sum())}" for key in sorted(MATERIAL)
    )
    print(f"{texture}: {counts}; glowing {int(glow.sum())}; tilted {tilted}")

    if preview is not None and normals is not None:
        write_preview(preview, rgba, normals, glow)


def write_preview(path: Path, rgba: np.ndarray, normals: np.ndarray, glow: np.ndarray) -> None:
    """The sheet lit from the upper left, beside its glow mask, four times up."""
    light = np.array([-0.5, -0.6, 0.62], dtype=np.float32)
    light /= np.linalg.norm(light)
    halfway = light + np.array([0.0, 0.0, 1.0], dtype=np.float32)
    halfway /= np.linalg.norm(halfway)
    albedo = rgba[..., :3].astype(np.float32) / 255.0
    ndl = np.clip(normals @ light, 0.0, 1.0)
    ndh = np.clip(normals @ halfway, 0.0, 1.0)
    lit = albedo * (0.25 + 0.9 * ndl[..., None]) + 0.5 * (ndh ** 48)[..., None]
    emit = np.where(glow[..., None], albedo, albedo * 0.12)
    sheet = np.concatenate([lit, emit], axis=1)
    image = Image.fromarray(np.clip(sheet * 255.0, 0, 255).astype(np.uint8), "RGB")
    image.resize((image.width * 4, image.height * 4), Image.NEAREST).save(path)


def parse_classes(text: str) -> list[int]:
    return [CLASS_NAMES.index(name) for name in text.split(",") if name]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("texture", type=Path)
    parser.add_argument("--no-normal", action="store_true",
                        help="write no _n, and delete one already there: for a texture "
                             "too fine for drawn seams")
    parser.add_argument("--glow-classes", default="green,blue",
                        help="classes that may glow (default: green,blue)")
    parser.add_argument("--glow-max-area", type=float, default=GLOW_MAX_AREA,
                        help="largest glowing region, as a fraction of the texture "
                             "(default: %(default)s)")
    parser.add_argument("--glow-peak", type=int, default=GLOW_PEAK,
                        help="a glowing texel's brightest channel, 0-255 (default: %(default)s)")
    parser.add_argument("--glow-saturation", type=float, default=GLOW_SATURATION,
                        help="a glowing texel's least saturation, 0-1 (default: %(default)s)")
    parser.add_argument("--shaded", action="store_true",
                        help="highlight from brightness, not classes, and delete any _t: "
                             "for shaded or photo textures")
    parser.add_argument("--preview", type=Path, default=None)
    args = parser.parse_args()
    generate(args.texture, not args.no_normal, parse_classes(args.glow_classes),
             args.glow_max_area, args.preview, args.glow_peak, args.glow_saturation,
             args.shaded)


if __name__ == "__main__":
    main()
