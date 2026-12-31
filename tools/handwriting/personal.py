#!/usr/bin/env python3
"""How much better does the program read somebody who has practised?

Usage: personal.py FOLDER OUT [--use tune|test] [--lines 10,25,50]
           [--other-hands] [--mistakes N] [--jobs N]

FOLDER is what fetch.py filled. Everybody of that use practises as the program
asks: lines of three words, and every fourth a number or an equation. The
program itself learns from the first so many of them, and then reads other
things by the same person, before and after:

  known, offered  their other words that the dictionary has: typed right, or
                  that or one tap away in the strip
  names           their other words that it doesn't have
  own-words       how many words are right of two to four of those other words
                  in a row, each as the person wrote it
  phrase-en, -it  the same for likely phrases, whose words are put together from
                  pieces of those other words: with joins the person never wrote
  numbers         numbers and equations
  marked-print    how many words are right of printed phrases with punctuation

A person here is one of PluColl's, for words as they wrote them, and one of
UJI's, for capitals, digits and signs: nobody wrote both. Words are never in
both the practice and what is read, and signs are each person's other sample.
`--other-hands` has each learn from the next one's practice, as if somebody
else had practised, and `--mistakes N` has every Nth line say something else.
Choose settings with `--use tune` only.

Below the average of each number of lines is the interval that 95 of 100 other
draws of as many people and samples would fall into.
"""

import argparse
import concurrent.futures
import json
import os
import pathlib
import random
import re
import statistics
import subprocess

import numpy as np

import joined
import measure
import printed
import samples
from alphabet import amount, equation, sentence

HERE = pathlib.Path(__file__).parent
# As in src/handwriting/samples.rs.
VERSION = "# PKBoard handwriting practice 1"
HELD_BACK = 90
# Of each kind that is made up.
COUNT = 200
LINES = 50
SIGNS = ["3+5=8", "12-7=5", "2x+1=9", "24/6=4", "(a+b)=c", "10%", "7<9", "6>4", "1984", "2036", "750", "12:30"]
CAPITALS = "The And Because Good How Milan Lunch Quick Friday Xerox John Kind Paris Roma Susan Under Venice When You Zero Dear Every It's Onion".split()
FIGURES = ["known", "offered", "names", "own-words", "phrase-en", "phrase-it", "numbers", "marked-print"]


def pixels(strokes):
    return [np.round(s * 60, 1) for s in strokes]


def by_worth(texts):
    """Those first that have the most letters, and pairs of them, which are
    still rare."""
    parts = lambda text: list(text) + [text[i : i + 2] for i in range(len(text) - 1)]
    seen, out, left = {}, [], sorted(texts)
    while left:
        worth = lambda text: sum((3 - len(part)) / (1 + seen.get(part, 0)) ** 2 for part in set(parts(text))) / (len(text) + 2)
        best = max(left, key=worth)
        left.remove(best)
        out.append(best)
        for part in parts(best):
            seen[part] = seen.get(part, 0) + 1
    return out


def write(folder, use, out):
    """Each person's practice and sets, in a folder of their own."""
    splits = json.loads((HERE / "splits.json").read_text())
    names, printers = splits["plucoll"][use], splits["uji"][use]
    people = joined.read_people(folder / "data/plucoll/Plucoll-hwr-lbl", names, [], [])
    everyone = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
    languages = {code: samples.Language(*files) for code, files in samples.LANGUAGES.items()}
    texts = sorted({text for person in people.values() for text, _ in person.whole})
    random.Random("split").shuffle(texts)
    held_back, asked = set(texts[:HELD_BACK]), by_worth(texts[HELD_BACK:])
    for i, name in enumerate(names):
        person, printer = people[name], everyone[printers[i % len(printers)]]
        once, again = ({c: [inks[which]] for c, inks in printer.items()} for which in (0, -1))
        rng = random.Random(f"writer {name}")
        written = {}
        for text, strokes in person.whole:
            written.setdefault(text, []).append(strokes)
        words = [(text, rng.choice(written[text])) for text in asked if text in written]
        some = out / name
        some.mkdir(parents=True, exist_ok=True)
        practice, used = [], 0
        for n in range(LINES):
            if n % 4 == 3:
                text = SIGNS[n // 4 % len(SIGNS)]
                practice.append((text, pixels(printed.write_word(once, text, rng)[0])))
                continue
            line = [words[(used + j) % len(words)] for j in range(3)]
            used += 3
            if n % 2:
                capital = CAPITALS[n % len(CAPITALS)]
                line[0] = capital, printed.write_word(once, capital, rng)[0]
            practice.append((" ".join(text for text, _ in line), pixels(samples.in_a_row([ink for _, ink in line], rng))))
        samples.save(some, "practice", practice)
        samples.save(some, "real", [(text, pixels(strokes)) for text, strokes in person.whole if text in held_back])
        rest = joined.Person(
            [word for word in person.whole if word[0] in held_back],
            [word for word in person.words if word.text in held_back],
            name in splits["plucoll"]["writes_in_capitals"],
        )
        for code, language in languages.items():
            phrases = [language.phrase(rng)[:4] for _ in range(COUNT)]
            ink = lambda words: samples.in_a_row([joined.write_cursive([rest], [again], word, rng)[0] for word in words], rng)
            samples.save(some, f"phrase-{code}", [(" ".join(words), pixels(ink(words))) for words in phrases])
        numbers = [re.sub("[.,:]", "", amount(rng)) if j % 2 else equation(rng) for j in range(COUNT)]
        samples.save(some, "numbers", [(text, pixels(printed.write_word(again, text, rng)[0])) for text in numbers])
        marked = []
        for j in range(COUNT):
            words = languages["en" if j % 2 else "it"].phrase(rng)[:3]
            words = sentence([word[0].upper() + word[1:] if rng.random() < 0.3 else word for word in words], rng)
            marked.append((" ".join(words), pixels(samples.in_a_row([printed.write_word(again, word, rng)[0] for word in words], rng))))
        samples.save(some, "marked-print", marked)
        rows = [rng.choices(rest.whole, k=rng.randint(2, 4)) for _ in range(COUNT)]
        ink = lambda row: samples.in_a_row([strokes for _, strokes in row], rng)
        samples.save(some, "own-words", [(" ".join(text for text, _ in row), pixels(ink(row))) for row in rows])
    return names


def learn(binary, out, name, writer, count, mistakes):
    """What the program learns from `writer`'s first lines, for `name`: its
    network, if it is of use, and what it says about it."""
    folder = out / name / f"{writer}-{count}-{mistakes}"
    folder.mkdir(exist_ok=True)
    lines = samples.load(out / writer / "practice.txt")[:count]
    texts = [text for text, _ in lines]
    if mistakes:
        texts = [texts[(i + 1) % count] if i % mistakes == 0 else text for i, text in enumerate(texts)]
    samples.save(folder, "handwriting-practice", [(f"{text}", ink) for text, (_, ink) in zip(texts, lines)])
    practice = folder / "handwriting-practice.txt"
    practice.write_text(f"{VERSION}\n{practice.read_text(encoding='utf-8')}", encoding="utf-8")
    for old in ("handwriting-learned.bin", "network.bin"):
        (folder / old).unlink(missing_ok=True)
    command = [*binary, "learning_from_a_folder", "--ignored", "--nocapture"]
    text = subprocess.run(command, env=dict(os.environ, PKBOARD_PRACTICE=str(folder)), check=True, capture_output=True, text=True).stdout
    said = next(line for line in text.splitlines() if line.startswith("learned\t"))
    network = folder / "network.bin"
    return (network if network.exists() else None), said


def figures(binary, folder, network):
    """For each figure, how right each sample is, from 0 to 1."""
    found = {}
    for name, languages in (("real", "en"), ("own-words", "en"), ("phrase-en", "en"), ("phrase-it", "it"), ("numbers", "en"), ("marked-print", "en it")):
        ink = folder / f"{name}.txt"
        written, read = samples.load(ink), measure.read_file(binary, ink, languages, network)
        if name == "own-words":
            # As for single ones, capitals don't matter.
            written = [(text.lower(), strokes) for text, strokes in written]
            read = [(took, [word.lower() for word in words], others) for took, words, others in read]
        judged = measure.judge({"marked-print": "marked", "own-words": "phrase"}.get(name, name), written, read, languages)
        if name == "real":
            known = [figure for group, figure in judged if group == "in the dictionary"]
            found["known"], found["offered"] = [f["first"] for f in known], [f["offered"] for f in known]
            found["names"] = [figure["first"] for group, figure in judged if group == "not in it"]
        else:
            found[name] = [figure["first" if name == "numbers" else "words"] for _, figure in judged]
    return found


def share(some):
    return 100 * sum(some) / max(1, len(some))


def interval(pairs, rng):
    """Where the average gain lies in 95 of 100 other draws: `pairs` has each
    person's samples before and after."""
    gains = []
    for _ in range(1000):
        gain = 0
        for before, after in rng.choices(pairs, k=len(pairs)):
            some = rng.choices(range(len(before)), k=len(before))
            gain += share([after[i] for i in some]) - share([before[i] for i in some])
        gains.append(gain / len(pairs))
    gains.sort()
    return gains[25], gains[-26]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--use", default="tune")
    parser.add_argument("--lines", default="10,25,50")
    parser.add_argument("--other-hands", action="store_true")
    parser.add_argument("--mistakes", type=int, default=0)
    parser.add_argument("--binary", help="built tests of the program, rather than building them")
    parser.add_argument("--jobs", type=int, default=4, help="people at once, each on two cores")
    args = parser.parse_args()
    built = args.binary or measure.build()
    out = args.out.resolve() / args.use
    names = write(args.folder, args.use, out)
    cores = sorted(os.sched_getaffinity(0))[-2 * args.jobs :]
    free = [f"{a},{b}" for a, b in zip(cores[::2], cores[1::2])]
    counts = [0] + [int(count) for count in args.lines.split(",")]

    def one(task):
        name, count = task
        pair = free.pop()
        binary = ["taskset", "-c", pair, str(built)]
        writer = names[(names.index(name) + 1) % len(names)] if args.other_hands else name
        network, said = learn(binary, out, name, writer, count, args.mistakes) if count else (None, "")
        found = figures(binary, out / name, network)
        free.append(pair)
        return found, said

    with concurrent.futures.ThreadPoolExecutor(len(free)) as pool:
        tasks = [(name, count) for count in counts for name in names]
        results = dict(zip(tasks, pool.map(one, tasks)))
    print(f"{'lines':14}", *(f"{figure:>13}" for figure in FIGURES))
    for count in counts:
        gain = lambda name, figure: share(results[name, count][0][figure]) - share(results[name, 0][0][figure])
        for name in names:
            found, said = results[name, count]
            print(f"  {name:12}", *(f"{share(found[figure]):7.1f} {gain(name, figure):+5.1f}" for figure in FIGURES), said.removeprefix("learned"))
        mean = lambda values: statistics.mean(values)
        print(f"{count:<14}", *(f"{mean(share(results[name, count][0][f]) for name in names):7.1f} {mean(gain(name, f) for name in names):+5.1f}" for f in FIGURES), flush=True)
        if count:
            rng = random.Random(1)
            sure = [interval([(results[name, 0][0][f], results[name, count][0][f]) for name in names], rng) for f in FIGURES]
            print(f"{'':14}", *(f"{low:+6.1f} {high:+6.1f}" for low, high in sure), flush=True)
