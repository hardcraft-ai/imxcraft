---
name: save-power
description: Turn on clock scaling and suspend-to-RAM on an i.MX board running Debian, test them step by step without losing the board, and say honestly what is saved. Use when the user asks about battery life, power, clock speed, sleep, standby, waking by touch or timer, or when a board runs at a fixed clock.
---

# Save power

Start with the display: on a small instrument it can take more than everything else together. Then three separate things in this order; each works without the next.

| What | Needs | Saves |
|---|---|---|
| Dimming and turning off the display | a backlight in `/sys/class/backlight` | most of all; see below |
| Clock and voltage scaling | the core supply in the device tree | some core power, at any load |
| Suspend to RAM | firmware with PSCI `SYSTEM_SUSPEND`, a wake source | nearly everything, but nothing runs |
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

## Clock scaling

1. `ls /sys/devices/system/cpu/cpufreq/`. Empty on i.MX7 or i.MX6ULL usually means that `cpu-supply` is missing.
2. Find which regulator feeds the cores from the schematic or the maker's device tree. Never guess: a wrong rail can destroy the board.
3. Describe that rail with minimum and maximum equal to what the operating points need, `regulator-always-on` and `regulator-boot-on`; add `cpu-supply`. Leave other rails out if they are not known. A lower maximum also rules out the fastest operating point.
4. Check `scaling_available_frequencies`, the regulator's `microvolts` when idle and when loaded, and `stats/time_in_state` over 10 s.

## Suspend

1. `cat /sys/power/mem_sleep` must show `deep`. Have a watchdog open and a way to cold start the board before the first try.
2. Step through `/sys/power/pm_test`: `freezer`, `devices`, `platform`, `processors`, `core`, then `none`. Run it as a service that logs to disk with `sync`: the network is gone while the board sleeps.
3. Wake with `rtcwake -m mem -s 25`. Each test step waits 5 s, so a shorter alarm aborts the next step with "Wakeup pending".
4. Measure resume time with `pm_print_times` **off**: its lines on a serial console take seconds.
5. Wake by touch: `wakeup-source` and a **level** interrupt in the device tree. An edge is lost while clocks are stopped.
6. Disconnect Wi-Fi before sleep and reconnect after it (a script in `/usr/lib/systemd/system-sleep/`, run by `systemctl suspend`). A connection cut by sleep counts as a failure, and the access point ends up on `wpa_supplicant`'s ignore list for minutes.
7. Afterwards check screen, touch, sound, network and the alarm log.

**A monitor that raises alarms must not suspend while it monitors.** Dim the display instead, and let suspend be a state that a person chooses.

## Battery on the screen

A small program of the board's own reads the gauge and writes `/run/imxcraft/battery.json` whole (write aside, then rename) every 10 s:
`{"percent": 84, "charging": false, "minutes_left": 408}`; `minutes_left` is null when unknown. `hubd` ignores a file older than a minute, so a dead gauge
leaves an empty place, not an old number. Agents see it in `get_device_status`.

## What to say

CPU load is not power. Memory, buses, display and radio run regardless of load. Do not turn a load figure into battery life; measure current first.

Done when: scaling moves with load, ten suspends in a row resume, a cold start works afterwards, and the numbers you report say whether they were measured or estimated.
