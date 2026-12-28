// SPDX-License-Identifier: Apache-2.0
//! hubctl state | scenario ID | ack ID | watch SECONDS – talks to hubd with an agent's rights: an alarm is not acknowledged from here.
use hub_ipc::{FromHub, State, ToHub};
use std::{io::{self, BufRead, BufReader, Write}, os::unix::net::UnixStream, path::Path, time::{Duration, Instant}};

fn or(o: Option<impl ToString>) -> String { o.map_or("None".into(), |v| v.to_string()) }
/// The alarms as they stand, without the values: what `watch` looks for changes in.
fn alarms(s: &State) -> String {
    let all: Vec<String> = s.alerts.iter().map(|a| format!("({}, '{}', '{}')", a.id, a.priority, a.phase)).collect();
    format!("alerts=[{}] sound={}", all.join(", "), or(s.sound.as_ref()))
}
fn line(s: &State) -> String {
    let values: Vec<String> = s.values.iter().map(|v| format!("{}={}/{}", v.name, or(v.value), v.status)).collect();
    format!("{} link={} {} {} lamp={} pause={}", or(s.scenario.as_ref()), s.link, values.join(" "), alarms(s), or(s.lamp.as_ref()), or(s.audio_pause_left_s))
}
fn usage() -> ! { eprintln!("hubctl state | scenario ID | ack ID | watch SECONDS"); std::process::exit(2) }
fn main() -> io::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (ask, watch) = match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["state"] => (None, None),
        ["scenario", id] => (Some(ToHub::Scenario { id: id.into() }), None),
        ["ack", id] => (Some(ToHub::Acknowledge { id: id.parse().unwrap_or_else(|_| usage()) }), None),
        ["watch", s] => (None, Some(s.parse().ok().and_then(|s| Duration::try_from_secs_f64(s).ok()).unwrap_or_else(|| usage()))),
        _ => usage(),
    };
    let mut hub = UnixStream::connect(Path::new(hub_ipc::DIR).join("agent.sock"))?;
    if let Some(m) = ask { hub.write_all(format!("{}\n", serde_json::to_string(&m)?).as_bytes())?; }
    let (start, time) = (Instant::now(), watch.unwrap_or(Duration::from_millis(300)));
    let (mut last, mut old) = (None, None);
    for l in BufReader::new(hub).lines() {
        match serde_json::from_str(&l?) {
            Ok(FromHub::Refused { why }) => println!("refused: {why}"),
            Ok(FromHub::State(s)) => {
                let key = (s.scenario.clone(), alarms(&s));
                if watch.is_some() && old.as_ref() != Some(&key) { println!("{:.1} {}", s.now_ms as f64 / 1000.0, line(&s)); old = Some(key); }
                last = Some(s);
            }
            _ => {}
        }
        if start.elapsed() >= time { break; }
    }
    if watch.is_none() { match last { Some(s) => println!("{}", line(&s)), None => { eprintln!("hubd tells nothing"); std::process::exit(1) } } }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hub_ipc::{Alert, Value};
    #[test] fn one_line_tells_all() {
        let s = State { scenario: Some("stable".into()), link: true, sound: Some("low".into()), values: vec![Value { name: "AIR".into(), value: Some(21.5), status: "valid".into(), ..Default::default() }, Value { name: "CO2".into(), status: "stale".into(), ..Default::default() }],
            alerts: vec![Alert { id: 2, priority: "high".into(), phase: "active".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(line(&s), "stable link=true AIR=21.5/valid CO2=None/stale alerts=[(2, 'high', 'active')] sound=low lamp=None pause=None");
    }
}
