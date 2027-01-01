// SPDX-License-Identifier: GPL-2.0-only
// ALSA output for decoded phone music. Only the separately built VM helper
// includes the emulated controller. The player has no ISC dependencies.
#include "avh_dap_sys.h"

extern void _exit(int) __attribute__((noreturn));
extern int snd_input_buffer_open(void **, const char *, long);
extern int snd_input_close(void *);
extern int snd_config_top(void **);
extern int snd_config_load(void *, void *);
extern int snd_config_delete(void *);
extern int snd_pcm_open_lconf(void **, const char *, int, int, void *);
extern int snd_pcm_nonblock(void *, int);
extern int snd_pcm_recover(void *, int, int);
extern int snd_pcm_open(void **, const char *, int, int);
extern int snd_pcm_hw_params_malloc(void **);
extern void snd_pcm_hw_params_free(void *);
extern int snd_pcm_hw_params_any(void *, void *);
extern int snd_pcm_hw_params_set_access(void *, void *, int);
extern int snd_pcm_hw_params_set_format(void *, void *, int);
extern int snd_pcm_hw_params_set_channels(void *, void *, unsigned);
extern int snd_pcm_hw_params_set_rate(void *, void *, unsigned, int);
extern int snd_pcm_hw_params_set_period_size(void *, void *, unsigned long, int);
extern int snd_pcm_hw_params_set_periods(void *, void *, unsigned, int);
extern int snd_pcm_hw_params(void *, void *);
extern int snd_pcm_sw_params_malloc(void **);
extern void snd_pcm_sw_params_free(void *);
extern int snd_pcm_sw_params_current(void *, void *);
extern int snd_pcm_sw_params_set_start_threshold(void *, void *, unsigned long);
extern int snd_pcm_sw_params(void *, void *);
extern long snd_pcm_writei(void *, const void *, unsigned long);
extern int snd_pcm_state(void *);
extern int snd_pcm_drain(void *);
extern int snd_pcm_close(void *);

enum {
    RATE = 48000, PERIOD = 512, PERIODS = 4, S16_LE = 2, RW_INTERLEAVED = 3, XRUN = 4,
    FRAME = 4, SLOT = PERIOD * FRAME, WINDOW = 1 << 20,
    TX = 2, RX = 3, // gerda0 ISC channels
};
#define PREPARE 0xffffbbbbU
#define END     0xffffeeeeU
#define BASE    0xa5a00000U  // packet token only
#define ALSA(call) do { int alsa_rc = (call); if (alsa_rc < 0) fail(#call, alsa_rc); } while (0)

struct sink {
    void *pcm;
    int peer;
    uint64_t sent;
    uint64_t bytes;
};

static void __attribute__((noreturn)) fail(const char *what, int code)
{
    fprintf(stderr, "avh-phone-audio: %s (%d)\n", what, code);
    _exit(1);
}

#ifdef AVH_VM_PEER
#include "peer.h"
#else
// Name the sound card explicitly. Avoid the system default, arbitrary
// plug-ins, per-user configuration and accidental fallback to another card.
static void open_music(struct sink *s, unsigned device)
{
    static const char config[] =
        "pcm.aa { type hw card \"gerda0\" device 2 }\n"
        "pcm.cp { type hw card \"gerda0\" device 0 }\n";
    void *input, *root;
    ALSA(snd_input_buffer_open(&input, config, sizeof(config) - 1));
    ALSA(snd_config_top(&root));
    ALSA(snd_config_load(root, input));
    ALSA(snd_input_close(input));
    // Refuse a busy device without waiting inside open. Use the normal
    // blocking period clock only after we own the stream.
    ALSA(snd_pcm_open_lconf(&s->pcm, device ? "aa" : "cp", 0, 1, root));
    ALSA(snd_config_delete(root));
    ALSA(snd_pcm_nonblock(s->pcm, 0));
}
#endif

static void start(struct sink *s, unsigned device)
{
    void *p;
#ifdef AVH_VM_PEER
    uint32_t words[7];
    s->peer = open("/dev/gerda-peer0", O_RDONLY);
    // The wireless VM switches to a separate read-only Pioneer filesystem.
    const char *config = "/phone-audio/alsa.conf";
    int cfgfd = open(config, O_RDONLY);
    if (cfgfd < 0)
        config = "/mnt/livi/alsa.conf";
    else
        close(cfgfd);
    if (s->peer < 0 || setenv("ALSA_CONFIG_PATH", config, 1))
        fail("virtual music output unavailable", errno);
    ALSA(snd_pcm_open(&s->pcm, device ? "hw:0,2" : "hw:0,0", 0, 0));
    discard_pending(TX);
    discard_pending(RX);
#else
    open_music(s, device);
#endif
    ALSA(snd_pcm_hw_params_malloc(&p));
    ALSA(snd_pcm_hw_params_any(s->pcm, p));
    ALSA(snd_pcm_hw_params_set_access(s->pcm, p, RW_INTERLEAVED));
    ALSA(snd_pcm_hw_params_set_format(s->pcm, p, S16_LE));
    ALSA(snd_pcm_hw_params_set_channels(s->pcm, p, 2));
    ALSA(snd_pcm_hw_params_set_rate(s->pcm, p, RATE, 0));
    ALSA(snd_pcm_hw_params_set_period_size(s->pcm, p, PERIOD, 0));
    ALSA(snd_pcm_hw_params_set_periods(s->pcm, p, PERIODS, 0));
    // libasound runs prepare while committing the hardware parameters.
#ifdef AVH_VM_PEER
    reply(PREPARE, 0);
#endif
    ALSA(snd_pcm_hw_params(s->pcm, p));
    snd_pcm_hw_params_free(p);
#ifdef AVH_VM_PEER
    if (ISC_read(TX, words, sizeof(words)) != sizeof(words))
        fail("missing prepare", 0);
    packet(words, PREPARE, device);
#endif
    ALSA(snd_pcm_sw_params_malloc(&p));
    ALSA(snd_pcm_sw_params_current(s->pcm, p));
    ALSA(snd_pcm_sw_params_set_start_threshold(s->pcm, p, (PERIODS - 1) * PERIOD));
    ALSA(snd_pcm_sw_params(s->pcm, p));
    snd_pcm_sw_params_free(p);
}

static void submit(struct sink *s, const uint8_t *buf, unsigned size)
{
    unsigned done = 0;
#ifndef AVH_VM_PEER
    bool recovered = false;
#endif
    while (done < size) {
        long rc = snd_pcm_writei(s->pcm, buf + done, (size - done) / FRAME);
        if (rc == -EINTR)
            continue;
#ifndef AVH_VM_PEER
        if (rc == -EPIPE && !recovered) {
            recovered = true;
            fprintf(stderr, "avh-phone-audio: playback underrun, recovering\n");
            ALSA(snd_pcm_recover(s->pcm, (int)rc, 1));
            continue;
        }
#endif
        if (rc <= 0 || rc > (long)((size - done) / FRAME))
            fail("snd_pcm_writei", rc);
        done += rc * FRAME;
    }
#ifdef AVH_VM_PEER
    // Verify the actual ALSA copy, including the final slot's unused bytes.
    uint8_t actual[SLOT];
    if (pread(s->peer, actual, SLOT, s->bytes % WINDOW) != SLOT ||
        memcmp(actual, buf, SLOT))
        fail("virtual music data mismatch", 0);
    s->bytes += size;
    service(s, false);
#else
    s->bytes += size;
#endif
}

int main(int argc, char **argv)
{
    bool check = argc == 2 && !strcmp(argv[1], "--check");
    bool play = argc == 3 && !strcmp(argv[1], "--play");
    bool route = argc == 3 && (!strcmp(argv[2], "android-auto") || !strcmp(argv[2], "carplay"));
    const char *preload = getenv("LD_PRELOAD");
    if (!check && preload && *preload)
        fail("unexpected audio preload", 0);
#ifdef AVH_VM_PEER
    if (!check && !lab_vm())
        fail("controller tests require the isolated ARM lab", 0);
    if (route && (!strcmp(argv[1], "--peer") || !strcmp(argv[1], "--peer-xrun"))) {
        controller(!strcmp(argv[2], "android-auto") ? 2 : 0, !strcmp(argv[1], "--peer-xrun"));
        return 0;
    }
#endif
    if (!check && !(play && route)) {
        fprintf(stderr, "Expected --check or --play android-auto|carplay\n");
        return 2;
    }
    struct sink s = {0};
    uint32_t hash = 2166136261U;
    for (;;) {
        uint8_t buf[SLOT] = {0};
        unsigned size = 0;
        while (size < SLOT) {
            long n = read(0, buf + size, SLOT - size);
            if (n == -1 && errno == EINTR)
                continue;
            if (n < 0)
                fail("stdin", errno);
            if (!n)
                break;
            size += n;
        }
        if (!size)
            break;
        if (size % FRAME)
            fail("incomplete stereo frame", size % FRAME);
        for (unsigned i = 0; i < size; i++)
            hash = (hash ^ buf[i]) * 16777619U;
        if (check) {
            s.bytes += size;
        } else {
            if (!s.pcm)
                start(&s, !strcmp(argv[2], "android-auto") ? 2 : 0);
            submit(&s, buf, size);
        }
        if (size < SLOT)
            break;
    }
    if (!s.bytes)
        fail("empty PCM stream", 0);
    if (s.pcm) {
        // A drain issued after an underrun can move XRUN directly to SETUP
        // without playing the missing frames. No new input remains to recover.
        if (snd_pcm_state(s.pcm) == XRUN)
            fail("underrun at end of input", -EPIPE);
        ALSA(snd_pcm_drain(s.pcm));
#ifdef AVH_VM_PEER
        service(&s, true);
        close(s.peer);
#endif
        ALSA(snd_pcm_close(s.pcm));
    }
    printf("mode=%s frames=%llu bytes=%llu fnv1a32=%08x\n",
           check ? "check" : argv[2], (unsigned long long)(s.bytes / FRAME),
           (unsigned long long)s.bytes, hash);
    return 0;
}
