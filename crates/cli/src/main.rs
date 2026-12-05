//! `andy` — the Andy chess engine binary.
//!
//! Usage:
//!   andy                         UCI mode (what chess GUIs run)
//!   andy bench [depth]           fixed-depth search over built-in positions
//!   andy book <file> [fen]       list book moves for a position
//!   andy eval [fen]              the static evaluation, term by term
//!   andy quiet <in> <out>        replace each line's FEN by its quiet position (tuning data)
//!   andy tune <labeled> [opts]   fit the evaluation weights (Texel tuning)
//!   andy search <depth> [fen]    search a position, printing each iteration
//!   andy review <uci moves...>   review a game from the start position
//!   andy perft <depth> [fen]     count legal move paths
//!   andy divide <depth> [fen]    perft split per root move

mod tune;
mod uci;

use std::process::ExitCode;
use std::time::Instant;

use andy_engine::perft::{divide, perft};
use andy_engine::shakmaty::{CastlingMode, Move};
use andy_engine::{Book, Limits, Position, Searcher, bench};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None | Some("uci") => {
            uci::run();
            Ok(())
        }
        Some("bench") => run_bench(&args[1..]),
        Some("book") => run_book(&args[1..]),
        Some("eval") => run_eval(&args[1..]),
        Some("quiet") => run_quiet(&args[1..]),
        Some("tune") => tune::run(&args[1..]),
        Some("search") => run_search(&args[1..]),
        Some("review") => run_review(&args[1..]),
        Some(cmd @ ("perft" | "divide")) => run_perft(cmd, &args[1..]),
        Some("--version" | "-V") => {
            println!("andy {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(other) => Err(format!(
            "unknown command `{other}`; expected: uci, bench, book, eval, quiet, tune, search, review, perft, divide, --version"
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Parses `<depth> [fen...]`.
fn depth_and_position(args: &[String]) -> Result<(u32, Position), String> {
    let depth = args
        .first()
        .ok_or("missing depth; usage: <depth> [fen]")?
        .parse()
        .map_err(|e| format!("bad depth: {e}"))?;
    let pos = match args.get(1..).filter(|rest| !rest.is_empty()) {
        Some(rest) => Position::from_fen(&rest.join(" ")).map_err(|e| e.to_string())?,
        None => Position::startpos(),
    };
    Ok((depth, pos))
}

fn uci_move(m: &Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

fn run_bench(args: &[String]) -> Result<(), String> {
    let depth = match args.first() {
        Some(d) => d.parse().map_err(|e| format!("bad depth: {e}"))?,
        None => bench::DEFAULT_DEPTH,
    };
    let result = bench::run(depth);
    println!("depth {depth}");
    println!("nodes {}", result.nodes);
    println!("time  {:.3}s", result.elapsed.as_secs_f64());
    println!("nps   {}", result.nps());
    Ok(())
}

/// `andy book <file> [fen]`: list the book moves for a position with weights.
fn run_book(args: &[String]) -> Result<(), String> {
    let file = args.first().ok_or("usage: andy book <file> [fen]")?;
    let book = Book::open(file).map_err(|e| format!("{file}: {e}"))?;
    let pos = match args.get(1..).filter(|rest| !rest.is_empty()) {
        Some(rest) => Position::from_fen(&rest.join(" ")).map_err(|e| e.to_string())?,
        None => Position::startpos(),
    };
    let moves = book.moves(&pos);
    let total: u32 = moves.iter().map(|&(_, w)| u32::from(w)).sum();
    println!("{} entries; {} moves here", book.len(), moves.len());
    for (m, w) in moves {
        let share = f64::from(w) * 100.0 / f64::from(total.max(1));
        println!("{:6} {:6} {:5.1}%", uci_move(&m), w, share);
    }
    Ok(())
}

/// `andy eval [fen]`: the static evaluation broken down by term family.
fn run_eval(args: &[String]) -> Result<(), String> {
    use andy_engine::eval::{self, Term};
    let pos = if args.is_empty() {
        Position::startpos()
    } else {
        Position::from_fen(&args.join(" ")).map_err(|e| e.to_string())?
    };
    let t = eval::trace(pos.chess());
    println!("phase {}/{} (24 = middlegame)", t.phase, eval::MAX_PHASE);
    println!(
        "{:<12} {:>13} {:>13} {:>8}",
        "term", "white mg/eg", "black mg/eg", "blended"
    );
    for term in Term::ALL {
        let [black, white] = t.families[term as usize];
        println!(
            "{:<12} {:>6}/{:<6} {:>6}/{:<6} {:>8}",
            term.name(),
            white.mg,
            white.eg,
            black.mg,
            black.eg,
            t.blended[term as usize]
        );
    }
    println!("total (white's view) {:+} cp", t.total);
    Ok(())
}

/// `andy quiet <in> <out> [threads]`: for every `fen;anything` line, play the
/// quiescence search's capture sequence and write `quiet-fen;anything`. Positions
/// that cannot be parsed, or are in check, are dropped. Line order is kept.
fn run_quiet(args: &[String]) -> Result<(), String> {
    let [input, output, rest @ ..] = args else {
        return Err("usage: andy quiet <in> <out> [threads]".into());
    };
    let threads: usize = match rest.first() {
        Some(t) => t.parse().map_err(|e| format!("bad thread count: {e}"))?,
        None => std::thread::available_parallelism().map_or(4, |n| n.get()),
    };
    let text = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let lines: Vec<&str> = text.lines().collect();
    let start = Instant::now();
    let chunk = lines.len().div_ceil(threads.max(1)).max(1);
    let results: Vec<Vec<String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = lines
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    let mut searcher = Searcher::with_hash(1);
                    part.iter()
                        .filter_map(|line| quiet_line(&mut searcher, line))
                        .collect()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    for line in results.iter().flatten() {
        out.push_str(line);
        out.push('\n');
        kept += 1;
    }
    std::fs::write(output, out).map_err(|e| format!("{output}: {e}"))?;
    println!(
        "{kept} of {} positions written in {:.1}s",
        lines.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn quiet_line(searcher: &mut Searcher, line: &str) -> Option<String> {
    let (fen, rest) = line.split_once(';').unwrap_or((line, ""));
    let mut pos = Position::from_fen(fen.trim()).ok()?;
    if pos.is_check() {
        return None;
    }
    for m in searcher.quiescence_line(&mut pos.clone()) {
        pos.play(m);
    }
    if pos.is_check() || pos.legal_moves().is_empty() {
        return None;
    }
    Some(format!("{};{rest}", pos.fen()))
}

/// `andy review <uci moves...>`: classify and explain every move of a game.
fn run_review(moves: &[String]) -> Result<(), String> {
    let review = andy_coach::review_game(None, moves, None, &Default::default(), |done, total| {
        eprint!("\ranalyzing {done}/{total}");
    })?;
    eprintln!();
    for m in &review.moves {
        let number = m.ply / 2 + 1;
        let dots = if m.color == "white" { "." } else { "..." };
        let best = m
            .best
            .as_ref()
            .map(|b| format!("  best {}", b.san.join(" ")))
            .unwrap_or_default();
        println!(
            "{number}{dots} {:8} {:11} {:?}{best}",
            m.san,
            format!("{:?}", m.class),
            m.facts
        );
    }
    for (side, s) in [("White", &review.white), ("Black", &review.black)] {
        println!(
            "{side}: accuracy {:.0}%, {} blunders, {} mistakes, {} inaccuracies",
            s.accuracy, s.blunders, s.mistakes, s.inaccuracies
        );
    }
    Ok(())
}

fn run_search(args: &[String]) -> Result<(), String> {
    let (depth, mut pos) = depth_and_position(args)?;
    let limits = Limits {
        depth: Some(depth),
        ..Limits::default()
    };
    let result = Searcher::new().search(&mut pos, limits, |info| {
        let secs = info.elapsed.as_secs_f64();
        let pv: Vec<String> = info.pv.iter().map(uci_move).collect();
        println!(
            "depth {} seldepth {} score {} nodes {} nps {:.0} time {:.3}s pv {}",
            info.depth,
            info.seldepth,
            info.score,
            info.nodes,
            info.nodes as f64 / secs.max(1e-9),
            secs,
            pv.join(" ")
        );
    });
    match result.best_move {
        Some(m) => println!("bestmove {}", uci_move(&m)),
        None => println!("bestmove (none): {}", result.score),
    }
    Ok(())
}

fn run_perft(cmd: &str, args: &[String]) -> Result<(), String> {
    let (depth, pos) = depth_and_position(args)?;
    let pos = pos.chess();
    let start = Instant::now();
    let nodes = if cmd == "divide" {
        if depth == 0 {
            return Err("divide needs depth >= 1".into());
        }
        let parts = divide(pos, depth);
        for (m, n) in &parts {
            println!("{m}: {n}");
        }
        parts.iter().map(|(_, n)| n).sum()
    } else {
        perft(pos, depth)
    };
    let secs = start.elapsed().as_secs_f64();
    println!("nodes {nodes}");
    println!(
        "time {:.3}s  nps {:.0}",
        secs,
        nodes as f64 / secs.max(1e-9)
    );
    Ok(())
}
