"""How ink varies from one time, hand and screen to another."""

import math

import numpy as np


def bend(strokes, rng):
    """Stretched, and bent a little in long waves, so that few people's
    letters come in many shapes."""
    wide, (up, along) = math.exp(rng.gauss(0, 0.2)), (abs(rng.gauss(0, 0.08)) for _ in range(2))
    waves = [(rng.uniform(1.5, 8), rng.uniform(0, 7)) for _ in range(4)]
    sway = lambda at, wave: np.sin(at * 2 * math.pi / wave[0] + wave[1])
    out = []
    for s in strokes:
        x, y = s.T
        out.append(np.stack([x * wide + along * (sway(x, waves[0]) + sway(y, waves[1])), y + up * (sway(x, waves[2]) + sway(y, waves[3]))], 1))
    return out


def as_on_a_screen(strokes, rng, turned=0.04):
    """The strokes slanted, turned a little, sized, and as steady as a finger is."""
    slant, turn = rng.gauss(0, 0.25), rng.gauss(0, turned)
    size, tall = rng.uniform(40, 130), rng.uniform(0.85, 1.2)
    # A slow device reports fewer points.
    every = rng.choice((1, 1, 2, 3))
    out = []
    for s in strokes:
        s = np.concatenate([s[:-1:every], s[-1:]])
        sx, sy = s[:, 0] - slant * s[:, 1], s[:, 1] * tall
        s = np.stack([sx * math.cos(turn) - sy * math.sin(turn), sx * math.sin(turn) + sy * math.cos(turn)], 1) * size
        # A finger or a mouse is less steady than a pen on a tablet.
        n = len(s)
        if n > 3:
            shake = np.cumsum(np.array([[rng.gauss(0, 1), rng.gauss(0, 1)] for _ in range(n)]), 0)
            shake -= np.linspace(0, 1, n)[:, None] * shake[-1]
            s = s + shake * size * 0.03 * rng.random() / math.sqrt(n) * 2
        out.append(np.round(s, 1))
    return out
