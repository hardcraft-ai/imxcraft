---
name: verify-ui
description: Check the demo monitor as a whole after a change - unit and state-machine tests, screen rules in rendered pictures, the MCP server against the board, every scenario, a frozen screen, a killed adapter and CPU load - and report what passed, failed and was not tested. Use before merging, before a demo, or when the user asks whether everything still works.
---

# Verify ui

1. `cargo test --workspace` (tests carry requirement numbers in their names).
2. `sh deploy/deploy.sh root@$IMX_BOARD`, then `python3 deploy/mcp-check.py $IMX_BOARD`: every tool, and what must be refused.
3. On the board, turn the simulator on (`echo HUBD_SOURCE=auto > /etc/default/hubd; systemctl restart hubd`), then `hubctl scenario X; hubctl watch 60` for every scenario. Expect exactly the alarms that `hubd --check` lists for the board's profile.
4. Frozen screen: `systemctl kill -s STOP monitor-ui`. Alarm 21 within 3 s and sound; then `-s CONT`.
5. Killed hub: `systemctl stop hubd`. The screen says "no data" within 2 s and shows no numbers. Start it again.
6. `hubctl ack 2` during an alarm must print `refused: NotAtDevice`.
7. Screenshot with `take_screenshot`; look at it.
8. CPU over 5 s from `/proc/stat`. Reference on i.MX7: 2.2 % of two cores at rest. Twice that is a finding.
9. Turn the simulator off (`rm /etc/default/hubd; systemctl restart hubd`). With no sensor the banner says NO SENSOR, there is no number and no alarm, and the screen is dark in 20 s.
10. Only a person can check: sound, touch, readability from a distance. Ask.

Report a table: check, result, evidence. Never write "compliant" or "verified to the standard"; the words are "tested in the demo".
