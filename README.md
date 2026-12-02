# Andy

Andy is a chess engine and desktop chess app written in Rust. It's a rewrite of an older Python project. That version (pygame + python-chess) is preserved on the [`legacy`](../../tree/legacy) branch and tagged `v0.0`.

**Status:** early v0.5 development. The Rust workspace and perft-verified move generation are in place. Search, UCI, and the app are next. See the [roadmap](.docs/ROADMAP.md).

## Building

Requires stable Rust ([rustup](https://rustup.rs)).

```
cargo build --release
cargo test --workspace
```

```
andy perft <depth> [fen]     # count legal move paths
andy divide <depth> [fen]    # per-root-move breakdown
```

## Layout

| Path | Contents |
|---|---|
| `crates/engine` | `andy-engine`: engine core (rules via [shakmaty](https://crates.io/crates/shakmaty), search, eval) |
| `crates/uci` | `andy-uci`: UCI protocol support |
| `crates/cli` | `andy`: the engine binary |
| `assets/` | Opening books, piece sets, sounds (each with its license) |
| `tests/data/` | Test suites (perft, …) |
| `.docs/` | Roadmap and design notes |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
