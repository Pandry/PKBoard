"""The picture of a word that the network reads. Must do what `draw` in
src/handwriting/picture.rs does: a test there compares them, with what
fixtures.py writes."""

import math

import numpy as np

HEIGHT = 40
MAX_WIDTH = 1600
CHANNELS = 5


def is_dash(stroke):
    """Whether a stroke is flat, and goes one way only."""
    wide, tall = np.ptp(stroke, 0)
    return tall < 0.3 * wide and np.hypot(*np.diff(stroke, axis=0).T).sum() < 1.3 * wide


def render(strokes):
    """The strokes as a picture: where the pen went, and in which direction."""
    lengths, middles = [], []
    for s in strokes:
        d = np.hypot(*np.diff(s, axis=0).T) if len(s) > 1 else np.zeros(0)
        lengths.append(d)
        middles.append((s[1:, 1] + s[:-1, 1]) / 2)
    every = np.concatenate(strokes)
    low, high = every.min(0), every.max(0)
    d, y = np.concatenate(lengths), np.concatenate(middles)
    total = max(d.sum(), 1e-3)
    mean = (d * y).sum() / total if d.sum() > 1e-3 else (low[1] + high[1]) / 2
    spread = math.sqrt((d * (y - mean) ** 2).sum() / total)
    wide, tall = high - low
    scale = min(6.0 / max(spread, 1e-3), (HEIGHT - 3) / max(tall, 1e-3), (MAX_WIDTH - 6) / max(wide, 1e-3))
    # All dashes: no letter shows the size.
    if all(map(is_dash, strokes)):
        scale = min(scale, 30 / max(np.ptp(s[:, 0]) for s in strokes))
    elif spread < 1e-3:
        scale = min(scale, 30 / max(wide, tall, 1e-3))
    # The ink's weight in the middle, unless its ends would stick out.
    top = min(max(HEIGHT / 2 - mean * scale, HEIGHT - 2 - high[1] * scale), 1 - low[1] * scale)
    shift = np.array([3 - low[0] * scale, top])
    width = min(MAX_WIDTH, int(math.ceil(wide * scale)) + 6)
    width += -width % 4
    image = np.zeros((CHANNELS, HEIGHT + 1, width + 1), np.float32)
    xs, ys, weights = [], [], []
    for s in strokes:
        s = s * scale + shift
        kept = [s[0]]
        for p in s[1:-1]:
            if abs(p[0] - kept[-1][0]) + abs(p[1] - kept[-1][1]) >= 1.5:
                kept.append(p)
        if len(s) > 1:
            kept.append(s[-1])
        s = np.array(kept)
        d = np.hypot(*np.diff(s, axis=0).T) if len(s) > 1 else np.zeros(0)
        if d.sum() < 1.0:
            xs.append(s[:1, 0]), ys.append(s[:1, 1]), weights.append(np.array([[1.0], [0], [0], [0], [0]]))
            continue
        for a, b, length in zip(s, s[1:], d):
            if length <= 0:
                continue
            n = int(math.ceil(length / 0.5))
            t = (np.arange(n) + 0.5) / n
            ux, uy = (b - a) / length
            xs.append(a[0] + (b[0] - a[0]) * t)
            ys.append(a[1] + (b[1] - a[1]) * t)
            w = np.array([[1.0], [max(ux, 0)], [max(-ux, 0)], [max(uy, 0)], [max(-uy, 0)]]) * (length / n)
            weights.append(np.repeat(w, n, 1))
    x = np.clip(np.concatenate(xs), 0, width - 1)
    y = np.clip(np.concatenate(ys), 0, HEIGHT - 1)
    w = np.concatenate(weights, 1)
    ix, iy = x.astype(int), y.astype(int)
    fx, fy = x - ix, y - iy
    for dx, dy, part in ((0, 0, (1 - fx) * (1 - fy)), (1, 0, fx * (1 - fy)), (0, 1, (1 - fx) * fy), (1, 1, fx * fy)):
        for c in range(CHANNELS):
            np.add.at(image[c], (iy + dy, ix + dx), w[c] * part)
    return np.minimum(image[:, :HEIGHT, :width], 1.0)
