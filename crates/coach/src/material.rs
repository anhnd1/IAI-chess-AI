//! Material counting, static exchange evaluation, and resolving capture sequences.

use andy_engine::shakmaty::{Bitboard, Board, Chess, Color, Move, Position, Role, Square};

/// Teaching values in centipawns (the king is priceless).
pub fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 100,
        Role::Knight => 300,
        Role::Bishop => 300,
        Role::Rook => 500,
        Role::Queen => 900,
        Role::King => 10_000,
    }
}

/// Material of `color` in centipawns, kings excluded.
pub fn material(board: &Board, color: Color) -> i32 {
    Role::ALL
        .into_iter()
        .filter(|&r| r != Role::King)
        .map(|r| (board.by_piece(r.of(color))).count() as i32 * value(r))
        .sum()
}

/// Material balance from `color`'s point of view.
pub fn balance(board: &Board, color: Color) -> i32 {
    material(board, color) - material(board, !color)
}

fn least_valuable(board: &Board, set: Bitboard) -> Option<(Square, Role)> {
    Role::ALL
        .into_iter()
        .find_map(|role| (set & board.by_role(role)).first().map(|sq| (sq, role)))
}

/// Static exchange evaluation: the net gain for `side` from capturing on `sq` when
/// both sides keep recapturing with their least valuable piece and may stop at any
/// time. Zero if `side` cannot capture there. Ignores pins and en passant.
pub fn see(board: &Board, sq: Square, side: Color) -> i32 {
    let Some(target) = board.piece_at(sq) else {
        return 0;
    };
    if target.color == side {
        return 0;
    }
    let mut occupied = board.occupied();
    let attackers =
        |occupied: Bitboard, color: Color| board.attacks_to(sq, color, occupied) & occupied;
    let Some((mut from, mut role)) = least_valuable(board, attackers(occupied, side)) else {
        return 0;
    };
    let mut gain = [0i32; 32];
    let mut depth = 0;
    gain[0] = value(target.role);
    let mut to_move = side;
    loop {
        depth += 1;
        // Speculative: the opponent recaptures the piece that just captured.
        gain[depth] = value(role) - gain[depth - 1];
        if depth == gain.len() - 1 {
            break;
        }
        occupied.discard(from);
        to_move = !to_move;
        match least_valuable(board, attackers(occupied, to_move)) {
            Some((f, r)) => (from, role) = (f, r),
            None => break,
        }
    }
    while depth > 1 {
        depth -= 1;
        gain[depth - 1] = -(-gain[depth - 1]).max(gain[depth]);
    }
    gain[0]
}

/// Plays winning captures (positive SEE, best first) until none is left, so material
/// can be counted after a line that ends in the middle of an exchange.
pub fn resolve_exchanges(pos: &mut Chess) {
    for _ in 0..8 {
        let side = pos.turn();
        let best = pos
            .legal_moves()
            .into_iter()
            .filter(|m| m.is_capture())
            .map(|m| (see(pos.board(), m.to(), side), m))
            .filter(|&(gain, _)| gain > 0)
            .max_by_key(|&(gain, _)| gain);
        match best {
            Some((_, m)) => pos.play_unchecked(m),
            None => return,
        }
    }
}

/// What a line does to the material, from one side's point of view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineOutcome {
    /// Change in material balance (centipawns) for `perspective`.
    pub net: i32,
    /// Pieces `perspective` lost (net of promotions), most valuable first.
    pub lost: Vec<Role>,
    /// Opponent pieces won, most valuable first.
    pub won: Vec<Role>,
}

fn role_counts(board: &Board, color: Color) -> [i32; 6] {
    let mut counts = [0; 6];
    for (i, role) in Role::ALL.into_iter().enumerate() {
        counts[i] = board.by_piece(role.of(color)).count() as i32;
    }
    counts
}

fn removed(before: [i32; 6], after: [i32; 6]) -> Vec<Role> {
    let mut diff: Vec<i32> = before.iter().zip(after).map(|(b, a)| b - a).collect();
    // A promotion shows up as one pawn fewer and one piece more: cancel them out.
    let promoted: i32 = diff[1..5].iter().filter(|d| **d < 0).map(|d| -d).sum();
    diff[0] = (diff[0] - promoted).max(0);
    let mut roles = Vec::new();
    for (i, role) in Role::ALL.into_iter().enumerate().rev() {
        for _ in 0..diff[i].max(0) {
            roles.push(role);
        }
    }
    roles
}

/// Plays up to `max_plies` of `line` from `start`, resolves any exchange still in
/// progress, and reports the material change for `perspective`.
pub fn line_outcome(
    start: &Chess,
    line: &[Move],
    perspective: Color,
    max_plies: usize,
) -> LineOutcome {
    let mut pos = start.clone();
    for &m in line.iter().take(max_plies) {
        if !pos.is_legal(m) {
            break;
        }
        pos.play_unchecked(m);
    }
    resolve_exchanges(&mut pos);
    let (before, after) = (start.board(), pos.board());
    LineOutcome {
        net: balance(after, perspective) - balance(before, perspective),
        lost: removed(
            role_counts(before, perspective),
            role_counts(after, perspective),
        ),
        won: removed(
            role_counts(before, !perspective),
            role_counts(after, !perspective),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use andy_engine::shakmaty::{CastlingMode, fen::Fen};

    fn chess(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap()
    }

    #[test]
    fn see_basic_exchanges() {
        // Undefended knight: wins 300.
        let pos = chess("4k3/8/8/3n4/8/8/8/3RK3 w - - 0 1");
        assert_eq!(see(pos.board(), Square::D5, Color::White), 300);
        // Pawn defends the knight: RxN, pxR = 300 - 500.
        let pos = chess("4k3/8/4p3/3n4/8/8/8/3RK3 w - - 0 1");
        assert_eq!(see(pos.board(), Square::D5, Color::White), -200);
        // Pawn takes a defended knight: still +300 - 100 = 200.
        let pos = chess("4k3/8/4p3/3n4/4P3/8/8/4K3 w - - 0 1");
        assert_eq!(see(pos.board(), Square::D5, Color::White), 200);
        // Nothing to capture.
        assert_eq!(see(pos.board(), Square::A1, Color::White), 0);
    }

    #[test]
    fn see_counts_x_rays() {
        // Two rooks against one defender: RxP, RxR, RxR nets +100.
        let pos = chess("3r2k1/8/8/3p4/8/8/3R4/3RK3 w - - 0 1");
        assert_eq!(see(pos.board(), Square::D5, Color::White), 100);
    }

    #[test]
    fn line_outcome_resolves_the_exchange() {
        // White plays Qxd5?? and the pawn recaptures: White loses the queen for a pawn.
        let pos = chess("4k3/8/4p3/3p4/8/8/8/3QK3 w - - 0 1");
        let m = "d1d5"
            .parse::<andy_engine::shakmaty::uci::UciMove>()
            .unwrap()
            .to_move(&pos)
            .unwrap();
        let out = line_outcome(&pos, &[m], Color::White, 4);
        assert_eq!(out.net, -800);
        assert_eq!(out.lost, [Role::Queen]);
        assert_eq!(out.won, [Role::Pawn]);
    }

    #[test]
    fn promotion_is_not_a_lost_pawn() {
        let pos = chess("8/4P3/8/8/8/8/k7/4K3 w - - 0 1");
        let m = "e7e8q"
            .parse::<andy_engine::shakmaty::uci::UciMove>()
            .unwrap()
            .to_move(&pos)
            .unwrap();
        let out = line_outcome(&pos, &[m], Color::White, 1);
        assert_eq!(out.net, 800);
        assert!(out.lost.is_empty());
    }
}
