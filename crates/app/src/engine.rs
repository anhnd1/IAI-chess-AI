//! A UCI engine running as a child process. Output lines are parsed and forwarded
//! to the session as events; input is written with [`EngineProcess::send`].

use std::path::Path;
use std::process::Stdio;

use andy_uci::{EngineMessage, parse_engine_line};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::UnboundedSender;

use crate::session::{EngineId, Event};

pub struct EngineProcess {
    stdin: ChildStdin,
    _child: Child,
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

        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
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
            stdin,
            _child: child,
        })
    }

    pub async fn send(&mut self, line: &str) -> std::io::Result<()> {
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.write_all(b"\n").await?;
        self.stdin.flush().await
    }
}
