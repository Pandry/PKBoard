"""Several words in a row, as one person writes them."""

import math

# How wide spaces are, in units of the letters: a small one is 0.8 to 1 high.
SPACE = 1.7


def row(words, rng, space=SPACE, uneven=0.2, sink=0.08):
    """The strokes of words with spaces of about `space` between them, each
    word a little above or below the line."""
    line, x = [], 0.0
    for strokes in words:
        left, down = min(s[:, 0].min() for s in strokes), rng.gauss(0, sink)
        line += [s + (x - left, down) for s in strokes]
        x = max(s[:, 0].max() for s in line) + max(0.4, space * math.exp(rng.gauss(0, uneven)))
    return line


def spaced(words, rng, least=0.5):
    """In a row, near or far apart: a guess, as no data shows how people space
    words on a screen. `least` is how near at most."""
    space = min(max(1.4 * math.exp(rng.gauss(0, 0.4)), least), 5)
    return row(words, rng, space=space, uneven=0.25)
