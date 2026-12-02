//! Search: fail-soft negamax alpha-beta with iterative deepening.
//!
//! All search state lives in [`Searcher`]; nothing is global (fixes L15). Depth is
//! counted honestly from the root: a depth-1 search looks at each root move once.
//! Quiescence, draw detection, the transposition table, and move ordering beyond
//! "previous best root move first" come in later roadmap steps (C3–C8).

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use shakmaty::Move;

use crate::eval::evaluate;
use crate::position::Position;

/// Maximum search depth in plies.
pub const MAX_PLY: usize = 128;
/// Score for delivering mate at the root; mate in `n` plies scores `MATE - n`.
pub const MATE: i32 = 32_000;
/// Any score at least this large (in absolute value) is a mate score.
pub const MATE_BOUND: i32 = MATE - MAX_PLY as i32;
/// Larger than any reachable score.
pub const INFINITY: i32 = MATE + 1;

/// How often (in nodes) the clock is checked.
const TIME_CHECK_INTERVAL: u64 = 2048;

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

/// When to stop searching. `None` means unlimited; with every limit `None`, the
/// search runs to [`MAX_PLY`] or until the stop flag is set.
#[derive(Debug, Clone, Default)]
pub struct Limits {
    pub depth: Option<u32>,
    pub nodes: Option<u64>,
    pub movetime: Option<Duration>,
}

/// Reported after every completed iteration.
#[derive(Debug, Clone)]
pub struct IterationInfo {
    pub depth: u32,
    pub score: Score,
    pub nodes: u64,
    pub elapsed: Duration,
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
    limits: Limits,
    start: Instant,
    nodes: u64,
    aborted: bool,
    /// Triangular PV table: `pv[ply]` is the best line found from `ply`.
    pv: Vec<Vec<Move>>,
    /// Best root move of the previous iteration, searched first.
    root_best: Option<Move>,
}

impl Default for Searcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Searcher {
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            limits: Limits::default(),
            start: Instant::now(),
            nodes: 0,
            aborted: false,
            pv: (0..=MAX_PLY).map(|_| Vec::with_capacity(MAX_PLY)).collect(),
            root_best: None,
        }
    }

    /// A handle that stops a running search when set to `true` from another thread.
    /// The flag is cleared when a new search starts.
    pub fn stop_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// Searches `pos` by iterative deepening until a limit is hit. `on_iteration` is
    /// called after each completed depth. If a limit cuts an iteration short, its
    /// partial result is discarded and the last completed iteration is returned
    /// (falling back to the first legal move if even depth 1 did not finish).
    pub fn search(
        &mut self,
        pos: &mut Position,
        limits: Limits,
        mut on_iteration: impl FnMut(&IterationInfo),
    ) -> SearchResult {
        self.stop.store(false, Ordering::Relaxed);
        self.start = Instant::now();
        self.limits = limits;
        self.nodes = 0;
        self.aborted = false;
        self.root_best = None;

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

        for depth in 1..=max_depth {
            let score = self.negamax(pos, depth, 0, -INFINITY, INFINITY);
            if self.aborted {
                break;
            }
            let pv = self.pv[0].clone();
            self.root_best = pv.first().copied();
            result = SearchResult {
                best_move: self.root_best,
                score: Score::from_internal(score),
                depth,
                nodes: self.nodes,
                pv: pv.clone(),
            };
            on_iteration(&IterationInfo {
                depth,
                score: result.score,
                nodes: self.nodes,
                elapsed: self.start.elapsed(),
                pv,
            });
            // Without pruning, a mate found within the searched depth is proven.
            if score.abs() >= MATE_BOUND && MATE - score.abs() <= depth as i32 {
                break;
            }
        }
        result.nodes = self.nodes;
        result
    }

    fn negamax(
        &mut self,
        pos: &mut Position,
        depth: u32,
        ply: usize,
        mut alpha: i32,
        beta: i32,
    ) -> i32 {
        self.pv[ply].clear();
        self.nodes += 1;
        if self.out_of_budget() {
            self.aborted = true;
            return 0;
        }

        let mut moves = pos.legal_moves();
        if moves.is_empty() {
            return if pos.is_check() {
                -MATE + ply as i32
            } else {
                0
            };
        }
        if depth == 0 || ply >= MAX_PLY - 1 {
            return evaluate(pos.chess());
        }

        if ply == 0
            && let Some(best) = self.root_best
            && let Some(i) = moves.iter().position(|&m| m == best)
        {
            moves.swap(0, i);
        }

        let mut best = -INFINITY;
        for &m in moves.iter() {
            pos.play(m);
            let score = -self.negamax(pos, depth - 1, ply + 1, -beta, -alpha);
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

    fn update_pv(&mut self, ply: usize, m: Move) {
        let (head, tail) = self.pv.split_at_mut(ply + 1);
        let line = &mut head[ply];
        line.clear();
        line.push(m);
        line.extend_from_slice(&tail[0]);
    }

    fn out_of_budget(&self) -> bool {
        if self.limits.nodes.is_some_and(|n| self.nodes > n) {
            return true;
        }
        self.nodes.is_multiple_of(TIME_CHECK_INTERVAL)
            && (self.stop.load(Ordering::Relaxed)
                || self
                    .limits
                    .movetime
                    .is_some_and(|t| self.start.elapsed() >= t))
    }
}
