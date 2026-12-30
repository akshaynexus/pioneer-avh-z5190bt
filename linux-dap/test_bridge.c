/*
 * test_bridge.c - Comprehensive unit test suite for libavh_isc_bridge.so.
 *
 * Run with:
 *   LD_PRELOAD=./libavh_isc_bridge.so ./test_bridge
 * (and identically under qemu-arm against Pioneer's glibc 2.19).
 */
#include "avh_dap_cfg.h"

extern int ISC_read(int ch, void *buf, int len);
extern void mock_isc_reset(void);
extern void mock_isc_push(const void *data, int copy_len, int rc, int err);
extern int mock_isc_call_count(void);
extern int mock_isc_last_ch(void);

static int g_failures = 0;

#define CHECK(cond, fmt, ...)                                                               \
    do {                                                                                    \
        if (!(cond)) {                                                                      \
            fprintf(stderr, "FAIL [%s:%d]: " fmt "\n", __func__, __LINE__, ##__VA_ARGS__);  \
            g_failures++;                                                                   \
        }                                                                                   \
    } while (0)

static uint16_t test_crc16_ccitt(const uint8_t *data, size_t len) {
    uint16_t crc = 0xFFFFu;
    for (size_t i = 0u; i < len; ++i) {
        crc ^= (uint16_t)((uint16_t)data[i] << 8);
        for (int b = 0; b < 8; ++b) {
            if (crc & 0x8000u) {
                crc = (uint16_t)((crc << 1) ^ 0x1021u);
            } else {
                crc = (uint16_t)(crc << 1);
            }
        }
    }
    return crc;
}

static void build_dap1_frame(uint8_t out[24],
                             uint8_t enabled, uint8_t profile, uint8_t ieq,
                             uint8_t dialogue, uint8_t bass, uint8_t leveler,
                             uint8_t virt, uint8_t width, uint8_t space, uint8_t seq) {
    static const uint8_t HDR[8] = { 0x5au, 0xa5u, 0x00u, 0x00u, 0xd4u, 0x00u, 0x18u, 0x00u };
    memcpy(out, HDR, 8u);
    out[8]  = 'D';
    out[9]  = 'A';
    out[10] = 'P';
    out[11] = '1';
    out[12] = enabled;
    out[13] = profile;
    out[14] = ieq;
    out[15] = dialogue;
    out[16] = bass;
    out[17] = leveler;
    out[18] = virt;
    out[19] = width;
    out[20] = space;
    out[21] = seq;
    uint16_t crc = test_crc16_ccitt(out + 8u, 14u);
    out[22] = (uint8_t)(crc & 0xFFu);
    out[23] = (uint8_t)((crc >> 8) & 0xFFu);
}

static bool read_cfg_file(const char *path, avh_dap_cfg_t *out, uint32_t *out_gen) {
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return false;
    avh_dap_cfg_bin_t bin;
    long n = read(fd, &bin, sizeof(bin));
    close(fd);
    if (n != (long)sizeof(bin)) return false;
    if (!avh_dap_cfg_unpack(&bin, out)) return false;
    if (out_gen) *out_gen = bin.generation;
    return true;
}

/* (1) Constructor stripped libavh_isc_bridge.so from LD_PRELOAD */
static void test_1_preload_strip(void) {
    const char *lp = getenv("LD_PRELOAD");
    const char *expect = getenv("AVH_TEST_EXPECT_LD_PRELOAD");
    if (expect && expect[0] != '\0') {
        CHECK(lp != NULL && strcmp(lp, expect) == 0,
              "Expected LD_PRELOAD='%s', got '%s'", expect, lp ? lp : "(null)");
    } else {
        CHECK(lp == NULL, "Expected LD_PRELOAD unset, got '%s'", lp ? lp : "(null)");
    }
    printf("  [PASS] (1) libavh_isc_bridge.so constructor stripped LD_PRELOAD (remaining=%s)\n",
           lp ? lp : "<unset>");
}

/* (2) Valid 0xd4 DAP1 frames intercepted, written to cfg file, and swallowed seamlessly */
static void test_2_valid_dap1_intercept(const char *cfg_path) {
    /* Sanity-check standard CRC16-CCITT vector "123456789" == 0x29B1 */
    const uint8_t vec[9] = { '1','2','3','4','5','6','7','8','9' };
    CHECK(test_crc16_ccitt(vec, 9u) == 0x29B1u, "CRC16-CCITT vector mismatch");

    mock_isc_reset();
    unlink(cfg_path);

    uint8_t f1[24], f2[24];
    build_dap1_frame(f1, 1u, 3u, 2u, 1u, 0u, 1u, 2u, 125u, 1u, 7u);
    build_dap1_frame(f2, 1u, 2u, 5u, 3u, 1u, 1u, 2u, 140u, 2u, 8u);

    uint8_t ordinary[16] = {
        0x5au, 0xa5u, 0x00u, 0x00u, 0x11u, 0x00u, 0x10u, 0x00u,
        0xdeu, 0xadu, 0xbeu, 0xefu, 0x01u, 0x02u, 0x03u, 0x04u
    };

    /* Push two back-to-back DAP1 frames followed by an ordinary stock frame. */
    mock_isc_push(f1, 24, 24, 0);
    mock_isc_push(f2, 24, 24, 0);
    mock_isc_push(ordinary, 16, 16, 0);

    uint8_t rx[0x80];
    memset(rx, 0xCC, sizeof(rx));
    int rc = ISC_read(1, rx, (int)sizeof(rx));
    CHECK(rc == 16, "Expected ordinary frame len=16, got %d", rc);
    CHECK(memcmp(rx, ordinary, 16u) == 0, "Ordinary frame bytes altered");
    CHECK(mock_isc_call_count() == 3, "Expected 3 real ISC_read calls, got %d", mock_isc_call_count());

    avh_dap_cfg_t cfg;
    uint32_t gen = 0u;
    CHECK(read_cfg_file(cfg_path, &cfg, &gen), "Config file was not written by ISC bridge");
    CHECK(gen == 4u, "Expected gen=4 after two writes (2 -> 4), got %u", gen);
    CHECK(cfg.enabled == 1u && cfg.profile == 2u && cfg.ieq == 5u &&
          cfg.dialogue == 3u && cfg.bass_enhancer == 1u && cfg.volume_leveler == 1u &&
          cfg.virtualizer == 2u && cfg.stereo_width == 140u && cfg.space == 2u,
          "Config fields did not match final DAP1 frame");

    /* Verify trailing bytes after 24-byte DAP1 frame (real_rc > 24, e.g. 32) also work */
    mock_isc_reset();
    uint8_t f3[32];
    memset(f3, 0, sizeof(f3));
    build_dap1_frame(f3, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 100u, 0u, 9u);
    mock_isc_push(f3, 32, 32, 0);
    mock_isc_push(ordinary, 16, 16, 0);
    rc = ISC_read(1, rx, (int)sizeof(rx));
    CHECK(rc == 16, "Expected 16 after 32-byte padded DAP1 frame, got %d", rc);
    CHECK(read_cfg_file(cfg_path, &cfg, &gen), "Config read after f3 failed");
    CHECK(gen == 6u && cfg.enabled == 0u && cfg.profile == 0u && cfg.stereo_width == 100u,
          "f3 bypass update failed (gen=%u enabled=%u)", gen, cfg.enabled);

    printf("  [PASS] (2) Valid 0xd4 DAP1 interception, atomic config writes, and seamless loop\n");
}

static void test_dap2_music(const char *cfg_path) {
    uint8_t frame[24], rx[128], ordinary[] = { 1, 2, 3, 4 };
    avh_dap_cfg_t cfg;
    uint32_t gen;
    mock_isc_reset();
    unlink(cfg_path);
    build_dap1_frame(frame, 0, 0, 0, 0, 0, 0, 0, 100, 0, 1);
    frame[11] = '2';
    uint32_t bits = 1 | 3 << 1 | 5 << 4 | 2 << 7 | 1 << 9 | 1 << 10 |
        2 << 11 | 1 << 13 | 7 << 15 | 3 << 19;
    frame[12] = bits;
    frame[13] = bits >> 8;
    frame[14] = bits >> 16;
    frame[15] = 125;
    frame[16] = 80;
    frame[17] = 37;
    frame[18] = 0;
    frame[19] = 'X';
    frame[20] = '2';
    uint16_t crc = test_crc16_ccitt(frame + 8, 14);
    frame[22] = crc;
    frame[23] = crc >> 8;
    mock_isc_push(frame, 24, 24, 0);
    mock_isc_push(ordinary, 4, 4, 0);
    CHECK(ISC_read(1, rx, sizeof rx) == 4 && memcmp(rx, ordinary, 4) == 0, "DAP2 forwarding failed");
    CHECK(read_cfg_file(cfg_path, &cfg, &gen) && gen == 2 &&
          cfg.music_hp == 7 && cfg.music_filter == 3 && cfg.delay_l == 80 && cfg.delay_r == 37 &&
          cfg.enabled && cfg.profile == 3 && cfg.ieq == 5 && cfg.dialogue == 2 &&
          cfg.bass_enhancer && cfg.volume_leveler && cfg.virtualizer == 2 &&
          cfg.space == 1 && cfg.stereo_width == 125, "DAP2 decode mismatch");
    const uint8_t bad[][2] = { {16,81}, {17,81}, {18,1}, {14,0x20}, {14,0x07}, {19,0} };
    for (unsigned i = 0; i < sizeof bad / sizeof bad[0]; ++i) {
        uint8_t copy[24];
        memcpy(copy, frame, sizeof copy);
        copy[bad[i][0]] = bad[i][1];
        crc = test_crc16_ccitt(copy + 8, 14);
        copy[22] = crc;
        copy[23] = crc >> 8;
        mock_isc_push(copy, 24, 24, 0);
        CHECK(ISC_read(1, rx, sizeof rx) == 24 && !memcmp(rx, copy, sizeof copy), "bad DAP2 accepted");
    }
    build_dap1_frame(frame, 0, 0, 0, 0, 0, 0, 0, 100, 0, 2);
    mock_isc_push(frame, 24, 24, 0);
    mock_isc_push(ordinary, 4, 4, 0);
    CHECK(ISC_read(1, rx, sizeof rx) == 4 && read_cfg_file(cfg_path, &cfg, &gen) &&
          gen == 4 && avh_dap_cfg_is_bypass(&cfg), "legacy reset left DAP2 filters active");
    printf("  [PASS] DAP2 music filters, delay validation and DAP1 reset\n");
}

/* (3) Bad CRC, wrong header/magic, ch != 1, short len, and EVERY out-of-range field rejected */
static void test_3_reject_invalid_frames(const char *cfg_path) {
    avh_dap_cfg_t sentinel = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    CHECK(avh_dap_cfg_write_file(cfg_path, &sentinel) == 0, "write sentinel failed");
    avh_dap_cfg_t before;
    uint32_t gen_before = 0u;
    CHECK(read_cfg_file(cfg_path, &before, &gen_before), "read sentinel failed");

    uint8_t bad[24];
    uint8_t rx[0x80];

    /* 3a. Bad CRC16 */
    mock_isc_reset();
    build_dap1_frame(bad, 1u, 4u, 4u, 3u, 1u, 1u, 2u, 150u, 2u, 1u);
    bad[22] ^= 0x01u;
    mock_isc_push(bad, 24, 24, 0);
    CHECK(ISC_read(1, rx, (int)sizeof(rx)) == 24, "Bad CRC frame must return verbatim");
    CHECK(memcmp(rx, bad, 24u) == 0, "Bad CRC frame bytes must be untouched");

    /* 3b. Wrong header byte (opcode 0xd5 instead of 0xd4) */
    mock_isc_reset();
    build_dap1_frame(bad, 1u, 4u, 4u, 3u, 1u, 1u, 2u, 150u, 2u, 2u);
    bad[4] = 0xd5u;
    mock_isc_push(bad, 24, 24, 0);
    CHECK(ISC_read(1, rx, (int)sizeof(rx)) == 24, "Wrong opcode must return verbatim");
    CHECK(memcmp(rx, bad, 24u) == 0, "Wrong opcode bytes untouched");

    /* 3c. Wrong magic ('DAP2' with valid CRC over DAP2!) */
    mock_isc_reset();
    build_dap1_frame(bad, 1u, 4u, 4u, 3u, 1u, 1u, 2u, 150u, 2u, 3u);
    bad[11] = '2';
    uint16_t c_magic = test_crc16_ccitt(bad + 8u, 14u);
    bad[22] = (uint8_t)(c_magic & 0xFFu);
    bad[23] = (uint8_t)((c_magic >> 8) & 0xFFu);
    mock_isc_push(bad, 24, 24, 0);
    CHECK(ISC_read(1, rx, (int)sizeof(rx)) == 24, "Wrong magic must return verbatim");

    /* 3d. ch != 1 with completely valid DAP1 frame */
    mock_isc_reset();
    build_dap1_frame(bad, 1u, 4u, 4u, 3u, 1u, 1u, 2u, 150u, 2u, 4u);
    mock_isc_push(bad, 24, 24, 0);
    CHECK(ISC_read(0, rx, (int)sizeof(rx)) == 24, "ch=0 must return verbatim");
    CHECK(mock_isc_last_ch() == 0, "ch=0 not forwarded");
    mock_isc_push(bad, 24, 24, 0);
    CHECK(ISC_read(2, rx, (int)sizeof(rx)) == 24, "ch=2 must return verbatim");

    /* 3e. Short return (real_rc == 23 < 24) */
    mock_isc_reset();
    build_dap1_frame(bad, 1u, 4u, 4u, 3u, 1u, 1u, 2u, 150u, 2u, 5u);
    mock_isc_push(bad, 23, 23, 0);
    CHECK(ISC_read(1, rx, (int)sizeof(rx)) == 23, "short frame must return verbatim");

    /* 3f. Every single out-of-range field WITH valid CRC16! */
    struct { uint8_t en, pr, ieq, dlg, bass, lvl, virt, wid, spc; const char *why; } oob[] = {
        { 2u, 1u, 1u, 1u, 0u, 0u, 0u, 100u, 0u, "enabled=2" },
        { 1u, 6u, 1u, 1u, 0u, 0u, 0u, 100u, 0u, "profile=6" },
        { 1u, 1u, 6u, 1u, 0u, 0u, 0u, 100u, 0u, "ieq=6" },
        { 1u, 1u, 1u, 4u, 0u, 0u, 0u, 100u, 0u, "dialogue=4" },
        { 1u, 1u, 1u, 1u, 2u, 0u, 0u, 100u, 0u, "bass=2" },
        { 1u, 1u, 1u, 1u, 0u, 2u, 0u, 100u, 0u, "leveler=2" },
        { 1u, 1u, 1u, 1u, 0u, 0u, 3u, 100u, 0u, "virtualizer=3" },
        { 1u, 1u, 1u, 1u, 0u, 0u, 0u,  49u, 0u, "stereo_width=49" },
        { 1u, 1u, 1u, 1u, 0u, 0u, 0u, 151u, 0u, "stereo_width=151" },
        { 1u, 1u, 1u, 1u, 0u, 0u, 0u, 100u, 3u, "space=3" },
    };
    for (size_t i = 0u; i < sizeof(oob) / sizeof(oob[0]); ++i) {
        mock_isc_reset();
        build_dap1_frame(bad, oob[i].en, oob[i].pr, oob[i].ieq, oob[i].dlg,
                         oob[i].bass, oob[i].lvl, oob[i].virt, oob[i].wid, oob[i].spc, (uint8_t)i);
        mock_isc_push(bad, 24, 24, 0);
        int r = ISC_read(1, rx, (int)sizeof(rx));
        CHECK(r == 24, "OOB %s must return verbatim (got %d)", oob[i].why, r);
        CHECK(memcmp(rx, bad, 24u) == 0, "OOB %s bytes altered", oob[i].why);
    }

    avh_dap_cfg_t after;
    uint32_t gen_after = 0u;
    CHECK(read_cfg_file(cfg_path, &after, &gen_after), "read sentinel after failed");
    CHECK(gen_after == gen_before && avh_dap_cfg_equal(&before, &after),
          "Invalid frames must NEVER modify config file (gen %u -> %u)", gen_before, gen_after);

    printf("  [PASS] (3) Bad CRC, wrong header/magic, ch!=1, short len & all 10 OOB fields rejected\n");
}

/* (4) Error returns (rc <= 0) preserve exact errno and buffer bytes untouched */
static void test_4_errors_and_errno(void) {
    mock_isc_reset();
    mock_isc_push(NULL, 0, -1, EINTR);
    mock_isc_push(NULL, 0, -1, EAGAIN);
    mock_isc_push(NULL, 0, -1, EIO);
    mock_isc_push(NULL, 0, 0, 0);

    uint8_t rx[32];
    memset(rx, 0x5Au, sizeof(rx));
    uint8_t orig[32];
    memcpy(orig, rx, sizeof(rx));

    errno = 0;
    CHECK(ISC_read(1, rx, 32) == -1 && errno == EINTR, "EINTR not preserved (errno=%d)", errno);
    errno = 0;
    CHECK(ISC_read(1, rx, 32) == -1 && errno == EAGAIN, "EAGAIN not preserved (errno=%d)", errno);
    errno = 0;
    CHECK(ISC_read(1, rx, 32) == -1 && errno == EIO, "EIO not preserved (errno=%d)", errno);
    errno = EINVAL;
    CHECK(ISC_read(1, rx, 32) == 0 && errno == EINVAL, "rc=0 or errno altered (errno=%d)", errno);
    CHECK(memcmp(rx, orig, sizeof(rx)) == 0, "Buffer modified on error/0-byte read");

    printf("  [PASS] (4) Errors (rc<=0) preserve exact errno (EINTR/EAGAIN/EIO) & buffer verbatim\n");
}

int main(void) {
    char cfg_path[128];
    snprintf(cfg_path, sizeof(cfg_path), "/tmp/avh-isc-test-%d.bin", (int)getpid());
    setenv("AVH_DAP_CFG_PATH", cfg_path, 1);
    unlink(cfg_path);

    printf("=== avh_isc_bridge Verification Suite ===\n");
    test_1_preload_strip();
    test_2_valid_dap1_intercept(cfg_path);
    test_dap2_music(cfg_path);
    test_3_reject_invalid_frames(cfg_path);
    test_4_errors_and_errno();

    unlink(cfg_path);

    if (g_failures > 0) {
        fprintf(stderr, "FAILED: %d check(s) failed.\n", g_failures);
        return 1;
    }
    printf("=== ALL ISC BRIDGE TESTS PASSED (0 failures) ===\n");
    return 0;
}
