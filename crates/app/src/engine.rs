//! A UCI engine running as a child process. Output lines are parsed and forwarded
//! to the session as events; input is written with [`EngineProcess::send`].
//!
//! Set `ANDY_LOG_UCI=1` to log all UCI traffic to stderr (`>` sent, `<` received),
//! except `info` lines.

use std::path::Path;
use std::process::Stdio;

use andy_uci::{EngineMessage, parse_engine_line};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::UnboundedSender;

use crate::session::{EngineId, Event};

pub struct EngineProcess {
    id: EngineId,
    log: bool,
    stdin: ChildStdin,
    _child: Child,
}

fn log_enabled() -> bool {
    std::env::var_os("ANDY_LOG_UCI").is_some_and(|v| v != "0")
}

impl EngineProcess {
    pub fn spawn(
        path: &Path,
        id: EngineId,
        events: UnboundedSender<Event>,
    ) -> std::io::Result<Self> {
        let mut command = Command::new(path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let log = log_enabled();

        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if log && !line.starts_with("info") {
                    eprintln!("{id:?} < {line}");
                }
                if let Some(msg) = parse_engine_line(&line)
                    && !matches!(msg, EngineMessage::Other(_))
                    && events.send(Event::Engine { id, msg }).is_err()
                {
                    return;
                }
            }
            let _ = events.send(Event::EngineExited(id));
        });

        Ok(Self {
            id,
            log,
            stdin,
            _child: child,
        })
    }

    pub async fn send(&mut self, line: &str) -> std::io::Result<()> {
        if self.log {
            eprintln!("{:?} > {line}", self.id);
        }
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.write_all(b"\n").await?;
        self.stdin.flush().await
    }
}
