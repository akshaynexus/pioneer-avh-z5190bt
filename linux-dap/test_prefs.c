/* Full save/restore chain with only the two libisc calls substituted:
 * mock ISC_read -> bridge preload -> socket -> avh-prefsd -> ISC_write.
 * test-prefs.sh runs it in a temporary directory that stands in for /data. */
#include "avh_dap_sys.h"
#include "avh_prefs_protocol.h"

#ifndef O_APPEND
#define O_APPEND 02000
#endif

#ifdef AVH_PREFS_MOCK
AVH_EXPORT int ISC_write(int ch, int flags, const void *buf, int len) {
    if (ch || flags || len < 8 + PREFS_SHORT || len > 8 + PREFS_LONG) return -1;
    if (!unlink("fifo-full")) return -4; /* the driver's transient error */
    int fd = open("isc-out", O_WRONLY | O_CREAT | O_APPEND, 0600);
    if (fd < 0) return -1;
    long n = write(fd, buf, (size_t)len);
    close(fd);
    return n == len ? len : -1;
}
#else
#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
extern int usleep(unsigned);
extern int mkdir(const char *, unsigned);
extern int rmdir(const char *);
extern int symlink(const char *, const char *);
#else
#include <sys/stat.h>
#endif
extern void mock_isc_push(const void *, int, int, int);
extern void mock_isc_reset(void);
extern int ISC_read(int, void *, int);
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "prefs FAIL %d %s\n", __LINE__, #x); _exit(1); } } while (0)
#define FILE_PATH "conf/avh-prefs.bin"
#define TEMP_PATH "conf/avh-prefs.tmp"

static long slurp(const char *path, uint8_t *out, size_t limit) {
    int fd = open(path, O_RDONLY);
    if (fd < 0) return -1;
    size_t used = 0;
    long n;
    while (used < limit && (n = read(fd, out + used, limit - used)) > 0) used += (size_t)n;
    close(fd);
    return (long)used;
}
static void put(const char *path, const void *data, size_t n) {
    (void)unlink(path);
    int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0600);
    CHECK(fd >= 0 && write(fd, data, n) == (long)n);
    close(fd);
}
static void mounts(const char *text) { put("mounts", text, strlen(text)); }
#define EXT4 "rootfs / rootfs rw 0 0\n/dev/mtdblock2 /data ext4 rw,noatime 0 0\n"

static void make(uint8_t *record, uint8_t value) {
    memset(record, 0, PREFS_RECORD);
    memcpy(record, "AVHP", 4);
    record[4] = 1;
    record[5] = PREFS_RECORD;
    record[20] = value;
    uint32_t crc = prefs_crc(record);
    for (unsigned i = 0; i < 4; ++i) record[PREFS_RECORD - 4 + i] = (uint8_t)(crc >> (8 * i));
    CHECK(prefs_record_valid(record));
}

/* Feed one controller frame to funcmng's read loop. The bridge must take it
 * and hand back only the stock message behind it. */
static void deliver(const uint8_t *payload, int n) {
    uint8_t frame[128] = {0x5a, 0xa5, 0, 0, 0xd4, 0, 0, 0}, buf[128];
    frame[6] = (uint8_t)(8 + n);
    memcpy(frame + 8, payload, (size_t)n);
    mock_isc_reset();
    mock_isc_push(frame, 8 + n, 8 + n, 0);
    mock_isc_push("stock", 5, 5, 0);
    CHECK(ISC_read(1, buf, sizeof buf) == 5 && !memcmp(buf, "stock", 5));
}
static long consumed;
static uint8_t reply[PREFS_LONG];
static unsigned seq;
static int exchange(unsigned op, const uint8_t *record) {
    uint8_t p[PREFS_LONG] = {0};
    int n = record ? PREFS_LONG : PREFS_SHORT;
    prefs_header(p, op, ++seq, record ? PREFS_RECORD : 0, 0);
    if (record) memcpy(p + PREFS_HEADER, record, PREFS_RECORD);
    deliver(p, n);
    static uint8_t out[65536];
    long size = 0;
    for (int i = 0; i < 3000; ++i) {
        size = slurp("isc-out", out, sizeof out);
        if (size >= consumed + 8 + PREFS_SHORT && size >= consumed + out[consumed + 6]) break;
        usleep(1000);
    }
    CHECK(size >= consumed + 8 + PREFS_SHORT);
    const uint8_t *f = out + consumed;
    int total = f[6];
    const uint8_t head[] = {0x5a, 0xa5, PREFS_SERVICE, 0, 0xd4, 0};
    CHECK(!memcmp(f, head, sizeof head) && !f[7] && size == consumed + total);
    consumed += total;
    memcpy(reply, f + 8, (size_t)(total - 8));
    CHECK(prefs_magic(reply) && reply[4] == (op | PREFS_ACK) && reply[5] == (seq & 255));
    CHECK(total == 8 + (reply[6] ? PREFS_LONG : PREFS_SHORT));
    return reply[7];
}
static int load(void) { return exchange(PREFS_LOAD, 0); }
static int save(const uint8_t *record) { return exchange(PREFS_SAVE, record); }
static void loads(const uint8_t *record) {
    CHECK(load() == PREFS_OK && reply[6] == PREFS_RECORD);
    CHECK(!memcmp(reply + PREFS_HEADER, record, PREFS_RECORD));
}

int main(void) {
    uint8_t one[PREFS_RECORD], two[PREFS_RECORD], file[256];
    make(one, 1);
    make(two, 2);

    /* Nothing is written until /data is a real filesystem. */
    CHECK(load() == PREFS_NOT_READY && !reply[6]);
    mounts("rootfs / rootfs rw 0 0\n");
    CHECK(load() == PREFS_NOT_READY && save(one) == PREFS_NOT_READY);
    mounts("tmpfs /data tmpfs rw 0 0\n");
    CHECK(load() == PREFS_VOLATILE && save(one) == PREFS_VOLATILE);
    mounts(EXT4 "tmpfs /data tmpfs rw 0 0\n"); /* the later mount is visible */
    CHECK(save(one) == PREFS_VOLATILE);
    mounts("/dev/x /database ext4 rw 0 0\n");
    CHECK(save(one) == PREFS_NOT_READY);
    CHECK(slurp(FILE_PATH, file, sizeof file) < 0);

    mounts(EXT4);
    CHECK(load() == PREFS_EMPTY && !reply[6]);
    CHECK(save(one) == PREFS_OK);
    loads(one);
    CHECK(slurp(FILE_PATH, file, sizeof file) == PREFS_RECORD && !memcmp(file, one, PREFS_RECORD));
    CHECK(slurp(TEMP_PATH, file, sizeof file) < 0);

    /* A directory in the temporary path makes every real write fail. */
    CHECK(!mkdir(TEMP_PATH, 0700) && !mkdir(TEMP_PATH "/keep", 0700));
    CHECK(save(one) == PREFS_OK); /* unchanged: no flash write */
    CHECK(save(two) == PREFS_IO);
    loads(one); /* the old record survives a failed replacement */
    CHECK(!rmdir(TEMP_PATH "/keep") && !rmdir(TEMP_PATH));

    /* A half-written temporary from a power cut is ignored and replaced. */
    put(TEMP_PATH, two, 11);
    loads(one);
    CHECK(save(two) == PREFS_OK);
    loads(two);

    /* Damage is reported, never returned, and a save repairs it. */
    size_t sizes[] = {0, 1, PREFS_RECORD - 1, PREFS_RECORD + 1, 200};
    for (unsigned i = 0; i < sizeof sizes / sizeof *sizes; ++i) {
        memset(file, 0, sizeof file);
        memcpy(file, two, PREFS_RECORD);
        put(FILE_PATH, file, sizes[i]);
        CHECK(load() == PREFS_CORRUPT && !reply[6]);
    }
    for (unsigned i = 0; i < PREFS_RECORD; i += 7) {
        memcpy(file, two, PREFS_RECORD);
        file[i] ^= 0x20;
        put(FILE_PATH, file, PREFS_RECORD);
        CHECK(load() == PREFS_CORRUPT);
    }
    CHECK(save(one) == PREFS_OK);
    loads(one);

    /* A future record version must survive use of an older overlay. */
    memcpy(file, two, PREFS_RECORD);
    file[4] = 2;
    put(FILE_PATH, file, PREFS_RECORD);
    CHECK(load() == PREFS_IO && save(one) == PREFS_IO);
    CHECK(slurp(FILE_PATH, file, sizeof file) == PREFS_RECORD && file[4] == 2);

    /* A link cannot redirect a read or a write, including the directory. */
    put("outside", two, PREFS_RECORD);
    CHECK(!unlink(FILE_PATH) && !symlink("../outside", FILE_PATH));
    CHECK(load() == PREFS_IO && save(one) == PREFS_IO);
    CHECK(slurp("outside", file, sizeof file) == PREFS_RECORD && !memcmp(file, two, PREFS_RECORD));
    CHECK(!unlink(FILE_PATH) && !rmdir("conf"));
    CHECK(!symlink(".", "conf"));
    CHECK(load() == PREFS_IO && save(one) == PREFS_IO);
    CHECK(slurp("avh-prefs.bin", file, sizeof file) < 0);
    CHECK(!unlink("conf"));
    CHECK(load() == PREFS_EMPTY && save(one) == PREFS_OK);
    loads(one);

    /* A momentarily full ISC FIFO is retried. */
    put("fifo-full", "x", 1);
    loads(one);
    CHECK(slurp("fifo-full", file, sizeof file) < 0);

    /* Malformed requests are consumed without a reply or a write. */
    uint8_t p[PREFS_LONG] = {0};
    prefs_header(p, PREFS_SAVE, 200, PREFS_RECORD, 0);
    memcpy(p + PREFS_HEADER, two, PREFS_RECORD);
    p[PREFS_HEADER + 20] ^= 1; /* bad record checksum */
    deliver(p, PREFS_LONG);
    deliver(p, PREFS_SHORT); /* truncated save */
    prefs_header(p, 9, 201, 0, 0);
    deliver(p, PREFS_SHORT); /* unknown operation */
    prefs_header(p, PREFS_LOAD, 202, PREFS_RECORD, 0);
    deliver(p, PREFS_SHORT); /* load with a length */
    usleep(100000);
    loads(one); /* exactly one new reply, and the record is unchanged */

    /* Other commands and lookalike frames still reach funcmng untouched. */
    uint8_t other[24] = {0x5a, 0xa5, 0, 0, 0xd5, 0, 24, 0, 'P', 'R', 'F', '1', PREFS_LOAD};
    uint8_t buf[128];
    mock_isc_reset();
    mock_isc_push(other, 24, 24, 0);
    CHECK(ISC_read(1, buf, sizeof buf) == 24 && !memcmp(buf, other, 24));
    other[4] = 0xd4;
    mock_isc_reset();
    mock_isc_push(other, 24, 24, 0);
    CHECK(ISC_read(0, buf, sizeof buf) == 24 && !memcmp(buf, other, 24)); /* other channel */
    printf("AVH-PREFS-STORE-PASS\n");
    return 0;
}
#endif
