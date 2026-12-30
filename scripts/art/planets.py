#!/usr/bin/env python3
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
"""Draws the tab groups' planets: one per preset colour, for light and for dark windows.

Every picture is computed; nothing is downloaded. Needs numpy, numba and Pillow.

    python3 scripts/art/planets.py crates/mercury-ui/assets/planets [name ...]
"""
import math
import os
import sys

import numpy as np
from numba import njit, prange
from PIL import Image, ImageFilter

MOON, ROCK, GAS, RINGED, OCEAN = 0, 1, 2, 3, 4
# Places in the vector of options, `Q`.
SAT, TINT, CLOUD, SPOT, CONTRAST, THIN, CAP = 0, 1, 4, 5, 6, 7, 8


@njit
def h3(x, y, z, s):
    n = (x * 374761393 + y * 668265263 + z * 1440662683 + s * 1274126177) & 4294967295
    n = ((n ^ (n >> 13)) * 1274126177) & 4294967295
    n = ((n ^ (n >> 16)) * 2246822519) & 4294967295
    return (n ^ (n >> 13)) / 4294967296.0


@njit
def noise(x, y, z, s):
    ix, iy, iz = int(math.floor(x)), int(math.floor(y)), int(math.floor(z))
    fx, fy, fz = x - ix, y - iy, z - iz
    u = fx * fx * fx * (fx * (fx * 6 - 15) + 10)
    v = fy * fy * fy * (fy * (fy * 6 - 15) + 10)
    w = fz * fz * fz * (fz * (fz * 6 - 15) + 10)
    total = 0.0
    for c in range(8):
        dx, dy, dz = c & 1, (c >> 1) & 1, (c >> 2) & 1
        a = h3(ix + dx, iy + dy, iz + dz, s) * 6.283185307179586
        b = h3(ix + dx, iy + dy, iz + dz, s + 101) * 2.0 - 1.0
        r = math.sqrt(max(0.0, 1.0 - b * b))
        weight = (u if dx else 1.0 - u) * (v if dy else 1.0 - v) * (w if dz else 1.0 - w)
        total += weight * (r * math.cos(a) * (fx - dx) + r * math.sin(a) * (fy - dy) + b * (fz - dz))
    return total * 1.55


@njit
def fbm(x, y, z, octaves, s):
    total, amp = 0.0, 0.5
    for i in range(octaves):
        total += amp * noise(x, y, z, s + i * 17)
        x, y, z, amp = x * 2.03 + 3.1, y * 2.03 + 1.7, z * 2.03 + 5.3, amp * 0.5
    return total


@njit
def sstep(a, b, x):
    t = min(max((x - a) / (b - a), 0.0), 1.0)
    return t * t * (3.0 - 2.0 * t)


@njit
def film(c):
    c = max(c, 0.0)
    v = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14)
    return min(max(v, 0.0), 1.0) ** (1 / 2.2)


@njit
def pal(P, u, c):
    n = P.shape[0] - 1
    f = min(max(u, 0.0), 0.9999) * n
    i = int(f)
    f -= i
    f = f * f * (3.0 - 2.0 * f)
    return P[i, c] * (1.0 - f) + P[i + 1, c] * f


@njit
def crater_height(x, y, z, C):
    h = 0.0
    for i in range(C.shape[0]):
        q = 2.0 * (1.0 - (x * C[i, 0] + y * C[i, 1] + z * C[i, 2]))
        r = C[i, 3]
        if q < 5.3 * r * r:
            t = math.sqrt(max(q, 0.0)) / r
            depth = C[i, 4]
            if t < 1.0:
                v = max(t * t - 1.0, -C[i, 5]) * depth + 0.36 * depth * math.exp(-(((t - 1.0) / 0.17) ** 2))
            else:
                v = 0.36 * depth * math.exp(-(((t - 1.0) / 0.34) ** 2))
            h += v * r
    return h


@njit
def ray_light(x, y, z, R):
    total = 0.0
    for i in range(R.shape[0]):
        d = x * R[i, 0] + y * R[i, 1] + z * R[i, 2]
        q = math.sqrt(max(0.0, 2.0 * (1.0 - d))) / R[i, 3]
        if q < R[i, 4]:
            a = math.atan2(x * R[i, 8] + y * R[i, 9] + z * R[i, 10], x * R[i, 5] + y * R[i, 6] + z * R[i, 7])
            v = noise(math.cos(a) * 4.0, math.sin(a) * 4.0, i * 7.1 + 0.4, 91)
            v += 0.6 * noise(math.cos(a) * 11.0, math.sin(a) * 11.0, i * 3.3 + 0.2, 17)
            fade = 1.0 - sstep(0.55, 1.0, q / R[i, 4])
            total += (sstep(0.10, 0.70, v) * math.exp(-q / (R[i, 4] * 0.42)) + 0.75 * math.exp(-((q / 1.9) ** 2))) * fade
    return total


@njit
def coast(x, y, z):
    return fbm(x * 1.45 + 6.2, y * 1.45 + 0.4, z * 1.45 + 2.2, 6, 111) + 0.02


@njit
def height(kind, x, y, z, C):
    if kind == MOON:
        return (
            0.030 * fbm(x * 1.8, y * 1.8, z * 1.8, 5, 11)
            + 0.009 * fbm(x * 9.0, y * 9.0, z * 9.0, 5, 23)
            + crater_height(x, y, z, C)
        )
    if kind == ROCK:
        e = 0.28 * x + 0.93 * y - 0.18 * z + 0.10 + 0.06 * fbm(x * 4.0, y * 4.0, z * 4.0, 4, 77)
        canyon = 0.022 * math.exp(-((e / 0.020) ** 2)) * sstep(-0.60, -0.30, x) * (1.0 - sstep(0.28, 0.62, x))
        return (
            0.036 * fbm(x * 2.1, y * 2.1, z * 2.1, 6, 31)
            + 0.010 * fbm(x * 11.0, y * 11.0, z * 11.0, 5, 37)
            + crater_height(x, y, z, C)
            - canyon
        )
    if kind == OCEAN:
        return 0.10 * max(coast(x, y, z), 0.0) * (1.0 + 0.8 * fbm(x * 9.0, y * 9.0, z * 9.0, 4, 117))
    return 0.0


@njit
def ring_density(r, thin):
    if thin > 0.0:
        outer = math.exp(-(((r - 1.66) / 0.045) ** 2))
        inner = 0.42 * math.exp(-(((r - 1.46) / 0.030) ** 2))
        return min(outer + inner, 1.0)
    if r < 1.25 or r > 1.96:
        return 0.0
    edge = sstep(1.25, 1.31, r) * (1.0 - sstep(1.93, 1.96, r))
    gap = 1.0 - 0.93 * math.exp(-(((r - 1.70) / 0.018) ** 2))
    grain = 0.74 + 0.34 * noise(r * 22.0, 3.3, 8.1, 5) + 0.24 * noise(r * 70.0, 6.3, 2.1, 6)
    inner = 0.50 + 0.50 * sstep(1.30, 1.46, r)
    return min(max(edge * gap * grain * inner, 0.0), 1.0)


@njit
def colour(kind, x, y, z, L, key, amb, rim, C, R, P, ax, Q):
    nx, ny, nz = x, y, z
    if kind == MOON or kind == ROCK or kind == OCEAN:
        ux, uy, uz = z, 0.0, -x
        ul = math.sqrt(ux * ux + uz * uz) + 1e-9
        ux, uz = ux / ul, uz / ul
        vx, vy, vz = y * uz - z * uy, z * ux - x * uz, x * uy - y * ux
        e = 0.0016
        h0 = height(kind, x, y, z, C)
        gu = (height(kind, x + e * ux, y + e * uy, z + e * uz, C) - h0) / e
        gv = (height(kind, x + e * vx, y + e * vy, z + e * vz, C) - h0) / e
        nx, ny, nz = x - gu * ux - gv * vx, y - gu * uy - gv * vy, z - gu * uz - gv * vz
        nl = math.sqrt(nx * nx + ny * ny + nz * nz)
        nx, ny, nz = nx / nl, ny / nl, nz / nl

    ds = x * L[0] + y * L[1] + z * L[2]
    lit = max(0.0, nx * L[0] + ny * L[1] + nz * L[2]) * sstep(-0.03, 0.16, ds)
    er, eg, eb = 0.0, 0.0, 0.0
    last = P.shape[0] - 1

    if kind == MOON:
        t = sstep(-0.30, 0.34, fbm(x * 1.5 + 2.3, y * 1.5, z * 1.5, 6, 3))
        c = 0.42 * sstep(0.02, 0.45, fbm(x * 2.2 + 9.0, y * 2.2, z * 2.2, 5, 9))
        m = 0.84 + 0.36 * (0.5 + 0.9 * fbm(x * 15.0, y * 15.0, z * 15.0, 4, 15))
        b = ray_light(x, y, z, R)
        ar = ((0.120 + t * 0.245) * (1.0 - c) + 0.105 * c) * m + 0.30 * b
        ag = ((0.099 + t * 0.198) * (1.0 - c) + 0.116 * c) * m + 0.315 * b
        ab = ((0.085 + t * 0.140) * (1.0 - c) + 0.138 * c) * m + 0.33 * b
    elif kind == ROCK:
        w = fbm(x * 1.3 + 4.0, y * 1.3, z * 1.3, 4, 41)
        t = fbm(x * 1.7 + 0.9 * w, y * 1.7 + 0.9 * w, z * 1.7, 6, 43)
        a, b = sstep(-0.26, 0.10, t), sstep(0.04, 0.40, t)
        m = 0.84 + 0.40 * (0.5 + 0.9 * fbm(x * 13.0, y * 13.0, z * 13.0, 4, 45))
        ar = (P[0, 0] + a * (P[1, 0] - P[0, 0]) + b * (P[2, 0] - P[1, 0])) * m
        ag = (P[0, 1] + a * (P[1, 1] - P[0, 1]) + b * (P[2, 1] - P[1, 1])) * m
        ab = (P[0, 2] + a * (P[1, 2] - P[0, 2]) + b * (P[2, 2] - P[1, 2])) * m
        cap = Q[CAP] * sstep(0.885, 0.912, 0.22 * x + 0.95 * y + 0.22 * z + 0.05 * fbm(x * 5.0, y * 5.0, z * 5.0, 5, 47))
        ar, ag, ab = ar + (0.80 - ar) * cap, ag + (0.82 - ag) * cap, ab + (0.86 - ab) * cap
        haze = 0.24 * (1.0 - z) ** 2.4 * sstep(-0.10, 0.5, ds)
        er, eg, eb = haze * (0.35 + P[2, 0]), haze * (0.35 + P[2, 1]), haze * (0.35 + P[2, 2])
    elif kind == OCEAN:
        land = sstep(0.0, 0.035, coast(x, y, z))
        dry = sstep(-0.10, 0.30, fbm(x * 3.1 + 1.0, y * 3.1, z * 3.1, 5, 121))
        shelf = sstep(-0.16, 0.0, coast(x, y, z))
        ar = (P[0, 0] + shelf * (P[1, 0] - P[0, 0])) * (1.0 - land) + (P[2, 0] + dry * (P[3, 0] - P[2, 0])) * land
        ag = (P[0, 1] + shelf * (P[1, 1] - P[0, 1])) * (1.0 - land) + (P[2, 1] + dry * (P[3, 1] - P[2, 1])) * land
        ab = (P[0, 2] + shelf * (P[1, 2] - P[0, 2])) * (1.0 - land) + (P[2, 2] + dry * (P[3, 2] - P[2, 2])) * land
        w = fbm(x * 1.7, y * 1.7, z * 1.7, 4, 131)
        c = Q[CLOUD] * sstep(0.04, 0.34, fbm(x * 2.1 + 1.3 * w, y * 3.6 + 1.3 * w, z * 2.1, 6, 133))
        ice = Q[CAP] * sstep(0.86, 0.90, abs(0.18 * x + 0.96 * y + 0.20 * z) + 0.05 * fbm(x * 5.0, y * 5.0, z * 5.0, 5, 47))
        c = max(c, ice)
        ar, ag, ab = ar + (0.86 - ar) * c, ag + (0.90 - ag) * c, ab + (0.94 - ab) * c
        hx, hy, hz = L[0], L[1], L[2] + 1.0
        glint = max(0.0, (x * hx + y * hy + z * hz) / math.sqrt(hx * hx + hy * hy + hz * hz)) ** 60
        glint *= 0.55 * (1.0 - land) * (1.0 - c)
        haze = 0.55 * (1.0 - z) ** 2.2 * sstep(-0.15, 0.5, ds)
        er, eg, eb = glint + 0.42 * haze, glint + 0.72 * haze, glint + 0.95 * haze
    else:
        lat = x * ax[0] + y * ax[1] + z * ax[2]
        k = 5.0 * lat
        w1 = fbm(x * 1.5 + ax[0] * k, y * 1.5 + ax[1] * k, z * 1.5 + ax[2] * k, 5, 51)
        w2 = fbm(x * 3.3 + w1, y * 3.3 + w1, z * 3.3, 5, 57)
        t = lat * 3.1 + 0.10 * w1 + 0.06 * w2
        b = 0.60 * noise(t * 1.7, 5.1, 9.3, 61) + 0.32 * noise(t * 4.3, 2.7, 1.9, 62) + 0.18 * noise(t * 10.7, 7.7, 3.1, 63)
        u = 0.5 + Q[CONTRAST] * b + 0.10 * w2
        ar, ag, ab = pal(P, u, 0), pal(P, u, 1), pal(P, u, 2)
        lit = max(0.0, (ds + 0.04) / 1.04)
        if Q[SPOT] > 0.0:
            sx, sy = x - 0.24, y + 0.26 + 0.20 * (x - 0.24)
            q = math.sqrt((sx * 0.58) ** 2 + sy * sy) + 0.018 * fbm(x * 6.0, y * 6.0, z * 6.0, 4, 141)
            halo = 0.55 * Q[SPOT] * math.exp(-(((q - 0.175) / 0.034) ** 2))
            core = Q[SPOT] * (1.0 - sstep(0.115, 0.150, q))
            ar, ag, ab = ar + (P[last, 0] - ar) * halo, ag + (P[last, 1] - ag) * halo, ab + (P[last, 2] - ab) * halo
            ar, ag, ab = ar + (P[0, 0] - ar) * core, ag + (P[0, 1] - ag) * core, ab + (P[0, 2] - ab) * core
        if kind == RINGED:
            ln = L[0] * ax[0] + L[1] * ax[1] + L[2] * ax[2]
            far = -lat / ln
            if far > 0.0:
                qx, qy, qz = x + far * L[0], y + far * L[1], z + far * L[2]
                lit *= 1.0 - 0.80 * ring_density(math.sqrt(qx * qx + qy * qy + qz * qz), Q[THIN])
        c = Q[CLOUD] * sstep(0.14, 0.50, fbm(x * 2.4 + ax[0] * k * 1.8, y * 2.4 + ax[1] * k * 1.8, z * 2.4 + ax[2] * k * 1.8, 6, 67))
        ar, ag, ab = ar + (0.25 + 0.75 * P[last, 0] - ar) * c, ag + (0.25 + 0.75 * P[last, 1] - ag) * c, ab + (0.25 + 0.75 * P[last, 2] - ab) * c
        if kind == GAS:
            haze = 0.50 * (1.0 - z) ** 2.2 * sstep(-0.15, 0.5, ds)
            er, eg, eb = haze * (0.12 + P[last, 0]), haze * (0.12 + P[last, 1]), haze * (0.12 + P[last, 2])

    sky = 0.58 + 0.42 * ny
    edge = rim * (1.0 - z) ** 3 * max(0.0, 0.75 * x - 0.60 * y - 0.10)
    r = ar * (key * lit + amb[0] * sky) + er + 0.55 * edge
    g = ag * (key * lit + amb[1] * sky) + eg + 0.68 * edge
    b = ab * (key * lit + amb[2] * sky) + eb + 1.00 * edge
    lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
    r = (lum + (r - lum) * Q[SAT]) * Q[TINT]
    g = (lum + (g - lum) * Q[SAT]) * Q[TINT + 1]
    b = (lum + (b - lum) * Q[SAT]) * Q[TINT + 2]
    return film(r), film(g), film(b)


@njit(parallel=True)
def render(kind, size, ss, ext, L, key, amb, rim, C, R, P, ax, Q, dust, ring_light):
    out = np.zeros((size, size, 4))
    for j in prange(size):
        for i in range(size):
            tr, tg, tb, ta = 0.0, 0.0, 0.0, 0.0
            for s in range(ss * ss):
                X = ((i + (s % ss + 0.5) / ss) / size * 2.0 - 1.0) * ext
                Y = (1.0 - (j + (s // ss + 0.5) / ss) / size * 2.0) * ext
                rr = X * X + Y * Y
                cr, cg, cb, ca, zp = 0.0, 0.0, 0.0, 0.0, -9.0
                if rr < 1.0:
                    zp = math.sqrt(1.0 - rr)
                    cr, cg, cb = colour(kind, X, Y, zp, L, key, amb, rim, C, R, P, ax, Q)
                    ca = 1.0
                if kind == RINGED:
                    z = -(ax[0] * X + ax[1] * Y) / ax[2]
                    r = math.sqrt(rr + z * z)
                    d = 0.94 * ring_density(r, Q[THIN])
                    if z > zp and d > 0.0:
                        b = X * L[0] + Y * L[1] + z * L[2]
                        sh = 1.0
                        if b < 0.0:
                            sh = sstep(0.93, 1.05, math.sqrt(max(0.0, r * r - b * b)))
                        v = (0.06 + ring_light + (0.94 - ring_light) * sh) * (0.62 + 0.26 * noise(r * 14.0, 1.1, 4.2, 8))
                        q0, q1, q2 = film(v * dust[0]), film(v * dust[1]), film(v * dust[2])
                        cr, cg, cb = q0 * d + cr * (1.0 - d), q1 * d + cg * (1.0 - d), q2 * d + cb * (1.0 - d)
                        ca = d + ca * (1.0 - d)
                tr, tg, tb, ta = tr + cr, tg + cg, tb + cb, ta + ca
            if ta > 0.0:
                out[j, i, 0], out[j, i, 1], out[j, i, 2] = tr / ta, tg / ta, tb / ta
                out[j, i, 3] = ta / (ss * ss)
    return out


def unit(*v):
    v = np.array(v, float)
    return v / np.linalg.norm(v)


def craters(n, rmin, alpha, rmax, depth, seed, fresh=()):
    g = np.random.default_rng(seed)
    d = g.normal(size=(n, 3))
    d /= np.linalg.norm(d, axis=1, keepdims=True)
    r = np.minimum(rmin * (1 - g.random(n)) ** (-1 / alpha), rmax)
    dep = depth * np.clip((r / 0.05) ** -0.25, 0.6, 1.25) * g.uniform(0.35, 1.0, n)
    floor = np.where(r > 0.05, g.uniform(0.35, 0.7, n), 1.0)
    rows = np.column_stack([d, r, dep, floor])
    rows = rows[np.argsort(-rows[:, 3])]
    extra = [[x, y, math.sqrt(1 - x * x - y * y), r, 0.42, 0.8] for x, y, r, _ in fresh]
    return np.vstack([rows, extra]) if extra else rows


def rays(fresh):
    rows = []
    for x, y, r, reach in fresh:
        c = np.array([x, y, math.sqrt(1 - x * x - y * y)])
        a = np.cross(c, unit(0.3, 1.0, 0.2))
        a /= np.linalg.norm(a)
        rows.append([*c, r, reach, *a, *np.cross(c, a)])
    return np.array(rows)


def lin(*rows):
    return (np.array(rows, float) / 255) ** 2.2


def axis(lean, open_):
    return np.array([math.sin(lean) * math.cos(open_), math.cos(lean) * math.cos(open_), math.sin(open_)])


def options(sat=1.0, tint=(1.0, 1.0, 1.0), cloud=0.0, spot=0.0, contrast=0.60, thin=0.0, cap=0.0):
    return np.array([sat, *tint, cloud, spot, contrast, thin, cap])


NONE = np.zeros((1, 12))
SUN = unit(-0.62, 0.50, 0.62)
TILT = unit(-0.35, 0.90, 0.28)
SAND = (0.95, 0.80, 0.60)

SPLASHES = [(-0.34, 0.40, 0.040, 17), (0.38, -0.42, 0.050, 17), (0.10, 0.12, 0.018, 20), (-0.60, -0.30, 0.026, 16), (0.30, 0.66, 0.022, 14)]
OTHERS = [(0.30, 0.34, 0.046, 17), (-0.42, -0.24, 0.038, 17), (-0.10, 0.62, 0.022, 15)]
MOON_PITS = craters(1100, 0.012, 1.75, 0.17, 0.30, 7, SPLASHES)
PLUM_PITS = craters(620, 0.016, 1.70, 0.22, 0.30, 19, OTHERS)
MARS_PITS = craters(240, 0.016, 1.9, 0.10, 0.20, 21)
ROSE_PITS = craters(420, 0.016, 1.8, 0.13, 0.24, 33)

# name: kind, light, craters, rays, palette, axis, options, ring colour
PLANETS = {
    "blue": (GAS, 1.35, NONE, NONE, lin((16, 44, 128), (26, 86, 196), (58, 138, 230), (128, 194, 248)), TILT, options(cloud=0.62), SAND),
    "amber": (RINGED, 1.25, NONE, NONE, lin((138, 78, 30), (206, 130, 58), (240, 182, 104), (252, 224, 176), (222, 154, 82)), axis(0.34, 0.36), options(contrast=0.95), SAND),
    "orchid": (GAS, 1.30, NONE, NONE, lin((132, 44, 160), (190, 88, 216), (226, 142, 244), (250, 212, 255)), axis(0.42, 0.24), options(cloud=0.34, contrast=0.80), SAND),
    "mint": (RINGED, 1.25, NONE, NONE, lin((22, 130, 122), (48, 178, 164), (96, 216, 200), (184, 246, 236)), unit(0.84, 0.32, 0.44), options(contrast=0.42, thin=1.0), (0.62, 0.86, 0.84)),
    "rose": (ROCK, 1.75, ROSE_PITS, NONE, lin((104, 14, 40), (206, 50, 92), (244, 142, 166)), TILT, options(), SAND),
    "lime": (GAS, 1.25, NONE, NONE, lin((66, 104, 14), (118, 170, 36), (168, 212, 76), (230, 246, 164)), axis(-0.18, 0.20), options(cloud=0.22, contrast=0.85), SAND),
    "plum": (MOON, 2.15, PLUM_PITS, rays(OTHERS), NONE, TILT, options(sat=0.15, tint=(1.16, 0.58, 0.98)), SAND),
    "teal": (OCEAN, 1.55, NONE, NONE, lin((4, 70, 84), (16, 146, 148), (190, 176, 126), (120, 152, 96)), TILT, options(cloud=0.72), SAND),
    "salmon": (GAS, 1.15, NONE, NONE, lin((190, 66, 76), (232, 122, 130), (248, 170, 168), (255, 226, 216)), axis(0.20, 0.10), options(spot=1.0, contrast=0.95), SAND),
    "sky": (GAS, 1.10, NONE, NONE, lin((70, 136, 218), (112, 174, 244), (156, 206, 252), (226, 242, 255)), axis(-0.50, 0.30), options(cloud=0.90, contrast=0.55), SAND),
    "brown": (ROCK, 1.90, MARS_PITS, NONE, np.array([[0.085, 0.026, 0.018], [0.505, 0.111, 0.042], [0.745, 0.301, 0.130]]), TILT, options(cap=1.0), SAND),
    "violet": (RINGED, 1.35, NONE, NONE, lin((62, 36, 134), (102, 70, 190), (142, 112, 226), (208, 190, 252)), axis(-0.40, 0.30), options(contrast=0.85), (0.80, 0.72, 0.96)),
    "green": (OCEAN, 1.60, NONE, NONE, lin((8, 46, 74), (18, 104, 120), (24, 116, 54), (110, 164, 74)), TILT, options(cloud=0.66, cap=1.0), SAND),
    "slate": (MOON, 2.10, MOON_PITS, rays(SPLASHES), NONE, TILT, options(), SAND),
    # Any colour the user makes up: grey here, coloured by Mercury.
    "custom": (GAS, 1.25, NONE, NONE, lin((70, 70, 70), (116, 116, 116), (158, 158, 158), (222, 222, 222)), axis(0.42, 0.24), options(sat=0.0, cloud=0.34, contrast=0.80), SAND),
}
# folder: the light on the night side, the rim light, the light on a ring's shaded part
WINDOWS = {
    "light": (np.array([0.24, 0.27, 0.34]), 0.0, 0.50),
    "dark": (np.array([0.075, 0.085, 0.115]), 0.34, 0.12),
}


def main():
    folder, only = sys.argv[1], sys.argv[2:]
    for window, (ambient, rim, ring_light) in WINDOWS.items():
        os.makedirs(os.path.join(folder, window), exist_ok=True)
        for name, (kind, key, pits, splash, palette, ax, q, dust) in PLANETS.items():
            if only and name not in only:
                continue
            # A ringed planet's picture is twice as wide as its ball.
            ext, size = (2.0, 320) if kind == RINGED else (1.01, 160)
            a = render(kind, size * 3, 2, ext, SUN, key, ambient, rim, pits, splash, palette, ax, q, np.array(dust), ring_light)
            big = Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8))
            # Resize with the colours weighted by coverage, so no dark line forms round the edge.
            small = big.convert("RGBa").resize((size, size), Image.LANCZOS).convert("RGBA")
            sharp = small.convert("RGB").filter(ImageFilter.UnsharpMask(0.9, 60, 0))
            sharp.putalpha(small.getchannel("A"))
            sharp.save(os.path.join(folder, window, f"{name}.png"), optimize=True)
            print("drew", window, name, flush=True)


if __name__ == "__main__":
    main()
