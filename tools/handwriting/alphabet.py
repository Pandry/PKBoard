"""What the network tells apart, and what it is trained to read."""

# What the network tells apart, after the blank. An accent is an accent: which
# one is for the dictionary to say.
LETTERS = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'-áéíóúñ"
# These are not in words, but in sentences and equations.
SYMBOLS = ".,:;!?()%+=/<>\"€$@"
CLASSES = LETTERS + SYMBOLS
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


def punctuated(word, rng):
    before, after = rng.choice((("", "."), ("", ","), ("", "?"), ("", "!"), ("", ":"), ("", ";"), ("(", ")"), ('"', '"'), ("€", ""), ("$", ""), ("@", "")))
    return before + word + after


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
            return cased("".join(rng.choice(some) for _ in range(rng.randint(1, 8))), rng)
        words, weights = rng.choice(self.lists)
        word = rng.choices(words, weights)[0][0][:16]
        if kind < 0.34:
            word = rng.choice(["l'", "un'", "dell'", "c'", "all'", "dall'", "nell'", "d'"]) + word[:12]
        word = cased(word, rng)
        return punctuated(word, rng) if rng.random() < 0.06 else word
