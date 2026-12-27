// SPDX-License-Identifier: Apache-2.0
//! display-bench [seconds] [fb] – three sweeping traces and live numbers on a framebuffer.
//! Slint draws into cached RAM; only changed rows are copied to (write-combined) display memory.
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, WindowAdapter};
use std::{os::fd::AsRawFd, rc::Rc, time::{Duration, Instant}};
slint::include_modules!();

const W: usize = 480;
const H: usize = 800;

#[derive(Clone, Copy, Default)]
#[repr(transparent)]
struct Xrgb(u32);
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

/// Memory-mapped framebuffer.
struct Fb { file: std::fs::File, mem: *mut u32, stride: usize }
impl Fb {
    fn open(path: &str) -> std::io::Result<Fb> {
        let file = std::fs::File::options().read(true).write(true).open(path)?;
        let mem = unsafe { libc::mmap(std::ptr::null_mut(), W * H * 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        if mem == libc::MAP_FAILED { return Err(std::io::Error::last_os_error()); }
        Ok(Fb { file, mem: mem.cast(), stride: W })
    }
    fn vsync(&self) -> bool {
        let zero = 0u32;
        unsafe { libc::ioctl(self.file.as_raw_fd(), 0x40044620 as _, &zero) == 0 }
    }
    fn copy(&self, ram: &[Xrgb], x: usize, y: usize, w: usize, h: usize) {
        for r in y..(y + h).min(H) {
            let s = &ram[r * W + x..r * W + (x + w).min(W)];
            unsafe { std::ptr::copy_nonoverlapping(s.as_ptr().cast(), self.mem.add(r * self.stride + x), s.len()) }
        }
    }
}

/// One sweeping trace: columns are placed by time, an erase bar runs ahead.
struct Wave { y: usize, h: usize, colour: u32, last: usize, prev: f32, f: fn(f64) -> f32 }
const GAP: usize = 16;
const SPEED: f64 = 248.0; // px/s = 25 mm/s on a 252 ppi panel
impl Wave {
    fn step(&mut self, t: f64, ram: &mut [Xrgb], fb: &Fb) {
        let now = (t * SPEED) as usize;
        if now.saturating_sub(self.last) > W { self.last = now - W; }
        while self.last < now {
            self.last += 1;
            let (x, e) = (self.last % W, (self.last + GAP) % W);
            for r in self.y..self.y + self.h { ram[r * W + e] = Xrgb(0x1f1812); }
            // min..max of all samples of this column, so that a narrow spike is never lost
            let (mut lo, mut hi) = (self.prev, self.prev);
            for i in 1..=4 {
                let v = (self.f)((self.last as f64 - 1.0 + i as f64 / 4.0) / SPEED);
                lo = lo.min(v); hi = hi.max(v); self.prev = v;
            }
            let row = |v: f32| self.y + 2 + ((1.0 - v.clamp(0.0, 1.0)) * (self.h - 6) as f32) as usize;
            for r in row(hi)..=row(lo) + 1 { ram[r * W + x] = Xrgb(self.colour); }
            fb.copy(ram, x, self.y, 1, self.h);
            fb.copy(ram, e, self.y, 1, self.h);
        }
    }
}
fn bump(p: f64, c: f64, w: f64) -> f64 { let d = (p - c) / w; (-d * d).exp() }
fn pulse(t: f64) -> f32 {
    let p = t / 0.833 % 1.0;
    (0.3 + 0.08 * bump(p, 0.18, 0.03) - 0.08 * bump(p, 0.265, 0.008) + 0.65 * bump(p, 0.29, 0.010) - 0.15 * bump(p, 0.315, 0.010) + 0.15 * bump(p, 0.52, 0.05)) as f32
}
fn ppg(t: f64) -> f32 { let p = (t / 0.833 + 0.7) % 1.0; (0.1 + 0.8 * bump(p, 0.3, 0.12) + 0.3 * bump(p, 0.6, 0.12)) as f32 }
fn slow(t: f64) -> f32 { (0.5 + 0.4 * (t * std::f64::consts::TAU / 3.75).sin()) as f32 }

fn cpu() -> f64 {
    let mut r: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) };
    let s = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    s(r.ru_utime) + s(r.ru_stime)
}

fn main() {
    let start = Instant::now();
    let secs: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let fb = Fb::open(&std::env::args().nth(2).unwrap_or("/dev/fb0".into())).expect("framebuffer");
    // keep the text console from drawing over us
    let tty = std::fs::File::options().read(true).write(true).open("/dev/tty0").ok();
    let console = |m: libc::c_int| if let Some(t) = &tty { unsafe { libc::ioctl(t.as_raw_fd(), 0x4B3A as _, m) }; };
    console(1);

    let win = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    slint::platform::set_platform(Box::new(Bare(win.clone(), start))).unwrap();
    let ui = Bench::new().unwrap();
    win.set_size(slint::PhysicalSize::new(W as u32, H as u32));
    ui.show().unwrap();
    let mut ram = vec![Xrgb::default(); W * H];
    let mut waves = [
        Wave { y: 516, h: 110, colour: 0x6fe08a, last: 0, prev: 0.3, f: pulse },
        Wave { y: 630, h: 80, colour: 0x9dbbff, last: 0, prev: 0.3, f: ppg },
        Wave { y: 714, h: 80, colour: 0xf4f1ea, last: 0, prev: 0.5, f: slow },
    ];
    let (mut gaps, mut work, mut ui_ms) = (vec![], vec![], vec![]);
    let mut first = None;
    let (mut last_sec, mut vs_ok, c0, t0) = (u64::MAX, true, cpu(), Instant::now());
    let mut prev = t0;
    while t0.elapsed().as_secs_f64() < secs {
        vs_ok &= fb.vsync();
        if !vs_ok { std::thread::sleep(Duration::from_micros(16667).saturating_sub(prev.elapsed())); }
        let a = Instant::now();
        gaps.push((a - prev).as_secs_f64() * 1e3);
        prev = a;
        let t = t0.elapsed().as_secs_f64();
        let sec = t as u64;
        if sec != last_sec {
            last_sec = sec;
            ui.set_one(format!("{}", 70 + sec * 7 % 9).into());
            ui.set_two(format!("{}", 94 + sec * 5 % 6).into());
            ui.set_three(format!("{}", 14 + sec % 4).into());
            ui.set_clock(format!("{:02}:{:02}", sec / 60, sec % 60).into());
            ui.set_alarm(sec % 6 >= 3);
        }
        slint::platform::update_timers_and_animations();
        let drew = win.draw_if_needed(|r| {
            let region = r.render(&mut ram, W);
            for (o, s) in region.iter() {
                fb.copy(&ram, o.x.max(0) as usize, o.y.max(0) as usize, s.width as usize, s.height as usize);
            }
        });
        let u = a.elapsed().as_secs_f64() * 1e3;
        for w in &mut waves { w.step(t, &mut ram, &fb); }
        let d = a.elapsed().as_secs_f64() * 1e3;
        if first.is_none() { first = Some((start.elapsed().as_secs_f64() * 1e3, d)); gaps.clear(); } else {
            work.push(d);
            if drew { ui_ms.push(u); }
        }
    }
    let (wall, used) = (t0.elapsed().as_secs_f64(), cpu() - c0);
    console(0);
    let q = |v: &mut Vec<f64>, p: f64| { if v.is_empty() { return 0.0; } v.sort_by(f64::total_cmp); v[((v.len() - 1) as f64 * p) as usize] };
    let rss = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").to_string();
    println!("vsync {vs_ok}  frames/s {:.1}  cpu {:.0} % of one core  {rss}", work.len() as f64 / wall, used / wall * 100.0);
    println!("frame gap ms   p50 {:.1}  p99 {:.1}  max {:.1}", q(&mut gaps, 0.5), q(&mut gaps, 0.99), q(&mut gaps, 1.0));
    println!("work ms        p50 {:.2}  p99 {:.2}  max {:.2}", q(&mut work, 0.5), q(&mut work, 0.99), q(&mut work, 1.0));
    println!("ui repaint ms  p50 {:.2}  max {:.2}  ({} repaints)", q(&mut ui_ms, 0.5), q(&mut ui_ms, 1.0), ui_ms.len());
    println!("first frame at {:.0} ms, full repaint {:.1} ms", first.unwrap().0, first.unwrap().1);
}
