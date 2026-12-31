#!/usr/bin/env python3
"""How much people's lines slope and bend, as far as the data shows it.

Usage: baselines.py FOLDER

No set has whole lines: PluColl's words were each written on their own, and
UJI's letters too. But its long words have a baseline, through the bottoms of
the small letters, whose places are marked. Everything is in heights of a
small letter; the bend is how far a line is off after ten of them. Part of
what a fit finds is only letters that aren't on the line: that is taken off
the spread ("true").
"""

import glob
import json
import pathlib
import sys

import numpy as np

from joined import SMALL, merged, read_files

HERE = pathlib.Path(__file__).parent


def baseline(path, text):
    """Middle and bottom of each small letter, in letters. None if too few."""
    found = read_files(path, text)
    marks = found and merged(found[2], text)
    if not marks:
        return None
    place, down, _ = found
    boxes = []
    for c, start, count in marks:
        inside = place[start : start + count][down[start : start + count]]
        if c in SMALL and len(inside) > 2:
            boxes.append(((inside[:, 0].min() + inside[:, 0].max()) / 2, inside[:, 1].max(), np.ptp(inside[:, 1])))
    if len(boxes) < 6:
        return None
    x, y, tall = np.array(boxes).T
    letter = np.median(tall)
    return (x / letter, y / letter) if letter > 0 and np.ptp(x) > 8 * letter else None


def fit(x, y, degree):
    """The highest coefficient, and how unsure it is."""
    x = (x - x.mean()) / 10
    powers = np.vander(x, degree + 1)
    found, *_ = np.linalg.lstsq(powers, y, rcond=None)
    left = ((y - powers @ found) ** 2).sum() / (len(x) - degree - 1)
    return found[0], np.sqrt(left * np.linalg.inv(powers.T @ powers)[0, 0])


if __name__ == "__main__":
    folder = pathlib.Path(sys.argv[1]) / "data/plucoll/Plucoll-hwr-lbl"
    splits = json.loads((HERE / "splits.json").read_text())["plucoll"]
    people, widths = {}, []
    # Not those who are for measuring.
    for person in sorted(folder.iterdir()):
        if person.name in splits["test"]:
            continue
        for path in glob.glob(f"{person}/*/*.hwr"):
            if line := baseline(path[:-4], path[:-4].split("-")[-1]):
                widths.append(np.ptp(line[0]))
                people.setdefault(person.name, []).append((*fit(*line, 1), *fit(*line, 2)))
    rows = np.concatenate([np.array(r) for r in people.values()])
    print(f"{len(rows)} words of {len(people)} people, {np.median(widths):.0f} letters wide")
    for name, at, unit in (("slope", 0, 0.1), ("bend", 2, 1)):
        value, unsure = rows[:, at] * unit, rows[:, at + 1] * unit
        # Wild fits would hide the rest.
        middle = np.percentile(np.abs(value - np.median(value)), 68)
        true = np.sqrt(max(middle**2 - np.median(unsure) ** 2, 0))
        own = [np.median(np.array(r)[:, at]) * unit for r in people.values()]
        print(f"{name:6} middle {np.median(value):+.3f}, spread {middle:.3f}, unsure {np.median(unsure):.3f}, true {true:.3f}; 95% within {np.percentile(np.abs(value), 95):.3f}; people's own middles {min(own):+.3f} to {max(own):+.3f}, spread {np.std(own):.3f}")
