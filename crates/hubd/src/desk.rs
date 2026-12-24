// SPDX-License-Identifier: Apache-2.0
//! What an AI agent may put on the screen, and how a person decides about it.
use hub_ipc::{AgentView, Proposal};

pub const MAX_TEXT: usize = 130; // four lines of the panel
const TEXT_MS: u64 = 120_000;
const PROPOSAL_MS: u64 = 60_000; // AI-03
const HIGHLIGHT_MS: u64 = 15_000;

pub struct Desk { pub view: AgentView, next: u32, proposed_at: u64, highlight_at: u64 }
/// Text from outside is untrusted: printable, short, no line tricks (AI-19).
fn clean(t: &str, max: usize) -> Result<String, String> {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { return Err("empty text".into()); }
    if t.chars().any(char::is_control) { return Err("control characters".into()); }
    let n = t.chars().count();
    if n > max { return Err(format!("{n} characters, at most {max} fit the panel")); }
    Ok(t)
}
impl Desk {
    pub fn new() -> Self { Desk { view: AgentView { enabled: true, ..Default::default() }, next: 1, proposed_at: 0, highlight_at: 0 } }
    pub fn enable(&mut self, on: bool) { self.view = AgentView { enabled: on, client: self.view.client.take(), decided: self.view.decided.take(), ..Default::default() }; }
    pub fn say(&mut self, model: &str, text: &str, now: u64) -> Result<(), String> { self.view.model = Some(clean(model, 24)?); self.view.text = Some(clean(text, MAX_TEXT)?); self.view.text_at_ms = now; Ok(()) }
    pub fn clear(&mut self) { self.view.text = None; self.view.highlight = None; }
    /// Points at a button; pressing it stays with the person (AI-18).
    pub fn highlight(&mut self, c: &str, now: u64) -> Result<(), String> {
        if !["acknowledge", "pause_audio"].contains(&c) { return Err("NoSuchControl".into()); }
        self.view.highlight = Some(c.into()); self.highlight_at = now; Ok(())
    }
    pub fn propose(&mut self, text: &str, now: u64) -> Result<u32, String> {
        if self.view.proposal.is_some() { return Err("another proposal is waiting for the person".into()); }
        let id = self.next; self.view.proposal = Some(Proposal { id, text: clean(text, 60)? }); self.next += 1; self.proposed_at = now; Ok(id)
    }
    /// Returns the text of an accepted note.
    pub fn decide(&mut self, id: u32, how: &str) -> Option<String> {
        let p = self.view.proposal.take_if(|p| p.id == id)?;
        self.view.decided = Some((id, how.into()));
        (how == "accepted").then_some(p.text)
    }
    pub fn tick(&mut self, now: u64) {
        if self.view.text.is_some() && now - self.view.text_at_ms > TEXT_MS { self.view.text = None; }
        if self.view.highlight.is_some() && now - self.highlight_at > HIGHLIGHT_MS { self.view.highlight = None; }
        if let Some(id) = self.view.proposal.as_ref().map(|p| p.id) && now - self.proposed_at > PROPOSAL_MS { self.decide(id, "expired"); }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn proposal_needs_a_person_and_expires() {
        let mut d = Desk::new(); let id = d.propose("Patient  moved", 0).unwrap();
        assert!(d.propose("second", 1).is_err()); assert_eq!(d.decide(id + 1, "accepted"), None);
        assert_eq!(d.decide(id, "accepted").as_deref(), Some("Patient moved"));
        d.propose("x", 0).unwrap(); d.tick(60_001); assert_eq!(d.view.decided.as_ref().unwrap().1, "expired");
    }
    #[test] fn text_is_bounded_and_switching_off_clears_it() {
        let mut d = Desk::new(); assert!(d.say("m", &"x".repeat(131), 0).is_err()); assert!(d.say("m", "a\u{7}b", 0).is_err());
        d.say("m", "ok", 0).unwrap(); d.highlight("acknowledge", 0).unwrap(); assert!(d.highlight("alarm_limits", 0).is_err());
        d.enable(false); assert!(d.view.text.is_none() && d.view.highlight.is_none() && !d.view.enabled);
    }
}
