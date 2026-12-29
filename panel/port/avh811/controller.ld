/* India CVJ2791-G, ARM state. AVH file offset + 0x200fe600 = XIP address.
 * This link is only for the replacement Home component. The original reset
 * vector, scheduler and peripheral initialization stay in the base image. */
OUTPUT_FORMAT(elf32-littlearm)
OUTPUT_ARCH(arm)
ENTRY(avh_construct)
EXTERN(material_display_report material_native_display_report)
MEMORY {
    XIP (rx) : ORIGIN = 0x20e00000, LENGTH = 2M
    LOCAL (rw) : ORIGIN = 0xa11b0f00, LENGTH = 64K
}

stock_constructor = 0x20665c74;
stock_morecore = 0x2015d174;
stock_tick = 0x20334d18;
stock_dispatch = 0x202d02a4;
stock_drain = 0x202d00dc;
stock_window = 0x204243c8;
stock_invalidate = 0x202d0188;
stock_present = 0x2032ad84;
stock_picture_adjust = 0x2031823c;
stock_backlight_duty = 0x20383444;
stock_dimmer_mode = 0x2037266c;
stock_datetime_get = 0x20383664;
stock_balance = 0x20384704;
stock_fader = 0x20384738;
stock_rear_out = 0x20383fb0;
stock_stage_ready = 0x2038445c;
stock_audio_can_stage = 0x20517608;
stock_bass_boost = 0x2038442c;
stock_loudness_level = 0x20384444;
stock_auto_level = 0x20383fc8;
stock_retriever = 0x20384028;
stock_audio_value = 0x203845e8;
stock_audio_cmd = 0x20384660;
stock_audio_can_eq = 0x205c7d84;
stock_audio_level_blocked = 0x2051d118;
stock_speaker_mode = 0x20383d40;
stock_eq_preset = 0x203841ec;
stock_sub_enabled = 0x20384204;
stock_sub_level = 0x20383d58;
stock_eq_band_0 = 0x203841bc;
stock_eq_band_1 = 0x203841a4;
stock_eq_band_2 = 0x2038418c;
stock_eq_band_3 = 0x20384174;
stock_eq_band_4 = 0x2038415c;
stock_eq_band_5 = 0x20384144;
stock_eq_band_6 = 0x2038412c;
stock_eq_band_7 = 0x20384114;
stock_eq_band_8 = 0x203840fc;
stock_eq_band_9 = 0x203840e4;
stock_eq_band_10 = 0x203840cc;
stock_eq_band_11 = 0x203840b4;
stock_eq_band_12 = 0x2038409c;
stock_sub_cutoff = 0x20383dd0;
stock_sub_slope = 0x20383e60;
stock_sub_phase = 0x20383ef0;
stock_front_source = 0x20385648;
stock_source_list = 0x203855dc;
stock_source_masks = 0x20385668;
stock_select_source = 0x2045fe90;
stock_win_exists = 0x204242e4;
stock_win_open = 0x20424fbc;
stock_win_close = 0x20425270;
stock_carplay_active = 0x2036fc14;
stock_carplay_interrupt = 0x2036fbb4;
stock_aap_connected = 0x20463730;
stock_aap_allowed = 0x2045e2ac;
stock_aap_show = 0x20463ba0;
stock_aap_interrupt = 0x203de4ac;
stock_bt_audio_setting = 0x20383154;
stock_usb_device_type = 0x2037356c;
stock_ext_mode = 0x2037262c;
stock_idl_state = 0x204b3ed4;
stock_radio_band_type = 0x203829e8;
stock_radio_subband = 0x203829d0;
stock_radio_freq = 0x2038292c;
stock_radio_ps = 0x203828c8;
stock_bt_connected = 0x2036b670;
stock_bt_play_state = 0x203e15e0;
stock_bt_title = 0x203e1458;
stock_bt_artist = 0x203e1448;
stock_usb_media_type = 0x20389128;
stock_usb_play_state = 0x20388fa0;

SECTIONS {
    .text : ALIGN(16) {
        KEEP(*(.text.avh_construct .text.avh_dispatch .text.avh_drain .text.avh_present))
        *(.text .text.*)
    } > XIP
    .rodata : ALIGN(64) {
        KEEP(*(.rodata.MATERIAL_SOURCE))
        *(.rodata .rodata.*)
    } > XIP
    .data : ALIGN(16) {
        __data_start = .;
        *(.data .data.*)
        . = ALIGN(4);
        __data_end = .;
    } > LOCAL AT> XIP
    __data_load = LOADADDR(.data);
    __rom_end = LOADADDR(.data) + SIZEOF(.data);
    .bss (NOLOAD) : ALIGN(16) {
        __zero_start = .;
        *(.bss .bss.* COMMON)
        . = ALIGN(16);
        __zero_end = .;
    } > LOCAL
    __stack_top = ORIGIN(LOCAL) + LENGTH(LOCAL);
    __stack_floor = __stack_top - 48K;
    ASSERT(DEFINED(material_display_report) && DEFINED(material_native_display_report),
           "missing display report entry point")
    ASSERT(__zero_end <= __stack_floor, "controller data exceeds reserved RAM")
    ASSERT(__rom_end <= ORIGIN(XIP) + LENGTH(XIP), "application exceeds XIP slot")
    /DISCARD/ : { *(.ARM.exidx* .ARM.extab* .comment .note* .llvm_addrsig) }
}
