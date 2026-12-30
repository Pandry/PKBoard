#!/usr/bin/env python3
"""Does the last layer, trained some more on one person's words, read that
person better?

Usage: personal.py FOLDER WEIGHTS OUT [--use tune|test] [--words 10,25,50]
           [--steps N] [--rate R] [--keep K]

FOLDER is what fetch.py filled, WEIGHTS a weights.pt from train.py. Each of
PluColl's people for that use writes the first so many of 50 words, once each,
picked at random but the same for all; their other 160 words are to measure
with, before and after. The settings are to be chosen with `--use tune`.
"""

import argparse
import concurrent.futures
import json
import pathlib
import random

import numpy as np
import torch

import joined
import measure
from alphabet import CLASSES, plain_class
from network import export, network
from picture import render

HERE = pathlib.Path(__file__).parent
MOST = 50


def features(net, samples):
    """What the last layer gets for each sample: it is all that changes, so
    the rest needs to run only once."""
    out = []
    with torch.no_grad():
        for text, strokes in samples:
            seen = net.line(net.picture(torch.from_numpy(render(strokes))[None]).squeeze(2))
            out.append((seen, torch.tensor([CLASSES.index(plain_class(c)) + 1 for c in text])))
    return out


def adapt(net, samples, args):
    """The last layer trained on `samples`, pulled back to where it was."""
    seen = features(net, samples)
    layer = torch.nn.Conv1d(net.out.in_channels, net.out.out_channels, 1)
    layer.load_state_dict(net.out.state_dict())
    before = [p.detach().clone() for p in layer.parameters()]
    optimizer = torch.optim.Adam(layer.parameters(), args.rate)
    for _ in range(args.steps):
        optimizer.zero_grad()
        loss = 0.0
        for x, classes in seen:
            scores = layer(x).log_softmax(1).permute(2, 0, 1)
            lengths = torch.tensor([len(scores)]), torch.tensor([len(classes)])
            loss = loss + torch.nn.functional.ctc_loss(scores, classes[None], *lengths, zero_infinity=True) / len(seen)
        loss = loss + args.keep * sum(((p - b) ** 2).sum() for p, b in zip(layer.parameters(), before))
        loss.backward()
        optimizer.step()
    return layer


def share(samples, readings, languages="en"):
    figures = dict(collect(measure.judge("real", samples, readings, languages)))
    return figures


def collect(judged):
    groups = {}
    for group, figures in judged:
        groups.setdefault(group, []).append(figures)
    for group in ("in the dictionary", "not in it"):
        some = groups.get(group, [])
        yield group, [100 * sum(f[name] for f in some) / max(1, len(some)) for name in ("first", "offered")]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("weights", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--use", choices=("tune", "test"), default="tune")
    parser.add_argument("--words", default="10,25,50")
    parser.add_argument("--steps", type=int, default=60)
    parser.add_argument("--rate", type=float, default=0.01)
    parser.add_argument("--keep", type=float, default=0.01)
    parser.add_argument("--binary")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    torch.manual_seed(1), torch.set_num_threads(args.jobs)
    splits = json.loads((HERE / "splits.json").read_text())["plucoll"]
    people = joined.read_people(args.folder / "data/plucoll/Plucoll-hwr-lbl", splits[args.use], [], splits["writes_in_capitals"])
    net = network()
    net.load_state_dict(torch.load(args.weights))
    net.eval()
    base = net.out
    counts = [0] + [int(n) for n in args.words.split(",")]
    texts = sorted({text for person in people.values() for text, _ in person.whole})
    prompts = random.Random(5).sample(texts, MOST)
    binary = args.binary or measure.build()

    def one(task):
        name, count, model, rest = task
        return name, count, share(rest, measure.read(binary, rest, "en", model))

    tasks = []
    for name in splits[args.use]:
        whole = [(text, [np.round(s * 60, 1) for s in strokes]) for text, strokes in people[name].whole]
        written = [next(sample for sample in whole if sample[0] == text) for text in prompts if any(t == text for t, _ in whole)]
        rest = [sample for sample in whole if sample[0] not in prompts][::3]
        for count in counts:
            net.out = adapt(net, written[:count], args) if count else base
            model = args.out / f"{name}-{count}.bin"
            export(net, model)
            net.out = base
            tasks.append((name, count, model.resolve(), rest))
    results = {}
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for name, count, figures in pool.map(one, tasks):
            results[name, count] = figures
    print(f"steps {args.steps}, rate {args.rate}, keep {args.keep}")
    for group in ("in the dictionary", "not in it"):
        for which, kind in enumerate(("first", "offered")):
            print(f"{group}, {kind}:")
            for name in splits[args.use]:
                print(f"  {name:10}", *(f"{results[name, count][group][which]:6.1f}" for count in counts))
            table = np.array([[results[name, count][group][which] for count in counts] for name in splits[args.use]])
            gains = table - table[:, :1]
            print(f"  {'average':10}", *(f"{x:6.1f}" for x in table.mean(0)))
            print(f"  {'worst gain':10}", *(f"{x:6.1f}" for x in gains.min(0)))
            print(f"  {'got worse':10}", *(f"{x:6d}" for x in (gains < 0).sum(0)), flush=True)
