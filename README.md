# imxCraft

A development platform for small instruments on NXP i.MX boards running plain Debian (armhf): one static Rust
binary per program, no GPU, no C toolchain on the build machine. Targets: i.MX7 (Cortex-A7), i.MX6ULL (Cortex-A7),
i.MX53 (Cortex-A8). Early work, private until released.

## Build and run

    rustup target add armv7-unknown-linux-musleabihf
    cargo build --release -p display-bench --target armv7-unknown-linux-musleabihf
    scp target/armv7-unknown-linux-musleabihf/release/display-bench root@board:/usr/local/bin/
    ssh root@board display-bench 12

## display-bench

Three sweeping traces, large live numbers and an alarm bar on 480 x 800, drawn by Slint's software renderer into
cached RAM; only changed rows are copied to the display. Measured 2026-12-24 on an i.MX7 Dual (Linux 6.12, 60 Hz):

| Run | Frames/s | Frame gap p99 / max | Work p50 / p99 / max | CPU, one core |
|---|---|---|---|---|
| Both cores | 60.2 | 16.6 / 19.1 ms | 0.15 / 4.0 / 5.8 ms | 2 % |
| One core only | 60.2 | 16.6 / 16.6 ms | 0.15 / 4.0 / 5.7 ms | 2 % |
| One core shared with a busy loop | 60.1 | 20.5 / 33.2 ms | 0.19 / 4.2 / 12.9 ms | 2 % |

Memory 4.3 MB, first frame 24 ms after start, full repaint 10.5 ms. Not yet measured: a real i.MX6ULL or i.MX53,
touch, Slint's own display back ends.

## Demo monitor

`sh deploy/deploy.sh root@board` builds and installs two services. **Simulated data, not for clinical use.**

- `hubd` owns values, limits, alarm engine, alarm sound and log. It runs on without a screen, and raises an alarm if
  the screen stops answering for two seconds.
- `monitor-ui` shows what `hubd` says and sends touches back. Tap the top banner for the next simulated scenario.
- `hubctl state | scenario ID | watch 20 | ack ID` on the board uses an agent's rights: it may read and start
  simulator scenarios; acknowledging is refused.

## AI interface

`mcpd` is an MCP server that an agent starts over SSH as user `imxagent`; `.mcp.json` is ready for Claude Code (set
`IMX_BOARD` to the board's address). The agent reads values, trends, alarms and the screen, shows labelled text, points at a
button, proposes a note that a person decides by touch, and starts simulator scenarios. It cannot silence, pause,
acknowledge or change an alarm. Touching the status row switches agents off and on. Every request is in
`/var/log/imxcraft-alarms.log`.

## Your own sensors

`hubd --source external` takes measurements from a separate program over a socket; `examples/adapter.py` is the smallest one.

Crates: `vitals-core` (model and alarm engine, no dependencies), `vitals-sim` (repeatable patient), `hub-ipc` (messages),
`panel` (display, touch, traces). Both services together with everything else on the board: 2.4 % of the two i.MX7
cores during a high alarm, about 2 MB of memory. Not measured: delay from condition to sound, alarm lamp hardware.

## Licences

Code: Apache-2.0. Slint is used under GPLv3, so a distributed binary that contains it is GPLv3 as a whole.
Font B612: SIL Open Font License, `fonts/OFL.txt`.
