---
name: add-measurement
description: Make the monitor measure something else, or something more, by writing its profile - quantities with units and places on the screen, limits, texts in two languages, traces and simulated scenarios - without touching code. Use when the user wants a new value, a second sensor of the same quantity, another set of measurements, or an instrument of their own on this platform.
---

# Add a measurement

Everything is in one file. Copy `profiles/greenhouse.json`; the fields are explained in `crates/profile/src/lib.rs`.

1. `quantities`: short `name` (never changed later: history is kept under it), `label` in both languages, `ucum` code, `unit` as people read it, a `tint` that is no alarm colour. `code` is its number in a wireless sensor's packets. `second` names the quantity that a second sensor of the same kind becomes.
2. `rules`: a `missing` rule for every quantity (the file is refused without one), limits only with a reason, see skill change-alarm-rule. Ids 20 and 21 belong to the platform. `{n}` in a text becomes `#1` or `#2` when two sensors are there.
3. `screen`: which quantity takes which place, best first. A fourth value turns the screen into four quarters.
4. `simulator`: a value for each quantity, and scenarios that show each limit being crossed. The first scenario is calm.
5. `cargo run -p hubd -- --check my.json`: errors in words, or which alarms each scenario gives and when.
6. `sh deploy/deploy.sh root@BOARD my.json`, then look at every scenario on the screen. A label that is too long is cut: about 7 letters fit beside a number, a scenario's name about 11.

The screen shows at most three digits: 22 °C, but 9.5 °C; the browser's history has the profile's decimals. A sign that the screen leaves out must be added to `Signs` in `crates/monitor-ui/ui/monitor.slint`.

A profile of a private product stays in that product's repository, installed as `/etc/imxcraft/profile.json`. This repository keeps the greenhouse. Do not make a health monitor of it for anybody to trust.

Done when: `--check` tells what you expect, and with the sensor off the tile shows `-?-` and an alarm comes within its time.
