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
    AVH_LOG_DIAG = 16
};

/* Outbound hardware action opcodes dequeued by material_native_action_take().
 * Safety invariants (verified from CVJ2791-G.avh disassembly):
 * - AVH_ACT_REAR_OUT MUST use guarded stock_audio_cmd(67/68), NEVER 61/62.
 * - AVH_ACT_AUTOEQ MUST use guarded stock_audio_cmd(12/11), NEVER 29/30.
 * - AVH_ACT_TA_MODE opens stock TA window 63, NEVER sends 55/56.
 */
enum avh_native_action {
    AVH_ACT_NONE = 0,
    AVH_ACT_VOL_UP = 1,           /* stock_audio_cmd(0, 0) */
    AVH_ACT_VOL_DOWN = 2,         /* stock_audio_cmd(1, 0) */
    AVH_ACT_MUTE_TOGGLE = 3,      /* arg0 = expected stock mute state */
    AVH_ACT_ATT_TOGGLE = 4,       /* stock_audio_cmd(4, 0) */
    AVH_ACT_SPK_LEVEL = 5,        /* arg0=ch(0..3), arg1=delta(-1/+1) */
    AVH_ACT_LISTEN_POS = 6,       /* arg0=pos(0..4) -> stock_audio_cmd(49+pos, 0) */
    AVH_ACT_SLA = 7,              /* arg0=db(-4..+4), arg1=expected stock front source */
    AVH_ACT_TA_SET = 80,          /* arg0=1 Off/2 On, arg1=mode:seat:previous (8 bits each) */
    AVH_ACT_TA_STEP = 81,         /* arg0=2*channel + increment flag, same arg1 with live step */
    AVH_ACT_TA_MODE = 8,          /* Opens Pioneer TA window 63 (stock_win_open(63,110,0,0)) */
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
    AVH_ACT_SOURCE_OFF = 22,      /* expected front, 0 or AVH_ACT_SYSTEM_INFO */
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
    AVH_ACT_MEDIA_LIST = 39,      /* arg1=expected front USB 16 or Disc 6 */
    AVH_ACT_PHONE_VOLUME = 48,    /* arg0=-1 or +1, arg1=expected stream ticket. */
    AVH_ACT_DAP_SYNC = 40         /* arg0=flags(0..14), HP(15..18), curve(19..20). arg1=width,L,R bytes. */
};

/* Exact 404-byte live hardware telemetry snapshot (matches NativeTelemetry in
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
    uint32_t bt_call_token;
    uint8_t bt_pin_ready; /* 0 blocked, 1 editable, 2 pairing */
    uint8_t ta_steps[5];  /* Front L/R, rear L/R, subwoofer */
    uint8_t ta_mask;      /* TA channels 0..4, full-range pair 5, DAP2 build 6, TA writable 7 */
    uint8_t cam_guides, cam_mode, cam_allowed;
    uint8_t cam_polarity, cam_signal;
    uint32_t phone_volume; /* Confirmed Bluetooth stream ticket, zero if unknown. */
};
_Static_assert(sizeof(struct avh_telemetry) == 404, "404-byte native telemetry struct");

/* Push live Master Volume (0..40 or 0xff), mute state (0..3), and whether
 * Pioneer's Volume/Mute OSD is active (1 -> display Material Volume HUD).
 * Returns MATERIAL_FRAME (1) if repaint needed, 0 if unchanged, <0 on error. */
extern int32_t material_native_volume(uint32_t focus, uint8_t vol, uint8_t mute_mode,
                                      uint8_t show_hud);

/* Push live hardware telemetry snapshot (404 bytes) into Rust.
 * Returns MATERIAL_FRAME (1) if a visible diagnostics/device/BT page changed. */
extern int32_t material_native_telemetry(uint32_t focus, const struct avh_telemetry *t,
                                         size_t bytes);

/* Append one compact timestamped controller event to Rust's ring-buffer debug
 * log (stored in ARENA heap, zero C .bss). Returns MATERIAL_FRAME if the Debug
 * Log page is currently open, else 0. */
extern int32_t material_native_log(uint32_t ms, uint8_t tag, uint8_t a, uint8_t b, uint32_t val);

/* Pop at most one pending hardware action emitted by Material UI.
 * Returns 1 if an action was popped (*op_out != AVH_ACT_NONE), 0 if empty, <0 on error. */
extern int32_t material_native_action_take(uint32_t focus, uint32_t *op_out, int32_t *arg0_out,
                                           int32_t *arg1_out);

#ifdef __cplusplus
}
#endif

#endif
