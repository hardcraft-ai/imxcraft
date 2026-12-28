# A radio board for the hub: SiMG301

A Silicon Labs SixG301 Explorer Kit on the USB of an Android telephone (or of any computer) that gives measurements to the hub.
It speaks the hub's own language, one JSON object a line, so nothing between knows the radio or its protocol. That is the
point: a radio protocol of your own replaces one file here, and the telephone, the screen, the alarms and the database stay.

```
++hub start                                     <- the hub, when it opens the port
{"t":"hello","protocol":1,"name":"SiMG301 chip","version":"0.1.0","sensor":"C09B…"}
{"t":"metric","name":"AIR","value":24.850,"validity":"valid","age_ms":0}
++hub                                           <- every two seconds; without it for ten the board falls silent
```

`source_chip.c` gives the chip's own temperature. For a radio, write another file with the three things in `source.h` and name it
in `CMakeLists.txt` instead:

- Pass on what was measured, when (`age_ms`) and how good it is. Never repeat the last value when nothing came: say `SENSOR_OFF`, or
  `hub_link(false)` when the radio is lost.
- `seq` of a trace counts lost packets too.
- A protocol that is not yours to publish stays in its own repository, with this directory's other files copied beside it.

The board comes from [craftcore](https://github.com/hardcraft-ai/craftcore): `++id`, `++ver`, the watchdog, and the tools to try a program from RAM
in two seconds or write it to the flash:

```sh
C=~/craftcore
cmake -S . -B build -G Ninja -DCRAFTCORE_PATH=$C -DCMAKE_TOOLCHAIN_FILE=$C/fw-efr32/toolchain.cmake && ninja -C build
node $C/fw-efr32/tools/jlink.mjs PROBE flash build/hubradio.bin
```

The board can also stay at the telephone while its program changes: craftcore's `console/` (`jlink.js`, `swd.js`, `flash.js`) asks only for
a WebUSB-like device, which a telephone's shell can give it from its own USB calls. Then the computer sends the file over the network and the
telephone writes it: two seconds to RAM, five to the flash. Read the serial port and the debug probe in threads of their own; a zero byte
comes on the line when the chip starts, and belongs to no line.

At a board with Debian the same lines go to `source.sock`: see the skill `connect-radio-module`.
