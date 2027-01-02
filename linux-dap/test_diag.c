/* AVD1 diagnostics through the real ISC bridge, preloaded over mocks. Compiled
 * once as the mock libisc (-DAVH_DIAG_MOCK) and once as the caller. */
#include "avh_dap_sys.h"
#include "avh_diag.h"

extern int ISC_read(int ch, void *buf, int len);
extern int ISC_write(int a, int b, const void *buf, int len);
extern void mock_isc_reset(void);
extern void mock_isc_push(const void *data, int copy_len, int rc, int err);
extern int mock_diag_reply(uint8_t *out);

#ifdef AVH_DIAG_MOCK
static uint8_t g_reply[24];
static int g_replies;

AVH_EXPORT int ISC_write(int a, int b, const void *buf, int len) {
    if (a || b || len != 24) return -1;
    memcpy(g_reply, buf, 24);
    ++g_replies;
    return 0;
}

AVH_EXPORT int mock_diag_reply(uint8_t *out) {
    memcpy(out, g_reply, 24);
    return g_replies;
}
#else

#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
extern char *strstr(const char *s, const char *needle);
#endif

#define CHECK(x) do { if (!(x)) { printf("FAIL %s:%d %s\n", __FILE__, __LINE__, #x); _exit(1); } } while (0)

/* Push one private frame, then prove the bridge consumed it. */
static void deliver(const uint8_t *payload) {
    uint8_t frame[24] = {0x5a, 0xa5, 0, 0, 0xd4, 0, 24, 0};
    uint8_t got[64];
    memcpy(frame + 8, payload, 16);
    mock_isc_reset();
    mock_isc_push(frame, 24, 24, 0);
    CHECK(ISC_read(1, got, sizeof got) == -1);
}

static long slurp(const char *path, char *out, long cap) {
    int fd = open(path, O_RDONLY, 0);
    if (fd < 0) return -1;
    long n = read(fd, out, (size_t)cap - 1);
    close(fd);
    if (n >= 0) out[n] = 0;
    return n;
}

static void put_file(const char *path, const char *text) {
    (void)unlink(path);
    int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0600);
    CHECK(fd >= 0);
    CHECK(write(fd, text, strlen(text)) == (long)strlen(text));
    close(fd);
}

static void query(const char *status, uint8_t state, uint8_t configured,
                  uint8_t platform, uint8_t error, uint8_t seq) {
    static int replies;
    if (status) put_file("./diag-status", status);
    else (void)unlink("./diag-status");
    uint8_t p[16] = {0}, reply[24];
    uint32_t ticket = 0x12345600u | seq;
    vol_put(p + 5, ticket);
    diag_seal(p, DIAG_QUERY);
    deliver(p);
    CHECK(mock_diag_reply(reply) == ++replies);
    CHECK(reply[0] == 0x5a && reply[1] == 0xa5 && reply[2] == VOL_SERVICE &&
          reply[4] == 0xd4 && reply[6] == 24);
    const uint8_t *r = reply + 8;
    CHECK(diag_valid(r) && r[4] == DIAG_NET && vol_get(r + 9) == ticket);
    if (r[5] != state || r[6] != configured || r[7] != platform || r[8] != error) {
        printf("FAIL %s -> %u %u %u %u\n", status ? status : "(missing)", r[5], r[6], r[7], r[8]);
        _exit(1);
    }
}

int main(void) {
    static char log[64 * 1024];
    uint8_t p[16] = {0};
    (void)unlink("./diag.log");
    (void)unlink("./diag.log.1");

    p[5] = 9; p[6] = 12; p[7] = 0; vol_put(p + 8, 7); p[12] = 3;
    diag_seal(p, DIAG_EVENT);
    deliver(p);
    CHECK(slurp("./diag.log", log, sizeof log) > 0);
    CHECK(strstr(log, "event=volume_osd a=12 b=0 value=7 seq=3\n"));

    uint8_t s[16] = {0};
    s[5] = 5; s[7] = 1 | (3 << 1) | 8 | (2 << 4); s[8] = 21; s[11] = 100; s[12] = 48; s[13] = 2;
    diag_seal(s, DIAG_STATE);
    deliver(s);
    CHECK(slurp("./diag.log", log, sizeof log) > 0);
    CHECK(strstr(log, "state front=5 ext=0 bt_connected=1 bt_play_state=3 bt_audio_enabled=1 "
                      "bt_slot=2 volume=21 mute=0 dimmer=0 backlight=100 "
                      "brightness_request=48 wheel=2\n"));

    uint8_t off[16] = {0};
    off[5] = 23; off[6] = 1; vol_put(off + 8, 3000); off[12] = 4;
    diag_seal(off, DIAG_EVENT);
    deliver(off);
    off[5] = 24; off[6] = 3; off[12] = 5;
    diag_seal(off, DIAG_EVENT);
    deliver(off);
    off[5] = 25; off[6] = 6; off[7] = 1; vol_put(off + 8, 22);
    diag_seal(off, DIAG_EVENT);
    deliver(off);
    off[5] = 26; off[6] = 40; off[7] = 1; vol_put(off + 8, 0x8d150050u); off[12] = 6;
    diag_seal(off, DIAG_EVENT);
    deliver(off);
    CHECK(slurp("./diag.log", log, sizeof log) > 0);
    CHECK(strstr(log, "event=frame_copy a=40 b=1 value=2366963792 seq=6\n"));
    CHECK(strstr(log, "event=material_home a=6 b=1 value=22 seq=5\n"));
    CHECK(strstr(log, "event=material_off a=1 b=0 value=3000 seq=4\n"));
    CHECK(strstr(log, "event=material_wait a=3 b=0 value=3000 seq=5\n"));

    /* A corrupted private frame is consumed and records nothing. */
    long before = slurp("./diag.log", log, sizeof log);
    p[8] ^= 1;
    deliver(p);
    CHECK(slurp("./diag.log", log, sizeof log) == before);

    (void)unlink("./diag-profile");
    query(NULL, 15, 0, 0, 0, 1);
    put_file("./diag-profile", "{}");
    query(NULL, 0, 0, 0, 0, 2);
    char status[320];
    snprintf(status, sizeof status, "{\"state\":\"ApReady\",\"owner_pid\":%d,\"configured\":3,"
        "\"platform\":1,\"error\":0,\"interface\":\"wlan0\",\"bus\":\"usb\",\"ssid\":\"Private\"}\n", getpid());
    query(status, 3, 3, 1, 0, 3);
    query("{\"state\":\"RadioDetected\",\"bus\":\"usb\"}\n", 2, 0, 0, 0, 4);
    snprintf(status, sizeof status, "{\"state\":\"Disconnected\",\"owner_pid\":%d,\"configured\":3,"
        "\"platform\":2,\"error\":5,\"interface\":null,\"bus\":\"usb\"}\n", getpid());
    query(status, 11, 3, 2, 5, 5);
    query("{\"state\":\"ApReady\",\"owner_pid\":0,\"configured\":3,\"platform\":1,\"error\":0,\"interface\":null}\n",
          13, 0, 0, 0, 6);
    query("{\"state\":\"NoSuchState\"}\n", 14, 0, 0, 0, 7);
    query("not json", 14, 0, 0, 0, 8);
    query("{\"state\":\"ApReady\",\"bus\":\"usb\"}\n", 14, 0, 0, 0, 9);
    query("{\"state\":\"ProjectionActive\",\"owner_pid\":1,\"configured\":259,\"platform\":1,"
          "\"error\":0,\"interface\":null}\n", 14, 0, 0, 0, 10);
    snprintf(status, sizeof status, "{\"state\":\"RadioDetected\",\"owner_pid\":%d,\"configured\":3,"
        "\"platform\":1,\"error\":0,\"interface\":\"wlan0\",\"bus\":\"usb\",\"ssid\":\"Private\"}\n", getpid());
    query(status, 2, 3, 1, 0, 11);
    before = slurp("./diag.log", log, sizeof log);
    CHECK(strstr(log, "net state=11 configured=3 platform=2 error=5\n"));
    CHECK(!strstr(log, "Private"));
    query(status, 2, 3, 1, 0, 12);
    CHECK(slurp("./diag.log", log, sizeof log) == before);
    p[5] = 13; /* generic system actions are never exported */
    diag_seal(p, DIAG_EVENT);
    deliver(p);
    CHECK(slurp("./diag.log", log, sizeof log) == before);
    p[5] = 9;
    diag_seal(p, DIAG_EVENT);

    /* The tmpfs log stays bounded: one rotation, no unbounded growth. */
    for (int i = 0; i < 2000; ++i) deliver(p);
    CHECK(slurp("./diag.log", log, sizeof log) > 0 && strlen(log) <= 49 * 1024);
    CHECK(slurp("./diag.log.1", log, sizeof log) > 0 && strlen(log) <= 49 * 1024);

    printf("AVH-DIAG-BRIDGE-PASS\n");
    return 0;
}
#endif
