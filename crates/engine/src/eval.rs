//! Static evaluation: tapered piece-square tables.
//!
//! The middlegame and endgame scores are blended linearly by game phase
//! (knight/bishop = 1, rook = 2, queen = 4; 24 = all pieces on board). This replaces
//! the legacy hard switch at a material threshold (defect L7).

use shakmaty::{Chess, Color, Position as _, Role};

use crate::pst::{PST_EG, PST_MG};

/// Phase weight per role (pawn, knight, bishop, rook, queen, king).
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];
/// Phase of the starting position; more material (promotions) is clamped to this.
pub const MAX_PHASE: i32 = 24;

/// Evaluation in centipawns from the side to move's point of view.
pub fn evaluate(pos: &Chess) -> i32 {
    let white = evaluate_white(pos);
    if pos.turn() == Color::White {
        white
    } else {
        -white
    }
}

/// Evaluation in centipawns from White's point of view.
pub fn evaluate_white(pos: &Chess) -> i32 {
    let board = pos.board();
    let (mut mg, mut eg, mut phase) = (0, 0, 0);
    for color in [Color::White, Color::Black] {
        let (sign, flip) = match color {
            Color::White => (1, 56),
            Color::Black => (-1, 0),
        };
        for role in Role::ALL {
            let r = role as usize - 1;
            for sq in board.by_piece(role.of(color)) {
                let i = sq.to_usize() ^ flip;
                mg += sign * PST_MG[r][i];
                eg += sign * PST_EG[r][i];
                phase += PHASE_WEIGHT[r];
            }
        }
    }
    let phase = phase.min(MAX_PHASE);
    (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::fen::Fen;
    use shakmaty::{CastlingMode, EnPassantMode, FromSetup};

    fn chess(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap()
    }

    fn mirrored(pos: &Chess) -> Chess {
        let mut setup = pos.to_setup(EnPassantMode::Always);
        setup.mirror();
        Chess::from_setup(setup, CastlingMode::Standard).unwrap()
    }

    const POSITIONS: [&str; 6] = [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        "rnbqkb1r/ppp2ppp/4pn2/3p4/3PP3/2N5/PPP2PPP/R1BQKBNR b KQkq - 1 4",
        "8/5k2/3p4/1p1Pp2p/pP2Pp1P/P4P1K/8/8 b - - 99 50",
    ];

    #[test]
    fn startpos_is_balanced() {
        assert_eq!(evaluate(&Chess::default()), 0);
    }

    /// Catches L17: the legacy White tables had ranks 4/5 unswapped, so a piece and its
    /// mirror image were valued differently.
    #[test]
    fn color_mirror_symmetry() {
        for fen in POSITIONS {
            let pos = chess(fen);
            assert_eq!(evaluate(&pos), evaluate(&mirrored(&pos)), "{fen}");
        }
    }

    /// Catches L7: removing one pawn (no phase change) must change the score by that
    /// pawn's own blended value only, never by revaluing the whole board.
    #[test]
    fn removing_a_pawn_changes_only_its_own_value() {
        // White pawn on e4 (index e4 ^ 56 in the tables); phase = 2 * (R 2 + B 1 + Q 4) = 14.
        let with = chess("r1bqk3/8/8/8/4P3/8/8/R1BQK3 w - - 0 1");
        let without = chess("r1bqk3/8/8/8/8/8/8/R1BQK3 w - - 0 1");
        let i = shakmaty::Square::E4.to_usize() ^ 56;
        let pawn = (PST_MG[0][i] * 14 + PST_EG[0][i] * 10) / MAX_PHASE;
        let delta = evaluate_white(&with) - evaluate_white(&without);
        assert!(
            (delta - pawn).abs() <= 1,
            "delta {delta}, pawn value {pawn}"
        );
    }

    #[test]
    fn side_to_move_perspective() {
        let pos = chess("4k3/8/8/8/8/8/8/3QK3 w - - 0 1");
        assert!(evaluate(&pos) > 800);
        let pos = chess("4k3/8/8/8/8/8/8/3QK3 b - - 0 1");
        assert!(evaluate(&pos) < -800);
    }
}
