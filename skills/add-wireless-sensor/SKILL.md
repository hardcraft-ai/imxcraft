---
name: add-wireless-sensor
description: Make or change a wireless Bluetooth sensor for the hub - the Rust program on a Raspberry Pi Pico W, its label with a QR code, pairing through the hub's camera, a new measured quantity from the sensor to the screen, and finding out why pairing or data fails. Use when the user wants another sensor chip on the Pico, a new value or trace from a sensor, a new label, a camera on another board, or when a sensor does not pair or its values stop.
---

# Add a wireless sensor

Read `sensors/pico-w/README.md` first (wiring, build, label, what pairing protects).

## Another measurement
1. A number for the quantity, and one for its trace: `code` in the hub's profile. Never reuse a number.
2. `sensors/pico-w`: a driver of its own file like `si1151.rs`, called from `measure_task`. No contact is `SensorOff`, a bad signal `Questionable`; never repeat the last good value.
3. The hub needs only its profile: skill `add-measurement`.
4. Build both ends; the Pico and the hub must be updated together when an existing message changes (then raise `VERSION`).

## A camera on another board
`/etc/default/sensor-link` has `CAMERA=` a program that writes 640 x 480 UYVY frames to standard output, upright, until it is stopped. A lens that focuses: let the program step it through near distances, about a third of a second at each. `sensor-link --decode FRAME` tries one frame. Without that file the service does not start, and everything else works. A button of the board: one line `{"t":"toggle"}` to `/run/imxcraft/pair.sock`.

## A lamp beside the camera
`TORCH=` in the same file: a program that lights the board's lamp when it is run with `on` after it and puts it out with `off`. The screen then has the button "Valo" / "Light" in the camera's picture. `sensor-link` puts the lamp out when the camera stops, when it starts and when it is stopped, so it cannot stay burning: on one board it took 0.2 A. Only the person at the screen lights it: no agent and no page of the server.

## Pairing by holding the sensor against the hub
`OPTIONS="--nearby -35"` in `/etc/default/sensor-link`: a sensor heard at -35 dBm or stronger is offered on the screen, and the person answers there or with the board's button. It has to be paired once with its label; with a common `tags.key` (below) once at any hub is enough. The label is then kept in `tags.json`, and sealed on the server. The number is the board's own: record the strength at 1 m, 10 cm and against each side of the board, with a hand round it, and set it between. On an i.MX 7 board: -46 or weaker at 1 to 2 m, -41 at some 10 cm, -22 to -32 against it. Do not compare hubs with each other: at a metre they differed by more than the distance did. Listening takes radio time from Wi-Fi and some power; without the option nothing is listened to.

## Pairing with an NFC tag
A board with a reader: a program that sends `{"t":"tag","uid":"<number in hex>"}` to `/run/imxcraft/pair.sock` for each tag that comes. A tag shown within a minute after a label was read is tied to that sensor; afterwards the tag alone pairs it. Send only the number, and keep it out of logs and off the screen: people use their own cards. The ties are in `/var/lib/imxcraft/tags.json`, with the labels' keys, for root only; removing the file forgets them. A tag's number can be copied, so it shows only that somebody was at the reader.

Several hubs on one server: give each the same `/etc/imxcraft/tags.key` (`openssl rand -hex 32`, mode 600) and a tag tied at one hub pairs the sensor at all of them, also away from the hub that has it now. The server's table `tag` holds a keyed digest of the number and the sealed label; the key is only on the hubs, so keep it off the server and out of git. The newest tie counts. Without the server a hub goes by its own file.

## When it fails
- `journalctl -u sensor-link` on the board, and the Pico's USB serial port, tell each side's story. The camera's picture on the screen shows whether the code is sharp and whole.
- "The sensor does not answer": is it on, near, and not paired to another hub? One hub at a time.
- "Did not accept the code": the label is from before the last `provision.py`.
- Pairing breaks: `journalctl -u sensor-link` tells how far it came, `btmon` on the board what the radio did.

Done when, on the real devices: the printed label pairs in a few seconds; a label with a wrong key is refused; cutting the sensor's power gives "Radio link lost" within 3 s and the values go stale; the power back brings them back without the label; restarting `hubd` keeps the sensor; "Let sensor go" returns to the simulator, and the banner tells which one is shown.
