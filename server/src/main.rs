// SPDX-License-Identifier: Apache-2.0
//! hub-server – boards on one side, browsers and PostgreSQL on the other.
//!
//!   board  -- /ingest (its own token) -->  hub-server  -- /live -->  browsers
//!                                              '---- store -->  PostgreSQL
//!
//! What a board sends goes to the browsers at once and as it is; the database is written on the side and can never hold a
//! picture back. Browsers can only look. Settings from the environment:
//!   BIND          address and port
//!   DEVICES       file: a line per board, `name sha256-of-token`; read again when it changes
//!   WEB           folder of the page
//!   FRONT         address of the web server in front: only it may ask for the page, and it says who is signed in (X-Authentik-Username)
//!   UPDATES       folder of signed update packages, `PRODUCT.imxup`; without it there are none
//!   PG, PG_CA     tokio-postgres connection string and the CA's certificate file; without PG nothing is kept
mod store;
use axum::{Json, Router, body::Bytes, extract::{ConnectInfo, Path, Query, State as Shared, ws::{Message, WebSocket, WebSocketUpgrade}}, http::{HeaderMap, StatusCode, header}, response::{IntoResponse, Response}, routing::get};
use futures_util::{SinkExt, StreamExt};
use hub_ipc::{FromHub, Handover, State};
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, VecDeque}, net::{IpAddr, SocketAddr}, sync::{Arc, Mutex}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tokio::sync::broadcast;

pub fn wall_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64 }

/// One board as the browsers see it.
struct Board { out: broadcast::Sender<Arc<str>>, now: Mutex<Now> }
#[derive(Default)]
struct Now { state: Option<Arc<str>>, waves: VecDeque<(Instant, Arc<str>)>, connection: u64, since_ms: i64, rtt_ms: Option<f32> }
struct App { /// What one hub asks of the others about a sensor: who sent it, and the line.
    between: broadcast::Sender<(String, Arc<str>)>, boards: Mutex<HashMap<String, Arc<Board>>>, store: Option<store::Store>, devices: String, web: std::path::PathBuf, updates: Option<std::path::PathBuf>, front: IpAddr, page: String }
type S = Shared<Arc<App>>;

impl App {
    fn board(&self, name: &str) -> Arc<Board> { self.boards.lock().unwrap().entry(name.into()).or_insert_with(|| Arc::new(Board { out: broadcast::channel(256).0, now: Default::default() })).clone() }
    fn names(&self) -> Vec<(String, String)> { std::fs::read_to_string(&self.devices).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(n, h)| (n.into(), h.trim().into())).collect() }
    fn device(&self, h: &HeaderMap) -> Option<String> {
        let token = h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?;
        let sum: String = Sha256::digest(token).iter().map(|b| format!("{b:02x}")).collect();
        self.names().into_iter().find(|(_, s)| *s == sum).map(|(n, _)| n)
    }
    /// A signed-in person: told by the web server in front, which nobody can go round.
    fn person(&self, from: SocketAddr, h: &HeaderMap) -> bool { from.ip().to_canonical() == self.front && h.get("x-authentik-username").is_some_and(|v| !v.is_empty()) }
}
fn no() -> Response { StatusCode::FORBIDDEN.into_response() }

#[derive(serde::Deserialize)]
struct Fetch { update: Option<String>, #[serde(default)] from: u64 }
/// One piece of a package. Boards look at the signature: here it is only handed out, to boards that are known.
const PIECE: u64 = 512 * 1024;
fn piece(dir: &std::path::Path, product: &str, from: u64) -> std::io::Result<(u64, Vec<u8>)> {
    use std::io::{Read, Seek, SeekFrom};
    if product.is_empty() || !product.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { return Err(std::io::ErrorKind::NotFound.into()); }
    let mut f = std::fs::File::open(dir.join(format!("{product}.imxup")))?;
    let all = f.metadata()?.len();
    let mut b = vec![]; f.seek(SeekFrom::Start(from))?; f.take(PIECE).read_to_end(&mut b)?;
    Ok((all, b))
}

async fn ingest(Shared(app): S, h: HeaderMap, Query(q): Query<Fetch>, ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>) -> Response {
    let Some(name) = app.device(&h) else { return StatusCode::UNAUTHORIZED.into_response() };
    if let Some(product) = q.update {
        return match app.updates.as_ref().map(|d| piece(d, &product, q.from)) { Some(Ok((all, b))) => ([("x-size", all.to_string())], b).into_response(), _ => StatusCode::NOT_FOUND.into_response() };
    }
    let ws = match ws { Ok(ws) => ws, Err(e) => return e.into_response() };
    ws.max_message_size(256 * 1024).on_upgrade(move |s| board(app, name, s))
}
async fn board(app: Arc<App>, name: String, ws: WebSocket) {
    let b = app.board(&name);
    let me = { let mut n = b.now.lock().unwrap(); *n = Now { connection: n.connection + 1, since_ms: wall_ms(), ..Default::default() }; n.connection };
    let mut book = store::Book::new(app.store.clone(), name.clone());
    book.event("connected", serde_json::json!({}));
    let (mut to, mut from) = ws.split();
    let (started, mut beat) = (Instant::now(), tokio::time::interval(Duration::from_secs(2)));
    let (mut heard, mut ask) = (Instant::now(), true);
    let (answer, mut answers) = tokio::sync::mpsc::channel::<String>(8); // about tags, from the database
    let (mut others, mut asked) = (app.between.subscribe(), VecDeque::<Instant>::new());
    loop {
        // the same board has connected again: this is the old connection
        if b.now.lock().unwrap().connection != me { break; }
        tokio::select! {
            m = from.next() => {
                heard = Instant::now();
                // asked right after the board has sent something: a moment later its Wi-Fi may sleep, and the answer would tell of that
                if std::mem::take(&mut ask) {
                    let t = (started.elapsed().as_micros() as u64).to_be_bytes();
                    if to.send(Message::Ping(Bytes::copy_from_slice(&t))).await.is_err() { break; }
                }
                match m {
                    Some(Ok(Message::Text(t))) => {
                        let line: Arc<str> = t.as_str().into();
                        let Ok(what) = serde_json::from_str::<FromHub>(&line) else {
                            // from hub to hub, for moving a sensor. The hubs check each other's proofs; here it is only passed on
                            if line.len() <= 512 && let Ok(h) = serde_json::from_str::<Handover>(&line) {
                                while asked.front().is_some_and(|t| t.elapsed() > Duration::from_secs(10)) { asked.pop_front(); }
                                if asked.len() == 20 { continue; }
                                asked.push_back(Instant::now());
                                if matches!(h, Handover::TagTie { .. } | Handover::TagFind { .. } | Handover::TagIs { .. }) {
                                    if let Handover::TagTie { sensor, .. } = &h && tag_is_sound(&h) { book.event("tag", serde_json::json!({ "sensor": sensor })); }
                                    if let Some(s) = app.store.clone().filter(|_| tag_is_sound(&h)) { tokio::spawn(tag(s, name.clone(), h, answer.clone())); }
                                    continue;
                                }
                                if let Handover::SensorGone { sensor, .. } = &h { book.event("handover", serde_json::json!({ "sensor": sensor })); }
                                if let Ok(l) = serde_json::to_string(&h) { let _ = app.between.send((name.clone(), l.into())); }
                            }
                            continue;
                        };
                        if matches!(what, FromHub::Past { .. }) { book.take(what); continue; }
                        if !matches!(what, FromHub::State(_) | FromHub::Wave { .. }) { continue; }
                        let _ = b.out.send(line.clone()); // to the browsers before anything else
                        {
                            let mut n = b.now.lock().unwrap();
                            match &what {
                                FromHub::State(_) => n.state = Some(line),
                                _ => { n.waves.push_back((Instant::now(), line)); while n.waves.front().is_some_and(|w| w.0.elapsed() > Duration::from_secs(5)) { n.waves.pop_front(); } }
                            }
                        }
                        book.take(what);
                    }
                    Some(Ok(Message::Pong(p))) => if let Ok(us) = p.as_ref().try_into().map(u64::from_be_bytes) {
                        let rtt = (started.elapsed().as_micros() as u64).saturating_sub(us) as f32 / 1_000.0;
                        b.now.lock().unwrap().rtt_ms = Some(rtt);
                        book.rtt(rtt);
                        let _ = b.out.send(net(true, Some(rtt)).into());
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
            Some(a) = answers.recv() => if to.send(Message::Text(a.into())).await.is_err() { break; },
            // a slow board misses old ones, which are of no use any more
            l = others.recv() => if let Ok((who, l)) = l && who != name && to.send(Message::Text(l.as_ref().into())).await.is_err() { break; },
            _ = beat.tick() => {
                if heard.elapsed() > Duration::from_secs(8) { break; }
                ask = true;
            }
        }
    }
    book.event("disconnected", serde_json::json!({ "after_s": started.elapsed().as_secs() }));
    let mut n = b.now.lock().unwrap();
    if n.connection == me { *n = Now { connection: me, since_ms: wall_ms(), ..Default::default() }; let _ = b.out.send(net(false, None).into()); }
}
fn tag_is_sound(h: &Handover) -> bool {
    let hex = |s: &str, n: std::ops::RangeInclusive<usize>| n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit());
    match h { Handover::TagTie { tag, sensor, sealed, .. } => hex(tag, 32..=32) && hex(sensor, 12..=12) && hex(sealed, 80..=300), Handover::TagFind { tag } => hex(tag, 32..=32), _ => false }
}
/// Without an answer the board goes by its own file.
async fn tag(s: store::Store, board: String, h: Handover, answer: tokio::sync::mpsc::Sender<String>) {
    let r = match h {
        Handover::TagTie { tag, sensor, at_ms, sealed } => s.tie(&board, &tag, &sensor, at_ms, &sealed).await,
        Handover::TagFind { tag } => match s.tied(&tag).await { Ok(sealed) => { let _ = answer.try_send(serde_json::to_string(&Handover::TagIs { tag, sealed }).expect("plain data")); Ok(()) } Err(e) => Err(e) },
        _ => Ok(()),
    };
    if let Err(e) = r { eprintln!("tag: {e}"); }
}
fn net(online: bool, rtt: Option<f32>) -> String { serde_json::json!({ "t": "net", "online": online, "rtt_ms": rtt }).to_string() }

#[derive(serde::Deserialize)]
struct Which { board: String }
async fn live(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap, Query(q): Query<Which>, ws: WebSocketUpgrade) -> Response {
    // a page of another site must not open this with the viewer's cookie
    let same = h.get(header::ORIGIN).and_then(|o| o.to_str().ok()).and_then(|o| o.split_once("://")).map(|o| o.1) == h.get(header::HOST).and_then(|v| v.to_str().ok());
    if !app.person(from, &h) || !same || !app.names().iter().any(|n| n.0 == q.board) { return no(); }
    let b = app.board(&q.board);
    ws.on_upgrade(move |s| viewer(b, s))
}
async fn viewer(b: Arc<Board>, mut ws: WebSocket) {
    let mut feed = b.out.subscribe();
    let first: Vec<Arc<str>> = { let n = b.now.lock().unwrap(); std::iter::once(net(n.state.is_some(), n.rtt_ms).into()).chain(n.state.clone()).chain(n.waves.iter().map(|w| w.1.clone())).collect() };
    for l in first { if ws.send(Message::Text(l.as_ref().into())).await.is_err() { return; } }
    loop {
        tokio::select! {
            l = feed.recv() => match l {
                Ok(l) => match tokio::time::timeout(Duration::from_secs(5), ws.send(Message::Text(l.as_ref().into()))).await { Ok(Ok(())) => {} _ => return },
                Err(broadcast::error::RecvError::Lagged(_)) => {} // a slow browser loses packets and stays in the present
                Err(_) => return,
            },
            m = ws.recv() => match m {
                // the page measures the way back and forth: what it says comes back as it is
                Some(Ok(Message::Text(t))) if t.len() < 40 => { if ws.send(Message::Text(t)).await.is_err() { return; } }
                Some(Ok(_)) => {}
                _ => return,
            }
        }
    }
}

async fn boards(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if !app.person(from, &h) { return no(); }
    // a page that has stayed open sees from this that there is a newer one
    ([("x-page", app.page.clone())], Json(app.names().into_iter().map(|(name, _)| {
        let b = app.board(&name); let n = b.now.lock().unwrap();
        let s = n.state.as_ref().and_then(|s| serde_json::from_str::<State>(s).ok());
        serde_json::json!({ "name": name, "online": s.is_some(), "since_ms": n.since_ms, "source": s.map(|s| s.source) })
    }).collect::<Vec<_>>())).into_response()
}
#[derive(serde::Deserialize)]
struct Span { board: String, hours: f64 }
async fn history(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap, Query(q): Query<Span>) -> Response {
    if !app.person(from, &h) { return no(); }
    let Some(s) = &app.store else { return StatusCode::NOT_FOUND.into_response() };
    match s.history(&q.board, q.hours.clamp(0.05, 24.0 * 31.0)).await { Ok(v) => Json(v).into_response(), Err(e) => { eprintln!("history: {e}"); StatusCode::SERVICE_UNAVAILABLE.into_response() } }
}

/// The page's own files, by name; packed ones beside them.
async fn file(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap, path: Option<Path<String>>) -> Response {
    if !app.person(from, &h) { return no(); }
    let name = path.map_or("index.html".into(), |p| p.0);
    let kind = match name.as_str() { "index.html" => "text/html; charset=utf-8", "page.js" | "monitor_web.js" => "text/javascript; charset=utf-8", "monitor_web_bg.wasm" => "application/wasm", _ => return StatusCode::NOT_FOUND.into_response() };
    let gz = h.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("gzip"));
    let (body, packed) = match std::fs::read(app.web.join(format!("{name}.gz"))) { Ok(b) if gz => (b, true), _ => match std::fs::read(app.web.join(&name)) { Ok(b) => (b, false), Err(_) => return StatusCode::NOT_FOUND.into_response() } };
    let tag = format!("\"{}{}\"", Sha256::digest(&body)[..8].iter().map(|b| format!("{b:02x}")).collect::<String>(), if packed { "z" } else { "" });
    let mut out = HeaderMap::new();
    out.insert(header::CONTENT_TYPE, kind.parse().unwrap()); out.insert(header::CACHE_CONTROL, "no-cache".parse().unwrap()); out.insert(header::ETAG, tag.parse().unwrap()); out.insert(header::VARY, "accept-encoding".parse().unwrap());
    if h.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains(tag.trim_matches('"'))) { return (StatusCode::NOT_MODIFIED, out).into_response(); }
    if packed { out.insert(header::CONTENT_ENCODING, "gzip".parse().unwrap()); }
    (out, body).into_response()
}

#[tokio::main]
async fn main() {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    let store = match var("PG") { Some(pg) => Some(store::Store::start(pg, &var("PG_CA").expect("PG_CA")).await), None => None };
    let web: std::path::PathBuf = var("WEB").expect("WEB").into();
    let mut sum = Sha256::new();
    for f in ["index.html", "page.js", "monitor_web_bg.wasm"] { sum.update(std::fs::read(web.join(f)).unwrap_or_default()); }
    let page = sum.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
    let app = Arc::new(App { between: broadcast::channel(64).0, boards: Default::default(), store, page, devices: var("DEVICES").expect("DEVICES"), web, updates: var("UPDATES").map(Into::into), front: var("FRONT").expect("FRONT").parse().expect("FRONT") });
    let r = Router::new().route("/ingest", get(ingest)).route("/live", get(live)).route("/api/boards", get(boards)).route("/api/history", get(history))
        .route("/healthz", get(async |Shared(a): S| if a.store.as_ref().is_none_or(|s| s.up()) { (StatusCode::OK, "ok") } else { (StatusCode::SERVICE_UNAVAILABLE, "no database") }))
        .route("/", get(file)).route("/{name}", get(file)).with_state(app);
    let l = tokio::net::TcpListener::bind(var("BIND").expect("BIND")).await.expect("BIND");
    use axum::serve::ListenerExt;
    let l = l.tap_io(|t| { let _ = t.set_nodelay(true); });
    axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(async { let _ = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap().recv().await; std::process::exit(0) }).await.unwrap();
}
