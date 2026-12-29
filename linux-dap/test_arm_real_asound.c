/*
 * test_arm_real_asound.c - Live ARMv7 integration test against Pioneer's REAL
 * stock glibc 2.19 + unversioned libasound.so.2.0.0 + libisc.so under qemu-arm.
 *
 * Intentionally linked with ZERO DT_NEEDED libasound.so.2 and ZERO DT_NEEDED
 * libisc.so — reproducing Pioneer's mediaplay (which dlopen()s GStreamer's
 * libgstalsa.so RTLD_LOCAL at runtime).
 */
#include "avh_dap_sys.h"

typedef int (*fn_snd_pcm_open_t)(void **, const char *, int, int);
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
        if (!fn) {
            fprintf(stderr, "FAIL: dlsym(RTLD_DEFAULT, snd_pcm_open) returned NULL\n");
            return 3;
        }
        void *pcm = NULL;
        int rc = fn(&pcm, "hw:0,0", 0, 0);
        /* -ENOSYS (-38) would mean libavh_dap.so failed to resolve real libasound.so.2! */
        if (rc == -ENOSYS) {
            fprintf(stderr, "FAIL: libavh_dap.so returned -ENOSYS (failed RTLD_LOCAL fallback!)\n");
            return 4;
        }
        printf("  [PASS] ARMv7 real Pioneer libasound.so.2.0.0 RTLD_LOCAL (mediaplay) -> rc=%d (!=-ENOSYS), LD_PRELOAD=<unset>\n", rc);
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
