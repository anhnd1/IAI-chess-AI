//! Search: fail-soft negamax alpha-beta with iterative deepening.
//!
//! - quiescence orders captures, includes queen promotions, and searches all evasions
//!   when in check; the main search extends checks instead of stopping in check
//! - repetitions, the fifty-move rule, and insufficient material are draws
//! - mate scores count plies, so shorter mates score higher
//! - a bounded, key-verified transposition table supplies the move searched first
//! - killers are indexed by ply; history uses bonus/malus with gravity and is aged
//! - null-move pruning has a zugzwang guard
//! - the clock is checked inside the search; all state lives in [`Searcher`]

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use shakmaty::{Board, Color, Move, Position as _, Role};

use crate::eval::Evaluator;
use crate::position::Position;
use crate::see::{see, value as see_value};
use crate::time::{self, TimeBudget};
use crate::tt::{Bound, TranspositionTable, pack_move};

/// Maximum search depth in plies.
pub const MAX_PLY: usize = 128;
/// Score for delivering mate at the root; mate in `n` plies scores `MATE - n`.
pub const MATE: i32 = 32_000;
/// Any score at least this large (in absolute value) is a mate score.
pub const MATE_BOUND: i32 = MATE - MAX_PLY as i32;
/// Larger than any reachable score.
pub const INFINITY: i32 = MATE + 1;

/// How often (in nodes) the clock and stop flag are checked.
const TIME_CHECK_INTERVAL: u64 = 1024;
/// Null-move depth reduction (fixed: reductions growing with depth lost in matches).
const NULL_MOVE_REDUCTION: u32 = 3;
/// Internal iterative reduction applies from this depth on.
const IIR_MIN_DEPTH: u32 = 4;
/// Reverse futility pruning: up to this depth, with this margin per ply.
const RFP_MAX_DEPTH: u32 = 6;
const RFP_MARGIN: i32 = 90;
/// Futility pruning of quiet moves: up to this depth, with this margin per ply.
const FUTILITY_MAX_DEPTH: u32 = 3;
const FUTILITY_MARGIN: i32 = 120;
/// Late move pruning: up to this depth, quiet moves after the first
/// `LMP_BASE + depth²` are skipped.
const LMP_MAX_DEPTH: u32 = 4;
const LMP_BASE: usize = 3;
/// Late move reductions apply from this move index on (the first moves are the TT
/// move, good captures, and killers).
const LMR_MIN_MOVES: usize = 3;
/// Quiet moves with history above this are reduced one ply less (below its
/// negative, one ply more).
const LMR_GOOD_HISTORY: i32 = 8_000;
/// History scores stay within ±MAX_HISTORY.
const MAX_HISTORY: i32 = 16_384;

// Move ordering tiers.
const ORDER_TT_MOVE: i32 = 3_000_000;
const ORDER_CAPTURE: i32 = 2_000_000;
const ORDER_KILLER_1: i32 = 1_000_000;
const ORDER_KILLER_2: i32 = 999_000;
/// Captures that lose material (by SEE) go after all quiet moves.
const ORDER_BAD_CAPTURE: i32 = -2_000_000;
/// Quiescence skips a capture that cannot lift the score to alpha even with this
/// much positional gain on top of the captured material.
const DELTA_MARGIN: i32 = 200;

/// A score as reported to the outside world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Score {
    /// Centipawns from the side to move's point of view.
    Cp(i32),
    /// Mate in `n` moves: positive if the side to move mates, negative if it gets
    /// mated, `0` if it is already checkmated.
    Mate(i32),
}

impl Score {
    /// Converts an internal search score.
    pub fn from_internal(score: i32) -> Self {
        if score >= MATE_BOUND {
            Score::Mate((MATE - score + 1) / 2)
        } else if score <= -MATE_BOUND {
            Score::Mate(-(MATE + score) / 2)
        } else {
            Score::Cp(score)
        }
    }
}

/// UCI notation: `cp 35` or `mate -3`.
impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Score::Cp(cp) => write!(f, "cp {cp}"),
            Score::Mate(n) => write!(f, "mate {n}"),
        }
    }
}

/// The side to move's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock {
    pub remaining: Duration,
    pub increment: Duration,
    /// Moves until the next time control, if the GUI says.
    pub moves_to_go: Option<u32>,
}

/// When to stop searching. With no limits at all the search runs until
/// [`MAX_PLY`] or until the stop flag is set (UCI `go infinite`).
#[derive(Debug, Clone, Default)]
pub struct Limits {
    pub depth: Option<u32>,
    pub nodes: Option<u64>,
    /// Fixed think time for this move.
    pub movetime: Option<Duration>,
    /// Clock-based time management.
    pub clock: Option<Clock>,
    /// Safety margin subtracted from every time budget (GUI/network lag).
    pub move_overhead: Duration,
}

/// Reported after every completed iteration.
#[derive(Debug, Clone)]
pub struct IterationInfo {
    pub depth: u32,
    pub seldepth: u32,
    pub score: Score,
    pub nodes: u64,
    pub elapsed: Duration,
    /// Permille of the transposition table in use.
    pub hashfull: u32,
    pub pv: Vec<Move>,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    /// `None` only when the root position has no legal moves.
    pub best_move: Option<Move>,
    pub score: Score,
    /// Depth of the last completed iteration.
    pub depth: u32,
    pub nodes: u64,
    pub pv: Vec<Move>,
}

pub struct Searcher {
    stop: Arc<AtomicBool>,
    /// While set, time limits are on hold (UCI `go ponder`); clearing it is
    /// `ponderhit`, which starts the clock from that moment.
    ponder: Arc<AtomicBool>,
    tt: TranspositionTable,
    evaluator: Evaluator,
    killers: [[Option<Move>; 2]; MAX_PLY + 1],
    /// `history[color][from][to]`.
    history: Box<[[[i32; 64]; 64]; 2]>,

    // Per-search state.
    limits: Limits,
    budget: TimeBudget,
    start: Instant,
    /// Whether this search is still pondering (mirrors `ponder` until it clears).
    pondering: bool,
    nodes: u64,
    seldepth: usize,
    depth: u32,
    aborted: bool,
    /// Triangular PV table: `pv[ply]` is the best line found from `ply`.
    pv: Vec<Vec<Move>>,
    /// Best root move of the previous iteration, searched first.
    root_best: Option<Move>,
    /// See [`Searcher::set_contempt`].
    contempt: i32,
    /// Late move reduction by `[depth][move index]`.
    lmr: Box<[[u8; 64]; 64]>,
}

impl Default for Searcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Searcher {
    pub fn new() -> Self {
        Self::with_hash(TranspositionTable::DEFAULT_MB)
    }

    /// A searcher whose transposition table uses about `mb` megabytes.
    pub fn with_hash(mb: usize) -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            ponder: Arc::new(AtomicBool::new(false)),
            tt: TranspositionTable::new(mb),
            evaluator: Evaluator::new(),
            killers: [[None; 2]; MAX_PLY + 1],
            history: Box::new([[[0; 64]; 64]; 2]),
            limits: Limits::default(),
            budget: TimeBudget::default(),
            start: Instant::now(),
            pondering: false,
            nodes: 0,
            seldepth: 0,
            depth: 0,
            aborted: false,
            pv: (0..=MAX_PLY).map(|_| Vec::with_capacity(MAX_PLY)).collect(),
            root_best: None,
            contempt: 0,
            lmr: lmr_table(),
        }
    }

    /// Contempt in centipawns: how much worse than equal a draw is for the side to
    /// move at the root (0 = a draw is worth exactly 0). With contempt, Andy avoids
    /// draws in equal positions but still takes one when every alternative is worse.
    pub fn set_contempt(&mut self, cp: i32) {
        self.contempt = cp;
    }

    /// The score of a draw for the side to move at `ply`.
    fn draw_score(&self, ply: usize) -> i32 {
        if ply.is_multiple_of(2) {
            -self.contempt
        } else {
            self.contempt
        }
    }

    /// The capture sequence the quiescence search expects from `pos` (empty when the
    /// position is already quiet, i.e. standing pat is best). Playing it gives the
    /// quiet position whose static evaluation the search would use, which is what
    /// evaluation tuning needs. Ignores time limits and the stop flag.
    pub fn quiescence_line(&mut self, pos: &mut Position) -> Vec<Move> {
        self.limits = Limits::default();
        self.depth = 0;
        self.aborted = false;
        self.qsearch(pos, 0, -INFINITY, INFINITY);
        self.pv[0].clone()
    }

    /// Resizes (and clears) the transposition table.
    pub fn set_hash(&mut self, mb: usize) {
        self.tt = TranspositionTable::new(mb);
    }

    /// Forgets everything learned so far (UCI `ucinewgame`).
    pub fn clear(&mut self) {
        self.tt.clear();
        self.evaluator.clear();
        self.killers = [[None; 2]; MAX_PLY + 1];
        *self.history = [[[0; 64]; 64]; 2];
    }

    /// A handle that stops a running search when set to `true` from another thread.
    /// The search never clears it: reset it to `false` before starting a search.
    pub fn stop_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// A handle for pondering. Set it to `true` before starting a search to hold
    /// all time limits; set it to `false` (`ponderhit`) and the search continues with
    /// its time budget counted from that moment. The search never sets it.
    pub fn ponder_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.ponder)
    }

    /// Notices a `ponderhit`: the clock starts now.
    fn update_ponder(&mut self) {
        if self.pondering && !self.ponder.load(Ordering::Relaxed) {
            self.pondering = false;
            self.start = Instant::now();
        }
    }

    /// Searches `pos` by iterative deepening until a limit is hit. `on_iteration` is
    /// called after each completed depth. If a limit cuts an iteration short, its
    /// partial result is discarded and the last completed iteration is returned.
    /// Depth 1 always completes (time limits and the stop flag apply from depth 2),
    /// so a move is always available.
    pub fn search(
        &mut self,
        pos: &mut Position,
        limits: Limits,
        mut on_iteration: impl FnMut(&IterationInfo),
    ) -> SearchResult {
        self.start = Instant::now();
        self.pondering = self.ponder.load(Ordering::Relaxed);
        self.budget = time::budget(&limits);
        self.limits = limits;
        self.nodes = 0;
        self.aborted = false;
        self.root_best = None;
        self.tt.new_search();
        self.killers = [[None; 2]; MAX_PLY + 1];
        for h in self.history.iter_mut().flatten().flatten() {
            *h /= 2;
        }

        let root_moves = pos.legal_moves();
        if root_moves.is_empty() {
            let score = if pos.is_check() { -MATE } else { 0 };
            return SearchResult {
                best_move: None,
                score: Score::from_internal(score),
                depth: 0,
                nodes: 0,
                pv: Vec::new(),
            };
        }

        let max_depth = self
            .limits
            .depth
            .unwrap_or(MAX_PLY as u32)
            .clamp(1, MAX_PLY as u32 - 1);
        let mut result = SearchResult {
            best_move: Some(root_moves[0]),
            score: Score::Cp(0),
            depth: 0,
            nodes: 0,
            pv: Vec::new(),
        };
        let mut stable_iterations = 0;

        for depth in 1..=max_depth {
            self.depth = depth;
            self.seldepth = 0;
            let score = self.negamax(pos, depth, 0, -INFINITY, INFINITY, false);
            if self.aborted {
                break;
            }
            let pv = self.pv[0].clone();
            let best = pv.first().copied();
            if best == self.root_best {
                stable_iterations += 1;
            } else {
                stable_iterations = 0;
            }
            self.root_best = best;
            result = SearchResult {
                best_move: best,
                score: Score::from_internal(score),
                depth,
                nodes: self.nodes,
                pv: pv.clone(),
            };
            on_iteration(&IterationInfo {
                depth,
                seldepth: self.seldepth as u32,
                score: result.score,
                nodes: self.nodes,
                elapsed: self.start.elapsed(),
                hashfull: self.tt.hashfull(),
                pv,
            });

            if self.should_stop_iterating(depth, score, root_moves.len(), stable_iterations) {
                break;
            }
        }
        result.nodes = self.nodes;
        result
    }

    /// Stopping early while pondering is fine: the caller holds the result until
    /// `ponderhit` (then the move is instant) or `stop`.
    fn should_stop_iterating(
        &mut self,
        depth: u32,
        score: i32,
        root_moves: usize,
        stable_iterations: u32,
    ) -> bool {
        self.update_ponder();
        let timed = self.budget.soft.is_some() || self.budget.hard.is_some();
        // A forced move needs no thought when playing on a clock.
        if timed && root_moves == 1 {
            return true;
        }
        // A mate well inside the searched depth will not change.
        if score.abs() >= MATE_BOUND && (MATE - score.abs()) * 2 < depth as i32 {
            return true;
        }
        if self.pondering {
            return false;
        }
        let elapsed = self.start.elapsed();
        if self.budget.hard.is_some_and(|hard| elapsed >= hard) {
            return true;
        }
        // Spend more while the best move keeps changing, less once it settles.
        self.budget.soft.is_some_and(|soft| {
            let scale = match stable_iterations {
                0 => 1.5,
                1..=3 => 1.0,
                _ => 0.6,
            };
            elapsed >= soft.mul_f64(scale)
        })
    }

    fn negamax(
        &mut self,
        pos: &mut Position,
        depth: u32,
        ply: usize,
        mut alpha: i32,
        beta: i32,
        allow_null: bool,
    ) -> i32 {
        self.pv[ply].clear();
        self.nodes += 1;
        self.seldepth = self.seldepth.max(ply);
        if self.check_abort() {
            return 0;
        }

        if ply > 0 && (pos.is_repetition() || pos.chess().is_insufficient_material()) {
            return self.draw_score(ply);
        }
        let in_check = pos.is_check();
        let fifty_moves = ply > 0 && pos.chess().halfmoves() >= 100;

        // Check extension: never stop the search while in check.
        let depth = if in_check { depth + 1 } else { depth };
        if depth == 0 {
            // Not in check here, so a fifty-move position is a draw even if it is
            // stalemate; quiescence handles everything else.
            return if fifty_moves {
                self.draw_score(ply)
            } else {
                self.qsearch(pos, ply, alpha, beta)
            };
        }
        // Moves are generated only when needed: a transposition-table cutoff below
        // ends most nodes before that. Checkmate is checked first where it matters.
        if fifty_moves || ply >= MAX_PLY - 1 {
            if pos.legal_moves().is_empty() {
                return if in_check {
                    -MATE + ply as i32
                } else {
                    self.draw_score(ply)
                };
            }
            return if fifty_moves {
                self.draw_score(ply)
            } else {
                self.evaluator.evaluate(pos.chess())
            };
        }

        // A PV node has an open window; everywhere else the search only asks whether
        // the score is above or below a single bound.
        let pv_node = beta - alpha > 1;
        let key = pos.key();
        let mut tt_move = None;
        if let Some(hit) = self.tt.probe(key, ply) {
            tt_move = hit.packed_move;
            if !pv_node && hit.depth >= depth {
                let cutoff = match hit.bound {
                    Bound::Exact => true,
                    Bound::Lower => hit.score >= beta,
                    Bound::Upper => hit.score <= alpha,
                };
                if cutoff {
                    return hit.score;
                }
            }
        }
        if ply == 0 {
            tt_move = self.root_best.map(pack_move).or(tt_move);
        }
        let mut moves = pos.legal_moves();
        if moves.is_empty() {
            return if in_check {
                -MATE + ply as i32
            } else {
                self.draw_score(ply)
            };
        }
        // Internal iterative reduction: with no stored best move, move ordering is a
        // guess. Such nodes were rarely important in the previous iteration, so they
        // get one ply less; the next iteration finds a stored move here.
        let depth = if tt_move.is_none() && depth >= IIR_MIN_DEPTH {
            depth - 1
        } else {
            depth
        };

        let static_eval = if in_check {
            -INFINITY
        } else {
            self.evaluator.evaluate(pos.chess())
        };

        // Reverse futility pruning: close to the leaves, a position this far above
        // beta will not fall below it in the few plies left.
        if !pv_node
            && !in_check
            && depth <= RFP_MAX_DEPTH
            && beta.abs() < MATE_BOUND
            && static_eval - RFP_MARGIN * depth as i32 >= beta
        {
            return static_eval;
        }

        if allow_null
            && !pv_node
            && !in_check
            && depth > NULL_MOVE_REDUCTION
            && beta.abs() < MATE_BOUND
            && pos.has_non_pawn_material(pos.turn())
            && static_eval >= beta
        {
            pos.play_null();
            let score = -self.negamax(
                pos,
                depth - 1 - NULL_MOVE_REDUCTION,
                ply + 1,
                -beta,
                -beta + 1,
                false,
            );
            pos.undo();
            if self.aborted {
                return 0;
            }
            if score >= beta {
                return if score >= MATE_BOUND { beta } else { score };
            }
        }

        let turn = pos.turn();
        let mut scores = [0i32; 256];
        let board = pos.chess().board();
        for (i, &m) in moves.iter().enumerate() {
            scores[i] = self.order_score(board, m, tt_move, ply, turn);
        }

        let alpha_orig = alpha;
        let mut best = -INFINITY;
        let mut best_move = None;
        let mut quiets_tried = shakmaty::MoveList::new();
        for i in 0..moves.len() {
            pick_next(&mut moves, &mut scores, i);
            let m = moves[i];
            let order = scores[i];
            pos.play(m);
            // Futility and late move pruning, near the leaves only, never for the
            // first move, captures, checks, or when in check (a mate threat must be
            // answered), and only once a non-losing score is on the board.
            if !pv_node
                && i > 0
                && is_quiet(m)
                && !in_check
                && !pos.is_check()
                && best > -MATE_BOUND
            {
                let futile = depth <= FUTILITY_MAX_DEPTH
                    && static_eval + FUTILITY_MARGIN * depth as i32 <= alpha;
                let late = depth <= LMP_MAX_DEPTH
                    && quiets_tried.len() >= LMP_BASE + (depth * depth) as usize;
                if futile || late {
                    pos.undo();
                    quiets_tried.push(m);
                    continue;
                }
            }
            // Principal variation search: the first move gets the full window; later
            // moves only have to prove they are no better than alpha (a null window),
            // and are searched again with the full window only if they are.
            let score = if i == 0 {
                -self.negamax(pos, depth - 1, ply + 1, -beta, -alpha, true)
            } else {
                // Late move reductions: with good ordering, a quiet move this far down
                // the list is rarely best, so it first gets a shallower search. If it
                // still beats alpha, it is searched again at full depth. Root moves are
                // never reduced: a quiet sacrifice at the root (a rook offer that mates)
                // must get the full depth.
                let reduction = if ply > 0
                    && depth >= 3
                    && i >= LMR_MIN_MOVES
                    && is_quiet(m)
                    && !in_check
                    && !pos.is_check()
                    && order < ORDER_KILLER_2
                    && !is_advanced_pawn_push(m, turn)
                {
                    let mut r = self.lmr[(depth as usize).min(63)][i.min(63)] as i32;
                    r -= i32::from(pv_node);
                    r -= i32::from(order > LMR_GOOD_HISTORY);
                    r += i32::from(order < -LMR_GOOD_HISTORY);
                    r.clamp(0, depth as i32 - 2) as u32
                } else {
                    0
                };
                let mut s = -self.negamax(
                    pos,
                    depth - 1 - reduction,
                    ply + 1,
                    -alpha - 1,
                    -alpha,
                    true,
                );
                if reduction > 0 && s > alpha && !self.aborted {
                    s = -self.negamax(pos, depth - 1, ply + 1, -alpha - 1, -alpha, true);
                }
                if s > alpha && s < beta && !self.aborted {
                    s = -self.negamax(pos, depth - 1, ply + 1, -beta, -alpha, true);
                }
                s
            };
            pos.undo();
            if self.aborted {
                return 0;
            }
            if score > best {
                best = score;
                best_move = Some(m);
                if score > alpha {
                    alpha = score;
                    self.update_pv(ply, m);
                    if alpha >= beta {
                        if is_quiet(m) {
                            self.reward_quiet(m, &quiets_tried, ply, depth, turn);
                        }
                        break;
                    }
                }
            }
            if is_quiet(m) {
                quiets_tried.push(m);
            }
        }

        let bound = if best >= beta {
            Bound::Lower
        } else if best > alpha_orig {
            Bound::Exact
        } else {
            Bound::Upper
        };
        self.tt.store(key, depth, best, ply, bound, best_move);
        best
    }

    /// Quiescence search: resolve captures (and queen promotions) so the static
    /// evaluation is only taken in quiet positions. In check, all evasions are
    /// searched and there is no stand-pat.
    fn qsearch(&mut self, pos: &mut Position, ply: usize, mut alpha: i32, beta: i32) -> i32 {
        self.pv[ply].clear();
        self.nodes += 1;
        self.seldepth = self.seldepth.max(ply);
        if self.check_abort() {
            return 0;
        }

        let in_check = pos.is_check();
        let mut moves = pos.legal_moves();
        if moves.is_empty() {
            return if in_check {
                -MATE + ply as i32
            } else {
                self.draw_score(ply)
            };
        }
        if ply >= MAX_PLY - 1 {
            return self.evaluator.evaluate(pos.chess());
        }

        let mut best = -INFINITY;
        if !in_check {
            let stand_pat = self.evaluator.evaluate(pos.chess());
            if stand_pat >= beta {
                return stand_pat;
            }
            alpha = alpha.max(stand_pat);
            best = stand_pat;
            let board = pos.chess().board();
            moves.retain(|m| {
                let m = *m;
                if !(m.is_capture() || m.promotion() == Some(Role::Queen)) {
                    return false;
                }
                // Delta pruning: even winning this piece for free cannot reach alpha.
                let captured = m.capture().map_or(0, see_value);
                if m.promotion().is_none() && stand_pat + captured + DELTA_MARGIN <= alpha {
                    return false;
                }
                // Captures that lose material are not worth resolving.
                see(board, m) >= 0
            });
        }

        let mut scores = [0i32; 256];
        for (i, &m) in moves.iter().enumerate() {
            scores[i] = mvv_lva(m);
        }
        for i in 0..moves.len() {
            pick_next(&mut moves, &mut scores, i);
            let m = moves[i];
            pos.play(m);
            let score = -self.qsearch(pos, ply + 1, -beta, -alpha);
            pos.undo();
            if self.aborted {
                return 0;
            }
            if score > best {
                best = score;
                if score > alpha {
                    alpha = score;
                    self.update_pv(ply, m);
                    if alpha >= beta {
                        break;
                    }
                }
            }
        }
        best
    }

    fn order_score(
        &self,
        board: &Board,
        m: Move,
        tt_move: Option<u16>,
        ply: usize,
        turn: Color,
    ) -> i32 {
        if tt_move == Some(pack_move(m)) {
            ORDER_TT_MOVE
        } else if !is_quiet(m) {
            if see(board, m) >= 0 {
                ORDER_CAPTURE + mvv_lva(m)
            } else {
                ORDER_BAD_CAPTURE + mvv_lva(m)
            }
        } else if self.killers[ply][0] == Some(m) {
            ORDER_KILLER_1
        } else if self.killers[ply][1] == Some(m) {
            ORDER_KILLER_2
        } else {
            *self.history_entry(m, turn)
        }
    }

    fn history_entry(&self, m: Move, turn: Color) -> &i32 {
        let from = m.from().map_or(0, |sq| sq as usize);
        &self.history[turn as usize][from][m.to() as usize]
    }

    /// A quiet move caused a beta cutoff: make it a killer and raise its history;
    /// lower the history of the quiet moves tried before it.
    fn reward_quiet(&mut self, m: Move, tried: &[Move], ply: usize, depth: u32, turn: Color) {
        if self.killers[ply][0] != Some(m) {
            self.killers[ply][1] = self.killers[ply][0];
            self.killers[ply][0] = Some(m);
        }
        let bonus = (depth * depth).min(1200) as i32;
        let mut update = |m: Move, bonus: i32| {
            let from = m.from().map_or(0, |sq| sq as usize);
            let h = &mut self.history[turn as usize][from][m.to() as usize];
            *h += bonus - *h * bonus.abs() / MAX_HISTORY;
        };
        update(m, bonus);
        for &q in tried {
            update(q, -bonus);
        }
    }

    fn update_pv(&mut self, ply: usize, m: Move) {
        let (head, tail) = self.pv.split_at_mut(ply + 1);
        let line = &mut head[ply];
        line.clear();
        line.push(m);
        line.extend_from_slice(&tail[0]);
    }

    fn check_abort(&mut self) -> bool {
        if self.aborted {
            return true;
        }
        if self.limits.nodes.is_some_and(|n| self.nodes > n) {
            self.aborted = true;
        } else if self.depth > 1 && self.nodes.is_multiple_of(TIME_CHECK_INTERVAL) {
            self.update_ponder();
            self.aborted = self.stop.load(Ordering::Relaxed)
                || (!self.pondering
                    && self
                        .budget
                        .hard
                        .is_some_and(|hard| self.start.elapsed() >= hard));
        }
        self.aborted
    }
}

/// Reduction grows with both depth and move index: `0.75 + ln(d)·ln(i) / 2.25`.
fn lmr_table() -> Box<[[u8; 64]; 64]> {
    let mut table = Box::new([[0u8; 64]; 64]);
    for (depth, row) in table.iter_mut().enumerate().skip(1) {
        for (index, r) in row.iter_mut().enumerate().skip(1) {
            let ln = |x: usize| (x as f64).ln();
            *r = (0.75 + ln(depth) * ln(index) / 2.25) as u8;
        }
    }
    table
}

/// A pawn reaching the sixth rank or beyond (relative to its side): often decisive,
/// never reduced.
fn is_advanced_pawn_push(m: Move, turn: Color) -> bool {
    m.role() == Role::Pawn
        && match turn {
            Color::White => m.to().rank() >= shakmaty::Rank::Sixth,
            Color::Black => m.to().rank() <= shakmaty::Rank::Third,
        }
}

fn is_quiet(m: Move) -> bool {
    !m.is_capture() && !m.is_promotion()
}

/// Most valuable victim, least valuable attacker; queen promotions count as
/// capturing a queen.
fn mvv_lva(m: Move) -> i32 {
    const VALUE: [i32; 7] = [0, 100, 300, 300, 500, 900, 0];
    let victim = m.capture().map_or(0, |r| VALUE[r as usize]);
    let promotion = m.promotion().map_or(0, |r| VALUE[r as usize]);
    (victim + promotion) * 8 - m.role() as i32
}

/// Selection sort step: move the best-scored remaining move to index `i`.
fn pick_next(moves: &mut [Move], scores: &mut [i32; 256], i: usize) {
    let best = (i..moves.len()).max_by_key(|&j| scores[j]).unwrap_or(i);
    moves.swap(i, best);
    scores.swap(i, best);
}
