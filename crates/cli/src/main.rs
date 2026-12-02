//! `andy` — the Andy chess engine binary.
//!
//! Usage:
//!   andy                         UCI mode (roadmap B5, not implemented yet)
//!   andy search <depth> [fen]    search a position, printing each iteration
//!   andy perft <depth> [fen]     count legal move paths
//!   andy divide <depth> [fen]    perft split per root move

use std::process::ExitCode;
use std::time::Instant;

use andy_engine::perft::{divide, perft};
use andy_engine::shakmaty::{CastlingMode, Move};
use andy_engine::{Limits, Position, Searcher};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None | Some("uci") => Err("UCI mode is not implemented yet (roadmap B5).".to_owned()),
        Some("search") => run_search(&args[1..]),
        Some(cmd @ ("perft" | "divide")) => run_perft(cmd, &args[1..]),
        Some("--version" | "-V") => {
            println!("andy {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(other) => Err(format!(
            "unknown command `{other}`; expected: search, perft, divide, --version"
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

fn uci(m: &Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

fn run_search(args: &[String]) -> Result<(), String> {
    let (depth, mut pos) = depth_and_position(args)?;
    let limits = Limits {
        depth: Some(depth),
        ..Limits::default()
    };
    let result = Searcher::new().search(&mut pos, limits, |info| {
        let secs = info.elapsed.as_secs_f64();
        let pv: Vec<String> = info.pv.iter().map(uci).collect();
        println!(
            "depth {} score {} nodes {} nps {:.0} time {:.3}s pv {}",
            info.depth,
            info.score,
            info.nodes,
            info.nodes as f64 / secs.max(1e-9),
            secs,
            pv.join(" ")
        );
    });
    match result.best_move {
        Some(m) => println!("bestmove {}", uci(&m)),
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
