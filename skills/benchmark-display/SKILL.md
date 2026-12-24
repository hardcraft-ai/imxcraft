---
name: benchmark-display
description: Measure how smoothly a board without a GPU draws the instrument screen - frames per second, frame gaps, work per frame, CPU and memory with display-bench, on one core and under load - and record it next to earlier results. Use for a new board or display, after changes to drawing, or when the user asks whether a board is fast enough.
---

# Benchmark display

    cargo build --release -p display-bench --target armv7-unknown-linux-musleabihf
    scp .../release/display-bench root@BOARD:/usr/local/bin/
    ssh root@BOARD 'systemctl stop monitor-ui; display-bench 12; systemctl start monitor-ui'

hubd raises its "screen does not answer" alarm meanwhile, with sound; stop it too if that disturbs.

Runs: plain; one core (`echo 0 > /sys/devices/system/cpu/cpu1/online`, set back to 1); with a busy loop on the same core (`taskset -c 0`). Look at the screen as well: numbers cannot see tearing.

| Limit | Two cores | One core |
|---|---|---|
| frames/s | 60 | 30 |
| frame gap p99 | 16.7 ms | 33 ms |
| CPU | half a core | 60 % |

Add a row to the table in `README.md` with board, kernel and date. Report a miss as a miss.
