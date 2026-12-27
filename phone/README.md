# The hub in a telephone

`crates/hub-phone` is the whole hub as one WebAssembly program: the same screen (`monitor-ui`), the same alarm engine and
simulator, the same pairing (`crates/pairing`) and sounds (`crates/hub`) as on the board. Nothing of it is written twice.
`page.js` runs it in a web view and draws its picture; `build.sh OUT.html` makes one file of it, some 3 MB.

What a web page cannot do, the app around it does. They talk in JSON, a list of orders out and one message at a time in
(`Out` and `In` in `crates/hub-phone/src/lib.rs`):

| The page asks for | The app does | The app tells |
|---|---|---|
| `connect`, `write`, `disconnect` | Bluetooth LE: scans for the name `imxCraft sensor`, turns the notifications on, reads the session characteristic | `seen`, `hello`, `data`, `level`, `lost` |
| `sound`, `quiet`, `shake` | plays also when the telephone is on silent | |
| `keep` | keeps the text where other apps cannot read it | gives it back at the start |
| `line` | sends the line to the server | what the server answers |

The camera is the page's own (`getUserMedia`), so the page has to come from `https://` or an app's own secure origin.

A telephone is not a hub that alarms through the night: once the app is out of sight the system may stop it, and then
nothing sounds.
