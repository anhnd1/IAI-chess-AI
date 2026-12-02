//! Perft against the standard suite in `tests/data/perft.epd`.
//! Fast depths run by default; the full suite is `cargo test -- --ignored`.

use andy_engine::perft::{divide, perft};
use shakmaty::{CastlingMode, Chess, fen::Fen};

/// Node budget for the default (CI) run; deeper entries are skipped.
const FAST_NODE_LIMIT: u64 = 5_000_000;

struct Case {
    fen: String,
    expected: Vec<(u32, u64)>,
}

fn load_suite() -> Vec<Case> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/data/perft.epd");
    let text = std::fs::read_to_string(path).expect("read perft.epd");
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut parts = line.split(';');
            let fen = parts.next().unwrap().trim().to_owned();
            let expected = parts
                .map(|p| {
                    let (d, n) = p.trim().split_once(' ').expect("`Dn count`");
                    (d[1..].parse().unwrap(), n.parse().unwrap())
                })
                .collect();
            Case { fen, expected }
        })
        .collect()
}

fn position(fen: &str) -> Chess {
    fen.parse::<Fen>()
        .unwrap()
        .into_position(CastlingMode::Standard)
        .unwrap()
}

fn run(node_limit: u64) {
    for case in load_suite() {
        let pos = position(&case.fen);
        for &(depth, nodes) in &case.expected {
            if nodes > node_limit {
                continue;
            }
            assert_eq!(perft(&pos, depth), nodes, "{} depth {depth}", case.fen);
        }
    }
}

#[test]
fn perft_suite_fast() {
    run(FAST_NODE_LIMIT);
}

#[test]
#[ignore = "slow: full perft suite"]
fn perft_suite_full() {
    run(u64::MAX);
}

#[test]
fn divide_sums_to_perft() {
    let pos = position("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1");
    let parts = divide(&pos, 3);
    assert_eq!(parts.len(), 48);
    assert_eq!(parts.iter().map(|(_, n)| n).sum::<u64>(), perft(&pos, 3));
}
