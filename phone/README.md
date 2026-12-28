# The hub in a telephone

`crates/hub-phone` is the whole hub as one WebAssembly program: the same screen (`monitor-ui`), the same alarm engine and
simulator, the same pairing (`crates/pairing`) and sounds (`crates/hub`) as on the board. Nothing of it is written twice.
`page.js` runs it in a web view and draws its picture; `build.sh OUT.html` makes one file of it, some 3 MB.

What a web page cannot do, the app around it does. They talk in JSON, a list of orders out and one message at a time in
(`Out` and `In` in `crates/hub-phone/src/lib.rs`):

| The page asks for | The app does | The app tells |
|---|---|---|
| (a board on the USB: `radios/`) | gives its lines, says `++hub` to it every two seconds | `wired`, `wired_gone` |
| `connect`, `write`, `disconnect` | Bluetooth LE: scans for the name `imxCraft sensor`, turns the notifications on, reads the session characteristic | `seen`, `hello`, `data`, `level`, `lost` |
| `sound`, `quiet`, `shake` | plays also when the telephone is on silent | |
| `keep` | keeps the text where other apps cannot read it | gives it back at the start |
| `line` | sends the line to the server | what the server answers |

The camera is the page's own (`getUserMedia`), so the page has to come from `https://` or an app's own secure origin.
Where the camera has a lamp that a page may light, the camera's picture has the button for it, as on a board.

The alarm lamp is a strip of light along the top edge of the page, red, yellow or cyan as on a board that has one, and it flashes
in the screen's own time (`Phone::lamp`). It takes the place of the telephone's status bar where the page reaches under it.

## Out of sight

A telephone stops the clock of a page that nobody sees. An app that has the system's leave to go on (a foreground service on
Android, Bluetooth and audio in the background on iOS) keeps the hub going from outside: `window.away(true)`, then
`window.beat()` some three times a second. The answer has the orders and the text of what is alarming, for a notice on the
locked screen. **An app must watch that the answers come.** When they do not for five seconds, it says so to the person: a
monitor that has stopped looks the same as one with nothing to tell.

A telephone is still no hub for the night: its system may end any app without a word.
