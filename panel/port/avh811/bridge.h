/* Shared C <-> Rust ABI contract for extended native Pioneer AVH-Z5190BT (8.11+)
 * bridging: Master Volume & HUD, Live Telemetry/Diagnostics, Ring-Buffer Debug
 * Log, Full Bluetooth Control, CarPlay/AA Deep Telemetry, USB Metadata/Folder &
 * Disc Controls, Corrected AutoEQ/Rear-Out/TA Safety, and Guarded Persistence.
 *
 * Kept strictly zero-allocation and stack-friendly for Task 31 (24 KiB stack)
 * and LOCAL RAM (16 KiB data+bss). All persistent UI/log buffers live inside
 * Rust's ARENA heap.
 */
#ifndef AVH811_BRIDGE_H
#define AVH811_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AVH_BRIDGE_API_V1 1
#define AVH_BRIDGE_API_V2 2

/* Volume / mute states matching stock_main_mute() (0x20384554). */
enum avh_mute_mode {
    AVH_MUTE_UNKNOWN = 0,
    AVH_MUTE_CLEAR = 1,
    AVH_MUTE_MUTED = 2,
    AVH_MUTE_ATT = 3
};

/* Wi-Fi / modem hardware probe state surfaced on Device Info & Diagnostics. */
enum avh_wifi_probe_state {
    AVH_WIFI_UNKNOWN = 0,        /* No report from the wireless service */
    AVH_WIFI_SDIO_DETECTED = 1,  /* Onboard SDIO radio enumerated */
    AVH_WIFI_USB_DETECTED = 2,   /* External USB Wi-Fi adapter enumerated */
    AVH_WIFI_AP_READY = 3,       /* 5 GHz AP active */
    AVH_WIFI_CONNECTED = 4,      /* Transport open, projection unconfirmed */
    AVH_WIFI_ABSENT = 5, AVH_WIFI_DRIVER = 6, AVH_WIFI_CALIBRATION = 7,
    AVH_WIFI_PAIR = 8, AVH_WIFI_JOIN = 9, AVH_WIFI_ACTIVE = 10,
    AVH_WIFI_ENDED = 11, AVH_WIFI_DETECTED = 12, AVH_WIFI_SERVICE = 13,
    AVH_WIFI_INVALID_REPORT = 14,
    AVH_WIFI_USB_ONLY = 15       /* Verified stock Linux 820 lacks wireless projection */
};

/* Projection audio/video/call focus bitmask (avh_telemetry.proj_audio_focus). */
enum avh_proj_focus_bits {
    AVH_PROJ_CP_AUDIO = 1u << 0,
    AVH_PROJ_AA_MEDIA = 1u << 1,
    AVH_PROJ_AA_NAV   = 1u << 2,
    AVH_PROJ_AA_VIDEO = 1u << 3,
    AVH_PROJ_AA_CALL  = 1u << 4
};

/* Debug log event tags passed from controller.c -> material_native_log(). */
enum avh_log_tag {
    AVH_LOG_BOOT = 1,
    AVH_LOG_OPEN = 2,
    AVH_LOG_RELEASE = 3,
    AVH_LOG_PIONEER_ENTER = 4,
    AVH_LOG_PIONEER_RETURN = 5,
    AVH_LOG_SOURCE_SELECT = 6,
    AVH_LOG_SOURCE_REJECT = 7,
    AVH_LOG_TRANSPORT = 8,
    AVH_LOG_VOLUME_OSD = 9,
    AVH_LOG_VOLUME_CMD = 10,
    AVH_LOG_LIGHT = 11,
    AVH_LOG_SOUND_CMD = 12,
    AVH_LOG_SYS_ACTION = 13,
    AVH_LOG_BT_EVENT = 14,
    AVH_LOG_ISC_LOG_EXPORT = 15,
    AVH_LOG_DIAG = 16,
    /* 17 is the Linux-only light error tag. */
    AVH_LOG_KEY = 18,      /* a=message kind, b=has target, value=key code */
    AVH_LOG_STEERING = 19, /* a=setting 81, b=setting 82, value=input model ok */
    AVH_LOG_WINDOW = 20,   /* a=1 when factory Home owns the screen, value=window */
    AVH_LOG_BUTTON = 21,   /* a=last draw result, value=attempts */
    AVH_LOG_FRAMES = 22,   /* a=frames, b=worst ms/4, value=total ms, per 2 s */
    /* 23..25 are the Linux-only material_off, material_wait and material_home.
     * Sent with each FRAMES event. a=write-only copies, b=exchange copies,
     * value bits 0..11=ms copying pixels, 12..23=ms inside Pioneer's flip,
     * 24..30=percent of the screen copied per frame, 31=write-combining. */
    AVH_LOG_COPY = 26
};

/* Outbound hardware action opcodes dequeued by material_native_action_take().
 * Safety invariants (verified from CVJ2791-G.avh disassembly):
 * - AVH_ACT_REAR_OUT MUST use guarded stock_audio_cmd(67/68), NEVER 61/62.
 * - AVH_ACT_AUTOEQ MUST use guarded stock_audio_cmd(12/11), NEVER 29/30.
 * - TA uses the guarded mode and distance operations. NEVER send 55/56 for a toggle.
 */
enum avh_native_action {
    AVH_ACT_NONE = 0,
    AVH_ACT_VOL_UP = 1,           /* stock_audio_cmd(0, 0) */
    AVH_ACT_VOL_DOWN = 2,         /* stock_audio_cmd(1, 0) */
    AVH_ACT_MUTE_TOGGLE = 3,      /* arg0 = expected stock mute state */
    AVH_ACT_ATT_TOGGLE = 4,       /* stock_audio_cmd(4, 0) */
    AVH_ACT_SPK_LEVEL = 5,        /* arg0=ch(0..3), arg1=delta(-1/+1) */
    AVH_ACT_LISTEN_POS = 6,       /* arg0=pos(0..4) -> stock_audio_cmd(49+pos, 0) */
    AVH_ACT_SLA = 7,              /* dB(-4..+4), front. AM and Android Auto bind the route and observed signed level. */
    AVH_ACT_TA_SET = 80,          /* arg0=1 Off/2 On, arg1=mode:seat:previous (8 bits each) */
    AVH_ACT_TA_STEP = 81,         /* arg0=2*channel + increment flag, same arg1 with live step */
    /* Retired opcode 8 opened the legacy time alignment window. */
    AVH_ACT_CROSSOVER_HP = 9,     /* arg0=ch(0=Front,1=Rear), arg1=encoded(on<<8|slope<<5|cut) */
    AVH_ACT_REAR_OUT = 10,        /* arg0=0(Rear:67)/1(Sub:68), guarded Standard+SrcOFF+ext0 */
    AVH_ACT_AUTOEQ = 11,          /* arg0=0(Off:12)/1(On:11), guarded */
    AVH_ACT_PIC_ADJUST = 12,      /* arg0=kind(0..5), arg1=value -> stock_picture_adjust */
    AVH_ACT_BT_AUDIO_EN = 13,     /* arg0=0(Off)/1(On) -> key 89 + bt_audio_server */
    AVH_ACT_BT_SELECT_DEV = 14,   /* arg0=slot(1..5) -> stock_bt_select_device(slot, 1) */
    AVH_ACT_BT_ANSWER = 60,       /* arg0=ringing (2), arg1=one-shot bt_call_token */
    AVH_ACT_BT_HANGUP = 61,       /* arg0=decline (2) or end (3/4), same token */
    AVH_ACT_BT_PIN_SET = 62,      /* one-shot ASCII digits across a,b LE. Never log. */
    AVH_ACT_BT_OPEN_MENU = 15,    /* arg0=1(Paired win8), 2(Search win7), 3(Phone) */
    AVH_ACT_AUX_EN = 16,          /* arg0=0(Off)/1(On) -> key 90 */
    AVH_ACT_CAM_EN = 17,          /* arg0=0(Off)/1(On) -> camera command 45/44 */
    AVH_ACT_OPEN_CAMERA = 18,     /* one-shot Camera View via Pioneer's UI manager */
    AVH_ACT_CAM_GUIDES = 50,      /* arg0=0(Off)/1(On) -> guide display 1/2 */
    AVH_ACT_CAM_POLARITY = 51,    /* arg0=0(Battery)/1(Ground) -> command 46/47 */
    AVH_ACT_CAM_SIGNAL = 52,      /* arg0=new, arg1=expected stock format 1..6 */
    AVH_ACT_DISPLAY_OFF = 19,     /* stock_win_open(28, 110, 0, 0) */
    AVH_ACT_OPEN_PIONEER_SRC = 20,/* arg0=material_source -> dismiss Home / open stock win */
    AVH_ACT_EXPORT_LOGS = 21,     /* ISC SYSTEM 0xd1 log export request */
    AVH_ACT_SYSTEM_INFO = 56,     /* (0,0) opens Settings > System Information only */
    AVH_ACT_SOURCE_OFF = 22,      /* expected front, 0 or context (SYSTEM_INFO / RADIO_FM_STEP) */
    AVH_ACT_EQ_PRESET = 23,       /* arg0=stock_audio_cmd ID for factory EQ preset */
    /* v2 actions (Items 2, 3, 6, 8, 10) */
    AVH_ACT_BT_CONNECT = 24,      /* arg0=slot(1..5) -> guarded stock_bt_connect(slot, 0) */
    AVH_ACT_BT_DISCONNECT = 25,   /* arg0=slot(1..5) -> guarded stock_bt_disconnect(slot, 255) */
    AVH_ACT_BT_DELETE = 26,       /* arg0=slot(1..5) -> guarded stock_bt_delete(slot) */
    AVH_ACT_BT_CLEAR_MEM = 27,    /* guarded stock_bt_clear_mem() (resets PIN + cmd 42) */
    AVH_ACT_BT_AUTOCONN = 28,     /* arg0=0(Off)/1(On) -> guarded stock_bt_cmd(2,0) if diff */
    AVH_ACT_BT_VISIBILITY = 29,   /* arg0=0(Off)/1(On) -> guarded stock_bt_cmd(25/24, 0) */
    AVH_ACT_BT_AUTOANSWER = 30,   /* arg0=0(Off)/1(On) -> guarded stock_bt_cmd(19/18, 0) */
    AVH_ACT_SMARTPHONE_MODE = 31, /* arg0=2(iPhone)/3(Android)/4(Other) -> 0x203734bc */
    AVH_ACT_USB_MTP = 32,         /* arg0=1(Off)/2(On) -> 0x2038bee4 */
    AVH_ACT_AUTOEQ_MEASURE = 33,  /* (0,0) opens guarded window 45 setup. Start stays in Pioneer. */
    AVH_ACT_SAVE_SOUND = 34,      /* stock_audio_cmd(54, 0) Save Sound Settings */
    AVH_ACT_LOAD_SOUND = 35,      /* arg0=0(Saved:55)/1(AutoEQ&TA:56)/2(Initial:57) */
    AVH_ACT_DIMMER_PERSIST = 36,  /* arg0=0(Day:6)/1(Night:7), arg1=step(1..48) -> 0x203e79a4 */
    AVH_ACT_FOLDER_STEP = 37,     /* arg0=+1(Next)/-1(Prev), arg1=expected front USB 16 or Disc 6 */
    AVH_ACT_DISC_OPEN = 38,       /* guarded stock_select_source(6, 0) if disc_avail */
    AVH_ACT_MEDIA_LIST = 39,      /* arg0=session, arg1=front USB 16 or Disc 6 */
    AVH_ACT_PHONE_VOLUME = 48,    /* arg0=-1 or +1, arg1=expected stream ticket. */
    /* Input and system controls carry target and expected readback.
     * Both use the 1-based telemetry values. No raw stock opcode is accepted. */
    AVH_ACT_AV_INPUT = 82,
    AVH_ACT_BEEP = 83,
    AVH_ACT_BT_RING = 84,
    AVH_ACT_AV_SIGNAL = 85,
    AVH_ACT_AUX_SIGNAL = 86,
    AVH_ACT_APP_RADIO = 87,
    AVH_ACT_AUTO_MIX = 88,
    AVH_ACT_DEMO = 89,
    AVH_ACT_SET_CLOCK = 90, /* reviewed local minute, expected receiver minute */
    AVH_ACT_DRIVER_SIDE = 91,
    AVH_ACT_AA_LAUNCH = 92,
    AVH_ACT_MUTE_LEVEL = 93,
    AVH_ACT_KEYBOARD_LANG = 94,
    AVH_ACT_MIX_DURATION = 95,
    AVH_ACT_MIX_DISPLAY = 96,
    AVH_ACT_MIX_CUT = 97,
    AVH_ACT_MIX_STYLE = 98,
    AVH_ACT_MIX_FLASH = 99,
    AVH_ACT_KEY_MODE = 100,
    /* Tuner settings carry a 1-based target and the observed
     * value, source, family and subband in successive low-to-high bytes. */
    AVH_ACT_RADIO_FM_STEP = 101,
    AVH_ACT_RADIO_AM_STEP = 102,
    AVH_ACT_RADIO_LOCAL_FM = 103,
    AVH_ACT_RADIO_LOCAL_AM = 104,
    AVH_ACT_RADIO_REGIONAL = 105,
    AVH_ACT_RADIO_ALTERNATE = 106,
    AVH_ACT_RADIO_AUTO_PI = 107,
    AVH_ACT_RADIO_ALARM = 108,
    AVH_ACT_RADIO_TRAFFIC = 109,
    AVH_ACT_RADIO_NEWS = 110,
    AVH_ACT_KEY_TONE = 114,
    AVH_ACT_KEY_LEVEL = 115,
    AVH_ACT_GUIDANCE_STEP = 130, /* arg0=-1/+1, arg1=observed guidance ticket */
    AVH_ACT_GUIDANCE_MUTE = 131, /* arg0=target 1/2, arg1=observed guidance ticket */
    AVH_ACT_LIST_SCROLL = 139,   /* arg0=-1/+1 page, arg1=last page ticket */
    AVH_ACT_LIST_PLAY = 140,     /* arg0=0..3, arg1=last page ticket */
    AVH_ACT_LIST_BACK = 141,     /* arg0=session, arg1=front */
    AVH_ACT_LIST_UP = 142,       /* arg0=0, arg1=last page ticket */
    /* arg0 = new value. arg1 = prior value | front << 16 | disc form << 24. */
    AVH_ACT_DVD_ASPECT = 143,
    AVH_ACT_DVD_ANGLE = 144,
    AVH_ACT_DVD_AUTO = 145,
    AVH_ACT_PHOTO_INTERVAL = 146,
    AVH_ACT_DVD_SUBTITLE = 147,
    AVH_ACT_DVD_AUDIO = 148,
    AVH_ACT_DVD_MENU = 149,
    AVH_ACT_MIX_EFFECT = 150, /* arg0 = 1..10 toggle or 11 save, arg1 = observed mix_effects */
    AVH_ACT_RADIO_PTY = 151, /* arg0 = open/up/down/search/cancel/close, arg1 = observed route */
    AVH_ACT_AV_OPEN = 155, /* arg0 = 0 select composite AV, 1 open its picture in Pioneer */
    AVH_ACT_BT_PAIR = 152, /* arg0 = 1 accept or 2 decline, arg1 = one-shot pair_ticket */
    AVH_ACT_WHEEL_SETUP = 159, /* arg0 = connection, arg1 = previous configuration */
    AVH_ACT_WHEEL_ASSIGN = 157, /* arg0 = function, arg1 = index | prior << 8 | mode << 16 */
    AVH_ACT_SCREEN_FIT = 158, /* arg0 = stock mode, arg1 = observed screen_fit */
    AVH_ACT_KEY_MEMO = 154, /* arg0 = 1 recall or 2 save, arg1 = live mode, tone, level */
    AVH_ACT_DAP_SYNC = 40         /* arg0=flags(0..14), HP(15..18), curve(19..20). arg1=width,L,R bytes. */
};

/* A separate, transient page keeps filename bytes off the periodic settings
 * path. Frame objects and persistent profiles never store item addresses. */
struct avh_file {
    uint32_t number;
    uint16_t folder;
    uint8_t kind, current;
    uint8_t name[40];
};
struct avh_catalog {
    uint32_t session, ticket, first, total;
    uint8_t front, status, prev, next;
    uint16_t folder, parent;
    struct avh_file rows[4];
};
_Static_assert(sizeof(struct avh_catalog) == 216, "catalog page ABI");
extern int32_t material_native_catalog(uint32_t focus, const struct avh_catalog *page, uint32_t size);

/* Exact 500-byte live hardware telemetry snapshot (matches NativeTelemetry in
 * panel/src/home/native_bridge.rs). All strings are NUL-terminated ASCII/UTF-8. */
struct avh_telemetry {
    uint8_t fw_main[16];      /* Main FW version (0x20399f7c + 0x12) */
    uint8_t fw_bt[16];        /* BT / Sub-MCU version (0x20399f7c + 0x59) */
    uint8_t fw_mecha[16];     /* Mecha / secondary version (0x20372a48) */
    uint8_t bt_device[48];    /* Active connected BT audio device name */
    uint8_t bt_connected;     /* 0/1 from stock_bt_connected */
    uint8_t bt_audio_en;      /* 1=Off, 2=On from stock_bt_audio_setting */
    uint8_t bt_play_state;    /* 0..3 from stock_bt_play_state */
    uint8_t bt_active_slot;   /* 0..5 from stock_bt_active_slot */
    uint8_t bt_paired_count;  /* 0..5 non-empty paired entries */
    uint8_t front_source;     /* 1..34 from stock_front_source */
    uint8_t carplay_raw;      /* 0..3 raw stock_carplay_active */
    uint8_t aap_connected;    /* 0/1 from stock_aap_connected */
    uint8_t aap_allowed;      /* 0/1 from stock_aap_allowed */
    uint8_t ext_mode;         /* 0..4 from stock_ext_mode */
    uint8_t usb_dev_type;     /* 0..4 from stock_usb_device_type */
    uint8_t speaker_mode;     /* 0/1/2 from stock_speaker_mode (READ-ONLY) */
    uint8_t rear_out;         /* 0/1/2 from stock_rear_out */
    uint8_t master_vol;       /* 0..40 or 0xff from stock_master_vol */
    uint8_t mute_state;       /* 0..3 from stock_main_mute */
    uint8_t thermal_zone;     /* 0..7 or 0xff */
    uint8_t thermal_cap;      /* 0..100 or 0xff */
    uint8_t backlight_duty;   /* 0..100 or 0xff */
    uint8_t top_window;       /* stock_window() */
    uint8_t vol_osd_active;   /* bit0=win31, bit1=win24 */
    uint8_t avail_mask[4];    /* stock_source_masks avail[0..3] */
    uint8_t aux_en;           /* 0/1/2 from stock_aux_setting */
    uint8_t cam_en;           /* 0/1/2 from stock_cam_setting */
    uint8_t listen_pos;       /* 0..5 from stock_listen_pos */
    uint8_t ta_mode;          /* stock_ta_mode (0x203843b4) */
    int8_t  sla_db;           /* -4..+4 from stock_sla_level, 127 when unavailable */
    uint8_t autoeq_en;        /* 1=Off, 2=On from stock_autoeq_enabled (0x203843cc) */
    uint8_t wifi_state;       /* enum avh_wifi_probe_state */
    uint8_t wifi_configured;  /* bit 0 CarPlay, bit 1 Android Auto */
    uint32_t stock_heap_free; /* bytes remaining above brk */
    uint32_t mat_heap_peak;   /* material_heap_peak() */
    int8_t  spk_levels[4];    /* FL, FR, RL, RR (-24..+10 dB) */
    int8_t  pic_vals[5];      /* Brightness, Contrast, Color, Hue, Temp */
    uint8_t wifi_platform, wifi_error;
    /* arg1 for BT select/connect/disconnect/delete/clear, 0 unavailable. */
    uint8_t bt_generation;
    uint8_t bt_names[5][24];  /* Up to 5 paired BT device names */
    /* v2 fields (offset 268..384) */
    uint8_t bt_local_mac[18]; /* Local BT MAC "AA:BB:CC:DD:EE:FF\0" from 0x2039a004+0x1c5ad */
    uint8_t bt_autoconn;      /* 0=Off, 1=On, 0xff=Unknown (0x2036b6d4) */
    uint8_t bt_visibility;    /* 0=Off, 1=On, 0xff=Unknown (0x2036b6c4) */
    uint8_t bt_autoanswer;    /* 1=Off, 2=On, 0=Unknown (0x2036be60) */
    uint8_t bt_hfp_state;     /* 0..7 from 0x2036be90 */
    uint8_t bt_hfp_slot;      /* 0..5 from 0x2036b798 */
    uint8_t bt_slot_caps[5];  /* Per-slot profile mask: 0x80=HFP,0x40=Audio,0x20=SPP,0x10=iAP */
    uint8_t smartphone_mode;  /* 2=iPhone, 3=Android, 4=Other, 0=Unknown (0x2037242c) */
    uint8_t usb_mtp_mode;     /* 1=Off, 2=On, 0=Unknown (0x2038b86c) */
    uint8_t proj_audio_focus; /* enum avh_proj_focus_bits */
    uint8_t autoeq_mic;       /* 1=Disconnected, 2=Connected, 0=Unknown (0x203843e4) */
    uint8_t autoeq_measured;  /* 1=NotMeasured, 2=Measured, 0=Unknown (0x203843fc) */
    uint8_t autoeq_status;    /* 0x20384414: 1 idle, 2..4 active, 5 complete, 6 error, 7 reset */
    uint8_t parking_brake;    /* 1=Released, 2=Applied, 0=Unknown (0x203744f4) */
    uint8_t disc_avail;       /* 0/1 from avail_mask[0] & 0x01 */
    uint8_t disc_form;        /* 0..18 from 0x203e370c */
    uint8_t disc_state;       /* from 0x203e372c */
    uint8_t media_repeat;     /* USB 3/4/8 or Disc 1..6 */
    uint8_t media_shuffle;    /* 1=Off, 2=On */
    uint8_t proj_phone_name[36]; /* Active CarPlay/AA phone or track label */
    uint8_t media_folder[40];    /* Active USB or Disc folder/album label */
    /* v3 tail. Never transport PIN digits or a phone number in a snapshot. */
    uint32_t bt_call_token; /* HFP 1: parked dial ticket. HFP 2..4: call serial. */
    uint8_t bt_pin_ready; /* 0 blocked, 1 editable, 2 pairing */
    uint8_t ta_steps[5];  /* Front L/R, rear L/R, subwoofer */
    uint8_t ta_mask;      /* TA channels 0..4, full-range pair 5, DAP2 build 6, TA writable 7 */
    uint8_t cam_guides, cam_mode, cam_allowed;
    uint8_t cam_polarity, cam_signal;
    uint32_t phone_volume; /* Confirmed Bluetooth stream ticket, zero if unknown. */
    /* v4 tail. Zero means unavailable. Binary values use 1=Off, 2=On. */
    uint8_t av_input; /* Also 3=Camera, 4=Source. Both are read-only. */
    uint8_t beep, bt_ring;
    uint8_t av_signal, aux_signal; /* Same format codes as cam_signal. */
    uint8_t app_radio; /* 1=Head unit, 2=Phone */
    uint8_t auto_mix, demo;
    uint8_t driver_side, aa_launch; /* 1=Left, 2=Right for driver_side */
    uint8_t mute_level; /* 1=Off, 2=Mute, 3=ATT */
    uint8_t keyboard_lang; /* AppRadio keyboard language code + 1 */
    uint8_t radio_settings[10]; /* Action order 101..110. 0 if unavailable. */
    uint8_t radio_family;
    uint8_t radio_subband;
    uint8_t mix_duration, mix_display, mix_cut, mix_style, mix_flash;
    uint8_t key_mode, key_tone, key_level; /* mode + 1, tone + 1, brightness 1..20 */
    uint32_t guidance; /* Level, mute, route (3/4 projection, 5/6 AppRadio), revision. Zero unavailable. */
    uint16_t dvd_lang[3]; /* Subtitle, audio and menu. Two BCD bytes per language. */
    uint8_t dvd_aspect, dvd_angle, dvd_auto, photo_interval;
    uint16_t mix_effects; /* window 49 effect masks, style in bits 1-2, dirty/busy in bits 14-15 */
    uint8_t radio_pty_mode, radio_pty_group; /* 1..4 group, bit 7 waiting for a reply */
    uint8_t mix_needs_cut, wheel_mode;
    uint8_t wheel_keys[40];
    uint32_t screen_fit; /* mode, option group, media format, front source in LE order */
    uint32_t pair_ticket; /* phase (1 confirm, 2 working, 3 paired, 4 failed) | serial << 8 */
    uint32_t pair_code;   /* Comparison digits for the screen only, never a log or the saved PIN. */
    uint16_t wheel_config; /* valid bit 15, setting 82 in bits 8..9 and 81 in bits 0..1 */
    uint16_t wheel_button; /* 1..40, last direct input on this screen */
};
_Static_assert(sizeof(struct avh_telemetry) == 512, "512-byte native telemetry struct");

/* Push live Master Volume (0..40 or 0xff), mute state (0..3), and whether
 * Pioneer's Volume/Mute OSD is active (1 -> display Material Volume HUD).
 * Returns MATERIAL_FRAME (1) if repaint needed, 0 if unchanged, <0 on error. */
extern int32_t material_native_volume(uint32_t focus, uint8_t vol, uint8_t mute_mode,
                                      uint8_t show_hud);

#define AVH_PAIR_NO_CODE UINT32_MAX

/* Push live hardware telemetry snapshot (512 bytes) into Rust.
 * Returns MATERIAL_FRAME (1) if a visible diagnostics/device/BT page changed. */
extern int32_t material_native_telemetry(uint32_t focus, const struct avh_telemetry *t,
                                         size_t bytes);

/* Append one compact timestamped controller event to Rust's ring-buffer debug
 * log (stored in ARENA heap, zero C .bss). Returns MATERIAL_FRAME if the Debug
 * Log page is currently open, else 0. */
extern int32_t material_native_log(uint32_t ms, uint8_t tag, uint8_t a, uint8_t b, uint32_t val);

/* One-shot parked dial. Returns a positive route ticket and writes 33
 * zero-padded bytes, 0 if empty or a negative error. Never log the buffer. */
extern int32_t material_native_dial_take(uint32_t focus, uint8_t *number, size_t bytes);

/* Pop at most one pending hardware action emitted by Material UI.
 * Returns 1 if an action was popped (*op_out != AVH_ACT_NONE), 0 if empty, <0 on error. */
extern int32_t material_native_action_take(uint32_t focus, uint32_t *op_out, int32_t *arg0_out,
                                           int32_t *arg1_out);

#ifdef __cplusplus
}
#endif

#endif
