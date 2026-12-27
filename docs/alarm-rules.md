# Alarm rules: decisions

Example limits of the greenhouse in `profiles/greenhouse.json`, chosen to make a good demonstration. Ask a grower before you trust them with a plant.

| Id | Condition | Delay | Priority | Reason | Decided |
|---|---|---|---|---|---|
| 1 | air below 5 °C | 5 s | high | frost kills tender plants, and it comes fast | demo start values, 2026-12-27 |
| 2 | air above 38 °C | 5 s | high | heat damage within the hour when the vents stay shut | same |
| 3, 6 | soil moisture below 15 % (second sensor: 6) | 30 s | high | wilting; the delay passes over a sensor that is moved | same |
| 4, 5 | humidity below 30 %, above 92 % | 120 s | medium | slow harm: drying, mould | same |
| 10-14 | value missing | after 10 s, sensor off at once | medium, light low | DAT-04 | 2026-12-24 |
| 20 | radio link down | 2 s | medium | ALM-27; belongs to the platform, in every profile | same |
| 21 | screen does not answer | 2 s | high | HAL-11; belongs to the platform, in every profile | same |
