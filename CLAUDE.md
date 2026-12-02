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
- Don't add assets without recording their source and license next to them (see `assets/books/LICENSE.md`).
- Lichess tokens live only in env vars or a gitignored `.env`.

## Commands

On this machine, Rust uses the GNU toolchain (no MSVC Build Tools are installed). If `cargo` isn't on PATH, it's in `%USERPROFILE%\.cargo\bin`.

```
cargo build --release                                   # binary: target/release/andy(.exe)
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

The search's `stop` flag is never cleared by `Searcher::search`; callers reset it before starting a search (see `crates/cli/src/uci.rs`).
