/*
 * Loaded into Pioneer's Android Auto program in the emulator. The emulated
 * unit has no video decoder, video layer or sound chip, so the picture and
 * sound that would go to them go to the computer's screen.c instead.
 * The Android Auto session itself stays entirely inside Pioneer's program.
 */
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
/* The unit's C library is glibc 2.19 with 32-bit time. */
struct ts { long s, ns; };
struct its { struct ts every, first; };
struct pollfd { int fd; short events, revents; };
struct in { uint16_t family, port; uint32_t ip; char zero[8]; };
extern void *dlsym(void *, const char *), *malloc(size_t), free(void *);
extern char *getenv(const char *), *strstr(const char *, const char *);
extern int strcmp(const char *, const char *), atoi(const char *), snprintf(char *, size_t, const char *, ...);
extern int vsnprintf(char *, size_t, const char *, va_list), *__errno_location(void);
extern int socket(int, int, int), connect(int, const void *, unsigned), close(int), usleep(unsigned);
extern long send(int, const void *, size_t, int), read(int, void *, size_t), write(int, const void *, size_t);
extern int timerfd_create(int, int), timerfd_settime(int, int, const struct its *, void *), clock_gettime(int, struct ts *);
#define API __attribute__((visibility("default")))
#define NEXT(name) ((__typeof__(&name))dlsym((void *)-1, #name))
enum { VIDEO = 1, SOUND, SOUND_OPEN, SOUND_CLOSE };

static int link_fd = -1; static long retry; static volatile int lock;
static long now_ms(void) { struct ts t; clock_gettime(1, &t); return t.s * 1000 + t.ns / 1000000; }
static int out(const void *p, size_t n)
{
    for (const char *b = p; n;) { long r = send(link_fd, b, n, 0x4000); if (r <= 0) return 0; b += r; n -= r; }
    return 1;
}
static void post(int type, int stream, const void *data, unsigned size)
{
    unsigned char h[8] = {type, stream, 0, 0, size, size >> 8, size >> 16, size >> 24};
    while (__sync_lock_test_and_set(&lock, 1)) usleep(200);
    if (link_fd < 0 && now_ms() >= retry) {
        const char *port = getenv("AVH_SCREEN"); int p = port ? atoi(port) : 3244;
        struct in a = {2, (uint16_t)(p >> 8 | p << 8), 0x0202000a, ""};
        link_fd = socket(2, 1, 0);
        if (connect(link_fd, &a, sizeof a)) { close(link_fd); link_fd = -1; retry = now_ms() + 1000; }
    }
    if (link_fd >= 0 && !(out(h, 8) && out(data, size))) { close(link_fd); link_fd = -1; }
    __sync_lock_release(&lock);
}

/* Messages the unit would keep in its system log. */
API void syslog(int level, const char *f, ...)
{
    static int limit = -1; char b[600]; va_list v; int n;
    if (limit < 0) { const char *e = getenv("AVH_AAP_LOG"); limit = e ? atoi(e) : 5; }
    if ((level & 7) > limit) return;
    va_start(v, f); n = vsnprintf(b, sizeof b - 2, f, v); va_end(v);
    if (n > (int)sizeof b - 3) n = sizeof b - 3;
    while (n && b[n - 1] == '\n') n--;
    b[n++] = '\n';
    write(1, "AAP ", 4); write(1, b, n);
}

/* GStreamer 0.10: keep the pipeline, replace the two hardware elements. */
API void *gst_element_factory_make(const char *factory, const char *name)
{
    if (!strcmp(factory, "omx_h264dec") || !strcmp(factory, "h264parse")) factory = "identity";
    if (!strcmp(factory, "omx_videosink")) factory = "fakesink";
    return NEXT(gst_element_factory_make)(factory, name);
}
struct buffer { void *klass; int refs; unsigned flags; void *private; uint8_t *data; unsigned size; };
API int gst_app_src_push_buffer(void *source, struct buffer *b)
{
    post(VIDEO, 0, b->data, b->size);
    return NEXT(gst_app_src_push_buffer)(source, b);
}

/* A sound card that plays at the right speed and passes everything on. */
struct pcm { int fd, stream; unsigned rate, channels, bytes, size, period; long long written, start; int running; };
static int streams;
static long long played(struct pcm *p)
{
    struct ts t; if (!p->running) return 0;
    clock_gettime(1, &t);
    return ((t.s * 1000000000ll + t.ns) - p->start) / 1000 * p->rate / 1000000;
}
static long room(struct pcm *p)
{
    long long used = p->written - played(p);
    if (used < 0) { p->running = 0; p->written = 0; used = 0; }
    return used > p->size ? 0 : p->size - used;
}
API int snd_pcm_open(struct pcm **o, const char *name, int capture, int mode)
{
    (void)name; (void)mode; if (capture) return -19;
    struct pcm *p = malloc(sizeof *p), none = {0}; *p = none;
    p->fd = timerfd_create(1, 04000); p->stream = __sync_fetch_and_add(&streams, 1) & 255;
    struct its t = {{0, 10000000}, {0, 10000000}}; timerfd_settime(p->fd, 0, &t, 0);
    *o = p; return 0;
}
API int snd_pcm_close(struct pcm *p) { post(SOUND_CLOSE, p->stream, 0, 0); close(p->fd); free(p); return 0; }
API int snd_pcm_set_params(struct pcm *p, int format, int access, unsigned channels, unsigned rate, int soft, unsigned latency)
{
    (void)access; (void)soft; (void)latency;
    p->rate = rate; p->channels = channels; p->bytes = channels * (format == 2 ? 2 : format == 6 ? 4 : 1);
    p->period = rate / 50; p->size = p->period * 8;
    uint32_t info[3] = {rate, channels, p->bytes / channels * 8};
    post(SOUND_OPEN, p->stream, info, sizeof info); return 0;
}
API int snd_pcm_get_params(struct pcm *p, unsigned long *size, unsigned long *period) { *size = p->size; *period = p->period; return 0; }
API int snd_pcm_prepare(struct pcm *p) { p->running = 0; p->written = 0; return 0; }
API int snd_pcm_resume(struct pcm *p) { (void)p; return 0; }
API int snd_pcm_nonblock(struct pcm *p, int on) { (void)p; (void)on; return 0; }
API int snd_pcm_drop(struct pcm *p) { return snd_pcm_prepare(p); }
API int snd_pcm_drain(struct pcm *p) { return snd_pcm_prepare(p); }
API int snd_pcm_start(struct pcm *p) { (void)p; return 0; }
API int snd_pcm_state(struct pcm *p) { return p->running ? 3 : 2; }
API long snd_pcm_avail_update(struct pcm *p) { return room(p); }
API int snd_pcm_poll_descriptors_count(struct pcm *p) { (void)p; return 1; }
API int snd_pcm_poll_descriptors(struct pcm *p, struct pollfd *f, unsigned n) { if (!n) return 0; f->fd = p->fd; f->events = 1; f->revents = 0; return 1; }
API int snd_pcm_poll_descriptors_revents(struct pcm *p, struct pollfd *f, unsigned n, unsigned short *r)
{
    uint64_t ticks; *r = 0;
    if (n && f->revents & 1) { read(p->fd, &ticks, 8); if (room(p) >= (long)p->period) *r = 4; }
    return 0;
}
API long snd_pcm_writei(struct pcm *p, const void *data, unsigned long frames)
{
    unsigned long space = room(p);
    if (!space) return -11;
    if (frames > space) frames = space;
    if (!p->running) { struct ts t; clock_gettime(1, &t); p->start = t.s * 1000000000ll + t.ns; p->running = 1; }
    p->written += frames; post(SOUND, p->stream, data, frames * p->bytes);
    return frames;
}
