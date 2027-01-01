/* avh-prefsd: Material's own preferences on /data, for the controller.
 *
 * One request per connection from the funcmng ISC bridge; one ISC reply.
 * Records are replaced atomically and an unchanged record is not rewritten.
 * A record on tmpfs would be lost at power-off, so /data is checked on each
 * request: stock data_mounter.sh mounts ext4 there and falls back to tmpfs.
 * The record is never interpreted beyond its envelope. */
#include "avh_dap_sys.h"
#include "avh_prefs_socket.h"

#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
extern long recv(int, void *, size_t, int);
struct pollfd { int fd; short events, revents; };
extern int poll(struct pollfd *, unsigned long, int);
#define POLLIN 1
extern int mkdir(const char *, unsigned);
extern int openat(int, const char *, int, ...);
extern int unlinkat(int, const char *, int);
extern int renameat(int, const char *, int, const char *);
#define O_DIRECTORY 040000 /* ARM EABI */
extern int fork(void);
extern int setsid(void);
extern int dup2(int, int);
extern int usleep(unsigned);
#else
#include <poll.h>
#endif
#ifndef O_EXCL
#define O_EXCL 0200
#endif

#ifndef AVH_PREFS_MOUNTS
#define AVH_PREFS_MOUNTS "/proc/mounts"
#endif
#ifndef AVH_PREFS_DATA
#define AVH_PREFS_DATA "/data"
#endif
#ifndef AVH_PREFS_DIR
#define AVH_PREFS_DIR "/data/conf"
#endif
#define PREFS_FILE "avh-prefs.bin"
#define PREFS_TEMP "avh-prefs.tmp"

/* One /proc/mounts line: device, mount point, type, ... */
static void mount_line(char *line, int *state) {
    char *point = strchr(line, ' ');
    if (!point) return;
    char *type = strchr(++point, ' ');
    if (!type) return;
    *type++ = 0;
    if (strcmp(point, AVH_PREFS_DATA)) return;
    *state = strncmp(type, "ext4 ", 5) ? PREFS_VOLATILE : PREFS_OK; /* last one wins */
}
static int data_state(void) {
    int fd = open(AVH_PREFS_MOUNTS, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return PREFS_NOT_READY;
    char chunk[512], line[256];
    unsigned used = 0;
    int state = PREFS_NOT_READY;
    long n;
    while ((n = read(fd, chunk, sizeof chunk)) > 0)
        for (long i = 0; i < n; ++i) {
            if (chunk[i] == '\n') {
                line[used] = 0;
                mount_line(line, &state);
                used = 0;
            } else if (used < sizeof line - 1) {
                line[used++] = chunk[i];
            }
        }
    close(fd);
    return n < 0 ? PREFS_NOT_READY : state;
}

static int load_record(int dir, uint8_t *record) {
    int fd = openat(dir, PREFS_FILE, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) return errno == ENOENT ? PREFS_EMPTY : PREFS_IO;
    uint8_t found[PREFS_RECORD + 1];
    size_t size = 0;
    long n = 1;
    while (size < sizeof found && (n = read(fd, found + size, sizeof found - size)) > 0)
        size += (size_t)n;
    close(fd);
    if (n < 0) return PREFS_IO;
    /* A future overlay may use a new format. Leave its file alone. */
    if (size >= 5 && !memcmp(found, "AVHP", 4) && found[4] > 1) return PREFS_IO;
    if (size != PREFS_RECORD || !prefs_record_valid(found)) return PREFS_CORRUPT;
    memcpy(record, found, PREFS_RECORD);
    return PREFS_OK;
}

static int save_record(int dir, const uint8_t *record) {
    uint8_t old[PREFS_RECORD];
    int stored = load_record(dir, old);
    if (stored == PREFS_IO) return PREFS_IO;
    /* Retry the directory sync if a previous rename completed but sync failed. */
    if (stored == PREFS_OK && !memcmp(old, record, PREFS_RECORD))
        return fsync(dir) ? PREFS_IO : PREFS_OK;
    (void)unlinkat(dir, PREFS_TEMP, 0);
    int fd = openat(dir, PREFS_TEMP, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0) return PREFS_IO;
    int ok = write(fd, record, PREFS_RECORD) == PREFS_RECORD && !fsync(fd);
    ok = !close(fd) && ok;
    if (!ok || renameat(dir, PREFS_TEMP, dir, PREFS_FILE)) {
        (void)unlinkat(dir, PREFS_TEMP, 0);
        return PREFS_IO;
    }
    return fsync(dir) ? PREFS_IO : PREFS_OK; /* also persist the rename */
}

/* Returns the reply payload length, or 0 for a malformed request. */
static int handle(const uint8_t *p, long n, uint8_t *reply) {
    if (n < PREFS_SHORT || !prefs_magic(p) || p[7]) return 0;
    unsigned op = p[4];
    int load = op == PREFS_LOAD && n == PREFS_SHORT && !p[6];
    if (!load && !(op == PREFS_SAVE && n == PREFS_LONG && p[6] == PREFS_RECORD &&
                   prefs_record_valid(p + PREFS_HEADER)))
        return 0;
    memset(reply, 0, PREFS_LONG);
    int status = data_state();
    if (!status) {
        /* Pin the real directory for the full transaction. Never follow a
         * redirected conf directory or a symlink in place of the record. */
        if (!load) (void)mkdir(AVH_PREFS_DIR, 0755);
        int dir = open(AVH_PREFS_DIR, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        if (dir < 0) {
            status = load && errno == ENOENT ? PREFS_EMPTY : PREFS_IO;
        } else {
            status = load ? load_record(dir, reply + PREFS_HEADER)
                          : save_record(dir, p + PREFS_HEADER);
            close(dir);
        }
    }
    int carries = load && !status;
    prefs_header(reply, op | PREFS_ACK, p[5], carries ? PREFS_RECORD : 0, (unsigned)status);
    return carries ? PREFS_LONG : PREFS_SHORT;
}

typedef int (*fn_ISC_write_t)(int, int, const void *, int);

static void serve(int listener, fn_ISC_write_t isc_write) {
    for (;;) {
        int fd = accept4(listener, 0, 0, O_CLOEXEC | O_NONBLOCK);
        if (fd < 0) {
            if (errno != EINTR) (void)usleep(100000);
            continue;
        }
        struct pollfd wait = {fd, POLLIN, 0};
        uint8_t request[PREFS_LONG + 1];
        long n = 0;
        if (volume_peer(fd) && poll(&wait, 1, 200) > 0 && (wait.revents & POLLIN))
            n = recv(fd, request, sizeof request, 0);
        close(fd);
        uint8_t frame[8 + PREFS_LONG] = {0x5a, 0xa5, PREFS_SERVICE, 0, 0xd4, 0, 0, 0};
        int length = handle(request, n, frame + 8);
        if (!length) continue;
        frame[6] = (uint8_t)(8 + length);
        /* The driver's FIFO can be full for a moment. */
        for (int attempt = 0; attempt < 5 && isc_write(0, 0, frame, 8 + length) < 0; ++attempt)
            (void)usleep(20000);
    }
}

/* -f stays in the foreground for tests. Otherwise the parent returns only
 * after the socket is listening, so the init script leaves it ready. */
int main(int argc, char **argv) {
    int listener = socket(1, SOCK_SEQPACKET | O_CLOEXEC, 0);
    if (listener < 0 || bind(listener, PREFS_ADDR, sizeof prefs_addr) || listen(listener, 4))
        return 1; /* including a second instance */
    fn_ISC_write_t isc_write = (fn_ISC_write_t)(uintptr_t)dlsym(RTLD_DEFAULT, "ISC_write");
    if (!isc_write) {
        void *library = dlopen("libisc.so", RTLD_NOW | RTLD_LOCAL);
        if (library) isc_write = (fn_ISC_write_t)(uintptr_t)dlsym(library, "ISC_write");
    }
    if (!isc_write) return 1;
    if (!(argc > 1 && !strcmp(argv[1], "-f"))) {
        int child = fork();
        if (child < 0) return 1;
        if (child) return 0;
        (void)setsid();
        int null = open("/dev/null", O_RDWR);
        if (null >= 0) {
            for (int i = 0; i < 3; ++i) (void)dup2(null, i);
            if (null > 2) close(null);
        }
    }
    serve(listener, isc_write);
    return 0;
}
