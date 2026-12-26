// SPDX-License-Identifier: Apache-2.0
//! BlueZ asks a person before it finishes a pairing without a number to compare. The person has already answered by
//! showing the label, so this says yes for the label's address and no for every other one. Who the sensor really is
//! shows afterwards, from the label's key.
use std::sync::{Arc, Mutex};
use zbus::{blocking::{Connection, connection}, fdo, interface, zvariant::OwnedObjectPath};

/// The address now being paired, as BlueZ writes it: `C0:11:22:33:44:55`
pub type Expected = Arc<Mutex<Option<String>>>;
struct Agent(Expected);
impl Agent {
    fn check(&self, device: &OwnedObjectPath) -> fdo::Result<()> {
        let ours = self.0.lock().unwrap().as_ref().is_some_and(|a| device.as_str().ends_with(&format!("/dev_{}", a.replace(':', "_"))));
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

/// Keep what comes back: the agent lives as long as the connection.
pub fn register(expected: Expected) -> zbus::Result<Connection> {
    const PATH: &str = "/imxcraft/agent";
    let c = connection::Builder::system()?.serve_at(PATH, Agent(expected))?.build()?;
    let path = zbus::zvariant::ObjectPath::try_from(PATH)?;
    for (method, body) in [("RegisterAgent", Some("NoInputNoOutput")), ("RequestDefaultAgent", None)] {
        let at = (Some("org.bluez"), "/org/bluez", Some("org.bluez.AgentManager1"));
        match body { Some(b) => c.call_method(at.0, at.1, at.2, method, &(&path, b))?, None => c.call_method(at.0, at.1, at.2, method, &(&path,))? };
    }
    Ok(c)
}
