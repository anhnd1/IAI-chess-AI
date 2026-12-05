//! Terms built on attack maps: mobility, king safety, threats, and piece terms.

use shakmaty::attacks::{
    between, bishop_attacks, king_attacks, knight_attacks, queen_attacks, rook_attacks,
};
use shakmaty::{Bitboard, Board, Color, Role, Square};

use super::{
    BISHOP_PAIR, HANGING, KING_ATTACKERS, KING_OPEN_FILE, KING_SHELTER, KING_ZONE_HITS,
    MOBILITY_BISHOP, MOBILITY_KNIGHT, MOBILITY_QUEEN, MOBILITY_ROOK, PINNED, ROOK_OPEN_FILE,
    ROOK_SEMI_OPEN_FILE, S, THREAT_BY_PAWN, Term, Tracer, W,
};

const FILE_A: u64 = 0x0101_0101_0101_0101;
const FILE_H: u64 = FILE_A << 7;

#[inline(always)]
fn add<T: Tracer>(t: &mut T, acc: &mut [S; 2], color: Color, term: Term, param: usize, n: i32) {
    acc[color as usize] += W[param] * n;
    t.add(color, term, param, W[param], n);
}

fn pawn_attack_map(pawns: u64, color: Color) -> u64 {
    match color {
        Color::White => ((pawns & !FILE_A) << 7) | ((pawns & !FILE_H) << 9),
        Color::Black => ((pawns & !FILE_A) >> 9) | ((pawns & !FILE_H) >> 7),
    }
}

fn piece_attacks(role: Role, sq: Square, occupied: Bitboard) -> u64 {
    match role {
        Role::Knight => knight_attacks(sq).0,
        Role::Bishop => bishop_attacks(sq, occupied).0,
        Role::Rook => rook_attacks(sq, occupied).0,
        Role::Queen => queen_attacks(sq, occupied).0,
        Role::King => king_attacks(sq).0,
        Role::Pawn => 0,
    }
}

/// Own pieces (not pawns or the king) standing alone between the own king and an
/// enemy slider that would otherwise attack it.
fn pinned(board: &Board, color: Color, king: Square) -> u64 {
    let occupied = board.occupied();
    let own = board.by_color(color).0;
    let enemy = board.by_color(!color);
    let straight = (board.rooks() | board.queens()) & enemy;
    let diagonal = (board.bishops() | board.queens()) & enemy;
    let mut result = 0;
    let (rook_lines, bishop_lines) = (
        rook_attacks(king, Bitboard(0)).0,
        bishop_attacks(king, Bitboard(0)).0,
    );
    for slider in straight | diagonal {
        let bit = 1u64 << slider.to_usize();
        let lines_up =
            (straight.0 & rook_lines & bit != 0) || (diagonal.0 & bishop_lines & bit != 0);
        if !lines_up {
            continue;
        }
        let blockers = between(king, slider).0 & occupied.0;
        if blockers.count_ones() == 1 && blockers & own != 0 {
            result |= blockers;
        }
    }
    // Pinned pawns are left to the search.
    result & !board.pawns().0
}

/// Adds the attack-based terms of both sides to `acc`.
pub(super) fn evaluate<T: Tracer>(board: &Board, t: &mut T, acc: &mut [S; 2]) {
    let occupied = board.occupied();
    let pawns = [
        board.by_piece(Role::Pawn.of(Color::Black)).0,
        board.by_piece(Role::Pawn.of(Color::White)).0,
    ];
    let pawn_attacks = [
        pawn_attack_map(pawns[0], Color::Black),
        pawn_attack_map(pawns[1], Color::White),
    ];

    // Every square each side attacks, for hanging pieces.
    let mut attacked = pawn_attacks;
    // Fixed storage (no allocation in the search): 32 covers every legal position.
    let mut per_piece = [(Color::White, Role::King, Square::A1, 0u64); 32];
    let mut n = 0;
    for color in [Color::White, Color::Black] {
        for role in [
            Role::Knight,
            Role::Bishop,
            Role::Rook,
            Role::Queen,
            Role::King,
        ] {
            for sq in board.by_piece(role.of(color)) {
                let a = piece_attacks(role, sq, occupied);
                attacked[color as usize] |= a;
                if n < per_piece.len() {
                    per_piece[n] = (color, role, sq, a);
                    n += 1;
                }
            }
        }
    }
    let per_piece = &per_piece[..n];

    for color in [Color::White, Color::Black] {
        let (c, e) = (color as usize, (!color) as usize);
        let own = board.by_color(color).0;
        // Squares a piece can go to without landing on an own piece or a square an
        // enemy pawn guards.
        let area = !own & !pawn_attacks[e];
        let enemy_king = board.king_of(!color);
        let zone = enemy_king.map_or(0, |k| king_attacks(k).0 | (1 << k.to_usize()));
        let mut zone_hits = 0;
        for &(pc, role, sq, a) in per_piece {
            if pc != color {
                continue;
            }
            let mobility = (a & area).count_ones() as usize;
            let base = match role {
                Role::Knight => MOBILITY_KNIGHT,
                Role::Bishop => MOBILITY_BISHOP,
                Role::Rook => MOBILITY_ROOK,
                Role::Queen => MOBILITY_QUEEN,
                _ => usize::MAX,
            };
            if base != usize::MAX {
                add(t, acc, color, Term::Mobility, base + mobility, 1);
                if a & zone != 0 {
                    let r = role as usize - 2; // knight 0 .. queen 3
                    add(t, acc, color, Term::KingSafety, KING_ATTACKERS + r, 1);
                    zone_hits += (a & zone).count_ones() as i32;
                }
                // Attacked by an enemy pawn: it has to move.
                if pawn_attacks[e] & (1 << sq.to_usize()) != 0 {
                    let r = role as usize - 2;
                    add(t, acc, color, Term::Threats, THREAT_BY_PAWN + r, 1);
                }
            }
            if role == Role::Rook {
                let file = FILE_A << (sq.file() as usize);
                if file & (pawns[0] | pawns[1]) == 0 {
                    add(t, acc, color, Term::Pieces, ROOK_OPEN_FILE, 1);
                } else if file & pawns[c] == 0 {
                    add(t, acc, color, Term::Pieces, ROOK_SEMI_OPEN_FILE, 1);
                }
            }
        }
        if zone_hits > 0 {
            add(t, acc, color, Term::KingSafety, KING_ZONE_HITS, zone_hits);
        }

        // Hanging: a piece (not a pawn or the king) attacked and not defended.
        let pieces = own & !pawns[c] & !board.kings().0;
        let hanging = (pieces & attacked[e] & !attacked[c]).count_ones() as i32;
        if hanging > 0 {
            add(t, acc, color, Term::Threats, HANGING, hanging);
        }

        if board.by_piece(Role::Bishop.of(color)).count() >= 2 {
            add(t, acc, color, Term::Pieces, BISHOP_PAIR, 1);
        }

        if let Some(king) = board.king_of(color) {
            let pinned = pinned(board, color, king).count_ones() as i32;
            if pinned > 0 {
                add(t, acc, color, Term::Threats, PINNED, pinned);
            }
            // Pawn shelter: on the king's file and its neighbors, the nearest own pawn
            // in front of the king, by rank distance (0 = no pawn in front).
            let (kf, kr) = (king.file() as usize, king.rank() as usize);
            for f in kf.saturating_sub(1)..=(kf + 1).min(7) {
                let on_file = pawns[c] & (FILE_A << f);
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
}
