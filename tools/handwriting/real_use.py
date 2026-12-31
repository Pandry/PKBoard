#!/usr/bin/env python3
"""Write the same joined-up phrases as people write them on a screen: small,
fast, sloping, close together... Each set differs from `use-plain-*` in one
thing only, so measure.py shows what that costs.

Usage: real_use.py FOLDER [--count N] [--use tune]

FOLDER is what fetch.py filled; the sets go to its `sets`, as for samples.py.
"""

import argparse
import json
import math
import pathlib
import random

import numpy as np

import joined
import printed
from lines import SPACE, row, spaced
from samples import HERE, LANGUAGES, Language, save

# The height of a small letter in pixels, if nothing else is said.
USUAL = 35


def along(stroke, step):
    """The stroke with points this far apart, as a slower or faster pen gives."""
    far = np.concatenate([[0], np.cumsum(np.hypot(*np.diff(stroke, axis=0).T))])
    if far[-1] < 1e-6:
        return stroke
    at = np.linspace(0, far[-1], max(2, round(far[-1] / step) + 1))
    return np.stack([np.interp(at, far, stroke[:, 0]), np.interp(at, far, stroke[:, 1])], 1)


def hurried(stroke, reach):
    """Corners and loops cut short, as over `reach` letters."""
    fine = along(stroke, 0.05)
    n = int(reach / 0.05 * 2)
    if len(fine) < 4 or n < 1:
        return stroke
    weights = np.exp(-0.5 * (np.arange(-n, n + 1) / (reach / 0.05)) ** 2)
    padded = np.concatenate([np.repeat(fine[:1], n, 0), fine, np.repeat(fine[-1:], n, 0)])
    smooth = np.stack([np.convolve(padded[:, i], weights / weights.sum(), "valid") for i in range(2)], 1)
    smooth[0], smooth[-1] = fine[0], fine[-1]
    return smooth


def is_late(stroke):
    """A dot or an accent: small, and above the letters."""
    return np.ptp(stroke, 0).max() < 0.5 and stroke[:, 1].mean() < -1.0


def late(strokes, right):
    return [s + (right, 0) if is_late(s) else s for s in strokes]


def bent(strokes, by):
    """The line curves down, by so many letters over ten."""
    return [np.stack([s[:, 0], s[:, 1] + by * (s[:, 0] / 10) ** 2], 1) for s in strokes]


def turned(strokes, slope):
    return [np.stack([s[:, 0], s[:, 1] + slope * s[:, 0]], 1) for s in strokes]


def leaning(strokes, lean):
    return [np.stack([s[:, 0] - lean * s[:, 1], s[:, 1]], 1) for s in strokes]


def each(change):
    return lambda strokes, _: [change(s) for s in strokes]


# What is done to the line, or how the words are put in a row, and the size and
# distance of points in pixels.
KINDS = {
    "plain": {},
    "small-12": {"size": 12},
    "small-20": {"size": 20},
    "large-70": {"size": 70},
    "large-110": {"size": 110},
    "points-6": {"step": 6},
    "points-12": {"step": 12},
    "points-20": {"step": 20},
    "hurried-10": {"change": each(lambda s: hurried(s, 0.1))},
    "hurried-20": {"change": each(lambda s: hurried(s, 0.2))},
    "lean-04": {"change": lambda strokes, _: leaning(strokes, 0.4)},
    "lean-08": {"change": lambda strokes, _: leaning(strokes, 0.8)},
    "lean-back-04": {"change": lambda strokes, _: leaning(strokes, -0.4)},
    "slope-05": {"change": lambda strokes, _: turned(strokes, 0.05)},
    "slope-10": {"change": lambda strokes, _: turned(strokes, 0.1)},
    "slope-up-10": {"change": lambda strokes, _: turned(strokes, -0.1)},
    # Nothing shows how whole lines bend (baselines.py): 0.5 is a bad case.
    "curve-01": {"change": lambda strokes, _: bent(strokes, 0.1)},
    "curve-02": {"change": lambda strokes, _: bent(strokes, 0.2)},
    "curve-up-02": {"change": lambda strokes, _: bent(strokes, -0.2)},
    "curve-05": {"change": lambda strokes, _: bent(strokes, 0.5)},
    "bouncing-25": {"row": {"sink": 0.25}},
    "late-dots-05": {"change": lambda strokes, _: late(strokes, 0.5)},
    "late-dots-10": {"change": lambda strokes, _: late(strokes, 1.0)},
    "no-dots": {"change": lambda strokes, _: [s for s in strokes if not is_late(s)]},
    "spaces-09": {"row": {"space": 0.9}},
    "spaces-12": {"row": {"space": 1.2}},
    "spaces-25": {"row": {"space": 2.5}},
    # No doubt about any space: what is lost then isn't lost by missing one.
    "spaces-60": {"row": {"space": 6.0}},
    "uneven-40": {"row": {"uneven": 0.4}},
}


def mixed(ink, rng):
    """Somewhat of everything at once. How much of each is a guess: no data
    shows how people write lines on a screen."""
    line = spaced(ink, rng)
    line = hurry(line, rng.choice((0, 0, 0.1)))
    line = late(line, max(0, rng.gauss(0, 0.4)))
    line = turned(bent(leaning(line, rng.gauss(0, 0.25)), rng.gauss(0, 0.1)), rng.gauss(0, 0.04))
    size, step = rng.uniform(15, 70), rng.uniform(2, 14)
    return [np.round(along(s * size, step), 1) for s in line]


def hurry(strokes, reach):
    return [hurried(s, reach) for s in strokes] if reach else strokes


def make_sets(folder, count, use):
    splits = json.loads((HERE / "splits.json").read_text())
    everyone = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
    some = splits["plucoll"]
    people = joined.read_people(folder / "data/plucoll/Plucoll-hwr-lbl", some[use], [], some["writes_in_capitals"])
    writers = [person for name, person in people.items() if not person.capitals]
    printers = [everyone[name] for name in splits["uji"][use]]
    out = folder / "sets"
    out.mkdir(exist_ok=True)
    for code, files in LANGUAGES.items():
        rng, language = random.Random(f"real use {code} {use}"), Language(*files)
        lines = []
        for _ in range(count):
            person, printer, words = rng.choice(writers), rng.choice(printers), language.phrase(rng)
            lines.append((words, [joined.write_cursive([person], [printer], word, rng)[0] for word in words], rng.random()))
        for kind, how in KINDS.items():
            samples = []
            for words, ink, seed in lines:
                strokes = row(ink, random.Random(seed), **how.get("row", {}))
                if "change" in how:
                    strokes = how["change"](strokes, rng)
                step, size = how.get("step", 3), how.get("size", USUAL)
                samples.append((" ".join(words), [np.round(along(s * size, step), 1) for s in strokes]))
            save(out, f"use-{kind}-{code}-{use}", samples)
        save(out, f"use-mixed-{code}-{use}", [(" ".join(words), mixed(ink, random.Random(seed))) for words, ink, seed in lines])
        # Each word on its own: what is lost by reading, not by cutting.
        alone = [(word, [np.round(along(s * USUAL, 3), 1) for s in strokes]) for words, ink, _ in lines for word, strokes in zip(words, ink)]
        save(out, f"use-alone-{code}-{use}", alone)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("--count", type=int, default=200)
    parser.add_argument("--use", default="tune", choices=("tune", "test"))
    args = parser.parse_args()
    make_sets(args.folder, args.count, args.use)
