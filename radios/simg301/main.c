// SPDX-License-Identifier: Apache-2.0
// A radio board on the hub's USB. It speaks the hub's own language (FromSource in crates/hub-ipc), one JSON object a line,
// so nothing between has to know the radio or its protocol:
//
//   ++hub start     say hello and begin; the hub sends this when it opens the port
//   ++hub           go on: the hub repeats it every two seconds. Without it for ten the board falls silent
//   ++hub 0         stop
//
// The LED: steady while a hub listens. Where the measurements come from is in source_*.c.
#include <stdio.h>
#include <string.h>

#include "craft.h"
#include "id.h"
#include "source.h"

#define QUIET_MS 10000

static craft_link_t hub;
static bool on;
static uint32_t asked;

static void say(const char *s) { if (on) craft_send(hub, s); }

static void hello(void) {
    char b[200];
    snprintf(b, sizeof b, "{\"t\":\"hello\",\"protocol\":1,\"name\":\"%s\",\"version\":\"" CRAFT_VERSION "\",\"sensor\":\"%s\",\"firmware\":\"simg301-radio\"}\n", source_name, id_serial());
    say(b);
}

void hub_metric(const char *name, int32_t milli, validity_t v, uint32_t age_ms) {
    static const char *const word[] = {"valid", "questionable", "invalid", "sensor_off"};
    char b[140], value[20] = "null";
    if (v == VALID || v == QUESTIONABLE) {
        uint32_t m = milli < 0 ? 0u - (uint32_t)milli : (uint32_t)milli;
        snprintf(value, sizeof value, "%s%lu.%03lu", milli < 0 ? "-" : "", (unsigned long)(m / 1000), (unsigned long)(m % 1000));
    }
    snprintf(b, sizeof b, "{\"t\":\"metric\",\"name\":\"%s\",\"value\":%s,\"validity\":\"%s\",\"age_ms\":%lu}\n", name, value, word[v], (unsigned long)age_ms);
    say(b);
}

void hub_wave(const char *kind, uint32_t period_us, uint32_t seq, const uint16_t *samples, int n, uint32_t age_ms) {
    static char b[128 + 5 * 64];
    if (n > 64) n = 64;
    int o = snprintf(b, sizeof b, "{\"t\":\"wave\",\"kind\":\"%s\",\"period_us\":%lu,\"seq\":%lu,\"age_ms\":%lu,\"samples\":[", kind, (unsigned long)period_us, (unsigned long)seq, (unsigned long)age_ms);
    for (int i = 0; i < n; i++) o += snprintf(b + o, sizeof b - (size_t)o, "%s%u", i ? "," : "", samples[i] > 1000 ? 1000 : samples[i]);
    snprintf(b + o, sizeof b - (size_t)o, "]}\n");
    say(b);
}

void hub_link(bool up) { say(up ? "{\"t\":\"link\",\"up\":true}\n" : "{\"t\":\"link\",\"up\":false}\n"); }

void hub_heard(int dbm, uint32_t sent, uint32_t lost) {
    char b[140];
    snprintf(b, sizeof b, "{\"t\":\"sensor\",\"id\":\"%s\",\"dbm\":%d,\"sent\":%lu,\"lost\":%lu}\n", id_serial(), dbm, (unsigned long)sent, (unsigned long)lost);
    say(b);
}

static bool command(const char *line) {
    const char *a;
#ifdef VARIANT_silent
    if (craft_is_cmd(line, "hub", &a)) return true;     // a fault made on purpose
#endif
    if (!craft_is_cmd(line, "hub", &a)) return false;
    bool first = !on || (a && !strcmp(a, "start"));
    on = !(a && !strcmp(a, "0"));
    hub = craft_link();
    asked = craft_ms();
    craft_led(on);
    if (on && first) hello();
    return true;
}

static void line(const char *data, size_t len) { (void)data; (void)len; }

int main(void) {
    static const craft_device_t device = {
        .name = "hubradio", .title = "HubRadio", .what = "imxCraft radio board",
        .command = command, .line = line, .help = "++hub [start|0]\n",
    };
    craft_init(&device);
    source_init();
    for (;;) {
        craft_poll();
        source_poll();
        if (on && craft_ms() - asked > QUIET_MS) { on = false; craft_led(false); }
    }
}
