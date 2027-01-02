/*
 * avh_flightlog.c - Persistent 3-boot flight recorder & kernel stack trace logger.
 *
 * Modes:
 *   avh-flightlog                 Daemonize, stream sanitized kernel oops/BUG/
 *                                 panic/stack traces and USB/Wi-Fi/driver events
 *                                 from /dev/kmsg + /run/avh-diag.log to
 *                                 /data/log/avh-boot.0.txt once /data is ext4.
 *   avh-flightlog --foreground    Same as above without forking (for tests).
 *   avh-flightlog --mark <text>   Synchronously append one sanitized step marker
 *                                 to /run/avh-flight-marks.log and
 *                                 /data/log/avh-boot.0.txt (if /data is ext4).
 *                                 Returns after fsync and a flash cache flush, so
 *                                 a marker survives a crash in the next step.
 *                                 Add --sync to flush every filesystem too.
 *
 * Safety invariants:
 *   - Never writes to /data until /proc/mounts confirms ext4 on /data (never
 *     writes to tmpfs fallback or rootfs).
 *   - Never keeps an open file descriptor or cwd inside /data between writes
 *     (open -> write -> fsync -> close), so Pioneer's ACC-OFF shutdown
 *     (`fuser -k -TERM -m /data && umount /data`) is never blocked.
 *   - Hard 48 KiB cap per boot, rotating last 3 previous boots:
 *     avh-boot.0.txt (current), avh-boot.1.txt, avh-boot.2.txt, avh-boot.3.txt.
 *     The last 4 KiB are kept for crash lines and markers.
 *   - Strict positive allow-list + printable ASCII + MAC/phone redaction so no
 *     PINs, SSIDs, serials, MAC addresses, or phone numbers are ever stored.
 *   - Honors /tmp/avh-bypass immediately.
 */
#include "avh_dap_sys.h"

#if defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT)
struct pollfd { int fd; short events, revents; };
extern int poll(struct pollfd *, unsigned long, int);
#define POLLIN  1
#define O_APPEND    02000
#define O_EXCL      0200
#define O_DIRECTORY 040000 /* ARM EABI */
extern int mkdir(const char *, unsigned);
extern int openat(int, const char *, int, ...);
extern int renameat(int, const char *, int, const char *);
extern int chdir(const char *);
extern int fork(void);
extern int setsid(void);
extern int dup2(int, int);
extern int usleep(unsigned);
extern int ioctl(int, unsigned long, ...);
extern void sync(void);
#else
#include <poll.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#endif

#ifndef AVH_FLIGHT_BYPASS
#define AVH_FLIGHT_BYPASS "/tmp/avh-bypass"
#endif
#ifndef AVH_FLIGHT_MOUNTS
#define AVH_FLIGHT_MOUNTS "/proc/mounts"
#endif
#ifndef AVH_FLIGHT_DATA
#define AVH_FLIGHT_DATA "/data"
#endif
/* /data sits on mtdblock, which keeps the last erase block in RAM. fsync only
 * reaches flash when the mount uses barriers. BLKFLSBUF always does. */
#ifndef AVH_FLIGHT_MTD
#define AVH_FLIGHT_MTD "/dev/mtdblock"
#endif
#define AVH_BLKFLSBUF 0x1261ul
#ifndef AVH_FLIGHT_DIR
#define AVH_FLIGHT_DIR "/data/log"
#endif
#ifndef AVH_FLIGHT_KMSG
#define AVH_FLIGHT_KMSG "/dev/kmsg"
#endif
#ifndef AVH_FLIGHT_DIAG
#define AVH_FLIGHT_DIAG "/run/avh-diag.log"
#endif
#ifndef AVH_FLIGHT_MARKS
#define AVH_FLIGHT_MARKS "/run/avh-flight-marks.log"
#endif
#ifndef AVH_FLIGHT_LOCK
#define AVH_FLIGHT_LOCK "/run/avh-flightlog.lock"
#endif
#ifndef AVH_FLIGHT_ROTATED
#define AVH_FLIGHT_ROTATED "/run/avh-flightlog.rotated"
#endif

#define AVH_FLIGHT_MAX_BYTES   (48 * 1024)
#define AVH_FLIGHT_RESERVE     (4 * 1024)
#define AVH_FLIGHT_LINE_MAX    192u
#define AVH_FLIGHT_PREBUF_SIZE (16 * 1024)
#define AVH_FLIGHT_CRASH_LINES 80

static char   g_prebuf[AVH_FLIGHT_PREBUF_SIZE];
static size_t g_prebuf_len = 0u;
static int    g_crash_window = 0;
static bool   g_crash_unflushed = false;
static char   g_data_device[192]; /* /data source from the last mounts read */

static bool is_bypass(void) {
    return access(AVH_FLIGHT_BYPASS, F_OK) == 0;
}

static long uptime_sec(void) {
    struct timespec ts = {0, 0};
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
    return ts.tv_sec;
}

static bool str_contains(const char *hay, const char *needle) {
    if (!hay || !needle || !needle[0]) return false;
    size_t nlen = strlen(needle);
    for (const char *p = hay; *p; ++p) {
        if (*p == needle[0] && strncmp(p, needle, nlen) == 0) return true;
    }
    return false;
}

static char lower(char c) {
    return c >= 'A' && c <= 'Z' ? (char)(c + 32) : c;
}

/* Case-insensitive. `needle` is lowercase. With `word`, a letter may not come
 * right before the match ("debug:" is not "bug:", "loops" is not "oops"). */
static bool find_nocase(const char *hay, const char *needle, bool word) {
    char prev = ' ';
    for (const char *p = hay; *p; prev = lower(*p++)) {
        size_t i = 0u;
        while (needle[i] && lower(p[i]) == needle[i]) ++i;
        if (!needle[i] && !(word && prev >= 'a' && prev <= 'z')) return true;
    }
    return false;
}

static bool is_hex(char c) {
    return (c >= '0' && c <= '9') ||
           (c >= 'a' && c <= 'f') ||
           (c >= 'A' && c <= 'F');
}

static bool is_digit(char c) {
    return c >= '0' && c <= '9';
}

/* Reject colon-separated 6-byte MACs (xx:xx:xx:xx:xx:xx) and bare ones, which
 * are runs of exactly 12 hex digits. Kernel addresses have 8, trace IDs 16. */
static bool has_mac_pattern(const char *s) {
    size_t run = 0u;
    for (const char *p = s;; ++p) {
        if (is_hex(*p)) {
            ++run;
            continue;
        }
        if (run == 12u) return true;
        run = 0u;
        if (!*p) break;
    }
    size_t n = strlen(s);
    if (n < 17u) return false;
    for (size_t i = 0u; i + 17u <= n; ++i) {
        bool ok = true;
        for (size_t g = 0u; g < 6u && ok; ++g) {
            size_t o = i + g * 3u;
            if (!is_hex(s[o]) || !is_hex(s[o + 1u])) ok = false;
            if (g < 5u && s[o + 2u] != ':') ok = false;
        }
        if (ok) return true;
    }
    return false;
}

/* Reject phone-like strings (+ followed by digits). */
static bool has_phone_pattern(const char *s) {
    for (const char *p = s; *p; ++p) {
        if (*p == '+' && is_digit(p[1]) && is_digit(p[2])) {
            size_t digits = 0u;
            for (const char *q = p + 1; *q && (is_digit(*q) || *q == ' ' || *q == '-'); ++q) {
                if (is_digit(*q)) ++digits;
            }
            if (digits >= 7u) return true;
        }
    }
    return false;
}

/* Identifiers that funcmng and the USB core print next to useful fields. */
static bool has_identifier(const char *s) {
    static const char *const keys[] = {
        "serialnumber", "serial number", "dev_addr", "host_addr",
        "manufacturer", "iproduct", " product:"
    };
    for (size_t i = 0u; i < sizeof(keys) / sizeof(*keys); ++i) {
        if (find_nocase(s, keys[i], false)) return true;
    }
    return strncmp(s, "Product:", 8) == 0;
}

static bool is_private(const char *s) {
    return has_identifier(s) || has_mac_pattern(s) || has_phone_pattern(s);
}

static void mount_line(char *line, int *is_ext4) {
    char *point = strchr(line, ' ');
    if (!point) return;
    char *type = strchr(++point, ' ');
    if (!type) return;
    *type++ = '\0';
    if (strcmp(point, AVH_FLIGHT_DATA) != 0) return;
    *is_ext4 = (strncmp(type, "ext4 ", 5) == 0) ? 1 : 0; /* last mount wins */
    size_t n = (size_t)(point - 1 - line);
    if (n >= sizeof(g_data_device)) n = 0u;
    memcpy(g_data_device, line, n);
    g_data_device[n] = '\0';
}

static bool data_is_ext4(void) {
    int fd = open(AVH_FLIGHT_MOUNTS, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return false;
    char chunk[512], line[256];
    size_t used = 0u;
    int is_ext4 = 0;
    long n;
    while ((n = read(fd, chunk, sizeof chunk)) > 0) {
        for (long i = 0; i < n; ++i) {
            if (chunk[i] == '\n') {
                line[used] = '\0';
                mount_line(line, &is_ext4);
                used = 0u;
            } else if (used < sizeof(line) - 1u) {
                line[used++] = chunk[i];
            }
        }
    }
    close(fd);
    return n >= 0 && is_ext4 != 0;
}

static bool write_all_sync(int fd, const char *buf, size_t len) {
    size_t off = 0u;
    while (off < len) {
        long w = write(fd, buf + off, len - off);
        if (w < 0) {
            if (errno == EINTR) continue;
            return false;
        }
        if (w == 0) return false;
        off += (size_t)w;
    }
    return fsync(fd) == 0;
}

/* Push the erase block that mtdblock still holds in RAM to flash. */
static void flush_flash(void) {
    if (strncmp(g_data_device, AVH_FLIGHT_MTD, sizeof(AVH_FLIGHT_MTD) - 1u) != 0) return;
    int fd = open(g_data_device, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return;
    (void)ioctl(fd, AVH_BLKFLSBUF, 0);
    close(fd);
}

/* Rotate avh-boot.{2->3, 1->2, 0->1} once per boot once /data is ext4. */
static bool ensure_rotated(void) {
    if (!data_is_ext4()) return false;
    if (access(AVH_FLIGHT_ROTATED, F_OK) == 0) return true;

    int mark_fd = open(AVH_FLIGHT_ROTATED,
                       O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (mark_fd < 0) {
        return errno == EEXIST;
    }
    close(mark_fd);

    (void)mkdir(AVH_FLIGHT_DIR, 0700);
    int dir = open(AVH_FLIGHT_DIR, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (dir < 0) {
        (void)unlink(AVH_FLIGHT_ROTATED);
        return false;
    }

    (void)renameat(dir, "avh-boot.2.txt", dir, "avh-boot.3.txt");
    (void)renameat(dir, "avh-boot.1.txt", dir, "avh-boot.2.txt");
    (void)renameat(dir, "avh-boot.0.txt", dir, "avh-boot.1.txt");

    int fd = openat(dir, "avh-boot.0.txt",
                    O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd >= 0) {
        static const char hdr[] = "AVH flight log v1\n";
        (void)write_all_sync(fd, hdr, sizeof(hdr) - 1u);
        close(fd);
    }
    (void)fsync(dir);
    close(dir);
    return fd >= 0;
}

/* Open -> append -> fsync -> close. Never holds an open FD on /data.
 * False means /data is not usable yet. Lines past the cap count as done. */
static bool persist_append(const char *data, size_t len, bool important) {
    if (len == 0u || is_bypass()) return false;
    if (!ensure_rotated()) return false;
    const long cap = AVH_FLIGHT_MAX_BYTES - (important ? 0 : AVH_FLIGHT_RESERVE);
    int dir = open(AVH_FLIGHT_DIR, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (dir < 0) return false;
    int fd = openat(dir, "avh-boot.0.txt",
                    O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0) {
        close(dir);
        return false;
    }
    long cur = lseek(fd, 0, SEEK_END);
    bool ok = false;
    if (cur >= 0) {
        ok = cur + (long)len > cap || write_all_sync(fd, data, len);
    }
    close(fd);
    if (cur == 0) (void)fsync(dir); /* The file may be new. */
    close(dir);
    return ok;
}

static void emit_record(const char *line, size_t len, bool important) {
    if (len == 0u || is_bypass()) return;
    if (g_prebuf_len > 0u) {
        if (persist_append(g_prebuf, g_prebuf_len, false)) {
            g_prebuf_len = 0u;
        }
    }
    if (g_prebuf_len == 0u && persist_append(line, len, important)) {
        if (important) g_crash_unflushed = true;
        return;
    }
    if (g_prebuf_len + len <= sizeof(g_prebuf)) {
        memcpy(g_prebuf + g_prebuf_len, line, len);
        g_prebuf_len += len;
    }
}

static void flush_prebuf_if_ready(void) {
    if (g_prebuf_len == 0u || is_bypass()) return;
    if (persist_append(g_prebuf, g_prebuf_len, false)) {
        g_prebuf_len = 0u;
    }
}

/* Strip /dev/kmsg "pri,seq,usec,flag;" header if present. */
static const char *strip_kmsg_header(const char *line) {
    const char *p = line;
    int commas = 0;
    while (*p && *p != ';') {
        if (*p == ',') ++commas;
        else if (!is_digit(*p) && *p != '-' && *p != 'c' && *p != '+') return line;
        ++p;
    }
    if (*p == ';' && commas >= 2) return p + 1;
    return line;
}

static size_t sanitize_ascii(const char *in, char *out, size_t max_out) {
    size_t j = 0u;
    for (size_t i = 0u; in[i] && j + 1u < max_out; ++i) {
        unsigned char c = (unsigned char)in[i];
        if (c == '\r' || c == '\n') break;
        if (c == '\t') c = ' ';
        if (c >= 0x20u && c <= 0x7eu) {
            out[j++] = (char)c;
        }
    }
    while (j > 0u && out[j - 1u] == ' ') --j;
    out[j] = '\0';
    return j;
}

static bool is_crash_header(const char *s) {
    static const char *const keys[] = {
        "Unable to handle kernel",
        "Internal error:",
        "Oops",
        "BUG:",
        "kernel BUG",
        "Kernel panic",
        "WARNING:",
        "cut here",
        "Unhandled fault",
        "Alignment trap",
        "Out of memory",
        "Killed process",
        "oom-killer",
        "soft lockup",
        "hard lockup",
        "hung_task",
        "blocked for more than",
        "PC is at ",
        "LR is at ",
        "Backtrace:",
        "Call trace:",
        "Modules linked in:",
        "segfault",
        "unhandled signal",
        "Bad mode in ",
        "Division by zero in kernel"
    };
    for (size_t i = 0u; i < sizeof(keys) / sizeof(*keys); ++i) {
        if (str_contains(s, keys[i])) return true;
    }
    /* Other spellings, for example from funcmng or a relayed klogd line. */
    static const char *const loose[] = {
        "panic", "oops", "bug:", "bug at ", "unable to handle kernel",
        "internal error:", "call trace:", "backtrace:", "fatal exception"
    };
    for (size_t i = 0u; i < sizeof(loose) / sizeof(*loose); ++i) {
        if (find_nocase(s, loose[i], true)) return true;
    }
    return false;
}

static bool is_crash_body(const char *s) {
    static const char *const keys[] = {
        "[<",
        "PC is at ",
        "LR is at ",
        "pc :",
        "lr :",
        "sp :",
        "ip :",
        "fp :",
        "r10:",
        "r9 :",
        "r8 :",
        "r7 :",
        "r6 :",
        "r5 :",
        "r4 :",
        "r3 :",
        "r2 :",
        "r1 :",
        "r0 :",
        "Flags:",
        "Control:",
        "Process ",
        "Stack:",
        "Code:",
        "Modules linked in:",
        "CPU:",
        "pgd =",
        "*pgd=",
        "Exception stack",
        "Function entered",
        "---[ end trace",
        "Mem-Info",
        "Free swap",
        "Total swap",
        "active_anon"
    };
    for (size_t i = 0u; i < sizeof(keys) / sizeof(*keys); ++i) {
        if (str_contains(s, keys[i])) return true;
    }
    /* Kernel ARM stack dump lines look like "1f40: c0012345 ..." */
    if (is_hex(s[0]) && is_hex(s[1]) && is_hex(s[2]) && is_hex(s[3]) &&
        s[4] == ':' && s[5] == ' ') {
        return true;
    }
    return false;
}

static bool is_allowed_kmsg_diag(const char *s) {
    static const char *const keys[] = {
        "New USB device found, idVendor=",
        "new high-speed USB device",
        "new full-speed USB device",
        "new low-speed USB device",
        "USB disconnect",
        "reset high-speed USB device",
        "reset full-speed USB device",
        "over-current",
        "device descriptor read/",
        "device not accepting address",
        "unable to enumerate",
        "cannot enable",
        "aic_load_fw",
        "aic8800",
        "aicwf",
        "rwnx",
        "usbip",
        "vhci",
        "cfg80211",
        "Direct firmware load",
        "firmware: failed",
        "Unknown symbol",
        "ehci",
        "isp1760",
        "usb-storage",
        "EXT4-fs error",
        "JBD2:",
        "I/O error",
        "funcmng",
        "avh-"
    };
    for (size_t i = 0u; i < sizeof(keys) / sizeof(*keys); ++i) {
        if (str_contains(s, keys[i])) return true;
    }
    return false;
}

static void handle_kmsg_line(const char *raw) {
    const char *msg = strip_kmsg_header(raw);
    /* Check the whole line. Truncation could cut an address short enough to
     * slip past the patterns. */
    char clean[512];
    size_t clen = sanitize_ascii(msg, clean, sizeof(clean));
    if (clen == 0u || is_private(clean)) return;
    clean[AVH_FLIGHT_LINE_MAX - 1u] = '\0';

    bool keep = false, crash = false;
    if (is_crash_header(clean)) {
        g_crash_window = AVH_FLIGHT_CRASH_LINES;
        keep = crash = true;
    } else if (g_crash_window > 0) {
        crash = is_crash_body(clean);
        keep = crash || is_allowed_kmsg_diag(clean);
        --g_crash_window;
        if (str_contains(clean, "---[ end trace")) {
            g_crash_window = 0;
        }
    } else if (is_allowed_kmsg_diag(clean)) {
        keep = true;
    }

    if (!keep) return;
    char rec[AVH_FLIGHT_LINE_MAX + 32u];
    int n = snprintf(rec, sizeof(rec), "%ld kmsg %s\n", uptime_sec(), clean);
    if (n > 0 && (size_t)n < sizeof(rec)) {
        emit_record(rec, (size_t)n, crash);
    }
}

static bool is_allowed_diag_line(const char *s) {
    /* Skip high-frequency frame timing lines to minimize flash writes. */
    if (str_contains(s, " event=frames ")) return false;
    if (!is_digit(s[0])) return false;
    const char *sp = strchr(s, ' ');
    if (!sp) return false;
    ++sp;
    if (strncmp(sp, "net state=", 10) == 0) return true;
    if (strncmp(sp, "state front=", 12) == 0) return true;
    if (strncmp(sp, "funcmng_usb ", 12) == 0) return true;
    if (strncmp(sp, "funcmng_crash ", 14) == 0) return true;
    if (strncmp(sp, "event=", 6) == 0) {
        static const char *const tags[] = {
            "event=material_open ", "event=material_release ",
            "event=material_off ", "event=material_wait ",
            "event=material_home ",
            "event=pioneer_enter ", "event=pioneer_return ",
            "event=source_select ", "event=source_reject ",
            "event=volume_cmd ", "event=bt_event ",
            "event=log_export ", "event=steering ",
            "event=window ", "event=key "
        };
        for (size_t i = 0u; i < sizeof(tags) / sizeof(*tags); ++i) {
            if (strncmp(sp, tags[i], strlen(tags[i])) == 0) return true;
        }
    }
    return false;
}

static void poll_diag_file(long *offset) {
    int fd = open(AVH_FLIGHT_DIAG, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) return;
    long end = lseek(fd, 0, SEEK_END);
    if (end < 0) {
        close(fd);
        return;
    }
    if (end < *offset) {
        *offset = 0; /* rotated */
    }
    if (end == *offset) {
        close(fd);
        return;
    }
    if (lseek(fd, *offset, 0 /* SEEK_SET */) < 0) {
        close(fd);
        return;
    }
    char buf[1024];
    long n = read(fd, buf, sizeof(buf) - 1u);
    close(fd);
    if (n <= 0) return;
    /* Only consume through the last complete newline. */
    long last_nl = -1;
    for (long i = n - 1; i >= 0; --i) {
        if (buf[i] == '\n') {
            last_nl = i;
            break;
        }
    }
    if (last_nl < 0) return;
    *offset += last_nl + 1;
    buf[last_nl + 1] = '\0';

    char *p = buf;
    while (*p) {
        char *nl = strchr(p, '\n');
        if (!nl) break;
        *nl = '\0';
        char clean[AVH_FLIGHT_LINE_MAX];
        size_t clen = sanitize_ascii(p, clean, sizeof(clean));
        if (clen > 0u && !is_private(clean) &&
            is_allowed_diag_line(clean)) {
            char rec[AVH_FLIGHT_LINE_MAX + 16u];
            int rn = snprintf(rec, sizeof(rec), "diag %s\n", clean);
            if (rn > 0 && (size_t)rn < sizeof(rec)) {
                emit_record(rec, (size_t)rn, false);
            }
        }
        p = nl + 1;
    }
}

static int run_mark(const char *raw, bool sync_all) {
    if (is_bypass() || !raw) return 0;
    char clean[160];
    size_t j = 0u;
    for (size_t i = 0u; raw[i] && j + 1u < sizeof(clean); ++i) {
        char c = raw[i];
        bool ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                  (c >= '0' && c <= '9') || c == '_' || c == '.' ||
                  c == ':' || c == '=' || c == '(' || c == ')' ||
                  c == '/' || c == '-' || c == ' ';
        if (ok) clean[j++] = c;
    }
    while (j > 0u && clean[j - 1u] == ' ') --j;
    clean[j] = '\0';
    if (j == 0u || is_private(raw) || is_private(clean)) return 0;

    char rec[208];
    int n = snprintf(rec, sizeof(rec), "%ld mark %s\n", uptime_sec(), clean);
    if (n <= 0 || (size_t)n >= sizeof(rec)) return 0;

    int rfd = open(AVH_FLIGHT_MARKS,
                   O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (rfd >= 0) {
        long cur = lseek(rfd, 0, SEEK_END);
        if (cur >= 0 && cur + n <= AVH_FLIGHT_MAX_BYTES) {
            (void)write(rfd, rec, (size_t)n);
        }
        close(rfd);
    }
    if (persist_append(rec, (size_t)n, true)) flush_flash();
    if (sync_all) sync();
    return 0;
}

static int daemonize(void) {
    int pid = fork();
    if (pid < 0) return -1;
    if (pid > 0) _exit(0);
    (void)setsid();
    (void)chdir("/");
    int devnull = open("/dev/null", O_RDWR);
    if (devnull >= 0) {
        (void)dup2(devnull, 0);
        (void)dup2(devnull, 1);
        (void)dup2(devnull, 2);
        if (devnull > 2) close(devnull);
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc >= 3 && strcmp(argv[1], "--mark") == 0) {
        bool sync_all = false;
        const char *text = NULL;
        for (int i = 2; i < argc; ++i) {
            if (strcmp(argv[i], "--sync") == 0) sync_all = true;
            else if (!text) text = argv[i];
        }
        return run_mark(text, sync_all);
    }
    bool foreground = (argc >= 2 && strcmp(argv[1], "--foreground") == 0);
    if (is_bypass()) return 0;

    if (mkdir(AVH_FLIGHT_LOCK, 0700) != 0) {
        if (errno == EEXIST) return 0; /* already running */
    }
    if (!foreground) {
        if (daemonize() != 0) return 1;
    }

    int kfd = open(AVH_FLIGHT_KMSG, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
    long diag_off = 0;
    char kbuf[2048];
    char line_acc[512];
    size_t acc_len = 0u;

    while (!is_bypass()) {
        if (kfd >= 0) {
            for (int burst = 0; burst < 64; ++burst) {
                long n = read(kfd, kbuf, sizeof(kbuf));
                if (n < 0) {
                    if (errno == EPIPE) continue; /* ring buffer overran */
                    if (errno == EAGAIN || errno == EINTR) break;
                    close(kfd);
                    kfd = -1;
                    break;
                }
                if (n == 0) break;
                for (long i = 0; i < n; ++i) {
                    if (kbuf[i] == '\n') {
                        line_acc[acc_len] = '\0';
                        handle_kmsg_line(line_acc);
                        acc_len = 0u;
                    } else if (acc_len + 1u < sizeof(line_acc)) {
                        line_acc[acc_len++] = kbuf[i];
                    }
                }
                /* Real /dev/kmsg returns one record per read, even without \n */
                if (acc_len > 0u && kbuf[n - 1] != '\n') {
                    line_acc[acc_len] = '\0';
                    handle_kmsg_line(line_acc);
                    acc_len = 0u;
                }
            }
        }

        poll_diag_file(&diag_off);
        flush_prebuf_if_ready();
        if (g_crash_unflushed) {
            /* Once per burst, not once per line. */
            g_crash_unflushed = false;
            flush_flash();
        }

        if (kfd >= 0) {
            struct pollfd pfd = { .fd = kfd, .events = POLLIN, .revents = 0 };
            (void)poll(&pfd, 1u, 250);
        } else {
            (void)usleep(250000u);
        }
    }

    if (kfd >= 0) close(kfd);
    return 0;
}
