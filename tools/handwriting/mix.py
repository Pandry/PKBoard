#!/usr/bin/env python3
"""Mix a network with the one it was trained on from.

Usage: mix.py BEFORE.pt AFTER.pt SHARE OUT

OUT/weights.pt and OUT/model.bin have SHARE of AFTER.pt, from 0 to 1, and the
rest of BEFORE.pt, weight by weight. That keeps most of what the last training
taught, and forgets less of what was there before. It only works for two
networks that are close, as one that goes on from the other is.
"""

import pathlib
import sys

import torch

from network import export, network


def main(before, after, share, out):
    before, after, share, out = torch.load(before), torch.load(after), float(share), pathlib.Path(out)
    mixed = {name: after[name].lerp(before[name], 1 - share) if after[name].is_floating_point() else after[name] for name in after}
    net = network()
    net.load_state_dict(mixed)
    out.mkdir(parents=True, exist_ok=True)
    torch.save(net.state_dict(), out / "weights.pt")
    export(net, out / "model.bin")


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    main(*sys.argv[1:])
