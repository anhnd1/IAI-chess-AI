//! Game state for the app: position, move list, clocks, and the result. Pure logic
//! with an explicit `now` everywhere, so it is testable without real time.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use andy_engine::shakmaty::san::SanPlus;
use andy_engine::shakmaty::{CastlingMode, Color, Move, Position as _};
use andy_engine::{Position, Termination};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Player {
    Human,
    Engine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TimeMode {
    /// Both sides on a clock with increment.
    Timed { base_ms: u64, increment_ms: u64 },
    /// No clocks. The engine thinks `think_ms` per move, or until told to move
    /// when `think_ms` is 0.
    Endless { think_ms: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameConfig {
    pub white: Player,
    pub black: Player,
    pub time: TimeMode,
    #[serde(default)]
    pub fen: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Checkmate,
    Stalemate,
    InsufficientMaterial,
    ThreefoldRepetition,
    FiftyMoveRule,
    Timeout,
    /// Flag fell, but the opponent cannot possibly mate.
    TimeoutVsInsufficientMaterial,
    Resignation,
}

impl From<Termination> for Reason {
    fn from(t: Termination) -> Self {
        match t {
            Termination::Checkmate => Reason::Checkmate,
            Termination::Stalemate => Reason::Stalemate,
            Termination::InsufficientMaterial => Reason::InsufficientMaterial,
            Termination::ThreefoldRepetition => Reason::ThreefoldRepetition,
            Termination::FiftyMoveRule => Reason::FiftyMoveRule,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameResult {
    pub winner: Option<Color>,
    pub reason: Reason,
}

/// Chess clocks. Time is charged to the side to move from `running_since`.
#[derive(Debug, Clone)]
struct Clocks {
    remaining: [Duration; 2],
    increment: Duration,
    running_since: Option<Instant>,
}

impl Clocks {
    fn idx(color: Color) -> usize {
        usize::from(color == Color::White)
    }

    fn remaining(&self, color: Color, turn: Color, now: Instant) -> Duration {
        let left = self.remaining[Self::idx(color)];
        match self.running_since {
            Some(since) if color == turn => left.saturating_sub(now - since),
            _ => left,
        }
    }

    /// Charges the mover, adds the increment, and starts the opponent's clock. The
    /// first move of a game is made with the clocks stopped: it is free and starts
    /// them.
    fn press(&mut self, mover: Color, now: Instant) {
        if self.running_since.is_some() {
            let left = self.remaining(mover, mover, now);
            self.remaining[Self::idx(mover)] = left + self.increment;
        }
        self.running_since = Some(now);
    }

    fn stop(&mut self, turn: Color, now: Instant) {
        self.remaining[Self::idx(turn)] = self.remaining(turn, turn, now);
        self.running_since = None;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PlyView {
    pub san: String,
    pub uci: String,
    pub fen: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClockView {
    pub white_ms: u64,
    pub black_ms: u64,
    pub increment_ms: u64,
    /// Whose clock is running, if any.
    pub running: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResultView {
    pub winner: Option<&'static str>,
    pub reason: Reason,
}

/// Everything the UI needs to draw the game.
#[derive(Debug, Clone, Serialize)]
pub struct GameView {
    pub fen: String,
    pub start_fen: String,
    pub turn: &'static str,
    /// Legal moves as `from -> [to]` squares, for the board's drag targets.
    pub dests: BTreeMap<String, Vec<String>>,
    pub last_move: Option<[String; 2]>,
    pub check: bool,
    pub history: Vec<PlyView>,
    pub white: Player,
    pub black: Player,
    pub time: TimeMode,
    pub clock: Option<ClockView>,
    pub result: Option<ResultView>,
}

pub struct Game {
    config: GameConfig,
    start: Position,
    position: Position,
    history: Vec<PlyView>,
    clocks: Option<Clocks>,
    result: Option<GameResult>,
}

pub fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "white",
        Color::Black => "black",
    }
}

pub fn uci(m: Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

impl Game {
    pub fn new(config: GameConfig, now: Instant) -> Result<Self, String> {
        let position = match &config.fen {
            Some(fen) => Position::from_fen(fen).map_err(|e| e.to_string())?,
            None => Position::startpos(),
        };
        let clocks = match config.time {
            TimeMode::Timed {
                base_ms,
                increment_ms,
            } => Some(Clocks {
                remaining: [Duration::from_millis(base_ms); 2],
                increment: Duration::from_millis(increment_ms),
                // Clocks start with the first move, not when the board appears.
                running_since: None,
            }),
            TimeMode::Endless { .. } => None,
        };
        let mut game = Self {
            config,
            start: position.clone(),
            position,
            history: Vec::new(),
            clocks,
            result: None,
        };
        game.update_result(now);
        Ok(game)
    }

    pub fn config(&self) -> &GameConfig {
        &self.config
    }

    pub fn position(&self) -> &Position {
        &self.position
    }

    pub fn turn(&self) -> Color {
        self.position.turn()
    }

    pub fn is_over(&self) -> bool {
        self.result.is_some()
    }

    pub fn player(&self, color: Color) -> Player {
        match color {
            Color::White => self.config.white,
            Color::Black => self.config.black,
        }
    }

    pub fn player_to_move(&self) -> Player {
        self.player(self.turn())
    }

    /// Time left for `color`, if the game is timed.
    pub fn remaining(&self, color: Color, now: Instant) -> Option<Duration> {
        self.clocks
            .as_ref()
            .map(|c| c.remaining(color, self.turn(), now))
    }

    pub fn increment(&self) -> Duration {
        self.clocks.as_ref().map_or(Duration::ZERO, |c| c.increment)
    }

    /// FEN of the start position and the moves since, for UCI `position`.
    pub fn uci_position(&self) -> (String, Vec<String>) {
        let moves = self.history.iter().map(|p| p.uci.clone()).collect();
        (self.start.fen(), moves)
    }

    /// Plays a move given in UCI notation.
    pub fn play(&mut self, uci_move: &str, now: Instant) -> Result<(), String> {
        if self.is_over() {
            return Err("the game is over".into());
        }
        let mover = self.turn();
        let before = self.position.chess().clone();
        let m = self
            .position
            .play_uci(uci_move)
            .map_err(|e| e.to_string())?;
        if let Some(clocks) = &mut self.clocks {
            clocks.press(mover, now);
        }
        self.history.push(PlyView {
            san: SanPlus::from_move(before, m).to_string(),
            uci: uci(m),
            fen: self.position.fen(),
        });
        self.update_result(now);
        Ok(())
    }

    fn update_result(&mut self, now: Instant) {
        if let Some(end) = self.position.game_end() {
            self.finish(
                GameResult {
                    winner: end.winner,
                    reason: end.reason.into(),
                },
                now,
            );
        }
    }

    fn finish(&mut self, result: GameResult, now: Instant) {
        self.result = Some(result);
        let turn = self.turn();
        if let Some(clocks) = &mut self.clocks {
            clocks.stop(turn, now);
        }
    }

    /// Ends the game if the side to move has run out of time. Returns whether it did.
    pub fn check_flag(&mut self, now: Instant) -> bool {
        let turn = self.turn();
        if self.is_over() || self.remaining(turn, now) != Some(Duration::ZERO) {
            return false;
        }
        let opponent = !turn;
        let result = if self.position.chess().has_insufficient_material(opponent) {
            GameResult {
                winner: None,
                reason: Reason::TimeoutVsInsufficientMaterial,
            }
        } else {
            GameResult {
                winner: Some(opponent),
                reason: Reason::Timeout,
            }
        };
        self.finish(result, now);
        true
    }

    /// Stops the clocks (when the game is set aside); the next move restarts them.
    pub fn pause_clocks(&mut self, now: Instant) {
        let turn = self.turn();
        if let Some(clocks) = &mut self.clocks
            && clocks.running_since.is_some()
        {
            clocks.stop(turn, now);
        }
    }

    pub fn resign(&mut self, color: Color, now: Instant) {
        if !self.is_over() {
            self.finish(
                GameResult {
                    winner: Some(!color),
                    reason: Reason::Resignation,
                },
                now,
            );
        }
    }

    /// Takebacks are allowed in endless games only (they would make clocks meaningless).
    pub fn can_take_back(&self) -> bool {
        self.clocks.is_none() && !self.history.is_empty()
    }

    /// Takes back `plies` moves (fewer if the game is shorter); reopens a finished game.
    pub fn take_back(&mut self, plies: usize, now: Instant) -> bool {
        if !self.can_take_back() {
            return false;
        }
        for _ in 0..plies.min(self.history.len()) {
            self.position.undo();
            self.history.pop();
        }
        self.result = None;
        self.update_result(now);
        true
    }

    pub fn view(&self, now: Instant) -> GameView {
        let mut dests: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if !self.is_over() {
            for m in self.position.legal_moves() {
                let u = uci(m);
                dests
                    .entry(u[0..2].to_owned())
                    .or_default()
                    .push(u[2..4].to_owned());
            }
            // Promotions list the same target square once per piece.
            for targets in dests.values_mut() {
                targets.sort();
                targets.dedup();
            }
        }
        let turn = self.turn();
        GameView {
            fen: self.position.fen(),
            start_fen: self.start.fen(),
            turn: color_name(turn),
            dests,
            last_move: self
                .history
                .last()
                .map(|p| [p.uci[0..2].to_owned(), p.uci[2..4].to_owned()]),
            check: self.position.is_check(),
            history: self.history.clone(),
            white: self.config.white,
            black: self.config.black,
            time: self.config.time,
            clock: self.clocks.as_ref().map(|c| ClockView {
                white_ms: c.remaining(Color::White, turn, now).as_millis() as u64,
                black_ms: c.remaining(Color::Black, turn, now).as_millis() as u64,
                increment_ms: c.increment.as_millis() as u64,
                running: c.running_since.map(|_| color_name(turn)),
            }),
            result: self.result.map(|r| ResultView {
                winner: r.winner.map(color_name),
                reason: r.reason,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(time: TimeMode, fen: Option<&str>) -> GameConfig {
        GameConfig {
            white: Player::Human,
            black: Player::Human,
            time,
            fen: fen.map(str::to_owned),
        }
    }

    const BLITZ: TimeMode = TimeMode::Timed {
        base_ms: 60_000,
        increment_ms: 1_000,
    };
    const ENDLESS: TimeMode = TimeMode::Endless { think_ms: 5_000 };

    #[test]
    fn moves_produce_san_and_dests() {
        let now = Instant::now();
        let mut game = Game::new(config(ENDLESS, None), now).unwrap();
        assert_eq!(game.view(now).dests["g1"], ["f3", "h3"]);
        game.play("e2e4", now).unwrap();
        game.play("e7e5", now).unwrap();
        game.play("g1f3", now).unwrap();
        let view = game.view(now);
        let sans: Vec<&str> = view.history.iter().map(|p| p.san.as_str()).collect();
        assert_eq!(sans, ["e4", "e5", "Nf3"]);
        assert_eq!(view.last_move, Some(["g1".into(), "f3".into()]));
        assert!(game.play("e2e4", now).is_err(), "illegal move");
    }

    #[test]
    fn clocks_wait_for_the_first_move() {
        let t0 = Instant::now();
        let mut game = Game::new(config(BLITZ, None), t0).unwrap();
        let later = t0 + Duration::from_secs(3600);
        assert!(!game.check_flag(later), "no flag before anyone moved");
        assert_eq!(game.view(later).clock.unwrap().running, None);
        assert_eq!(
            game.remaining(Color::White, later),
            Some(Duration::from_secs(60))
        );
        // The first move is free (no time charged, no increment) and starts Black's clock.
        game.play("e2e4", later).unwrap();
        assert_eq!(
            game.remaining(Color::White, later),
            Some(Duration::from_secs(60))
        );
        assert_eq!(game.view(later).clock.unwrap().running, Some("black"));
    }

    #[test]
    fn clocks_charge_the_mover_and_add_increment() {
        let t0 = Instant::now();
        let mut game = Game::new(config(BLITZ, None), t0).unwrap();
        game.play("e2e4", t0).unwrap();
        game.play("e7e5", t0 + Duration::from_secs(5)).unwrap();
        let t1 = t0 + Duration::from_secs(7);
        assert_eq!(
            game.remaining(Color::Black, t1),
            Some(Duration::from_secs(56))
        );
        assert_eq!(
            game.remaining(Color::White, t1),
            Some(Duration::from_secs(58))
        );
    }

    #[test]
    fn flag_falls() {
        let t0 = Instant::now();
        let mut game = Game::new(config(BLITZ, None), t0).unwrap();
        game.play("e2e4", t0).unwrap();
        assert!(!game.check_flag(t0 + Duration::from_secs(59)));
        assert!(game.check_flag(t0 + Duration::from_secs(61)));
        assert_eq!(
            game.result,
            Some(GameResult {
                winner: Some(Color::White),
                reason: Reason::Timeout
            })
        );
        assert!(game.play("e7e5", t0 + Duration::from_secs(62)).is_err());
    }

    #[test]
    fn flag_against_a_lone_king_is_a_draw() {
        let t0 = Instant::now();
        let mut game =
            Game::new(config(BLITZ, Some("4k3/8/8/8/8/8/8/R3K3 w - - 0 1")), t0).unwrap();
        game.play("e1e2", t0).unwrap();
        // Black (bare king) is to move; White still has a rook but Black flags.
        assert!(game.check_flag(t0 + Duration::from_secs(120)));
        assert_eq!(game.result.unwrap().winner, Some(Color::White));

        let mut game =
            Game::new(config(BLITZ, Some("4k3/8/8/8/8/8/8/R3K3 w - - 0 1")), t0).unwrap();
        game.play("e1e2", t0).unwrap();
        game.play("e8e7", t0).unwrap();
        // White flags against a bare king: draw.
        assert!(game.check_flag(t0 + Duration::from_secs(120)));
        assert_eq!(
            game.result,
            Some(GameResult {
                winner: None,
                reason: Reason::TimeoutVsInsufficientMaterial
            })
        );
    }

    #[test]
    fn checkmate_ends_the_game_and_stops_clocks() {
        let t0 = Instant::now();
        let mut game = Game::new(config(BLITZ, None), t0).unwrap();
        for m in ["f2f3", "e7e5", "g2g4", "d8h4"] {
            game.play(m, t0).unwrap();
        }
        let result = game.result.unwrap();
        assert_eq!(
            (result.winner, result.reason),
            (Some(Color::Black), Reason::Checkmate)
        );
        assert!(game.view(t0).clock.unwrap().running.is_none());
        assert!(game.view(t0).dests.is_empty());
        assert!(!game.check_flag(t0 + Duration::from_secs(3600)));
    }

    #[test]
    fn takeback_only_without_clocks() {
        let now = Instant::now();
        let mut timed = Game::new(config(BLITZ, None), now).unwrap();
        timed.play("e2e4", now).unwrap();
        assert!(!timed.take_back(1, now));

        let mut game = Game::new(config(ENDLESS, None), now).unwrap();
        for m in ["f2f3", "e7e5", "g2g4", "d8h4"] {
            game.play(m, now).unwrap();
        }
        assert!(game.is_over());
        assert!(game.take_back(2, now), "a finished game can be taken back");
        assert!(!game.is_over());
        assert_eq!(game.view(now).history.len(), 2);
    }

    #[test]
    fn resignation() {
        let now = Instant::now();
        let mut game = Game::new(config(ENDLESS, None), now).unwrap();
        game.resign(Color::White, now);
        assert_eq!(
            game.result,
            Some(GameResult {
                winner: Some(Color::Black),
                reason: Reason::Resignation
            })
        );
    }

    #[test]
    fn castling_is_a_king_move_to_the_g_file() {
        let now = Instant::now();
        let game = Game::new(
            config(ENDLESS, Some("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1")),
            now,
        )
        .unwrap();
        let view = game.view(now);
        assert!(view.dests["e1"].contains(&"g1".to_owned()));
        assert!(view.dests["e1"].contains(&"c1".to_owned()));
    }
}
