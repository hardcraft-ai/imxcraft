---
name: save-power
description: Turn on clock scaling and suspend-to-RAM on an i.MX board running Debian, test them step by step without losing the board, and say honestly what is saved. Use when the user asks about battery life, power, clock speed, sleep, standby, waking by touch or timer, a Cortex-M4 that works while Linux sleeps, or when a board runs at a fixed clock.
---

# Save power

Start with the display: on a small instrument it can take more than everything else together. Then three separate things in this order; each works without the next.

| What | Needs | Saves |
|---|---|---|
| Dimming and turning off the display | a backlight in `/sys/class/backlight` | most of all; see below |
| Clock and voltage scaling | the core supply in the device tree | some core power, at any load |
| Buses at rest (i.MX 7) | the kernel module `modules/imx7-rest` | a fifth of the power of a board that is awake with little to do |
| Suspend to RAM | firmware with PSCI `SYSTEM_SUSPEND`, a wake source | nearly everything; only a Cortex-M4 can go on |
| Deep idle between tasks | kernel with `CONFIG_CPU_IDLE`; Debian's armhf kernel has it **off** | core leakage; needs an own kernel |

## Display

`monitor-ui` does it: `--dim-after 60` halves the backlight, `--off-after 300` turns off lamp, panel and display controller, both counted in seconds
without a touch; 0 = never. It goes dark **only on battery and only when no alarm condition lasts**. An alarm that nobody has acknowledged, a silent hub,
a notice or a question to the person lights it at once. A touch in the dark only wakes: it presses nothing, since nobody could see what was under it.

Measured on one i.MX7Dual instrument with a 3.7" panel, on battery with Wi-Fi on:

| | mW |
|---|---|
| full backlight | 1190 |
| 4/7 of the steps | 750 |
| lamp off, picture still sent to the panel | 660 |
| panel and display controller off too | 560 |
| Wi-Fi off as well, nothing running | 400 |

Drawing the picture cost 7 mW, the second core nothing measurable. Measure your own board one step at a time, 25 s to settle and 30 s to average.

## Radio

A Wi-Fi chip in power save sleeps only between packets, and wakes for each one. Count before guessing: `/proc/interrupts` (the chip's line and its SDIO host)
and `/sys/class/net/wlan0/statistics/tx_packets` over 10 s, once as it is and once with each of your own senders stopped.

Measured on the same instrument: `hub-link` passed 61 lines a second to the server, one packet each, and the chip's power-save timeout was 16 ms, so
the radio never slept (73 interrupts a second from the chip, 314 from its SDIO host; 9 and 49 with the service stopped). Now the server tells in its
ping whether a page is open, and with none the lines go in one burst a second: 23 and 103 interrupts a second, nothing left out.
What that is in milliwatts has to be measured on battery; the whole Wi-Fi was 100 mW of 500 here.

The same goes for anything periodic of your own: gather, then send. Latency is worth paying for only while somebody looks.

## Clock scaling

1. `ls /sys/devices/system/cpu/cpufreq/`. Empty on i.MX7 or i.MX6ULL usually means that `cpu-supply` is missing.
2. Find which regulator feeds the cores from the schematic or the maker's device tree. Never guess: a wrong rail can destroy the board.
3. Describe that rail with minimum and maximum equal to what the operating points need, `regulator-always-on` and `regulator-boot-on`; add `cpu-supply`. Leave other rails out if they are not known. A lower maximum also rules out the fastest operating point.
4. Check `scaling_available_frequencies`, the regulator's `microvolts` when idle and when loaded, and `stats/time_in_state` over 10 s.

## Buses at rest (i.MX 7)

Mainline Linux has no bus frequency driver for the i.MX 7: the main AXI bus runs at 332 MHz and AHB at 135 MHz whatever the board does. Computing and
memory do not use them, only what moves data through them. `modules/imx7-rest` (through the kernel's clock framework) takes AHB from the 24 MHz
oscillator and slows main AXI down as far as the display allows, tells the memory controller to put the memory into self-refresh and power-down by
itself between uses and to stop its clock meanwhile, and after every suspend gives the PLLs that the suspend left running back to Linux:

    echo 1 > /sys/kernel/imx7_rest/rest      # 0 = as they were
    cat /sys/kernel/imx7_rest/lit            # 1 = a display is on, and main AXI stays fast enough for it
    cat /sys/kernel/imx7_rest/camera         # 1 = a camera's receiver runs, and main AXI is at full speed

**A display fetches its picture through main AXI.** With AXI from the oscillator a 480 x 800 panel showed stripes instead of the picture, and nothing in
the kernel log said so. AHB at 24 MHz did no harm, and with AXI at 41 MHz or more the picture was whole, also while the eMMC and Wi-Fi moved data. So
the module has two levels of rest: with a display on, AXI stays on its own source divided by 4 (83 MHz, `axi_div=`); with none, it runs from the
oscillator. It hears of the display from the frame buffer's blanking (`FBIOBLANK`, `/sys/class/graphics/fb0/blank`), which is how `monitor-ui`
turns the display off and on; a program that drives the display some other way writes `lit` itself. The step down without a display is worth
14 mW here, all of it between 83 and 41 MHz (table below).

**A camera needs main AXI at full speed.** With AXI at 83 MHz, and at 166 MHz too, every 640 x 480 picture from a MIPI CSI-2 sensor was noise, a
third of the frames were lost (85 and 108 in five seconds instead of 126) and the kernel log had only the receiver's `Lost Frame Start Error`
count; AHB from the oscillator and the memory at rest did no harm. The module makes its own device a supplier of the CSI-2 receiver (a device
link with runtime PM), so the kernel wakes it just before the receiver each time a program starts the camera and lets it rest when the camera
stops. AXI is at full speed in between, with a display on or off, and nothing in the camera's driver or the program changes.

Measured on one i.MX7Dual instrument with LPDDR3, on battery, 75 s averages taken in turns:

| | as it was | at rest |
|---|---|---|
| services running, display off | 568, 576 mW | 444, 448 mW |
| services running, display dimmed, picture whole | 840, 852 | 719, 723 |
| of that the memory's own rest (self-refresh 13, power-down 3, its clock stopped 15) | | 31 mW |
| after a suspend: the PLLs for Ethernet, sound and video left running | 20-27 mW more | as before the suspend |
| 300 MB memory copy | 0.26 s | 0.29 s |
| a 5 s computing loop | 4.91 s | 5.08 s |
| a program read cold from the eMMC (AXI and AHB at 24 MHz) | 0.19 s | 0.39 s |

Where the clocks' share goes, display off and the memory at rest in every row:

| main AXI / AHB | mW |
|---|---|
| 332 / 135 MHz | 572 |
| 83 / 24 | 462 |
| 41.5 / 24 | 448 |
| 24 / 24 (a picture breaks) | 448 |

Halving the clock of the cores saved 12 mW, a quarter and an eighth no more: an idle core stops its own clock. The switch is where the power is.

1. Copy `modules/imx7-rest` into the board's `modules/` and name it in its `dkms.conf` and in `MODULES` of `lean.conf`; `rest.service` switches it on 15 s
   after the application, so that the start reads the eMMC at full speed. Switch it off for an update that writes much.
2. Before trusting it on another board: `clk_summary` must show `ahb_root_clk` at 24 MHz at rest, `main_axi_root_clk` at 83 MHz with the display on
   and 24 MHz with it off, and both back at their old rates after, with every service still running. Then **look at the display** at rest, or have a
   camera look: after a start, after the display has gone off and come on, after a suspend, and while something reads and writes the disk and the
   network. **Take a picture with the camera** at rest, with the display on and off and after a suspend: `camera` must read 1 and
   `main_axi_root_clk` its full rate while the camera runs, and the picture must show what is in front of it. Play a sound and run a suspend
   with it on.
3. Through a suspend the buses are from the oscillator in any case, from the moment the devices are down until just before they come up, so that
   a display is never fed from a slow bus. That matters with a Cortex-M4 that keeps a PLL on (below).

Traps met on the way:
- **Power figures do not tell whether a picture is whole.** The first version took AXI to 24 MHz with the display on: a night of measurements looked
  fine, the kernel log was clean, and the panel showed stripes until somebody looked at it.
- **Everything that moves pictures or sound through the buses has to be tried, not only what is on at the time.** The second version kept the
  display whole and broke the camera, which nobody had started that day; the person who paired a sensor by its label found it.
- A clock number that the driver does not use (`IMX7D_AHB_CHANNEL_ROOT_CLK`) comes back as no clock at all, and every call on that succeeds without doing
  anything: check the names the module logs when it loads.
- **A board measures differently before and after its first sleep.** The boot loader's PSCI code writes the memory controller's `PWRCTL` on the way into
  and out of suspend, and the first suspend sets the OVERRIDE bits of the PLLs (`CCM_ANALOG`, 0x30360000), after which the PLLs that Linux has powered
  down run again. Compare a state before and after one timed sleep, and read those registers both times.
- Read only registers that exist. `devmem` on a reserved address of the memory controller gives an imprecise bus fault, which can land in the kernel
  instead of the reading program; the watchdog had to start the board twice.

## Suspend

1. `cat /sys/power/mem_sleep` must show `deep`. Have a watchdog open and a way to cold start the board before the first try.
2. Step through `/sys/power/pm_test`: `freezer`, `devices`, `platform`, `processors`, `core`, then `none`. Run it as a service that logs to disk with `sync`: the network is gone while the board sleeps.
3. Wake with `rtcwake -m mem -s 25`. Each test step waits 5 s, so a shorter alarm aborts the next step with "Wakeup pending".
4. Measure resume time with `pm_print_times` **off**: its lines on a serial console take seconds.
5. Wake by touch: `wakeup-source` and a **level** interrupt in the device tree. An edge is lost while clocks are stopped.
6. Disconnect Wi-Fi before sleep and reconnect after it (a script in `/usr/lib/systemd/system-sleep/`, run by `systemctl suspend` or `systemctl start suspend.target`; a lean root has only the latter). A connection cut by sleep counts as a failure, and the access point ends up on `wpa_supplicant`'s ignore list for minutes.
7. Afterwards check screen, touch, sound, network and the alarm log.

**A monitor that raises alarms must not suspend while it monitors.** Dim the display instead, and let suspend be a state that a person chooses.

## Work while Linux sleeps: the Cortex-M4 of the i.MX 7

The small core can keep a serial link or a timer going while the big ones and the memory are down. The library in `m4/` does the hard parts:

1. Call `power::outlive_linux()` first in `m4_main`, before any port is opened. It gives the core its own clock domain, marks its clocks as needed there and
   takes the core into the chip's decision to sleep. The order matters: the clock controller silently ignores a core that writes for another domain.
   Of the PLLs it keeps the system PLL only; `power::keep_pll` adds one for a program that needs it. **A PLL kept on runs everything behind it through
   the sleep**, because Linux marks its own clock gates as needed always.
2. Give each UART, GPT, PWM, SAI, WDOG, SIM and ENET that the M4 uses to it alone: `uart` does so, others through `power::claim`. **A shared one stops when either core
   sleeps.** The sign: registers answer, but bytes stay in the queue.
3. Keep program and data in the core's own memory. A touch of the external memory during sleep stops the core until Linux wakes; `Channel` stays away by itself,
   `power::linux_asleep()` tells.
4. Keep what comes during sleep and hand it over afterwards. `Channel::send` returns false while Linux sleeps.
5. Prove it: load `info`, write `quiet` to `/dev/ttyRPMSG0`, sleep 12 s with `rtcwake -m mem -s 12`. About 1800 rounds = no tick was missed.

Measured on an i.MX7Dual: in 18.0 s, of which Linux was awake 6.1 s, the M4 counted 1801 ticks of 10 ms. In another test it kept a 1 Mbaud
serial link going through 32 s of sleep.

What the sleep costs, from the battery of the same instrument (the M4 asked the gauge every 10 s, where it ran):

| | mA |
|---|---|
| M4 stopped with Linux, nothing kept | 30 |
| M4 running, every PLL kept (as this library did at first) | 99 |
| M4 running, system PLL only (as it does now) | 74 |
| the same with the buses at rest (`imx7-rest`) | 40 |
| without the system PLL's fractional outputs, which the buses at rest do not use | 36 |

Of the 69 mA between the first two rows the system PLL with the buses behind it was 43 and the memory's PLL 19. Find such a share by releasing one group of
PLL outputs at a time from a program that takes its orders over the message channel, a timed sleep for each.

## Battery on the screen

A small program of the board's own reads the gauge and writes `/run/imxcraft/battery.json` whole (write aside, then rename) every 10 s:
`{"percent": 84, "charging": false, "minutes_left": 408}`; `minutes_left` is null when unknown. `hubd` ignores a file older than a minute, so a dead gauge
leaves an empty place, not an old number. Agents see it in `get_device_status`.

## What to say

CPU load is not power. Memory, buses, display and radio run regardless of load. Do not turn a load figure into battery life; measure current first.

Done when: scaling moves with load, ten suspends in a row resume, a cold start works afterwards, and the numbers you report say whether they were measured or estimated.
