# Changelog

## Unreleased

- Game review, aimed at beginners:
  - Every move is classified (book, best, good, inaccuracy, mistake, blunder), with accuracy per side and a winning-chances graph.
  - Moves are explained in plain language, using facts the engine backs up: hanging pieces, material lost or missed, allowed or missed checkmates, forks, and opening principles.
  - On the board, the played move and the better move are shown as arrows.
- New `andy-coach` crate (review, static exchange evaluation, fact detection) and the `andy review <moves>` command.
- LAN play: `andy-app --lan` (or `play-lan.cmd`) serves the local network and prints the address to share. Every browser gets its own game, with its own clocks and engines; a reload resumes it. Up to 16 games at once, and idle games are cleaned up after 30 minutes.
- The page warns when it is newer than the running server, instead of buttons silently doing nothing.
- Clocks start with the first move, not when the board appears; that first move is free.
- Andy's instant moves (book, forced, correct predictions) come after a short, slightly random pause (about 0.5–1 s) so they feel natural; no pause when Andy's clock is low.
- Material difference next to each player (extra pieces and +N), for any position on the board.
- "Play from here": from any position you are reviewing or browsing, start a game vs Andy or two players; the original game is kept and one click brings it back.
- Redesigned layout: New game and Review game side by side; one side panel with game info, review, moves, and grouped actions.
- Cleaner openings: the default book is now `andy-book.bin`, the old book with unsound moves removed after an engine check (`tools/clean_book.py`); variety among sound moves is kept. Andy also double-checks each book move with a short search of its own and leaves the book when the move scores clearly worse than its own choice (`BookGuard` option).
- Much stronger search, every step tested in engine-vs-engine matches (about +400 Elo in self-play at 10+0.1 over the previous version):
  - captures ordered and pruned by static exchange evaluation (losing captures last; skipped in the quiescence search), plus delta pruning;
  - principal variation search with late move reductions (root moves are never reduced, so quiet sacrifices at the root keep full depth);
  - reverse futility, futility, and late move pruning near the leaves (never in check or for checks);
  - internal iterative reduction;
  - moves generated only after the transposition-table probe (faster, same result).
- Contempt: a draw counts as slightly worse than equal for Andy (UCI option `Contempt`, default 20 cp), so it plays on in equal positions but still takes a draw when everything else is worse. The eval bar uses 0.
- The evaluation is now a sum of named terms (so far: material and piece placement) with a per-term breakdown: `andy eval [fen]`. Piece values are explicit instead of folded into the square tables; play is unchanged.
- A full evaluation, tuned on 3.1 million positions from strong Lichess games (+168 Elo in self-play over the piece-square-table evaluation): passed pawns, pawn structure, mobility, king safety (attackers, pawn shelter, open files), threats (pieces attacked by pawns, hanging and pinned pieces), bishop pair and rooks on open files, all with explicit, named weights.
- Evaluation tuning pipeline (development): `tools/extract_positions.py` samples positions from strong Lichess games (public domain), `andy quiet` resolves captures with Andy's quiescence search, `tools/label_positions.py` labels positions with a strong engine's win/draw/loss estimate, and `andy tune` fits the evaluation weights (Texel tuning with Adam, a held-out set against over-fitting) and can write them back as `eval/weights.rs`.
- Match tooling for development: `tools/sprt.ps1` (is a change stronger?) and `tools/gauntlet.ps1` (rating against Stockfish at fixed strength levels).

## v0.5 (2026-12-03)

- Restart as a Rust workspace (`andy-engine`, `andy-uci`, `andy`). The Python version is frozen on branch `legacy` / tag `v0.0`.
- Chess rules via shakmaty, with perft verified against the standard suite.
- `andy perft` / `andy divide` commands.
- `Position`: game history, Polyglot-compatible Zobrist keys (castling and en passant included), threefold, 50-move, stalemate, insufficient material, and checkmate detection.
- Evaluation: legacy piece-square tables with a smooth phase taper. Fixed the v0.0 White tables' rank 4/5 mix-up.
- Search: fail-soft alpha-beta with iterative deepening, PV, mate-distance scores, depth/node/time limits, stop flag. `andy search <depth> [fen]`.
- Search fixes over v0.0:
  - quiescence with MVV-LVA and in-check evasions, and a check extension
  - repetition, fifty-move, and insufficient-material draws in the search
  - a bounded, key-verified transposition table with mate normalization, whose move is searched first
  - killers by ply and history with gravity
  - null move with a zugzwang guard and an exact key
  - clock-based time management with soft and hard limits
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
- Pondering: `go ponder` / `ponderhit` in the engine, and in the app Andy always thinks on your time when playing you.
- Promotion picker shows the pieces (was blank).
- `play.cmd` builds (if needed) and starts the app.

## v0.0

- Original Python implementation: pygame GUI, python-chess rules, alpha-beta search with TT, null move, killers/history, quiescence, Polyglot book.
