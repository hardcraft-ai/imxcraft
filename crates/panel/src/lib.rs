// SPDX-License-Identifier: Apache-2.0
//! Screen of a small instrument without a GPU.
//!
//! Slint draws into cached RAM and only changed rows are copied to display memory, which is slow to read and
//! write piecemeal. Traces are drawn next to Slint, a few columns per frame. The text console is locked out for as
//! long as [`Screen`] lives, so that no cursor or kernel message can appear over the picture.
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use std::{rc::Rc, time::Duration};
#[cfg(unix)]
use std::{fs::File, io, os::fd::AsRawFd};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(transparent)]
pub struct Xrgb(pub u32);
impl TargetPixel for Xrgb {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let a = 255 - c.alpha as u32;
        let rb = (self.0 & 0xff00ff) * a + 0x800080;
        let rb = ((rb + ((rb >> 8) & 0xff00ff)) >> 8) & 0xff00ff;
        let g = ((self.0 >> 8) & 0xff) * a + 0x80;
        let g = (g + (g >> 8)) >> 8;
        self.0 = (rb + ((c.red as u32) << 16 | c.blue as u32)) | ((g + c.green as u32) << 8);
    }
    fn from_rgb(r: u8, g: u8, b: u8) -> Self { Xrgb((r as u32) << 16 | (g as u32) << 8 | b as u32) }
}

struct Bare(Rc<MinimalSoftwareWindow>, Instant);
impl Platform for Bare {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> { Ok(self.0.clone()) }
    fn duration_since_start(&self) -> Duration { self.1.elapsed() }
}

/// `CLOCK_MONOTONIC` in milliseconds: the same clock in every process.
#[cfg(unix)]
pub fn monotonic_ms() -> u64 {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1_000 + t.tv_nsec as u64 / 1_000_000
}

/// Local wall-clock hour and minute.
#[cfg(unix)]
pub fn local_time() -> (i32, i32) {
    unsafe { let t = libc::time(std::ptr::null_mut()); let mut l: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut l); (l.tm_hour, l.tm_min) }
}

/// Without a display (screenshot tests, a browser) only `ram` is drawn.
pub struct Screen { pub w: usize, pub h: usize, pub ram: Vec<Xrgb>, window: Rc<MinimalSoftwareWindow>, #[cfg(unix)] fb: Option<Fb>, #[cfg(unix)] console: Option<File>, #[cfg(unix)] refresh: usize }
#[cfg(unix)]
struct Fb { file: File, mem: *mut u32, len: usize, stride: usize }
#[cfg(unix)]
impl Drop for Fb { fn drop(&mut self) { unsafe { libc::munmap(self.mem.cast(), self.len) }; } }

impl Screen {
    #[cfg(unix)]
    /// A framebuffer such as `/dev/fb0` with 32 bits per pixel. Create it before any Slint component.
    pub fn open(path: &str) -> io::Result<Screen> {
        let file = File::options().read(true).write(true).open(path)?;
        let mut v = [0u32; 40]; // fb_var_screeninfo
        let mut f = [0u8; 80]; // fb_fix_screeninfo, longer than needed
        if unsafe { libc::ioctl(file.as_raw_fd(), 0x4600 as _, v.as_mut_ptr()) } < 0 || unsafe { libc::ioctl(file.as_raw_fd(), 0x4602 as _, f.as_mut_ptr()) } < 0 { return Err(io::Error::last_os_error()); }
        let p = size_of::<libc::c_ulong>();
        let line = u32::from_ne_bytes(f[16 + p + 4 * 4 + 2 * 4..][..4].try_into().unwrap()) as usize; // after id, smem_start, len, type, type_aux, visual, 3 x u16 + pad
        let (w, h, bpp) = (v[0] as usize, v[1] as usize, v[6]);
        if bpp != 32 || line < w * 4 { return Err(io::Error::other(format!("{w}x{h}, {bpp} bits, line {line}: only 32 bits per pixel is supported"))); }
        let len = line * h;
        let mem = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        if mem == libc::MAP_FAILED { return Err(io::Error::last_os_error()); }
        let console = File::options().read(true).write(true).open("/dev/tty0").ok();
        if let Some(c) = &console { unsafe { libc::ioctl(c.as_raw_fd(), 0x4B3A as _, 1) }; } // KDSETMODE, KD_GRAPHICS
        let mut s = Self::memory(w, h);
        s.fb = Some(Fb { file, mem: mem.cast(), len, stride: line / 4 });
        s.console = console;
        Ok(s)
    }
    /// No display at all: for screenshot tests.
    pub fn memory(w: usize, h: usize) -> Screen {
        // one Slint window per thread, shared if several screens are made one after another
        thread_local!(static WINDOW: Rc<MinimalSoftwareWindow> = {
            let w = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
            slint::platform::set_platform(Box::new(Bare(w.clone(), Instant::now()))).expect("no other Slint platform");
            w
        });
        let window = WINDOW.with(Rc::clone);
        window.set_size(slint::PhysicalSize::new(w as u32, h as u32));
        Screen { w, h, ram: vec![Xrgb::default(); w * h], window, #[cfg(unix)] fb: None, #[cfg(unix)] console: None, #[cfg(unix)] refresh: 0 }
    }
    #[cfg(unix)]
    pub fn wait_vsync(&self) {
        let zero = 0u32;
        let ok = self.fb.as_ref().is_some_and(|f| unsafe { libc::ioctl(f.file.as_raw_fd(), 0x40044620 as _, &zero) == 0 });
        if !ok { std::thread::sleep(Duration::from_millis(16)); }
    }
    /// Repaints what changed in the Slint scene; true if anything did.
    pub fn draw_ui(&mut self) -> bool {
        slint::platform::update_timers_and_animations();
        let window = self.window.clone();
        window.draw_if_needed(|r| {
            let w = self.w;
            let region = r.render(&mut self.ram, w);
            for (o, s) in region.iter() { self.flush(o.x.max(0) as usize, o.y.max(0) as usize, s.width as usize, s.height as usize); }
        })
    }
    #[cfg(unix)]
    /// Copies the next few rows whether they changed or not. Called once per frame it renews the whole picture in
    /// about a second, so that nothing another program left on the display can stay there.
    pub fn renew(&mut self) {
        if self.refresh == 0 && let Some(c) = &self.console { unsafe { libc::ioctl(c.as_raw_fd(), 0x4B3A as _, 1) }; }
        self.flush(0, self.refresh, self.w, 16);
        self.refresh = if self.refresh + 16 >= self.h { 0 } else { self.refresh + 16 };
    }
    #[cfg(unix)]
    /// Display controller and panel off or on. The picture in display memory stays. Turning on starts the panel from nothing and takes a while.
    pub fn power(&self, on: bool) { if let Some(fb) = &self.fb { unsafe { libc::ioctl(fb.file.as_raw_fd(), 0x4611 as _, if on { 0 } else { 4 }) }; } } // FBIOBLANK
    #[cfg(unix)]
    /// The whole picture at once.
    pub fn renew_all(&self) { self.flush(0, 0, self.w, self.h); }
    #[cfg(not(unix))]
    pub fn flush(&self, _x: usize, _y: usize, _w: usize, _h: usize) {}
    #[cfg(unix)]
    pub fn flush(&self, x: usize, y: usize, w: usize, h: usize) {
        let Some(fb) = &self.fb else { return };
        let end = (x + w).min(self.w);
        if x >= end { return; }
        for r in y..(y + h).min(self.h) {
            let s = &self.ram[r * self.w + x..r * self.w + end];
            // inside the mapping: x < end <= w <= stride and r < h
            unsafe { std::ptr::copy_nonoverlapping(s.as_ptr().cast(), fb.mem.add(r * fb.stride + x), s.len()) }
        }
    }
    pub fn dispatch(&self, e: Touch) {
        let _ = self.window.dispatch_event_with_result(match e {
            Touch::Down(x, y) => WindowEvent::PointerPressed { position: slint::LogicalPosition::new(x, y), button: PointerEventButton::Left },
            Touch::Move(x, y) => WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) },
            Touch::Up(x, y) => WindowEvent::PointerReleased { position: slint::LogicalPosition::new(x, y), button: PointerEventButton::Left },
        });
        if matches!(e, Touch::Up(..)) { let _ = self.window.dispatch_event_with_result(WindowEvent::PointerExited); }
    }
    #[cfg(unix)]
    pub fn save_ppm(&self, path: &str) -> io::Result<()> {
        let mut o = format!("P6 {} {} 255\n", self.w, self.h).into_bytes();
        for p in &self.ram { o.extend([(p.0 >> 16) as u8, (p.0 >> 8) as u8, p.0 as u8]); }
        std::fs::write(path, o)
    }
}
#[cfg(unix)]
impl Drop for Screen { fn drop(&mut self) { if let Some(c) = &self.console { unsafe { libc::ioctl(c.as_raw_fd(), 0x4B3A as _, 0) }; } } }

/// The first backlight of the system. A write that fails is left: the light then stays as it was.
#[cfg(unix)]
pub struct Backlight { dir: std::path::PathBuf, max: u32 }
#[cfg(unix)]
impl Backlight {
    pub fn find() -> Option<Backlight> {
        let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
        let max = std::fs::read_to_string(dir.join("max_brightness")).ok()?.trim().parse().ok()?;
        Some(Backlight { dir, max })
    }
    fn set(&self, level: u32, power: &str) { let _ = std::fs::write(self.dir.join("brightness"), level.to_string()); let _ = std::fs::write(self.dir.join("bl_power"), power); }
    pub fn full(&self) { self.set(self.max, "0"); }
    /// About half of the steps: still readable at arm's length.
    pub fn dim(&self) { self.set(self.max.div_ceil(2), "0"); }
    pub fn off(&self) { let _ = std::fs::write(self.dir.join("bl_power"), "4"); }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch { Down(f32, f32), Move(f32, f32), Up(f32, f32) }

/// First finger of a multitouch panel, read straight from the kernel (HAL-06).
#[cfg(unix)]
pub struct TouchPanel { file: File, x: f32, y: f32, down: bool, was: bool, slot: i32 }
#[cfg(unix)]
impl TouchPanel {
    pub fn find() -> Option<TouchPanel> {
        use std::os::unix::fs::OpenOptionsExt;
        (0..16).find_map(|i| {
            let file = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(format!("/dev/input/event{i}")).ok()?;
            let mut bits = [0u8; 8];
            unsafe { libc::ioctl(file.as_raw_fd(), 0x80084523u32 as _, bits.as_mut_ptr()) }; // EVIOCGBIT(EV_ABS)
            (bits[0x35 / 8] >> (0x35 % 8) & 1 == 1).then_some(TouchPanel { file, x: 0.0, y: 0.0, down: false, was: false, slot: 0 })
        })
    }
    pub fn poll(&mut self) -> Vec<Touch> {
        use std::io::Read;
        let size = 2 * size_of::<libc::c_long>() + 8;
        let (mut buf, mut out) = ([0u8; 1536], vec![]);
        while let Ok(n) = self.file.read(&mut buf) {
            if n == 0 { break; }
            for e in buf[..n].chunks_exact(size) {
                let t = &e[size - 8..];
                let (kind, code, v) = (u16::from_ne_bytes([t[0], t[1]]), u16::from_ne_bytes([t[2], t[3]]), i32::from_ne_bytes(t[4..8].try_into().unwrap()));
                match (kind, code) {
                    (3, 0x2f) => self.slot = v,
                    (3, _) if self.slot != 0 => {}
                    (3, 0x35) => self.x = v as f32,
                    (3, 0x36) => self.y = v as f32,
                    (3, 0x39) => self.down = v >= 0,
                    (0, 0) => {
                        match (self.was, self.down) { (false, true) => out.push(Touch::Down(self.x, self.y)), (true, true) => out.push(Touch::Move(self.x, self.y)), (true, false) => out.push(Touch::Up(self.x, self.y)), _ => {} }
                        self.was = self.down;
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

/// A sweeping trace (WAV-01): columns are placed by sample time, an erase bar runs ahead of the pen.
pub struct Sweep { pub x: usize, pub y: usize, pub w: usize, pub h: usize, pub ink: Xrgb, pub paper: Xrgb, pub px_per_s: f64, col: Option<u64>, lo: f32, hi: f32, last: Option<f32>, prev: f32, drawn: bool }
const GAP: usize = 16;
impl Sweep {
    pub fn new(x: usize, y: usize, w: usize, h: usize, ink: Xrgb, paper: Xrgb, px_per_s: f64) -> Sweep { Sweep { x, y, w, h, ink, paper, px_per_s, col: None, lo: 0.0, hi: 0.0, last: None, prev: 0.0, drawn: false } }
    /// Call after the scene behind the trace was repainted.
    pub fn restart(&mut self) { self.col = None; self.last = None; }
    /// Empties the sheet: an old trace must not stand beside a new one.
    pub fn wipe(&mut self, s: &mut Screen) {
        self.restart();
        for r in self.y..self.y + self.h { s.ram[r * s.w + self.x..r * s.w + self.x + self.w].fill(self.paper); }
        s.flush(self.x, self.y, self.w, self.h);
    }
    /// One sample at time `us`; `None` moves the pen without drawing: a gap stays a gap (DAT-07).
    pub fn push(&mut self, us: u64, v: Option<f32>, s: &mut Screen) {
        let col = (us as f64 * self.px_per_s / 1e6) as u64;
        let from = match self.col { Some(c) if c == col => c, Some(c) if c < col && col - c < self.w as u64 => c, _ => { self.last = None; self.begin(v); self.col = Some(col); return } };
        if from == col {
            if let Some(v) = v { if self.drawn { self.lo = self.lo.min(v); self.hi = self.hi.max(v); } else { self.begin(Some(v)); } self.prev = v; }
            return;
        }
        for c in from..col {
            let (x, e) = (self.x + (c % self.w as u64) as usize, self.x + ((c + GAP as u64) % self.w as u64) as usize);
            for r in self.y..self.y + self.h { s.ram[r * s.w + e] = self.paper; }
            // without a new sample only the finished column is drawn: a gap is never bridged
            if self.drawn && (v.is_some() || c == from) {
                // join to the previous column; every sample of this column is inside lo..hi, so no spike is lost (WAV-07)
                let (lo, hi) = self.last.map_or((self.lo, self.hi), |p| (self.lo.min(p), self.hi.max(p)));
                let row = |v: f32| self.y + ((1.0 - v.clamp(0.0, 1.0)) * (self.h - 3) as f32) as usize;
                for r in row(hi)..=row(lo) + 2 { s.ram[r * s.w + x] = self.ink; }
                s.flush(x, self.y, 1, self.h);
            }
            s.flush(e, self.y, 1, self.h);
        }
        self.last = if self.drawn && v.is_some() { Some(self.prev) } else { None };
        self.begin(v);
        self.col = Some(col);
    }
    fn begin(&mut self, v: Option<f32>) { self.drawn = v.is_some(); self.lo = v.unwrap_or(0.0); self.hi = self.lo; self.prev = self.lo; }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn steep_trace_has_no_holes_and_a_gap_stays_a_gap() {
        let mut s = Screen::memory(200, 100);
        let mut t = Sweep::new(0, 0, 200, 100, Xrgb(1), Xrgb(0), 124.0);
        // one narrow spike at 250 samples/s, as an R peak
        for i in 0..200u64 { let v = [0.2, 0.5, 0.95, 0.6, 0.05, 0.2]; t.push(i * 4_000, Some(if (100..106).contains(&i) { v[i as usize - 100] } else { 0.2 }), &mut s); }
        let rows = |s: &Screen, x: usize| (0..100).filter(|r| s.ram[r * 200 + x] == Xrgb(1)).collect::<Vec<_>>();
        for x in 1..95 {
            let (a, b) = (rows(&s, x - 1), rows(&s, x));
            assert!(b.windows(2).all(|w| w[1] == w[0] + 1), "hole in column {x}");
            assert!(a[0] <= b[b.len() - 1] + 1 && b[0] <= a[a.len() - 1] + 1, "columns {} and {x} do not meet", x - 1);
        }
        assert!((40..60).any(|x| rows(&s, x)[0] < 8), "the peak was lost");
        t.push(900_000, None, &mut s); t.push(1_000_000, Some(0.2), &mut s); t.push(1_020_000, Some(0.2), &mut s);
        assert!(rows(&s, 105).is_empty() && rows(&s, 120).is_empty());
        t.wipe(&mut s);
        assert!((0..200).all(|x| rows(&s, x).is_empty()), "an old trace stayed");
    }
}
