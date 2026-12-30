/*
 * avh_dap_ctl.c - Tiny CLI config writer & live ALSA status inspector (`avh-dap-ctl`).
 *
 * Atomically updates /run/avh-dap.bin (stereo PCM post-processing settings) and
 * reads /run/avh-audio-status.bin (live negotiated ALSA stream telemetry for
 * CarPlay, Android Auto, Bluetooth A2DP, and USB playback).
 */
#include "avh_audio_status.h"
#include "avh_dap_cfg.h"

#if !(defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT))
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#endif

static int parse_u8(const char *s, uint8_t *out) {
    if (!s || !s[0]) return -1;
    char *end = NULL;
    long v = strtol(s, &end, 10);
    if (!end || *end != '\0' || v < 0 || v > 255) return -1;
    *out = (uint8_t)v;
    return 0;
}

static int parse_profile(const char *s, uint8_t *out) {
    if (strcmp(s, "off") == 0)     { *out = AVH_DAP_PROFILE_OFF; return 0; }
    if (strcmp(s, "dynamic") == 0) { *out = AVH_DAP_PROFILE_DYNAMIC; return 0; }
    if (strcmp(s, "movie") == 0)   { *out = AVH_DAP_PROFILE_MOVIE; return 0; }
    if (strcmp(s, "music") == 0)   { *out = AVH_DAP_PROFILE_MUSIC; return 0; }
    if (strcmp(s, "voice") == 0)   { *out = AVH_DAP_PROFILE_VOICE; return 0; }
    if (strcmp(s, "custom") == 0)  { *out = AVH_DAP_PROFILE_CUSTOM; return 0; }
    return parse_u8(s, out);
}

static int parse_ieq(const char *s, uint8_t *out) {
    if (strcmp(s, "off") == 0)      { *out = AVH_DAP_IEQ_OFF; return 0; }
    if (strcmp(s, "balanced") == 0) { *out = AVH_DAP_IEQ_BALANCED; return 0; }
    if (strcmp(s, "warm") == 0)     { *out = AVH_DAP_IEQ_WARM; return 0; }
    if (strcmp(s, "open") == 0)     { *out = AVH_DAP_IEQ_OPEN; return 0; }
    if (strcmp(s, "focused") == 0)  { *out = AVH_DAP_IEQ_FOCUSED; return 0; }
    if (strcmp(s, "detailed") == 0) { *out = AVH_DAP_IEQ_DETAILED; return 0; }
    return parse_u8(s, out);
}

static int parse_dialogue(const char *s, uint8_t *out) {
    if (strcmp(s, "off") == 0)  { *out = 0u; return 0; }
    if (strcmp(s, "low") == 0)  { *out = 1u; return 0; }
    if (strcmp(s, "med") == 0)  { *out = 2u; return 0; }
    if (strcmp(s, "high") == 0) { *out = 3u; return 0; }
    return parse_u8(s, out);
}

static int parse_virt(const char *s, uint8_t *out) {
    if (strcmp(s, "off") == 0)    { *out = 0u; return 0; }
    if (strcmp(s, "subtle") == 0) { *out = 1u; return 0; }
    if (strcmp(s, "wide") == 0)   { *out = 2u; return 0; }
    return parse_u8(s, out);
}

static int parse_space(const char *s, uint8_t *out) {
    if (strcmp(s, "off") == 0)    { *out = AVH_DAP_SPACE_OFF; return 0; }
    if (strcmp(s, "studio") == 0) { *out = AVH_DAP_SPACE_STUDIO; return 0; }
    if (strcmp(s, "wide") == 0)   { *out = AVH_DAP_SPACE_WIDE_CABIN; return 0; }
    return parse_u8(s, out);
}

static bool load_existing(const char *path, avh_dap_cfg_t *out, uint32_t *out_gen) {
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return false;
    avh_dap_cfg_bin_t bin;
    long n = read(fd, &bin, sizeof(bin));
    close(fd);
    if (n != (long)sizeof(bin)) return false;
    if (!avh_dap_cfg_unpack(&bin, out)) return false;
    if (out_gen) *out_gen = bin.generation;
    return true;
}

static const char *const FILTERS[] = { "lr24", "bw24", "lr12", "bw12" };

static void print_cfg(const char *path, const avh_dap_cfg_t *c, uint32_t gen) {
    static const char *PROFILES[] = { "off", "dynamic", "movie", "music", "voice", "custom" };
    static const char *IEQS[]     = { "off", "balanced", "warm", "open", "focused", "detailed" };
    static const char *SPACES[]   = { "off", "studio", "wide" };
    printf("path=%s gen=%u enabled=%u profile=%u(%s) ieq=%u(%s) dialogue=%u "
           "bass=%u leveler=%u virtualizer=%u width=%u space=%u(%s) bypass=%u "
           "hp_hz=%u filter=%s delay_l=%u delay_r=%u\n",
           path, gen,
           c->enabled,
           c->profile, PROFILES[c->profile <= 5u ? c->profile : 0u],
           c->ieq, IEQS[c->ieq <= 5u ? c->ieq : 0u],
           c->dialogue,
           c->bass_enhancer,
           c->volume_leveler,
           c->virtualizer,
           c->stereo_width,
           c->space, SPACES[c->space <= 2u ? c->space : 0u],
           avh_dap_cfg_is_bypass(c) ? 1u : 0u,
           avh_dap_hp_hz(c->music_hp), c->music_hp ? FILTERS[c->music_filter] : "off",
           c->delay_l, c->delay_r);
}

static const char *fmt_name(uint8_t fmt) {
    if (fmt == 2u) return "S16_LE";
    if (fmt == 6u) return "S24_LE";
    if (fmt == 0xffu) return "none";
    return "other";
}

static int print_stream_status(const char *status_path) {
    static const char *EP_NAMES[AVH_AUDIO_STATUS_ENDPOINTS] = {
        "carplay(hw:0,0)", "android_auto(hw:0,2)", "bluetooth(hw:0,3)", "usb(hw:2,2)"
    };
    uint8_t max_ch = 0u, caps = 0u, atmos = 0u;
    avh_audio_ep_t eps[AVH_AUDIO_STATUS_ENDPOINTS];
    if (!avh_audio_status_read_file(status_path, &max_ch, &caps, &atmos, eps)) {
        printf("status_path=%s state=unavailable\n", status_path);
        return 1;
    }
    printf("status_path=%s platform_max_channels=%u pcm_formats=%s%s atmos_transport=%u\n",
           status_path, max_ch,
           (caps & AVH_AUDIO_CAP_S16_LE) ? "S16_LE" : "",
           (caps & AVH_AUDIO_CAP_S24_LE) ? ((caps & AVH_AUDIO_CAP_S16_LE) ? ",S24_LE" : "S24_LE") : "",
           atmos);
    for (uint32_t i = 0u; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
        printf("  %s active=%u rate=%u ch=%u fmt=%s(%u) bits=%u eligible=%u dsp=%u pid=%u\n",
               EP_NAMES[i],
               eps[i].active, eps[i].rate, eps[i].channels,
               fmt_name(eps[i].format), eps[i].format, eps[i].bits,
               eps[i].eligible, eps[i].dsp_active, eps[i].pid);
    }
    return 0;
}

static void usage(const char *argv0) {
    fprintf(stderr,
            "Usage: %s [options]\n"
            "  --path <file>         Config path (default: $AVH_DAP_CFG_PATH or /run/avh-dap.bin)\n"
            "  --status-path <file>  Stream status path (default: $AVH_AUDIO_STATUS_PATH or /run/avh-audio-status.bin)\n"
            "  --show                Print current stereo DSP config and exit\n"
            "  --status              Print live negotiated ALSA stream telemetry and exit\n"
            "  --preset <name|0..5>  Load profile preset (off|dynamic|movie|music|voice|custom)\n"
            "  --enable <0|1>        Enable/disable stereo PCM post-processing\n"
            "  --profile <name|0..5> Set profile without overwriting other fields\n"
            "  --ieq <name|0..5>     off|balanced|warm|open|focused|detailed\n"
            "  --dialogue <0..3>     off|low|med|high\n"
            "  --bass <0|1>          Dynamic Bass Enhancer (default 0)\n"
            "  --leveler <0|1>       Volume Leveler\n"
            "  --virtualizer <0..2>  off|subtle|wide\n"
            "  --width <50..150>     Stereo width percentage (default 100)\n"
            "  --space <0..2>        off|studio|wide\n"
            "  --hp-hz <Hz>          0 (off), 25, 32, 35, 40, 50, 63, 80, 100, 125\n"
            "  --filter <curve>      lr24|bw24|lr12|bw12 with high-pass enabled\n"
            "  --delay-l <0..80>     Left delay in tenths of a millisecond\n"
            "  --delay-r <0..80>     Right delay in tenths of a millisecond\n",
            argv0);
}

int main(int argc, char **argv) {
    const char *path = avh_dap_cfg_path();
    const char *status_path = avh_audio_status_path();
    bool show_only = false;
    bool show_status = false;
    bool has_updates = false;

    /* First scan for --path / --status-path so we load existing state from the right file. */
    for (int i = 1; i + 1 < argc; ++i) {
        if (strcmp(argv[i], "--path") == 0) {
            path = argv[++i];
        } else if (strcmp(argv[i], "--status-path") == 0) {
            status_path = argv[++i];
        }
    }

    avh_dap_cfg_t cfg = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
    uint32_t gen = 0u;
    (void)load_existing(path, &cfg, &gen);

    for (int i = 1; i < argc; ++i) {
        const char *arg = argv[i];
        if (strcmp(arg, "--help") == 0 || strcmp(arg, "-h") == 0) {
            usage(argv[0]);
            return 0;
        } else if (strcmp(arg, "--path") == 0 && i + 1 < argc) {
            path = argv[++i];
        } else if (strcmp(arg, "--status-path") == 0 && i + 1 < argc) {
            status_path = argv[++i];
        } else if (strcmp(arg, "--show") == 0) {
            show_only = true;
        } else if (strcmp(arg, "--status") == 0) {
            show_status = true;
        } else if (strcmp(arg, "--off") == 0) {
            cfg = avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
            has_updates = true;
        } else if (strcmp(arg, "--on") == 0) {
            cfg.enabled = 1u;
            if (cfg.profile == AVH_DAP_PROFILE_OFF) cfg.profile = AVH_DAP_PROFILE_DYNAMIC;
            has_updates = true;
        } else if (strcmp(arg, "--preset") == 0 && i + 1 < argc) {
            uint8_t p = 0u;
            if (parse_profile(argv[++i], &p) != 0) {
                fprintf(stderr, "Invalid --preset value\n");
                return 2;
            }
            cfg = avh_dap_cfg_for_profile(p);
            has_updates = true;
        } else if (strcmp(arg, "--enable") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_u8(argv[++i], &v) != 0) return 2;
            cfg.enabled = v ? 1u : 0u;
            has_updates = true;
        } else if (strcmp(arg, "--profile") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_profile(argv[++i], &v) != 0) return 2;
            cfg.profile = v;
            has_updates = true;
        } else if (strcmp(arg, "--ieq") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_ieq(argv[++i], &v) != 0) return 2;
            cfg.ieq = v;
            has_updates = true;
        } else if (strcmp(arg, "--dialogue") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_dialogue(argv[++i], &v) != 0) return 2;
            cfg.dialogue = v;
            has_updates = true;
        } else if (strcmp(arg, "--bass") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_u8(argv[++i], &v) != 0) return 2;
            cfg.bass_enhancer = v ? 1u : 0u;
            has_updates = true;
        } else if (strcmp(arg, "--leveler") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_u8(argv[++i], &v) != 0) return 2;
            cfg.volume_leveler = v ? 1u : 0u;
            has_updates = true;
        } else if (strcmp(arg, "--virtualizer") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_virt(argv[++i], &v) != 0) return 2;
            cfg.virtualizer = v;
            has_updates = true;
        } else if (strcmp(arg, "--width") == 0 && i + 1 < argc) {
            uint8_t v = 100u;
            if (parse_u8(argv[++i], &v) != 0) return 2;
            cfg.stereo_width = v;
            has_updates = true;
        } else if (strcmp(arg, "--space") == 0 && i + 1 < argc) {
            uint8_t v = 0u;
            if (parse_space(argv[++i], &v) != 0) return 2;
            cfg.space = v;
            has_updates = true;
        } else if (strcmp(arg, "--hp-hz") == 0 && i + 1 < argc) {
            uint8_t hz;
            if (parse_u8(argv[++i], &hz) != 0) return 2;
            uint8_t index = 0;
            while (index < 10 && avh_dap_hp_hz(index) != hz) ++index;
            if (index == 10) return 2;
            cfg.music_hp = index;
            if (!index) cfg.music_filter = 0;
            has_updates = true;
        } else if (strcmp(arg, "--filter") == 0 && i + 1 < argc) {
            const char *filter = argv[++i];
            uint8_t index = 0;
            while (index < 4 && strcmp(filter, FILTERS[index]) != 0) ++index;
            if (index == 4) return 2;
            cfg.music_filter = index;
            has_updates = true;
        } else if ((strcmp(arg, "--delay-l") == 0 || strcmp(arg, "--delay-r") == 0) && i + 1 < argc) {
            uint8_t v;
            if (parse_u8(argv[++i], &v) != 0 || v > 80) return 2;
            if (strcmp(arg, "--delay-l") == 0) cfg.delay_l = v;
            else cfg.delay_r = v;
            has_updates = true;
        } else {
            fprintf(stderr, "Unknown or incomplete argument: %s\n", arg);
            usage(argv[0]);
            return 2;
        }
    }

    if ((show_only || show_status) && !has_updates) {
        int rc = 0;
        if (show_only) {
            print_cfg(path, &cfg, gen);
        }
        if (show_status) {
            rc = print_stream_status(status_path);
        }
        return rc;
    }

    if (!has_updates) {
        usage(argv[0]);
        return 2;
    }

    if (!avh_dap_music_valid(&cfg)) return 2;
    avh_dap_cfg_clamp(&cfg);
    if (avh_dap_cfg_write_file(path, &cfg) != 0) {
        fprintf(stderr, "Failed to write %s\n", path);
        return 1;
    }

    (void)load_existing(path, &cfg, &gen);
    print_cfg(path, &cfg, gen);
    if (show_status) {
        return print_stream_status(status_path);
    }
    return 0;
}
