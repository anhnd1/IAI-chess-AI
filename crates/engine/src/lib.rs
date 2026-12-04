//! Andy engine core. Chess rules come from [`shakmaty`]; this crate adds the
//! environment wrapper, evaluation, search, opening book, and supporting tools.
//! No I/O lives here except reading a book file.

pub mod bench;
pub mod book;
pub mod eval;
pub mod perft;
pub mod position;
mod pst;
pub mod rng;
pub mod search;
pub mod see;
pub mod time;
pub mod tt;

pub use book::{Book, BookMode, BookPolicy, book_move_is_sound};
pub use position::{GameEnd, Position, PositionError, Termination};
pub use rng::Rng;
pub use search::{Clock, IterationInfo, Limits, Score, SearchResult, Searcher};
pub use shakmaty;
