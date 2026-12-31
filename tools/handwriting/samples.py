#!/usr/bin/env python3
"""Write the sets of handwriting that the program is measured with.

Usage: samples.py FOLDER [--count N] [--benchmark]

FOLDER is what fetch.py filled; the sets go to FOLDER/sets, as text: a line
"word" and what it says, then one for each stroke, as "x,y x,y". Those that
end in "-tune" are by the people to choose settings with, those in "-test" by
others, for the figures to report:

  real        PluColl's words as they were written, by hand and as a whole
  joined-*    words of a language put together from pieces of those
  print-*     words of a language put together from separate letters
  phrase-*    two to six words in a row, print or joined, with spaces that
              nobody wrote: their width is a guess
  phrase-numbers-*                the same with a number among the words
  letters, numbers, equations     from separate characters

`--benchmark` adds icrow-*: only to measure a finished model with.
"""

import argparse
import json
import math
import pathlib
import random
import re
import sys

import numpy as np

import joined
import printed
from alphabet import amount, equation, read_words
from screen import as_on_a_screen

HERE = pathlib.Path(__file__).parent
sys.path.append(str(HERE.parent / "next_words"))
import show  # noqa: E402

DATA = HERE.parents[1] / "data"
LANGUAGES = {"en": ("words.txt", "next.bin"), "it": ("words.it.txt", "next.it.bin")}


def save(folder, name, samples):
    with open(folder / f"{name}.txt", "w", encoding="utf-8") as out:
        for text, strokes in samples:
            print("word", text, file=out)
            for s in strokes:
                print(" ".join(f"{x:g},{y:g}" for x, y in s), file=out)


def load(path):
    samples = []
    for line in open(path, encoding="utf-8"):
        if line.startswith("word "):
            samples.append((line[5:].rstrip("\n"), []))
        elif line.strip():
            samples[-1][1].append(np.array([p.split(",") for p in line.split()], float))
    return samples


class Language:
    def __init__(self, words, following):
        self.words = read_words(DATA / words)
        self.following = {}
        known = {word for word, _ in self.words}
        for earlier, first, after in show.read(DATA / following):
            # The five likeliest after one word, each with its share.
            pairs = [(word, math.exp(-cost / 16)) for word, cost in after[:5] if word in known]
            if not earlier and pairs and first in known:
                self.following[first] = pairs

    def word(self, rng):
        """Half of them as often as they are used, half any of the 10000 most used."""
        if rng.random() < 0.5:
            return rng.choices(self.words, [count for _, count in self.words])[0][0]
        return rng.choice(self.words[:10000])[0]

    def phrase(self, rng):
        """Words that often follow each other, or now and then don't."""
        words = [rng.choice(sorted(self.following))]
        for _ in range(rng.randint(1, 5)):
            pairs = self.following.get(words[-1])
            words.append(rng.choices(*zip(*pairs))[0] if pairs and rng.random() < 0.85 else self.word(rng))
        return words


def in_a_row(words, rng):
    """The strokes of several words on one line."""
    usual = 1.7 * math.exp(rng.gauss(0, 0.3))
    line, x = [], 0.0
    for strokes in words:
        left = min(s[:, 0].min() for s in strokes)
        sink = rng.gauss(0, 0.08)
        line += [s + (x - left, sink) for s in strokes]
        x = max(s[:, 0].max() for s in line) + max(0.7, usual * math.exp(rng.gauss(0, 0.2)))
    return line


def make_sets(folder, out, count):
    splits = json.loads((HERE / "splits.json").read_text())
    everyone = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
    languages = {code: Language(*files) for code, files in LANGUAGES.items()}
    for use in ("tune", "test"):
        some = splits["plucoll"]
        people = joined.read_people(folder / "data/plucoll/Plucoll-hwr-lbl", some[use], [], some["writes_in_capitals"])
        writers = [people[name] for name in some[use]]
        printers = [everyone[name] for name in splits["uji"][use]]
        rng = random.Random(f"samples {use}")

        def by_letters(text):
            return printed.write_word(rng.choice(printers), text, rng)[0]

        save(out, f"real-{use}", [(text, [np.round(s * 60, 1) for s in strokes]) for person in writers for text, strokes in person.whole])
        for code, language in languages.items():
            ways = {"print": lambda text, _: by_letters(text), "joined": lambda text, person: joined.write_cursive([person], printers, text, rng)[0]}
            for way, write in ways.items():
                samples = []
                for _ in range(count):
                    text = language.word(rng)
                    samples.append((text, as_on_a_screen(write(text, rng.choice(writers)), rng)))
                save(out, f"{way}-{code}-{use}", samples)
                samples = []
                for _ in range(count // 2):
                    person = rng.choice(writers)
                    if way == "print":
                        printer = [rng.choice(printers)]
                        write = lambda text, _: printed.write_word(printer[0], text, rng)[0]
                    words = language.phrase(rng)
                    samples.append((" ".join(words), as_on_a_screen(in_a_row([write(word, person) for word in words], rng), rng)))
                save(out, f"phrase-{way}-{code}-{use}", samples)
        kinds = {
            "letters": lambda: rng.choice("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            "numbers": lambda: re.sub("[.,:]", "", amount(rng)),
            "equations": lambda: equation(rng),
        }
        for kind, text in kinds.items():
            texts = [text() for _ in range(count // 2)]
            save(out, f"{kind}-{use}", [(text, as_on_a_screen(by_letters(text), rng)) for text in texts])
        # Apart from the others, which stay as they were.
        rng = random.Random(f"numbers in phrases {use}")
        for code, language in languages.items():
            samples = []
            for i in range(count // 2):
                person, printer = rng.choice(writers), rng.choice(printers)
                words = language.phrase(rng)[:4]
                number = str(rng.randint(1900, 2030)) if rng.random() < 0.5 else str(rng.randrange(10 ** rng.randint(1, 4)))
                place = rng.randint(0, len(words))
                # Every other one is joined up, but for the number.
                ink = [joined.write_cursive([person], [printer], word, rng)[0] if i % 2 else printed.write_word(printer, word, rng)[0] for word in words]
                ink.insert(place, printed.write_word(printer, number, rng)[0])
                words.insert(place, number)
                samples.append((" ".join(words), as_on_a_screen(in_a_row(ink, rng), rng)))
            save(out, f"phrase-numbers-{code}-{use}", samples)


def benchmark(folder, out):
    """The words of the Unipen-ICROW-03 files, as they were written."""
    splits = json.loads((HERE / "splits.json").read_text())["icrow"]
    for language in ("english", "italian"):
        samples = []
        for name in splits[language]:
            strokes, starts, down = [], [], False
            for line in open(folder / f"data/icrow/unipen-ICROW-2003/NIC-{name}.dat", encoding="latin-1"):
                fields = line.split()
                if line.startswith("."):
                    down = fields[0] == ".PEN_DOWN"
                    if down:
                        strokes.append([])
                    if fields[0] == ".SEGMENT" and (text := re.search(r' OK "(.*)"', line)):
                        starts.append((text[1], len(strokes)))
                elif down and len(fields) >= 2:
                    strokes[-1].append((int(fields[0]), -int(fields[1])))
            for (text, start), (_, end) in zip(starts, starts[1:] + [("", len(strokes))]):
                ink = [np.array(s, float) for s in strokes[start:end] if s]
                if ink:
                    high = np.concatenate(ink)[:, 1]
                    samples.append((text, [np.round(s * 100 / max(np.ptp(high), 1), 1) for s in ink]))
        save(out, f"icrow-{language}-benchmark", samples)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("--count", type=int, default=800)
    parser.add_argument("--benchmark", action="store_true")
    args = parser.parse_args()
    sets = args.folder / "sets"
    sets.mkdir(exist_ok=True)
    if args.benchmark:
        benchmark(args.folder, sets)
    make_sets(args.folder, sets, args.count)
