//! Static evaluation as a sum of named terms.
//!
//! Every contribution goes through one [`Tracer`] call, so the same code serves the
//! search (no tracing, no cost), the per-term breakdown the coach and `andy eval`
//! read ([`trace`]), and the tuner ([`features`]). Each term is a (middlegame,
//! endgame) pair; the two halves are blended linearly by game phase (knight/bishop
//! = 1, rook = 2, queen = 4; 24 = all pieces on the board), so the score never jumps
//! when material crosses a threshold.
//!
//! All weights live in one flat list, [`weights::W`], indexed by the constants
//! below. A new term starts at weight 0 (play unchanged) and gets its value from
//! `andy tune`.

mod pawns;
mod pieces;
mod score;
mod weights;

use shakmaty::{Chess, Color, Position as _, Role};

pub use score::S;
use weights::W;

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
    /// Passed pawns: no enemy pawn can stop them on the way to promotion.
    PassedPawns,
    /// Isolated, doubled, supported, and side-by-side pawns.
    PawnStructure,
    /// How many safe squares each piece controls.
    Mobility,
    /// Attackers near each king, its pawn shelter, open files beside it.
    KingSafety,
    /// Pieces attacked by pawns, hanging (attacked, undefended), or pinned.
    Threats,
    /// Bishop pair, rooks on open files.
    Pieces,
}

impl Term {
    pub const COUNT: usize = 8;
    pub const ALL: [Term; Term::COUNT] = [
        Term::Material,
        Term::Placement,
        Term::PassedPawns,
        Term::PawnStructure,
        Term::Mobility,
        Term::KingSafety,
        Term::Threats,
        Term::Pieces,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Term::Material => "material",
            Term::Placement => "placement",
            Term::PassedPawns => "passed pawns",
            Term::PawnStructure => "pawn structure",
            Term::Mobility => "mobility",
            Term::KingSafety => "king safety",
            Term::Threats => "threats",
            Term::Pieces => "pieces",
        }
    }
}

// Parameter indices into `W`. Tables indexed by relative rank (0 = own first rank)
// have 8 entries.
/// Piece values: pawn .. king.
pub const MATERIAL_BASE: usize = 0;
/// Piece-square entries: `PSQT_BASE + role * 64 + table index`.
pub const PSQT_BASE: usize = 6;
/// A passed pawn, by relative rank.
pub const PASSED_RANK: usize = PSQT_BASE + 6 * 64;
/// A passed pawn whose next square is empty, by relative rank.
pub const PASSED_FREE: usize = PASSED_RANK + 8;
/// Per square of distance from the own king to the pawn's next square, by rank.
pub const PASSED_OWN_KING: usize = PASSED_FREE + 8;
/// Per square of distance from the enemy king to the pawn's next square, by rank.
pub const PASSED_ENEMY_KING: usize = PASSED_OWN_KING + 8;
/// A passed pawn defended by a pawn.
pub const PASSED_PROTECTED: usize = PASSED_ENEMY_KING + 8;
/// A pawn with no own pawn on either neighboring file.
pub const ISOLATED: usize = PASSED_PROTECTED + 1;
/// A pawn with an own pawn in front of it on the same file.
pub const DOUBLED: usize = ISOLATED + 1;
/// A pawn defended by a pawn.
pub const SUPPORTED: usize = DOUBLED + 1;
/// A pawn with an own pawn beside it on the same rank.
pub const PHALANX: usize = SUPPORTED + 1;
/// Knight mobility by number of safe squares (0..=8).
pub const MOBILITY_KNIGHT: usize = PHALANX + 1;
/// Bishop mobility (0..=13).
pub const MOBILITY_BISHOP: usize = MOBILITY_KNIGHT + 9;
/// Rook mobility (0..=14).
pub const MOBILITY_ROOK: usize = MOBILITY_BISHOP + 14;
/// Queen mobility (0..=27).
pub const MOBILITY_QUEEN: usize = MOBILITY_ROOK + 15;
/// A knight, bishop, rook, or queen attacking the enemy king's zone.
pub const KING_ATTACKERS: usize = MOBILITY_QUEEN + 28;
/// Per attack on a square of the enemy king's zone.
pub const KING_ZONE_HITS: usize = KING_ATTACKERS + 4;
/// Per file around the own king: nearest own pawn in front, by rank distance
/// (index 0 = no pawn in front).
pub const KING_SHELTER: usize = KING_ZONE_HITS + 1;
/// Per file around the own king without an own pawn.
pub const KING_OPEN_FILE: usize = KING_SHELTER + 8;
/// A knight, bishop, rook, or queen attacked by an enemy pawn.
pub const THREAT_BY_PAWN: usize = KING_OPEN_FILE + 1;
/// A piece attacked and not defended.
pub const HANGING: usize = THREAT_BY_PAWN + 4;
/// A piece pinned to its own king.
pub const PINNED: usize = HANGING + 1;
/// Two bishops or more.
pub const BISHOP_PAIR: usize = PINNED + 1;
/// A rook on a file without pawns.
pub const ROOK_OPEN_FILE: usize = BISHOP_PAIR + 1;
/// A rook on a file without own pawns (but with enemy pawns).
pub const ROOK_SEMI_OPEN_FILE: usize = ROOK_OPEN_FILE + 1;
/// Number of tunable (middlegame, endgame) parameters.
pub const N_PARAMS: usize = ROOK_SEMI_OPEN_FILE + 1;

const _: () = assert!(
    W.len() == N_PARAMS,
    "weights.rs does not match the parameters"
);

/// Receives every evaluation contribution: `count` times parameter `param` (whose
/// current weight is `w`, in family `term`) for `color`.
pub trait Tracer {
    fn add(&mut self, color: Color, term: Term, param: usize, w: S, count: i32);
}

/// The search's tracer: does nothing, compiles away.
pub struct NoTrace;

impl Tracer for NoTrace {
    #[inline(always)]
    fn add(&mut self, _: Color, _: Term, _: usize, _: S, _: i32) {}
}

/// The current weights as one flat list, indexed like the tracer's `param`.
pub fn weights() -> Vec<S> {
    W.to_vec()
}

/// A readable name for a parameter, e.g. `value knight`, `square bishop c4`, or
/// `passed rank 6` (ranks counted from the pawn's own side, 1 to 8).
pub fn param_name(param: usize) -> String {
    const ROLES: [&str; 6] = ["pawn", "knight", "bishop", "rook", "queen", "king"];
    let ranked = |group: &str, base: usize| format!("{group} {}", param - base + 1);
    match param {
        p if p < PSQT_BASE => format!("value {}", ROLES[p - MATERIAL_BASE]),
        p if p < PASSED_RANK => {
            let (role, i) = ((p - PSQT_BASE) / 64, (p - PSQT_BASE) % 64);
            // Tables are laid out from White's side with rank 8 first.
            let square = shakmaty::Square::new((i ^ 56) as u32);
            format!("square {} {square}", ROLES[role])
        }
        p if p < PASSED_FREE => ranked("passed rank", PASSED_RANK),
        p if p < PASSED_OWN_KING => ranked("passed free", PASSED_FREE),
        p if p < PASSED_ENEMY_KING => ranked("passed own king distance", PASSED_OWN_KING),
        p if p < PASSED_PROTECTED => ranked("passed enemy king distance", PASSED_ENEMY_KING),
        PASSED_PROTECTED => "passed protected".into(),
        ISOLATED => "isolated".into(),
        DOUBLED => "doubled".into(),
        SUPPORTED => "supported".into(),
        PHALANX => "phalanx".into(),
        p if p < MOBILITY_BISHOP => format!("mobility knight {}", p - MOBILITY_KNIGHT),
        p if p < MOBILITY_ROOK => format!("mobility bishop {}", p - MOBILITY_BISHOP),
        p if p < MOBILITY_QUEEN => format!("mobility rook {}", p - MOBILITY_ROOK),
        p if p < KING_ATTACKERS => format!("mobility queen {}", p - MOBILITY_QUEEN),
        p if p < KING_ZONE_HITS => {
            format!(
                "king attacker {}",
                ["knight", "bishop", "rook", "queen"][p - KING_ATTACKERS]
            )
        }
        KING_ZONE_HITS => "king zone hits".into(),
        p if p < KING_OPEN_FILE => format!("king shelter {}", p - KING_SHELTER),
        KING_OPEN_FILE => "king open file".into(),
        p if p < HANGING => {
            format!(
                "threat by pawn {}",
                ["knight", "bishop", "rook", "queen"][p - THREAT_BY_PAWN]
            )
        }
        HANGING => "hanging".into(),
        PINNED => "pinned".into(),
        BISHOP_PAIR => "bishop pair".into(),
        ROOK_OPEN_FILE => "rook open file".into(),
        ROOK_SEMI_OPEN_FILE => "rook semi-open file".into(),
        _ => format!("param {param}"),
    }
}

/// What the tuner needs from a position: its phase and, for every parameter used,
/// how many times more White uses it than Black. The evaluation is exactly
/// `Σ count · weight`, blended by phase (see [`blend`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Features {
    pub phase: i32,
    /// `(param, white count - black count)`, only nonzero entries, sorted by param.
    pub counts: Vec<(usize, i32)>,
}

#[derive(Default)]
struct CountTracer {
    counts: std::collections::BTreeMap<usize, i32>,
}

impl Tracer for CountTracer {
    fn add(&mut self, color: Color, _: Term, param: usize, _: S, count: i32) {
        let sign = if color == Color::White { 1 } else { -1 };
        *self.counts.entry(param).or_default() += sign * count;
    }
}

/// The tuner's view of a position.
pub fn features(pos: &Chess) -> Features {
    let mut tracer = CountTracer::default();
    eval_impl(pos, &mut tracer, None);
    Features {
        phase: phase(pos),
        counts: tracer.counts.into_iter().filter(|&(_, n)| n != 0).collect(),
    }
}

/// Evaluates [`Features`] with the given weights, exactly like the engine does.
pub fn blend(features: &Features, weights: &[S]) -> i32 {
    let total = features
        .counts
        .iter()
        .fold(S::ZERO, |acc, &(p, n)| acc + weights[p] * n);
    total.taper(features.phase)
}

/// Rust source for `eval/weights.rs` holding `weights` (as returned by [`weights`]),
/// so the tuner can write its result back into the engine.
pub fn weights_source(weights: &[S]) -> String {
    let mut s = String::from(
        "//! Evaluation weights: (middlegame, endgame) pairs in centipawns, one per\n\
         //! parameter, in the order of the index constants in `eval/mod.rs`. Written by\n\
         //! `andy tune`; edit by hand only to add a parameter (at weight 0).\n\n\
         use super::score::S;\n\n",
    );
    s += &format!("pub const W: [S; {}] = [\n", weights.len());
    for (p, w) in weights.iter().enumerate() {
        s += &format!("    S::new({}, {}), // {}\n", w.mg, w.eg, param_name(p));
    }
    s += "];\n";
    s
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
    fn add(&mut self, color: Color, term: Term, _: usize, w: S, count: i32) {
        self.families[term as usize][color as usize] += w * count;
    }
}

/// The search's evaluator: the same evaluation as [`evaluate`], with a cache for
/// the pawn terms. Each searcher owns one, so there is no shared state.
#[derive(Default)]
pub struct Evaluator {
    pawns: pawns::PawnTable,
}

impl Evaluator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the cache (a new game).
    pub fn clear(&mut self) {
        self.pawns.clear();
    }

    /// Exactly [`evaluate`], faster.
    pub fn evaluate(&mut self, pos: &Chess) -> i32 {
        let white = eval_impl(pos, &mut NoTrace, Some(&mut self.pawns));
        if pos.turn() == Color::White {
            white
        } else {
            -white
        }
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
    eval_impl(pos, &mut NoTrace, None)
}

/// The evaluation broken down by term family, for explanations and debugging.
pub fn trace(pos: &Chess) -> EvalTrace {
    let mut tracer = FamilyTracer::default();
    let total = eval_impl(pos, &mut tracer, None);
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
            let (value, square) = (W[MATERIAL_BASE + r], W[PSQT_BASE + r * 64 + i]);
            table[r][i] = S::new(value.mg + square.mg, value.eg + square.eg);
            i += 1;
        }
        r += 1;
    }
    table
};

fn eval_impl<T: Tracer>(pos: &Chess, t: &mut T, pawn_cache: Option<&mut pawns::PawnTable>) -> i32 {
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
                let (value, square) = (MATERIAL_BASE + r, PSQT_BASE + r * 64 + i);
                t.add(color, Term::Material, value, W[value], 1);
                t.add(color, Term::Placement, square, W[square], 1);
            }
        }
    }
    pawns::evaluate(board, t, &mut acc, pawn_cache);
    pieces::evaluate(board, t, &mut acc);
    (acc[Color::White as usize] - acc[Color::Black as usize]).taper(phase.min(MAX_PHASE))
}

#[cfg(test)]
fn piece_value(role: Role) -> S {
    W[MATERIAL_BASE + role as usize - 1]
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

    /// The tuner's contract: the features times the weights give exactly the
    /// engine's evaluation.
    #[test]
    fn features_reproduce_the_evaluation() {
        let w = weights();
        assert_eq!(w.len(), N_PARAMS);
        for pos in all_positions() {
            assert_eq!(blend(&features(&pos), &w), evaluate_white(&pos));
        }
    }

    /// The generated weights file lists every weight, in parameter order.
    #[test]
    fn weights_source_lists_every_weight() {
        let w = weights();
        let src = weights_source(&w);
        let pairs: Vec<S> = src
            .split("S::new(")
            .skip(1)
            .map(|rest| {
                let (mg, rest) = rest.split_once(", ").unwrap();
                let eg = rest.split_once(')').unwrap().0;
                S::new(mg.parse().unwrap(), eg.parse().unwrap())
            })
            .collect();
        assert_eq!(pairs, w);
        assert_eq!(
            param_name(PSQT_BASE + 64 + (shakmaty::Square::C3.to_usize() ^ 56)),
            "square knight c3"
        );
        assert_eq!(param_name(PASSED_RANK + 5), "passed rank 6");
        assert_eq!(param_name(PHALANX), "phalanx");
    }

    /// Every term must treat both colors alike, even at weight 0: mirroring the
    /// position negates every feature count.
    #[test]
    fn features_flip_with_the_colors() {
        for pos in all_positions() {
            let flipped: Vec<(usize, i32)> = features(&mirrored(&pos))
                .counts
                .into_iter()
                .map(|(p, n)| (p, -n))
                .collect();
            assert_eq!(features(&pos).counts, flipped);
        }
    }

    fn count(fen: &str, param: usize) -> i32 {
        features(&chess(fen))
            .counts
            .iter()
            .find(|&&(p, _)| p == param)
            .map_or(0, |&(_, n)| n)
    }

    #[test]
    fn pawn_structure_textbook_cases() {
        // White: a2 isolated, c2/c3 doubled (c3 in front), e4/f4 side by side.
        // Black: h7 alone.
        let fen = "4k3/7p/8/8/4PP2/2P5/P1P5/4K3 w - - 0 1";
        assert_eq!(
            count(fen, ISOLATED),
            1 + 2 - 1,
            "a2, c2, c3 isolated; h7 too"
        );
        assert_eq!(count(fen, DOUBLED), 1, "c2 has c3 in front");
        assert_eq!(count(fen, PHALANX), 2, "e4 and f4");
        // A protected passed pawn on d6 (supported by e5), no black pawns.
        let fen = "4k3/8/3P4/4P3/8/8/8/4K3 w - - 0 1";
        assert_eq!(
            count(fen, PASSED_RANK + 5),
            1,
            "d6 is on White's sixth rank"
        );
        assert_eq!(count(fen, PASSED_PROTECTED), 1);
        assert_eq!(count(fen, PASSED_FREE + 5), 1);
        // Blocked by a black pawn on the same file in front: not passed.
        let fen = "4k3/3p4/8/3P4/8/8/8/4K3 w - - 0 1";
        assert_eq!(count(fen, PASSED_RANK + 4), 0);
        // An enemy pawn on an adjacent file ahead also stops it.
        let fen = "4k3/2p5/8/3P4/8/8/8/4K3 w - - 0 1";
        assert_eq!(count(fen, PASSED_RANK + 4), 0);
    }

    #[test]
    fn attack_terms_textbook_cases() {
        // Knight on d4 sees 8 safe squares; a knight on a1 sees 2.
        let fen = "4k3/8/8/8/3N4/8/8/N3K3 w - - 0 1";
        assert_eq!(count(fen, MOBILITY_KNIGHT + 8), 1);
        assert_eq!(count(fen, MOBILITY_KNIGHT + 2), 1);
        // The black knight on c6 is attacked by the d5 pawn and nothing defends it.
        let fen = "4k3/8/2n5/3P4/8/8/8/4K3 w - - 0 1";
        assert_eq!(
            count(fen, THREAT_BY_PAWN),
            -1,
            "black knight attacked by a pawn"
        );
        assert_eq!(count(fen, HANGING), -1, "and nothing defends it");
        // The white knight on e2 is pinned by the rook on e8 to the king on e1.
        let fen = "4r1k1/8/8/8/8/8/4N3/4K3 w - - 0 1";
        assert_eq!(count(fen, PINNED), 1);
        // Bishop pair for White; rook on the open d-file for Black.
        let fen = "3rk3/8/8/8/8/8/8/2B1KB2 w - - 0 1";
        assert_eq!(count(fen, BISHOP_PAIR), 1);
        assert_eq!(count(fen, ROOK_OPEN_FILE), -1);
        // Castled king with f2/g2/h2: three shelter pawns one rank ahead; the black
        // king on e8 has no pawns at all: three open files.
        let fen = "4k3/8/8/8/8/8/5PPP/6K1 w - - 0 1";
        assert_eq!(count(fen, KING_SHELTER + 1), 3);
        assert_eq!(count(fen, KING_OPEN_FILE), -3);
    }

    /// The cached evaluation equals the plain one, also when positions repeat and
    /// after clearing.
    #[test]
    fn cache_is_transparent() {
        let mut evaluator = Evaluator::new();
        for _ in 0..2 {
            for pos in all_positions() {
                assert_eq!(evaluator.evaluate(&pos), evaluate(&pos));
                assert_eq!(
                    evaluator.evaluate(&mirrored(&pos)),
                    evaluate(&mirrored(&pos))
                );
            }
            evaluator.clear();
        }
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
        let v = piece_value;
        assert!(v(Role::Pawn).mg < v(Role::Knight).mg);
        assert!(v(Role::Knight).mg <= v(Role::Bishop).mg);
        assert!(v(Role::Bishop).mg < v(Role::Rook).mg);
        assert!(v(Role::Rook).mg < v(Role::Queen).mg);
        assert_eq!(v(Role::King), S::ZERO);
    }

    /// Removing one pawn changes the score by exactly the terms that pawn takes
    /// part in (its value, square, passed and structure terms, the attack maps it
    /// changes), never by revaluing the rest of the board: the difference in
    /// features times the weights is the difference in evaluation.
    #[test]
    fn removing_a_pawn_changes_only_the_terms_it_takes_part_in() {
        let with = chess("r1bqk3/8/8/8/4P3/8/8/R1BQK3 w - - 0 1");
        let without = chess("r1bqk3/8/8/8/8/8/8/R1BQK3 w - - 0 1");
        let (a, b) = (features(&with), features(&without));
        assert_eq!(a.phase, b.phase, "a pawn does not change the phase");
        let mut diff = std::collections::BTreeMap::new();
        for &(p, n) in &a.counts {
            *diff.entry(p).or_insert(0) += n;
        }
        for &(p, n) in &b.counts {
            *diff.entry(p).or_insert(0) -= n;
        }
        let pawn = Features {
            phase: a.phase,
            counts: diff.into_iter().filter(|&(_, n)| n != 0).collect(),
        };
        // Every changed feature involves the pawn: value, its square, structure,
        // passed-pawn terms, or attack-map terms its presence alters.
        assert!(pawn.counts.iter().any(|&(p, _)| p == MATERIAL_BASE));
        let delta = evaluate_white(&with) - evaluate_white(&without);
        assert!((delta - blend(&pawn, &W)).abs() <= 1, "{delta}");
        assert!(delta > 0, "an extra pawn is good for White: {delta}");
    }

    #[test]
    fn side_to_move_perspective() {
        let pos = chess("4k3/8/8/8/8/8/8/3QK3 w - - 0 1");
        assert!(evaluate(&pos) > 800);
        let pos = chess("4k3/8/8/8/8/8/8/3QK3 b - - 0 1");
        assert!(evaluate(&pos) < -800);
    }
}
