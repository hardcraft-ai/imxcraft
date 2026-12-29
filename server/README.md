# hub-server

A board's screen live in a browser, and what it measured in PostgreSQL. A technology demo, not a medical device.

    board: hub-link  -- wss /ingest, its own token -->  hub-server  -- wss /live -->  browsers: the screen, drawn by the board's own code
                                                             '------- TLS -------->  PostgreSQL + TimescaleDB

- **Bursts while nobody watches.** The last byte of the server's ping tells a board whether a page is open on it. With none, `hub-link`
  sends what it has once a second, so that the board's radio sleeps in between; a page that opens gets the last five seconds at once and the
  board is told within a quarter of a second. Nothing is left out either way. A board or a phone that does not read the byte sends as before.
- **Next to nothing without a sensor.** A board that measures nothing and has no alarm sends its state once in 30 seconds, and every other second while
  a page is open on it. The first line of a sensor goes out at once. The server waits 75 seconds for such a board, 8 for one that measures.
- **As it is now.** A message goes to the browsers the moment it comes. The database is written on the side, in batches of a second, and a slow
  browser or network loses messages instead of falling behind. The page shows the measured network delay.
- **The same picture.** `crates/monitor-web` is `monitor-ui` compiled to WebAssembly: a change to the screen changes both.
- **Alarms stay at the board.** Browsers cannot acknowledge, silence or set a limit; the server has no such message.
- **The alarm lamp is on the page.** A bar above the picture shows what the board's state says of its lamp: red, yellow or cyan, flashing
  at the pace of the screen, and the same in words. A board that has a lamp can follow the same two fields of the state.
- **A board can show that the server hears it.** While it does, `hub-link` keeps the file `/run/imxcraft/server.json` and writes it again
  every three seconds; a file that is missing or older than ten seconds means no server. For a light or a mark of the board's own.
- **Boards call out.** A board needs no open port. It has a token of its own; the server knows only its SHA-256.
- **Sign-in is the web server's.** hub-server serves the page only to `FRONT`, which must set `X-Authentik-Username` for whoever has signed in
  and clear what the browser sent. `/ingest` goes past the sign-in: the token is checked here.

What is kept: every value once a second with its status; battery, Wi-Fi, the sensor's radio level and lost packets and the round trip every five seconds;
waves from real sensors; connections, sources and alarms as events; which sensor an NFC tag stands for; which program each sensor and radio board runs and every change of it (`firmware`, and `firmware_now` for the newest). Every row says whether it was simulated. The tables are in `src/store.rs`.

    sh server/build.sh                      # the page and a static program for x86-64 Linux
    printf 'IMX_URL=wss://example.org/ingest\nIMX_TOKEN=%s\n' "$TOKEN" > /etc/default/hub-link    # on the board, mode 600; then restart hub-link

The settings are listed at the top of `src/main.rs`.

Programs for sensors and radio boards: `FIRMWARE` is a folder with `KIND/VERSION.imxfw`, made by `imxcraft-update firmware`, and beside each
a `VERSION.json` with what it is, `{"fi":"…","en":"…"}`. The page then offers them, and who asked for which is written down. The hub checks
the signature itself: the server cannot make a sensor run anything that the holder of the key has not signed.

## The page and remote use

Panels one below another, each of which folds: every hub at full width with its own facts on the left, the sensors paired to it beside them (a sensor's
panel moves when another hub takes it), the free sensors, and how far each sensor and hub is by the strength of its advertisements. "Tallenna kuva"
saves the hub's screen as a PNG, "Hae loki" fetches the last 250 lines of the demo's own services.

A hub obeys the page only if it has the file `/etc/imxcraft/remote`. The same from a script, signed in and from the page's own origin:

    POST /api/remote   {"board":"HUB","what":"pair","sensor":"ID"}

`what` is `pair`, `release` (both need `sensor`), `camera`, `close`, `show`, `update`, `restart` or `log`. The answer comes on `/live`, and every
command is written to the events with who asked. `release` and `restart` are refused (409) while a hub that shows real measurements has an alarm.
A board whose boot switch is set to USB download does not come back from a restart: it waits for the computer.

A hub whose battery is below 20 % and not charging is yellow on the page and on the map, below 10 % red, and says how long it has left. One that goes
silent like that keeps its colour and tells what the battery was at, for as long as the page is open.

Without any hardware: `node server/try.mjs HUB-SERVER WEB [PORT]` starts the server with made-up hubs and sensors that pair, move, break and answer
commands. It is meant for looking at the page and for CI.

## How fast

Measured on an i.MX 7Dual with a Pico W sensor (a power cut of the sensor, three times; board and browser clocks compared to 1.5 ms):

| | |
|---|---|
| state from the board to a browser in the same house | median 1 ms over the fastest, 90 % within 8 ms |
| dead sensor to the browser's "searching" | 0.47 s, of which 0.42 s is the radio's own supervision time |
| the board's alarm to the browser | 42 to 54 ms (the alarm itself waits 2 s by its rule) |
| sensor started again to measurements in the browser | 3.2 s: 2 s until it answers, 1 s pairing with fresh keys |

A sensor that is lost is looked for three minutes (`sensor-link --search`). Then it is let go, the alarm stays, and the person shows a label to the
camera: the same sensor or another. Four sensors fit at a time.

## Against a quantum computer

What a hub sends goes with TLS 1.3 and X25519MLKEM768 when the server knows it (nginx with OpenSSL 3.5 does): traffic that somebody keeps today is
not opened later either. `journalctl -u hub-link` tells what was agreed on. ML-KEM comes from RustCrypto and has had no independent review; X25519
is in the same key. The link to a sensor uses only keys that both ends have from the label (HMAC-SHA256, ChaCha20). **Not** safe that way: the
signatures of updates and sensor programs (Ed25519), and the server's certificate. They matter only once such a computer exists.

## Handover

A hub's battery is running out: show the sensor's label to another hub. It asks through the server who holds the sensor, the holder checks the
asker's proof (made with the label's key, which the server never sees) and lets go, and the new hub connects. Measured over nine handovers in a
row: 0.8 to 1.0 s from the label to measurements on the new screen. The old hub watches the sensor until the new one says that it has it. The sensor keeps what it
measures meanwhile, up to six seconds, and the trace in the database went on from one hub to the other within 6 ms. Without the
server a sensor is moved by letting it go on the first hub's screen.

**All sensors to another hub.** Hold the two hubs together: the one that has the sensors asks "Give the sensor?", and a touch moves them, one at a
time, with their alarms. The same is behind the status line, in the list of those around. Who has the sensors always begins, and one that does not go
over stays where it was. The hubs know each other by the strength of their advertisements: about -20 dBm together, -59 dBm side by side on a table,
and the question comes at -43. Tried with one sensor at a time.

An NFC tag that was tied to the sensor at any of the hubs does the same as the label, when the hubs have a common `tags.key`: see the
skill `add-wireless-sensor`. The table `tag` tells which sensor a tag stands for, but neither the card's number nor the sensor's key.
