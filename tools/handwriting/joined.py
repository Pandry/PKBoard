"""Joined-up words, from "PluColl - The
UNIPEN/NICI/HP data collection of Summer/Autumn 1994" by L. Schomaker, CC BY
4.0, https://doi.org/10.5281/zenodo.7894283: 43 people wrote the same 210
words, up to five times each, and every letter in them is marked.

It has a file with the pen's path for each word, and one
with where its letters start. Other words are put together from pieces of a
person's words, joined as they were there: "stella" may be the "st" of
"stockholm", the "el" of "excellent" and the "la" of "bladder".
"""

import collections
import glob
import itertools
import math
import os
import random

import numpy as np

from alphabet import plain_class
from printed import letter_ink
from screen import bend

# What pieces of words can be joined from.
JOINED = set("abcdefghijklmnopqrstuvwxyzáéíóúñ")
SMALL = set("aceimnorsuvwxz")
LATE = set("ijtx")
ACCENTS = {"á": "a", "é": "e", "í": "i", "ó": "o", "ú": "u", "ñ": "n"}


class Letter:
    """One letter as it was written: its strokes, those added later (dots and
    crossbars), and the pen's way to and from its neighbours if it stayed down."""

    __slots__ = ("strokes", "late", "before", "after", "left", "right", "gap")


class Word:
    __slots__ = ("text", "letters")


def runs(place, down, start, end):
    """The strokes between two points."""
    out = []
    for i in range(start, end):
        if down[i]:
            if i == start or not down[i - 1]:
                out.append([])
            out[-1].append(place[i])
    return [np.array(s) for s in out]


def merged(marks, text):
    """One mark for each letter of `text`: one with several strokes may have
    one for each of them. None if they are of another text."""
    out, at = [], 0
    for c, same in itertools.groupby(text):
        n = len(list(same))
        end = at
        while end < len(marks) and marks[end][0] == c:
            end += 1
        each, over = divmod(end - at, n)
        if each == 0 or over:
            return None
        for i in range(at, end, each):
            last = marks[i + each - 1]
            out.append((c, marks[i][1], last[1] + last[2] - marks[i][1]))
        at = end
    return out if at == len(marks) else None


def is_part(some, text):
    rest = iter(text)
    return all(c in rest for c in some)


def read_files(path, text):
    """The pen's place and whether it is down at each point, and the marks.
    None if this is some other word than it should be."""
    points = np.array([line.split()[:3] for line in open(path + ".hwr") if len(line.split()) >= 3], float)
    marks = [line.split() for line in open(path + ".lbl")]
    marks = [(m[0], int(m[1]), int(m[2])) for m in marks if len(m) >= 3 and m[0] not in "_~"]
    marks.sort(key=lambda m: m[1])
    marked = "".join(c for c, _ in itertools.groupby("".join(m[0] for m in marks)))
    if len(points) < 5 or not is_part(marked, text):
        return None
    return points[:, :2] * (1, -1), points[:, 2] > 0, marks


def read_word(place, down, marks, text):
    """None if its marks are incomplete or odd."""
    marks = merged(marks, text)
    if marks is None:
        return None
    # Baseline at 0, even if it slopes, and letters without a stem 1 high.
    boxes = []
    for c, start, count in marks:
        inside = place[start : start + count][down[start : start + count]]
        if len(inside) < 3:
            return None
        boxes.append((c, *inside.min(0), *inside.max(0)))
    small = [(l + r, b, b - t) for c, l, t, r, b in boxes if c in SMALL]
    if len(small) < 2:
        return None
    middles, bottoms, heights = np.array(small).T
    middles = middles / 2
    slope = 0.0
    if len(small) > 3 and np.ptp(middles) > 0:
        slope = float(np.clip(np.polyfit(middles, bottoms, 1)[0], -0.3, 0.3))
    low, tall = np.median(bottoms - slope * middles), np.median(heights)
    if tall <= 0:
        return None
    place = np.stack([place[:, 0], place[:, 1] - low - slope * place[:, 0]], 1) / tall
    if np.abs(place[down][:, 1]).max() > 6:
        return None

    word = Word()
    word.text, word.letters = text, []
    for i, (c, start, count) in enumerate(marks):
        letter = Letter()
        letter.strokes, letter.late = runs(place, down, start, start + count), []
        inside = np.concatenate(letter.strokes)
        letter.left, letter.right = inside[:, 0].min(), inside[:, 0].max()
        letter.before = letter.after = None
        word.letters.append(letter)
    for i, (a, b) in enumerate(zip(word.letters, word.letters[1:])):
        end, start = marks[i][1] + marks[i][2], marks[i + 1][1]
        a.gap = b.left - a.right
        if start >= end - 1 and down[end - 1 : start + 1].all():
            way = place[end - 1 : start + 1]
            a.after = b.before = way
        elif start > end:
            add_late(word, runs(place, down, end, start))
    word.letters[-1].gap = None
    add_late(word, runs(place, down, marks[-1][1] + marks[-1][2], len(place)))
    return word


def add_late(word, strokes):
    """Dots and crossbars written after the letters go to the nearest one."""
    for s in strokes:
        middle = s[:, 0].mean()
        takers = [i for i, c in enumerate(word.text) if c in LATE]
        if takers and np.ptp(s[:, 0]) < 4:
            i = min(takers, key=lambda i: abs((word.letters[i].left + word.letters[i].right) / 2 - middle))
            if abs((word.letters[i].left + word.letters[i].right) / 2 - middle) < 2.5:
                word.letters[i].late.append(s)


class Person:
    """What one person wrote, all in `capitals` or not: `whole` words as (text, strokes), the `words`
    whose letters are marked, and where each run of letters is in those."""

    def __init__(self, whole, words, capitals):
        self.whole, self.words, self.capitals = whole, words, capitals
        self.pieces = collections.defaultdict(list)
        for w, word in enumerate(words):
            for start in range(len(word.text)):
                for n in range(1, 6):
                    if start + n <= len(word.text):
                        self.pieces[word.text[start : start + n]].append((w, start))

    def can_write(self, text):
        return all(ACCENTS.get(c, c) in self.pieces for c in text)


def read_people(folder, names, left_out, in_capitals):
    """A Person for each of `names`, without the words `left_out`."""
    files = [(name, file) for name in names for file in sorted(glob.glob(os.path.join(folder, name, "*", "*.hwr")))]
    text_of = {file: file[:-4].split("-")[-1] for _, file in files}
    whole, words = collections.defaultdict(list), collections.defaultdict(list)
    for name, file in files:
        text = text_of[file]
        found = None if text in left_out else read_files(file[:-4], text)
        if found:
            place, down, marks = found
            whole[name].append((text, as_high_as_others(runs(place, down, 0, len(place)))))
            word = read_word(place, down, marks, text)
            if word:
                words[name].append(word)
    return {name: Person(whole[name], words[name], name in in_capitals) for name in names}


def as_high_as_others(strokes):
    """About the size of the pieces: letters without a stem 1 high."""
    every = np.concatenate(strokes)
    spread = max(every[:, 1].std(), 1.0)
    return [(s - (every[0, 0], every[:, 1].mean())) / spread * 0.6 for s in strokes]


def write_joined(person, text, rng):
    """`text` in small letters as this person might write it: strokes with
    the baseline at 0, dots and crossbars last."""
    plain = "".join(ACCENTS.get(c, c) for c in text)
    strokes, late, x, i = [], [], 0.0, 0
    last = None
    # Whether pieces are joined where they need not be follows the person.
    while i < len(plain):
        longest = rng.choice((1, 2, 2, 3, 3, 4, 5))
        piece = next(plain[i : i + n] for n in range(longest, 0, -1) if plain[i : i + n] in person.pieces)
        w, start = rng.choice(person.pieces[piece])
        letters = person.words[w].letters[start : start + len(piece)]
        size, sink = math.exp(rng.gauss(0, 0.05)), rng.gauss(0, 0.05)
        first = letters[0]
        if last is None:
            shift = -first.left * size
        else:
            gaps = [g for g in (last.gap, person.words[w].letters[start - 1].gap if start else None) if g is not None]
            shift = x + (rng.choice(gaps) if gaps else rng.uniform(0, 0.5)) * size - first.left * size

        def moved(points):
            return points * size + (shift, sink)

        for k, letter in enumerate(letters):
            ink = [moved(s) for s in letter.strokes]
            joined = False
            if k and letter.before is not None:
                way, joined = moved(letter.before)[1:-1], True
            elif k == 0 and last is not None and last.after is not None and letter.before is not None and strokes:
                # Halfway along each one's own line.
                way, joined = moved(letter.before)[1:-1], True
                way = way[len(way) // 2 :]
            elif k == 0 and last is None and letter.before is not None and rng.random() < 0.3:
                ink[0] = np.concatenate([moved(letter.before)[len(letter.before) // 2 : -1], ink[0]])
            if joined:
                between = straight(strokes[-1][-1], way[0] if len(way) else ink[0][0])
                strokes[-1] = np.concatenate([strokes[-1], between, way, ink[0]])
                ink = ink[1:]
            strokes += ink
            accent = text[i + k]
            if accent in ACCENTS:
                late.append(write_accent(accent, moved(np.concatenate(letter.strokes)), rng))
            elif rng.random() < 0.97:
                late += [moved(s) for s in letter.late]
        last = letters[-1]
        x = last.right * size + shift
        i += len(piece)
    if last.after is not None and rng.random() < 0.4:
        strokes[-1] = np.concatenate([strokes[-1], moved(last.after)[1 : 1 + len(last.after) // 2]])
    return strokes + late


def straight(a, b):
    n = int(np.hypot(*(b - a)) / 0.15)
    return a + (b - a) * (np.arange(1, n + 1) / (n + 1))[:, None] if n else np.zeros((0, 2))


def write_accent(accent, letter, rng):
    """These words have none, so a short line over the letter, or a wave."""
    middle, top = letter[:, 0].mean() + rng.gauss(0.05, 0.12), min(letter[:, 1].min(), -0.8)
    wide, high = rng.uniform(0.15, 0.45), rng.uniform(0.1, 0.4)
    at = np.linspace(-1, 1, 7)
    if accent == "ñ":
        line = np.stack([at * wide * 1.5, 0.12 * np.sin(at * math.pi)], 1)
    else:
        lean = rng.choice((-1, 1))
        line = np.stack([at * wide * lean, at * high], 1)
        if rng.random() < 0.3:
            line = line[::-1]
    return line + (middle, top - 0.15 - high - rng.uniform(0, 0.4))


def write_after(strokes, x, ink, rng):
    """Add `ink` to `strokes`, starting at `x`; where the next starts."""
    left = min(s[:, 0].min() for s in ink)
    strokes += [s + (x - left, 0) for s in ink]
    return max(s[:, 0].max() for s in strokes) + max(0.0, rng.gauss(0.25, 0.15))


def write_cursive(people, printed, text, rng, around=("", "")):
    """`text` joined up by one of `people`, with what they didn't write, such
    as capitals, from one of `printed`; or one of the words they did write,
    with `around` before and after it."""
    person = rng.choice(people)
    if text is None:
        text, word = rng.choice(person.whole)
        name = text.upper() if person.capitals else text
        letters, strokes, x = rng.choice(printed), [], 0.0
        for part in (*around[0], None, *around[1]):
            ink = [s.copy() for s in word] if part is None else letter_ink(letters, part, rng)[0]
            x = write_after(strokes, x, ink, rng)
        return bend(strokes, rng), [*around[0], *name, *around[1]]
    classes = [plain_class(c) for c in text]
    letters = rng.choice(printed)
    strokes, x = [], 0.0
    for small, part in itertools.groupby(range(len(text)), key=lambda i: classes[i].islower() and classes[i] in JOINED):
        part = [classes[i] for i in part]
        if small and not person.capitals:
            ink = [write_joined(person, "".join(part), rng)]
        else:
            ink = [letter_ink(letters, c, rng)[0] for c in part]
        for some in ink:
            x = write_after(strokes, x, some, rng)
    return bend(strokes, rng), classes
