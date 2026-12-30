/*
 * test_arm_real_asound.c - Live ARMv7 integration test against Pioneer's REAL
 * stock glibc 2.19 + unversioned libasound.so.2.0.0 + libisc.so under qemu-arm.
 *
 * Intentionally linked with ZERO DT_NEEDED libasound.so.2 and ZERO DT_NEEDED
 * libisc.so — reproducing Pioneer's mediaplay (which dlopen()s GStreamer's
 * libgstalsa.so RTLD_LOCAL at runtime).
 */
#include "avh_audio_status.h"

typedef int (*fn_snd_pcm_open_t)(void **, const char *, int, int);
typedef int (*fn_set_params_t)(void *, int, int, unsigned int, unsigned int, int, unsigned int);
typedef long (*fn_writei_t)(void *, const void *, unsigned long);
typedef int (*fn_close_t)(void *);
typedef int (*fn_ISC_read_t)(int, void *, int);

int main(int argc, char **argv) {
    bool test_isc = (argc > 1 && strcmp(argv[1], "--isc") == 0);

    const char *lp = getenv("LD_PRELOAD");
    if (lp != NULL) {
        fprintf(stderr, "FAIL: constructor did not strip LD_PRELOAD (got '%s')\n", lp);
        return 1;
    }

    if (!test_isc) {
        /* Exact mediaplay scenario: dlopen Pioneer's real unversioned libasound.so.2 RTLD_LOCAL */
        void *h = dlopen("libasound.so.2", RTLD_LAZY | RTLD_LOCAL);
        if (!h) {
            fprintf(stderr, "FAIL: dlopen(libasound.so.2, RTLD_LOCAL) returned NULL\n");
            return 2;
        }
        /* Calling through global scope hits LD_PRELOAD'd libavh_dap.so first */
        fn_snd_pcm_open_t fn = (fn_snd_pcm_open_t)(uintptr_t)dlsym(RTLD_DEFAULT, "snd_pcm_open");
        fn_set_params_t configure = (fn_set_params_t)(uintptr_t)dlsym(RTLD_DEFAULT, "snd_pcm_set_params");
        fn_writei_t send = (fn_writei_t)(uintptr_t)dlsym(RTLD_DEFAULT, "snd_pcm_writei");
        fn_close_t finish = (fn_close_t)(uintptr_t)dlsym(RTLD_DEFAULT, "snd_pcm_close");
        if (!fn || !configure || !send || !finish || !getenv("ALSA_CONFIG_PATH") ||
            !getenv("AVH_AUDIO_STATUS_PATH") || !getenv("AVH_DAP_CFG_PATH")) {
            fprintf(stderr, "FAIL: missing PCM symbols or isolated ALSA null configuration\n");
            return 3;
        }
        /* Real ALSA plugin, synthetic frames, no hardware I/O. Use only the
         * stock 16-bit width for phone examples. Exercise S24_LE on USB. */
        const char *devices[] = {"hw:0,0", "hw:0,2", "hw:0,3", "hw:2,2"};
        uint8_t samples[513 * 8 + 1] = {0};
        samples[1] = 0x40;
        for (unsigned int i = 0; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
            avh_audio_ep_t ep[AVH_AUDIO_STATUS_ENDPOINTS];
            void *pcm = NULL;
            unsigned int rate = i == AVH_EP_BLUETOOTH ? 44100u : 48000u;
            int fmt = i == AVH_EP_USB ? 6 : 2;
            int rc = fn(&pcm, devices[i], 0, 0);
            if (rc == 0) rc = configure(pcm, fmt, 3, 2, rate, 1, 50000);
            if (rc != 0 || send(pcm, samples + 1, 513) != 513 ||
                !avh_audio_status_read_file(avh_audio_status_path(), NULL, NULL, NULL, ep) ||
                !ep[i].active || !ep[i].eligible || !ep[i].dsp_active ||
                ep[i].channels != 2 || ep[i].format != fmt || ep[i].rate != rate ||
                ep[i].pid != (uint32_t)getpid()) {
                fprintf(stderr, "FAIL: ARM ALSA null configure/write/status on %s (rc=%d)\n", devices[i], rc);
                return 4;
            }
            if (finish(pcm) != 0 ||
                !avh_audio_status_read_file(avh_audio_status_path(), NULL, NULL, NULL, ep) ||
                ep[i].active) {
                fprintf(stderr, "FAIL: ARM ALSA null close/status on %s\n", devices[i]);
                return 5;
            }
        }
        printf("  [PASS] ARMv7 Pioneer libasound RTLD_LOCAL, null PCM open/configure/write/status/close on all four endpoints\n");
        dlclose(h);
        return 0;
    } else {
        /* Real Pioneer libisc.so resolution via libavh_isc_bridge.so */
        void *h = dlopen("libisc.so", RTLD_LAZY | RTLD_LOCAL);
        if (!h) {
            fprintf(stderr, "FAIL: dlopen(libisc.so, RTLD_LOCAL) returned NULL\n");
            return 2;
        }
        fn_ISC_read_t fn = (fn_ISC_read_t)(uintptr_t)dlsym(RTLD_DEFAULT, "ISC_read");
        if (!fn) {
            fprintf(stderr, "FAIL: dlsym(RTLD_DEFAULT, ISC_read) returned NULL\n");
            return 3;
        }
        uint8_t buf[0x80];
        errno = 0;
        int rc = fn(1, buf, (int)sizeof(buf));
        int err = errno;
        if (rc == -1 && err == ENOSYS) {
            fprintf(stderr, "FAIL: libavh_isc_bridge.so returned ENOSYS (failed libisc.so fallback!)\n");
            return 4;
        }
        printf("  [PASS] ARMv7 real Pioneer libisc.so RTLD_LOCAL -> rc=%d errno=%d (!=ENOSYS), LD_PRELOAD=<unset>\n", rc, err);
        dlclose(h);
        return 0;
    }
}
