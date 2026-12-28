// SPDX-License-Identifier: Apache-2.0
//! hub-server – boards on one side, browsers and PostgreSQL on the other.
//!
//!   board  -- /ingest (its own token) -->  hub-server  -- /live -->  browsers
//!                                              '---- store -->  PostgreSQL
//!
//! What a board sends goes to the browsers at once and as it is; the database is written on the side and can never hold a
//! picture back. Browsers can only look, but for two things: a signed-in person may choose which program a sensor or a radio board
//! runs, out of those that are here and signed, and use a board from afar as far as the board allows it (`hub_ipc::REMOTE`), never
//! its alarms. Settings from the environment:
//!   BIND          address and port
//!   DEVICES       file: a line per board, `name sha256-of-token`; read again when it changes
//!   WEB           folder of the page
//!   FRONT         address of the web server in front: only it may ask for the page, and it says who is signed in (X-Authentik-Username)
//!   UPDATES       folder of signed update packages, `PRODUCT.imxup`; without it there are none
//!   FIRMWARE      folder of programs for sensors and radio boards, `KIND/VERSION.imxfw` with `VERSION.json` {"fi","en"} beside it
//!   PG, PG_CA     tokio-postgres connection string and the CA's certificate file; without PG nothing is kept
mod store;
use axum::{Json, Router, body::Bytes, extract::{ConnectInfo, Path, Query, State as Shared, ws::{Message, WebSocket, WebSocketUpgrade}}, http::{HeaderMap, StatusCode, header}, response::{IntoResponse, Response}, routing::get};
use futures_util::{SinkExt, StreamExt};
use hub_ipc::{Firmware, FirmwarePhase, FromHub, Handover, Remote, RemoteWhat, State};
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, VecDeque}, net::{IpAddr, SocketAddr}, sync::{Arc, Mutex}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tokio::sync::broadcast;

pub fn wall_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64 }

/// One board as the browsers see it.
struct Board { out: broadcast::Sender<Arc<str>>, /// From a person to the board.
    down: broadcast::Sender<Arc<str>>, now: Mutex<Now> }
#[derive(Default)]
struct Now { /// By sensor: the last that was told of its program.
    programs: HashMap<String, (Firmware, Arc<str>)>, state: Option<Arc<str>>, waves: VecDeque<(Instant, Arc<str>)>, connection: u64, since_ms: i64, rtt_ms: Option<f32> }
struct App { /// What one hub asks of the others about a sensor: who sent it, and the line.
    between: broadcast::Sender<(String, Arc<str>)>, boards: Mutex<HashMap<String, Arc<Board>>>, store: Option<store::Store>, devices: String, web: std::path::PathBuf, updates: Option<std::path::PathBuf>, firmware: Option<std::path::PathBuf>, front: IpAddr, page: String }
type S = Shared<Arc<App>>;

impl App {
    fn board(&self, name: &str) -> Arc<Board> { self.boards.lock().unwrap().entry(name.into()).or_insert_with(|| Arc::new(Board { out: broadcast::channel(256).0, down: broadcast::channel(8).0, now: Default::default() })).clone() }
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
struct Fetch { update: Option<String>, #[serde(default)] from: u64, firmware: Option<String>, version: Option<String> }
/// A name that is only a name.
fn plain(s: &str) -> bool { !s.is_empty() && s.len() <= 24 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b)) }
#[derive(serde::Serialize)]
struct Program { target: String, version: String, size: u64, text: serde_json::Value }
fn programs(dir: &std::path::Path) -> Vec<Program> {
    let list = |d: &std::path::Path| std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.path()))).collect::<Vec<_>>();
    let mut all: Vec<Program> = list(dir).into_iter().filter(|(t, _)| plain(t)).flat_map(|(target, d)| list(&d).into_iter().filter_map(move |(f, p)| {
        let version = f.strip_suffix(".imxfw").filter(|v| plain(v))?.to_string();
        let text = std::fs::read(p.with_file_name(format!("{version}.json"))).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        Some(Program { target: target.clone(), version, size: p.metadata().ok()?.len(), text })
    })).collect();
    all.sort_by(|a, b| (&a.target, &a.version).cmp(&(&b.target, &b.version)));
    all
}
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
    if let (Some(target), Some(version)) = (q.firmware, q.version) {
        let f = app.firmware.as_ref().filter(|_| plain(&target) && plain(&version)).and_then(|d| std::fs::read(d.join(target).join(format!("{version}.imxfw"))).ok());
        return f.map_or(StatusCode::NOT_FOUND.into_response(), IntoResponse::into_response);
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
    // The last byte of a ping tells the board whether a page is open on it. With none it may send in bursts and let its radio sleep.
    let (mut look, mut watched) = (tokio::time::interval(Duration::from_millis(250)), None::<bool>);
    // A hub without a sensor speaks every half a minute, and is asked only then: its radio is to sleep.
    let mut resting = false;
    let (answer, mut answers) = tokio::sync::mpsc::channel::<String>(8); // about tags, from the database
    let mut down = b.down.subscribe();
    let (mut others, mut asked) = (app.between.subscribe(), VecDeque::<Instant>::new());
    loop {
        // the same board has connected again: this is the old connection
        if b.now.lock().unwrap().connection != me { break; }
        tokio::select! {
            m = from.next() => {
                heard = Instant::now();
                // asked right after the board has sent something: a moment later its Wi-Fi may sleep, and the answer would tell of that
                if std::mem::take(&mut ask) {
                    let w = b.out.receiver_count() > 0;
                    watched = Some(w);
                    let t = [&(started.elapsed().as_micros() as u64).to_be_bytes()[..], &[w as u8]].concat();
                    if to.send(Message::Ping(Bytes::from(t))).await.is_err() { break; }
                }
                match m {
                    Some(Ok(Message::Text(t))) => {
                        let line: Arc<str> = t.as_str().into();
                        let Ok(what) = serde_json::from_str::<FromHub>(&line) else {
                            if line.len() <= 512 && let Ok(f @ Firmware::FirmwareIs { .. }) = serde_json::from_str::<Firmware>(&line) {
                                let Firmware::FirmwareIs { sensor, phase, .. } = &f else { continue };
                                let _ = b.out.send(line.clone());
                                let mut n = b.now.lock().unwrap();
                                let before = n.programs.get(sensor).map(|p| p.0.clone());
                                if *phase == FirmwarePhase::Gone { n.programs.remove(sensor); } else if n.programs.len() < 32 || before.is_some() { n.programs.insert(sensor.clone(), (f.clone(), line)); }
                                drop(n);
                                book.program(before, f);
                                continue;
                            }
                            // how a person's request goes, to the page that asked: the others do not know the number
                            if line.len() <= 512 && let Ok(Remote::RemoteIs { .. } | Remote::RemoteLog { .. }) = serde_json::from_str::<Remote>(&line) { let _ = b.out.send(line); continue; }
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
                        if let FromHub::State(s) = &what { resting = s.source == "none" && s.alerts.is_empty(); }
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
                    // a board's answer to the short ping below has no time in it
                    Some(Ok(Message::Pong(p))) => if let Some(us) = p.as_ref().first_chunk::<8>().map(|t| u64::from_be_bytes(*t)) {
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
            Ok(l) = down.recv() => if to.send(Message::Text(l.as_ref().into())).await.is_err() { break; },
            // a slow board misses old ones, which are of no use any more
            l = others.recv() => if let Ok((who, l)) = l && who != name && to.send(Message::Text(l.as_ref().into())).await.is_err() { break; },
            _ = beat.tick() => {
                if heard.elapsed() > Duration::from_secs(if resting { 75 } else { 8 }) { break; }
                ask = true;
            }
            // a page opened or the last one closed: told at once, and not timed, since the board's radio may be asleep
            _ = look.tick() => {
                let w = b.out.receiver_count() > 0;
                if watched.is_some_and(|told| told != w) {
                    watched = Some(w);
                    if to.send(Message::Ping(Bytes::copy_from_slice(&[w as u8]))).await.is_err() { break; }
                }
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
/// A page of another site must not do anything with the viewer's cookie.
fn same(h: &HeaderMap) -> bool { let of = |n| h.get(n).and_then(|v| v.to_str().ok()); of(header::ORIGIN).and_then(|o| o.split_once("://")).map(|o| o.1) == of(header::HOST) }
async fn firmware(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if !app.person(from, &h) { return no(); }
    Json(app.firmware.as_deref().map(programs).unwrap_or_default()).into_response()
}
#[derive(serde::Deserialize)]
struct Choice { board: String, sensor: String, target: String, version: String }
/// The board looks at the file itself and may refuse; here it is seen that there is such a sensor and such a program.
async fn choose(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap, Json(c): Json<Choice>) -> Response {
    if !app.person(from, &h) || !same(&h) || !app.names().iter().any(|n| n.0 == c.board) { return no(); }
    let b = app.board(&c.board);
    let there = matches!(b.now.lock().unwrap().programs.get(&c.sensor), Some((Firmware::FirmwareIs { target, .. }, _)) if *target == c.target);
    if !there || !app.firmware.as_deref().is_some_and(|d| programs(d).iter().any(|p| p.target == c.target && p.version == c.version)) { return StatusCode::NOT_FOUND.into_response(); }
    if let Some(s) = &app.store {
        let who = h.get("x-authentik-username").and_then(|v| v.to_str().ok()).unwrap_or_default();
        store::Book::new(Some(s.clone()), c.board.clone()).event("firmware asked", serde_json::json!({ "sensor": c.sensor, "target": c.target, "version": c.version, "by": who }));
    }
    let l = serde_json::to_string(&Firmware::FirmwareSet { sensor: c.sensor, target: c.target, version: c.version }).expect("plain data");
    if b.down.send(l.into()).is_err() { return StatusCode::SERVICE_UNAVAILABLE.into_response(); }
    StatusCode::ACCEPTED.into_response()
}
#[derive(serde::Deserialize)]
struct Wish { board: String, what: RemoteWhat, sensor: Option<String> }
/// Remote use of a board, as far as the board allows it. While it has an alarm no sensor is let go and it is not started
/// again: either would silence the alarm, and that is done at the device only.
async fn remote(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap, Json(w): Json<Wish>) -> Response {
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    if !app.person(from, &h) || !same(&h) || !app.names().iter().any(|n| n.0 == w.board) { return no(); }
    if w.sensor.as_ref().is_some_and(|s| s.len() != 12 || !s.bytes().all(|b| b.is_ascii_hexdigit())) { return StatusCode::BAD_REQUEST.into_response(); }
    let b = app.board(&w.board);
    let state = b.now.lock().unwrap().state.as_ref().and_then(|s| serde_json::from_str::<State>(s).ok());
    match may(state.as_ref(), w.what) { Ok(()) => {} Err(e) => return e.into_response() }
    let id = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(s) = &app.store {
        let who = h.get("x-authentik-username").and_then(|v| v.to_str().ok()).unwrap_or_default();
        store::Book::new(Some(s.clone()), w.board.clone()).event("remote", serde_json::json!({ "what": w.what, "sensor": w.sensor, "by": who }));
    }
    let l = serde_json::to_string(&Remote::RemoteDo { id, what: w.what, sensor: w.sensor }).expect("plain data");
    if b.down.send(l.into()).is_err() { return StatusCode::SERVICE_UNAVAILABLE.into_response(); }
    (StatusCode::ACCEPTED, Json(serde_json::json!({ "id": id }))).into_response()
}
fn may(s: Option<&State>, what: RemoteWhat) -> Result<(), StatusCode> {
    let Some(s) = s else { return Err(StatusCode::SERVICE_UNAVAILABLE) };
    if !s.remote.contains(&what) { return Err(StatusCode::FORBIDDEN); }
    if matches!(what, RemoteWhat::Release | RemoteWhat::Restart) && s.source != "sim" && !s.alerts.is_empty() { return Err(StatusCode::CONFLICT); }
    Ok(())
}
async fn live(Shared(app): S, ConnectInfo(from): ConnectInfo<SocketAddr>, h: HeaderMap, Query(q): Query<Which>, ws: WebSocketUpgrade) -> Response {
    if !app.person(from, &h) || !same(&h) || !app.names().iter().any(|n| n.0 == q.board) { return no(); }
    let b = app.board(&q.board);
    ws.on_upgrade(move |s| viewer(b, s))
}
async fn viewer(b: Arc<Board>, mut ws: WebSocket) {
    let mut feed = b.out.subscribe();
    let first: Vec<Arc<str>> = { let n = b.now.lock().unwrap(); std::iter::once(net(n.state.is_some(), n.rtt_ms).into()).chain(n.state.clone()).chain(n.programs.values().map(|p| p.1.clone())).chain(n.waves.iter().map(|w| w.1.clone())).collect() };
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
    let kind = match name.as_str() { "index.html" => "text/html; charset=utf-8", "page.js" | "map.js" | "monitor_web.js" => "text/javascript; charset=utf-8", "monitor_web_bg.wasm" => "application/wasm", _ => return StatusCode::NOT_FOUND.into_response() };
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
    for f in ["index.html", "page.js", "map.js", "monitor_web_bg.wasm"] { sum.update(std::fs::read(web.join(f)).unwrap_or_default()); }
    let page = sum.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
    let app = Arc::new(App { between: broadcast::channel(64).0, boards: Default::default(), store, page, devices: var("DEVICES").expect("DEVICES"), web, updates: var("UPDATES").map(Into::into), firmware: var("FIRMWARE").map(Into::into), front: var("FRONT").expect("FRONT").parse().expect("FRONT") });
    let r = Router::new().route("/ingest", get(ingest)).route("/live", get(live)).route("/api/boards", get(boards)).route("/api/history", get(history)).route("/api/firmware", get(firmware).post(choose)).route("/api/remote", axum::routing::post(remote))
        .route("/healthz", get(async |Shared(a): S| if a.store.as_ref().is_none_or(|s| s.up()) { (StatusCode::OK, "ok") } else { (StatusCode::SERVICE_UNAVAILABLE, "no database") }))
        .route("/", get(file)).route("/{name}", get(file)).with_state(app);
    let l = tokio::net::TcpListener::bind(var("BIND").expect("BIND")).await.expect("BIND");
    use axum::serve::ListenerExt;
    let l = l.tap_io(|t| { let _ = t.set_nodelay(true); });
    axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(async { let _ = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap().recv().await; std::process::exit(0) }).await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn an_alarm_is_not_silenced_from_afar() {
        let mut s = State { source: "live".into(), remote: vec![RemoteWhat::Pair, RemoteWhat::Release, RemoteWhat::Restart], ..Default::default() };
        assert_eq!([may(None, RemoteWhat::Pair), may(Some(&s), RemoteWhat::Release), may(Some(&s), RemoteWhat::Camera)], [Err(StatusCode::SERVICE_UNAVAILABLE), Ok(()), Err(StatusCode::FORBIDDEN)]);
        s.alerts.push(Default::default());
        assert_eq!([may(Some(&s), RemoteWhat::Pair), may(Some(&s), RemoteWhat::Release), may(Some(&s), RemoteWhat::Restart)], [Ok(()), Err(StatusCode::CONFLICT), Err(StatusCode::CONFLICT)]);
        s.source = "sim".into();
        assert_eq!(may(Some(&s), RemoteWhat::Restart), Ok(()));
    }
}
