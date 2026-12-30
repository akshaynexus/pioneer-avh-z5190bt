/*
 * avh_dap_cfg.h - Shared Lock-Free Binary Config ABI (/run/avh-dap.bin, 32 bytes).
 *
 * Layout (little-endian, exactly 32 bytes, natural alignment, zero padding):
 *   0..3   magic          = 0x50414441u ("ADAP")
 *   4..7   version        = 1u
 *   8..11  generation     = atomic seqlock counter (even = stable, odd = writing)
 *   12..15 checksum       = FNV-1a 32-bit over [0..11] and [16..31]
 *   16     enabled        = 0/1
 *   17     profile        = 0=Off, 1=Dynamic, 2=Movie, 3=Music, 4=Voice, 5=Custom
 *   18     ieq            = 0=Off, 1=Balanced, 2=Warm, 3=Open, 4=Focused, 5=Detailed
 *   19     dialogue       = 0..3 (Off, Low, Med, High)
 *   20     bass_enhancer  = 0/1 (default 0)
 *   21     volume_leveler = 0/1
 *   22     virtualizer    = 0..2 (Off, Subtle, Wide)
 *   23     stereo_width   = 50..150 (default 100)
 *   24     space          = 0=Off, 1=Studio, 2=Wide cabin
 *   25     music_hp       = 0=Off or 1..9 (see avh_dap_hp_hz)
 *   26     music_filter   = 0=LR24, 1=BW24, 2=LR12, 3=BW12
 *   27..28 delay_l/r      = 0..80 in tenths of a millisecond
 *   29..31 reserved[3]    = 0
 *
 * Hot-path reading:
 *   When /run/avh-dap.bin is mmap'd read-only, the PCM write loop checks
 *   `generation` with a single atomic load + compare (2 instructions, ZERO syscalls).
 *   Writers update an existing file in-place via the even/odd seqlock protocol so
 *   all live mmap readers observe changes immediately without remapping.
 */
#ifndef AVH_DAP_CFG_H
#define AVH_DAP_CFG_H

#include "avh_dap_sys.h"

#define AVH_DAP_CFG_MAGIC        0x50414441u /* "ADAP" */
#define AVH_DAP_CFG_VERSION      1u
#define AVH_DAP_CFG_SIZE         32u
#define AVH_DAP_CFG_PATH_DEFAULT "/run/avh-dap.bin"

/* Profile enum */
enum {
    AVH_DAP_PROFILE_OFF     = 0,
    AVH_DAP_PROFILE_DYNAMIC = 1,
    AVH_DAP_PROFILE_MOVIE   = 2,
    AVH_DAP_PROFILE_MUSIC   = 3,
    AVH_DAP_PROFILE_VOICE   = 4,
    AVH_DAP_PROFILE_CUSTOM  = 5
};

/* Evolution X Intelligent Equalizer (IEQ) modes */
enum {
    AVH_DAP_IEQ_OFF      = 0,
    AVH_DAP_IEQ_BALANCED = 1,
    AVH_DAP_IEQ_WARM     = 2,
    AVH_DAP_IEQ_OPEN     = 3,
    AVH_DAP_IEQ_FOCUSED  = 4,
    AVH_DAP_IEQ_DETAILED = 5
};

/* Spatial room / cabin ambience modes */
enum {
    AVH_DAP_SPACE_OFF        = 0,
    AVH_DAP_SPACE_STUDIO     = 1,
    AVH_DAP_SPACE_WIDE_CABIN = 2
};

typedef struct avh_dap_cfg_bin {
    uint32_t magic;
    uint32_t version;
    uint32_t generation;
    uint32_t checksum;
    uint8_t  enabled;
    uint8_t  profile;
    uint8_t  ieq;
    uint8_t  dialogue;
    uint8_t  bass_enhancer;
    uint8_t  volume_leveler;
    uint8_t  virtualizer;
    uint8_t  stereo_width;
    uint8_t  space;
    uint8_t  music_hp, music_filter, delay_l, delay_r;
    uint8_t  reserved[3];
} avh_dap_cfg_bin_t;

_Static_assert(sizeof(avh_dap_cfg_bin_t) == 32u, "avh_dap_cfg_bin_t must be exactly 32 bytes");

/* Normalized in-memory config snapshot (plain POD, no ABI header fields). */
typedef struct avh_dap_cfg {
    uint8_t enabled;
    uint8_t profile;
    uint8_t ieq;
    uint8_t dialogue;
    uint8_t bass_enhancer;
    uint8_t volume_leveler;
    uint8_t virtualizer;
    uint8_t stereo_width;
    uint8_t space;
    uint8_t music_hp, music_filter, delay_l, delay_r;
} avh_dap_cfg_t;

static inline unsigned avh_dap_hp_hz(unsigned index) {
    static const uint8_t hz[] = { 0, 25, 32, 35, 40, 50, 63, 80, 100, 125 };
    return index < sizeof(hz) ? hz[index] : 0u;
}

static inline bool avh_dap_music_valid(const avh_dap_cfg_t *c) {
    return c->music_hp <= 9 && c->music_filter <= 3 &&
           (c->music_hp || !c->music_filter) && c->delay_l <= 80 && c->delay_r <= 80;
}

static inline uint32_t avh_dap_cfg_checksum(const avh_dap_cfg_bin_t *b) {
    const uint8_t *p = (const uint8_t *)b;
    uint32_t h = 2166136261u; /* FNV-1a 32-bit offset basis */
    for (size_t i = 0; i < 12u; ++i) {
        h ^= (uint32_t)p[i];
        h *= 16777619u;
    }
    for (size_t i = 16u; i < 32u; ++i) {
        h ^= (uint32_t)p[i];
        h *= 16777619u;
    }
    return h;
}

static inline void avh_dap_cfg_clamp(avh_dap_cfg_t *c) {
    c->enabled = c->enabled ? 1u : 0u;
    if (c->profile > AVH_DAP_PROFILE_CUSTOM) c->profile = AVH_DAP_PROFILE_OFF;
    if (c->ieq > AVH_DAP_IEQ_DETAILED) c->ieq = AVH_DAP_IEQ_OFF;
    if (c->dialogue > 3u) c->dialogue = 3u;
    c->bass_enhancer = c->bass_enhancer ? 1u : 0u;
    c->volume_leveler = c->volume_leveler ? 1u : 0u;
    if (c->virtualizer > 2u) c->virtualizer = 2u;
    if (c->stereo_width < 50u) c->stereo_width = 50u;
    if (c->stereo_width > 150u) c->stereo_width = 150u;
    if (c->space > AVH_DAP_SPACE_WIDE_CABIN) c->space = AVH_DAP_SPACE_OFF;
    if (!avh_dap_music_valid(c)) c->music_hp = c->music_filter = c->delay_l = c->delay_r = 0;
}

/* Stereo processing presets. Bass Enhancer is off by default. */
static inline avh_dap_cfg_t avh_dap_cfg_for_profile(uint8_t profile) {
    avh_dap_cfg_t c = {0};
    c.enabled        = 0u;
    c.profile        = AVH_DAP_PROFILE_OFF;
    c.ieq            = AVH_DAP_IEQ_OFF;
    c.dialogue       = 0u;
    c.bass_enhancer  = 0u;
    c.volume_leveler = 0u;
    c.virtualizer    = 0u;
    c.stereo_width   = 100u;
    c.space          = AVH_DAP_SPACE_OFF;

    switch (profile) {
    case AVH_DAP_PROFILE_DYNAMIC:
        c.enabled        = 1u;
        c.profile        = AVH_DAP_PROFILE_DYNAMIC;
        c.ieq            = AVH_DAP_IEQ_BALANCED;
        c.dialogue       = 1u;
        c.volume_leveler = 1u;
        c.virtualizer    = 1u;
        break;
    case AVH_DAP_PROFILE_MOVIE:
        c.enabled        = 1u;
        c.profile        = AVH_DAP_PROFILE_MOVIE;
        c.ieq            = AVH_DAP_IEQ_BALANCED;
        c.dialogue       = 2u;
        c.volume_leveler = 1u;
        c.virtualizer    = 2u;
        c.space          = AVH_DAP_SPACE_STUDIO;
        break;
    case AVH_DAP_PROFILE_MUSIC:
        c.enabled        = 1u;
        c.profile        = AVH_DAP_PROFILE_MUSIC;
        c.ieq            = AVH_DAP_IEQ_BALANCED;
        c.dialogue       = 0u;
        c.volume_leveler = 0u;
        c.virtualizer    = 1u;
        break;
    case AVH_DAP_PROFILE_VOICE:
        c.enabled        = 1u;
        c.profile        = AVH_DAP_PROFILE_VOICE;
        c.ieq            = AVH_DAP_IEQ_FOCUSED;
        c.dialogue       = 3u;
        c.volume_leveler = 1u;
        c.virtualizer    = 0u;
        break;
    case AVH_DAP_PROFILE_CUSTOM:
        c.enabled        = 1u;
        c.profile        = AVH_DAP_PROFILE_CUSTOM;
        break;
    default:
        break;
    }
    return c;
}

static inline bool avh_dap_cfg_is_bypass(const avh_dap_cfg_t *c) {
    bool dolby_on = (c->enabled != 0u) && (c->profile != AVH_DAP_PROFILE_OFF);
    bool spatial_on = (c->stereo_width != 100u) || (c->space != AVH_DAP_SPACE_OFF) ||
                      (c->virtualizer != 0u);
    return !dolby_on && !spatial_on && !c->music_hp && !c->delay_l && !c->delay_r;
}

static inline bool avh_dap_cfg_equal(const avh_dap_cfg_t *a, const avh_dap_cfg_t *b) {
    return a->enabled == b->enabled &&
           a->profile == b->profile &&
           a->ieq == b->ieq &&
           a->dialogue == b->dialogue &&
           a->bass_enhancer == b->bass_enhancer &&
           a->volume_leveler == b->volume_leveler &&
           a->virtualizer == b->virtualizer &&
           a->stereo_width == b->stereo_width &&
           a->space == b->space &&
           a->music_hp == b->music_hp && a->music_filter == b->music_filter &&
           a->delay_l == b->delay_l && a->delay_r == b->delay_r;
}

static inline avh_dap_cfg_t avh_dap_cfg_from_env(void) {
    const char *env = getenv("AVH_DAP_DEFAULT");
    if (!env || !env[0]) {
        return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
    }
    if (strcmp(env, "dynamic") == 0 || strcmp(env, "1") == 0) {
        return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_DYNAMIC);
    }
    if (strcmp(env, "movie") == 0 || strcmp(env, "2") == 0) {
        return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MOVIE);
    }
    if (strcmp(env, "music") == 0 || strcmp(env, "3") == 0) {
        return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_MUSIC);
    }
    if (strcmp(env, "voice") == 0 || strcmp(env, "4") == 0) {
        return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_VOICE);
    }
    if (strcmp(env, "custom") == 0 || strcmp(env, "5") == 0) {
        return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_CUSTOM);
    }
    return avh_dap_cfg_for_profile(AVH_DAP_PROFILE_OFF);
}

static inline const char *avh_dap_cfg_path(void) {
    const char *p = getenv("AVH_DAP_CFG_PATH");
    return (p && p[0]) ? p : AVH_DAP_CFG_PATH_DEFAULT;
}

static inline void avh_dap_cfg_pack(avh_dap_cfg_bin_t *dst, const avh_dap_cfg_t *src,
                                    uint32_t generation) {
    avh_dap_cfg_t clamped = *src;
    avh_dap_cfg_clamp(&clamped);
    memset(dst, 0, sizeof(*dst));
    dst->magic          = AVH_DAP_CFG_MAGIC;
    dst->version        = AVH_DAP_CFG_VERSION;
    dst->generation     = generation;
    dst->enabled        = clamped.enabled;
    dst->profile        = clamped.profile;
    dst->ieq            = clamped.ieq;
    dst->dialogue       = clamped.dialogue;
    dst->bass_enhancer  = clamped.bass_enhancer;
    dst->volume_leveler = clamped.volume_leveler;
    dst->virtualizer    = clamped.virtualizer;
    dst->stereo_width   = clamped.stereo_width;
    dst->space          = clamped.space;
    dst->music_hp       = clamped.music_hp;
    dst->music_filter   = clamped.music_filter;
    dst->delay_l        = clamped.delay_l;
    dst->delay_r        = clamped.delay_r;
    dst->checksum       = avh_dap_cfg_checksum(dst);
}

static inline bool avh_dap_cfg_unpack(const avh_dap_cfg_bin_t *src, avh_dap_cfg_t *dst) {
    if (src->magic != AVH_DAP_CFG_MAGIC || src->version != AVH_DAP_CFG_VERSION) {
        return false;
    }
    if ((src->generation & 1u) != 0u) {
        return false;
    }
    if (avh_dap_cfg_checksum(src) != src->checksum) {
        return false;
    }
    dst->enabled        = src->enabled;
    dst->profile        = src->profile;
    dst->ieq            = src->ieq;
    dst->dialogue       = src->dialogue;
    dst->bass_enhancer  = src->bass_enhancer;
    dst->volume_leveler = src->volume_leveler;
    dst->virtualizer    = src->virtualizer;
    dst->stereo_width   = src->stereo_width;
    dst->space          = src->space;
    dst->music_hp       = src->music_hp;
    dst->music_filter   = src->music_filter;
    dst->delay_l        = src->delay_l;
    dst->delay_r        = src->delay_r;
    if (!avh_dap_music_valid(dst)) return false;
    avh_dap_cfg_clamp(dst);
    return true;
}

/* Lock-free seqlock read from a read-only mmap'd avh_dap_cfg_bin_t. */
static inline bool avh_dap_cfg_read_mapped(const avh_dap_cfg_bin_t *mapped,
                                           avh_dap_cfg_t *out_cfg,
                                           uint32_t *out_gen) {
    const _Atomic uint32_t *gen_ptr = (const _Atomic uint32_t *)&mapped->generation;
    for (int tries = 0; tries < 4; ++tries) {
        uint32_t g1 = atomic_load_explicit(gen_ptr, memory_order_acquire);
        if ((g1 & 1u) != 0u) {
            continue;
        }
        avh_dap_cfg_bin_t snap;
        /* Volatile byte copy prevents compiler from tearing or reordering loads across seqlock. */
        const volatile uint32_t *vp = (const volatile uint32_t *)mapped;
        uint32_t *sp = (uint32_t *)&snap;
        for (size_t i = 0; i < sizeof(snap) / sizeof(uint32_t); ++i) {
            sp[i] = vp[i];
        }
        atomic_thread_fence(memory_order_acquire);
        uint32_t g2 = atomic_load_explicit(gen_ptr, memory_order_acquire);
        if (g1 == g2 && snap.generation == g1 && avh_dap_cfg_unpack(&snap, out_cfg)) {
            if (out_gen) *out_gen = g1;
            return true;
        }
    }
    return false;
}

/*
 * Atomically write/update the 32-byte config file at `path`.
 * - If the file already exists with size >= 32, updates it IN-PLACE via the
 *   even/odd seqlock protocol on a MAP_SHARED mapping so live mmap readers see
 *   the change in 2 instructions with zero syscalls.
 * - Otherwise writes a temp file and renames atomically into place.
 * Returns 0 on success, -1 on error.
 */
static inline int avh_dap_cfg_write_file(const char *path, const avh_dap_cfg_t *cfg) {
    if (!path || !cfg) return -1;

    int fd = open(path, O_RDWR | O_CLOEXEC, 0644);
    if (fd >= 0) {
        long sz = lseek(fd, 0, SEEK_END);
        if (sz >= (long)AVH_DAP_CFG_SIZE) {
            void *mem = mmap(NULL, AVH_DAP_CFG_SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
            if (mem != MAP_FAILED) {
                avh_dap_cfg_bin_t *m = (avh_dap_cfg_bin_t *)mem;
                _Atomic uint32_t *gen_ptr = (_Atomic uint32_t *)&m->generation;
                uint32_t cur_gen = atomic_load_explicit(gen_ptr, memory_order_acquire);
                /* Ensure next committed generation is strictly greater and even. */
                uint32_t next_even = (cur_gen & ~1u) + 2u;
                if (next_even == 0u) next_even = 2u;
                uint32_t writing_odd = next_even - 1u;

                avh_dap_cfg_bin_t prepared;
                avh_dap_cfg_pack(&prepared, cfg, next_even);

                /* Step 1: announce write in progress (odd generation). */
                atomic_store_explicit(gen_ptr, writing_odd, memory_order_release);

                /* Step 2: write header & payload fields (except generation). */
                volatile uint32_t *dst = (volatile uint32_t *)m;
                const uint32_t *src = (const uint32_t *)&prepared;
                dst[0] = src[0]; /* magic */
                dst[1] = src[1]; /* version */
                dst[3] = src[3]; /* checksum (for next_even) */
                dst[4] = src[4];
                dst[5] = src[5];
                dst[6] = src[6];
                dst[7] = src[7];

                /* Step 3: publish committed even generation. */
                atomic_store_explicit(gen_ptr, next_even, memory_order_release);

                munmap(mem, AVH_DAP_CFG_SIZE);
                close(fd);
                return 0;
            }
        }
        close(fd);
    }

    /* File does not exist yet (or wrong size): create atomically via temp + rename. */
    char tmp_path[256];
    size_t plen = strlen(path);
    if (plen + 5u >= sizeof(tmp_path)) return -1;
    memcpy(tmp_path, path, plen);
    memcpy(tmp_path + plen, ".tmp", 5u);

    int tfd = open(tmp_path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    if (tfd < 0) return -1;

    avh_dap_cfg_bin_t prepared;
    avh_dap_cfg_pack(&prepared, cfg, 2u);

    const uint8_t *bp = (const uint8_t *)&prepared;
    size_t rem = sizeof(prepared);
    while (rem > 0u) {
        long w = write(tfd, bp, rem);
        if (w <= 0) {
            close(tfd);
            unlink(tmp_path);
            return -1;
        }
        bp += (size_t)w;
        rem -= (size_t)w;
    }
    (void)fchmod(tfd, 0644u);
    (void)fsync(tfd);
    close(tfd);

    if (rename(tmp_path, path) != 0) {
        unlink(tmp_path);
        return -1;
    }
    return 0;
}

static inline int avh_dap_cfg_write(const avh_dap_cfg_t *cfg) {
    return avh_dap_cfg_write_file(avh_dap_cfg_path(), cfg);
}

/*
 * Shared mmap reader handle (zero syscalls in hot path once mapped).
 * Intended to be embedded in the ALSA interceptor global state.
 */
typedef struct avh_dap_cfg_reader {
    _Atomic(const avh_dap_cfg_bin_t *) mapped;
    _Atomic uint32_t                   last_gen;
    avh_dap_cfg_t                      cached;
    _Atomic int64_t                    last_probe_ns;
    bool                               initialized;
} avh_dap_cfg_reader_t;

static inline int64_t avh_dap_now_ns(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        return 0;
    }
    return (int64_t)ts.tv_sec * 1000000000LL + (int64_t)ts.tv_nsec;
}

static inline void avh_dap_cfg_reader_try_map(avh_dap_cfg_reader_t *r, bool allow_remap) {
    const avh_dap_cfg_bin_t *old = atomic_load_explicit(&r->mapped, memory_order_acquire);
    if (old != NULL && !allow_remap) {
        return;
    }
    const char *path = avh_dap_cfg_path();
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return;
    long sz = lseek(fd, 0, SEEK_END);
    if (sz >= (long)AVH_DAP_CFG_SIZE) {
        void *mem = mmap(NULL, AVH_DAP_CFG_SIZE, PROT_READ, MAP_SHARED, fd, 0);
        if (mem != MAP_FAILED) {
            const avh_dap_cfg_bin_t *m = (const avh_dap_cfg_bin_t *)mem;
            avh_dap_cfg_t snap;
            uint32_t gen = 0u;
            if (avh_dap_cfg_read_mapped(m, &snap, &gen)) {
                r->cached = snap;
                atomic_store_explicit(&r->last_gen, gen, memory_order_release);
            }
            atomic_store_explicit(&r->mapped, m, memory_order_release);
            if (old != NULL) {
                munmap((void *)old, AVH_DAP_CFG_SIZE);
            }
        }
    }
    close(fd);
}

/* Cold-path refresh: called under table lock on snd_pcm_open.
 * `allow_remap` should only be true when 0 streams are currently active. */
static inline void avh_dap_cfg_reader_refresh_open(avh_dap_cfg_reader_t *r, bool allow_remap) {
    if (!r->initialized || allow_remap) {
        r->cached = avh_dap_cfg_from_env();
        r->initialized = true;
    }
    atomic_store_explicit(&r->last_probe_ns, avh_dap_now_ns(), memory_order_relaxed);
    avh_dap_cfg_reader_try_map(r, allow_remap);
    const avh_dap_cfg_bin_t *m = atomic_load_explicit(&r->mapped, memory_order_acquire);
    if (m != NULL) {
        avh_dap_cfg_t snap;
        uint32_t gen = 0u;
        if (avh_dap_cfg_read_mapped(m, &snap, &gen)) {
            r->cached = snap;
            atomic_store_explicit(&r->last_gen, gen, memory_order_release);
        }
    }
}

/*
 * Hot-path check: ZERO syscalls when mapped!
 * Returns true if config changed since caller's `stream_gen` (updates `stream_gen` and `out_cfg`).
 */
static inline bool avh_dap_cfg_reader_poll_fast(avh_dap_cfg_reader_t *r,
                                                avh_spinlock_t *map_lock,
                                                uint32_t *stream_gen,
                                                avh_dap_cfg_t *out_cfg) {
    const avh_dap_cfg_bin_t *m = atomic_load_explicit(&r->mapped, memory_order_acquire);
    if (AVH_LIKELY(m != NULL)) {
        const _Atomic uint32_t *gen_ptr = (const _Atomic uint32_t *)&m->generation;
        uint32_t g = atomic_load_explicit(gen_ptr, memory_order_acquire);
        if (AVH_LIKELY(g == *stream_gen && (g & 1u) == 0u)) {
            return false; /* 2-instruction fast path! */
        }
        avh_dap_cfg_t snap;
        uint32_t read_gen = 0u;
        if (avh_dap_cfg_read_mapped(m, &snap, &read_gen)) {
            *stream_gen = read_gen;
            *out_cfg = snap;
            return true;
        }
        return false;
    }

    /* Unmapped: lazily probe ~every 200 ms. */
    int64_t now = avh_dap_now_ns();
    int64_t prev = atomic_load_explicit(&r->last_probe_ns, memory_order_relaxed);
    if (now - prev >= 200000000LL) {
        avh_spin_lock(map_lock);
        prev = atomic_load_explicit(&r->last_probe_ns, memory_order_relaxed);
        if (now - prev >= 200000000LL) {
            atomic_store_explicit(&r->last_probe_ns, now, memory_order_relaxed);
            avh_dap_cfg_reader_try_map(r, false);
        }
        avh_spin_unlock(map_lock);

        m = atomic_load_explicit(&r->mapped, memory_order_acquire);
        if (m != NULL) {
            avh_dap_cfg_t snap;
            uint32_t read_gen = 0u;
            if (avh_dap_cfg_read_mapped(m, &snap, &read_gen) && read_gen != *stream_gen) {
                *stream_gen = read_gen;
                *out_cfg = snap;
                return true;
            }
        }
    }
    return false;
}

#endif /* AVH_DAP_CFG_H */
