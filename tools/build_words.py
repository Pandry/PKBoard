#!/usr/bin/env python3
"""Build data/words.it.txt (Italian words with frequencies) for suggestions.

Usage: tools/build_words.py it_50k.txt it_IT > data/words.it.txt

it_50k.txt is FrequencyWords' Italian list (CC BY-SA 4.0), from
https://github.com/hermitdave/FrequencyWords. it_IT is the path, without
.aff/.dic, of the Italian Hunspell dictionary, which only decides which of
those words are real. Needs `pip install spylls` to read it.

Each output line is a word and how often it was used, most used first. A `*`
after a word means it joins the next one without a space: "l'*" for
"l'acqua". "po'" has none: a space follows it.

Subtitles often leave accents out or write them as apostrophes ("perche",
"perche'"). Those count towards the word they stand for.
"""

import collections
import re
import sys

from spylls.hunspell import Dictionary

ELISIONS = set(
    "l' un' d' c' m' t' s' v' n' dell' all' dall' nell' sull' coll' quell' quest' bell' sant' buon' "
    "anch' neanch' nemmen' com' dov' cos' qualcos' quand' quant' nient' tutt' senz' sott' mezz' "
    "nessun' qualcun' ciascun' alcun' gliel' vent' trent' quarant' cinquant' grand' brav'".split()
)
SHORTENED = {"po'", "be'", "mo'", "va'", "fa'", "da'", "di'", "sta'"}
ONE_LETTER = set("aeioè")
# Real words, but nearly always one of these without its accent.
MISSPELLED = {"po": "po'", "cosi": "così"}
# Never suggested or learned, as in the English list. You can still type them.
SLURS = set(
    "negro negri negra negre negretto negretti negretta frocio froci frocia froce frocetto frocetti "
    "ricchione ricchioni culattone culattoni checca checche busone busoni terrone terroni terrona "
    "crucco crucchi crucca mongoloide mongoloidi spastico spastici spastica ritardato "
    "ritardati ritardata ritardate giudeo giudei giudea giudee puttana puttane puttanella puttanelle "
    "puttanone puttaniere puttanieri troia troie troietta troione zoccola zoccole mignotta mignotte "
    "baldracca baldracche battona battone sgualdrina sgualdrine".split()
)
ACCENTS = {"a": "à", "e": "éè", "i": "ì", "o": "ò", "u": "ù"}

dictionary = Dictionary.from_files(sys.argv[2])


def real(word):
    """The word, if it is one."""
    if len(word) == 1:
        return word if word in ONE_LETTER else None
    return word if dictionary.lookup(word) else None


def name(word):
    """The word capitalized, if that is a name: "roma" -> "Roma"."""
    return real(word.capitalize()) if len(word) > 1 else None


def accented(word):
    """The word with its last vowel accented, if that is one: "perche" -> "perché"."""
    for accent in ACCENTS.get(word[-1], ""):
        if form := real(word[:-1] + accent):
            return form
    return None


counts = collections.Counter()
for line in open(sys.argv[1], encoding="utf-8"):
    word, count = line.split()
    word = word.replace("í", "ì").replace("ú", "ù")
    if word in ELISIONS:
        form = word + "*"
    elif word in SHORTENED:
        form = word
    elif word in MISSPELLED:
        form = MISSPELLED[word]
    elif re.fullmatch(r"[a-zàèéìòù]+'", word):
        form = accented(word[:-1])
    elif re.fullmatch(r"[a-zàèéìòù]+", word):
        # "sara" is mostly "sarà", not Sara.
        form = real(word) or accented(word) or name(word)
    else:
        form = None
    if form and form.lower() not in SLURS:
        counts[form] += int(count)

for form, count in sorted(counts.items(), key=lambda item: (-item[1], item[0])):
    print(form, count)
