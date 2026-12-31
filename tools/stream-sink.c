/* Paced consumer for the optional QEMU audio stream check.
 * Keep the receiver's 24-bit stereo format in 32-bit slots. The first four
 * complete periods prime a 20 ms queue. Once started, consume a period every
 * 5 ms and measure how far the next read finishes behind its target time.
 * This includes the guest scheduler, pipes and decoder, without a sound card.
 */
#include "avh_dap_sys.h"

#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
extern int nanosleep(const struct timespec *, struct timespec *);
extern void qsort(void *, size_t, size_t, int (*)(const void *, const void *));
#endif

enum { FRAMES = 240, PERIOD_US = 5000, QUEUE = 4, MAX_PERIODS = 32768 };
static unsigned lag[MAX_PERIODS];

static double now_us(void) {
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t)) _exit(70);
    return t.tv_sec * 1e6 + t.tv_nsec * 1e-3;
}

static int cmp(const void *a, const void *b) {
    unsigned x = *(const unsigned *)a, y = *(const unsigned *)b;
    return (x > y) - (x < y);
}

int main(void) {
    int32_t pcm[FRAMES * 2];
    double start = 0;
    unsigned frames = 0, n = 0, slow = 0, empty = 0, low = 0;
    uint32_t sum = 0;
    for (unsigned i = 0;; ++i) {
        double due = start + ((double)i - QUEUE) * PERIOD_US;
        if (i >= QUEUE) {
            double remaining = due - now_us();
            if (remaining > 0) {
                struct timespec wait = {0, (long)(remaining * 1000)};
                if (nanosleep(&wait, NULL)) return 71;
            }
        }
        size_t total = 0;
        while (total < sizeof pcm) {
            long got = read(0, (uint8_t *)pcm + total, sizeof pcm - total);
            if (got < 0) return 72;
            if (!got) break;
            total += (size_t)got;
        }
        if (!total) break;
        if (total % 8) return 73;
        if (i + 1 == QUEUE) start = now_us();
        if (i >= QUEUE) {
            if (n == MAX_PERIODS) return 74;
            double delta = now_us() - due;
            unsigned us = delta > 0 ? (unsigned)delta : 0;
            lag[n++] = us;
            slow += us >= PERIOD_US;
            empty += us >= QUEUE * PERIOD_US;
        }
        for (size_t j = 0; j < total / sizeof pcm[0]; ++j) {
            int32_t sample = pcm[j];
            if (sample < -8388608 || sample > 8388607) return 75;
            low |= sample & 255;
            sum = 31u * sum + (uint32_t)sample;
        }
        frames += total / 8;
        if (total < sizeof pcm) break;
    }
    if (!low || n < 100) return 76;
    qsort(lag, n, sizeof(*lag), cmp);
    printf("stream_periods %u lag_p50_us %u lag_p99_us %u max_us %u over5ms %u over20ms %u\n",
           n, lag[(n - 1) / 2], lag[(n * 99 - 1) / 100], lag[n - 1], slow, empty);
    printf("stream_audio %u %08x\n", frames, sum);
    return 0;
}
