#!/usr/bin/env python3
"""Write the files that the program's own tests read.

Usage: fixtures.py ink FOLDER > tests/ink.txt
       fixtures.py unclear FOLDER > tests/unclear.txt
       fixtures.py pictures INK WORD...

FOLDER is what fetch.py filled. `ink` writes words from separate letters, by
people the network was not trained on, and two that somebody joined up. Those must be words it reads: the tests
are for the program, and how often it reads right is for measure.py to say.
`unclear` writes a "casa" that could be a "cosa" as well.
`pictures` writes some words of such a file with the width of their pictures, and
how much ink is in each row and column of each channel, for tests/pictures.txt.
"""

import json
import pathlib
import random
import sys

import numpy as np

import joined
import printed
from lines import row
from picture import render
from samples import load

HERE = pathlib.Path(__file__).parent
WORDS = ["hello", "world", "grazie", "perché", "è", "l'acqua", "Roma", "1984", "casa", "quando", "minimum", "the"]
# With punctuation, and a seed.
MARKED = [("world,", 2), ("(casa)", 1), ("hello.", 1), ("?", 1)]
# Characters with spaces between them, a dash, and a hyphen.
APART = [("1 2 3 4 5", 1), ("-", 1), ("half-open", 7), ("well-known", 7)]
# Words that somebody joined up.
CURSIVE = [("rinus", "excellent"), ("koos", "keyboard")]


def show(text, strokes):
    print("word", text)
    for s in strokes:
        print(" ".join(f"{x:.0f},{y:.0f}" for x, y in s))


def show_sized(text, strokes):
    """At most 130 high, and not too wide for the pane in tests/smoke.py."""
    every = np.concatenate(strokes)
    wide, tall = np.ptp(every, 0)
    show(text, [(s - every.min(0)) * 130 / max(tall, wide / 4) for s in strokes])


def ink(folder):
    people = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
    splits = json.loads((HERE / "splits.json").read_text())
    writers = splits["uji"]["test"]
    rng = random.Random(11)
    print("# Words assembled by tools/handwriting/fixtures.py from the letters of people")
    print("# whose writing the network was not trained on (UJI Pen Characters, CC BY 4.0),")
    print("# and last some as they were written (PluColl, CC BY 4.0).")
    print('# A line for the word, then one for each stroke, as "x,y x,y". Used by')
    print("# src/handwriting/tests.rs and tests/smoke.py.")
    for i, word in enumerate(WORDS):
        strokes, _ = printed.write_word(people[writers[(i + 1) % len(writers)]], word, rng)
        show_sized(word, strokes)
    people = joined.read_people(folder / "data/plucoll/Plucoll-hwr-lbl", [name for name, _ in CURSIVE], [], [])
    for name, word in CURSIVE:
        show_sized(word, next(strokes for text, strokes in people[name].whole if text == word))
    people = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
    for i, (word, seed) in enumerate(MARKED):
        show_sized(word, printed.write_word(people[writers[i]], word, random.Random(seed))[0])
    for i, (text, seed) in enumerate(APART):
        rng = random.Random(seed)
        words = [printed.write_word(people[writers[i]], word, rng)[0] for word in text.split(" ")]
        show_sized(text, row(words, rng, space=3))


def unclear(folder):
    people = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
    print("# As tests/ink.txt, but not clear at all. Used by tests/smoke.py.")
    show_sized("casa", printed.write_word(people["UPV_W42"], "casa", random.Random(38))[0])


def pictures(path, words):
    for text, strokes in load(path):
        if text in words:
            image = render(strokes)
            show(text, strokes)
            print("width", image.shape[2])
            for channel in image:
                print("rows", *(f"{ink:.2f}" for ink in channel.sum(1)))
                print("columns", *(f"{ink:.2f}" for ink in channel.sum(0)))


if __name__ == "__main__":
    if len(sys.argv) < 3 or sys.argv[1] not in ("ink", "unclear", "pictures"):
        sys.exit(__doc__)
    if sys.argv[1] == "ink":
        ink(pathlib.Path(sys.argv[2]))
    elif sys.argv[1] == "unclear":
        unclear(pathlib.Path(sys.argv[2]))
    else:
        pictures(sys.argv[2], sys.argv[3:])
