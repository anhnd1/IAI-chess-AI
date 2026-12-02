//! Transposition table: a fixed-size cache of search results keyed by Zobrist key.
//!
//! Fixes L2/L10: the table has a bounded size, verifies the full key on every probe,
//! stores the best move for move ordering, and normalizes mate scores by ply.

use shakmaty::Move;

use crate::search::MATE_BOUND;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    Exact,
    /// The score is a lower bound (the node failed high).
    Lower,
    /// The score is an upper bound (the node failed low).
    Upper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TtHit {
    /// Best move in packed form; see [`pack_move`].
    pub packed_move: Option<u16>,
    /// Score already converted back to be relative to the probing ply.
    pub score: i32,
    pub depth: u32,
    pub bound: Bound,
}

/// 16 bytes. `meta` holds the bound in bits 0-1 (0 = empty slot) and the age in 2-7.
#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    key: u64,
    packed_move: u16,
    score: i16,
    depth: u8,
    meta: u8,
}

pub struct TranspositionTable {
    slots: Vec<Slot>,
    age: u8,
}

/// Packs a move into 16 bits (from, to, promotion). Only meaningful for matching
/// against the legal moves of the same position.
pub fn pack_move(m: Move) -> u16 {
    let from = m.from().map_or(0, |sq| sq as u16);
    let to = m.to() as u16;
    let promotion = m.promotion().map_or(0, |r| r as u16);
    from | (to << 6) | (promotion << 12)
}

impl TranspositionTable {
    pub const DEFAULT_MB: usize = 16;

    pub fn new(mb: usize) -> Self {
        let bytes = mb.max(1) * 1024 * 1024;
        let count = (bytes / std::mem::size_of::<Slot>()).max(1);
        // Round down to a power of two so the index is a mask.
        let count = 1usize << (usize::BITS - 1 - count.leading_zeros());
        Self {
            slots: vec![Slot::default(); count],
            age: 0,
        }
    }

    pub fn clear(&mut self) {
        self.slots.fill(Slot::default());
        self.age = 0;
    }

    /// Call once per search so entries from older searches are replaced first.
    pub fn new_search(&mut self) {
        self.age = (self.age + 1) & 0x3f;
    }

    fn index(&self, key: u64) -> usize {
        (key as usize) & (self.slots.len() - 1)
    }

    pub fn probe(&self, key: u64, ply: usize) -> Option<TtHit> {
        let slot = &self.slots[self.index(key)];
        let bound = match slot.meta & 3 {
            1 => Bound::Exact,
            2 => Bound::Lower,
            3 => Bound::Upper,
            _ => return None,
        };
        if slot.key != key {
            return None;
        }
        Some(TtHit {
            packed_move: (slot.packed_move != 0).then_some(slot.packed_move),
            score: score_from_tt(i32::from(slot.score), ply),
            depth: u32::from(slot.depth),
            bound,
        })
    }

    pub fn store(
        &mut self,
        key: u64,
        depth: u32,
        score: i32,
        ply: usize,
        bound: Bound,
        best: Option<Move>,
    ) {
        let age = self.age;
        let i = self.index(key);
        let slot = &mut self.slots[i];
        let same_position = slot.key == key && slot.meta & 3 != 0;
        let replace = same_position
            || slot.meta & 3 == 0
            || slot.meta >> 2 != age
            || depth >= u32::from(slot.depth);
        if !replace {
            return;
        }
        let packed_move = match best {
            Some(m) => pack_move(m),
            // Keep the old move for the same position rather than losing it.
            None if same_position => slot.packed_move,
            None => 0,
        };
        let bound_bits = match bound {
            Bound::Exact => 1,
            Bound::Lower => 2,
            Bound::Upper => 3,
        };
        *slot = Slot {
            key,
            packed_move,
            score: score_to_tt(score, ply) as i16,
            depth: depth.min(255) as u8,
            meta: bound_bits | (age << 2),
        };
    }

    /// Permille of the first 1000 slots used by the current search (UCI `hashfull`).
    pub fn hashfull(&self) -> u32 {
        let sample = &self.slots[..self.slots.len().min(1000)];
        let used = sample
            .iter()
            .filter(|s| s.meta & 3 != 0 && s.meta >> 2 == self.age)
            .count();
        (used * 1000 / sample.len()) as u32
    }
}

/// Mate scores are stored relative to the node, not the root, so they stay valid
/// when the same position is reached at a different ply.
fn score_to_tt(score: i32, ply: usize) -> i32 {
    let ply = ply as i32;
    if score >= MATE_BOUND {
        score + ply
    } else if score <= -MATE_BOUND {
        score - ply
    } else {
        score
    }
}

fn score_from_tt(score: i32, ply: usize) -> i32 {
    let ply = ply as i32;
    if score >= MATE_BOUND {
        score - ply
    } else if score <= -MATE_BOUND {
        score + ply
    } else {
        score
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::MATE;

    #[test]
    fn store_and_probe_verify_the_key() {
        let mut tt = TranspositionTable::new(1);
        tt.store(42, 5, 123, 0, Bound::Exact, None);
        let hit = tt.probe(42, 0).unwrap();
        assert_eq!((hit.score, hit.depth, hit.bound), (123, 5, Bound::Exact));
        // Same index, different key: a collision must not be accepted.
        let other = 42 + tt.slots.len() as u64;
        assert_eq!(tt.probe(other, 0), None);
    }

    #[test]
    fn mate_scores_are_ply_relative() {
        let mut tt = TranspositionTable::new(1);
        // Mate in 3 plies seen from ply 4 (MATE - 7 at the root).
        tt.store(7, 3, MATE - 7, 4, Bound::Exact, None);
        // Reached again at ply 6: it is still mate in 3 plies from there.
        assert_eq!(tt.probe(7, 6).unwrap().score, MATE - 9);
    }

    #[test]
    fn deeper_entries_survive_within_a_search() {
        let mut tt = TranspositionTable::new(1);
        let n = tt.slots.len() as u64;
        tt.store(1, 8, 10, 0, Bound::Exact, None);
        tt.store(1 + n, 2, 20, 0, Bound::Exact, None);
        assert!(
            tt.probe(1, 0).is_some(),
            "shallow entry must not evict deeper one"
        );
        tt.new_search();
        tt.store(1 + n, 2, 20, 0, Bound::Exact, None);
        assert!(
            tt.probe(1 + n, 0).is_some(),
            "stale entries are replaceable"
        );
    }

    #[test]
    fn size_is_bounded() {
        let tt = TranspositionTable::new(2);
        assert!(tt.slots.len() * std::mem::size_of::<Slot>() <= 2 * 1024 * 1024);
    }
}
