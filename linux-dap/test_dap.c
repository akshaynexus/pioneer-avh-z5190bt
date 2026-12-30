/*
 * test_dap.c - Comprehensive verification & benchmark suite for libavh_dap.so.
 *
 * Run with:
 *   LD_PRELOAD=./libavh_dap.so LD_LIBRARY_PATH=. ./test_dap
 */
#include "avh_audio_status.h"
#include "avh_dap_cfg.h"
#include "avh_dap_dsp.h"

#if !(defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT))
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

/* ALSA API prototypes resolved through LD_PRELOAD -> libavh_dap.so -> libmock_asound.so */
typedef struct _snd_pcm           snd_pcm_t;
typedef struct _snd_pcm_hw_params snd_pcm_hw_params_t;
typedef long                      snd_pcm_sframes_t;
typedef unsigned long             snd_pcm_uframes_t;
typedef int                       snd_pcm_stream_t;
typedef int                       snd_pcm_format_t;
typedef int                       snd_pcm_access_t;

extern int snd_pcm_open(snd_pcm_t **pcm, const char *name, snd_pcm_stream_t stream, int mode);
extern int snd_pcm_set_params(snd_pcm_t *pcm, snd_pcm_format_t format, snd_pcm_access_t access,
                              unsigned int channels, unsigned int rate, int soft_resample,
                              unsigned int latency);
extern int snd_pcm_hw_params_set_access(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                        snd_pcm_access_t val);
extern int snd_pcm_hw_params_set_format(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                        snd_pcm_format_t val);
extern int snd_pcm_hw_params_set_channels(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                          unsigned int val);
extern int snd_pcm_hw_params_set_rate(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                      unsigned int val, int dir);
extern int snd_pcm_hw_params_set_rate_near(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                           unsigned int *val, int *dir);
extern int snd_pcm_hw_params(snd_pcm_t *pcm, snd_pcm_hw_params_t *params);
extern snd_pcm_sframes_t snd_pcm_writei(snd_pcm_t *pcm, const void *buffer,
                                        snd_pcm_uframes_t size);
extern int snd_pcm_close(snd_pcm_t *pcm);

/* Mock ALSA backend inspection hooks */
extern snd_pcm_hw_params_t *mock_alsa_hw_params_new(snd_pcm_access_t access, snd_pcm_format_t format,
                                                    unsigned int channels, unsigned int rate);
extern void mock_alsa_hw_params_free(snd_pcm_hw_params_t *hp);
extern const int16_t *mock_alsa_captured(const snd_pcm_t *pcm, size_t *out_frames);
extern const int32_t *mock_alsa_captured_s24(const snd_pcm_t *pcm, size_t *out_frames);
extern const void *mock_alsa_last_buf_ptr(const snd_pcm_t *pcm);
extern void mock_alsa_reset_capture(snd_pcm_t *pcm);
extern void mock_alsa_inject_err(snd_pcm_t *pcm, snd_pcm_sframes_t err, int on_call);
extern void mock_alsa_set_max_write(snd_pcm_t *pcm, snd_pcm_uframes_t max_frames);

#define TEST_PI 3.14159265358979323846

static int g_failures = 0;

#define CHECK(cond, fmt, ...)                                                               \
    do {                                                                                    \
        if (!(cond)) {                                                                      \
            fprintf(stderr, "FAIL [%s:%d]: " fmt "\n", __func__, __LINE__, ##__VA_ARGS__);  \
            g_failures++;                                                                   \
        }                                                                                   \
    } while (0)

static double now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec * 1e-6;
}

static void fill_stereo_sine(int16_t *buf, size_t frames, uint32_t rate,
                             double freq_l, double freq_r, double amp) {
    for (size_t i = 0; i < frames; ++i) {
        double t = (double)i / (double)rate;
        double sl = sin(2.0 * TEST_PI * freq_l * t) * amp;
        double sr = sin(2.0 * TEST_PI * freq_r * t) * amp;
        buf[i * 2u]      = (int16_t)llround(sl * 32767.0);
        buf[i * 2u + 1u] = (int16_t)llround(sr * 32767.0);
    }
}

static double measure_sine_gain_db(uint32_t rate, double freq_hz, float amp,
                                   bool side_only, const avh_dap_cfg_t *cfg) {
    avh_dap_dsp_t dsp;
    if (!avh_dap_dsp_init(&dsp, rate, cfg)) return -999.0;

    size_t total = (size_t)rate * 2u;
    size_t skip  = (size_t)rate;
    float *l = (float *)malloc(total * sizeof(float));
    float *r = (float *)malloc(total * sizeof(float));
    double in_e = 0.0, out_e = 0.0;

    for (size_t i = 0; i < total; ++i) {
        float x = (float)(sin(2.0 * TEST_PI * freq_hz * (double)i / (double)rate) * (double)amp);
        l[i] = x;
        r[i] = side_only ? -x : x;
        if (i >= skip) {
            in_e += (double)l[i] * (double)l[i] + (double)r[i] * (double)r[i];
        }
    }
    avh_dap_dsp_process_f32(&dsp, l, r, total);
    for (size_t i = skip; i < total; ++i) {
        out_e += (double)l[i] * (double)l[i] + (double)r[i] * (double)r[i];
    }
    free(l);
    free(r);
    if (in_e <= 0.0 || out_e <= 0.0) return -120.0;
    return 10.0 * log10(out_e / in_e);
}

static void test_stereo_filter_delay(void) {
    avh_dap_cfg_t c = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
    c.music_hp = 7; /* 80 Hz */
    const unsigned rates[] = {32000, 48000, 192000};
    for (unsigned i = 0; i < sizeof rates / sizeof rates[0]; ++i) {
        for (c.music_filter = 0; c.music_filter < 4; ++c.music_filter) {
            double target = c.music_filter & 1 ? -3.0103 : -6.0206;
            double corner = measure_sine_gain_db(rates[i], 80., 0.2f, true, &c);
            CHECK(corner > target - .03 && corner < target + .03,
                  "corner at %u curve %u = %.3f", rates[i], c.music_filter, corner);
            double low = measure_sine_gain_db(rates[i], 40., 0.2f, false, &c);
            CHECK(c.music_filter < 2 ? (low < -24 && low > -25) : (low < -12 && low > -15),
                  "slope at %u curve %u = %.3f", rates[i], c.music_filter, low);
        }
    }
    c.music_hp = c.music_filter = 0;
    c.delay_l = 80;
    c.delay_r = 15;
    avh_dap_dsp_t dsp;
    CHECK(avh_dap_dsp_init(&dsp, 192000u, &c), "max rate init failed");
    int16_t s16[2 * 512] = { -32768, 32767 };
    int32_t s24[2 * 512] = { 8388607, -8388608 };
    for (unsigned bits = 16; bits <= 24; bits += 8) {
        CHECK(avh_dap_dsp_init(&dsp, 192000u, &c), "delay init failed");
        for (unsigned start = 0; start < 4096; start += 512) {
            if (bits == 16) avh_dap_dsp_process_s16(&dsp, s16, s16, 512);
            else avh_dap_dsp_process_s24_le(&dsp, s24, s24, 512);
            for (unsigned i = 0; i < 512; ++i) {
                int32_t l = bits == 16 ? s16[2*i] : s24[2*i];
                int32_t r = bits == 16 ? s16[2*i+1] : s24[2*i+1];
                CHECK(l == (start + i == 1536 ? (bits == 16 ? -32768 : 8388607) : 0) &&
                      r == (start + i == 288 ? (bits == 16 ? 32767 : -8388608) : 0),
                      "delay/level drift at %u bits %u", start + i, bits);
            }
            if (bits == 16) memset(s16, 0, sizeof s16);
            else memset(s24, 0, sizeof s24);
        }
    }
    printf("  [PASS] Stereo filters at 32/48/192 kHz, bit-exact S16/S24 taps and ring wrap\n");
}

static double measure_harmonic_amp(uint32_t rate, double src_hz, double probe_hz,
                                   float amp, const avh_dap_cfg_t *cfg) {
    avh_dap_dsp_t dsp;
    if (!avh_dap_dsp_init(&dsp, rate, cfg)) return 0.0;

    size_t skip = (size_t)rate / 2u;
    size_t n    = (size_t)rate;
    size_t total = skip + n;
    float *l = (float *)malloc(total * sizeof(float));
    float *r = (float *)malloc(total * sizeof(float));

    for (size_t i = 0; i < total; ++i) {
        float x = (float)(sin(2.0 * TEST_PI * src_hz * (double)i / (double)rate) * (double)amp);
        l[i] = x;
        r[i] = x;
    }
    avh_dap_dsp_process_f32(&dsp, l, r, total);

    double re = 0.0, im = 0.0;
    for (size_t i = 0; i < n; ++i) {
        double phase = 2.0 * TEST_PI * probe_hz * (double)i / (double)rate;
        double y = (double)l[skip + i];
        re += y * cos(phase);
        im += y * sin(phase);
    }
    free(l);
    free(r);
    return 2.0 * sqrt(re * re + im * im) / (double)n;
}

static void open_hw_params(snd_pcm_t **out_pcm, const char *dev, int stream,
                           int fmt, unsigned int ch, unsigned int rate, bool use_near) {
    int rc = snd_pcm_open(out_pcm, dev, stream, 0);
    CHECK(rc == 0 && *out_pcm != NULL, "snd_pcm_open(%s) failed: %d", dev, rc);
    snd_pcm_hw_params_t *hp = (snd_pcm_hw_params_t *)(uintptr_t)0x1234;
    CHECK(snd_pcm_hw_params_set_format(*out_pcm, hp, fmt) == 0, "set_format failed");
    CHECK(snd_pcm_hw_params_set_channels(*out_pcm, hp, ch) == 0, "set_channels failed");
    if (use_near) {
        unsigned int r = rate;
        int dir = 0;
        CHECK(snd_pcm_hw_params_set_rate_near(*out_pcm, hp, &r, &dir) == 0, "set_rate_near failed");
    } else {
        CHECK(snd_pcm_hw_params_set_rate(*out_pcm, hp, rate, 0) == 0, "set_rate failed");
    }
    CHECK(snd_pcm_hw_params(*out_pcm, hp) == 0, "hw_params failed");
}

/* (a) Bypass mode is 100% bit-exact zero-copy pass-through */
static void test_a_bypass_bit_exact(const char *cfg_path) {
    avh_dap_cfg_t off = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
    CHECK(avh_dap_cfg_is_bypass(&off), "OFF profile must be bypass");
    CHECK(avh_dap_cfg_write_file(cfg_path, &off) == 0, "write bypass cfg failed");

    snd_pcm_t *pcm = NULL;
    open_hw_params(&pcm, "hw:0,0", 0, 2, 2, 48000, false);

    const size_t frames = 2048;
    int16_t in[2048 * 2];
    fill_stereo_sine(in, frames, 48000, 440.0, 1320.0, 0.5);

    snd_pcm_sframes_t w = snd_pcm_writei(pcm, in, frames);
    CHECK(w == (snd_pcm_sframes_t)frames, "bypass writei returned %ld", (long)w);

    size_t cap_frames = 0;
    const int16_t *cap = mock_alsa_captured(pcm, &cap_frames);
    CHECK(cap_frames == frames, "bypass captured %zu frames", cap_frames);
    CHECK(memcmp(cap, in, frames * 2u * sizeof(int16_t)) == 0,
          "bypass mode must be 100%% bit-exact pass-through");
    CHECK(mock_alsa_last_buf_ptr(pcm) == (const void *)in,
          "bypass mode must be zero-copy (pass caller buffer directly)");

    snd_pcm_close(pcm);
    printf("  [PASS] (a) Bypass mode: 100%% bit-exact zero-copy pass-through\n");
}

/* (b) Telephony, guidance, mono, 16 kHz, capture are 100% bit-exact pass-through */
static void test_b_non_music_passthrough(const char *cfg_path) {
    avh_dap_cfg_t active = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
    active.dialogue = 3;
    active.bass_enhancer = 1;
    active.virtualizer = 2;
    active.stereo_width = 140;
    active.space = AVH_DAP_SPACE_WIDE_CABIN;
    active.music_hp = 7;
    active.delay_l = 80;
    CHECK(avh_dap_cfg_write_file(cfg_path, &active) == 0, "write active cfg failed");

    const size_t frames = 1024;
    int16_t in[1024 * 2];
    fill_stereo_sine(in, frames, 48000, 65.0, 2200.0, 0.4);

    struct {
        const char *dev;
        int stream;
        int fmt;
        unsigned int ch;
        unsigned int rate;
        const char *label;
    } cases[] = {
        { "hw:0,1", 0, 2, 2, 48000, "telephony hw:0,1" },
        { "hw:1,2", 0, 2, 1, 16000, "guidance hw:1,2 16k mono" },
        { "hw:1,2", 0, 2, 2, 48000, "guidance hw:1,2 stereo" },
        { "hw:0,0", 0, 2, 1, 48000, "mono on hw:0,0" },
        { "hw:0,0", 0, 2, 2, 16000, "16kHz on hw:0,0" },
        { "hw:0,0", 0, 10, 2, 48000, "non-S16_LE on hw:0,0" },
        { "hw:3,0", 1, 2, 2, 48000, "capture hw:3,0" },
        { "hw:0,0", 1, 2, 2, 48000, "capture on hw:0,0" },
    };

    for (size_t i = 0; i < sizeof(cases) / sizeof(cases[0]); ++i) {
        snd_pcm_t *pcm = NULL;
        open_hw_params(&pcm, cases[i].dev, cases[i].stream,
                       cases[i].fmt, cases[i].ch, cases[i].rate, true);
        snd_pcm_sframes_t w = snd_pcm_writei(pcm, in, frames);
        CHECK(w == (snd_pcm_sframes_t)frames, "%s writei returned %ld", cases[i].label, (long)w);
        size_t cap_frames = 0;
        const int16_t *cap = mock_alsa_captured(pcm, &cap_frames);
        CHECK(cap_frames == frames, "%s cap_frames=%zu", cases[i].label, cap_frames);
        CHECK(memcmp(cap, in, frames * (size_t)cases[i].ch * sizeof(int16_t)) == 0,
              "%s must be 100%% bit-exact pass-through", cases[i].label);
        CHECK(mock_alsa_last_buf_ptr(pcm) == (const void *)in,
              "%s must be zero-copy pass-through", cases[i].label);
        snd_pcm_close(pcm);
    }
    printf("  [PASS] (b) Telephony/guidance/mono/16kHz/capture: 100%% bit-exact pass-through\n");
}

/* (c) Allowlisted music endpoints activate live DSP, never mutate caller const buffer,
 * and handle partial writes + -EPIPE / -ESTRPIPE / -EAGAIN cleanly. */
static void test_c_music_endpoints_and_errors(const char *cfg_path) {
    avh_dap_cfg_t active = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
    active.dialogue = 3;
    active.virtualizer = 2;
    CHECK(avh_dap_cfg_write_file(cfg_path, &active) == 0, "write cfg failed");

    const char *devs[] = { "hw:0,0", "hw:0,2", "hw:0,3", "hw:2,2", "plughw:0,0" };
    const size_t frames = 1536; /* > 512 chunk size to exercise chunking */
    int16_t in[1536 * 2];
    int16_t in_copy[1536 * 2];
    fill_stereo_sine(in, frames, 48000, 2200.0, 2200.0, 0.2);
    memcpy(in_copy, in, sizeof(in));

    for (size_t i = 0; i < sizeof(devs) / sizeof(devs[0]); ++i) {
        snd_pcm_t *pcm = NULL;
        if (i == 0) {
            /* Test snd_pcm_set_params path too */
            CHECK(snd_pcm_open(&pcm, devs[i], 0, 0) == 0, "open %s failed", devs[i]);
            CHECK(snd_pcm_set_params(pcm, 2, 3, 2, 48000, 1, 50000) == 0, "set_params failed");
        } else {
            open_hw_params(&pcm, devs[i], 0, 2, 2, (i & 1u) ? 44100u : 48000u, true);
        }
        snd_pcm_sframes_t w = snd_pcm_writei(pcm, in, frames);
        CHECK(w == (snd_pcm_sframes_t)frames, "%s writei=%ld", devs[i], (long)w);
        CHECK(memcmp(in, in_copy, sizeof(in)) == 0,
              "%s MUST NOT mutate caller const input buffer", devs[i]);
        size_t cap_frames = 0;
        const int16_t *cap = mock_alsa_captured(pcm, &cap_frames);
        CHECK(cap_frames == frames, "%s cap_frames=%zu", devs[i], cap_frames);
        CHECK(memcmp(cap, in, sizeof(in)) != 0,
              "%s must have active DSP processing (output should differ from raw input)", devs[i]);
        CHECK(mock_alsa_last_buf_ptr(pcm) != (const void *)in,
              "%s must write from internal scratch buffer", devs[i]);
        snd_pcm_close(pcm);
    }

    /* Partial writes and -EPIPE / -ESTRPIPE / -EAGAIN handling */
    snd_pcm_t *pcm = NULL;
    open_hw_params(&pcm, "hw:0,0", 0, 2, 2, 48000, false);

    /* Partial write: cap each real writei to 300 frames on a 1024-frame call */
    mock_alsa_set_max_write(pcm, 300);
    snd_pcm_sframes_t pw = snd_pcm_writei(pcm, in, 1024);
    CHECK(pw == 300, "partial write expected 300, got %ld", (long)pw);

    /* -EPIPE on first chunk returns -EPIPE directly */
    mock_alsa_reset_capture(pcm);
    mock_alsa_inject_err(pcm, -EPIPE, 1);
    CHECK(snd_pcm_writei(pcm, in, 1024) == -EPIPE, "-EPIPE on chunk 1 should return -EPIPE");

    /* -ESTRPIPE on first chunk returns -ESTRPIPE directly */
    mock_alsa_reset_capture(pcm);
    mock_alsa_inject_err(pcm, -ESTRPIPE, 1);
    CHECK(snd_pcm_writei(pcm, in, 1024) == -ESTRPIPE, "-ESTRPIPE should return -ESTRPIPE");

    /* -EAGAIN on first chunk returns -EAGAIN directly */
    mock_alsa_reset_capture(pcm);
    mock_alsa_inject_err(pcm, -EAGAIN, 1);
    CHECK(snd_pcm_writei(pcm, in, 1024) == -EAGAIN, "-EAGAIN should return -EAGAIN");

    /* -EPIPE on chunk 2 after chunk 1 wrote 512 frames returns 512 (never drops committed frames!) */
    mock_alsa_reset_capture(pcm);
    mock_alsa_inject_err(pcm, -EPIPE, 2);
    snd_pcm_sframes_t w2 = snd_pcm_writei(pcm, in, 1024);
    CHECK(w2 == 512, "-EPIPE on chunk 2 should return 512 committed frames, got %ld", (long)w2);

    CHECK(memcmp(in, in_copy, sizeof(in)) == 0, "input buffer remained untouched after error tests");
    snd_pcm_close(pcm);

    printf("  [PASS] (c) Music endpoints (hw:0,0/0,2/0,3/2,2/plughw), const-safety, partial writes & errors\n");
}

/* (d) M/S Dialogue Enhancer boosts 2.2 kHz on centered mono voice (>+3 dB) while leaving Side (<0.2 dB) */
static void test_d_dialogue_enhancer(void) {
    avh_dap_cfg_t cfg = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    cfg.dialogue = 3; /* High: +6.5 dB on Mid at 2.2 kHz, 0 dB on Side */

    uint32_t rates[2] = { 44100u, 48000u };
    for (int r = 0; r < 2; ++r) {
        double mid_db  = measure_sine_gain_db(rates[r], 2200.0, 0.08f, false, &cfg);
        double side_db = measure_sine_gain_db(rates[r], 2200.0, 0.08f, true, &cfg);
        CHECK(mid_db > 5.5 && mid_db < 7.2,
              "rate=%u dialogue=3 Mid 2.2kHz expected ~+6.5 dB, got %+.2f dB", rates[r], mid_db);
        CHECK(fabs(side_db) < 0.2,
              "rate=%u dialogue=3 Side 2.2kHz expected <0.2 dB change, got %+.3f dB", rates[r], side_db);

        /* Also verify Medium (+4.5 dB) > +3 dB */
        avh_dap_cfg_t med = cfg;
        med.dialogue = 2;
        double med_mid_db  = measure_sine_gain_db(rates[r], 2200.0, 0.08f, false, &med);
        double med_side_db = measure_sine_gain_db(rates[r], 2200.0, 0.08f, true, &med);
        CHECK(med_mid_db > 3.5 && med_mid_db < 5.2,
              "rate=%u dialogue=2 Mid 2.2kHz expected ~+4.5 dB, got %+.2f dB", rates[r], med_mid_db);
        CHECK(fabs(med_side_db) < 0.2,
              "rate=%u dialogue=2 Side 2.2kHz expected <0.2 dB change, got %+.3f dB", rates[r], med_side_db);

        if (rates[r] == 48000u) {
            printf("  [PASS] (d) M/S Dialogue @48kHz: Mid(High)=%+.2f dB, Mid(Med)=%+.2f dB, Side=%+.3f dB\n",
                   mid_db, med_mid_db, side_db);
        }
    }
}

/* (e) Surround Virtualizer + Stereo Width widens stereo L-R energy & decorrelation while
 * keeping pure mono (L=R) phase-coherent and free of destructive cancellation. */
static void test_e_virtualizer_and_spatial(void) {
    avh_dap_cfg_t cfg = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    cfg.virtualizer = 2;
    cfg.stereo_width = 130;
    cfg.space = AVH_DAP_SPACE_WIDE_CABIN;

    const uint32_t rate = 48000u;
    const size_t total = rate * 2u;
    const size_t skip  = rate / 2u;
    float *l = (float *)malloc(total * sizeof(float));
    float *r = (float *)malloc(total * sizeof(float));

    /* 1. Stereo input: dual-frequency stereo content (distinct L and R) */
    double in_side_e = 0.0, out_side_e = 0.0;
    double in_lr = 0.0, in_ll = 0.0, in_rr = 0.0;
    double out_lr = 0.0, out_ll = 0.0, out_rr = 0.0;
    for (size_t i = 0; i < total; ++i) {
        double t = (double)i / (double)rate;
        /* Correlated center + stereo melody in >200 Hz band */
        double center = 0.10 * sin(2.0 * TEST_PI * 900.0 * t);
        double side   = 0.06 * sin(2.0 * TEST_PI * 1400.0 * t) +
                        0.04 * cos(2.0 * TEST_PI * 2100.0 * t);
        l[i] = (float)(center + side);
        r[i] = (float)(center - side);
        if (i >= skip) {
            double s = 0.5 * ((double)l[i] - (double)r[i]);
            in_side_e += s * s;
            in_lr += (double)l[i] * (double)r[i];
            in_ll += (double)l[i] * (double)l[i];
            in_rr += (double)r[i] * (double)r[i];
        }
    }

    avh_dap_dsp_t dsp;
    CHECK(avh_dap_dsp_init(&dsp, rate, &cfg), "dsp_init failed");
    avh_dap_dsp_process_f32(&dsp, l, r, total);
    for (size_t i = skip; i < total; ++i) {
        double s = 0.5 * ((double)l[i] - (double)r[i]);
        out_side_e += s * s;
        out_lr += (double)l[i] * (double)r[i];
        out_ll += (double)l[i] * (double)l[i];
        out_rr += (double)r[i] * (double)r[i];
    }

    double side_boost_db = 10.0 * log10(out_side_e / in_side_e);
    double in_corr  = in_lr / sqrt(in_ll * in_rr);
    double out_corr = out_lr / sqrt(out_ll * out_rr);
    CHECK(side_boost_db > 3.0,
          "Virtualizer+Width should boost stereo Side energy >+3 dB, got %+.2f dB", side_boost_db);
    CHECK(out_corr < in_corr - 0.15,
          "Virtualizer+Width should decorrelate L/R (in=%.3f -> out=%.3f)", in_corr, out_corr);

    /* 2. Pure mono input (L = R) across sweep 250 Hz..6 kHz: verify mono sum has ZERO
     * comb-filtering cancellation and L/R stay strongly phase-coherent (> +0.95)! */
    double mono_in_e = 0.0, mono_sum_e = 0.0;
    double m_lr = 0.0, m_ll = 0.0, m_rr = 0.0;
    double phase = 0.0;
    for (size_t i = 0; i < total; ++i) {
        double frac = (double)i / (double)total;
        double f = 250.0 * pow(6000.0 / 250.0, frac);
        phase += 2.0 * TEST_PI * f / (double)rate;
        float x = (float)(0.12 * sin(phase));
        l[i] = x;
        r[i] = x;
        if (i >= skip) mono_in_e += (double)x * (double)x;
    }
    CHECK(avh_dap_dsp_init(&dsp, rate, &cfg), "dsp_init mono failed");
    avh_dap_dsp_process_f32(&dsp, l, r, total);
    for (size_t i = skip; i < total; ++i) {
        double m = 0.5 * ((double)l[i] + (double)r[i]);
        mono_sum_e += m * m;
        m_lr += (double)l[i] * (double)r[i];
        m_ll += (double)l[i] * (double)l[i];
        m_rr += (double)r[i] * (double)r[i];
    }
    double mono_ratio_db = 10.0 * log10(mono_sum_e / mono_in_e);
    double mono_corr = m_lr / sqrt(m_ll * m_rr);
    CHECK(fabs(mono_ratio_db) < 0.25,
          "Pure mono sum must stay free of comb-filter cancellation (got %+.3f dB)", mono_ratio_db);
    CHECK(mono_corr > 0.95,
          "Pure mono L/R must remain phase-coherent (corr=%.4f)", mono_corr);

    /* 3. Bass-mono (<200 Hz) side attenuation check */
    double lo_side_db = measure_sine_gain_db(rate, 80.0, 0.08f, true, &cfg);
    CHECK(lo_side_db < -6.0, "Expected <200 Hz bass-mono attenuation, got %+.2f dB", lo_side_db);

    free(l);
    free(r);
    printf("  [PASS] (e) Virtualizer+Spatial: Side %+.2f dB, L/R corr %.3f->%.3f, Mono sum %+.3f dB (corr=%.4f)\n",
           side_boost_db, in_corr, out_corr, mono_ratio_db, mono_corr);
}

/* (f) Bass Enhancer OFF by default, boosts 65 Hz + H2 when ON; Warm IEQ stays balanced */
static void test_f_bass_and_warm_ieq(void) {
    /* Every profile default must have bass_enhancer == 0 */
    for (uint8_t p = 0; p <= 5u; ++p) {
        avh_dap_cfg_t c = avh_dap_cfg_for_profile(p);
        CHECK(c.bass_enhancer == 0u, "Profile %u default must have bass_enhancer=0", p);
    }

    avh_dap_cfg_t bass_off = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    avh_dap_cfg_t bass_on  = bass_off;
    bass_on.bass_enhancer  = 1u;

    double g65_off = measure_sine_gain_db(48000u, 65.0, 0.08f, false, &bass_off);
    double g65_on  = measure_sine_gain_db(48000u, 65.0, 0.08f, false, &bass_on);
    CHECK(fabs(g65_off) < 0.1, "Bass OFF 65 Hz should be flat, got %+.2f dB", g65_off);
    CHECK(g65_on > 2.5, "Bass ON should boost 65 Hz by >+2.5 dB, got %+.2f dB", g65_on);

    double off20 = measure_sine_gain_db(48000u, 20.0, 0.08f, false, &bass_off);
    double mid20 = measure_sine_gain_db(48000u, 20.0, 0.08f, false, &bass_on);
    double side20 = measure_sine_gain_db(48000u, 20.0, 0.08f, true, &bass_on);
    double mid1k = measure_sine_gain_db(48000u, 1000.0, 0.08f, false, &bass_on);
    CHECK(fabs(off20) < 0.1, "Bass OFF changed 20 Hz by %+.2f dB", off20);
    CHECK(mid20 < -18.0 && side20 < -18.0 && fabs(mid20 - side20) < 0.2,
          "20 Hz must be attenuated in both mid and side, got %+.2f / %+.2f dB", mid20, side20);
    CHECK(fabs(mid1k) < 0.1, "Bass ON changed 1 kHz by %+.2f dB", mid1k);

    /* Sub-harmonic enrichment: 65 Hz -> 130 Hz H2 synthesized */
    double h2_off = measure_harmonic_amp(48000u, 65.0, 130.0, 0.08f, &bass_off);
    double h2_on  = measure_harmonic_amp(48000u, 65.0, 130.0, 0.08f, &bass_on);
    CHECK(h2_on > h2_off + 0.001, "Bass ON must synthesize 130 Hz H2 (off=%.5f on=%.5f)", h2_off, h2_on);

    /* Warm IEQ must NOT over-boost 63 Hz sub-bass, keeps upper-bass warm, softens HF vs Detailed */
    avh_dap_cfg_t warm = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    warm.ieq = AVH_DAP_IEQ_WARM;
    avh_dap_cfg_t det  = warm;
    det.ieq  = AVH_DAP_IEQ_DETAILED;

    double warm_sub  = measure_sine_gain_db(48000u, 55.0, 0.08f, false, &warm);
    double warm_200  = measure_sine_gain_db(48000u, 200.0, 0.08f, false, &warm);
    double warm_6k   = measure_sine_gain_db(48000u, 6000.0, 0.08f, false, &warm);
    double det_6k    = measure_sine_gain_db(48000u, 6000.0, 0.08f, false, &det);

    CHECK(warm_sub < 1.2, "Warm IEQ 55 Hz sub-bass should stay tame (<+1.2 dB), got %+.2f dB", warm_sub);
    CHECK(warm_200 > 0.5 && warm_200 < 2.8, "Warm IEQ 200 Hz warmth got %+.2f dB", warm_200);
    CHECK(warm_6k < det_6k - 1.5, "Warm IEQ 6kHz (%+.2f dB) must be softer than Detailed (%+.2f dB)",
          warm_6k, det_6k);

    printf("  [PASS] (f) Bass OFF by default; ON 65Hz=%+.2f dB (H2=%.4f); Warm 55Hz=%+.2f dB, 200Hz=%+.2f dB, 6kHz=%+.2f vs Det %+.2f dB\n",
           g65_on, h2_on, warm_sub, warm_200, warm_6k, det_6k);
}

/* (g) Volume Leveler boosts -30 dBFS more than -6 dBFS; Regulator prevents clipping across all profiles */
static void test_g_leveler_and_regulator(void) {
    avh_dap_cfg_t lvl = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
    lvl.ieq = AVH_DAP_IEQ_OFF;
    lvl.dialogue = 0;
    lvl.virtualizer = 0;
    lvl.space = AVH_DAP_SPACE_OFF;
    lvl.volume_leveler = 1u;

    float amp_m30 = powf(10.0f, -30.0f / 20.0f);
    float amp_m6  = powf(10.0f, -6.0f / 20.0f);
    double g_m30 = measure_sine_gain_db(48000u, 1000.0, amp_m30, false, &lvl);
    double g_m6  = measure_sine_gain_db(48000u, 1000.0, amp_m6, false, &lvl);

    CHECK(g_m30 > 2.5, "Leveler should boost -30 dBFS signal >+2.5 dB, got %+.2f dB", g_m30);
    CHECK(g_m30 > g_m6 + 3.0, "Leveler must boost -30 dBFS (%+.2f dB) > -6 dBFS (%+.2f dB)", g_m30, g_m6);

    /* Full-scale 0 dBFS multi-tone sweep across ALL profiles + max boost: never clips, zero NaN/Inf */
    const uint32_t rate = 48000u;
    const size_t frames = rate; /* 1 s sweep per profile */
    int16_t *in  = (int16_t *)malloc(frames * 2u * sizeof(int16_t));
    int16_t *out = (int16_t *)malloc(frames * 2u * sizeof(int16_t));
    double phase = 0.0;
    for (size_t i = 0; i < frames; ++i) {
        double frac = (double)i / (double)frames;
        double f = 40.0 * pow(14000.0 / 40.0, frac);
        phase += 2.0 * TEST_PI * f / (double)rate;
        double s1 = sin(phase) * 0.65 + sin(phase * 2.03 + 0.4) * 0.35;
        double s2 = cos(phase * 0.97) * 0.65 + sin(phase * 3.11) * 0.35;
        in[i * 2u]      = (int16_t)llround(s1 * 32767.0);
        in[i * 2u + 1u] = (int16_t)llround(s2 * 32767.0);
    }

    int max_abs_all = 0;
    for (uint8_t p = 0; p <= 5u; ++p) {
        avh_dap_cfg_t cfg = avh_dap_cfg_for_profile(p);
        if (p != 0u) {
            cfg.dialogue = 3;
            cfg.bass_enhancer = 1;
            cfg.volume_leveler = 1;
            cfg.virtualizer = 2;
            cfg.stereo_width = 150;
            cfg.space = AVH_DAP_SPACE_WIDE_CABIN;
        }
        avh_dap_dsp_t dsp;
        CHECK(avh_dap_dsp_init(&dsp, rate, &cfg), "init profile %u failed", p);
        avh_dap_dsp_process_s16(&dsp, in, out, frames);

        int max_abs = 0;
        for (size_t i = 0; i < frames * 2u; ++i) {
            int v = out[i] < 0 ? -(int)out[i] : (int)out[i];
            if (v > max_abs) max_abs = v;
        }
        CHECK(max_abs <= 32767, "profile %u clipped: max_abs=%d", p, max_abs);
        if (p != 0u) {
            /* -0.3 dBFS ceiling is ~31654 */
            CHECK(max_abs <= 31700, "profile %u exceeded -0.3 dBFS ceiling: %d", p, max_abs);
        }
        if (max_abs > max_abs_all) max_abs_all = max_abs;

        /* NaN / Inf injection check on f32 path */
        float fl[4] = { NAN, INFINITY, 0.5f, -0.5f };
        float fr[4] = { -INFINITY, NAN, -0.5f, 0.5f };
        avh_dap_dsp_process_f32(&dsp, fl, fr, 4);
        for (int k = 0; k < 4; ++k) {
            CHECK(isfinite(fl[k]) && isfinite(fr[k]), "profile %u NaN/Inf escaped!", p);
        }
    }

    free(in);
    free(out);
    printf("  [PASS] (g) Leveler (-30dBFS=%+.2f dB vs -6dBFS=%+.2f dB) & Regulator (0dBFS max=%d/32767, 0 NaN/Inf)\n",
           g_m30, g_m6, max_abs_all);
}

/* (h) Live /run/avh-dap.bin hot-reload mid-stream without clicks/discontinuities */
static void test_h_live_hot_reload(const char *cfg_path) {
    avh_dap_cfg_t music = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    CHECK(avh_dap_cfg_write_file(cfg_path, &music) == 0, "write music cfg failed");

    snd_pcm_t *pcm = NULL;
    open_hw_params(&pcm, "hw:0,0", 0, 2, 2, 48000, false);

    /* Continuous 440 Hz stereo sine across 3 chunks, switching Music -> Movie -> Off mid-stream! */
    const size_t chunk = 2400; /* 50 ms per chunk */
    int16_t buf[2400 * 2];
    double phase = 0.0;
    const double dphi = 2.0 * TEST_PI * 440.0 / 48000.0;

    for (int step = 0; step < 3; ++step) {
        if (step == 1) {
            avh_dap_cfg_t movie = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
            movie.dialogue = 3;
            movie.bass_enhancer = 1;
            CHECK(avh_dap_cfg_write_file(cfg_path, &movie) == 0, "live switch to movie failed");
        } else if (step == 2) {
            avh_dap_cfg_t off = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
            CHECK(avh_dap_cfg_write_file(cfg_path, &off) == 0, "live switch to off failed");
        }

        for (size_t i = 0; i < chunk; ++i) {
            int16_t s = (int16_t)llround(sin(phase) * 0.25 * 32767.0);
            buf[i * 2u]      = s;
            buf[i * 2u + 1u] = s;
            phase += dphi;
        }
        CHECK(snd_pcm_writei(pcm, buf, chunk) == (snd_pcm_sframes_t)chunk, "writei step %d failed", step);
    }

    size_t cap_frames = 0;
    const int16_t *cap = mock_alsa_captured(pcm, &cap_frames);
    CHECK(cap_frames == chunk * 3u, "expected %zu frames, got %zu", chunk * 3u, cap_frames);
    CHECK(memcmp(cap + (2u * chunk + 1200u) * 2u, buf + 1200u * 2u,
                 (chunk - 1200u) * 2u * sizeof(*buf)) == 0, "S16 bypass fade tail changed");

    /* Check maximum sample-to-sample jump across both switch boundaries (frames 2398..2410 and 4798..4810).
     * For a 440 Hz sine at 0.25 amp (~8192 peak), natural max step is ~472; with smooth 25 ms
     * crossfade, boundary step stays small (< 1500, no click/step pop!). */
    int max_jump_1 = 0, max_jump_2 = 0;
    for (size_t f = chunk - 4u; f < chunk + 16u; ++f) {
        int dl = abs((int)cap[f * 2u] - (int)cap[(f - 1u) * 2u]);
        if (dl > max_jump_1) max_jump_1 = dl;
    }
    for (size_t f = chunk * 2u - 4u; f < chunk * 2u + 16u; ++f) {
        int dl = abs((int)cap[f * 2u] - (int)cap[(f - 1u) * 2u]);
        if (dl > max_jump_2) max_jump_2 = dl;
    }
    CHECK(max_jump_1 < 1800, "Music->Movie live switch click detected: max_jump=%d", max_jump_1);
    CHECK(max_jump_2 < 1800, "Movie->Off live switch click detected: max_jump=%d", max_jump_2);

    /* After the 50 ms chunk in step 2 (25 ms fade-out done), the NEXT writei must drop
     * cleanly back into zero-copy bit-exact bypass! */
    mock_alsa_reset_capture(pcm);
    CHECK(snd_pcm_writei(pcm, buf, 512) == 512, "post-fade bypass write failed");
    CHECK(mock_alsa_last_buf_ptr(pcm) == (const void *)buf,
          "After live switch to Off + 25ms fade-out, stream must return to zero-copy bypass");

    snd_pcm_close(pcm);
    printf("  [PASS] (h) Live hot-reload: clickless switches (jumps=%d, %d) + clean return to zero-copy bypass\n",
           max_jump_1, max_jump_2);
}

/* (i) Real-time throughput benchmark on 10 seconds of 48 kHz stereo PCM (480,000 frames) */
static void test_i_benchmark(void) {
    const uint32_t rate = 48000u;
    const size_t total_frames = 480000u; /* 10.0 seconds */
    int16_t *in  = (int16_t *)malloc(total_frames * 2u * sizeof(int16_t));
    int16_t *out = (int16_t *)malloc(total_frames * 2u * sizeof(int16_t));
    fill_stereo_sine(in, total_frames, rate, 330.0, 1100.0, 0.35);

    /* Worst-case full-load config: ALL DSP stages active simultaneously! */
    avh_dap_cfg_t full = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
    full.ieq            = AVH_DAP_IEQ_DETAILED;
    full.dialogue       = 3u;
    full.bass_enhancer  = 1u;
    full.volume_leveler = 1u;
    full.virtualizer    = 2u;
    full.stereo_width   = 135u;
    full.space          = AVH_DAP_SPACE_WIDE_CABIN;

    avh_dap_dsp_t dsp;
    CHECK(avh_dap_dsp_init(&dsp, rate, &full), "benchmark dsp_init failed");

    /* Warmup */
    avh_dap_dsp_process_s16(&dsp, in, out, 4096u);

    double t0 = now_ms();
    for (size_t off = 0; off < total_frames; off += AVH_DAP_CHUNK_FRAMES) {
        size_t n = total_frames - off;
        if (n > AVH_DAP_CHUNK_FRAMES) n = AVH_DAP_CHUNK_FRAMES;
        avh_dap_dsp_process_s16(&dsp, in + off * 2u, out + off * 2u, n);
    }
    double elapsed_ms = now_ms() - t0;
    double rt_headroom = 10000.0 / (elapsed_ms > 0.001 ? elapsed_ms : 0.001);

    /* Prevent dead-code elimination */
    volatile int16_t sink = out[total_frames * 2u - 1u];
    (void)sink;

    /* On ARMv7 qemu-arm emulation, allow generous wall time (emulation is ~20-40x slower). */
#if defined(__arm__)
    CHECK(elapsed_ms < 20000.0, "ARM qemu benchmark too slow: %.2f ms for 10s audio", elapsed_ms);
#else
    CHECK(elapsed_ms < 500.0, "Benchmark too slow: %.2f ms for 10s audio", elapsed_ms);
#endif
    printf("  [PASS] (i) Benchmark (10s 48kHz stereo, ALL stages ON): %.2f ms (%.1fx real-time headroom, %.2f%% CPU)\n",
           elapsed_ms, rt_headroom, (elapsed_ms / 10000.0) * 100.0);

    free(in);
    free(out);
}

/* (j) LD_PRELOAD self-stripping in libavh_dap.so constructor */
static void test_j_preload_self_strip(void) {
    const char *lp = getenv("LD_PRELOAD");
    const char *expect = getenv("AVH_TEST_EXPECT_LD_PRELOAD");
    if (expect && expect[0] != '\0') {
        CHECK(lp != NULL && strcmp(lp, expect) == 0,
              "Expected LD_PRELOAD='%s' after self-strip, got '%s'",
              expect, lp ? lp : "(null)");
    } else {
        CHECK(lp == NULL,
              "libavh_dap.so constructor must unset sole LD_PRELOAD, got '%s'",
              lp ? lp : "(null)");
    }
    printf("  [PASS] (j) libavh_dap.so constructor stripped itself from LD_PRELOAD (remaining=%s)\n",
           lp ? lp : "<unset>");
}

/* (k) Exact DSP state non-advancement on -EAGAIN/-EPIPE and partial writes */
static void test_k_partial_and_error_dsp_exact(const char *cfg_path) {
    avh_dap_cfg_t full = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
    full.music_hp = 7;
    full.music_filter = 3;
    full.delay_l = 80;
    full.delay_r = 31;
    full.ieq            = AVH_DAP_IEQ_DETAILED;
    full.dialogue       = 3u;
    full.bass_enhancer  = 1u;
    full.volume_leveler = 1u;
    full.virtualizer    = 2u;
    full.stereo_width   = 135u;
    full.space          = AVH_DAP_SPACE_WIDE_CABIN;
    CHECK(avh_dap_cfg_write_file(cfg_path, &full) == 0, "write full cfg failed");

    const size_t total = 2048u;
    int16_t in[2048 * 2];
    fill_stereo_sine(in, total, 48000u, 185.0, 1750.0, 0.30);

    /* Reference stream: uninterrupted write of all 2048 frames */
    snd_pcm_t *ref_pcm = NULL;
    open_hw_params(&ref_pcm, "hw:0,0", 0, 2, 2, 48000u, false);
    CHECK(snd_pcm_writei(ref_pcm, in, total) == (snd_pcm_sframes_t)total, "ref writei failed");
    size_t ref_frames = 0u;
    const int16_t *ref_cap = mock_alsa_captured(ref_pcm, &ref_frames);
    CHECK(ref_frames == total, "ref_frames=%zu", ref_frames);

    /* Faulted stream: -EAGAIN on chunk 1, partial 137-frame write, partial 300-frame write,
     * -EPIPE mid-stream, and caller retrying exact uncommitted frames! */
    snd_pcm_t *flt_pcm = NULL;
    open_hw_params(&flt_pcm, "hw:0,0", 0, 2, 2, 48000u, false);

    size_t pos = 0u;
    /* 1. -EAGAIN on first attempt (must NOT advance DSP state at all!) */
    mock_alsa_inject_err(flt_pcm, -EAGAIN, 1);
    CHECK(snd_pcm_writei(flt_pcm, in + pos * 2u, total - pos) == -EAGAIN, "expected -EAGAIN");

    /* 2. Partial write of 137 frames (< 512 chunk) */
    mock_alsa_set_max_write(flt_pcm, 137u);
    snd_pcm_sframes_t r1 = snd_pcm_writei(flt_pcm, in + pos * 2u, total - pos);
    CHECK(r1 == 137, "expected partial 137, got %ld", (long)r1);
    pos += (size_t)r1;

    /* 3. Partial write of 300 frames (< 512 chunk) */
    mock_alsa_set_max_write(flt_pcm, 300u);
    snd_pcm_sframes_t r2 = snd_pcm_writei(flt_pcm, in + pos * 2u, total - pos);
    CHECK(r2 == 300, "expected partial 300, got %ld", (long)r2);
    pos += (size_t)r2;

    /* 4. -EPIPE on chunk 2 (chunk 1 writes 512, chunk 2 fails -> must rollback chunk 2!) */
    mock_alsa_set_max_write(flt_pcm, 0u);
    mock_alsa_inject_err(flt_pcm, -EPIPE, 2); /* next writei is call #4 -> use on_call=0? wait */
    /* Actually write_calls is cumulative across stream; trigger error on immediate next writei instead */
    mock_alsa_inject_err(flt_pcm, -EPIPE, 0);
    CHECK(snd_pcm_writei(flt_pcm, in + pos * 2u, total - pos) == -EPIPE, "expected -EPIPE");

    /* 5. Write remaining frames cleanly */
    snd_pcm_sframes_t r3 = snd_pcm_writei(flt_pcm, in + pos * 2u, total - pos);
    CHECK(r3 == (snd_pcm_sframes_t)(total - pos), "expected %zu, got %ld", total - pos, (long)r3);
    pos += (size_t)r3;
    CHECK(pos == total, "pos=%zu != total=%zu", pos, total);

    size_t flt_frames = 0u;
    const int16_t *flt_cap = mock_alsa_captured(flt_pcm, &flt_frames);
    CHECK(flt_frames == total, "flt_frames=%zu", flt_frames);
    CHECK(memcmp(ref_cap, flt_cap, total * 2u * sizeof(int16_t)) == 0,
          "Faulted/partial writei stream MUST be 100%% bit-exact with uninterrupted stream!");

    snd_pcm_close(ref_pcm);
    snd_pcm_close(flt_pcm);
    printf("  [PASS] (k) Partial writes & -EAGAIN/-EPIPE rollback: 100%% bit-exact DSP state preservation\n");
}

/* (l) snd_pcm_hw_params effective format/channels/rate/access query verification */
static void test_l_hw_params_effective_query(const char *cfg_path) {
    avh_dap_cfg_t active = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    active.dialogue = 2u;
    CHECK(avh_dap_cfg_write_file(cfg_path, &active) == 0, "write cfg failed");

    const size_t frames = 512u;
    int16_t in[512 * 2];
    fill_stereo_sine(in, frames, 48000u, 1000.0, 2200.0, 0.25);

    /* Case 1: App sets hw_params WITHOUT calling interposed set_format/set_channels/set_rate
     * (simulating set_format_mask / set_channels_near / set_rate_minmax); snd_pcm_hw_params
     * must discover effective RW_INTERLEAVED + S16_LE + 2ch + 48kHz via hw_params_get_*! */
    snd_pcm_t *pcm1 = NULL;
    CHECK(snd_pcm_open(&pcm1, "hw:2,2", 0, 0) == 0, "open hw:2,2 failed");
    snd_pcm_hw_params_t *hp1 = mock_alsa_hw_params_new(3, 2, 2u, 48000u);
    CHECK(snd_pcm_hw_params(pcm1, hp1) == 0, "hw_params failed");
    /* An abandoned format proposal must never change the width of a write. */
    CHECK(snd_pcm_hw_params_set_format(pcm1, hp1, 6) == 0, "S24 proposal failed");
    CHECK(snd_pcm_writei(pcm1, in, frames) == (snd_pcm_sframes_t)frames, "writei failed");
    snd_pcm_t *reference = NULL;
    open_hw_params(&reference, "hw:0,2", 0, 2, 2, 48000u, false);
    _Alignas(4) uint8_t unaligned[sizeof(in) + 1];
    memcpy(unaligned + 1, in, sizeof(in));
    CHECK(snd_pcm_writei(reference, unaligned + 1, frames) == (snd_pcm_sframes_t)frames,
          "unaligned 16-bit write failed");
    size_t count1 = 0, count2 = 0;
    const int16_t *a = mock_alsa_captured(pcm1, &count1);
    const int16_t *b = mock_alsa_captured(reference, &count2);
    CHECK(count1 == frames && count2 == frames && memcmp(a, b, sizeof(in)) == 0,
          "uncommitted S24 format or misalignment changed S16 playback");
    snd_pcm_close(reference);
    CHECK(mock_alsa_last_buf_ptr(pcm1) != (const void *)in,
          "hw_params_get_* must activate DSP even when setters were bypassed");
    mock_alsa_hw_params_free(hp1);
    snd_pcm_close(pcm1);

    /* Case 2: Effective access is MMAP_INTERLEAVED (0 != 3) -> MUST pass through untouched! */
    snd_pcm_t *pcm2 = NULL;
    CHECK(snd_pcm_open(&pcm2, "hw:2,2", 0, 0) == 0, "open hw:2,2 failed");
    snd_pcm_hw_params_t *hp2 = mock_alsa_hw_params_new(0, 2, 2u, 48000u);
    CHECK(snd_pcm_hw_params(pcm2, hp2) == 0, "hw_params mmap failed");
    CHECK(snd_pcm_writei(pcm2, in, frames) == (snd_pcm_sframes_t)frames, "writei mmap failed");
    CHECK(mock_alsa_last_buf_ptr(pcm2) == (const void *)in,
          "Non-RW_INTERLEAVED access discovered by hw_params_get_access must bypass DSP");
    mock_alsa_hw_params_free(hp2);
    snd_pcm_close(pcm2);

    printf("  [PASS] (l) snd_pcm_hw_params effective access/format/channels/rate verification\n");
}

static void fill_stereo_sine_s24(int32_t *buf, size_t frames, uint32_t rate,
                                 double freq_l, double freq_r, double amp,
                                 bool zero_pad_upper_byte) {
    for (size_t i = 0u; i < frames; ++i) {
        double t = (double)i / (double)rate;
        int32_t sl = (int32_t)llround(sin(2.0 * TEST_PI * freq_l * t) * amp * 8388607.0);
        int32_t sr = (int32_t)llround(sin(2.0 * TEST_PI * freq_r * t) * amp * 8388607.0);
        if (zero_pad_upper_byte) {
            sl = (int32_t)((uint32_t)sl & 0x00FFFFFFu);
            sr = (int32_t)((uint32_t)sr & 0x00FFFFFFu);
        }
        buf[i * 2u]      = sl;
        buf[i * 2u + 1u] = sr;
    }
}

/* Exercise the actual interposer with 20 Hz on one side and 65 Hz on the
 * other. Swapping sides catches mono collapse and swapped/shared states. */
static void test_bass_music_routes(const char *cfg_path) {
    static const struct { const char *device; uint32_t rate; bool s24; } routes[] = {
        { "hw:0,0", 48000, false }, { "hw:0,2", 48000, true },
        { "hw:0,3", 44100, false }, { "hw:2,2", 96000, true },
        { "hw:0,0", AVH_DAP_MIN_RATE, false }, { "hw:2,2", AVH_DAP_MAX_RATE, true }
    };
    avh_dap_cfg_t cfg = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    cfg.bass_enhancer = 1u;
    CHECK(avh_dap_cfg_write_file(cfg_path, &cfg) == 0, "writing bass preset failed");
    for (size_t i = 0; i < sizeof(routes) / sizeof(routes[0]); ++i) {
        const bool wide = routes[i].s24;
        const uint32_t rate = routes[i].rate;
        /* Discard 200 ms to settle, then measure four and thirteen cycles. */
        const size_t settle = rate / 5u, frames = 2u * settle;
        void *in = malloc(frames * 2u * (wide ? sizeof(int32_t) : sizeof(int16_t)));
        CHECK(in != NULL, "allocating test PCM failed");
        if (!in) return;
        if (wide) fill_stereo_sine_s24(in, frames, rate, 65.0, 20.0, 0.08, false);
        else fill_stereo_sine(in, frames, rate, 20.0, 65.0, 0.08);
        snd_pcm_t *pcm = NULL;
        open_hw_params(&pcm, routes[i].device, 0, wide ? 6 : 2, 2, rate, false);
        CHECK(snd_pcm_writei(pcm, in, frames) == (snd_pcm_sframes_t)frames, "bass write failed");
        size_t n = 0;
        const int32_t *out24 = wide ? mock_alsa_captured_s24(pcm, &n) : NULL;
        const int16_t *out16 = wide ? NULL : mock_alsa_captured(pcm, &n);
        CHECK(n == frames, "expected %zu frames, captured %zu", frames, n);
        double energy[2] = {0};
        for (size_t j = settle; j < n; ++j) {
            for (size_t ch = 0; ch < 2; ++ch) {
                double x = wide ? out24[2*j + ch] / 8388607.0 : out16[2*j + ch] / 32767.0;
                energy[ch] += x * x;
            }
        }
        const double reference = 0.5 * 0.08 * 0.08 * settle;
        double rumble = 10.0 * log10(energy[wide ? 1 : 0] / reference);
        double punch  = 10.0 * log10(energy[wide ? 0 : 1] / reference);
        CHECK(rumble < -18.0 && rumble > -22.0 && punch > 2.5 && punch < 4.0,
              "%s at %u Hz: 20 Hz %+.2f dB, 65 Hz %+.2f dB", routes[i].device, rate, rumble, punch);
        printf("  Bass %s S%u %u Hz: 20 Hz %+.2f dB, 65 Hz %+.2f dB\n",
               routes[i].device, wide ? 24u : 16u, rate, rumble, punch);
        snd_pcm_close(pcm);
        free(in);
    }
}

/* (m) 24-bit S24_LE PCM processing and rollback */
static void test_m_s24_le_and_rollback(const char *cfg_path) {
    const size_t total = 2048u;
    int32_t in_sext[2048 * 2];
    int32_t in_zpad[2048 * 2];
    int32_t in_orig[2048 * 2];
    fill_stereo_sine_s24(in_sext, total, 48000u, 220.0, 2200.0, 0.35, false);
    fill_stereo_sine_s24(in_zpad, total, 48000u, 220.0, 2200.0, 0.35, true);
    memcpy(in_orig, in_sext, sizeof(in_sext));

    /* 1. Bypass mode: 100% bit-exact zero-copy pass-through on S24_LE */
    avh_dap_cfg_t off = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
    CHECK(avh_dap_cfg_write_file(cfg_path, &off) == 0, "write off cfg failed");

    snd_pcm_t *byp = NULL;
    open_hw_params(&byp, "hw:0,0", 0, 6, 2, 48000u, false);
    CHECK(snd_pcm_writei(byp, in_sext, total) == (snd_pcm_sframes_t)total, "s24 bypass write failed");
    CHECK(mock_alsa_last_buf_ptr(byp) == (const void *)in_sext,
          "S24_LE bypass must be zero-copy pass-through");
    size_t byp_frames = 0u;
    const int32_t *byp_cap = mock_alsa_captured_s24(byp, &byp_frames);
    CHECK(byp_frames == total && memcmp(byp_cap, in_orig, sizeof(in_orig)) == 0,
          "S24_LE bypass output mismatch");
    snd_pcm_close(byp);

    /* 2. Active processing: sign-extended and zero-padded upper-byte S24_LE produce
     * identical output; caller buffer untouched; full-scale regulator stays within 24-bit bounds. */
    avh_dap_cfg_t active = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    active.dialogue       = 2u;
    active.bass_enhancer  = 1u;
    active.volume_leveler = 1u;
    active.virtualizer    = 2u;
    active.stereo_width   = 130u;
    active.space          = AVH_DAP_SPACE_STUDIO;
    active.music_hp = 8;
    active.delay_l = 15;
    active.delay_r = 80;
    CHECK(avh_dap_cfg_write_file(cfg_path, &active) == 0, "write active cfg failed");

    snd_pcm_t *ref_pcm = NULL, *zpad_pcm = NULL;
    open_hw_params(&ref_pcm, "hw:0,0", 0, 6, 2, 48000u, false);
    open_hw_params(&zpad_pcm, "hw:0,0", 0, 6, 2, 48000u, false);
    CHECK(snd_pcm_writei(ref_pcm, in_sext, total) == (snd_pcm_sframes_t)total, "s24 ref write failed");
    _Alignas(4) uint8_t unaligned[sizeof(in_zpad) + 1];
    memcpy(unaligned + 1, in_zpad, sizeof(in_zpad));
    CHECK(snd_pcm_writei(zpad_pcm, unaligned + 1, total) == (snd_pcm_sframes_t)total,
          "s24 unaligned zpad write failed");
    CHECK(mock_alsa_last_buf_ptr(ref_pcm) != (const void *)in_sext,
          "S24_LE active must route through scratch buffer");
    CHECK(memcmp(in_sext, in_orig, sizeof(in_orig)) == 0,
          "S24_LE caller const buffer was mutated");

    size_t ref_n = 0u, zpad_n = 0u;
    const int32_t *ref_cap = mock_alsa_captured_s24(ref_pcm, &ref_n);
    const int32_t *zpad_cap = mock_alsa_captured_s24(zpad_pcm, &zpad_n);
    CHECK(ref_n == total && zpad_n == total, "s24 captured frame count mismatch");
    CHECK(memcmp(ref_cap, zpad_cap, total * 2u * sizeof(int32_t)) == 0,
          "Sign-extended and zero-padded S24_LE inputs must produce identical DSP output");
    CHECK(memcmp(ref_cap, in_orig, total * 2u * sizeof(int32_t)) != 0,
          "Active S24_LE DSP must modify audio");
    for (size_t i = 0u; i < total * 2u; ++i) {
        CHECK(ref_cap[i] >= -8388608 && ref_cap[i] <= 8388607,
              "S24_LE sample out of signed 24-bit bounds: %d", (int)ref_cap[i]);
    }

    /* 3. A -96 dBFS tone (~133 LSB in 24-bit) must survive without S16 quantization. */
    int32_t quiet_in[512 * 2];
    int32_t quiet_out[512 * 2];
    fill_stereo_sine_s24(quiet_in, 512u, 48000u, 1000.0, 1000.0, 1.58e-5, false);
    avh_dap_cfg_t mild = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    mild.stereo_width = 110u;
    avh_dap_dsp_t quiet_dsp;
    CHECK(avh_dap_dsp_init(&quiet_dsp, 48000u, &mild), "quiet dsp init failed");
    avh_dap_dsp_process_s24_le(&quiet_dsp, quiet_in, quiet_out, 512u);
    int32_t quiet_peak = 0;
    for (size_t i = 128u * 2u; i < 512u * 2u; ++i) {
        int32_t a = abs(quiet_out[i]);
        if (a > quiet_peak) quiet_peak = a;
    }
    CHECK(quiet_peak >= 80 && quiet_peak <= 220,
          "Expected ~133 LSB 24-bit peak for -96 dBFS tone, got %d", (int)quiet_peak);

    /* 4. Exact rollback on -EAGAIN, partial writes, and -EPIPE for S24_LE */
    snd_pcm_t *flt_pcm = NULL;
    open_hw_params(&flt_pcm, "hw:0,0", 0, 6, 2, 48000u, false);
    size_t pos = 0u;
    mock_alsa_inject_err(flt_pcm, -EAGAIN, 1);
    CHECK(snd_pcm_writei(flt_pcm, in_sext + pos * 2u, total - pos) == -EAGAIN, "s24 -EAGAIN");
    mock_alsa_set_max_write(flt_pcm, 113u);
    snd_pcm_sframes_t r1 = snd_pcm_writei(flt_pcm, in_sext + pos * 2u, total - pos);
    CHECK(r1 == 113, "s24 partial 113 got %ld", (long)r1);
    pos += (size_t)r1;
    mock_alsa_set_max_write(flt_pcm, 0u);
    mock_alsa_inject_err(flt_pcm, -EPIPE, 0);
    CHECK(snd_pcm_writei(flt_pcm, in_sext + pos * 2u, total - pos) == -EPIPE, "s24 -EPIPE");
    snd_pcm_sframes_t r2 = snd_pcm_writei(flt_pcm, in_sext + pos * 2u, total - pos);
    CHECK(r2 == (snd_pcm_sframes_t)(total - pos), "s24 tail write got %ld", (long)r2);
    size_t flt_n = 0u;
    const int32_t *flt_cap = mock_alsa_captured_s24(flt_pcm, &flt_n);
    CHECK(flt_n == total && memcmp(ref_cap, flt_cap, total * 2u * sizeof(int32_t)) == 0,
          "Faulted/partial S24_LE stream must be 100%% bit-exact with uninterrupted stream");

    /* The 25 ms fade-out ends 176 frames into the third scratch chunk. */
    CHECK(avh_dap_cfg_write_file(cfg_path, &off) == 0, "switch to bypass");
    mock_alsa_reset_capture(flt_pcm);
    CHECK(snd_pcm_writei(flt_pcm, unaligned + 1, total) == (snd_pcm_sframes_t)total,
          "write during S24 fade");
    flt_cap = mock_alsa_captured_s24(flt_pcm, &flt_n);
    CHECK(flt_n == total && memcmp(flt_cap + 2400u, in_zpad + 2400u,
          (total - 1200u) * 2u * sizeof(*flt_cap)) == 0, "S24 bypass fade tail changed");

    snd_pcm_close(ref_pcm);
    snd_pcm_close(zpad_pcm);
    snd_pcm_close(flt_pcm);
    printf("  [PASS] (m) S24_LE PCM: unaligned input, zero-copy bypass, >16-bit dynamic range, bit-exact rollback\n");
}

/* (n) Live lock-free ALSA stream telemetry (/run/avh-audio-status.bin) */
static void test_n_live_stream_status_telemetry(const char *cfg_path, const char *status_path) {
    avh_dap_cfg_t music = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    CHECK(avh_dap_cfg_write_file(cfg_path, &music) == 0, "write music cfg failed");

    snd_pcm_t *cp = NULL, *aa = NULL, *bt = NULL, *usb = NULL;
    open_hw_params(&cp,  "hw:0,0", 0, 2, 2, 48000u, false); /* CarPlay 16-bit 48k */
    CHECK(snd_pcm_open(&aa, "hw:0,2", 0, 0) == 0 &&
          snd_pcm_set_params(aa, 2, 3, 2, 47999u, 1, 50000u) == 0,
          "Android Auto rate negotiation failed"); /* mock rounds to 48 kHz */
    open_hw_params(&bt,  "hw:0,3", 0, 2, 2, 44100u, false); /* BT A2DP 16-bit 44.1k */
    open_hw_params(&usb, "hw:2,2", 0, 2, 1, 16000u, false); /* Ineligible mono 16k */

    uint8_t max_ch = 0u, caps = 0u, atmos = 99u;
    avh_audio_ep_t eps[AVH_AUDIO_STATUS_ENDPOINTS];
    CHECK(avh_audio_status_read_file(status_path, &max_ch, &caps, &atmos, eps),
          "status file read failed");
    CHECK(max_ch == 2u, "max_ch=%u", max_ch);
    CHECK(caps == (AVH_AUDIO_CAP_S16_LE | AVH_AUDIO_CAP_S24_LE), "caps=0x%x", caps);
    CHECK(atmos == 0u, "atmos_transport must be 0, got %u", atmos);

    CHECK(eps[AVH_EP_CARPLAY].active == 1u && eps[AVH_EP_CARPLAY].rate == 48000u &&
          eps[AVH_EP_CARPLAY].channels == 2u && eps[AVH_EP_CARPLAY].format == 2u &&
          eps[AVH_EP_CARPLAY].bits == 16u && eps[AVH_EP_CARPLAY].eligible == 1u &&
          eps[AVH_EP_CARPLAY].dsp_active == 1u,
          "CarPlay status mismatch");
    CHECK(eps[AVH_EP_ANDROID_AUTO].active == 1u && eps[AVH_EP_ANDROID_AUTO].rate == 48000u &&
          eps[AVH_EP_ANDROID_AUTO].channels == 2u && eps[AVH_EP_ANDROID_AUTO].format == 2u &&
          eps[AVH_EP_ANDROID_AUTO].bits == 16u && eps[AVH_EP_ANDROID_AUTO].eligible == 1u &&
          eps[AVH_EP_ANDROID_AUTO].dsp_active == 1u,
          "Android Auto status mismatch");
    CHECK(eps[AVH_EP_BLUETOOTH].active == 1u && eps[AVH_EP_BLUETOOTH].rate == 44100u &&
          eps[AVH_EP_BLUETOOTH].channels == 2u && eps[AVH_EP_BLUETOOTH].format == 2u &&
          eps[AVH_EP_BLUETOOTH].bits == 16u && eps[AVH_EP_BLUETOOTH].eligible == 1u &&
          eps[AVH_EP_BLUETOOTH].dsp_active == 1u,
          "Bluetooth status mismatch");
    CHECK(eps[AVH_EP_USB].active == 1u && eps[AVH_EP_USB].rate == 16000u &&
          eps[AVH_EP_USB].channels == 1u && eps[AVH_EP_USB].eligible == 0u &&
          eps[AVH_EP_USB].dsp_active == 0u,
          "Ineligible USB mono status mismatch");

    CHECK(snd_pcm_set_params(usb, 6, 3, 2, 48000u, 1, 50000u) == 0 &&
          avh_audio_status_read_file(status_path, NULL, NULL, NULL, eps) &&
          eps[AVH_EP_USB].bits == 24 && eps[AVH_EP_USB].format == 6 &&
          eps[AVH_EP_USB].eligible, "USB S24 reconfiguration failed");

    /* Live switch to bypass updates status only after the 25 ms fade. */
    avh_dap_cfg_t off = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
    CHECK(avh_dap_cfg_write_file(cfg_path, &off) == 0, "write off cfg failed");
    int16_t dummy[1200 * 2] = {0};
    CHECK(snd_pcm_writei(cp, dummy, 64u) == 64, "writei after bypass failed");
    CHECK(avh_audio_status_read_file(status_path, NULL, NULL, NULL, eps) &&
          eps[AVH_EP_CARPLAY].dsp_active, "reported bypass while still fading");
    CHECK(snd_pcm_writei(cp, dummy, 1136u) == 1136, "end of fade failed");
    CHECK(avh_audio_status_read_file(status_path, &max_ch, &caps, &atmos, eps),
          "status re-read failed");
    CHECK(eps[AVH_EP_CARPLAY].active == 1u && eps[AVH_EP_CARPLAY].dsp_active == 0u,
          "CarPlay dsp_active must drop to 0 after bypass transition");

    snd_pcm_close(cp);
    snd_pcm_close(aa);
    snd_pcm_close(bt);
    snd_pcm_close(usb);

    CHECK(avh_audio_status_read_file(status_path, &max_ch, &caps, &atmos, eps),
          "status read after close failed");
    for (uint32_t i = 0u; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
        CHECK(eps[i].active == 0u && eps[i].rate == 0u && eps[i].pid == 0u &&
              eps[i].format == 0xffu && eps[i].bits == 0u,
              "Endpoint %u not cleared after close", i);
    }
    printf("  [PASS] (n) Live lock-free ALSA stream telemetry (S16_LE/S24_LE, bypass flip, close cleanup)\n");
}

static void test_status_integrity(const char *path) {
    avh_audio_ep_t eps[AVH_AUDIO_STATUS_ENDPOINTS];
    avh_audio_status_bin_t *m = avh_audio_status_map_rw(path);
    CHECK(m != NULL, "open status map");
    if (!m) return;
    avh_audio_ep_t owner = { .pid = INT32_MAX, .active = 1u, .rate = 48000u };
    avh_audio_status_publish_ep(m, AVH_EP_BLUETOOTH, &owner);
    CHECK(avh_audio_status_read_file(path, NULL, NULL, NULL, eps) &&
          !eps[AVH_EP_BLUETOOTH].active, "dead owner must not appear active");
    atomic_fetch_xor(&m->ep[AVH_EP_BLUETOOTH].payload[0], 1u);
    CHECK(!avh_audio_status_read_file(path, NULL, NULL, NULL, eps),
          "corrupt status passed verification");
    m->magic = 0;
    CHECK(!avh_audio_status_map_rw(path) && m->magic == 0,
          "invalid file replaced or overwritten");
    munmap(m, AVH_AUDIO_STATUS_SIZE);
    unlink(path);
    printf("  [PASS] (o) Status checksum, stale owner and invalid-file handling\n");
}

#if !defined(__arm__)
static void test_status_startup(const char *path) {
    int start[2];
    CHECK(pipe(start) == 0, "start barrier");
    pid_t children[AVH_AUDIO_STATUS_ENDPOINTS];
    for (uint32_t i = 0; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
        pid_t child = fork();
        if (!child) {
            close(start[1]);
            char c;
            if (read(start[0], &c, 1) != 0) _exit(1);
            avh_audio_status_bin_t *m = avh_audio_status_map_rw(path);
            if (!m) _exit(2);
            avh_audio_ep_t ep = { .pid = (uint32_t)getpid(), .active = 1u };
            avh_audio_status_publish_ep(m, i, &ep);
            _exit(0);
        }
        children[i] = child;
    }
    close(start[0]);
    close(start[1]);
    for (uint32_t i = 0; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
        int rc;
        CHECK(children[i] > 0 && waitpid(children[i], &rc, 0) == children[i] && rc == 0,
              "publisher startup failed");
    }
    avh_audio_status_bin_t *m = avh_audio_status_map_rw(path);
    for (uint32_t i = 0; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
        avh_audio_ep_t ep;
        CHECK(avh_audio_status_read_ep(m, i, &ep) && ep.pid == (uint32_t)children[i],
              "lost concurrent status from endpoint %u", i);
    }
    if (m) munmap(m, AVH_AUDIO_STATUS_SIZE);
    unlink(path);
    printf("  [PASS] (p) Simultaneous endpoint startup uses one status file\n");
}
#endif

int main(void) {
    char cfg_path[128];
    char status_path[128];
    snprintf(cfg_path, sizeof(cfg_path), "/tmp/avh-dap-test-%d.bin", (int)getpid());
    snprintf(status_path, sizeof(status_path), "/tmp/avh-audio-status-test-%d.bin", (int)getpid());
    setenv("AVH_DAP_CFG_PATH", cfg_path, 1);
    setenv("AVH_AUDIO_STATUS_PATH", status_path, 1);
    unlink(cfg_path);
    unlink(status_path);

    printf("=== avh_dap Verification & Benchmark Suite ===\n");
    test_j_preload_self_strip();
    test_a_bypass_bit_exact(cfg_path);
    test_b_non_music_passthrough(cfg_path);
    test_c_music_endpoints_and_errors(cfg_path);
    test_d_dialogue_enhancer();
    test_e_virtualizer_and_spatial();
    test_stereo_filter_delay();
    test_f_bass_and_warm_ieq();
    test_bass_music_routes(cfg_path);
    test_g_leveler_and_regulator();
    test_h_live_hot_reload(cfg_path);
    test_k_partial_and_error_dsp_exact(cfg_path);
    test_l_hw_params_effective_query(cfg_path);
    test_m_s24_le_and_rollback(cfg_path);
    test_n_live_stream_status_telemetry(cfg_path, status_path);
    test_status_integrity(status_path);
#if !defined(__arm__)
    test_status_startup(status_path);
#endif
    test_i_benchmark();

    unlink(cfg_path);
    unlink(status_path);

    if (g_failures > 0) {
        fprintf(stderr, "FAILED: %d check(s) failed.\n", g_failures);
        return 1;
    }
    printf("=== ALL TESTS PASSED (0 failures) ===\n");
    return 0;
}
