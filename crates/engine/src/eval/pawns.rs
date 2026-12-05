//! Pawn terms: passed pawns and pawn structure.

use shakmaty::attacks::pawn_attacks;
use shakmaty::{Bitboard, Board, Color, Role, Square};

use super::{
    DOUBLED, ISOLATED, KING_OPEN_FILE, KING_SHELTER, PASSED_ENEMY_KING, PASSED_FREE,
    PASSED_OWN_KING, PASSED_PROTECTED, PASSED_RANK, PHALANX, S, SUPPORTED, Term, Tracer, W,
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

/// A cache of the pawn terms, which depend only on where the pawns and the kings
/// stand: they change far less often than the rest of the position, so most
/// evaluations in a search find them here.
pub struct PawnTable {
    entries: Vec<PawnEntry>,
}

#[derive(Clone, Copy, Default)]
struct PawnEntry {
    /// 0 = empty slot (real keys are never 0).
    key: u64,
    score: [S; 2],
    passed: [u64; 2],
}

impl PawnTable {
    const SIZE: usize = 1 << 14;

    pub fn new() -> Self {
        Self {
            entries: vec![PawnEntry::default(); Self::SIZE],
        }
    }

    pub fn clear(&mut self) {
        self.entries.fill(PawnEntry::default());
    }
}

impl Default for PawnTable {
    fn default() -> Self {
        Self::new()
    }
}

/// A fixed 64-bit mixer (splitmix64's finalizer): deterministic, no state.
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn pawn_king_key(board: &Board) -> u64 {
    let white = board.by_piece(Role::Pawn.of(Color::White)).0;
    let black = board.by_piece(Role::Pawn.of(Color::Black)).0;
    let king = |c: Color| board.king_of(c).map_or(64, |k| k.to_usize() as u64);
    let kings = king(Color::White) | (king(Color::Black) << 8) | (1 << 16);
    let key = mix(white) ^ mix(black).rotate_left(23) ^ mix(kings).rotate_left(47);
    key.max(1)
}

/// Adds the pawn terms of both sides to `acc`, using `cache` when given (only
/// without tracing: a cache hit adds the stored totals, not the single terms).
pub(super) fn evaluate<T: Tracer>(
    board: &Board,
    t: &mut T,
    acc: &mut [S; 2],
    cache: Option<&mut PawnTable>,
) {
    let passed = match cache {
        Some(table) => {
            let key = pawn_king_key(board);
            let slot = &mut table.entries[key as usize & (PawnTable::SIZE - 1)];
            if slot.key != key {
                let mut score = [S::ZERO; 2];
                let passed = structure(board, &mut super::NoTrace, &mut score);
                *slot = PawnEntry { key, score, passed };
            }
            acc[0] += slot.score[0];
            acc[1] += slot.score[1];
            slot.passed
        }
        None => structure(board, t, acc),
    };
    // Whether a passed pawn's next square is empty depends on every piece, so it is
    // never cached.
    for color in [Color::White, Color::Black] {
        for sq in Bitboard(passed[color as usize]) {
            let i = sq.to_usize();
            let rel = if color == Color::White {
                i / 8
            } else {
                7 - i / 8
            };
            let front = if color == Color::White { i + 8 } else { i - 8 };
            if board.piece_at(Square::new(front as u32)).is_none() {
                add(t, acc, color, Term::PassedPawns, PASSED_FREE + rel, 1);
            }
        }
    }
}

/// The pawn-and-king-only terms of both sides; returns the passed pawns by color
/// (`Color as usize`).
fn structure<T: Tracer>(board: &Board, t: &mut T, acc: &mut [S; 2]) -> [u64; 2] {
    let mut passed = [0; 2];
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
                passed[c] |= 1 << i;
                add(t, acc, color, Term::PassedPawns, PASSED_RANK + rel, 1);
                // The square the pawn moves to next (it exists: a pawn on its last
                // rank would have promoted).
                let front = if color == Color::White { i + 8 } else { i - 8 };
                let front = Square::new(front as u32);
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
        // Pawn shelter: on the king's file and its neighbors, the nearest own pawn
        // in front of the king, by rank distance (0 = no pawn in front), and files
        // without an own pawn.
        if let Some(king) = own_king {
            let (kf, kr) = (king.file() as usize, king.rank() as usize);
            for f in kf.saturating_sub(1)..=(kf + 1).min(7) {
                let on_file = own & file_mask(f);
                let ahead = Bitboard(on_file)
                    .into_iter()
                    .map(|p| p.rank() as usize)
                    .filter(|&r| {
                        if color == Color::White {
                            r > kr
                        } else {
                            r < kr
                        }
                    })
                    .map(|r| r.abs_diff(kr))
                    .min()
                    .unwrap_or(0)
                    .min(7);
                add(t, acc, color, Term::KingSafety, KING_SHELTER + ahead, 1);
                if on_file == 0 {
                    add(t, acc, color, Term::KingSafety, KING_OPEN_FILE, 1);
                }
            }
        }
    }
    passed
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
