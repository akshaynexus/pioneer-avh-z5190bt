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
stock_gfx_flush = 0x20327b7c;
stock_picture_adjust = 0x2031823c;
stock_backlight_duty = 0x20383444;
stock_dimmer_mode = 0x2037266c;
stock_datetime_get = 0x20383664;
stock_datetime_set = 0x20383ba0;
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
stock_hp_front = 0x20383f80;
stock_hp_rear = 0x20383d28;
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
stock_radio_setting = 0x2038c084;
stock_radio_subband = 0x203829d0;
stock_radio_freq = 0x2038292c;
stock_radio_ps = 0x203828c8;
stock_radio_pty = 0x20382914;
stock_radio_pty_group = 0x203828fc;
stock_wheel_stage = 0x2044a0d8;
stock_wheel_connection_set = 0x2038bebc;
stock_wheel_family_set = 0x2038bed0;
stock_wheel_table = 0x204605c8;
stock_wheel_assign = 0x204617f4;
stock_bt_connected = 0x2036b670;
stock_bt_play_state = 0x203e15e0;
stock_bt_title = 0x203e1458;
stock_bt_artist = 0x203e1448;
stock_bt_album = 0x203e1438;
stock_usb_media_type = 0x20389128;
stock_usb_play_state = 0x20388fa0;
stock_master_vol = 0x203844d4;
stock_main_mute = 0x20384554;
stock_guidance_volume = 0x203845c8;
stock_guidance_mute = 0x2038451c;
stock_app_mix_kind = 0x203e04fc;
stock_mix_channel = 0x20528ff4;
stock_btaudio_cmd = 0x203e14f8;
stock_bt_elapsed = 0x203e15c8;
stock_bt_total = 0x203e15b0;
stock_bt_repeat = 0x203e1570;
stock_bt_shuffle = 0x203e1548;
stock_bt_paired_list = 0x2036e5e0;
stock_bt_active_slot = 0x2036b748;
stock_bt_select_device = 0x2036dac0;
stock_bt_audio_set = 0x2038bc3c;
stock_bt_audio_server = 0x2036ca38;
stock_bt_open_menu = 0x2047a2d4;
stock_phone_open = 0x2045e0f4;
stock_radio_cmd = 0x20382fac;
stock_radio_presets = 0x203e52c8;
stock_usb_cmd = 0x2038a2cc;
stock_usb_elapsed_min = 0x20389630;
stock_usb_elapsed_sec = 0x203895bc;
stock_usb_total_min = 0x203890b4;
stock_usb_total_sec = 0x20389040;
stock_spk_level_fl = 0x20383db8;
stock_spk_level_fr = 0x20383da0;
stock_spk_level_rl = 0x20383d88;
stock_spk_level_rr = 0x20383d70;
stock_listen_pos = 0x2038439c;
stock_ta_mode = 0x203843b4;
stock_ta_fl = 0x20384384;
stock_ta_fr = 0x2038436c;
stock_ta_rl = 0x20384354;
stock_ta_rr = 0x2038433c;
stock_ta_sub = 0x20384324;
stock_sla_level = 0x2038421c;
stock_autoeq_enabled = 0x203843cc;
stock_autoeq_mic = 0x203843e4;
stock_autoeq_measured = 0x203843fc;
stock_autoeq_status = 0x20384414;
stock_parking_brake = 0x203744f4;
stock_dimmer_persist_ok = 0x202e44b8;
stock_dimmer_profile = 0x205d526c;
stock_dimmer_persist = 0x203e79a4;
stock_smartphone_mode = 0x2037242c;
stock_smartphone_mode_set = 0x203734bc;
stock_usb_mtp_mode = 0x2038b86c;
stock_usb_mtp_set = 0x2038bee4;
stock_carplay_audio_req = 0x2036fb10;
stock_carplay_dev_id = 0x2036fb54;
stock_aap_media_focus = 0x203de4d4;
stock_aap_nav_audio = 0x203de4fc;
stock_aap_video_focus = 0x203de574;
stock_aap_media_title = 0x203de460;
stock_aap_call_active = 0x204638dc;
stock_bt_hfp_state = 0x2036be90;
stock_bt_info_bank = 0x2039a004;
stock_bt_connect = 0x2036e07c;
stock_bt_disconnect = 0x2036def4;
stock_bt_delete = 0x2036ee5c;
stock_bt_cmd = 0x2036e2f4;
stock_bt_clear_mem = 0x2036e434;
stock_bt_autoconn = 0x2036b6d4;
stock_bt_visibility = 0x2036b6c4;
stock_bt_autoanswer = 0x2036be60;
stock_bt_hfp_slot = 0x2036b798;
stock_bt_call_slot = 0x2036b5f0;
stock_bt_other_call = 0x2036b5cc;
stock_bt_other_hfp = 0x2036b788;
stock_bt_answer = 0x2036c600;
stock_bt_hangup = 0x2036c4ec;
stock_bt_pin_set = 0x2036bf68;
stock_bt_dial = 0x2036cbec;
stock_bt_control_bank = 0x20393328;
stock_bt_pair_digits = 0x2036bd88;
stock_bt_pair_accept = 0x2036e3ac;
stock_pair_prompt = 0x2046eb98;
stock_pair_result = 0x2046ee9c;
stock_bt_ready = 0x2036b6f4;
stock_bt_busy1 = 0x2036b6e4;
stock_bt_busy2 = 0x2036b690;
stock_bt_del_ready = 0x2036b45c;
stock_bt_connect_busy = 0x2037954c;
stock_usb_title = 0x2038af08;
stock_usb_artist = 0x2038af28;
stock_usb_album = 0x2038af6c;
stock_usb_folder = 0x2038aec8;
stock_usb_filename = 0x2038aee8;
stock_usb_repeat = 0x2038971c;
stock_usb_shuffle = 0x203896a4;
stock_media_begin = 0x203e5a0c;
stock_media_scroll = 0x203e59e8;
stock_media_enter = 0x203e5968;
stock_media_up = 0x203e5990;
stock_media_text = 0x20399f98;
stock_disc_track_no = 0x203e33a8;
stock_disc_folder_no = 0x203e3484;
stock_usb_pick = 0x2038b724;
stock_disc_pick = 0x203e3c64;
stock_cd_pick = 0x203e3c10;
stock_disc_form = 0x203e370c;
stock_disc_state = 0x203e372c;
stock_disc_text = 0x203e3888;
stock_disc_cmd = 0x203e3a2c;
stock_disc_repeat = 0x203e2eb0;
stock_disc_shuffle = 0x203e2dd0;
stock_aux_setting = 0x20383164;
stock_aux_set = 0x2038bc50;
stock_av_setting = 0x20383174;
stock_av_options = 0x204d8afc;
stock_beep_setting = 0x2038b964;
stock_bt_ring = 0x2036d100;
stock_bt_ring_toggle = 0x2036c004;
stock_av_signal = 0x20426024;
stock_av_signal_saved = 0x2038ba54;
stock_av_signal_set = 0x20426660;
stock_aux_signal = 0x20426044;
stock_aux_signal_saved = 0x2038ba34;
stock_aux_signal_set = 0x20426630;
stock_app_radio_sound = 0x20383114;
stock_app_radio_sound_set = 0x203837a8;
stock_app_radio_link = 0x203e051c;
stock_auto_mix = 0x20425f14;
stock_auto_mix_saved = 0x20383a24;
stock_auto_mix_set = 0x20383ab0;
stock_auto_mix_cache_set = 0x20425f04;
stock_demo_setting = 0x2038b924;
stock_demo_set = 0x2038bd2c;
stock_demo_event = 0x2036b23c;
stock_driver_side = 0x20372ad4;
stock_driver_side_set = 0x20372b30;
stock_aa_launch = 0x20372ab4;
stock_aa_launch_set = 0x203741d4;
stock_mute_level = 0x20383034;
stock_keyboard_lang = 0x20425fb4;
stock_keyboard_lang_saved = 0x2038ba14;
stock_keyboard_lang_set = 0x20426728;
stock_mix_time = 0x20389970;
stock_mix_profile = 0x202e5294;
stock_mix_duration_set = 0x20389fdc;
stock_mix_display = 0x20426064;
stock_mix_display_set = 0x204265fc;
stock_mix_display_saved = 0x2038b89c;
stock_mix_settings_set = 0x203899d4;
stock_mix_flag = 0x203898cc;
stock_mix_flag_set = 0x2038b5b8;
stock_mix_transition_set = 0x20389cac;
stock_mix_profile_set = 0x202e5340;
stock_mix_style = 0x203899c0;
stock_mix_style_set = 0x2038a484;
stock_mix_custom = 0x20389ab8;
stock_mix_flash = 0x20383054;
stock_system_value = 0x20383268;
stock_key_mode = 0x203836f0;
stock_key_tone = 0x20383544;
stock_key_level = 0x2038352c;
stock_dvd_aspect = 0x2038358c;
stock_video_blocked = 0x20423acc;
stock_aux_video_state = 0x203e13c8;
stock_fit_route = 0x20462a18;
stock_fit_get = 0x20462fb8;
stock_fit_set = 0x20462ff4;
stock_dvd_angle = 0x20383574;
stock_dvd_auto = 0x2038355c;
stock_photo_interval = 0x203835a4;
stock_dvd_subtitle = 0x203835ec;
stock_dvd_audio = 0x20383604;
stock_dvd_menu = 0x203835d4;
stock_key_notify = 0x20392200;
stock_mix_status = 0x20399fb4;
stock_cam_setting = 0x20383790;
stock_cam_polarity = 0x2038379c;
stock_cam_signal = 0x20426054;
stock_cam_signal_set = 0x20426618;
stock_cam_signal_saved = 0x2038ba24;
stock_cam_guides = 0x20372a60;
stock_cam_mode = 0x20425fa4;
stock_cam_allowed = 0x20415328;
stock_cam_prepare = 0x20373408;
stock_cam_manual = 0x20408270;
stock_cam_start = 0x20426a7c;
stock_cam_cmd = 0x20383838;
stock_cam_guides_set = 0x20372a54;
stock_settings_depth_set = 0x204d9154;
stock_settings_page_set = 0x2044c5f0;
stock_settings_push = 0x204dadd0;
stock_fw_version_buf = 0x20399f7c;
stock_mecha_version = 0x20372a48;
stock_isc_send = 0x2013eddc;
/* Artwork record getters, see art.h. */
stock_art_pending = 0x20371f88;
stock_art_current = 0x20371fc4;
stock_art_spare = 0x20372060;

SECTIONS {
    .text : ALIGN(16) {
        KEEP(*(.text.avh_construct .text.avh_dispatch .text.avh_drain .text.avh_present .text.avh_pair_prompt .text.avh_pair_result .text.avh_wheel_stage))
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
