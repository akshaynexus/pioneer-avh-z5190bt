/*
 * avh_dap_dsp.h - Zero-allocation real-time f32 VFPv3-D16 stereo PCM post-processor.
 *
 * Processes interleaved S16_LE and S24_LE stereo PCM at any sample rate in
 * 32000..192000 Hz. The stock gerda_pcm.ko advertises both formats.
 * Uses the Evolution X dax-default.xml 20-band frequency grid.
 * Input must already be decoded PCM.
 *   - Zero heap allocations
 *   - Zero per-sample transcendental calls (log10/pow/exp/tanh/sin/cos)
 *   - 25 ms clickless crossfade on every config / profile transition
 *   - Evolution X 20-band IEQ curves (Off, Balanced, Warm, Open, Focused, Detailed)
 *   - True Mid/Side Dialogue Enhancer (2.2 kHz peaking strictly on M; S untouched)
 *   - Dynamic Bass Enhancer (OFF by default; stereo rumble cut, 65 Hz punch + harmonics)
 *   - True Stereo Surround Virtualizer + Spatial Widener (LR2 200 Hz bass-mono, M/S width,
 *     2-stage all-pass interaural decorrelator, static ring-buffer Haas ambience ~11ms/17ms)
 *   - Real-time RMS Volume Leveler + C1-smooth soft-knee Regulator
 */
#ifndef AVH_DAP_DSP_H
#define AVH_DAP_DSP_H

#include "avh_dap_cfg.h"

#define AVH_DAP_MIN_RATE       32000u
#define AVH_DAP_MAX_RATE       192000u
#define AVH_DAP_IEQ_BANDS      8u
#define AVH_DAP_HAAS_BUF_LEN   2048u /* Power of 2: 42.6 ms @ 48 kHz, 21.3 ms @ 96 kHz */
#define AVH_DAP_HAAS_BUF_MASK  (AVH_DAP_HAAS_BUF_LEN - 1u)
#define AVH_DAP_CHUNK_FRAMES   512u  /* 512 stereo S16 frames = 2 KiB scratch */

/* Transposed Direct Form II f32 biquad (28 bytes). */
typedef struct avh_biquad {
    float b0, b1, b2;
    float a1, a2;
    float z1, z2;
} avh_biquad_t;

/* One two-pole high-pass section with independent stereo integrator states. */
typedef struct avh_bass_hp {
    float g, feedback, scale;
    float band[2], low[2];
} avh_bass_hp_t;

/*
 * Self-contained filter/parameter bank (~1.1 KiB) so we can keep `cur` and
 * `prev` side-by-side and crossfade smoothly over 25 ms on any config change
 * without heap allocation or filter-state glitches.
 */
typedef struct avh_dap_bank {
    uint8_t      is_bypass;
    uint8_t      ieq_count;
    uint8_t      dialogue_active;
    uint8_t      bass_active;
    uint8_t      virt_active;
    uint8_t      virt_use_lr2;
    uint8_t      haas_active;
    uint8_t      leveler_active;
    uint8_t      hp_sections;
    uint8_t      linear_only;
    uint16_t     delay[2];

    /* (a) IEQ bank (only active bands 0..ieq_count-1 run) */
    avh_biquad_t ieq_l[AVH_DAP_IEQ_BANDS];
    avh_biquad_t ieq_r[AVH_DAP_IEQ_BANDS];

    /* (b) Mid-channel Dialogue Enhancer (2.2 kHz peaking, S untouched) */
    avh_biquad_t dialogue_eq;

    /* (c) Bass Enhancer + Virtual Bass (harmonics derived from the low band) */
    avh_bass_hp_t bass_hp[2];
    avh_biquad_t bass_shelf_l;
    avh_biquad_t bass_shelf_r;
    avh_biquad_t vb_src_lp;
    avh_biquad_t vb_mix_hp;
    avh_biquad_t vb_mix_lp;
    float        vb_h2_gain;
    float        vb_h3_gain;
    float        vb_blend;

    /* (d) Surround Virtualizer & Spatial Widener */
    avh_biquad_t virt_mid_lp;
    avh_biquad_t virt_mid_hp;
    avh_biquad_t virt_side_lp;
    avh_biquad_t virt_side_hp;
    avh_biquad_t virt_ap1;
    avh_biquad_t virt_ap2;
    float        virt_bass_side;
    float        virt_width;
    float        virt_decorr_mix;

    /* Early-reflection Haas ambience parameters (uses shared static ring buffers) */
    uint32_t     haas_d1;
    uint32_t     haas_d2;
    float        haas_side_g1;
    float        haas_side_g2;
    float        haas_mid_to_side_g;
    float        haas_lp_coeff;
    float        haas_lp_s;
    float        haas_lp_m;

    /* (e) Volume Leveler (RMS target AGC) */
    float        target_rms;
    float        noise_floor;
    float        max_agc_gain;
    float        min_agc_gain;
    float        rms_coeff;
    float        agc_attack;
    float        agc_release;
    float        rms_sq;
    float        agc_gain;
    float        agc_gain_step;
    uint32_t     agc_countdown;

    /* (f) Soft-Knee Regulator (-6 dBFS soft knee, -0.3 dBFS ceiling) */
    float        reg_knee;
    float        reg_ceiling;
    float        reg_headroom;
    float        reg_attack;
    float        reg_release;
    float        reg_env;
} avh_dap_bank_t;

typedef struct avh_dap_dsp {
    uint32_t       rate;
    avh_dap_cfg_t  cfg;

    avh_dap_bank_t cur;
    avh_dap_bank_t prev;

    uint32_t       xfade_len;
    uint32_t       xfade_rem;

    /* Static ring buffers for Haas early-reflection ambience (16 KiB total, zero malloc). */
    float          haas_side_ring[AVH_DAP_HAAS_BUF_LEN];
    float          haas_mid_ring[AVH_DAP_HAAS_BUF_LEN];
    uint32_t       haas_pos;
    /* Post-mix alignment shares the sample clock but never the ambience data. */
    float          aligned[2][AVH_DAP_HAAS_BUF_LEN];
    uint32_t       aligned_valid;
} avh_dap_dsp_t;

/* Initialize DSP instance for sample rate (32000..192000 Hz) and initial config.
 * Returns true on success, false if rate is out of range. */
bool avh_dap_dsp_init(avh_dap_dsp_t *dsp, uint32_t rate, const avh_dap_cfg_t *cfg);

/* Apply a new config smoothly with a 25 ms clickless crossfade from current state. */
void avh_dap_dsp_set_config(avh_dap_dsp_t *dsp, const avh_dap_cfg_t *cfg);

/* True when DSP is completely idle in bypass (and any 25 ms fade-out has finished),
 * allowing the ALSA layer to do zero-copy bit-exact pass-through. */
static inline bool avh_dap_dsp_is_bypass(const avh_dap_dsp_t *dsp) {
    return (dsp->cur.is_bypass != 0u) && (dsp->xfade_rem == 0u);
}

/* Process `frames` interleaved stereo S16_LE frames from `in` into `out`.
 * `in` and `out` may alias (in-place) or be distinct (`in` is never mutated when distinct). */
void avh_dap_dsp_process_s16(avh_dap_dsp_t *dsp, const int16_t *in, int16_t *out, size_t frames);

/* Process `frames` interleaved stereo S24_LE frames (signed 24-bit in low 3 bytes
 * of little-endian int32_t container, matching ALSA SNDRV_PCM_FORMAT_S24_LE) from
 * `in` into `out`. Distinct input is read-only. In-place processing is supported. */
void avh_dap_dsp_process_s24_le(avh_dap_dsp_t *dsp, const int32_t *in, int32_t *out, size_t frames);

/* Process `frames` stereo f32 frames in-place (helper for direct testing/inspection). */
void avh_dap_dsp_process_f32(avh_dap_dsp_t *dsp, float *left, float *right, size_t frames);

/*
 * Lightweight chunk checkpoint for bit-exact rollback when real snd_pcm_writei
 * returns an error (< 0) or a partial frame count (< chunk), ensuring DSP state
 * NEVER advances past frames actually accepted by ALSA.
 */
typedef struct avh_dap_dsp_ckpt {
    avh_dap_bank_t cur;
    avh_dap_bank_t prev;
    uint32_t       xfade_rem;
    uint32_t       haas_pos;
    uint32_t       haas_saved_len;
    uint32_t       aligned_valid;
    uint8_t        has_prev;
    float          haas_side_saved[AVH_DAP_CHUNK_FRAMES];
    float          haas_mid_saved[AVH_DAP_CHUNK_FRAMES];
} avh_dap_dsp_ckpt_t;

void avh_dap_dsp_save_ckpt(const avh_dap_dsp_t *dsp, avh_dap_dsp_ckpt_t *ckpt, size_t frames);
void avh_dap_dsp_restore_ckpt(avh_dap_dsp_t *dsp, const avh_dap_dsp_ckpt_t *ckpt);

#endif /* AVH_DAP_DSP_H */
