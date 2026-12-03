//! `andy-app`: plays chess against Andy in the browser.
//!
//! Runs a web server that serves the UI (`ui/` next to the executable, else
//! `app/ui/dist`) and talks to it over a WebSocket. Game logic, clocks, and the
//! engines live here; the browser only draws. The `andy` engine binary must sit
//! next to this one.
//!
//! Every browser gets its own game (a [`Session`]), identified by a random id the
//! page keeps in its storage, so several people can play at once over the LAN.
//!
//! Usage: andy-app [--lan] [--port N] [--ui DIR] [--no-open]
//!   --lan   listen on the local network (default: this computer only)

mod engine;
mod game;
mod session;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use andy_engine::Book;
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::get;
use tokio::sync::{broadcast, mpsc};
use tower_http::services::ServeDir;

use session::{ClientMsg, Event, Session};

const DEFAULT_PORT: u16 = 7700;
const CLOCK_TICK: Duration = Duration::from_millis(100);
/// Games at once; each runs up to three engine processes.
const MAX_SESSIONS: usize = 16;
/// A game nobody has open is stopped after this long.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

struct SessionHandle {
    events: mpsc::UnboundedSender<Event>,
    out: broadcast::Sender<String>,
    /// Open tabs.
    clients: usize,
    idle_since: Instant,
}

#[derive(Clone)]
struct AppState {
    sessions: Arc<Mutex<HashMap<String, SessionHandle>>>,
    engine_path: Arc<PathBuf>,
    book: Option<Arc<Book>>,
}

impl AppState {
    /// Attaches a tab to the session `id`, creating it if needed.
    fn join(
        &self,
        id: &str,
    ) -> Result<(mpsc::UnboundedSender<Event>, broadcast::Receiver<String>), &'static str> {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if !sessions.contains_key(id) {
            if sessions.len() >= MAX_SESSIONS {
                return Err(
                    "Andy is busy: too many games are open right now. Try again in a little while.",
                );
            }
            let (events, receiver) = mpsc::unbounded_channel();
            let (out, _) = broadcast::channel(1024);
            let session = Session::new(
                PathBuf::clone(&self.engine_path),
                self.book.clone(),
                events.clone(),
                out.clone(),
            );
            tokio::spawn(session.run(receiver));
            tokio::spawn(tick(events.clone()));
            sessions.insert(
                id.to_owned(),
                SessionHandle {
                    events,
                    out,
                    clients: 0,
                    idle_since: Instant::now(),
                },
            );
        }
        let handle = sessions.get_mut(id).expect("just inserted");
        handle.clients += 1;
        Ok((handle.events.clone(), handle.out.subscribe()))
    }

    fn leave(&self, id: &str) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(handle) = sessions.get_mut(id) {
            handle.clients = handle.clients.saturating_sub(1);
            if handle.clients == 0 {
                handle.idle_since = Instant::now();
            }
        }
    }

    /// Stops sessions nobody has had open for [`IDLE_TIMEOUT`].
    fn reap(&self) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        sessions.retain(|_, h| {
            let keep = h.clients > 0 || h.idle_since.elapsed() < IDLE_TIMEOUT;
            if !keep {
                let _ = h.events.send(Event::Shutdown);
            }
            keep
        });
    }
}

/// Drives a session's clock checks until the session is gone.
async fn tick(events: mpsc::UnboundedSender<Event>) {
    let mut interval = tokio::time::interval(CLOCK_TICK);
    loop {
        interval.tick().await;
        if events.send(Event::Tick).is_err() {
            return;
        }
    }
}

struct Args {
    lan: bool,
    port: u16,
    ui: Option<PathBuf>,
    open: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        lan: false,
        port: DEFAULT_PORT,
        ui: None,
        open: true,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--lan" => args.lan = true,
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

    // The opening book marks "book" moves in reviews; reviews work without it.
    let book = Book::open(find_upwards(&exe_dir, "assets/books/final-book.bin"))
        .ok()
        .map(Arc::new);
    let state = AppState {
        sessions: Arc::default(),
        engine_path: Arc::new(engine_path),
        book,
    };
    let reaper = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            reaper.reap();
        }
    });

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .fallback_service(ServeDir::new(&ui_dir))
        .with_state(state);
    let host = if args.lan {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    };
    let listener = tokio::net::TcpListener::bind((host, args.port))
        .await
        .map_err(|e| format!("cannot listen on port {}: {e}", args.port))?;
    let local = format!("http://127.0.0.1:{}", args.port);
    println!("Andy is running at {local}  (close this window to quit)");
    if args.open {
        open_browser(&local);
    }
    if args.lan {
        match lan_address() {
            Some(ip) => println!(
                "Others on the same Wi-Fi/network can play at  http://{ip}:{}",
                args.port
            ),
            None => println!("Could not find this computer's network address."),
        }
        println!("(If Windows asks, allow andy-app on private networks.)");
    }
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}

/// This computer's address on the local network: the source address the OS would
/// use for outgoing traffic. A UDP "connect" only picks a route; nothing is sent.
fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(10, 254, 254, 254), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// A client id from the page: 8–64 letters, digits, or dashes.
fn valid_client_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(query): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> Response {
    // Pages without an id (older builds) get a game of their own per connection.
    let id = query
        .get("client")
        .filter(|id| valid_client_id(id))
        .cloned()
        .unwrap_or_else(fresh_id);
    ws.on_upgrade(move |socket| client(socket, state, id))
}

fn fresh_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("anon-{nanos:x}-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

fn error_json(message: &str) -> String {
    serde_json::json!({ "type": "error", "message": message }).to_string()
}

async fn client(mut socket: WebSocket, state: AppState, id: String) {
    let (events, mut out) = match state.join(&id) {
        Ok(joined) => joined,
        Err(message) => {
            let _ = socket.send(Message::Text(error_json(message).into())).await;
            return;
        }
    };
    let _ = events.send(Event::Sync);
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<ClientMsg>(&text) {
                    Ok(msg) => {
                        let _ = events.send(Event::Client(msg));
                    }
                    Err(e) => {
                        eprintln!("bad message from the UI: {e}: {text}");
                        // Tell this tab instead of failing silently: usually the UI is
                        // newer than this running server.
                        let reply = error_json("Andy did not understand that request. If you just updated Andy, close the Andy window and start it again.");
                        if socket.send(Message::Text(reply.into())).await.is_err() {
                            break;
                        }
                    }
                },
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
            outgoing = out.recv() => match outgoing {
                Ok(json) => {
                    if socket.send(Message::Text(json.into())).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let _ = events.send(Event::Sync);
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    state.leave(&id);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_ids() {
        assert!(valid_client_id("3f2a9c0d1e7b4a5f"));
        assert!(valid_client_id(&fresh_id()));
        assert!(!valid_client_id("short"));
        assert!(!valid_client_id("../../etc/passwd-padding"));
        assert!(!valid_client_id(&"x".repeat(65)));
    }
}
