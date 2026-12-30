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
    command = [binary, "handwriting_readings", "--ignored", "--nocapture"]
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
        if name.startswith("phrase"):
            words_right = right(words, wanted) / len(wanted)
            out.append(("all", {"words": words_right, "spaces": len(words) == len(wanted), "phrases": words == wanted, "phrases, one pick": words == wanted or wanted in picked}))
        else:
            figures = {"first": words == wanted, "offered": words == wanted or wanted in picked}
            out.append(("all", figures))
            if whole:
                group = "in the dictionary" if text.lower() in known else "not in it"
                out.append((group, figures))
                out.append((f"{group}, {style(text, strokes) if len(text) > 1 else 'one letter'}", figures))
                if text in NEVER_TRAINED:
                    out.append((f"{group}, new to the network", figures))
    return out


def table(name, languages, samples, readings):
    groups = collections.defaultdict(list)
    for group, figures in judge(name, samples, readings, languages):
        groups[group].append(figures)
    times = sorted(took for took, *_ in readings)
    for group, all_figures in sorted(groups.items(), key=lambda g: (g[0] != "all", g[0])):
        shares = ", ".join(f"{100 * sum(f[figure] for f in all_figures) / len(all_figures):.1f}% {figure}" for figure in all_figures[0])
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
