//! 第三部《灰色的乐园》完整实盘元数据表（与第一/二部严格按 `GameProfile` 物理隔离）。
//!
//! 全部数据均经第三部原盘 `fes.int`（`logo`/`title`/`startselect`/`dave_select`/`conf_sound`/
//! `conf_progless`/`omake_cg`/`omake_bgm`/`omake_movie`/`omake_scene`/`omake_hscene`/`omake_sysvoice`）
//! 与 `config.int`、`scene.int` 实证核对。

use std::collections::BTreeMap;

use crate::profile::{
    BgmTrackSpec, CharVolumeSpec, MovieEntrySpec, RecollectionSceneSpec, SysVoiceCharSpec,
    SysVoiceEventSpec, UnlockPredicate,
};

/// 第三部启动图序列（实盘 `logo.fes`：`sys_fwlogo` -> `caution1` -> `caution2`）。
pub const G3_SPLASH_ASSETS: &[&str] = &["sys_fwlogo", "caution1", "caution2"];

/// 第三部标题画布叠加图层 Entry 序列（实盘 `title.fes`：`10` 底图按 `$525`/`$710` 切 `10..=13` + `1` 艺术字 + `2` 版权）。
pub const G3_TITLE_BG_ENTRIES: &[i32] = &[10, 1, 2];

/// 根据实盘 `title.fes` / `startselect.fes` 规则计算标题/选章底图 Entry ID（`BGI_CHANGE1=9`, `BGI_CHANGE2=27`）。
pub fn resolve_g3_title_bg_entry(v525: i32, v710: i32) -> i32 {
    if v525 != 0 {
        13
    } else if v710 >= 27 {
        12
    } else if v710 >= 9 {
        11
    } else {
        10
    }
}

/// 第三部 11 路默认角色语音前缀路由表（配合 `audio.rs` 核心前缀写保护与 2 字母回退匹配）。
///
/// 实盘全 136 `.cst` 38 种音频前缀统计：
/// - `0=yum`, `1=ama`, `2=mic`, `3=mak`, `4=sac`, `5=chi`, `6=jb`（防 L438/462 劫持）,
///   `7=asa`, `8=kaz`, `9=my`（2 字母回退覆盖全作 14 种 `my*`）, `10=mx`（防 L20 劫持，2 字母回退覆盖全作 13 种 `mx*` 含 `mxre`）。
pub const G3_DEFAULT_VOICE_PREFIX_CHANNELS: &[(&str, i32)] = &[
    ("yum", 0),
    ("ama", 1),
    ("mic", 2),
    ("mak", 3),
    ("sac", 4),
    ("chi", 5),
    ("jb", 6),
    ("asa", 7),
    ("kaz", 8),
    ("my", 9),
    ("mx", 10),
];

/// 第三部 10 位实证 System Voice 角色表（`$820 = 0..=9`，实盘 `conf_sound.fes` + `sys_sound.hg3` `630..=639` / `600..=609`）。
pub const G3_SYSVOICE_CHARS: &[SysVoiceCharSpec] = &[
    SysVoiceCharSpec { char_id: 0, display_name: "榊由美子",   voice_prefix: "yum", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 630, avatar_entry_selected: 600, sample_voice: "se_yum_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 1, display_name: "周防天音",   voice_prefix: "ama", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 631, avatar_entry_selected: 601, sample_voice: "se_ama_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 2, display_name: "松嶋满",     voice_prefix: "mic", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 632, avatar_entry_selected: 602, sample_voice: "se_mic_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 3, display_name: "入巢莳菜",   voice_prefix: "mak", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 633, avatar_entry_selected: 603, sample_voice: "se_mak_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 4, display_name: "小岭幸",     voice_prefix: "sac", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 634, avatar_entry_selected: 604, sample_voice: "se_sac_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 5, display_name: "橘千鹤",     voice_prefix: "chi", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 635, avatar_entry_selected: 605, sample_voice: "se_chi_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 6, display_name: "ＪＢ",       voice_prefix: "jb",  avatar_hg3_asset: "sys_sound", avatar_entry_normal: 636, avatar_entry_selected: 606, sample_voice: "se_jb_021",  alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 7, display_name: "日下部麻子", voice_prefix: "asa", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 637, avatar_entry_selected: 607, sample_voice: "se_asa_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 8, display_name: "风见一姬",   voice_prefix: "kaz", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 638, avatar_entry_selected: 608, sample_voice: "se_kaz_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
    SysVoiceCharSpec { char_id: 9, display_name: "罗比",       voice_prefix: "rby", avatar_hg3_asset: "sys_sound", avatar_entry_normal: 639, avatar_entry_selected: 609, sample_voice: "se_rby_021", alt_voice_prefix: None, alt_sample_voice: None, alt_switch_global_var: None },
];

/// 第三部 29 项实证 System Voice 触发事件映射表（严格对应实盘 `SENO_LOGO=1..SENO_PROGRESS=29`）。
pub const G3_SYSVOICE_EVENTS: &[SysVoiceEventSpec] = &[
    SysVoiceEventSpec { event_id: "logo",               raw_814: 1,  default_suffix: "001", char_override: None },
    SysVoiceEventSpec { event_id: "title",              raw_814: 2,  default_suffix: "002", char_override: None },
    SysVoiceEventSpec { event_id: "new_game",           raw_814: 3,  default_suffix: "003", char_override: None },
    SysVoiceEventSpec { event_id: "continue",           raw_814: 4,  default_suffix: "004", char_override: None },
    SysVoiceEventSpec { event_id: "extra",              raw_814: 5,  default_suffix: "005", char_override: None },
    SysVoiceEventSpec { event_id: "info",               raw_814: 6,  default_suffix: "006", char_override: None },
    SysVoiceEventSpec { event_id: "config",             raw_814: 7,  default_suffix: "007", char_override: None },
    SysVoiceEventSpec { event_id: "to_title",           raw_814: 8,  default_suffix: "008", char_override: None },
    SysVoiceEventSpec { event_id: "exit_confirm",       raw_814: 9,  default_suffix: "009", char_override: None },
    SysVoiceEventSpec { event_id: "save_open",          raw_814: 10, default_suffix: "010", char_override: None },
    SysVoiceEventSpec { event_id: "load_open",          raw_814: 11, default_suffix: "011", char_override: None },
    SysVoiceEventSpec { event_id: "sound_tab",          raw_814: 12, default_suffix: "012", char_override: None },
    SysVoiceEventSpec { event_id: "text_tab",           raw_814: 13, default_suffix: "013", char_override: None },
    SysVoiceEventSpec { event_id: "dialog_tab",         raw_814: 14, default_suffix: "014", char_override: None },
    SysVoiceEventSpec { event_id: "cg",                 raw_814: 15, default_suffix: "015", char_override: None },
    SysVoiceEventSpec { event_id: "scene",              raw_814: 16, default_suffix: "016", char_override: None },
    SysVoiceEventSpec { event_id: "bgm",                raw_814: 17, default_suffix: "017", char_override: None },
    SysVoiceEventSpec { event_id: "secret",             raw_814: 18, default_suffix: "018", char_override: None },
    SysVoiceEventSpec { event_id: "jump_confirm",       raw_814: 19, default_suffix: "019", char_override: None },
    SysVoiceEventSpec { event_id: "return_confirm",     raw_814: 20, default_suffix: "020", char_override: None },
    SysVoiceEventSpec { event_id: "select_char",        raw_814: 21, default_suffix: "021", char_override: None },
    SysVoiceEventSpec { event_id: "voltest",            raw_814: 22, default_suffix: "022", char_override: None },
    SysVoiceEventSpec { event_id: "voiceon",            raw_814: 23, default_suffix: "023", char_override: None },
    SysVoiceEventSpec { event_id: "delete_confirm",     raw_814: 24, default_suffix: "024", char_override: None },
    SysVoiceEventSpec { event_id: "all_delete_confirm", raw_814: 25, default_suffix: "025", char_override: None },
    SysVoiceEventSpec { event_id: "hscene",             raw_814: 26, default_suffix: "026", char_override: None },
    SysVoiceEventSpec { event_id: "movie",              raw_814: 27, default_suffix: "027", char_override: None },
    SysVoiceEventSpec { event_id: "shortcut_tab",       raw_814: 28, default_suffix: "028", char_override: None },
    SysVoiceEventSpec { event_id: "progress_tab",       raw_814: 29, default_suffix: "029", char_override: None },
];

/// 第三部 11 路核心角色独立音量表（实盘 `conf_sound.fes` `#670..=680` + 分角色开关 `#760..=770` + `*_se_01` 试听音）。
pub const G3_CHAR_VOLUMES: &[CharVolumeSpec] = &[
    CharVolumeSpec { char_id: 0,  display_name: "榊由美子",     global_var_idx: 670, enable_global_var_idx: Some(760), sample_voice: "yum_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 1,  display_name: "周防天音",     global_var_idx: 671, enable_global_var_idx: Some(761), sample_voice: "ama_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 2,  display_name: "松嶋满",       global_var_idx: 672, enable_global_var_idx: Some(762), sample_voice: "mic_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 3,  display_name: "入巢莳菜",     global_var_idx: 673, enable_global_var_idx: Some(763), sample_voice: "mak_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 4,  display_name: "小岭幸",       global_var_idx: 674, enable_global_var_idx: Some(764), sample_voice: "sac_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 5,  display_name: "橘千鹤",       global_var_idx: 675, enable_global_var_idx: Some(765), sample_voice: "chi_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 6,  display_name: "ＪＢ",         global_var_idx: 676, enable_global_var_idx: Some(766), sample_voice: "jb_se_01",  alt_sample_voice: None },
    CharVolumeSpec { char_id: 7,  display_name: "日下部麻子",   global_var_idx: 677, enable_global_var_idx: Some(767), sample_voice: "asa_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 8,  display_name: "风见一姬",     global_var_idx: 678, enable_global_var_idx: Some(768), sample_voice: "kaz_se_01", alt_sample_voice: None },
    CharVolumeSpec { char_id: 9,  display_name: "其他角色(男)", global_var_idx: 679, enable_global_var_idx: Some(769), sample_voice: "my_se_01",  alt_sample_voice: None },
    CharVolumeSpec { char_id: 10, display_name: "其他角色(女)", global_var_idx: 680, enable_global_var_idx: Some(770), sample_voice: "mx_se_01",  alt_sample_voice: None },
];

/// 第三部 4 页签 CG 鉴赏元数据（实盘 `omake_cg.fes`：91 + 16 + 21 + 17 = 145 组 / 549 差分）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct G3CgTabSpec {
    pub tab_index: usize,
    pub id: &'static str,
    pub label: &'static str,
    pub thumb_hg3_asset: &'static str,
    pub cg_start_index: usize,
    pub cg_count: usize,
    pub pages: usize,
}

pub const G3_CG_TABS: &[G3CgTabSpec] = &[
    G3CgTabSpec { tab_index: 0, id: "bla", label: "布兰克·艾尔", thumb_hg3_asset: "sys_cgthum_bla", cg_start_index: 0,   cg_count: 91, pages: 8 },
    G3CgTabSpec { tab_index: 1, id: "aft", label: "乐园后日谈",  thumb_hg3_asset: "sys_cgthum_aft", cg_start_index: 91,  cg_count: 16, pages: 2 },
    G3CgTabSpec { tab_index: 2, id: "pro", label: "序章",        thumb_hg3_asset: "sys_cgthum_pro", cg_start_index: 107, cg_count: 21, pages: 3 },
    G3CgTabSpec { tab_index: 3, id: "dav", label: "戴夫频道",    thumb_hg3_asset: "sys_cgthum_dav", cg_start_index: 128, cg_count: 17, pages: 2 },
];

/// 第三部 `startselect.fes` 4 栏开篇选择元数据（首周目 `$525 == 0` 仅开放 `bla_001A`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct G3StartChapterSpec {
    pub index: usize,
    pub id: &'static str,
    pub label: &'static str,
    pub script_name: &'static str,
    pub requires_clear: bool,
    pub btn_entry_normal: i32,
    pub btn_entry_hover: i32,
}

pub const G3_START_CHAPTERS: &[G3StartChapterSpec] = &[
    G3StartChapterSpec { index: 0, id: "pro", label: "序章 (Prologue)",       script_name: "pro_001",  requires_clear: true,  btn_entry_normal: 300, btn_entry_hover: 350 },
    G3StartChapterSpec { index: 1, id: "bla", label: "正篇 (Blanc Aile)",     script_name: "bla_001A", requires_clear: false, btn_entry_normal: 301, btn_entry_hover: 351 },
    G3StartChapterSpec { index: 2, id: "aft", label: "后日谈 (After)",        script_name: "aft_001",  requires_clear: true,  btn_entry_normal: 302, btn_entry_hover: 352 },
    G3StartChapterSpec { index: 3, id: "dav", label: "戴夫冲冲频道 (Dave)",   script_name: "dav_op",   requires_clear: true,  btn_entry_normal: 303, btn_entry_hover: 353 },
];

/// 第三部 `dave_select.fes` 8 篇选单元数据（与实盘 `btn_sel[0..=7]`、`img_Read`、`$721` 位掩码一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct G3DaveEpisodeSpec {
    pub index: usize,
    pub script_name: &'static str,
    pub title: &'static str,
    pub read_bit_721: u8,
    pub unlock_predicate: UnlockPredicate,
    pub btn_entry_normal: i32,
    pub btn_entry_hover: i32,
    pub btn_entry_locked: i32,
    pub read_badge_entry: i32,
    pub desc_text_entry: i32,
}

pub const G3_DAVE_EPISODES: &[G3DaveEpisodeSpec] = &[
    G3DaveEpisodeSpec { index: 0, script_name: "dav_006", title: "米莉艾拉 特别篇",   read_bit_721: 5, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 300, btn_entry_hover: 330, btn_entry_locked: -1,  read_badge_entry: 390, desc_text_entry: 400 },
    G3DaveEpisodeSpec { index: 1, script_name: "dav_002", title: "琪亚拉 特别篇",     read_bit_721: 1, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 301, btn_entry_hover: 331, btn_entry_locked: -1,  read_badge_entry: 391, desc_text_entry: 401 },
    G3DaveEpisodeSpec { index: 2, script_name: "dav_007", title: "学园长 特别篇",     read_bit_721: 6, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 302, btn_entry_hover: 332, btn_entry_locked: -1,  read_badge_entry: 392, desc_text_entry: 402 },
    G3DaveEpisodeSpec { index: 3, script_name: "dav_003", title: "加勒特上尉 特别篇", read_bit_721: 2, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 303, btn_entry_hover: 333, btn_entry_locked: -1,  read_badge_entry: 393, desc_text_entry: 403 },
    G3DaveEpisodeSpec { index: 4, script_name: "dav_001", title: "ＪＢ 特别篇",       read_bit_721: 0, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 304, btn_entry_hover: 334, btn_entry_locked: -1,  read_badge_entry: 394, desc_text_entry: 404 },
    G3DaveEpisodeSpec { index: 5, script_name: "dav_008", title: "雄二之母 特别篇",   read_bit_721: 7, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 305, btn_entry_hover: 335, btn_entry_locked: -1,  read_badge_entry: 395, desc_text_entry: 405 },
    G3DaveEpisodeSpec { index: 6, script_name: "dav_004", title: "篮球部 特别篇 1",   read_bit_721: 3, unlock_predicate: UnlockPredicate::Always,         btn_entry_normal: 306, btn_entry_hover: 336, btn_entry_locked: -1,  read_badge_entry: 396, desc_text_entry: 406 },
    G3DaveEpisodeSpec { index: 7, script_name: "dav_005", title: "篮球部 特别篇 2",   read_bit_721: 4, unlock_predicate: UnlockPredicate::VarBit(721, 3), btn_entry_normal: 307, btn_entry_hover: 337, btn_entry_locked: 367, read_badge_entry: 397, desc_text_entry: 407 },
];

/// 第三部 `omake_sysvoice.fes` 10 位角色系统语音鉴赏（对应 `sys_secret` `200..=209` / `230..=239` / `260..=269`）。
pub const G3_OMAKE_SYSVOICE_EXPORT_KEYS: &[(&str, &str)] = &[
    ("yum", "榊由美子"),
    ("ama", "周防天音"),
    ("mic", "松嶋满"),
    ("mak", "入巢莳菜"),
    ("sac", "小岭幸"),
    ("chi", "橘千鹤"),
    ("jb",  "ＪＢ"),
    ("asa", "日下部麻子"),
    ("kaz", "风见一姬"),
    ("zoe", "罗比 / 特别语音"),
];
/// 第三部全部 108 首实盘 BGM 鉴赏曲目表（实盘 `omake_bgm.fes` 4 页：28/26/30/24；`sys_bgmthum` Entry 严格对应）。
pub const G3_BGM_TRACKS: &[BgmTrackSpec] = &[
    BgmTrackSpec { track_no: 1, asset_name: "bgmr01", title: "001. 乐园乐章 01 (bgmr01)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 0, btn_entry_hover: 100, btn_entry_active: 200 },
    BgmTrackSpec { track_no: 2, asset_name: "bgmr02", title: "002. 乐园乐章 02 (bgmr02)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1, btn_entry_hover: 101, btn_entry_active: 201 },
    BgmTrackSpec { track_no: 3, asset_name: "bgmr03", title: "003. 乐园乐章 03 (bgmr03)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2, btn_entry_hover: 102, btn_entry_active: 202 },
    BgmTrackSpec { track_no: 4, asset_name: "bgmr04", title: "004. 乐园乐章 04 (bgmr04)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3, btn_entry_hover: 103, btn_entry_active: 203 },
    BgmTrackSpec { track_no: 5, asset_name: "bgmr05", title: "005. 乐园乐章 05 (bgmr05)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 4, btn_entry_hover: 104, btn_entry_active: 204 },
    BgmTrackSpec { track_no: 6, asset_name: "bgmr06", title: "006. 乐园乐章 06 (bgmr06)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 5, btn_entry_hover: 105, btn_entry_active: 205 },
    BgmTrackSpec { track_no: 7, asset_name: "bgmr07", title: "007. 乐园乐章 07 (bgmr07)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 6, btn_entry_hover: 106, btn_entry_active: 206 },
    BgmTrackSpec { track_no: 8, asset_name: "bgmr08", title: "008. 乐园乐章 08 (bgmr08)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 7, btn_entry_hover: 107, btn_entry_active: 207 },
    BgmTrackSpec { track_no: 9, asset_name: "bgmr27", title: "009. 乐园乐章 09 (bgmr27)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 8, btn_entry_hover: 108, btn_entry_active: 208 },
    BgmTrackSpec { track_no: 10, asset_name: "bgmr10", title: "010. 乐园乐章 10 (bgmr10)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 9, btn_entry_hover: 109, btn_entry_active: 209 },
    BgmTrackSpec { track_no: 11, asset_name: "bgmr33", title: "011. 乐园乐章 11 (bgmr33)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 10, btn_entry_hover: 110, btn_entry_active: 210 },
    BgmTrackSpec { track_no: 12, asset_name: "bgmr34", title: "012. 乐园乐章 12 (bgmr34)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 11, btn_entry_hover: 111, btn_entry_active: 211 },
    BgmTrackSpec { track_no: 13, asset_name: "bgmr36", title: "013. 乐园乐章 13 (bgmr36)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 12, btn_entry_hover: 112, btn_entry_active: 212 },
    BgmTrackSpec { track_no: 14, asset_name: "bgmr15", title: "014. 乐园乐章 14 (bgmr15)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 13, btn_entry_hover: 113, btn_entry_active: 213 },
    BgmTrackSpec { track_no: 15, asset_name: "bgmr37", title: "015. 乐园乐章 15 (bgmr37)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 14, btn_entry_hover: 114, btn_entry_active: 214 },
    BgmTrackSpec { track_no: 16, asset_name: "bgmr14", title: "016. 乐园乐章 16 (bgmr14)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 15, btn_entry_hover: 115, btn_entry_active: 215 },
    BgmTrackSpec { track_no: 17, asset_name: "bgmr38", title: "017. 乐园乐章 17 (bgmr38)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 16, btn_entry_hover: 116, btn_entry_active: 216 },
    BgmTrackSpec { track_no: 18, asset_name: "bgmr13", title: "018. 乐园乐章 18 (bgmr13)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 17, btn_entry_hover: 117, btn_entry_active: 217 },
    BgmTrackSpec { track_no: 19, asset_name: "bgmr18", title: "019. 乐园乐章 19 (bgmr18)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 18, btn_entry_hover: 118, btn_entry_active: 218 },
    BgmTrackSpec { track_no: 20, asset_name: "bgmr63", title: "020. 乐园乐章 20 (bgmr63)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 19, btn_entry_hover: 119, btn_entry_active: 219 },
    BgmTrackSpec { track_no: 21, asset_name: "bgmr11", title: "021. 乐园乐章 21 (bgmr11)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 20, btn_entry_hover: 120, btn_entry_active: 220 },
    BgmTrackSpec { track_no: 22, asset_name: "bgmr60", title: "022. 乐园乐章 22 (bgmr60)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 21, btn_entry_hover: 121, btn_entry_active: 221 },
    BgmTrackSpec { track_no: 23, asset_name: "bgmr12", title: "023. 乐园乐章 23 (bgmr12)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 22, btn_entry_hover: 122, btn_entry_active: 222 },
    BgmTrackSpec { track_no: 24, asset_name: "bgmr16", title: "024. 乐园乐章 24 (bgmr16)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 23, btn_entry_hover: 123, btn_entry_active: 223 },
    BgmTrackSpec { track_no: 25, asset_name: "bgmr17", title: "025. 乐园乐章 25 (bgmr17)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 24, btn_entry_hover: 124, btn_entry_active: 224 },
    BgmTrackSpec { track_no: 26, asset_name: "bgmr19", title: "026. 乐园乐章 26 (bgmr19)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 25, btn_entry_hover: 125, btn_entry_active: 225 },
    BgmTrackSpec { track_no: 27, asset_name: "bgmr20", title: "027. 乐园乐章 27 (bgmr20)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 26, btn_entry_hover: 126, btn_entry_active: 226 },
    BgmTrackSpec { track_no: 28, asset_name: "bgmr64", title: "028. 乐园乐章 28 (bgmr64)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 27, btn_entry_hover: 127, btn_entry_active: 227 },
    BgmTrackSpec { track_no: 29, asset_name: "bgmr21", title: "029. 乐园乐章 29 (bgmr21)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1000, btn_entry_hover: 1100, btn_entry_active: 1200 },
    BgmTrackSpec { track_no: 30, asset_name: "bgmr62", title: "030. 乐园乐章 30 (bgmr62)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1001, btn_entry_hover: 1101, btn_entry_active: 1201 },
    BgmTrackSpec { track_no: 31, asset_name: "bgmr22", title: "031. 乐园乐章 31 (bgmr22)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1002, btn_entry_hover: 1102, btn_entry_active: 1202 },
    BgmTrackSpec { track_no: 32, asset_name: "bgmr23", title: "032. 乐园乐章 32 (bgmr23)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1003, btn_entry_hover: 1103, btn_entry_active: 1203 },
    BgmTrackSpec { track_no: 33, asset_name: "bgmr61", title: "033. 乐园乐章 33 (bgmr61)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1004, btn_entry_hover: 1104, btn_entry_active: 1204 },
    BgmTrackSpec { track_no: 34, asset_name: "bgmr24", title: "034. 乐园乐章 34 (bgmr24)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1005, btn_entry_hover: 1105, btn_entry_active: 1205 },
    BgmTrackSpec { track_no: 35, asset_name: "bgmr25", title: "035. 乐园乐章 35 (bgmr25)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1006, btn_entry_hover: 1106, btn_entry_active: 1206 },
    BgmTrackSpec { track_no: 36, asset_name: "bgmr26", title: "036. 乐园乐章 36 (bgmr26)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1007, btn_entry_hover: 1107, btn_entry_active: 1207 },
    BgmTrackSpec { track_no: 37, asset_name: "bgmr09", title: "037. 乐园乐章 37 (bgmr09)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1008, btn_entry_hover: 1108, btn_entry_active: 1208 },
    BgmTrackSpec { track_no: 38, asset_name: "bgmr28", title: "038. 乐园乐章 38 (bgmr28)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1009, btn_entry_hover: 1109, btn_entry_active: 1209 },
    BgmTrackSpec { track_no: 39, asset_name: "bgmr29", title: "039. 乐园乐章 39 (bgmr29)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1010, btn_entry_hover: 1110, btn_entry_active: 1210 },
    BgmTrackSpec { track_no: 40, asset_name: "bgmr30", title: "040. 乐园乐章 40 (bgmr30)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1011, btn_entry_hover: 1111, btn_entry_active: 1211 },
    BgmTrackSpec { track_no: 41, asset_name: "bgmr31", title: "041. 乐园乐章 41 (bgmr31)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1012, btn_entry_hover: 1112, btn_entry_active: 1212 },
    BgmTrackSpec { track_no: 42, asset_name: "bgmr32", title: "042. 乐园乐章 42 (bgmr32)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1013, btn_entry_hover: 1113, btn_entry_active: 1213 },
    BgmTrackSpec { track_no: 43, asset_name: "bgmr43", title: "043. 乐园乐章 43 (bgmr43)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1014, btn_entry_hover: 1114, btn_entry_active: 1214 },
    BgmTrackSpec { track_no: 44, asset_name: "bgmr44", title: "044. 乐园乐章 44 (bgmr44)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1015, btn_entry_hover: 1115, btn_entry_active: 1215 },
    BgmTrackSpec { track_no: 45, asset_name: "bgmr45", title: "045. 乐园主题曲 (Title) (bgmr45)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1016, btn_entry_hover: 1116, btn_entry_active: 1216 },
    BgmTrackSpec { track_no: 46, asset_name: "bgmr46", title: "046. 乐园乐章 46 (bgmr46)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1017, btn_entry_hover: 1117, btn_entry_active: 1217 },
    BgmTrackSpec { track_no: 47, asset_name: "bgmr47", title: "047. 乐园乐章 47 (bgmr47)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1018, btn_entry_hover: 1118, btn_entry_active: 1218 },
    BgmTrackSpec { track_no: 48, asset_name: "bgmr48", title: "048. 乐园乐章 48 (bgmr48)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1019, btn_entry_hover: 1119, btn_entry_active: 1219 },
    BgmTrackSpec { track_no: 49, asset_name: "bgmr49", title: "049. 乐园乐章 49 (bgmr49)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1020, btn_entry_hover: 1120, btn_entry_active: 1220 },
    BgmTrackSpec { track_no: 50, asset_name: "bgmr50", title: "050. 乐园乐章 50 (bgmr50)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1021, btn_entry_hover: 1121, btn_entry_active: 1221 },
    BgmTrackSpec { track_no: 51, asset_name: "bgmr51", title: "051. 乐园乐章 51 (bgmr51)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1022, btn_entry_hover: 1122, btn_entry_active: 1222 },
    BgmTrackSpec { track_no: 52, asset_name: "bgmr52", title: "052. 乐园乐章 52 (bgmr52)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1023, btn_entry_hover: 1123, btn_entry_active: 1223 },
    BgmTrackSpec { track_no: 53, asset_name: "bgmr53", title: "053. 乐园乐章 53 (bgmr53)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1024, btn_entry_hover: 1124, btn_entry_active: 1224 },
    BgmTrackSpec { track_no: 54, asset_name: "bgmr54", title: "054. 乐园乐章 54 (bgmr54)", unlock_global_var: Some(712), unlock_predicate: UnlockPredicate::VarGte(712, 13), btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 1025, btn_entry_hover: 1125, btn_entry_active: 1225 },
    BgmTrackSpec { track_no: 55, asset_name: "bgm01", title: "055. 苹果树下 (bgm01)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2000, btn_entry_hover: 2100, btn_entry_active: 2200 },
    BgmTrackSpec { track_no: 56, asset_name: "bgm02", title: "056. 美滨学园的日常 (bgm02)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2001, btn_entry_hover: 2101, btn_entry_active: 2201 },
    BgmTrackSpec { track_no: 57, asset_name: "bgm03", title: "057. 悠闲午后 (bgm03)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2002, btn_entry_hover: 2102, btn_entry_active: 2202 },
    BgmTrackSpec { track_no: 58, asset_name: "bgm04", title: "058. 黄昏微风 (bgm04)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2003, btn_entry_hover: 2103, btn_entry_active: 2203 },
    BgmTrackSpec { track_no: 59, asset_name: "bgm05", title: "059. 静谧之夜 (bgm05)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2004, btn_entry_hover: 2104, btn_entry_active: 2204 },
    BgmTrackSpec { track_no: 60, asset_name: "bgm06", title: "060. 喧闹的走廊 (bgm06)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2005, btn_entry_hover: 2105, btn_entry_active: 2205 },
    BgmTrackSpec { track_no: 61, asset_name: "bgm07", title: "061. 滑稽插曲 (bgm07)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2006, btn_entry_hover: 2106, btn_entry_active: 2206 },
    BgmTrackSpec { track_no: 62, asset_name: "bgm08", title: "062. 小小骚动 (bgm08)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2007, btn_entry_hover: 2107, btn_entry_active: 2207 },
    BgmTrackSpec { track_no: 63, asset_name: "bgm09", title: "063. 柔和的阳光 (bgm09)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2008, btn_entry_hover: 2108, btn_entry_active: 2208 },
    BgmTrackSpec { track_no: 64, asset_name: "bgm10", title: "064. 温暖时光 (bgm10)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2009, btn_entry_hover: 2109, btn_entry_active: 2209 },
    BgmTrackSpec { track_no: 65, asset_name: "bgm11", title: "065. 淡蓝思绪 (bgm11)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2010, btn_entry_hover: 2110, btn_entry_active: 2210 },
    BgmTrackSpec { track_no: 66, asset_name: "bgm12", title: "066. 寂寞的轮廓 (bgm12)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2011, btn_entry_hover: 2111, btn_entry_active: 2211 },
    BgmTrackSpec { track_no: 67, asset_name: "bgm13", title: "067. 心之伤痕 (bgm13)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2012, btn_entry_hover: 2112, btn_entry_active: 2212 },
    BgmTrackSpec { track_no: 68, asset_name: "bgm14", title: "068. 沉重回响 (bgm14)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2013, btn_entry_hover: 2113, btn_entry_active: 2213 },
    BgmTrackSpec { track_no: 69, asset_name: "bgm15", title: "069. 暗影逼近 (bgm15)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2014, btn_entry_hover: 2114, btn_entry_active: 2214 },
    BgmTrackSpec { track_no: 70, asset_name: "bgm16", title: "070. 紧迫对峙 (bgm16)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2015, btn_entry_hover: 2115, btn_entry_active: 2215 },
    BgmTrackSpec { track_no: 71, asset_name: "bgm17", title: "071. 失控边缘 (bgm17)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2016, btn_entry_hover: 2116, btn_entry_active: 2216 },
    BgmTrackSpec { track_no: 72, asset_name: "bgm18", title: "072. 危机时刻 (bgm18)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2017, btn_entry_hover: 2117, btn_entry_active: 2217 },
    BgmTrackSpec { track_no: 73, asset_name: "bgm19", title: "073. 寂静深渊 (bgm19)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2018, btn_entry_hover: 2118, btn_entry_active: 2218 },
    BgmTrackSpec { track_no: 74, asset_name: "bgm20", title: "074. 往日记忆 (bgm20)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2019, btn_entry_hover: 2119, btn_entry_active: 2219 },
    BgmTrackSpec { track_no: 75, asset_name: "bgm21", title: "075. 玻璃般的梦 (bgm21)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2020, btn_entry_hover: 2120, btn_entry_active: 2220 },
    BgmTrackSpec { track_no: 76, asset_name: "bgm22", title: "076. 温柔的眼泪 (bgm22)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2021, btn_entry_hover: 2121, btn_entry_active: 2221 },
    BgmTrackSpec { track_no: 77, asset_name: "bgm23", title: "077. 羁绊与承诺 (bgm23)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2022, btn_entry_hover: 2122, btn_entry_active: 2222 },
    BgmTrackSpec { track_no: 78, asset_name: "bgm24", title: "078. 破晓前夕 (bgm24)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2023, btn_entry_hover: 2123, btn_entry_active: 2223 },
    BgmTrackSpec { track_no: 79, asset_name: "bgm25", title: "079. 决意之风 (bgm25)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2024, btn_entry_hover: 2124, btn_entry_active: 2224 },
    BgmTrackSpec { track_no: 80, asset_name: "bgm26", title: "080. 晴朗天空 (bgm26)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2025, btn_entry_hover: 2125, btn_entry_active: 2225 },
    BgmTrackSpec { track_no: 81, asset_name: "bgm27", title: "081. 悸动心跳 (bgm27)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2026, btn_entry_hover: 2126, btn_entry_active: 2226 },
    BgmTrackSpec { track_no: 82, asset_name: "bgm28", title: "082. 靠近的距离 (bgm28)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2027, btn_entry_hover: 2127, btn_entry_active: 2227 },
    BgmTrackSpec { track_no: 83, asset_name: "bgm29", title: "083. 轻语之夜 (bgm29)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2028, btn_entry_hover: 2128, btn_entry_active: 2228 },
    BgmTrackSpec { track_no: 84, asset_name: "bgm30", title: "084. 融化的寒冰 (bgm30)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 2029, btn_entry_hover: 2129, btn_entry_active: 2229 },
    BgmTrackSpec { track_no: 85, asset_name: "bgm45", title: "085. 迷宫乐章 (bgm45)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3000, btn_entry_hover: 3100, btn_entry_active: 3200 },
    BgmTrackSpec { track_no: 86, asset_name: "bgm46", title: "086. 迷宫乐章 (bgm46)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3001, btn_entry_hover: 3101, btn_entry_active: 3201 },
    BgmTrackSpec { track_no: 87, asset_name: "bgm48", title: "087. 迷宫乐章 (bgm48)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3002, btn_entry_hover: 3102, btn_entry_active: 3202 },
    BgmTrackSpec { track_no: 88, asset_name: "bgm60", title: "088. 迷宫乐章 (bgm60)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3003, btn_entry_hover: 3103, btn_entry_active: 3203 },
    BgmTrackSpec { track_no: 89, asset_name: "bgm47", title: "089. 迷宫乐章 (bgm47)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3004, btn_entry_hover: 3104, btn_entry_active: 3204 },
    BgmTrackSpec { track_no: 90, asset_name: "bgm61", title: "090. 迷宫乐章 (bgm61)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3005, btn_entry_hover: 3105, btn_entry_active: 3205 },
    BgmTrackSpec { track_no: 91, asset_name: "bgm49", title: "091. 迷宫乐章 (bgm49)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3006, btn_entry_hover: 3106, btn_entry_active: 3206 },
    BgmTrackSpec { track_no: 92, asset_name: "bgm44", title: "092. 迷宫乐章 (bgm44)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3007, btn_entry_hover: 3107, btn_entry_active: 3207 },
    BgmTrackSpec { track_no: 93, asset_name: "bgm43", title: "093. 迷宫乐章 (bgm43)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3008, btn_entry_hover: 3108, btn_entry_active: 3208 },
    BgmTrackSpec { track_no: 94, asset_name: "bgm42", title: "094. 迷宫乐章 (bgm42)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3009, btn_entry_hover: 3109, btn_entry_active: 3209 },
    BgmTrackSpec { track_no: 95, asset_name: "bgm41", title: "095. 迷宫乐章 (bgm41)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3010, btn_entry_hover: 3110, btn_entry_active: 3210 },
    BgmTrackSpec { track_no: 96, asset_name: "bgm40", title: "096. 迷宫乐章 (bgm40)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3011, btn_entry_hover: 3111, btn_entry_active: 3211 },
    BgmTrackSpec { track_no: 97, asset_name: "bgm50", title: "097. 迷宫乐章 (bgm50)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3012, btn_entry_hover: 3112, btn_entry_active: 3212 },
    BgmTrackSpec { track_no: 98, asset_name: "bgm51", title: "098. 迷宫乐章 (bgm51)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3013, btn_entry_hover: 3113, btn_entry_active: 3213 },
    BgmTrackSpec { track_no: 99, asset_name: "bgm52", title: "099. 迷宫乐章 (bgm52)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3014, btn_entry_hover: 3114, btn_entry_active: 3214 },
    BgmTrackSpec { track_no: 100, asset_name: "bgm53", title: "100. 迷宫乐章 (bgm53)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3015, btn_entry_hover: 3115, btn_entry_active: 3215 },
    BgmTrackSpec { track_no: 101, asset_name: "bgm54", title: "101. 迷宫乐章 (bgm54)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3016, btn_entry_hover: 3116, btn_entry_active: 3216 },
    BgmTrackSpec { track_no: 102, asset_name: "bgm55", title: "102. 迷宫乐章 (bgm55)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3017, btn_entry_hover: 3117, btn_entry_active: 3217 },
    BgmTrackSpec { track_no: 103, asset_name: "bgm56", title: "103. 迷宫乐章 (bgm56)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3018, btn_entry_hover: 3118, btn_entry_active: 3218 },
    BgmTrackSpec { track_no: 104, asset_name: "bgm57", title: "104. 迷宫乐章 (bgm57)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3019, btn_entry_hover: 3119, btn_entry_active: 3219 },
    BgmTrackSpec { track_no: 105, asset_name: "bgm58", title: "105. 迷宫乐章 (bgm58)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3020, btn_entry_hover: 3120, btn_entry_active: 3220 },
    BgmTrackSpec { track_no: 106, asset_name: "bgm59", title: "106. 迷宫乐章 (bgm59)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3021, btn_entry_hover: 3121, btn_entry_active: 3221 },
    BgmTrackSpec { track_no: 107, asset_name: "bgm62", title: "107. 迷宫乐章 (bgm62)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3022, btn_entry_hover: 3122, btn_entry_active: 3222 },
    BgmTrackSpec { track_no: 108, asset_name: "bgm63", title: "108. 迷宫乐章 (bgm63)", unlock_global_var: None, unlock_predicate: UnlockPredicate::Always, btn_hg3_asset: "sys_bgmthum", btn_entry_normal: 3023, btn_entry_hover: 3123, btn_entry_active: 3223 },
];

/// 第三部全部 12 项实盘影片鉴赏表（实盘 `omake_movie.fes` 2 页：7 首 OP/ED/PV + 5 段正篇演出影片 `BLA_M001..005`）。
pub const G3_MOVIES: &[MovieEntrySpec] = &[
    MovieEntrySpec { id: 1,  asset_name: "blaop2",     title: "正篇 Opening 2 (Blanc Aile OP2)", unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 0,  btn_entry_hover: 0,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 2,  asset_name: "blaed",      title: "正篇 Ending (Blanc Aile ED)",     unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 1,  btn_entry_hover: 1,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 3,  asset_name: "proop",      title: "序章 Opening (Prologue OP)",      unlock_global_var: Some((612, 4)),  unlock_predicate: UnlockPredicate::VarBit(612, 2), btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 2,  btn_entry_hover: 2,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 4,  asset_name: "proed",      title: "序章 Ending (Prologue ED)",       unlock_global_var: Some((612, 16)), unlock_predicate: UnlockPredicate::VarBit(612, 4), btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 3,  btn_entry_hover: 3,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 5,  asset_name: "pv_s",       title: "灰色的乐园 PV (短版)",            unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 4,  btn_entry_hover: 4,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 6,  asset_name: "pv_l",       title: "灰色的乐园 PV (长版)",            unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 5,  btn_entry_hover: 5,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 7,  asset_name: "blaop1",     title: "正篇 Opening 1 (Blanc Aile OP1)", unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 6,  btn_entry_hover: 6,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 8,  asset_name: "blam001_fl", title: "演出影片 01 (BLA_M001)",          unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 7,  btn_entry_hover: 7,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 9,  asset_name: "blam002",    title: "演出影片 02 (BLA_M002)",          unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 8,  btn_entry_hover: 8,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 10, asset_name: "blam003",    title: "演出影片 03 (BLA_M003)",          unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 9,  btn_entry_hover: 9,  btn_entry_locked: -1 },
    MovieEntrySpec { id: 11, asset_name: "blam004",    title: "演出影片 04 (BLA_M004)",          unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 10, btn_entry_hover: 10, btn_entry_locked: -1 },
    MovieEntrySpec { id: 12, asset_name: "blam005",    title: "演出影片 05 (BLA_M005)",          unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,         btn_hg3_asset: "sys_movie_thum", btn_entry_normal: 11, btn_entry_hover: 11, btn_entry_locked: -1 },
];

/// 第三部全部 72 幕场景回想表（实盘 `omake_scene.fes`：正篇 42 + 后日谈 8 + 序章 14 + 戴夫 8）。
pub const G3_RECOLLECTIONS: &[RecollectionSceneSpec] = &[
    RecollectionSceneSpec { id: 0, hero_group: "正篇", title: "Bang The Jawohller", script_name: "bla_001A", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 1), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 0, btn_entry_hover: 100, is_hscene: false },
    RecollectionSceneSpec { id: 1, hero_group: "正篇", title: "堤丰计划", script_name: "bla_001B", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 2), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 1, btn_entry_hover: 101, is_hscene: false },
    RecollectionSceneSpec { id: 2, hero_group: "正篇", title: "无形之敌", script_name: "bla_002A", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 3), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 2, btn_entry_hover: 102, is_hscene: false },
    RecollectionSceneSpec { id: 3, hero_group: "正篇", title: "塔纳托斯系统", script_name: "bla_002B", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 4), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 3, btn_entry_hover: 103, is_hscene: false },
    RecollectionSceneSpec { id: 4, hero_group: "正篇", title: "时光流逝", script_name: "bla_002C", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 5), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 4, btn_entry_hover: 104, is_hscene: false },
    RecollectionSceneSpec { id: 5, hero_group: "正篇", title: "兵科之壁", script_name: "bla_003", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 6), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 5, btn_entry_hover: 105, is_hscene: false },
    RecollectionSceneSpec { id: 6, hero_group: "正篇", title: "穷鼠啮猫", script_name: "bla_004A", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 7), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 6, btn_entry_hover: 106, is_hscene: false },
    RecollectionSceneSpec { id: 7, hero_group: "正篇", title: "薄暮之誓", script_name: "bla_004B", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 8), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 7, btn_entry_hover: 107, is_hscene: false },
    RecollectionSceneSpec { id: 8, hero_group: "正篇", title: "拔锚之时将至", script_name: "bla_005A", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 9), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 8, btn_entry_hover: 108, is_hscene: false },
    RecollectionSceneSpec { id: 9, hero_group: "正篇", title: "I wanna be...", script_name: "bla_005B", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 10), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 9, btn_entry_hover: 109, is_hscene: false },
    RecollectionSceneSpec { id: 10, hero_group: "正篇", title: "以牙还牙", script_name: "bla_006A", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 11), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 10, btn_entry_hover: 110, is_hscene: false },
    RecollectionSceneSpec { id: 11, hero_group: "正篇", title: "西蒙说", script_name: "bla_006B", kaisou_id: 0, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 12), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 11, btn_entry_hover: 111, is_hscene: false },
    RecollectionSceneSpec { id: 12, hero_group: "正篇", title: "深绿之零", script_name: "bla_007A", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 13), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 12, btn_entry_hover: 112, is_hscene: false },
    RecollectionSceneSpec { id: 13, hero_group: "正篇", title: "蓝色华尔兹", script_name: "bla_007B", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 14), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 13, btn_entry_hover: 113, is_hscene: false },
    RecollectionSceneSpec { id: 14, hero_group: "正篇", title: "交叉膨胀室", script_name: "bla_008", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 15), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 14, btn_entry_hover: 114, is_hscene: false },
    RecollectionSceneSpec { id: 15, hero_group: "正篇", title: "天使的咆哮·始末", script_name: "bla_009", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 16), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 15, btn_entry_hover: 115, is_hscene: false },
    RecollectionSceneSpec { id: 16, hero_group: "正篇", title: "死神诞生", script_name: "bla_010", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 17), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 16, btn_entry_hover: 116, is_hscene: false },
    RecollectionSceneSpec { id: 17, hero_group: "正篇", title: "是一姬对吧？", script_name: "bla_011", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 18), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 17, btn_entry_hover: 117, is_hscene: false },
    RecollectionSceneSpec { id: 18, hero_group: "正篇", title: "Toy to the joy", script_name: "bla_012", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 19), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 18, btn_entry_hover: 118, is_hscene: false },
    RecollectionSceneSpec { id: 19, hero_group: "正篇", title: "RTB（返航）", script_name: "bla_013", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 20), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 19, btn_entry_hover: 119, is_hscene: false },
    RecollectionSceneSpec { id: 20, hero_group: "正篇", title: "风见雄二夺还作战·概要", script_name: "bla_014", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 21), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 20, btn_entry_hover: 120, is_hscene: false },
    RecollectionSceneSpec { id: 21, hero_group: "正篇", title: "红月与银发", script_name: "bla_015", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 22), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 21, btn_entry_hover: 121, is_hscene: false },
    RecollectionSceneSpec { id: 22, hero_group: "正篇", title: "混浊之中", script_name: "bla_016", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 23), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 22, btn_entry_hover: 122, is_hscene: false },
    RecollectionSceneSpec { id: 23, hero_group: "正篇", title: "Para el nuevo mundo", script_name: "bla_017A", kaisou_id: 1, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 24), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 23, btn_entry_hover: 123, is_hscene: false },
    RecollectionSceneSpec { id: 24, hero_group: "正篇", title: "任务简报", script_name: "bla_017B", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 25), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 24, btn_entry_hover: 124, is_hscene: false },
    RecollectionSceneSpec { id: 25, hero_group: "正篇", title: "作战行动开始", script_name: "bla_017C", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 26), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 25, btn_entry_hover: 125, is_hscene: false },
    RecollectionSceneSpec { id: 26, hero_group: "正篇", title: "作战行动开始 2", script_name: "bla_017D", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 27), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 26, btn_entry_hover: 126, is_hscene: false },
    RecollectionSceneSpec { id: 27, hero_group: "正篇", title: "行正不惧", script_name: "bla_017E", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 28), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 27, btn_entry_hover: 127, is_hscene: false },
    RecollectionSceneSpec { id: 28, hero_group: "正篇", title: "Open Fire.", script_name: "bla_017F", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 29), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 28, btn_entry_hover: 128, is_hscene: false },
    RecollectionSceneSpec { id: 29, hero_group: "正篇", title: "特别舞台", script_name: "bla_017G", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 30), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 29, btn_entry_hover: 129, is_hscene: false },
    RecollectionSceneSpec { id: 30, hero_group: "正篇", title: "塔纳托斯系统·核心分离", script_name: "bla_017H", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 31), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 30, btn_entry_hover: 130, is_hscene: false },
    RecollectionSceneSpec { id: 31, hero_group: "正篇", title: "重逢、然后……", script_name: "bla_017I", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 32), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 31, btn_entry_hover: 131, is_hscene: false },
    RecollectionSceneSpec { id: 32, hero_group: "正篇", title: "启程的男人，留下的女人", script_name: "bla_018A", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 33), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 32, btn_entry_hover: 132, is_hscene: false },
    RecollectionSceneSpec { id: 33, hero_group: "正篇", title: "杀一人者为恶徒", script_name: "bla_018B", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 34), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 33, btn_entry_hover: 133, is_hscene: false },
    RecollectionSceneSpec { id: 34, hero_group: "正篇", title: "超低空突防（Nap-Of-the-Earth）", script_name: "bla_018C", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 35), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 34, btn_entry_hover: 134, is_hscene: false },
    RecollectionSceneSpec { id: 35, hero_group: "正篇", title: "Hang on & Fuck up", script_name: "bla_018D", kaisou_id: 2, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 36), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 35, btn_entry_hover: 135, is_hscene: false },
    RecollectionSceneSpec { id: 36, hero_group: "正篇", title: "危急存亡之秋", script_name: "bla_018E", kaisou_id: 3, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 37), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 36, btn_entry_hover: 136, is_hscene: false },
    RecollectionSceneSpec { id: 37, hero_group: "正篇", title: "向着乐园扬帆起航", script_name: "bla_018F", kaisou_id: 3, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 38), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 37, btn_entry_hover: 137, is_hscene: false },
    RecollectionSceneSpec { id: 38, hero_group: "正篇", title: "星屑症候群", script_name: "bla_018G", kaisou_id: 3, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 39), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 38, btn_entry_hover: 138, is_hscene: false },
    RecollectionSceneSpec { id: 39, hero_group: "正篇", title: "乐园的徒花", script_name: "bla_018H", kaisou_id: 3, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 40), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 39, btn_entry_hover: 139, is_hscene: false },
    RecollectionSceneSpec { id: 40, hero_group: "正篇", title: "向着樱花飘香之处──", script_name: "bla_018I", kaisou_id: 3, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 41), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 40, btn_entry_hover: 140, is_hscene: false },
    RecollectionSceneSpec { id: 41, hero_group: "正篇", title: "护国之花盛开之时", script_name: "bla_018J", kaisou_id: 3, unlock_global_var: 710, unlock_predicate: UnlockPredicate::VarGte(710, 42), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_bla", btn_entry_normal: 41, btn_entry_hover: 141, is_hscene: false },
    RecollectionSceneSpec { id: 42, hero_group: "后日谈", title: "乐园后日谈 1", script_name: "aft_001", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 1), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 0, btn_entry_hover: 100, is_hscene: false },
    RecollectionSceneSpec { id: 43, hero_group: "后日谈", title: "乐园后日谈 2", script_name: "aft_002", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 2), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 1, btn_entry_hover: 101, is_hscene: false },
    RecollectionSceneSpec { id: 44, hero_group: "后日谈", title: "由美子 后日谈特别篇", script_name: "aft_yum", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 3), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 2, btn_entry_hover: 102, is_hscene: false },
    RecollectionSceneSpec { id: 45, hero_group: "后日谈", title: "满 后日谈特别篇", script_name: "aft_mic", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 4), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 3, btn_entry_hover: 103, is_hscene: false },
    RecollectionSceneSpec { id: 46, hero_group: "后日谈", title: "莳菜与幸 后日谈特别篇", script_name: "aft_sm", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 5), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 4, btn_entry_hover: 104, is_hscene: false },
    RecollectionSceneSpec { id: 47, hero_group: "后日谈", title: "天音 后日谈特别篇", script_name: "aft_ama", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 6), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 5, btn_entry_hover: 105, is_hscene: false },
    RecollectionSceneSpec { id: 48, hero_group: "后日谈", title: "乐园后日谈 3", script_name: "aft_003", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 7), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 6, btn_entry_hover: 106, is_hscene: false },
    RecollectionSceneSpec { id: 49, hero_group: "后日谈", title: "乐园后日谈 4", script_name: "aft_004", kaisou_id: 5, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 8), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_aft", btn_entry_normal: 7, btn_entry_hover: 107, is_hscene: false },
    RecollectionSceneSpec { id: 50, hero_group: "序章", title: "笼中之鸟", script_name: "pro_001", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 1), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 0, btn_entry_hover: 100, is_hscene: false },
    RecollectionSceneSpec { id: 51, hero_group: "序章", title: "赤鬼", script_name: "pro_002", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 2), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 1, btn_entry_hover: 101, is_hscene: false },
    RecollectionSceneSpec { id: 52, hero_group: "序章", title: "两个人", script_name: "pro_003A", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 3), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 2, btn_entry_hover: 102, is_hscene: false },
    RecollectionSceneSpec { id: 53, hero_group: "序章", title: "素描本", script_name: "pro_003B", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 4), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 3, btn_entry_hover: 103, is_hscene: false },
    RecollectionSceneSpec { id: 54, hero_group: "序章", title: "有点麻烦的金发女孩", script_name: "pro_004", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 5), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 4, btn_entry_hover: 104, is_hscene: false },
    RecollectionSceneSpec { id: 55, hero_group: "序章", title: "松嶋满无法反抗！", script_name: "pro_005", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 6), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 5, btn_entry_hover: 105, is_hscene: false },
    RecollectionSceneSpec { id: 56, hero_group: "序章", title: "海洋节", script_name: "pro_006", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 7), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 6, btn_entry_hover: 106, is_hscene: false },
    RecollectionSceneSpec { id: 57, hero_group: "序章", title: "机械发条的彩虹女神", script_name: "pro_007", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 8), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 7, btn_entry_hover: 107, is_hscene: false },
    RecollectionSceneSpec { id: 58, hero_group: "序章", title: "难以亲近的猫", script_name: "pro_008", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 9), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 8, btn_entry_hover: 108, is_hscene: false },
    RecollectionSceneSpec { id: 59, hero_group: "序章", title: "普通的孩子", script_name: "pro_009", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 10), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 9, btn_entry_hover: 109, is_hscene: false },
    RecollectionSceneSpec { id: 60, hero_group: "序章", title: "委员长女仆", script_name: "pro_010", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 11), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 10, btn_entry_hover: 110, is_hscene: false },
    RecollectionSceneSpec { id: 61, hero_group: "序章", title: "MIHAMA FIVE", script_name: "pro_011", kaisou_id: 10, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 12), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 11, btn_entry_hover: 111, is_hscene: false },
    RecollectionSceneSpec { id: 62, hero_group: "序章", title: "灰阶（Grayscale）", script_name: "pro_012", kaisou_id: 11, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 13), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 12, btn_entry_hover: 112, is_hscene: false },
    RecollectionSceneSpec { id: 63, hero_group: "序章", title: "那个男人，风见雄二", script_name: "pro_013", kaisou_id: 11, unlock_global_var: 712, unlock_predicate: UnlockPredicate::VarGte(712, 14), thumb_cg_hint: "", btn_hg3_asset: "sys_scenethum_pro", btn_entry_normal: 13, btn_entry_hover: 113, is_hscene: false },
    RecollectionSceneSpec { id: 64, hero_group: "戴夫频道", title: "米莉艾拉 特别篇", script_name: "dav_006", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 5), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 300, btn_entry_hover: 330, is_hscene: false },
    RecollectionSceneSpec { id: 65, hero_group: "戴夫频道", title: "琪亚拉 特别篇", script_name: "dav_002", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 1), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 301, btn_entry_hover: 331, is_hscene: false },
    RecollectionSceneSpec { id: 66, hero_group: "戴夫频道", title: "学园长 特别篇", script_name: "dav_007", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 6), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 302, btn_entry_hover: 332, is_hscene: false },
    RecollectionSceneSpec { id: 67, hero_group: "戴夫频道", title: "加勒特上尉 特别篇", script_name: "dav_003", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 2), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 303, btn_entry_hover: 333, is_hscene: false },
    RecollectionSceneSpec { id: 68, hero_group: "戴夫频道", title: "ＪＢ 特别篇", script_name: "dav_001", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 0), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 304, btn_entry_hover: 334, is_hscene: false },
    RecollectionSceneSpec { id: 69, hero_group: "戴夫频道", title: "雄二之母 特别篇", script_name: "dav_008", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 7), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 305, btn_entry_hover: 335, is_hscene: false },
    RecollectionSceneSpec { id: 70, hero_group: "戴夫频道", title: "篮球部 特别篇 1", script_name: "dav_004", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 3), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 306, btn_entry_hover: 336, is_hscene: false },
    RecollectionSceneSpec { id: 71, hero_group: "戴夫频道", title: "篮球部 特别篇 2", script_name: "dav_005", kaisou_id: 15, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 4), thumb_cg_hint: "", btn_hg3_asset: "sys_daveselect", btn_entry_normal: 307, btn_entry_hover: 337, is_hscene: false },
];

/// 第三部全部 13 幕 H 场景回想表（实盘 `omake_hscene.fes`：后日谈 5 + 戴夫频道 8）。
pub const G3_H_RECOLLECTIONS: &[RecollectionSceneSpec] = &[
    RecollectionSceneSpec { id: 0, hero_group: "后日谈", title: "由美子 后日谈特别篇", script_name: "aft_yum", kaisou_id: 100, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 3), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 500, btn_entry_hover: 600, is_hscene: true },
    RecollectionSceneSpec { id: 1, hero_group: "后日谈", title: "满 后日谈特别篇", script_name: "aft_mic", kaisou_id: 100, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 4), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 501, btn_entry_hover: 601, is_hscene: true },
    RecollectionSceneSpec { id: 2, hero_group: "后日谈", title: "莳菜与幸 后日谈特别篇", script_name: "aft_sm", kaisou_id: 100, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 5), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 502, btn_entry_hover: 602, is_hscene: true },
    RecollectionSceneSpec { id: 3, hero_group: "后日谈", title: "天音 后日谈特别篇", script_name: "aft_ama", kaisou_id: 100, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 6), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 503, btn_entry_hover: 603, is_hscene: true },
    RecollectionSceneSpec { id: 4, hero_group: "后日谈", title: "乐园后日谈 3", script_name: "aft_003", kaisou_id: 101, unlock_global_var: 711, unlock_predicate: UnlockPredicate::VarGte(711, 7), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 504, btn_entry_hover: 604, is_hscene: true },
    RecollectionSceneSpec { id: 5, hero_group: "戴夫频道", title: "米莉艾拉 特别篇", script_name: "dav_006", kaisou_id: 110, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 5), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 550, btn_entry_hover: 650, is_hscene: true },
    RecollectionSceneSpec { id: 6, hero_group: "戴夫频道", title: "琪亚拉 特别篇", script_name: "dav_002", kaisou_id: 110, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 1), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 551, btn_entry_hover: 651, is_hscene: true },
    RecollectionSceneSpec { id: 7, hero_group: "戴夫频道", title: "学园长 特别篇", script_name: "dav_007", kaisou_id: 110, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 6), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 552, btn_entry_hover: 652, is_hscene: true },
    RecollectionSceneSpec { id: 8, hero_group: "戴夫频道", title: "加勒特上尉 特别篇", script_name: "dav_003", kaisou_id: 110, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 2), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 553, btn_entry_hover: 653, is_hscene: true },
    RecollectionSceneSpec { id: 9, hero_group: "戴夫频道", title: "ＪＢ 特别篇", script_name: "dav_001", kaisou_id: 111, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 0), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 554, btn_entry_hover: 654, is_hscene: true },
    RecollectionSceneSpec { id: 10, hero_group: "戴夫频道", title: "雄二之母 特别篇", script_name: "dav_008", kaisou_id: 111, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 7), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 555, btn_entry_hover: 655, is_hscene: true },
    RecollectionSceneSpec { id: 11, hero_group: "戴夫频道", title: "篮球部 特别篇 1", script_name: "dav_004", kaisou_id: 111, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 3), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 556, btn_entry_hover: 656, is_hscene: true },
    RecollectionSceneSpec { id: 12, hero_group: "戴夫频道", title: "篮球部 特别篇 2", script_name: "dav_005", kaisou_id: 111, unlock_global_var: 721, unlock_predicate: UnlockPredicate::VarBit(721, 4), thumb_cg_hint: "", btn_hg3_asset: "sys_hscene", btn_entry_normal: 557, btn_entry_hover: 657, is_hscene: true },
];

/// 第三部全作 111 处未汉化 CP932 章节标题（73 个唯一原文：105 处 `str 155` + 6 处直写 `scene`）中文译名表。
pub const G3_CHAPTER_TITLE_MAP: &[(&str, &str)] = &[
    ("楽園アフター１", "乐园后日谈 1"),
    ("楽園アフター２", "乐园后日谈 2"),
    ("楽園アフター３", "乐园后日谈 3"),
    ("楽園アフター４", "乐园后日谈 4"),
    ("天音エッチ", "天音 后日谈特别篇"),
    ("みちるエッチ", "满 后日谈特别篇"),
    ("蒔菜と幸エッチ", "莳菜与幸 后日谈特别篇"),
    ("由美子エッチ", "由美子 后日谈特别篇"),
    ("Bang　The　Jawohller", "Bang The Jawohller"),
    ("テュポーン計画", "堤丰计划"),
    ("見えない敵", "无形之敌"),
    ("タナトス・システム", "塔纳托斯系统"),
    ("日の過ぎ行くままに", "时光流逝"),
    ("兵科の壁", "兵科之壁"),
    ("窮鼠猫のような何かを噛む", "穷鼠啮猫"),
    ("薄暮の誓い", "薄暮之誓"),
    ("I　wanna　be...", "I wanna be..."),
    ("抜錨の時ぞ来る", "拔锚之时将至"),
    ("ティット・フォー・タット", "以牙还牙"),
    ("サイモンセッズ", "西蒙说"),
    ("深緑のゼロ", "深绿之零"),
    ("青のワルツ", "蓝色华尔兹"),
    ("交差膨張室", "交叉膨胀室"),
    ("天使の咆哮、顛末", "天使的咆哮·始末"),
    ("死神誕生", "死神诞生"),
    ("一姫だよね？", "是一姬对吧？"),
    ("Toy　to　the　joy", "Toy to the joy"),
    ("ＲＴＢ", "RTB（返航）"),
    ("風見雄二奪還作戦・概要", "风见雄二夺还作战·概要"),
    ("紅い月と銀の髪", "红月与银发"),
    ("混濁の中で", "混浊之中"),
    ("Para　el　nuevo　mundo", "Para el nuevo mundo"),
    ("ミッションブリーフィング", "任务简报"),
    ("作戦行動開始", "作战行动开始"),
    ("作戦行動開始２", "作战行动开始 2"),
    ("正を踏んで畏れず", "行正不惧"),
    ("Ｏｐｅｎ　Ｆｉｒｅ．", "Open Fire."),
    ("スペシャル・ステージ", "特别舞台"),
    ("タナトス・システム・コア分離", "塔纳托斯系统·核心分离"),
    ("再会、そして…", "重逢、然后……"),
    ("発つ男、残される女", "启程的男人，留下的女人"),
    ("一人殺せば悪党で", "杀一人者为恶徒"),
    ("Ｎａｐ－Ｏｆ－ｔｈｅ－Ｅａｒｔｈ", "超低空突防（Nap-Of-the-Earth）"),
    ("Ｈａｎｇ　ｏｎ＆Ｆｕｃｋ　ｕｐ", "Hang on & Fuck up"),
    ("危急存亡の秋", "危急存亡之秋"),
    ("楽園に進路を取れ", "向着乐园扬帆起航"),
    ("星屑症候群", "星屑症候群"),
    ("楽園の徒花", "乐园的徒花"),
    ("桜の花の香る方へ──", "向着樱花飘香之处──"),
    ("護国に花の咲くころ", "护国之花盛开之时"),
    ("JBエッチ", "ＪＢ 特别篇"),
    ("キアラエッチ", "琪亚拉 特别篇"),
    ("ギャレット大尉エッチ", "加勒特上尉 特别篇"),
    ("バスケ部エッチ１", "篮球部 特别篇 1"),
    ("バスケ部エッチ２", "篮球部 特别篇 2"),
    ("ミリエラエッチ", "米莉艾拉 特别篇"),
    ("学園長エッチ", "学园长 特别篇"),
    ("雄二母エッチ", "雄二之母 特别篇"),
    ("抜きまくりチャンネル", "戴夫冲冲频道"),
    ("籠の中の鳥", "笼中之鸟"),
    ("赤鬼", "赤鬼"),
    ("ふたり", "两个人"),
    ("スケッチブック", "素描本"),
    ("なんかメンドクサイ金髪", "有点麻烦的金发女孩"),
    ("松嶋みちるは逆らえない！", "松嶋满无法反抗！"),
    ("海の日", "海洋节"),
    ("機械仕掛けの虹の女神", "机械发条的彩虹女神"),
    ("懐かない猫", "难以亲近的猫"),
    ("普通の子", "普通的孩子"),
    ("委員長メイド", "委员长女仆"),
    ("ＭＩＨＡＭＡ　ＦＩＶＥ", "MIHAMA FIVE"),
    ("グレースケール", "灰阶（Grayscale）"),
    ("その男、風見雄二", "那个男人，风见雄二"),
];

/// 将第三部 CP932 解码后的原始日文章名查表翻译为简体中文（同时兼容全角/半角空格归一化）。
pub fn translate_g3_chapter_title(raw_jp: &str) -> Option<&'static str> {
    let trimmed = raw_jp.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(&(_, zh)) = G3_CHAPTER_TITLE_MAP.iter().find(|&&(jp, _)| jp == trimmed) {
        return Some(zh);
    }
    let normalized = trimmed.replace('\u{3000}', " ");
    G3_CHAPTER_TITLE_MAP
        .iter()
        .find(|&&(jp, _)| jp.replace('\u{3000}', " ") == normalized)
        .map(|&(_, zh)| zh)
}

/// 第三部 `conf_progless.fes` 进度统计结果（精确复刻原盘 5 路加权字节级公式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct G3ProgressSummary {
    /// 首周目主线单条进度（`$525==0` 时显示，与 `bla_pct` 相同）。
    pub main_pct: u32,
    /// 序章 (Prologue) 完成度百分比（`0..=100`）。
    pub pro_pct: u32,
    /// 正篇 (Blanc Aile) 完成度百分比（`0..=100`）。
    pub bla_pct: u32,
    /// 后日谈 (After) 完成度百分比（`0..=100`）。
    pub aft_pct: u32,
    /// 戴夫冲冲频道 (Dave) 完成度百分比（`0..=100`）。
    pub dav_pct: u32,
    /// 综合剧情完成度百分比（`omake_scene.fes` 口径，含 `BLA+AFT+PRO`，`0..=100`）。
    pub scene_total_pct: u32,
    /// 4 篇总加权完成度百分比（含 `BLA+AFT+PRO+DAV`，`0..=100`）。
    pub overall_pct: u32,
}

const BLA_WEIGHTS: &[u32; 42] = &[
    29248, 21349, 26361, 20220, 15717, 19811, 20015, 17961, 20308, 22201,
    17636, 37480, 25831, 20674, 22342, 51873, 23392, 16340, 15853, 26675,
    22621, 16009, 21816, 11143, 13285, 10347, 28537, 16392, 47567, 57210,
    29632, 47454, 28156, 4391,  9577,  17698, 18614, 12699, 31014, 24112,
    18712, 23655,
];
const BLA_BRANCH_WEIGHTS: &[(u8, u32)] = &[
    (0, 1496), // _BLA018G_A
    (1, 6747), // _BLA018G_B
    (2, 1204), // _BLA018I_A
    (3, 1482), // _BLA018I_B
    (4, 5052), // _BLA018I_D
];
const BLA_MAX: u32 = 997_909;

const AFT_WEIGHTS: &[u32; 8] = &[
    16221, 11749, 36718, 18883, 39548, 19896, 30868, 27900,
];
const AFT_MAX: u32 = 201_783;

const PRO_WEIGHTS: &[u32; 14] = &[
    7628, 25640, 10021, 17285, 19290, 24637, 27151,
    9710, 28017, 15264, 28590, 11749, 32970, 5233,
];
const PRO_MAX: u32 = 263_185;

const DAV_EP_WEIGHTS: &[u32; 8] = &[
    32423, 35265, 33773, 37665, 39536, 33831, 37992, 23466,
];
const DAV_PROLOGUE_WEIGHT: u32 = 560; // _DAV101.._DAV131 各 560，共 31 篇
const DAV_MAX: u32 = 291_311;

/// 严格按原盘 `conf_progless.fes` + `omake_scene.fes` 权重公式计算第三部攻略进度。
pub fn compute_g3_progress(global_vars: &BTreeMap<usize, i32>) -> G3ProgressSummary {
    let v525 = global_vars.get(&525).copied().unwrap_or(0);
    let v710 = global_vars.get(&710).copied().unwrap_or(0).max(0) as usize;
    let v711 = global_vars.get(&711).copied().unwrap_or(0).max(0) as usize;
    let v712 = global_vars.get(&712).copied().unwrap_or(0).max(0) as usize;
    let v713 = global_vars.get(&713).copied().unwrap_or(0);
    let v721 = global_vars.get(&721).copied().unwrap_or(0);
    let v722 = global_vars.get(&722).copied().unwrap_or(0).clamp(0, 31) as u32;

    let mut bla_sum: u32 = BLA_WEIGHTS.iter().take(v710.min(BLA_WEIGHTS.len())).sum();
    for &(bit, w) in BLA_BRANCH_WEIGHTS {
        if (v713 & (1i32 << bit)) != 0 {
            bla_sum = bla_sum.saturating_add(w);
        }
    }
    let bla_pct = ((bla_sum as u64 * 100) / BLA_MAX as u64).min(100) as u32;

    let aft_sum: u32 = AFT_WEIGHTS.iter().take(v711.min(AFT_WEIGHTS.len())).sum();
    let aft_pct = if v525 == 0 {
        0
    } else {
        ((aft_sum as u64 * 100) / AFT_MAX as u64).min(100) as u32
    };

    let pro_sum: u32 = PRO_WEIGHTS.iter().take(v712.min(PRO_WEIGHTS.len())).sum();
    let pro_pct = if v525 == 0 {
        0
    } else {
        ((pro_sum as u64 * 100) / PRO_MAX as u64).min(100) as u32
    };

    let mut dav_sum: u32 = v722.saturating_mul(DAV_PROLOGUE_WEIGHT);
    for (bit, &w) in DAV_EP_WEIGHTS.iter().enumerate() {
        if (v721 & (1i32 << bit)) != 0 {
            dav_sum = dav_sum.saturating_add(w);
        }
    }
    let dav_pct = if v525 == 0 {
        0
    } else {
        ((dav_sum as u64 * 100) / DAV_MAX as u64).min(100) as u32
    };

    let scene_num = (if v525 != 0 { BLA_MAX } else { bla_sum }) as u64
        + aft_sum as u64
        + pro_sum as u64;
    let scene_den = (BLA_MAX + AFT_MAX + PRO_MAX) as u64;
    let scene_total_pct = ((scene_num * 100) / scene_den).min(100) as u32;

    let all_num = bla_sum as u64 + aft_sum as u64 + pro_sum as u64 + dav_sum as u64;
    let all_den = (BLA_MAX + AFT_MAX + PRO_MAX + DAV_MAX) as u64;
    let overall_pct = ((all_num * 100) / all_den).min(100) as u32;

    G3ProgressSummary {
        main_pct: bla_pct,
        pro_pct,
        bla_pct,
        aft_pct,
        dav_pct,
        scene_total_pct,
        overall_pct,
    }
}
