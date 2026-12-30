/*
 * mock_asound.c - Lightweight mock ALSA PCM backend for testing libavh_dap.so
 * via real LD_PRELOAD interception on both host x86_64 and ARMv7 qemu-arm.
 */
#include "avh_dap_sys.h"

typedef struct _snd_pcm           snd_pcm_t;
typedef struct _snd_pcm_hw_params snd_pcm_hw_params_t;
typedef long                      snd_pcm_sframes_t;
typedef unsigned long             snd_pcm_uframes_t;
typedef int                       snd_pcm_stream_t;
typedef int                       snd_pcm_format_t;
typedef int                       snd_pcm_access_t;

struct _snd_pcm {
    char              name[64];
    snd_pcm_stream_t  stream;
    snd_pcm_access_t  access;
    snd_pcm_format_t  format;
    unsigned int      channels;
    unsigned int      rate;
    uint8_t          *captured;
    size_t            cap_capacity_bytes;
    size_t            cap_frames;
    const void       *last_buf_ptr;
    int               write_calls;
    /* Fault / partial-write injection */
    snd_pcm_sframes_t inject_next_err;      /* if < 0, return once on next writei */
    snd_pcm_uframes_t inject_max_per_write; /* if > 0, cap frames written per call */
    int               inject_err_on_call;   /* if > 0, return inject_next_err on Nth call */
};

#define MOCK_HW_MAGIC 0x48575031u /* "HWP1" */

struct _snd_pcm_hw_params {
    uint32_t         magic;
    snd_pcm_access_t access;
    snd_pcm_format_t format;
    unsigned int     channels;
    unsigned int     rate;
    uint8_t          has_access;
    uint8_t          has_format;
    uint8_t          has_channels;
    uint8_t          has_rate;
};

static bool is_valid_hp(const snd_pcm_hw_params_t *p) {
    return p != NULL && ((uintptr_t)p >= 0x10000u) && p->magic == MOCK_HW_MAGIC;
}

AVH_EXPORT
int snd_pcm_open(snd_pcm_t **pcm, const char *name, snd_pcm_stream_t stream, int mode) {
    (void)mode;
    if (!pcm || !name) return -EINVAL;
    snd_pcm_t *p = (snd_pcm_t *)calloc(1u, sizeof(snd_pcm_t));
    if (!p) return -ENOMEM;
    strncpy(p->name, name, sizeof(p->name) - 1u);
    p->stream = stream;
    p->access = 3; /* RW_INTERLEAVED */
    p->cap_capacity_bytes = 48000u * 4u * 2u * sizeof(int32_t); /* up to 4s stereo S24_LE */
    p->captured = (uint8_t *)calloc(p->cap_capacity_bytes, 1u);
    *pcm = p;
    return 0;
}

AVH_EXPORT
int snd_pcm_set_params(snd_pcm_t *pcm, snd_pcm_format_t format, snd_pcm_access_t access,
                       unsigned int channels, unsigned int rate, int soft_resample,
                       unsigned int latency) {
    (void)soft_resample;
    (void)latency;
    if (!pcm) return -EINVAL;
    pcm->access   = access;
    pcm->format   = format;
    pcm->channels = channels;
    /* Simulate a backend selecting the closest supported rate. */
    pcm->rate     = (rate == 47999u) ? 48000u : rate;
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_malloc(snd_pcm_hw_params_t **params) {
    *params = calloc(1u, sizeof(**params));
    return *params ? 0 : -ENOMEM;
}

AVH_EXPORT
void snd_pcm_hw_params_free(snd_pcm_hw_params_t *params) {
    free(params);
}

AVH_EXPORT
int snd_pcm_hw_params_current(snd_pcm_t *pcm, snd_pcm_hw_params_t *params) {
    if (!pcm || !params) return -EINVAL;
    *params = (snd_pcm_hw_params_t){
        .magic = MOCK_HW_MAGIC, .rate = pcm->rate, .has_rate = 1
    };
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_set_access(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                 snd_pcm_access_t val) {
    if (!pcm) return -EINVAL;
    pcm->access = val;
    if (is_valid_hp(params)) {
        params->access = val;
        params->has_access = 1u;
    }
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_set_format(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                 snd_pcm_format_t val) {
    if (!pcm) return -EINVAL;
    if (is_valid_hp(params)) {
        params->format = val;
        params->has_format = 1u;
    } else {
        pcm->format = val;
    }
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_set_channels(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                   unsigned int val) {
    if (!pcm) return -EINVAL;
    pcm->channels = val;
    if (is_valid_hp(params)) {
        params->channels = val;
        params->has_channels = 1u;
    }
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_set_rate(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                               unsigned int val, int dir) {
    (void)dir;
    if (!pcm) return -EINVAL;
    pcm->rate = val;
    if (is_valid_hp(params)) {
        params->rate = val;
        params->has_rate = 1u;
    }
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_set_rate_near(snd_pcm_t *pcm, snd_pcm_hw_params_t *params,
                                    unsigned int *val, int *dir) {
    (void)dir;
    if (!pcm || !val) return -EINVAL;
    pcm->rate = *val;
    if (is_valid_hp(params)) {
        params->rate = *val;
        params->has_rate = 1u;
    }
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_get_access(const snd_pcm_hw_params_t *params, snd_pcm_access_t *val) {
    if (!val || !is_valid_hp(params) || !params->has_access) return -EINVAL;
    *val = params->access;
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_get_format(const snd_pcm_hw_params_t *params, snd_pcm_format_t *val) {
    if (!val || !is_valid_hp(params) || !params->has_format) return -EINVAL;
    *val = params->format;
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_get_channels(const snd_pcm_hw_params_t *params, unsigned int *val) {
    if (!val || !is_valid_hp(params) || !params->has_channels) return -EINVAL;
    *val = params->channels;
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params_get_rate(const snd_pcm_hw_params_t *params, unsigned int *val, int *dir) {
    if (!val || !is_valid_hp(params) || !params->has_rate) return -EINVAL;
    *val = params->rate;
    if (dir) *dir = 0;
    return 0;
}

AVH_EXPORT
int snd_pcm_hw_params(snd_pcm_t *pcm, snd_pcm_hw_params_t *params) {
    if (!pcm) return -EINVAL;
    if (is_valid_hp(params)) {
        if (params->has_access)   pcm->access   = params->access;
        if (params->has_format)   pcm->format   = params->format;
        if (params->has_channels) pcm->channels = params->channels;
        if (params->has_rate)     pcm->rate     = params->rate;
    }
    return 0;
}

AVH_EXPORT
snd_pcm_sframes_t snd_pcm_writei(snd_pcm_t *pcm, const void *buffer, snd_pcm_uframes_t size) {
    if (!pcm) return -EINVAL;
    pcm->write_calls++;
    pcm->last_buf_ptr = buffer;

    if (pcm->inject_next_err < 0) {
        if (pcm->inject_err_on_call <= 0 || pcm->write_calls == pcm->inject_err_on_call) {
            snd_pcm_sframes_t err = pcm->inject_next_err;
            pcm->inject_next_err = 0;
            pcm->inject_err_on_call = 0;
            return err;
        }
    }

    snd_pcm_uframes_t n = size;
    if (pcm->inject_max_per_write > 0u && n > pcm->inject_max_per_write) {
        n = pcm->inject_max_per_write;
    }

    unsigned int ch = pcm->channels ? pcm->channels : 2u;
    size_t sample_bytes = (pcm->format == 6) ? sizeof(int32_t) : sizeof(int16_t);
    size_t bytes = (size_t)n * (size_t)ch * sample_bytes;
    size_t used = pcm->cap_frames * (size_t)ch * sample_bytes;
    if (pcm->captured && used + bytes <= pcm->cap_capacity_bytes) {
        memcpy(pcm->captured + used, buffer, bytes);
    }
    pcm->cap_frames += (size_t)n;
    return (snd_pcm_sframes_t)n;
}

AVH_EXPORT
int snd_pcm_close(snd_pcm_t *pcm) {
    if (!pcm) return -EINVAL;
    free(pcm->captured);
    free(pcm);
    return 0;
}

/* Mock inspection & hw_params helpers for test_dap.c */
AVH_EXPORT
snd_pcm_hw_params_t *mock_alsa_hw_params_new(snd_pcm_access_t access, snd_pcm_format_t format,
                                             unsigned int channels, unsigned int rate) {
    snd_pcm_hw_params_t *hp = (snd_pcm_hw_params_t *)calloc(1u, sizeof(snd_pcm_hw_params_t));
    if (!hp) return NULL;
    hp->magic        = MOCK_HW_MAGIC;
    hp->access       = access;
    hp->format       = format;
    hp->channels     = channels;
    hp->rate         = rate;
    hp->has_access   = 1u;
    hp->has_format   = 1u;
    hp->has_channels = 1u;
    hp->has_rate     = 1u;
    return hp;
}

AVH_EXPORT
void mock_alsa_hw_params_free(snd_pcm_hw_params_t *hp) {
    free(hp);
}

AVH_EXPORT
const int16_t *mock_alsa_captured(const snd_pcm_t *pcm, size_t *out_frames) {
    if (out_frames) *out_frames = pcm ? pcm->cap_frames : 0u;
    return pcm ? (const int16_t *)(const void *)pcm->captured : NULL;
}

AVH_EXPORT
const int32_t *mock_alsa_captured_s24(const snd_pcm_t *pcm, size_t *out_frames) {
    if (out_frames) *out_frames = pcm ? pcm->cap_frames : 0u;
    return pcm ? (const int32_t *)(const void *)pcm->captured : NULL;
}

AVH_EXPORT
const void *mock_alsa_last_buf_ptr(const snd_pcm_t *pcm) {
    return pcm ? pcm->last_buf_ptr : NULL;
}

AVH_EXPORT
void mock_alsa_reset_capture(snd_pcm_t *pcm) {
    if (!pcm) return;
    pcm->cap_frames = 0u;
    pcm->write_calls = 0;
    pcm->last_buf_ptr = NULL;
    pcm->inject_next_err = 0;
    pcm->inject_max_per_write = 0u;
    pcm->inject_err_on_call = 0;
}

AVH_EXPORT
void mock_alsa_inject_err(snd_pcm_t *pcm, snd_pcm_sframes_t err, int on_call) {
    if (!pcm) return;
    pcm->inject_next_err = err;
    pcm->inject_err_on_call = on_call;
}

AVH_EXPORT
void mock_alsa_set_max_write(snd_pcm_t *pcm, snd_pcm_uframes_t max_frames) {
    if (!pcm) return;
    pcm->inject_max_per_write = max_frames;
}
