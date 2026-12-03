//! Facts: short, engine-backed reasons that explain a move. They are structured
//! data; the UI turns them into sentences (and translations).

use andy_engine::shakmaty::san::SanPlus;
use andy_engine::shakmaty::{Chess, Color, Move, Position, Rank, Role, Square};
use serde::Serialize;

use crate::material::{LineOutcome, see, value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fact {
    /// The move delivers checkmate.
    Checkmate,
    /// The move keeps or starts a forced mate.
    FindsMate {
        moves: i32,
    },
    /// A forced mate was available and the move let it slip.
    MissedMate {
        moves: i32,
        line: Vec<String>,
    },
    /// After the move the opponent has a forced mate.
    AllowsMate {
        moves: i32,
        line: Vec<String>,
    },
    /// The move leaves a piece that the opponent can simply take.
    HangsPiece {
        piece: &'static str,
        square: String,
        capture: String,
    },
    /// The opponent's best reply wins material.
    LosesMaterial {
        lost: Vec<&'static str>,
        won: Vec<&'static str>,
        reply: String,
    },
    /// The move wins material.
    WinsMaterial {
        won: Vec<&'static str>,
        lost: Vec<&'static str>,
    },
    /// The best move would have won material.
    MissedMaterial {
        won: Vec<&'static str>,
        lost: Vec<&'static str>,
        line: Vec<String>,
    },
    /// The move attacks two valuable targets at once.
    Fork {
        by: &'static str,
        targets: Vec<&'static str>,
    },
    /// The opponent's best reply is a fork.
    AllowsFork {
        by: &'static str,
        targets: Vec<&'static str>,
        reply: String,
    },
    /// The best move was a fork.
    MissedFork {
        by: &'static str,
        targets: Vec<&'static str>,
        best: String,
    },
    // Opening principles.
    Castles,
    LosesCastling,
    EarlyQueen,
    RepeatedMove {
        piece: &'static str,
    },
    Develops {
        piece: &'static str,
    },
    CenterPawn,
}

pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

pub fn names(roles: &[Role]) -> Vec<&'static str> {
    roles.iter().map(|&r| role_name(r)).collect()
}

/// SAN of `m` played in `pos`.
pub fn san(pos: &Chess, m: Move) -> String {
    SanPlus::from_move(pos.clone(), m).to_string()
}

/// SAN of the first `max` moves of `line` from `pos` (stops at an illegal move).
pub fn san_line(pos: &Chess, line: &[Move], max: usize) -> Vec<String> {
    let mut pos = pos.clone();
    let mut out = Vec::new();
    for &m in line.iter().take(max) {
        if !pos.is_legal(m) {
            break;
        }
        out.push(san(&pos, m));
        pos.play_unchecked(m);
    }
    out
}

/// If `m` forks, the forking piece and its targets (most valuable first). A fork
/// needs at least two targets that are the king, worth more than the forker, or
/// capturable at a profit; and the forker must not simply be won back.
pub fn fork(pos: &Chess, m: Move) -> Option<(Role, Vec<Role>)> {
    if m.is_castle() {
        return None;
    }
    let mut after = pos.clone();
    after.play_unchecked(m);
    let board = after.board();
    let to = m.to();
    let piece = board.piece_at(to)?;
    let side = piece.color;
    if see(board, to, !side) > 0 {
        return None;
    }
    let mut targets: Vec<Role> = (board.attacks_from(to) & board.by_color(!side))
        .into_iter()
        .filter_map(|sq| {
            let role = board.role_at(sq)?;
            let valuable =
                role == Role::King || value(role) > value(piece.role) || see(board, sq, side) > 0;
            valuable.then_some(role)
        })
        .collect();
    if targets.len() < 2 {
        return None;
    }
    targets.sort_by_key(|&r| std::cmp::Reverse(value(r)));
    Some((piece.role, targets))
}

fn home_rank(color: Color) -> Rank {
    match color {
        Color::White => Rank::First,
        Color::Black => Rank::Eighth,
    }
}

/// Knights and bishops of `color` still on their starting squares.
fn undeveloped_minors(pos: &Chess, color: Color) -> usize {
    let board = pos.board();
    let squares = match color {
        Color::White => [Square::B1, Square::G1, Square::C1, Square::F1],
        Color::Black => [Square::B8, Square::G8, Square::C8, Square::F8],
    };
    let roles = [Role::Knight, Role::Knight, Role::Bishop, Role::Bishop];
    squares
        .iter()
        .zip(roles)
        .filter(|&(&sq, role)| board.piece_at(sq) == Some(role.of(color)))
        .count()
}

/// Opening advice for `m` in `pos` (only in the first ten moves). `previous` is the
/// same side's previous move, if any.
pub fn opening(pos: &Chess, m: Move, previous: Option<Move>) -> Vec<Fact> {
    let mut facts = Vec::new();
    // Advice about a move made while in check would be advice about a forced move.
    if pos.fullmoves().get() > 10 || pos.is_check() {
        return facts;
    }
    let side = pos.turn();
    let role = m.role();
    let undeveloped = undeveloped_minors(pos, side);
    if m.is_castle() {
        facts.push(Fact::Castles);
    } else if role == Role::King && pos.castles().has_color(side) {
        facts.push(Fact::LosesCastling);
    } else if role == Role::Queen
        && !m.is_capture()
        && pos.fullmoves().get() <= 6
        && undeveloped >= 2
    {
        facts.push(Fact::EarlyQueen);
    } else if let Some(prev) = previous
        && Some(prev.to()) == m.from()
        && !m.is_capture()
        && role != Role::Pawn
        && undeveloped >= 2
    {
        facts.push(Fact::RepeatedMove {
            piece: role_name(role),
        });
    } else if matches!(role, Role::Knight | Role::Bishop)
        && m.from().is_some_and(|sq| sq.rank() == home_rank(side))
    {
        facts.push(Fact::Develops {
            piece: role_name(role),
        });
    } else if role == Role::Pawn
        && [Square::D4, Square::E4, Square::D5, Square::E5].contains(&m.to())
    {
        facts.push(Fact::CenterPawn);
    }
    facts
}

/// A material fact from a line outcome, if the swing is at least a pawn.
pub fn loses(outcome: &LineOutcome, reply: String) -> Fact {
    Fact::LosesMaterial {
        lost: names(&outcome.lost),
        won: names(&outcome.won),
        reply,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use andy_engine::shakmaty::CastlingMode;
    use andy_engine::shakmaty::fen::Fen;
    use andy_engine::shakmaty::uci::UciMove;

    fn chess(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap()
    }

    fn mv(pos: &Chess, uci: &str) -> Move {
        uci.parse::<UciMove>().unwrap().to_move(pos).unwrap()
    }

    #[test]
    fn knight_fork_on_king_and_rook() {
        // Nc7+ forks the king on e8 and the rook on a8.
        let pos = chess("r3k3/8/8/1N6/8/8/8/4K3 w - - 0 1");
        let (by, targets) = fork(&pos, mv(&pos, "b5c7")).unwrap();
        assert_eq!(by, Role::Knight);
        assert_eq!(targets, [Role::King, Role::Rook]);
    }

    #[test]
    fn a_defended_forker_that_is_won_back_is_no_fork() {
        // Nc7+ forks, but the queen on d8 takes the knight for free.
        let pos = chess("r2qk3/8/8/1N6/8/8/8/4K3 w - - 0 1");
        assert_eq!(fork(&pos, mv(&pos, "b5c7")), None);
    }

    #[test]
    fn opening_principles() {
        let pos = chess("rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2");
        assert_eq!(opening(&pos, mv(&pos, "d1h5"), None), [Fact::EarlyQueen]);
        assert_eq!(opening(&pos, mv(&pos, "e1e2"), None), [Fact::LosesCastling]);
        assert_eq!(
            opening(&pos, mv(&pos, "g1f3"), None),
            [Fact::Develops { piece: "knight" }]
        );
        assert_eq!(opening(&pos, mv(&pos, "d2d4"), None), [Fact::CenterPawn]);
        let start = chess("rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 2 2");
        let prev = mv(
            &chess("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"),
            "g1f3",
        );
        assert_eq!(
            opening(&start, mv(&start, "f3g5"), Some(prev)),
            [Fact::RepeatedMove { piece: "knight" }]
        );
    }

    #[test]
    fn san_lines() {
        let pos = Chess::default();
        let line = [mv(&pos, "e2e4")];
        assert_eq!(san_line(&pos, &line, 4), ["e4"]);
    }
}
