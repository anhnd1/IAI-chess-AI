//! Post-game review: analyze every position, classify every move by how much it
//! changed the mover's winning chances, and attach facts that explain it.

use andy_engine::shakmaty::{Color, Move, Position as _};
use andy_engine::{Book, Limits, Position, Score, Searcher};
use serde::Serialize;

use crate::facts::{self, Fact, fork, names, san, san_line};
use crate::material::{line_outcome, see};

/// Plies of the engine line used when measuring material swings.
const LINE_PLIES: usize = 6;
/// At most this many facts per move, most important first.
const MAX_FACTS: usize = 3;

#[derive(Debug, Clone)]
pub struct ReviewOptions {
    /// Search effort per position. A node budget (not time) keeps reviews
    /// reproducible.
    pub nodes_per_position: u64,
}

impl Default for ReviewOptions {
    fn default() -> Self {
        Self {
            nodes_per_position: 400_000,
        }
    }
}

/// Ordered from good to bad, so `class >= Class::Inaccuracy` means "an error".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Book,
    Forced,
    Best,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
}

/// An evaluation from White's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Eval {
    Cp(i32),
    /// Mate in `n` moves; positive if White mates.
    Mate(i32),
    /// Checkmate on the board; the value is the winner.
    Won(&'static str),
}

#[derive(Debug, Clone, Serialize)]
pub struct Line {
    pub san: Vec<String>,
    pub uci: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MoveReview {
    pub ply: usize,
    pub color: &'static str,
    pub san: String,
    pub uci: String,
    pub class: Class,
    /// Evaluation after the move.
    pub eval: Eval,
    /// White's winning chances (0–100) after the move.
    pub white_win: f64,
    /// How much the mover's winning chances dropped (0–100).
    pub win_loss: f64,
    /// Lichess-style move accuracy (0–100).
    pub accuracy: f64,
    /// The engine's choice, when the played move was not it.
    pub best: Option<Line>,
    pub facts: Vec<Fact>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SideSummary {
    pub accuracy: f64,
    pub best: usize,
    pub good: usize,
    pub book: usize,
    pub inaccuracies: usize,
    pub mistakes: usize,
    pub blunders: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameReview {
    pub start_eval: Eval,
    pub start_white_win: f64,
    pub moves: Vec<MoveReview>,
    pub white: SideSummary,
    pub black: SideSummary,
}

struct Analysis {
    /// From the side to move's point of view.
    score: Score,
    pv: Vec<Move>,
    legal: usize,
    mated: bool,
}

/// Winning chances (0–100) for the side the score belongs to, using the
/// logistic curve Lichess uses for its evaluation bar and accuracy.
pub fn win_percent(score: Score) -> f64 {
    match score {
        Score::Cp(cp) => {
            let cp = f64::from(cp.clamp(-1000, 1000));
            50.0 + 50.0 * (2.0 / (1.0 + (-0.003_682_08 * cp).exp()) - 1.0)
        }
        Score::Mate(n) if n > 0 => 100.0,
        Score::Mate(_) => 0.0,
    }
}

/// Lichess-style accuracy of one move from the drop in winning chances.
pub fn move_accuracy(win_loss: f64) -> f64 {
    (103.166_8 * (-0.043_544 * win_loss.max(0.0)).exp() - 3.166_9).clamp(0.0, 100.0)
}

fn classify(win_loss: f64) -> Class {
    match win_loss {
        l if l >= 15.0 => Class::Blunder,
        l if l >= 10.0 => Class::Mistake,
        l if l >= 5.0 => Class::Inaccuracy,
        _ => Class::Good,
    }
}

fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "white",
        Color::Black => "black",
    }
}

fn white_eval(analysis: &Analysis, turn: Color) -> Eval {
    if analysis.mated {
        return Eval::Won(color_name(!turn));
    }
    let sign = if turn == Color::White { 1 } else { -1 };
    match analysis.score {
        Score::Cp(cp) => Eval::Cp(sign * cp),
        Score::Mate(n) => Eval::Mate(sign * n),
    }
}

fn uci(m: Move) -> String {
    m.to_uci(andy_engine::shakmaty::CastlingMode::Standard)
        .to_string()
}

/// Reviews a game given its start position (`None` = standard) and UCI moves.
/// `progress(done, total)` is called after each analyzed position.
pub fn review_game(
    start_fen: Option<&str>,
    moves: &[String],
    book: Option<&Book>,
    options: &ReviewOptions,
    mut progress: impl FnMut(usize, usize),
) -> Result<GameReview, String> {
    let mut pos = match start_fen {
        Some(fen) => Position::from_fen(fen).map_err(|e| e.to_string())?,
        None => Position::startpos(),
    };
    let mut positions = vec![pos.clone()];
    let mut played = Vec::with_capacity(moves.len());
    for m in moves {
        played.push(pos.play_uci(m).map_err(|e| e.to_string())?);
        positions.push(pos.clone());
    }

    let total = positions.len();
    let mut searcher = Searcher::new();
    let mut analyses = Vec::with_capacity(total);
    for (i, p) in positions.iter().enumerate() {
        let legal = p.legal_moves().len();
        let mut p = p.clone();
        let limits = Limits {
            nodes: Some(options.nodes_per_position),
            ..Limits::default()
        };
        let result = searcher.search(&mut p, limits, |_| {});
        analyses.push(Analysis {
            score: result.score,
            pv: result.pv,
            legal,
            mated: legal == 0 && p.is_check(),
        });
        progress(i + 1, total);
    }

    let mut reviews = Vec::with_capacity(played.len());
    for (i, &m) in played.iter().enumerate() {
        let previous = i.checked_sub(2).map(|j| played[j]);
        reviews.push(review_move(
            i,
            m,
            &positions[i],
            [&analyses[i], &analyses[i + 1]],
            previous,
            book,
        ));
    }

    let start_turn = positions[0].turn();
    let start_win = win_percent(analyses[0].score);
    Ok(GameReview {
        start_eval: white_eval(&analyses[0], start_turn),
        start_white_win: if start_turn == Color::White {
            start_win
        } else {
            100.0 - start_win
        },
        white: summarize(&reviews, "white"),
        black: summarize(&reviews, "black"),
        moves: reviews,
    })
}

fn review_move(
    ply: usize,
    m: Move,
    position: &Position,
    [before, after]: [&Analysis; 2],
    previous: Option<Move>,
    book: Option<&Book>,
) -> MoveReview {
    let pos = position.chess();
    let mover = pos.turn();
    let mut next = pos.clone();
    next.play_unchecked(m);

    let win_before = win_percent(before.score);
    let win_after = if after.mated {
        100.0
    } else {
        100.0 - win_percent(after.score)
    };
    let win_loss = (win_before - win_after).max(0.0);
    let is_best = before.pv.first() == Some(&m);
    let in_book = book.is_some_and(|b| b.moves(position).iter().any(|&(bm, _)| bm == m));

    let class = if after.mated || is_best {
        Class::Best
    } else if in_book && win_loss < 10.0 {
        Class::Book
    } else if before.legal == 1 {
        Class::Forced
    } else {
        classify(win_loss)
    };

    let facts = if after.mated {
        vec![Fact::Checkmate]
    } else {
        explain(pos, &next, m, before, after, class, previous)
    };

    let best = (!matches!(class, Class::Best | Class::Book | Class::Forced))
        .then(|| before.pv.first().copied())
        .flatten()
        .map(|_| Line {
            san: san_line(pos, &before.pv, 6),
            uci: before.pv.iter().take(6).map(|&m| uci(m)).collect(),
        });

    MoveReview {
        ply,
        color: color_name(mover),
        san: san(pos, m),
        uci: uci(m),
        class,
        eval: white_eval(after, !mover),
        white_win: if mover == Color::White {
            win_after
        } else {
            100.0 - win_after
        },
        win_loss,
        accuracy: move_accuracy(win_loss),
        best,
        facts,
    }
}

fn explain(
    pos: &andy_engine::shakmaty::Chess,
    next: &andy_engine::shakmaty::Chess,
    m: Move,
    before: &Analysis,
    after: &Analysis,
    class: Class,
    previous: Option<Move>,
) -> Vec<Fact> {
    let mover = pos.turn();
    let is_best = class == Class::Best;
    let mut out = Vec::new();

    // Mates come first: nothing else matters as much.
    let had_mate = matches!(before.score, Score::Mate(n) if n > 0);
    let keeps_mate = matches!(after.score, Score::Mate(n) if n < 0);
    if let Score::Mate(n) = before.score
        && n > 0
    {
        if keeps_mate {
            out.push(Fact::FindsMate { moves: n });
        } else {
            out.push(Fact::MissedMate {
                moves: n,
                line: san_line(pos, &before.pv, 2 * n as usize),
            });
        }
    }
    let already_lost = matches!(before.score, Score::Mate(n) if n < 0);
    if let Score::Mate(k) = after.score
        && k > 0
        && !already_lost
    {
        out.push(Fact::AllowsMate {
            moves: k,
            line: san_line(next, &after.pv, 2 * k as usize),
        });
    }

    // Material: what the played move leads to versus what the best move leads to.
    if !had_mate && out.is_empty() {
        let played_line: Vec<Move> = std::iter::once(m).chain(after.pv.iter().copied()).collect();
        let played_out = line_outcome(pos, &played_line, mover, LINE_PLIES);
        let best_out = line_outcome(pos, &before.pv, mover, LINE_PLIES);

        // Only call it a loss when the engine agrees the move was an error;
        // otherwise the material went for compensation (a sacrifice or a gambit).
        if class >= Class::Inaccuracy
            && played_out.net <= -100
            && played_out.net < best_out.net - 50
        {
            let reply = after.pv.first().copied();
            match reply {
                Some(r)
                    if r.is_capture()
                        && next.board().color_at(r.to()) == Some(mover)
                        && see(next.board(), r.to(), !mover) > 0 =>
                {
                    let role = next.board().role_at(r.to()).expect("captured piece");
                    out.push(Fact::HangsPiece {
                        piece: facts::role_name(role),
                        square: r.to().to_string(),
                        capture: san(next, r),
                    });
                }
                Some(r) => out.push(facts::loses(&played_out, san(next, r))),
                None => {}
            }
        } else if played_out.net >= 100 && class <= Class::Good {
            out.push(Fact::WinsMaterial {
                won: names(&played_out.won),
                lost: names(&played_out.lost),
            });
        }
        if !is_best && best_out.net >= 100 && best_out.net - played_out.net >= 100 {
            out.push(Fact::MissedMaterial {
                won: names(&best_out.won),
                lost: names(&best_out.lost),
                line: san_line(pos, &before.pv, 4),
            });
        }
    }

    // Forks: the move itself, the reply it allows, or the one it missed.
    if let Some((by, targets)) = fork(pos, m) {
        out.push(Fact::Fork {
            by: facts::role_name(by),
            targets: names(&targets),
        });
    }
    if class >= Class::Inaccuracy
        && let Some(&r) = after.pv.first()
        && let Some((by, targets)) = fork(next, r)
    {
        out.push(Fact::AllowsFork {
            by: facts::role_name(by),
            targets: names(&targets),
            reply: san(next, r),
        });
    }
    if !is_best
        && let Some(&b) = before.pv.first()
        && let Some((by, targets)) = fork(pos, b)
    {
        out.push(Fact::MissedFork {
            by: facts::role_name(by),
            targets: names(&targets),
            best: san(pos, b),
        });
    }

    out.extend(facts::opening(pos, m, previous));
    out.truncate(MAX_FACTS);
    out
}

fn summarize(reviews: &[MoveReview], color: &str) -> SideSummary {
    let mine: Vec<&MoveReview> = reviews.iter().filter(|r| r.color == color).collect();
    let mut s = SideSummary::default();
    if mine.is_empty() {
        return s;
    }
    s.accuracy = mine.iter().map(|r| r.accuracy).sum::<f64>() / mine.len() as f64;
    for r in mine {
        match r.class {
            Class::Best => s.best += 1,
            Class::Good | Class::Forced => s.good += 1,
            Class::Book => s.book += 1,
            Class::Inaccuracy => s.inaccuracies += 1,
            Class::Mistake => s.mistakes += 1,
            Class::Blunder => s.blunders += 1,
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(fen: Option<&str>, moves: &str) -> GameReview {
        let moves: Vec<String> = moves.split_whitespace().map(str::to_owned).collect();
        review_game(
            fen,
            &moves,
            None,
            &ReviewOptions {
                nodes_per_position: 60_000,
            },
            |_, _| {},
        )
        .unwrap()
    }

    #[test]
    fn win_percent_curve() {
        assert!((win_percent(Score::Cp(0)) - 50.0).abs() < 1e-9);
        assert!(win_percent(Score::Cp(300)) > 70.0);
        assert_eq!(win_percent(Score::Mate(3)), 100.0);
        assert_eq!(win_percent(Score::Mate(-2)), 0.0);
        assert!((move_accuracy(0.0) - 100.0).abs() < 0.01);
        assert!(move_accuracy(30.0) < 30.0);
    }

    #[test]
    fn scholars_mate_review() {
        // 1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6?? 4. Qxf7#
        let r = review(None, "e2e4 e7e5 f1c4 b8c6 d1h5 g8f6 h5f7");
        assert_eq!(r.moves.len(), 7);
        let nf6 = &r.moves[5];
        assert_eq!(nf6.san, "Nf6");
        assert_eq!(nf6.class, Class::Blunder);
        assert!(
            nf6.facts
                .iter()
                .any(|f| matches!(f, Fact::AllowsMate { moves: 1, .. })),
            "{:?}",
            nf6.facts
        );
        let mate = &r.moves[6];
        assert_eq!(mate.class, Class::Best);
        assert_eq!(mate.facts, [Fact::Checkmate]);
        assert_eq!(mate.eval, Eval::Won("white"));
        assert!(r.black.blunders >= 1);
        assert!(r.white.accuracy > r.black.accuracy);
    }

    #[test]
    fn hanging_piece_is_explained() {
        // White plays Nd5?? where the e6 pawn takes it for free.
        let r = review(Some("4k3/8/4p3/8/8/2N5/8/4K3 w - - 0 1"), "c3d5");
        let m = &r.moves[0];
        assert!(m.class >= Class::Mistake, "{:?}", m.class);
        assert!(
            m.facts.iter().any(|f| matches!(
                f,
                Fact::HangsPiece {
                    piece: "knight",
                    ..
                }
            )),
            "{:?}",
            m.facts
        );
        assert!(m.best.is_some());
    }

    #[test]
    fn missed_free_material_is_explained() {
        // Black's queen on d5 is free (Nxd5), but White plays a quiet move.
        let r = review(Some("4k3/8/8/3q4/8/2N5/8/4K3 w - - 0 1"), "e1e2");
        let m = &r.moves[0];
        assert_eq!(m.class, Class::Blunder);
        assert!(
            m.facts
                .iter()
                .any(|f| matches!(f, Fact::MissedMaterial { won, .. } if won.contains(&"queen"))),
            "{:?}",
            m.facts
        );
    }

    #[test]
    fn reviews_are_reproducible() {
        let a = review(None, "e2e4 e7e5 g1f3 b8c6");
        let b = review(None, "e2e4 e7e5 g1f3 b8c6");
        let classes = |r: &GameReview| r.moves.iter().map(|m| m.class).collect::<Vec<_>>();
        assert_eq!(classes(&a), classes(&b));
    }
}
