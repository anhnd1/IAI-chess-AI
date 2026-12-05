//! Pawn terms: passed pawns and pawn structure.

use shakmaty::attacks::pawn_attacks;
use shakmaty::{Bitboard, Board, Color, Role, Square};

use super::{
    DOUBLED, ISOLATED, PASSED_ENEMY_KING, PASSED_FREE, PASSED_OWN_KING, PASSED_PROTECTED,
    PASSED_RANK, PHALANX, S, SUPPORTED, Term, Tracer, W,
};

const FILE_A: u64 = 0x0101_0101_0101_0101;

const fn file_mask(file: usize) -> u64 {
    FILE_A << file
}

/// Files next to `file`.
const fn adjacent_files(file: usize) -> u64 {
    let left = if file > 0 { file_mask(file - 1) } else { 0 };
    let right = if file < 7 { file_mask(file + 1) } else { 0 };
    left | right
}

/// Ranks strictly in front of `rank` for `white` (towards rank 8) or black.
const fn ranks_ahead(rank: usize, white: bool) -> u64 {
    if white {
        if rank >= 7 {
            0
        } else {
            u64::MAX << ((rank + 1) * 8)
        }
    } else if rank == 0 {
        0
    } else {
        u64::MAX >> ((8 - rank) * 8)
    }
}

/// `[color][square]`: squares an enemy pawn would have to stand on to stop (or
/// capture) a pawn on its way to promotion: same and adjacent files, ahead.
/// Indexed by `Color as usize` (0 = black, 1 = white).
const PASSED_SPAN: [[u64; 64]; 2] = {
    let mut t = [[0; 64]; 2];
    let mut sq = 0;
    while sq < 64 {
        let (file, rank) = (sq % 8, sq / 8);
        let files = file_mask(file) | adjacent_files(file);
        t[0][sq] = files & ranks_ahead(rank, false);
        t[1][sq] = files & ranks_ahead(rank, true);
        sq += 1;
    }
    t
};

/// `[color][square]`: the squares ahead of a pawn on its own file.
const FRONT_FILE: [[u64; 64]; 2] = {
    let mut t = [[0; 64]; 2];
    let mut sq = 0;
    while sq < 64 {
        let (file, rank) = (sq % 8, sq / 8);
        t[0][sq] = file_mask(file) & ranks_ahead(rank, false);
        t[1][sq] = file_mask(file) & ranks_ahead(rank, true);
        sq += 1;
    }
    t
};

#[inline(always)]
fn add<T: Tracer>(t: &mut T, acc: &mut [S; 2], color: Color, term: Term, param: usize, n: i32) {
    acc[color as usize] += W[param] * n;
    t.add(color, term, param, W[param], n);
}

/// Adds the pawn terms of both sides to `acc`.
pub(super) fn evaluate<T: Tracer>(board: &Board, t: &mut T, acc: &mut [S; 2]) {
    for color in [Color::White, Color::Black] {
        let own = board.by_piece(Role::Pawn.of(color)).0;
        let enemy = board.by_piece(Role::Pawn.of(!color)).0;
        let own_king = board.king_of(color);
        let enemy_king = board.king_of(!color);
        let c = color as usize;
        for sq in Bitboard(own) {
            let i = sq.to_usize();
            let (file, rank) = (i % 8, i / 8);
            let rel = if color == Color::White {
                rank
            } else {
                7 - rank
            };

            if own & adjacent_files(file) == 0 {
                add(t, acc, color, Term::PawnStructure, ISOLATED, 1);
            }
            if own & FRONT_FILE[c][i] != 0 {
                add(t, acc, color, Term::PawnStructure, DOUBLED, 1);
            }
            let defenders = pawn_attacks(!color, sq).0 & own;
            if defenders != 0 {
                add(t, acc, color, Term::PawnStructure, SUPPORTED, 1);
            }
            let beside = (own & adjacent_files(file) & (0xff << (rank * 8))) != 0;
            if beside {
                add(t, acc, color, Term::PawnStructure, PHALANX, 1);
            }

            if enemy & PASSED_SPAN[c][i] == 0 {
                add(t, acc, color, Term::PassedPawns, PASSED_RANK + rel, 1);
                // The square the pawn moves to next (it exists: a pawn on its last
                // rank would have promoted).
                let front = if color == Color::White { i + 8 } else { i - 8 };
                let front = Square::new(front as u32);
                if board.piece_at(front).is_none() {
                    add(t, acc, color, Term::PassedPawns, PASSED_FREE + rel, 1);
                }
                if defenders != 0 {
                    add(t, acc, color, Term::PassedPawns, PASSED_PROTECTED, 1);
                }
                if let Some(k) = own_king {
                    let d = k.distance(front) as i32;
                    add(t, acc, color, Term::PassedPawns, PASSED_OWN_KING + rel, d);
                }
                if let Some(k) = enemy_king {
                    let d = k.distance(front) as i32;
                    add(t, acc, color, Term::PassedPawns, PASSED_ENEMY_KING + rel, d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans() {
        // A white pawn on e4: d5..f8 is its passed span.
        let e4 = Square::E4.to_usize();
        let span = Bitboard(PASSED_SPAN[1][e4]);
        assert!(span.contains(Square::D5) && span.contains(Square::F8));
        assert!(!span.contains(Square::E4) && !span.contains(Square::C5));
        assert_eq!(span.count(), 12);
        // A black pawn on e5: d4..f1.
        let e5 = Square::E5.to_usize();
        let span = Bitboard(PASSED_SPAN[0][e5]);
        assert!(span.contains(Square::D4) && span.contains(Square::F1));
        assert_eq!(span.count(), 12);
        assert_eq!(Bitboard(FRONT_FILE[1][e4]).count(), 4);
    }
}
