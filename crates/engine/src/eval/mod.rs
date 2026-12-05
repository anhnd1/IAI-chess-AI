//! Static evaluation as a sum of named terms.
//!
//! Every contribution goes through one [`Tracer`] call, so the same code serves the
//! search (no tracing, no cost), the per-term breakdown the coach and `andy eval`
//! read ([`trace`]), and later the tuner. Each term is a (middlegame, endgame) pair;
//! the two halves are blended linearly by game phase (knight/bishop = 1, rook = 2,
//! queen = 4; 24 = all pieces on the board), so the score never jumps when material
//! crosses a threshold.
//!
//! Terms today: material and piece-square tables.

mod score;
mod weights;

use shakmaty::{Chess, Color, Position as _, Role};

pub use score::S;
use weights::{PIECE_VALUE, PSQT};

/// Phase weight per role (pawn, knight, bishop, rook, queen, king).
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];
/// Phase of the starting position; more material (promotions) is clamped to this.
pub const MAX_PHASE: i32 = 24;

/// A family of related terms: the unit the coach talks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Term {
    /// Piece values.
    Material,
    /// Piece-square tables: how good each piece's square is.
    Placement,
}

impl Term {
    pub const COUNT: usize = 2;
    pub const ALL: [Term; Term::COUNT] = [Term::Material, Term::Placement];

    pub fn name(self) -> &'static str {
        match self {
            Term::Material => "material",
            Term::Placement => "placement",
        }
    }
}

/// Receives every evaluation contribution: `count` times weight `w` for `color`.
pub trait Tracer {
    fn add(&mut self, color: Color, term: Term, w: S, count: i32);
}

/// The search's tracer: does nothing, compiles away.
pub struct NoTrace;

impl Tracer for NoTrace {
    #[inline(always)]
    fn add(&mut self, _: Color, _: Term, _: S, _: i32) {}
}

/// Per-family totals for each side, from [`trace`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalTrace {
    /// `families[term][color]`: unblended (mg, eg) totals; color 0 = black, 1 = white
    /// (`Color as usize`).
    pub families: [[S; 2]; Term::COUNT],
    /// 0 (bare kings and pawns) to [`MAX_PHASE`].
    pub phase: i32,
    /// White-point-of-view centipawns per family after blending. Each is rounded on
    /// its own, so they may add up to `total` give or take a few centipawns.
    pub blended: [i32; Term::COUNT],
    /// Exactly [`evaluate_white`].
    pub total: i32,
}

#[derive(Default)]
struct FamilyTracer {
    families: [[S; 2]; Term::COUNT],
}

impl Tracer for FamilyTracer {
    fn add(&mut self, color: Color, term: Term, w: S, count: i32) {
        self.families[term as usize][color as usize] += w * count;
    }
}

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
    eval_impl(pos, &mut NoTrace)
}

/// The evaluation broken down by term family, for explanations and debugging.
pub fn trace(pos: &Chess) -> EvalTrace {
    let mut tracer = FamilyTracer::default();
    let total = eval_impl(pos, &mut tracer);
    let phase = phase(pos);
    let mut blended = [0; Term::COUNT];
    for term in Term::ALL {
        let [black, white] = tracer.families[term as usize];
        blended[term as usize] = (white - black).taper(phase);
    }
    EvalTrace {
        families: tracer.families,
        phase,
        blended,
        total,
    }
}

fn phase(pos: &Chess) -> i32 {
    let board = pos.board();
    let phase: i32 = Role::ALL
        .into_iter()
        .map(|role| PHASE_WEIGHT[role as usize - 1] * board.by_role(role).count() as i32)
        .sum();
    phase.min(MAX_PHASE)
}

/// Piece value plus square bonus in one table, so the search adds one number per
/// piece; the tracer still sees the two terms separately.
const PIECE_SQUARE: [[S; 64]; 6] = {
    let mut table = [[S::ZERO; 64]; 6];
    let mut r = 0;
    while r < 6 {
        let mut i = 0;
        while i < 64 {
            table[r][i] = S::new(
                PIECE_VALUE[r].mg + PSQT[r][i].mg,
                PIECE_VALUE[r].eg + PSQT[r][i].eg,
            );
            i += 1;
        }
        r += 1;
    }
    table
};

fn eval_impl<T: Tracer>(pos: &Chess, t: &mut T) -> i32 {
    let board = pos.board();
    let mut acc = [S::ZERO; 2];
    let mut phase = 0;
    for color in [Color::White, Color::Black] {
        let flip = match color {
            Color::White => 56,
            Color::Black => 0,
        };
        for role in Role::ALL {
            let r = role as usize - 1;
            for sq in board.by_piece(role.of(color)) {
                let i = sq.to_usize() ^ flip;
                acc[color as usize] += PIECE_SQUARE[r][i];
                phase += PHASE_WEIGHT[r];
                t.add(color, Term::Material, PIECE_VALUE[r], 1);
                t.add(color, Term::Placement, PSQT[r][i], 1);
            }
        }
    }
    (acc[Color::White as usize] - acc[Color::Black as usize]).taper(phase.min(MAX_PHASE))
}

#[cfg(test)]
fn psqt(role: Role, sq: shakmaty::Square, flip: usize) -> S {
    PSQT[role as usize - 1][sq.to_usize() ^ flip]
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

    fn all_positions() -> impl Iterator<Item = Chess> {
        POSITIONS
            .into_iter()
            .chain(crate::bench::POSITIONS)
            .map(chess)
    }

    #[test]
    fn startpos_is_balanced() {
        assert_eq!(evaluate(&Chess::default()), 0);
    }

    /// A position and its color-mirrored image must score the same for the side to
    /// move, family by family; this catches tables or terms that are not mirrored
    /// correctly.
    #[test]
    fn color_mirror_symmetry() {
        for pos in all_positions() {
            let mirror = mirrored(&pos);
            assert_eq!(evaluate(&pos), evaluate(&mirror));
            let (a, b) = (trace(&pos), trace(&mirror));
            for term in Term::ALL {
                let [ab, aw] = a.families[term as usize];
                let [bb, bw] = b.families[term as usize];
                assert_eq!((aw, ab), (bb, bw), "{:?}", term);
            }
        }
    }

    /// The breakdown must describe the real evaluation, not an approximation of it.
    #[test]
    fn trace_matches_the_evaluation() {
        for pos in all_positions() {
            let t = trace(&pos);
            assert_eq!(t.total, evaluate_white(&pos));
            let sum: i32 = t.blended.iter().sum();
            assert!(
                (sum - t.total).abs() <= Term::COUNT as i32,
                "{sum} vs {}",
                t.total
            );
        }
    }

    /// Piece values are the average of each piece's square table, so the tables only
    /// say "better or worse square than average".
    #[test]
    fn piece_values_are_sensible() {
        let v = |r: Role| PIECE_VALUE[r as usize - 1];
        assert!(v(Role::Pawn).mg < v(Role::Knight).mg);
        assert!(v(Role::Knight).mg <= v(Role::Bishop).mg);
        assert!(v(Role::Bishop).mg < v(Role::Rook).mg);
        assert!(v(Role::Rook).mg < v(Role::Queen).mg);
        assert_eq!(v(Role::King), S::ZERO);
    }

    /// Removing one pawn (no phase change) must change the score by that pawn's own
    /// blended value only, never by revaluing the whole board.
    #[test]
    fn removing_a_pawn_changes_only_its_own_value() {
        // Phase = 2 * (R 2 + B 1 + Q 4) = 14.
        let with = chess("r1bqk3/8/8/8/4P3/8/8/R1BQK3 w - - 0 1");
        let without = chess("r1bqk3/8/8/8/8/8/8/R1BQK3 w - - 0 1");
        let pawn = (PIECE_VALUE[0] + psqt(Role::Pawn, shakmaty::Square::E4, 56)).taper(14);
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
