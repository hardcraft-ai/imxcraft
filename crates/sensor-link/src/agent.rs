// SPDX-License-Identifier: Apache-2.0
//! BlueZ asks a person before it finishes a pairing without a number to compare. The person has already answered by
//! showing the label, so this says yes for the label's address and no for every other one. Who the sensor really is
//! shows afterwards, from the label's key.
use std::sync::{Arc, Mutex};
use zbus::{blocking::{Connection, connection}, fdo, interface, zvariant::OwnedObjectPath};

/// The addresses whose labels have been shown, as BlueZ writes them: `C0:11:22:33:44:55`
pub type Expected = Arc<Mutex<Vec<String>>>;
struct Agent(Expected);
impl Agent {
    fn check(&self, device: &OwnedObjectPath) -> fdo::Result<()> {
        let ours = self.0.lock().unwrap().iter().any(|a| device.as_str().ends_with(&format!("/dev_{}", a.replace(':', "_"))));
        if ours { Ok(()) } else { Err(fdo::Error::AccessDenied("not the label's sensor".into())) }
    }
}
#[interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}
    fn cancel(&self) {}
    fn request_authorization(&self, device: OwnedObjectPath) -> fdo::Result<()> { self.check(&device) }
    fn request_confirmation(&self, device: OwnedObjectPath, _passkey: u32) -> fdo::Result<()> { self.check(&device) }
}

/// The one agent for all sensors: BlueZ asks only the newest. Made again after bluetoothd has been restarted.
pub struct Keeper { expected: Expected, at: Mutex<Option<Connection>> }
impl Keeper {
    pub fn new() -> Self { Keeper { expected: Default::default(), at: Default::default() } }
    /// Say that this sensor is about to be paired.
    pub fn expect(&self, name: &str) {
        { let mut e = self.expected.lock().unwrap(); if !e.iter().any(|n| n == name) { e.push(name.into()); } }
        let mut at = self.at.lock().unwrap();
        // registering again on the same connection tells whether BlueZ still knows us
        if at.as_ref().is_some_and(|c| ask(c).is_ok()) { return; }
        drop(at.take());
        match register(self.expected.clone()) { Ok(c) => *at = Some(c), Err(e) => eprintln!("pairing agent: {e}") }
    }
    pub fn forget(&self, name: &str) { self.expected.lock().unwrap().retain(|n| n != name); }
}
/// Being the default agent is asked for again: only a registered one gets a yes.
fn ask(c: &Connection) -> zbus::Result<()> { c.call_method(Some("org.bluez"), "/org/bluez", Some("org.bluez.AgentManager1"), "RequestDefaultAgent", &(&zbus::zvariant::ObjectPath::try_from("/imxcraft/agent")?,)).map(|_| ()) }

/// Keep what comes back: the agent lives as long as the connection.
fn register(expected: Expected) -> zbus::Result<Connection> {
    const PATH: &str = "/imxcraft/agent";
    let c = connection::Builder::system()?.serve_at(PATH, Agent(expected))?.build()?;
    let path = zbus::zvariant::ObjectPath::try_from(PATH)?;
    for (method, body) in [("RegisterAgent", Some("NoInputNoOutput")), ("RequestDefaultAgent", None)] {
        let at = (Some("org.bluez"), "/org/bluez", Some("org.bluez.AgentManager1"));
        match body { Some(b) => c.call_method(at.0, at.1, at.2, method, &(&path, b))?, None => c.call_method(at.0, at.1, at.2, method, &(&path,))? };
    }
    Ok(c)
}
