<!-- SPDX-License-Identifier: Apache-2.0 -->
# Wireless sensor on a Raspberry Pi Pico W

Measures, and gives its values over Bluetooth LE to the one hub that was shown its label. Rust throughout; the protocol is
the crate [`sensor-proto`](../../crates/sensor-proto/src/lib.rs), the same code on both ends. For demonstrations, **not a
medical device**.

Now: a Grove light sensor (Si1151). Its illuminance (an estimate) and a trace of 50 samples a second.

| Si1151 (Grove cable) | Pico W |
|---|---|
| SDA, white | GP4, pin 6 |
| SCL, yellow | GP5, pin 7 |
| VCC, red | 3V3, pin 36 |
| GND, black | GND, pin 38 |

## Build and give the sensor its label

Hold BOOTSEL while plugging the board in, then:

```sh
python3 provision.py ../../../sensor-1.txt    # once: a new address and key into the flash; the file is the label's text
python3 flash.py build ../../../1.0.imxfw --version 1.0 --key ../../../keys/update.key
python3 flash.py write ../../../1.0.imxfw     # the boot loader, this program and the radio chip's files
```

Print the file's text as a QR code and put it on the sensor. **The text is the sensor's secret**: whoever has it can read the
sensor. Keep it out of git and off public pictures. Writing the program again keeps the address and key; `provision.py` again
makes the old label useless.

The LED tells the state (short flash: waiting, on: paired, fast: no label), and the USB serial port prints a line a second.
`bootsel` on that port goes back to BOOTSEL. The signing key comes from `imxcraft-update keys DIR`; `IMX_FIRMWARE_PUB` names the
file with its public half. A sensor runs only programs signed with that key.

## A new program over the air

Put signed programs where the server finds them (`FIRMWARE`, see `server/README.md`) and choose one on the web page. The hub
fetches it, looks at the signature and sends it to the sensor 160 bytes at a time while measuring goes on: the program runs from
RAM, so writing the flash does not stop it. After a break the sending goes on from where it was. Then the sensor starts again.
The boot loader (`boot/`) gives the new program one try: it has to find its hub in 40 s and go on with it for 8 s, or the one before it comes back by itself.
It also looks at the signature and the SHA-256 at every start. A program can be 188 kB. The boot loader itself is not changed over the air.

To see it work, build the feature `chip-temperature` (one measurement more, `CHIP`) and `faulty` (stops after three seconds, on purpose).

## Test on the bench

`tools/handover-test.py SENSOR root@hub-1 root@hub-2` moves a paired sensor between two hubs without hands and fails if one move
does: run it after a change to the pairing, on either side.

## Pairing

1. The person opens **+ Sensor** on the hub's screen, or presses the board's button, and shows the label to the camera.
2. The hub connects to the address on the label, without Bluetooth's own pairing, which took a second and made a telephone ask its owner:
   the packets themselves are encrypted (ChaCha20) with a key made for the session. The sensor can also use a link that Bluetooth
   encrypts (LE Secure Connections); it sees from the proof of step 3 which way the hub wants.
3. The hub proves that it has the label's key, without sending it. The sensor gives nothing before that.
4. Every packet carries a check made with the session's key, and a number. A false, changed or repeated packet is dropped.

While no hub is there, the last six seconds of measurements wait and are sent with their real age. A hub that lets the sensor go
to another ([handover](../../server/README.md#handover)) first tells it to stop, and reads what was on its way.

The hub keeps the key in memory only, so after a restart of the hub the label is shown again, unless the hub uses NFC tags or
pairing nearby, which keep the label in a file for root. A sensor in use still tells its name and address on the radio, so that
another hub held against it can ask for it. A link that breaks is made again by
itself. Known limits: the key lies readable in the Pico's flash, and an attacker who relays the whole conversation from the
sensor to the hub sees the values.
