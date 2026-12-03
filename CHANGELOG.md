# Changelog

## Unreleased (v0.5)

- Restart as a Rust workspace (`andy-engine`, `andy-uci`, `andy`). The Python version is frozen on branch `legacy` / tag `v0.0`.
- Chess rules via shakmaty, with perft verified against the standard suite.
- `andy perft` / `andy divide` commands.
- `Position`: game history, Polyglot-compatible Zobrist keys (castling and en passant included), threefold, 50-move, stalemate, insufficient material, and checkmate detection.
- Evaluation: legacy piece-square tables with a smooth phase taper (fixes L7). Fixed the legacy White tables' rank 4/5 mix-up (L17).
- Search: fail-soft alpha-beta with iterative deepening, PV, mate-distance scores, depth/node/time limits, stop flag. `andy search <depth> [fen]`.
- Search fixes for the remaining legacy defects:
  - quiescence with MVV-LVA and in-check evasions (L9), and a check extension (L3)
  - repetition, fifty-move, and insufficient-material draws in the search (L6)
  - a bounded, key-verified transposition table with mate normalization, whose move is searched first (L2, L10)
  - killers by ply and history with gravity (L8, L11)
  - null move with a zugzwang guard and an exact key (L1, L4)
  - clock-based time management with soft and hard limits (L12)
- Polyglot book with `Best`, `Weighted`, and `Varied` modes (default `Varied`, variety 50).
- UCI protocol (`andy` with no arguments), with options for Hash, Move Overhead, and the book settings (OwnBook, BookFile, BookMode, BookVariety, BookMaxPly), plus Seed.
- `andy bench`, `andy book`, and `tools/selfplay.py`.
- `andy-app`: plays in the browser (local server on 127.0.0.1:7700).
  - Modes: Human vs Human, Human vs Andy, Andy vs Andy.
  - Timed games with backend clocks, increment, and flag detection, including the timeout-vs-insufficient-material draw.
  - Endless games with a think time or "Move now".
  - Eval bar driven by a separate analysis engine.
  - Move list with past-position viewing, takeback (endless games only), resignation, and a result banner with the reason.
  - Green board with the cburnett pieces.
- A fixed `movetime` no longer loses most of a short think time to the move overhead.
- Pondering: `go ponder` / `ponderhit` in the engine, and in the app Andy thinks on your time (new-game option, on by default vs Andy).
- Promotion picker shows the pieces (was blank).
- `play.cmd` (build + start) and `tools/package.ps1` (self-contained Windows zip); `andy-app` finds the UI in `ui/` next to itself.

## v0.0

- Original Python implementation: pygame GUI, python-chess rules, alpha-beta search with TT, null move, killers/history, quiescence, Polyglot book.
