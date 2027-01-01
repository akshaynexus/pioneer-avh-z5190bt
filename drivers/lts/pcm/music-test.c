// SPDX-License-Identifier: GPL-2.0-only
// ARM VM only. Exercise the stock libraries and production interposers via
// the virtual Gerda peer or the ALSA file plugin on both test kernels.
#include "avh_audio_status.h"
#include "avh_dap_cfg.h"

extern int ISC_write(unsigned int, unsigned int, const void *, unsigned int);
extern int ISC_read(unsigned int, void *, unsigned int);
extern int snd_pcm_open(void **, const char *, int, int);
extern int snd_pcm_hw_params_malloc(void **);
extern void snd_pcm_hw_params_free(void *);
extern int snd_pcm_hw_params_any(void *, void *);
extern int snd_pcm_hw_params_set_access(void *, void *, int);
extern int snd_pcm_hw_params_set_format(void *, void *, int);
extern int snd_pcm_hw_params_set_channels(void *, void *, unsigned int);
extern int snd_pcm_hw_params_set_rate(void *, void *, unsigned int, int);
extern int snd_pcm_hw_params_set_period_size(void *, void *, unsigned long, int);
extern int snd_pcm_hw_params_set_periods(void *, void *, unsigned int, int);
extern int snd_pcm_hw_params(void *, void *);
extern int snd_pcm_sw_params_malloc(void **);
extern void snd_pcm_sw_params_free(void *);
extern int snd_pcm_sw_params_current(void *, void *);
extern int snd_pcm_sw_params_set_start_threshold(void *, void *, unsigned long);
extern int snd_pcm_sw_params_set_avail_min(void *, void *, unsigned long);
extern int snd_pcm_sw_params(void *, void *);
extern long snd_pcm_writei(void *, const void *, unsigned long);
extern long snd_pcm_readi(void *, void *, unsigned long);
extern int snd_pcm_start(void *);
extern int snd_pcm_recover(void *, int, int);
extern int snd_pcm_drain(void *);
extern int snd_pcm_drop(void *);
extern int snd_pcm_close(void *);
extern int usleep(unsigned int);

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "Music test failed at line %d: %s\n", __LINE__, #expr); \
    _exit(1); \
} } while (0)
#define ALSA(expr) do { int rc = (expr); if (rc < 0) { \
    fprintf(stderr, "ALSA error %d at line %d: %s\n", rc, __LINE__, #expr); \
    _exit(1); \
} } while (0)

enum { PERIOD = 512, FRAMES = PERIOD + 1, S16_LE = 2, S24_LE = 6, RW_INTERLEAVED = 3 };
typedef int32_t frame_t[2];

static void configure(bool delay)
{
    // Material DAP2 payloads with fixed CRC16-CCITT over bytes 8..21.
    static const uint8_t packets[][24] = {
        {0x5a, 0xa5, 0, 0, 0xd4, 0, 24, 0, 'D', 'A', 'P', '2',
         0, 0, 0, 100, 0, 0, 0, 'X', '2', 1, 0x42, 0x23},
        {0x5a, 0xa5, 0, 0, 0xd4, 0, 24, 0, 'D', 'A', 'P', '2',
         0, 0, 0, 100, 1, 2, 0, 'X', '2', 2, 0x02, 0x12},
    };
    uint8_t buf[128], next = 0x37;
    CHECK(ISC_write(0, 1, packets[delay], 24) == 24);
    CHECK(ISC_write(0, 1, &next, 1) == 1);
    // The bridge consumes the DAP2 message and returns the following one.
    CHECK(ISC_read(1, buf, sizeof(buf)) == 1 && buf[0] == next);
}

static void check_settings(bool delay, bool file)
{
    avh_dap_cfg_reader_t reader = {0};
    avh_dap_cfg_t expected = {
        .stereo_width = 100, .delay_l = delay ? 1 : 0, .delay_r = delay ? 2 : 0,
    };
    // The portable test omits the 6.18 virtual ISC kernel module.
    if (file)
        CHECK(avh_dap_cfg_write(&expected) == 0);
    avh_dap_cfg_reader_refresh_open(&reader, true);
    CHECK(reader.mapped && reader.last_gen);
    CHECK(avh_dap_cfg_equal(&reader.cached, &expected));
}

static void check_status(bool active, bool delay)
{
    avh_audio_ep_t streams[AVH_AUDIO_STATUS_ENDPOINTS];
    CHECK(avh_audio_status_read_file(avh_audio_status_path(), NULL, NULL, NULL, streams));
    const avh_audio_ep_t *usb = &streams[AVH_EP_USB];
    CHECK(usb->active == active);
    if (active) {
        CHECK(usb->pid == (uint32_t)getpid() && usb->eligible && usb->dsp_active == delay);
        CHECK(usb->format == S24_LE && usb->channels == 2 && usb->rate == 48000);
    }
}

// Let one frame underrun. The receiver's libasound must recover the open
// handle from EPIPE with just the previous stream's STOP acknowledgment.
static void recover_playback(void *pcm, const frame_t *frames)
{
    static const uint32_t stop[] = {0xffffcccc, 0, 0, 0, 0x04020c00, 0x01000002, 0};
    uint32_t words[7];
    CHECK(snd_pcm_writei(pcm, frames, 1) == 1);
    ALSA(snd_pcm_start(pcm));
    int n = -5;
    for (unsigned int i = 0; i < 2000 && n == -5; ++i) {
        usleep(1000);
        n = ISC_read(6, words, sizeof(words));
    }
    CHECK(n == sizeof(words) && !memcmp(words, stop, sizeof(words)));
    long err = snd_pcm_writei(pcm, frames, 1);
    CHECK(err == -EPIPE);
    CHECK(ISC_write(0, 7, stop, 8) == 8);
    ALSA(snd_pcm_recover(pcm, (int)err, 1));
    CHECK(ISC_read(6, words, sizeof(words)) == -5);
    printf("Gerda PCM: stock libasound recovered S24_LE underrun on the same handle\n");
}

static void set_params(void *pcm, int format, unsigned int channels, unsigned int rate,
                       unsigned int reply_channel)
{
    void *params;
    const uint32_t ready[] = {0xffffbbbb, 0};
    ALSA(snd_pcm_hw_params_malloc(&params));
    ALSA(snd_pcm_hw_params_any(pcm, params));
    ALSA(snd_pcm_hw_params_set_access(pcm, params, RW_INTERLEAVED));
    ALSA(snd_pcm_hw_params_set_format(pcm, params, format));
    ALSA(snd_pcm_hw_params_set_channels(pcm, params, channels));
    ALSA(snd_pcm_hw_params_set_rate(pcm, params, rate, 0));
    ALSA(snd_pcm_hw_params_set_period_size(pcm, params, PERIOD, 0));
    ALSA(snd_pcm_hw_params_set_periods(pcm, params, 4, 0));
    // libasound prepares immediately after applying the hardware parameters.
    if (reply_channel)
        CHECK(ISC_write(0, reply_channel, ready, sizeof(ready)) == sizeof(ready));
    ALSA(snd_pcm_hw_params(pcm, params));
    snd_pcm_hw_params_free(params);
}

static void play(const frame_t *frames, bool delay, bool file)
{
    void *pcm, *params;
    ALSA(snd_pcm_open(&pcm, "hw:2,2", 0, 0));
    set_params(pcm, S24_LE, 2, 48000, file ? 0 : 7);
    // Wait for drain to start playback so scheduling cannot split the writes.
    ALSA(snd_pcm_sw_params_malloc(&params));
    ALSA(snd_pcm_sw_params_current(pcm, params));
    ALSA(snd_pcm_sw_params_set_start_threshold(pcm, params, 4 * PERIOD + 1));
    ALSA(snd_pcm_sw_params(pcm, params));
    snd_pcm_sw_params_free(params);
    if (!file) {
        static const uint32_t setup[] = {0xffffbbbb, 0, 0, 0, 0x04020c00, 0x01000202, 0};
        uint32_t words[7];
        CHECK(ISC_read(6, words, sizeof(words)) == sizeof(words));
        CHECK(!memcmp(words, setup, sizeof(words)));
        if (!delay)
            recover_playback(pcm, frames);
    }
    CHECK(snd_pcm_writei(pcm, frames, FRAMES) == FRAMES);
    check_status(true, delay);
    ALSA(snd_pcm_drain(pcm));
    ALSA(snd_pcm_close(pcm));
    check_status(false, delay);
}

// The microphone endpoint has a 512 KiB window, 16 kHz mono S16_LE and
// 1,024-byte slots. PREPARE alone counts 320-byte (10 ms) slots.
static const uint32_t mic_base = 0xa5d00000;
static const uint32_t mic_start = 0xffffaaaa, mic_end = 0xffffeeee;

static void mic_reply(uint32_t addr, uint32_t len)
{
    uint32_t data[] = {addr, len};
    CHECK(ISC_write(0, 9, data, sizeof(data)) == sizeof(data));
}

static void mic_packet(uint32_t addr, uint32_t len)
{
    bool setup = addr == 0xffffbbbb;
    uint32_t expected[] = {addr, len, 0, 0, 0x09010c00u + (addr == mic_end),
                           setup ? 0x06660001 : 0x02000001, setup ? 0 : 1024};
    uint32_t words[7];
    int n = -5;
    for (unsigned int i = 0; i < 2000 && n == -5; ++i) {
        n = ISC_read(8, words, sizeof(words));
        if (n == -5)
            usleep(1000);
    }
    CHECK(n == sizeof(words) && !memcmp(words, expected, sizeof(words)));
}

static void mic_samples(void *pcm, const int16_t *expected, unsigned int count)
{
    int16_t got[PERIOD];
    CHECK(count <= PERIOD);
    long n = -EAGAIN;
    for (unsigned int i = 0; i < 2000 && n == -EAGAIN; ++i) {
        n = snd_pcm_readi(pcm, got, count);
        if (n == -EAGAIN)
            usleep(1000);
    }
    ALSA((int)n);
    CHECK(n == (long)count);
    CHECK(!memcmp(got, expected, count * sizeof(*got)));
}

static void capture(void)
{
    enum { CAPTURE = 1, NONBLOCK = 1, SHORT = 96 };
    int16_t samples[5 * PERIOD];
    uint32_t words[7];
    void *pcm, *params;
    ALSA(snd_pcm_open(&pcm, "hw:3,0", CAPTURE, NONBLOCK));
    set_params(pcm, S16_LE, 1, 16000, 9);
    mic_packet(0xffffbbbb, 0);
    ALSA(snd_pcm_sw_params_malloc(&params));
    ALSA(snd_pcm_sw_params_current(pcm, params));
    ALSA(snd_pcm_sw_params_set_avail_min(pcm, params, 1));
    ALSA(snd_pcm_sw_params(pcm, params));
    snd_pcm_sw_params_free(params);

    for (size_t i = 0; i < sizeof(samples) / sizeof(*samples); ++i)
        samples[i] = (int16_t)(i * 137u + 0x42u);
    int fd = open("/dev/gerda-peer3", O_WRONLY);
    CHECK(fd >= 0 && write(fd, samples, sizeof(samples)) == sizeof(samples));
    CHECK(close(fd) == 0);
    mic_reply(mic_start, 0);
    ALSA(snd_pcm_start(pcm));
    mic_packet(mic_start, 0);
    // A late first reply, smaller than a period, still contains exactly
    // these samples. Do not query ALSA while waiting for the producer.
    usleep(120000);
    mic_reply(mic_base, 2 * SHORT);
    usleep(32000);
    mic_samples(pcm, samples, SHORT);
    CHECK(ISC_read(8, words, sizeof(words)) == -5);
    mic_reply(mic_base + 2 * SHORT, 2 * (PERIOD - SHORT));
    mic_samples(pcm, samples + SHORT, PERIOD - SHORT);
    mic_packet(mic_base, 1024);

    // A real overrun and a truncated controller reply must both stop the
    // stream. Recover without closing the handle or renegotiating PREPARE.
    for (int fault = 0; fault < 2; ++fault) {
        if (!fault) {
            for (int i = 1; i <= 4; ++i)
                mic_reply(mic_base + 1024 * i, 1024);
        } else {
            CHECK(ISC_write(0, 9, &mic_base, sizeof(mic_base)) == sizeof(mic_base));
        }
        mic_packet(mic_end, 0);
        long err = snd_pcm_readi(pcm, samples, 1);
        CHECK(err == -EPIPE);
        mic_reply(mic_end, 0);
        ALSA(snd_pcm_recover(pcm, (int)err, 1));
        CHECK(ISC_read(8, words, sizeof(words)) == -5);
        mic_reply(mic_start, 0);
        CHECK(snd_pcm_readi(pcm, samples, 1) == -EAGAIN);
        mic_packet(mic_start, 0);
    }
    mic_reply(mic_base, 1024);
    mic_samples(pcm, samples, PERIOD);
    mic_packet(mic_base, 1024);
    ALSA(snd_pcm_drop(pcm));
    mic_packet(mic_end, 0);
    ALSA(snd_pcm_close(pcm));
    CHECK(ISC_read(8, words, sizeof(words)) == -5);
    printf("Gerda PCM: stock microphone startup, short replies, overrun and transport recovery matched\n");
}

static void check_packets(void)
{
    // Two data slots and end of stream, stereo 48 kHz S24_LE with 256 slots.
    static const uint32_t expected[][7] = {
        {0xa5c00000, 4096, 0, 0, 0x04020c00, 0x01000002, 0},
        {0xa5c01000, 4096, 0, 0, 0x04020c00, 0x01000002, 0},
        {0xffffeeee, 0, 0, 0, 0x04020c01, 0x01000002, 0},
    };
    uint32_t words[7];
    for (size_t i = 0; i < sizeof(expected) / sizeof(expected[0]); ++i) {
        CHECK(ISC_read(6, words, sizeof(words)) == sizeof(words));
        CHECK(!memcmp(words, expected[i], sizeof(words)));
    }
    CHECK(ISC_read(6, words, sizeof(words)) == -5);
}

static void check_samples(int fd, bool delay, bool file)
{
    frame_t expected[3], actual[2 * PERIOD];
    int ref = open("/audio24/expected", O_RDONLY);
    CHECK(ref >= 0 && read(ref, expected, sizeof(expected)) == sizeof(expected));
    CHECK(close(ref) == 0);
    // 0.1 and 0.2 ms round to five and ten samples at 48 kHz. The final
    // Gerda slot contains one frame followed by zero padding. The ALSA
    // file plugin emits only the requested frames.
    size_t count = file ? FRAMES : 2 * PERIOD;
    CHECK(read(fd, actual, sizeof(actual)) == (long)(count * sizeof(frame_t)));
    for (size_t i = 0; i < count; ++i) {
        for (unsigned int ch = 0; ch < 2; ++ch) {
            size_t shift = delay ? 5 * (1 + ch) : 0;
            int32_t want = i >= shift && i < FRAMES ? expected[(i - shift) % 3][ch] : 0;
            if (actual[i][ch] != want) {
                fprintf(stderr, "S24_LE frame %zu channel %u: expected %d, got %d\n",
                        i, ch, want, actual[i][ch]);
                _exit(1);
            }
        }
    }
}

int main(int argc, char **argv)
{
    CHECK(argc == 3 && (!strcmp(argv[2], "flat") || !strcmp(argv[2], "delay")));
    bool delay = !strcmp(argv[2], "delay");
    bool file = !strcmp(argv[1], "file");
    if (!file)
        CHECK(access("/dev/gerda-peer2", F_OK) == 0);
    if (!strcmp(argv[1], "configure")) {
        configure(delay);
        return 0;
    }
    CHECK(file || !strcmp(argv[1], "play"));
    const char *config = file ? "/audio24/file.conf" : "/audio24/alsa.conf";
    CHECK(getenv("ALSA_CONFIG_PATH") && !strcmp(getenv("ALSA_CONFIG_PATH"), config));
    check_settings(delay, file);
    frame_t frames[FRAMES];
    int input = open("/tmp/audio24.pcm", O_RDONLY);
    CHECK(input >= 0 && read(input, frames, 3 * sizeof(frame_t)) == 3 * sizeof(frame_t));
    CHECK(close(input) == 0);
    for (size_t i = 3; i < FRAMES; i++)
        memcpy(frames[i], frames[i % 3], sizeof(frame_t));
    play(frames, delay, file);
    if (!file)
        check_packets();
    int output = open(file ? "/tmp/audio24.raw" : "/dev/gerda-peer2", O_RDONLY);
    CHECK(output >= 0);
    check_samples(output, delay, file);
    CHECK(close(output) == 0);
    if (!file && delay)
        capture();
    printf("USB/local S24_LE %s: 513 stereo frames matched via %s\n",
           argv[2], file ? "ALSA file" : "DAP2, ALSA and Gerda (padding checked)");
    return 0;
}
