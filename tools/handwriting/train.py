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
from alphabet import CLASSES, Texts, around
from network import export, network
from picture import CHANNELS, HEIGHT, render
from screen import as_on_a_screen

HERE = pathlib.Path(__file__).parent
WORDS = [HERE.parents[1] / "data" / name for name in ("words.txt", "words.it.txt")]
# How often a training word is put together from separate letters, is one that
# somebody wrote as a whole, or is put together from pieces of those.
PRINTED, WHOLE, JOINED = 0.4, 0.2, 0.4


class Maker:
    """Makes training words by the people who are for that."""

    def __init__(self, folder):
        splits = json.loads((HERE / "splits.json").read_text())
        people = printed.read_ink(folder / "data/uji/ujipenchars2.txt")
        self.printed = [people[name] for name in splits["uji"]["train"]]
        some = splits["plucoll"]
        people = joined.read_people(folder / "data/plucoll/Plucoll-hwr-lbl", some["train"], some["words_never_trained"], some["writes_in_capitals"])
        self.joined = [people[name] for name in some["train"]]
        self.texts = Texts(WORDS)

    def one(self, rng):
        """A picture, and the classes of what it says."""
        kind = rng.random()
        if kind < PRINTED:
            strokes, classes = printed.write_word(rng.choice(self.printed), self.texts.pick(rng), rng)
        else:
            text = None if kind < PRINTED + WHOLE else self.texts.pick(rng)
            strokes, classes = joined.write_cursive(self.joined, self.printed, text, rng, around(rng))
        return render(as_on_a_screen(strokes, rng)), [CLASSES.index(c) + 1 for c in classes]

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
        net.load_state_dict(torch.load(args.start))
    optimizer = torch.optim.AdamW(net.parameters(), 2e-3, weight_decay=0.02)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimizer, args.rate, args.steps, pct_start=0.15)
    done, recent = 0, None
    if args.resume:
        kept = torch.load(checkpoint)
        net.load_state_dict(kept["net"]), optimizer.load_state_dict(kept["optimizer"]), schedule.load_state_dict(kept["schedule"])
        torch.set_rng_state(kept["random"])
        done, recent = kept["step"], kept["recent"]
    print(sum(p.numel() for p in net.parameters()), "parameters", file=log)
    maker = Maker(args.folder)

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
    parser.add_argument("--rate", type=float, default=4e-3, help="the highest rate of learning")
    sys.exit(train(parser.parse_args()))
