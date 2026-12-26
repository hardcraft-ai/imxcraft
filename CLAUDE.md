# imxCraft

Development platform for small instruments on i.MX boards with Debian, and a demo monitor on top of it. Read `README.md`
first; `docs/requirements.fi.md` (Finnish) is the specification, and its numbers (ALM-07, UI-02 ...) appear in code and tests.

## Rules that must not be broken

- **Not a medical device.** Banner on every screen, simulated or test data, no claim of compliance with a standard.
- The alarm engine (`vitals-core`) has no dependencies and no `unsafe`. The screen computes no alarms.
- An AI agent can never silence, pause, acknowledge or change an alarm. Three layers hold this: no such tool in `mcpd`, refusal in
  `hubd`, refusal in the engine. Do not weaken one because the others exist. A new tool changes the test `only_the_allowed_tools_exist` on purpose.
- A value without validity and age does not reach the screen. Never fill a gap with the last value.
- No customer's protocol, firmware, name or board file in this repository. A radio or board adapter is a separate program
  (`skills/connect-radio-module`); device trees and drivers of one board live in that board's own repository.

## Work

    cargo test --workspace
    sh deploy/deploy.sh root@BOARD && python3 deploy/mcp-check.py BOARD

| Crate | Does |
|---|---|
| `vitals-core` | model, validity, alarm state machine |
| `vitals-sim` | repeatable patient and scenarios |
| `hub-ipc` | messages: `ui.sock`, `agent.sock`, `source.sock`, `view.sock` (looks only) |
| `hubd` | owns values, alarms, sound, log |
| `panel` | framebuffer, touch, traces without a GPU |
| `monitor-ui` | the screen (Slint) |
| `mcpd` | MCP server for AI agents |
| `sensor-proto`, `sensor-link` | a Bluetooth sensor's protocol; pairing by the label's QR code and the board's camera, measurements to `hubd` |
| `sensors/pico-w` (own workspace) | the sensor itself, on a Raspberry Pi Pico W |
| `hub-link`, `server` (own workspace), `monitor-web` | the screen live in a browser and the measurements in PostgreSQL: `server/README.md` |
| `display-bench` | drawing benchmark |

Skills for the usual tasks are in `skills/`. Look at a rendered or real screen before saying that a visual change works.
Not done yet: trends on screen, changing limits on the device, day theme, reference pictures, delay from condition to sound,
fuzzing of adapters, signed updates.
