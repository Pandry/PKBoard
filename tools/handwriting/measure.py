#!/usr/bin/env python3
"""Measure how well the program reads handwriting, with its own code.

Usage: measure.py SETS [--model model.bin] [--languages "en it"] [--each] SET...

SETS is the folder samples.py wrote, SET the name of one in it, such as
real-test, or a pattern. Without `--languages`, a set in one language is read
with that one, and any other with English. Upper and lower case count as the
same for real words: PluColl has "bangkok".

  first       the word that was typed is right
  offered     it, or one of the four others in the strip (the last of which
              is what was written letter by letter)
  words       for phrases: how many of their words are right
  spaces      for phrases: they are cut into as many words as were written
  phrases     all of the phrase is right, or is after one pick from the strip
  marks       for sets with punctuation: how much of it is right, in place
  marks nobody wrote, per 100 words
"""

import argparse
import collections
import concurrent.futures
import fnmatch
import json
import os
import pathlib
import subprocess
import tempfile

import numpy as np

from samples import DATA, LANGUAGES, load, save

ROOT = pathlib.Path(__file__).parents[2]
# PluColl's people all wrote the same words, so the network learned most of
# them from others. These were left out.
NEVER_TRAINED = set(json.loads(pathlib.Path(__file__).with_name("splits.json").read_text())["plucoll"]["words_never_trained"])


def build(crate=ROOT):
    """The program's tests, built; the path of what to run."""
    command = ["cargo", "test", "--release", "--locked", "--no-run", "--message-format=json-render-diagnostics", "--config", "profile.release.lto=false"]
    out = subprocess.run(command, cwd=crate, check=True, stdout=subprocess.PIPE, text=True).stdout
    built = [json.loads(line) for line in out.splitlines() if line.startswith("{")]
    return next(b["executable"] for b in built if b.get("executable") and b["profile"]["test"])


def some_of(samples, most):
    """At most so many of them, from all over."""
    return samples[:: -(-len(samples) // most)] if most and samples else samples


def read(binary, samples, languages, model=None):
    """For each sample: how many ms, the words, and the others."""
    with tempfile.TemporaryDirectory() as folder:
        save(pathlib.Path(folder), "ink", samples)
        return read_file(binary, pathlib.Path(folder) / "ink.txt", languages, model)


def read_file(binary, path, languages, model):
    environment = dict(os.environ, PKBOARD_INK=str(path), PKBOARD_LANGUAGES=languages)
    if model:
        environment["PKBOARD_MODEL"] = str(model)
    command = [*([binary] if isinstance(binary, str) else binary), "handwriting_readings", "--ignored", "--nocapture"]
    out = subprocess.run(command, env=environment, check=True, capture_output=True, text=True).stdout
    readings = []
    for line in out.splitlines():
        if line.startswith("read\t"):
            _, took, words, *others = line.split("\t")
            others = [(int(start), int(end), other) for start, end, other in (o.split(" ", 2) for o in others)]
            readings.append((float(took), words.split(" "), others))
    return readings


def style(text, strokes):
    """How much of a word is joined up, by its strokes without dots and bars."""
    every = np.concatenate(strokes)
    high = max(np.ptp(every[:, 1]), 1e-3)
    letters = sum(np.ptp(s[:, 1]) > 0.12 * high and np.ptp(s, 0).max() > 0.15 * high for s in strokes)
    apart = (letters - 1) / max(1, len(text) - 1)
    return "cursive" if apart <= 0.2 else "mixed" if apart <= 0.7 else "print"


def right(words, wanted):
    """How many of `wanted` are in `words`, in order."""
    row = [0] * (len(wanted) + 1)
    for word in words:
        new = [0]
        for i, want in enumerate(wanted):
            new.append(max(new[-1], row[i + 1], row[i] + (word == want)))
        row = new
    return row[-1]


BEFORE, AFTER = '("', '.,:;!?)"'


def bare(word):
    return word.lstrip(BEFORE).rstrip(AFTER)


def marks(wanted, words):
    """How many marks were written, how many of those were read, and how many
    others: each belongs to a place among the letters."""

    def places(some):
        out = collections.Counter()
        for word in some:
            inside = bare(word)
            start = word.index(inside) if inside else 0
            out.update((inside, mark, "before") for mark in word[:start])
            out.update((inside, mark, "after") for mark in word[start + len(inside) :])
        return out

    # Next to a word that was read wrong, any place among as many words will do.
    if len(wanted) == len(words):
        read, wrote = (places([w[: len(w) - len(w.lstrip(BEFORE))] + str(i) + w[len(w.rstrip(AFTER)) :] for i, w in enumerate(some)]) for some in (words, wanted))
    else:
        read, wrote = places(words), places(wanted)
    right = (read & wrote).total()
    return wrote.total(), right, read.total() - right


def judge(name, samples, readings, languages):
    """[(group, {figure: right})]"""
    known = set()
    for code in languages.split():
        known |= {line.split()[0].lower() for line in open(DATA / LANGUAGES[code][0], encoding="utf-8")}
    whole = name.startswith(("real", "icrow"))
    same = str.lower if whole else str
    out = []
    for (text, strokes), (_, words, others) in zip(samples, readings, strict=True):
        wanted, words = same(text).split(" "), [same(word) for word in words]
        picked = [words[:start] + same(other).split(" ") + words[end:] for start, end, other in others]
        wrote, read, others_read = marks(wanted, words)
        if name.startswith(("phrase", "marked", "stray", "use", "apart", "hyphens")):
            words_right = right([bare(word) for word in words], [bare(word) for word in wanted]) / len(wanted)
            figures = {"words": words_right, "spaces": len(words) == len(wanted), "phrases": words == wanted, "phrases, one pick": words == wanted or wanted in picked}
            out.append(("all", figures | {"marks": (read, wrote), "marks nobody wrote": (others_read, len(wanted))}))
        else:
            figures = {"first": words == wanted, "offered": words == wanted or wanted in picked, "marks nobody wrote": (others_read, len(wanted))}
            out.append(("all", figures))
            if whole:
                group = "in the dictionary" if text.lower() in known else "not in it"
                out.append((group, figures))
                out.append((f"{group}, {style(text, strokes) if len(text) > 1 else 'one letter'}", figures))
                if text in NEVER_TRAINED:
                    out.append((f"{group}, new to the network", figures))
    return out


def share(figure, some):
    if isinstance(some[0], tuple):
        right, of = map(sum, zip(*some))
        return f"{100 * right / max(of, 1):.1f}% {figure}"
    return f"{100 * sum(some) / len(some):.1f}% {figure}"


def table(name, languages, samples, readings):
    groups = collections.defaultdict(list)
    for group, figures in judge(name, samples, readings, languages):
        groups[group].append(figures)
    times = sorted(took for took, *_ in readings)
    for group, all_figures in sorted(groups.items(), key=lambda g: (g[0] != "all", g[0])):
        shares = ", ".join(share(figure, [f[figure] for f in all_figures]) for figure in all_figures[0])
        took = f"  ({times[len(times) // 2]:.0f} ms, at most {times[-1]:.0f})" if group == "all" else ""
        yield f"{name:24} {languages:5} {group:28} {len(all_figures):5}: {shares}{took}"


def usual_languages(name):
    return "it" if "-it-" in name or "italian" in name else "en"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("sets", type=pathlib.Path)
    parser.add_argument("names", nargs="+", metavar="SET")
    parser.add_argument("--model")
    parser.add_argument("--languages")
    parser.add_argument("--binary", help="built tests of the program, rather than building them")
    parser.add_argument("--most", type=int, help="only so many samples of each set")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--each", action="store_true", help="also for each sample what was read, if that is wrong (never for the benchmark)")
    args = parser.parse_args()
    binary = args.binary or build()
    names = [path.stem for path in sorted(args.sets.glob("*.txt")) if any(fnmatch.fnmatch(path.stem, wanted) for wanted in args.names)]

    def measure(name):
        languages = args.languages or usual_languages(name)
        samples = some_of(load(args.sets / f"{name}.txt"), args.most)
        return name, languages, samples, read(binary, samples, languages, args.model)

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for name, languages, samples, readings in pool.map(measure, names):
            print(*table(name, languages, samples, readings), sep="\n", flush=True)
            if args.each and not name.endswith("-benchmark"):
                for (text, _), (_, words, others) in zip(samples, readings):
                    if words != text.split(" "):
                        print(f"    {text}: {' '.join(words)}  {others}")
