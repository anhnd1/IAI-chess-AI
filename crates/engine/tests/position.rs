use andy_engine::shakmaty::Color;
use andy_engine::{GameEnd, Position, Termination};

fn play_all(pos: &mut Position, moves: &str) {
    for m in moves.split_whitespace() {
        pos.play_uci(m).unwrap_or_else(|e| panic!("{e}"));
    }
}

fn draw(reason: Termination) -> Option<GameEnd> {
    Some(GameEnd {
        winner: None,
        reason,
    })
}

#[test]
fn keys_are_polyglot_compatible() {
    // Test vector from the Polyglot book format specification.
    assert_eq!(Position::startpos().key(), 0x463b_9618_1691_fc9c);
    let mut pos = Position::startpos();
    pos.play_uci("e2e4").unwrap();
    assert_eq!(pos.key(), 0x823c_9b50_fd11_4196);
}

#[test]
fn incremental_keys_match_from_scratch() {
    let mut pos = Position::startpos();
    play_all(
        &mut pos,
        "e2e4 d7d5 e4e5 f7f5 e5f6 g8f6 g1f3 c8g4 f1e2 b8c6 e1g1 d8d6 b2b4 e8c8 b4b5 c6e5",
    );
    while pos.ply() > 0 {
        let fresh = Position::from_fen(&pos.fen()).unwrap();
        assert_eq!(
            pos.key(),
            fresh.key(),
            "after ply {}: {}",
            pos.ply(),
            pos.fen()
        );
        pos.undo();
    }
}

#[test]
fn undo_restores_position() {
    let mut pos = Position::startpos();
    let (fen, key) = (pos.fen(), pos.key());
    pos.play_uci("g1f3").unwrap();
    assert!(pos.undo());
    assert_eq!((pos.fen(), pos.key()), (fen, key));
    assert!(!pos.undo(), "cannot undo past the root");
}

#[test]
fn rejects_bad_input() {
    assert!(Position::from_fen("not a fen").is_err());
    let mut pos = Position::startpos();
    assert!(pos.play_uci("e2e5").is_err());
    assert!(pos.play_uci("zz").is_err());
    assert_eq!(pos.ply(), 0);
}

#[test]
fn threefold_repetition() {
    let mut pos = Position::startpos();
    play_all(&mut pos, "g1f3 g8f6 f3g1 f6g8");
    assert_eq!(pos.repetitions(), 2);
    assert!(pos.is_repetition());
    assert_eq!(pos.game_end(), None);
    play_all(&mut pos, "g1f3 g8f6 f3g1 f6g8");
    assert_eq!(pos.repetitions(), 3);
    assert_eq!(pos.game_end(), draw(Termination::ThreefoldRepetition));
}

/// Catches L2: same piece placement but different castling rights is a different
/// position, so it must not count as a repetition.
#[test]
fn castling_rights_are_part_of_repetition() {
    let mut pos = Position::startpos();
    let start_key = pos.key();
    play_all(&mut pos, "g1f3 g8f6 h1g1 h8g8 g1h1 g8h8 f3g1 f6g8");
    assert_ne!(pos.key(), start_key, "kingside castling rights are gone");
    assert_eq!(pos.repetitions(), 1);
    play_all(&mut pos, "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8");
    assert_eq!(pos.game_end(), draw(Termination::ThreefoldRepetition));
}

#[test]
fn checkmate() {
    let mut pos = Position::from_fen("6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1").unwrap();
    pos.play_uci("d1d8").unwrap();
    assert_eq!(
        pos.game_end(),
        Some(GameEnd {
            winner: Some(Color::White),
            reason: Termination::Checkmate
        })
    );
}

#[test]
fn stalemate() {
    let pos = Position::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
    assert_eq!(pos.game_end(), draw(Termination::Stalemate));
}

#[test]
fn insufficient_material() {
    let pos = Position::from_fen("8/8/8/4k3/8/8/8/4KB2 w - - 0 1").unwrap();
    assert_eq!(pos.game_end(), draw(Termination::InsufficientMaterial));
}

#[test]
fn fifty_move_rule_but_mate_takes_precedence() {
    let fen = "7k/8/6K1/8/8/8/8/R7 w - - 99 80";
    let mut pos = Position::from_fen(fen).unwrap();
    pos.play_uci("a1a2").unwrap();
    assert_eq!(pos.game_end(), draw(Termination::FiftyMoveRule));

    let mut pos = Position::from_fen(fen).unwrap();
    pos.play_uci("a1a8").unwrap();
    assert_eq!(
        pos.game_end().map(|e| e.reason),
        Some(Termination::Checkmate)
    );
}

/// Catches L1: the legacy null-move key dropped the piece on a1.
#[test]
fn null_move_key_is_exact() {
    let mut pos = Position::startpos();
    pos.play_uci("e2e4").unwrap();
    let before = pos.key();
    pos.play_null();
    assert_eq!(pos.turn(), Color::White);
    assert_eq!(pos.key(), Position::from_fen(&pos.fen()).unwrap().key());
    assert!(pos.undo());
    assert_eq!(pos.key(), before);
}

/// The null-move zugzwang guard (L4) relies on this.
#[test]
fn non_pawn_material() {
    let pos = Position::from_fen("8/5k2/3p4/1p1Pp2p/pP2Pp1P/P4P1K/8/8 w - - 0 1").unwrap();
    assert!(!pos.has_non_pawn_material(Color::White));
    let pos = Position::from_fen("8/5k2/8/8/8/8/8/4K1N1 w - - 0 1").unwrap();
    assert!(pos.has_non_pawn_material(Color::White));
    assert!(!pos.has_non_pawn_material(Color::Black));
}

#[test]
fn ongoing_game_has_no_result() {
    assert_eq!(Position::startpos().game_end(), None);
}
