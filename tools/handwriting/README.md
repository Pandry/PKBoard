# The network that reads handwriting

Everything needed to make `data/handwriting.bin` again, from the downloads to
the figures, and to try something better.

## Rebuild it

```sh
tools/handwriting/rebuild.sh ~/handwriting            # all of it, about 10 hours
tools/handwriting/rebuild.sh ~/handwriting --quick    # about 10 minutes: proves that each step works
```

It needs Linux, Python 3.11 with `venv` (or `uv`), what the keyboard itself needs to
build, and 1 GB of disk. It makes a Python environment with the exact versions
of `requirements.txt`, downloads, trains, writes the sets to measure with, and
measures. Nothing goes into the repository: its last lines say what to copy.
`others.py FOLDER` then makes `data/handwriting-others.bin` again, the same bit for
bit. A new network needs no more than that for the practice: the program sees that
the network changed, and learns from the lines somebody wrote once more.

| Step | Script | What it does |
| --- | --- | --- |
| 1 | `fetch.py` | Downloads what `sources.json` lists, and refuses a file with another SHA-256 |
| 2 | `train.py` | Makes training words as it goes, and trains. `--resume` goes on from `checkpoint.pt`. Then 10,000 more steps at a lower rate, 14,000 with lines of one to five words, 12,000 with more words as somebody wrote them, and 10,000 with hyphens and characters with spaces between them. `mix.py` puts the last two results together |
| 3 | `samples.py` | Writes the sets to measure with |
| 4 | `measure.py` | Has the program's own code read them |

`printed.py` puts words together from separate letters, `joined.py` from pieces
of joined-up words, `lines.py` puts words in a row, `screen.py` varies them,
`picture.py` draws them, `alphabet.py` says what is written, and `network.py` has
the network and writes its file. `splits.json` says who is for what. `choose.py`
tries values for the constants in `src/handwriting/`, `personal.py` how much the
program gains from one person's practice, `others.py` writes
`data/handwriting-others.bin`, `compare_heights.py` ways to measure
letters, `baselines.py` how much people's lines slope and bend, `real_use.py`
what sloping, bent, leaning, small or hurried writing costs, and `fixtures.py`
writes the files in `tests/`.

The shipped file was trained in five runs, on an AMD Ryzen AI Max+ 395 that
others used too:

| | Steps | With | Scripts as in |
| --- | --- | --- | --- |
| 1 | 40,000 | single words with few signs next to them: 48 words a step, seed 1, 16 threads | commit 03f6893 |
| 2 | 10,000 | 30% of the words in punctuation: `--start weights.pt --rate 1e-3 --seed 2 --threads 18 --workers 6` | commit fced717 |
| 3 | 14,000 | lines of one to five words: `--batch 32 --rate 1.5e-3 --seed 3 --threads 14 --workers 4` | `run-3/scripts` |
| 4 | 12,000 | half of the joined-up words as somebody wrote them, not 30%: `--batch 32 --rate 8e-4 --seed 4 --whole 0.5`, the same threads | `run-4/scripts` |
| 5 | 10,000 | hyphens, dashes, and letters, numbers and lists with spaces: `--batch 32 --rate 7e-4 --seed 5 --whole 0.5`, the same threads | now |

The folders named there are in `model-4` of the archive, which has the weights,
logs and settings of the last three runs too. Until the fifth, a line with
nothing tall in it was drawn far smaller than others (`picture.py`), and what is
written had no hyphens but in nonsense (`alphabet.py`). `--whole` was still a
constant of 0.3 in the third.

What is shipped has 0.7 of the weights of the fifth run and 0.3 of the fourth's,
by `mix.py`: the fifth alone reads hyphens best (83% of printed phrases with one
all right, on people to choose settings with, against 81% mixed and 65% before),
but had forgotten a little about long numbers and equations.

The first took 1 hour 45 minutes, the second 25 minutes, the third 4 hours with
other work going on, the fourth 1 hour 35, and the last 1 hour 35 too.
`rebuild.sh` does the same five, with the scripts of now in all of them; that
whole run was tried only with `--quick`. From a fresh clone, fresh downloads and
a fresh Python environment, the first run gave the same weights there, bit for
bit, for the first 10,000 steps, which is as far as that was tried. That is not
promised for another processor or another number of threads or workers, nor after
`--resume`, which goes on with other words: expect the figures below within a
point or two instead.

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

A line of words is first straightened (`straight.rs`): a slope and a slight bend
are fitted to the ink and taken out, writing that leans more than most is set
more upright, and curves are drawn through the points of a slow device. A line of
a few letters says little about itself, so the fit doubts any slope or bend that
is unusual. Very wide gaps are made narrower. What comes late or on its own is
compared with the line that was found (`late.rs`).

The line is drawn 40 pixels high, in five layers: where the pen went, and how far
right, left, down and up it moved there. Four layers of 32, 64, 96 and 192
channels look at the picture, and four more along the line, further and further
apart. The last one says, for every second column, which of 88 characters is
there, a space, or none. It has 1.1 million weights. Wherever a space is not out
of the question, the line may be cut. The program finds the dictionary words that
explain each stretch between two such places best (`decode.rs`), and the way
through the line whose words and spaces are likeliest together (`phrase.rs`). A
stretch that can't be better than the words it would be cut into is given up
early, which is what kept the slowest lines waiting before. Scribbles can be a
little like every word, so there is a limit to the work, well above what real
lines need (`WORK`, `ALL_WORK`).

Punctuation is read with the word it stands at, never by its place alone: the
network sees where on the line it is. For each sign that may end a word
(`marks.rs`), how likely the rest of the ink is that sign and nothing else is
worked out once from the end, so each dictionary word is compared with and
without it at no cost. What it takes to be read is `ANY` and the numbers there.
`ANY` was tried from 0 to 3 with the sets to choose settings with, and 1 was
taken; for the network that reads whole lines 1, 1.5 and 2. That one invents
fewer signs, so it has 1.5: about as many in phrases without any punctuation as
1 gave before. This and the numbers in `phrase.rs` were chosen with the network
of the third run, and kept for the last one.

Training words are made while it trains: 35% from separate letters, and the
others joined up. At the end half of those are PluColl's as they were written,
and half are put together from pieces of them, joined as they were there. All are
bent, slanted, sized and shaken at random. PluColl has no capitals and no
accents: capitals come from UJI, and a short line or a wave is drawn over the
letter for accents. UJI has no `+`, `=` and `/`: they are drawn with the strokes
of each person's `-`. There are no spaces in it.

## Figures

By the program itself, with its dictionaries, on people the network was not
trained on. "First" is that the right word is typed, "offered" that it is, or is
one tap away in the strip. With one language in use; with both, an earlier network was
up to about 3 points lower. Upper and lower case count as the same for real words.

**Words as people wrote them**, all that count here being in the dictionary:

| | Words | First | Offered | First network |
| --- | --- | --- | --- | --- |
| PluColl, English, joined up | 2413 | 94% | 98% | 20%, 33% |
| PluColl, partly joined | 1080 | 90% | 96% | 26%, 39% |
| PluColl, print | 1203 | 91% | 96% | 44%, 57% |
| PluColl, the 21 words it was not trained on | 464 | 91% | 97% | 21%, 37% |
| ICROW, English, joined up | 1073 | 82% | 93% | 40%, 60% |
| ICROW, English, partly joined | 681 | 78% | 90% | 36%, 57% |
| ICROW, English, print | 274 | 86% | 97% | 60%, 83% |
| ICROW, Italian, joined up | 376 | 93% | 98% | 31%, 56% |
| ICROW, Italian, partly joined | 307 | 59% | 80% | 14%, 33% |
| ICROW, Italian, print | 109 | 57% | 80% | 24%, 47% |

ICROW is the harder test and the fairer one: other people, words and tablets.
There are only four Italians in it, though. Joined up means that at most a fifth
of the places between letters have the pen lifted.

Words that are not in the dictionary, such as names, are read letter by letter:
33% of PluColl's are right and 53% offered, 18% and 52% of ICROW's English ones,
6% and 28% of its Italian ones.

**Words put together** from the letters or pieces of people it was not trained
on. These flatter: compare them with each other, not with real writing.

| | First | Offered | First network |
| --- | --- | --- | --- |
| Print, English | 95% | 99% | 91%, 96% |
| Print, Italian | 96% | 99% | 92%, 96% |
| Joined up, English | 82% | 93% | |
| Joined up, Italian | 79% | 91% | |
| Numbers | 96% | 97% | |
| A letter on its own | 56% | 84% | |

In a row, a line is right only with its spaces, and only if every word is. In
brackets, how it was when spaces were found by the gaps between strokes.

| Two to six words in a row | Words right | As many words as written | All right | After one tap |
| --- | --- | --- | --- | --- |
| Print, English | 98% (96%) | 97% (96%) | 91% (89%) | 96% (94%) |
| Print, Italian | 98% (96%) | 99% (97%) | 92% (87%) | 97% (94%) |
| Joined up, English | 87% (73%) | 96% (74%) | 64% (45%) | 78% (54%) |
| Joined up, Italian | 86% (77%) | 93% (80%) | 62% (48%) | 75% (59%) |
| With a number among them, English | 91% (83%) | 94% (81%) | 67% (58%) | 78% (68%) |
| With a number among them, Italian | 91% (87%) | 94% (87%) | 71% (65%) | 81% (74%) |
| With a hyphen or a dash, print, English | 88% (64%) | 85% (24%) | 76% (20%) | 90% (38%) |
| The same, Italian | 90% (66%) | 85% (30%) | 78% (24%) | 92% (42%) |
| The same, joined up, English | 63% (49%) | 52% (10%) | 30% (2%) | 48% (10%) |
| The same, joined up, Italian | 68% (53%) | 57% (16%) | 32% (3%) | 54% (10%) |
| Characters with spaces between them, such as "1 2 3", "2 x 3" or "a) b)", print | 82% (24%) | 85% (22%) | 64% (13%) | 74% (23%) |

**Reading whole lines helped mostly with finding the words in them, and that was
measured only on made-up lines.** Their spaces come from the same generator as
those of the training (`lines.py`), so real lines may gain less. Single words of
people from another collection, ICROW, gained little over the network before:
English joined up went from 81% to 82%, partly joined from 76% to 78%, print from
84% to 86%, and Italian joined up from 90% to 93%, but Italian partly joined from
60% to 59% and print from 58% to 57%. PluColl's, by people the network never saw
but of the collection it learned from, went from 91% to 94% joined up and from 86%
to 91% in print.

The figures for hyphens aren't fully independent: the second time that the test
sets were read showed that a new rule for hyphens glued other words together, and
that was put right before the figures here were taken. Negative numbers ("-5")
were put right after them, with people to choose settings with only.

Single letters far apart are often taken together at the end, "a b cd" for
"a b c d": with gaps of 6 small letters more often than with 3. Wide gaps are
narrowed before the line is read, and for single letters no dictionary says that
there must be a space.

`samples.py` puts words in a row that the lists of next words in `data/` have in
a row, so new samples differ from those measured here, which are in the archive
and were made from older lists.

Half of those with a number are print, half joined up.

| With punctuation, about 40 signs per 100 words | Signs right | Signs nobody wrote, per 100 words | Words right | All right | After one tap |
| --- | --- | --- | --- | --- | --- |
| Print, English | 87% | 2.1 | 97% | 70% | 85% |
| Print, Italian | 89% | 2.0 | 97% | 73% | 87% |
| Joined up, English | 72% | 4.3 | 86% | 34% | 53% |
| Joined up, Italian | 71% | 5.6 | 84% | 34% | 52% |

A sign read as another one counts as one nobody wrote. In phrases without any, at
most 0.3 are read per 100 words of print, and 1.1 joined up. In print by hand,
PluColl's, it is 1.4 per 100 words that the dictionary has.

| All right, with numbers | Print | Joined up |
| --- | --- | --- |
| One to three words and a number with a sign after it, "at 5." | 73% | 40% |
| Prices, "$20" | 85% | 87% |
| Sums of one digit, "3+5=8" | 88% | 84% |
| Percentages | 80% | 88% |
| Times, "12:30" | 78% | 81% |
| Decimals, "3.50" | 69% | 68% |

All but the first are 47 to 119 samples each: the last three can be 10 points
off by chance.

A single stroke on its own that is small next to the last words (`alone.rs`) is
a comma rather than an "l", and the strip always has a comma and a full stop for
it. Of signs and letters on their own (`lone`), 68% are right and 85% offered. A
letter is often read in the wrong case, or an "o" as a zero.

A dot well below the line (`STRAY`) is taken for the hand. For two seconds after
a word was typed, a dot over it, or a bar through it, is taken for one of its
own that came late (`late.rs`). Tried with the last strokes of words and phrases
to choose settings with, that is so for 86% of the real dots and bars, and
wrongly for 3% of the full stops after joined-up phrases and 6% after print.

**Writing that isn't neat.** Nobody writes on a tablet as evenly as those rows of
words are. `real_use.py` changes them, with joined-up words of the same people:

| Words right, joined up | English | Italian |
| --- | --- | --- |
| Even, level, with usual gaps | 91% (80%) | 88% (82%) |
| Sloping, 10% | 90% (71%) | 88% (75%) |
| Bending: 0.8 small letters lower after twenty | 90% (71%) | 88% (75%) |
| Bending a lot: 2 lower after twenty | 83% (29%) | 82% (32%) |
| Leaning far to the right | 90% (55%) | 88% (60%) |
| Leaning to the left | 88% (75%) | 85% (77%) |
| Gaps as narrow as 0.9 small letters | 86% (50%) | 84% (61%) |
| Gaps as wide as 6 | 91% (85%) | 89% (85%) |
| Hurried, points far apart | 84% (73%) | 82% (75%) |
| Few points, from a slow device | 79% (68%) | 80% (68%) |
| Some of it all at once | 85% (60%) | 83% (64%) |

How much people's lines slope, bend and lean, and how wide their gaps are, was
guessed for this: no data that may be used has whole lines, and `baselines.py`
can only look at long words. So these figures say what the program copes with,
not how often it will be right for you. Of the 11 points that even lines gained in
English, about 4 come from reading words better (words alone went from 80% to 84%)
and 7 from finding where they end.

**Time** on that computer: a phrase takes about 80 ms with 4 of its cores, and the
slowest of 1200 joined-up ones took 0.9 s. When gaps were measured, those took
0.25 s and 3.1 s. Of 80 long scribbles, 2600 points in one stroke, the slowest
took 1.3 s; without `WORK` some took 7 s. A slow laptop will need longer. The
program reads in the background, so only the words come later.

### One person's writing

`personal.py` has each of the 6 people to measure with practise as the program
asks: lines of three words, and every fourth a number or an equation. The program
learns from the first 20 or 50, and then reads other things they wrote. In brackets,
where the average gain would lie in 95 of 100 other draws of people and samples.

| Right, on average | Before | 20 lines | 50 lines | Gain with 50 |
| --- | --- | --- | --- | --- |
| Words in the dictionary | 92.4% | 94.6% | 96.1% | +3.8 (1.6 to 6.8) |
| The same, or one tap away | 97.4% | 98.4% | 98.9% | +1.5 (0.1 to 3.2) |
| Words not in it, such as names | 30.7% | 38.0% | 46.0% | +15.4 (10.1 to 20.9) |
| Two to four of their words in a row | 76.0% | 79.0% | 82.0% | +6.0 (4.3 to 7.6) |
| Phrases put together from pieces, English | 88.6% | 88.7% | 88.0% | -0.6 (-2.8 to 1.7) |
| The same, Italian | 85.7% | 86.5% | 85.9% | +0.2 (-2.5 to 3.0) |
| Numbers and equations | 79.6% | 82.5% | 86.6% | +7.0 (1.1 to 13.5) |
| Printed phrases with punctuation | 83.9% | 84.9% | 85.6% | +1.7 (-0.1 to 4.1) |

The rows of words count how many words are right. There are two kinds, and they
disagree:

- **Their words in a row** are whole words as they wrote them, with the joins they
  make, but any words, one after the other by chance, a quarter of them not in the dictionary.
  All 6 gained, by 3 to 8 points.
- **Phrases put together from pieces** are words that go together, but each is made of
  pieces of several words, joined in ways the person never wrote. Those are what the
  practice can't teach. On average nothing changed, and one person lost
  6 points, in both languages.

Nobody wrote a real sentence, so what the gain is there isn't known.

The 6 people to choose settings with gained more: 10.0 points (5.9 to 14.9) for their
words in a row, 3 for phrases from pieces, 7.5 for words in the dictionary. What
follows was found with them.

- **Which weights**: a fifth of the lines is set aside. The right letters must be
  likelier there, no more of them wrong, and other people's lines hardly less likely.
  If all that was learned doesn't pass, 75% of the way from the old weights is
  tried, then 50%. Taking whichever does best on so few lines was no better: 10.7
  points for words in a row, against 11.3. With 50 lines everybody's passed in full
  among these 6.
- **Other people's lines** (`others.py`): 300 to learn with, not 120, so that less is
  forgotten. With 50 lines, phrases from pieces gained about 1 point more, and nobody's
  learning was refused any more.
- **How many lines it takes**: with 10, numbers and equations got 3 points worse, with
  15 one, and from 20 on they no longer got worse on average. Words got better with any. Setting a third aside
  instead of a fifth was no better with 20.
- **Somebody else's practice** makes it worse: 3 points for words, 4 for phrases.
  Hence the switch in the settings. The lines set aside can't notice: they are that
  other person's too.
- **Lines that say something else**, 1 in 10: lines far less likely than that person's
  others are left out. The gain is then 9.0 points for words in a row, not 10.0.
  Without that, words got worse than before the practice.
- **Time** for 50 lines, on the computer above: 11 seconds, 36 with only 4 of its
  cores, and 62 with 2. It uses half of them, at the lowest priority, and 90 to 200 MB
  of memory.

The people to measure with were read twice: here, with the finished program, and once
with an earlier version, which had 120 lines by others, took all of what was learned or
nothing, and began with 10 lines. Nothing was chosen by them. That earlier version, on
fewer samples:

| Earlier version | Before | 10 lines | 25 | 50 |
| --- | --- | --- | --- | --- |
| Words in the dictionary | 92.4% | 93.7% | 94.4% | 95.9% |
| The same, or one tap away | 97.4% | 98.0% | 98.0% | 99.2% |
| Words not in it, such as names | 30.7% | 35.8% | 40.1% | 45.6% |
| Phrases from pieces, English | 88.1% | 88.0% | 86.7% | 88.5% |
| The same, Italian | 83.8% | 85.7% | 82.4% | 85.1% |
| Numbers and equations | 80.6% | 81.1% | 82.8% | 85.3% |
| Printed phrases with punctuation | 81.7% | 82.4% | 82.8% | 83.1% |

With that version a second network, trained on fewer people, read 22 others: words in
the dictionary went from 90.6% to 95.8% with 50 lines, at worst 0.3 points down. It
never learned to find spaces, so it says nothing about rows of words.

What this doesn't show: these are few people, on old tablets, and none of them wrote
sentences. Capitals, digits and signs are another person's, as nobody wrote both. There
is no Italian school cursive among them. Nobody has practised on a real screen yet.

## What was tried

- The first network (0.4 MB) was trained only on UJI's separate letters, put
  together into words. It read 91% of such words right, but 20% of PluColl's
  joined-up ones, and only 44% of its print: words from separate letters flatter.
- The height of a small letter, which gaps are measured in: twice the standard
  deviation of the ink is 2.7 times as much for some words as for others, the
  height of the middle half of the ink 2.0 times.
- Wide gaps inside a word are common: in words written by hand, one in a hundred
  is wider than 1.5 small letters. So a gap alone can't say where a word ends.
  Now the network says how likely a space is wherever one may be, the
  dictionaries settle it, and the strip offers to join or split words.
- Letters and digits in one word ("then10") as a sign of a missing space: making
  such words up to 25 less likely as a logarithm changed one phrase in 800.
- Finding spaces by the width of the gaps, as the program did until the network
  read whole lines: joined-up words with gaps like those between letters were
  cut in the wrong places, and each one read without its neighbours.
- Lines made only of 70% put-together words, as in the third run: real words
  joined up were read 3 points worse than before, though phrases better. The
  fourth run, with half of them as they were written, brought that back.
- A space is taken a little more readily than the network says (`READILY`), as the
  dictionaries settle the rest. Between numbers and signs there is nothing to
  settle it with, so less so there (`READILY_IN_NUMBERS`): 2 instead of 0.5 split 2
  in 100 long numbers and brought 3 in 100 more of "1 2 3" and the like.
- A dash as rare as other signs on their own (`DASH` of -8 instead of 0, halfway
  through the fifth run): half as many joined-up phrases with a hyphen were
  right, and others no more often. With 0 instead of -2.5, one more in 200
  phrases without any was split at one.
- Reading a stretch of the line as one word however bad it is next to the words
  it can be cut into: no better, and the slowest phrases took more than twice as
  long. It is given up now when it is `WORSE` than them (`phrase.rs`).

## Ideas

- More people who join up their letters, above all Italians: Italian school
  cursive has other letter forms, and there is none in the training data.
- Real capitals and accents inside joined-up words, and real sentences: the
  spaces measured here are made up, as no usable collection has any.
- Equations are read by their likeliest characters, and 56% of the made-up ones
  are right: 4 is often taken for <, for one. Knowing what an equation looks
  like should help.
- Script fonts under free licences (Playwrite, Hershey) for more letter forms.
- Fractions, roots and powers need another program: one that finds how signs are
  placed around each other, and data to train that with.
