//! `andy-app`: plays chess against Andy in the browser.
//!
//! Runs a local web server (127.0.0.1 only) that serves the UI (`ui/` next to the
//! executable, else `app/ui/dist`) and talks to it over a WebSocket. Game logic, clocks, and the engines live here;
//! the browser only draws. The `andy` engine binary must sit next to this one.
//!
//! Usage: andy-app [--port N] [--ui DIR] [--no-open]

mod engine;
mod game;
mod session;

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use tokio::sync::{broadcast, mpsc};
use tower_http::services::ServeDir;

use session::{ClientMsg, Event, Session};

const DEFAULT_PORT: u16 = 7700;
const CLOCK_TICK: Duration = Duration::from_millis(100);

#[derive(Clone)]
struct AppState {
    events: mpsc::UnboundedSender<Event>,
    out: broadcast::Sender<String>,
}

struct Args {
    port: u16,
    ui: Option<PathBuf>,
    open: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        port: DEFAULT_PORT,
        ui: None,
        open: true,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => {
                args.port = it
                    .next()
                    .and_then(|p| p.parse().ok())
                    .ok_or("--port needs a number")?;
            }
            "--ui" => args.ui = Some(it.next().ok_or("--ui needs a directory")?.into()),
            "--no-open" => args.open = false,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(args)
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let args = parse_args()?;
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
        .ok_or("cannot locate the executable")?;
    let engine_path = exe_dir.join(format!("andy{}", std::env::consts::EXE_SUFFIX));
    if !engine_path.exists() {
        return Err(format!(
            "engine not found at {} (build it with `cargo build --release`)",
            engine_path.display()
        ));
    }
    // A packaged build keeps the UI in `ui/` next to the executable; in the
    // repository it is `app/ui/dist`.
    let ui_dir = args.ui.unwrap_or_else(|| {
        let packaged = exe_dir.join("ui");
        if packaged.join("index.html").exists() {
            packaged
        } else {
            find_upwards(&exe_dir, "app/ui/dist")
        }
    });
    if !ui_dir.join("index.html").exists() {
        return Err(format!(
            "UI not found at {} (build it with `npm run build` in app/ui)",
            ui_dir.display()
        ));
    }

    let (events_tx, events_rx) = mpsc::unbounded_channel();
    let (out_tx, _) = broadcast::channel(1024);
    // The opening book marks "book" moves in reviews; reviews work without it.
    let book = andy_engine::Book::open(find_upwards(&exe_dir, "assets/books/final-book.bin"))
        .ok()
        .map(std::sync::Arc::new);
    tokio::spawn(Session::new(engine_path, book, events_tx.clone(), out_tx.clone()).run(events_rx));
    let ticker = events_tx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(CLOCK_TICK);
        loop {
            interval.tick().await;
            if ticker.send(Event::Tick).is_err() {
                return;
            }
        }
    });

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .fallback_service(ServeDir::new(&ui_dir))
        .with_state(AppState {
            events: events_tx,
            out: out_tx,
        });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", args.port))
        .await
        .map_err(|e| format!("cannot listen on port {}: {e}", args.port))?;
    let url = format!("http://127.0.0.1:{}", args.port);
    println!("Andy is running at {url}  (Ctrl+C to quit)");
    if args.open {
        open_browser(&url);
    }
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| client(socket, state))
}

async fn client(mut socket: WebSocket, state: AppState) {
    let mut out = state.out.subscribe();
    let _ = state.events.send(Event::Sync);
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<ClientMsg>(&text) {
                    Ok(msg) => {
                        let _ = state.events.send(Event::Client(msg));
                    }
                    Err(e) => {
                        eprintln!("bad message from the UI: {e}: {text}");
                        // Tell this tab instead of failing silently: usually the UI is
                        // newer than this running server.
                        let reply = serde_json::json!({
                            "type": "error",
                            "message": "Andy did not understand that request. If you just updated Andy, close the Andy window and start it again.",
                        });
                        if socket.send(Message::Text(reply.to_string().into())).await.is_err() {
                            return;
                        }
                    }
                },
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            },
            outgoing = out.recv() => match outgoing {
                Ok(json) => {
                    if socket.send(Message::Text(json.into())).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let _ = state.events.send(Event::Sync);
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

/// `relative` under the working directory, or under the executable's directory or
/// one of its ancestors (so `target/release/andy-app` finds the repository's files).
fn find_upwards(exe_dir: &Path, relative: &str) -> PathBuf {
    if Path::new(relative).exists() {
        return PathBuf::from(relative);
    }
    exe_dir
        .ancestors()
        .take(4)
        .map(|dir| dir.join(relative))
        .find(|candidate| candidate.exists())
        .unwrap_or_else(|| PathBuf::from(relative))
}

fn open_browser(url: &str) {
    let result = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if result.is_err() {
        println!("Open {url} in your browser.");
    }
}
