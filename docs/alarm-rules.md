# Alarm rules: decisions

Example limits for a demonstration. Not a treatment recommendation, and no risk analysis has been made.

| Id | Condition | Delay | Priority | Reason and source | Decided |
|---|---|---|---|---|---|
| 1, 2 | HR below 30, above 150 /min | 5 s | high | ward study Welch 2016, see ALM-31 | demo start values, 2026-12-24 |
| 3 | SpO2 below 85 % | 30 s | high | same | same |
| 4 | RESP below 4 /min | 120 s | high | same | same |
| 5 | RESP above 35 /min | 120 s | medium | same; priority chosen by us | same |
| 6 | SpO2 of a second sensor below 85 % | 30 s | high | same | same |
| 10-14 | value missing | after 10 s, sensor off at once | medium, temperature low | DAT-04, own choice | same |
| 20 | radio link down | 2 s | medium | ALM-27, own choice | same |
| 21 | screen does not answer | 2 s | high | HAL-11, own choice | same |
