# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Orientation

- **Andy** is a Rust chess engine plus desktop app. The plan is in [.docs/ROADMAP.md](.docs/ROADMAP.md). Find your task there before starting, and tick its box when it lands. If scope changes, edit the roadmap rather than drifting from it.
- The old Python version (v0.0) is frozen on branch `legacy` (tag `v0.0`). Its analysis and defect list (`L1`…`L17`) are in [.docs/legacy-v0.0.md](.docs/legacy-v0.0.md). Read the relevant defects before porting search or eval code; view old files with `git show legacy:<path>`.

## Rules

- Never commit to the `legacy` branch.
- Chess rules come from shakmaty only. Don't hand-roll move generation, and don't let the UI re-implement rules.
- Every fixed `L`-defect gets a test that would have caught it. Perft must stay green.
- Keep the engine deterministic: no global mutable state, and seed every RNG.
- Use open-source assets only (pieces, sounds, books, opening names).
- Lichess tokens live only in env vars or a gitignored `.env`.

## Commands

This machine has no MSVC Build Tools (C: is nearly full, so don't install anything to C:). Rust uses the GNU toolchain with MinGW-w64 at `D:\mingw64\bin`; `windows-sys` needs its `dlltool`/`as`. Node is portable at `D:\nodejs`. All three are on the user PATH; a shell started before that change may need `$env:Path = "$env:USERPROFILE\.cargo\bin;D:\mingw64\bin;D:\nodejs;$env:Path"`.

```
cargo build --release                                   # target/release/andy(.exe) and andy-app(.exe)
cargo test --workspace                                  # all tests (fast perft subset)
cargo test -p andy-engine --test perft divide_sums      # a single test by name filter
cargo test --release -p andy-engine --test perft -- --ignored   # full perft suite (~3 s)
cargo clippy --workspace --all-targets -- -D warnings   # CI runs fmt --check, clippy, test
cargo run --release -p andy                             # UCI mode (what chess GUIs launch)
cargo run --release -p andy -- bench                    # node count + nps; node count changes = behavior changed
cargo run --release -p andy -- search 6 [fen]           # print each iteration + bestmove
cargo run --release -p andy -- perft 5 [fen]            # also: divide
cargo run --release -p andy -- book assets/books/final-book.bin [fen]
python tools/selfplay.py --engine target/release/andy.exe --games 10 --tc 5+0.05   # needs `pip install chess`
```

App (`crates/app` backend + `app/ui` frontend):

```
cd app/ui; npm install; npm run build; cd ../..         # UI -> app/ui/dist (needed before running andy-app)
cargo run --release -p andy-app                         # serves http://127.0.0.1:7700 and opens the browser
cd app/ui; npm run dev                                  # hot-reload UI; proxies /ws to a running andy-app
cd app/ui; npm run check                                # TypeScript type check
play.cmd                                                # build if needed + start the app
powershell -File tools\package.ps1 [-TargetDir target\check]   # self-contained zip in target\package
```

`target\release\andy*.exe` is locked while the app is running (the user may be playing); build into another `--target-dir` (e.g. `target\check`) instead of killing it. `ANDY_LOG_UCI=1` makes `andy-app` log all UCI traffic except `info` lines to stderr.

- The search's `stop` flag is never cleared by `Searcher::search`; callers reset it before starting a search (see `crates/cli/src/uci.rs`).
- `andy-app` launches `andy` from its own directory, so build both in the same profile. Game rules, clocks, and engine control live in the backend (`crates/app/src/session.rs` is the single actor that owns them); the browser only renders state. The JSON protocol is mirrored in `app/ui/src/protocol.ts`, so keep both in sync.
