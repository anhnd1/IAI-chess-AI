//! Static exchange evaluation: the material outcome of a capture when both sides
//! keep recapturing on the same square with their least valuable piece, and either
//! side may stop when continuing would lose material. Pins are ignored.

use shakmaty::{Bitboard, Board, Color, Move, Role, Square};

/// Exchange values in centipawns. The king can capture but is never captured.
pub fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 100,
        Role::Knight | Role::Bishop => 320,
        Role::Rook => 500,
        Role::Queen => 950,
        Role::King => 20_000,
    }
}

fn least_valuable(board: &Board, set: Bitboard) -> Option<(Square, Role)> {
    Role::ALL
        .into_iter()
        .find_map(|role| (set & board.by_role(role)).first().map(|sq| (sq, role)))
}

/// The net material gain of playing capture (or promotion) `m` on `board`, for the
/// side making it. Quiet non-promotion moves score 0.
pub fn see(board: &Board, m: Move) -> i32 {
    let Some(from) = m.from() else { return 0 };
    let to = m.to();
    let side = board.color_at(from).unwrap_or(Color::White);
    let promotion = m.promotion().map_or(0, |r| value(r) - value(Role::Pawn));
    let captured = m.capture().map_or(0, value);
    if captured == 0 && promotion == 0 {
        return 0;
    }

    let mut occupied = board.occupied();
    occupied.discard(from);
    if m.is_en_passant() {
        // The captured pawn stands behind the target square.
        let behind = Square::from_coords(to.file(), from.rank());
        occupied.discard(behind);
    }
    let attackers =
        |occupied: Bitboard, color: Color| board.attacks_to(to, color, occupied) & occupied;

    let mut gain = [0i32; 32];
    gain[0] = captured + promotion;
    // The piece now standing on `to`, which the opponent may capture next.
    let mut on_square = m.promotion().unwrap_or_else(|| m.role());
    let mut to_move = !side;
    let mut depth = 0;
    while depth + 1 < gain.len() {
        let Some((sq, role)) = least_valuable(board, attackers(occupied, to_move)) else {
            break;
        };
        depth += 1;
        gain[depth] = value(on_square) - gain[depth - 1];
        if on_square == Role::King {
            // Capturing a king ends it: the side that put its king there loses.
            break;
        }
        occupied.discard(sq);
        on_square = role;
        to_move = !to_move;
    }
    while depth > 0 {
        gain[depth - 1] = -(-gain[depth - 1]).max(gain[depth]);
        depth -= 1;
    }
    gain[0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::Position;
    use shakmaty::Position as _;

    fn see_of(fen: &str, uci: &str) -> i32 {
        let mut pos = Position::from_fen(fen).unwrap();
        let board = pos.chess().board().clone();
        let m = pos.play_uci(uci).unwrap();
        see(&board, m)
    }

    #[test]
    fn exchanges() {
        // Undefended knight.
        assert_eq!(see_of("4k3/8/8/3n4/8/8/8/3RK3 w - - 0 1", "d1d5"), 320);
        // Knight defended by a pawn: RxN, pxR.
        assert_eq!(see_of("4k3/8/4p3/3n4/8/8/8/3RK3 w - - 0 1", "d1d5"), -180);
        // Pawn takes a defended knight.
        assert_eq!(see_of("4k3/8/4p3/3n4/4P3/8/8/4K3 w - - 0 1", "e4d5"), 220);
        // Queen takes a pawn defended by a pawn.
        assert_eq!(see_of("4k3/8/4p3/3p4/8/8/8/3QK3 w - - 0 1", "d1d5"), -850);
        // Quiet move.
        assert_eq!(see_of("4k3/8/8/8/8/8/8/3RK3 w - - 0 1", "d1d5"), 0);
    }

    #[test]
    fn x_rays_and_king_recaptures() {
        // Two rooks against one: RxP, RxR, RxR.
        assert_eq!(see_of("3r2k1/8/8/3p4/8/8/3R4/3RK3 w - - 0 1", "d2d5"), 100);
        // The king may recapture only if the square is not defended.
        assert_eq!(see_of("8/8/8/3pk3/8/8/8/3RK3 w - - 0 1", "d1d5"), -400);
        assert_eq!(see_of("8/8/8/3pk3/8/8/3R4/3RK3 w - - 0 1", "d2d5"), 100);
    }

    #[test]
    fn promotions_and_en_passant() {
        // Free promotion.
        assert_eq!(see_of("8/4P3/8/8/8/8/k7/4K3 w - - 0 1", "e7e8q"), 850);
        // Promotion into a recapture: the new queen is lost for nothing.
        assert_eq!(see_of("3r3k/4P3/8/8/8/8/8/4K3 w - - 0 1", "e7e8q"), -100);
        // En passant on an undefended square.
        assert_eq!(see_of("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5d6"), 100);
    }
}
