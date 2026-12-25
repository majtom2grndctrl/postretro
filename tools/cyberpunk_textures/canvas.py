"""A drawing surface that carries colour, height, highlight and glow together.

Each texel holds a palette ramp and a step on it, a height in texels (0 is the
true surface, negative sinks), a specular intensity, a smoothness and a glow.
Drawing wraps on a tiling axis, so a shape that crosses an edge reappears on the
other side; on a non-tiling axis it is clipped. Normals come from the height
alone, never from the colour.

Nothing here uses a transcendental function or the `random` module, so every
machine computes the same texels.
"""

import math

from . import png

# Surface Depth reach of each name prefix, in texels each way
# (crates/render-data/src/material.rs). `_h` is scaled by it, so one height unit
# drawn here is one texel of parallax in the engine.
DEPTH_TEXELS = {"concrete": 6, "metal": 2, "grate": 3}


def lattice(seed, x, y):
    """A repeatable value in [0, 1) for one lattice point."""
    z = (seed * 0x9E3779B1 + x * 0x85EBCA6B + y * 0xC2B2AE35) & 0xFFFFFFFF
    z = ((z ^ (z >> 16)) * 0x7FEB352D) & 0xFFFFFFFF
    z = ((z ^ (z >> 15)) * 0x846CA68B) & 0xFFFFFFFF
    return ((z ^ (z >> 16)) & 0xFFFFFF) / 16777216.0


class Canvas:
    def __init__(self, name, width, height, ramp, step, *, tiles="uv", spec=40,
                 smooth=None, glows=False, depth=True):
        """`tiles` is "uv", "u" or "" (a single-face piece)."""
        self.name, self.width, self.height, self.tiles = name, width, height, tiles
        self.glows = glows
        self.depth = DEPTH_TEXELS.get(name.split("_", 1)[0]) if depth else None
        count = width * height
        self.ramp = [ramp] * count
        self.step = [step] * count
        self.rise = [0.0] * count
        self.spec = [spec] * count
        self.smooth = None if smooth is None else [smooth] * count
        self.glow = [(0, 0, 0)] * count

    # --- addressing -----------------------------------------------------

    def index(self, x, y):
        """The texel's index, wrapped on tiling axes; None when clipped."""
        if "u" in self.tiles:
            x %= self.width
        elif not 0 <= x < self.width:
            return None
        if "v" in self.tiles:
            y %= self.height
        elif not 0 <= y < self.height:
            return None
        return y * self.width + x

    def set(self, x, y, ramp=None, step=None, rise=None, spec=None, smooth=None,
            glow=None, shade=0, lift=0.0):
        i = self.index(x, y)
        if i is None:
            return
        if ramp is not None:
            self.ramp[i] = ramp
        if step is not None:
            self.step[i] = step
        self.step[i] += shade
        if rise is not None:
            self.rise[i] = float(rise)
        self.rise[i] += lift
        if spec is not None:
            self.spec[i] = spec
        if smooth is not None and self.smooth is not None:
            self.smooth[i] = smooth
        if glow is not None:
            self.glow[i] = glow

    # --- shapes ---------------------------------------------------------

    def rect(self, x, y, w, h, **paint):
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                self.set(xx, yy, **paint)

    def bevel(self, x, y, w, h, *, light=1, dark=-1, **paint):
        """A raised plate: lit top and left edges, shaded bottom and right."""
        self.rect(x, y, w, h, **paint)
        for xx in range(x, x + w):
            self.set(xx, y, shade=light)
            self.set(xx, y + h - 1, shade=dark)
        for yy in range(y + 1, y + h - 1):
            self.set(x, yy, shade=light)
            self.set(x + w - 1, yy, shade=dark)

    def disc(self, cx, cy, radius, inner=0.0, **paint):
        """Texels whose centre lies in [inner, radius] of (cx, cy), in texels."""
        reach = int(radius) + 1
        for y in range(int(cy) - reach, int(cy) + reach + 1):
            for x in range(int(cx) - reach, int(cx) + reach + 1):
                d = math.sqrt((x + 0.5 - cx) ** 2 + (y + 0.5 - cy) ** 2)
                if inner <= d <= radius:
                    self.set(x, y, **paint)

    def path(self, points, width=1, **paint):
        """A polyline of horizontal, vertical and diagonal runs, `width` thick."""
        covered = []
        seen = set()
        for (x0, y0), (x1, y1) in zip(points, points[1:]):
            steps = max(abs(x1 - x0), abs(y1 - y0), 1)
            for s in range(steps + 1):
                x = x0 + ((x1 - x0) * s * 2 + steps) // (steps * 2)
                y = y0 + ((y1 - y0) * s * 2 + steps) // (steps * 2)
                for dy in range(width):
                    for dx in range(width):
                        if (x + dx, y + dy) not in seen:
                            seen.add((x + dx, y + dy))
                            covered.append((x + dx, y + dy))
        for x, y in covered:
            self.set(x, y, **paint)

    def stamp(self, x, y, rows, scale=1, **paint):
        """Paint every '#' of a small bitmap, each as `scale` x `scale` texels."""
        for r, row in enumerate(rows):
            for c, mark in enumerate(row):
                if mark == "#":
                    self.rect(x + c * scale, y + r * scale, scale, scale, **paint)

    def bolt(self, x, y, *, rise=1.0):
        """A 2 x 2 bolt head with its shadow under it."""
        self.set(x, y, shade=2, rise=rise, spec=170)
        self.set(x + 1, y, shade=1, rise=rise, spec=170)
        self.set(x, y + 1, shade=0, rise=rise, spec=170)
        self.set(x + 1, y + 1, shade=-1, rise=rise, spec=170)
        self.set(x, y + 2, shade=-1)
        self.set(x + 1, y + 2, shade=-2)

    def streak(self, x, y, length, *, ramp=None, shade=-1, width=1):
        """A run down the face that thins to one column and breaks up at its tail."""
        for t in range(length):
            wide = width if t * 2 < length else 1
            for dx in range(wide):
                if t * 4 >= length * 3 and t % 2:
                    continue
                if ramp is None:
                    self.set(x + dx, y + t, shade=shade)
                else:
                    i = self.index(x + dx, y + t)
                    if i is not None:
                        self.ramp[i] = ramp
                        self.step[i] = 3 if t * 3 < length else 2

    # --- weathering -----------------------------------------------------

    def _noise(self, seed, x, y, cell):
        """Value noise with `cell`-texel features, periodic over the image."""
        across, down = max(1, self.width // cell), max(1, self.height // cell)
        fx, fy = x * across / self.width, y * down / self.height
        x0, y0 = int(fx), int(fy)
        tx, ty = fx - x0, fy - y0
        a = lattice(seed, x0 % across, y0 % down)
        b = lattice(seed, (x0 + 1) % across, y0 % down)
        c = lattice(seed, x0 % across, (y0 + 1) % down)
        d = lattice(seed, (x0 + 1) % across, (y0 + 1) % down)
        top = a + (b - a) * tx
        return top + (c + (d - c) * tx - top) * ty

    def mottle(self, seed, cell=8, low=0.3, high=0.74, only=None):
        """Darken and lighten clumps of texels by one step."""
        for y in range(self.height):
            for x in range(self.width):
                i = y * self.width + x
                if only is not None and self.ramp[i] is not only:
                    continue
                v = self._noise(seed, x, y, cell) * 0.7 + self._noise(seed + 1, x, y, 2) * 0.3
                if v < low:
                    self.step[i] -= 1
                elif v > high:
                    self.step[i] += 1

    def specks(self, seed, share, shade, only=None):
        """Step a sparse `share` of single texels: grit, pits and chips."""
        for y in range(self.height):
            for x in range(self.width):
                i = y * self.width + x
                if only is not None and self.ramp[i] is not only:
                    continue
                if lattice(seed, x, y) < share:
                    self.step[i] += shade

    # --- export ---------------------------------------------------------

    def _rows(self, values):
        return [values[y * self.width:(y + 1) * self.width] for y in range(self.height)]

    def colour_rows(self):
        return self._rows([r[max(0, min(len(r) - 1, s))] for r, s in zip(self.ramp, self.step)])

    def _rise_at(self, x, y):
        x = x % self.width if "u" in self.tiles else max(0, min(self.width - 1, x))
        y = y % self.height if "v" in self.tiles else max(0, min(self.height - 1, y))
        return self.rise[y * self.width + x]

    def normal_rows(self):
        """Tangent-space normals, +X along U and +Y down the image."""
        out = []
        for y in range(self.height):
            for x in range(self.width):
                nx = -(self._rise_at(x + 1, y) - self._rise_at(x - 1, y)) / 2.0
                ny = -(self._rise_at(x, y + 1) - self._rise_at(x, y - 1)) / 2.0
                length = math.sqrt(nx * nx + ny * ny + 1.0)
                out.append(tuple(int(n / length * 127.0 + 128.5) for n in (nx, ny, 1.0)))
        return self._rows(out)

    def height_rows(self):
        return self._rows([
            max(0, min(255, int(128.5 + h * 128.0 / self.depth))) for h in self.rise
        ])

    def maps(self):
        """Every file of this surface: name to (rows, PNG colour type)."""
        files = {
            f"{self.name}.png": (self.colour_rows(), png.RGB),
            f"{self.name}_n.png": (self.normal_rows(), png.RGB),
            f"{self.name}_s.png": (self._rows(self.spec), png.GREY),
        }
        if self.depth is not None:
            files[f"{self.name}_h.png"] = (self.height_rows(), png.GREY)
        if self.smooth is not None:
            files[f"{self.name}_p.png"] = (self._rows(self.smooth), png.GREY)
        if self.glows:
            files[f"{self.name}_e.png"] = (self._rows(self.glow), png.RGB)
        return files
