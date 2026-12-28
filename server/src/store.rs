// SPDX-License-Identifier: Apache-2.0
//! Measurements into PostgreSQL with TimescaleDB, in batches of a second.
//!
//! `value`: every value once a second, with its status; how the board itself is doing (battery, Wi-Fi, sensor's radio) under
//! names of its own. `wave`: about a second of samples a row, from real sensors only: the simulator's can be computed again.
//! `event`: connections, alarms, changes of source. Every row tells whether it was simulated.
//! `tag`: which sensor an NFC tag stands for. `tag` is a digest and `sealed` the label, both made with a key that only the hubs have.
//! `firmware`: which program each sensor and radio board has run and when, one row for each change and each try; `firmware_now` is the
//! last that each of them ran.
use hub_ipc::{Firmware, FirmwarePhase, FromHub, State};
use serde_json::{Value as Json, json};
use std::{collections::{HashMap, VecDeque}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, time::Duration};
use tokio_postgres::{Client, Config};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS value (at timestamptz NOT NULL, board text NOT NULL, name text NOT NULL, value real, status text NOT NULL, source text NOT NULL);
CREATE TABLE IF NOT EXISTS wave (at timestamptz NOT NULL, board text NOT NULL, kind text NOT NULL, period_us int NOT NULL, samples smallint[] NOT NULL, source text NOT NULL);
CREATE TABLE IF NOT EXISTS tag (tag text PRIMARY KEY, sensor text NOT NULL, sealed text NOT NULL, board text NOT NULL, at timestamptz NOT NULL);
CREATE TABLE IF NOT EXISTS event (at timestamptz NOT NULL, board text NOT NULL, kind text NOT NULL, detail jsonb NOT NULL);
CREATE TABLE IF NOT EXISTS firmware (at timestamptz NOT NULL, board text NOT NULL, sensor text NOT NULL, target text NOT NULL, version text NOT NULL, what text NOT NULL, tried text);
CREATE INDEX IF NOT EXISTS firmware_sensor ON firmware (sensor, at DESC);
CREATE OR REPLACE VIEW firmware_now AS SELECT DISTINCT ON (sensor) sensor, target, version, board, at AS since, what FROM firmware ORDER BY sensor, at DESC;
SELECT create_hypertable('value', by_range('at', INTERVAL '7 days'), if_not_exists => TRUE);
SELECT create_hypertable('wave', by_range('at', INTERVAL '1 day'), if_not_exists => TRUE);
CREATE INDEX IF NOT EXISTS value_board ON value (board, name, at DESC);
CREATE INDEX IF NOT EXISTS wave_board ON wave (board, kind, at DESC);
CREATE INDEX IF NOT EXISTS event_board ON event (board, at DESC);
ALTER TABLE value SET (timescaledb.compress, timescaledb.compress_segmentby = 'board, name', timescaledb.compress_orderby = 'at');
ALTER TABLE wave SET (timescaledb.compress, timescaledb.compress_segmentby = 'board, kind', timescaledb.compress_orderby = 'at');
SELECT add_compression_policy('value', INTERVAL '14 days', if_not_exists => TRUE);
SELECT add_compression_policy('wave', INTERVAL '2 days', if_not_exists => TRUE);";

pub enum Row {
    Value { at: i64, board: Arc<str>, name: String, value: Option<f32>, status: String, source: String },
    Wave { at: i64, board: Arc<str>, kind: String, period_us: i32, samples: Vec<i16>, source: String },
    Event { at: i64, board: Arc<str>, kind: String, detail: Json },
    Firmware { at: i64, board: Arc<str>, sensor: String, target: String, version: String, what: &'static str, tried: Option<String> },
}
#[derive(Clone)]
pub struct Store { queue: Arc<Mutex<VecDeque<Row>>>, reader: Arc<tokio::sync::RwLock<Option<Arc<Client>>>>, up: Arc<AtomicBool> }

/// Rows kept while the database is away, some ten minutes of one board with a sensor; after that the oldest go.
const WAITING: usize = 20_000;

async fn connect(pg: &str, tls: &tokio_postgres_rustls::MakeRustlsConnect) -> Result<Client, tokio_postgres::Error> {
    let mut c: Config = pg.parse()?;
    c.connect_timeout(Duration::from_secs(5)).keepalives_idle(Duration::from_secs(20)).application_name("hub-server");
    let (client, connection) = c.connect(tls.clone()).await?;
    tokio::spawn(async move { if let Err(e) = connection.await { eprintln!("database: {e}"); } });
    Ok(client)
}

impl Store {
    pub async fn start(pg: String, ca: &str) -> Store {
        let mut roots = rustls::RootCertStore::empty();
        use rustls::pki_types::{CertificateDer, pem::PemObject};
        for c in CertificateDer::pem_file_iter(ca).expect("PG_CA") { roots.add(c.expect("PG_CA")).expect("PG_CA"); }
        #[allow(deprecated)] // no post-quantum key exchange: the database is in our own network
        let config = rustls::ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into()).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
        let s = Store { queue: Default::default(), reader: Default::default(), up: Default::default() };
        tokio::spawn(s.clone().write(pg, tokio_postgres_rustls::MakeRustlsConnect::new(config)));
        s
    }
    pub fn up(&self) -> bool { self.up.load(Relaxed) }
    fn put(&self, r: Row) { let mut q = self.queue.lock().unwrap(); if q.len() >= WAITING { q.pop_front(); } q.push_back(r); }

    async fn write(self, pg: String, tls: tokio_postgres_rustls::MakeRustlsConnect) {
        loop {
            match async { let c = connect(&pg, &tls).await?; c.batch_execute(SCHEMA).await?; let r = connect(&pg, &tls).await?; Ok::<_, tokio_postgres::Error>((c, r)) }.await {
                Ok((c, r)) => {
                    *self.reader.write().await = Some(Arc::new(r)); self.up.store(true, Relaxed); eprintln!("database: connected");
                    loop {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let rows: Vec<Row> = { let mut q = self.queue.lock().unwrap(); let n = q.len().min(2_000); q.drain(..n).collect() };
                        if let Err(e) = insert(&c, &rows).await {
                            eprintln!("database: {e:?}");
                            // one transaction: none of them went in
                            if c.is_closed() { let mut q = self.queue.lock().unwrap(); for r in rows.into_iter().rev() { q.push_front(r); } }
                            break;
                        }
                    }
                    self.up.store(false, Relaxed);
                }
                Err(e) => eprintln!("database: {e:?}"),
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    /// The newest tie counts; a board whose clock is ahead does not get past now.
    pub async fn tie(&self, board: &str, tag: &str, sensor: &str, at_ms: u64, sealed: &str) -> Result<(), String> {
        let c = self.reader.read().await.clone().ok_or("not connected")?;
        c.execute("INSERT INTO tag VALUES ($1, $2, $3, $4, least(to_timestamp($5::float8 / 1000), now()))
                   ON CONFLICT (tag) DO UPDATE SET sensor = excluded.sensor, sealed = excluded.sealed, board = excluded.board, at = excluded.at WHERE excluded.at >= tag.at",
            &[&tag, &sensor, &sealed, &board, &(at_ms as f64)]).await.map(|_| ()).map_err(|e| format!("{e:?}"))
    }
    pub async fn tied(&self, tag: &str) -> Result<Option<String>, String> {
        let c = self.reader.read().await.clone().ok_or("not connected")?;
        Ok(c.query_opt("SELECT sealed FROM tag WHERE tag = $1", &[&tag]).await.map_err(|e| format!("{e:?}"))?.map(|r| r.get(0)))
    }

    /// At most 300 steps of each value, and the last events.
    pub async fn history(&self, board: &str, hours: f64) -> Result<Json, String> {
        let c = self.reader.read().await.clone().ok_or("not connected")?;
        let step = (hours * 3_600.0 / 300.0).max(1.0);
        let e = |e: tokio_postgres::Error| format!("{e:?}");
        let sql = "SELECT name, extract(epoch FROM time_bucket(make_interval(secs => $3), at))::float8 AS t, min(value), avg(value)::real, max(value), bool_or(source = 'sim')
                   FROM value WHERE board = $1 AND at > now() - make_interval(secs => $2) AND value IS NOT NULL GROUP BY name, t ORDER BY name, t";
        let mut names: HashMap<String, Vec<Json>> = HashMap::new();
        for r in c.query(sql, &[&board, &(hours * 3_600.0), &step]).await.map_err(e)? {
            names.entry(r.get(0)).or_default().push(json!([r.get::<_, f64>(1), r.get::<_, f32>(2), r.get::<_, f32>(3), r.get::<_, f32>(4), r.get::<_, bool>(5)]));
        }
        let events: Vec<Json> = c.query("SELECT extract(epoch FROM at)::float8, kind, detail FROM event WHERE board = $1 AND at > now() - make_interval(secs => $2) ORDER BY at DESC LIMIT 50", &[&board, &(hours * 3_600.0)]).await.map_err(e)?
            .iter().map(|r| json!({ "at": r.get::<_, f64>(0), "kind": r.get::<_, String>(1), "detail": r.get::<_, Json>(2) })).collect();
        Ok(json!({ "step_s": step, "values": names, "events": events }))
    }
}
async fn insert(c: &Client, rows: &[Row]) -> Result<(), tokio_postgres::Error> {
    if rows.is_empty() { return Ok(()); }
    c.batch_execute("BEGIN").await?;
    let t = "to_timestamp($1::float8 / 1000)";
    let v = c.prepare(&format!("INSERT INTO value VALUES ({t}, $2, $3, $4, $5, $6)")).await?;
    let w = c.prepare(&format!("INSERT INTO wave VALUES ({t}, $2, $3, $4, $5, $6)")).await?;
    let e = c.prepare(&format!("INSERT INTO event VALUES ({t}, $2, $3, $4)")).await?;
    let f = c.prepare(&format!("INSERT INTO firmware VALUES ({t}, $2, $3, $4, $5, $6, $7)")).await?;
    // sent one behind another without waiting for the answers in between
    let r = futures_util::future::try_join_all(rows.iter().map(|r| async { match r {
        Row::Value { at, board, name, value, status, source } => c.execute(&v, &[&(*at as f64), &&**board, name, value, status, source]).await,
        Row::Wave { at, board, kind, period_us, samples, source } => c.execute(&w, &[&(*at as f64), &&**board, kind, period_us, samples, source]).await,
        Row::Event { at, board, kind, detail } => c.execute(&e, &[&(*at as f64), &&**board, kind, detail]).await,
        Row::Firmware { at, board, sensor, target, version, what, tried } => c.execute(&f, &[&(*at as f64), &&**board, sensor, target, version, what, tried]).await,
    } })).await;
    match r { Ok(_) => c.batch_execute("COMMIT").await, Err(e) => { let _ = c.batch_execute("ROLLBACK").await; Err(e) } }
}

struct Piece { at_ms: u64, period_us: u32, seq: u32, samples: Vec<i16> }
/// What a sensor nearby tells of itself: now, since when (the hub's clock), and what was last kept of it.
type Mine = (hub_ipc::Usage, Option<String>);
struct Told { now: Mine, since: u64, kept: Option<Mine> }
/// What one connection of a board has told, turned into rows.
pub struct Book { store: Option<Store>, board: Arc<str>, offset: Option<i64>, second: u64, source: String, alerts: HashMap<u16, hub_ipc::Alert>, sensors: HashMap<String, &'static str>, around: HashMap<String, Told>, rtt: Option<f32>, pieces: HashMap<String, Piece> }
impl Book {
    pub fn new(store: Option<Store>, board: String) -> Book { Book { store, board: board.into(), offset: None, second: u64::MAX, source: String::new(), alerts: HashMap::new(), sensors: HashMap::new(), around: HashMap::new(), rtt: None, pieces: HashMap::new() } }
    fn put(&self, r: Row) { if let Some(s) = &self.store { s.put(r); } }
    pub fn event(&self, kind: &str, detail: Json) { self.put(Row::Event { at: crate::wall_ms(), board: self.board.clone(), kind: kind.into(), detail }); }
    /// `before`: what was known of the same sensor. A row for a version that is new here, and for a try that did not come off.
    pub fn program(&self, before: Option<Firmware>, now: Firmware) {
        let Firmware::FirmwareIs { sensor, target, version, phase, next, .. } = now else { return };
        let (old, was) = match before { Some(Firmware::FirmwareIs { version, phase, next, .. }) => (Some((version, next)), Some(phase)), _ => (None, None) };
        let (what, tried) = match phase {
            FirmwarePhase::Runs if old.as_ref().is_some_and(|o| o.0 == version) => return,
            FirmwarePhase::Runs if was == Some(FirmwarePhase::Starting) => ("changed", None),
            FirmwarePhase::Runs => ("seen", None),
            FirmwarePhase::Back => ("went back", next.or(old.and_then(|o| o.1))), FirmwarePhase::Failed => ("not changed", next),
            _ => return,
        };
        if what != "seen" { self.event("firmware", json!({ "sensor": sensor, "target": target, "version": version, "what": what, "tried": tried })); }
        self.put(Row::Firmware { at: crate::wall_ms(), board: self.board.clone(), sensor, target, version, what, tried });
    }
    pub fn rtt(&mut self, ms: f32) { self.rtt = Some(ms); }
    /// Our clock at a moment of the hub's.
    fn wall(&self, hub_ms: u64) -> i64 { hub_ms as i64 + self.offset.unwrap_or_default() }
    pub fn take(&mut self, m: FromHub) {
        match m {
            FromHub::State(s) => self.state(s),
            FromHub::Past { name, at_ms, value, status } if self.source == "live" => self.put(Row::Value { at: self.wall(at_ms), board: self.board.clone(), name, value, status, source: self.source.clone() }),
            FromHub::Wave { kind, start_ms, period_us, seq, samples } if self.source == "live" => {
                let new = samples.iter().map(|v| *v as i16);
                if let Some(p) = self.pieces.get_mut(&kind) && p.seq.wrapping_add(1) == seq && p.period_us == period_us {
                    p.seq = seq; p.samples.extend(new);
                    if p.samples.len() as u64 * period_us as u64 >= 1_000_000 { self.close(&kind); }
                } else { self.close(&kind); self.pieces.insert(kind, Piece { at_ms: start_ms, period_us, seq, samples: new.collect() }); }
            }
            _ => {}
        }
    }
    fn close(&mut self, kind: &str) {
        if let Some(p) = self.pieces.remove(kind) { self.put(Row::Wave { at: self.wall(p.at_ms), board: self.board.clone(), kind: kind.into(), period_us: p.period_us as i32, samples: p.samples, source: self.source.clone() }); }
    }
    fn state(&mut self, s: State) {
        // the message that came fastest tells best how the clocks differ; a restarted hub starts from zero
        let ahead = crate::wall_ms() - s.now_ms as i64;
        self.offset = Some(match self.offset { Some(o) if (ahead - o).abs() < 5_000 => o.min(ahead), _ => ahead });
        if s.source != self.source {
            for k in self.pieces.keys().cloned().collect::<Vec<_>>() { self.close(&k); }
            self.source = s.source.clone(); self.sensors.clear();
            self.event("source", json!({ "source": s.source, "version": s.source_version }));
        }
        let at = self.wall(s.now_ms);
        for x in &s.sensors {
            let how = if x.given_up { "given up" } else if x.link { "up" } else { "down" };
            if self.sensors.insert(x.id.clone(), how) != Some(how) { self.event("sensor", json!({ "id": x.id, "link": how })); }
        }
        // what the sensors around tell, also those that are not here: whose each is, and when one was lost.
        // Only what has stayed for three seconds is kept: a start or a move passes through states nobody asks about
        for x in s.around.iter().filter(|x| x.sensor && x.heard_s < 5) {
            let Some(usage) = x.usage else { continue };
            let now = (usage, x.hub.clone());
            if self.around.len() > 200 { self.around.clear(); }
            let t = self.around.entry(x.id.clone()).or_insert_with(|| Told { now: now.clone(), since: s.now_ms, kept: None });
            if t.now != now { t.now = now.clone(); t.since = s.now_ms; }
            if t.kept.as_ref() != Some(&now) && s.now_ms.saturating_sub(t.since) >= 3_000 { t.kept = Some(now); self.event("around", json!({ "id": x.id, "usage": usage, "hub": x.hub_name.as_ref().or(x.hub.as_ref()), "since_s": x.since_s, "dbm": x.dbm })); }
        }
        let mut gone = std::mem::take(&mut self.alerts);
        for a in &s.alerts {
            if gone.remove(&a.id).is_none_or(|o| o.phase != a.phase) { self.event("alarm", json!({ "id": a.id, "text": a.text, "priority": a.priority, "phase": a.phase, "source": s.source })); }
            self.alerts.insert(a.id, a.clone());
        }
        for a in gone.into_values() { self.event("alarm", json!({ "id": a.id, "text": a.text, "phase": "ended", "source": s.source })); }
        if s.now_ms / 1_000 == self.second { return; }
        self.second = s.now_ms / 1_000;
        let put = |name: &str, value: Option<f32>, status: &str, source: &str| self.put(Row::Value { at, board: self.board.clone(), name: name.into(), value, status: status.into(), source: source.into() });
        for v in s.values.iter().filter(|v| v.status != "not_measured") { put(&v.name, v.value, &v.status, &s.source); }
        // how the board is doing changes slowly
        if self.second % 5 != 0 { return; }
        if let Some(b) = &s.battery { put("BATTERY", Some(b.percent as f32), if b.charging { "charging" } else { "valid" }, "board"); }
        if let Some(w) = &s.wifi { put("WIFI", w.dbm.map(|d| d as f32), if w.connected { "valid" } else { "off" }, "board"); }
        for x in &s.sensors {
            put(&format!("BT {}", x.id), x.dbm.map(|d| d as f32), if x.link { "valid" } else { "off" }, "board");
            if x.link { put(&format!("BT_LOSS {}", x.id), Some(100.0 * x.lost as f32 / x.sent.max(1) as f32), "valid", "board"); }
        }
        for (n, v) in s.board.iter().filter(|(n, v)| v.is_finite() && n.len() <= 40).take(60) { put(n, Some(*v), "valid", "board"); }
        for x in s.around.iter().filter(|x| x.heard_s < 5) { put(&format!("ADV {}", x.id), Some(x.dbm as f32), "valid", "board"); }
        if let Some(r) = self.rtt { put("RTT", Some(r), "valid", "board"); }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn book() -> (Store, Book) { let s = Store { queue: Default::default(), reader: Default::default(), up: Default::default() }; (s.clone(), Book::new(Some(s), "b".into())) }
    fn state(now: u64, source: &str) -> FromHub {
        serde_json::from_str(&format!(r#"{{"t":"state","now_ms":{now},"mono_ms":5,"source":"{source}","source_version":"x","hub_version":"x","scenario":null,"link":true,"values":[{{"name":"LUX","unit":"lx","mdc":null,"status":"valid","value":268.0,"age_ms":null,"low":null,"high":null}},{{"name":"AIR","unit":"Cel","mdc":null,"status":"not_measured","value":null,"age_ms":null,"low":null,"high":null}}],"alerts":[],"sound":null,"lamp":null,"lamp_flashing":false,"audio_pause_left_s":null,"battery":{{"percent":80,"charging":false}}}}"#)).unwrap()
    }
    fn wave(seq: u32) -> FromHub { FromHub::Wave { kind: "light".into(), start_ms: 10_000 + seq as u64 * 100, period_us: 20_000, seq, samples: vec![500; 5] } }
    fn rows(s: &Store) -> Vec<Row> { s.queue.lock().unwrap().drain(..).collect() }
    #[test] fn a_value_is_kept_once_a_second_with_where_it_came_from() {
        let (s, mut b) = book();
        for i in 0..20 { b.take(state(10_000 + i * 100, "sim")); }
        let r = rows(&s);
        let lux = r.iter().filter(|r| matches!(r, Row::Value { name, source, .. } if name == "LUX" && source == "sim")).count();
        let battery = r.iter().filter(|r| matches!(r, Row::Value { name, source, .. } if name == "BATTERY" && source == "board")).count();
        assert_eq!((lux, battery, r.iter().any(|r| matches!(r, Row::Value { name, .. } if name == "AIR"))), (2, 1, false));
    }
    #[test] fn whose_a_sensor_is_is_kept_when_it_has_settled() {
        let (st, mut b) = book();
        let mut at = |ms: u64, usage: &str, hub: &str| {
            let FromHub::State(mut s) = state(ms, "live") else { panic!() };
            s.around = serde_json::from_str(&format!(r#"[{{"sensor":true,"id":"A1","name":"","dbm":-50,"distance":"near","heard_s":0,"mine":false,"usage":"{usage}","hub":{hub}}}]"#)).unwrap();
            b.take(FromHub::State(s));
            rows(&st).into_iter().filter_map(|r| match r { Row::Event { kind, detail, .. } if kind == "around" => Some(detail["usage"].as_str().unwrap().to_string()), _ => None }).collect::<Vec<_>>()
        };
        assert!(at(10_000, "free", "null").is_empty() && at(11_000, "in_use", "null").is_empty() && at(12_000, "in_use", r#""AB""#).is_empty() && at(14_900, "in_use", r#""AB""#).is_empty());
        assert_eq!((at(15_000, "in_use", r#""AB""#), at(16_000, "in_use", r#""AB""#), at(17_000, "lost", r#""AB""#), at(20_000, "lost", r#""AB""#)), (vec!["in_use".into()], vec![], vec![], vec!["lost".to_string()]));
    }
    #[test] fn a_late_value_is_kept_at_its_own_time() {
        let (s, mut b) = book();
        let late = || FromHub::Past { name: "LUX".into(), at_ms: 8_500, value: Some(1.0), status: "valid".into() };
        b.take(state(10_000, "sim")); b.take(late()); assert!(!rows(&s).iter().any(|r| matches!(r, Row::Value { value: Some(1.0), .. })));
        b.take(state(10_000, "live")); let now = b.wall(10_000); rows(&s);
        b.take(late());
        assert!(matches!(rows(&s)[..], [Row::Value { at, .. }] if at == now - 1_500));
    }
    #[test] fn waves_only_from_a_sensor_and_a_gap_starts_a_new_row() {
        let (s, mut b) = book();
        b.take(state(10_000, "sim")); for i in 0..30 { b.take(wave(i)); } rows(&s);
        b.take(state(12_000, "live")); for i in (0..15).chain(17..20) { b.take(wave(i)); }
        drop(b);
        let n: Vec<usize> = rows(&s).iter().filter_map(|r| if let Row::Wave { samples, .. } = r { Some(samples.len()) } else { None }).collect();
        assert_eq!(n, [50, 25, 15]);
    }
    #[test] fn each_change_of_a_program_is_a_row_and_nothing_else_is() {
        let (s, b) = book();
        let is = |v: &str, phase, next: Option<&str>| Firmware::FirmwareIs { sensor: "S".into(), target: "board".into(), version: v.into(), phase, next: next.map(Into::into), percent: 0 };
        use FirmwarePhase::*;
        let all = [is("1.0", Runs, None), is("1.0", Runs, None), is("1.0", Fetching, Some("1.1")), is("1.0", Sending, Some("1.1")), is("1.0", Starting, Some("1.1")), is("1.1", Runs, None),
            is("1.1", Starting, Some("1.2")), is("1.1", Starting, Some("1.1")), is("1.1", Back, Some("1.2")), is("1.1", Failed, Some("9"))];
        let mut before = None;
        for m in all { b.program(before.replace(m.clone()), m); }
        let r: Vec<_> = rows(&s).into_iter().filter_map(|r| if let Row::Firmware { version, what, tried, .. } = r { Some((version, what, tried)) } else { None }).collect();
        let t = |v: &str, w, x: Option<&str>| (v.to_string(), w, x.map(str::to_string));
        assert_eq!(r, [t("1.0", "seen", None), t("1.1", "changed", None), t("1.1", "went back", Some("1.2")), t("1.1", "not changed", Some("9"))]);
    }
    #[test] fn the_oldest_go_when_the_database_stays_away() {
        let (s, b) = book();
        for _ in 0..WAITING + 5 { b.event("x", json!({})); }
        assert_eq!(s.queue.lock().unwrap().len(), WAITING);
    }
}
impl Drop for Book { fn drop(&mut self) { for k in self.pieces.keys().cloned().collect::<Vec<_>>() { self.close(&k); } } }
