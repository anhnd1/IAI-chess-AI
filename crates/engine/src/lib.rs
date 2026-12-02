//! Andy engine core. Chess rules come from [`shakmaty`]; this crate adds the
//! environment wrapper, evaluation, search, and supporting tools. No I/O lives here.

pub mod eval;
pub mod perft;
pub mod position;
mod pst;
pub mod search;

pub use position::{GameEnd, Position, PositionError, Termination};
pub use search::{IterationInfo, Limits, Score, SearchResult, Searcher};
pub use shakmaty;
