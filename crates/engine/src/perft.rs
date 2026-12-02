//! Perft: count legal move paths to a fixed depth. Used to prove move generation and
//! make/unmake correct against published numbers (chessprogramming.org "Perft Results").

use shakmaty::{CastlingMode, Chess, Position, uci::UciMove};

/// Number of legal move paths of length `depth` from `pos`.
pub fn perft(pos: &Chess, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let moves = pos.legal_moves();
    if depth == 1 {
        return moves.len() as u64;
    }
    moves
        .iter()
        .map(|&m| {
            let mut child = pos.clone();
            child.play_unchecked(m);
            perft(&child, depth - 1)
        })
        .sum()
}

/// Per-root-move perft counts, for locating a move generation bug by diffing against
/// a reference engine. Requires `depth >= 1`.
pub fn divide(pos: &Chess, depth: u32) -> Vec<(UciMove, u64)> {
    assert!(depth >= 1, "divide needs depth >= 1");
    pos.legal_moves()
        .iter()
        .map(|&m| {
            let mut child = pos.clone();
            child.play_unchecked(m);
            (m.to_uci(CastlingMode::Standard), perft(&child, depth - 1))
        })
        .collect()
}
