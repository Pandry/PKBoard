#!/usr/bin/env python3
"""Compare ways to tell how high a small letter is from the ink alone, for
src/handwriting/gaps.rs: Usage: compare_heights.py FOLDER

For each way: the middle of what it says of a letter that is 1 high, and how
far apart the lowest and highest tenth of words are. Uses the training people.
"""

import json
import pathlib
import sys

import numpy as np

import joined

HERE = pathlib.Path(__file__).parent


def spread_between(low, high):
    def measure(y, ink):
        order = np.argsort(y)
        share = np.cumsum(ink[order]) / ink.sum()
        return y[order][np.searchsorted(share, high)] - y[order][np.searchsorted(share, low)]

    return measure


def deviation(y, ink):
    middle = (y * ink).sum() / ink.sum()
    return ((y - middle) ** 2 * ink).sum() / ink.sum()


WAYS = {"standard deviation": lambda y, ink: deviation(y, ink) ** 0.5}
WAYS |= {f"middle {round(100 * (1 - 2 * cut))}% of the ink": spread_between(cut, 1 - cut) for cut in (0.1, 0.15, 0.2, 0.25, 0.3, 0.35)}

if __name__ == "__main__":
    splits = json.loads((HERE / "splits.json").read_text())["plucoll"]
    people = joined.read_people(pathlib.Path(sys.argv[1]) / "data/plucoll/Plucoll-hwr-lbl", splits["train"], [], splits["writes_in_capitals"])
    found = {way: [] for way in WAYS}
    for person in people.values():
        for word in person.words:
            lines = [np.stack([s[:-1], s[1:]]) for letter in word.letters for s in letter.strokes if len(s) > 1]
            y = np.concatenate([line[:, :, 1].mean(0) for line in lines])
            ink = np.concatenate([np.hypot(*(line[1] - line[0]).T) for line in lines])
            for way, measure in WAYS.items():
                found[way].append(measure(y, ink))
    for way, sizes in found.items():
        low, middle, high = np.percentile(sizes, (10, 50, 90))
        print(f"{way:28} {middle:.2f}, {high / low:.2f} times apart")
