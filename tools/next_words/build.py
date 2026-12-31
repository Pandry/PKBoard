#!/usr/bin/env python3
"""Build data/next.bin or data/next.it.bin: what often comes after one word,
after two, and at the start of a sentence.

Usage: tools/next_words/build.py DOWNLOADS LANGUAGE OUT [--test DIR]

DOWNLOADS is the folder fetch.sh filled, LANGUAGE is en or it. With --test, one
sentence in ten is kept out of the lists and goes to DIR, for measure/.

Only words of the keyboard's own list are used. Two kinds are left out, and
nothing is said about what comes after or across them:
  - Names: Tatoeba's sentences use "Tom" and "Mary" everywhere, and a name is
    rarely the one you mean. A word counts as one if it has a capital in at
    least 80% of its uses after the start of a sentence, or in the keyboard's
    list. "I", days, months and languages are kept.
  - Words that nobody should be offered unasked: unwanted.LANGUAGE.txt.
Whole sentences about being a chat assistant are left out too.

The file, with every number little-endian (src/next_lists.rs reads it):
  "PKBoard next words 1\\n", u32 words, u32 contexts, u32 entries
  the words, a newline after each; the number of one is its place
  each context, sorted: u16 word before the last or NONE, u16 last word (START
    for the start of a sentence), u8 how many entries
  the entries of each context, best first: u16 word, u8 how unlikely it is
    there: -16 ln(its share)
"""

import argparse
import bz2
import collections
import gzip
import json
import math
import random
import re
import struct
import sys
import zlib
from pathlib import Path

START, NONE = 0xFFFF, 0xFFFE
# Words kept after one word, and after two.
AFTER_ONE, AFTER_TWO = 50, 5
# How often what comes after one word, and after two, must have been seen.
SEEN = {"en": (3, 5), "it": (3, 3)}
PROPER_SHARE = 0.8
TEST_SENTENCES = 6000
DAYS = "monday tuesday wednesday thursday friday saturday sunday"
MONTHS = "january february march april may june july august september october november december"
LANGUAGES = (
    "english spanish french german italian portuguese dutch russian polish ukrainian czech greek "
    "swedish norwegian danish finnish icelandic hungarian romanian bulgarian serbian croatian "
    "turkish arabic hebrew persian hindi urdu bengali punjabi tamil chinese mandarin cantonese "
    "japanese korean vietnamese thai indonesian malay tagalog swahili latin esperanto"
)
KEEP_CAPITALIZED = {"i", "i'm", "i'll", "i've", "i'd", *DAYS.split(), *MONTHS.split(), *LANGUAGES.split()}
CHATBOT = re.compile(
    r"\b(as an? (ai|artificial|language|virtual|chat)|(ai|language|virtual|open|chat) ?(model|assistant)s?|chat ?(bot|gpt)s?|gpt|openai|"
    r"prompts?|assistant|my (training|knowledge cutoff)|i (was|am|'m) (trained|programmed|designed)|laion)\b",
    re.I,
)

here = Path(__file__).resolve().parent
arguments = argparse.ArgumentParser(usage=__doc__.split("\n")[3].removeprefix("Usage: "))
arguments.add_argument("downloads", type=Path)
arguments.add_argument("language", choices=SEEN)
arguments.add_argument("out", type=Path)
arguments.add_argument("--test", type=Path)
options = arguments.parse_args()
language, downloads = options.language, options.downloads
english = language == "en"

# The keyboard's words by their lowercase, and which of them join the next.
forms, joining = {}, set()
for line in open(here / "../../data" / ("words.txt" if english else f"words.{language}.txt"), encoding="utf-8"):
    form = line.split(" ")[0]
    if form.endswith("*"):
        joining.add(form[:-1].lower())
    else:
        forms.setdefault(form.lower(), form)
# Words, and pairs of them.
unwanted = set()
for line in open(here / f"unwanted.{language}.txt", encoding="utf-8"):
    unwanted.update(tuple(part.split()) for part in line.split("#")[0].split(",") if part.strip())
assert all(len(words) < 3 for words in unwanted)

# Not after a digit: "5th" is not the word "th".
token = re.compile(r"(?<![0-9A-Za-z])[A-Za-z]+(?:'[A-Za-z]+)?" if english else r"(?<!\w)[^\W\d_]+'?")
clause_break = re.compile(r"[.,;:!?\"()\[\]{}…—–]| - ")


def tatoeba(name):
    with bz2.open(downloads / name, "rt", encoding="utf-8") as f:
        for line in f:
            fields = line.rstrip("\n").split("\t")
            if len(fields) >= 3:
                yield fields[2]


def chats(roles):
    with gzip.open(downloads / "oasst1.jsonl.gz", "rt", encoding="utf-8") as f:
        for line in f:
            message = json.loads(line)
            # Not code, nor what its reviewers turned down.
            if message["lang"] == "en" and message["role"] in roles and "```" not in message["text"]:
                for sentence in re.split(r"\n+|(?<=[.!?])\s+", message["text"]):
                    if sentence.strip() and not CHATBOT.search(sentence):
                        yield sentence.strip()


def voice(name):
    with open(downloads / name, encoding="utf-8") as f:
        yield from (line.strip() for line in f)


def sources():
    if english:
        yield from tatoeba("eng_sentences.tsv.bz2")
        yield from voice("cv.en.txt")
        yield from chats(("prompter", "assistant"))
    else:
        yield from tatoeba("ita_sentences.tsv.bz2")


def held_out(text):
    """By a checksum of the words, so copies that differ only in punctuation
    or case are on the same side."""
    return zlib.crc32(" ".join(re.findall(r"\w+", text.lower())).encode()) % 10 == 0


def clauses(sentence):
    """The words of each clause in lowercase, and whether they had a capital."""
    for clause in clause_break.split(sentence.replace("’", "'")):
        words = []
        for written in token.findall(clause):
            lower = written.lower()
            if lower not in forms and lower not in joining:
                # A closing quote is not part of the word, unlike in "po'".
                lower = lower.rstrip("'")
            words.append((lower, written[0].isupper()))
        if words:
            yield words


def write_tests(folder):
    folder.mkdir(parents=True, exist_ok=True)
    tests = {"tatoeba": tatoeba("eng_sentences.tsv.bz2" if english else "ita_sentences.tsv.bz2")}
    if english:
        tests["chat"] = chats(("prompter",))
    if (downloads / "massive.tar.gz").exists():
        tests["requests"] = requests()
    for name, sentences in tests.items():
        lines = sorted({s for s in sentences if name == "requests" or held_out(s)})
        random.Random(1).shuffle(lines)
        with open(folder / f"{language}.{name}.txt", "w", encoding="utf-8") as f:
            for sentence in lines[:TEST_SENTENCES]:
                # "l'" and what it joins are one word here, as they are typed.
                parts = ["".join(word if word in joining else word + " " for word, _ in clause) for clause in clauses(sentence)]
                f.write(",".join(part.strip() for part in parts) + "\n")


def requests():
    """To a voice assistant. No list is made from these."""
    import tarfile

    with tarfile.open(downloads / "massive.tar.gz") as tar:
        for line in tar.extractfile(f"1.1/data/{'en-US' if english else 'it-IT'}.jsonl"):
            row = json.loads(line)
            if row["partition"] == "test":
                yield row["utt"]


names = {word: number for number, word in enumerate(sorted(forms))}
uses, capitals = collections.Counter(), collections.Counter()
sentences = []
for sentence in sources():
    if options.test and held_out(sentence):
        continue
    found = []
    for first, clause in enumerate(clauses(sentence)):
        for place, (word, capital) in enumerate(clause):
            if (first, place) != (0, 0):
                uses[word] += 1
                capitals[word] += capital
        found.append([names.get(word, -1) for word, _ in clause])
    sentences.append(found)
if options.test:
    write_tests(options.test)


def proper(word):
    if word in KEEP_CAPITALIZED:
        return False
    return forms[word][0].isupper() or (uses[word] > 0 and capitals[word] / uses[word] >= PROPER_SHARE)


left_out = {names[word] for word in forms if proper(word) or (word,) in unwanted}
pairs_left_out = {tuple(names.get(word) for word in pair) for pair in unwanted if len(pair) == 2}
counts = collections.defaultdict(collections.Counter)
for found in sentences:
    for first, clause in enumerate(found):
        line = [START if first == 0 else -1, *(-1 if word in left_out else word for word in clause)]
        for i, pair in enumerate(zip(line, line[1:])):
            if pair in pairs_left_out:
                line[i] = line[i + 1] = -1
        for a, b, c in zip([-1, *line], line, line[1:]):
            if b >= 0 and c >= 0:
                counts[NONE, b][c] += 1
                if a >= 0:
                    counts[a, b][c] += 1

lists = {}
for context, following in counts.items():
    keep, seen = (AFTER_ONE, SEEN[language][0]) if context[0] == NONE else (AFTER_TWO, SEEN[language][1])
    total = sum(following.values())
    best = sorted((-n, word) for word, n in following.items() if n >= seen)[:keep]
    if best:
        lists[context] = [(word, min(255, round(-16 * math.log(-n / total)))) for n, word in best]

# Number only the words that are in some list.
used = sorted({word for context in lists for word in context if word < NONE} | {word for best in lists.values() for word, _ in best})
place = {word: number for number, word in enumerate(used)} | {START: START, NONE: NONE}
spelled = sorted(forms)
lists = sorted(((place[a], place[b]), best) for (a, b), best in lists.items())
entries = [(place[word], cost) for _, best in lists for word, cost in best]
with open(options.out, "wb") as out:
    out.write(b"PKBoard next words 1\n" + struct.pack("<III", len(used), len(lists), len(entries)))
    out.write("".join(forms[spelled[word]] + "\n" for word in used).encode())
    for (a, b), best in lists:
        out.write(struct.pack("<HHB", a, b, len(best)))
    for entry in entries:
        out.write(struct.pack("<HB", *entry))

dropped = sorted((word for word in forms if proper(word)), key=lambda word: -uses[word])
print(f"{len(sentences)} sentences, {len(used)} words, {len(lists)} contexts, {len(entries)} entries", file=sys.stderr)
print(f"left out {len(dropped)} names, most used: {' '.join(dropped[:25])}", file=sys.stderr)
