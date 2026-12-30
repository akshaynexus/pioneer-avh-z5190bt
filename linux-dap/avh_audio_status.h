/*
 * avh_audio_status.h - Lock-free live ALSA stream telemetry (/run/avh-audio-status.bin).
 *
 * Layout (little-endian, exactly 128 bytes, all 32-bit fields 4-byte aligned):
 *   [0..31]   Header (32 bytes):
 *     0..3    magic           = 0x54535541u ("AUST")
 *     4..7    version         = 1u
 *     8..11   hdr_checksum    = FNV-1a 32-bit over [0..7] and [12..31]
 *     12      max_channels    = 2u (gerda_pcm.ko hardware limit)
 *     13      caps            = bit 0: S16_LE, bit 1: S24_LE
 *     14      atmos_transport = 0u (no live Atmos/multichannel phone transport)
 *     15      endpoints       = 4u
 *     16..31  reserved[16]    = 0
 *   [32..127] Four independent 24-byte per-endpoint seqlock records:
 *     ep[0] = CarPlay (hw:0,0)
 *     ep[1] = Android Auto (hw:0,2)
 *     ep[2] = Bluetooth A2DP (hw:0,3)
 *     ep[3] = USB / local media (hw:2,2)
 *
 * Because each audio daemon (airplayclient, aap_manager, bluetooth, mediaplay)
 * owns a distinct ALSA endpoint, each process writes only its own ep[idx] slot
 * with a per-slot even/odd seqlock and FNV-1a checksum — zero cross-process
 * locks and zero syscalls on the snd_pcm_writei steady-state hot path.
 */
#ifndef AVH_AUDIO_STATUS_H
#define AVH_AUDIO_STATUS_H

#include "avh_dap_sys.h"

#define AVH_AUDIO_STATUS_MAGIC        0x54535541u /* "AUST" */
#define AVH_AUDIO_STATUS_VERSION      1u
#define AVH_AUDIO_STATUS_SIZE         128u
#define AVH_AUDIO_STATUS_ENDPOINTS    4u
#define AVH_AUDIO_STATUS_PATH_DEFAULT "/run/avh-audio-status.bin"

#define AVH_AUDIO_CAP_S16_LE          (1u << 0)
#define AVH_AUDIO_CAP_S24_LE          (1u << 1)
#define AVH_AUDIO_PLATFORM_MAX_CH     2u

enum {
    AVH_EP_CARPLAY      = 0,
    AVH_EP_ANDROID_AUTO = 1,
    AVH_EP_BLUETOOTH    = 2,
    AVH_EP_USB          = 3
};

typedef struct avh_audio_ep_bin {
    uint32_t generation; /* even = stable, odd = writing */
    uint32_t checksum;   /* FNV-1a 32-bit over [0..3] and [8..23] */
    uint32_t rate;       /* negotiated Hz, 0 when closed */
    uint32_t pid;        /* owner PID, 0 when closed */
    uint8_t  active;     /* 1 = open playback stream, 0 = closed */
    uint8_t  eligible;   /* 1 = stereo S16_LE/S24_LE 32..192kHz RW_INTERLEAVED */
    uint8_t  dsp_active; /* 1 = stereo PCM DSP processing active, 0 = bypass/idle */
    uint8_t  channels;   /* negotiated ALSA channel count */
    uint8_t  format;     /* ALSA snd_pcm_format_t (2=S16_LE, 6=S24_LE, 0xff=unset) */
    uint8_t  bits;       /* effective PCM bit width (16 or 24, 0=other/unset) */
    uint8_t  access;     /* ALSA snd_pcm_access_t (3=RW_INTERLEAVED, 0xff=unset) */
    uint8_t  reserved;
} avh_audio_ep_bin_t;

/* Share aligned words, never alias a byte-packed snapshot as an atomic. */
typedef struct avh_audio_slot {
    _Atomic uint32_t generation;
    _Atomic uint32_t payload[5];
} avh_audio_slot_t;

typedef struct avh_audio_status_bin {
    uint32_t magic;
    uint32_t version;
    uint32_t hdr_checksum;
    uint8_t  max_channels;
    uint8_t  caps;
    uint8_t  atmos_transport;
    uint8_t  endpoints;
    uint8_t  reserved[16];
    avh_audio_slot_t ep[AVH_AUDIO_STATUS_ENDPOINTS];
} avh_audio_status_bin_t;

_Static_assert(sizeof(avh_audio_ep_bin_t) == 24u, "avh_audio_ep_bin_t must be 24 bytes");
_Static_assert(sizeof(avh_audio_slot_t) == sizeof(avh_audio_ep_bin_t), "audio slot ABI");
_Static_assert(ATOMIC_INT_LOCK_FREE == 2, "status requires lock-free 32-bit atomics");
_Static_assert(sizeof(avh_audio_status_bin_t) == 128u, "avh_audio_status_bin_t must be 128 bytes");

typedef struct avh_audio_ep {
    uint32_t rate;
    uint32_t pid;
    uint8_t  active;
    uint8_t  eligible;
    uint8_t  dsp_active;
    uint8_t  channels;
    uint8_t  format;
    uint8_t  bits;
    uint8_t  access;
} avh_audio_ep_t;

static inline const char *avh_audio_status_path(void) {
    const char *p = getenv("AVH_AUDIO_STATUS_PATH");
    return (p && p[0]) ? p : AVH_AUDIO_STATUS_PATH_DEFAULT;
}

static inline uint32_t avh_audio_hdr_checksum(const avh_audio_status_bin_t *b) {
    const uint8_t *p = (const uint8_t *)b;
    uint32_t h = 2166136261u;
    for (size_t i = 0u; i < 8u; ++i) {
        h ^= (uint32_t)p[i];
        h *= 16777619u;
    }
    for (size_t i = 12u; i < 32u; ++i) {
        h ^= (uint32_t)p[i];
        h *= 16777619u;
    }
    return h;
}

static inline uint32_t avh_audio_ep_checksum(const avh_audio_ep_bin_t *e) {
    const uint8_t *p = (const uint8_t *)e;
    uint32_t h = 2166136261u;
    for (size_t i = 0u; i < 4u; ++i) {
        h ^= (uint32_t)p[i];
        h *= 16777619u;
    }
    for (size_t i = 8u; i < 24u; ++i) {
        h ^= (uint32_t)p[i];
        h *= 16777619u;
    }
    return h;
}

static inline void avh_audio_ep_clear(avh_audio_ep_t *e) {
    memset(e, 0, sizeof(*e));
    e->format = 0xffu;
    e->access = 0xffu;
}

static inline void avh_audio_status_init_bin(avh_audio_status_bin_t *b) {
    memset(b, 0, sizeof(*b));
    b->magic           = AVH_AUDIO_STATUS_MAGIC;
    b->version         = AVH_AUDIO_STATUS_VERSION;
    b->max_channels    = AVH_AUDIO_PLATFORM_MAX_CH;
    b->caps            = AVH_AUDIO_CAP_S16_LE | AVH_AUDIO_CAP_S24_LE;
    b->atmos_transport = 0u;
    b->endpoints       = AVH_AUDIO_STATUS_ENDPOINTS;
    b->hdr_checksum    = avh_audio_hdr_checksum(b);
    avh_audio_ep_bin_t empty = { .generation = 2u, .format = 0xffu, .access = 0xffu };
    empty.checksum = avh_audio_ep_checksum(&empty);
    for (uint32_t i = 0u; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i)
        memcpy(&b->ep[i], &empty, sizeof(empty));
}

static inline bool avh_audio_status_hdr_valid(const avh_audio_status_bin_t *b) {
    return b->magic == AVH_AUDIO_STATUS_MAGIC &&
           b->version == AVH_AUDIO_STATUS_VERSION &&
           b->max_channels == AVH_AUDIO_PLATFORM_MAX_CH &&
           b->caps == (AVH_AUDIO_CAP_S16_LE | AVH_AUDIO_CAP_S24_LE) &&
           b->atmos_transport == 0u &&
           b->endpoints == AVH_AUDIO_STATUS_ENDPOINTS &&
           avh_audio_hdr_checksum(b) == b->hdr_checksum;
}

/* Open or atomically initialize the 128-byte shared status file and map it read-write. */
static inline avh_audio_status_bin_t *avh_audio_status_map_rw(const char *path) {
    if (!path || !path[0]) return NULL;

    const int flags = O_RDWR | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK;
    int fd = open(path, flags);
    if (fd < 0 && errno == ENOENT) {
        /* Publish a complete file without ever replacing another daemon's mapping. */
        char tmp[256];
        int n = snprintf(tmp, sizeof(tmp), "%s.XXXXXX", path);
        if (n <= 0 || (size_t)n >= sizeof(tmp)) return NULL;
        int init_fd = mkostemp(tmp, O_CLOEXEC);
        if (init_fd < 0) return NULL;
        avh_audio_status_bin_t init;
        avh_audio_status_init_bin(&init);
        bool ready = write(init_fd, &init, sizeof(init)) == (long)sizeof(init);
        if (close(init_fd) != 0) ready = false;
        if (ready) ready = link(tmp, path) == 0 || errno == EEXIST;
        unlink(tmp);
        if (!ready) return NULL;
        fd = open(path, flags);
    }
    if (fd < 0) return NULL;
    void *mem = MAP_FAILED;
    if (lseek(fd, 0, SEEK_END) == (long)AVH_AUDIO_STATUS_SIZE)
        mem = mmap(NULL, AVH_AUDIO_STATUS_SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (mem == MAP_FAILED) return NULL;
    if (avh_audio_status_hdr_valid(mem)) return mem;
    munmap(mem, AVH_AUDIO_STATUS_SIZE);
    return NULL;
}

/* Lock-free per-endpoint seqlock publish into a MAP_SHARED avh_audio_status_bin_t. */
static inline void avh_audio_status_publish_ep(avh_audio_status_bin_t *mapped,
                                               uint32_t ep_idx,
                                               const avh_audio_ep_t *src) {
    if (!mapped || !src || ep_idx >= AVH_AUDIO_STATUS_ENDPOINTS) return;
    avh_audio_slot_t *slot = &mapped->ep[ep_idx];
    uint32_t cur_gen = atomic_load_explicit(&slot->generation, memory_order_acquire);
    uint32_t next_even = (cur_gen & ~1u) + 2u;
    if (next_even == 0u) next_even = 2u;
    uint32_t writing_odd = next_even - 1u;

    avh_audio_ep_bin_t prep;
    memset(&prep, 0, sizeof(prep));
    prep.generation = next_even;
    prep.rate       = src->rate;
    prep.pid        = src->pid;
    prep.active     = src->active ? 1u : 0u;
    prep.eligible   = src->eligible ? 1u : 0u;
    prep.dsp_active = src->dsp_active ? 1u : 0u;
    prep.channels   = src->channels;
    prep.format     = src->format;
    prep.bits       = src->bits;
    prep.access     = src->access;
    prep.checksum   = avh_audio_ep_checksum(&prep);

    atomic_store_explicit(&slot->generation, writing_odd, memory_order_relaxed);
    atomic_thread_fence(memory_order_release);
    for (size_t i = 0; i < 5; ++i) {
        uint32_t word;
        memcpy(&word, (const uint8_t *)&prep + (i + 1) * sizeof(word), sizeof(word));
        atomic_store_explicit(&slot->payload[i], word, memory_order_relaxed);
    }
    atomic_store_explicit(&slot->generation, next_even, memory_order_release);
}

/* Lock-free seqlock read of one endpoint slot from a mapped status file. */
static inline bool avh_audio_status_read_ep(const avh_audio_status_bin_t *mapped,
                                            uint32_t ep_idx,
                                            avh_audio_ep_t *out) {
    if (!mapped || !out || ep_idx >= AVH_AUDIO_STATUS_ENDPOINTS) return false;
    const avh_audio_slot_t *slot = &mapped->ep[ep_idx];
    for (int tries = 0; tries < 4; ++tries) {
        uint32_t g1 = atomic_load_explicit(&slot->generation, memory_order_acquire);
        if ((g1 & 1u) != 0u) continue;

        avh_audio_ep_bin_t snap = { .generation = g1 };
        for (size_t i = 0; i < 5; ++i) {
            uint32_t word = atomic_load_explicit(&slot->payload[i], memory_order_relaxed);
            memcpy((uint8_t *)&snap + (i + 1) * sizeof(word), &word, sizeof(word));
        }
        atomic_thread_fence(memory_order_acquire);
        uint32_t g2 = atomic_load_explicit(&slot->generation, memory_order_relaxed);
        if (g1 == g2 && avh_audio_ep_checksum(&snap) == snap.checksum) {
            out->rate       = snap.rate;
            out->pid        = snap.pid;
            out->active     = snap.active;
            out->eligible   = snap.eligible;
            out->dsp_active = snap.dsp_active;
            out->channels   = snap.channels;
            out->format     = snap.format;
            out->bits       = snap.bits;
            out->access     = snap.access;
            return true;
        }
    }
    return false;
}

/* Read full status snapshot from file at `path`. Returns true if valid. */
static inline bool avh_audio_status_read_file(const char *path,
                                              uint8_t *out_max_ch,
                                              uint8_t *out_caps,
                                              uint8_t *out_atmos,
                                              avh_audio_ep_t out_eps[AVH_AUDIO_STATUS_ENDPOINTS]) {
    if (!path || !path[0] || !out_eps) return false;
    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0) return false;
    long sz = lseek(fd, 0, SEEK_END);
    if (sz != (long)AVH_AUDIO_STATUS_SIZE) {
        close(fd);
        return false;
    }
    void *mem = mmap(NULL, AVH_AUDIO_STATUS_SIZE, PROT_READ, MAP_SHARED, fd, 0);
    close(fd);
    if (mem == MAP_FAILED) return false;

    const avh_audio_status_bin_t *b = (const avh_audio_status_bin_t *)mem;
    bool ok = avh_audio_status_hdr_valid(b);
    if (ok) {
        if (out_max_ch) *out_max_ch = b->max_channels;
        if (out_caps)   *out_caps   = b->caps;
        if (out_atmos)  *out_atmos  = b->atmos_transport;
        for (uint32_t i = 0u; i < AVH_AUDIO_STATUS_ENDPOINTS; ++i) {
            avh_audio_ep_t *ep = &out_eps[i];
            if (!avh_audio_status_read_ep(b, i, ep)) {
                ok = false;
                break;
            }
            /* A daemon can exit without closing its PCM. EPERM still means alive. */
            if (ep->active && (!ep->pid || ep->pid > INT32_MAX ||
                               (kill((int)ep->pid, 0) < 0 && errno == ESRCH)))
                avh_audio_ep_clear(ep);
        }
    }
    munmap(mem, AVH_AUDIO_STATUS_SIZE);
    return ok;
}

#endif /* AVH_AUDIO_STATUS_H */
