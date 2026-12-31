#!/usr/bin/env python3
"""Try other values for the constants of the program that reads handwriting.

Usage: choose.py SETS WORK FILE:NAME=VALUE,VALUE... [--sets SET...] [--model model.bin]

For example, `choose.py data/sets /tmp/work phrase.rs:READILY=1.0,2.0,3.0`. Each
combination of the values is built from a copy of the program in WORK, and
measured with the tuning sets only: the others are for the figures to report.
"""

import argparse
import fnmatch
import itertools
import os
import pathlib
import re
import shutil

import measure
from samples import load

USUAL = ["phrase-*-tune", "marked-*-tune", "apart-tune", "hyphens-*-tune", "print-*-tune", "joined-*-tune", "real-tune", "letters-tune", "numbers-tune"]


def copy(work):
    shutil.rmtree(work / "crate", ignore_errors=True)
    return shutil.copytree(measure.ROOT, work / "crate", ignore=shutil.ignore_patterns(".git", "target", "__pycache__"))


def set_constant(crate, place, value):
    file, name = place.split(":")
    path = crate / "src/handwriting" / file
    text, found = re.subn(rf"(const {name}: \w+ = )[^;]+;", rf"\g<1>{value};", path.read_text())
    if found != 1:
        raise SystemExit(f"{file} has no single constant {name}")
    path.write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("samples", type=pathlib.Path)
    parser.add_argument("work", type=pathlib.Path)
    parser.add_argument("constants", nargs="+")
    parser.add_argument("--sets", nargs="+", default=USUAL)
    parser.add_argument("--model")
    parser.add_argument("--languages", help='such as "en it", for all of them')
    parser.add_argument("--most", type=int, default=400, help="samples of each set")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    if any(not name.endswith("-tune") for name in args.sets):
        raise SystemExit("Only the sets that end in -tune are to choose with.")
    names = [p.stem for p in sorted(args.samples.glob("*-tune.txt")) if any(fnmatch.fnmatch(p.stem, wanted) for wanted in args.sets)]
    places, values = zip(*(constant.split("=") for constant in args.constants))
    crate = copy(args.work)
    os.environ["CARGO_TARGET_DIR"] = str(args.work.resolve() / "target")
    for chosen in itertools.product(*(some.split(",") for some in values)):
        for place, value in zip(places, chosen):
            set_constant(crate, place, value)
        binary = measure.build(crate)
        print("\n" + "  ".join(f"{place}={value}" for place, value in zip(places, chosen)), flush=True)
        with measure.concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:

            def one(name):
                languages = args.languages or measure.usual_languages(name)
                samples = measure.some_of(load(args.samples / f"{name}.txt"), args.most)
                return list(measure.table(name, languages, samples, measure.read(binary, samples, languages, args.model)))[: 5 if name.startswith("real") else 1]

            for line in pool.map(one, names):
                print(*line, sep="\n", flush=True)
