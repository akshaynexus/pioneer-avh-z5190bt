/*
 * avh_wrap.c - Ultra-tiny native ARMv7 hard-float same-basename execve wrapper.
 *
 * Build with:
 *   -DAVH_WRAP_TARGET=\"/usr/lib/avh/real/<name>\"
 *   -DAVH_WRAP_PRELOAD=\"/usr/lib/avh/<lib>.so\"
 *
 * Supports the following Pioneer stock binaries:
 *   airplayclient, aap_manager, bluetooth, mediaplay -> libavh_dap.so
 *   funcmng                                          -> libavh_isc_bridge.so
 *   AVModule_iAP (wired identity profile only)        -> libavh_accessory.so
 *
 * Properties:
 *   - Zero fork(): directly execve()'s AVH_WRAP_TARGET so /proc/<pid>/comm
 *     stays identical to the stock basename.
 *   - Preserves complete argv (including original argv[0]), working directory,
 *     inherited FDs, and all existing environment variables.
 *   - Prepends AVH_WRAP_PRELOAD and appends optional SPP for Bluetooth only.
 *     /tmp/avh-bypass disables both changes.
 */
#include "avh_dap_sys.h"

#ifndef AVH_WRAP_TARGET
#error "AVH_WRAP_TARGET must be defined (e.g. \"/usr/lib/avh/real/airplayclient\")"
#endif

#ifndef AVH_WRAP_PRELOAD
#error "AVH_WRAP_PRELOAD must be defined (e.g. \"/usr/lib/avh/libavh_dap.so\")"
#endif

#ifndef AVH_WRAP_BYPASS_PATH
#define AVH_WRAP_BYPASS_PATH "/tmp/avh-bypass"
#endif

int main(int argc, char **argv, char **envp) {
    (void)argc;

    /* Emergency bypass kill-switch: exec real binary with completely unmodified env. */
    if (access(AVH_WRAP_BYPASS_PATH, F_OK) == 0) {
        execve(AVH_WRAP_TARGET, argv, envp);
        _exit(127);
    }

    size_t env_count = 0u;
    size_t ld_idx = (size_t)-1;
    const char *old_preload = NULL;

    if (envp) {
        for (; envp[env_count] != NULL; ++env_count) {
            if (ld_idx == (size_t)-1 && strncmp(envp[env_count], "LD_PRELOAD=", 11u) == 0) {
                ld_idx = env_count;
                old_preload = envp[env_count] + 11u;
            }
        }
    }

    const char *prefix = "LD_PRELOAD=" AVH_WRAP_PRELOAD;
    const char *suffix = "";
    if (strcmp(AVH_WRAP_TARGET, "/usr/lib/avh/real/bluetooth") == 0 &&
        access("/usr/lib/avh/libavh_bt_spp.so", F_OK) == 0) {
        suffix = ":/usr/lib/avh/libavh_bt_spp.so";
    } else if (strcmp(AVH_WRAP_TARGET, "/usr/lib/avh/real/aap_manager") == 0 &&
               access("/usr/lib/avh/libavh_aap_bus.so", F_OK) == 0) {
        suffix = ":/usr/lib/avh/libavh_aap_bus.so";
    } else if (strcmp(AVH_WRAP_TARGET, "/usr/lib/avh/real/airplayclient") == 0 &&
               access("/usr/lib/avh/libavh_airplay_iface.so", F_OK) == 0) {
        suffix = ":/usr/lib/avh/libavh_airplay_iface.so";
    }
    size_t prefix_len = strlen(prefix);
    size_t suffix_len = strlen(suffix);
    size_t old_len = (old_preload && old_preload[0] != '\0') ? strlen(old_preload) : 0u;
    size_t ld_buf_size = prefix_len + (old_len > 0u ? (1u + old_len) : 0u) + suffix_len + 1u;

    char ld_stack[512];
    char *ld_entry = (ld_buf_size <= sizeof(ld_stack))
                         ? ld_stack
                         : (char *)malloc(ld_buf_size);
    if (!ld_entry) {
        execve(AVH_WRAP_TARGET, argv, envp);
        _exit(127);
    }

    memcpy(ld_entry, prefix, prefix_len);
    if (old_len > 0u) {
        ld_entry[prefix_len] = ':';
        memcpy(ld_entry + prefix_len + 1u, old_preload, old_len);
    }
    memcpy(ld_entry + ld_buf_size - suffix_len - 1u, suffix, suffix_len + 1u);

    size_t new_count = env_count + (ld_idx == (size_t)-1 ? 1u : 0u);
    char *env_stack[256];
    char **new_envp = (new_count + 1u <= 256u)
                          ? env_stack
                          : (char **)malloc((new_count + 1u) * sizeof(char *));
    if (!new_envp) {
        execve(AVH_WRAP_TARGET, argv, envp);
        _exit(127);
    }

    for (size_t i = 0u; i < env_count; ++i) {
        new_envp[i] = envp[i];
    }
    if (ld_idx != (size_t)-1) {
        new_envp[ld_idx] = ld_entry;
    } else {
        new_envp[env_count] = ld_entry;
    }
    new_envp[new_count] = NULL;

    execve(AVH_WRAP_TARGET, argv, new_envp);
    _exit(127);
}
