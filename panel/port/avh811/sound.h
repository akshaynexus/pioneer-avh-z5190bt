/* Bounded native EQ, Subwoofer, Stage and Tone bridge for AVH-Z5190BT India 8.11.
 *
 * Uses only normal Task-31 UI service entry points verified in CVJ2791-G.avh
 * (AVH file offset + 0x200fe600 = controller VMA). Never writes hardware
 * registers directly, never adjusts master volume, mute, attenuation, SLA,
 * or speaker mute, and never pushes defaults on startup before a user edit.
 *
 * Hybrid typed seeding + merge-on-dispatch:
 *   - On OPEN, controller calls avh_sound_request_seed().
 *   - On Task 31 (visible, idle, no active input, !avh_sound_pending()),
 *     controller calls avh_sound_read_stock(&seed) (also before accepting a
 *     newly queued contact). Double-read consistency rejects torn/mid-read
 *     changes, uninitialized 0 sentinels, and contradictory states.
 *   - When avh_sound_read_stock() returns 1, controller runs
 *     avh_sound_seed(&seed) inside avh_call() on the private Rust stack,
 *     seeding active Custom1/Custom2 gains and global subwoofer settings into
 *     Rust without outbound commands and syncing the baseline.
 *   - On user edits, avh_sound_capture() reads the typed 24-byte snapshot
 *     with per-action intent. Pure A/B switches send only 46/47 and trigger
 *     re-seeding of the confirmed slot. Partial EQ edits merge ONLY edited
 *     bands onto fresh, stable live stock bands (preserving unedited user
 *     bands). Confirm the changed gains before merging another curve.
 *     Cutoff-only edits preserve live stock slope (-6..-36 dB/oct).
 *     Slope-only edits preserve live stock cutoff. Explicit bulk actions
 *     (Flatten, Recipe, Copy, Load, Reset) send full curves as intended.
 *   - Tone uses a separate 8-byte snapshot. Only editable, explicit tone
 *     edits queue a request. Wait for exact stock feedback before the next
 *     tone request, then reconcile the UI without sending more commands.
 *
 * Required 33 linker symbols in controller.ld (India 8.11 CVJ2791-G):
 *   stock_audio_value         = 0x203845e8;  (AVH 0x285fe8, cmd 0x2e direct)
 *   stock_audio_cmd           = 0x20384660;  (AVH 0x286060, cmd 0x2d key/mode)
 *   stock_audio_can_eq        = 0x205c7d84;  (AVH 0x4c9784, GEQ edit guard)
 *   stock_audio_level_blocked = 0x2051d118;  (AVH 0x41eb18, level edit guard)
 *   stock_speaker_mode        = 0x20383d40;  (AVH 0x285740, 1=Std 2=Net)
 *   stock_eq_preset           = 0x203841ec;  (AVH 0x285bec, 11=C1 12=C2)
 *   stock_sub_enabled         = 0x20384204;  (AVH 0x285c04, 1=Off 2=On)
 *   stock_sub_level           = 0x20383d58;  (AVH 0x285758, -24..+10 dB)
 *   stock_sub_cutoff          = 0x20383dd0;  (AVH 0x2857d0, 1..11 = 25..250 Hz)
 *   stock_sub_slope           = 0x20383e60;  (AVH 0x285860, 2..7 = -6..-36 dB/oct)
 *   stock_sub_phase           = 0x20383ef0;  (AVH 0x2858f0, 1=Norm 2=Rev)
 *   stock_eq_band_0..12       = 0x203841bc - idx*0x18 .. 0x2038409c
 *                               (AVH 0x285bbc..0x285a9c, signed -12..+12 dB)
 *   stock_balance             = 0x20384704;  (AVH 0x286104, -25..+25 -L/+R)
 *   stock_fader               = 0x20384738;  (AVH 0x286138, -25..+25 +F/-R)
 *   stock_rear_out            = 0x20383fb0;  (AVH 0x2859b0, 1=Full 2=Sub)
 *   stock_stage_ready         = 0x2038445c;  (AVH 0x285e5c, 1|2=audio status ready)
 *   stock_audio_can_stage     = 0x20517608;  (AVH 0x419008, *out=1 editable)
 *   stock_bass_boost          = 0x2038442c;  (AVH 0x285e2c, 0..6)
 *   stock_loudness_level      = 0x20384444;  (AVH 0x285e44, 1..3 when ready=2)
 *   stock_auto_level          = 0x20383fc8;  (AVH 0x2859c8, 1..3)
 *   stock_retriever           = 0x20384028;  (AVH 0x285a28, 1..3)
 */
#ifndef AVH811_SOUND_H
#define AVH811_SOUND_H

#include "../material_home.h"

#define AVH_SOUND_SEED_API 1
#define AVH_SOUND_STAGE_API 1
#define AVH_SOUND_TONE_API 1

/* Per-action intent flags exported by material_native_sound(). */
enum {
    AVH_INTENT_EQ_PARTIAL  = 1u << 0,
    AVH_INTENT_EQ_BULK     = 1u << 1,
    AVH_INTENT_SLOT_SWITCH = 1u << 2,
    AVH_INTENT_SUB_EN      = 1u << 3,
    AVH_INTENT_SUB_CUTOFF  = 1u << 4,
    AVH_INTENT_SUB_SLOPE   = 1u << 5,
    AVH_INTENT_SUB_PHASE   = 1u << 6,
    AVH_INTENT_SUB_LEVEL   = 1u << 7,
    AVH_INTENT_UNDO        = 1u << 8
};

/* Seed validity flags shared with material_native_seed(). */
enum {
    AVH_SEED_HAS_EQ      = 1u << 0,
    AVH_SEED_SELECT_SLOT = 1u << 1,
    AVH_SEED_HAS_SUB_EN  = 1u << 2,
    AVH_SEED_HAS_CUTOFF  = 1u << 3,
    AVH_SEED_HAS_SLOPE   = 1u << 4,
    AVH_SEED_HAS_PHASE   = 1u << 5,
    AVH_SEED_HAS_LEVEL   = 1u << 6,
    AVH_SEED_EQ_ONLY     = 1u << 7
};

/* Exact 24-byte C layout matching NativeSound in panel/src/home/native_sound.rs. */
struct avh_sound_snap {
    int8_t gains[13];
    uint8_t slot;        /* 0 = Preset A (Custom1), 1 = Preset B (Custom2) */
    uint8_t sub_enabled; /* 0 = Off, 1 = On */
    uint8_t cutoff;      /* 0..10 -> 25..250 Hz */
    uint8_t lp_order;    /* 0 = -12 dB/oct (wire 2), 1 = -24 dB/oct (wire 4) */
    uint8_t reversed;    /* 0 = Normal, 1 = Reverse */
    int8_t sub_db;       /* -24..+10 dB */
    uint8_t _pad;        /* 0 */
    uint16_t eq_mask;    /* bits 0..12 = edited bands (0x1fff for bulk) */
    uint16_t intent;     /* AVH_INTENT_* bitmask */
};
_Static_assert(sizeof(struct avh_sound_snap) == 24, "24-byte native sound snapshot");

/* Exact 21-byte C layout matching NativeSoundSeed in panel/src/home/native_sound.rs.
 * Opaque to controller.c; produced by avh_sound_read_stock() on Task 31 and
 * consumed by avh_sound_seed() inside avh_call(). */
struct avh_sound_seed {
    int8_t gains[13];
    uint8_t flags;       /* AVH_SEED_* bitmask; non-zero */
    uint8_t eq_slot;     /* 0 = Custom1/A, 1 = Custom2/B */
    uint8_t sub_enabled; /* 0 = Off, 1 = On */
    uint8_t cutoff;      /* 0..10 -> 25..250 Hz */
    uint8_t lp_order;    /* 0 = -12 dB/oct, 1 = -24 dB/oct */
    uint8_t reversed;    /* 0 = Normal, 1 = Reverse */
    int8_t sub_db;       /* -24..+10 dB */
    uint8_t observe;     /* internal observation mask for sound.h */
};
_Static_assert(sizeof(struct avh_sound_seed) == 21, "21-byte native sound seed");

/* Additive stage intent flags exported by material_native_stage(). */
enum {
    AVH_STAGE_INTENT_BALANCE = 1u << 0,
    AVH_STAGE_INTENT_FADER   = 1u << 1,
    AVH_STAGE_INTENT_CENTER  = 1u << 2
};

/* Additive stage seed/availability flags shared with material_native_stage_seed(). */
enum {
    AVH_STAGE_SEED_READY       = 1u << 0,
    AVH_STAGE_SEED_EDITABLE    = 1u << 1,
    AVH_STAGE_SEED_FADER_AVAIL = 1u << 2,
    AVH_STAGE_SEED_HAS_BALANCE = 1u << 3,
    AVH_STAGE_SEED_HAS_FADER   = 1u << 4,
    AVH_STAGE_SEED_BAL_OOR     = 1u << 5,
    AVH_STAGE_SEED_FAD_OOR     = 1u << 6,
    AVH_STAGE_SEED_REAR_SUB    = 1u << 7
};

/* Exact 4-byte additive C layout matching NativeStage in native_sound.rs. */
struct avh_stage_snap {
    int8_t balance; /* -15..+15 (- Left, + Right) */
    int8_t fader;   /* -15..+15 (- Front, + Rear) */
    uint8_t intent; /* AVH_STAGE_INTENT_* */
    uint8_t _pad;   /* 0 */
};
_Static_assert(sizeof(struct avh_stage_snap) == 4, "4-byte native stage snapshot");

/* Exact 4-byte additive C layout matching NativeStageSeed in native_sound.rs. */
struct avh_stage_seed {
    int8_t balance; /* -15..+15 (valid iff AVH_STAGE_SEED_HAS_BALANCE) */
    int8_t fader;   /* -15..+15 (valid iff AVH_STAGE_SEED_HAS_FADER; Material polarity) */
    uint8_t flags;  /* AVH_STAGE_SEED_* */
    uint8_t _pad;   /* 0 */
};
_Static_assert(sizeof(struct avh_stage_seed) == 4, "4-byte native stage seed");

/* The first four bytes are indexed in mask order. A zero valid mask
 * explicitly clears availability. Only a snapshot can carry intent. */
struct avh_tone {
    uint8_t boost, loudness, leveler, retriever;
    uint8_t valid, editable, intent, reserved;
};
_Static_assert(sizeof(struct avh_tone) == 8, "8-byte native tone snapshot/seed");
extern int32_t material_native_tone(uint32_t revision, uint32_t sound_revision,
                                    struct avh_tone *dst, size_t bytes);
extern int32_t material_native_tone_seed(const struct avh_tone *src, size_t bytes);

extern int32_t material_native_sound(uint32_t revision, uint32_t sound_revision,
                                     struct avh_sound_snap *dest, size_t bytes);
extern int32_t material_native_seed(const struct avh_sound_seed *src, size_t bytes);
extern int32_t material_native_stage(uint32_t revision, uint32_t sound_revision,
                                     struct avh_stage_snap *dest, size_t bytes);
extern int32_t material_native_stage_seed(const struct avh_stage_seed *src, size_t bytes);

extern int32_t stock_spk_level_fl(void);
extern int32_t stock_spk_level_fr(void);
extern int32_t stock_spk_level_rl(void);
extern int32_t stock_spk_level_rr(void);
extern uint32_t stock_listen_pos(void);
extern uint32_t stock_ta_mode(void);
extern int32_t stock_sla_level(void);
extern uint32_t stock_autoeq_enabled(void);
extern uint32_t stock_autoeq_mic(void);
extern uint32_t stock_autoeq_measured(void);
extern uint32_t stock_autoeq_status(void);
extern uint32_t stock_parking_brake(void);
extern uint32_t stock_audio_value(uint8_t sub_id, uint8_t len, const uint8_t *payload,
                                  uint8_t flag);
extern uint32_t stock_audio_cmd(uint8_t cmd_id, uint8_t flag);
extern uint32_t stock_audio_can_eq(void);
extern uint32_t stock_audio_level_blocked(void);
extern uint32_t stock_speaker_mode(void);
extern uint32_t stock_eq_preset(void);
extern uint32_t stock_sub_enabled(void);
extern int32_t stock_sub_level(void);
extern uint32_t stock_sub_cutoff(void);
extern uint32_t stock_sub_slope(void);
extern uint32_t stock_sub_phase(void);
extern int32_t stock_eq_band_0(void);
extern int32_t stock_eq_band_1(void);
extern int32_t stock_eq_band_2(void);
extern int32_t stock_eq_band_3(void);
extern int32_t stock_eq_band_4(void);
extern int32_t stock_eq_band_5(void);
extern int32_t stock_eq_band_6(void);
extern int32_t stock_eq_band_7(void);
extern int32_t stock_eq_band_8(void);
extern int32_t stock_eq_band_9(void);
extern int32_t stock_eq_band_10(void);
extern int32_t stock_eq_band_11(void);
extern int32_t stock_eq_band_12(void);
extern int32_t stock_balance(void);
extern int32_t stock_fader(void);
extern uint32_t stock_rear_out(void);
extern uint32_t stock_stage_ready(void);
extern int32_t stock_audio_can_stage(uint32_t *allowed);
extern uint32_t stock_bass_boost(void);
extern uint32_t stock_loudness_level(void);
extern uint32_t stock_auto_level(void);
extern uint32_t stock_retriever(void);

enum {
    AVH_SOUND_PACE_MS = 80u,
    AVH_SOUND_DEADLINE_MS = 4000u,
    AVH_SOUND_MAX_LEVEL_STEPS = 34u, /* Max span -24..+10 dB = 34 steps. */

    /* Verified stock ring buffer (0x2df184 / 0x2df22c): 34 slots * 292 bytes. */
    AVH_SOUND_RING_BASE = 0xa0cbf3e8u,
    AVH_SOUND_RING_IDX = 0xa0469430u,
    AVH_SOUND_RING_SLOTS = 34u,
    AVH_SOUND_RING_STRIDE = 292u,

    /* Verified stock cmd 0x2d (286060) IDs (no volume/mute/default IDs). */
    AVH_CMD_SUB_ON = 31u,
    AVH_CMD_SUB_OFF = 32u,
    AVH_CMD_EQ_CUSTOM1 = 46u,
    AVH_CMD_EQ_CUSTOM2 = 47u,

    /* Verified stock cmd 0x2e (285fe8) sub-IDs. */
    AVH_VAL_STAGE = 0u,
    AVH_VAL_GEQ_13BAND = 1u,
    AVH_VAL_CROSSOVER = 2u,
    AVH_VAL_SPEAKER_STEP = 3u,
    AVH_VAL_SLA = 6u,
    AVH_VAL_BASS_BOOST = 7u,

    /* Verified stock readback constants. */
    AVH_MODE_STANDARD = 1u,
    AVH_MODE_NETWORK = 2u,
    AVH_REAR_OUT_FULL = 1u,
    AVH_REAR_OUT_SUB = 2u,
    AVH_SUB_STATE_OFF = 1u,
    AVH_SUB_STATE_ON = 2u,
    AVH_EQ_PRESET_CUSTOM1 = 11u,
    AVH_EQ_PRESET_CUSTOM2 = 12u,
    AVH_EQ_BAND_MASK_ALL = 0x1fffu,

    /* Dirty bitmask for user-initiated sound changes. */
    AVH_SOUND_DIRTY_EQ_SWITCH = 1u << 0,
    AVH_SOUND_DIRTY_EQ_BANDS  = 1u << 1,
    AVH_SOUND_DIRTY_SUB_EN    = 1u << 2,
    AVH_SOUND_DIRTY_SUB_CUTOFF = 1u << 3,
    AVH_SOUND_DIRTY_SUB_SLOPE  = 1u << 4,
    AVH_SOUND_DIRTY_SUB_PHASE  = 1u << 5,
    AVH_SOUND_DIRTY_SUB_LEVEL  = 1u << 6,

    /* Internal seed observation & late-edit protection masks. */
    AVH_OBS_EQ         = 1u << 0,
    AVH_OBS_SUB        = 1u << 1,
    AVH_OBS_RESEED_EQ  = 1u << 2,
    AVH_OBS_COMPANION_ONLY = 1u << 3,

    /* Companion stage dirty & edit tracking masks (appended state). */
    AVH_STAGE_DIRTY_BAL    = 1u << 0,
    AVH_STAGE_DIRTY_FAD    = 1u << 1,
    AVH_STAGE_DIRTY_CENTER = 1u << 2,
    AVH_STAGE_EDIT_BAL     = 1u << 0,
    AVH_STAGE_EDIT_FAD     = 1u << 1,
    AVH_STAGE_WAIT_UNLOCK  = 2u, /* stage_seed_requested after a locked seed */

    AVH_EDIT_EQ_A       = 1u << 0,
    AVH_EDIT_EQ_B       = 1u << 1,
    AVH_EDIT_SLOT       = 1u << 2,
    AVH_EDIT_SUB_EN     = 1u << 3,
    AVH_EDIT_SUB_CUTOFF = 1u << 4,
    AVH_EDIT_SUB_SLOPE  = 1u << 5,
    AVH_EDIT_SUB_PHASE  = 1u << 6,
    AVH_EDIT_SUB_LEVEL  = 1u << 7
};

struct avh_sound_live_eq {
    uint32_t preset;
    int32_t gains[13];
};

struct avh_sound_live_sub {
    uint32_t mode;
    uint32_t sub_en;
    uint32_t cutoff;
    uint32_t slope;
    uint32_t phase;
    int32_t level;
};

struct avh_sound_live_stage {
    uint32_t ready;
    uint32_t mode;
    uint32_t rear_out;
    int32_t fader;
    int32_t balance;
};

struct avh_tone_bridge {
    uint32_t since;
    struct avh_tone live, staged;
    uint8_t target[4];
    uint8_t mode, staged_mode, staged_valid, refresh;
    uint8_t dirty, awaiting, sent, timed;
};

struct avh_sound_bridge {
    uint32_t last_sound_rev;
    uint32_t last_sent_ms;
    uint32_t deadline_start_ms;
    uint16_t eq_band_mask;
    uint8_t has_baseline;
    uint8_t has_sent;
    uint8_t has_deadline;
    uint8_t dirty;
    uint8_t eq_band;
    uint8_t eq_bulk;
    uint8_t eq_switch_sent;
    uint8_t sub_en_sent;
    uint8_t sub_mode_locked;
    uint8_t level_awaiting;
    uint8_t level_steps;
    uint8_t level_budget;
    int8_t level_last_cur;
    int8_t level_last_dir;
    uint8_t seed_requested;
    uint8_t observed_open;
    uint8_t edited_since_open;
    uint8_t eq_reseed_pending;
    uint8_t eq_reseed_slot;
    /* target is also the previous Material snapshot for the next diff.
     * Use the former duplicate snapshot's space for stock feedback. */
    uint8_t eq_awaiting;
    uint8_t eq_feedback[13];
    uint8_t level_reseed;
    uint32_t eq_sent_ms;
    uint32_t level_sent_ms;
    struct avh_sound_snap target;
    uint8_t stage_dirty;
    uint8_t stage_seed_requested;
    uint8_t stage_seed_staged_valid;
    uint8_t stage_edited_since_open;
    struct avh_stage_snap stage_target;
    struct avh_stage_seed stage_seed_staged;
    struct avh_tone_bridge tone;
};
_Static_assert(sizeof(struct avh_sound_bridge) <= 128, "sound bridge RAM budget");

static struct avh_sound_bridge avh_sound_state;

#ifndef AVH_SOUND_QUEUE_READY
static int avh_sound_queue_ready(void) {
    uint8_t idx = *(volatile const uint8_t *)(uintptr_t)AVH_SOUND_RING_IDX;
    if (idx >= AVH_SOUND_RING_SLOTS)
        return 0;
    uintptr_t slot = (uintptr_t)AVH_SOUND_RING_BASE + (uintptr_t)idx * AVH_SOUND_RING_STRIDE;
    return *(volatile const uint8_t *)slot == 0u;
}
#else
static int avh_sound_queue_ready(void) { return AVH_SOUND_QUEUE_READY(); }
#endif

/* Keep fixed-size 13-band loops compact on the ARM controller. */
#ifdef __clang__
#define AVH_SOUND_LOOP _Pragma("clang loop unroll(disable)")
#else
#define AVH_SOUND_LOOP
#endif

static void avh_sound_copy_snap(struct avh_sound_snap *dst, const struct avh_sound_snap *src) {
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i)
        dst->gains[i] = src->gains[i];
    dst->slot = src->slot;
    dst->sub_enabled = src->sub_enabled;
    dst->cutoff = src->cutoff;
    dst->lp_order = src->lp_order;
    dst->reversed = src->reversed;
    dst->sub_db = src->sub_db;
    dst->_pad = 0u;
    dst->eq_mask = src->eq_mask;
    dst->intent = src->intent;
}

static int avh_sound_gain_valid(int32_t g) {
    return g >= -12 && g <= 12 && (g & 1) == 0;
}

static int avh_sound_snap_valid(const struct avh_sound_snap *s) {
    if (s->slot > 1u || s->sub_enabled > 1u || s->cutoff > 10u || s->lp_order > 1u ||
        s->reversed > 1u || s->sub_db < -24 || s->sub_db > 10 || s->_pad != 0u ||
        (s->eq_mask & (uint16_t)~AVH_EQ_BAND_MASK_ALL) != 0u)
        return 0;
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i) {
        if (!avh_sound_gain_valid((int32_t)s->gains[i]))
            return 0;
    }
    return 1;
}

static uint8_t avh_sound_first_band(uint16_t mask, uint8_t fallback) {
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i) {
        if (mask & (uint16_t)(1u << i))
            return (uint8_t)i;
    }
    return fallback < 13u ? fallback : 0u;
}

static void avh_sound_read_eq_once(struct avh_sound_live_eq *out) {
    out->preset = stock_eq_preset();
    out->gains[0] = stock_eq_band_0();
    out->gains[1] = stock_eq_band_1();
    out->gains[2] = stock_eq_band_2();
    out->gains[3] = stock_eq_band_3();
    out->gains[4] = stock_eq_band_4();
    out->gains[5] = stock_eq_band_5();
    out->gains[6] = stock_eq_band_6();
    out->gains[7] = stock_eq_band_7();
    out->gains[8] = stock_eq_band_8();
    out->gains[9] = stock_eq_band_9();
    out->gains[10] = stock_eq_band_10();
    out->gains[11] = stock_eq_band_11();
    out->gains[12] = stock_eq_band_12();
}

/* Double-read consistency check to reject torn/mid-read stsmng buffer swaps. */
static int avh_sound_read_live_eq(struct avh_sound_live_eq *out) {
    struct avh_sound_live_eq a, b;
    avh_sound_read_eq_once(&a);
    avh_sound_read_eq_once(&b);
    if (a.preset != b.preset)
        return 0;
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i) {
        if (a.gains[i] != b.gains[i])
            return 0;
    }
    *out = a;
    return 1;
}

static int avh_sound_live_eq_gains_valid(const struct avh_sound_live_eq *eq) {
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i) {
        if (!avh_sound_gain_valid(eq->gains[i]))
            return 0;
    }
    return 1;
}

static void avh_sound_read_sub_once(struct avh_sound_live_sub *out) {
    out->mode = stock_speaker_mode();
    out->sub_en = stock_sub_enabled();
    out->cutoff = stock_sub_cutoff();
    out->slope = stock_sub_slope();
    out->phase = stock_sub_phase();
    out->level = stock_sub_level();
}

static int avh_sound_read_live_sub(struct avh_sound_live_sub *out) {
    struct avh_sound_live_sub a, b;
    avh_sound_read_sub_once(&a);
    avh_sound_read_sub_once(&b);
    if (a.mode != b.mode || a.sub_en != b.sub_en || a.cutoff != b.cutoff ||
        a.slope != b.slope || a.phase != b.phase || a.level != b.level)
        return 0;
    *out = a;
    return 1;
}

static int avh_stage_snap_valid(const struct avh_stage_snap *s) {
    return s->_pad == 0u && s->balance >= -15 && s->balance <= 15 && s->fader >= -15 &&
           s->fader <= 15 &&
           (s->intent & (uint8_t)~(AVH_STAGE_INTENT_BALANCE | AVH_STAGE_INTENT_FADER |
                                   AVH_STAGE_INTENT_CENTER)) == 0u;
}

static int avh_stage_wire_valid(int32_t v) { return v >= -25 && v <= 25; }

static void avh_sound_read_stage_once(struct avh_sound_live_stage *out) {
    out->ready = stock_stage_ready();
    out->mode = stock_speaker_mode();
    out->rear_out = stock_rear_out();
    out->fader = stock_fader();
    out->balance = stock_balance();
}

static int avh_sound_read_live_stage(struct avh_sound_live_stage *out) {
    struct avh_sound_live_stage a, b;
    avh_sound_read_stage_once(&a);
    avh_sound_read_stage_once(&b);
    if (a.ready != b.ready || a.mode != b.mode || a.rear_out != b.rear_out ||
        a.fader != b.fader || a.balance != b.balance)
        return 0;
    *out = a;
    return 1;
}

static int avh_sound_stage_build_seed(struct avh_stage_seed *out) {
    struct avh_sound_live_stage st;
    if (!avh_sound_read_live_stage(&st))
        return 0;
    if ((st.ready != 1u && st.ready != 2u) ||
        (st.mode != AVH_MODE_STANDARD && st.mode != AVH_MODE_NETWORK))
        return 0;
    if (st.mode == AVH_MODE_STANDARD && st.rear_out != AVH_REAR_OUT_FULL &&
        st.rear_out != AVH_REAR_OUT_SUB)
        return 0;
    if (!avh_stage_wire_valid(st.balance) || !avh_stage_wire_valid(st.fader))
        return 0;

    uint32_t allowed = 0;
    (void)stock_audio_can_stage(&allowed);

    uint8_t flags = AVH_STAGE_SEED_READY;
    int8_t bal = 0;
    int8_t fad = 0;
    if (allowed == 1u)
        flags |= AVH_STAGE_SEED_EDITABLE;

    int fader_avail = (st.mode == AVH_MODE_STANDARD && st.rear_out == AVH_REAR_OUT_FULL);
    if (fader_avail)
        flags |= AVH_STAGE_SEED_FADER_AVAIL;
    else if (st.mode == AVH_MODE_STANDARD && st.rear_out == AVH_REAR_OUT_SUB)
        flags |= AVH_STAGE_SEED_REAR_SUB;

    if (!(avh_sound_state.stage_edited_since_open & AVH_STAGE_EDIT_BAL)) {
        if (st.balance >= -15 && st.balance <= 15) {
            bal = (int8_t)st.balance;
            flags |= AVH_STAGE_SEED_HAS_BALANCE;
        } else {
            flags |= AVH_STAGE_SEED_BAL_OOR;
        }
    }

    if (fader_avail && !(avh_sound_state.stage_edited_since_open & AVH_STAGE_EDIT_FAD)) {
        if (st.fader >= -15 && st.fader <= 15) {
            /* Material fader polarity is inverted vs Pioneer (-Front/+Rear vs +Front/-Rear). */
            fad = (int8_t)(-st.fader);
            flags |= AVH_STAGE_SEED_HAS_FADER;
        } else {
            flags |= AVH_STAGE_SEED_FAD_OOR;
        }
    }

    out->balance = bal;
    out->fader = fad;
    out->flags = flags;
    out->_pad = 0;
    return 1;
}

/* UI rows at AVH caf960, caf9cc, caf9f0, cafa14. The generic service
 * accepts wider ranges, so validate against the stock menu choices. */
static int avh_tone_valid(const struct avh_tone *t) {
    if (t->reserved || t->valid > 15u || (t->editable & ~t->valid) ||
        (t->intent & ~t->editable))
        return 0;
    return t->boost <= ((t->valid & 1u) ? 6u : 0u) &&
           t->loudness <= ((t->valid & 2u) ? 3u : 0u) &&
           t->leveler <= ((t->valid & 4u) ? 2u : 0u) &&
           t->retriever <= ((t->valid & 8u) ? 2u : 0u);
}

/* Stock 2da3dc..2da678 parser and 412d90..4131b8 display path. Check
 * full-width values before narrowing. The ready byte is also loudness
 * enable. Never turn a reserved mode or boot zero into an editable Off. */
static int avh_tone_read(struct avh_tone *out, uint8_t *mode) {
    uint32_t m = stock_speaker_mode(), ready = stock_stage_ready();
    uint32_t b = stock_bass_boost(), l = stock_loudness_level();
    uint32_t a = stock_auto_level(), r = stock_retriever();
    uint32_t allowed = 0;
    if ((m == AVH_MODE_STANDARD || m == AVH_MODE_NETWORK) && (ready == 1u || ready == 2u))
        (void)stock_audio_can_stage(&allowed);
    if (m != stock_speaker_mode() || ready != stock_stage_ready() ||
        b != stock_bass_boost() || l != stock_loudness_level() ||
        a != stock_auto_level() || r != stock_retriever())
        return 0;
    *out = (struct avh_tone){0};
    *mode = 0;
    if ((m != AVH_MODE_STANDARD && m != AVH_MODE_NETWORK) || (ready != 1u && ready != 2u))
        return 1;
    *mode = (uint8_t)m;
    if (b <= 6u) {
        out->boost = (uint8_t)b;
        out->valid |= 1u;
    }
    if (ready == 1u || (l >= 1u && l <= 3u)) {
        out->loudness = ready == 1u ? 0u : (uint8_t)l;
        out->valid |= 2u;
    }
    if (a >= 1u && a <= 3u) {
        out->leveler = (uint8_t)(a - 1u);
        out->valid |= 4u;
    }
    if (r >= 1u && r <= 3u) {
        out->retriever = (uint8_t)(r - 1u);
        out->valid |= 8u;
    }
    if (allowed == 1u)
        out->editable = out->valid;
    return 1;
}

static void avh_tone_cancel(void) {
    struct avh_tone_bridge *t = &avh_sound_state.tone;
    t->dirty = t->awaiting = t->timed = t->staged_valid = 0;
    t->refresh = 1;
}

static int avh_tone_equal(const struct avh_tone *a, const struct avh_tone *b) {
    return a->valid == b->valid && a->editable == b->editable && a->boost == b->boost &&
           a->loudness == b->loudness && a->leveler == b->leveler && a->retriever == b->retriever;
}

/* Poll only on idle reads. Send a seed to Rust once per actual change,
 * including permission loss/recovery and invalidation of an old frame. */
static int avh_tone_stage_seed(void) {
    struct avh_tone_bridge *t = &avh_sound_state.tone;
    t->staged_valid = 0;
    if (!avh_tone_read(&t->staged, &t->staged_mode))
        return 0;
    if (!t->mode && !t->staged_mode)
        return 0;
    if (!t->refresh && t->mode == t->staged_mode && avh_tone_equal(&t->live, &t->staged))
        return 0;
    t->staged_valid = 1;
    return 1;
}

static int avh_tone_capture(uint32_t revision, uint32_t sound_revision) {
    struct avh_tone_bridge *t = &avh_sound_state.tone;
    struct avh_tone snap;
    if (material_native_tone(revision, sound_revision, &snap, sizeof snap) != 0 ||
        !avh_tone_valid(&snap)) {
        avh_tone_cancel();
        return 0;
    }
    if (t->refresh || (snap.intent & ~t->live.editable))
        return 0;
    /* Idle seeding is suspended while work is pending. Remember the
     * Material view so only an actual discrepancy needs a seed on ACK. */
    t->staged_valid = 0;
    t->staged = snap;
    if (!snap.intent) {
        /* A newer sound revision without tone intent cannot replace
         * pending targets with profile, reset or undo values. */
        if (t->dirty || (!t->awaiting && !avh_tone_equal(&snap, &t->live)))
            avh_tone_cancel();
        return 0;
    }
    for (unsigned i = 0; i < 4; ++i) {
        if (snap.intent & (1u << i))
            t->target[i] = ((const unsigned char *)&snap)[i];
    }
    t->dirty |= snap.intent;
    return 1;
}

/* One absolute request at a time. An accepted queue entry is not an
 * acknowledgement. Wait for exact feedback, keeping any newer edit
 * separate from the value already sent. Never replay on denial/timeout. */
static int avh_tone_sync(uint32_t now, int may_send) {
    struct avh_tone_bridge *t = &avh_sound_state.tone;
    struct avh_tone cur;
    uint8_t mode;
    if (!t->timed) {
        t->since = now;
        t->timed = 1;
    }
    if (now - t->since >= AVH_SOUND_DEADLINE_MS || !avh_tone_read(&cur, &mode) ||
        mode != t->mode || ((t->dirty | t->awaiting) & ~cur.editable))
        goto resync;
    for (unsigned i = 0; i < 4; ++i) {
        uint8_t bit = (uint8_t)(1u << i);
        uint8_t actual = ((const unsigned char *)&cur)[i];
        uint8_t *prior = &((unsigned char *)&t->live)[i];
        if (t->awaiting == bit) {
            if (actual == *prior)
                return 0;
            if (actual != t->sent)
                goto resync;
            *prior = actual;
            t->awaiting = 0;
        }
        if (t->awaiting || !(t->dirty & bit))
            continue;
        uint8_t value = t->target[i];
        if (actual == value) {
            t->dirty &= (uint8_t)~bit;
            continue;
        }
        if (actual != *prior)
            goto resync; /* Another source changed this field since the edit. */
        if (!may_send || !avh_sound_queue_ready())
            return 0;
        /* Stock callbacks 40a1a0, 3ee3c8, 3ee368, 3ee308. Retriever
         * command IDs descend in UI order Off, Mode1, Mode2. */
        uint32_t ok;
        if (i == 0)
            ok = stock_audio_value(AVH_VAL_BASS_BOOST, 1u, &value, 0u);
        else {
            uint8_t cmd = (uint8_t)(i == 1 ? 17u + value : i == 2 ? 69u + value : 60u - value);
            ok = stock_audio_cmd(cmd, 0u);
        }
        if (ok != 1u)
            goto resync;
        t->dirty &= (uint8_t)~bit;
        t->awaiting = bit;
        t->sent = value;
        avh_sound_state.last_sent_ms = now;
        avh_sound_state.has_sent = 1;
        return 1;
    }
    if (t->dirty)
        return 0;
    if (avh_tone_equal(&cur, &t->live) && avh_tone_equal(&cur, &t->staged)) {
        t->timed = 0;
        return 0;
    }
resync:
    avh_tone_cancel();
    return 0;
}

static void avh_sound_cancel_eq(void) {
    avh_sound_state.dirty &= (uint8_t)~(AVH_SOUND_DIRTY_EQ_SWITCH | AVH_SOUND_DIRTY_EQ_BANDS);
    avh_sound_state.eq_band_mask = 0;
    avh_sound_state.eq_awaiting = 0;
    avh_sound_state.eq_bulk = 0;
    avh_sound_state.eq_switch_sent = 0;
    avh_sound_state.eq_reseed_pending = 0;
}

/* Share the reset code across the early and dispatch-time guards. */
__attribute__((noinline)) static void avh_sound_cancel_level(void) {
    avh_sound_state.dirty &= (uint8_t)~AVH_SOUND_DIRTY_SUB_LEVEL;
    avh_sound_state.level_awaiting = 0;
    avh_sound_state.level_steps = 0;
    avh_sound_state.level_budget = 0;
    avh_sound_state.level_reseed = 0;
    avh_sound_state.level_last_dir = 0;
    if (!(avh_sound_state.dirty &
          (AVH_SOUND_DIRTY_SUB_CUTOFF | AVH_SOUND_DIRTY_SUB_SLOPE | AVH_SOUND_DIRTY_SUB_PHASE)))
        avh_sound_state.sub_mode_locked = 0;
}

/* Permission loss invalidates the whole relative sequence, including Undo.
 * A previously accepted step may still appear in a later stock frame. Keep
 * only its starting value for readback, never its direction or target. */
static void avh_sound_reject_level(void) {
    if (!avh_sound_state.level_awaiting)
        avh_sound_state.level_last_cur = -25; /* No outstanding step. */
    avh_sound_cancel_level();
    avh_sound_state.level_reseed = 1;
}

static void avh_sound_resync_eq(void) {
    avh_sound_cancel_eq();
    avh_sound_state.eq_reseed_pending = 1;
    avh_sound_state.eq_reseed_slot = avh_sound_state.target.slot;
}

static void avh_sound_cancel_sub(void) {
    avh_sound_state.dirty &= (uint8_t)~(AVH_SOUND_DIRTY_SUB_EN | AVH_SOUND_DIRTY_SUB_CUTOFF |
                                        AVH_SOUND_DIRTY_SUB_SLOPE | AVH_SOUND_DIRTY_SUB_PHASE);
    avh_sound_state.sub_en_sent = 0;
    avh_sound_state.sub_mode_locked = 0;
    avh_sound_cancel_level();
}

static void avh_stage_resync(void) {
    avh_sound_state.stage_dirty = 0;
    avh_sound_state.stage_edited_since_open = 0;
    avh_sound_state.stage_seed_requested = 1u;
}

/* Clears all in-flight stock sync work without forgetting the Material baseline. */
static void avh_sound_cancel(void) {
    avh_tone_cancel();
    avh_sound_state.dirty = 0;
    if (avh_sound_state.stage_dirty)
        avh_stage_resync();
    avh_sound_state.stage_seed_staged_valid = 0;
    avh_sound_state.has_deadline = 0;
    avh_sound_cancel_eq();
    avh_sound_cancel_sub();
}

static int avh_sound_pending(void) {
    return avh_sound_state.dirty || avh_sound_state.eq_awaiting || avh_sound_state.stage_dirty ||
           avh_sound_state.tone.dirty || avh_sound_state.tone.awaiting;
}

/* Call on each new OPEN (visible ownership start) to request live stock seeding. */
static void avh_sound_request_seed(void) {
    avh_tone_cancel();
    avh_sound_state.seed_requested = 1u;
    avh_sound_state.observed_open = 0;
    avh_sound_state.edited_since_open = 0;
    avh_sound_state.level_reseed = 0;
    avh_sound_state.eq_reseed_pending = 0;
    avh_sound_state.stage_seed_requested = 1u;
    avh_sound_state.stage_seed_staged_valid = 0;
    avh_sound_state.stage_edited_since_open = 0;
}

/* Call on Task 31 with visible ownership, no active input, and !avh_sound_pending()
 * (also prior to accepting a newly queued contact if visible and not pressed).
 * Returns 1 only when a valid, stable seed needs to be applied via avh_sound_seed(). */
static int avh_sound_read_stock(struct avh_sound_seed *out) {
    if (!out)
        return 0;

    /* If a pure A/B slot switch was sent and has now confirmed on stock,
     * promote immediately to a slot curve re-seed before accepting new input. */
    if (avh_sound_state.dirty == AVH_SOUND_DIRTY_EQ_SWITCH && avh_sound_state.eq_switch_sent) {
        struct avh_sound_live_eq eq;
        uint32_t want = avh_sound_state.target.slot ? AVH_EQ_PRESET_CUSTOM2 : AVH_EQ_PRESET_CUSTOM1;
        if (avh_sound_read_live_eq(&eq) && eq.preset == want && avh_sound_live_eq_gains_valid(&eq)) {
            avh_sound_state.has_deadline = 0;
            avh_sound_resync_eq();
        } else {
            return 0;
        }
    }

    if (avh_sound_pending())
        return 0;
    avh_sound_state.stage_seed_staged_valid = 0;
    int companion = avh_tone_stage_seed();
    if (!companion && !avh_sound_state.eq_reseed_pending && !avh_sound_state.seed_requested &&
        !avh_sound_state.stage_seed_requested && !avh_sound_state.level_reseed)
        return 0;

    /* Zero output struct completely. */
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i)
        out->gains[i] = 0;
    out->flags = 0;
    out->eq_slot = 0;
    out->sub_enabled = 0;
    out->cutoff = 0;
    out->lp_order = 0;
    out->reversed = 0;
    out->sub_db = 0;
    out->observe = 0;

    /* Immediately restore a denied edit. While an accepted step still
     * reads as its old value, watch for late feedback without repainting.
     * Only publish a changed value after a stable full-width double read. */
    if (avh_sound_state.level_reseed) {
        const struct avh_sound_snap *t = &avh_sound_state.target;
        struct avh_sound_live_sub sub;
        int8_t prior = avh_sound_state.level_last_cur;
        if ((prior != t->sub_db || stock_sub_level() != prior) && avh_sound_read_live_sub(&sub) &&
            (sub.mode == AVH_MODE_STANDARD || sub.mode == AVH_MODE_NETWORK) &&
            sub.sub_en == AVH_SUB_STATE_ON && sub.level >= -24 && sub.level <= 10) {
            if (sub.level != t->sub_db) {
                out->sub_db = (int8_t)sub.level;
                out->flags = AVH_SEED_HAS_LEVEL;
                /* Rust treats a sub seed without slope as unlisted. Preserve
                 * a confirmed matching label, never replace a different edit. */
                if (sub.slope == 3u + 2u * t->lp_order) {
                    out->flags |= AVH_SEED_HAS_SLOPE;
                    out->lp_order = t->lp_order;
                }
                return 1;
            }
            if (sub.level != prior)
                avh_sound_state.level_reseed = 0;
        }
    }

    /* 1. After a switch or rejection, refresh only the confirmed Custom
     * slot. Missing feedback must not block independent tone/stage seeds. */
    if (avh_sound_state.eq_reseed_pending) {
        struct avh_sound_live_eq eq;
        uint32_t want =
            avh_sound_state.eq_reseed_slot ? AVH_EQ_PRESET_CUSTOM2 : AVH_EQ_PRESET_CUSTOM1;
        if (avh_sound_read_live_eq(&eq)) {
            if (eq.preset != want) {
                avh_sound_state.eq_reseed_pending = 0;
            } else if (avh_sound_live_eq_gains_valid(&eq)) {
                AVH_SOUND_LOOP
                for (unsigned i = 0; i < 13u; ++i)
                    out->gains[i] = (int8_t)eq.gains[i];
                out->eq_slot = avh_sound_state.eq_reseed_slot;
                out->flags = AVH_SEED_HAS_EQ | AVH_SEED_EQ_ONLY;
                out->observe = AVH_OBS_RESEED_EQ;
                return 1;
            }
        }
    }

    /* 2. Companion stage readback (staged for avh_sound_seed inside avh_call). */
    if (avh_sound_state.stage_seed_requested) {
        struct avh_stage_seed st_seed;
        /* After publishing a locked seed, watch for recovery without
         * repeatedly entering Rust or painting identical frames. */
        if (avh_sound_stage_build_seed(&st_seed) &&
            (avh_sound_state.stage_seed_requested != AVH_STAGE_WAIT_UNLOCK ||
             (st_seed.flags & AVH_STAGE_SEED_EDITABLE))) {
            avh_sound_state.stage_seed_staged = st_seed;
            avh_sound_state.stage_seed_staged_valid = 1u;
            companion = 1;
        }
    }

    if (!avh_sound_state.seed_requested) {
        if (!companion)
            return 0;
        out->flags = 0;
        out->observe = AVH_OBS_COMPANION_ONLY;
        return 1;
    }

    /* 3. Initial / OPEN / late stock EQ/Sub readback. Double-read both EQ and Sub together
     * so torn cross-field transitions are rejected conservatively. */
    struct avh_sound_live_eq eq_a, eq_b;
    struct avh_sound_live_sub sub_a, sub_b;
    avh_sound_read_eq_once(&eq_a);
    avh_sound_read_sub_once(&sub_a);
    avh_sound_read_eq_once(&eq_b);
    avh_sound_read_sub_once(&sub_b);
    if (eq_a.preset != eq_b.preset || sub_a.mode != sub_b.mode || sub_a.sub_en != sub_b.sub_en ||
        sub_a.cutoff != sub_b.cutoff || sub_a.slope != sub_b.slope || sub_a.phase != sub_b.phase ||
        sub_a.level != sub_b.level)
        return 0;
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i) {
        if (eq_a.gains[i] != eq_b.gains[i])
            return 0;
    }

    uint8_t flags = 0;
    uint8_t obs = 0;

    if (!(avh_sound_state.observed_open & AVH_OBS_EQ)) {
        if (eq_a.preset == AVH_EQ_PRESET_CUSTOM1 || eq_a.preset == AVH_EQ_PRESET_CUSTOM2) {
            if (avh_sound_live_eq_gains_valid(&eq_a)) {
                uint8_t slot = (eq_a.preset == AVH_EQ_PRESET_CUSTOM2) ? 1u : 0u;
                uint8_t edit_bit = slot ? AVH_EDIT_EQ_B : AVH_EDIT_EQ_A;
                obs |= AVH_OBS_EQ;
                if (!(avh_sound_state.edited_since_open & edit_bit)) {
                    AVH_SOUND_LOOP
                    for (unsigned i = 0; i < 13u; ++i)
                        out->gains[i] = (int8_t)eq_a.gains[i];
                    out->eq_slot = slot;
                    flags |= AVH_SEED_HAS_EQ;
                    if (!(avh_sound_state.edited_since_open &
                          (AVH_EDIT_SLOT | AVH_EDIT_EQ_A | AVH_EDIT_EQ_B)))
                        flags |= AVH_SEED_SELECT_SLOT;
                }
            }
        } else if (eq_a.preset >= 1u && eq_a.preset <= 13u) {
            /* Valid non-Custom stock preset: do not switch Pioneer or seed factory gains. */
            obs |= AVH_OBS_EQ;
        }
    }

    if (!(avh_sound_state.observed_open & AVH_OBS_SUB)) {
        if ((sub_a.mode == AVH_MODE_STANDARD || sub_a.mode == AVH_MODE_NETWORK) &&
            (sub_a.sub_en == AVH_SUB_STATE_OFF || sub_a.sub_en == AVH_SUB_STATE_ON)) {
            obs |= AVH_OBS_SUB;
            if (!(avh_sound_state.edited_since_open & AVH_EDIT_SUB_EN)) {
                out->sub_enabled = (sub_a.sub_en == AVH_SUB_STATE_ON) ? 1u : 0u;
                flags |= AVH_SEED_HAS_SUB_EN;
            }
            if (sub_a.cutoff >= 1u && sub_a.cutoff <= 11u &&
                !(avh_sound_state.edited_since_open & AVH_EDIT_SUB_CUTOFF)) {
                out->cutoff = (uint8_t)(sub_a.cutoff - 1u);
                flags |= AVH_SEED_HAS_CUTOFF;
            }
            /* Seed lp_order ONLY for Material-supported slopes: 3 (-12) or 5 (-24 dB/oct).
             * Unsupported stock slopes (-6/-18/-30/-36 = 2/4/6/7) stay untouched and are
             * preserved verbatim during cutoff-only edits. */
            if ((sub_a.slope == 3u || sub_a.slope == 5u) &&
                !(avh_sound_state.edited_since_open & AVH_EDIT_SUB_SLOPE)) {
                out->lp_order = (sub_a.slope == 5u) ? 1u : 0u;
                flags |= AVH_SEED_HAS_SLOPE;
            }
            if ((sub_a.phase == 1u || sub_a.phase == 2u) &&
                !(avh_sound_state.edited_since_open & AVH_EDIT_SUB_PHASE)) {
                out->reversed = (sub_a.phase == 2u) ? 1u : 0u;
                flags |= AVH_SEED_HAS_PHASE;
            }
            if (sub_a.level >= -24 && sub_a.level <= 10 &&
                !(avh_sound_state.edited_since_open & AVH_EDIT_SUB_LEVEL)) {
                out->sub_db = (int8_t)sub_a.level;
                flags |= AVH_SEED_HAS_LEVEL;
            }
        }
    }

    if (flags == 0u) {
        avh_sound_state.observed_open |= obs;
        if ((avh_sound_state.observed_open & (AVH_OBS_EQ | AVH_OBS_SUB)) ==
            (AVH_OBS_EQ | AVH_OBS_SUB))
            avh_sound_state.seed_requested = 0;
        if (companion) {
            out->flags = 0;
            out->observe = AVH_OBS_COMPANION_ONLY;
            return 1;
        }
        return 0;
    }

    out->flags = flags;
    out->observe = obs;
    return 1;
}

/* Call on the private Rust stack inside application() via avh_call().
 * Applies the validated stock readback to Rust without queuing outbound stock
 * writes and updates the local baseline so the next avh_sound_capture() is a no-op.
 * Returns 0, MATERIAL_FRAME, or a negative material_error. */
static int32_t avh_sound_seed(const struct avh_sound_seed *src) {
    if (!src)
        return MATERIAL_INVALID;
    struct avh_tone_bridge *tone = &avh_sound_state.tone;
    int companion_only = src->flags == 0u && src->observe == AVH_OBS_COMPANION_ONLY &&
                         (avh_sound_state.stage_seed_staged_valid || tone->staged_valid);
    if (src->flags == 0u && !companion_only)
        return MATERIAL_INVALID;

    int32_t rc = 0;
    if (src->flags != 0u) {
        rc = material_native_seed(src, sizeof *src);
        if (rc < 0)
            return rc;
        if ((src->flags & AVH_SEED_HAS_LEVEL) && src->sub_db != avh_sound_state.level_last_cur)
            avh_sound_state.level_reseed = 0;
    }

    if (avh_sound_state.stage_seed_staged_valid) {
        struct avh_stage_seed st_seed = avh_sound_state.stage_seed_staged;
        int32_t rc_st = material_native_stage_seed(&st_seed, sizeof st_seed);
        if (rc_st < 0) {
            if (companion_only && !tone->staged_valid)
                return rc_st;
        } else {
            avh_sound_state.stage_seed_staged_valid = 0;
            avh_sound_state.stage_seed_requested =
                (st_seed.flags & AVH_STAGE_SEED_EDITABLE) ? 0u : AVH_STAGE_WAIT_UNLOCK;
            if (rc_st == MATERIAL_FRAME)
                rc = MATERIAL_FRAME;
        }
    }

    if (tone->staged_valid) {
        int32_t rc_tone = material_native_tone_seed(&tone->staged, sizeof tone->staged);
        if (rc_tone < 0) {
            avh_tone_cancel();
            if (companion_only && rc == 0)
                return rc_tone;
        } else {
            tone->live = tone->staged;
            tone->mode = tone->staged_mode;
            tone->staged_valid = tone->refresh = 0;
            if (rc_tone == MATERIAL_FRAME)
                rc = MATERIAL_FRAME;
        }
    }

    struct material_info info;
    struct avh_sound_snap snap;
    struct avh_stage_snap st_snap;
    if (material_status(&info, sizeof info) == 0 &&
        material_native_sound(info.revision, info.sound_revision, &snap, sizeof snap) == 0 &&
        avh_sound_snap_valid(&snap)) {
        avh_sound_state.last_sound_rev = info.sound_revision;
        avh_sound_copy_snap(&avh_sound_state.target, &snap);
        avh_sound_state.has_baseline = 1u;
        if (material_native_stage(info.revision, info.sound_revision, &st_snap, sizeof st_snap) ==
                0 &&
            avh_stage_snap_valid(&st_snap)) {
            avh_sound_state.stage_target = st_snap;
        }
    }

    if (src->observe & AVH_OBS_RESEED_EQ) {
        avh_sound_state.eq_reseed_pending = 0;
    } else if (!companion_only) {
        avh_sound_state.observed_open |= (uint8_t)(src->observe & (AVH_OBS_EQ | AVH_OBS_SUB));
        if ((avh_sound_state.observed_open & (AVH_OBS_EQ | AVH_OBS_SUB)) ==
            (AVH_OBS_EQ | AVH_OBS_SUB))
            avh_sound_state.seed_requested = 0;
    }
    return rc;
}

/* Call inside avh_call() right after material_status() succeeds.
 * On first call, captures the Material baseline without queuing stock commands.
 * On subsequent sound_revision changes, uses per-action intent plus field diff
 * to queue only the edited parameter(s) without clobbering unedited bands,
 * inactive slots, or unsupported stock slopes. */
static int avh_sound_capture(uint32_t revision, uint32_t sound_revision) {
    if (!revision || !sound_revision)
        return 0;
    if (avh_sound_state.has_baseline && avh_sound_state.last_sound_rev == sound_revision)
        return 0;

    struct avh_sound_snap snap;
    struct avh_stage_snap st_snap;
    if (material_native_sound(revision, sound_revision, &snap, sizeof snap) != 0 ||
        !avh_sound_snap_valid(&snap))
        return -1;
    int have_stage =
        (material_native_stage(revision, sound_revision, &st_snap, sizeof st_snap) == 0 &&
         avh_stage_snap_valid(&st_snap));

    avh_sound_state.last_sound_rev = sound_revision;
    if (!avh_sound_state.has_baseline) {
        avh_sound_copy_snap(&avh_sound_state.target, &snap);
        if (have_stage) {
            avh_sound_state.stage_target = st_snap;
        }
        avh_sound_state.has_baseline = 1u;
        return 0;
    }

    const struct avh_sound_snap *prev = &avh_sound_state.target;
    uint16_t intent = snap.intent;
    uint8_t added = 0;

    /* Compute diff mask across all 13 bands (used for Undo / fallback diffing). */
    uint16_t diff_mask = 0;
    AVH_SOUND_LOOP
    for (unsigned i = 0; i < 13u; ++i) {
        if (snap.gains[i] != prev->gains[i])
            diff_mask |= (uint16_t)(1u << i);
    }

    int slot_changed = (snap.slot != prev->slot);
    int pure_slot_switch =
        ((intent & AVH_INTENT_SLOT_SWITCH) != 0u) &&
        ((intent & (AVH_INTENT_EQ_PARTIAL | AVH_INTENT_EQ_BULK | AVH_INTENT_UNDO |
                    AVH_INTENT_SUB_EN | AVH_INTENT_SUB_CUTOFF | AVH_INTENT_SUB_SLOPE |
                    AVH_INTENT_SUB_PHASE | AVH_INTENT_SUB_LEVEL)) == 0u);

    if (slot_changed) {
        avh_sound_cancel_eq();
        avh_sound_state.edited_since_open |= AVH_EDIT_SLOT;
        added |= AVH_SOUND_DIRTY_EQ_SWITCH;
    }

    if (!pure_slot_switch) {
        if ((intent & AVH_INTENT_EQ_BULK) != 0u) {
            avh_sound_state.edited_since_open |= snap.slot ? AVH_EDIT_EQ_B : AVH_EDIT_EQ_A;
            avh_sound_state.eq_band_mask = AVH_EQ_BAND_MASK_ALL;
            avh_sound_state.eq_bulk = 1u;
            avh_sound_state.eq_band = 0u;
            avh_sound_state.eq_reseed_pending = 0;
            added |= AVH_SOUND_DIRTY_EQ_BANDS;
        } else {
            uint16_t edit_mask = 0;
            if ((intent & AVH_INTENT_EQ_PARTIAL) != 0u)
                edit_mask |= (uint16_t)(snap.eq_mask & AVH_EQ_BAND_MASK_ALL);
            if ((intent & AVH_INTENT_UNDO) != 0u || intent == 0u)
                edit_mask |= diff_mask;
            if (edit_mask != 0u) {
                avh_sound_state.edited_since_open |= snap.slot ? AVH_EDIT_EQ_B : AVH_EDIT_EQ_A;
                avh_sound_state.eq_band_mask |= edit_mask;
                avh_sound_state.eq_band =
                    avh_sound_first_band(edit_mask, avh_sound_state.eq_band);
                avh_sound_state.eq_reseed_pending = 0;
                added |= AVH_SOUND_DIRTY_EQ_BANDS;
            }
        }

        if (snap.sub_enabled != prev->sub_enabled) {
            avh_sound_state.edited_since_open |= AVH_EDIT_SUB_EN;
            avh_sound_state.sub_en_sent = 0;
            avh_sound_state.sub_mode_locked = 0;
            added |= AVH_SOUND_DIRTY_SUB_EN;
            if (!snap.sub_enabled) {
                avh_sound_state.dirty &= (uint8_t)~(AVH_SOUND_DIRTY_SUB_CUTOFF |
                                                    AVH_SOUND_DIRTY_SUB_SLOPE |
                                                    AVH_SOUND_DIRTY_SUB_PHASE);
                avh_sound_cancel_level();
            }
        }

        if (snap.sub_enabled) {
            if (snap.cutoff != prev->cutoff || (intent & AVH_INTENT_SUB_CUTOFF) != 0u) {
                avh_sound_state.edited_since_open |= AVH_EDIT_SUB_CUTOFF;
                added |= AVH_SOUND_DIRTY_SUB_CUTOFF;
            }
            if (snap.lp_order != prev->lp_order || (intent & AVH_INTENT_SUB_SLOPE) != 0u) {
                avh_sound_state.edited_since_open |= AVH_EDIT_SUB_SLOPE;
                added |= AVH_SOUND_DIRTY_SUB_SLOPE;
            }
            if (snap.reversed != prev->reversed || (intent & AVH_INTENT_SUB_PHASE) != 0u) {
                avh_sound_state.edited_since_open |= AVH_EDIT_SUB_PHASE;
                added |= AVH_SOUND_DIRTY_SUB_PHASE;
            }
            if (snap.sub_db != prev->sub_db || (intent & AVH_INTENT_SUB_LEVEL) != 0u) {
                avh_sound_state.level_reseed = 0;
                avh_sound_state.edited_since_open |= AVH_EDIT_SUB_LEVEL;
                /* If a relative step is already awaiting fresh stock feedback, preserve
                 * level_awaiting/last_cur/last_dir so a second step is never sent early. */
                avh_sound_state.level_budget = 0;
                if (!avh_sound_state.level_awaiting)
                    avh_sound_state.level_steps = 0;
                added |= AVH_SOUND_DIRTY_SUB_LEVEL;
            }
        }
    }

    uint8_t stage_added = 0;
    if (have_stage) {
        /* Strictly gated on explicit stage edit intent (never on load/reset/OPEN). */
        if ((st_snap.intent & AVH_STAGE_INTENT_CENTER) != 0u) {
            avh_sound_state.stage_edited_since_open |= AVH_STAGE_EDIT_BAL | AVH_STAGE_EDIT_FAD;
            stage_added |= AVH_STAGE_DIRTY_CENTER;
        } else {
            if ((st_snap.intent & AVH_STAGE_INTENT_BALANCE) != 0u) {
                avh_sound_state.stage_edited_since_open |= AVH_STAGE_EDIT_BAL;
                stage_added |= AVH_STAGE_DIRTY_BAL;
            }
            if ((st_snap.intent & AVH_STAGE_INTENT_FADER) != 0u) {
                avh_sound_state.stage_edited_since_open |= AVH_STAGE_EDIT_FAD;
                stage_added |= AVH_STAGE_DIRTY_FAD;
            }
        }
        avh_sound_state.stage_target = st_snap;
    }

    int tone_added = avh_tone_capture(revision, sound_revision);
    avh_sound_copy_snap(&avh_sound_state.target, &snap);
    if (added || stage_added || tone_added) {
        avh_sound_state.dirty |= added;
        avh_sound_state.stage_dirty |= stage_added;
        avh_sound_state.has_deadline = 0;
    }
    return (added || stage_added || tone_added) ? 1 : 0;
}

/* Every EQ packet replaces the whole curve. Until all changes in the
 * previous packet appear on stock, a new merge could undo them. For each
 * changed band save two 0..12 indices (old high nibble, sent low nibble).
 * Zero marks unchanged bands, which always come from the latest read. */
static int avh_sound_sync_eq(uint32_t now, int may_send) {
    struct avh_sound_bridge *s = &avh_sound_state;
    const struct avh_sound_snap *t = &s->target;
    uint32_t want = t->slot ? AVH_EQ_PRESET_CUSTOM2 : AVH_EQ_PRESET_CUSTOM1;
    if (stock_audio_can_eq() != 1u ||
        (s->eq_awaiting && now - s->eq_sent_ms >= AVH_SOUND_DEADLINE_MS))
        goto reseed;
    if (!may_send && !s->eq_awaiting)
        return 0;

    struct avh_sound_live_eq eq;
    if (!avh_sound_read_live_eq(&eq))
        return 0;
    if (eq.preset != want) {
        if (s->eq_awaiting) {
            avh_sound_cancel_eq(); /* Independent preset change. */
            return 0;
        }
        if (eq.preset < 1u || eq.preset > 13u || s->eq_switch_sent)
            return 0;
        if (stock_audio_cmd(t->slot ? AVH_CMD_EQ_CUSTOM2 : AVH_CMD_EQ_CUSTOM1, 0u) != 1u) {
            avh_sound_cancel_eq();
            return 0;
        }
        s->eq_switch_sent = 1;
    } else {
        if (!avh_sound_live_eq_gains_valid(&eq))
            return 0;
        if (s->eq_awaiting) {
            int stale = 0;
            AVH_SOUND_LOOP
            for (unsigned i = 0; i < 13u; ++i) {
                uint8_t pair = s->eq_feedback[i];
                if (!pair)
                    continue;
                unsigned actual = (unsigned)(eq.gains[i] + 12) >> 1;
                if (actual == (pair & 15u))
                    continue;
                if (actual != (unsigned)(pair >> 4))
                    goto reseed; /* External change, even if other bands are stale. */
                stale = 1;
            }
            if (stale)
                return 0;
            s->eq_awaiting = 0;
            if (!may_send || !(s->dirty & AVH_SOUND_DIRTY_EQ_BANDS))
                return 0;
        }
        if (!(s->dirty & AVH_SOUND_DIRTY_EQ_BANDS))
            goto reseed; /* Pure switch confirmed. */

        uint8_t payload[14];
        uint16_t mask = s->eq_band_mask;
        AVH_SOUND_LOOP
        for (unsigned i = 0; i < 13u; ++i) {
            int32_t old = eq.gains[i];
            int32_t gain = (mask & (1u << i)) ? t->gains[i] : old;
            payload[i] = (uint8_t)gain;
            s->eq_feedback[i] = old == gain ? 0u :
                (uint8_t)(((old + 12) >> 1) << 4 | ((gain + 12) >> 1));
        }
        payload[13] = s->eq_bulk ? 0u : avh_sound_first_band(mask, s->eq_band);
        if (stock_audio_value(AVH_VAL_GEQ_13BAND, 14u, payload, 0u) != 1u)
            goto reseed;
        avh_sound_cancel_eq();
        s->eq_awaiting = 1;
        s->eq_sent_ms = now;
    }
    s->last_sent_ms = s->deadline_start_ms = now;
    s->has_sent = 1;
    return 1;

reseed:
    avh_sound_resync_eq();
    return 0;
}

/* Call on Task 31 inside avh_drain() while Home owns the display.
 * Sends at most one bounded stock UI audio command per call.
 * Returns 1 if a stock command was accepted, 0 otherwise. */
static int avh_sound_sync(uint32_t now_ms) {
    if (!avh_sound_pending())
        return 0;
    /* Check before pacing, queue availability and every other sender.
     * The second check below still guards the actual relative dispatch. */
    if ((avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_LEVEL) && stock_audio_level_blocked() != 0u) {
        avh_sound_reject_level();
        if (!avh_sound_pending())
            return 0;
    }
    if (!avh_sound_state.has_deadline) {
        avh_sound_state.deadline_start_ms = now_ms;
        avh_sound_state.has_deadline = 1u;
    } else if ((uint32_t)(now_ms - avh_sound_state.deadline_start_ms) >= AVH_SOUND_DEADLINE_MS) {
        int refresh_eq = avh_sound_state.eq_awaiting ||
                         (avh_sound_state.dirty & AVH_SOUND_DIRTY_EQ_BANDS);
        avh_sound_cancel();
        if (refresh_eq)
            avh_sound_resync_eq();
        return 0;
    }
    int paced = avh_sound_state.has_sent &&
                (uint32_t)(now_ms - avh_sound_state.last_sent_ms) < AVH_SOUND_PACE_MS;
    /* Drop rejected edits even while pacing or waiting for the ring. */
    if (avh_sound_state.stage_dirty && (paced || !avh_sound_queue_ready())) {
        uint32_t allowed = 0;
        (void)stock_audio_can_stage(&allowed);
        if (allowed != 1u)
            avh_stage_resync();
    }
    if ((avh_sound_state.tone.dirty || avh_sound_state.tone.awaiting) &&
        avh_tone_sync(now_ms, !paced))
        return 1;
    if (avh_sound_state.level_awaiting &&
        now_ms - avh_sound_state.level_sent_ms >= AVH_SOUND_DEADLINE_MS)
        avh_sound_cancel_level();
    int may_send = !paced && avh_sound_queue_ready();
    if ((avh_sound_state.eq_awaiting ||
         (avh_sound_state.dirty & (AVH_SOUND_DIRTY_EQ_SWITCH | AVH_SOUND_DIRTY_EQ_BANDS))) &&
        avh_sound_sync_eq(now_ms, may_send))
        return 1;
    if (!may_send || (!avh_sound_state.dirty && !avh_sound_state.stage_dirty))
        return 0;
    const struct avh_sound_snap *t = &avh_sound_state.target;

    /* 1b. Sound Stage: idempotent paired absolute (fader, balance) write via sub_id 0.
     * Rechecks live editability and stock state right before sending; drops immediately
     * when denied/uninit/unsupported so stale edits are never held to a later context. */
    if (avh_sound_state.stage_dirty) {
        uint32_t can_stage = 0;
        (void)stock_audio_can_stage(&can_stage);
        if (can_stage != 1u) {
            avh_stage_resync();
            return 0;
        }
        struct avh_sound_live_stage st;
        if (!avh_sound_read_live_stage(&st))
            return 0; /* Torn mid-read swap: defer safely within deadline. */
        if ((st.ready != 1u && st.ready != 2u) ||
            (st.mode != AVH_MODE_STANDARD && st.mode != AVH_MODE_NETWORK) ||
            (st.mode == AVH_MODE_STANDARD && st.rear_out != AVH_REAR_OUT_FULL &&
             st.rear_out != AVH_REAR_OUT_SUB) ||
            !avh_stage_wire_valid(st.fader) || !avh_stage_wire_valid(st.balance)) {
            avh_stage_resync();
            return 0;
        }

        int fader_avail = (st.mode == AVH_MODE_STANDARD && st.rear_out == AVH_REAR_OUT_FULL);
        int32_t wire_fad = st.fader;
        int32_t wire_bal = st.balance;
        uint8_t sd = avh_sound_state.stage_dirty;
        int want_write = 0;

        if (sd & AVH_STAGE_DIRTY_CENTER) {
            wire_bal = 0;
            if (fader_avail)
                wire_fad = 0;
            want_write = 1;
        } else {
            if (sd & AVH_STAGE_DIRTY_BAL) {
                wire_bal = (int32_t)avh_sound_state.stage_target.balance;
                want_write = 1;
            }
            if (sd & AVH_STAGE_DIRTY_FAD) {
                if (fader_avail) {
                    /* Invert Material fader (-Front/+Rear) to Pioneer (+Front/-Rear). */
                    wire_fad = -(int32_t)avh_sound_state.stage_target.fader;
                    want_write = 1;
                } else {
                    avh_sound_state.stage_seed_requested = 1u;
                }
            }
        }

        avh_sound_state.stage_dirty = 0;
        if (!want_write || !avh_stage_wire_valid(wire_fad) || !avh_stage_wire_valid(wire_bal))
            return 0;
        if (wire_fad == st.fader && wire_bal == st.balance)
            return 0; /* Already matches live stock. */

        uint8_t payload[2];
        payload[0] = (uint8_t)(int8_t)wire_fad;
        payload[1] = (uint8_t)(int8_t)wire_bal;
        uint32_t ok = stock_audio_value(AVH_VAL_STAGE, 2u, payload, 0u);
        if (ok != 1u) {
            avh_stage_resync();
            return 0;
        }
        avh_sound_state.last_sent_ms = now_ms;
        avh_sound_state.has_sent = 1u;
        avh_sound_state.deadline_start_ms = now_ms;
        return 1;
    }

    /* 2. Subwoofer Output On / Off (verified 31=On, 32=Off; readback 2=On, 1=Off). */
    if (avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_EN) {
        uint32_t cur = stock_sub_enabled();
        uint32_t want = t->sub_enabled ? AVH_SUB_STATE_ON : AVH_SUB_STATE_OFF;
        if (cur == want) {
            avh_sound_state.dirty &= (uint8_t)~AVH_SOUND_DIRTY_SUB_EN;
            avh_sound_state.sub_en_sent = 0;
        } else if ((cur == AVH_SUB_STATE_OFF || cur == AVH_SUB_STATE_ON) &&
                   !avh_sound_state.sub_en_sent) {
            uint32_t ok = stock_audio_cmd(t->sub_enabled ? AVH_CMD_SUB_ON : AVH_CMD_SUB_OFF, 0u);
            if (ok != 1u) {
                avh_sound_cancel_sub();
                return 0;
            }
            avh_sound_state.sub_en_sent = 1u;
            avh_sound_state.last_sent_ms = now_ms;
            avh_sound_state.has_sent = 1u;
            avh_sound_state.deadline_start_ms = now_ms;
            return 1;
        }
    }

    /* Wait for confirmed subwoofer enable before sending active-subwoofer commands. */
    if (avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_EN)
        return 0;
    if (!(avh_sound_state.dirty & (AVH_SOUND_DIRTY_SUB_CUTOFF | AVH_SOUND_DIRTY_SUB_SLOPE |
                                   AVH_SOUND_DIRTY_SUB_PHASE | AVH_SOUND_DIRTY_SUB_LEVEL)))
        return 0;

    struct avh_sound_live_sub live_sub;
    if (!avh_sound_read_live_sub(&live_sub))
        return 0; /* Torn mid-read swap: defer safely. */

    if (live_sub.sub_en == AVH_SUB_STATE_OFF) {
        avh_sound_cancel_sub();
        return 0;
    }
    if (live_sub.sub_en != AVH_SUB_STATE_ON)
        return 0; /* Uninitialized sub_en: wait for valid readback or deadline. */
    if (live_sub.mode != AVH_MODE_STANDARD && live_sub.mode != AVH_MODE_NETWORK) {
        if (live_sub.mode == 0u)
            return 0; /* Uninitialized speaker mode: defer safely until readback/deadline. */
        avh_sound_cancel_sub();
        return 0;
    }
    if (avh_sound_state.sub_mode_locked != 0u && avh_sound_state.sub_mode_locked != live_sub.mode) {
        /* Speaker mode changed unexpectedly mid-sequence: cancel conservatively. */
        avh_sound_cancel_sub();
        return 0;
    }
    avh_sound_state.sub_mode_locked = (uint8_t)live_sub.mode;

    uint8_t sub_ch = (live_sub.mode == AVH_MODE_STANDARD) ? 2u : 5u;

    /* 3. Subwoofer LPF Cutoff (0..10 = 25..250 Hz) and Slope (1..6 = -6..-36 dB/oct).
     * Cutoff-only edits preserve live stock slope (including -6/-18/-30/-36 dB/oct).
     * Slope-only edits preserve live stock cutoff. Sub LPF On/Off is never altered. */
    if (avh_sound_state.dirty & (AVH_SOUND_DIRTY_SUB_CUTOFF | AVH_SOUND_DIRTY_SUB_SLOPE)) {
        uint8_t wire_freq;
        uint8_t wire_slope;

        if (avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_CUTOFF) {
            wire_freq = t->cutoff;
        } else {
            if (live_sub.cutoff < 1u || live_sub.cutoff > 11u)
                return 0; /* Uninit/invalid live cutoff: defer safely. */
            wire_freq = (uint8_t)(live_sub.cutoff - 1u);
        }

        if (avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_SLOPE) {
            wire_slope = (t->lp_order == 0u) ? 2u : 4u;
        } else {
            if (live_sub.slope < 2u || live_sub.slope > 7u)
                return 0; /* Uninit/Pass/invalid live slope: never guess -12/-24. */
            wire_slope = (uint8_t)(live_sub.slope - 1u);
        }

        uint8_t payload[3];
        payload[0] = sub_ch;
        payload[1] = 0u;
        payload[2] = (uint8_t)((wire_freq & 0x1fu) | ((wire_slope & 0x07u) << 5));
        uint32_t ok = stock_audio_value(AVH_VAL_CROSSOVER, 3u, payload, 0u);
        avh_sound_state.dirty &= (uint8_t)~(AVH_SOUND_DIRTY_SUB_CUTOFF | AVH_SOUND_DIRTY_SUB_SLOPE);
        if (ok != 1u) {
            avh_sound_cancel_sub();
            return 0;
        }
        if (!(avh_sound_state.dirty & (AVH_SOUND_DIRTY_SUB_PHASE | AVH_SOUND_DIRTY_SUB_LEVEL)))
            avh_sound_state.sub_mode_locked = 0;
        avh_sound_state.last_sent_ms = now_ms;
        avh_sound_state.has_sent = 1u;
        avh_sound_state.deadline_start_ms = now_ms;
        return 1;
    }

    /* 4. Subwoofer Phase (0=Normal, 1=Reverse). */
    if (avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_PHASE) {
        uint8_t payload[3];
        payload[0] = sub_ch;
        payload[1] = 3u;
        payload[2] = t->reversed ? 1u : 0u;
        uint32_t ok = stock_audio_value(AVH_VAL_CROSSOVER, 3u, payload, 0u);
        avh_sound_state.dirty &= (uint8_t)~AVH_SOUND_DIRTY_SUB_PHASE;
        if (ok != 1u) {
            avh_sound_cancel_sub();
            return 0;
        }
        if (!(avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_LEVEL))
            avh_sound_state.sub_mode_locked = 0;
        avh_sound_state.last_sent_ms = now_ms;
        avh_sound_state.has_sent = 1u;
        avh_sound_state.deadline_start_ms = now_ms;
        return 1;
    }

    /* 5. Subwoofer Level (-24..+10 dB via single relative +/-1 dB steps).
     * Requires fresh stock readback confirming the prior step moved exactly
     * one step in the requested direction before issuing another step. */
    if (avh_sound_state.dirty & AVH_SOUND_DIRTY_SUB_LEVEL) {
        if (stock_audio_level_blocked() != 0u) {
            avh_sound_reject_level();
            return 0;
        }
        int32_t cur = live_sub.level;
        if (cur < -24 || cur > 10) {
            avh_sound_cancel_level();
            return 0;
        }
        int32_t want = (int32_t)t->sub_db;

        if (avh_sound_state.level_awaiting) {
            if (cur == (int32_t)avh_sound_state.level_last_cur) {
                /* Stale feedback: never send a second relative step blindly. */
                return 0;
            }
            int32_t expected =
                (int32_t)avh_sound_state.level_last_cur + (int32_t)avh_sound_state.level_last_dir;
            /* Undo can move the target behind the outstanding step. Validate
             * that step first, then compute the direction to the new target. */
            if (cur != expected) {
                avh_sound_cancel_level();
                return 0;
            }
            avh_sound_state.level_awaiting = 0;
            avh_sound_state.deadline_start_ms = now_ms;
        }

        if (cur == want) {
            avh_sound_cancel_level();
            return 0;
        }

        if (avh_sound_state.level_budget == 0u) {
            int32_t diff = want > cur ? (want - cur) : (cur - want);
            uint32_t budget = avh_sound_state.level_steps + (uint32_t)diff;
            if (budget > AVH_SOUND_MAX_LEVEL_STEPS)
                budget = AVH_SOUND_MAX_LEVEL_STEPS;
            avh_sound_state.level_budget = (uint8_t)budget;
        }

        if (avh_sound_state.level_steps >= avh_sound_state.level_budget) {
            avh_sound_cancel_level();
            return 0;
        }

        int8_t dir = (want > cur) ? 1 : -1;
        uint8_t payload[3];
        payload[0] = 1u;
        payload[1] = (live_sub.mode == AVH_MODE_STANDARD) ? 0u : 1u;
        payload[2] = (dir > 0) ? 9u : 8u;
        uint32_t ok = stock_audio_value(AVH_VAL_SPEAKER_STEP, 3u, payload, 0u);
        if (ok != 1u) {
            avh_sound_cancel_level();
            return 0;
        }
        ++avh_sound_state.level_steps;
        avh_sound_state.level_last_cur = (int8_t)cur;
        avh_sound_state.level_last_dir = dir;
        avh_sound_state.level_awaiting = 1u;
        avh_sound_state.level_sent_ms = now_ms;
        avh_sound_state.last_sent_ms = now_ms;
        avh_sound_state.has_sent = 1u;
        avh_sound_state.deadline_start_ms = now_ms;
        return 1;
    }

    return 0;
}

#undef AVH_SOUND_LOOP

/* Explicit one-shot requests use the same stock guards and wire encoding
 * as the existing subwoofer bridge. Never reinterpret a rear channel as sub. */
static inline uint32_t avh_speaker_step(uint32_t channel, int32_t delta) {
    uint32_t mode = stock_speaker_mode();
    if (channel > 3 || (delta != -1 && delta != 1) ||
        (mode != AVH_MODE_STANDARD && mode != AVH_MODE_NETWORK) ||
        (mode == AVH_MODE_STANDARD && channel >= 2 && stock_rear_out() != AVH_REAR_OUT_FULL) ||
        stock_audio_level_blocked())
        return 0;
    int32_t current = channel == 0 ? stock_spk_level_fl() :
                      channel == 1 ? stock_spk_level_fr() :
                      channel == 2 ? stock_spk_level_rl() : stock_spk_level_rr();
    if (current < -24 || current > 10 || current + delta < -24 || current + delta > 10)
        return 0;
    uint8_t payload[3] = {1, (uint8_t)(mode - 1), (uint8_t)(channel * 2 + (delta > 0))};
    return stock_audio_value(AVH_VAL_SPEAKER_STEP, sizeof payload, payload, 0);
}

static inline uint32_t avh_high_pass(uint32_t channel, uint32_t encoded) {
    if (channel > 1 || encoded > 0x1ff || (encoded & 31) > 10 ||
        ((encoded >> 5) & 7) > 1 || stock_speaker_mode() != AVH_MODE_STANDARD ||
        (channel == 1 && stock_rear_out() != AVH_REAR_OUT_FULL))
        return 0;
    /* Selector 0 sets frequency/slope, selector 1 controls the HP switch. */
    /* hp_order encodes 12/24 dB per octave as 0/1. Stock steps by 6 dB. */
    unsigned slope = (encoded & 0x20) ? 4 : 2;
    uint8_t payload[3] = {(uint8_t)channel, 0, (uint8_t)((encoded & 31) | (slope << 5))};
    if ((encoded & 0x100) && stock_audio_value(AVH_VAL_CROSSOVER, 3, payload, 0) != 1)
        return 0;
    payload[1] = 1;
    payload[2] = (uint8_t)(encoded >> 8);
    return stock_audio_value(AVH_VAL_CROSSOVER, 3, payload, 0);
}

#endif /* AVH811_SOUND_H */
