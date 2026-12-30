/* ARM contract test. Substitute only the stock observations, send and slot.
 * No Linux libraries, controller firmware, physical addresses or phones. */
#include <stdint.h>
#include "../linux-dap/avh_phone_volume.h"

static void report(const char *s, unsigned length) {
    register unsigned fd __asm__("r0") = 1;
    register const char *text __asm__("r1") = s;
    register unsigned size __asm__("r2") = length;
    register unsigned op __asm__("r7") = 4;
    __asm__ volatile("svc #0" : "+r"(fd) : "r"(text), "r"(size), "r"(op) : "memory");
}
static _Noreturn void finish(int status) {
    register int rc __asm__("r0") = status;
    register unsigned op __asm__("r7") = 1;
    __asm__ volatile("svc #0" : : "r"(rc), "r"(op) : "memory");
    __builtin_unreachable();
}
#define STR_(n) #n
#define STR(n) STR_(n)
#define SAY(s) report(s "\n", sizeof(s))
#define CHECK(x) do { if (!(x)) { SAY("phone-volume:" STR(__LINE__) " " #x); finish(1); } } while (0)

enum { AVH_SYS_BTAUDIO = 22, TELEMETRY_POLL_MS = 1000 };
static struct {
    uint32_t telemetry_ms;
    uint8_t bt_audio, bt_generation, bt_occupied;
} state = { .bt_audio = 1, .bt_generation = 3, .bt_occupied = 1 };
static uint32_t slot, now, version = 822, front = AVH_SYS_BTAUDIO;
static uint32_t ext, busy, connected = 1, active = 1, changed, send_error;
static uint32_t sends, steps, seq, sent_ticket, operation;
#define AVH_VOLUME_SLOT (&slot)

static uint32_t word(uint32_t addr) { CHECK(addr == 0xa01b991cu); return version; }
static uint32_t stock_tick(void) { return now; }
static uint32_t stock_front_source(void) { return front; }
static uint32_t stock_ext_mode(void) { return ext; }
static uint32_t phone_busy(void) { return busy; }
static uint32_t stock_bt_connected(void) { return connected; }
static uint32_t stock_bt_active_slot(void) { return active; }
static uint32_t read_bt_devices(void *t) {
    CHECK(!t);
    if (changed) state.bt_occupied = 0; /* paired-record mismatch on final rescan */
    return state.bt_occupied != 0;
}
static uint32_t load(const uint32_t *v) { return __atomic_load_n(v, __ATOMIC_ACQUIRE); }
static void store(uint32_t *v, uint32_t x) { __atomic_store_n(v, x, __ATOMIC_RELEASE); }
static uint32_t stock_isc_send(uint32_t service, uint32_t op, uint32_t len,
                               const uint8_t *p, uint32_t callback) {
    CHECK(!service && op == 0xd4 && len == 16 && !callback && vol_request(p));
    ++sends;
    seq = vol_get(p+4);
    sent_ticket = vol_get(p+8);
    operation = p[12];
    CHECK((seq & 255) == 255);
    if (operation != VOL_QUERY) ++steps;
    return send_error;
}
#include "../panel/port/avh811/phone_volume.h"

typedef void (*receiver)(const uint8_t *);
static receiver callback(void) {
    receiver cb = (receiver)(uintptr_t)load(&slot);
    CHECK(cb == phone_volume_receive);
    return cb;
}
static void reply(uint32_t id, uint32_t ticket) {
    /* Stock dispatch strips the sync bytes and converts total to payload size. */
    _Alignas(4) uint8_t msg[22] = { 16, 0, 0xd4, 0, 16, 0 };
    vol_pack(msg+6, id, ticket, VOL_REPLY);
    callback()(msg);
}
static void poll(uint32_t time) {
    now = time;
    phone_volume_poll(time, front, ext);
}
static void confirm(uint32_t ticket) {
    CHECK(load(&pv.mailbox) == seq && operation == VOL_QUERY);
    reply(seq, ticket);
    poll(now+1);
    CHECK(pv.ticket == ticket && pv.confirmed == now);
}

static void registration_and_framing(void) {
    version = 821;
    poll(1000);
    CHECK(!slot && !sends);
    version = 822;
    slot = 0x11223344;
    poll(1100);
    CHECK(slot == 0x11223344 && !sends);
    slot = 0;
    poll(1200);
    CHECK(phone_volume_owner() && sends == 1 && seq == 0x1ff && operation == VOL_QUERY);
    /* Independent wire vector, including the little-endian CRC. */
    _Alignas(4) uint8_t msg[22] = {
        16, 0, 0xd4, 0, 16, 0, 'V','O','L','1', 0xff, 1, 0, 0,
        0x40, 0x56, 0x34, 0x12, 0x80, 0, 0xf6, 0xdc
    };
    callback()(0);
    callback()((const uint8_t[]){16, 255, 255, 0, 2, 0, 0xd4, 0xbe});
    for (unsigned i = 0; i < sizeof msg; ++i) {
        msg[i] ^= 1;
        callback()(msg);
        msg[i] ^= 1;
        CHECK(load(&pv.mailbox) == seq);
    }
    reply(seq, 0x123400);
    reply(seq, 0x123481);
    reply(seq, 64);
    CHECK(load(&pv.mailbox) == seq);
    callback()(msg);
    reply(seq, 0x11223322); /* duplicate cannot replace the first reply */
    CHECK(pv.ticket == 0 && load(&pv.mailbox) == 0x12345640);
    poll(1201);
    CHECK(pv.ticket == 0x12345640 && state.telemetry_ms == now - TELEMETRY_POLL_MS);
}

static void single_step(void) {
    uint32_t first = pv.ticket, previous = seq;
    CHECK(!phone_volume_step(0, first) && !phone_volume_step(2, first));
    CHECK(!phone_volume_step(1, first+256) && !steps);
    CHECK(phone_volume_step(1, first) && steps == 1 && operation == VOL_UP);
    CHECK(sent_ticket == first && !pv.ticket && !phone_volume_step(1, first));
    reply(previous, first);
    CHECK(load(&pv.mailbox) == seq);
    reply(seq, 0);
    poll(1210);
    CHECK(!pv.ticket && !load(&pv.mailbox) && steps == 1);
    poll(1710);
    confirm(0xf1234580);
    send_error = 255;
    CHECK(!phone_volume_step(-1, pv.ticket) && operation == VOL_DOWN && steps == 2);
    CHECK(!pv.ticket && !load(&pv.mailbox));
    reply(seq, 0x123440);
    CHECK(!phone_volume_step(-1, 0xf1234580) && steps == 2);
    send_error = 0;
}

static void route_changes(void) {
    poll(2300);
    confirm(0x334440);
    uint32_t ticket = pv.ticket;
    uint32_t *gates[] = { &busy, &ext, &connected, &active, &front, &version, &slot };
    for (unsigned i = 0; i < sizeof gates / sizeof *gates; ++i) {
        uint32_t saved = *gates[i];
        *gates[i] = saved ? 2 : 1;
        CHECK(!phone_volume_step(-1, ticket));
        *gates[i] = saved;
    }
    changed = 1;
    CHECK(!phone_volume_step(-1, ticket) && !state.bt_occupied);
    changed = 0;
    state.bt_occupied = 1;
    ++state.bt_generation;
    CHECK(!phone_volume_step(1, ticket) && steps == 2);
    poll(2310);
    CHECK(!pv.ticket);
    uint32_t old = seq;
    ++state.bt_generation;
    poll(2320);
    reply(old, ticket);
    CHECK(seq != old && load(&pv.mailbox) == seq);
    confirm(0x567812);
    busy = 1;
    poll(2330);
    CHECK(!pv.ticket && !pv.generation && !load(&pv.mailbox));
    busy = 0;
    poll(2340);
    confirm(0x567913);
    slot = 0x12345678;
    poll(2350);
    CHECK(!pv.ticket && !pv.generation && slot == 0x12345678 && steps == 2);
    slot = 0;
}

static void expiry(void) {
    /* An invalidated route requires a fresh query. Exercise tick wrap too. */
    uint32_t start = UINT32_MAX - 250;
    poll(start);
    uint32_t old = seq;
    reply(seq, 0x1193a);
    poll(start + 501);
    CHECK(!pv.ticket && seq != old);
    reply(seq, 0x1293b);
    poll(start + 1001);
    CHECK(pv.ticket == 0x1293b);
    uint32_t confirmed = now;
    poll(confirmed + 1199);
    CHECK(pv.ticket == 0x1293b);
    now = confirmed + 1200;
    CHECK(!phone_volume_step(1, 0x1293b) && steps == 2);
    poll(now);
    CHECK(!pv.ticket);
}

static void lost_reading(void) {
    uint32_t start = now + 500;
    poll(start);
    confirm(0x987642);
    uint32_t old = seq;
    poll(start + 349);
    CHECK(seq == old);
    poll(start + 350);
    CHECK(seq != old && operation == VOL_QUERY && pv.ticket == 0x987642);
    reply(seq, 0);
    poll(start + 351);
    CHECK(!pv.ticket && !phone_volume_step(1, 0x987642));
    old = seq;
    poll(start + 849);
    CHECK(seq == old);
    poll(start + 850);
    CHECK(seq != old);
    confirm(0x987751);
    CHECK(phone_volume_step(-1, 0x987751) && operation == VOL_DOWN);
    CHECK(!phone_volume_step(-1, 0x987751) && steps == 3);
}

void _start(void) {
    registration_and_framing();
    single_step();
    route_changes();
    expiry();
    lost_reading();
    SAY("AVH-PHONE-VOLUME-ARM-PASS");
    finish(0);
}
