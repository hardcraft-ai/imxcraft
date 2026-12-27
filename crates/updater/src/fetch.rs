// SPDX-License-Identifier: Apache-2.0
//! Packages from the server that `hub-link` talks to, with the same token. The board asks, in pieces; a piece is not begun while a sensor
//! is paired, for Bluetooth and Wi-Fi share one radio: until then only the first piece is known, which has the signed manifest.
//! What came is kept over a cut and gone on with.
use crate::package::{self, Manifest};
use std::{fs, io::{self, Write}, process::{Command, Stdio}, sync::mpsc, time::{Duration, Instant}};

const SETTINGS: &str = "/etc/default/hub-link";
const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(15 * 60);
const AFTER_TROUBLE: Duration = Duration::from_secs(60);

pub struct Net { url: String, token: String, next: Instant, work: Option<mpsc::Receiver<io::Result<Vec<u8>>>>, have: Vec<u8>, manifest: Option<Manifest>, whole: bool }
/// `IMX_URL=wss://host/ingest` and `IMX_TOKEN=…` of the settings file.
fn settings(text: &str) -> Option<(String, String)> {
    let get = |n: &str| text.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix('=').map(|v| v.trim().trim_matches('"').to_string())).filter(|v| !v.is_empty());
    let url = get("IMX_URL")?;
    Some((url.replacen("wss://", "https://", 1).replacen("ws://", "http://", 1), get("IMX_TOKEN")?))
}
/// curl knows TLS, slow networks and time limits. The token goes through its standard input, not on the command line that anybody can read.
fn get(url: &str, token: &str) -> io::Result<Vec<u8>> {
    let mut c = Command::new("curl").args(["-sS", "--fail", "--max-time", "60", "--connect-timeout", "10", "--max-filesize", "1000000", "-K", "-", url]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    c.stdin.take().expect("piped").write_all(format!("header = \"Authorization: Bearer {token}\"\n").as_bytes())?;
    let o = c.wait_with_output()?;
    if o.status.success() { Ok(o.stdout) } else { Err(io::Error::other(String::from_utf8_lossy(&o.stderr).trim().to_string())) }
}
impl Net {
    pub fn new(product: &str) -> Option<Net> {
        let (url, token) = settings(&fs::read_to_string(SETTINGS).ok()?)?;
        Some(Net { url: format!("{url}?update={product}"), token, next: Instant::now() + FIRST, work: None, have: vec![], manifest: None, whole: false })
    }
    pub fn waits(&self) -> Option<&Manifest> { self.manifest.as_ref().filter(|_| !self.whole) }
    fn begin(&mut self) {
        let (tell, work) = mpsc::channel(); let (url, token) = (format!("{}&from={}", self.url, self.have.len()), self.token.clone());
        std::thread::spawn(move || { let _ = tell.send(get(&url, &token)); });
        self.work = Some(work);
    }
    fn drop_it(&mut self, wait: Duration) { self.have.clear(); self.manifest = None; self.whole = false; self.next = Instant::now() + wait; }
    /// Called all the time; never waits.
    pub fn step(&mut self, free: bool, wanted: impl Fn(&Manifest) -> bool, public: &[u8], inbox: &str) {
        if let Some(w) = &self.work {
            let r = match w.try_recv() { Ok(r) => r, Err(mpsc::TryRecvError::Empty) => return, Err(_) => Err(io::Error::other("fetching stopped")) };
            self.work = None;
            match r {
                // no such package, or no network: later again, and what has come is kept
                Err(e) => { if !e.to_string().contains("404") { eprintln!("update server: {e}"); } self.next = Instant::now() + if self.manifest.is_some() { AFTER_TROUBLE } else { EVERY }; }
                Ok(b) if b.is_empty() && self.manifest.is_some() => match self.keep(inbox) { Ok(()) => { self.have = vec![]; self.whole = true; self.next = Instant::now() + EVERY; } Err(e) => { eprintln!("inbox: {e}"); self.drop_it(EVERY); } },
                Ok(b) => {
                    self.have.extend(b);
                    if self.manifest.is_none() { match package::open(&mut self.have.as_slice(), public) {
                        Ok(m) if wanted(&m) => { eprintln!("{} ({}) is on the server", m.version, m.number); self.manifest = Some(m); }
                        Ok(_) => self.drop_it(EVERY),
                        Err(e) => { eprintln!("the server's package: {e}"); self.drop_it(EVERY); }
                    } }
                }
            }
            return;
        }
        if Instant::now() < self.next { return; }
        if self.whole { self.drop_it(Duration::ZERO); }
        // the start of a package may have become another one's meanwhile; the signature and the sums tell
        if self.manifest.is_none() || free { self.begin(); }
    }
    fn keep(&self, inbox: &str) -> io::Result<()> {
        let part = format!("{inbox}/.net"); let mut f = fs::File::create(&part)?; f.write_all(&self.have)?; f.sync_all()?;
        fs::rename(part, format!("{inbox}/net.imxup"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn the_address_and_the_token_come_from_the_links_settings() {
        assert_eq!(settings("# x\nIMX_URL=wss://example.org/ingest\nIMX_TOKEN=abc\n"), Some(("https://example.org/ingest".into(), "abc".into())));
        assert_eq!(settings("IMX_URL=wss://example.org/ingest\n"), None);
    }
    #[test] fn nothing_but_the_first_piece_is_fetched_while_a_sensor_is_paired() {
        use std::{io::{BufRead, BufReader}, net::TcpListener, sync::{Arc, Mutex}};
        let (secret, public) = package::keys().unwrap();
        let d = std::env::temp_dir().join(format!("imxnet-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap();
        // does not get smaller when packed: several pieces
        let mut x = 1u32; fs::write(d.join("hubd"), (0..300_000).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect::<Vec<_>>()).unwrap();
        let mut b = vec![]; package::pack(&mut b, &secret, Manifest { product: "board".into(), number: 5, version: "5".into(), notes: Default::default(), files: vec![] }, &[("bin/hubd".into(), &d.join("hubd"))]).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap(); let at = l.local_addr().unwrap();
        let (asked, all) = (Arc::new(Mutex::new(vec![])), b.clone()); let log = asked.clone();
        std::thread::spawn(move || for c in l.incoming() {
            let mut c = c.unwrap(); let mut first = String::new(); let mut r = BufReader::new(c.try_clone().unwrap()); r.read_line(&mut first).unwrap();
            let mut token = false; loop { let mut l = String::new(); r.read_line(&mut l).unwrap(); token |= l.trim() == "Authorization: Bearer secret"; if l.trim().is_empty() { break; } }
            let from: usize = first.split("from=").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap(); log.lock().unwrap().push(from); assert!(token);
            let p = &all[from.min(all.len())..(from + 100_000).min(all.len())];
            write!(c, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", p.len()).unwrap(); c.write_all(p).unwrap();
        });
        let mut n = Net { url: format!("http://{at}/ingest?update=board"), token: "secret".into(), next: Instant::now(), work: None, have: vec![], manifest: None, whole: false };
        let inbox = d.to_str().unwrap().to_string();
        let go = |n: &mut Net, free, ms| { let t = Instant::now(); while t.elapsed() < Duration::from_millis(ms) && !n.whole { n.step(free, |m| m.number == 5, &public, &inbox); std::thread::sleep(Duration::from_millis(5)); } };
        go(&mut n, false, 700);
        assert_eq!((asked.lock().unwrap().as_slice(), n.waits().unwrap().number), ([0].as_slice(), 5));
        go(&mut n, true, 10_000);
        assert!(n.whole && n.waits().is_none()); assert_eq!(fs::read(d.join("net.imxup")).unwrap(), b);
        let _ = fs::remove_dir_all(d);
    }
}
