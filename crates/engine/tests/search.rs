use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use andy_engine::shakmaty::{CastlingMode, Move};
use andy_engine::{Clock, Limits, Position, Score, SearchResult, Searcher};

fn depth(d: u32) -> Limits {
    Limits {
        depth: Some(d),
        ..Limits::default()
    }
}

fn search(fen: &str, limits: Limits) -> SearchResult {
    let mut pos = Position::from_fen(fen).unwrap();
    Searcher::new().search(&mut pos, limits, |_| {})
}

fn uci(m: Option<Move>) -> String {
    m.map(|m| m.to_uci(CastlingMode::Standard).to_string())
        .unwrap_or_default()
}

const MIDDLEGAMES: [&str; 4] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "rnbqkb1r/ppp2ppp/4pn2/3p4/3PP3/2N5/PPP2PPP/R1BQKBNR b KQkq - 1 4",
];

#[test]
fn finds_mate_in_one() {
    let r = search("6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1", depth(4));
    assert_eq!(uci(r.best_move), "d1d8");
    assert_eq!(r.score, Score::Mate(1));
}

#[test]
fn finds_mate_in_two() {
    // Morphy: 1. Ra6! bxa6 2. b7#
    let r = search("kbK5/pp6/1P6/8/8/8/8/R7 w - - 0 1", depth(6));
    assert_eq!(uci(r.best_move), "a1a6");
    assert_eq!(r.score, Score::Mate(2));
}

/// A zugzwang test for null-move pruning: only 1.Rf1! (giving up the rook to put
/// Black in zugzwang) holds. A null move that "passes" here would misjudge it.
#[test]
fn zugzwang_is_not_hidden_by_null_move() {
    let r = search("8/8/p1p5/1p5p/1P5p/8/PPP2K1p/4R1rk w - - 0 1", depth(16));
    assert_eq!(uci(r.best_move), "e1f1");
}

fn best_with_contempt(fen: &str, moves: &str, contempt: i32, d: u32) -> String {
    let mut pos = Position::from_fen(fen).unwrap();
    for m in moves.split_whitespace() {
        pos.play_uci(m).unwrap();
    }
    let mut searcher = Searcher::new();
    searcher.set_contempt(contempt);
    uci(searcher.search(&mut pos, depth(d), |_| {}).best_move)
}

/// After 1.Nf3 Nf6 2.Ng1, 2...Ng8 repeats the start position. In an equal position
/// Andy avoids the draw with contempt, and heads for it when it values draws.
#[test]
fn contempt_avoids_a_draw_in_an_equal_position() {
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let line = "g1f3 g8f6 f3g1";
    assert_ne!(best_with_contempt(start, line, 50, 5), "f6g8");
    assert_eq!(best_with_contempt(start, line, -200, 5), "f6g8");
}

/// A queen down, Black can repeat the position with Kg8. Contempt makes a draw
/// slightly bad, but losing is much worse: Andy takes the draw.
#[test]
fn contempt_still_takes_a_draw_when_losing() {
    let fen = "6k1/5ppp/5n2/8/8/8/5PPP/3Q2K1 w - - 0 1";
    assert_eq!(best_with_contempt(fen, "g1h1 g8h8 h1g1", 20, 5), "h8g8");
}

/// With flat mate scores every mate looks the same. Here Qg7# mates at
/// once while slower mates exist too; the shortest must be preferred.
#[test]
fn prefers_the_shortest_mate() {
    let r = search("7k/8/5KQ1/8/8/8/8/8 w - - 0 1", depth(6));
    assert_eq!(r.score, Score::Mate(1), "{}", uci(r.best_move));
}

#[test]
fn reports_being_mated() {
    // Black's only move is Kg8, then Ra8#.
    let r = search("7k/8/6K1/8/8/8/8/R7 b - - 0 1", depth(4));
    assert_eq!(uci(r.best_move), "h8g8");
    assert_eq!(r.score, Score::Mate(-1));
}

#[test]
fn terminal_roots() {
    let r = search("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", depth(4));
    assert_eq!((r.best_move, r.score), (None, Score::Cp(0)), "stalemate");
    let r = search("3R2k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1", depth(4));
    assert_eq!((r.best_move, r.score), (None, Score::Mate(0)), "checkmated");
}

/// The horizon effect: at depth 1 without quiescence, Qxd5 wins a pawn;
/// with quiescence it is seen to lose the queen to exd5.
#[test]
fn quiescence_sees_the_recapture() {
    let r = search("4k3/8/4p3/3p4/8/8/8/3QK3 w - - 0 1", depth(1));
    assert_ne!(uci(r.best_move), "d1d5");
}

/// Threefold repetition is a draw inside the search. Black is a queen
/// down; Ng8 repeats the position a third time, which the search must see as a draw.
#[test]
fn seeks_a_repetition_when_losing() {
    let mut pos =
        Position::from_fen("rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap();
    for m in "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1".split_whitespace() {
        pos.play_uci(m).unwrap();
    }
    let r = Searcher::new().search(&mut pos, depth(4), |_| {});
    assert_eq!(uci(r.best_move), "f6g8");
    assert_eq!(r.score, Score::Cp(0));
}

/// The side that is winning must avoid the repetition instead.
#[test]
fn avoids_a_repetition_when_winning() {
    let mut pos =
        Position::from_fen("rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap();
    for m in "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6".split_whitespace() {
        pos.play_uci(m).unwrap();
    }
    let r = Searcher::new().search(&mut pos, depth(4), |_| {});
    assert_ne!(uci(r.best_move), "f3g1");
    assert!(matches!(r.score, Score::Cp(cp) if cp > 500));
}

/// A check on the last ply must be resolved, not statically evaluated.
/// The legacy engine scored Qh7+ by its static eval and missed Kxh7.
#[test]
fn resolves_a_check_at_the_horizon() {
    let r = search("6k1/5pp1/7p/8/8/3Q4/5PPP/6K1 w - - 0 1", depth(1));
    assert_ne!(uci(r.best_move), "d3h7");
}

#[test]
fn depth_is_counted_from_the_root() {
    let r = search(MIDDLEGAMES[0], depth(1));
    assert_eq!(r.depth, 1);
    assert_eq!(r.pv.len(), 1);
}

/// No hidden global state, so fresh searchers give identical results.
#[test]
fn deterministic() {
    for fen in MIDDLEGAMES {
        let a = search(fen, depth(6));
        let b = search(fen, depth(6));
        assert_eq!(
            (a.best_move, a.score, a.nodes),
            (b.best_move, b.score, b.nodes)
        );
    }
    let mut searcher = Searcher::new();
    let mut pos = Position::from_fen(MIDDLEGAMES[1]).unwrap();
    let a = searcher.search(&mut pos, depth(6), |_| {});
    searcher.clear();
    let b = searcher.search(&mut pos, depth(6), |_| {});
    assert_eq!((a.best_move, a.nodes), (b.best_move, b.nodes));
}

#[test]
fn pv_is_legal_and_starts_with_best_move() {
    for fen in MIDDLEGAMES {
        let r = search(fen, depth(6));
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
    Searcher::new().search(&mut pos, depth(4), |info| depths.push(info.depth));
    assert_eq!(depths, [1, 2, 3, 4]);
}

#[test]
fn node_limit_is_respected() {
    let r = search(
        MIDDLEGAMES[1],
        Limits {
            nodes: Some(5_000),
            ..Limits::default()
        },
    );
    assert!(r.nodes <= 5_001, "{} nodes", r.nodes);
    assert!(r.best_move.is_some());
}

#[test]
fn movetime_is_respected() {
    let start = Instant::now();
    let r = search(
        MIDDLEGAMES[1],
        Limits {
            movetime: Some(Duration::from_millis(200)),
            ..Limits::default()
        },
    );
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(400), "{elapsed:?}");
    assert!(r.best_move.is_some());
}

/// A nearly flagged clock must produce a move before the flag falls.
/// (The planned budget is a fraction of this; the bound leaves room for a busy CI.)
#[test]
fn clock_is_respected_even_when_low() {
    for remaining_ms in [200, 1_000] {
        let start = Instant::now();
        let r = search(
            MIDDLEGAMES[2],
            Limits {
                clock: Some(Clock {
                    remaining: Duration::from_millis(remaining_ms),
                    ..Clock::default()
                }),
                move_overhead: Duration::from_millis(10),
                ..Limits::default()
            },
        );
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(remaining_ms * 3 / 4),
            "{remaining_ms} ms left, used {elapsed:?}"
        );
        assert!(r.best_move.is_some());
    }
}

#[test]
fn forced_move_is_instant_on_a_clock() {
    // Black is in check with a single legal move.
    let start = Instant::now();
    let r = search(
        "7k/8/6K1/8/8/8/8/R7 b - - 0 1",
        Limits {
            clock: Some(Clock {
                remaining: Duration::from_secs(60),
                ..Clock::default()
            }),
            ..Limits::default()
        },
    );
    assert_eq!(uci(r.best_move), "h8g8");
    // A normal budget here would be over 2 s; anything near-instant proves the shortcut.
    assert!(start.elapsed() < Duration::from_millis(300));
}

/// While pondering, time limits are on hold; `ponderhit` starts the clock from then.
#[test]
fn pondering_holds_the_clock_until_ponderhit() {
    let mut searcher = Searcher::new();
    let ponder = searcher.ponder_handle();
    ponder.store(true, Ordering::Relaxed);
    let start = Instant::now();
    let handle = std::thread::spawn(move || {
        let mut pos = Position::from_fen(MIDDLEGAMES[2]).unwrap();
        let limits = Limits {
            movetime: Some(Duration::from_millis(100)),
            ..Limits::default()
        };
        let r = searcher.search(&mut pos, limits, |_| {});
        (r, Instant::now())
    });
    std::thread::sleep(Duration::from_millis(400));
    assert!(!handle.is_finished(), "a 100 ms search must keep pondering");
    let hit = Instant::now();
    ponder.store(false, Ordering::Relaxed);
    let (r, done) = handle.join().unwrap();
    assert!(r.best_move.is_some());
    assert!(
        done - hit < Duration::from_millis(300),
        "{:?} after ponderhit",
        done - hit
    );
    assert!(done - start >= Duration::from_millis(400));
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
    stop.store(true, Ordering::Relaxed);
    let r = handle.join().unwrap();
    assert!(r.best_move.is_some());
}
