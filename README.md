# imxCraft

[imxCraft](https://hardcraft.ai/imxcraft/) is part of [Hardcraft](https://hardcraft.ai): open bench tools for embedded developers, designed with AI.

A development platform for small instruments on NXP i.MX boards running plain Debian (armhf): one static Rust
binary per program, no GPU, no C toolchain on the build machine. Targets: i.MX7 (Cortex-A7), i.MX6ULL (Cortex-A7),
i.MX53 (Cortex-A8). Early work: the image builder and the demo monitor run on a real i.MX7 board; the i.MX6ULL image has so far
only been started in an emulator, and i.MX53 has not been tried.

**This is a demonstration.** The monitor watches a greenhouse that does not exist, to exercise the platform. It has not been tested
or approved for any use where a wrong or missing alarm could harm somebody, and it claims no compliance with any standard.

i.MX is a trademark of NXP. This project is independent of NXP and not endorsed by it.

## What is here

| | |
|---|---|
| [`image/`](image/README.md) | builds a Debian image for a board from a small board directory, without root, and tries it in QEMU |
| `crates/panel` | display, touch and live traces without a GPU, on Slint's software renderer |
| `crates/` (others), `deploy/` | the demo monitor: alarm engine, simulator, screen, MCP server for AI agents |
| [`sensors/pico-w`](sensors/pico-w/) | a wireless sensor in Rust, paired by showing its QR label to the hub's camera |
| [`skills/`](skills/) | instructions with which an AI agent builds images, saves power, designs and checks screens |
| [`profiles/`](profiles/) | what the monitor measures: quantities, limits, texts, simulated scenarios, in one file |
| [`docs/requirements.md`](docs/requirements.md) | the rules that the numbers in code and tests refer to |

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

`sh deploy/deploy.sh root@board [profile.json]` builds and installs two services. Out of the box it is a greenhouse with air, soil,
humidity and light. **What is measured is not in the code:** another profile makes it another instrument, and `hubd --check profile.json` tells
which alarms its scenarios give and when, on any computer.

- **Without a sensor nothing is measured, and nothing is made up in its place.** The screen says so, goes dark in 20 seconds, and the board sends
  its server one line in 30 seconds. A touch, a tag or a sensor lights it. To try the monitor without sensors, turn the simulator on:
  `echo HUBD_SOURCE=auto > /etc/default/hubd; systemctl restart hubd`.
- `hubd` owns values, limits, alarm engine, alarm sound and log. It runs on without a screen, and raises an alarm if
  the screen stops answering for two seconds.
- `monitor-ui` shows what `hubd` says and sends touches back. With the simulator, tap the top banner for the next scenario.
- `hubctl state | scenario ID | watch 20 | ack ID` on the board uses an agent's rights: it may read and start
  simulator scenarios; acknowledging is refused.

## AI interface

`mcpd` is an MCP server that an agent starts over SSH as user `imxagent`; `.mcp.json` is ready for Claude Code (set
`IMX_BOARD` to the board's address). The agent reads values, trends, alarms and the screen, shows labelled text, points at a
button, proposes a note that a person decides by touch, and starts scenarios when the simulator is on. It cannot silence, pause,
acknowledge or change an alarm. Touching the status row switches agents off and on. Every request is in
`/var/log/imxcraft-alarms.log`.

## Updates without a cable

A signed package is offered on the board's screen, installed beside the version in use when the person says yes, and taken back by itself if
it does not work. Not while a sensor is paired; the power may go at any moment. How: [`skills/update-boards`](skills/update-boards/SKILL.md).

## What it is made of, and what is known about it

`tools/bom.py make` writes a bill of materials (CycloneDX) of what is in a program, `tools/bom.py check` asks [OSV.dev](https://osv.dev)
about every part of it, of a `Cargo.lock` or of a lean image's package list. `deploy/release.sh` writes one beside each update package, the image
builder one beside each lean image. What is known and passed over is in `tools/accepted.txt` with the reason. `.forgejo/workflows/known.yml`
checks every morning.

## Your own sensors

`hubd --source sensors` (the service's setting) takes measurements from a separate program over a socket; `examples/adapter.py` is the smallest one.

Crates: `hub-core` (model and alarm engine, no dependencies), `profile`, `hub-sim` (repeatable measurements), `hub-ipc` (messages),
`panel` (display, touch, traces). Both services together with everything else on the board: 2.4 % of the two i.MX7
cores during a high alarm, about 2 MB of memory. Not measured: delay from condition to sound, alarm lamp hardware.

## Licences

Code: Apache-2.0. Slint is used under GPLv3, so a distributed binary that contains it is GPLv3 as a whole.
Font B612: SIL Open Font License, `fonts/OFL.txt`.
