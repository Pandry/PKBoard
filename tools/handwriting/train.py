#!/usr/bin/env python3
"""Train the network that reads handwriting.

Usage: train.py FOLDER OUT [--steps N] [--threads N] [--resume | --start weights.pt --rate R]

FOLDER is what fetch.py filled. In OUT, model.bin is what the program reads,
and weights.pt the same in full precision; checkpoint.pt, written every 2000
steps, is what `--resume` goes on from; log.txt has the loss, and
settings.json all that is needed to do it again. With `--start` it goes on
from an earlier network, to learn something more; its rate should be lower.
"""

import argparse
import hashlib
import json
import pathlib
import platform
import random
import shutil
import sys

import numpy as np

import joined
import printed
from alphabet import CLASSES, Texts, apart, around
from lines import spaced
from network import export, network
from picture import CHANNELS, HEIGHT, render
from screen import as_on_a_screen

HERE = pathlib.Path(__file__).parent
WORDS = [HERE.parents[1] / "data" / name for name in ("words.txt", "words.it.txt")]
# How often a line is put together from separate letters. The words of others
# are put together from pieces of joined-up ones, or as somebody wrote them:
# how many of them is `--whole`.
PRINTED = 0.35
# How often a line has one word, two, and so on.
WORDS_IN_A_LINE = (35, 20, 20, 15, 10)
# How often a line has single characters instead, and a word is a dash.
APART, DASH = 0.07, 0.03


class Maker:
    """Makes training words by the people who are for that."""

    def __init__(self, folder, most_words=5, whole=0.3):
        self.most_words, self.whole = most_words, whole
        splits = json.loads((HERE / "splits.json").read_text())
        people = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
        self.printed = [people[name] for name in splits["uji"]["train"]]
        some = splits["plucoll"]
        people = joined.read_people(folder / "data/plucoll/Plucoll-hwr-lbl", some["train"], some["words_never_trained"], some["writes_in_capitals"])
        self.joined = [people[name] for name in some["train"]]
        self.texts = Texts(WORDS)

    def ink(self, rng):
        """The strokes of a line, and the characters of what it says."""
        count = rng.choices(range(1, self.most_words + 1), WORDS_IN_A_LINE[: self.most_words])[0]
        prints, person = rng.random() < PRINTED, rng.choice(self.joined)
        printer = rng.choice(self.printed)
        # They need spaces that are wider than what is between letters.
        texts, least = [None] * count, 0.5
        if self.most_words > 1 and rng.random() < APART:
            prints, texts, least = True, apart(rng), 1.0
        words, line = [], []
        for text in texts:
            if text is None and count > 1 and rng.random() < DASH:
                text = "-"
            if prints or text:
                strokes, classes = printed.write_word(printer, text or self.texts.pick(rng), rng)
            else:
                text = None if rng.random() < self.whole else self.texts.pick(rng)
                strokes, classes = joined.write_cursive([person], self.printed, text, rng, around(rng))
            words.append(strokes)
            line += [" "] * bool(line) + classes
        # The program has straightened a line, but not a word, whose slope
        # can't be told.
        return as_on_a_screen(spaced(words, rng, least), rng, 0.04 if len(words) == 1 else 0.01), line

    def one(self, rng):
        """A picture of a line, and the classes of what it says."""
        strokes, line = self.ink(rng)
        return render(strokes), [CLASSES.index(c) + 1 for c in line]

    def batches(self, rng, size):
        while True:
            made = [self.one(rng) for _ in range(size * 8)]
            # Pictures of about the same width go together.
            made.sort(key=lambda m: m[0].shape[2])
            batches = [made[i : i + size] for i in range(0, len(made), size)]
            rng.shuffle(batches)
            yield from map(collate, batches)


def collate(batch):
    width = max(m[0].shape[2] for m in batch)
    images = np.zeros((len(batch), CHANNELS, HEIGHT, width), np.float32)
    for i, (image, _) in enumerate(batch):
        images[i, :, :, : image.shape[2]] = image
    # Arrays, not tensors: those would need a large /dev/shm.
    frames = np.array([m[0].shape[2] // 2 for m in batch])
    return images, frames, np.array([c for m in batch for c in m[1]]), np.array([len(m[1]) for m in batch])


def settings(args):
    import torch

    digest = lambda path: hashlib.sha256(path.read_bytes()).hexdigest()
    return {
        "arguments": {name: str(value) for name, value in vars(args).items()},
        "python": platform.python_version(),
        "numpy": np.__version__,
        "torch": torch.__version__,
        "processor": platform.processor() or platform.machine(),
        "scripts": {path.name: digest(path) for path in sorted(HERE.iterdir()) if path.suffix in (".py", ".json")},
        "start": digest(args.start) if args.start else None,
        "words": {path.name: digest(path) for path in WORDS},
    }


def with_new_classes(kept, fresh):
    """Weights of a network that knew fewer classes: the new ones are last,
    and start out unlikely."""
    import torch

    for name in ("out.weight", "out.bias"):
        old, new = kept[name], fresh[name].clone()
        if len(old) < len(new):
            new[:] = 0
            new[len(old) :] = -5 if name == "out.bias" else 0
            new[: len(old)] = old
            kept[name] = new
    return kept


def train(args):
    import torch
    from torch import nn

    args.out.mkdir(parents=True, exist_ok=True)
    checkpoint = args.out / "checkpoint.pt"
    log = open(args.out / "log.txt", "a" if args.resume else "w", buffering=1)
    (args.out / "settings.json").write_text(json.dumps(settings(args), indent=1) + "\n")
    torch.set_num_threads(max(1, args.threads - args.workers))
    torch.use_deterministic_algorithms(True)
    torch.manual_seed(args.seed)
    net = network()
    if args.start:
        net.load_state_dict(with_new_classes(torch.load(args.start), net.state_dict()))
    optimizer = torch.optim.AdamW(net.parameters(), 2e-3, weight_decay=0.02)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimizer, args.rate, args.steps, pct_start=0.15)
    done, recent = 0, None
    if args.resume:
        kept = torch.load(checkpoint)
        net.load_state_dict(kept["net"]), optimizer.load_state_dict(kept["optimizer"]), schedule.load_state_dict(kept["schedule"])
        torch.set_rng_state(kept["random"])
        done, recent = kept["step"], kept["recent"]
    print(sum(p.numel() for p in net.parameters()), "parameters", file=log)
    maker = Maker(args.folder, args.most_words, args.whole)

    class Words(torch.utils.data.IterableDataset):
        def __iter__(self):
            # Another run of words after a resume, not the same ones again.
            worker = torch.utils.data.get_worker_info().id
            return maker.batches(random.Random(f"{args.seed} {done} {worker}"), args.batch)

    loader = iter(
        torch.utils.data.DataLoader(Words(), batch_size=None, num_workers=args.workers, prefetch_factor=4, collate_fn=lambda arrays: arrays)
    )
    ctc = nn.CTCLoss(zero_infinity=True)
    for step in range(done + 1, args.steps + 1):
        images, frames, classes, lengths = map(torch.from_numpy, next(loader))
        scores = net(images).log_softmax(1).permute(2, 0, 1)
        loss = ctc(scores, classes, frames, lengths)
        optimizer.zero_grad()
        loss.backward()
        nn.utils.clip_grad_norm_(net.parameters(), 2.0)
        optimizer.step()
        schedule.step()
        recent = loss.item() if recent is None else 0.98 * recent + 0.02 * loss.item()
        if step % 200 == 0:
            print(step, round(recent, 4), file=log)
        if step % 2000 == 0 or step == args.steps:
            export(net, args.out / "model.bin")
            torch.save(net.state_dict(), args.out / "weights.pt")
            kept = {"net": net.state_dict(), "optimizer": optimizer.state_dict(), "schedule": schedule.state_dict()}
            torch.save(kept | {"random": torch.get_rng_state(), "step": step, "recent": recent}, args.out / "new.pt")
            (args.out / "new.pt").rename(checkpoint)
            if step % 10000 == 0:
                shutil.copy(args.out / "weights.pt", args.out / f"weights-{step}.pt")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--steps", type=int, default=40000)
    parser.add_argument("--batch", type=int, default=48)
    parser.add_argument("--threads", type=int, default=16, help="in all, with those of --workers")
    parser.add_argument("--workers", type=int, default=5, help="processes that make words")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("--start", type=pathlib.Path, help="weights to begin with")
    parser.add_argument("--most-words", type=int, default=5, choices=range(1, 6), help="in a line")
    parser.add_argument("--whole", type=float, default=0.3, help="share of the joined-up words that are as somebody wrote them")
    parser.add_argument("--rate", type=float, default=4e-3, help="the highest rate of learning")
    sys.exit(train(parser.parse_args()))
