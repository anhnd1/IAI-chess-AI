//! Andy engine core. Chess rules come from [`shakmaty`]; this crate adds the
//! search, evaluation, and supporting tools on top. No I/O lives here.

pub mod perft;

pub use shakmaty;
