#!/usr/bin/env python3
"""Print a list that build.py made, one context a line, to read or search.

Usage: tools/next_words/show.py data/next.bin
"""

import struct
import sys


def read(path):
    """Each context: the word before the last or "", the last word ("^" for the
    start of a sentence), and what comes next as (word, cost), best first."""
    with open(path, "rb") as file:
        data = file.read()
    at = data.index(b"\n") + 1
    word_count, context_count, _ = struct.unpack_from("<III", data, at)
    at += 12
    names = {0xFFFF: "^"}
    for number in range(word_count):
        end = data.index(b"\n", at)
        names[number] = data[at:end].decode()
        at = end + 1
    entry = at + 5 * context_count
    for a, b, count in struct.iter_unpack("<HHB", data[at:entry]):
        words = [(names[word], cost) for word, cost in struct.iter_unpack("<HB", data[entry : entry + 3 * count])]
        entry += 3 * count
        yield names.get(a, ""), names[b], words


if __name__ == "__main__":
    for earlier, last, words in read(sys.argv[1]):
        print(earlier, last, ">", *(word for word, _ in words))
