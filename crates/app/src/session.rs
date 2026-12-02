//! The session actor: owns the game, the clocks, and the engine processes, and
//! turns client messages, engine output, and clock ticks into state updates that
//! are broadcast to every connected browser tab.

use std::path::PathBuf;
use std::time::Instant;

use andy_engine::shakmaty::san::SanPlus;
use andy_engine::shakmaty::uci::UciMove;
use andy_engine::shakmaty::{Color, Position as _};
use andy_uci::{EngineMessage, Info, InfoScore};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};

use crate::engine::EngineProcess;
use crate::game::{Game, GameConfig, GameView, Player, TimeMode, color_name};

/// Moves of a principal variation shown in the UI.
const PV_MOVES_SHOWN: usize = 8;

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
    NewGame { config: GameConfig },
    Move { uci: String },
    Takeback,
    Resign,
    MoveNow,
    EvalBar { enabled: bool },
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
        game: Option<Box<GameView>>,
        eval_bar: bool,
        /// Color of the engine currently thinking, if any.
        thinking: Option<&'static str>,
        can_takeback: bool,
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
    Error {
        message: &'a str,
    },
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
}

impl EngineSlot {
    fn current(&self) -> bool {
        self.started > 0 && self.finished == self.started - 1
    }
}

pub struct Session {
    engine_path: PathBuf,
    game: Option<Game>,
    slots: [EngineSlot; 3],
    eval_bar: bool,
    events: mpsc::UnboundedSender<Event>,
    out: broadcast::Sender<String>,
}

impl Session {
    pub fn new(
        engine_path: PathBuf,
        events: mpsc::UnboundedSender<Event>,
        out: broadcast::Sender<String>,
    ) -> Self {
        Self {
            engine_path,
            game: None,
            slots: Default::default(),
            eval_bar: true,
            events,
            out,
        }
    }

    pub async fn run(mut self, mut events: mpsc::UnboundedReceiver<Event>) {
        while let Some(event) = events.recv().await {
            self.handle(event).await;
        }
    }

    async fn handle(&mut self, event: Event) {
        let now = Instant::now();
        match event {
            Event::Sync => self.broadcast_state(),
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
            Event::EngineExited(id) => {
                self.slots[id.index()] = EngineSlot::default();
                self.error("the engine process stopped unexpectedly");
                self.broadcast_state();
            }
        }
    }

    async fn handle_client(&mut self, msg: ClientMsg, now: Instant) {
        match msg {
            ClientMsg::NewGame { config } => {
                self.cancel_player_searches().await;
                match Game::new(config, now) {
                    Ok(game) => {
                        self.game = Some(game);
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
                    Ok(()) => self.after_position_change(now).await,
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
            ClientMsg::MoveNow => {
                for color in [Color::White, Color::Black] {
                    let slot = &mut self.slots[EngineId::player(color).index()];
                    if slot.wanted.is_some()
                        && let Some(p) = &mut slot.process
                    {
                        let _ = p.send("stop").await;
                    }
                }
            }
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
            EngineMessage::BestMove { best, .. } => {
                slot.finished += 1;
                if id == EngineId::Analysis || slot.wanted != Some(slot.finished) {
                    return;
                }
                slot.wanted = None;
                let Some(game) = &mut self.game else { return };
                let played = best
                    .ok_or_else(|| "the engine returned no move".to_owned())
                    .and_then(|m| game.play(&m, now));
                if let Err(e) = played {
                    self.error(&format!("engine move rejected: {e}"));
                }
                self.after_position_change(now).await;
            }
            _ => {}
        }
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
        }
        self.broadcast_state();
    }

    async fn ensure_engine(&mut self, id: EngineId) -> bool {
        if self.slots[id.index()].process.is_some() {
            return true;
        }
        match EngineProcess::spawn(&self.engine_path, id, self.events.clone()) {
            Ok(mut p) => {
                let setup = if id == EngineId::Analysis {
                    "setoption name OwnBook value false"
                } else {
                    "setoption name Move Overhead value 100"
                };
                let _ = p.send("uci").await;
                let _ = p.send(setup).await;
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
        let now = Instant::now();
        let go = match game.config().time {
            TimeMode::Timed { .. } => {
                let ms = |c| game.remaining(c, now).unwrap_or_default().as_millis();
                let inc = game.increment().as_millis();
                format!(
                    "go wtime {} btime {} winc {inc} binc {inc}",
                    ms(Color::White),
                    ms(Color::Black)
                )
            }
            TimeMode::Endless { think_ms: 0 } => "go infinite".to_owned(),
            TimeMode::Endless { think_ms } => format!("go movetime {think_ms}"),
        };
        let Some(position) = self.position_command() else {
            return;
        };
        let id = EngineId::player(turn);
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
    }

    async fn cancel_player_searches(&mut self) {
        for color in [Color::White, Color::Black] {
            let slot = &mut self.slots[EngineId::player(color).index()];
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
            .find(|&c| self.slots[EngineId::player(c).index()].wanted.is_some())
            .map(color_name)
    }

    fn broadcast_state(&self) {
        let now = Instant::now();
        self.send(&ServerMsg::State {
            game: self.game.as_ref().map(|g| Box::new(g.view(now))),
            eval_bar: self.eval_bar,
            thinking: self.thinking(),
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
