# Andy

Andy is a chess engine and chess app written in Rust. It's a rewrite of an older Python project. That version (pygame + python-chess) is preserved on the [`legacy`](../../tree/legacy) branch and tagged `v0.0`.

**Status:** v0.5. The engine (alpha-beta search, transposition table, quiescence, time management, opening book, pondering, UCI) and a browser-based app are playable.

## Play

Requires stable Rust ([rustup](https://rustup.rs)) and Node.js (for building the UI).

On Windows, double-click `play.cmd`. To let others on the same Wi-Fi or network play too (each on their own game, from a phone or computer), double-click `play-lan.cmd` and share the address it prints. Allow `andy-app` on private networks if Windows asks. Elsewhere:

```
cd app/ui && npm install && npm run build && cd ../..
cargo run --release -p andy-app
```

The app opens `http://127.0.0.1:7700` with these modes:

- You vs Andy, two players, or Andy vs Andy.
- Timed games (presets or custom, with increment) or endless games with a think-time setting and a "Move now" button.
- An optional eval bar.
- Pondering: Andy thinks on your time.
- Game review: every move is rated and explained in plain language (hanging pieces, missed wins, checkmate threats, forks, opening tips), with arrows for your move and the better one.
- Play from here: try any position from a reviewed game against Andy, then go back to the game.
- Material difference shown next to each player.

The engine also works in any UCI chess GUI: point the GUI at `target/release/andy`.

## Engine tools

```
cargo test --workspace
andy bench                   # fixed-depth search signature + speed
andy search <depth> [fen]    # search a position and print each iteration
andy eval [fen]              # static evaluation, term by term
andy review <uci moves...>   # rate and explain every move of a game
andy perft <depth> [fen]     # move generation check (also: divide)
andy book <file> [fen]       # list opening book moves
```

## Layout

| Path | Contents |
|---|---|
| `crates/engine` | `andy-engine`: rules via [shakmaty](https://crates.io/crates/shakmaty), evaluation, search, transposition table, time management, Polyglot book |
| `crates/coach` | `andy-coach`: game review, move classification, explanations |
| `crates/uci` | `andy-uci`: UCI protocol parsing (both directions) |
| `crates/cli` | `andy`: the engine binary |
| `crates/app` | `andy-app`: game/clock/engine backend and local web server |
| `app/ui` | Browser UI (TypeScript, [chessground](https://github.com/lichess-org/chessground)) |
| `assets/` | Opening book |
| `tools/` | `selfplay.py` stress test |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). The board UI uses chessground (GPL-3.0) and its cburnett piece set by Colin M.L. Burnett (GPLv2+/GFDL/BSD).
