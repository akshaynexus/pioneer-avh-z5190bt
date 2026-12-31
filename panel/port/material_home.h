/* Material Home, version 1. ARMv7-A AAPCS32 little endian.
 * One application, one caller-owned display layer, one media path.
 * Call only from tasks, never from interrupt context. UI and audio locks
 * return MATERIAL_BUSY on contention. Heap setup runs before other tasks. No addresses belong
 * to this ABI.
 */
#ifndef MATERIAL_HOME_H
#define MATERIAL_HOME_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#define MATERIAL_ABI_V1 0x00010000u
#define MATERIAL_HEAP_MIN (6u * 1024 * 1024)
#define MATERIAL_SETTINGS_MAX 65536u
#define MATERIAL_WIDTH 840u
#define MATERIAL_HEIGHT 480u
enum material_error {
    MATERIAL_INVALID = -1,
    MATERIAL_STATE = -2,
    MATERIAL_BUSY = -3,
    MATERIAL_SPACE = -4,
    MATERIAL_STALE = -5,
    MATERIAL_BAD_PROFILE = -6
};
enum material_change {
    MATERIAL_FRAME = 1,
    MATERIAL_PROFILE = 2,
    MATERIAL_SELECT_SOURCE = 4,
    MATERIAL_POLICY = 8,
    MATERIAL_LIGHT = 16,
    MATERIAL_SOUND = 32,
    MATERIAL_TRANSPORT = 64,
    MATERIAL_QUERY = 128,
    MATERIAL_FACTORY = 256 /* Only the dedicated stock-window integration. */
};
enum material_input {
    MATERIAL_DOWN = 1,
    MATERIAL_MOVE,
    MATERIAL_UP,
    MATERIAL_CANCEL,
    MATERIAL_HOME,
    MATERIAL_BACK,
    MATERIAL_EQ,
    MATERIAL_SUB,
    MATERIAL_DISPLAY,
    MATERIAL_SETTINGS
};
enum material_format {
    MATERIAL_RGBA = 1,
    MATERIAL_BGRA,
    MATERIAL_RGB565_LE,
    MATERIAL_BGR565_LE,
    MATERIAL_UYVY
};
enum material_light { MATERIAL_UNKNOWN = 0, MATERIAL_DAY = 1, MATERIAL_NIGHT = 2 };
enum material_source {
    MATERIAL_CARPLAY = 0,
    MATERIAL_ANDROID_AUTO,
    MATERIAL_BLUETOOTH,
    MATERIAL_RADIO,
    MATERIAL_USB,
    MATERIAL_AUX
};
enum material_page {
    MATERIAL_PAGE_HOME = 0,
    MATERIAL_PAGE_EQ,
    MATERIAL_PAGE_SUB,
    MATERIAL_PAGE_DISPLAY,
    MATERIAL_PAGE_SETTINGS,
    MATERIAL_PAGE_CARPLAY,
    MATERIAL_PAGE_ANDROID_AUTO,
    MATERIAL_PAGE_PLAYER
};
struct material_info {
    uint32_t focus, revision, frame;
    uint32_t source, policy, brightness, dark, night;
    uint32_t sound_revision, page;
    uint32_t detail; /* One-based leaf in this build's catalog, or 0. */
    uint32_t session, item;
    uint32_t transport, argument; /* Consume once, only on MATERIAL_TRANSPORT. */
};
enum material_play_state {
    MATERIAL_UNAVAILABLE = 0,
    MATERIAL_READY = 1,
    MATERIAL_PLAYING = 2,
    MATERIAL_PAUSED = 3
};
enum material_capability {
    MATERIAL_CAN_PLAY = 1,
    MATERIAL_CAN_SKIP = 2,
    MATERIAL_CAN_SEEK = 4,
    MATERIAL_CAN_SHUFFLE = 8,
    MATERIAL_CAN_REPEAT = 16,
    MATERIAL_CAN_STEP = 32,
    MATERIAL_CAN_SCAN = 64,
    MATERIAL_CAN_BAND = 128,
    MATERIAL_CAN_RECALL = 256,
    MATERIAL_CAN_STORE_PRESET = 512,
    MATERIAL_CAN_BEST_STATIONS = 1024,
    MATERIAL_CAN_CANCEL_BEST_STATIONS = 2048
};
enum material_command {
    MATERIAL_PREVIOUS = 1,
    MATERIAL_PLAY,
    MATERIAL_PAUSE,
    MATERIAL_NEXT,
    MATERIAL_SEEK_MS,
    MATERIAL_SHUFFLE,
    MATERIAL_REPEAT,
    MATERIAL_STEP_DOWN,
    MATERIAL_STEP_UP,
    MATERIAL_SCAN_DOWN,
    MATERIAL_SCAN_UP,
    MATERIAL_BAND,
    MATERIAL_RECALL,
    MATERIAL_STORE_PRESET,
    MATERIAL_BEST_STATIONS,
    MATERIAL_CANCEL_BEST_STATIONS
};
/* Echo source and session from SELECT_SOURCE or QUERY. Use a new nonzero
 * item for each track / input / station. Caps specify valid commands.
 * Modes contains active shuffle (8) and repeat (16) flags. Seek argument is
 * milliseconds. Shuffle/repeat argument is 0/1. Band is FM1/2/3/AM = 0..3.
 * Recall and store use a zero-based slot. Zero frequency means an empty slot.
 * Offer store only with a live, writable bank and CAN_RECALL. Recheck the
 * displayed item, including band and preset contents, before dispatch.
 * Best stations requires CAN_STORE_PRESET and explicit confirmation.
 * During a scan report READY with its band, zero khz and presets, and
 * CAN_CANCEL_BEST_STATIONS alone. Both requests take a zero argument.
 * Radio uses title for the station name and artist for the received
 * program type. A missing program type leaves artist empty.
 * UTF-8 strings are NUL-terminated or occupy the complete array. */
struct material_now {
    uint32_t session, source, item, state, caps, modes, position_ms, duration_ms;
    uint32_t band, khz, presets[6];
    uint8_t title[96], artist[96];
};
/* Optional Bluetooth extension. Pass &record.now with sizeof(record) for
 * one atomic track snapshot. A plain material_now clears any prior album. */
struct material_now_with_album {
    struct material_now now;
    uint8_t album[96];
};
int32_t material_playback(uint32_t focus, const struct material_now *now, size_t bytes);
/* Optional 224x224 cover for this session and track, copied synchronously.
 * Row-major 4x4 blocks: two little-endian RGB565 colors A and B, then
 * four bytes of indices (one row per byte, leftmost in low two bits).
 * Palette: A, B, (2A+B)/3, (A+2B)/3, always opaque. NULL and 0 clear it. */
#define MATERIAL_COVER_BYTES (224u * 224u / 2u)
int32_t material_cover(uint32_t focus, uint32_t session, uint32_t item,
                       const uint8_t *blocks, size_t bytes);
uint32_t material_abi(void);
extern const uint8_t MATERIAL_SOURCE[64]; /* Build input SHA-256 in ASCII. */
/* Bare-metal link only. Supply an aligned, private region valid for the
 * whole boot. The board implements a nonreturning fault handler which
 * releases Home independently, without allocating or calling Home again. */
int32_t material_memory(uint8_t *base, size_t bytes);
size_t material_heap_peak(void);
#if defined(__GNUC__)
__attribute__((noreturn))
#endif
void material_board_fault(uint32_t reason);
/* Local minutes since Jan 1, 1970. Profile is JSON, NULL/0 selects defaults.
 * Settings are never read from or written to board storage implicitly. */
int32_t material_start(uint32_t local_minutes, uint32_t lights, const uint8_t *profile,
                       size_t len);
int32_t material_status(struct material_info *dst, size_t bytes);
int32_t material_stop(void);
/* Read a saved toggle, range or choice by ID from settings.json. Pass the
 * report revision and the key byte count without a trailing NUL. Returns
 * MATERIAL_STALE on concurrent edits. Does not return buttons or status.
 * During temporary Sunlight use info.brightness and info.dark for display. */
int32_t material_setting(uint32_t revision, const char *key, size_t len, int16_t *out);
/* Only the actual display owner can grant a layer. Resume does not request
 * or seize one. On revocation hide it first, flush queued work and suspend.
 * A new grant produces a new focus token. Never present after revocation. */
int32_t material_resume(void);
int32_t material_suspend(uint32_t focus);
int32_t material_event(uint32_t focus, uint32_t input, uint16_t x, uint16_t y,
                       uint32_t elapsed_ms);
/* Readback only. Report actual backlight (0..100 or UINT32_MAX if
 * unknown), and panel refresh in mHz (0 if unknown). No timing writes. */
int32_t material_display_report(uint32_t focus, uint32_t backlight, uint32_t refresh_millihz);
int32_t material_clock(uint32_t local_minutes, uint32_t lights);
int32_t material_wallpaper(const uint8_t *packed_rgb, size_t bytes);
int32_t material_blit(uint32_t focus, uint32_t frame, uint8_t *pixels, size_t capacity_bytes,
                      size_t stride_bytes, uint32_t format);
/* Returns encoded length. Query with NULL/0. Supply the same revision on copy. */
int32_t material_save(uint32_t revision, uint8_t *profile, size_t capacity);
/* Source feedback from a provisioned phone service only. Bits Apple=1,
 * Android=2. Active is 0/1/2. Step 0 idle, 1 Bluetooth, 2 access point,
 * 3 transport, 4 failed. All zero means disconnected. */
int32_t material_projection(uint8_t configured, uint8_t allowed, uint8_t active, uint8_t step);
/* Call prepare from the control task at stream start and on SOUND changes.
 * Interleaved signed PCM at 44100 or 48000 Hz. Two input channels or
 * already-decoded 5.1/5.1.4 in FL FR FC LFE Ls Rs [TFL TFR TBL TBR] order.
 * Output is stereo or FL FR LFE Ls Rs. Distinct sample buffers, 1..2048
 * frames per call. Returns output samples, or a negative error. */
int32_t material_audio_prepare(uint32_t sound_revision, uint32_t hz, uint32_t in_channels,
                               uint32_t out_channels);
int32_t material_audio(const int16_t *src, size_t samples, int16_t *dst,
                       size_t capacity_samples);
int32_t material_audio_stop(void);

/* Main task. The display owner passes a private profile scratch buffer and
 * normal task callbacks. Return 0 or a negative error from callbacks.
 * Output consumes a borrowed report and may copy with material_blit. Recheck
 * the grant at present time and return MATERIAL_STALE if it was revoked.
 * Hide at interrupt/priority time, before posting RELEASE to this queue.
 * A profile flush is best scheduled after a short interval with no edits.
 */
enum material_lifecycle {
    MATERIAL_EXIT = 0,
    MATERIAL_GRANT = 11,
    MATERIAL_RELEASE = 12,
    MATERIAL_TIME = 13,
    MATERIAL_PHONE = 14,
    MATERIAL_FLUSH = 15,
    MATERIAL_PLAYBACK = 16,
    MATERIAL_DISPLAY_REPORT = 17
};
/* For track keys pass the current session and item in first and second.
 * Level and mute keys take two zeros and adjust only the PCM mix. */
enum material_keys {
    MATERIAL_PREVIOUS_KEY = 18,
    MATERIAL_PLAY_PAUSE_KEY,
    MATERIAL_NEXT_KEY,
    MATERIAL_LEVEL_DOWN_KEY,
    MATERIAL_LEVEL_UP_KEY,
    MATERIAL_MUTE_KEY
};
int32_t material_media_key(uint32_t focus, uint32_t key, uint32_t session, uint32_t item);
struct material_msg {
    uint32_t kind, focus, first, second, ms;
};
struct material_port {
    uint32_t abi, bytes;
    void *ctx;
    uint32_t local_minutes, lights;
    uint8_t *scratch;
    size_t capacity, loaded;
    int32_t (*next)(void *, struct material_msg *);
    int32_t (*output)(void *, const struct material_info *, uint32_t);
    int32_t (*store)(void *, const uint8_t *, size_t);
    void (*hide)(void *, uint32_t);
    /* Optional read-only mailbox for MATERIAL_PLAYBACK messages. Fill it
     * inside next() and keep it stable until the following call to next(). */
    const struct material_now *now;
};
int32_t material_run(const struct material_port *);
#ifdef __cplusplus
}
#endif
#endif
