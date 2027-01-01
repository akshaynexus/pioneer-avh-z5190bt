/* ARM contract test for the controller's preference exchange. Substitute only
 * the version word, ISC send, receive slot and the two Rust record calls.
 * No Linux libraries, controller firmware, flash or physical addresses. */
#include <stddef.h>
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
#define CHECK(x) do { if (!(x)) { SAY("prefs:" STR(__LINE__) " " #x); finish(1); } } while (0)

enum { AVH_SYS_BTAUDIO = 22, TELEMETRY_POLL_MS = 1000 };
static struct {
    uint32_t telemetry_ms;
    uint8_t bt_audio, bt_generation, bt_occupied;
} state;
static uint32_t slot, version = 823, sends, send_error;
static _Alignas(4) uint8_t sent[120], ui[96], restored[96];
static uint32_t sent_length, restores, kept;
#define AVH_VOLUME_SLOT (&slot)

static uint32_t word(uint32_t addr) { CHECK(addr == 0xa01b991cu); return version; }
static uint32_t stock_tick(void) { return 0; }
static uint32_t stock_front_source(void) { return 0; }
static uint32_t stock_ext_mode(void) { return 0; }
static uint32_t phone_busy(void) { return 0; }
static uint32_t stock_bt_connected(void) { return 0; }
static uint32_t stock_bt_active_slot(void) { return 0; }
static uint32_t read_bt_devices(void *t) { (void)t; return 0; }
static uint32_t load(const uint32_t *v) { return __atomic_load_n(v, __ATOMIC_ACQUIRE); }
static void store(uint32_t *v, uint32_t x) { __atomic_store_n(v, x, __ATOMIC_RELEASE); }
static void bytes(uint8_t *to, const uint8_t *from, unsigned n) {
    volatile uint8_t *out = to;
    while (n--) *out++ = from ? *from++ : 0;
}
static uint32_t stock_isc_send(uint32_t service, uint32_t op, uint32_t len,
                               const uint8_t *p, uint32_t callback) {
    CHECK(!service && op == 0xd4 && len <= 120 && !callback);
    bytes(sent, p, len);
    sent_length = len;
    ++sends;
    return send_error;
}
#include "../panel/port/avh811/prefs.h"
#include "../panel/port/avh811/phone_volume.h"

int32_t material_native_prefs(uint8_t *out, size_t len) {
    CHECK(len == PREFS_RECORD);
    bytes(out, ui, PREFS_RECORD);
    return 0;
}
int32_t material_native_prefs_restore(const uint8_t *record, size_t len, uint32_t keep) {
    CHECK(keep <= 1 && len == (record ? PREFS_RECORD : 0));
    if (record) {
        bytes(restored, record, PREFS_RECORD);
        bytes(ui, record, PREFS_RECORD);
        ++restores;
    }
    kept = keep;
    return 1;
}

static void make(uint8_t *record, uint8_t value) {
    bytes(record, 0, PREFS_RECORD);
    record[0] = 'A'; record[1] = 'V'; record[2] = 'H'; record[3] = 'P';
    record[4] = 1; record[5] = PREFS_RECORD; record[20] = value;
    uint32_t crc = prefs_crc(record);
    for (unsigned i = 0; i < 4; ++i) record[92 + i] = (uint8_t)(crc >> (8 * i));
    CHECK(prefs_record_valid(record));
}
/* Stock dispatch strips the sync bytes and converts total to payload size. */
static _Alignas(4) uint8_t msg[6 + PREFS_LONG];
static void answer(unsigned op, unsigned seq, unsigned status, const uint8_t *record) {
    unsigned length = record ? PREFS_LONG : PREFS_SHORT;
    bytes(msg, 0, sizeof msg);
    msg[0] = 16; msg[2] = 0xd4; msg[4] = (uint8_t)length;
    prefs_header(msg + 6, op | PREFS_ACK, seq, record ? PREFS_RECORD : 0, status);
    if (record) bytes(msg + 14, record, PREFS_RECORD);
    void (*receive)(const uint8_t *) = (void (*)(const uint8_t *))(uintptr_t)load(&slot);
    CHECK(receive == phone_volume_receive);
    receive(msg);
}
static void reply(unsigned status, const uint8_t *record) {
    answer(sent[4], sent[5], status, record);
}
static uint32_t now;
/* One controller pass: exchange, then apply and capture as application() does. */
static void run(uint32_t ms) {
    now += ms;
    prefs_poll(now);
    (void)prefs_apply();
}
static void reboot(uint8_t value) {
    bytes((uint8_t *)&pf, 0, sizeof pf);
    slot = sends = restores = kept = send_error = 0;
    version = 823;
    now = 100000;
    make(ui, value);
    prefs_capture();
}

static void stock_linux(void) {
    reboot(1);
    version = 820;
    bytes((uint8_t *)&pf, 0, sizeof pf);
    prefs_capture();
    for (unsigned i = 0; i < 100; ++i) run(1000);
    version = 822;
    for (unsigned i = 0; i < 100; ++i) run(1000);
    version = UINT32_MAX; /* unread or invalid version */
    run(1000);
    CHECK(!sends && !slot && !pf.have && !kept);
}
static void framing(void) {
    reboot(1);
    run(10);
    CHECK(sends == 1 && sent_length == PREFS_SHORT && prefs_magic(sent));
    CHECK(sent[4] == PREFS_LOAD && sent[5] == 1 && !sent[6] && !sent[7]);
    uint32_t waiting = load(&pf.mailbox);
    _Alignas(4) uint8_t record[96];
    make(record, 9);
    answer(PREFS_LOAD, 2, PREFS_OK, record);  /* wrong sequence */
    answer(PREFS_SAVE, 1, PREFS_OK, 0);       /* wrong operation */
    answer(PREFS_LOAD, 1, PREFS_IO + 1, 0);   /* unknown status */
    answer(PREFS_LOAD, 1, PREFS_OK, 0);       /* record missing */
    answer(PREFS_LOAD, 1, PREFS_EMPTY, record); /* record unwanted */
    CHECK(load(&pf.mailbox) == waiting);
    record[20] ^= 1;
    answer(PREFS_LOAD, 1, PREFS_OK, record); /* corrupted in transit */
    CHECK(load(&pf.mailbox) == waiting);
    /* Each corrupted envelope byte is rejected. */
    answer(PREFS_LOAD, 1, PREFS_EMPTY, 0);
    CHECK(load(&pf.mailbox) != waiting);
    store(&pf.mailbox, waiting);
    static const uint8_t critical[] = {0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12};
    for (unsigned i = 0; i < sizeof critical; ++i) {
        msg[critical[i]] ^= 0x40;
        phone_volume_receive(msg);
        msg[critical[i]] ^= 0x40;
        CHECK(load(&pf.mailbox) == waiting);
    }
    phone_volume_receive(0);
    /* A volume reply on the shared slot leaves preferences alone. */
    _Alignas(4) uint8_t volume[22] = {16, 0, 0xd4, 0, 16, 0};
    vol_pack(volume + 6, 0x1ff, 0, VOL_REPLY);
    phone_volume_receive(volume);
    CHECK(load(&pf.mailbox) == waiting);
}
static void restore_then_save(void) {
    reboot(1);
    run(10);
    _Alignas(4) uint8_t record[96];
    make(record, 7);
    reply(PREFS_OK, record);
    reply(PREFS_OK, record); /* duplicate */
    run(10);
    CHECK(restores == 1 && kept == 1 && restored[20] == 7);
    for (unsigned i = 0; i < 100; ++i) run(1000);
    CHECK(sends == 1); /* Nothing changed, nothing written. */

    /* A burst of edits becomes one write, after two quiet seconds. */
    for (uint8_t value = 10; value < 40; ++value) {
        make(ui, value);
        prefs_capture();
        run(100);
    }
    run(PREFS_QUIET_MS - 200);
    CHECK(sends == 1);
    run(200);
    CHECK(sends == 2 && sent_length == PREFS_LONG && sent[4] == PREFS_SAVE && sent[6] == 96);
    CHECK(sent[8 + 20] == 39 && prefs_record_valid(sent + 8));
    /* An edit while the write is in flight is saved by the next one. */
    make(ui, 40);
    prefs_capture();
    run(100);
    reply(PREFS_OK, 0);
    run(100);
    CHECK(kept && sends == 2);
    run(PREFS_SPACING_MS - 100); /* spacing counts from the acknowledgement */
    CHECK(sends == 2);
    run(100);
    CHECK(sends == 3 && sent[8 + 20] == 40);
    reply(PREFS_OK, 0);
    for (unsigned i = 0; i < 100; ++i) run(1000);
    CHECK(sends == 3 && kept);
    /* Going back to the stored value before the write leaves nothing to do. */
    make(ui, 41);
    prefs_capture();
    run(100);
    make(ui, 40);
    prefs_capture();
    for (unsigned i = 0; i < 10; ++i) run(1000);
    CHECK(sends == 3);
}
static void empty_and_failures(void) {
    reboot(1);
    run(10);
    reply(PREFS_NOT_READY, 0);
    run(10);
    CHECK(!pf.loaded && sends == 1 && !kept);
    run(2000);
    CHECK(sends == 2 && sent[4] == PREFS_LOAD);
    reply(PREFS_EMPTY, 0);
    run(10);
    CHECK(pf.loaded && !kept && !restores);
    run(PREFS_QUIET_MS);
    CHECK(sends == 3 && sent[4] == PREFS_SAVE && !kept); /* not claimed yet */
    reply(PREFS_IO, 0);
    run(10);
    CHECK(!kept);
    run(5000);
    CHECK(sends == 4);
    reply(PREFS_OK, 0);
    run(10);
    CHECK(kept);

    /* A missing reply withdraws the claim; its late arrival is ignored. */
    make(ui, 2);
    prefs_capture();
    run(100);
    run(PREFS_SPACING_MS);
    CHECK(sends == 5);
    unsigned seq = sent[5];
    run(PREFS_TIMEOUT_MS);
    CHECK(!kept && !load(&pf.mailbox));
    answer(PREFS_SAVE, seq, PREFS_OK, 0);
    CHECK(!load(&pf.mailbox));
    /* Retries slow down and stay bounded. */
    uint32_t before = sends;
    for (unsigned i = 0; i < 3600; ++i) run(1000);
    CHECK(sends - before >= 40 && sends - before <= 70);
    run(70000);
    reply(PREFS_OK, 0);
    run(10);
    CHECK(kept);

    reboot(1);
    send_error = 240;
    run(10);
    CHECK(sends == 1 && !load(&pf.mailbox) && !kept);
    run(10);
    CHECK(sends == 1);

    reboot(1);
    run(10);
    reply(PREFS_CORRUPT, 0);
    run(10);
    run(PREFS_QUIET_MS);
    CHECK(sends == 2 && sent[4] == PREFS_SAVE && !restores);
}
static void volatile_data(void) {
    reboot(1);
    run(10);
    reply(PREFS_VOLATILE, 0);
    run(10);
    for (uint8_t value = 2; value < 60; ++value) {
        make(ui, value);
        prefs_capture();
        run(1000);
    }
    CHECK(sends == 1 && !kept && pf.off);
}
static void foreign_slot(void) {
    reboot(1);
    slot = 0x11223344;
    run(10);
    CHECK(!sends && slot == 0x11223344);
}

void _start(void) {
    stock_linux();
    framing();
    restore_then_save();
    empty_and_failures();
    volatile_data();
    foreign_slot();
    SAY("AVH-PREFS-ARM-PASS");
    finish(0);
}
