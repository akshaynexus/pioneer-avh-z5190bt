/*
 * test_wrap_target.c - Tiny target binary executed by avh_wrap tests on both
 * host x86_64 and ARMv7 qemu-arm to verify argv[0], argv[1..], envp, and LD_PRELOAD.
 */
#include "avh_dap_sys.h"

int main(int argc, char **argv) {
    const char *lp   = getenv("LD_PRELOAD");
    const char *keep = getenv("AVH_KEEP_ENV");
    printf("argc=%d\n", argc);
    for (int i = 0; i < argc; ++i) {
        printf("argv[%d]=%s\n", i, argv[i]);
    }
    printf("LD_PRELOAD=%s\n", lp ? lp : "<unset>");
    printf("AVH_KEEP_ENV=%s\n", keep ? keep : "<unset>");
    return 0;
}
