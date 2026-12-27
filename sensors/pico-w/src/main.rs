// SPDX-License-Identifier: Apache-2.0
//! A wireless sensor on a Raspberry Pi Pico W: measures, and gives its values to the one hub that was shown its label.
//!
//! Wiring: a Grove Si1151 light sensor, SDA GP4 (pin 6), SCL GP5 (pin 7), 3V3 (pin 36), GND (pin 38).
//! LED: short flash every 2 s = waiting for a hub, on = a hub is paired, fast = no label written (provision.py).
//! USB serial port: a line of state every second; `bootsel` and a line end goes to the boot ROM's drive.
//! NOT a medical device.
#![no_std]
#![no_main]
mod radio_spi;
mod si1151;

use core::fmt::Write as _;
use embassy_executor::{InterruptExecutor, Spawner};
use embassy_futures::{join::join, select::{Either, Either3::{First, Second, Third}, select, select3}};
use embassy_rp::interrupt; // the module and the attribute
use embassy_rp::{bind_interrupts, clocks::RoscRng, dma, gpio::{Level, Output, OutputOpenDrain}, i2c, interrupt::{InterruptExt, Priority}, peripherals::{DMA_CH0, PIO0, USB}, pio, rom_data, usb, watchdog::Watchdog};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex as M, channel::Channel, signal::Signal};
use embassy_time::{Duration, Instant, Ticker, Timer, with_timeout};
use embassy_usb::class::cdc_acm::{self, CdcAcmClass};
use portable_atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use sensor_proto::{LIGHT, Message, SAMPLES, Session, VERSION, Validity};
use static_cell::StaticCell;
use trouble_host::prelude::*;

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => usb::InterruptHandler<USB>;
    PIO0_IRQ_0 => pio::InterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>;
});

/// Measuring goes on through the pairing's arithmetic, which holds the main program for a third of a second at a time.
static MEASURING: InterruptExecutor = InterruptExecutor::new();
#[interrupt] // of no device: free for software
unsafe fn SWI_IRQ_0() { unsafe { MEASURING.on_interrupt() } }

const NAME: &str = "imxCraft sensor";
const WAVE_US: u32 = 20_000;
const PACKET: usize = 4; // samples: a packet every 80 ms, a compromise between delay and radio time
const _: () = assert!(PACKET <= SAMPLES);

/// Measured, not yet sent: some six seconds. A hub that takes over gets what was measured while no hub was there, with its real age.
static OUT: Channel<M, (Instant, Message), 96> = Channel::new();
const OLDEST: Duration = Duration::from_secs(6);
/// With a hub there, what is older than this is left out: the screen must not fall behind.
const LATE: Duration = Duration::from_millis(600);
/// The hub wants no more: it reads what is on its way, and then ends the link.
static STOP: Signal<M, ()> = Signal::new();
/// 0 no label, 1 waiting, 2 connected, 3 paired
static STATE: AtomicU8 = AtomicU8::new(0);
static SENSOR: AtomicBool = AtomicBool::new(false);
static MILLILUX: AtomicU32 = AtomicU32::new(0);
static TOOK_US: AtomicU32 = AtomicU32::new(0);
static SENT: AtomicU32 = AtomicU32::new(0);
static REFUSED: AtomicU32 = AtomicU32::new(0);
static NO_BEACON: AtomicU32 = AtomicU32::new(0);

/// The label's address and key in the last 4 kB of the flash, written by provision.py.
struct Identity { address: [u8; 6], key: [u8; 16] }
fn identity() -> Option<Identity> {
    // SAFETY: flash, mapped for reading; nothing in this program writes it
    let b: [u8; 32] = unsafe { core::ptr::read_volatile(0x101f_f000 as *const _) };
    let sum: u16 = b[8..30].iter().map(|v| *v as u16).sum();
    if &b[..8] != b"IMXCKEY1" || b[30..] != sum.to_le_bytes() { return None; }
    Some(Identity { address: b[8..14].try_into().unwrap(), key: b[14..30].try_into().unwrap() })
}

type Radio = cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, radio_spi::RadioSpi<'static, PIO0, 0>>>;
#[embassy_executor::task]
async fn radio_task(runner: Radio) -> ! { runner.run().await }

#[embassy_executor::task]
async fn led_task(mut control: cyw43::Control<'static>) -> ! {
    loop {
        let (on, off) = match STATE.load(Relaxed) { 0 => (100, 100), 3 => (1_000, 0), _ => (60, 1_940) };
        control.gpio_set(0, true).await;
        Timer::after_millis(on).await;
        if off > 0 { control.gpio_set(0, false).await; Timer::after_millis(off).await; }
    }
}

/// Follows the lowest and highest of the last few seconds, so that a small change shows on the screen; never below 2 % of the level.
struct Scale { lo: f32, hi: f32 }
impl Scale {
    fn put(&mut self, x: f32) -> u16 {
        if self.hi == 0.0 { (self.lo, self.hi) = (x, x); }
        let k = WAVE_US as f32 / 3e6;
        self.lo = x.min(self.lo + (x - self.lo) * k);
        self.hi = x.max(self.hi + (x - self.hi) * k);
        let (middle, span) = ((self.lo + self.hi) / 2.0, (self.hi - self.lo).max(self.hi * 0.02).max(0.01));
        (500.0 + (x - middle) / span * 900.0).clamp(0.0, 1_000.0) as u16
    }
}

#[embassy_executor::task]
async fn measure_task(mut bus: i2c::I2c<'static, embassy_rp::peripherals::I2C0, i2c::Blocking>) -> ! {
    // the oldest gives way
    let send = |at, m| { if OUT.is_full() { let _ = OUT.try_receive(); } let _ = OUT.try_send((at, m)); };
    let mut n = 0u32;
    loop {
        let mut part = match si1151::Si1151::new(bus).await {
            Ok(p) => p,
            Err(b) => {
                SENSOR.store(false, Relaxed);
                send(Instant::now(), Message::Value { what: LIGHT, validity: Validity::SensorOff, milli: 0 });
                bus = b;
                Timer::after_millis(1_000).await;
                continue;
            }
        };
        SENSOR.store(true, Relaxed);
        let mut scale = Scale { lo: 0.0, hi: 0.0 };
        let mut samples = heapless::Vec::new();
        let (mut first, mut sum, mut count) = (Instant::now(), 0.0, 0);
        let mut tick = Ticker::every(Duration::from_micros(WAVE_US as u64));
        let mut faults = 0;
        while faults < 5 {
            tick.next().await;
            let at = Instant::now();
            // two readings half a period of 100 Hz lamp flicker apart cancel it
            let (mut lux, mut over) = (0.0, false);
            for k in 0..2 {
                Timer::at(at + Duration::from_micros(k * 5_000)).await;
                match part.read().await { Ok(l) => { lux += l.lux / 2.0; over |= l.over; faults = 0; } Err(_) => { faults += 1; over = true; } }
            }
            TOOK_US.store(at.elapsed().as_micros() as u32, Relaxed);
            n += 1;
            if over { samples.clear(); } else {
                if samples.is_empty() { first = at; }
                let _ = samples.push(scale.put(lux));
                sum += lux; count += 1;
                if samples.len() == PACKET { send(first, Message::Wave { what: LIGHT, period_us: WAVE_US, samples: core::mem::take(&mut samples) }); }
            }
            if n % 25 == 0 {
                let validity = if count > 0 { Validity::Valid } else { Validity::Invalid };
                let milli = if count > 0 { (sum / count as f32 * 1_000.0) as i32 } else { 0 };
                MILLILUX.store(milli as u32, Relaxed);
                send(at, Message::Value { what: LIGHT, validity, milli });
                (sum, count) = (0.0, 0);
            }
        }
        // it stopped answering: tell so and look for it again
        bus = part.release();
    }
}

#[gatt_server]
struct Server { hub: HubService }
#[gatt_service(uuid = "5c0a0001-69d2-4f0e-9b57-1f3a8c26d4e1")]
struct HubService {
    #[characteristic(uuid = "5c0a0002-69d2-4f0e-9b57-1f3a8c26d4e1", read)]
    session: [u8; 17],
    #[characteristic(uuid = "5c0a0003-69d2-4f0e-9b57-1f3a8c26d4e1", write)]
    proof: heapless::Vec<u8, 32>,
    #[characteristic(uuid = "5c0a0004-69d2-4f0e-9b57-1f3a8c26d4e1", notify)]
    data: heapless::Vec<u8, 128>,
}

#[embassy_executor::task]
async fn ble_task(bt: cyw43::bluetooth::BtDriver<'static>, me: Identity) -> ! {
    let controller: ExternalController<_, 10> = ExternalController::new(bt);
    let mut resources: HostResources<DefaultPacketPool, 1, 4> = HostResources::new();
    let mut address = me.address;
    address.reverse();
    let stack = trouble_host::new(controller, &mut resources).set_random_address(Address::random(address)).set_random_generator_seed(&mut RoscRng);
    stack.set_io_capabilities(IoCapabilities::NoInputNoOutput);
    let Host { mut peripheral, mut runner, .. } = stack.build();
    let server = Server::new_with_config(GapConfig::Peripheral(PeripheralConfig { name: NAME, appearance: &appearance::UNKNOWN })).unwrap();
    let mut adv = [0u8; 31];
    let len = AdStructure::encode_slice(&[AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED), AdStructure::CompleteLocalName(NAME.as_bytes())], &mut adv).unwrap_or(0);
    let serve = async {
        loop {
            STATE.store(1, Relaxed);
            let Ok(a) = peripheral.advertise(&Default::default(), Advertisement::ConnectableScannableUndirected { adv_data: &adv[..len], scan_data: &[] }).await else { Timer::after_millis(50).await; continue }; // the beacon is still ending
            let Ok(conn) = a.accept().await else { continue };
            let Ok(conn) = conn.with_attribute_server(&server) else { continue };
            STATE.store(2, Relaxed);
            let _ = conn.raw().set_bondable(false); // for this session only
            let mut number = [0u8; 16];
            RoscRng.fill_bytes(&mut number);
            let mut hello = [VERSION; 17];
            hello[1..].copy_from_slice(&number);
            let _ = server.set(&server.hub.session, &hello);
            // a hub that does not prove itself in time does not keep the sensor from another
            if let Ok(Some(session)) = with_timeout(Duration::from_secs(20), prove(&server, &conn, &me.key, &number)).await {
                STATE.store(3, Relaxed);
                STOP.reset();
                let word = session.is_sealed().then(|| session.stop());
                // seen also while in use, though not to be connected to: another hub held against it can ask for it
                let beacon = async {
                    let often = AdvertisementParameters { interval_min: Duration::from_millis(150), interval_max: Duration::from_millis(200), ..Default::default() };
                    loop {
                        match peripheral.advertise(&often, Advertisement::NonconnectableNonscannableUndirected { adv_data: &adv[..len] }).await {
                            Ok(_on) => core::future::pending::<()>().await,
                            Err(_) => { NO_BEACON.fetch_add(1, Relaxed); Timer::after_secs(1).await; }
                        }
                    }
                };
                // the hub has gone: at once to be found again
                if let First(()) = select3(events(&server, &conn, word), give(&server, &conn, session), beacon).await { continue; }
                if let Ok(()) = with_timeout(Duration::from_secs(1), events(&server, &conn, None)).await { continue; }
            } else { REFUSED.fetch_add(1, Relaxed); let _ = with_timeout(Duration::from_millis(300), events(&server, &conn, None)).await; } // the refusal goes out first
            conn.raw().disconnect();
            let _ = with_timeout(Duration::from_secs(2), events(&server, &conn, None)).await;
        }
    };
    let run = async { loop { let _ = runner.run().await; Timer::after_secs(1).await; } };
    join(run, serve).await;
    unreachable!()
}

/// Until the hub has written a right proof: over an encrypted link, or for a sealed session, which needs none. `None`: a wrong one, or the link ended.
async fn prove(server: &Server<'_>, conn: &GattConnection<'_, '_, DefaultPacketPool>, key: &[u8; 16], number: &[u8; 16]) -> Option<Session> {
    loop {
        match conn.next().await {
            GattConnectionEvent::Disconnected { .. } => return None,
            GattConnectionEvent::Gatt { event } => {
                let (mut answer, mut early) = (None, false);
                if let GattEvent::Write(w) = &event && w.handle() == server.hub.proof.handle {
                    let private = matches!(conn.raw().security_level(), Ok(l) if l != SecurityLevel::NoEncryption);
                    let (sealed, open) = (Session::accept_sealed(key, number, w.data()), Session::accept(key, number, w.data()));
                    early = open.is_some() && !private;
                    answer = Some(sealed.or(open));
                }
                if early { if let Ok(r) = event.reject(AttErrorCode::INSUFFICIENT_ENCRYPTION) { r.send().await; } continue; }
                match answer {
                    // not one of the codes at which a telephone asks its owner about pairing
                    Some(None) => { if let Ok(r) = event.reject(AttErrorCode::VALUE_NOT_ALLOWED) { r.send().await; } return None; }
                    a => { if let Ok(r) = event.accept() { r.send().await; } if let Some(s) = a { return s; } }
                }
            }
            _ => {}
        }
    }
}
/// Until the link has ended.
async fn events(server: &Server<'_>, conn: &GattConnection<'_, '_, DefaultPacketPool>, sealed: Option<[u8; 16]>) {
    loop {
        match conn.next().await {
            GattConnectionEvent::Disconnected { .. } => return,
            GattConnectionEvent::Gatt { event } => {
                let stop = matches!(&event, GattEvent::Write(w) if w.handle() == server.hub.proof.handle && match &sealed { Some(s) => w.data() == s, None => w.data() == sensor_proto::STOP });
                if let Ok(r) = event.accept() { r.send().await; }
                if stop { STOP.signal(()); }
            }
            _ => {}
        }
    }
}
async fn give(server: &Server<'_>, conn: &GattConnection<'_, '_, DefaultPacketPool>, mut session: Session) {
    let mut behind = true; // until what had waited has been sent
    loop {
        let Either::First((at, m)) = select(OUT.receive(), STOP.wait()).await else { return };
        let age = at.elapsed();
        behind &= age > Duration::from_millis(150);
        if age > if behind { OLDEST } else { LATE } { continue; }
        let packet = session.seal(&m, at.elapsed().as_millis().min(u16::MAX as u64) as u16);
        if server.hub.data.notify(conn, &packet).await.is_err() { return; }
        SENT.fetch_add(1, Relaxed);
    }
}

/// A restart in the middle of a reading leaves the light sensor holding the data line, and the bus dead until the power goes.
/// Clock pulses let it finish its byte; then a stop.
async fn free_bus(mut clock: OutputOpenDrain<'_>, mut data: OutputOpenDrain<'_>) {
    for _ in 0..9 {
        clock.set_low(); Timer::after_micros(10).await;
        clock.set_high(); Timer::after_micros(10).await;
    }
    clock.set_low(); data.set_low(); Timer::after_micros(10).await;
    clock.set_high(); Timer::after_micros(10).await;
    data.set_high(); Timer::after_micros(10).await;
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // 200 MHz is within the chip's rating at 1.15 V: a link that comes back waits a second for the pairing's arithmetic
    let mut clocks = embassy_rp::clocks::ClockConfig::system_freq(200_000_000).unwrap();
    clocks.core_voltage = embassy_rp::clocks::CoreVoltage::V1_15;
    let mut p = embassy_rp::init(embassy_rp::config::Config::new(clocks));
    let mut dog = Watchdog::new(p.WATCHDOG);
    dog.start(Duration::from_secs(8));
    let me = identity();


    free_bus(OutputOpenDrain::new(p.PIN_5.reborrow(), Level::High), OutputOpenDrain::new(p.PIN_4.reborrow(), Level::High)).await;

    let fw = cyw43::aligned_bytes!(concat!(env!("OUT_DIR"), "/43439A0.bin"));
    let clm = cyw43::aligned_bytes!(concat!(env!("OUT_DIR"), "/43439A0_clm.bin"));
    let nvram = cyw43::aligned_bytes!(concat!(env!("OUT_DIR"), "/nvram_rp2040.bin"));
    let btfw = cyw43::aligned_bytes!(concat!(env!("OUT_DIR"), "/43439A0_btfw.bin"));
    let mut pio = pio::Pio::new(p.PIO0, Irqs);
    let spi = radio_spi::RadioSpi::new(&mut pio.common, pio.sm0, 3, pio.irq0, Output::new(p.PIN_25, Level::High), p.PIN_24, p.PIN_29, dma::Channel::new(p.DMA_CH0, Irqs));
    static RADIO: StaticCell<cyw43::State> = StaticCell::new();
    let (_net, bt, mut control, runner) = cyw43::new_with_bluetooth(RADIO.init(cyw43::State::new()), Output::new(p.PIN_23, Level::Low), spi, fw, btfw, nvram).await;
    spawner.spawn(radio_task(runner).unwrap());
    dog.feed(Duration::from_secs(8));
    control.init(clm).await;
    control.set_power_management(cyw43::PowerManagementMode::None).await;
    spawner.spawn(led_task(control).unwrap());
    // only now: it would take time from the radio's start, which the watchdog limits
    let mut bus = i2c::Config::default();
    bus.frequency = 400_000;
    interrupt::SWI_IRQ_0.set_priority(Priority::P3); // after the radio's and USB's
    MEASURING.start(interrupt::SWI_IRQ_0).spawn(measure_task(i2c::I2c::new_blocking(p.I2C0, p.PIN_5, p.PIN_4, bus)).unwrap());
    if let Some(me) = me { spawner.spawn(ble_task(bt, me).unwrap()); }

    let mut config = embassy_usb::Config::new(0x2e8a, 0x000a);
    config.manufacturer = Some("imxCraft");
    config.product = Some(NAME);
    let (mut a, mut b, mut c) = ([0u8; 128], [0u8; 16], [0u8; 64]);
    let mut state = cdc_acm::State::new();
    let mut builder = embassy_usb::Builder::new(usb::Driver::new(p.USB, Irqs), config, &mut a, &mut b, &mut [], &mut c);
    let (mut tx, mut rx, line) = CdcAcmClass::new(&mut builder, &mut state, 64).split_with_control();
    let mut port = builder.build();
    let talk = async {
        let mut tick = Ticker::every(Duration::from_secs(1));
        let mut buf = [0u8; 64];
        loop {
            match select3(tick.next(), rx.read_packet(&mut buf), line.control_changed()).await {
                First(()) => {
                    dog.feed(Duration::from_secs(8));
                    let mut s = heapless::String::<192>::new();
                    let lux = MILLILUX.load(Relaxed);
                    let _ = write!(s, "{} s, {}, light sensor {}, {}.{:03} lx, reading {} us, sent {}, refused {}, beacon failed {}\r\n", Instant::now().as_secs(),
                        ["no label", "waiting for a hub", "connected", "paired"][STATE.load(Relaxed) as usize & 3], if SENSOR.load(Relaxed) { "ok" } else { "missing" },
                        lux / 1_000, lux % 1_000, TOOK_US.load(Relaxed), SENT.load(Relaxed), REFUSED.load(Relaxed), NO_BEACON.load(Relaxed));
                    if tx.dtr() { let _ = with_timeout(Duration::from_millis(200), async { for p in s.as_bytes().chunks(63) { if tx.write_packet(p).await.is_err() { break; } } }).await; }
                }
                Second(Ok(n)) if buf[..n].starts_with(b"bootsel") => rom_data::reset_to_usb_boot(0, 0),
                Second(Err(_)) => { select(rx.wait_connection(), Timer::after_millis(200)).await; }
                Third(()) if rx.line_coding().data_rate() == 1_200 => rom_data::reset_to_usb_boot(0, 0),
                _ => {}
            }
        }
    };
    join(port.run(), talk).await;
}

/// A restart; the watchdog does the same for a program that hangs.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { cortex_m::peripheral::SCB::sys_reset() }
