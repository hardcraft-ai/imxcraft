# hub-server

A board's screen live in a browser, and what it measured in PostgreSQL. A technology demo, not a medical device.

    board: hub-link  -- wss /ingest, its own token -->  hub-server  -- wss /live -->  browsers: the screen, drawn by the board's own code
                                                             '------- TLS -------->  PostgreSQL + TimescaleDB

- **As it is now.** A message goes to the browsers the moment it comes. The database is written on the side, in batches of a second, and a slow
  browser or network loses messages instead of falling behind. The page shows the measured network delay.
- **The same picture.** `crates/monitor-web` is `monitor-ui` compiled to WebAssembly: a change to the screen changes both.
- **Only to look at.** Browsers cannot acknowledge, silence or set anything; the server has no such message.
- **Boards call out.** A board needs no open port. It has a token of its own; the server knows only its SHA-256.
- **Sign-in is the web server's.** hub-server serves the page only to `FRONT`, which must set `X-Authentik-Username` for whoever has signed in
  and clear what the browser sent. `/ingest` goes past the sign-in: the token is checked here.

What is kept: every value once a second with its status; battery, Wi-Fi, the sensor's radio level and lost packets and the round trip every five seconds;
waves from real sensors; connections, sources and alarms as events; which sensor an NFC tag stands for. Every row says whether it was simulated. The tables are in `src/store.rs`.

    sh server/build.sh                      # the page and a static program for x86-64 Linux
    printf 'IMX_URL=wss://example.org/ingest\nIMX_TOKEN=%s\n' "$TOKEN" > /etc/default/hub-link    # on the board, mode 600; then restart hub-link

The settings are listed at the top of `src/main.rs`.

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

## Handover

A hub's battery is running out: show the sensor's label to another hub. It asks through the server who holds the sensor, the holder checks the
asker's proof (made with the label's key, which the server never sees) and lets go, and the new hub connects. Measured over three handovers in a
row: 1.6 s from the label to measurements on the new screen, of which 1.1 s is the pairing's arithmetic in the Pico. The sensor keeps what it
measures meanwhile, up to six seconds, and the trace in the database went on from one hub to the other within 6 ms. Without the
server a sensor is moved by letting it go on the first hub's screen.

An NFC tag that was tied to the sensor at any of the hubs does the same as the label, when the hubs have a common `tags.key`: see the
skill `add-wireless-sensor`. The table `tag` tells which sensor a tag stands for, but neither the card's number nor the sensor's key.
