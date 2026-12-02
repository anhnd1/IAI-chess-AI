# Legacy v0.0 — Python implementation (reference)

The original Python version (pygame GUI + `python-chess` + hand-written alpha-beta). It is **frozen** on branch `legacy` (tag `v0.0`) and no longer exists on `main`. Use it as a behavioral reference for the Rust port and as the list of defects the port must not reproduce. Defect IDs (`L1`…) are referenced from [ROADMAP.md](ROADMAP.md). File references below are paths on the `legacy` branch.

## Running it

```
git worktree add ../andy-legacy legacy   # or: git show legacy:Computer_Move.py
cd ../andy-legacy
pip install pygame chess numpy           # README omits numpy
python main.py                           # from this folder; asset paths are CWD-relative
```

- Python 3.10+ (`GUI/Board.py` uses `match`).
- Importing `Computer_Move.py` runs a test search (bottom "Test area"), so startup stalls up to ~15 s.

## Architecture

| File | Role |
|---|---|
| `main.py` | pygame loop: start screen → game loop → prints result to stdout |
| `start_window.py` | mode selection; returns the player config |
| `GUI/Board.py` | class `board`: wraps `chess.Board`; drawing, clicks, promotion picker, undo |
| `Computer_Move.py` | `get_best_move`, `negamax`, `qsearch`, move ordering, custom Zobrist |
| `heuristic.py` | `score` / `calculate_score`, piece-square tables |
| `TranspositionTable.py` | dict-backed TT + `Entry` |
| `data/` | Polyglot books (`final-book.bin` used; `Elo2400.bin`, `Performance.bin` unused), piece PNGs |

- **Player config:** a 2-element list indexed by a bool turn. `player[0]` is black and `player[1]` is white. `1` = human, `0` = bot. The buttons map to `(1,1)` PvP, `(0,0)` bot vs bot, `(1,0)` human plays black, `(0,1)` human plays white.
- **Game loop:** the engine runs synchronously inside the pygame loop (`get_best_move(board, 12)`), so the window freezes while it thinks. Undo restores FEN snapshots and pops two plies in PvE.
- **Search:** book first (first entry plus `sleep(1)`), then iterative deepening. The root pushes a move and calls `negamax(cur_depth)`, so the real depth is `cur_depth + 1`. Alpha-beta, TT, null move (`depth >= 3`, R=2), qsearch on captures (capped at 6 plies), MVV-LVA, killers, history. `THINKING_TIME = 15` s is checked between iterations, and `MOVE_TIME = 60` s inside the root loop only.
- **Eval:** white-relative. Material is folded into the PSTs (pawn ≈ 100). Tables use a1 = 0. The `W*` tables list rank 1 first, and the `B*` tables are vertical mirrors. Fixed MG/EG weights (5255/435) switch to pure EG when non-king material ≤ 20 pawns. `mobility()` is unused.
- **GUI quirks:** `unicode_to_algebraic` maps white glyphs to lowercase (inverted FEN convention), and the code inverts it again everywhere. `x` is the row and `y` the column. The side panel uses hard-coded pixels for a 600 px board in an 800×600 window. The board can't be flipped.

## Defects

"Verified" means it was reproduced by running the code (scratch harness, 2026-12-02).

| ID | Defect | Where |
|---|---|---|
| L1 | **Null-move hash corruption** (verified). `update_key(Move.null())` treats it as a1→a1, so when a1 is occupied that piece is XOR-ed out of the key. Null-move subtrees write TT entries under wrong keys. | `Computer_Move.py:166`, `:67-80` |
| L2 | Zobrist ignores castling rights and en-passant (verified: same key with or without `KQkq`). TT lookup never checks `entry.key`. The table is an unbounded dict that lives for the whole process. | `Computer_Move.py:67`, `TranspositionTable.py` |
| L3 | At depth 0 in check, returns the static eval (no check extension or evasion search). | `Computer_Move.py:159-162` |
| L4 | Null move has no zugzwang guard (misplays pawn endings). | `Computer_Move.py:165` |
| L5 | Flat mate score `±999999`, with no ply distance and no TT normalization, so the engine can't prefer the shortest mate. The root early exit tests the last `eval`, not `best_eval`. | `heuristic.py:277`, `Computer_Move.py:271` |
| L6 | Threefold repetition and the 50-move rule are invisible (`outcome()` without `claim_draw`). A 75-move outcome is scored with the static eval instead of 0. | `Computer_Move.py:155`, `heuristic.py:278` |
| L7 | Evaluation discontinuity: a binary MG→EG switch at a material threshold instead of phase interpolation. | `heuristic.py:284-292` |
| L8 | Killers are indexed by remaining depth, not ply. The root reads the opponent's killers from ply 1. | `Computer_Move.py:44-47, 202-204, 251` |
| L9 | qsearch: no move ordering, no promotions, stands pat while in check. | `Computer_Move.py:118-136` |
| L10 | The TT best move is stored but never used for ordering below the root. | `Computer_Move.py:178` |
| L11 | History is never decayed or cleared (can outgrow killers). Losing captures are ordered before killers (no SEE). | `Computer_Move.py:198` |
| L12 | Time isn't enforced inside the search, so one subtree can blow past `MOVE_TIME`. The book move sleeps 1 s. | `Computer_Move.py:219-269, 233` |
| L13 | Slow: ~8.9k evals/s, ~4 s to reach depth 4 in a middlegame. `outcome()`, `score()`, and `piece_map()` are called redundantly at every node. | whole search |
| L14 | No UCI and no test or measurement harness, so strength changes can't be verified. | — |
| L15 | Global mutable state (TT, killers, history never reset). Zobrist keys are random per run, so results aren't reproducible. The import-time test search. | `Computer_Move.py:12-13, 61-65, 279-285` |
| L17 | **White PSTs have ranks 4 and 5 unswapped** (verified, found while porting). The `W*` tables were made by flipping the `B*` tables, but 11 of 12 skipped the middle-row swap (all except pawn MG). Every White piece on rank 4/5 got Black's rank-4/5 value, so the eval wasn't color-symmetric. The `B*` tables are correct, and the port uses them. | `heuristic.py` `W*_MG/EG` |
| L16 | GUI: the engine blocks the event loop. Pixel layout is hard-coded. Glyph mapping is inverted. | `main.py:56-60`, `GUI/Board.py` |
