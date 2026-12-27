---
name: change-alarm-rule
description: Change or add an alarm limit, delay or priority of the demo monitor as data, with its reason and source written down and the state machine tests kept. Use when the user wants another limit, fewer false alarms, a new alarm condition, or asks why an alarm has its priority.
---

# Change alarm rule

Limits here are examples for a demo. A person decides them; an AI agent never changes them on a running device, and there is no tool for it.

1. Ask for the reason and the source (experience, guideline, risk analysis). No reason, no change.
2. Edit only `rules` in the profile. Priority follows from how serious the harm is and how fast it comes, not from how it should look.
3. Write a row in `docs/alarm-rules.md`: id, old, new, reason, source, who decided, date.
4. A new kind of condition is a `Condition` variant with `kind()` and `evaluate()`; `None` means "cannot be judged" and must never end an alarm quietly.
5. Do not touch transitions to get a wanted behaviour. If a transition must change, change its row in the requirement list (`docs/requirements.md`) and its test first.
6. Run the scenarios: `cargo run -p hubd -- --check profile.json` tells which alarms each gives and when. A shorter delay that adds alarms in `noisy` is a finding to report.

Done when: tests pass, the row exists, and `explain_alarm_rule` shows the new values on the board.
