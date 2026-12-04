//! Polyglot opening book: reading, move decoding, and move selection with variety.

use std::path::Path;
use std::sync::atomic::Ordering;

use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Move, Role, Square};

use crate::position::Position;
use crate::rng::Rng;
use crate::search::{Limits, MATE, Score, Searcher};

/// In `Varied` mode, moves weighted below this share of the top move are dropped,
/// so rare (often bad) book moves are never played.
const VARIED_MIN_SHARE: f64 = 0.02;

/// How to pick among the book moves of a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookMode {
    /// Always the highest-weighted move.
    Best,
    /// Random, proportional to the book weights.
    Weighted,
    /// Random with flattened weights (see [`BookPolicy::variety`]).
    Varied,
}

#[derive(Debug, Clone, Copy)]
pub struct BookPolicy {
    pub mode: BookMode,
    /// `Varied` mode only: 0 behaves like `Weighted`, 100 picks uniformly among the
    /// moves that pass the minimum-share filter. Weights are raised to the power
    /// `1 - variety/100`.
    pub variety: u8,
}

impl Default for BookPolicy {
    fn default() -> Self {
        Self {
            mode: BookMode::Varied,
            variety: 50,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    key: u64,
    raw_move: u16,
    weight: u16,
}

#[derive(Debug, Clone, Default)]
pub struct Book {
    /// Sorted by key; equal keys keep file order.
    entries: Vec<Entry>,
}

impl Book {
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        Ok(Self::from_bytes(&std::fs::read(path)?))
    }

    /// Parses Polyglot data: 16-byte big-endian records of key, move, weight, learn.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let (records, _) = bytes.as_chunks::<16>();
        let mut entries: Vec<Entry> = records
            .iter()
            .map(|c| Entry {
                key: u64::from_be_bytes(c[0..8].try_into().unwrap()),
                raw_move: u16::from_be_bytes([c[8], c[9]]),
                weight: u16::from_be_bytes([c[10], c[11]]),
            })
            .collect();
        entries.sort_by_key(|e| e.key);
        Self { entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Legal book moves for the position with their weights, highest weight first.
    /// Entries with zero weight or moves that are not legal here are skipped.
    pub fn moves(&self, pos: &Position) -> Vec<(Move, u16)> {
        let key = pos.key();
        let start = self.entries.partition_point(|e| e.key < key);
        let legal = pos.legal_moves();
        let mut moves: Vec<(Move, u16)> = self.entries[start..]
            .iter()
            .take_while(|e| e.key == key)
            .filter(|e| e.weight > 0)
            .filter_map(|e| decode(e.raw_move, &legal).map(|m| (m, e.weight)))
            .collect();
        moves.sort_by_key(|&(_, w)| std::cmp::Reverse(w));
        moves
    }

    /// Picks a book move according to `policy`, or `None` if out of book.
    pub fn choose(&self, pos: &Position, policy: BookPolicy, rng: &mut Rng) -> Option<Move> {
        let moves = self.moves(pos);
        let top = moves.first()?.1;
        let weights: Vec<f64> = match policy.mode {
            BookMode::Best => return Some(moves[0].0),
            BookMode::Weighted => moves.iter().map(|&(_, w)| f64::from(w)).collect(),
            BookMode::Varied => {
                let exponent = 1.0 - f64::from(policy.variety.min(100)) / 100.0;
                let cutoff = f64::from(top) * VARIED_MIN_SHARE;
                moves
                    .iter()
                    .map(|&(_, w)| {
                        let w = f64::from(w);
                        if w >= cutoff { w.powf(exponent) } else { 0.0 }
                    })
                    .collect()
            }
        };
        let mut r = rng.next_f64() * weights.iter().sum::<f64>();
        for (i, w) in weights.iter().enumerate() {
            if r < *w {
                return Some(moves[i].0);
            }
            r -= w;
        }
        Some(moves[0].0)
    }
}

/// Second opinion on a book move: a short search of the position and of the position
/// after the book move. Returns `false` when the book move scores more than `margin`
/// centipawns below the search's own best move, so a bad book entry is never played
/// blindly. `depth` is the depth of the first search; the reply search goes one ply
/// less, so both look equally far ahead.
pub fn book_move_is_sound(
    searcher: &mut Searcher,
    pos: &Position,
    m: Move,
    depth: u32,
    margin: i32,
) -> bool {
    let limits = |depth: u32| Limits {
        depth: Some(depth.max(1)),
        ..Limits::default()
    };
    searcher.stop_handle().store(false, Ordering::Relaxed);
    searcher.ponder_handle().store(false, Ordering::Relaxed);
    let mut root = pos.clone();
    let best = searcher.search(&mut root, limits(depth), |_| {});
    if best.best_move == Some(m) {
        return true;
    }
    let mut after = pos.clone();
    after.play(m);
    let reply = searcher.search(&mut after, limits(depth.saturating_sub(1)), |_| {});
    let book_score = if reply.best_move.is_none() {
        // The book move ends the game: checkmate (best possible) or stalemate.
        if after.is_check() { MATE } else { 0 }
    } else {
        -centipawns(reply.score)
    };
    centipawns(best.score) - book_score <= margin
}

/// Mate scores as very large centipawn values, so they compare naturally.
fn centipawns(score: Score) -> i32 {
    match score {
        Score::Cp(cp) => cp,
        Score::Mate(n) if n > 0 => MATE - n,
        Score::Mate(n) => -MATE - n,
    }
}

/// Polyglot move encoding: to-file (bits 0-2), to-rank (3-5), from-file (6-8),
/// from-rank (9-11), promotion (12-14: none, N, B, R, Q). Castling is encoded as the
/// king capturing its own rook, which is exactly Chess960-style UCI.
fn decode(raw: u16, legal: &[Move]) -> Option<Move> {
    let square = |bits: u16| Square::new(u32::from(bits & 0x3f));
    let to = square(raw);
    let from = square(raw >> 6);
    let promotion = match (raw >> 12) & 7 {
        0 => None,
        1 => Some(Role::Knight),
        2 => Some(Role::Bishop),
        3 => Some(Role::Rook),
        4 => Some(Role::Queen),
        _ => return None,
    };
    legal.iter().copied().find(|m| {
        matches!(
            m.to_uci(CastlingMode::Chess960),
            UciMove::Normal { from: f, to: t, promotion: p } if f == from && t == to && p == promotion
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(key: u64, raw_move: u16, weight: u16) -> Vec<u8> {
        let mut r = Vec::with_capacity(16);
        r.extend_from_slice(&key.to_be_bytes());
        r.extend_from_slice(&raw_move.to_be_bytes());
        r.extend_from_slice(&weight.to_be_bytes());
        r.extend_from_slice(&0u32.to_be_bytes());
        r
    }

    /// Encodes `from`/`to` (0..64) like Polyglot does.
    fn raw(from: u16, to: u16) -> u16 {
        (from << 6) | to
    }

    #[test]
    fn decodes_moves_and_castling() {
        let pos = Position::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        let key = pos.key();
        // e1h1 (castle short), a1a8 (rook capture), and an entry for another position.
        let mut bytes = record(key, raw(4, 7), 10);
        bytes.extend(record(key, raw(0, 56), 5));
        bytes.extend(record(key ^ 1, raw(0, 8), 99));
        let book = Book::from_bytes(&bytes);
        let moves: Vec<String> = book
            .moves(&pos)
            .iter()
            .map(|(m, _)| m.to_uci(CastlingMode::Standard).to_string())
            .collect();
        assert_eq!(moves, ["e1g1", "a1a8"]);
    }

    #[test]
    fn best_mode_and_out_of_book() {
        let pos = Position::startpos();
        let bytes = [
            record(pos.key(), raw(12, 28), 100),
            record(pos.key(), raw(11, 27), 300),
        ]
        .concat();
        let book = Book::from_bytes(&bytes);
        let policy = BookPolicy {
            mode: BookMode::Best,
            variety: 0,
        };
        let m = book.choose(&pos, policy, &mut Rng::new(1)).unwrap();
        assert_eq!(m.to_uci(CastlingMode::Standard).to_string(), "d2d4");

        let mut after = Position::startpos();
        after.play_uci("a2a3").unwrap();
        assert_eq!(book.choose(&after, policy, &mut Rng::new(1)), None);
    }

    #[test]
    fn guard_rejects_a_book_move_that_hangs_the_queen() {
        let mut pos = Position::startpos();
        pos.play_uci("e2e4").unwrap();
        pos.play_uci("d7d5").unwrap();
        let mv = |uci: &str| pos.clone().play_uci(uci).unwrap();
        let mut searcher = Searcher::new();
        // 2.Qg4?? Bxg4 loses the queen; 2.exd5 is the main line.
        assert!(!book_move_is_sound(&mut searcher, &pos, mv("d1g4"), 5, 150));
        assert!(book_move_is_sound(&mut searcher, &pos, mv("e4d5"), 5, 150));
    }

    #[test]
    fn varied_mode_spreads_choices_and_skips_rare_moves() {
        let pos = Position::startpos();
        // e4 1000, d4 1000, c4 250, a3 10 (below the 2% share: never played).
        let bytes = [
            record(pos.key(), raw(12, 28), 1000),
            record(pos.key(), raw(11, 27), 1000),
            record(pos.key(), raw(10, 26), 250),
            record(pos.key(), raw(8, 16), 10),
        ]
        .concat();
        let book = Book::from_bytes(&bytes);
        let count = |variety: u8| {
            let mut rng = Rng::new(7);
            let policy = BookPolicy {
                mode: BookMode::Varied,
                variety,
            };
            let mut c4 = 0;
            for _ in 0..10_000 {
                let m = book.choose(&pos, policy, &mut rng).unwrap();
                let uci = m.to_uci(CastlingMode::Standard).to_string();
                assert_ne!(uci, "a2a3");
                c4 += usize::from(uci == "c2c4");
            }
            c4
        };
        // Proportional: c4 ~ 250/2250 = 11%. Uniform over 3 moves: ~33%.
        let (low, high) = (count(0), count(100));
        assert!((900..1300).contains(&low), "variety 0: {low}");
        assert!((3000..3700).contains(&high), "variety 100: {high}");
    }
}
