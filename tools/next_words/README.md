# The lists of next words

`data/next.bin` (English) and `data/next.it.bin` (Italian) say what often comes after one word, after two, and at the start of a sentence. This folder has everything to make them again:

```sh
tools/next_words/fetch.sh DOWNLOADS                                # 100 MB
python3 -I tools/next_words/build.py DOWNLOADS en data/next.bin
python3 -I tools/next_words/build.py DOWNLOADS it data/next.it.bin
tools/next_words/show.py data/next.bin | grep '^thank you >'       # to read them
```

It needs Python 3 and nothing else, and takes about a minute. The same downloads give the same files, byte for byte. `SHA256SUMS` has the checksums of the ones used; `fetch.sh` fails on others. Tatoeba's export changes every week, so later you need the ones that were kept in the archive of this work, `next-words-archive/` (not in git, because it is large). With newer ones the lists come out a little different.

Rebuild the lists when `data/words.txt` or `data/words.it.txt` changes: they only have words of those. An old list still works with a new word list, without the words that are gone.

## The text

| Source | License | Used for |
|---|---|---|
| [Tatoeba](https://tatoeba.org/en/downloads) | CC BY 2.0 FR | English and Italian |
| [OASST1](https://huggingface.co/datasets/OpenAssistant/oasst1), chats with an assistant | Apache 2.0 | English |
| [Common Voice](https://github.com/common-voice/common-voice/tree/main/server/data/en), its English sentences | CC0 | English |
| [MASSIVE](https://github.com/alexa/massive), requests to a voice assistant | CC BY 4.0 | Measuring only |

Common Voice's Italian sentences have no license file of their own there, and did not help. The licenses were last read on 30 December 2026. If the sources change, change `data/LICENSES`, the credits in `README.md`, `src/tray.rs` and `docs/index.html`, and the files in `packaging/`.

## What is kept

- After one word, the 50 likeliest words seen there at least three times; the same for the start of a sentence.
- After two words, five, seen at least five times in English and three in Italian.

The keyboard looks for the last two words first. A word it only finds after the last one counts 0.4 as much.

## What is left out

`build.py` never writes these, so the filter runs with every rebuild, and nothing is said about what comes after them either:

- **Names:** words with a capital in the word list, or in at least 80% of their uses inside a sentence. Days, months, languages and "I" stay. Names that are also words, such as "Rose", can't be told apart by this and stay as words.
- **Unwanted words:** `unwanted.en.txt` and `unwanted.it.txt`: sex, swearing and insults, groups of people that sentences often insult, violence, and drugs. Two words there are left out only together, such as "beat his", which was followed by "wife". They were collected by reading the lists. Slurs aren't in the word lists to begin with. All of these can still be typed and swiped, and are learned if you use them.
- **Leftovers of chats:** sentences in OASST1 about being an assistant or a language model, and messages with code.

`cargo test` fails if a shipped list has a word or a pair from the `unwanted` files, or a slur. After a rebuild, read what is new: `show.py` prints one context a line.

## Measuring

`measure/` writes test sentences with the keyboard's own code (`src/vocabulary.rs` and what it uses) and counts how often the strip and the swipes are right:

```sh
python3 -I tools/next_words/build.py DOWNLOADS en EN.bin --test TEST  # leaves out one sentence in ten
python3 -I tools/next_words/build.py DOWNLOADS it IT.bin --test TEST
cargo run --release --manifest-path tools/next_words/measure/Cargo.toml -- TEST EN.bin IT.bin
```

Before is the code and the lists of one to five words after each word that they replaced, made from the same sentences.

| | | In 3 | In 5 | Keys | Swipes |
|---|---|---|---|---|---|
| English | Tatoeba | 22.3 → 31.0 | 27.4 → 37.0 | 47.6 → 53.0 | 89.9 → 91.3 |
| English | requests | 16.3 → 22.6 | 22.3 → 27.3 | 45.2 → 48.7 | 88.9 → 90.4 |
| English | chats | 18.7 → 27.2 | 22.9 → 31.9 | 45.2 → 50.2 | 89.8 → 91.7 |
| English | own phrases, learned | 72.3 → 76.2 | 74.3 → 77.8 | 71.1 → 71.0 | 98.3 → 98.1 |
| English | other text, while learning | 22.7 → 27.6 | 29.4 → 34.8 | 51.0 → 54.5 | 91.3 → 92.3 |
| Italian | Tatoeba | 21.8 → 30.3 | 26.3 → 36.0 | 46.6 → 53.1 | 87.8 → 90.3 |
| Italian | requests | 15.1 → 18.5 | 18.9 → 22.4 | 42.4 → 45.4 | 89.0 → 90.1 |
| Italian | own phrases, learned | 71.3 → 77.3 | 73.9 → 79.2 | 74.7 → 75.3 | 97.7 → 97.5 |
| Italian | other text, while learning | 21.5 → 26.3 | 26.7 → 32.2 | 48.8 → 53.2 | 89.7 → 90.7 |
| Both on, a sentence of each in turn | Tatoeba | 21.7 → 29.4 | 26.4 → 35.1 | 46.0 → 52.0 | 87.7 → 89.2 |
| Both on, a sentence of each in turn | requests | 15.5 → 20.4 | 20.1 → 24.5 | 42.8 → 46.1 | 88.1 → 88.9 |
| Both on, a sentence of each in turn | own phrases, learned | 77.1 → 79.4 | 78.4 → 81.4 | 74.7 → 74.6 | 97.7 → 97.5 |
| Both on, a sentence of each in turn | other text, while learning | 21.0 → 24.9 | 26.6 → 31.3 | 47.5 → 51.8 | 87.9 → 89.8 |

Percentages, before → now. "Own phrases" is a made-up user: three sentences in ten are one of 40 phrases, a few of them very often; the second half counts, once words, pairs and phrases were learned.

"In 3" and "in 5" are how often the word was among the first three, or all five, suggestions before its first letter. "Keys" is how many keys the strip saves. "Swipes" is how many swipes came out right, one word in five. Tatoeba has many sentences that differ in one word, so its test is too kind; the requests share almost nothing with the text of the lists: 53 of the 2616 English ones are in it, and 32 of the 2526 Italian ones.

The study that chose this, with other sizes, sources and ways to rank, is in the archive too.
