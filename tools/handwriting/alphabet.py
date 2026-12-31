"""What the network tells apart, and what it is trained to read."""

# What the network tells apart, after the blank. An accent is an accent: which
# one is for the dictionary to say.
LETTERS = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'-áéíóúñ"
# These are not in words, but in sentences and equations.
SYMBOLS = ".,:;!?()%+=/<>\"€$@"
# Last, the space between two words.
CLASSES = LETTERS + SYMBOLS + " "
ACCENTED = {"á": "á", "é": "é", "í": "í", "ó": "ó", "ú": "ú", "ü": "ú", "ñ": "ñ"}
ACUTE = {"à": "á", "è": "é", "ì": "í", "ò": "ó", "ù": "ú"}


def plain_class(c):
    """The network's class for a character of a word."""
    c = ACUTE.get(c.lower(), c)
    return ACCENTED.get(c.lower(), c)


def read_words(path):
    words = []
    for line in open(path, encoding="utf-8"):
        word, count = line.split()
        if all(c in LETTERS or c in ACUTE or c in ACCENTED for c in word.lower()):
            words.append((word, int(count)))
    return words


def cased(word, rng):
    kind = rng.random()
    return word.upper() if kind < 0.08 else word[0].upper() + word[1:] if kind < 0.28 else word


def amount(rng):
    n = "".join(rng.choice("0123456789") for _ in range(rng.choice((1, 1, 2, 2, 3, 4))))
    return n + rng.choice((".", ",", ":")) + "".join(rng.choice("0123456789") for _ in range(2)) if rng.random() < 0.2 else n


def equation(rng):
    """Something like "3x+5=20", or a piece of it."""
    out = ""
    for i in range(rng.choice((1, 1, 2, 2, 3))):
        out += rng.choice("+-/=<>+-=") if i or rng.random() < 0.15 else ""
        term = amount(rng) + rng.choice(("", "", "", "x", "y", "a", "b", "n", "%")) if rng.random() < 0.8 else rng.choice("xyzabcn")
        out += "(" + term + rng.choice("+-") + amount(rng) + ")" if rng.random() < 0.12 else term
    return out + ("=" if rng.random() < 0.1 else "")


# What stands around a word, and how often: the smallest are the hardest.
AROUND = {
    (("", "."),): 28,
    (("", ","),): 20,
    (("", "?"), ("", "!"), ("", ":")): 7,
    (("", ";"), ("(", ")"), ('"', '"')): 4,
    (("(", ""), ("", ")"), ('"', ""), ("", '"'), ("", "'")): 2,
    (("", "..."), ("(", ")."), ("(", "),"), ('"', '".'), ('"', '",'), ("", ")."), ("", '".'), ("", '."'), ("", '?"'), ("", '!"')): 1,
    (("€", ""), ("$", ""), ("@", "")): 1,
}
AROUND = {around: often for some, often in AROUND.items() for around in some}
# How often a word has any.
PUNCTUATED = 0.3


def around(rng):
    """What to write before a word and after it, mostly nothing."""
    return rng.choices(list(AROUND), list(AROUND.values()))[0] if rng.random() < PUNCTUATED else ("", "")


def sentence(words, rng):
    """`words` with punctuation, about as often as in letters and notes."""
    out = []
    for i, word in enumerate(words):
        last = i == len(words) - 1
        mark = rng.choices(("", ".", ",", "?", "!", ":", ";"), (10, 45, 8, 16, 12, 5, 4) if last else (70, 4, 16, 2, 2, 4, 2))[0]
        kind = rng.random()
        out.append("(" + word + ")" + mark if kind < 0.04 else '"' + word + '"' + mark if kind < 0.08 else word + mark)
    return out


def apart(rng):
    """Single characters with spaces between them: counted, listed or added up."""
    kind, count = rng.random(), rng.randint(2, 6)
    number = lambda: str(rng.randrange(10 ** rng.choice((1, 1, 1, 2, 3))))
    if kind < 0.35:
        out = [number()]
        for _ in range(rng.randint(1, 3)):
            out += [rng.choice("+-x/"), number()]
        return out + (["=", number()] if rng.random() < 0.6 else [])
    letters = rng.choice(("0123456789", "abcdefghijklmnopqrstuvwxyz", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"))
    first = rng.randrange(len(letters))
    some = [letters[(first + i) % len(letters)] if kind < 0.6 else rng.choice(letters) for i in range(count)]
    mark = rng.choice(("", "", "", ",", ",", ".", ")"))
    return [one + mark for one in some[:-1]] + some[-1:]


class Texts:
    """What to write for training: mostly words, some of it nonsense so that
    names can be read too."""

    def __init__(self, lists):
        self.lists = [(ws, [c**0.4 for _, c in ws]) for ws in map(read_words, lists)]

    def pick(self, rng):
        kind = rng.random()
        if kind < 0.04:
            return amount(rng)
        if kind < 0.08:
            return equation(rng)
        if kind < 0.1:
            return rng.choice(SYMBOLS)
        if kind < 0.28:
            some = "abcdefghijklmnopqrstuvwxyz" * 3 + "áéíóúñàèìòù'-"
            before, after = around(rng)
            return before + cased("".join(rng.choice(some) for _ in range(rng.randint(1, 8))), rng) + after
        if kind < 0.3:
            return rng.choice((f"{rng.randrange(24)}:{rng.randrange(60):02}", f"{rng.randrange(101)}%"))
        words, weights = rng.choice(self.lists)
        word = rng.choices(words, weights)[0][0][:16]
        if kind < 0.35:
            # The lists have none.
            word = word[:8] + "-" + rng.choices(words, weights)[0][0][:8]
        elif kind < 0.41:
            word = rng.choice(["l'", "un'", "dell'", "c'", "all'", "dall'", "nell'", "d'"]) + word[:12]
        before, after = around(rng)
        return before + cased(word, rng) + after
