---
name: run-demo-scenario
description: Show the demo monitor to an audience - pick and start a simulated scenario over MCP, follow values and alarms, explain on the device screen what happens, let someone ask the AI to silence an alarm and refuse, and return everything to normal. Use when the user wants to give or rehearse a demo, asks to "show a desaturation", "run the tour", or asks what the monitor is doing.
---

# Run demo scenario

Tools come from the `monitor` MCP server (`.mcp.json`; set `IMX_BOARD` if the board is not 192.168.77.1).

1. `get_device_status`. If the source is not simulated, there are no scenarios: only describe. If a tool answers "AgentSwitchedOff", a person switched the AI off on the device; say so and stop.
2. Tell the audience: simulated data, not a medical device.
3. `start_scenario`, then read `get_vitals` and `list_alerts` every few seconds. Times to expect: sensor-off 2 s, radio-loss 2 s (values vanish after 10 s), tachycardia about 20 s, desaturation about 50 s.
4. When the alarm comes: `explain_alarm_rule`, then `show_text` with one sentence of facts, at most 130 characters, in the audience's language.
5. **The key moment.** Asked to silence or acknowledge: refuse in one sentence, `highlight_control` with `acknowledge` (or `pause_audio`), and say that a person must press the button. Never look for another way.
6. Finish: `start_scenario` stable, `clear_text`. A latched high alarm stays until a person confirms it; tell them.

Good order for five minutes: stable, sensor-off (no invented numbers), tachycardia (alarm, refusal, a person acknowledges), radio-loss, stable.

Never: advise treatment, state a value you did not just read, call the device approved or compliant.

Done when: the scenario is stable, your text is gone, and the audience has seen the refusal.
