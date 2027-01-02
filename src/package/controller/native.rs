//! Link the cooperative Home application into one exact, local 8.11 image.
//! The existing controller owns reset, task creation, peripherals and updates.
//! This module only creates regular files in a new build directory.
use super::{base, file, payload, readback, replace, META, START, STOP};
use crate::{check, inspect::word, sha, Result};
use object::{
    elf::{PF_R, PF_W, PF_X, PT_GNU_STACK, PT_LOAD},
    read::elf::{ElfFile32, ProgramHeader},
    Architecture, Endianness, Object, ObjectKind, ObjectSymbol, SymbolKind,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Component, Path, PathBuf},
    process::Command,
};

const BIAS: usize = 0x2010_0000 - START;
const SLOT: usize = 0xd0_1a00;
const LIMIT: usize = 0xf0_1a00;
const XIP: usize = BIAS + SLOT;
const FIRST: usize = 0xa11b_0ec8;
const LOCAL: usize = 0xa11b_0f00;
const FLOOR: usize = LOCAL + 0x4000;
const STACK_TOP: usize = LOCAL + 65536;
const ARENA: usize = 0x1c_0000;
const RESERVED_END: usize = STACK_TOP + ARENA;
const RESERVATION_BYTES: usize = RESERVED_END - FIRST;
const STOCK_HEAP_END: usize = 0xa15f_0000;
const CANDIDATE: &str = "CVJ2791-G.avh.candidate";
const CTOR: usize = 0xc1_5080;
// AVH file offset, existing callee (also a file offset), linked function.
const CALLS: [(usize, usize, &str); 7] = [
    (0x31a414, 0x1d1ca4, "avh_dispatch"),
    (0x31a5a4, 0x1d1adc, "avh_drain"),
    (0x22e814, 0x22c784, "avh_present"),
    (0x231080, 0x22c784, "avh_present"),
    (0x3079e8, 0x370598, "avh_pair_prompt"),
    (0x3079d4, 0x37089c, "avh_pair_result"),
    (0x362160, 0x34bad8, "avh_wheel_stage"),
];
// Single early stock_morecore reservation before any tasks; late stock_malloc is forbidden.
const SERVICES: [(&str, usize); 271] = [
    ("stock_constructor", 0x567674),
    ("stock_morecore", 0x05eb74),
    ("stock_tick", 0x236718),
    ("stock_dispatch", 0x1d1ca4),
    ("stock_drain", 0x1d1adc),
    ("stock_window", 0x325dc8),
    ("stock_invalidate", 0x1d1b88),
    ("stock_present", 0x22c784),
    ("stock_gfx_flush", 0x22957c),
    ("stock_picture_adjust", 0x219c3c),
    ("stock_backlight_duty", 0x284e44),
    ("stock_dimmer_mode", 0x27406c),
    ("stock_datetime_get", 0x285064),
    ("stock_datetime_set", 0x2855a0),
    ("stock_balance", 0x286104),
    ("stock_fader", 0x286138),
    ("stock_rear_out", 0x2859b0),
    ("stock_stage_ready", 0x285e5c),
    ("stock_audio_can_stage", 0x419008),
    ("stock_bass_boost", 0x285e2c),
    ("stock_loudness_level", 0x285e44),
    ("stock_auto_level", 0x2859c8),
    ("stock_retriever", 0x285a28),
    ("stock_audio_value", 0x285fe8),
    ("stock_audio_cmd", 0x286060),
    ("stock_audio_can_eq", 0x4c9784),
    ("stock_audio_level_blocked", 0x41eb18),
    ("stock_speaker_mode", 0x285740),
    ("stock_eq_preset", 0x285bec),
    ("stock_sub_enabled", 0x285c04),
    ("stock_sub_level", 0x285758),
    ("stock_eq_band_0", 0x285bbc),
    ("stock_eq_band_1", 0x285ba4),
    ("stock_eq_band_2", 0x285b8c),
    ("stock_eq_band_3", 0x285b74),
    ("stock_eq_band_4", 0x285b5c),
    ("stock_eq_band_5", 0x285b44),
    ("stock_eq_band_6", 0x285b2c),
    ("stock_eq_band_7", 0x285b14),
    ("stock_eq_band_8", 0x285afc),
    ("stock_eq_band_9", 0x285ae4),
    ("stock_eq_band_10", 0x285acc),
    ("stock_eq_band_11", 0x285ab4),
    ("stock_eq_band_12", 0x285a9c),
    ("stock_sub_cutoff", 0x2857d0),
    ("stock_sub_slope", 0x285860),
    ("stock_sub_phase", 0x2858f0),
    ("stock_front_source", 0x287048),
    ("stock_source_list", 0x286fdc),
    ("stock_source_masks", 0x287068),
    ("stock_select_source", 0x361890),
    ("stock_win_exists", 0x325ce4),
    ("stock_win_open", 0x3269bc),
    ("stock_win_close", 0x326c70),
    ("stock_carplay_active", 0x271614),
    ("stock_carplay_interrupt", 0x2715b4),
    ("stock_aap_connected", 0x365130),
    ("stock_aap_allowed", 0x35fcac),
    ("stock_aap_show", 0x3655a0),
    ("stock_aap_interrupt", 0x2dfeac),
    ("stock_bt_audio_setting", 0x284b54),
    ("stock_usb_device_type", 0x274f6c),
    ("stock_ext_mode", 0x27402c),
    ("stock_idl_state", 0x3b58d4),
    ("stock_radio_band_type", 0x2843e8),
    ("stock_radio_setting", 0x28da84),
    ("stock_radio_subband", 0x2843d0),
    ("stock_radio_freq", 0x28432c),
    ("stock_radio_ps", 0x2842c8),
    ("stock_radio_pty", 0x284314),
    ("stock_radio_pty_group", 0x2842fc),
    ("stock_wheel_stage", 0x34bad8),
    ("stock_wheel_connection_set", 0x28d8bc),
    ("stock_wheel_family_set", 0x28d8d0),
    ("stock_wheel_table", 0x361fc8),
    ("stock_wheel_assign", 0x3631f4),
    ("stock_bt_connected", 0x26d070),
    ("stock_bt_play_state", 0x2e2fe0),
    ("stock_bt_title", 0x2e2e58),
    ("stock_bt_artist", 0x2e2e48),
    ("stock_bt_album", 0x2e2e38),
    ("stock_usb_media_type", 0x28ab28),
    ("stock_usb_play_state", 0x28a9a0),
    ("stock_master_vol", 0x285ed4),
    ("stock_main_mute", 0x285f54),
    ("stock_guidance_volume", 0x285fc8),
    ("stock_guidance_mute", 0x285f1c),
    ("stock_app_mix_kind", 0x2e1efc),
    ("stock_mix_channel", 0x42a9f4),
    ("stock_btaudio_cmd", 0x2e2ef8),
    ("stock_bt_elapsed", 0x2e2fc8),
    ("stock_bt_total", 0x2e2fb0),
    ("stock_bt_repeat", 0x2e2f70),
    ("stock_bt_shuffle", 0x2e2f48),
    ("stock_bt_paired_list", 0x26ffe0),
    ("stock_bt_active_slot", 0x26d148),
    ("stock_bt_select_device", 0x26f4c0),
    ("stock_bt_audio_set", 0x28d63c),
    ("stock_bt_audio_server", 0x26e438),
    ("stock_bt_open_menu", 0x37bcd4),
    ("stock_phone_open", 0x35faf4),
    ("stock_radio_cmd", 0x2849ac),
    ("stock_radio_presets", 0x2e6cc8),
    ("stock_usb_cmd", 0x28bccc),
    ("stock_usb_elapsed_min", 0x28b030),
    ("stock_usb_elapsed_sec", 0x28afbc),
    ("stock_usb_total_min", 0x28aab4),
    ("stock_usb_total_sec", 0x28aa40),
    ("stock_spk_level_fl", 0x2857b8),
    ("stock_spk_level_fr", 0x2857a0),
    ("stock_spk_level_rl", 0x285788),
    ("stock_spk_level_rr", 0x285770),
    ("stock_listen_pos", 0x285d9c),
    ("stock_ta_mode", 0x285db4),
    ("stock_sla_level", 0x285c1c),
    ("stock_aux_setting", 0x284b64),
    ("stock_aux_set", 0x28d650),
    ("stock_av_setting", 0x284b74),
    ("stock_av_options", 0x3da4fc),
    ("stock_beep_setting", 0x28d364),
    ("stock_bt_ring", 0x26eb00),
    ("stock_bt_ring_toggle", 0x26da04),
    ("stock_av_signal", 0x327a24),
    ("stock_av_signal_saved", 0x28d454),
    ("stock_av_signal_set", 0x328060),
    ("stock_aux_signal", 0x327a44),
    ("stock_aux_signal_saved", 0x28d434),
    ("stock_aux_signal_set", 0x328030),
    ("stock_app_radio_sound", 0x284b14),
    ("stock_app_radio_sound_set", 0x2851a8),
    ("stock_app_radio_link", 0x2e1f1c),
    ("stock_auto_mix", 0x327914),
    ("stock_auto_mix_saved", 0x285424),
    ("stock_auto_mix_set", 0x2854b0),
    ("stock_auto_mix_cache_set", 0x327904),
    ("stock_demo_setting", 0x28d324),
    ("stock_demo_set", 0x28d72c),
    ("stock_demo_event", 0x26cc3c),
    ("stock_driver_side", 0x2744d4),
    ("stock_driver_side_set", 0x274530),
    ("stock_aa_launch", 0x2744b4),
    ("stock_aa_launch_set", 0x275bd4),
    ("stock_mute_level", 0x284a34),
    ("stock_keyboard_lang", 0x3279b4),
    ("stock_keyboard_lang_saved", 0x28d414),
    ("stock_keyboard_lang_set", 0x328128),
    ("stock_mix_time", 0x28b370),
    ("stock_mix_profile", 0x1e6c94),
    ("stock_mix_duration_set", 0x28b9dc),
    ("stock_mix_display", 0x327a64),
    ("stock_mix_display_set", 0x327ffc),
    ("stock_mix_display_saved", 0x28d29c),
    ("stock_mix_settings_set", 0x28b3d4),
    ("stock_mix_flag", 0x28b2cc),
    ("stock_mix_flag_set", 0x28cfb8),
    ("stock_mix_transition_set", 0x28b6ac),
    ("stock_mix_profile_set", 0x1e6d40),
    ("stock_mix_style", 0x28b3c0),
    ("stock_mix_style_set", 0x28be84),
    ("stock_mix_custom", 0x28b4b8),
    ("stock_mix_flash", 0x284a54),
    ("stock_system_value", 0x284c68),
    ("stock_key_mode", 0x2850f0),
    ("stock_key_tone", 0x284f44),
    ("stock_key_level", 0x284f2c),
    ("stock_dvd_aspect", 0x284f8c),
    ("stock_dvd_angle", 0x284f74),
    ("stock_dvd_auto", 0x284f5c),
    ("stock_photo_interval", 0x284fa4),
    ("stock_dvd_subtitle", 0x284fec),
    ("stock_dvd_audio", 0x285004),
    ("stock_dvd_menu", 0x284fd4),
    ("stock_key_notify", 0x293c00),
    ("stock_mix_status", 0x29b9b4),
    ("stock_ta_fl", 0x285d84),
    ("stock_ta_fr", 0x285d6c),
    ("stock_ta_rl", 0x285d54),
    ("stock_ta_rr", 0x285d3c),
    ("stock_ta_sub", 0x285d24),
    ("stock_bt_call_slot", 0x26cff0),
    ("stock_bt_other_call", 0x26cfcc),
    ("stock_bt_other_hfp", 0x26d188),
    ("stock_bt_answer", 0x26e000),
    ("stock_bt_hangup", 0x26deec),
    ("stock_bt_pin_set", 0x26d968),
    ("stock_bt_dial", 0x26e5ec),
    ("stock_bt_control_bank", 0x294d28),
    ("stock_cam_setting", 0x285190),
    ("stock_cam_polarity", 0x28519c),
    ("stock_cam_signal", 0x327a54),
    ("stock_cam_signal_set", 0x328018),
    ("stock_cam_signal_saved", 0x28d424),
    ("stock_cam_guides", 0x274460),
    ("stock_cam_mode", 0x3279a4),
    ("stock_cam_allowed", 0x316d28),
    ("stock_cam_prepare", 0x274e08),
    ("stock_cam_manual", 0x309c70),
    ("stock_cam_start", 0x32847c),
    ("stock_cam_cmd", 0x285238),
    ("stock_cam_guides_set", 0x274454),
    ("stock_settings_depth_set", 0x3dab54),
    ("stock_settings_page_set", 0x34dff0),
    ("stock_settings_push", 0x3dc7d0),
    ("stock_fw_version_buf", 0x29b97c),
    ("stock_mecha_version", 0x274448),
    ("stock_isc_send", 0x0407dc),
    ("stock_autoeq_enabled", 0x285dcc),
    ("stock_autoeq_mic", 0x285de4),
    ("stock_autoeq_measured", 0x285dfc),
    ("stock_autoeq_status", 0x285e14),
    ("stock_parking_brake", 0x275ef4),
    ("stock_dimmer_persist_ok", 0x1e5eb8),
    ("stock_dimmer_profile", 0x4d6c6c),
    ("stock_dimmer_persist", 0x2e93a4),
    ("stock_smartphone_mode", 0x273e2c),
    ("stock_smartphone_mode_set", 0x274ebc),
    ("stock_usb_mtp_mode", 0x28d26c),
    ("stock_usb_mtp_set", 0x28d8e4),
    ("stock_carplay_audio_req", 0x271510),
    ("stock_carplay_dev_id", 0x271554),
    ("stock_aap_media_focus", 0x2dfed4),
    ("stock_aap_nav_audio", 0x2dfefc),
    ("stock_aap_video_focus", 0x2dff74),
    ("stock_aap_media_title", 0x2dfe60),
    ("stock_aap_call_active", 0x3652dc),
    ("stock_bt_hfp_state", 0x26d890),
    ("stock_bt_info_bank", 0x29ba04),
    ("stock_bt_connect", 0x26fa7c),
    ("stock_bt_disconnect", 0x26f8f4),
    ("stock_bt_delete", 0x27085c),
    ("stock_bt_cmd", 0x26fcf4),
    ("stock_bt_clear_mem", 0x26fe34),
    ("stock_bt_autoconn", 0x26d0d4),
    ("stock_bt_visibility", 0x26d0c4),
    ("stock_bt_autoanswer", 0x26d860),
    ("stock_bt_hfp_slot", 0x26d198),
    ("stock_bt_ready", 0x26d0f4),
    ("stock_bt_busy1", 0x26d0e4),
    ("stock_bt_busy2", 0x26d090),
    ("stock_bt_del_ready", 0x26ce5c),
    ("stock_bt_connect_busy", 0x27af4c),
    ("stock_usb_title", 0x28c908),
    ("stock_usb_artist", 0x28c928),
    ("stock_usb_album", 0x28c96c),
    ("stock_art_pending", 0x273988),
    ("stock_art_current", 0x2739c4),
    ("stock_art_spare", 0x273a60),
    ("stock_usb_folder", 0x28c8c8),
    ("stock_usb_filename", 0x28c8e8),
    ("stock_usb_repeat", 0x28b11c),
    ("stock_usb_shuffle", 0x28b0a4),
    ("stock_media_begin", 0x2e740c),
    ("stock_media_scroll", 0x2e73e8),
    ("stock_media_enter", 0x2e7368),
    ("stock_media_up", 0x2e7390),
    ("stock_media_text", 0x29b998),
    ("stock_disc_track_no", 0x2e4da8),
    ("stock_disc_folder_no", 0x2e4e84),
    ("stock_usb_pick", 0x28d124),
    ("stock_disc_pick", 0x2e5664),
    ("stock_cd_pick", 0x2e5610),
    ("stock_disc_form", 0x2e510c),
    ("stock_disc_state", 0x2e512c),
    ("stock_disc_text", 0x2e5288),
    ("stock_disc_cmd", 0x2e542c),
    ("stock_disc_repeat", 0x2e48b0),
    ("stock_disc_shuffle", 0x2e47d0),
    ("stock_bt_pair_digits", 0x26d788),
    ("stock_bt_pair_accept", 0x26fdac),
    ("stock_pair_prompt", 0x370598),
    ("stock_pair_result", 0x37089c),
];

struct Application {
    bytes: Vec<u8>,
    symbols: BTreeMap<&'static str, usize>,
}
fn application(bytes: &[u8], source: &str) -> Result<Application> {
    let elf = ElfFile32::<Endianness>::parse(bytes)?;
    check(
        elf.kind() == ObjectKind::Executable
            && elf.is_little_endian()
            && elf.architecture() == Architecture::Arm
            && elf.entry() == XIP as u64,
        "Expected the fixed-address ARM32 Home application",
    )?;
    let endian = elf.endian();
    let mut parts = Vec::new();
    for part in elf.elf_program_headers() {
        match part.p_type(endian) {
            PT_LOAD => parts.push(part),
            PT_GNU_STACK if part.p_flags(endian) == PF_R | PF_W => (),
            _ => return Err("Unexpected ELF program header".into()),
        }
    }
    check(parts.len() == 4, "Expected code, constants, data and BSS")?;
    let mut output = Vec::new();
    let mut extents = [(0usize, 0usize); 4];
    let mut data_load = 0;
    for (i, part) in parts.into_iter().enumerate() {
        let run = part.p_vaddr(endian) as usize;
        let load = part.p_paddr(endian) as usize;
        let mem = part.p_memsz(endian) as usize;
        let data = part
            .data(endian, bytes)
            .map_err(|_| "Truncated load section")?;
        let end = run.checked_add(mem).ok_or("Segment address overflow")?;
        let flags = [PF_R | PF_X, PF_R, PF_R | PF_W, PF_R | PF_W][i];
        check(
            mem > 0 && run.is_multiple_of(16) && part.p_flags(endian) == flags,
            "Invalid controller segment alignment or permissions",
        )?;
        match i {
            0 | 1 => check(
                run == load && (i != 0 || run == XIP),
                "Invalid execute-in-place segment",
            )?,
            2 => {
                check(
                    run == LOCAL && end <= FLOOR && end.is_multiple_of(4),
                    "Data overlaps stack",
                )?;
                data_load = load;
            }
            _ => check(
                data.is_empty()
                    && load == run
                    && run >= extents[2].1
                    && end <= FLOOR
                    && end.is_multiple_of(4),
                "Invalid zero region or stack overlap",
            )?,
        }
        extents[i] = (run, end);
        if i != 3 {
            let offset = load
                .checked_sub(XIP)
                .ok_or("Load address below application slot")?;
            check(
                offset == output.len().next_multiple_of(if i == 1 { 64 } else { 16 })
                    && mem == data.len()
                    && offset.checked_add(mem).is_some_and(|v| v <= LIMIT - SLOT),
                "Load segments overlap or leave the application slot",
            )?;
            output.resize(offset, 0);
            output.extend_from_slice(data);
        }
    }
    for sym in elf.symbols() {
        let name = sym.name().unwrap_or("");
        check(
            name != "stock_malloc",
            "Late stock_malloc binding is forbidden; use single early stock_morecore reservation",
        )?;
        if sym.is_undefined() {
            check(
                name.is_empty() || name == "__aeabi_unwind_cpp_pr0",
                &format!("Unexpected undefined symbol: {name}"),
            )?;
        }
    }
    let mut symbols = BTreeMap::new();
    for (name, expected) in SERVICES.into_iter().map(|(n, a)| (n, a + BIAS)).chain([
        ("__data_start", LOCAL),
        ("__data_end", extents[2].1),
        ("__data_load", data_load),
        ("__zero_start", extents[3].0),
        ("__zero_end", extents[3].1),
        ("__stack_floor", FLOOR),
        ("__stack_top", STACK_TOP),
        ("__rom_end", XIP + output.len()),
        ("avh_construct", XIP),
    ]) {
        let mut matches = elf.symbols().filter(|sym| sym.name().ok() == Some(name));
        let sym = matches
            .next()
            .ok_or_else(|| format!("Link missing {name}"))?;
        check(
            matches.next().is_none() && !sym.is_undefined() && sym.address() == expected as u64,
            &format!("Wrong binding for {name}"),
        )?;
        symbols.insert(name, expected);
    }
    for name in [
        "avh_construct",
        "avh_drain",
        "avh_dispatch",
        "avh_present",
        "avh_pair_prompt",
        "avh_pair_result",
        "avh_wheel_stage",
        "avh_call",
        "material_board_fault",
        "material_event",
        "material_clock",
        "material_display_report",
        "material_playback",
        "material_projection",
        "material_native_start",
        "material_native_pixels",
        "material_native_sound",
        "material_native_seed",
        "material_native_stage",
        "material_native_stage_seed",
        "material_native_tone",
        "material_native_tone_seed",
        "material_status",
        "material_resume",
        "material_suspend",
        "material_native_display_report",
        "material_native_volume",
        "material_native_telemetry",
        "material_native_log",
        "material_native_action_take",
        "material_native_catalog",
        "material_native_cover",
        "material_bt_art",
        "material_native_dial_take",
        "material_native_prefs",
        "material_native_prefs_restore",
        "MATERIAL_SOURCE",
        "state",
    ] {
        let mut matches = elf.symbols().filter(|sym| sym.name().ok() == Some(name));
        let sym = matches.next().ok_or_else(|| format!("Missing {name}"))?;
        let start = sym.address() as usize;
        let end = start
            .checked_add(sym.size() as usize)
            .ok_or("Symbol wraps")?;
        let segment = match name {
            "MATERIAL_SOURCE" => 1,
            "state" => 3,
            _ => 0,
        };
        let (low, high) = extents[segment];
        check(
            matches.next().is_none()
                && sym.is_definition()
                && (sym.is_global() || segment == 3)
                && start.is_multiple_of(4)
                && start >= low
                && end > start
                && end <= high
                && sym.kind()
                    == if segment == 0 {
                        SymbolKind::Text
                    } else {
                        SymbolKind::Data
                    },
            &format!("Invalid {name} position or linkage"),
        )?;
        if segment == 1 {
            check(
                source.len() == 64
                    && source.bytes().all(|x| x.is_ascii_hexdigit())
                    && source.bytes().any(|x| x != b'0')
                    && &output[start - XIP..end - XIP] == source.as_bytes(),
                "Rebuild the application from this exact source tree",
            )?;
        }
        symbols.insert(name, start);
    }
    Ok(Application {
        bytes: output,
        symbols,
    })
}

fn branch(from: usize, to: usize) -> Result<u32> {
    check(
        from.is_multiple_of(4)
            && to.is_multiple_of(4)
            && from <= u32::MAX as usize
            && to <= u32::MAX as usize,
        "Expected ARM state call sites",
    )?;
    let delta = to as i64 - from as i64 - 8;
    check(
        (-(1 << 25)..(1 << 25)).contains(&delta),
        "ARM call out of range",
    )?;
    Ok(0xeb00_0000 | (((delta >> 2) as u32) & 0x00ff_ffff))
}
fn changes(app: &Application) -> Result<BTreeMap<usize, (u32, u32)>> {
    let mut words = BTreeMap::from([(
        CTOR,
        (
            (BIAS + SERVICES[0].1) as u32,
            app.symbols["avh_construct"] as u32,
        ),
    )]);
    for (site, old, new) in CALLS {
        let before = branch(BIAS + site, BIAS + old)?;
        let after = branch(BIAS + site, app.symbols[new])?;
        check(
            words.insert(site, (before, after)).is_none(),
            "Duplicate call site",
        )?;
    }
    for &site in words.keys() {
        check(
            site.is_multiple_of(4)
                && site >= START
                && site + 4 <= STOP - META
                && (site + 4 <= SLOT || site >= LIMIT),
            "Patch site outside safe controller range",
        )?;
    }
    Ok(words)
}
fn integrate(stock: &[u8], app: &Application) -> Result<Vec<u8>> {
    base(stock)?;
    check(
        !app.bytes.is_empty()
            && app.bytes.len() <= LIMIT - SLOT
            && stock[SLOT..LIMIT].iter().all(|&x| x == 0xff),
        "Application slot is occupied or too small",
    )?;
    let mut rom = stock[START..STOP].to_vec();
    rom[SLOT - START..SLOT - START + app.bytes.len()].copy_from_slice(&app.bytes);
    for (site, (old, new)) in changes(app)? {
        check(
            word(stock, site) == old as usize && old != new,
            "Unexpected stock call or initializer",
        )?;
        rom[site - START..site - START + 4].copy_from_slice(&new.to_le_bytes());
    }
    payload(stock, &rom)?;
    let image = replace(stock, &rom)?;
    readback(stock, &image, &rom)?;
    check(
        undo(&image, app)? == stock,
        "Integrated image failed exact stock rollback",
    )?;
    Ok(image)
}

/// Undo only this link's edits, without copying any ROM bytes from the
/// original. This proves reversibility of the file transformation alone.
fn undo(image: &[u8], app: &Application) -> Result<Vec<u8>> {
    super::verify(image)?;
    let mut rom = image[START..STOP].to_vec();
    for (site, (old, new)) in changes(app)? {
        check(
            word(image, site) == new as usize,
            "Candidate calls changed since link",
        )?;
        rom[site - START..site - START + 4].copy_from_slice(&old.to_le_bytes());
    }
    check(
        image.get(SLOT..SLOT + app.bytes.len()) == Some(&app.bytes[..]),
        "Application readback changed",
    )?;
    rom[SLOT - START..SLOT - START + app.bytes.len()].fill(0xff);
    let original = replace(image, &rom)?;
    base(&original)?;
    Ok(original)
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    let mut out = fs::File::create_new(path)?;
    out.write_all(data)?;
    out.sync_all()?;
    Ok(())
}

const RECONSTRUCT_DOC: &str = "\
AVH-Z5190BT 8.11 (India /XNID) — Reconstructed Local Stock File Only\n\
====================================================================\n\
\n\
This file was reconstructed on disk from the local Material 07 candidate\n\
package by reversing only the documented native Home edits and verifying all\n\
37 container word-sums plus the pinned India 8.11 SHA-256.\n\
\n\
Important limits:\n\
- This reconstructs only the pinned India /XNID 8.11 stock file on disk.\n\
- It is NOT a backup of any specific receiver's prior installed version.\n\
- It is NOT physical device recovery and has NOT been tested with a USB\n\
  updater or real receiver hardware.\n\
\n\
Verify locally with:\n\
  sha256sum --check SHA256SUMS\n";

fn json_str<'a>(root: &'a Value, path: &[&str]) -> Result<&'a str> {
    let mut cur = root;
    for key in path {
        cur = cur
            .get(*key)
            .ok_or_else(|| format!("image.json missing {key}"))?;
    }
    cur.as_str()
        .ok_or_else(|| format!("image.json field {} must be a string", path.join(".")).into())
}

fn json_u64(root: &Value, path: &[&str]) -> Result<u64> {
    let mut cur = root;
    for key in path {
        cur = cur
            .get(*key)
            .ok_or_else(|| format!("image.json missing {key}"))?;
    }
    cur.as_u64()
        .ok_or_else(|| format!("image.json field {} must be an integer", path.join(".")).into())
}

fn check_existing_reconstruction(dest: &Path, original: &[u8], sums_text: &str) -> Result<()> {
    let meta = fs::symlink_metadata(dest)?;
    check(
        meta.is_dir() && !meta.file_type().is_symlink(),
        "Reconstruction destination exists and is not a local directory",
    )?;
    let got_avh = file(
        &dest.join(super::NAME),
        original.len() as u64,
        original.len() as u64,
    )?;
    check(
        got_avh == original && sha(&got_avh) == crate::SHA,
        "Existing reconstructed stock file differs; refusing to overwrite",
    )?;
    let got_doc = file(&dest.join("STOCK-RECONSTRUCTION.txt"), 1, 64 * 1024)?;
    check(
        got_doc == RECONSTRUCT_DOC.as_bytes(),
        "Existing STOCK-RECONSTRUCTION.txt differs; refusing to overwrite",
    )?;
    let got_sums = file(&dest.join("SHA256SUMS"), 1, 64 * 1024)?;
    check(
        got_sums == sums_text.as_bytes(),
        "Existing SHA256SUMS differs; refusing to overwrite",
    )?;
    check(
        fs::read_dir(dest)?.count() == 3,
        "Unexpected extra files in existing reconstruction directory",
    )?;
    Ok(())
}

fn reconstruct_in(builds: &Path) -> Result<(PathBuf, bool)> {
    let builds_meta = fs::symlink_metadata(builds)?;
    check(
        builds_meta.is_dir() && !builds_meta.file_type().is_symlink(),
        "Expected a local Builds directory",
    )?;
    let link = builds.join("native-latest");
    let link_meta = fs::symlink_metadata(&link)?;
    check(
        link_meta.file_type().is_symlink(),
        "Expected Builds/native-latest symlink to a published native bundle",
    )?;
    let target = fs::read_link(&link)?;
    let mut comps = target.components();
    let name = match (comps.next(), comps.next()) {
        (Some(Component::Normal(name)), None) => name,
        _ => {
            return Err(
                "Refusing out-of-tree or multi-component Builds/native-latest target".into(),
            )
        }
    };
    let bundle = builds.join(name);
    let bundle_meta = fs::symlink_metadata(&bundle)?;
    check(
        bundle_meta.is_dir() && !bundle_meta.file_type().is_symlink(),
        "Builds/native-latest must point to a local bundle directory under Builds",
    )?;

    let manifest_bytes = file(&bundle.join("image.json"), 2, 1024 * 1024)?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
    let source = json_str(&manifest, &["source_sha256"])?;
    let expected_cand_sha = json_str(&manifest, &["sha256"])?;
    let expected_cand_len = json_u64(&manifest, &["bytes"])?;
    let expected_elf_sha = json_str(&manifest, &["application", "elf_sha256"])?;
    let expected_app_sha = json_str(&manifest, &["application", "sha256"])?;
    let expected_app_len = json_u64(&manifest, &["application", "bytes"])?;
    check(
        json_str(&manifest, &["file"])? == CANDIDATE
            && json_str(&manifest, &["base_sha256"])? == crate::SHA
            && expected_cand_len == 56_409_088,
        "Unsupported or mismatched native image.json metadata",
    )?;

    let elf = file(&bundle.join("controller.elf"), 52, 16 * 1024 * 1024)?;
    check(
        sha(&elf) == expected_elf_sha,
        "controller.elf digest disagrees with image.json",
    )?;
    let app = application(&elf, source)?;
    check(
        app.bytes.len() as u64 == expected_app_len && sha(&app.bytes) == expected_app_sha,
        "Embedded application bytes disagree with image.json",
    )?;

    let candidate = file(
        &bundle.join(CANDIDATE),
        expected_cand_len,
        expected_cand_len,
    )?;
    check(
        sha(&candidate) == expected_cand_sha,
        "Candidate image digest disagrees with image.json",
    )?;

    // Reverse only the linked native edits, verify all 37 sums and crate::SHA.
    let original = undo(&candidate, &app)?;
    check(
        original.len() == 56_409_088 && sha(&original) == crate::SHA,
        "Reconstructed stock image failed pinned India 8.11 SHA-256 verification",
    )?;

    let dest = builds.join(format!(
        "AVH-Z5190BT-8.11-stock-reconstructed-{}",
        &crate::SHA[..12]
    ));
    let sums_text = format!(
        "{}  {}\n{}  STOCK-RECONSTRUCTION.txt\n",
        crate::SHA,
        super::NAME,
        sha(RECONSTRUCT_DOC.as_bytes()),
    );
    if fs::symlink_metadata(&dest).is_ok() {
        check_existing_reconstruction(&dest, &original, &sums_text)?;
        return Ok((dest, true));
    }

    let stage = builds.join(format!(
        ".reconstruct-{}-{}",
        std::process::id(),
        &expected_cand_sha[..8]
    ));
    fs::create_dir(&stage)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&stage, fs::Permissions::from_mode(0o700));
    }
    let write_result = (|| -> Result<()> {
        let avh_path = stage.join(super::NAME);
        save(&avh_path, &original)?;
        let readback_avh = file(&avh_path, original.len() as u64, original.len() as u64)?;
        check(
            readback_avh == original && sha(&readback_avh) == crate::SHA,
            "Reconstructed stock file failed disk readback verification",
        )?;
        save(
            &stage.join("STOCK-RECONSTRUCTION.txt"),
            RECONSTRUCT_DOC.as_bytes(),
        )?;
        save(&stage.join("SHA256SUMS"), sums_text.as_bytes())?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_dir_all(&stage);
        return Err(err);
    }
    if let Err(err) = fs::rename(&stage, &dest) {
        let _ = fs::remove_dir_all(&stage);
        if fs::symlink_metadata(&dest).is_ok() {
            check_existing_reconstruction(&dest, &original, &sums_text)?;
            return Ok((dest, true));
        }
        return Err(err.into());
    }
    Ok((dest, false))
}

pub fn original() -> Result<()> {
    check(
        env::args_os().nth(2).is_none(),
        "Usage: pioneer native-original (no path arguments; reads Builds/native-latest)",
    )?;
    let (dest, reused) = reconstruct_in(Path::new("Builds"))?;
    let status = if reused {
        "Verified existing"
    } else {
        "Reconstructed and verified"
    };
    println!(
        "{status} pinned India /XNID 8.11 stock file on disk at {}/{}. SHA-256 {}.",
        dest.display(),
        super::NAME,
        crate::SHA
    );
    println!("Disk reconstruction of pinned India 8.11 only. Not a backup of a unit's prior installed version and not physical device recovery.");
    Ok(())
}

fn write_versioned(base: &[u8], major: u8, minor: u8, out_path: &Path) -> Result<String> {
    let bumped = crate::package::bump_part0_version(base, major, minor)?;
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = out_path.with_extension(format!("avh.tmp.{}", std::process::id()));
    let write_res = (|| -> Result<()> {
        save(&tmp, &bumped)?;
        let readback = file(&tmp, bumped.len() as u64, bumped.len() as u64)?;
        check(readback == bumped, "Versioned AVH readback mismatch")?;
        crate::package::verify_version(&readback, major, minor)?;
        fs::rename(&tmp, out_path)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(sha(&bumped))
}

/// Export Builds/native-latest/CVJ2791-G.avh.candidate with a strictly newer
/// Part 0 version (e.g. 8.12) so Pioneer's USB updater (`0x202e9224`) accepts
/// it on a bench receiver already running 8.11.
pub fn export_version() -> Result<()> {
    let ver_str = env::args()
        .nth(2)
        .ok_or("Usage: pioneer native-export-version <MM.mm> <out.avh>")?;
    let out_arg = env::args_os()
        .nth(3)
        .ok_or("Usage: pioneer native-export-version <MM.mm> <out.avh>")?;
    check(
        env::args_os().nth(4).is_none(),
        "Unexpected extra arguments to native-export-version",
    )?;
    let (major, minor) = crate::package::parse_version(&ver_str)?;
    let builds = Path::new("Builds");
    let link = builds.join("native-latest");
    check(
        fs::symlink_metadata(&link)?.file_type().is_symlink(),
        "Expected Builds/native-latest symlink to a published native bundle",
    )?;
    let target = fs::read_link(&link)?;
    let mut comps = target.components();
    let name = match (comps.next(), comps.next()) {
        (Some(Component::Normal(name)), None) => name,
        _ => return Err("Refusing out-of-tree Builds/native-latest target".into()),
    };
    let bundle = builds.join(name);
    let manifest: Value =
        serde_json::from_slice(&file(&bundle.join("image.json"), 2, 1024 * 1024)?)?;
    let expected_sha = json_str(&manifest, &["sha256"])?;
    let expected_len = json_u64(&manifest, &["bytes"])?;
    let candidate = file(&bundle.join(CANDIDATE), expected_len, expected_len)?;
    check(
        sha(&candidate) == expected_sha,
        "Builds/native-latest candidate SHA-256 disagrees with image.json",
    )?;
    let out_path = Path::new(&out_arg);
    let digest = write_versioned(&candidate, major, minor, out_path)?;
    println!(
        "Exported Material 07 Part 0 version {major:02}.{minor:02} ({}) to {}. SHA-256 {digest}. All 37 block sums verified.",
        u32::from(major) * 100 + u32::from(minor),
        out_path.display()
    );
    Ok(())
}

/// Export unmodified stock 8.11 controller code with a strictly newer Part 0
/// version (e.g. 8.13) for bench return-to-stock over USB when a unit already
/// reports 8.12+. A unit that took a Linux overlay also rejects Part 1 `820`,
/// so the optional `P1_VER` labels the byte-identical stock Linux higher.
pub fn export_stock_version() -> Result<()> {
    const USAGE: &str = "Usage: pioneer stock-export-version <MM.mm> <out.avh> [P1_VER]";
    let ver_str = env::args().nth(2).ok_or(USAGE)?;
    let out_arg = env::args_os().nth(3).ok_or(USAGE)?;
    let p1_str = env::args().nth(4);
    check(
        env::args_os().nth(5).is_none(),
        "Unexpected extra arguments to stock-export-version",
    )?;
    let (major, minor) = crate::package::parse_version(&ver_str)?;
    let stock = crate::checked_image()?;
    let out_path = Path::new(&out_arg);
    let (digest, linux) = match p1_str {
        None => (write_versioned(&stock, major, minor, out_path)?, 820),
        Some(value) => {
            let p1_ver: u32 = value.parse()?;
            let combined = crate::package::stock_dual_version(&stock, major, minor, p1_ver)?;
            if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            save(out_path, &combined)?;
            let readback = file(out_path, combined.len() as u64, combined.len() as u64)?;
            check(
                readback == combined,
                "Stock dual-version AVH readback mismatch",
            )?;
            crate::package::verify_versions(&readback, major, minor, p1_ver)?;
            (sha(&readback), p1_ver)
        }
    };
    println!(
        "Exported unmodified stock code with Part 0 version {major:02}.{minor:02} ({}) and Linux version {linux} to {}. SHA-256 {digest}. All 37 block sums verified.",
        u32::from(major) * 100 + u32::from(minor),
        out_path.display()
    );
    Ok(())
}

/// Export Material 07 Part 0 (`MM.mm`) combined with the Part 1 Linux
/// real-time stereo ALSA PCM rootfs (`part1_ver`, e.g. `821`).
pub fn export_linux_dap() -> Result<()> {
    let ver_str = env::args()
        .nth(2)
        .ok_or("Usage: pioneer native-export-linux-dap <MM.mm> <P1_VER> <out.avh>")?;
    let p1_str = env::args()
        .nth(3)
        .ok_or("Usage: pioneer native-export-linux-dap <MM.mm> <P1_VER> <out.avh>")?;
    let out_arg = env::args_os()
        .nth(4)
        .ok_or("Usage: pioneer native-export-linux-dap <MM.mm> <P1_VER> <out.avh>")?;
    check(
        env::args_os().nth(5).is_none(),
        "Unexpected extra arguments to native-export-linux-dap",
    )?;
    let (major, minor) = crate::package::parse_version(&ver_str)?;
    let p1_ver: u32 = p1_str.parse()?;
    // The controller starts querying the diagnostic bridge with this version.
    check(
        (823..=9999).contains(&p1_ver),
        "P1_VER must be 823..9999, and higher than the Linux version already on the unit",
    )?;
    let builds = Path::new("Builds");
    let link = builds.join("native-latest");
    check(
        fs::symlink_metadata(&link)?.file_type().is_symlink(),
        "Expected Builds/native-latest symlink to a published native bundle",
    )?;
    let target = fs::read_link(&link)?;
    let mut comps = target.components();
    let name = match (comps.next(), comps.next()) {
        (Some(Component::Normal(name)), None) => name,
        _ => return Err("Refusing out-of-tree Builds/native-latest target".into()),
    };
    let bundle = builds.join(name);
    let manifest: Value =
        serde_json::from_slice(&file(&bundle.join("image.json"), 2, 1024 * 1024)?)?;
    let expected_sha = json_str(&manifest, &["sha256"])?;
    let expected_len = json_u64(&manifest, &["bytes"])?;
    let candidate = file(&bundle.join(CANDIDATE), expected_len, expected_len)?;
    check(
        sha(&candidate) == expected_sha,
        "Builds/native-latest candidate SHA-256 disagrees with image.json",
    )?;
    let source = String::from_utf8(crate::run(
        std::process::Command::new("tools/source.sh").arg("--digest"),
    )?)?;
    check(
        json_str(&manifest, &["source_sha256"])? == source.trim(),
        "Builds/native-latest was built from different sources. Run ./build.sh receiver-native again",
    )?;
    let dap_rootfs = crate::stage::build_linux_dap_rootfs()?;
    let combined =
        crate::package::compose_dual_version(&candidate, &dap_rootfs, major, minor, p1_ver)?;
    let out_path = Path::new(&out_arg);
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    save(out_path, &combined)?;
    let readback = file(out_path, combined.len() as u64, combined.len() as u64)?;
    check(readback == combined, "Linux overlay AVH readback mismatch")?;
    crate::package::verify_versions(&readback, major, minor, p1_ver)?;
    let digest = sha(&readback);
    let free = (0x354b400usize - 0x225f400usize) - dap_rootfs.len();
    println!(
        "Exported Material 07 Part 0 {major:02}.{minor:02} ({}) + Part 1 Linux DAP ({p1_ver}, XZ rootfs {} B, {} B free) to {}. SHA-256 {digest}. All 37 block sums verified.",
        u32::from(major) * 100 + u32::from(minor),
        dap_rootfs.len(),
        free,
        out_path.display()
    );
    Ok(())
}

pub fn build() -> Result<()> {
    let arg = env::args_os()
        .nth(2)
        .ok_or("Use ./build.sh receiver-native")?;
    check(
        env::args_os().nth(3).is_none(),
        "Unexpected extra arguments to native-assemble",
    )?;
    let dir = Path::new(&arg);
    check(
        dir.parent() == Some(Path::new("Builds"))
            && dir
                .file_name()
                .is_some_and(|s| s.to_string_lossy().starts_with(".native."))
            && fs::symlink_metadata("Builds")?.is_dir()
            && fs::symlink_metadata(dir)?.is_dir(),
        "Expected a new build directory under Builds",
    )?;
    let source = String::from_utf8(crate::run(Command::new("tools/source.sh").arg("--digest"))?)?;
    let source = source.trim();
    if let Ok(expected) = env::var("AVH_HOME_SOURCE") {
        check(
            expected == source,
            "Source tree changed during build; restart ./build.sh receiver-native",
        )?;
    }
    let elf = file(&dir.join("controller.elf"), 52, 16 * 1024 * 1024)?;
    let app = application(&elf, source)?;
    let extracted = file(&dir.join("controller.bin"), 4, (LIMIT - SLOT) as u64)?;
    check(
        extracted == app.bytes,
        "ELF and extracted application bytes disagree",
    )?;
    let stock = crate::checked_image()?;
    let image = integrate(&stock, &app)?;
    let path = dir.join(CANDIDATE);
    save(&path, &image)?;
    let disk = file(&path, image.len() as u64, image.len() as u64)?;
    check(
        image == disk && undo(&disk, &app)? == stock,
        "Candidate or original failed byte readback",
    )?;
    let sites = changes(&app)?
        .keys()
        .map(|v| format!("0x{v:08x}"))
        .collect::<Vec<_>>();
    let report = json!({
        "receiver":"Pioneer AVH-Z5190BT","base_region_assumed":"India /XNID",
        "base_sha256":crate::SHA,"source_sha256":source,"version_unchanged":"8.11",
        "file":CANDIDATE,"sha256":sha(&disk),"bytes":disk.len(),
        "application":{"elf_sha256":sha(&elf),"bytes":app.bytes.len(),"sha256":sha(&app.bytes),
            "xip_file_offset":SLOT,"capacity_bytes":LIMIT-SLOT,"symbols":app.symbols,
            "site_file_offsets":sites,"stack_bytes":49152,"arena_bytes":ARENA,
            "allocation_mode":"single_early_stock_morecore","late_stock_malloc":false,
            "reservation_start":FIRST,"reservation_end":RESERVED_END,
            "reservation_bytes":RESERVATION_BYTES,"arena_start":STACK_TOP,
            "stock_heap_remaining_bytes":STOCK_HEAP_END-RESERVED_END},
        "unchanged":{"reset":true,"kernel_tasks":true,"updater":true,"linux_payload":true,"product_trailer":true},
        "sums_verified":37,"stock_file_round_trip":true,"hardware_rollback_verified":false,
        "physical_recovery":null,"hardware_validated":false,"boot_verified":false,
        "updater_acceptance":null,"real_unit_support":null,
        "wireless_carplay_verified":false,"wireless_android_auto_verified":false,
        "wired_usb_projection_handoff_bound":true,"stock_source_routing_bound":true,
        "stock_transport_control_bound":true,
        "stock_eq_subwoofer_connected":true,"stock_sound_readback_bound":true,
        "stock_stage_balance_fader_bound":true,"stock_tone_bound":true,
        "stock_tone_controls":["bass_boost","loudness","auto_level","sound_retriever"],
        "preamp_local_only":true,"dsp_connected":false,
        "multichannel_phone_audio":false,"apple_music_atmos":false,
        "stock_dimmer_connected":true,"stock_clock_readback_bound":true,
        "physical_backlight_verified":false,
        "display_refresh_changed":false,"recommended_for_usb":false
    });
    save(
        &dir.join("image.json"),
        (serde_json::to_string_pretty(&report)? + "\n").as_bytes(),
    )?;
    println!("Native Home application, {} bytes. Verified all 37 sums and the exact stock file round trip.",app.bytes.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid 4-segment ARM32 ELF matching `controller.ld`
    /// without needing external toolchains or vendor files.
    fn synthetic_elf_with_extra(source: &str, extra_abs: &[(&str, u32)]) -> Vec<u8> {
        fn put(buf: &mut [u8], off: usize, v: u32) {
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        const PHDR: usize = 52;
        const PHNUM: usize = 5;
        const TEXT_OFF: usize = 0x200;
        const TEXT_LEN: usize = 192;
        const RODATA_OFF: usize = 0x280;
        const RODATA_LEN: usize = 64;
        const DATA_OFF: usize = 0x2c0;
        const DATA_LEN: usize = 16;
        const BSS_LEN: usize = 32;
        const SYMS_OFF: usize = 0x400;
        const STR_OFF: usize = 0x1800;
        const SHDR_OFF: usize = 0x3800;

        let text_va = XIP as u32;
        let rodata_va = (XIP + TEXT_LEN) as u32;
        let data_va = LOCAL as u32;
        let data_pa = (XIP + TEXT_LEN + RODATA_LEN) as u32;
        let bss_va = (LOCAL + DATA_LEN) as u32;
        let rom_end = (XIP + TEXT_LEN + RODATA_LEN + DATA_LEN) as u32;

        let mut buf = vec![0u8; SHDR_OFF + 7 * 40];
        // ELF header (32-bit, little-endian, ARM, Executable)
        buf[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        put(&mut buf, 16, 0x0028_0002); // e_type=ET_EXEC, e_machine=EM_ARM
        put(&mut buf, 20, 1); // e_version
        put(&mut buf, 24, text_va); // e_entry
        put(&mut buf, 28, PHDR as u32); // e_phoff
        put(&mut buf, 32, SHDR_OFF as u32); // e_shoff
        put(&mut buf, 36, 0x0500_0000); // e_flags (EABI5)
        put(&mut buf, 40, (32 << 16) | 52); // e_ehsize=52, e_phentsize=32
        put(&mut buf, 44, (40 << 16) | (PHNUM as u32)); // e_phnum=5, e_shentsize=40
        put(&mut buf, 48, (6 << 16) | 7); // e_shnum=7, e_shstrndx=6

        // Program headers: 4 PT_LOAD + 1 PT_GNU_STACK (RW)
        let phdrs: [[u32; 8]; 5] = [
            [
                PT_LOAD,
                TEXT_OFF as u32,
                text_va,
                text_va,
                TEXT_LEN as u32,
                TEXT_LEN as u32,
                PF_R | PF_X,
                16,
            ],
            [
                PT_LOAD,
                RODATA_OFF as u32,
                rodata_va,
                rodata_va,
                RODATA_LEN as u32,
                RODATA_LEN as u32,
                PF_R,
                64,
            ],
            [
                PT_LOAD,
                DATA_OFF as u32,
                data_va,
                data_pa,
                DATA_LEN as u32,
                DATA_LEN as u32,
                PF_R | PF_W,
                16,
            ],
            [
                PT_LOAD,
                0,
                bss_va,
                bss_va,
                0,
                BSS_LEN as u32,
                PF_R | PF_W,
                16,
            ],
            [PT_GNU_STACK, 0, 0, 0, 0, 0, PF_R | PF_W, 0],
        ];
        for (i, vals) in phdrs.into_iter().enumerate() {
            let p = PHDR + i * 32;
            for (j, v) in vals.into_iter().enumerate() {
                put(&mut buf, p + j * 4, v);
            }
        }

        // Fill segment payloads
        for w in 0..(TEXT_LEN / 4) {
            put(&mut buf, TEXT_OFF + w * 4, 0xe12f_ff1e); // bx lr
        }
        let src_bytes = source.as_bytes();
        let copy_len = src_bytes.len().min(RODATA_LEN);
        buf[RODATA_OFF..RODATA_OFF + copy_len].copy_from_slice(&src_bytes[..copy_len]);
        for w in 0..(DATA_LEN / 4) {
            put(&mut buf, DATA_OFF + w * 4, 0x1122_3344 + w as u32);
        }

        // Section names in section 6 (.strtab shared as shstrtab + strtab)
        let sec_names = b"\x00.text\x00.rodata\x00.data\x00.bss\x00.symtab\x00.strtab\x00";
        buf[STR_OFF..STR_OFF + sec_names.len()].copy_from_slice(sec_names);
        let mut str_pos = sec_names.len();

        // Symbols: index 0 is null; local symbol `state` must precede globals.
        // (name, addr, size, info, shndx)
        let mut syms: Vec<(&str, u32, u32, u8, u16)> = vec![
            ("state", bss_va, 16, 0x01, 4), // STB_LOCAL, STT_OBJECT, .bss
        ];
        // Globals: required functions in .text (shndx 1), MATERIAL_SOURCE in .rodata (shndx 2)
        let funcs = [
            "avh_construct",
            "avh_drain",
            "avh_dispatch",
            "avh_present",
            "avh_pair_prompt",
            "avh_pair_result",
        "avh_wheel_stage",
            "avh_call",
            "material_board_fault",
            "material_event",
            "material_clock",
            "material_display_report",
            "material_playback",
            "material_projection",
            "material_native_start",
            "material_native_pixels",
            "material_native_sound",
            "material_native_seed",
            "material_native_stage",
            "material_native_stage_seed",
            "material_native_tone",
            "material_native_tone_seed",
            "material_status",
            "material_resume",
            "material_suspend",
            "material_native_display_report",
            "material_native_volume",
            "material_native_telemetry",
            "material_native_log",
            "material_native_action_take",
            "material_native_catalog",
            "material_native_cover",
            "material_bt_art",
            "material_native_dial_take",
            "material_native_prefs",
            "material_native_prefs_restore",
        ];
        assert!(funcs.len() * 4 <= TEXT_LEN);
        for (i, name) in funcs.into_iter().enumerate() {
            syms.push((name, text_va + (i as u32) * 4, 4, 0x12, 1)); // STB_GLOBAL, STT_FUNC
        }
        syms.push(("MATERIAL_SOURCE", rodata_va, 64, 0x11, 2)); // STB_GLOBAL, STT_OBJECT
        for (name, off) in SERVICES {
            syms.push((name, (off + BIAS) as u32, 0, 0x10, 0xfff1)); // SHN_ABS
        }
        for &(name, addr) in extra_abs {
            syms.push((name, addr, 0, 0x10, 0xfff1));
        }
        for (name, addr) in [
            ("__data_start", data_va),
            ("__data_end", data_va + DATA_LEN as u32),
            ("__data_load", data_pa),
            ("__zero_start", bss_va),
            ("__zero_end", bss_va + BSS_LEN as u32),
            ("__stack_floor", FLOOR as u32),
            ("__stack_top", STACK_TOP as u32),
            ("__rom_end", rom_end),
        ] {
            syms.push((name, addr, 0, 0x10, 0xfff1));
        }

        for (idx, (name, addr, size, info, shndx)) in syms.iter().enumerate() {
            let s = SYMS_OFF + (idx + 1) * 16;
            put(&mut buf, s, str_pos as u32);
            put(&mut buf, s + 4, *addr);
            put(&mut buf, s + 8, *size);
            buf[s + 12] = *info;
            buf[s + 13] = 0;
            buf[s + 14..s + 16].copy_from_slice(&shndx.to_le_bytes());
            buf[STR_OFF + str_pos..STR_OFF + str_pos + name.len()].copy_from_slice(name.as_bytes());
            str_pos += name.len() + 1;
        }
        let symtab_len = (syms.len() + 1) * 16;
        assert!(SYMS_OFF + symtab_len <= STR_OFF);
        assert!(STR_OFF + str_pos <= SHDR_OFF);

        // Section headers: 0=NULL, 1=.text, 2=.rodata, 3=.data, 4=.bss, 5=.symtab, 6=.strtab
        let shdrs: [[u32; 10]; 6] = [
            [
                1,
                1,
                6,
                text_va,
                TEXT_OFF as u32,
                TEXT_LEN as u32,
                0,
                0,
                16,
                0,
            ],
            [
                7,
                1,
                2,
                rodata_va,
                RODATA_OFF as u32,
                RODATA_LEN as u32,
                0,
                0,
                64,
                0,
            ],
            [
                15,
                1,
                3,
                data_va,
                DATA_OFF as u32,
                DATA_LEN as u32,
                0,
                0,
                16,
                0,
            ],
            [21, 8, 3, bss_va, 0, BSS_LEN as u32, 0, 0, 16, 0],
            [26, 2, 0, 0, SYMS_OFF as u32, symtab_len as u32, 6, 2, 4, 16],
            [34, 3, 0, 0, STR_OFF as u32, str_pos as u32, 0, 0, 1, 0],
        ];
        for (i, vals) in shdrs.into_iter().enumerate() {
            let base = SHDR_OFF + (i + 1) * 40;
            for (j, v) in vals.into_iter().enumerate() {
                put(&mut buf, base + j * 4, v);
            }
        }
        buf
    }
    fn synthetic_elf(source: &str) -> Vec<u8> {
        synthetic_elf_with_extra(source, &[])
    }

    #[test]
    fn stock_destinations_and_signed_range() {
        for ((site, old, _), expected) in CALLS.into_iter().zip([
            0xebfade22, 0xebfadd4c, 0xebfff7da, 0xebffedbf, 0xeb01a2ea, 0xeb01a3b0, 0xebffa65c,
        ]) {
            assert_eq!(branch(BIAS + site, BIAS + old).unwrap(), expected);
        }
        let from = 0x21000000;
        assert_eq!(branch(from, from + 8 - (1 << 25)).unwrap(), 0xeb800000);
        assert_eq!(branch(from, from + 4 + (1 << 25)).unwrap(), 0xeb7fffff);
        assert!(branch(from, from + 8 + (1 << 25)).is_err());
        assert!(branch(from, from + 4 - (1 << 25)).is_err());
        assert!(branch(from, from + 1).is_err());
        assert!(branch(from + 1, from + 8).is_err());
    }
    #[test]
    fn unrelated_or_incomplete_binary_is_rejected() {
        for input in [&b""[..], b"\x7fELF", &[0; 1024], &[255; 4096]] {
            assert!(application(input, &"b".repeat(64)).is_err());
        }
    }
    #[test]
    fn synthetic_elf_validation_and_fail_closed_rejections() {
        let source = "a1".repeat(32);
        let valid = synthetic_elf(&source);
        let app = application(&valid, &source).unwrap();
        assert_eq!(app.bytes.len(), 272);
        assert_eq!(SERVICES.len(), 271);
        assert_eq!(ARENA, 0x1c_0000);
        assert_eq!(STACK_TOP, 0xa11c_0f00);
        assert_eq!(RESERVED_END, 0xa138_0f00);
        assert_eq!(RESERVATION_BYTES, 0x1d_0038);
        assert_eq!(STOCK_HEAP_END - RESERVED_END, 2_552_064);
        assert!(!app.symbols.contains_key("stock_malloc"));
        assert_eq!(app.symbols["stock_morecore"], 0x2015_d174);
        assert_eq!(app.symbols["stock_gfx_flush"], 0x2032_7b7c);
        assert_eq!(app.symbols["avh_construct"], XIP);
        assert_eq!(app.symbols["state"], LOCAL + 16);
        assert_eq!(app.symbols["MATERIAL_SOURCE"], XIP + 192);
        assert_eq!(app.symbols["stock_picture_adjust"], 0x2031_823c);
        assert_eq!(app.symbols["stock_backlight_duty"], 0x2038_3444);
        assert_eq!(app.symbols["stock_dimmer_mode"], 0x2037_266c);
        assert_eq!(app.symbols["stock_datetime_get"], 0x2038_3664);
        assert_eq!(app.symbols["stock_datetime_set"], 0x2038_3ba0);
        assert_eq!(app.symbols["stock_balance"], 0x2038_4704);
        assert_eq!(app.symbols["stock_fader"], 0x2038_4738);
        assert_eq!(app.symbols["stock_rear_out"], 0x2038_3fb0);
        assert_eq!(app.symbols["stock_stage_ready"], 0x2038_445c);
        assert_eq!(app.symbols["stock_audio_can_stage"], 0x2051_7608);
        assert_eq!(app.symbols["stock_bass_boost"], 0x2038_442c);
        assert_eq!(app.symbols["stock_loudness_level"], 0x2038_4444);
        assert_eq!(app.symbols["stock_auto_level"], 0x2038_3fc8);
        assert_eq!(app.symbols["stock_retriever"], 0x2038_4028);
        assert_eq!(app.symbols["stock_audio_value"], 0x2038_45e8);
        assert_eq!(app.symbols["stock_audio_cmd"], 0x2038_4660);
        assert_eq!(app.symbols["stock_audio_can_eq"], 0x205c_7d84);
        assert_eq!(app.symbols["stock_audio_level_blocked"], 0x2051_d118);
        assert_eq!(app.symbols["stock_speaker_mode"], 0x2038_3d40);
        assert_eq!(app.symbols["stock_eq_preset"], 0x2038_41ec);
        assert_eq!(app.symbols["stock_sub_enabled"], 0x2038_4204);
        assert_eq!(app.symbols["stock_sub_level"], 0x2038_3d58);
        for i in 0..13usize {
            let name = format!("stock_eq_band_{i}");
            assert_eq!(
                app.symbols[name.as_str()],
                0x2038_41bc - i * 0x18,
                "VMA mismatch for {name}"
            );
        }
        assert_eq!(app.symbols["stock_eq_band_12"], 0x2038_409c);
        assert_eq!(app.symbols["stock_sub_cutoff"], 0x2038_3dd0);
        assert_eq!(app.symbols["stock_sub_slope"], 0x2038_3e60);
        assert_eq!(app.symbols["stock_sub_phase"], 0x2038_3ef0);
        for (name, expected_vma) in [
            ("stock_window", 0x2042_43c8usize),
            ("stock_front_source", 0x2038_5648),
            ("stock_source_list", 0x2038_55dc),
            ("stock_source_masks", 0x2038_5668),
            ("stock_select_source", 0x2045_fe90),
            ("stock_win_exists", 0x2042_42e4),
            ("stock_win_open", 0x2042_4fbc),
            ("stock_win_close", 0x2042_5270),
            ("stock_carplay_active", 0x2036_fc14),
            ("stock_carplay_interrupt", 0x2036_fbb4),
            ("stock_aap_connected", 0x2046_3730),
            ("stock_aap_allowed", 0x2045_e2ac),
            ("stock_aap_show", 0x2046_3ba0),
            ("stock_aap_interrupt", 0x203d_e4ac),
            ("stock_bt_audio_setting", 0x2038_3154),
            ("stock_usb_device_type", 0x2037_356c),
            ("stock_ext_mode", 0x2037_262c),
            ("stock_idl_state", 0x204b_3ed4),
            ("stock_radio_band_type", 0x2038_29e8),
            ("stock_radio_setting", 0x2038_c084),
            ("stock_radio_subband", 0x2038_29d0),
            ("stock_radio_freq", 0x2038_292c),
            ("stock_radio_ps", 0x2038_28c8),
            ("stock_radio_pty", 0x2038_2914),
            ("stock_radio_pty_group", 0x2038_28fc),
            ("stock_wheel_stage", 0x2044_a0d8),
            ("stock_wheel_connection_set", 0x2038_bebc),
            ("stock_wheel_family_set", 0x2038_bed0),
            ("stock_wheel_table", 0x2046_05c8),
            ("stock_wheel_assign", 0x2046_17f4),
            ("stock_bt_connected", 0x2036_b670),
            ("stock_bt_play_state", 0x203e_15e0),
            ("stock_bt_title", 0x203e_1458),
            ("stock_bt_artist", 0x203e_1448),
            ("stock_bt_album", 0x203e_1438),
            ("stock_usb_media_type", 0x2038_9128),
            ("stock_usb_play_state", 0x2038_8fa0),
            ("stock_master_vol", 0x2038_44d4),
            ("stock_main_mute", 0x2038_4554),
            ("stock_guidance_volume", 0x2038_45c8),
            ("stock_guidance_mute", 0x2038_451c),
            ("stock_app_mix_kind", 0x203e_04fc),
            ("stock_mix_channel", 0x2052_8ff4),
            ("stock_btaudio_cmd", 0x203e_14f8),
            ("stock_bt_elapsed", 0x203e_15c8),
            ("stock_bt_total", 0x203e_15b0),
            ("stock_bt_repeat", 0x203e_1570),
            ("stock_bt_shuffle", 0x203e_1548),
            ("stock_bt_paired_list", 0x2036_e5e0),
            ("stock_bt_active_slot", 0x2036_b748),
            ("stock_bt_select_device", 0x2036_dac0),
            ("stock_bt_audio_set", 0x2038_bc3c),
            ("stock_bt_audio_server", 0x2036_ca38),
            ("stock_bt_open_menu", 0x2047_a2d4),
            ("stock_phone_open", 0x2045_e0f4),
            ("stock_radio_cmd", 0x2038_2fac),
            ("stock_radio_presets", 0x203e_52c8),
            ("stock_usb_cmd", 0x2038_a2cc),
            ("stock_usb_elapsed_min", 0x2038_9630),
            ("stock_usb_elapsed_sec", 0x2038_95bc),
            ("stock_usb_total_min", 0x2038_90b4),
            ("stock_usb_total_sec", 0x2038_9040),
            ("stock_spk_level_fl", 0x2038_3db8),
            ("stock_spk_level_fr", 0x2038_3da0),
            ("stock_spk_level_rl", 0x2038_3d88),
            ("stock_spk_level_rr", 0x2038_3d70),
            ("stock_listen_pos", 0x2038_439c),
            ("stock_ta_mode", 0x2038_43b4),
            ("stock_sla_level", 0x2038_421c),
            ("stock_autoeq_enabled", 0x2038_43cc),
            ("stock_autoeq_mic", 0x2038_43e4),
            ("stock_autoeq_measured", 0x2038_43fc),
            ("stock_autoeq_status", 0x2038_4414),
            ("stock_parking_brake", 0x2037_44f4),
            ("stock_dimmer_persist_ok", 0x202e_44b8),
            ("stock_dimmer_profile", 0x205d_526c),
            ("stock_dimmer_persist", 0x203e_79a4),
            ("stock_smartphone_mode", 0x2037_242c),
            ("stock_smartphone_mode_set", 0x2037_34bc),
            ("stock_usb_mtp_mode", 0x2038_b86c),
            ("stock_usb_mtp_set", 0x2038_bee4),
            ("stock_bt_info_bank", 0x2039_a004),
            ("stock_bt_connect", 0x2036_e07c),
            ("stock_bt_disconnect", 0x2036_def4),
            ("stock_bt_delete", 0x2036_ee5c),
            ("stock_bt_cmd", 0x2036_e2f4),
            ("stock_bt_clear_mem", 0x2036_e434),
            ("stock_usb_title", 0x2038_af08),
            ("stock_usb_artist", 0x2038_af28),
            ("stock_usb_album", 0x2038_af6c),
            ("stock_usb_folder", 0x2038_aec8),
            ("stock_usb_filename", 0x2038_aee8),
            ("stock_usb_repeat", 0x2038_971c),
            ("stock_usb_shuffle", 0x2038_96a4),
            ("stock_media_begin", 0x203e_5a0c),
            ("stock_media_scroll", 0x203e_59e8),
            ("stock_media_enter", 0x203e_5968),
            ("stock_media_up", 0x203e_5990),
            ("stock_media_text", 0x2039_9f98),
            ("stock_disc_track_no", 0x203e_33a8),
            ("stock_disc_folder_no", 0x203e_3484),
            ("stock_usb_pick", 0x2038_b724),
            ("stock_disc_pick", 0x203e_3c64),
            ("stock_cd_pick", 0x203e_3c10),
            ("stock_disc_form", 0x203e_370c),
            ("stock_disc_state", 0x203e_372c),
            ("stock_disc_text", 0x203e_3888),
            ("stock_disc_cmd", 0x203e_3a2c),
            ("stock_disc_repeat", 0x203e_2eb0),
            ("stock_disc_shuffle", 0x203e_2dd0),
            ("stock_aux_setting", 0x2038_3164),
            ("stock_aux_set", 0x2038_bc50),
            ("stock_av_setting", 0x2038_3174),
            ("stock_av_options", 0x204d_8afc),
            ("stock_beep_setting", 0x2038_b964),
            ("stock_bt_ring", 0x2036_d100),
            ("stock_bt_ring_toggle", 0x2036_c004),
            ("stock_av_signal", 0x2042_6024),
            ("stock_av_signal_saved", 0x2038_ba54),
            ("stock_av_signal_set", 0x2042_6660),
            ("stock_aux_signal", 0x2042_6044),
            ("stock_aux_signal_saved", 0x2038_ba34),
            ("stock_aux_signal_set", 0x2042_6630),
            ("stock_app_radio_sound", 0x2038_3114),
            ("stock_app_radio_sound_set", 0x2038_37a8),
            ("stock_app_radio_link", 0x203e_051c),
            ("stock_auto_mix", 0x2042_5f14),
            ("stock_auto_mix_saved", 0x2038_3a24),
            ("stock_auto_mix_set", 0x2038_3ab0),
            ("stock_auto_mix_cache_set", 0x2042_5f04),
            ("stock_demo_setting", 0x2038_b924),
            ("stock_demo_set", 0x2038_bd2c),
            ("stock_demo_event", 0x2036_b23c),
            ("stock_driver_side", 0x2037_2ad4),
            ("stock_driver_side_set", 0x2037_2b30),
            ("stock_aa_launch", 0x2037_2ab4),
            ("stock_aa_launch_set", 0x2037_41d4),
            ("stock_mute_level", 0x2038_3034),
            ("stock_keyboard_lang", 0x2042_5fb4),
            ("stock_keyboard_lang_saved", 0x2038_ba14),
            ("stock_keyboard_lang_set", 0x2042_6728),
            ("stock_mix_time", 0x2038_9970),
            ("stock_mix_profile", 0x202e_5294),
            ("stock_mix_duration_set", 0x2038_9fdc),
            ("stock_mix_display", 0x2042_6064),
            ("stock_mix_display_set", 0x2042_65fc),
            ("stock_mix_display_saved", 0x2038_b89c),
            ("stock_mix_settings_set", 0x2038_99d4),
            ("stock_mix_flag", 0x2038_98cc),
            ("stock_mix_flag_set", 0x2038_b5b8),
            ("stock_mix_transition_set", 0x2038_9cac),
            ("stock_mix_profile_set", 0x202e_5340),
            ("stock_mix_style", 0x2038_99c0),
            ("stock_mix_style_set", 0x2038_a484),
            ("stock_mix_custom", 0x2038_9ab8),
            ("stock_mix_flash", 0x2038_3054),
            ("stock_system_value", 0x2038_3268),
            ("stock_key_mode", 0x2038_36f0),
            ("stock_key_tone", 0x2038_3544),
            ("stock_key_level", 0x2038_352c),
            ("stock_dvd_aspect", 0x2038_358c),
            ("stock_dvd_angle", 0x2038_3574),
            ("stock_dvd_auto", 0x2038_355c),
            ("stock_photo_interval", 0x2038_35a4),
            ("stock_dvd_subtitle", 0x2038_35ec),
            ("stock_dvd_audio", 0x2038_3604),
            ("stock_dvd_menu", 0x2038_35d4),
            ("stock_key_notify", 0x2039_2200),
            ("stock_mix_status", 0x2039_9fb4),
            ("stock_ta_fl", 0x2038_4384),
            ("stock_ta_fr", 0x2038_436c),
            ("stock_ta_rl", 0x2038_4354),
            ("stock_ta_rr", 0x2038_433c),
            ("stock_ta_sub", 0x2038_4324),
            ("stock_bt_call_slot", 0x2036_b5f0),
            ("stock_bt_other_call", 0x2036_b5cc),
            ("stock_bt_other_hfp", 0x2036_b788),
            ("stock_bt_answer", 0x2036_c600),
            ("stock_bt_hangup", 0x2036_c4ec),
            ("stock_bt_pin_set", 0x2036_bf68),
            ("stock_bt_dial", 0x2036_cbec),
            ("stock_bt_pair_digits", 0x2036_bd88),
            ("stock_bt_pair_accept", 0x2036_e3ac),
            ("stock_pair_prompt", 0x2046_eb98),
            ("stock_pair_result", 0x2046_ee9c),
            ("stock_bt_control_bank", 0x2039_3328),
            ("stock_cam_setting", 0x2038_3790),
            ("stock_cam_polarity", 0x2038_379c),
            ("stock_cam_signal", 0x2042_6054),
            ("stock_cam_signal_set", 0x2042_6618),
            ("stock_cam_signal_saved", 0x2038_ba24),
            ("stock_cam_guides", 0x2037_2a60),
            ("stock_cam_mode", 0x2042_5fa4),
            ("stock_cam_allowed", 0x2041_5328),
            ("stock_cam_prepare", 0x2037_3408),
            ("stock_cam_manual", 0x2040_8270),
            ("stock_cam_start", 0x2042_6a7c),
            ("stock_cam_cmd", 0x2038_3838),
            ("stock_cam_guides_set", 0x2037_2a54),
            ("stock_settings_depth_set", 0x204d_9154),
            ("stock_settings_page_set", 0x2044_c5f0),
            ("stock_settings_push", 0x204d_add0),
            ("stock_fw_version_buf", 0x2039_9f7c),
            ("stock_mecha_version", 0x2037_2a48),
            ("stock_isc_send", 0x2013_eddc),
            ("stock_art_pending", 0x2037_1f88),
            ("stock_art_current", 0x2037_1fc4),
            ("stock_art_spare", 0x2037_2060),
        ] {
            assert_eq!(app.symbols[name], expected_vma, "VMA mismatch for {name}");
        }
        assert_eq!(app.symbols["material_clock"], XIP + 10 * 4);
        assert_eq!(app.symbols["material_display_report"], XIP + 11 * 4);
        assert_eq!(app.symbols["material_playback"], XIP + 12 * 4);
        assert_eq!(app.symbols["material_projection"], XIP + 13 * 4);
        assert_eq!(app.symbols["material_native_sound"], XIP + 16 * 4);
        assert_eq!(app.symbols["material_native_seed"], XIP + 17 * 4);
        assert_eq!(app.symbols["material_native_stage"], XIP + 18 * 4);
        assert_eq!(app.symbols["material_native_stage_seed"], XIP + 19 * 4);
        assert_eq!(app.symbols["material_native_tone"], XIP + 20 * 4);
        assert_eq!(app.symbols["material_native_tone_seed"], XIP + 21 * 4);
        assert_eq!(app.symbols["material_native_display_report"], XIP + 25 * 4);

        assert_eq!(app.symbols["material_native_volume"], XIP + 26 * 4);
        assert_eq!(app.symbols["material_native_telemetry"], XIP + 27 * 4);
        assert_eq!(app.symbols["material_native_log"], XIP + 28 * 4);
        assert_eq!(app.symbols["material_native_action_take"], XIP + 29 * 4);
        assert_eq!(app.symbols["material_native_catalog"], XIP + 30 * 4);
        assert_eq!(app.symbols["material_native_cover"], XIP + 31 * 4);
        assert_eq!(app.symbols["material_bt_art"], XIP + 32 * 4);
        assert_eq!(app.symbols["material_native_dial_take"], XIP + 33 * 4);
        assert_eq!(app.symbols["material_native_prefs"], XIP + 34 * 4);
        assert_eq!(app.symbols["material_native_prefs_restore"], XIP + 35 * 4);

        // Source digest mismatches must be rejected.
        assert!(application(&valid, &"b1".repeat(32)).is_err());
        assert!(application(&valid, &"0".repeat(64)).is_err());
        assert!(application(&valid, &"a1".repeat(31)).is_err());
        assert!(application(&valid, &"z".repeat(64)).is_err());

        // Executable GNU_STACK is rejected.
        let mut exec_stack = valid.clone();
        exec_stack[52 + 4 * 32 + 24] = (PF_R | PF_W | PF_X) as u8;
        assert!(application(&exec_stack, &source).is_err());

        // Unexpected program header type (PT_INTERP = 3) is rejected.
        let mut interp = valid.clone();
        interp[52 + 4 * 32] = 3;
        assert!(application(&interp, &source).is_err());

        // Writable .text segment is rejected.
        let mut rw_text = valid.clone();
        rw_text[52 + 24] = (PF_R | PF_W | PF_X) as u8;
        assert!(application(&rw_text, &source).is_err());

        // Non-empty .bss filesz is rejected.
        let mut bss_file = valid.clone();
        bss_file[52 + 3 * 32 + 16] = 4;
        assert!(application(&bss_file, &source).is_err());

        // BSS overflowing into stack guard floor is rejected.
        let mut stack_hit = valid.clone();
        let big_bss = (FLOOR - LOCAL) as u32;
        stack_hit[52 + 3 * 32 + 20..52 + 3 * 32 + 24].copy_from_slice(&big_bss.to_le_bytes());
        assert!(application(&stack_hit, &source).is_err());

        // Wrong entry address is rejected.
        let mut bad_entry = valid.clone();
        bad_entry[24] ^= 4;
        assert!(application(&bad_entry, &source).is_err());

        // Thumb (odd) symbol address on avh_drain is rejected.
        let mut thumb_sym = valid.clone();
        // Symbol 1 = state, Symbol 2 = avh_construct, Symbol 3 = avh_drain (SYMS_OFF = 0x400)
        thumb_sym[0x400 + 3 * 16 + 4] |= 1;
        assert!(application(&thumb_sym, &source).is_err());

        // Undefined non-unwind symbol is rejected (change avh_present shndx to SHN_UNDEF=0).
        let mut undef_sym = valid.clone();
        undef_sym[0x400 + 5 * 16 + 14] = 0;
        undef_sym[0x400 + 5 * 16 + 15] = 0;
        assert!(application(&undef_sym, &source).is_err());

        // Locate each ELF32 symbol by name so adding exports cannot shift test coverage.
        let elf = ElfFile32::<Endianness>::parse(&valid[..]).unwrap();
        let sym_offset = |name: &str| 0x400 + elf.symbol_by_name(name).unwrap().index().0 * 16;
        for (name, _) in SERVICES {
            let mut bad_service = valid.clone();
            bad_service[sym_offset(name) + 4] ^= 4;
            assert!(
                application(&bad_service, &source).is_err(),
                "accepted moved service {name}"
            );
        }

        // Late stock_malloc binding is strictly forbidden (must use single early stock_morecore).
        let with_malloc =
            synthetic_elf_with_extra(&source, &[("stock_malloc", (0x555230 + BIAS) as u32)]);
        assert!(application(&with_malloc, &source).is_err());

        for name in [
            "material_clock",
            "material_display_report",
            "material_playback",
            "material_projection",
            "material_native_sound",
            "material_native_seed",
            "material_native_stage",
            "material_native_stage_seed",
            "material_native_tone",
            "material_native_tone_seed",
            "material_native_display_report",
            "material_native_volume",
            "material_native_telemetry",
            "material_native_log",
            "material_native_action_take",
            "material_native_catalog",
            "material_native_cover",
            "material_bt_art",
            "material_native_dial_take",
            "material_native_prefs",
            "material_native_prefs_restore",
        ] {
            let off = sym_offset(name);
            let mut thumb_export = valid.clone();
            thumb_export[off + 4] |= 1;
            assert!(
                application(&thumb_export, &source).is_err(),
                "accepted odd address for {name}"
            );
            let mut undefined = valid.clone();
            undefined[off + 14..off + 16].fill(0); // SHN_UNDEF
            assert!(
                application(&undefined, &source).is_err(),
                "accepted undefined export {name}"
            );
            let mut missing = valid.clone();
            missing[off..off + 4].fill(0); // Remove the name without adding an undefined symbol.
            assert!(
                application(&missing, &source).is_err(),
                "accepted missing export {name}"
            );
        }
    }
    #[test]
    fn native_stock_preimages_and_rollback() {
        if !Path::new(crate::AVH).is_file() {
            return;
        }
        let stock = crate::checked_image().unwrap();
        let source = "c3".repeat(32);
        let elf = synthetic_elf(&source);
        let app = application(&elf, &source).unwrap();

        // Confirm exact stock preimages at all patch sites and erased XIP slot.
        assert!(stock[SLOT..LIMIT].iter().all(|&b| b == 0xff));
        assert_eq!(word(&stock, CTOR), BIAS + SERVICES[0].1);
        for (site, old, _) in CALLS {
            assert_eq!(
                word(&stock, site),
                branch(BIAS + site, BIAS + old).unwrap() as usize
            );
        }

        // Integrate and prove exact byte-for-byte rollback without stock ROM bytes.
        let candidate = integrate(&stock, &app).unwrap();
        assert_ne!(candidate, stock);
        assert_eq!(undo(&candidate, &app).unwrap(), stock);

        // Fail-closed: occupied XIP slot (inside app bytes or unused tail) is rejected.
        for pos in [SLOT, SLOT + app.bytes.len(), LIMIT - 1] {
            let mut dirty_stock = stock.clone();
            dirty_stock[pos] = 0xfe;
            assert!(
                integrate(&dirty_stock, &app).is_err(),
                "accepted dirty slot at {pos:#x}"
            );
        }

        // Fail-closed: wrong preimage at constructor or any call site is rejected.
        for site in [CTOR].into_iter().chain(CALLS.map(|call| call.0)) {
            let mut bad_site = stock.clone();
            bad_site[site] ^= 1;
            assert!(
                integrate(&bad_site, &app).is_err(),
                "accepted bad preimage at {site:#x}"
            );
        }

        // Fail-closed: tampered candidate bytes are rejected on rollback.
        for pos in [
            SLOT,
            SLOT + app.bytes.len() - 1,
            CTOR,
            CALLS[0].0,
            LIMIT - 1,
            STOP + 5000,
        ] {
            let mut bad_cand = candidate.clone();
            bad_cand[pos] ^= 1;
            assert!(
                undo(&bad_cand, &app).is_err(),
                "undo accepted tamper at {pos:#x}"
            );
        }

        // Fail-closed: even with recomputed container word-sums, stray tail edits fail undo.
        let mut rom = candidate[START..STOP].to_vec();
        rom[LIMIT - START - 1] = 0x00;
        let recomputed = replace(&candidate, &rom).unwrap();
        assert!(undo(&recomputed, &app).is_err());

        // End-to-end native-original reconstruction from a published bundle in /tmp
        // (reconstruct_in never touches firmware/, proving absent-firmware operation).
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let root = env::temp_dir().join(format!("avh-native-orig-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let builds = root.join("Builds");
            let bundle_name = "AVH-Z5190BT-Material07-testbundle01";
            let bundle = builds.join(bundle_name);
            fs::create_dir_all(&bundle).unwrap();
            let make_manifest = |cand: &[u8]| {
                json!({
                    "base_sha256": crate::SHA,
                    "source_sha256": source,
                    "file": CANDIDATE,
                    "sha256": sha(cand),
                    "bytes": cand.len(),
                    "application": {
                        "elf_sha256": sha(&elf),
                        "bytes": app.bytes.len(),
                        "sha256": sha(&app.bytes),
                    }
                })
                .to_string()
            };
            fs::write(bundle.join("controller.elf"), &elf).unwrap();
            fs::write(bundle.join(CANDIDATE), &candidate).unwrap();
            fs::write(bundle.join("image.json"), make_manifest(&candidate)).unwrap();
            symlink(bundle_name, builds.join("native-latest")).unwrap();

            // First run reconstructs and verifies exact stock bytes on disk.
            let (dest, reused) = reconstruct_in(&builds).unwrap();
            assert!(!reused);
            assert_eq!(
                dest,
                builds.join(format!(
                    "AVH-Z5190BT-8.11-stock-reconstructed-{}",
                    &crate::SHA[..12]
                ))
            );
            assert_eq!(fs::read(dest.join(crate::package::NAME)).unwrap(), stock);
            assert!(fs::read_to_string(dest.join("STOCK-RECONSTRUCTION.txt"))
                .unwrap()
                .contains("NOT physical device recovery"));

            // Repeated run safely accepts identical prior verified output.
            let (dest2, reused2) = reconstruct_in(&builds).unwrap();
            assert!(reused2);
            assert_eq!(dest2, dest);

            // Tampered prior output is rejected without overwriting.
            let mut damaged = stock.clone();
            damaged[0] ^= 1;
            fs::write(dest.join(crate::package::NAME), &damaged).unwrap();
            assert!(reconstruct_in(&builds).is_err());
            assert_eq!(
                fs::read(dest.join(crate::package::NAME)).unwrap()[0],
                damaged[0]
            );

            // Symlink at output destination is rejected.
            fs::remove_dir_all(&dest).unwrap();
            let decoy = root.join("decoy");
            fs::create_dir(&decoy).unwrap();
            symlink(&decoy, &dest).unwrap();
            assert!(reconstruct_in(&builds).is_err());
            fs::remove_file(&dest).unwrap();

            // Tampered candidate is rejected both on digest mismatch and inside undo().
            let mut bad_cand = candidate.clone();
            bad_cand[SLOT] ^= 1;
            fs::write(bundle.join(CANDIDATE), &bad_cand).unwrap();
            assert!(reconstruct_in(&builds).is_err());
            fs::write(bundle.join("image.json"), make_manifest(&bad_cand)).unwrap();
            assert!(reconstruct_in(&builds).is_err());
            assert!(!dest.exists());

            let _ = fs::remove_dir_all(&root);
        }
    }
    #[cfg(unix)]
    #[test]
    fn native_original_rejects_missing_unsafe_and_tampered() {
        use std::os::unix::fs::symlink;
        let root = env::temp_dir().join(format!("avh-native-orig-neg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        // Missing Builds directory.
        let builds = root.join("Builds");
        assert!(reconstruct_in(&builds).is_err());

        // Symlink Builds directory is rejected.
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, &builds).unwrap();
        assert!(reconstruct_in(&builds).is_err());
        fs::remove_file(&builds).unwrap();

        // Missing native-latest symlink.
        fs::create_dir(&builds).unwrap();
        assert!(reconstruct_in(&builds).is_err());

        // Non-symlink native-latest directory is rejected.
        let link = builds.join("native-latest");
        fs::create_dir(&link).unwrap();
        assert!(reconstruct_in(&builds).is_err());
        fs::remove_dir(&link).unwrap();

        // Out-of-tree relative and absolute native-latest symlinks are rejected.
        symlink("../outside", &link).unwrap();
        assert!(reconstruct_in(&builds).is_err());
        fs::remove_file(&link).unwrap();
        symlink(&outside, &link).unwrap();
        assert!(reconstruct_in(&builds).is_err());
        fs::remove_file(&link).unwrap();

        // Valid single-component bundle missing files / bad manifest / symlinked input.
        let bundle_name = "AVH-Z5190BT-Material07-bad";
        let bundle = builds.join(bundle_name);
        fs::create_dir(&bundle).unwrap();
        symlink(bundle_name, &link).unwrap();
        assert!(reconstruct_in(&builds).is_err()); // missing image.json

        let source = "d4".repeat(32);
        let elf = synthetic_elf(&source);
        let app = application(&elf, &source).unwrap();
        fs::write(bundle.join("controller.elf"), &elf).unwrap();
        fs::write(bundle.join("image.json"), b"{not json").unwrap();
        assert!(reconstruct_in(&builds).is_err());

        // Wrong base_sha256 in image.json is rejected.
        let bad_base = json!({
            "base_sha256": "0".repeat(64),
            "source_sha256": source,
            "file": CANDIDATE,
            "sha256": "a".repeat(64),
            "bytes": 56_409_088u64,
            "application": {
                "elf_sha256": sha(&elf),
                "bytes": app.bytes.len(),
                "sha256": sha(&app.bytes),
            }
        })
        .to_string();
        fs::write(bundle.join("image.json"), &bad_base).unwrap();
        assert!(reconstruct_in(&builds).is_err());

        // Symlinked controller.elf is rejected.
        let good_meta = json!({
            "base_sha256": crate::SHA,
            "source_sha256": source,
            "file": CANDIDATE,
            "sha256": "a".repeat(64),
            "bytes": 56_409_088u64,
            "application": {
                "elf_sha256": sha(&elf),
                "bytes": app.bytes.len(),
                "sha256": sha(&app.bytes),
            }
        })
        .to_string();
        fs::write(bundle.join("image.json"), &good_meta).unwrap();
        let ext_elf = outside.join("controller.elf");
        fs::write(&ext_elf, &elf).unwrap();
        fs::remove_file(bundle.join("controller.elf")).unwrap();
        symlink(&ext_elf, bundle.join("controller.elf")).unwrap();
        assert!(reconstruct_in(&builds).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
