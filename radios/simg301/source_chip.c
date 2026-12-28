// SPDX-License-Identifier: Apache-2.0
// The smallest source there is: the chip's own temperature, once a second, given as the hub's AIR. It shows that the way
// from the chip to the hub works before there is any radio. The chip is some degrees warmer than the air.
#include "craft.h"
#include "efr32.h"
#include "source.h"

const char source_name[] = "SiMG301 chip";
static uint32_t at;

void source_init(void) {}

void source_poll(void) {
#ifdef VARIANT_smooth
    const uint32_t every = 250;
    static int32_t mean;
#else
    const uint32_t every = 1000;
#endif
    if (craft_ms() - at < every) return;
    at = craft_ms();
    // kelvins with two fractional bits; the energy management unit measures by itself
    uint32_t q = EMU->TEMP & (_EMU_TEMP_TEMP_MASK | _EMU_TEMP_TEMPLSB_MASK);
    int32_t milli = (int32_t)(q * 250) - 273150;
#ifdef VARIANT_smooth
    // follows with a time of some two seconds: the sensor's own steps are a quarter of a degree
    mean = mean ? mean + (milli - mean) / 8 : milli;
    milli = mean;
#endif
    hub_metric("AIR", milli, VALID, 0);
}
