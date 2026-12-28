# imxCraft

Development platform for small instruments on i.MX boards with Debian, and a demo monitor on top of it. Read `README.md`
first; `docs/requirements.md` is the specification, and its numbers (ALM-07, UI-02 ...) appear in code and tests.

## Rules that must not be broken

- **A demonstration, and a neutral one.** Banner on every screen, no claim of compliance with a standard. Examples, tests and pictures here measure
  a greenhouse or a workbench, never a person: nobody should build a health monitor from this and trust it.
- No program knows a quantity by name. Names, units, limits, texts and scenarios are in the profile (`profiles/greenhouse.json`, crate `profile`); a private
  instrument keeps its own profile in its own repository.
- The alarm engine (`hub-core`) has no dependencies and no `unsafe`. The screen computes no alarms.
- An AI agent can never silence, pause, acknowledge or change an alarm. Three layers hold this: no such tool in `mcpd`, refusal in
  `hubd`, refusal in the engine. Do not weaken one because the others exist. A new tool changes the test `only_the_allowed_tools_exist` on purpose.
- An update never starts while a sensor is paired, and never on an agent's word. `hubd` and the updater each look for themselves; keep both.
- A value without validity and age does not reach the screen. Never fill a gap with the last value.
- No customer's protocol, firmware, name or board file in this repository. A radio or board adapter is a separate program
  (`skills/connect-radio-module`); device trees and drivers of one board live in that board's own repository.

## Work

    cargo test --workspace
    sh deploy/deploy.sh root@BOARD && python3 deploy/mcp-check.py BOARD

| Crate | Does |
|---|---|
| `hub-core` | model, validity, alarm state machine |
| `profile` | what is measured: reads and checks the profile file, gives rules, texts and places on the screen |
| `hub-sim` | repeatable measurements and scenarios of a profile |
| `hub-ipc` | messages: `ui.sock`, `agent.sock`, `source.sock`, `view.sock` (looks only) |
| `hubd` | owns values, alarms, sound, log |
| `panel` | framebuffer, touch, traces without a GPU |
| `monitor-ui` | the screen (Slint) |
| `mcpd` | MCP server for AI agents |
| `sensor-proto`, `sensor-link` | a Bluetooth sensor's protocol; pairing by the label's QR code and the board's camera, measurements to `hubd` |
| `sensors/pico-w` (own workspace) | the sensor itself, on a Raspberry Pi Pico W; `boot` in it is its boot loader and the map of its flash |
| `firmware` | the signed file of a sensor's or radio board's program; `pairing::program` changes it, for board and telephone |
| `hub-link`, `server` (own workspace), `monitor-web` | the screen live in a browser, remote use of a hub and the measurements in PostgreSQL: `server/README.md`; `server/try.mjs` runs it without hardware |
| `hub`, `pairing` | what a board and a telephone do alike: whose values count, the alarm's tones; ties of tags, handover, nearness |
| `hub-phone` | the whole hub as one web page for a telephone's app, which lends its radio: `phone/README.md` |
| `updater` | signed updates: two versions side by side, a trial, the way back. Judges what it installs, so it is not in the packages: skill `update-boards` |
| `display-bench` | drawing benchmark |

Skills for the usual tasks are in `skills/`. Look at a rendered or real screen before saying that a visual change works.
Not done yet: trends on screen, changing limits on the device, day theme, reference pictures, delay from condition to sound,
fuzzing of adapters, updates of the system itself (kernel, Debian).
