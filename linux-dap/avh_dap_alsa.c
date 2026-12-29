/*
 * avh_dap_alsa.c - Thread-safe LD_PRELOAD ALSA PCM interceptor (libavh_dap.so).
 *
 * Zero libasound link dependency. Matches Pioneer AVH-Z5190BT stock Linux ABI:
 *   - Stock libasound.so.2.0.0 exports UNVERSIONED symbols (VER_NDX_GLOBAL):
 *     resolves real ALSA symbols with plain dlsym(RTLD_NEXT, name) FIRST
 *     (rejecting NULL / self_ptr).
 *   - For apps without direct DT_NEEDED libasound.so.2 (e.g. mediaplay, which
 *     dlopen()s GStreamer's libgstalsa.so RTLD_LOCAL at runtime), falls back to
 *     dlopen("libasound.so.2", RTLD_LAZY | RTLD_NOLOAD) -> RTLD_LAZY | RTLD_LOCAL
 *     and dlsym(asound_handle, name).
 *   - Only uses dlvsym as a last-resort fallback on non-ARM hosts.
 *   - Constructor strips libavh_dap.so from LD_PRELOAD so system()/popen()
 *     children never inherit this library.
 *   - Verifies effective access/format/channels/rate in snd_pcm_hw_params().
 *   - Never advances DSP state past frames actually accepted by real snd_pcm_writei().
 *
 * Strict music-endpoint allowlist:
 *   ONLY activates DSP on playback RW_INTERLEAVED S16_LE stereo (>= 32 kHz)
 *   streams matching hw:0,0 (CarPlay/main), hw:0,2 (Android Auto),
 *   hw:0,3 (BT A2DP), hw:2,2 (USB) (or plughw:* equivalents, or AVH_DAP_FORCE_ALL=1).
 *   Telephony (hw:0,1), guidance (hw:1,2), capture (hw:3,0), non-stereo, low-rate,
 *   and bypass mode are 100% bit-exact zero-copy pass-through.
 */
#include "avh_dap_dsp.h"

/* Opaque ALSA ABI types & constants (zero <alsa/asoundlib.h> dependency). */
typedef struct _snd_pcm           snd_pcm_t;
typedef struct _snd_pcm_hw_params snd_pcm_hw_params_t;
typedef long                      snd_pcm_sframes_t;
typedef unsigned long             snd_pcm_uframes_t;
typedef int                       snd_pcm_stream_t;
typedef int                       snd_pcm_format_t;
typedef int                       snd_pcm_access_t;

#define AVH_SND_PCM_STREAM_PLAYBACK       0
#define AVH_SND_PCM_FORMAT_S16_LE         2
#define AVH_SND_PCM_ACCESS_RW_INTERLEAVED 3
#define AVH_MAX_SLOTS                     16u
#define AVH_ERR_ENOSYS                    (-38)

/* Function pointer typedefs for real libasound symbols. */
typedef int (*fn_snd_pcm_open_t)(snd_pcm_t **, const char *, snd_pcm_stream_t, int);
typedef int (*fn_snd_pcm_close_t)(snd_pcm_t *);
typedef int (*fn_snd_pcm_set_params_t)(snd_pcm_t *, snd_pcm_format_t, snd_pcm_access_t,
                                       unsigned int, unsigned int, int, unsigned int);
typedef int (*fn_snd_pcm_hw_params_set_access_t)(snd_pcm_t *, snd_pcm_hw_params_t *,
                                                 snd_pcm_access_t);
typedef int (*fn_snd_pcm_hw_params_set_format_t)(snd_pcm_t *, snd_pcm_hw_params_t *,
                                                 snd_pcm_format_t);
typedef int (*fn_snd_pcm_hw_params_set_channels_t)(snd_pcm_t *, snd_pcm_hw_params_t *,
                                                   unsigned int);
typedef int (*fn_snd_pcm_hw_params_set_rate_t)(snd_pcm_t *, snd_pcm_hw_params_t *,
                                               unsigned int, int);
typedef int (*fn_snd_pcm_hw_params_set_rate_near_t)(snd_pcm_t *, snd_pcm_hw_params_t *,
                                                    unsigned int *, int *);
typedef int (*fn_snd_pcm_hw_params_get_access_t)(const snd_pcm_hw_params_t *, snd_pcm_access_t *);
typedef int (*fn_snd_pcm_hw_params_get_format_t)(const snd_pcm_hw_params_t *, snd_pcm_format_t *);
typedef int (*fn_snd_pcm_hw_params_get_channels_t)(const snd_pcm_hw_params_t *, unsigned int *);
typedef int (*fn_snd_pcm_hw_params_get_rate_t)(const snd_pcm_hw_params_t *, unsigned int *, int *);
typedef int (*fn_snd_pcm_hw_params_t)(snd_pcm_t *, snd_pcm_hw_params_t *);
typedef snd_pcm_sframes_t (*fn_snd_pcm_writei_t)(snd_pcm_t *, const void *, snd_pcm_uframes_t);

/* Forward declarations of our own interposed symbols (for self_ptr checks). */
AVH_EXPORT int snd_pcm_open(snd_pcm_t **pcm, const char *name, snd_pcm_stream_t stream, int mode);
AVH_EXPORT int snd_pcm_close(snd_pcm_t *pcm);
AVH_EXPORT int snd_pcm_set_params(snd_pcm_t *pcm, snd_pcm_format_t format, snd_pcm_access_t access,
                                  unsigned int channels, unsigned int rate, int soft_resample,
                                  unsigned int latency);
AVH_EXPORT int snd_pcm_hw_params_set_access(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                            snd_pcm_access_t val);
AVH_EXPORT int snd_pcm_hw_params_set_format(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                            snd_pcm_format_t val);
AVH_EXPORT int snd_pcm_hw_params_set_channels(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                              unsigned int val);
AVH_EXPORT int snd_pcm_hw_params_set_rate(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                          unsigned int val, int dir);
AVH_EXPORT int snd_pcm_hw_params_set_rate_near(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                               unsigned int *val, int *dir);
AVH_EXPORT int snd_pcm_hw_params(snd_pcm_t *pcm, snd_pcm_hw_params_t *params);
AVH_EXPORT snd_pcm_sframes_t snd_pcm_writei(snd_pcm_t *pcm, const void *buffer,
                                            snd_pcm_uframes_t size);

typedef struct avh_alsa_syms {
    _Atomic uint32_t                      resolved;
    void                                 *asound_handle;
    fn_snd_pcm_open_t                     open;
    fn_snd_pcm_close_t                    close;
    fn_snd_pcm_set_params_t               set_params;
    fn_snd_pcm_hw_params_set_access_t     hw_set_access;
    fn_snd_pcm_hw_params_set_format_t     hw_set_format;
    fn_snd_pcm_hw_params_set_channels_t   hw_set_channels;
    fn_snd_pcm_hw_params_set_rate_t       hw_set_rate;
    fn_snd_pcm_hw_params_set_rate_near_t  hw_set_rate_near;
    fn_snd_pcm_hw_params_get_access_t     hw_get_access;
    fn_snd_pcm_hw_params_get_format_t     hw_get_format;
    fn_snd_pcm_hw_params_get_channels_t   hw_get_channels;
    fn_snd_pcm_hw_params_get_rate_t       hw_get_rate;
    fn_snd_pcm_hw_params_t                hw_params;
    fn_snd_pcm_writei_t                   writei;
} avh_alsa_syms_t;

typedef struct avh_pcm_slot {
    _Atomic(snd_pcm_t *) pcm;
    _Atomic uint32_t     eligible;
    snd_pcm_access_t     access;
    snd_pcm_format_t     format;
    unsigned int         channels;
    unsigned int         rate;
    uint32_t             cfg_gen;
    avh_dap_dsp_t        dsp;
    avh_dap_dsp_ckpt_t   ckpt;
    int16_t              scratch[AVH_DAP_CHUNK_FRAMES * 2u];
} avh_pcm_slot_t;

static avh_spinlock_t       g_lock = 0u;
static avh_alsa_syms_t      g_syms;
static avh_dap_cfg_reader_t g_cfg_reader;
static avh_pcm_slot_t       g_slots[AVH_MAX_SLOTS];
static uint32_t             g_open_slots = 0u;

/*
 * Strip libavh_dap.so from LD_PRELOAD at library load time so child processes
 * spawned via system()/popen()/fork+exec by bluetooth, airplayclient, or
 * mediaplay never inherit this ALSA interceptor.
 */
__attribute__((constructor))
static void avh_dap_alsa_ctor(void) {
    avh_strip_ld_preload("libavh_dap.so");
}

static void *resolve_sym_from(void *handle, const char *name, const void *self_ptr) {
    /* 1. Plain unversioned dlsym FIRST (matches Pioneer's unversioned libasound.so.2.0.0
     *    and desktop glibc default symbol version). */
    void *p = dlsym(handle, name);
    if (p != NULL && p != self_ptr) {
        return p;
    }

#if !defined(__arm__)
    /* 2. Host non-ARM fallback for explicitly versioned desktop libasound.so.2 if needed. */
    p = dlvsym(handle, name, "ALSA_0.9.0rc4");
    if (p != NULL && p != self_ptr) {
        return p;
    }
    p = dlvsym(handle, name, "ALSA_0.9");
    if (p != NULL && p != self_ptr) {
        return p;
    }
#endif
    return NULL;
}

static void ensure_syms(void) {
    if (AVH_LIKELY(atomic_load_explicit(&g_syms.resolved, memory_order_acquire) != 0u)) {
        return;
    }
    avh_spin_lock(&g_lock);
    if (atomic_load_explicit(&g_syms.resolved, memory_order_relaxed) == 0u) {
        /*
         * Probe RTLD_NEXT first for snd_pcm_open. If it succeeds, ALL ALSA
         * symbols come from the same RTLD_NEXT library (normal DT_NEEDED
         * libasound.so.2 or test libmock_asound.so).
         *
         * If RTLD_NEXT returns NULL or self_ptr (e.g. mediaplay, which has no
         * direct DT_NEEDED libasound.so.2 and dlopen()s libgstalsa.so RTLD_LOCAL),
         * fall back to dlopen("libasound.so.2", RTLD_LAZY | RTLD_NOLOAD) and
         * then RTLD_LAZY | RTLD_LOCAL.
         */
        void *src = RTLD_NEXT;
        void *open_fn = resolve_sym_from(RTLD_NEXT, "snd_pcm_open",
                                         (const void *)(uintptr_t)&snd_pcm_open);
        if (!open_fn) {
            if (!g_syms.asound_handle) {
                g_syms.asound_handle = dlopen("libasound.so.2", RTLD_LAZY | RTLD_NOLOAD);
                if (!g_syms.asound_handle) {
                    g_syms.asound_handle = dlopen("libasound.so.2", RTLD_LAZY | RTLD_LOCAL);
                }
            }
            if (g_syms.asound_handle) {
                src = g_syms.asound_handle;
                open_fn = resolve_sym_from(src, "snd_pcm_open",
                                           (const void *)(uintptr_t)&snd_pcm_open);
            }
        }

        if (open_fn) {
            g_syms.open             = (fn_snd_pcm_open_t)(uintptr_t)open_fn;
            g_syms.close            = (fn_snd_pcm_close_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_close", (const void *)(uintptr_t)&snd_pcm_close);
            g_syms.set_params       = (fn_snd_pcm_set_params_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_set_params", (const void *)(uintptr_t)&snd_pcm_set_params);
            g_syms.hw_set_access    = (fn_snd_pcm_hw_params_set_access_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_set_access",
                (const void *)(uintptr_t)&snd_pcm_hw_params_set_access);
            g_syms.hw_set_format    = (fn_snd_pcm_hw_params_set_format_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_set_format",
                (const void *)(uintptr_t)&snd_pcm_hw_params_set_format);
            g_syms.hw_set_channels  = (fn_snd_pcm_hw_params_set_channels_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_set_channels",
                (const void *)(uintptr_t)&snd_pcm_hw_params_set_channels);
            g_syms.hw_set_rate      = (fn_snd_pcm_hw_params_set_rate_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_set_rate",
                (const void *)(uintptr_t)&snd_pcm_hw_params_set_rate);
            g_syms.hw_set_rate_near = (fn_snd_pcm_hw_params_set_rate_near_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_set_rate_near",
                (const void *)(uintptr_t)&snd_pcm_hw_params_set_rate_near);
            g_syms.hw_get_access    = (fn_snd_pcm_hw_params_get_access_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_get_access", NULL);
            g_syms.hw_get_format    = (fn_snd_pcm_hw_params_get_format_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_get_format", NULL);
            g_syms.hw_get_channels  = (fn_snd_pcm_hw_params_get_channels_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_get_channels", NULL);
            g_syms.hw_get_rate      = (fn_snd_pcm_hw_params_get_rate_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params_get_rate", NULL);
            g_syms.hw_params        = (fn_snd_pcm_hw_params_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_hw_params", (const void *)(uintptr_t)&snd_pcm_hw_params);
            g_syms.writei           = (fn_snd_pcm_writei_t)(uintptr_t)resolve_sym_from(
                src, "snd_pcm_writei", (const void *)(uintptr_t)&snd_pcm_writei);
            atomic_store_explicit(&g_syms.resolved, 1u, memory_order_release);
        }
    }
    avh_spin_unlock(&g_lock);
}

static bool match_hw_pair(const char *s, const char *pair) {
    size_t len = strlen(pair);
    if (strncmp(s, pair, len) != 0) return false;
    char end = s[len];
    return end == '\0' || end == ',';
}

/* Strict Pioneer AVH-Z5190BT music-endpoint allowlist. */
static bool avh_dap_device_allowed(const char *name) {
    const char *force = getenv("AVH_DAP_FORCE_ALL");
    if (force && force[0] == '1' && force[1] == '\0') {
        return true;
    }
    if (!name) return false;

    const char *p = name;
    if (strncmp(p, "plughw:", 7u) == 0) {
        p += 7u;
    } else if (strncmp(p, "hw:", 3u) == 0) {
        p += 3u;
    } else {
        return false;
    }

    return match_hw_pair(p, "0,0") || /* CarPlay / main stereo music */
           match_hw_pair(p, "0,2") || /* Android Auto media */
           match_hw_pair(p, "0,3") || /* Bluetooth A2DP */
           match_hw_pair(p, "2,2");   /* USB / local media */
}

/* Lock-free PCM handle lookup for snd_pcm_writei hot path. */
static inline avh_pcm_slot_t *find_slot_lockfree(snd_pcm_t *pcm) {
    if (AVH_UNLIKELY(!pcm)) return NULL;
    for (uint32_t i = 0u; i < AVH_MAX_SLOTS; ++i) {
        if (atomic_load_explicit(&g_slots[i].pcm, memory_order_acquire) == pcm) {
            return &g_slots[i];
        }
    }
    return NULL;
}

/* Must be called with g_lock held. */
static avh_pcm_slot_t *find_slot_locked(snd_pcm_t *pcm) {
    if (!pcm) return NULL;
    for (uint32_t i = 0u; i < AVH_MAX_SLOTS; ++i) {
        if (atomic_load_explicit(&g_slots[i].pcm, memory_order_relaxed) == pcm) {
            return &g_slots[i];
        }
    }
    return NULL;
}

/* Must be called with g_lock held. */
static void slot_activate_if_ready_locked(avh_pcm_slot_t *s) {
    if (s->access == AVH_SND_PCM_ACCESS_RW_INTERLEAVED &&
        s->format == AVH_SND_PCM_FORMAT_S16_LE &&
        s->channels == 2u &&
        s->rate >= AVH_DAP_MIN_RATE &&
        s->rate <= AVH_DAP_MAX_RATE) {
        avh_dap_cfg_t cfg = g_cfg_reader.cached;
        uint32_t gen = atomic_load_explicit(&g_cfg_reader.last_gen, memory_order_acquire);
        const avh_dap_cfg_bin_t *m = atomic_load_explicit(&g_cfg_reader.mapped, memory_order_acquire);
        if (m != NULL) {
            avh_dap_cfg_t snap;
            uint32_t rgen = 0u;
            if (avh_dap_cfg_read_mapped(m, &snap, &rgen)) {
                cfg = snap;
                gen = rgen;
            }
        }
        if (avh_dap_dsp_init(&s->dsp, s->rate, &cfg)) {
            s->cfg_gen = gen;
            atomic_store_explicit(&s->eligible, 1u, memory_order_release);
            return;
        }
    }
    atomic_store_explicit(&s->eligible, 0u, memory_order_release);
}

AVH_EXPORT int snd_pcm_open(snd_pcm_t **pcm, const char *name,
                            snd_pcm_stream_t stream, int mode) {
    ensure_syms();
    if (!g_syms.open) return AVH_ERR_ENOSYS;

    int rc = g_syms.open(pcm, name, stream, mode);
    if (rc == 0 && pcm && *pcm &&
        stream == AVH_SND_PCM_STREAM_PLAYBACK &&
        avh_dap_device_allowed(name)) {
        avh_spin_lock(&g_lock);
        avh_dap_cfg_reader_refresh_open(&g_cfg_reader, g_open_slots == 0u);
        avh_pcm_slot_t *slot = find_slot_locked(*pcm);
        if (!slot) {
            for (uint32_t i = 0u; i < AVH_MAX_SLOTS; ++i) {
                if (atomic_load_explicit(&g_slots[i].pcm, memory_order_relaxed) == NULL) {
                    slot = &g_slots[i];
                    g_open_slots++;
                    break;
                }
            }
        }
        if (slot) {
            atomic_store_explicit(&slot->eligible, 0u, memory_order_relaxed);
            slot->access   = AVH_SND_PCM_ACCESS_RW_INTERLEAVED;
            slot->format   = -1;
            slot->channels = 0u;
            slot->rate     = 0u;
            slot->cfg_gen  = 0u;
            atomic_store_explicit(&slot->pcm, *pcm, memory_order_release);
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_set_params(snd_pcm_t *pcm,
                                  snd_pcm_format_t format,
                                  snd_pcm_access_t access,
                                  unsigned int channels,
                                  unsigned int rate,
                                  int soft_resample,
                                  unsigned int latency) {
    ensure_syms();
    if (!g_syms.set_params) return AVH_ERR_ENOSYS;

    int rc = g_syms.set_params(pcm, format, access, channels, rate, soft_resample, latency);
    if (rc == 0 && pcm) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            slot->access   = access;
            slot->format   = format;
            slot->channels = channels;
            slot->rate     = rate;
            slot_activate_if_ready_locked(slot);
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_hw_params_set_access(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                            snd_pcm_access_t val) {
    ensure_syms();
    if (!g_syms.hw_set_access) return AVH_ERR_ENOSYS;

    int rc = g_syms.hw_set_access(pcm, params, val);
    if (rc == 0 && pcm) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            slot->access = val;
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_hw_params_set_format(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                            snd_pcm_format_t val) {
    ensure_syms();
    if (!g_syms.hw_set_format) return AVH_ERR_ENOSYS;

    int rc = g_syms.hw_set_format(pcm, params, val);
    if (rc == 0 && pcm) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            slot->format = val;
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_hw_params_set_channels(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                              unsigned int val) {
    ensure_syms();
    if (!g_syms.hw_set_channels) return AVH_ERR_ENOSYS;

    int rc = g_syms.hw_set_channels(pcm, params, val);
    if (rc == 0 && pcm) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            slot->channels = val;
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_hw_params_set_rate(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                          unsigned int val, int dir) {
    ensure_syms();
    if (!g_syms.hw_set_rate) return AVH_ERR_ENOSYS;

    int rc = g_syms.hw_set_rate(pcm, params, val, dir);
    if (rc == 0 && pcm) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            slot->rate = val;
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_hw_params_set_rate_near(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                               unsigned int *val, int *dir) {
    ensure_syms();
    if (!g_syms.hw_set_rate_near) return AVH_ERR_ENOSYS;

    int rc = g_syms.hw_set_rate_near(pcm, params, val, dir);
    if (rc == 0 && pcm && val) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            slot->rate = *val;
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT int snd_pcm_hw_params(snd_pcm_t *pcm, snd_pcm_hw_params_t *params) {
    ensure_syms();
    if (!g_syms.hw_params) return AVH_ERR_ENOSYS;

    int rc = g_syms.hw_params(pcm, params);
    if (rc == 0 && pcm) {
        /*
         * Query the effective finalized ALSA hw_params (handles apps like
         * GStreamer alsasink that use set_format_mask / set_channels_near /
         * set_rate_minmax instead of single-value setters).
         */
        snd_pcm_access_t eff_access = 0;
        snd_pcm_format_t eff_format = 0;
        unsigned int     eff_channels = 0u;
        unsigned int     eff_rate = 0u;
        int              eff_dir = 0;
        bool has_access   = (params != NULL && g_syms.hw_get_access   != NULL &&
                             g_syms.hw_get_access(params, &eff_access) == 0);
        bool has_format   = (params != NULL && g_syms.hw_get_format   != NULL &&
                             g_syms.hw_get_format(params, &eff_format) == 0);
        bool has_channels = (params != NULL && g_syms.hw_get_channels != NULL &&
                             g_syms.hw_get_channels(params, &eff_channels) == 0);
        bool has_rate     = (params != NULL && g_syms.hw_get_rate     != NULL &&
                             g_syms.hw_get_rate(params, &eff_rate, &eff_dir) == 0);

        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            if (has_access)   slot->access   = eff_access;
            if (has_format)   slot->format   = eff_format;
            if (has_channels) slot->channels = eff_channels;
            if (has_rate)     slot->rate     = eff_rate;
            slot_activate_if_ready_locked(slot);
        }
        avh_spin_unlock(&g_lock);
    }
    return rc;
}

AVH_EXPORT snd_pcm_sframes_t snd_pcm_writei(snd_pcm_t *pcm, const void *buffer,
                                            snd_pcm_uframes_t size) {
    ensure_syms();
    if (AVH_UNLIKELY(!g_syms.writei)) return AVH_ERR_ENOSYS;
    if (AVH_UNLIKELY(!buffer || size == 0u)) {
        return g_syms.writei(pcm, buffer, size);
    }

    avh_pcm_slot_t *slot = find_slot_lockfree(pcm);
    if (AVH_UNLIKELY(!slot || atomic_load_explicit(&slot->eligible, memory_order_acquire) == 0u)) {
        /* 100% bit-exact zero-copy pass-through for non-music / non-S16_LE / mono / <32kHz */
        return g_syms.writei(pcm, buffer, size);
    }

    /* 2-instruction lock-free generation check when mmap'd (ZERO syscalls in hot loop!). */
    avh_dap_cfg_t new_cfg;
    if (AVH_UNLIKELY(avh_dap_cfg_reader_poll_fast(&g_cfg_reader, &g_lock,
                                                  &slot->cfg_gen, &new_cfg))) {
        avh_dap_dsp_set_config(&slot->dsp, &new_cfg);
    }

    if (avh_dap_dsp_is_bypass(&slot->dsp)) {
        /* 100% bit-exact zero-copy pass-through when bypassed and not fading out. */
        return g_syms.writei(pcm, buffer, size);
    }

    /*
     * Process in fixed 512-frame (2 KiB) per-stream scratch chunks:
     *   - Caller's const input buffer is NEVER mutated.
     *   - Zero heap allocations.
     *   - Checkpoints DSP state before each chunk and rolls back (or re-advances
     *     by exact `r` frames) on ALSA errors (-EPIPE/-ESTRPIPE/-EAGAIN) or
     *     partial writes so DSP state NEVER advances past accepted frames!
     */
    const int16_t *src = (const int16_t *)buffer;
    snd_pcm_uframes_t remaining = size;
    snd_pcm_uframes_t written = 0u;

    while (remaining > 0u) {
        snd_pcm_uframes_t chunk = (remaining > AVH_DAP_CHUNK_FRAMES)
                                      ? AVH_DAP_CHUNK_FRAMES
                                      : remaining;
        avh_dap_dsp_save_ckpt(&slot->dsp, &slot->ckpt, (size_t)chunk);
        avh_dap_dsp_process_s16(&slot->dsp, src, slot->scratch, (size_t)chunk);

        snd_pcm_sframes_t r = g_syms.writei(pcm, slot->scratch, chunk);
        if (AVH_UNLIKELY(r < 0)) {
            avh_dap_dsp_restore_ckpt(&slot->dsp, &slot->ckpt);
            return (written > 0u) ? (snd_pcm_sframes_t)written : r;
        }
        if (AVH_UNLIKELY((snd_pcm_uframes_t)r < chunk)) {
            avh_dap_dsp_restore_ckpt(&slot->dsp, &slot->ckpt);
            if (r > 0) {
                avh_dap_dsp_process_s16(&slot->dsp, src, slot->scratch, (size_t)r);
                written += (snd_pcm_uframes_t)r;
            }
            break;
        }
        written += (snd_pcm_uframes_t)r;
        src += (size_t)r * 2u;
        remaining -= (snd_pcm_uframes_t)r;
    }
    return (snd_pcm_sframes_t)written;
}

AVH_EXPORT int snd_pcm_close(snd_pcm_t *pcm) {
    ensure_syms();
    if (!g_syms.close) return AVH_ERR_ENOSYS;

    if (pcm) {
        avh_spin_lock(&g_lock);
        avh_pcm_slot_t *slot = find_slot_locked(pcm);
        if (slot) {
            atomic_store_explicit(&slot->eligible, 0u, memory_order_release);
            atomic_store_explicit(&slot->pcm, NULL, memory_order_release);
            if (g_open_slots > 0u) g_open_slots--;
        }
        avh_spin_unlock(&g_lock);
    }
    return g_syms.close(pcm);
}
