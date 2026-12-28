// SPDX-License-Identifier: Apache-2.0
// What a radio gives to main.c. Another radio or protocol is another file in place of source_chip.c; main.c, the
// telephone and the hub stay as they are.
#pragma once
#include <stdbool.h>
#include <stdint.h>

extern const char source_name[];
void source_init(void);
// Called all the time, also when nobody listens. It must not wait: the watchdog and the serial port are served between.
void source_poll(void);

// The source calls these, from source_poll(). Nothing is sent while no hub listens.
// `name` is one of the hub's profile (AIR, RH, SOIL, LUX), `milli` the value in thousandths, `age_ms` how long ago it was measured.
typedef enum { VALID, QUESTIONABLE, INVALID, SENSOR_OFF } validity_t;
void hub_metric(const char *name, int32_t milli, validity_t v, uint32_t age_ms);
// Samples 0..1000. `seq` counts lost packets too, so that the trace shows a gap where something is missing.
void hub_wave(const char *kind, uint32_t period_us, uint32_t seq, const uint16_t *samples, int n, uint32_t age_ms);
// The radio link between the sensors and this board; false is an alarm at the hub.
void hub_link(bool up);
// How the sensor is heard: tell it every few seconds.
void hub_heard(int dbm, uint32_t sent, uint32_t lost);
