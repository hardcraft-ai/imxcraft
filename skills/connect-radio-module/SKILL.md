---
name: connect-radio-module
description: Connect real measurements to the demo monitor - write a separate adapter program that reads a radio module or helper processor over a serial port and feeds hubd through its source socket, starting from examples/adapter.py, with recording, replay, link state, sensor-off and age of values. Use when the user has a module, a serial protocol or a sensor to connect, asks where the UART code goes, or wants live data instead of the simulator.
---

# Connect radio module

The adapter is **its own program in its own repository**. It shares no code with imxCraft and talks JSON lines to `/run/imxcraft/source.sock` (`FromSource` in `crates/hub-ipc/src/lib.rs`). This keeps a confidential protocol out of this repository.

1. Get the protocol from its owner's document. Do not guess commands: a helper processor may control the power supply. If only listening is possible, open the port read-only.
2. Record raw bytes first: `timestamp, bytes` to a file. Every later test uses the recording, not the device.
3. Write the parser as a pure function `bytes -> messages`. Test: recording, truncated frame, wrong checksum, random bytes, a lost packet.
4. Start from `examples/adapter.py`; port to Rust when it works. Messages: `hello` (protocol 1) first, then `link`, `metric`, `wave`.
5. Map honestly:
   - no contact: `validity: sensor_off`, `value: null`; poor signal: `questionable`; implausible: `invalid`. Never repeat the last good value.
   - `age_ms` is the time since the sensor measured, not since you received it.
   - `seq` counts lost packets too, so that the trace shows a gap.
   - radio lost: `link up=false`. If the adapter dies, hubd notices by itself.
   - samples are 0..1000 for display; say in your notes what 1000 means in millivolts.
6. On the board `hubd --source sensors`, the service's setting, measures nothing until the adapter says hello, and nothing again when its sensor is let go (`--source auto` shows the simulator meanwhile). Run the adapter as a service of its own user that may open only its serial port and the socket.
7. The banner now says SENSOR DATA and scenarios are refused. Both must be so.

Before a sensor touches a person, ask the user who has allowed it: that can turn a demo into a clinical investigation. Use a signal simulator.

Done when: unplugging the sensor, switching off the radio and killing the adapter each give the right alarm within 3 s, and the same test passes from the recording.
