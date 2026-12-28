// SPDX-License-Identifier: Apache-2.0
//! What a person asks of a hub from the server's page, and what the hub tells of how it goes.
use hub_ipc::{PairPhase, Remote, RemotePhase};

/// One request whose end comes later: the pairing window tells how it goes.
#[derive(Default)]
pub struct Afar { on: Option<(u32, Option<PairPhase>)> }
impl Afar {
    pub fn begins(&mut self, id: u32) { self.on = Some((id, None)); }
    /// Call at every round. Something is said when it has changed; after the last word nothing more.
    pub fn news(&mut self, open: bool, phase: PairPhase) -> Option<Remote> {
        let (id, told) = self.on.as_mut()?;
        if told.is_none() && phase == PairPhase::Closed { return None; } // it has yet to begin
        if *told == Some(phase) { return None; }
        *told = Some(phase);
        let id = *id;
        let phase = match phase {
            PairPhase::Looking | PairPhase::OtherCode => RemotePhase::Looking, PairPhase::Connecting => RemotePhase::Connecting,
            PairPhase::Paired | PairPhase::Already => RemotePhase::Done, PairPhase::Updating => RemotePhase::Updating, PairPhase::Full => RemotePhase::Full,
            PairPhase::TagUnknown | PairPhase::TagChanges => RemotePhase::Unknown, PairPhase::NotFound => RemotePhase::NotFound, PairPhase::Refused => RemotePhase::Refused,
            PairPhase::NoCamera => RemotePhase::NoCamera, PairPhase::Closed if !open => RemotePhase::Closed, _ => return None,
        };
        if !matches!(phase, RemotePhase::Looking | RemotePhase::Connecting) { self.on = None; }
        Some(Remote::RemoteIs { id, phase })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(p: &[PairPhase]) -> Vec<RemotePhase> { let mut a = Afar::default(); a.begins(7); p.iter().filter_map(|p| a.news(*p != PairPhase::Closed, *p)).map(|r| match r { Remote::RemoteIs { id: 7, phase } => phase, _ => panic!() }).collect() }
    #[test] fn each_step_is_told_once_and_nothing_after_the_last() {
        use PairPhase::*;
        assert_eq!(all(&[Closed, Connecting, Connecting, Paired, Closed, Looking]), [RemotePhase::Connecting, RemotePhase::Done]);
        assert_eq!(all(&[Looking, OtherCode, Closed]), [RemotePhase::Looking, RemotePhase::Looking, RemotePhase::Closed]);
        assert_eq!(all(&[TagUnknown, Closed]), [RemotePhase::Unknown]);
        assert_eq!(Afar::default().news(true, Paired), None);
    }
}
