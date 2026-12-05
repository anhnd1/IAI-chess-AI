//! The UCI command loop: reads GUI commands from stdin and answers on stdout.
//! Searches run on a separate thread so `stop` and `isready` stay responsive.

use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use andy_engine::shakmaty::{CastlingMode, Color, Move};
use andy_engine::{
    Book, BookMode, BookPolicy, Clock, IterationInfo, Limits, Position, Rng, Searcher,
    book_move_is_sound,
};
use andy_uci::{Go, GuiCommand};

const DEFAULT_BOOK: &str = "assets/books/andy-book.bin";
/// Depth of the search that double-checks a book move before it is played.
const BOOK_GUARD_DEPTH: u32 = 6;
/// Search threads recurse deeply; give them a generous stack.
const SEARCH_STACK_BYTES: usize = 64 * 1024 * 1024;

struct Options {
    hash_mb: usize,
    move_overhead: Duration,
    own_book: bool,
    book_file: String,
    book_mode: BookMode,
    book_variety: u8,
    book_max_ply: u32,
    /// Reject a book move scoring this many centipawns below the search's best move
    /// (0 = trust the book).
    book_guard: u32,
    /// Centipawns a draw is worse than equal for Andy (see `Searcher::set_contempt`).
    contempt: i32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hash_mb: 16,
            move_overhead: Duration::from_millis(50),
            own_book: true,
            book_file: DEFAULT_BOOK.to_owned(),
            book_mode: BookMode::Varied,
            book_variety: 50,
            book_max_ply: 20,
            book_guard: 150,
            contempt: 20,
        }
    }
}

enum BookState {
    NotLoaded,
    Loaded(Arc<Book>),
    Failed,
}

struct Running {
    handle: JoinHandle<Searcher>,
    stop: Arc<AtomicBool>,
    ponder: Arc<AtomicBool>,
}

pub struct UciEngine {
    position: Position,
    /// `None` while a search thread owns it.
    searcher: Option<Searcher>,
    running: Option<Running>,
    options: Options,
    book: BookState,
    rng: Rng,
}

pub fn run() {
    let mut engine = UciEngine::new();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if !engine.handle(&line) {
            break;
        }
    }
    engine.stop();
}

impl UciEngine {
    fn new() -> Self {
        let options = Options::default();
        let mut searcher = Searcher::with_hash(options.hash_mb);
        searcher.set_contempt(options.contempt);
        Self {
            position: Position::startpos(),
            searcher: Some(searcher),
            running: None,
            options,
            book: BookState::NotLoaded,
            rng: Rng::from_time(),
        }
    }

    /// Handles one input line. Returns `false` on `quit`.
    fn handle(&mut self, line: &str) -> bool {
        let Some(command) = andy_uci::parse(line) else {
            return true;
        };
        match command {
            GuiCommand::Uci => print_id(),
            GuiCommand::IsReady => println!("readyok"),
            GuiCommand::Debug(_) => {}
            GuiCommand::PonderHit => {
                if let Some(running) = &self.running {
                    running.ponder.store(false, Ordering::Relaxed);
                }
            }
            GuiCommand::SetOption { name, value } => {
                self.stop();
                self.set_option(&name, value.as_deref());
            }
            GuiCommand::UciNewGame => {
                self.stop();
                self.searcher_mut().clear();
            }
            GuiCommand::Position { fen, moves } => {
                self.stop();
                self.set_position(fen.as_deref(), &moves);
            }
            GuiCommand::Go(go) => {
                self.stop();
                self.go(go);
            }
            GuiCommand::Stop => self.stop(),
            GuiCommand::Quit => return false,
            GuiCommand::Unknown(text) if text == "d" => println!("{}", self.position.fen()),
            GuiCommand::Unknown(text) => println!("info string unknown command: {text}"),
        }
        true
    }

    fn searcher_mut(&mut self) -> &mut Searcher {
        self.searcher.as_mut().expect("no search is running")
    }

    fn set_option(&mut self, name: &str, value: Option<&str>) {
        let value = value.unwrap_or("").trim();
        let number = || value.parse::<u64>().ok();
        match name.to_ascii_lowercase().as_str() {
            "hash" => {
                if let Some(mb) = number() {
                    self.options.hash_mb = (mb as usize).clamp(1, 4096);
                    let mb = self.options.hash_mb;
                    self.searcher_mut().set_hash(mb);
                }
            }
            "clear hash" => self.searcher_mut().clear(),
            "move overhead" => {
                if let Some(ms) = number() {
                    self.options.move_overhead = Duration::from_millis(ms.min(5000));
                }
            }
            "ownbook" => self.options.own_book = value.eq_ignore_ascii_case("true"),
            "bookfile" => {
                self.options.book_file = value.to_owned();
                self.book = BookState::NotLoaded;
            }
            "bookmode" => {
                self.options.book_mode = match value.to_ascii_lowercase().as_str() {
                    "best" => BookMode::Best,
                    "weighted" => BookMode::Weighted,
                    _ => BookMode::Varied,
                }
            }
            "bookvariety" => {
                if let Some(v) = number() {
                    self.options.book_variety = v.min(100) as u8;
                }
            }
            "bookmaxply" => {
                if let Some(v) = number() {
                    self.options.book_max_ply = v.min(1000) as u32;
                }
            }
            "contempt" => {
                if let Ok(v) = value.parse::<i32>() {
                    self.options.contempt = v.clamp(-500, 500);
                    let cp = self.options.contempt;
                    self.searcher_mut().set_contempt(cp);
                }
            }
            "bookguard" => {
                if let Some(v) = number() {
                    self.options.book_guard = v.min(10_000) as u32;
                }
            }
            "ponder" => {}
            "seed" => {
                self.rng = match number() {
                    Some(0) | None => Rng::from_time(),
                    Some(seed) => Rng::new(seed),
                }
            }
            _ => println!("info string unknown option: {name}"),
        }
    }

    fn set_position(&mut self, fen: Option<&str>, moves: &[String]) {
        let mut position = match fen {
            None => Position::startpos(),
            Some(fen) => match Position::from_fen(fen) {
                Ok(p) => p,
                Err(e) => {
                    println!("info string {e}");
                    return;
                }
            },
        };
        for m in moves {
            if let Err(e) = position.play_uci(m) {
                println!("info string {e}; ignoring the remaining moves");
                break;
            }
        }
        self.position = position;
    }

    fn book_move(&mut self) -> Option<Move> {
        if !self.options.own_book || self.position.game_ply() >= self.options.book_max_ply {
            return None;
        }
        if let BookState::NotLoaded = self.book {
            let path = resolve_path(&self.options.book_file);
            self.book = match Book::open(&path) {
                Ok(book) => BookState::Loaded(Arc::new(book)),
                Err(e) => {
                    println!("info string cannot open book {}: {e}", path.display());
                    BookState::Failed
                }
            };
        }
        let BookState::Loaded(book) = &self.book else {
            return None;
        };
        let policy = BookPolicy {
            mode: self.options.book_mode,
            variety: self.options.book_variety,
        };
        let m = book.choose(&self.position, policy, &mut self.rng)?;
        let margin = self.options.book_guard;
        if margin > 0 {
            let position = self.position.clone();
            let searcher = self.searcher_mut();
            if !book_move_is_sound(searcher, &position, m, BOOK_GUARD_DEPTH, margin as i32) {
                println!("info string book move {} rejected by search", uci(m));
                return None;
            }
        }
        Some(m)
    }

    fn go(&mut self, go: Go) {
        let analysis = go.infinite || go.ponder;
        let fixed = go.depth.is_some() || go.nodes.is_some();
        if !analysis
            && !fixed
            && let Some(m) = self.book_move()
        {
            println!("info string book move");
            println!("bestmove {}", uci(m));
            return;
        }

        let (time, increment) = match self.position.turn() {
            Color::White => (go.wtime, go.winc),
            Color::Black => (go.btime, go.binc),
        };
        let limits = Limits {
            depth: go.depth,
            nodes: go.nodes,
            movetime: go.movetime,
            clock: time.map(|remaining| Clock {
                remaining,
                increment: increment.unwrap_or_default(),
                moves_to_go: go.movestogo,
            }),
            move_overhead: self.options.move_overhead,
        };

        let mut searcher = self.searcher.take().expect("no search is running");
        let stop = searcher.stop_handle();
        stop.store(false, Ordering::Relaxed);
        // Set before the thread starts so an early `ponderhit` is never lost.
        let ponder = searcher.ponder_handle();
        ponder.store(go.ponder, Ordering::Relaxed);
        let (thread_stop, thread_ponder) = (Arc::clone(&stop), Arc::clone(&ponder));
        let infinite = go.infinite;
        let mut position = self.position.clone();
        let handle = std::thread::Builder::new()
            .name("search".into())
            .stack_size(SEARCH_STACK_BYTES)
            .spawn(move || {
                let result = searcher.search(&mut position, limits, print_info);
                // UCI: after `go infinite`, bestmove may only follow `stop`; after
                // `go ponder`, only `stop` or `ponderhit`.
                while !thread_stop.load(Ordering::Relaxed)
                    && (infinite || thread_ponder.load(Ordering::Relaxed))
                {
                    std::thread::sleep(Duration::from_millis(1));
                }
                match (result.best_move, result.pv.get(1)) {
                    (Some(best), Some(&ponder)) => {
                        println!("bestmove {} ponder {}", uci(best), uci(ponder))
                    }
                    (Some(best), None) => println!("bestmove {}", uci(best)),
                    (None, _) => println!("bestmove 0000"),
                }
                searcher
            })
            .expect("failed to spawn search thread");
        self.running = Some(Running {
            handle,
            stop,
            ponder,
        });
    }

    /// Stops a running search (which then prints its `bestmove`) and reclaims the
    /// searcher.
    fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        running.stop.store(true, Ordering::Relaxed);
        self.searcher = Some(
            running
                .handle
                .join()
                .unwrap_or_else(|_| Searcher::with_hash(self.options.hash_mb)),
        );
    }
}

fn print_id() {
    let defaults = Options::default();
    println!("id name Andy {}", env!("CARGO_PKG_VERSION"));
    println!("id author anhnd1 and contributors");
    println!(
        "option name Hash type spin default {} min 1 max 4096",
        defaults.hash_mb
    );
    println!("option name Clear Hash type button");
    // Advertised so GUIs offer pondering; `go ponder` works either way.
    println!("option name Ponder type check default false");
    println!(
        "option name Move Overhead type spin default {} min 0 max 5000",
        defaults.move_overhead.as_millis()
    );
    println!("option name OwnBook type check default true");
    println!("option name BookFile type string default {DEFAULT_BOOK}");
    println!("option name BookMode type combo default Varied var Best var Weighted var Varied");
    println!(
        "option name BookVariety type spin default {} min 0 max 100",
        defaults.book_variety
    );
    println!(
        "option name BookMaxPly type spin default {} min 0 max 1000",
        defaults.book_max_ply
    );
    println!(
        "option name Contempt type spin default {} min -500 max 500",
        defaults.contempt
    );
    println!(
        "option name BookGuard type spin default {} min 0 max 10000",
        defaults.book_guard
    );
    println!("option name Seed type spin default 0 min 0 max 2147483647");
    println!("uciok");
}

fn print_info(info: &IterationInfo) {
    let millis = info.elapsed.as_millis().max(1);
    let nps = u128::from(info.nodes) * 1000 / millis;
    let pv: Vec<String> = info.pv.iter().map(|&m| uci(m)).collect();
    println!(
        "info depth {} seldepth {} score {} nodes {} nps {} hashfull {} time {} pv {}",
        info.depth,
        info.seldepth,
        info.score,
        info.nodes,
        nps,
        info.hashfull,
        info.elapsed.as_millis(),
        pv.join(" ")
    );
}

fn uci(m: Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

/// Resolves a relative path against the working directory first, then against the
/// executable's directory and its ancestors (so `target/release/andy` finds the
/// repository's `assets/`).
fn resolve_path(path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() || path.exists() {
        return path.to_owned();
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned));
    exe_dir
        .iter()
        .flat_map(|dir| dir.ancestors().take(4))
        .map(|dir| dir.join(path))
        .find(|candidate| candidate.exists())
        .unwrap_or_else(|| path.to_owned())
}
