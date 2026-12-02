//! `andy` — the Andy chess engine binary.
//!
//! Usage:
//!   andy                         UCI mode (roadmap B5, not implemented yet)
//!   andy perft <depth> [fen]     count legal move paths
//!   andy divide <depth> [fen]    perft split per root move

use std::process::ExitCode;
use std::time::Instant;

use andy_engine::perft::{divide, perft};
use andy_engine::shakmaty::{CastlingMode, Chess, fen::Fen};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("uci") => {
            eprintln!("UCI mode is not implemented yet (roadmap B5).");
            ExitCode::FAILURE
        }
        Some(cmd @ ("perft" | "divide")) => match run_perft(cmd, &args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e}");
                eprintln!("usage: andy {cmd} <depth> [fen]");
                ExitCode::FAILURE
            }
        },
        Some("--version" | "-V") => {
            println!("andy {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown command `{other}`; expected: perft, divide, --version");
            ExitCode::FAILURE
        }
    }
}

fn run_perft(cmd: &str, args: &[String]) -> Result<(), String> {
    let depth: u32 = args
        .first()
        .ok_or("missing depth")?
        .parse()
        .map_err(|e| format!("bad depth: {e}"))?;
    let pos = match args.get(1..).filter(|rest| !rest.is_empty()) {
        Some(rest) => rest
            .join(" ")
            .parse::<Fen>()
            .map_err(|e| format!("bad FEN: {e}"))?
            .into_position::<Chess>(CastlingMode::Standard)
            .map_err(|e| format!("illegal position: {e}"))?,
        None => Chess::default(),
    };

    let start = Instant::now();
    let nodes = if cmd == "divide" {
        if depth == 0 {
            return Err("divide needs depth >= 1".into());
        }
        let parts = divide(&pos, depth);
        for (m, n) in &parts {
            println!("{m}: {n}");
        }
        parts.iter().map(|(_, n)| n).sum()
    } else {
        perft(&pos, depth)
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
