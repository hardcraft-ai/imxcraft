// SPDX-License-Identifier: Apache-2.0
//! Wi-Fi state from the kernel, asked in a thread of its own: a radio that hangs must not hold up the alarm engine.
use hub_ipc::Wifi;
use std::{fs::read_to_string, sync::{Arc, Mutex}, time::{Duration, Instant}};

#[derive(Clone)]
pub struct Watch(Arc<Mutex<Option<(Instant, Option<Wifi>)>>>);
impl Watch {
    pub fn start() -> Watch {
        let w = Watch(Arc::new(Mutex::new(None))); let t = w.clone();
        std::thread::spawn(move || loop { let r = read(); *t.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), r)); std::thread::sleep(Duration::from_secs(2)); });
        w
    }
    pub fn now(&self) -> Option<Wifi> { self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(t, _)| t.elapsed().as_secs() < 10)?.1.clone() }
}

fn read() -> Option<Wifi> {
    let i = std::fs::read_dir("/sys/class/net").ok()?.flatten().find(|d| d.path().join("phy80211").exists())?;
    let up = read_to_string(i.path().join("operstate")).is_ok_and(|s| s.trim() == "up");
    Some(Wifi { connected: up, dbm: if up { level(&read_to_string("/proc/net/wireless").ok()?, i.file_name().to_str()?) } else { None } })
}

/// `wlan0: 0000   52.  -58.  -256  ...`: status, link, level in dBm.
fn level(table: &str, name: &str) -> Option<i32> {
    let l = table.lines().find_map(|l| l.trim().strip_prefix(name)?.strip_prefix(':'))?;
    l.split_whitespace().nth(2)?.trim_end_matches('.').parse().ok().filter(|v| (-120..0).contains(v))
}

#[cfg(test)]
mod tests {
    #[test] fn level_comes_from_the_right_line() {
        let t = "Inter-| sta-|   Quality        |\n face | tus | link level noise |\n wlan0: 0000   52.  -58.  -256        0      0\n wlan1: 0000    0.  -256.  -256       0      0\n";
        assert_eq!([super::level(t, "wlan0"), super::level(t, "wlan1"), super::level(t, "wlan"), super::level("", "wlan0")], [Some(-58), None, None, None]);
    }
}
