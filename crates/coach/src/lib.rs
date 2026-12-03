//! Andy as a coach: post-game review with move classifications and plain-language
//! reasons (as structured [`Fact`]s that the UI turns into sentences).

pub mod facts;
pub mod material;
pub mod review;

pub use facts::Fact;
pub use review::{Class, Eval, GameReview, MoveReview, ReviewOptions, SideSummary, review_game};
