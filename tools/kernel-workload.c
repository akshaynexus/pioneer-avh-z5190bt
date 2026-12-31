/* Identical ARM userspace on both VExpress kernels. No board I/O. */
#include "avh_dap_dsp.h"

extern int fork(void);
extern int waitpid(int, int *, int);
extern int socketpair(int, int, int, int *);
extern int dup2(int, int);
extern void qsort(void *, size_t, size_t, int (*)(const void *, const void *));

static double now_us(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) _exit(10);
    return ts.tv_sec * 1e6 + ts.tv_nsec * 1e-3;
}

static int compare(const void *a, const void *b) {
    const double x = *(const double *)a, y = *(const double *)b;
    return (x > y) - (x < y);
}

static void stats(const char *name, double *samples, unsigned count) {
    qsort(samples, count, sizeof(*samples), compare);
    printf("%s_us %.3f %.3f %.3f %.3f\n", name, samples[count / 2 - 1],
           samples[count * 95 / 100 - 1], samples[count * 99 / 100 - 1], samples[count - 1]);
}

static int joined(int pid) {
    int status;
    return waitpid(pid, &status, 0) == pid && status == 0;
}

/* 128-byte request and echo, across a process boundary. */
static int ipc(void) {
    enum { WARM = 100, N = 2000, BYTES = 128 };
    static double samples[N];
    int fd[2];
    unsigned msg[BYTES / 4] = {0};
    if (socketpair(1 /* AF_UNIX */, 5 /* SOCK_SEQPACKET */, 0, fd)) return 11;
    int pid = fork();
    if (pid < 0) return 12;
    if (!pid) {
        close(fd[0]);
        for (int i = 0; i < WARM + N; i++) {
            if (read(fd[1], msg, BYTES) != BYTES || write(fd[1], msg, BYTES) != BYTES)
                _exit(13);
        }
        _exit(0);
    }
    close(fd[1]);
    for (unsigned i = 0; i < WARM + N; i++) {
        msg[0] = i;
        double start = now_us();
        if (write(fd[0], msg, BYTES) != BYTES) return 14;
        msg[0] = ~i;
        if (read(fd[0], msg, BYTES) != BYTES || msg[0] != i) return 15;
        if (i >= WARM) samples[i - WARM] = now_us() - start;
    }
    close(fd[0]);
    if (!joined(pid)) return 16;
    stats("ipc", samples, N);
    return 0;
}

static int audio(void) {
    enum { WARM = 40, N = 1000, FRAMES = 240 };
    static avh_dap_dsp_t engine;
    static double samples[N];
    int32_t in[FRAMES * 2], out[FRAMES * 2];
    uint32_t rng = 17, signature = 0;
    avh_dap_cfg_t cfg = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    cfg.music_hp = 7;
    cfg.music_filter = 3;
    cfg.delay_l = 15;
    cfg.delay_r = 31;
    if (!avh_dap_dsp_init(&engine, 48000, &cfg)) return 20;
    unsigned late = 0, active = 0;
    for (int block = 0; block < N + WARM; block++) {
        for (int i = 0; i < FRAMES * 2; i++) {
            rng = rng * 1664525u + 1013904223u;
            in[i] = (int32_t)(rng >> 10) - 2097152;
        }
        double start = now_us();
        avh_dap_dsp_process_s24_le(&engine, in, out, FRAMES);
        double elapsed = now_us() - start;
        if (block < WARM) continue;
        samples[block - WARM] = elapsed;
        late += elapsed > 5000;
        for (int i = 0; i < FRAMES * 2; i++) {
            active |= out[i] != 0 && out[i] != in[i];
            signature = signature * 31u + (uint32_t)out[i];
        }
    }
    if (!active) return 21;
    stats("dsp", samples, N);
    printf("dsp_late %u %u\nPCM dsp %08x\n", late, N, signature);
    return 0;
}

/* Include process launch and output writes in end-to-end file decode time. */
static int decode(char *codec, int wide) {
    char *args[] = {"/avh-audio", "airplay", "/config.json", codec, "48000",
                    wide ? "stereo24" : "stereo", NULL};
    char *env[] = {"PATH=/bin", NULL};
    int in = open(codec, O_RDONLY);
    int out = open(wide ? "/tmp/music24" : "/tmp/music", O_CREAT | O_WRONLY | O_TRUNC, 0600);
    if (in < 0 || out < 0) return 30;
    double start = now_us();
    int pid = fork();
    if (pid < 0) return 31;
    if (!pid) {
        if (dup2(in, 0) != 0 || dup2(out, 1) != 1) _exit(32);
        close(in);
        close(out);
        execve(args[0], args, env);
        _exit(33);
    }
    if (!joined(pid)) return 34;
    printf("%s%s_ms %.3f\n", codec, wide ? "_wide" : "", (now_us() - start) * 0.001);
    close(in);
    close(out);
    return 0;
}

/* Compare regular files after the timed run. S24_LE is sign-extended
 * in four-byte slots. Reject zero-padded 16-bit output, inverted channels,
 * and changes to the mix. At full positive scale S16 clips at 32767. */
static int check_precision(void) {
    int narrow = open("/tmp/music", O_RDONLY), wide = open("/tmp/music24", O_RDONLY);
    if (narrow < 0 || wide < 0) return 35;
    unsigned n = 0, low = 0;
    for (;;) {
        short a[1024];
        int b[1024];
        int bytes = read(narrow, a, sizeof a);
        if (bytes < 0 || bytes % 4 || read(wide, b, sizeof b) != 2 * bytes) return 36;
        if (!bytes) break;
        for (int i = 0; i < bytes / 2; i++) {
            if (b[i] < -8388608 || b[i] > 8388607) return 37;
            int diff = b[i] - a[i] * 256;
            if (diff < -128 || diff > (a[i] == 32767 ? 255 : 128)) return 38;
            low += (b[i] & 255) != 0;
            ++n;
        }
    }
    close(narrow);
    close(wide);
    printf("precision_samples %u low_bits_used %u\n", n, low);
    return low ? 0 : 39;
}

int main(int argc, char **argv) {
    if (argc == 2) return decode(argv[1], 0);
    if (argc == 3) {
        int rc = decode(argv[1], 1);
        return rc ? rc : check_precision();
    }
    int rc = ipc();
    return rc ? rc : audio();
}
