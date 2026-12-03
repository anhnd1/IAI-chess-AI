# Andy

Andy is a chess engine and chess app written in Rust. It's a rewrite of an older Python project. That version (pygame + python-chess) is preserved on the [`legacy`](../../tree/legacy) branch and tagged `v0.0`.

**Status:** v0.5 in progress. The engine (alpha-beta search, transposition table, quiescence, time management, opening book, UCI) and a browser-based app are playable. See the [roadmap](.docs/ROADMAP.md).

## Play

Requires stable Rust ([rustup](https://rustup.rs)) and Node.js (for building the UI).

On Windows, double-click `play.cmd`. Elsewhere:

```
cd app/ui && npm install && npm run build && cd ../..
cargo run --release -p andy-app
```

`powershell -File tools\package.ps1` builds a self-contained zip in `target\package`. Unzip it on any 64-bit Windows and double-click `andy-app.exe`.

The app opens `http://127.0.0.1:7700` with these modes:

- You vs Andy, two players, or Andy vs Andy.
- Timed games (presets or custom, with increment) or endless games with a think-time setting and a "Move now" button.
- An optional eval bar.
- Pondering: Andy thinks on your time.

The engine also works in any UCI chess GUI: point the GUI at `target/release/andy`.

## Engine tools

```
cargo test --workspace
andy bench                   # fixed-depth search signature + speed
andy search <depth> [fen]    # search a position and print each iteration
andy perft <depth> [fen]     # move generation check (also: divide)
andy book <file> [fen]       # list opening book moves
```

## Layout

| Path | Contents |
|---|---|
| `crates/engine` | `andy-engine`: rules via [shakmaty](https://crates.io/crates/shakmaty), evaluation, search, transposition table, time management, Polyglot book |
| `crates/uci` | `andy-uci`: UCI protocol parsing (both directions) |
| `crates/cli` | `andy`: the engine binary |
| `crates/app` | `andy-app`: game/clock/engine backend and local web server |
| `app/ui` | Browser UI (TypeScript, [chessground](https://github.com/lichess-org/chessground)) |
| `assets/` | Opening book (with its license note) |
| `tools/` | `selfplay.py` stress test |
| `.docs/` | Roadmap and design notes |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). The board UI uses chessground (GPL-3.0) and its cburnett piece set by Colin M.L. Burnett (GPLv2+/GFDL/BSD).
