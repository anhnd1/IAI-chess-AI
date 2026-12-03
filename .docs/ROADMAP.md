# Andy — Roadmap

**Andy** is a chess engine and desktop app, rewritten in Rust from the original Python project (v0.0). This file is the single source of truth for what gets built and in what order. Tick the boxes as tasks land. Defect IDs `L1`…`L17` refer to [legacy-v0.0.md](legacy-v0.0.md).

## Versions at a glance

| Version | Theme | Status |
|---|---|---|
| **v0.0** | Legacy Python: pygame + python-chess + alpha-beta | Frozen on branch `legacy`, tag `v0.0` |
| **v0.5** | Rust environment, ported and fixed search, a playable app with **timed** and **endless** modes and an **eval bar** | Done (tag `v0.5`) |
| **v1.0** | Full-featured app (pieces, themes, analysis, PGN, …) and Andy online as a **Lichess BOT** | Planned |
| v1.1 | Match lab: custom matches, self-play, data generation | Sketch |
| v1.2 | Texel tuning of the hand-crafted eval | Sketch |
| v1.3 | Search upgrades (PVS, LMR, aspiration, SEE pruning, …) | Sketch |
| v2.0 | Learned eval (NNUE) trained by search-guided self-play | Sketch |

## Principles

1. **Correctness first, measurement later.** Up to v1.0, rules and search correctness are protected by tests (perft, mate positions, one regression test per fixed `L`-defect). Strength measurement with engine-vs-engine matches becomes a requirement from v1.1, when we start improving the algorithm itself.
2. **Andy speaks UCI.** The app, the Lichess bridge, and later the match tools all drive the engine through the same text protocol, so they all go through one integration path.
3. **One rules authority.** Chess rules live in Rust (shakmaty). The UI never re-implements rules; it asks the backend for legal moves.
4. **Open-source assets only.** Piece sets, sounds, books, and opening names come from open-source sources, with their license file kept next to them.

## Glossary

| Term | Meaning |
|---|---|
| **UCI** | Universal Chess Interface: the standard text protocol between a chess GUI and an engine over stdin/stdout (`position …`, `go wtime 60000 …` → `bestmove e2e4`). Lichess bots, Arena, CuteChess, and our app all use it. |
| **perft** | Counts all legal move sequences to depth N from a position, then compares against published numbers. It's the standard proof that move generation and make/unmake are correct. |
| **bench** | `andy bench`: searches a fixed list of positions to a fixed depth and prints the total node count and nodes per second. If the node count changes, search behavior changed. The nps figure tracks speed. It's a dev tool, not a gate. |
| **SPRT** | A statistical test for "is version B stronger than A", run as an engine-vs-engine match. Used from v1.1 on. |
| **TT / PV** | Transposition table (a cache of searched positions) / principal variation (the line the engine expects). |
| **Tauri** | A framework for desktop apps: a Rust backend plus a UI drawn with web technology (HTML/CSS) in the OS's built-in web view. It produces small native installers. |
| **TypeScript** | JavaScript with types. It's the language of the app's UI layer. |
| **chessground** | Lichess's open-source board component (drag/drop, arrows, animation, premoves, themes). |
| **NNUE** | A small neural-network evaluation that can be updated efficiently inside alpha-beta search (as in Stockfish). |

## Decisions

| # | Decision | Choice |
|---|---|---|
| D1 | Rules library | **shakmaty**: by the python-chess author, used in Lichess production, Polyglot-compatible Zobrist |
| D2 | License | **GPL-3.0-or-later**: the owner has no preference, and shakmaty and chessground require GPL anyway |
| D3 | App stack | **Web UI first**: `andy-app` (Rust: axum + tokio) serves a TypeScript + chessground UI on `127.0.0.1` and opens it in the browser. Tauri needs Microsoft's C++ Build Tools, which would add 2–3 GB to C: (it only has ~10 GB free), so the desktop wrapper is deferred. The engine runs as its own native process either way, so the UI technology has no effect on engine speed. |
| D4 | Legacy Python | Frozen on branch **`legacy`** (tag `v0.0`). `main` starts fresh as the Rust project. |
| D5 | Piece set | Open-source SVG set from Lichess's collection, default **cburnett** |
| D6 | Opening book | `final-book.bin` by default, played for **variety** (not always e4/d4; see B4) |
| D7 | Engine name | **Andy** (binary `andy`) |
| D8 | Lichess bridge | **lichess-bot** running the `andy` binary |

## Repository layout

```
.
├─ Cargo.toml               # workspace
├─ rust-toolchain.toml
├─ crates/
│  ├─ engine/   andy-engine # lib: position wrapper, eval, search, TT, time mgmt, book. No I/O.
│  ├─ uci/      andy-uci    # lib: UCI message types, parser/serializer, engine-process client
│  └─ cli/      andy        # bin: UCI loop (default), `bench`, `perft`; later datagen/tune
├─ app/                     # Tauri app (Phase D)
│  ├─ src-tauri/            # Rust backend: game state, clocks, settings, UCI client
│  └─ ui/                   # TypeScript frontend (chessground)
├─ assets/
│  ├─ books/                # Polyglot .bin
│  ├─ pieces/<set>/         # SVGs + LICENSE
│  └─ sounds/               # + LICENSE
├─ tests/data/              # perft EPDs, mate/tactical suites, bench positions
├─ tools/                   # scripts: legacy UCI shim, match scripts
├─ .docs/
└─ .github/workflows/
```

---

## v0.5 — Rust engine + playable app

**Checkpoint:** a human plays a meaningful game against Andy in our own UI. That means timed games where Andy manages its clock, endless games where Andy gets time to think deeper, and an eval bar.

### Phase 0 — Freeze and prerequisites

- [x] 0.1 Freeze v0.0: branch `legacy` and tag `v0.0` at the last Python commit.
- [ ] 0.2 Toolchains:
  - [x] Rust via rustup.
  - [ ] MSVC Build Tools: skipped for now (C: space); see D3.
  - [x] Node LTS, portable at `D:\nodejs` (npm cache and global prefix also on D:).
  - [x] MinGW-w64 (WinLibs, msvcrt) at `D:\mingw64`: the GNU Rust toolchain needs its `dlltool`/`as` for `windows-sys`.

### Phase A — Fresh repository

- [x] A1 `main` replaces the Python tree with the new layout. `final-book.bin` moves to `assets/books/`. The Python code lives only on `legacy`.
- [x] A2 Cargo workspace with the three crates, building.
- [x] A3 `.gitignore` for Rust, Node/Tauri, IDE/OS files, `.env`/tokens, generated data (`/data/gen/`), and nets (`*.nnue`).
- [x] A4 `.gitattributes` (LF line endings, binary books/images), `.editorconfig`, `rust-toolchain.toml`, `rustfmt.toml`, workspace lints.
- [x] A5 CI (GitHub Actions, Windows + Linux): fmt, clippy, tests.
- [x] A6 `README.md` (English), `LICENSE`, `CHANGELOG.md`, commands in `CLAUDE.md`.

### Phase B — Environment (rules, protocol, tooling)

- [x] B1 **Position wrapper** around `shakmaty::Chess`: make/unmake via a stack, a Zobrist64 key per ply, and the history of keys for repetition detection.
- [x] B2 **Game termination**: checkmate, stalemate, insufficient material, threefold and fivefold repetition, the 50- and 75-move rules. Timeout and resignation are added by the app. Threefold and 50-move draws are adjudicated automatically.
- [x] B3 **Perft**: `andy perft <depth> [fen]` plus `divide`. Test against the standard chessprogramming.org positions (start position, Kiwipete, positions 3–6). Shallow depths run in CI; deep ones are `#[ignore]` tests.
- [x] B4 **Polyglot book with variety**:
  - Reader: 16-byte big-endian entries with binary search. Verify shakmaty's Zobrist against the Polyglot spec (start position key `463b96181691fc9c`).
  - The weights favor e4/d4 heavily (start-position weights are roughly 32k, 32k, 9k, 6.5k, 0.5k, …), so plain weighted-random picks give little variety.
  - Selection modes: `best`, `weighted`, and `varied`. `varied` (the default) flattens the weights by `weight^(1 − variety)` and drops moves below a minimum share of the top weight, so the engine doesn't play junk book moves.
  - Expose `BookVariety` (0–100) and `BookMaxPly` as UCI options. Seed the RNG via the `Seed` option for reproducibility.
- [x] B5 **UCI**:
  - Commands: `uci`, `isready`, `ucinewgame`, `position startpos|fen … moves …`, `go` (`wtime btime winc binc movestogo depth nodes movetime infinite ponder`), `stop`, `ponderhit`, `setoption`, `quit`.
  - Output: `info depth seldepth score cp|mate nodes nps time hashfull pv`.
  - The search runs on its own thread with an atomic stop flag.
  - Options: `Hash`, `Move Overhead`, `OwnBook`, `BookFile`, `BookVariety`, `BookMaxPly`, `Seed`.
- [x] B6 **Bench**: `andy bench [depth]` (12 positions, default depth 7, ~3 s; prints nodes + nps). Also `andy book <file> [fen]` to inspect a book.

### Phase C — Port the search, fixing bugs along the way

Port in small steps. Each step needs green tests, and each fixed `L`-defect gets a test that would have caught it.

- [x] C1 **Evaluation**: one canonical set of PSTs, laid out as seen from White (rank 8 first); White indexes `sq ^ 56` and Black `sq`. Scores are side-to-move relative integer centipawns. Tapered eval by game phase (N=1, B=1, R=2, Q=4, max 24) with linear MG↔EG interpolation. Start from the legacy table values. Test: `eval(p) == eval(mirror(p))`. *Fixes L7, L17.*
- [x] C2 **Negamax alpha-beta (fail-soft) + iterative deepening**. The root is ply 0, so depth is reported honestly. Triangular PV table. All state lives in a `Searcher` struct. *Fixes L15.*
- [x] C3 **Mate and draw scoring**: `MATE - ply` scores, UCI `score mate N`. Repetition (in the search path or the game history), the 50-move rule, and insufficient material are draws inside the search. *Fixes L5, L6.*
- [x] C4 **Quiescence**: captures plus queen promotions, ordered by MVV-LVA. When in check, search all evasions and don't stand pat. *Fixes L9.*
- [x] C5 **Check extension**: +1 ply when in check. *Fixes L3.*
- [x] C6 **Transposition table**: fixed size (`Hash` MB). Each entry holds verification bits, move, score (mate-normalized), depth, bound, and age. Replacement is depth-preferred with aging. Cutoffs at every node except the root (there is no PV/non-PV distinction until PVS in v1.3). Keys come from shakmaty (castling and en passant included). *Fixes L1, L2, L10.*
- [x] C7 **Move ordering**: TT move → MVV-LVA captures → promotions → two killers per **ply** → history (bonus/malus, clamped, aged per search). *Fixes L8, L11.*
- [x] C8 **Null-move pruning**: not in check, not twice in a row, only when the side to move has non-pawn material and the static eval is ≥ beta. R=2. *Fixes L4.*
- [x] C9 **Search control and time management**: a `Limits` struct (depth / nodes / movetime / clock / infinite / ponder). The clock is polled every 1024 nodes; depth 1 always completes. Hard limit: abort and fall back to the last completed iteration's move. Soft limit: don't start an iteration that won't finish. `Move Overhead` is subtracted. *Fixes L12.*
  - **Timed policy**: `base = available/movestogo(25) + 0.75·inc`, soft = base, hard = min(3·base, 0.75·available). Move instantly when there's one legal move or a book move. Spend more when the best move keeps changing or the score drops, less when it's stable.
  - **Endless policy**: `movetime` = the user's think-time setting (2 / 5 / 10 / 30 / 60 s, or "until Move now"), with an optional depth cap. Pondering: see C12.
- [x] C10 **Book integration** using the B4 modes (default `varied`), with no sleeping.
- [x] C11 **Validation**: mate-in-N positions solved with the correct `score mate N`; `tools/selfplay.py` (python-chess) plays Andy vs Andy under real clocks: 10 games at 5 s + 0.05 s, 0 illegal moves / crashes / time losses.
- [x] C12 **Pondering**: think on the opponent's time. Engine: `go ponder` searches the position after the expected reply with time limits on hold; `ponderhit` starts the clock from that moment and keeps the search; `stop` (a miss) ends it. App: when the human is to move, Andy ponders on its predicted reply; a matching human move sends `ponderhit`, any other move restarts the search. Always on when Andy plays a human (no setting); not used in Andy vs Andy.

### Phase D — The app (playable v0.5)

```
Browser UI (TypeScript + chessground, app/ui)
   ⇅  WebSocket (JSON) on 127.0.0.1:7700
andy-app (Rust, crates/app): Session actor · Game · Clocks · engine processes
   ⇅  stdin/stdout (UCI)
andy processes: [White engine] [Black engine] + [analysis engine for the eval bar]
```

- [x] D1 **App skeleton**: `andy-app` serves `app/ui/dist` and a WebSocket, and starts `andy` processes from its own directory. Dev commands are in `CLAUDE.md`. (Tauri wrapper deferred; see D3.)
- [x] D2 **Game core in the backend**: `Game` (position, SAN moves, result + reason). Commands: `new_game`, `legal_dests`, `make_move`, `takeback`. A state-changed event on every move.
- [x] D3 **Board**: chessground with click and drag, legal-move dots, last-move and check highlights, a promotion picker, flip board, and animations. cburnett pieces.
- [x] D4 **Modes**: Human vs Human, Human vs Andy (White / Black / random), Andy vs Andy.
- [x] D5 **Timed mode**: presets 1+0, 3+0, 3+2, 5+0, 10+0, 10+5, 15+10, plus custom. The clocks live in the backend. A flag loses, unless the opponent has insufficient mating material, in which case it's a draw. Andy gets `wtime/btime/winc/binc`.
- [x] D6 **Endless mode**: no clocks. A think-time setting and a **Move now** button.
- [x] D7 **Eval bar**: a separate analysis `andy` process runs `go infinite` on each new position. It shows win probability (Lichess-style logistic of cp), `M3` for mates, and the numeric score, from the perspective of the bottom side. It has a toggle and is off by default in timed games vs Andy, where it would steal CPU from the playing engine. (Andy vs Andy also uses the analysis engine; showing the players' own scores instead is a possible refinement.)
- [x] D8 **Move list and results**: a SAN list where clicking a move views that past position. A result banner with the reason. New game, resign, and takeback (off in timed games).
- [x] D9 **Settings persistence**: the new-game form is remembered in the browser's localStorage.
- [x] D10 **Launcher**: `play.cmd` builds (if needed) and starts the app from the repo. Packaging a standalone app moved to v1.0 (J3).

### v0.5 exit criteria

- [x] Perft and all tests pass in CI (Windows + Linux, every commit).
- [x] Self-play at a short time control: no illegal moves, crashes, or time losses (`tools/selfplay.py`, plus Andy vs Andy at 3 s + 50 ms in the app).
- [x] Every termination reason has a backend test (`position.rs`, `game.rs`) and its own result-banner text.
- [x] A human completes full games in all three modes, timed and endless, with a working eval bar (owner playtest, 2026-12-03).
- [x] Openings vary from game to game.
- [x] Tag `v0.5`, with notes in `CHANGELOG.md`.

---

## v1.0 — A complete chess app and an online bot

### E. Look and feel

- [ ] E1 Selectable open-source piece sets (cburnett + 1–2 more).
- [ ] E2 **Board themes** via CSS variables:
  - **Green**: light `#EEEED2`, dark `#769656`.
  - **Wood**: light `#F0D9B5`, dark `#B58863`, with an optional open-source wood texture.
- [ ] E3 **Sounds**: move, capture, check, castle, promotion, game start/end, low time. Volume and mute.
- [ ] E4 **Preferences**: coordinates, highlights, animation speed, drag vs click, premoves, light/dark app theme.
- [ ] E5 Responsive layout and keyboard shortcuts (←/→ to navigate, F to flip).

### F. Game features

- [ ] F1 **New-game dialog**: mode, side, timed or endless, strength.
- [ ] F2 **Strength levels**: depth or node limits plus controlled randomness among the top MultiPV moves.
- [ ] F3 Resign, abort, **draw offers** (Andy decides from eval and material), configurable takebacks.
- [ ] F4 Low-time warning and an increment indicator.
- [ ] F5 **PGN** import/export, copy/load **FEN**, a **position editor**.
- [ ] F6 **Opening name** display, from `lichess-org/chess-openings`.
- [ ] F7 A local game library.

### G. Analysis

- [ ] G1 **Analysis board**: free moves from any position, mainline plus simple variations.
- [ ] G2 **Engine panel**: MultiPV 1–5 with depth and nps, a best-move arrow, user arrows and circles.
- [ ] G3 **Post-game review**: an eval graph and inaccuracy / mistake / blunder labels with jump-to-move.

### H. Engine work for v1.0

- [ ] H1 MultiPV, `hashfull`, `seldepth`, `currmove`.
- [ ] H2 Strength limiting (for F2).
- [ ] H3 Robustness under rapid `position` / `go infinite` / `stop` churn.

### I. Online: Lichess BOT (side quest, do later; self-hosted engine, Lichess's UI)

Players use Lichess's own website. We host only the `andy` + lichess-bot process, which needs outbound connections only (no server, domain, or open ports). The bot can go live any time after Phase C, since it doesn't depend on our app.

- [ ] I1 **Setup guide** (`.docs/lichess-bot.md`): use a fresh Lichess account with **no games played**, create a token with the `bot:play` scope, and upgrade the account to BOT (this is **irreversible**).
- [ ] I2 lichess-bot config template committed without the token; the token comes from an env var or a gitignored `.env`.
- [ ] I3 **Hosting** on a home PC or a small Linux VPS, with a Linux build from CI, a systemd service, and logs.
- [ ] I4 **Challenge policy**: accepted time controls, rated and casual, 1 game at a time, the `varied` book, a higher `Move Overhead` for network lag.
- [ ] I5 A "Play online" button in the app that opens the bot's Lichess profile.
- **Out of scope:** a game server for human-vs-human play (users go to lichess.org or chess.com), and chess.com bots (no public bot API, and engine use there breaks its fair-play rules).

### J. Quality and release

- [ ] J1 Frontend and backend tests, plus an e2e smoke test.
- [ ] J2 i18n (optional): English and Vietnamese.
- [ ] J3 **Packaging and releases**: a standalone Windows app (runs without Rust or Node: both binaries, the UI, and the book; a first `tools/package.ps1` existed in commit `2007ab1`), a desktop window/installer if feasible (D3), and a Linux `andy` binary, all on GitHub Releases.

### v1.0 exit criteria

- [ ] Every E–H item is done or explicitly deferred here.
- [ ] The Lichess bot has played ≥ 50 unattended games with no crashes or time losses.
- [ ] Tag `v1.0`.

---

## Later versions (sketch only; design each before starting it)

### v1.1 — Match lab (measurement starts here)

- Engine-vs-engine match tooling (fastchess or cutechess-cli), opening suites, and an SPRT script. From here on, every algorithm change is gated by SPRT.
- **Custom match** in the app: Andy vs Andy (different versions or settings) or vs another UCI engine. N games, time control, openings, live results with Elo ± error, PGN output.
- **Self-play data generation** (headless CLI): randomized openings for diversity. Output: positions + search score + result.
- *Open question for the owner:* what "custom match" should cover beyond this.

### v1.2 — Texel tuning

- Refactor the eval into a parameter vector. `andy tune` fits K, then the PSTs and phase weights by gradient descent on quiet labeled positions.
- Optionally add terms first (mobility, pawn structure, passed pawns, king safety, bishop pair).

### v1.3 — Search upgrades

- PVS, aspiration windows, LMR, (reverse) futility pruning, SEE, late move pruning, IIR, possibly Lazy SMP. Each gated by SPRT.

### v2.0 — Learned evaluation (search-guided RL)

- Loop: self-play → label positions with search score blended with the game result → train a small NNUE → plug it into alpha-beta → SPRT against the previous net → repeat.
- Diversity comes from randomized openings and sampling among near-best moves. There is no random-walk exploration; the search is the teacher.
- Trainer: `bullet` (Rust) or PyTorch, decided at the time. Nets and data are stored outside git.

## Risks

- **UI scope creep.** The v0.5 UI stays minimal, and polish goes in v1.0.
- **Time losses.** Hard-limit polling, `Move Overhead`, and short-time-control self-play (C9).
- **CPU contention** between the eval bar engine and the playing engine (D7).
- **Lichess token leakage.** Env or gitignored file only.
