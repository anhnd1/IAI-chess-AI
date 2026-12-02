use std::time::{Duration, Instant};

use andy_engine::eval::evaluate;
use andy_engine::search::{INFINITY, MATE};
use andy_engine::shakmaty::{CastlingMode, Move};
use andy_engine::{Limits, Position, Score, SearchResult, Searcher};

fn search_depth(fen: &str, depth: u32) -> SearchResult {
    let mut pos = Position::from_fen(fen).unwrap();
    Searcher::new().search(
        &mut pos,
        Limits {
            depth: Some(depth),
            ..Limits::default()
        },
        |_| {},
    )
}

fn uci(m: Option<Move>) -> String {
    m.map(|m| m.to_uci(CastlingMode::Standard).to_string())
        .unwrap_or_default()
}

/// Plain minimax (no pruning) with the same leaf and terminal scoring as the search.
fn minimax(pos: &mut Position, depth: u32, ply: i32) -> i32 {
    let moves = pos.legal_moves();
    if moves.is_empty() {
        return if pos.is_check() { -MATE + ply } else { 0 };
    }
    if depth == 0 {
        return evaluate(pos.chess());
    }
    let mut best = -INFINITY;
    for &m in moves.iter() {
        pos.play(m);
        best = best.max(-minimax(pos, depth - 1, ply + 1));
        pos.undo();
    }
    best
}

const MIDDLEGAMES: [&str; 4] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "rnbqkb1r/ppp2ppp/4pn2/3p4/3PP3/2N5/PPP2PPP/R1BQKBNR b KQkq - 1 4",
];

#[test]
fn alpha_beta_matches_minimax() {
    for fen in MIDDLEGAMES {
        let result = search_depth(fen, 3);
        let mut pos = Position::from_fen(fen).unwrap();
        let expected = Score::from_internal(minimax(&mut pos, 3, 0));
        assert_eq!(result.score, expected, "{fen}");
    }
}

#[test]
fn finds_mate_in_one() {
    let r = search_depth("6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1", 4);
    assert_eq!(uci(r.best_move), "d1d8");
    assert_eq!(r.score, Score::Mate(1));
}

#[test]
fn finds_mate_in_two() {
    // Morphy: 1. Ra6! bxa6 2. b7#
    let r = search_depth("kbK5/pp6/1P6/8/8/8/8/R7 w - - 0 1", 5);
    assert_eq!(uci(r.best_move), "a1a6");
    assert_eq!(r.score, Score::Mate(2));
}

#[test]
fn reports_being_mated() {
    // Black's only move is Kg8, then Ra8#.
    let r = search_depth("7k/8/6K1/8/8/8/8/R7 b - - 0 1", 4);
    assert_eq!(uci(r.best_move), "h8g8");
    assert_eq!(r.score, Score::Mate(-1));
}

#[test]
fn terminal_roots() {
    let r = search_depth("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", 4);
    assert_eq!((r.best_move, r.score), (None, Score::Cp(0)), "stalemate");
    let r = search_depth("3R2k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1", 4);
    assert_eq!((r.best_move, r.score), (None, Score::Mate(0)), "checkmated");
}

/// Depth means plies from the root (the legacy engine searched one ply more than it
/// said): depth 1 = the root plus each root move.
#[test]
fn depth_is_counted_from_the_root() {
    let r = search_depth(
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        1,
    );
    assert_eq!(r.depth, 1);
    assert_eq!(r.pv.len(), 1);
    assert_eq!(r.nodes, 21);
}

/// Catches L15: no hidden global state, so repeated searches are identical.
#[test]
fn deterministic() {
    let fen = MIDDLEGAMES[1];
    let a = search_depth(fen, 4);
    let mut searcher = Searcher::new();
    let mut pos = Position::from_fen(fen).unwrap();
    let limits = Limits {
        depth: Some(4),
        ..Limits::default()
    };
    let b = searcher.search(&mut pos, limits.clone(), |_| {});
    let c = searcher.search(&mut pos, limits, |_| {});
    for r in [&b, &c] {
        assert_eq!(
            (r.best_move, r.score, r.nodes),
            (a.best_move, a.score, a.nodes)
        );
    }
}

#[test]
fn pv_is_legal_and_starts_with_best_move() {
    for fen in MIDDLEGAMES {
        let r = search_depth(fen, 4);
        assert_eq!(r.pv.first().copied(), r.best_move);
        let mut pos = Position::from_fen(fen).unwrap();
        for m in &r.pv {
            assert!(pos.legal_moves().contains(m), "{fen}: illegal PV move");
            pos.play(*m);
        }
    }
}

#[test]
fn iteration_callback_reports_each_depth() {
    let mut pos = Position::startpos();
    let mut depths = Vec::new();
    Searcher::new().search(
        &mut pos,
        Limits {
            depth: Some(3),
            ..Limits::default()
        },
        |info| depths.push(info.depth),
    );
    assert_eq!(depths, [1, 2, 3]);
}

#[test]
fn node_limit_is_respected() {
    let mut pos = Position::from_fen(MIDDLEGAMES[1]).unwrap();
    let r = Searcher::new().search(
        &mut pos,
        Limits {
            nodes: Some(5_000),
            ..Limits::default()
        },
        |_| {},
    );
    assert!(r.nodes <= 5_001, "{} nodes", r.nodes);
    assert!(r.best_move.is_some());
}

#[test]
fn movetime_is_respected() {
    let mut pos = Position::from_fen(MIDDLEGAMES[1]).unwrap();
    let start = Instant::now();
    let r = Searcher::new().search(
        &mut pos,
        Limits {
            movetime: Some(Duration::from_millis(100)),
            ..Limits::default()
        },
        |_| {},
    );
    assert!(start.elapsed() < Duration::from_millis(1_000));
    assert!(r.best_move.is_some());
}

#[test]
fn stop_flag_aborts_search() {
    let mut searcher = Searcher::new();
    let stop = searcher.stop_handle();
    let handle = std::thread::spawn(move || {
        let mut pos = Position::from_fen(MIDDLEGAMES[1]).unwrap();
        searcher.search(&mut pos, Limits::default(), |_| {})
    });
    std::thread::sleep(Duration::from_millis(100));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let r = handle.join().unwrap();
    assert!(r.best_move.is_some());
}
