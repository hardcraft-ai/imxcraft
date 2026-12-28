// SPDX-License-Identifier: Apache-2.0
//! A hub's screen in a browser, to look at only: the picture is the board's, touches do nothing, and nothing is sent back.
use hub_ipc::{FromHub, State};
use monitor_ui::{Monitor, Tr, Trace, covers, show, silent};
use panel::Screen;
use slint::ComponentHandle;
use wasm_bindgen::prelude::*;

/// Keeps the browser's clock, which starts from zero, on the positive side of the hub's.
const BASE: u64 = 1 << 40;

#[wasm_bindgen]
pub struct View { ui: Monitor, screen: Screen, trace: Trace, last: State, heard: u64, skew: Option<f64>, fi: bool, rgba: Vec<u8> }

#[wasm_bindgen]
impl View {
    #[wasm_bindgen(constructor)]
    pub fn new(fi: bool) -> View {
        let screen = Screen::memory(480, 800);
        let ui = Monitor::new().unwrap();
        ui.global::<Tr>().set_fi(fi);
        ui.show().unwrap();
        View { ui, screen, trace: Trace::default(), last: State::default(), heard: 0, skew: None, fi, rgba: vec![255; 480 * 800 * 4] }
    }
    /// One message of the hub. `ms`: the browser's clock now. False: not a message.
    pub fn line(&mut self, text: &str, ms: f64) -> bool {
        let mono = BASE + ms as u64;
        match serde_json::from_str(text) {
            Ok(FromHub::State(mut s)) => {
                // The message that travelled fastest tells the hub's clock best; a slow drift of the clocks is followed.
                let ahead = s.now_ms as f64 - ms;
                let skew = match self.skew { Some(k) if (ahead - k).abs() < 5_000.0 => ahead.max(k - 0.05), _ => { self.trace.forget(); ahead } };
                self.skew = Some(skew);
                s.mono_ms = (BASE as f64 + s.now_ms as f64 - skew) as u64;
                self.heard = mono;
                self.trace.know(&s);
                self.last = s;
            }
            Ok(FromHub::Wave { kind, start_ms, period_us, samples, .. }) => self.trace.wave(&self.ui, &kind, start_ms, period_us, &samples, mono),
            Ok(_) => {}
            Err(_) => return false,
        }
        true
    }
    /// Draws the picture of this moment. Give the viewer's own clock.
    pub fn frame(&mut self, ms: f64, hour: i32, minute: i32) {
        let mono = BASE + ms as u64;
        // a hub without a sensor speaks seldom
        let ok = self.heard != 0 && mono - self.heard < if self.last.source == "none" { 12_000 } else { 1_500 };
        if !ok { silent(&mut self.last); }
        self.ui.set_hub_ok(ok);
        show(&self.ui, &self.last, mono, (hour, minute), self.fi);
        self.screen.draw_ui();
        self.trace.draw(&self.last, covers(&self.last), ok, mono, &mut self.screen);
        for (o, p) in self.rgba.chunks_exact_mut(4).zip(&self.screen.ram) { o[..3].copy_from_slice(&[(p.0 >> 16) as u8, (p.0 >> 8) as u8, p.0 as u8]); }
    }
    /// Where the picture is in the module's memory: 480 x 800 RGBA.
    pub fn pixels(&self) -> *const u8 { self.rgba.as_ptr() }
    pub fn source(&self) -> String { self.last.source.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn a_silent_hub_does_not_leave_its_values() {
        let mut v = View::new(true);
        let s = |now: u64| format!(r#"{{"t":"state","now_ms":{now},"mono_ms":5,"source":"live","source_version":"x","hub_version":"x","scenario":null,"link":true,"values":[{{"name":"AIR","place":"main","unit":"Cel","mdc":null,"status":"valid","value":72.0,"age_ms":null,"low":null,"high":null}}],"alerts":[],"sound":null,"lamp":null,"lamp_flashing":false,"audio_pause_left_s":null}}"#);
        assert!(v.line(&s(90_000), 100.0) && !v.line("{}", 100.0));
        v.frame(200.0, 12, 0); let shown = v.rgba.clone();
        v.frame(1_800.0, 12, 0);
        assert!(v.last.values.is_empty() && !v.ui.get_hub_ok() && v.rgba != shown);
    }
}
