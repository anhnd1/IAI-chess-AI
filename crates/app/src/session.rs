//! The session actor: owns the game, the clocks, and the engine processes, and
//! turns client messages, engine output, and clock ticks into state updates that
//! are broadcast to every connected browser tab.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use andy_coach::{GameReview, ReviewOptions};
use andy_engine::shakmaty::san::SanPlus;
use andy_engine::shakmaty::uci::UciMove;
use andy_engine::shakmaty::{Color, Position as _};
use andy_engine::{Book, Rng};
use andy_uci::{EngineMessage, Info, InfoScore};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};

use crate::engine::EngineProcess;
use crate::game::{Game, GameConfig, GameView, Player, TimeMode, color_name};

/// Moves of a principal variation shown in the UI.
const PV_MOVES_SHOWN: usize = 8;

/// Bumped whenever the browser <-> server messages change. The UI compares it with
/// its own copy (`app/ui/src/protocol.ts`) and asks for a restart on a mismatch,
/// which happens when a rebuilt UI is served by an older running server.
pub const PROTOCOL_VERSION: u32 = 3;

/// Engine moves that come back faster than this (book moves, forced moves, ponder
/// hits) are held back a little, so they feel like a quick human move rather than
/// an instant premove. The actual pause is randomized within the range.
const NATURAL_DELAY_MS: std::ops::Range<u64> = 450..1100;
/// No artificial pause when the engine's clock is below this.
const NO_DELAY_BELOW: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineId {
    White,
    Black,
    /// Drives the eval bar.
    Analysis,
}

impl EngineId {
    fn index(self) -> usize {
        self as usize
    }

    fn player(color: Color) -> Self {
        match color {
            Color::White => EngineId::White,
            Color::Black => EngineId::Black,
        }
    }
}

/// Messages from the browser.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    NewGame {
        config: GameConfig,
        /// Keep the current game to come back to (playing on from a reviewed
        /// position). Only one game is kept: the original.
        #[serde(default)]
        keep_current: bool,
    },
    /// Go back to the game kept by `NewGame { keep_current: true }`.
    ReturnToSaved,
    Move {
        uci: String,
    },
    Takeback,
    Resign,
    MoveNow,
    EvalBar {
        enabled: bool,
    },
    /// Analyze and explain every move played so far.
    Review,
}

/// A score from White's point of view.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum ScoreView {
    Cp(i32),
    Mate(i32),
}

/// Messages to the browser.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMsg<'a> {
    State {
        protocol: u32,
        game: Option<Box<GameView>>,
        eval_bar: bool,
        /// Color of the engine currently thinking on its own move, if any.
        thinking: Option<&'static str>,
        /// An engine is pondering on the human's time.
        pondering: bool,
        can_takeback: bool,
        /// A review is being computed.
        reviewing: bool,
        /// A game was set aside to play on from one of its positions.
        saved: bool,
    },
    /// Progress of the engine that is to move.
    Thinking {
        color: &'static str,
        depth: u32,
        score: Option<ScoreView>,
        nodes: u64,
        nps: u64,
        pv: Vec<String>,
    },
    /// Eval bar update from the analysis engine.
    Eval {
        score: ScoreView,
        depth: u32,
        pv: Vec<String>,
    },
    ReviewProgress {
        done: usize,
        total: usize,
    },
    /// A finished review of the game's first `plies` moves from `start_fen`.
    Review {
        start_fen: &'a str,
        plies: usize,
        review: &'a GameReview,
    },
    Error {
        message: &'a str,
    },
}

/// The input and result of a review, kept so new tabs can be sent it.
struct ReviewRecord {
    start_fen: String,
    moves: Vec<String>,
    review: Arc<GameReview>,
}

pub enum Event {
    Client(ClientMsg),
    Engine {
        id: EngineId,
        msg: EngineMessage,
    },
    EngineExited(EngineId),
    /// Periodic clock check.
    Tick,
    /// A browser tab connected and needs the current state.
    Sync,
    /// Nobody has used this session for a while: stop it and its engines.
    Shutdown,
    ReviewProgress {
        done: usize,
        total: usize,
    },
    ReviewDone {
        start_fen: String,
        moves: Vec<String>,
        result: Result<GameReview, String>,
    },
    /// A held-back engine move (see [`NATURAL_DELAY_MS`]) is due.
    DelayedMove {
        id: EngineId,
        token: u64,
    },
}

#[derive(Default)]
struct EngineSlot {
    process: Option<EngineProcess>,
    /// Searches started and `bestmove`s received; a search is current while
    /// `finished == started - 1`.
    started: u64,
    finished: u64,
    /// For player engines: the search whose `bestmove` should be played.
    wanted: Option<u64>,
    /// Side to move in the searched position (scores are relative to it).
    turn: Option<Color>,
    /// The engine's predicted reply from its last `bestmove ... ponder <move>`.
    predicted: Option<String>,
    /// While pondering: the human move the current search assumes.
    pondering_on: Option<String>,
    /// When the engine started working on the move it will play (search start, or
    /// the ponderhit).
    thinking_since: Option<Instant>,
    /// A best move being held back for a natural pace: (token, move).
    pending: Option<(u64, String)>,
}

impl EngineSlot {
    fn current(&self) -> bool {
        self.started > 0 && self.finished == self.started - 1
    }
}

pub struct Session {
    engine_path: PathBuf,
    book: Option<Arc<Book>>,
    game: Option<Game>,
    slots: [EngineSlot; 3],
    eval_bar: bool,
    review: Option<ReviewRecord>,
    reviewing: bool,
    /// The game (and its review) set aside while playing on from one of its
    /// positions.
    saved: Option<(Game, Option<ReviewRecord>)>,
    rng: Rng,
    next_token: u64,
    events: mpsc::UnboundedSender<Event>,
    out: broadcast::Sender<String>,
}

impl Session {
    pub fn new(
        engine_path: PathBuf,
        book: Option<Arc<Book>>,
        events: mpsc::UnboundedSender<Event>,
        out: broadcast::Sender<String>,
    ) -> Self {
        Self {
            engine_path,
            book,
            game: None,
            slots: Default::default(),
            eval_bar: true,
            review: None,
            reviewing: false,
            saved: None,
            rng: Rng::from_time(),
            next_token: 0,
            events,
            out,
        }
    }

    /// Runs until [`Event::Shutdown`]; dropping the session stops its engines.
    pub async fn run(mut self, mut events: mpsc::UnboundedReceiver<Event>) {
        while let Some(event) = events.recv().await {
            if matches!(event, Event::Shutdown) {
                break;
            }
            self.handle(event).await;
        }
    }

    async fn handle(&mut self, event: Event) {
        let now = Instant::now();
        match event {
            Event::Shutdown => {}
            Event::Sync => {
                self.broadcast_state();
                self.broadcast_review();
            }
            Event::ReviewProgress { done, total } => {
                self.send(&ServerMsg::ReviewProgress { done, total });
            }
            Event::ReviewDone {
                start_fen,
                moves,
                result,
            } => {
                self.reviewing = false;
                match result {
                    Ok(review) => {
                        self.review = Some(ReviewRecord {
                            start_fen,
                            moves,
                            review: Arc::new(review),
                        });
                        self.broadcast_review();
                    }
                    Err(e) => self.error(&format!("review failed: {e}")),
                }
                self.broadcast_state();
            }
            Event::Tick => {
                if let Some(game) = &mut self.game
                    && game.check_flag(now)
                {
                    self.cancel_player_searches().await;
                    self.stop_analysis().await;
                    self.broadcast_state();
                }
            }
            Event::Client(msg) => self.handle_client(msg, now).await,
            Event::Engine { id, msg } => self.handle_engine(id, msg, now).await,
            Event::DelayedMove { id, token } => {
                let slot = &mut self.slots[id.index()];
                if slot.pending.as_ref().is_some_and(|(t, _)| *t == token)
                    && let Some((_, best)) = slot.pending.take()
                {
                    self.play_engine_move(Some(best), now).await;
                }
            }
            Event::EngineExited(id) => {
                self.slots[id.index()] = EngineSlot::default();
                self.error("the engine process stopped unexpectedly");
                self.broadcast_state();
            }
        }
    }

    async fn handle_client(&mut self, msg: ClientMsg, now: Instant) {
        match msg {
            ClientMsg::NewGame {
                config,
                keep_current,
            } => {
                self.cancel_player_searches().await;
                match Game::new(config, now) {
                    Ok(game) => {
                        let previous = self.game.replace(game);
                        let previous_review = self.review.take();
                        if !keep_current {
                            self.saved = None;
                        } else if self.saved.is_none()
                            && let Some(mut previous) = previous
                        {
                            previous.pause_clocks(now);
                            self.saved = Some((previous, previous_review));
                        }
                        for id in [EngineId::White, EngineId::Black, EngineId::Analysis] {
                            if let Some(p) = &mut self.slots[id.index()].process {
                                let _ = p.send("ucinewgame").await;
                            }
                        }
                        self.after_position_change(now).await;
                    }
                    Err(e) => self.error(&e),
                }
            }
            ClientMsg::Move { uci } => {
                let Some(game) = &mut self.game else { return };
                if game.player_to_move() != Player::Human {
                    self.error("it is not your turn");
                    self.broadcast_state();
                    return;
                }
                match game.play(&uci, now) {
                    Ok(()) => {
                        self.resolve_ponder().await;
                        self.after_position_change(now).await;
                    }
                    Err(e) => {
                        self.error(&e);
                        self.broadcast_state();
                    }
                }
            }
            ClientMsg::Takeback => {
                let Some(game) = &self.game else { return };
                let humans = [Color::White, Color::Black]
                    .into_iter()
                    .filter(|&c| game.player(c) == Player::Human)
                    .count();
                // Versus the engine, go back to the human's turn.
                let plies = match (humans, game.player_to_move()) {
                    (0, _) => return,
                    (1, Player::Human) => 2,
                    _ => 1,
                };
                if !game.can_take_back() {
                    return;
                }
                self.cancel_player_searches().await;
                if let Some(game) = &mut self.game {
                    game.take_back(plies, now);
                }
                self.after_position_change(now).await;
            }
            ClientMsg::Resign => {
                let Some(game) = &mut self.game else { return };
                let human = [Color::White, Color::Black]
                    .into_iter()
                    .filter(|&c| game.player(c) == Player::Human)
                    .collect::<Vec<_>>();
                let color = match human.as_slice() {
                    [only] => *only,
                    [_, _] => game.turn(),
                    _ => return,
                };
                game.resign(color, now);
                self.cancel_player_searches().await;
                self.after_position_change(now).await;
            }
            ClientMsg::ReturnToSaved => {
                let Some((game, review)) = self.saved.take() else {
                    return;
                };
                self.cancel_player_searches().await;
                self.game = Some(game);
                self.review = review;
                self.after_position_change(now).await;
                self.broadcast_review();
            }
            ClientMsg::MoveNow => {
                for color in [Color::White, Color::Black] {
                    let slot = &mut self.slots[EngineId::player(color).index()];
                    if let Some((_, best)) = slot.pending.take() {
                        self.play_engine_move(Some(best), now).await;
                        return;
                    }
                    if slot.wanted.is_some()
                        && slot.pondering_on.is_none()
                        && let Some(p) = &mut slot.process
                    {
                        let _ = p.send("stop").await;
                    }
                }
            }
            ClientMsg::Review => self.start_review().await,
            ClientMsg::EvalBar { enabled } => {
                self.eval_bar = enabled;
                if enabled {
                    self.start_analysis().await;
                } else {
                    self.stop_analysis().await;
                }
                self.broadcast_state();
            }
        }
    }

    async fn handle_engine(&mut self, id: EngineId, msg: EngineMessage, now: Instant) {
        let slot = &mut self.slots[id.index()];
        match msg {
            // Pondering lines start from a predicted position; they are not shown.
            EngineMessage::Info(_) if slot.pondering_on.is_some() => {}
            EngineMessage::Info(info) if slot.current() => {
                let Some(turn) = slot.turn else { return };
                let (Some(depth), Some(score)) = (info.depth, info.score) else {
                    return;
                };
                let score = white_pov(score, turn);
                let pv = self.pv_san(&info);
                let msg = match id {
                    EngineId::Analysis => ServerMsg::Eval { score, depth, pv },
                    EngineId::White | EngineId::Black => ServerMsg::Thinking {
                        color: color_name(turn),
                        depth,
                        score: Some(score),
                        nodes: info.nodes.unwrap_or(0),
                        nps: info.nps.unwrap_or(0),
                        pv,
                    },
                };
                self.send(&msg);
            }
            EngineMessage::BestMove { best, ponder } => {
                slot.finished += 1;
                if id == EngineId::Analysis || slot.wanted != Some(slot.finished) {
                    return;
                }
                slot.wanted = None;
                slot.predicted = ponder;
                let spent = slot.thinking_since.map_or(Duration::MAX, |t| t.elapsed());
                let pause = self.natural_pause(id).saturating_sub(spent);
                match best {
                    Some(best) if !pause.is_zero() => {
                        // Too quick to look natural: hold the move back a moment.
                        self.next_token += 1;
                        let token = self.next_token;
                        self.slots[id.index()].pending = Some((token, best));
                        let events = self.events.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(pause).await;
                            let _ = events.send(Event::DelayedMove { id, token });
                        });
                    }
                    best => self.play_engine_move(best, now).await,
                }
            }
            _ => {}
        }
    }

    /// How long an engine move should take at least, given the engine's clock.
    fn natural_pause(&mut self, id: EngineId) -> Duration {
        let color = match id {
            EngineId::White => Color::White,
            EngineId::Black => Color::Black,
            EngineId::Analysis => return Duration::ZERO,
        };
        let Some(game) = &self.game else {
            return Duration::ZERO;
        };
        if game
            .remaining(color, Instant::now())
            .is_some_and(|left| left < NO_DELAY_BELOW)
        {
            return Duration::ZERO;
        }
        let span = NATURAL_DELAY_MS.end - NATURAL_DELAY_MS.start;
        let ms = NATURAL_DELAY_MS.start + (self.rng.next_f64() * span as f64) as u64;
        Duration::from_millis(ms)
    }

    async fn play_engine_move(&mut self, best: Option<String>, now: Instant) {
        let Some(game) = &mut self.game else { return };
        let played = best
            .ok_or_else(|| "the engine returned no move".to_owned())
            .and_then(|m| game.play(&m, now));
        if let Err(e) = played {
            self.error(&format!("engine move rejected: {e}"));
        }
        self.after_position_change(now).await;
    }

    /// Broadcasts the new state, then starts whatever should think next.
    async fn after_position_change(&mut self, _now: Instant) {
        self.broadcast_state();
        let Some(game) = &self.game else { return };
        if game.is_over() {
            self.stop_analysis().await;
            return;
        }
        let engine_to_move = game.player_to_move() == Player::Engine;
        if self.eval_bar {
            self.start_analysis().await;
        }
        if engine_to_move {
            self.start_player_search().await;
        } else {
            self.start_ponder().await;
        }
        self.broadcast_state();
    }

    /// Reviews the moves played so far on a blocking thread (it is CPU-bound),
    /// streaming progress. The analysis engine is paused meanwhile.
    async fn start_review(&mut self) {
        if self.reviewing {
            return;
        }
        let Some(game) = &self.game else { return };
        let (start_fen, moves) = game.uci_position();
        if moves.is_empty() {
            self.error("there are no moves to review yet");
            return;
        }
        if self
            .review
            .as_ref()
            .is_some_and(|r| r.start_fen == start_fen && r.moves == moves)
        {
            self.broadcast_review();
            return;
        }
        self.stop_analysis().await;
        self.reviewing = true;
        self.broadcast_state();
        let events = self.events.clone();
        let book = self.book.clone();
        tokio::task::spawn_blocking(move || {
            let progress_events = events.clone();
            let result = andy_coach::review_game(
                Some(&start_fen),
                &moves,
                book.as_deref(),
                &ReviewOptions::default(),
                |done, total| {
                    let _ = progress_events.send(Event::ReviewProgress { done, total });
                },
            );
            let _ = events.send(Event::ReviewDone {
                start_fen,
                moves,
                result,
            });
        });
    }

    /// Sends the stored review if it still matches the game on the board.
    fn broadcast_review(&self) {
        let (Some(record), Some(game)) = (&self.review, &self.game) else {
            return;
        };
        let (start_fen, moves) = game.uci_position();
        if record.start_fen != start_fen || !moves.starts_with(&record.moves) {
            return;
        }
        self.send(&ServerMsg::Review {
            start_fen: &record.start_fen,
            plies: record.moves.len(),
            review: &record.review,
        });
    }

    /// The `go` command for the side to move in `game`, optionally pondering.
    fn go_command(game: &Game, ponder: bool) -> String {
        let now = Instant::now();
        let go = if ponder { "go ponder" } else { "go" };
        match game.config().time {
            TimeMode::Timed { .. } => {
                let ms = |c| game.remaining(c, now).unwrap_or_default().as_millis();
                let inc = game.increment().as_millis();
                format!(
                    "{go} wtime {} btime {} winc {inc} binc {inc}",
                    ms(Color::White),
                    ms(Color::Black)
                )
            }
            TimeMode::Endless { think_ms: 0 } => format!("{go} infinite"),
            TimeMode::Endless { think_ms } => format!("{go} movetime {think_ms}"),
        }
    }

    /// With the human to move, let the engine think on its predicted reply.
    async fn start_ponder(&mut self) {
        let Some(game) = &self.game else { return };
        let human = game.turn();
        let engine = !human;
        if game.player(human) != Player::Human || game.player(engine) != Player::Engine {
            return;
        }
        let slot = &self.slots[EngineId::player(engine).index()];
        let Some(predicted) = slot.predicted.clone() else {
            return;
        };
        if slot.wanted.is_some() || game.position().clone().play_uci(&predicted).is_err() {
            return;
        }
        let go = Self::go_command(game, true);
        let Some(mut position) = self.position_command() else {
            return;
        };
        position.push_str(if position.contains(" moves ") {
            " "
        } else {
            " moves "
        });
        position.push_str(&predicted);
        let slot = &mut self.slots[EngineId::player(engine).index()];
        let Some(p) = &mut slot.process else { return };
        let _ = p.send(&position).await;
        let _ = p.send(&go).await;
        slot.started += 1;
        slot.wanted = Some(slot.started);
        slot.turn = Some(engine);
        slot.pondering_on = Some(predicted);
    }

    /// After a human move: a correct prediction turns the ponder search into the
    /// real one (`ponderhit`); a wrong one is stopped and discarded.
    async fn resolve_ponder(&mut self) {
        let Some(game) = &self.game else { return };
        let played = game.uci_position().1.last().cloned();
        let slot = &mut self.slots[EngineId::player(game.turn()).index()];
        let Some(predicted) = slot.pondering_on.take() else {
            return;
        };
        let Some(p) = &mut slot.process else { return };
        if played.as_deref() == Some(predicted.as_str()) {
            let _ = p.send("ponderhit").await;
            slot.thinking_since = Some(Instant::now());
        } else {
            let _ = p.send("stop").await;
            slot.wanted = None;
        }
    }

    async fn ensure_engine(&mut self, id: EngineId) -> bool {
        if self.slots[id.index()].process.is_some() {
            return true;
        }
        match EngineProcess::spawn(&self.engine_path, id, self.events.clone()) {
            Ok(mut p) => {
                // The eval bar must show the plain evaluation: no book, and a draw
                // is worth exactly 0 (the playing engines avoid draws a little).
                let setup: &[&str] = if id == EngineId::Analysis {
                    &[
                        "setoption name OwnBook value false",
                        "setoption name Contempt value 0",
                    ]
                } else {
                    &["setoption name Move Overhead value 100"]
                };
                let _ = p.send("uci").await;
                for line in setup {
                    let _ = p.send(line).await;
                }
                let _ = p.send("ucinewgame").await;
                self.slots[id.index()] = EngineSlot {
                    process: Some(p),
                    ..EngineSlot::default()
                };
                true
            }
            Err(e) => {
                self.error(&format!(
                    "cannot start the engine {}: {e}",
                    self.engine_path.display()
                ));
                false
            }
        }
    }

    fn position_command(&self) -> Option<String> {
        let game = self.game.as_ref()?;
        let (fen, moves) = game.uci_position();
        let mut cmd = format!("position fen {fen}");
        if !moves.is_empty() {
            cmd.push_str(" moves ");
            cmd.push_str(&moves.join(" "));
        }
        Some(cmd)
    }

    async fn start_player_search(&mut self) {
        let Some(game) = &self.game else { return };
        let turn = game.turn();
        let go = Self::go_command(game, false);
        let Some(position) = self.position_command() else {
            return;
        };
        let id = EngineId::player(turn);
        // After a ponderhit, the engine is already searching this position.
        if self.slots[id.index()].wanted.is_some() {
            return;
        }
        if !self.ensure_engine(id).await {
            return;
        }
        let slot = &mut self.slots[id.index()];
        let Some(p) = &mut slot.process else { return };
        let _ = p.send(&position).await;
        let _ = p.send(&go).await;
        slot.started += 1;
        slot.wanted = Some(slot.started);
        slot.turn = Some(turn);
        slot.thinking_since = Some(Instant::now());
    }

    async fn cancel_player_searches(&mut self) {
        for color in [Color::White, Color::Black] {
            let slot = &mut self.slots[EngineId::player(color).index()];
            slot.pondering_on = None;
            slot.predicted = None;
            slot.pending = None;
            if slot.wanted.take().is_some()
                && let Some(p) = &mut slot.process
            {
                let _ = p.send("stop").await;
            }
        }
    }

    async fn start_analysis(&mut self) {
        let Some(game) = &self.game else { return };
        if game.is_over() {
            return;
        }
        let turn = game.turn();
        let Some(position) = self.position_command() else {
            return;
        };
        if !self.ensure_engine(EngineId::Analysis).await {
            return;
        }
        let slot = &mut self.slots[EngineId::Analysis.index()];
        let Some(p) = &mut slot.process else { return };
        if slot.started > slot.finished {
            let _ = p.send("stop").await;
        }
        let _ = p.send(&position).await;
        let _ = p.send("go infinite").await;
        slot.started += 1;
        slot.turn = Some(turn);
    }

    async fn stop_analysis(&mut self) {
        let slot = &mut self.slots[EngineId::Analysis.index()];
        if slot.started > slot.finished
            && let Some(p) = &mut slot.process
        {
            let _ = p.send("stop").await;
        }
    }

    /// The first moves of a PV in SAN, played from the current position.
    fn pv_san(&self, info: &Info) -> Vec<String> {
        let Some(game) = &self.game else {
            return Vec::new();
        };
        let mut pos = game.position().chess().clone();
        let mut out = Vec::new();
        for text in info.pv.iter().take(PV_MOVES_SHOWN) {
            let Some(m) = text
                .parse::<UciMove>()
                .ok()
                .and_then(|u| u.to_move(&pos).ok())
            else {
                break;
            };
            out.push(SanPlus::from_move(pos.clone(), m).to_string());
            pos.play_unchecked(m);
        }
        out
    }

    fn thinking(&self) -> Option<&'static str> {
        [Color::White, Color::Black]
            .into_iter()
            .find(|&c| {
                let slot = &self.slots[EngineId::player(c).index()];
                (slot.wanted.is_some() && slot.pondering_on.is_none()) || slot.pending.is_some()
            })
            .map(color_name)
    }

    fn pondering(&self) -> bool {
        self.slots.iter().any(|s| s.pondering_on.is_some())
    }

    fn broadcast_state(&self) {
        let now = Instant::now();
        self.send(&ServerMsg::State {
            protocol: PROTOCOL_VERSION,
            game: self.game.as_ref().map(|g| Box::new(g.view(now))),
            eval_bar: self.eval_bar,
            thinking: self.thinking(),
            pondering: self.pondering(),
            reviewing: self.reviewing,
            saved: self.saved.is_some(),
            can_takeback: self.game.as_ref().is_some_and(Game::can_take_back),
        });
    }

    fn error(&self, message: &str) {
        self.send(&ServerMsg::Error { message });
    }

    fn send(&self, msg: &ServerMsg<'_>) {
        if let Ok(json) = serde_json::to_string(msg) {
            // No receivers (no open tab) is fine.
            let _ = self.out.send(json);
        }
    }
}

fn white_pov(score: InfoScore, turn: Color) -> ScoreView {
    let sign = if turn == Color::White { 1 } else { -1 };
    match score {
        InfoScore::Cp(cp) => ScoreView::Cp(sign * cp),
        InfoScore::Mate(n) => ScoreView::Mate(sign * n),
    }
}
