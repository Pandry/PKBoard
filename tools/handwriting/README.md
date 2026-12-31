# The network that reads handwriting

Everything needed to make `data/handwriting.bin` again, from the downloads to
the figures, and to try something better.

## Rebuild it

```sh
tools/handwriting/rebuild.sh ~/handwriting            # all of it, about 2 hours
tools/handwriting/rebuild.sh ~/handwriting --quick    # about 4 minutes: proves that each step works
```

It needs Linux, Python 3.11 with `venv` (or `uv`), what the keyboard itself needs to
build, and 1 GB of disk. It makes a Python environment with the exact versions
of `requirements.txt`, downloads, trains, writes the sets to measure with, and
measures. Nothing goes into the repository: its last lines say what to copy.

| Step | Script | What it does |
| --- | --- | --- |
| 1 | `fetch.py` | Downloads what `sources.json` lists, and refuses a file with another SHA-256 |
| 2 | `train.py` | Makes training words as it goes, and trains. `--resume` goes on from `checkpoint.pt`. Then 10,000 more steps, at a lower rate |
| 3 | `samples.py` | Writes the sets to measure with |
| 4 | `measure.py` | Has the program's own code read them |

`printed.py` puts words together from separate letters, `joined.py` from pieces
of joined-up words, `screen.py` varies them, `picture.py` draws them,
`alphabet.py` says what is written, and `network.py` has the network and writes
its file. `splits.json` says who is for what. `choose.py` tries values for the
constants in `src/handwriting/`, `personal.py` how much a network gains from one
person's words, `compare_heights.py` ways to measure letters, and `fixtures.py`
writes the files in `tests/`.

The shipped file is that of 40,000 steps with few signs next to words (as the
scripts were in commit 03f6893: 1 hour 45 minutes, 48 words a step, seed 1, 16
threads), and then 10,000 with 30% of the words in punctuation (`--start
weights.pt --rate 1e-3 --seed 2 --threads 18 --workers 6`: 25 minutes), on an AMD Ryzen AI Max+ 395 that others used
too. `rebuild.sh` has the punctuation in both; that whole run wasn't tried. From a
fresh clone, fresh downloads and a fresh Python environment, the
same settings gave the same weights there, bit for bit, for the first 10,000
steps, which is as far as that was tried. That is not promised for another
processor or another number of threads or workers, nor after `--resume`, which
goes on with other words: expect the figures below within a point or two
instead.

## The data

| | Who | What | For |
| --- | --- | --- | --- |
| [UJI Pen Characters 2](https://doi.org/10.24432/C5FG8S), F. Prat, M. Castro, D. Llorens, A. Marzal, J. Vilar | 60 people | Separate letters, digits, signs | 40 to train, 6 to choose settings with, 14 to measure |
| [PluColl v0.0](https://doi.org/10.5281/zenodo.7894283), L. Schomaker | 43 people | The same 210 words, up to 5 times each, in their usual hand, with every letter marked | 31, 6 and 6 |
| [Unipen-ICROW-03](https://doi.org/10.5281/zenodo.7631142), L. Schomaker | 18 people used here | English and Italian words | Only to measure a finished network |

Licences, as read on 30 December 2026:

- **UJI**: its [page](https://archive.ics.uci.edu/dataset/177/uji+pen+characters+version+2)
  says "Creative Commons Attribution 4.0 International (CC BY 4.0)".
- **PluColl**: its [page](https://zenodo.org/records/7894283) says "Creative
  Commons Attribution 4.0 International" under Rights, for the version "v0.0
  uncleaned", and lists `Plucoll-hwr-lbl.tgz`, the file used here. There are no
  other terms in it.
- **ICROW**: its page says the same, but the notice inside says "THE DATA SHALL
  NOT BE USED TO TRAIN OR HEURISTICALLY IMPROVE SYSTEMS FOR HANDWRITING
  RECOGNITION". So don't train on it, choose anything with it, or look at what
  goes wrong there. `fetch.py --benchmark` gets it, and `samples.py --benchmark`
  and `measure.py ... '*-benchmark'` use it.

Looked at and not used, for their terms: IAM-OnDB, BRUSH, RIMES, CVL, CROHME
and IAMonDo (not for commercial use), the UNIPEN training set `train_r01_v07`
(research only), IBM-UB (no licence given), and the derendered ink of InkSight
(made from some of those).

No raw data is in the repository. `tests/ink.txt`, `tests/unclear.txt` and
`tests/pictures.txt` have a few words made from the first two.

## Files

**Samples** are text: a line `word` with what it says, which may be several
words, then a line for each stroke, in the order written: `x,y x,y x,y`, y down,
in any size.

```
word the
0,20 31,18
12,0 10,44 19,49
```

To measure with your own, put such a file into the folder `sets` as
`real-mine.txt`, and run `measure.py FOLDER/sets real-mine`. To train with them,
have `Maker.one` in `train.py` pick one now and then: `samples.load` reads them,
and `render` and the classes of the text are all it must return. Never put
anybody's own writing into the repository.

**`handwriting.bin`** has the layers one after the other. Each is four `u16`
(outputs, inputs, height, width), a scale and then a bias for each output
(`f32`), and the weights (`i8`, times their output's scale), all little-endian,
with the normalization worked in. How the layers follow each other is in
`src/handwriting/network.rs`.

## The network

A word is drawn 40 pixels high, in five layers: where the pen went, and how far
right, left, down and up it moved there. Four layers of 32, 64, 96 and 192
channels look at the picture, and four more along the line, further and further
apart. The last one says, for every second column, which of 88 characters is
there, or none. It has 1.1 million weights. The program finds the dictionary
words that explain that best (`decode.rs`), and which gaps are spaces
(`gaps.rs` and `phrase.rs`).

Punctuation is read with the word it stands at, never by its place alone: the
network sees where on the line it is. For each sign that may end a word
(`marks.rs`), how likely the rest of the ink is that sign and nothing else is
worked out once from the end, so each dictionary word is compared with and
without it at no cost. What it takes to be read is `ANY` and the numbers there.
`ANY` was tried at 0, 1, 1.5 and 3 with the sets to choose settings with: 3 reads
9 more of 100 signs than 1 in joined-up phrases, but invents 4 more per 100
words there. At 1.5 there were half as many again in phrases without any
punctuation as at 1, which was taken.

The last layer has 17 thousand of the weights, and what goes into it can be
worked out once for each sample: so it can be trained on one person's writing
in seconds.

Training words are made while it trains: 40% from separate letters, 20% are
PluColl's as they were written, and 40% are put together from pieces of those,
joined as they were there. All are bent, slanted, sized and shaken at random.
PluColl has no capitals and no accents: capitals come from UJI, and a short line
or a wave is drawn over the letter for accents. UJI has no `+`, `=` and `/`:
they are drawn with the strokes of each person's `-`. There are no spaces in it.

## Figures

By the program itself, with its dictionaries, on people the network was not
trained on. "First" is that the right word is typed, "offered" that it is, or is
one tap away in the strip. With one language in use; with both, all are up to about
3 points lower. Upper and lower case count as the same for real words.

**Words as people wrote them**, all that count here being in the dictionary:

| | Words | First | Offered | First network |
| --- | --- | --- | --- | --- |
| PluColl, English, joined up | 2413 | 91% | 96% | 20%, 33% |
| PluColl, partly joined | 1080 | 87% | 94% | 26%, 39% |
| PluColl, print | 1203 | 86% | 92% | 44%, 57% |
| PluColl, the 21 words it was not trained on | 464 | 88% | 95% | 21%, 37% |
| ICROW, English, joined up | 1073 | 81% | 92% | 40%, 60% |
| ICROW, English, partly joined | 681 | 76% | 91% | 36%, 57% |
| ICROW, English, print | 274 | 84% | 97% | 60%, 83% |
| ICROW, Italian, joined up | 376 | 90% | 99% | 31%, 56% |
| ICROW, Italian, partly joined | 307 | 60% | 80% | 14%, 33% |
| ICROW, Italian, print | 109 | 58% | 77% | 24%, 47% |

ICROW is the harder test and the fairer one: other people, words and tablets.
There are only four Italians in it, though. Joined up means that at most a fifth
of the places between letters have the pen lifted.

Words that are not in the dictionary, such as names, are read letter by letter:
28% of PluColl's are right and 48% offered, 16% and 46% of ICROW's English ones,
4% and 27% of its Italian ones.

**Words put together** from the letters or pieces of people it was not trained
on. These flatter: compare them with each other, not with real writing.

| | First | Offered | First network |
| --- | --- | --- | --- |
| Print, English | 95% | 99% | 91%, 96% |
| Print, Italian | 97% | 99% | 92%, 96% |
| Joined up, English | 77% | 88% | |
| Joined up, Italian | 76% | 86% | |
| Numbers | 96% | 96% | |
| A letter on its own | 57% | 89% | |

| Two to six words in a row | Words right | As many words as written | All right | After one tap |
| --- | --- | --- | --- | --- |
| Print, English | 96% | 96% | 89% | 94% |
| Print, Italian | 96% | 97% | 87% | 94% |
| Joined up, English | 73% | 74% | 45% | 54% |
| Joined up, Italian | 77% | 80% | 48% | 59% |
| With a number among them, English | 83% | 81% | 58% | 68% |
| With a number among them, Italian | 87% | 87% | 65% | 74% |

`samples.py` puts words in a row that the lists of next words in `data/` have in
a row, so new samples differ from those measured here, which are in the archive
and were made from older lists.

Half of those with a number are print, half joined up. The number itself is right
in 83% to 91% of the print ones, 94% if it is alone.

| With punctuation, about 40 signs per 100 words | Signs right | Signs nobody wrote, per 100 words | Words right | All right | After one tap |
| --- | --- | --- | --- | --- | --- |
| Print, English | 79% | 2.8 | 95% | 58% | 78% |
| Print, Italian | 82% | 3.1 | 95% | 60% | 80% |
| Joined up, English | 56% | 7.8 | 73% | 19% | 36% |
| Joined up, Italian | 59% | 8.2 | 73% | 20% | 35% |

A sign read as another one counts as one nobody wrote. In phrases without any, at
most 0.2 are read per 100 words of print, and 1.1 (English) and 0.8 (Italian)
joined up. In print by hand, PluColl's, it is 1.2 per 100 words that the
dictionary has. Most signs missed in joined-up writing are in lines cut into the
wrong words.

| All right, with numbers | Print | Joined up |
| --- | --- | --- |
| One to three words and a number with a sign after it, "at 5." | 69% | 35% |
| Prices, "$20" | 83% | 79% |
| Sums of one digit, "3+5=8" | 84% | 82% |
| Percentages | 82% | 83% |
| Times, "12:30" | 68% | 74% |
| Decimals, "3.50" | 70% | 58% |

A single stroke on its own that is small next to the last words (`phrase.rs`) is
a comma rather than an "l", and the strip always has a comma and a full stop for
it. Of signs and letters on their own (`lone`), 62% are right and 83% offered. A
letter is often read in the wrong case, or an "o" as a zero.

A dot well below the line (`STRAY`) is taken for the hand. For two seconds after
a word was typed, a dot over it, or a bar through it, is taken for one of its
own that came late (`late.rs`). Tried with the last strokes of words and phrases
to choose settings with, that is so for 87% of the real dots and bars, and
wrongly for 2% of the full stops after joined-up phrases and 7% after print.

**Time** on that computer: a word takes about 35 ms and a phrase 0.1 to 0.15 s,
with 14 of its cores. With 4 of them a phrase takes about 0.2 s, but the slowest
of 1200 joined-up ones took 2.4 s, and a slow laptop will need longer. The
program reads in the background, so only the words come later.

**One person's words**, `personal.py`: the last layer trained on 10, 25 or 50
words of a person, measured on that person's other 160 words. Its settings were
chosen with the 6 people for that, these are the other 6. This was the network
before it learned punctuation:

| In the dictionary, first | Before | 10 | 25 | 50 |
| --- | --- | --- | --- | --- |
| Average | 90.0% | 90.6% | 90.8% | 91.6% |
| Most changed for the worse | | -1.9 | -2.4 | -0.5 |
| Who got worse, of 6 | | 1 | 2 | 1 |
| **Not in it, first**: average | 24.4% | 27.4% | 27.4% | 29.2% |

Of the 6 to choose with, the one read worst gained most: 10 points with 50
words.

## What was tried

- The first network (0.4 MB) was trained only on UJI's separate letters, put
  together into words. It read 91% of such words right, but 20% of PluColl's
  joined-up ones, and only 44% of its print: words from separate letters flatter.
- The height of a small letter, which gaps are measured in: twice the standard
  deviation of the ink is 2.7 times as much for some words as for others, the
  height of the middle half of the ink 2.0 times.
- Wide gaps inside a word are common: in words written by hand, one in a hundred
  is wider than 1.5 small letters. That is why gaps are weighed with the
  dictionaries, and why the strip offers to join or split words.
- Letters and digits in one word ("then10") as a sign of a missing space: making
  such words up to 25 less likely as a logarithm changed one phrase in 800.
- Looking for a space only by the gap's width loses against also comparing it
  with the other gaps of the line, but only a little of that is good (`OWN`).

## Ideas

- More people who join up their letters, above all Italians: Italian school
  cursive has other letter forms, and there is none in the training data.
- Real capitals and accents inside joined-up words, and real sentences: the
  spaces measured here are made up, as no usable collection has any.
- Equations are read by their likeliest characters, and 58% of the made-up ones
  are right: 4 is often taken for <, for one. Knowing what an equation looks
  like should help.
- Script fonts under free licences (Playwrite, Hershey) for more letter forms.
- Fractions, roots and powers need another program: one that finds how signs are
  placed around each other, and data to train that with.
