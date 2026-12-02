//! UCI (Universal Chess Interface) protocol support for Andy.
//!
//! The engine side ([`parse`]) turns GUI command lines into [`GuiCommand`]s. The
//! client side (driving engine processes from the app) comes with roadmap Phase D.

use std::time::Duration;

/// A command sent by the GUI to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiCommand {
    Uci,
    Debug(bool),
    IsReady,
    SetOption {
        name: String,
        value: Option<String>,
    },
    UciNewGame,
    Position {
        /// `None` means the standard start position.
        fen: Option<String>,
        moves: Vec<String>,
    },
    Go(Go),
    Stop,
    PonderHit,
    Quit,
    /// Unrecognized input, kept for an error message.
    Unknown(String),
}

/// Parameters of `go`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Go {
    pub wtime: Option<Duration>,
    pub btime: Option<Duration>,
    pub winc: Option<Duration>,
    pub binc: Option<Duration>,
    pub movestogo: Option<u32>,
    pub depth: Option<u32>,
    pub nodes: Option<u64>,
    pub movetime: Option<Duration>,
    pub infinite: bool,
    pub ponder: bool,
    pub searchmoves: Vec<String>,
}

/// Parses one line of GUI input. Returns `None` for blank lines.
pub fn parse(line: &str) -> Option<GuiCommand> {
    let mut tokens = line.split_whitespace();
    let command = tokens.next()?;
    let rest: Vec<&str> = tokens.collect();
    Some(match command {
        "uci" => GuiCommand::Uci,
        "debug" => GuiCommand::Debug(rest.first() == Some(&"on")),
        "isready" => GuiCommand::IsReady,
        "setoption" => parse_setoption(&rest).unwrap_or_else(|| GuiCommand::Unknown(line.into())),
        "ucinewgame" => GuiCommand::UciNewGame,
        "position" => parse_position(&rest).unwrap_or_else(|| GuiCommand::Unknown(line.into())),
        "go" => GuiCommand::Go(parse_go(&rest)),
        "stop" => GuiCommand::Stop,
        "ponderhit" => GuiCommand::PonderHit,
        "quit" => GuiCommand::Quit,
        _ => GuiCommand::Unknown(line.trim().into()),
    })
}

/// `setoption name <id...> [value <x...>]`; names and values may contain spaces.
fn parse_setoption(rest: &[&str]) -> Option<GuiCommand> {
    let (first, rest) = rest.split_first()?;
    if *first != "name" {
        return None;
    }
    let value_at = rest.iter().position(|t| *t == "value");
    let (name, value) = match value_at {
        Some(i) => (&rest[..i], Some(rest[i + 1..].join(" "))),
        None => (rest, None),
    };
    if name.is_empty() {
        return None;
    }
    Some(GuiCommand::SetOption {
        name: name.join(" "),
        value,
    })
}

/// `position (startpos | fen <6 fields>) [moves <m1> ...]`
fn parse_position(rest: &[&str]) -> Option<GuiCommand> {
    let moves_at = rest.iter().position(|t| *t == "moves");
    let (setup, moves) = match moves_at {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, &[][..]),
    };
    let fen = match setup.split_first()? {
        (&"startpos", []) => None,
        (&"fen", fields) if !fields.is_empty() => Some(fields.join(" ")),
        _ => return None,
    };
    Some(GuiCommand::Position {
        fen,
        moves: moves.iter().map(|m| (*m).to_owned()).collect(),
    })
}

fn parse_go(rest: &[&str]) -> Go {
    let mut go = Go::default();
    let mut i = 0;
    let millis = |v: Option<&&str>| {
        v.and_then(|s| s.parse::<i64>().ok())
            .map(|ms| Duration::from_millis(ms.max(0) as u64))
    };
    while i < rest.len() {
        let value = rest.get(i + 1);
        let mut consumed = 2;
        match rest[i] {
            "wtime" => go.wtime = millis(value),
            "btime" => go.btime = millis(value),
            "winc" => go.winc = millis(value),
            "binc" => go.binc = millis(value),
            "movetime" => go.movetime = millis(value),
            "movestogo" => go.movestogo = value.and_then(|s| s.parse().ok()),
            "depth" => go.depth = value.and_then(|s| s.parse().ok()),
            "nodes" => go.nodes = value.and_then(|s| s.parse().ok()),
            "infinite" => {
                go.infinite = true;
                consumed = 1;
            }
            "ponder" => {
                go.ponder = true;
                consumed = 1;
            }
            "searchmoves" => {
                go.searchmoves = rest[i + 1..]
                    .iter()
                    .take_while(|t| !is_go_keyword(t))
                    .map(|t| (*t).to_owned())
                    .collect();
                consumed = 1 + go.searchmoves.len();
            }
            _ => consumed = 1,
        }
        i += consumed;
    }
    go
}

fn is_go_keyword(token: &str) -> bool {
    matches!(
        token,
        "wtime"
            | "btime"
            | "winc"
            | "binc"
            | "movestogo"
            | "depth"
            | "nodes"
            | "mate"
            | "movetime"
            | "infinite"
            | "ponder"
            | "searchmoves"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_commands() {
        assert_eq!(parse("uci"), Some(GuiCommand::Uci));
        assert_eq!(parse("  isready  "), Some(GuiCommand::IsReady));
        assert_eq!(parse(""), None);
        assert_eq!(parse("quit"), Some(GuiCommand::Quit));
        assert_eq!(
            parse("foo bar"),
            Some(GuiCommand::Unknown("foo bar".into()))
        );
    }

    #[test]
    fn setoption_with_spaces() {
        assert_eq!(
            parse("setoption name Move Overhead value 100"),
            Some(GuiCommand::SetOption {
                name: "Move Overhead".into(),
                value: Some("100".into())
            })
        );
        assert_eq!(
            parse("setoption name BookFile value C:/my books/a b.bin"),
            Some(GuiCommand::SetOption {
                name: "BookFile".into(),
                value: Some("C:/my books/a b.bin".into())
            })
        );
        assert_eq!(
            parse("setoption name Clear Hash"),
            Some(GuiCommand::SetOption {
                name: "Clear Hash".into(),
                value: None
            })
        );
    }

    #[test]
    fn position() {
        assert_eq!(
            parse("position startpos moves e2e4 e7e5"),
            Some(GuiCommand::Position {
                fen: None,
                moves: vec!["e2e4".into(), "e7e5".into()]
            })
        );
        assert_eq!(
            parse("position fen 8/8/8/8/8/8/8/K6k w - - 0 1"),
            Some(GuiCommand::Position {
                fen: Some("8/8/8/8/8/8/8/K6k w - - 0 1".into()),
                moves: vec![]
            })
        );
        assert!(matches!(parse("position"), Some(GuiCommand::Unknown(_))));
    }

    #[test]
    fn go_parameters() {
        let Some(GuiCommand::Go(go)) =
            parse("go wtime 60000 btime -5 winc 1000 binc 1000 movestogo 20")
        else {
            panic!()
        };
        assert_eq!(go.wtime, Some(Duration::from_secs(60)));
        assert_eq!(
            go.btime,
            Some(Duration::ZERO),
            "negative clocks clamp to zero"
        );
        assert_eq!(go.winc, Some(Duration::from_secs(1)));
        assert_eq!(go.movestogo, Some(20));

        let Some(GuiCommand::Go(go)) = parse("go infinite searchmoves e2e4 d2d4 depth 5") else {
            panic!()
        };
        assert!(go.infinite);
        assert_eq!(go.searchmoves, ["e2e4", "d2d4"]);
        assert_eq!(go.depth, Some(5));
    }
}
