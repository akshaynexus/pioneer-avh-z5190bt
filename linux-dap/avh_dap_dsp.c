/*
 * avh_dap_dsp.c - Zero-allocation f32 VFPv3-D16 stereo PCM post-processor (S16_LE & S24_LE).
 */
#include "avh_dap_dsp.h"

#define AVH_PI_F          3.14159265358979323846f
#define AVH_INV_SQRT2_F   0.70710678118654752440f
#define AVH_INV_32768_F   (1.0f / 32768.0f)
#define AVH_INV_8388608_F (1.0f / 8388608.0f)

/* Evolution X hardware_dolby (dax-default.xml) 20-band 48 kHz frequency grid (Hz). */
static const float IEQ_FREQS_HZ[20] = {
    47.0f, 141.0f, 234.0f, 328.0f, 469.0f, 656.0f, 844.0f, 1031.0f,
    1313.0f, 1688.0f, 2250.0f, 3000.0f, 3750.0f, 4688.0f, 5813.0f, 7125.0f,
    9000.0f, 11250.0f, 13875.0f, 19688.0f
};

/* Evolution X ieq_balanced spectral target in Q4 (1/16 dB) units. */
static const int16_t IEQ_BALANCED_Q4[20] = {
    157, 167, 218, 218, 203, 188, 192, 192, 205, 213,
    218, 209, 193, 159, 134, 97, 71, 22, -90, -283
};

/* Evolution X ieq_detailed spectral target in Q4 (1/16 dB) units. */
static const int16_t IEQ_DETAILED_Q4[20] = {
    150, 142, 188, 216, 189, 195, 202, 199, 210, 225,
    230, 236, 235, 235, 214, 165, 112, 49, -24, -217
};

/* Evolution X ieq_warm spectral target in Q4 (1/16 dB) units. */
static const int16_t IEQ_WARM_Q4[20] = {
    114, 146, 183, 169, 170, 128, 103, 90, 98, 126,
    127, 140, 96, 85, 80, 66, 38, -32, -132, -275
};

/* Neutral pink-weighted reference spectral envelope in Q4 (1/16 dB) units. */
static const int16_t IEQ_PINK_REF_Q4[20] = {
    145, 158, 194, 196, 186, 184, 184, 184, 188, 192,
    194, 188, 175, 150, 126, 94, 66, 16, -94, -278
};

/* 8 octave-spaced IEQ biquad bank centers (Hz). */
static const float IEQ_BANK_HZ[AVH_DAP_IEQ_BANDS] = {
    63.0f, 160.0f, 328.0f, 750.0f, 1500.0f, 3000.0f, 6000.0f, 12000.0f
};

static inline float clampf(float x, float lo, float hi) {
    if (x < lo) return lo;
    if (x > hi) return hi;
    return x;
}

/* C1-smooth Padé [3/3] tanh approximation: 0 libm calls, exact f(±3)=±1, f'(±3)=0. */
static inline float fast_tanhf(float x) {
    if (x >= 3.0f) return 1.0f;
    if (x <= -3.0f) return -1.0f;
    float x2 = x * x;
    return x * (27.0f + x2) / (27.0f + 9.0f * x2);
}

static inline float db_to_lin_cold(float db) {
    return powf(10.0f, db * 0.05f);
}

static inline float clamp_fc(float rate, float fc) {
    return clampf(fc, 10.0f, rate * 0.45f);
}

static void biquad_set_unity(avh_biquad_t *q) {
    q->b0 = 1.0f;
    q->b1 = 0.0f;
    q->b2 = 0.0f;
    q->a1 = 0.0f;
    q->a2 = 0.0f;
    q->z1 = 0.0f;
    q->z2 = 0.0f;
}

static void biquad_set_raw(avh_biquad_t *q,
                           float b0, float b1, float b2,
                           float a0, float a1, float a2) {
    float inv = 1.0f / a0;
    q->b0 = b0 * inv;
    q->b1 = b1 * inv;
    q->b2 = b2 * inv;
    q->a1 = a1 * inv;
    q->a2 = a2 * inv;
    q->z1 = 0.0f;
    q->z2 = 0.0f;
}

static void biquad_peaking(avh_biquad_t *q, float rate, float fc, float qfac, float db) {
    if (fabsf(db) < 1e-3f) {
        biquad_set_unity(q);
        return;
    }
    float w = 2.0f * AVH_PI_F * clamp_fc(rate, fc) / rate;
    float alpha = sinf(w) / (2.0f * qfac);
    float a = powf(10.0f, db * 0.025f);
    float k = -2.0f * cosf(w);
    biquad_set_raw(q,
                   1.0f + alpha * a, k, 1.0f - alpha * a,
                   1.0f + alpha / a, k, 1.0f - alpha / a);
}

static void biquad_low_shelf(avh_biquad_t *q, float rate, float fc, float db) {
    if (fabsf(db) < 1e-3f) {
        biquad_set_unity(q);
        return;
    }
    float w = 2.0f * AVH_PI_F * clamp_fc(rate, fc) / rate;
    float c = cosf(w);
    float s = sinf(w);
    float a = powf(10.0f, db * 0.025f);
    float two_sqrt_a_alpha = sqrtf(2.0f * a) * s;
    biquad_set_raw(q,
                   a * ((a + 1.0f) - (a - 1.0f) * c + two_sqrt_a_alpha),
                   2.0f * a * ((a - 1.0f) - (a + 1.0f) * c),
                   a * ((a + 1.0f) - (a - 1.0f) * c - two_sqrt_a_alpha),
                   (a + 1.0f) + (a - 1.0f) * c + two_sqrt_a_alpha,
                   -2.0f * ((a - 1.0f) + (a + 1.0f) * c),
                   (a + 1.0f) + (a - 1.0f) * c - two_sqrt_a_alpha);
}

static void biquad_butterworth(avh_biquad_t *q, float rate, float fc, bool high) {
    float w = 2.0f * AVH_PI_F * clamp_fc(rate, fc) / rate;
    float c = cosf(w);
    float alpha = sinf(w) * AVH_INV_SQRT2_F;
    float sign = high ? -1.0f : 1.0f;
    float b = (1.0f - sign * c) * 0.5f;
    biquad_set_raw(q, b, sign * 2.0f * b, b, 1.0f + alpha, -2.0f * c, 1.0f - alpha);
}

/* 2nd-order Linkwitz-Riley (Q = 0.5). `hp(x) - lp(x)` sums to exact unity magnitude. */
static void biquad_lr2(avh_biquad_t *q, float rate, float fc, bool high) {
    float w = 2.0f * AVH_PI_F * clamp_fc(rate, fc) / rate;
    float c = cosf(w);
    float alpha = sinf(w);
    float sign = high ? -1.0f : 1.0f;
    float b = (1.0f - sign * c) * 0.5f;
    biquad_set_raw(q, b, sign * 2.0f * b, b, 1.0f + alpha, -2.0f * c, 1.0f - alpha);
}

static void biquad_allpass(avh_biquad_t *q, float rate, float fc, float qfac) {
    float w = 2.0f * AVH_PI_F * clamp_fc(rate, fc) / rate;
    float c = cosf(w);
    float alpha = sinf(w) / (2.0f * qfac);
    biquad_set_raw(q,
                   1.0f - alpha, -2.0f * c, 1.0f + alpha,
                   1.0f + alpha, -2.0f * c, 1.0f - alpha);
}

static inline float biquad_tick(avh_biquad_t *q, float x) {
    float y = x * q->b0 + q->z1;
    q->z1 = q->b1 * x - q->a1 * y + q->z2;
    q->z2 = q->b2 * x - q->a2 * y;
    return y;
}

/* One shared high-pass stage for the selected music crossover or, by
 * default, Bass Enhancer's 40 Hz Butterworth rumble cut. Use trapezoidal
 * integrators to retain precision at low frequencies and high sample rates. */
static void bass_hp_init(avh_dap_bank_t *b, float rate, unsigned hz, unsigned filter) {
    const float angle = AVH_PI_F * (float)hz / rate;
    const float g = sinf(angle) / cosf(angle);
    /* LR4 = two Butterworth pairs, BW4 = 2cos(pi/8), 2cos(3pi/8).
     * LR2 is critically damped. BW2 uses Q = 1/sqrt(2). */
    static const float damping[4][2] = {
        {1.414213562f, 1.414213562f}, {1.847759065f, 0.765366865f},
        {2.0f, 0.0f}, {1.414213562f, 0.0f}
    };
    b->hp_sections = filter < 2 ? 2 : 1;
    for (unsigned i = 0; i < b->hp_sections; ++i) {
        avh_bass_hp_t *s = &b->bass_hp[i];
        s->g = g;
        s->feedback = g + damping[filter][i];
        s->scale = 1.0f / (1.0f + g * s->feedback);
    }
}

static inline float bass_hp_tick(avh_dap_bank_t *b, unsigned ch, float x) {
    for (unsigned i = 0; i < b->hp_sections; ++i) {
        avh_bass_hp_t *s = &b->bass_hp[i];
        float high = (x - s->feedback * s->band[ch] - s->low[ch]) * s->scale;
        float band = s->band[ch] + s->g * high;
        s->band[ch] += 2.0f * s->g * high;
        s->low[ch] += 2.0f * s->g * band;
        x = high;
    }
    return x;
}

static float profile_ieq_amount(uint8_t profile) {
    switch (profile) {
    case AVH_DAP_PROFILE_DYNAMIC: return 0.75f;
    case AVH_DAP_PROFILE_MOVIE:   return 0.85f;
    case AVH_DAP_PROFILE_MUSIC:   return 0.70f;
    case AVH_DAP_PROFILE_VOICE:   return 0.80f;
    case AVH_DAP_PROFILE_CUSTOM:  return 0.85f;
    default:                      return 0.0f;
    }
}

static float profile_volmax_boost_db(uint8_t profile) {
    switch (profile) {
    case AVH_DAP_PROFILE_DYNAMIC: return 4.0f;
    case AVH_DAP_PROFILE_MOVIE:   return 4.5f;
    case AVH_DAP_PROFILE_MUSIC:   return 3.0f;
    case AVH_DAP_PROFILE_VOICE:   return 5.0f;
    case AVH_DAP_PROFILE_CUSTOM:  return 4.0f;
    default:                      return 0.0f;
    }
}

/* Compute Evolution X 20-band differential curve (dB) matching controls/src/dsp/dolby.rs. */
static void compute_ieq_diff_20(uint8_t ieq, float out[20]) {
    const int16_t *target = NULL;
    switch (ieq) {
    case AVH_DAP_IEQ_BALANCED:
    case AVH_DAP_IEQ_OPEN:
        target = IEQ_BALANCED_Q4;
        break;
    case AVH_DAP_IEQ_WARM:
        target = IEQ_WARM_Q4;
        break;
    case AVH_DAP_IEQ_FOCUSED:
    case AVH_DAP_IEQ_DETAILED:
        target = IEQ_DETAILED_Q4;
        break;
    default:
        for (int i = 0; i < 20; ++i) out[i] = 0.0f;
        return;
    }

    /* Level-match across core bands 0..15 (47..7125 Hz) against pink reference. */
    float target_sum = 0.0f;
    float ref_sum = 0.0f;
    for (int i = 0; i < 16; ++i) {
        target_sum += (float)target[i];
        ref_sum += (float)IEQ_PINK_REF_Q4[i];
    }
    float level_offset = (target_sum - ref_sum) * (1.0f / 16.0f);

    for (int idx = 0; idx < 20; ++idx) {
        float db = (((float)target[idx] - (float)IEQ_PINK_REF_Q4[idx]) - level_offset) * (1.0f / 16.0f);
        if (ieq == AVH_DAP_IEQ_WARM) {
            /* Match dolby.rs Warm taming: tame sub-bass (47 Hz <= +0.25 dB), preserve
             * smooth upper-bass/lower-mid warmth (+0.8..+1.9 dB), gentle HF softening. */
            if (idx == 0) {
                db = clampf(db * 0.15f, -0.5f, 0.25f);
            } else if (idx == 1) {
                db = clampf(db * 0.55f, 0.8f, 1.4f);
            } else if (idx == 2) {
                db = clampf(db * 0.72f, 1.2f, 1.9f);
            } else if (idx == 3) {
                db = clampf(db, 1.0f, 1.6f);
            } else if (idx == 4) {
                db = clampf(db * 0.55f, 0.6f, 1.2f);
            } else if (idx >= 5 && idx <= 12) {
                db = clampf(db * 0.45f, -1.5f, 0.2f);
            } else if (idx == 13) {
                db = -1.0f;
            } else if (idx == 14) {
                db = -1.4f;
            } else if (idx == 15) {
                db = -1.8f;
            } else if (idx == 16) {
                db = -2.1f;
            } else if (idx == 17) {
                db = -2.4f;
            } else {
                db = -2.5f;
            }
        } else if (ieq == AVH_DAP_IEQ_OPEN) {
            /* Open: Balanced foundation + gentle airy upper-treble lift & open midrange. */
            if (idx == 0) db *= 0.5f;
            else if (idx >= 14 && idx <= 17) db += 0.9f;
            else if (idx >= 18) db += 1.2f;
        } else if (ieq == AVH_DAP_IEQ_FOCUSED) {
            /* Focused: vocal/presence clarity around 1-4 kHz with calm bass & top octave. */
            if (idx <= 2) db = clampf(db - 0.5f, -1.5f, 0.0f);
            else if (idx >= 8 && idx <= 12) db += 0.9f;
            else if (idx >= 16) db *= 0.45f;
        }
        out[idx] = clampf(db, -4.5f, 4.5f);
    }
}

static float sample_20band_log(const float curve[20], float hz) {
    if (hz <= IEQ_FREQS_HZ[0]) return curve[0];
    if (hz >= IEQ_FREQS_HZ[19]) return curve[19];
    float lf = logf(hz);
    for (int i = 0; i < 19; ++i) {
        if (hz <= IEQ_FREQS_HZ[i + 1]) {
            float l0 = logf(IEQ_FREQS_HZ[i]);
            float l1 = logf(IEQ_FREQS_HZ[i + 1]);
            float t = (lf - l0) / (l1 - l0);
            return curve[i] + (curve[i + 1] - curve[i]) * t;
        }
    }
    return curve[19];
}

static void bank_configure(avh_dap_bank_t *b, uint32_t rate, const avh_dap_cfg_t *cfg) {
    memset(b, 0, sizeof(*b));
    float fs = (float)rate;

    if (avh_dap_cfg_is_bypass(cfg)) {
        b->is_bypass = 1u;
        return;
    }

    bool dolby_on = (cfg->enabled != 0u) && (cfg->profile != AVH_DAP_PROFILE_OFF);
    b->linear_only = !dolby_on && !cfg->virtualizer && !cfg->space && cfg->stereo_width == 100;
    b->delay[0] = (uint16_t)((rate * cfg->delay_l + 5000u) / 10000u);
    b->delay[1] = (uint16_t)((rate * cfg->delay_r + 5000u) / 10000u);
    if (cfg->music_hp) {
        bass_hp_init(b, fs, avh_dap_hp_hz(cfg->music_hp), cfg->music_filter);
    }

    /* (a) IEQ Differential Spectral Shaping (8-band octave bank, inactive bands pruned). */
    if (dolby_on && cfg->ieq != AVH_DAP_IEQ_OFF) {
        float diff20[20];
        compute_ieq_diff_20(cfg->ieq, diff20);
        float weight = profile_ieq_amount(cfg->profile);
        uint8_t n = 0u;
        for (uint32_t i = 0; i < AVH_DAP_IEQ_BANDS; ++i) {
            float db = sample_20band_log(diff20, IEQ_BANK_HZ[i]) * weight;
            if (fabsf(db) >= 0.08f) {
                biquad_peaking(&b->ieq_l[n], fs, IEQ_BANK_HZ[i], 1.4f, db);
                b->ieq_r[n] = b->ieq_l[n];
                ++n;
            }
        }
        b->ieq_count = n;
    }

    /* (b) True Mid/Side Dialogue Enhancer: 2.2 kHz peaking strictly on M (+0/+2.5/+4.5/+6.5 dB). */
    if (dolby_on && cfg->dialogue > 0u) {
        static const float DLG_DB[4] = { 0.0f, 2.5f, 4.5f, 6.5f };
        uint8_t d = cfg->dialogue > 3u ? 3u : cfg->dialogue;
        biquad_peaking(&b->dialogue_eq, fs, 2200.0f, 0.85f, DLG_DB[d]);
        b->dialogue_active = 1u;
    }

    /* (c) Dynamic Bass Enhancer (OFF by default). Protect the main stereo
     * path as well as the harmonic generator from sub-bass shelf gain. */
    if (dolby_on && cfg->bass_enhancer != 0u) {
        float shelf_db = (cfg->profile == AVH_DAP_PROFILE_MOVIE ||
                          cfg->profile == AVH_DAP_PROFILE_DYNAMIC)
                             ? 4.5f
                             : 4.0f;
        biquad_low_shelf(&b->bass_shelf_l, fs, 100.0f, shelf_db);
        b->bass_shelf_r = b->bass_shelf_l;
        if (!cfg->music_hp) bass_hp_init(b, fs, 40u, 1u);
        biquad_butterworth(&b->vb_src_lp, fs, 120.0f, false);
        biquad_butterworth(&b->vb_mix_hp, fs, 85.0f, true);
        biquad_butterworth(&b->vb_mix_lp, fs, 360.0f, false);
        b->vb_h2_gain = db_to_lin_cold(-2.0f);
        b->vb_h3_gain = db_to_lin_cold(-9.0f);
        b->vb_blend   = 0.18f;
        b->bass_active = 1u;
    }

    /* (d) True Stereo Surround Virtualizer & Spatial Widener. */
    uint8_t virt  = cfg->virtualizer;
    uint8_t space = cfg->space;
    float base_width = (float)cfg->stereo_width * 0.01f;

    if (virt > 0u || space > 0u || cfg->stereo_width != 100u) {
        b->virt_active = 1u;

        float width = base_width;
        if (virt == 1u) width *= 1.18f;
        else if (virt >= 2u) width *= 1.35f;
        if (space == AVH_DAP_SPACE_STUDIO) width *= 1.08f;
        else if (space == AVH_DAP_SPACE_WIDE_CABIN) width *= 1.20f;
        b->virt_width = clampf(width, 0.50f, 1.85f);

        if (virt >= 2u) {
            b->virt_bass_side  = 0.0f;
            b->virt_decorr_mix = 0.45f;
        } else if (virt == 1u) {
            b->virt_bass_side  = 0.25f;
            b->virt_decorr_mix = 0.25f;
        } else {
            b->virt_bass_side  = (base_width < 1.0f) ? base_width : 1.0f;
            b->virt_decorr_mix = (space == AVH_DAP_SPACE_WIDE_CABIN) ? 0.25f :
                                 (space == AVH_DAP_SPACE_STUDIO)     ? 0.15f : 0.0f;
        }

        if (virt > 0u || space > 0u || base_width > 1.0f) {
            b->virt_use_lr2 = 1u;
            biquad_lr2(&b->virt_mid_lp, fs, 200.0f, false);
            biquad_lr2(&b->virt_mid_hp, fs, 200.0f, true);
            biquad_lr2(&b->virt_side_lp, fs, 200.0f, false);
            biquad_lr2(&b->virt_side_hp, fs, 200.0f, true);
            biquad_allpass(&b->virt_ap1, fs, 700.0f, 0.7f);
            biquad_allpass(&b->virt_ap2, fs, 2400.0f, 0.7f);
        }

        /* Early-reflection Haas ambience (~11 ms & ~17 ms in static ring buffers). */
        if (virt > 0u || space > 0u) {
            uint32_t d1 = (uint32_t)(fs * 0.011f + 0.5f);
            uint32_t d2 = (uint32_t)(fs * 0.017f + 0.5f);
            if (d1 < 1u) d1 = 1u;
            if (d1 >= AVH_DAP_HAAS_BUF_LEN) d1 = AVH_DAP_HAAS_BUF_LEN - 1u;
            if (d2 < 1u) d2 = 1u;
            if (d2 >= AVH_DAP_HAAS_BUF_LEN) d2 = AVH_DAP_HAAS_BUF_LEN - 1u;
            b->haas_d1 = d1;
            b->haas_d2 = d2;

            /* One-pole reflection damping LPF (~4.5 kHz) for warm cabin acoustics. */
            b->haas_lp_coeff = expf(-2.0f * AVH_PI_F * 4500.0f / fs);

            float sg1 = 0.0f, sg2 = 0.0f, mg = 0.0f;
            if (virt == 1u) {
                sg1 = 0.12f;
                sg2 = -0.07f;
            } else if (virt >= 2u) {
                sg1 = 0.20f;
                sg2 = -0.12f;
            }
            if (space == AVH_DAP_SPACE_STUDIO) {
                sg1 += 0.10f;
                sg2 -= 0.06f;
                mg   = 0.05f;
            } else if (space == AVH_DAP_SPACE_WIDE_CABIN) {
                sg1 += 0.18f;
                sg2 -= 0.11f;
                mg   = 0.09f;
            }
            b->haas_side_g1       = clampf(sg1, 0.0f, 0.32f);
            b->haas_side_g2       = clampf(sg2, -0.20f, 0.0f);
            b->haas_mid_to_side_g = clampf(mg, 0.0f, 0.10f);
            b->haas_active = 1u;
        }
    }

    /* (e) Volume Leveler (RMS target AGC: -16 dBFS target, -54 dBFS gate). */
    if (dolby_on && cfg->volume_leveler != 0u) {
        b->leveler_active = 1u;
        b->target_rms     = db_to_lin_cold(-16.0f);
        b->noise_floor    = db_to_lin_cold(-54.0f);
        b->max_agc_gain   = db_to_lin_cold(profile_volmax_boost_db(cfg->profile));
        b->min_agc_gain   = db_to_lin_cold(-6.0f);
        b->rms_coeff      = expf(-1.0f / (fs * 0.050f));
        /* AGC gain updates every 16 frames (with linear per-sample ramp). */
        b->agc_attack     = expf(-16.0f / (fs * 0.015f));
        b->agc_release    = expf(-16.0f / (fs * 0.250f));
        b->rms_sq         = 0.0f;
        b->agc_gain       = 1.0f;
        b->agc_gain_step  = 0.0f;
        b->agc_countdown  = 0u;
    }

    /* (f) Soft-Knee Regulator (-6 dBFS knee, -0.3 dBFS ceiling, C1-smooth rational curve). */
    b->reg_knee     = db_to_lin_cold(-6.0f);
    b->reg_ceiling  = db_to_lin_cold(-0.3f);
    b->reg_headroom = b->reg_ceiling - b->reg_knee;
    b->reg_attack   = expf(-1.0f / (fs * 0.0005f));
    b->reg_release  = expf(-1.0f / (fs * 0.060f));
    b->reg_env      = 0.0f;
}

/* Process one stereo f32 sample through a single DSP bank (ZERO libm transcendentals!). */
static inline void bank_tick(avh_dap_bank_t *b,
                             float *haas_side_ring,
                             float *haas_mid_ring,
                             uint32_t haas_pos,
                             bool write_haas,
                             float in_l, float in_r,
                             float *out_l, float *out_r) {
    if (b->is_bypass) {
        *out_l = in_l;
        *out_r = in_r;
        return;
    }

    float l = in_l;
    float r = in_r;

    /* (a) IEQ Differential Spectral Shaping */
    uint8_t n_ieq = b->ieq_count;
    for (uint8_t i = 0; i < n_ieq; ++i) {
        l = biquad_tick(&b->ieq_l[i], l);
        r = biquad_tick(&b->ieq_r[i], r);
    }

    /* (b) True Mid/Side Dialogue Enhancer (M boosted at 2.2 kHz, S untouched!) */
    if (b->dialogue_active) {
        float mid  = biquad_tick(&b->dialogue_eq, (l + r) * 0.5f);
        float side = (l - r) * 0.5f;
        l = mid + side;
        r = mid - side;
    }

    /* (c) Dynamic Bass Enhancer. Only the harmonic generator is mono. */
    if (b->hp_sections) {
        l = bass_hp_tick(b, 0, l);
        r = bass_hp_tick(b, 1, r);
    }
    if (b->linear_only) {
        *out_l = l;
        *out_r = r;
        return;
    }
    if (b->bass_active) {
        float mono = (l + r) * 0.5f;
        l = biquad_tick(&b->bass_shelf_l, l);
        r = biquad_tick(&b->bass_shelf_r, r);

        float sub_in = biquad_tick(&b->vb_src_lp, mono);
        float u = fast_tanhf(sub_in * 2.0f);
        float u2 = u * u;
        float h2 = u2;
        float h3 = u2 * u - 0.75f * u;
        float harm = b->vb_h2_gain * h2 + b->vb_h3_gain * h3;
        float vb = biquad_tick(&b->vb_mix_lp, biquad_tick(&b->vb_mix_hp, harm)) * b->vb_blend;
        l += vb;
        r += vb;
    }

    /* (d) True Stereo Surround Virtualizer & Spatial Widener */
    if (b->virt_active) {
        float mid  = (l + r) * 0.5f;
        float side = (l - r) * 0.5f;

        if (b->virt_use_lr2) {
            /* LR2 polarity-aligned split: hp(x) - lp(x) has exact unity magnitude. */
            float mid_lo  = -biquad_tick(&b->virt_mid_lp, mid);
            float mid_hi  =  biquad_tick(&b->virt_mid_hp, mid);
            float side_lo = -biquad_tick(&b->virt_side_lp, side);
            float side_hi =  biquad_tick(&b->virt_side_hp, side);

            float s_proc = side_hi;
            if (b->virt_decorr_mix > 0.0f) {
                float dec = biquad_tick(&b->virt_ap2, biquad_tick(&b->virt_ap1, side_hi));
                s_proc = side_hi * (1.0f - b->virt_decorr_mix) + dec * b->virt_decorr_mix;
            }
            float side_hi_out = s_proc * b->virt_width;

            if (b->haas_active) {
                if (write_haas) {
                    haas_side_ring[haas_pos] = side_hi;
                    haas_mid_ring[haas_pos]  = mid_hi;
                }
                float ds1 = haas_side_ring[(haas_pos - b->haas_d1) & AVH_DAP_HAAS_BUF_MASK];
                float ds2 = haas_side_ring[(haas_pos - b->haas_d2) & AVH_DAP_HAAS_BUF_MASK];
                float amb_s = ds1 * b->haas_side_g1 + ds2 * b->haas_side_g2;
                float c = b->haas_lp_coeff;
                b->haas_lp_s = c * b->haas_lp_s + (1.0f - c) * amb_s;
                side_hi_out += b->haas_lp_s;

                if (b->haas_mid_to_side_g > 0.0f) {
                    /* Anti-symmetric (+r on L, -r on R) cancels identically in mono sum (L+R)/2! */
                    float dm1 = haas_mid_ring[(haas_pos - b->haas_d1) & AVH_DAP_HAAS_BUF_MASK];
                    float dm2 = haas_mid_ring[(haas_pos - b->haas_d2) & AVH_DAP_HAAS_BUF_MASK];
                    float amb_m = (dm1 - 0.55f * dm2) * b->haas_mid_to_side_g;
                    b->haas_lp_m = c * b->haas_lp_m + (1.0f - c) * amb_m;
                    side_hi_out += b->haas_lp_m;
                }
            }

            float mid_out  = mid_lo + mid_hi;
            float side_out = side_lo * b->virt_bass_side + side_hi_out;
            l = mid_out + side_out;
            r = mid_out - side_out;
        } else {
            /* Narrowing only (width < 100%, virt=0, space=0): direct M/S scale. */
            float side_out = side * b->virt_width;
            l = mid + side_out;
            r = mid - side_out;
        }
    }

    /* (e) Volume Leveler (RMS target AGC, block-16 sqrtf + smooth per-sample ramp). */
    if (b->leveler_active) {
        float power = 0.5f * (l * l + r * r);
        b->rms_sq = b->rms_coeff * b->rms_sq + (1.0f - b->rms_coeff) * power;

        if (b->agc_countdown == 0u) {
            float rms = sqrtf(b->rms_sq);
            float desired = 1.0f;
            if (rms >= b->noise_floor) {
                desired = clampf(b->target_rms / rms, b->min_agc_gain, b->max_agc_gain);
            }
            float coeff = (desired < b->agc_gain) ? b->agc_attack : b->agc_release;
            float next_gain = coeff * b->agc_gain + (1.0f - coeff) * desired;
            b->agc_gain_step = (next_gain - b->agc_gain) * (1.0f / 16.0f);
            b->agc_countdown = 16u;
        }
        b->agc_gain += b->agc_gain_step;
        b->agc_countdown--;
        l *= b->agc_gain;
        r *= b->agc_gain;
    }

    /* (f) Soft-Knee Regulator (C1-smooth rational saturation, zero log10/pow/tanh). */
    float al = fabsf(l);
    float ar = fabsf(r);
    float peak = (al > ar) ? al : ar;
    float rc = (peak > b->reg_env) ? b->reg_attack : b->reg_release;
    b->reg_env = rc * b->reg_env + (1.0f - rc) * peak;
    float ctrl = (peak > b->reg_env) ? peak : b->reg_env;
    if (AVH_UNLIKELY(ctrl > b->reg_knee)) {
        float excess = ctrl - b->reg_knee;
        float y = b->reg_knee + (b->reg_headroom * excess) / (b->reg_headroom + excess);
        float g = y / ctrl;
        l *= g;
        r *= g;
    }

    /* Hard ceiling safety clamp & NaN sanitization. */
    float ceil = b->reg_ceiling;
    if (AVH_UNLIKELY(!(l >= -ceil && l <= ceil))) {
        l = (l > ceil) ? ceil : (l < -ceil ? -ceil : 0.0f);
    }
    if (AVH_UNLIKELY(!(r >= -ceil && r <= ceil))) {
        r = (r > ceil) ? ceil : (r < -ceil ? -ceil : 0.0f);
    }

    *out_l = l;
    *out_r = r;
}

static inline int16_t float_to_s16(float x) {
    if (AVH_UNLIKELY(!(x >= -1.0f && x <= 1.0f))) {
        if (x > 1.0f) return 32767;
        if (x < -1.0f) return -32768;
        return 0; /* NaN */
    }
    float scaled = x * 32767.0f;
    int32_t v = (int32_t)(scaled + (scaled >= 0.0f ? 0.5f : -0.5f));
    if (v > 32767) v = 32767;
    if (v < -32768) v = -32768;
    return (int16_t)v;
}

static inline float s24_le_to_float(int32_t raw) {
    uint32_t u = (uint32_t)raw & 0x00FFFFFFu;
    int32_t s = (u & 0x00800000u) ? (int32_t)(u | 0xFF000000u) : (int32_t)u;
    return (float)s * AVH_INV_8388608_F;
}

static inline int32_t float_to_s24_le(float x) {
    if (AVH_UNLIKELY(!(x >= -1.0f && x <= 1.0f))) {
        if (x > 1.0f) return 8388607;
        if (x < -1.0f) return -8388608;
        return 0; /* NaN */
    }
    float scaled = x * 8388607.0f;
    int32_t v = (int32_t)(scaled + (scaled >= 0.0f ? 0.5f : -0.5f));
    if (v > 8388607) v = 8388607;
    if (v < -8388608) v = -8388608;
    return v;
}

bool avh_dap_dsp_init(avh_dap_dsp_t *dsp, uint32_t rate, const avh_dap_cfg_t *cfg) {
    if (!dsp || !cfg || rate < AVH_DAP_MIN_RATE || rate > AVH_DAP_MAX_RATE) {
        return false;
    }
    memset(dsp, 0, sizeof(*dsp));
    dsp->rate = rate;
    dsp->cfg = *cfg;
    avh_dap_cfg_clamp(&dsp->cfg);
    /* 25 ms crossfade window */
    dsp->xfade_len = rate / 40u;
    if (dsp->xfade_len < 64u) dsp->xfade_len = 64u;
    dsp->xfade_rem = 0u;
    bank_configure(&dsp->cur, rate, &dsp->cfg);
    return true;
}

void avh_dap_dsp_set_config(avh_dap_dsp_t *dsp, const avh_dap_cfg_t *cfg) {
    if (!dsp || !cfg || dsp->rate == 0u) return;
    avh_dap_cfg_t next = *cfg;
    avh_dap_cfg_clamp(&next);
    if (avh_dap_cfg_equal(&dsp->cfg, &next)) {
        return;
    }

    /* Snapshot live bank (with live biquad z-state!) into `prev` for clickless 25 ms crossfade. */
    dsp->prev = dsp->cur;
    if (!dsp->prev.delay[0] && !dsp->prev.delay[1]) dsp->aligned_valid = 0;
    dsp->cfg = next;
    bank_configure(&dsp->cur, dsp->rate, &dsp->cfg);

    /* Preserve continuous AGC / regulator envelopes across active-to-active switches. */
    if (!dsp->prev.is_bypass && !dsp->cur.is_bypass) {
        if (dsp->prev.leveler_active && dsp->cur.leveler_active) {
            dsp->cur.rms_sq = dsp->prev.rms_sq;
            dsp->cur.agc_gain = clampf(dsp->prev.agc_gain,
                                       dsp->cur.min_agc_gain,
                                       dsp->cur.max_agc_gain);
        }
        dsp->cur.reg_env = dsp->prev.reg_env;
    }

    dsp->xfade_rem = dsp->xfade_len;
}

/* At 192 kHz an 8 ms tap is 1536 frames back. A failed 512-frame write
 * cannot overwrite any history a retry needs. Restore the cursor and valid
 * count only, avoiding another large checkpoint in the audio callback. */
_Static_assert((AVH_DAP_MAX_RATE * 80u + 5000u) / 10000u + AVH_DAP_CHUNK_FRAMES
               <= AVH_DAP_HAAS_BUF_LEN, "stereo delay rollback history");

static inline void align_pair(avh_dap_dsp_t *dsp, unsigned pos, float *l, float *r, float mix) {
    const bool fade = mix < 1.0f;
    if (!dsp->cur.delay[0] && !dsp->cur.delay[1] &&
        (!fade || (!dsp->prev.delay[0] && !dsp->prev.delay[1]))) return;
    dsp->aligned[0][pos] = *l;
    dsp->aligned[1][pos] = *r;
    for (unsigned ch = 0; ch < 2; ++ch) {
        unsigned tap = dsp->cur.delay[ch];
        const float *ring = dsp->aligned[ch];
        float sample = tap <= dsp->aligned_valid ? ring[(pos - tap) & AVH_DAP_HAAS_BUF_MASK] : 0.0f;
        if (fade && dsp->prev.delay[ch] != tap) {
            unsigned old = dsp->prev.delay[ch];
            float prior = old <= dsp->aligned_valid ? ring[(pos - old) & AVH_DAP_HAAS_BUF_MASK] : 0.0f;
            /* On first enable, hold dry until the tap contains real audio. */
            float t = mix;
            if (!old && !dsp->prev.delay[0] && !dsp->prev.delay[1]) {
                unsigned elapsed = dsp->xfade_len - dsp->xfade_rem;
                t = elapsed <= tap ? 0.0f :
                    (float)(elapsed - tap) / (float)(dsp->xfade_len - tap);
            }
            sample = prior + t * (sample - prior);
        }
        if (ch) *r = sample;
        else *l = sample;
    }
    if (dsp->aligned_valid < AVH_DAP_HAAS_BUF_LEN) ++dsp->aligned_valid;
}

void avh_dap_dsp_process_f32(avh_dap_dsp_t *dsp, float *left, float *right, size_t frames) {
    if (!dsp || !left || !right || frames == 0u) return;

    if (AVH_LIKELY(dsp->xfade_rem == 0u)) {
        if (dsp->cur.is_bypass) {
            for (size_t i = 0; i < frames; ++i) {
                float il = left[i];
                float ir = right[i];
                if (AVH_UNLIKELY(!(il >= -1e6f && il <= 1e6f))) left[i] = 0.0f;
                if (AVH_UNLIKELY(!(ir >= -1e6f && ir <= 1e6f))) right[i] = 0.0f;
            }
            return;
        }
        uint32_t pos = dsp->haas_pos;
        avh_dap_bank_t *cur = &dsp->cur;
        float *sring = dsp->haas_side_ring;
        float *mring = dsp->haas_mid_ring;
        for (size_t i = 0; i < frames; ++i) {
            float il = left[i];
            float ir = right[i];
            /* Sanitize non-finite input samples */
            if (AVH_UNLIKELY(!(il >= -1e6f && il <= 1e6f))) il = 0.0f;
            if (AVH_UNLIKELY(!(ir >= -1e6f && ir <= 1e6f))) ir = 0.0f;
            float ol, or_;
            bank_tick(cur, sring, mring, pos, true, il, ir, &ol, &or_);
            align_pair(dsp, pos, &ol, &or_, 1.0f);
            left[i] = ol;
            right[i] = or_;
            pos = (pos + 1u) & AVH_DAP_HAAS_BUF_MASK;
        }
        dsp->haas_pos = pos;
        return;
    }

    /* Smooth 25 ms crossfade between `prev` and `cur`. */
    uint32_t pos = dsp->haas_pos;
    float inv_len = 1.0f / (float)dsp->xfade_len;
    float *sring = dsp->haas_side_ring;
    float *mring = dsp->haas_mid_ring;

    for (size_t i = 0; i < frames; ++i) {
        float il = left[i];
        float ir = right[i];
        if (AVH_UNLIKELY(!(il >= -1e6f && il <= 1e6f))) il = 0.0f;
        if (AVH_UNLIKELY(!(ir >= -1e6f && ir <= 1e6f))) ir = 0.0f;

        if (dsp->xfade_rem > 0u) {
            float ol_prev, or_prev, ol_cur, or_cur;
            bank_tick(&dsp->prev, sring, mring, pos, false, il, ir, &ol_prev, &or_prev);
            bank_tick(&dsp->cur,  sring, mring, pos, true,  il, ir, &ol_cur,  &or_cur);
            float t = 1.0f - (float)dsp->xfade_rem * inv_len;
            float om = 1.0f - t;
            left[i]  = ol_prev * om + ol_cur * t;
            right[i] = or_prev * om + or_cur * t;
            align_pair(dsp, pos, &left[i], &right[i], t);
            dsp->xfade_rem--;
        } else {
            float ol, or_;
            bank_tick(&dsp->cur, sring, mring, pos, true, il, ir, &ol, &or_);
            align_pair(dsp, pos, &ol, &or_, 1.0f);
            left[i] = ol;
            right[i] = or_;
        }
        pos = (pos + 1u) & AVH_DAP_HAAS_BUF_MASK;
    }
    dsp->haas_pos = pos;
}

/* Each wrapper supplies a constant sample format so the compiler can specialize
 * the loop. Keep one fade, delay and bypass implementation for both widths. */
static inline void process_pcm(avh_dap_dsp_t *dsp, const void *in, void *out,
                               size_t frames, bool s24) {
    if (!dsp || !in || !out || frames == 0u) return;
    size_t processed = frames;
    if (dsp->cur.is_bypass && dsp->xfade_rem < frames) {
        /* The fade can finish in the middle of a chunk. Preserve the entire
         * remainder, including the unused upper byte in S24_LE containers. */
        processed = dsp->xfade_rem;
        if (in != out) {
            size_t stride = s24 ? 2u * sizeof(int32_t) : 2u * sizeof(int16_t);
            size_t offset = processed * stride;
            memcpy((uint8_t *)out + offset, (const uint8_t *)in + offset,
                   (frames - processed) * stride);
        }
        if (!processed) return;
    }

    uint32_t pos = dsp->haas_pos;
    float inv_len = dsp->xfade_rem ? 1.0f / (float)dsp->xfade_len : 0.0f;
    float *sring = dsp->haas_side_ring;
    float *mring = dsp->haas_mid_ring;
    for (size_t i = 0; i < processed; ++i) {
        size_t j = i * 2u;
        float il, ir, ol, or_;
        if (s24) {
            il = s24_le_to_float(((const int32_t *)in)[j]);
            ir = s24_le_to_float(((const int32_t *)in)[j + 1u]);
        } else {
            il = (float)((const int16_t *)in)[j] * AVH_INV_32768_F;
            ir = (float)((const int16_t *)in)[j + 1u] * AVH_INV_32768_F;
        }
        if (AVH_UNLIKELY(dsp->xfade_rem > 0u)) {
            float old_l, old_r;
            bank_tick(&dsp->prev, sring, mring, pos, false, il, ir, &old_l, &old_r);
            bank_tick(&dsp->cur, sring, mring, pos, true, il, ir, &ol, &or_);
            float t = 1.0f - (float)dsp->xfade_rem * inv_len;
            ol = old_l * (1.0f - t) + ol * t;
            or_ = old_r * (1.0f - t) + or_ * t;
            align_pair(dsp, pos, &ol, &or_, t);
            dsp->xfade_rem--;
        } else {
            bank_tick(&dsp->cur, sring, mring, pos, true, il, ir, &ol, &or_);
            align_pair(dsp, pos, &ol, &or_, 1.0f);
        }
        /* An integer delay alone must preserve every bit, including negative
         * full scale. The nonlinear chain retains its original quantizer. */
        if (dsp->cur.linear_only && !dsp->cur.hp_sections && !dsp->xfade_rem) {
            if (s24) {
                ((int32_t *)out)[j] = (int32_t)clampf(ol * 8388608.f, -8388608.f, 8388607.f);
                ((int32_t *)out)[j + 1u] = (int32_t)clampf(or_ * 8388608.f, -8388608.f, 8388607.f);
            } else {
                ((int16_t *)out)[j] = (int16_t)clampf(ol * 32768.f, -32768.f, 32767.f);
                ((int16_t *)out)[j + 1u] = (int16_t)clampf(or_ * 32768.f, -32768.f, 32767.f);
            }
        } else if (s24) {
            ((int32_t *)out)[j] = float_to_s24_le(ol);
            ((int32_t *)out)[j + 1u] = float_to_s24_le(or_);
        } else {
            ((int16_t *)out)[j] = float_to_s16(ol);
            ((int16_t *)out)[j + 1u] = float_to_s16(or_);
        }
        pos = (pos + 1u) & AVH_DAP_HAAS_BUF_MASK;
    }
    dsp->haas_pos = pos;
}

void avh_dap_dsp_process_s16(avh_dap_dsp_t *dsp, const int16_t *in, int16_t *out, size_t frames) {
    process_pcm(dsp, in, out, frames, false);
}

void avh_dap_dsp_process_s24_le(avh_dap_dsp_t *dsp, const int32_t *in, int32_t *out, size_t frames) {
    process_pcm(dsp, in, out, frames, true);
}

void avh_dap_dsp_save_ckpt(const avh_dap_dsp_t *dsp, avh_dap_dsp_ckpt_t *ckpt, size_t frames) {
    if (!dsp || !ckpt) return;
    ckpt->cur       = dsp->cur;
    ckpt->xfade_rem = dsp->xfade_rem;
    ckpt->haas_pos  = dsp->haas_pos;
    ckpt->aligned_valid = dsp->aligned_valid;
    if (AVH_UNLIKELY(dsp->xfade_rem > 0u)) {
        ckpt->prev     = dsp->prev;
        ckpt->has_prev = 1u;
    } else {
        ckpt->has_prev = 0u;
    }

    if (dsp->cur.haas_active && frames > 0u) {
        uint32_t n = (frames > AVH_DAP_CHUNK_FRAMES) ? AVH_DAP_CHUNK_FRAMES : (uint32_t)frames;
        uint32_t pos = dsp->haas_pos & AVH_DAP_HAAS_BUF_MASK;
        uint32_t first = AVH_DAP_HAAS_BUF_LEN - pos;
        if (first > n) first = n;
        uint32_t second = n - first;

        memcpy(ckpt->haas_side_saved, &dsp->haas_side_ring[pos], first * sizeof(float));
        memcpy(ckpt->haas_mid_saved,  &dsp->haas_mid_ring[pos],  first * sizeof(float));
        if (second > 0u) {
            memcpy(ckpt->haas_side_saved + first, &dsp->haas_side_ring[0], second * sizeof(float));
            memcpy(ckpt->haas_mid_saved  + first, &dsp->haas_mid_ring[0],  second * sizeof(float));
        }
        ckpt->haas_saved_len = n;
    } else {
        ckpt->haas_saved_len = 0u;
    }
}

void avh_dap_dsp_restore_ckpt(avh_dap_dsp_t *dsp, const avh_dap_dsp_ckpt_t *ckpt) {
    if (!dsp || !ckpt) return;
    dsp->cur       = ckpt->cur;
    dsp->xfade_rem = ckpt->xfade_rem;
    dsp->haas_pos  = ckpt->haas_pos;
    dsp->aligned_valid = ckpt->aligned_valid;
    if (AVH_UNLIKELY(ckpt->has_prev != 0u)) {
        dsp->prev = ckpt->prev;
    }

    uint32_t n = ckpt->haas_saved_len;
    if (n > 0u) {
        uint32_t pos = ckpt->haas_pos & AVH_DAP_HAAS_BUF_MASK;
        uint32_t first = AVH_DAP_HAAS_BUF_LEN - pos;
        if (first > n) first = n;
        uint32_t second = n - first;

        memcpy(&dsp->haas_side_ring[pos], ckpt->haas_side_saved, first * sizeof(float));
        memcpy(&dsp->haas_mid_ring[pos],  ckpt->haas_mid_saved,  first * sizeof(float));
        if (second > 0u) {
            memcpy(&dsp->haas_side_ring[0], ckpt->haas_side_saved + first, second * sizeof(float));
            memcpy(&dsp->haas_mid_ring[0],  ckpt->haas_mid_saved  + first, second * sizeof(float));
        }
    }
}
