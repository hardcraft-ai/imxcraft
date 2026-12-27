---
name: design-screen
description: Change or add a view of the demo monitor in Slint so that values, alarms and buttons keep their place, with the sizes, colours and wording rules for a 3.7 inch 480 x 800 touch screen. Use when the user wants another layout, a trend or settings view, a day theme, another language, or a different screen size.
---

# Design screen

Rules that the tests or the requirement list hold (`docs/requirements.md`, UI, COL):

- Banner 0-72, status 72-128, alarms 130-226, values 230-485, trace or AI 488-648, buttons 651-796. Nothing ever covers values, alarms or buttons.
- Filled red, yellow and cyan only in the alarm area. Green does not mean "well".
- Main number readable at 3 m: 186 px bold. Other numbers 83, texts 33, smallest 26.
- Critical buttons 205 x 145 with 50 px between them, at most two in a row; others at least 94 x 94. Action on release.
- A value reaches the screen only as `Reading` made from the hub's status. Missing is `-?-`, never an old number.
- **Font sizes must be literals**: glyphs are rasterised at build time, and a computed size silently gives small text. Only characters in the B612 font appear (there is no greater-or-equal sign).
- Names, units and alarm texts come from the profile (skill add-measurement); every other text stands in both languages where it is shown. Leave 40 % room.
- The screen decides nothing about alarms.

Look before you say it is done:

    cargo run -p monitor-ui -- --render state.json out.ppm --lang fi

A state file is one line of hubd's output (`t` = `state`). Convert to PNG and look at it: normal, high alarm, acknowledged, latched, sensor off, AI text, AI question, hub silent; both languages. Then the board, from one metre.

Done when: `cargo test -p monitor-ui` passes and you have looked at every state you changed.

## A word from the device

A program of the board's own can show a short text over the trace for 4 seconds: write `/run/imxcraft/notice.txt` aside and rename it. It covers no value, alarm or button,
and never a question an agent has put to the person. It is not an alarm: a condition somebody must react to belongs to `skills/change-alarm-rule`.
