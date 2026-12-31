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
  marked-*                        phrases with punctuation
  marked-numbers-*                numbers with a sign after them among words,
                                  and prices, times and sums
  stray-*                         phrases without, and a dot by the hand
  letters, numbers, equations     from separate characters
  lone                            a sign on its own, or a word of one letter
  apart                           characters with spaces between them: letters,
                                  numbers, lists and sums
  hyphens-*                       phrases with "well-known" or a dash in them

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
from alphabet import amount, equation, read_words, sentence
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


def dot_of_a_hand(strokes, rng):
    """Where a resting hand touched, below the line. A small letter is about
    0.8 high."""
    x = rng.uniform(min(s[:, 0].min() for s in strokes), max(s[:, 0].max() for s in strokes) + 2)
    return np.array([(x, rng.uniform(0.8, 3))] * 2) + [(0, 0), (rng.uniform(-0.05, 0.05), 0.02)]


# Signs that are written later than their word, and words of one letter.
LONE = [",", ",", ".", "?", "!", ":", ";", "-", ")", "a", "e", "o", "i", "è", "I"]


def numbers_with_signs(language, rng, i):
    """What stands next to a number: the ends of clauses, prices, times and sums."""
    number = str(rng.choice((rng.randrange(1, 100), rng.randint(1900, 2030))))
    if i % 2 == 0:
        words = language.phrase(rng)[:3]
        place = rng.randint(1, len(words))
        last = place == len(words)
        return words[:place] + [number + rng.choice(".?!" if last else ",,;:")] + words[place:]
    a, b, price = rng.randrange(1, 10), rng.randrange(1, 10), rng.randrange(1, 100)
    return [
        rng.choice(
            (f"€{price}", f"${price}", f"{price}%", f"{price}{rng.choice('.,')}{rng.randrange(10, 100)}", f"{rng.randrange(1, 24)}:{rng.randrange(10, 60)}")
            + (f"{a}+{b}={a + b}", f"{a + b}-{b}={a}")
        )
    ]


# What people note down with spaces in between.
APART = ("1 2 3 4 5", "2 x 3", "a b c d", "1, 2, 3", "A B C", "7 + 5 = 12", "9 - 4 = 5", "0 6 1 2 7 7", "10 - 12", "x y z", "3 / 4", "a) b) c)")


def characters_apart(rng, i):
    """Half are these, the others much the same."""
    if i % 2:
        return rng.choice(APART).split(" ")
    kind = rng.choice(("digits", "letters", "sum", "list"))
    if kind == "sum":
        a, b = rng.randrange(1, 50), rng.randrange(1, 50)
        return f"{a} + {b} = {a + b}".split(" ") if rng.random() < 0.5 else f"{a + b} - {b} = {a}".split(" ")
    some = [rng.choice("abcdefghijklmnopqrstuvwxyz" if kind == "letters" else "0123456789") for _ in range(rng.randint(2, 6))]
    return [one + "," for one in some[:-1]] + some[-1:] if kind == "list" else some


def with_a_hyphen(language, rng):
    """A phrase of which two words are one, or have a dash between them."""
    words = language.phrase(rng)[:4]
    place = rng.randrange(len(words) - 1)
    between = [f"{words[place]}-{words[place + 1]}"] if rng.random() < 0.7 else [words[place], "-", words[place + 1]]
    return words[:place] + between + words[place + 2 :]


def in_a_row(words, rng, space=1.7):
    """The strokes of several words on one line."""
    usual = space * math.exp(rng.gauss(0, 0.3))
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
        rng = random.Random(f"punctuation {use}")
        for code, language in languages.items():
            for way in ("print", "joined"):
                samples = []
                for _ in range(count // 2):
                    person, printer = rng.choice(writers), rng.choice(printers)
                    words = sentence(language.phrase(rng), rng)
                    write = lambda word: (printed.write_word(printer, word, rng) if way == "print" else joined.write_cursive([person], [printer], word, rng))[0]
                    samples.append((" ".join(words), as_on_a_screen(in_a_row([write(word) for word in words], rng), rng)))
                save(out, f"marked-{way}-{code}-{use}", samples)
        rng = random.Random(f"stray dots {use}")
        for code, language in languages.items():
            samples = []
            for _ in range(count // 2):
                person, printer = rng.choice(writers), rng.choice(printers)
                words = language.phrase(rng)
                strokes = in_a_row([joined.write_cursive([person], [printer], word, rng)[0] for word in words], rng)
                samples.append((" ".join(words), as_on_a_screen([*strokes, dot_of_a_hand(strokes, rng)], rng)))
            save(out, f"stray-joined-{code}-{use}", samples)

        rng = random.Random(f"numbers with signs {use}")
        for code, language in languages.items():
            for way in ("print", "joined"):
                samples = []
                for i in range(count // 2):
                    person, printer = rng.choice(writers), rng.choice(printers)
                    words = numbers_with_signs(language, rng, i)
                    write = lambda word: (printed.write_word(printer, word, rng) if way == "print" else joined.write_cursive([person], [printer], word, rng))[0]
                    samples.append((" ".join(words), as_on_a_screen(in_a_row([write(word) for word in words], rng), rng)))
                save(out, f"marked-numbers-{way}-{code}-{use}", samples)
        rng = random.Random(f"alone {use}")
        texts = [rng.choice(LONE) for _ in range(count // 2)]
        save(out, f"lone-{use}", [(text, as_on_a_screen(by_letters(text), rng)) for text in texts])

        rng = random.Random(f"apart {use}")
        samples = []
        for i in range(count // 2):
            printer, words = rng.choice(printers), characters_apart(rng, i)
            ink = [printed.write_word(printer, word, rng)[0] for word in words]
            samples.append((" ".join(words), as_on_a_screen(in_a_row(ink, rng, rng.choice((1.7, 3, 5))), rng, 0.01)))
        save(out, f"apart-{use}", samples)
        for code, language in languages.items():
            for way in ("print", "joined"):
                samples = []
                for _ in range(count // 2):
                    person, printer = rng.choice(writers), rng.choice(printers)
                    words = with_a_hyphen(language, rng)
                    write = lambda word: (printed.write_word(printer, word, rng) if way == "print" else joined.write_cursive([person], [printer], word, rng))[0]
                    samples.append((" ".join(words), as_on_a_screen(in_a_row([write(word) for word in words], rng), rng)))
                save(out, f"hyphens-{way}-{code}-{use}", samples)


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
