// SPDX-License-Identifier: Apache-2.0
//! Files from the server that `hub-link` talks to, with the same address and token.
use std::{io::{self, Write}, process::{Command, Stdio}};

pub const SETTINGS: &str = "/etc/default/hub-link";
/// `IMX_URL=wss://host/ingest` and `IMX_TOKEN=…` of the settings file.
pub fn settings(text: &str) -> Option<(String, String)> {
    let get = |n: &str| text.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix('=').map(|v| v.trim().trim_matches('"').to_string())).filter(|v| !v.is_empty());
    let url = get("IMX_URL")?;
    Some((url.replacen("wss://", "https://", 1).replacen("ws://", "http://", 1), get("IMX_TOKEN")?))
}
/// curl knows TLS, slow networks and time limits. The token goes through its standard input, not on the command line that anybody can read.
pub fn get(url: &str, token: &str) -> io::Result<Vec<u8>> {
    let mut c = Command::new("curl").args(["-sS", "--fail", "--max-time", "60", "--connect-timeout", "10", "--max-filesize", "1000000", "-K", "-", url]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    c.stdin.take().expect("piped").write_all(format!("header = \"Authorization: Bearer {token}\"\n").as_bytes())?;
    let o = c.wait_with_output()?;
    if o.status.success() { Ok(o.stdout) } else { Err(io::Error::other(String::from_utf8_lossy(&o.stderr).trim().to_string())) }
}
