//! `andy bench`: search a fixed set of positions to a fixed depth. The total node
//! count is a signature of search behavior (it changes only when the search does);
//! nodes per second tracks speed.

use std::time::{Duration, Instant};

use crate::position::Position;
use crate::search::{Limits, Searcher};

pub const DEFAULT_DEPTH: u32 = 7;

pub const POSITIONS: [&str; 12] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "rnbqkb1r/ppp2ppp/4pn2/3p4/3PP3/2N5/PPP2PPP/R1BQKBNR b KQkq - 1 4",
    "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/3P1N2/PPP2PPP/RNBQK2R w KQkq - 1 5",
    "r2q1rk1/pp2bppp/2n1pn2/3p4/3P1B2/2PBPN2/PP1N1PPP/R2QK2R w KQ - 1 9",
    "8/8/1p6/p1p2k2/P1P2p2/1P3K2/8/8 w - - 0 1",
    "6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1",
    "8/2k5/8/2P5/8/8/5K2/8 w - - 0 1",
];

#[derive(Debug, Clone, Copy)]
pub struct BenchResult {
    pub nodes: u64,
    pub elapsed: Duration,
}

impl BenchResult {
    pub fn nps(&self) -> u64 {
        (self.nodes as f64 / self.elapsed.as_secs_f64().max(1e-9)) as u64
    }
}

/// Runs the bench. Each position gets a fresh searcher, so the node count does not
/// depend on the order of positions or on earlier searches.
pub fn run(depth: u32) -> BenchResult {
    let start = Instant::now();
    let mut nodes = 0;
    for fen in POSITIONS {
        let mut pos = Position::from_fen(fen).expect("bench FENs are valid");
        let limits = Limits {
            depth: Some(depth),
            ..Limits::default()
        };
        nodes += Searcher::new().search(&mut pos, limits, |_| {}).nodes;
    }
    BenchResult {
        nodes,
        elapsed: start.elapsed(),
    }
}
