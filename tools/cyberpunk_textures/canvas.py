"""A drawing surface that carries colour, height, material and glow together.

Each texel holds a palette ramp and a step on it, a height in texels (0 is the
true surface, negative sinks), the stuff it is made of, the dirt and rain on it,
and a glow. Drawing wraps on a tiling axis, so a shape that crosses an edge
reappears on the other side; on a non-tiling axis it is clipped. Every map comes
from these fields: normals from height, highlights from stuff, never from colour.

Nothing here uses a transcendental function or the `random` module, so every
machine computes the same texels.
"""

import math

from . import png
from .stuff import REFLECTS_FROM, RUSTED, STONE

# Surface Depth reach of each name prefix, in texels each way
# (crates/render-data/src/material.rs). `_h` is scaled by it, so one height unit
# drawn here is one texel of parallax in the engine. An opaque `glass` is flat,
# and `cloth` is no engine prefix, so neither has an `_h`.
DEPTH_TEXELS = {"concrete": 6, "metal": 2, "grate": 3, "wood": 2}


def lattice(seed, x, y):
    """A repeatable value in [0, 1) for one lattice point."""
    z = (seed * 0x9E3779B1 + x * 0x85EBCA6B + y * 0xC2B2AE35) & 0xFFFFFFFF
    z = ((z ^ (z >> 16)) * 0x7FEB352D) & 0xFFFFFFFF
    z = ((z ^ (z >> 15)) * 0x846CA68B) & 0xFFFFFFFF
    return ((z ^ (z >> 16)) & 0xFFFFFF) / 16777216.0


class Canvas:
    def __init__(self, name, width, height, ramp, step, *, tiles="uv", stuff=STONE,
                 reflects=False, glows=False, depth=True):
        """`tiles` is "uv", "u" or "" (a single-face piece).

        `reflects` lets glossy texels cross the reflection threshold: a deliberate
        cost, because every face wearing the image then takes a probe.
        """
        self.name, self.width, self.height, self.tiles = name, width, height, tiles
        self.reflects, self.glows = reflects, glows
        self.depth = DEPTH_TEXELS.get(name.split("_", 1)[0]) if depth else None
        count = width * height
        self.ramp = [ramp] * count
        self.step = [step] * count
        self.rise = [0.0] * count
        self.stuff = [stuff] * count
        self.dirt = [0] * count
        self.rain = [False] * count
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

    def set(self, x, y, ramp=None, step=None, rise=None, stuff=None, glow=None,
            shade=0, lift=0.0, dirt=0, rain=None):
        """Paint one texel. New stuff arrives clean and dry."""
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
        if stuff is not None:
            self.stuff[i], self.dirt[i], self.rain[i] = stuff, 0, False
        self.dirt[i] += dirt
        if rain is not None:
            self.rain[i] = rain
        if glow is not None:
            self.glow[i] = glow

    def is_on(self, x, y, ramps):
        """Whether the texel is painted from one of `ramps`."""
        i = self.index(x, y)
        return i is not None and any(self.ramp[i] is ramp for ramp in ramps)

    # --- shapes ---------------------------------------------------------

    def rect(self, x, y, w, h, **paint):
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                self.set(xx, yy, **paint)

    def bevel(self, x, y, w, h, *, light=1, dark=-1, **paint):
        """A plate with lit top and left edges, shaded bottom and right."""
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

    def stencil(self, x, y, rows, seed, ramp, step, stuff, wear=0.2, scale=1):
        """A sprayed mark with `wear` of its texels rubbed away."""
        for r, row in enumerate(rows):
            for c, mark in enumerate(row):
                for t in range(scale * scale):
                    at = x + c * scale + t % scale, y + r * scale + t // scale
                    if mark == "#" and lattice(seed, *at) >= wear:
                        self.set(*at, ramp=ramp, step=step, stuff=stuff)

    def bolt(self, x, y, *, rise=1.0, stuff=None):
        """A 2 x 2 bolt head with its shadow under it."""
        self.set(x, y, shade=2, rise=rise, stuff=stuff)
        self.set(x + 1, y, shade=1, rise=rise, stuff=stuff)
        self.set(x, y + 1, shade=0, rise=rise, stuff=stuff)
        self.set(x + 1, y + 1, shade=-1, rise=rise, stuff=stuff)
        self.set(x, y + 2, shade=-1)
        self.set(x + 1, y + 2, shade=-2)

    def cylinder(self, left, top, width, height, ramp, base, stuff, *, sunk=-2.0,
                 proud=1.0):
        """A round upright run seen face on, lit from the upper left."""
        for col in range(width):
            t = (col + 0.5) / width * 2.0 - 1.0
            rise = sunk + (proud - sunk) * math.sqrt(1.0 - t * t)
            shade = -1 if t < -0.75 else 1 if t < -0.45 else 2 if t < -0.15 else \
                1 if t < 0.1 else 0 if t < 0.5 else -1 if t < 0.8 else -2
            self.rect(left + col, top, 1, height, ramp=ramp, step=base + shade,
                      rise=rise, stuff=stuff)

    def set_back(self, texels):
        """Sink the whole piece, so what is raised afterwards stands further out.

        A shade under `texels`: the engine's terraces round it to the whole step, and
        `specular_rows` keeps treating the face as a face rather than a groove.
        """
        self.rise = [rise - (texels - 0.1) for rise in self.rise]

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

    def clumps(self, seed, cell):
        """(x, y, value in [0, 1)) for every texel: broad clumps with ragged edges."""
        for y in range(self.height):
            for x in range(self.width):
                yield x, y, (self._noise(seed, x, y, cell) * 0.7
                             + self._noise(seed + 1, x, y, 2) * 0.3)

    def mottle(self, seed, cell=8, low=0.3, high=0.74, only=None):
        """Darken and dirty some clumps of texels by one step, lighten others."""
        for x, y, v in self.clumps(seed, cell):
            if only is not None and not self.is_on(x, y, (only,)):
                continue
            if v < low:
                self.set(x, y, shade=-1, dirt=1)
            elif v > high:
                self.set(x, y, shade=1)

    def specks(self, seed, share, shade, only=None):
        """Step a sparse `share` of single texels: grit, pits and chips."""
        for y in range(self.height):
            for x in range(self.width):
                if only is not None and not self.is_on(x, y, (only,)):
                    continue
                if lattice(seed, x, y) < share:
                    self.set(x, y, shade=shade)

    def stain(self, seed, cell, cut, ramp, over, *, shade=0, top=0, bottom=None):
        """Swap `over` ramps for `ramp` in clumps above `cut`, within some rows."""
        for x, y, v in self.clumps(seed, cell):
            if top <= y < (self.height if bottom is None else bottom) and v > cut \
                    and self.is_on(x, y, over):
                self.set(x, y, ramp=ramp, shade=shade, dirt=1)

    def run(self, seed, x, y, length, width, *, over, ramp=None, edge=None, shade=-1,
            rain=False):
        """Water down a face: it wanders, narrows and breaks up toward its tail.

        `ramp` stains the run and `edge` the tide line down its sides, on texels
        painted from `over` alone. `rain` leaves it wet, so it glints.
        """
        for t in range(length):
            gone = t / length
            wide = max(1, int(width * (1.0 - gone * gone) + 0.5))
            left = x + (width - wide) // 2 + int((lattice(seed, t // 7, 1) - 0.5) * 2.6)
            for dx in range(-1, wide + 1):
                at = left + dx, y + t
                if not self.is_on(*at, over) or lattice(seed + 1, dx, t // 2) < gone * 1.5 - 0.8:
                    continue
                if 0 <= dx < wide:
                    self.set(*at, ramp=ramp, shade=shade, dirt=0 if rain else 1,
                             rain=rain or None)
                elif edge is not None and lattice(seed + 2, dx, t // 3) < 0.7:
                    self.set(*at, ramp=edge, dirt=1)

    def bleed(self, x, y, length, *, ramp, width=1):
        """Rust weeping from a fixing: dark at the source, thinning to flecks."""
        for t in range(length):
            wide = width if t * 2 < length else 1
            for dx in range(wide):
                if t * 2 >= length and t % 2:
                    continue
                self.set(x + dx, y + t, ramp=ramp, step=2 if t * 3 < length else 1,
                         stuff=RUSTED)

    def tape(self, x, y, w, h, ramp, step, stuff, *, lift=0.0):
        """A strip of repair tape: creased across, its cut ends lifting."""
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                along = (xx - x) if w > h else (yy - y)
                pick = lattice(x * 7 + y, along, 0)
                crease = -1 if pick < 0.16 else 1 if pick > 0.86 else 0
                self.set(xx, yy, ramp=ramp, step=step + crease, stuff=stuff, lift=lift)
        for xx in range(x, x + w):
            self.set(xx, y + h, shade=-1)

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

    def specular_rows(self):
        out = []
        for stuff, dirt, rain, rise in zip(self.stuff, self.dirt, self.rain, self.rise):
            value = stuff.spec
            for _ in range(min(dirt, 3)):
                value = value * 3 // 4
            if rise <= -1.0:
                value = value * 2 // 5  # down in a groove, little light gets out
            out.append(max(value, 44) if rain else value)
        return self._rows(out)

    def smooth_rows(self):
        """Smoothness, held under the reflection threshold unless `reflects`."""
        out = []
        for stuff, dirt, rain in zip(self.stuff, self.dirt, self.rain):
            value = max(1, stuff.smooth - 11 * min(dirt, 3))
            if rain:
                value = max(value, REFLECTS_FROM - 3)
            out.append(value if self.reflects else min(value, REFLECTS_FROM - 1))
        return self._rows(out)

    def tint_rows(self):
        return self._rows([stuff.tint // (1 + min(dirt, 3))
                           for stuff, dirt in zip(self.stuff, self.dirt)])

    def maps(self):
        """Every file of this surface: name to (rows, PNG colour type)."""
        files = {
            f"{self.name}.png": (self.colour_rows(), png.RGB),
            f"{self.name}_n.png": (self.normal_rows(), png.RGB),
            f"{self.name}_s.png": (self.specular_rows(), png.GREY),
            f"{self.name}_p.png": (self.smooth_rows(), png.GREY),
            f"{self.name}_t.png": (self.tint_rows(), png.GREY),
        }
        if self.depth is not None:
            files[f"{self.name}_h.png"] = (self.height_rows(), png.GREY)
        if self.glows:
            files[f"{self.name}_e.png"] = (self._rows(self.glow), png.RGB)
        return files
