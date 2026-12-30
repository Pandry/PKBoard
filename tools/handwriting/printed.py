"""Print: words put together from letters that were written one by one, from
"UJI Pen Characters (Version 2)" (see sources.json)."""

import collections
import math

import numpy as np

from alphabet import ACCENTED, ACUTE


def read_ink(path):
    """{person: {character: [[stroke, ...], ...]}}."""
    people = collections.defaultdict(lambda: collections.defaultdict(list))
    strokes = None
    for line in open(path, encoding="utf-8"):
        if line.startswith("WORD"):
            _, character, sample = line.split()
            person = sample.rsplit("-", 1)[0].split("_", 1)[1]
            strokes = []
            people[person][character].append(strokes)
        elif "POINTS" in line:
            points = np.array(line.split("#")[1].split(), float).reshape(-1, 2)
            strokes.append(points)
    for letters in people.values():
        low = np.median([max(s[:, 1].max() for s in ink) for c in "acemnorsuvxz" for ink in letters[c]])
        tall = np.median([low - min(s[:, 1].min() for s in ink) for c in "acemnorsuvxz" for ink in letters[c]])
        for inks in letters.values():
            for ink in inks:
                for i, stroke in enumerate(ink):
                    ink[i] = (stroke - (0, low)) / tall  # Baseline at 0, x-height 1.
        for c, lines in DRAWN.items():
            letters[c] = [[turned(dash[0], *line) for line in lines] for dash in letters["-"]]
    return people


# Nobody wrote these, but they are made of lines: each a person's dash, turned
# by so many degrees, so high, and so many times as long.
DRAWN = {"+": ((0, -0.7, 1.0), (90, -0.7, 1.0)), "=": ((0, -0.45, 1.0), (0, -0.95, 1.0)), "/": ((-65, -0.8, 2.2),)}


def turned(dash, degrees, height, length):
    middle = (dash.min(0) + dash.max(0)) / 2
    s = (dash - middle) / max(np.ptp(dash[:, 0]), 0.3) * length
    turn = math.radians(degrees)
    x, y = s.T
    return np.stack([x * math.cos(turn) - y * math.sin(turn), x * math.sin(turn) + y * math.cos(turn) + height], 1)


def letter_ink(letters, c, rng):
    """One of this person's `c`, and the class it is."""
    acute = ACUTE.get(c.lower())
    if acute:
        acute = acute.upper() if c.isupper() else acute
        ink = [s.copy() for s in rng.choice(letters[acute])]
        if len(ink) > 1:
            # The other accent: the top stroke, mirrored.
            top = min(range(len(ink)), key=lambda i: ink[i][:, 1].mean())
            middle = (ink[top][:, 0].min() + ink[top][:, 0].max()) / 2
            ink[top][:, 0] = 2 * middle - ink[top][:, 0]
        return ink, acute.lower()
    return [s.copy() for s in rng.choice(letters[c])], ACCENTED.get(c.lower(), c)


def smooth(points):
    """A line in pieces of at most 0.1, corners a little rounded."""
    out = [points[:1]]
    for a, b in zip(points, points[1:]):
        n = max(1, int(np.hypot(*(b - a)) / 0.1))
        out.append(a + (b - a) * np.linspace(1 / n, 1, n)[:, None])
    return np.concatenate(out)


def write_word(letters, word, rng):
    """`word` as this person might write it: strokes, and its classes."""
    gap = rng.uniform(0.02, 0.7)
    joined = rng.random() * 0.6 if rng.random() < 0.4 else 0.0
    wobble = rng.uniform(0, 0.09)
    squeeze = rng.uniform(0.75, 1.25)
    strokes, late, classes, x = [], [], [], 0.0
    drift = 0.0
    for i, c in enumerate(word):
        ink, name = letter_ink(letters, c, rng)
        classes.append(name)
        size, stretch = math.exp(rng.gauss(0, wobble)), squeeze * math.exp(rng.gauss(0, 0.08))
        drift = 0.7 * drift + rng.gauss(0, wobble)
        left = min(s[:, 0].min() for s in ink)
        width = max(s[:, 0].max() for s in ink) - left
        tilt, turn = rng.gauss(0, 0.06), rng.gauss(0, 0.05)
        for s in ink:
            across = (s[:, 0] - left) * size * stretch
            s[:, 0] = x + across + tilt * s[:, 1]
            s[:, 1] = s[:, 1] * size + drift + turn * across
        x += width * size * stretch + max(-0.1, gap + rng.gauss(0, 0.06 + gap * 0.2))
        # Joined up: the pen stays down from the last letter's end to here.
        if strokes and c.isalpha() and word[i - 1].isalpha() and rng.random() < joined:
            before = strokes[-1][-1]
            if abs(before[0] - ink[0][0, 0]) < 1.0 and abs(before[1] - ink[0][0, 1]) < 1.0:
                ink[0] = np.concatenate([strokes.pop(), smooth(np.array([before, ink[0][0]]))[1:], ink[0]])
                late += ink[1:]
                ink = ink[:1]
        strokes += ink
    strokes += late
    return strokes, classes
