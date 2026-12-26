// SPDX-License-Identifier: Apache-2.0
// Cortex-M4 side of an i.MX 7Dual: a line-based channel to Linux, which shows it as /dev/ttyRPMSG0.
// Sleeps between messages. No vendor library: this file, m4.ld and the compiler are all.
#include <stdint.h>
#define R(a) (*(volatile uint32_t *)(a))
#define MU 0x30AB0000u            // our side of the messaging unit
#define TR(n) R(MU + 4 * (n))
#define RR(n) R(MU + 0x10 + 4 * (n))
#define MU_SR R(MU + 0x20)
#define MU_CR R(MU + 0x24)
#define FULL(n) (1u << (27 - (n)))
#define EMPTY(n) (1u << (23 - (n)))
#define MU_IRQ 97
#define CLOCK 24000000u           // arm_m4_root_clk after a start; Linux may choose another
#define N 64
#define ADDR 30                   // our address on the channel
#define BARRIER __asm__ volatile("dsb")
#define SLEEP __asm__ volatile("dsb; wfi")

struct desc { uint32_t addr, high, len; uint16_t flags, next; };
struct ring { uint32_t da, align, num, notify, pa; };
static char trace[512];
// Linux fills in the ring addresses and the status before it uses them
volatile struct {
    uint32_t ver, num, zero[2], offset[2];
    struct { uint32_t type, id, notify, dfeatures, gfeatures, config; uint8_t status, rings, pad[2]; struct ring r[2]; } vdev;
    struct { uint32_t type, da, len, zero; char name[32]; } trace;
} table __attribute__((section(".resource_table"), used)) = {
    1, 2, {0, 0}, {24, 24 + 68},
    {3, 7, 0, 1, 0, 0, 0, 2, {0, 0}, {{0xffffffff, 4096, N, 0, 0}, {0xffffffff, 4096, N, 1, 0}}},
    {2, (uint32_t)trace, sizeof trace, 0, "m4"}};
_Static_assert(sizeof table == 24 + 68 + 48, "the offsets above");

struct msg { uint32_t src, dst, zero; uint16_t len, flags; char data[496]; };
static uint16_t seen[2];
static uint32_t messages, tty_dst;
static volatile uint32_t ms;

static char *put(char *o, const char *s) { while (*s) *o++ = *s++; return o; }
static char *num(char *o, uint32_t v)
{
    char b[10]; int n = 0;
    do b[n++] = '0' + v % 10; while (v /= 10);
    while (n) *o++ = b[--n];
    return o;
}

// the next buffer Linux has offered on ring q, or 0
static struct msg *take(int q, uint16_t *id)
{
    uint32_t base = table.vdev.r[q].da;
    volatile uint16_t *avail = (void *)(base + N * 16);
    if (avail[1] == seen[q]) return 0;
    BARRIER;
    *id = avail[2 + seen[q] % N];
    return (struct msg *)((struct desc *)base)[*id].addr;
}
static void give(int q, uint16_t id, uint32_t n)
{
    uint32_t base = table.vdev.r[q].da;
    volatile uint32_t *used = (void *)((base + N * 16 + 6 + 2 * N + 4095) & ~4095u);
    used[1 + 2 * (seen[q] % N)] = id;
    used[2 + 2 * (seen[q] % N)] = n;
    BARRIER;
    ((volatile uint16_t *)used)[1] = ++seen[q];
    BARRIER;
    while (!(MU_SR & EMPTY(0))) ;
    TR(0) = (uint32_t)q << 16;
}
static int send(uint32_t dst, const char *s, int n)
{
    uint16_t id;
    struct msg *m = take(0, &id);
    if (!m) return 0;             // Linux has no room: the message is lost, and it can ask again
    m->src = ADDR; m->dst = dst; m->zero = 0; m->len = n; m->flags = 0;
    for (int i = 0; i < n; i++) m->data[i] = s[i];
    give(0, id, 16 + n);
    return 1;
}
static void answer(const char *q, int n)
{
    static char b[160];
    char *o = b;
    if (n == 4 && q[0] == 'i' && q[1] == 'n' && q[2] == 'f' && q[3] == 'o') {
        o = put(o, "m4 up_ms="); o = num(o, ms);
        o = put(o, " clock="); o = num(o, CLOCK);
        o = put(o, " messages="); o = num(o, messages);
    } else {
        o = put(o, "? ");
        for (int i = 0; i < n; i++) *o++ = q[i];
    }
    o = put(o, "\n");
    send(tty_dst, b, o - b);
}

static void tick(void) { ms += 10; }
static void mu(void) { R(0xE000E180 + 4 * (MU_IRQ / 32)) = 1u << MU_IRQ % 32; } // off until the main loop has emptied the box
static void fault(void) { put(trace, "fault\n"); for (;;) SLEEP; }

void start(void)
{
    extern uint32_t bss_start, bss_end;
    extern const void *const vectors[];
    for (volatile uint32_t *p = &bss_start; p < &bss_end; p++) *p = 0;
    R(0xE000ED08) = (uint32_t)vectors;
    R(0xE000E014) = CLOCK / 100 - 1; R(0xE000E018) = 0; R(0xE000E010) = 7; // 100 Hz
    char *t = put(trace, "waiting for Linux\n");
    __asm__ volatile("cpsie i");
    while (!(table.vdev.status & 4)) SLEEP;
    t = put(t, "rings at "); t = num(t, table.vdev.r[0].da); t = put(t, " and "); t = num(t, table.vdev.r[1].da); t = put(t, "\n");
    MU_CR = (MU_CR & ~0xfff80000u) | FULL(0);
    static char hello[40];
    put(hello, "rpmsg-tty");
    *(uint32_t *)(hello + 32) = ADDR;
    while (!send(53, hello, 40)) SLEEP;
    put(t, "announced\n");

    static char line[100], in[496];
    int n = 0;
    for (;;) {
        while (MU_SR & FULL(0)) (void)RR(0);
        uint16_t id;
        struct msg *m;
        while ((m = take(1, &id))) {
            int l = m->len > sizeof in ? (int)sizeof in : m->len;
            tty_dst = m->src;
            for (int i = 0; i < l; i++) in[i] = m->data[i];
            give(1, id, 0);
            messages++;
            for (int i = 0; i < l; i++) {
                if (in[i] == '\n' || in[i] == '\r') { if (n) answer(line, n); n = 0; }
                else if (n < (int)sizeof line) line[n++] = in[i];
            }
        }
        R(0xE000E100 + 4 * (MU_IRQ / 32)) = 1u << MU_IRQ % 32;
        SLEEP;
    }
}

extern uint32_t stack_top;
__attribute__((section(".boot"), used)) const void *const boot[2] = {&stack_top, start};
__attribute__((section(".vectors"), used, aligned(1024))) const void *const vectors[16 + 128] = {
    &stack_top, start, fault, fault, fault, fault, fault, 0, 0, 0, 0, fault, fault, 0, fault, tick, [16 + MU_IRQ] = mu};
