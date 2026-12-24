---
name: add-vital-sign
description: Add a measurement to the demo monitor from end to end - parameter, unit, code, ageing, simulator, alarm rule, adapter name, screen tile, MCP and tests. Use when the user wants to show something new such as blood pressure, a second temperature or activity.
---

# Add vital sign

Follow the compiler; the order below keeps every step testable.

1. `crates/vitals-core/src/model.rs`: `Param` variant, `ALL`, `name`, UCUM `unit`. Give `mdc` only a code you have confirmed in the nomenclature, else `None`.
2. Fix array sizes the compiler points at (`History` in hubd holds one slot per parameter).
3. `crates/vitals-core/src/alarm.rs`, `demo_rules`: always a `Missing` rule; limits only with a source, see skill change-alarm-rule. New ids are never reused.
4. `crates/vitals-sim`: value and noise; extend a scenario if it should move. Update the counts in its tests on purpose, not to make them pass.
5. `crates/monitor-ui/ui/monitor.slint`: `Tr.alarm` in both languages, then a `Tile`; see skill design-screen. If it is measured seldom, show the time of measurement.
6. Decimals are fixed per parameter, with the comma of the language (`reading` in main.rs).
7. MCP needs nothing: it passes every value on. Update tool descriptions that name the parameters.

Done when: `cargo test --workspace` passes, and with the sensor off the tile shows `-?-` and an alarm within its time.
