#!/usr/bin/env python3
"""Write data/handwriting-others.bin: lines by the people of the training, for
the keyboard to see now and then while it learns somebody's handwriting, so
that it doesn't forget how others write.

Usage: others.py FOLDER [--out FILE] [--count 340] [--seed 4] [--text FILE]

FOLDER is what fetch.py filled. The same seed gives the same file. For each
line there are the length of its text in bytes (u8), the text, and how many
strokes (u8); for each of those how many points (u16), where it starts (two
i16), and how far it is from each point to the next: right in the upper half of a
byte and down in the lower, each from -7 to 7, or else a byte of 0x80 and two i8.
All little-endian, read by src/handwriting/others.rs. --text also writes the lines as samples.py
does, to look at.
"""

import argparse
import pathlib
import random
import struct

import numpy as np

import samples
import train

# How much smaller the lines get: the network finds them as likely as before, and
# most steps fit into a byte. At 0.3 it noticed.
SIZE = 0.4
# Words come together by chance here, and the file goes to everybody: lines with
# these are left out.
LEFT_OUT = ("fascist", "girls", "concubine", "delinquent", "vagrant", "kidnapping", "hookers")


def steps(stroke):
    """The points without those that add little, and with some between those
    that are too far apart."""
    points = [stroke[0]]
    for i, point in enumerate(stroke[1:], 2):
        far = np.abs(point - points[-1]).max()
        if far >= 2 or (far > 0 and i == len(stroke)):
            parts = int(np.ceil(far / 127))
            points += [np.round(points[-1] + (point - points[-1]) * part / parts) for part in range(1, parts + 1)]
    return np.array(points, int)


def pack_step(right, down):
    if max(abs(right), abs(down)) <= 7:
        return bytes([(right & 15) << 4 | (down & 15)])
    return struct.pack("<Bbb", 0x80, right, down)


def pack(text, strokes):
    text = text.encode()
    out = struct.pack("B", len(text)) + text + struct.pack("B", len(strokes))
    for stroke in strokes:
        out += struct.pack("<Hhh", len(stroke), *stroke[0])
        out += b"".join(pack_step(*step) for step in np.diff(stroke, axis=0).tolist())
    return out


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("--out", type=pathlib.Path, default=train.HERE.parents[1] / "data/handwriting-others.bin")
    parser.add_argument("--count", type=int, default=340)
    parser.add_argument("--seed", type=int, default=4)
    parser.add_argument("--text", type=pathlib.Path)
    args = parser.parse_args()
    # Up to three words, half of those joined up as somebody wrote them.
    maker, rng = train.Maker(args.folder, 3, 0.5), random.Random(args.seed)
    lines = []
    while len(lines) < args.count:
        strokes, classes = maker.ink(rng)
        if any(word in "".join(classes).lower() for word in LEFT_OUT):
            continue
        lines.append(("".join(classes), [steps(np.round(s * SIZE)) for s in strokes]))
    args.out.write_bytes(b"".join(pack(*line) for line in lines))
    if args.text:
        samples.save(args.text.parent, args.text.stem, lines)
