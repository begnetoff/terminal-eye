#!/usr/bin/env python3
"""A field of animated eyes drawn with terminal characters."""

import json
import math
import os
import random
import re
import select
import signal
import socket
import struct
import sys
import termios
import time
from dataclasses import dataclass
from functools import lru_cache
from fcntl import ioctl


CSI = "\x1b["
ENTER = CSI + "?1049h" + CSI + "?25l" + CSI + "?1003h" + CSI + "?1006h" + CSI + "?1004h"
LEAVE = CSI + "?2026l" + CSI + "?1004l" + CSI + "?1006l" + CSI + "?1003l" + CSI + "0m" + CSI + "?25h" + CSI + "?1049l"
MOUSE = re.compile(rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])")
RAMP = " .,:;░░▒▒▓▓██"
HINT = "ЛКМ · закрыть   Пробел · моргнуть   Q · выход"
EMPTY = (" ", None)
BLANK = (" ", None, None)


def clamp(value, low=0.0, high=1.0):
    return min(high, max(low, value))


def smooth(low, high, value):
    t = clamp((value - low) / (high - low))
    return t * t * (3.0 - 2.0 * t)


def mix(a, b, weight):
    return tuple(x + (y - x) * weight for x, y in zip(a, b))


def character(density):
    return RAMP[round(clamp(density) * (len(RAMP) - 1))]


@lru_cache(maxsize=4096)
def ink(rgb):
    return f"{CSI}38;2;{rgb[0]};{rgb[1]};{rgb[2]}m"


def bell(distance):
    return math.exp(-distance * distance)


def blink_cover(elapsed):
    if elapsed < 0:
        return 0.0
    if elapsed < 0.095:
        return smooth(0.0, 0.095, elapsed)
    return 1.0 - smooth(0.126, 0.320, elapsed)


@dataclass
class Motion:
    started: float
    blink_at: float
    last_frame: float
    x: float = 0.0
    y: float = -0.025
    pointer: tuple[int, int] | None = None
    pending_blink: float | None = None

    def blink(self, now):
        self.blink_at = now
        self.pending_blink = None

    def target(self, scene, desktop_pointer):
        if desktop_pointer is None:
            return self.pointer
        px, py = desktop_pointer
        if self.pointer is None or not (1 <= px <= scene.cols and 1 <= py <= scene.rows):
            return desktop_pointer
        return self.pointer

    def advance(self, now, eye, pointer):
        age = now - self.started
        if pointer is None:
            tx = 0.079 * math.sin(age * 0.8) + 0.028 * math.sin(age * 2.1)
            ty = -0.029 + 0.031 * math.sin(age * 1.3)
        else:
            px, py = eye.local(*pointer)
            tx = 0.38 * math.tanh(px * 1.62)
            ty = 0.166 * math.tanh(py * 2.5) - 0.015

        tremor = bell((age % 4.23 - 3.69) / 0.092)
        tx += 0.020 * tremor * math.sin(age * 92)
        ty += 0.013 * tremor * math.sin(age * 77)

        spring = -math.expm1(-13.5 * (now - self.last_frame))
        self.x += (tx - self.x) * spring
        self.y += (ty - self.y) * spring
        self.last_frame = now

        elapsed = now - self.blink_at
        cover = blink_cover(elapsed)
        if elapsed >= 0.320:
            if self.pending_blink is not None:
                self.blink_at = self.pending_blink
                self.pending_blink = None
            elif random.random() < 0.14:
                self.blink_at = now + 0.115
                self.pending_blink = now + random.uniform(2.4, 5.7)
            else:
                self.blink_at = now + random.uniform(2.4, 5.7)

        pupil = 0.659 + 0.070 * math.sin(age * 1.38) + 0.026 * math.sin(age * 3.5) + 0.035 * cover
        return cover, self.x, self.y, pupil


@dataclass(frozen=True)
class Palette:
    sclera: tuple[int, int, int]
    shadow: tuple[int, int, int]
    iris: tuple[int, int, int]
    iris_light: tuple[int, int, int]
    lid: tuple[int, int, int]
    glint: tuple[int, int, int]


HEART = Palette((242, 223, 206), (64, 19, 29), (138, 16, 24), (255, 97, 42), (207, 59, 68), (255, 245, 232))
PALETTES = (
    HEART,
    Palette((248, 141, 128), (98, 15, 27), (171, 15, 39), (255, 79, 53), (225, 40, 48), (255, 217, 170)),
    Palette((235, 225, 208), (59, 46, 58), (83, 92, 101), (194, 217, 225), (161, 116, 118), (251, 255, 255)),
    Palette((199, 230, 218), (31, 64, 71), (24, 93, 91), (116, 251, 181), (86, 152, 142), (229, 255, 241)),
    Palette((225, 210, 247), (73, 36, 91), (99, 33, 141), (223, 110, 251), (166, 81, 167), (255, 225, 255)),
    Palette((253, 210, 164), (101, 41, 17), (144, 62, 14), (255, 201, 77), (183, 83, 46), (255, 248, 192)),
    Palette((197, 220, 250), (41, 55, 109), (35, 80, 182), (87, 178, 255), (114, 133, 211), (235, 247, 255)),
)
PUPIL_INK = (8, 5, 12)


@dataclass(frozen=True)
class Anatomy:
    upper: float
    lower: float
    tilt: float
    mirror: int
    iris_radius: float
    pupil_width: float
    phase: float


@dataclass(frozen=True)
class Sample:
    x: float
    y: float
    grain: float
    curve: float
    upper: float
    lower: float
    seam: float
    light: float
    veins: float


class Eye:
    def __init__(self, palette, anatomy, now, rng, primary=False):
        self.palette = palette
        self.shape = anatomy
        self.primary = primary
        self.rng = rng
        self.born = now
        self.dismissed = None
        self.expires = math.inf if primary else now + rng.uniform(23, 52)
        self.blink_at = now + rng.uniform(3.0, 9.0)
        self.open_time = rng.uniform(0.95, 2.35)
        self.look_x = 0.0
        self.look_y = 0.0
        self.last_frame = now
        self.seed = rng.getrandbits(32)
        self.cos = math.cos(anatomy.tilt)
        self.sin = math.sin(anatomy.tilt)
        self.lashes = self.make_lashes()

    def place(self, x, y, radius, aspect, rows, cols):
        self.cx, self.cy, self.radius, self.aspect = x, y, radius, aspect
        vertical = max(self.shape.upper, self.shape.lower)
        self.rx = radius * (1.01 + 0.18 * abs(self.sin))
        self.ry = radius * aspect * (vertical + 0.13 + 0.83 * abs(self.sin))
        # The drawing bounds include the folds and lashes outside the opening.
        reach = vertical + 0.39
        span_x = radius * (1.15 * self.cos + reach * abs(self.sin))
        span_y = radius * aspect * (reach * self.cos + 1.15 * abs(self.sin))
        grain = random.Random(self.seed)
        samples = []
        for row in range(max(1, math.floor(y - span_y)), min(rows - 1, math.ceil(y + span_y)) + 1):
            for col in range(max(1, math.floor(x - span_x)), min(cols, math.ceil(x + span_x)) + 1):
                noise = grain.random() - 0.5
                top = self.prepare(col, row - 0.25, noise)
                bottom = self.prepare(col, row + 0.25, noise)
                if top is not None or bottom is not None:
                    samples.append(((row, col), top, bottom))
        self.samples = samples

    def prepare(self, col, row, noise):
        x, y = self.local(col, row)
        if abs(x) >= 1:
            return None
        curve, upper, lower, seam = self.contours(x)
        if not upper - 0.32 < y < lower + 0.25:
            return None
        return Sample(x, y, noise, curve, upper, lower, seam, self.light_at(x, y), self.veins_at(x, y))

    def local(self, col, row):
        x = (col - self.cx) / self.radius
        y = (row - self.cy) / (self.radius * self.aspect)
        return (x * self.cos + y * self.sin) * self.shape.mirror, y * self.cos - x * self.sin

    def screen(self, x, y):
        x *= self.shape.mirror
        col = self.cx + self.radius * (x * self.cos - y * self.sin)
        row = self.cy + self.radius * self.aspect * (x * self.sin + y * self.cos)
        return round(row), round(col)

    def contours(self, x):
        curve = max(0.0, 1.0 - x * x) ** 0.68
        axis = 0.022 - 0.049 * x + 0.018 * curve * math.sin(5.0 * x + self.shape.phase)
        upper = axis - self.shape.upper * curve * (1.0 + 0.16 * x)
        lower = axis + self.shape.lower * curve * (1.0 - 0.13 * x)
        return curve, upper, lower, axis + self.shape.lower * curve * 0.51

    def light_at(self, x, y):
        # Treat the visible surface as part of a sphere lit from above and left.
        nx = (x * self.cos * self.shape.mirror - y * self.sin) * 0.96
        ny = (y * self.cos + x * self.shape.mirror * self.sin) * 1.42
        nz = math.sqrt(max(0.0, 1.0 - nx * nx - ny * ny))
        return clamp((0.77 * nz - 0.40 * nx - 0.51 * ny - 0.02) * 1.19)

    def veins_at(self, x, y):
        phase = self.shape.phase + (1.4 if x > 0 else 0.0)
        side = abs(x)
        margin = smooth(0.26, 0.90, side)
        trunk = (0.030 * math.sin(19 * x + phase) + 0.014 * math.sin(44 * x + phase)
                 + 0.056 * math.sin(5.0 * x - phase))
        fork = 0.43 * (1.0 - side)
        twig = 0.028 * math.sin(21 * side + phase)
        return margin * (
            bell((y - trunk) / 0.024)
            + 0.84 * bell((y - trunk + fork) / 0.020)
            + 0.67 * bell((y - trunk - fork * 1.42) / 0.019)
            + 0.54 * bell((y - trunk + fork * 1.68 + twig) / 0.017)
        )

    def make_lashes(self):
        rng = random.Random(self.seed)
        lashes = []
        for lower, count in ((False, 28 if self.primary else 14), (True, 16 if self.primary else 6)):
            for index in range(count):
                x = -0.87 + 1.76 * index / (count - 1) + rng.uniform(-0.017, 0.017)
                length = rng.uniform(0.047, 0.157) * (0.63 if lower else 1.0) * (0.78 + 0.23 * x)
                _, upper, bottom, seam = self.contours(x)
                lashes.append((x, length, bottom if lower else upper, seam, 1 if lower else -1))
        return lashes

    def lash_marks(self, cover):
        marks = {}
        for x, length, root, seam, direction in self.lashes:
            y = root + (seam - root) * cover
            sweep = (0.34 * x + 0.17) * length
            for t in (0.22, 0.45, 0.68, 0.89, 1.0):
                px = x + sweep * (t + t * t)
                py = y + direction * length * t * (1.0 - 0.37 * t) * (1.0 - 0.70 * cover)
                cell = self.screen(px, py)
                raw_dx = px - x
                raw_dy = py - y
                dx = raw_dx * self.cos * self.shape.mirror - raw_dy * self.sin
                dy = raw_dy * self.cos + raw_dx * self.shape.mirror * self.sin
                glyph = ("\\" if dx * dy > 0 else "/") if abs(dx) > 0.24 * abs(dy) else "╎"
                strength = 0.61 - 0.34 * t
                if strength > marks.get(cell, (0.0, ""))[0]:
                    marks[cell] = strength, glyph
        return marks

    def dismiss(self, now):
        if self.dismissed is None:
            self.dismissed = now

    def gone(self, now):
        return self.dismissed is not None and now - self.dismissed >= 0.76

    def pose(self, now, pointer, staring):
        age = now - self.born
        opening = smooth(0.06, self.open_time, age)
        cover = max(1.0 - opening, blink_cover((now - self.blink_at) * 0.88))
        if now >= self.blink_at + 0.37:
            self.blink_at = now + self.rng.uniform(2.7, 9.3)
        phase = self.shape.phase
        idle_x = 0.16 * math.sin(age * 0.59 + phase) + 0.065 * math.sin(age * 2.2 + phase)
        idle_y = 0.073 * math.sin(age * 0.85 + phase * 1.7)
        attention = 0.0
        if pointer is not None:
            px, py = self.local(*pointer)
            attention = max(staring, 1.0 - smooth(0.65, 2.1, math.hypot(px, py)))
            idle_x += attention * (0.34 * math.tanh(px * 1.58) - idle_x)
            idle_y += attention * (0.20 * math.tanh(py * 2.3) - idle_y)
        weight = -math.expm1(-(6.0 + 10.0 * attention) * (now - self.last_frame))
        self.look_x += (idle_x - self.look_x) * weight
        self.look_y += (idle_y - self.look_y) * weight
        self.last_frame = now
        pupil = 0.713 + 0.093 * math.sin(phase) + 0.055 * math.sin(age * 2.4 + phase) - 0.094 * attention
        opacity = smooth(0.0, 0.87, age)
        if self.dismissed is not None:
            elapsed = now - self.dismissed
            cover = max(cover, smooth(0.0, 0.19, elapsed))
            opacity *= 1.0 - smooth(0.15, 0.76, elapsed)
        return (cover, self.look_x, self.look_y, pupil), opacity

    def draw(self, pose, opacity, cells, owners):
        cover, iris_x, iris_y, pupil = pose
        if opacity <= 0:
            return
        radius_x = self.shape.iris_radius * (1.04 - 0.30 * abs(iris_x))
        radius_y = self.shape.iris_radius
        edge_width = 0.21 / (self.radius * self.aspect)
        weight = opacity ** 0.82
        iris = (iris_x, iris_y, radius_x, radius_y, pupil)
        for position, top, bottom in self.samples:
            upper_cell, upper_solid = self.shade(top, cover, iris, edge_width)
            lower_cell, lower_solid = self.shade(bottom, cover, iris, edge_width)
            upper_glyph, upper_rgb = upper_cell
            lower_glyph, lower_rgb = lower_cell
            if upper_solid and lower_solid:
                if upper_glyph == lower_glyph and upper_glyph in "─╲│╱":
                    fiber = mix(upper_rgb, self.palette.glint, 0.28)
                    self.paint(position, (upper_glyph, fiber, lower_rgb), weight, cells, owners)
                else:
                    self.paint(position, ("▀", upper_rgb, lower_rgb), weight, cells, owners)
            elif upper_solid:
                self.paint(position, ("▀", upper_rgb, None), weight, cells, owners)
            elif lower_solid:
                self.paint(position, ("▄", lower_rgb, None), weight, cells, owners)
            elif upper_rgb is not None and (lower_rgb is None or max(upper_rgb) > max(lower_rgb)):
                self.paint(position, (upper_glyph, upper_rgb, None), weight, cells, owners)
            elif lower_rgb is not None:
                self.paint(position, (lower_glyph, lower_rgb, None), weight, cells, owners)

        if self.radius >= 10:
            for position, (strength, glyph) in self.lash_marks(cover).items():
                if position not in cells:
                    color = mix(self.palette.shadow, self.palette.lid, strength)
                    self.paint(position, (glyph, color, None), weight, cells, owners)

    def shade(self, sample, cover, iris, edge_width):
        if sample is None:
            return EMPTY, False
        upper = sample.upper + (sample.seam - sample.upper) * cover
        lower = sample.lower + (sample.seam - sample.lower) * cover
        upper_depth, lower_depth = sample.y - upper, lower - sample.y
        if min(upper_depth, lower_depth) > edge_width * 0.32 and cover < 0.97:
            return self.surface(sample, upper_depth, lower_depth, *iris, edge_width), True
        return self.lids(sample, upper_depth, lower_depth, edge_width, cover), False

    @staticmethod
    def tint(color, weight):
        return tuple(min(255, max(0, round(channel * weight / 6) * 6)) for channel in color)

    def paint(self, position, cell, weight, cells, owners):
        glyph, fg, bg = cell
        if glyph == " " or weight < 0.11:
            return
        cells[position] = (glyph, self.tint(fg, weight), self.tint(bg, weight) if bg is not None else None)
        owners[position] = self

    def lids(self, sample, upper_depth, lower_depth, edge_width, cover):
        distance = -min(upper_depth, lower_depth)
        curve, grain = sample.curve, sample.grain
        if distance < -edge_width or distance > 0.29:
            return EMPTY
        ripple = 0.013 * math.sin(38 * sample.x + self.shape.phase) + 0.016 * grain
        if upper_depth < lower_depth:
            fold = (0.115 + 0.035 * cover) * curve + ripple
            rim = bell(distance / (edge_width * 0.75 + 0.022))
            ridge = bell((distance - fold) / 0.058)
            inner = bell((distance - fold * 1.75 - 0.019) / 0.036)
            crease = bell((distance - fold * 1.30) / 0.019)
            skin = curve * (0.35 * ridge + 0.17 * inner - 0.12 * crease)
        else:
            rim = bell(distance / (edge_width * 0.62 + 0.026))
            ridge = bell((distance - 0.068 * curve - ripple) / 0.052)
            shadow = bell((distance - 0.136 * curve) / 0.045)
            skin = curve * (0.32 * ridge - 0.11 * shadow)

        edge = rim * (0.43 + 0.50 * curve)
        light = clamp(edge + skin + grain * 0.35 * (edge + skin))
        if light < 0.088:
            return EMPTY
        lit_rim = mix(self.palette.lid, self.palette.glint, max(0.0, edge - 0.55) * 0.31)
        color = mix(self.palette.shadow, lit_rim, clamp(light * (0.75 + 0.34 * sample.light)))
        return character(light * 0.91), color

    def surface(self, sample, upper_depth, lower_depth, iris_x, iris_y, radius_x, radius_y, pupil, edge_width):
        dx = (sample.x - iris_x) / radius_x
        dy = (sample.y - iris_y) / radius_y
        iris_r = math.hypot(dx, dy)
        grain = sample.grain
        lid_shadow = 0.22 + 0.78 * smooth(-0.012, 0.178, upper_depth)
        contour = smooth(-edge_width, edge_width * 1.14, min(upper_depth, lower_depth))
        socket_light = sample.light * lid_shadow
        water = bell((lower_depth - 0.024) / 0.030) * (0.40 + 0.20 * grain)
        if iris_r < 1.025:
            angle = math.atan2(dy, dx)
            phase = self.shape.phase
            ridges = (0.48 + 0.19 * math.sin(49 * angle + 5.2 * iris_r + phase)
                      + 0.13 * math.sin(77 * angle - 10 * iris_r)
                      + 0.10 * math.sin(31 * angle + 4.4 * math.sin(13 * iris_r + phase)))
            outer_rim = smooth(0.81, 1.018, iris_r)
            inner_rim = bell((iris_r - 0.72 - 0.027 * math.sin(14 * angle)) / 0.087)
            pigment = clamp((ridges + 0.27 * inner_rim + 0.20 * grain) * (1.0 - 0.69 * outer_rim))
            hue = mix(self.palette.iris, self.palette.iris_light, pigment)
            hue = mix(self.palette.shadow, hue, clamp(0.30 + 0.63 * socket_light - 0.23 * outer_rim))
            pupil_r = math.hypot(dx / self.shape.pupil_width, dy * 0.977)
            pupil_transition = 0.044 + edge_width * 0.16
            pupil_fill = 1.0 - smooth(pupil - pupil_transition, pupil + pupil_transition, pupil_r)
            hue = mix(hue, PUPIL_INK, pupil_fill * 0.984)
            density = 0.70 + 0.13 * ridges + 0.17 * pupil_fill

            # The brightest reflection moves less than the iris, as it lies on
            # the outer cornea. A dimmer pair follows the wet lower curvature.
            sx = dx + iris_x * 0.49
            sy = dy + iris_y * 0.53
            spot = bell((sx + 0.303) / 0.176) * bell((sy + 0.341) / 0.167)
            glints = spot * 1.20 + 0.77 * bell((sx - 0.197) / 0.105) * bell((sy + 0.269) / 0.107)
            glints += 0.25 * bell((sx - 0.284) / 0.138) * bell((sy - 0.437) / 0.119)
            sheen = 0.11 * bell((sx + 0.20) / 0.46) * bell((sy + 0.43) / 0.37)
            reflection = clamp((glints + sheen + 0.29 * water) * lid_shadow)
            hue = mix(hue, self.palette.glint, reflection)
            density += reflection * (1.0 - density)
            glyph = character(density * contour)
            if self.radius >= 20 and pupil_fill < 0.18 and pigment > 0.62 and reflection < 0.1 and contour > 0.98:
                glyph = "─╲│╱"[round(angle * 4 / math.pi) % 4]
            return glyph, hue

        corner = 1.0 - smooth(-0.985, -0.70, sample.x)
        saturation = clamp(0.83 * sample.veins + 0.52 * corner)
        depth = clamp(socket_light * (0.87 + 0.18 * sample.curve) + grain * 0.11)
        tint = mix(self.palette.shadow, self.palette.sclera, depth)
        vein_color = mix(self.palette.shadow, self.palette.lid, 0.72)
        tint = mix(tint, vein_color, saturation * (0.52 + 0.48 * depth))
        tint = mix(tint, self.palette.glint, water * smooth(0.07, 0.28, upper_depth))
        density = (0.51 + 0.37 * depth + 0.15 * grain + 0.10 * water) * contour
        return character(density), tint


class Scene:
    def __init__(self, size, now, rng=None):
        self.rng = rng if rng is not None else random.Random()
        anatomy = Anatomy(0.431, 0.331, -0.039, 1, 0.369, 0.938, 2.33)
        self.primary = Eye(HEART, anatomy, now, self.rng, primary=True)
        self.eyes = []
        self.previous = {}
        self.owners = {}
        self.next_spawn = now + 0.78
        self.stare_at = now + self.rng.uniform(11, 17)
        self.layout_size = (0, 0)
        self.resize(size)

    def resize(self, size):
        old_rows, old_cols = self.layout_size
        self.rows, self.cols, pixels_x, pixels_y = size
        aspect = (pixels_x / self.cols) / (pixels_y / self.rows) if pixels_x and pixels_y else 0.49
        self.aspect = clamp(aspect, 0.35, 0.75)
        self.target = min(30, (self.rows - 2) * (self.cols - 2) // 205) if self.rows > 2 and self.cols > 2 else 0
        self.ready = self.rows >= 9 and self.cols >= 27
        scene_radius = max(1.0, min(self.cols * 0.306, (self.rows - 2) / (2.45 * self.aspect), 61))
        if self.ready:
            self.primary.place((self.cols + 1) / 2, (self.rows + 0.4) / 2, scene_radius,
                               self.aspect, self.rows, self.cols)
        if self.ready and old_cols and old_rows:
            scale = min(self.cols / old_cols, self.rows / old_rows)
            for eye in self.eyes:
                radius = clamp(eye.radius * scale, 3.7, max(3.7, scene_radius * 0.77))
                x = (eye.cx - 0.5) / old_cols * self.cols + 0.5
                y = (eye.cy - 0.5) / old_rows * self.rows + 0.5
                eye.place(x, y, radius,
                          self.aspect, self.rows, self.cols)
        if self.ready:
            self.layout_size = (self.rows, self.cols)
        self.previous.clear()
        self.owners.clear()
        self.clear = True

    def spawn(self, now):
        rng = self.rng
        palette = rng.choices(PALETTES, (2, 3, 4, 2, 1.5, 1.5, 1))[0]
        shape = Anatomy(rng.uniform(0.31, 0.49), rng.uniform(0.24, 0.37),
                        rng.uniform(-0.46, 0.46), rng.choice((-1, 1)), rng.uniform(0.34, 0.46),
                        rng.choice((0.55, 0.81, 0.94, 1.0, 1.08)), rng.uniform(0.0, math.tau))
        largest = max(4.2, min(self.cols * 0.157, self.rows / (3.82 * self.aspect), 24))
        large_radius = rng.uniform(0.42, 1.0) ** 1.65 * largest
        occupied = [self.primary, *self.eyes]
        for attempt in range(52):
            radius = max(3.7, large_radius * (1.0 - 0.53 * attempt / 52))
            rx = radius * (1.08 + 0.16 * abs(math.sin(shape.tilt)))
            ry = radius * self.aspect * (max(shape.upper, shape.lower) + 0.19 + 0.83 * abs(math.sin(shape.tilt)))
            if self.cols < 2 * rx + 2 or self.rows < 2 * ry + 3:
                continue
            x = rng.uniform(rx + 1, self.cols - rx)
            y = rng.uniform(ry + 1, self.rows - ry - 1.2)
            if any(((x - eye.cx) / (rx + eye.rx + 1.6)) ** 2
                   + ((y - eye.cy) / (ry + eye.ry + 0.95)) ** 2 < 1.0 for eye in occupied):
                continue
            eye = Eye(palette, shape, now, rng)
            eye.place(x, y, radius, self.aspect, self.rows, self.cols)
            self.eyes.append(eye)
            return True
        return False

    def click(self, col, row, now, motion):
        eye = self.owners.get((row, col))
        if eye is self.primary:
            motion.blink(now)
        elif eye is not None:
            eye.dismiss(now)

    def frame(self, now, motion, desktop_pointer):
        cells, owners = {}, {}
        if self.ready:
            if now >= self.stare_at + 1.5:
                self.stare_at = now + self.rng.uniform(8, 17)
            stare = blink_cover((now - self.stare_at) * 0.29)
            self.eyes = [eye for eye in self.eyes if not eye.gone(now)]
            for eye in self.eyes:
                if eye.dismissed is None and now >= eye.expires:
                    eye.dismiss(now)
            if len(self.eyes) < self.target and now >= self.next_spawn:
                spawned = self.spawn(now)
                delay = self.rng.uniform(0.96, 2.65) if spawned else self.rng.uniform(0.55, 1.0)
                self.next_spawn = now + delay

            pointer = motion.target(self, desktop_pointer)
            for eye in self.eyes:
                pose, opacity = eye.pose(now, pointer, stare)
                eye.draw(pose, opacity, cells, owners)
            primary_pose = motion.advance(now, self.primary, pointer)
            self.primary.draw(primary_pose, 1.0, cells, owners)
            if self.rows >= 12:
                self.label(cells, self.rows, HINT)
        else:
            self.label(cells, (self.rows + 1) // 2, "Увеличьте окно терминала")

        self.owners = owners
        return self.terminal_frame(cells)

    def label(self, cells, row, label):
        if self.cols > len(label):
            first = (self.cols - len(label)) // 2 + 1
            for col, glyph in enumerate(label, first):
                if glyph != " ":
                    cells[(row, col)] = (glyph, (144, 117, 122), None)

    def terminal_frame(self, cells):
        changes = {
            position: cell for position, cell in cells.items()
            if 1 <= position[0] <= self.rows and 1 <= position[1] <= self.cols
            and self.previous.get(position) != cell
        }
        changes.update((position, BLANK) for position in self.previous.keys() - cells.keys()
                       if 1 <= position[0] <= self.rows and 1 <= position[1] <= self.cols)
        self.previous = cells
        if not changes and not self.clear:
            return ""

        frame = [CSI + "?2026h"]
        if self.clear:
            frame.extend((CSI + "0m", CSI + "2J"))
            self.clear = False
        row, next_col, last_fg, last_bg = 0, 0, None, None
        for (r, c), (glyph, fg, bg) in sorted(changes.items()):
            if row != r or next_col != c:
                frame.append(f"{CSI}{r};{c}H")
            if bg != last_bg:
                frame.append(CSI + "49m" if bg is None else f"{CSI}48;2;{bg[0]};{bg[1]};{bg[2]}m")
                last_bg = bg
            if fg is not None and fg != last_fg:
                frame.append(ink(fg))
                last_fg = fg
            frame.append(glyph)
            row, next_col = r, c + 1
        if last_bg is not None:
            frame.append(CSI + "49m")
        frame.append(CSI + "?2026l")
        return "".join(frame)


class Input:
    def __init__(self):
        self.buffer = b""
        self.waiting_since = None

    def feed(self, data, now, motion, scene):
        self.buffer += data
        while self.buffer:
            if self.buffer[0] != 27:
                byte = self.buffer[:1]
                self.buffer = self.buffer[1:]
                if byte in (b"q", b"Q", b"\x04"):
                    return False
                if byte == b" ":
                    motion.blink(now)
            elif self.buffer.startswith(b"\x1b["):
                end = next((i + 2 for i, byte in enumerate(self.buffer[2:]) if 64 <= byte <= 126), None)
                if end is None and len(self.buffer) < 64:
                    break
                sequence = self.buffer[:end + 1] if end is not None else self.buffer
                self.buffer = self.buffer[len(sequence):]
                mouse = MOUSE.fullmatch(sequence)
                if mouse is not None:
                    button, x, y = (int(field) for field in mouse.groups()[:3])
                    motion.pointer = (x, y)
                    if button == 0 and mouse[4] == b"M":
                        scene.click(x, y, now, motion)
                elif sequence == b"\x1b[O":
                    motion.pointer = None
            elif len(self.buffer) == 1:
                break
            elif self.buffer[1:2] == b"O":
                if len(self.buffer) < 3:
                    break
                self.buffer = self.buffer[3:]
            else:
                self.buffer = self.buffer[2:]
            self.waiting_since = None

        if self.buffer and self.waiting_since is None:
            self.waiting_since = now
        if self.waiting_since is not None and now - self.waiting_since > 0.075:
            if self.buffer == b"\x1b":
                return False
            self.buffer = b""
            self.waiting_since = None
        return True


class DesktopPointer:
    """Extend Kitty's mouse reports to the rest of a Hyprland desktop."""

    def __init__(self):
        self.path = None
        self.title = f"Символьный глаз · {os.getpid()}"
        self.window = None
        self.next_lookup = 0.0
        runtime = os.environ.get("XDG_RUNTIME_DIR")
        instance = os.environ.get("HYPRLAND_INSTANCE_SIGNATURE")
        in_kitty = os.environ.get("TERM") == "xterm-kitty" or os.environ.get("KITTY_WINDOW_ID")
        if runtime and instance and in_kitty and not (os.environ.get("TMUX") or os.environ.get("STY")):
            path = os.path.join(runtime, "hypr", instance, ".socket.sock")
            if os.path.exists(path):
                self.path = path

    def open(self):
        return f"{CSI}22;0t\x1b]2;{self.title}\x1b\\" if self.path else ""

    def close(self):
        return CSI + "23;0t" if self.path else ""

    def query(self, command):
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.settimeout(0.012)
                connection.connect(self.path)
                connection.sendall(f"j/{command}".encode())
                chunks = []
                while part := connection.recv(16384):
                    chunks.append(part)
            return json.loads(b"".join(chunks))
        except (OSError, ValueError):
            return None

    def position(self, now, scene):
        if self.path is None:
            return None
        if now >= self.next_lookup:
            self.next_lookup = now + 0.35
            clients = self.query("clients") or []
            self.window = next((client for client in clients if client.get("title") == self.title), None)
        if self.window is None:
            return None
        left, top = self.window["at"]
        width, height = self.window["size"]
        cursor = self.query("cursorpos")
        if not cursor or width <= 0 or height <= 0:
            return None
        return (0.5 + (cursor["x"] - left) / width * scene.cols,
                0.5 + (cursor["y"] - top) / height * scene.rows)


def terminal_size(fd):
    rows, cols, pixels_x, pixels_y = struct.unpack("HHHH", ioctl(fd, termios.TIOCGWINSZ, bytes(8)))
    return rows or 24, cols or 80, pixels_x, pixels_y


def run():
    if not sys.stdin.isatty() or not sys.stdout.isatty():
        print("Запустите программу в интерактивном терминале.", file=sys.stderr)
        return 1

    fd = sys.stdin.fileno()
    saved = termios.tcgetattr(fd)
    active = termios.tcgetattr(fd)
    active[0] &= ~termios.IXON
    active[3] &= ~(termios.ECHO | termios.ICANON)
    active[6][termios.VMIN] = 1
    active[6][termios.VTIME] = 0
    active[6][termios.VSUSP] = b"\x00"

    def stop(_signum, _frame):
        raise KeyboardInterrupt

    for signum in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(signum, stop)

    def write(data):
        sys.stdout.write(data)
        sys.stdout.flush()

    started = time.monotonic()
    motion = Motion(started, started + random.uniform(1.6, 3.0), started)
    reader = Input()
    desktop = DesktopPointer()
    size = terminal_size(fd)
    scene = Scene(size, started)
    next_frame = started

    try:
        termios.tcsetattr(fd, termios.TCSAFLUSH, active)
        write(ENTER + desktop.open())
        while True:
            now = time.monotonic()
            readable, _, _ = select.select([fd], [], [], max(0.0, next_frame - now))
            data = os.read(fd, 4096) if readable else b""
            now = time.monotonic()
            if (readable and not data) or not reader.feed(data, now, motion, scene):
                break
            if now >= next_frame:
                dimensions = terminal_size(fd)
                if dimensions != size:
                    motion.pointer = None
                    size = dimensions
                    scene.resize(size)
                gaze = desktop.position(now, scene)
                frame = scene.frame(now, motion, gaze)
                if frame:
                    write(frame)
                next_frame = now + 1.0 / 30.0
    except (KeyboardInterrupt, BrokenPipeError):
        pass
    finally:
        try:
            termios.tcsetattr(fd, termios.TCSAFLUSH, saved)
        finally:
            write(LEAVE + desktop.close())
    return 0


if __name__ == "__main__":
    raise SystemExit(run())
