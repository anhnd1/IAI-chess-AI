# Opening books

| File | Format | Source |
|---|---|---|
| `andy-book.bin` | Polyglot | **Default.** `final-book.bin` with unsound moves removed (see below) |
| `final-book.bin` | Polyglot | Carried over from v0.0; the input of `andy-book.bin` |

## How `andy-book.bin` is made

A book move's weight only says how often a move was played and scored in the source
games, not whether it is good: a handful of games can make a dubious gambit look fine.
`tools/clean_book.py` checks the moves with a strong engine, once, during development:

1. Walk `final-book.bin` from the start position up to ply 20, following moves with a
   weight of at least 20 in positions with a total weight of at least 80.
2. Analyse each position (1.5M nodes): the best move overall, and every book move.
3. Keep a book move only if it is at most 70 centipawns worse than the best move and
   does not leave the mover more than 1 pawn worse. Moves below the weight limits are
   dropped as noise.

Kept moves keep their original weights, so Andy still varies its openings among sound
moves. Positions the walk does not reach are not in the book: Andy searches there.

```
python tools/clean_book.py --engine <stockfish> --max-ply 20 --min-move 20 \
    --min-position 80 --nodes 1500000 assets/books/final-book.bin assets/books/andy-book.bin
```

Andy also double-checks every book move with a short search of its own before playing
it (the `BookGuard` option, in centipawns; 0 turns it off).
