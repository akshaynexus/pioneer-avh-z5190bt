/*
 * avh_dap_sys.h - Minimal C11 + glibc 2.19 POSIX/libm/libdl portability layer.
 *
 * Allows compiling cleanly both on x86_64 hosts (with standard glibc headers)
 * and cross-compiling directly to ARMv7 hard-float ELF32 via:
 *   clang --target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 \
 *         -mfloat-abi=hard -mno-unaligned-access -O3 -fPIC
 * even when no external ARMv7 glibc header sysroot is installed on the host.
 */
#ifndef AVH_DAP_SYS_H
#define AVH_DAP_SYS_H

#if !(defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT))
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#endif

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <stdatomic.h>

#if defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT)

/* Exact Linux ARMv7 EABI / glibc 2.19 ABI constants & declarations */
#define O_RDONLY    0
#define O_WRONLY    1
#define O_RDWR      2
#define O_CREAT     0100
#define O_TRUNC     01000
#define O_NONBLOCK  04000
#define O_NOFOLLOW  0100000
#define O_CLOEXEC   02000000

#define F_OK        0

#define PROT_READ   1
#define PROT_WRITE  2
#define MAP_SHARED  1
#define MAP_FAILED  ((void *)-1)

#define SEEK_END    2
#define CLOCK_MONOTONIC 1

#define RTLD_LAZY   0x00001
#define RTLD_NOW    0x00002
#define RTLD_LOCAL  0x00000
#define RTLD_NOLOAD 0x00004
#define RTLD_GLOBAL  0x00100
#define RTLD_DEFAULT ((void *)0)
#define RTLD_NEXT    ((void *)-1)

#define ENOENT      2
#define ESRCH       3
#define EINTR       4
#define EIO         5
#define EAGAIN      11
#define ENOMEM      12
#define EEXIST      17
#define EINVAL      22
#define EPIPE       32
#define ENOSYS      38
#define ESTRPIPE    86

struct timespec {
    long tv_sec;
    long tv_nsec;
};

/* libc.so.6 (glibc 2.19 ARMv7 EABI) */
typedef struct _IO_FILE FILE;
extern FILE *stdout;
extern FILE *stderr;

extern int *__errno_location(void);
#define errno (*__errno_location())

extern int open(const char *pathname, int flags, ...);
extern int close(int fd);
extern long read(int fd, void *buf, size_t count);
extern long write(int fd, const void *buf, size_t count);
extern int fchmod(int fd, unsigned int mode);
extern int fsync(int fd);
extern int rename(const char *oldpath, const char *newpath);
extern int mkostemp(char *template_path, int flags);
extern int link(const char *oldpath, const char *newpath);
extern int kill(int pid, int sig);
extern int unlink(const char *pathname);
extern int access(const char *pathname, int mode);
extern int execve(const char *pathname, char *const argv[], char *const envp[]);
extern void _exit(int status);
extern int getpid(void);
extern long lseek(int fd, long offset, int whence);
extern void *mmap(void *addr, size_t length, int prot, int flags, int fd, long offset);
extern int munmap(void *addr, size_t length);
extern int clock_gettime(int clk_id, struct timespec *tp);
extern int sched_yield(void);

extern char *getenv(const char *name);
extern int setenv(const char *name, const char *value, int overwrite);
extern int unsetenv(const char *name);

extern void *malloc(size_t size);
extern void *calloc(size_t nmemb, size_t size);
extern void free(void *ptr);
extern long strtol(const char *nptr, char **endptr, int base);
extern int abs(int j);

extern int strcmp(const char *s1, const char *s2);
extern int strncmp(const char *s1, const char *s2, size_t n);
extern size_t strlen(const char *s);
extern char *strchr(const char *s, int c);
extern char *strncpy(char *dst, const char *src, size_t n);
extern void *memcpy(void *dst, const void *src, size_t n);
extern void *memmove(void *dst, const void *src, size_t n);
extern void *memset(void *s, int c, size_t n);
extern int memcmp(const void *s1, const void *s2, size_t n);

extern int printf(const char *fmt, ...);
extern int fprintf(FILE *stream, const char *fmt, ...);
extern int snprintf(char *str, size_t size, const char *fmt, ...);

/* libdl.so.2 (glibc 2.19 ARMv7 EABI) */
extern void *dlopen(const char *filename, int flags);
extern int dlclose(void *handle);
extern void *dlsym(void *handle, const char *symbol);
extern void *dlvsym(void *handle, const char *symbol, const char *version);

/* libm.so.6 (glibc 2.19 ARMv7 hard-float VFPv3-D16) */
extern float sinf(float x);
extern float cosf(float x);
extern float sqrtf(float x);
extern float expf(float x);
extern float powf(float x, float y);
extern float logf(float x);
extern float fabsf(float x);
extern double sin(double x);
extern double cos(double x);
extern double sqrt(double x);
extern double pow(double x, double y);
extern double log10(double x);
extern double fabs(double x);
extern long long llround(double x);

#ifndef NAN
#define NAN      __builtin_nanf("")
#endif
#ifndef INFINITY
#define INFINITY __builtin_inff()
#endif
#ifndef isfinite
#define isfinite(x) __builtin_isfinite(x)
#endif

#else

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#endif /* __arm__ && __linux__ && !AVH_DAP_USE_SYSROOT */

/* Branch prediction & visibility helpers */
#if defined(__GNUC__) || defined(__clang__)
#define AVH_LIKELY(x)   __builtin_expect(!!(x), 1)
#define AVH_UNLIKELY(x) __builtin_expect(!!(x), 0)
#define AVH_EXPORT      __attribute__((visibility("default")))
#else
#define AVH_LIKELY(x)   (x)
#define AVH_UNLIKELY(x) (x)
#define AVH_EXPORT
#endif

/* Tiny 4-byte lock-free-compatible spinlock (no libpthread dependency). */
typedef _Atomic uint32_t avh_spinlock_t;

static inline void avh_spin_lock(avh_spinlock_t *lk) {
    uint32_t spins = 0;
    while (atomic_exchange_explicit(lk, 1u, memory_order_acquire) != 0u) {
        if (++spins > 64u) {
            sched_yield();
            spins = 0;
        }
    }
}

static inline void avh_spin_unlock(avh_spinlock_t *lk) {
    atomic_store_explicit(lk, 0u, memory_order_release);
}

/*
 * Strip a single library basename (e.g. "libavh_dap.so" or "libavh_isc_bridge.so")
 * from LD_PRELOAD in environ so child processes (system/popen/fork+exec) do not
 * inherit our interceptor.
 * - Handles both ':' and whitespace (' ', '\t') delimiters used by glibc ld.so.
 * - Matches exact token or basename after the last '/'.
 * - Calls unsetenv("LD_PRELOAD") when no other tokens remain.
 */
static inline void avh_strip_ld_preload(const char *soname) {
    if (!soname || !soname[0]) return;
    const char *orig = getenv("LD_PRELOAD");
    if (!orig || !orig[0]) return;

    size_t soname_len = strlen(soname);
    char out[4096];
    size_t out_len = 0u;
    bool removed_any = false;
    bool overflow = false;

    const char *p = orig;
    while (*p != '\0') {
        while (*p == ':' || *p == ' ' || *p == '\t') {
            ++p;
        }
        if (*p == '\0') break;

        const char *tok = p;
        while (*p != '\0' && *p != ':' && *p != ' ' && *p != '\t') {
            ++p;
        }
        size_t tok_len = (size_t)(p - tok);

        /* Extract basename after last '/' within token. */
        const char *base = tok;
        for (size_t i = 0u; i < tok_len; ++i) {
            if (tok[i] == '/') {
                base = tok + i + 1u;
            }
        }
        size_t base_len = (size_t)((tok + tok_len) - base);

        if (base_len == soname_len && memcmp(base, soname, soname_len) == 0) {
            removed_any = true;
            continue;
        }

        size_t need = tok_len + (out_len > 0u ? 1u : 0u);
        if (out_len + need + 1u > sizeof(out)) {
            overflow = true;
            break;
        }
        if (out_len > 0u) {
            out[out_len++] = ':';
        }
        memcpy(out + out_len, tok, tok_len);
        out_len += tok_len;
    }

    if (!removed_any || overflow) {
        return;
    }

    if (out_len == 0u) {
        (void)unsetenv("LD_PRELOAD");
    } else {
        out[out_len] = '\0';
        (void)setenv("LD_PRELOAD", out, 1);
    }
}

#endif /* AVH_DAP_SYS_H */
