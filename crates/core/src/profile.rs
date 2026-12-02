//! 灰色三部曲 `One Engine, Three Profiles` 挂载配置与通用装配器。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::crypto::{cs2_hash, extract_pe_keys_from_file};
use crate::encoding::{EncodingPolicy, UifTable};
use crate::error::Result;
use crate::evb::EvbArchive;
use crate::kif::{open_kif_list, KifArchive};
pub use crate::profile_g2::{
    G2_BGM_TRACKS, G2_CHAR_VOLUMES, G2_DEFAULT_VOICE_PREFIX_CHANNELS, G2_H_RECOLLECTIONS,
    G2_MOVIES, G2_RECOLLECTIONS, G2_SHORT_STORIES, G2_SPLASH_ASSETS, G2_SYSVOICE_CHARS,
    G2_SYSVOICE_EVENTS, G2_TITLE_BG_ENTRIES,
};
pub use crate::profile_g3::{
    compute_g3_progress, resolve_g3_title_bg_entry, translate_g3_chapter_title, G3CgTabSpec,
    G3DaveEpisodeSpec, G3ProgressSummary, G3StartChapterSpec, G3_BGM_TRACKS,
    G3_CHAPTER_TITLE_MAP, G3_CG_TABS, G3_CHAR_VOLUMES, G3_DAVE_EPISODES,
    G3_DEFAULT_VOICE_PREFIX_CHANNELS, G3_H_RECOLLECTIONS, G3_MOVIES,
    G3_OMAKE_SYSVOICE_EXPORT_KEYS, G3_RECOLLECTIONS, G3_SPLASH_ASSETS, G3_START_CHAPTERS,
    G3_SYSVOICE_CHARS, G3_SYSVOICE_EVENTS, G3_TITLE_BG_ENTRIES,
};
use crate::vfs::{find_file_in_dir_ci, find_subdir_in_dir_ci, Cs2Vfs};

/// 三部曲作品标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameId {
    /// 第一部《灰色的果实》
    Grisaia1,
    /// 第二部《灰色的迷宫》
    Grisaia2,
    /// 第三部《灰色的乐园》
    Grisaia3,
}

impl GameId {
    /// 返回稳定小写配置 ID。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Grisaia1 => "grisaia1",
            Self::Grisaia2 => "grisaia2",
            Self::Grisaia3 => "grisaia3",
        }
    }

    /// 从外部注入的字符串 ID 解析作品枚举（支持 `"grisaia1"` / `"g1"` 等规范形式）。
    pub fn from_str_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "grisaia1" | "g1" | "1" => Some(Self::Grisaia1),
            "grisaia2" | "g2" | "2" => Some(Self::Grisaia2),
            "grisaia3" | "g3" | "3" => Some(Self::Grisaia3),
            _ => None,
        }
    }

    /// 返回默认逻辑画布分辨率 `(width, height)`。
    pub fn default_resolution(&self) -> (u32, u32) {
        match self {
            Self::Grisaia1 | Self::Grisaia2 => (1024, 576),
            Self::Grisaia3 => (1280, 720),
        }
    }

    /// 返回经三部曲原盘实证固化的完整 `GameProfile`。
    pub fn profile(&self) -> GameProfile {
        match self {
            Self::Grisaia1 => GameProfile {
                game_id: Self::Grisaia1,
                screen_width: 1024,
                screen_height: 576,
                fw_y_bias: -160,
                title_bgm: "bgm01",
                default_start_script: "start",
                splash_assets: G1_SPLASH_ASSETS,
                title_hg3_asset: "title",
                title_bg_entries: G1_TITLE_BG_ENTRIES,
                has_dynamic_title_bg: false,
                has_scenario_select: false,
                start_select_mode: "none",
                has_short_stories: false,
                has_dave_channel: false,
                has_hscene_tab: false,
                has_cg_tabs: false,
                has_sysvoice_gallery: false,
                has_progress_tab: false,
                progress_mode: "none",
                // 经第一部 config/startup.xml <flag><global0><start>512</start><count>512</count></global0> 实证
                global_var_ranges: &[(512, 1023)],
                save_normal_pages: 9,
                slots_per_page: 8,
                v_code2_fallback: "FW-6JD55162",
                default_voice_prefix_channels: G1_DEFAULT_VOICE_PREFIX_CHANNELS,
                fallback_voice_channel: 7,
                sysvoice_chars: G1_SYSVOICE_CHARS,
                sysvoice_events: G1_SYSVOICE_EVENTS,
                char_volumes: G1_CHAR_VOLUMES,
                recollections: G1_RECOLLECTIONS,
                h_recollections: &[],
                short_stories: &[],
                bgm_tracks: G1_BGM_TRACKS,
                movies: G1_MOVIES,
            },
            Self::Grisaia2 => GameProfile {
                game_id: Self::Grisaia2,
                screen_width: 1024,
                screen_height: 576,
                fw_y_bias: -160,
                title_bgm: "bgm67",
                default_start_script: "yuj_001",
                splash_assets: G2_SPLASH_ASSETS,
                title_hg3_asset: "title",
                title_bg_entries: G2_TITLE_BG_ENTRIES,
                has_dynamic_title_bg: false,
                has_scenario_select: true,
                start_select_mode: "g2_scenario",
                has_short_stories: true,
                has_dave_channel: false,
                has_hscene_tab: true,
                has_cg_tabs: false,
                has_sysvoice_gallery: false,
                has_progress_tab: true,
                progress_mode: "g2_routes",
                // 经第二部 config/startup.xml <flag><global0><start>512</start><count>512</count></global0> 实证
                global_var_ranges: &[(512, 1023)],
                save_normal_pages: 20,
                slots_per_page: 8,
                v_code2_fallback: "FW-QFPK7UBJ",
                default_voice_prefix_channels: G2_DEFAULT_VOICE_PREFIX_CHANNELS,
                fallback_voice_channel: 10,
                sysvoice_chars: G2_SYSVOICE_CHARS,
                sysvoice_events: G2_SYSVOICE_EVENTS,
                char_volumes: G2_CHAR_VOLUMES,
                recollections: G2_RECOLLECTIONS,
                h_recollections: G2_H_RECOLLECTIONS,
                short_stories: G2_SHORT_STORIES,
                bgm_tracks: G2_BGM_TRACKS,
                movies: G2_MOVIES,
            },
            Self::Grisaia3 => GameProfile {
                game_id: Self::Grisaia3,
                screen_width: 1280,
                screen_height: 720,
                fw_y_bias: -160,
                title_bgm: "bgmr45",
                default_start_script: "bla_001A",
                splash_assets: G3_SPLASH_ASSETS,
                title_hg3_asset: "sys_title",
                title_bg_entries: G3_TITLE_BG_ENTRIES,
                has_dynamic_title_bg: true,
                has_scenario_select: true,
                start_select_mode: "g3_startselect",
                has_short_stories: false,
                has_dave_channel: true,
                has_hscene_tab: true,
                has_cg_tabs: true,
                has_sysvoice_gallery: true,
                has_progress_tab: true,
                progress_mode: "g3_weighted",
                // 经第三部 config/startup.xml <flag><global0><start>512</start><count>512</count></global0> 实证
                global_var_ranges: &[(512, 1023)],
                save_normal_pages: 20,
                slots_per_page: 8,
                v_code2_fallback: "FW-4NPY6FSY",
                default_voice_prefix_channels: G3_DEFAULT_VOICE_PREFIX_CHANNELS,
                fallback_voice_channel: 10,
                sysvoice_chars: G3_SYSVOICE_CHARS,
                sysvoice_events: G3_SYSVOICE_EVENTS,
                char_volumes: G3_CHAR_VOLUMES,
                recollections: G3_RECOLLECTIONS,
                h_recollections: G3_H_RECOLLECTIONS,
                short_stories: &[],
                bgm_tracks: G3_BGM_TRACKS,
                movies: G3_MOVIES,
            },
        }
    }
}

/// 跨作品通用解锁谓词（支持单变量非零、整数阈值 `VarGte`、位掩码 `VarBit` 与布尔组合）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockPredicate {
    /// 无额外变量锁（按默认规则开放）。
    Always,
    /// 指定全局整型变量非零（`$var != 0`）。
    VarNonZero(usize),
    /// 指定全局整型变量大于等于阈值（`$var >= min_val`）。
    VarGte(usize, i32),
    /// 指定全局整型变量指定比特位非零（`($var & (1 << bit)) != 0`）。
    VarBit(usize, u8),
    /// 任意子谓词满足即解锁。
    AnyOf(&'static [UnlockPredicate]),
    /// 全部子谓词同时满足才解锁。
    AllOf(&'static [UnlockPredicate]),
}

/// 第一部启动图序列（实盘 `fwlogo` -> `10thlogo` -> `caution1`）。
pub const G1_SPLASH_ASSETS: &[&str] = &["fwlogo", "10thlogo", "caution1"];

/// 第一部标题画布叠加图层 Entry 序列。
pub const G1_TITLE_BG_ENTRIES: &[i32] = &[0, 1, 2, 3, 4, 5];

/// 第一部 8 路默认角色语音前缀路由表（严格与第一部 `nametable.csv` 及 `G1_CHAR_VOLUMES` 对齐）。
pub const G1_DEFAULT_VOICE_PREFIX_CHANNELS: &[(&str, i32)] = &[
    ("yum", 0),
    ("ama", 1),
    ("mic", 2),
    ("mak", 3),
    ("sac", 4),
    ("chi", 5),
    ("jb", 6),
    ("nya", 7),
];

/// 单部作品的 System Voice 角色元数据（由实盘 `config_sound.fes` / `conf_sound.fes` 固化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SysVoiceCharSpec {
    /// 系统语音角色编号（对应引擎 `$820`，第一部 `0..=6`，第二部 `0..=9`）。
    pub char_id: i32,
    /// 中文显示名称。
    pub display_name: &'static str,
    /// 默认音频文件名前缀（位于 `se.int`，如 `"yum"` / `"dav02"` -> `se_<prefix>_XXX.ogg`）。
    pub voice_prefix: &'static str,
    /// 角色头像 `.hg3` 资源名（如 `"conf_snd"`）。
    pub avatar_hg3_asset: &'static str,
    /// 常态头像 Entry ID（`conf_snd.hg3` `400..=409`）。
    pub avatar_entry_normal: i32,
    /// 选中态头像 Entry ID（`conf_snd.hg3` `420..=429`）。
    pub avatar_entry_selected: i32,
    /// 默认选中头像时播放的试听语音（如 `"se_yum_021"` / `"se_dav02_021"`）。
    pub sample_voice: &'static str,
    /// 可选替换语音前缀（如第二部戴夫在 `$1001 != 0` 时切换 `"dav01"`）。
    pub alt_voice_prefix: Option<&'static str>,
    /// 可选替换试听语音（如第二部戴夫在 `$1001 != 0` 时切换 `"se_dav01_021"`）。
    pub alt_sample_voice: Option<&'static str>,
    /// 触发替换前缀的全局变量编号（如第二部 `Some(1001)`，非零时启用 `alt_*`）。
    pub alt_switch_global_var: Option<usize>,
}

impl SysVoiceCharSpec {
    /// 根据当前全局变量表返回生效的语音前缀（例如第二部戴夫受 `$1001` 控制 `dav02`/`dav01`）。
    pub fn effective_prefix(&self, global_vars: &BTreeMap<usize, i32>) -> &'static str {
        if let (Some(var_idx), Some(alt)) = (self.alt_switch_global_var, self.alt_voice_prefix) {
            if global_vars.get(&var_idx).copied().unwrap_or(0) != 0 {
                return alt;
            }
        }
        self.voice_prefix
    }

    /// 根据当前全局变量表返回生效的试听语音名。
    pub fn effective_sample_voice(&self, global_vars: &BTreeMap<usize, i32>) -> &'static str {
        if let (Some(var_idx), Some(alt)) = (self.alt_switch_global_var, self.alt_sample_voice) {
            if global_vars.get(&var_idx).copied().unwrap_or(0) != 0 {
                return alt;
            }
        }
        self.sample_voice
    }
}

/// System Voice 触发事件到音频后缀的精确映射（完全数据驱动，零硬编码 `char_id`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SysVoiceEventSpec {
    /// 统一语义事件名（如 `"title"`, `"save_open"`, `"exit_confirm"`）。
    pub event_id: &'static str,
    /// 原版 `$814` 事件号。
    pub raw_814: i32,
    /// 默认后缀（如 `"002"` -> `se_<prefix>_002`）。
    pub default_suffix: &'static str,
    /// 数据驱动的指定角色后缀覆写 `(char_id, suffix)`（如第一部 JB `char_id == 6` 的 `$814==13` 覆写为 `"014"`）。
    pub char_override: Option<(i32, &'static str)>,
}

/// Sound 页右侧核心角色独立音量表项（映射到全局 `#670..=695` 与可选分角色开关 `#760..=770`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharVolumeSpec {
    /// 对应 `nametable.csv` 中的角色声道 ID。
    pub char_id: i32,
    /// 中文显示名。
    pub display_name: &'static str,
    /// 绑定的全局整型音量变量编号（`670..=695`）。
    pub global_var_idx: usize,
    /// 可选绑定的分角色开关全局变量编号（第二部为 `Some(760..=770)`）。
    pub enable_global_var_idx: Option<usize>,
    /// 默认试听语音文件名（位于 `se.int`，如 `"se_yum_023"`）。
    pub sample_voice: &'static str,
    /// 可选替换试听语音 `(alt_voice, switch_global_var_idx)`（如第二部戴夫受 `$1001` 控制）。
    pub alt_sample_voice: Option<(&'static str, usize)>,
}

impl CharVolumeSpec {
    /// 根据当前全局变量表返回生效的角色试听语音名。
    pub fn effective_sample_voice(&self, global_vars: &BTreeMap<usize, i32>) -> &'static str {
        if let Some((alt, var_idx)) = self.alt_sample_voice {
            if global_vars.get(&var_idx).copied().unwrap_or(0) != 0 {
                return alt;
            }
        }
        self.sample_voice
    }
}

/// Extra 场景回想条目定义（兼容第一部 `#900` 与第二部 86 剧情回想 + 19 H 回想）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecollectionSceneSpec {
    /// 连续索引 ID。
    pub id: u32,
    /// 所属分组名（如 `"由美子"` / `"雄二"` / `"戴夫"` / `"短篇"`）。
    pub hero_group: &'static str,
    /// 中文标题（原脚本有 `scene` 标题时取原文，否则为规范可读名/ASCII 键）。
    pub title: &'static str,
    /// 入口脚本名（不含 `.cst`）。
    pub script_name: &'static str,
    /// 进入回想时注入的沙箱标识（G1 写入 `#900`，G2 额外写入 `#540` 精确触发 `end_of_kaisou`）。
    pub kaisou_id: i32,
    /// 兼容旧版的主解锁全局变量编号（如 `911..=926`）。
    pub unlock_global_var: usize,
    /// 精确解锁谓词（支持 `VarNonZero` / `VarGte` / `VarBit` / `AnyOf` / `AllOf`）。
    pub unlock_predicate: UnlockPredicate,
    /// 可选缩略图 CG 资源提示（第一部列表预览用）。
    pub thumb_cg_hint: &'static str,
    /// 原盘/EVB 汉化贴图按钮 `.hg3` 资产名（如 `"scnselbtn01"` / `"cg_thum_yuj"` / `""`）。
    pub btn_hg3_asset: &'static str,
    /// 常态按钮贴图 Entry ID（无专用贴图时为 `-1`）。
    pub btn_entry_normal: i32,
    /// 悬停态按钮贴图 Entry ID（无专用贴图时为 `-1`）。
    pub btn_entry_hover: i32,
    /// 是否属于 H 回想页签（第二部 `omake_hscene`）。
    pub is_hscene: bool,
}

/// Extra BGM 鉴赏曲目定义（兼容第一部 41 曲与第二部 63 曲 `bgmsel2`/`bgmsel` 贴图按钮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BgmTrackSpec {
    /// 曲目序号（`1..=N`）。
    pub track_no: u32,
    /// `bgm.int` 内资源名（不含 `.ogg`）。
    pub asset_name: &'static str,
    /// 显示曲名或调试键名。
    pub title: &'static str,
    /// 兼容旧版的可选单变量解锁号。
    pub unlock_global_var: Option<usize>,
    /// 精确解锁谓词（`Always` 表示随 Extra 开放或播放过即解锁）。
    pub unlock_predicate: UnlockPredicate,
    /// 原盘/EVB 贴图按钮资产名（如 `"bgmsel2"` / `"bgmsel"`，第一部为 `""`）。
    pub btn_hg3_asset: &'static str,
    /// 常态按钮 Entry ID（无贴图时 `-1`）。
    pub btn_entry_normal: i32,
    /// 悬停态按钮 Entry ID（无贴图时 `-1`）。
    pub btn_entry_hover: i32,
    /// 播放中按钮 Entry ID（无贴图时 `-1`）。
    pub btn_entry_active: i32,
}

/// Extra 影片鉴赏条目定义（兼容第一部 13 条与第二部 8 条 `moviemode` 贴图按钮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovieEntrySpec {
    /// 序号（`1..=N`）。
    pub id: u32,
    /// `.ogv` 文件裸名（不含后缀）。
    pub asset_name: &'static str,
    /// 显示标题。
    pub title: &'static str,
    /// 兼容旧版的可选全局变量与阈值 `(var_idx, min_val)`。
    pub unlock_global_var: Option<(usize, i32)>,
    /// 精确解锁谓词。
    pub unlock_predicate: UnlockPredicate,
    /// 原盘/EVB 贴图按钮资产名（如 `"moviemode"`，第一部为 `""`）。
    pub btn_hg3_asset: &'static str,
    /// 常态按钮 Entry ID（无贴图时 `-1`）。
    pub btn_entry_normal: i32,
    /// 悬停态按钮 Entry ID（无贴图时 `-1`）。
    pub btn_entry_hover: i32,
    /// 锁定态按钮 Entry ID（无贴图时 `-1`）。
    pub btn_entry_locked: i32,
}

/// 第二部短篇集单篇元信息（实盘 `ss_select.fes` 33 篇）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortStorySpec {
    /// 短篇索引（`0..=32`）。
    pub id: u32,
    /// 入口脚本名（不含 `.cst`）。
    pub script_name: &'static str,
    /// 中文标题（源自原盘 `.cst` `scene` 指令）。
    pub title: &'static str,
    /// 已读位掩码所在全局变量（`$717` 或 `$718`）。
    pub read_global_var: usize,
    /// 已读比特位下标（`0..=30` 或 `0..=1`）。
    pub read_bit: u8,
    /// 隐藏短篇解锁谓词（普通 29 篇为 `Always`，29..32 为路线通关条件）。
    pub unlock_predicate: UnlockPredicate,
    /// 按钮贴图资产名（`"ss_title"`，EVB 含 100 张汉化 PNG）。
    pub btn_hg3_asset: &'static str,
    /// 未读常态 Entry ID（`0..=32`）。
    pub btn_entry_normal: i32,
    /// 悬停态 Entry ID（`100..=132`）。
    pub btn_entry_hover: i32,
    /// 已读态 Entry ID（`200..=232`）。
    pub btn_entry_read: i32,
    /// 未解锁态 Entry ID（`300`）。
    pub btn_entry_locked: i32,
}

/// 第一部《灰色的果实》7 位实证 System Voice 角色表。
pub const G1_SYSVOICE_CHARS: &[SysVoiceCharSpec] = &[
    SysVoiceCharSpec {
        char_id: 0,
        display_name: "榊由美子",
        voice_prefix: "yum",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 400,
        avatar_entry_selected: 420,
        sample_voice: "se_yum_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
    SysVoiceCharSpec {
        char_id: 1,
        display_name: "周防天音",
        voice_prefix: "ama",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 401,
        avatar_entry_selected: 421,
        sample_voice: "se_ama_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
    SysVoiceCharSpec {
        char_id: 2,
        display_name: "松嶋满",
        voice_prefix: "mic",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 402,
        avatar_entry_selected: 422,
        sample_voice: "se_mic_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
    SysVoiceCharSpec {
        char_id: 3,
        display_name: "入巢莳菜",
        voice_prefix: "mak",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 403,
        avatar_entry_selected: 423,
        sample_voice: "se_mak_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
    SysVoiceCharSpec {
        char_id: 4,
        display_name: "小岭幸",
        voice_prefix: "sac",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 404,
        avatar_entry_selected: 424,
        sample_voice: "se_sac_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
    SysVoiceCharSpec {
        char_id: 5,
        display_name: "橘千鹤",
        voice_prefix: "chi",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 405,
        avatar_entry_selected: 425,
        sample_voice: "se_chi_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
    SysVoiceCharSpec {
        char_id: 6,
        display_name: "ＪＢ",
        voice_prefix: "jb",
        avatar_hg3_asset: "conf_snd",
        avatar_entry_normal: 406,
        avatar_entry_selected: 426,
        sample_voice: "se_jb_021",
        alt_voice_prefix: None,
        alt_sample_voice: None,
        alt_switch_global_var: None,
    },
];

/// 第一部实证 System Voice 触发事件映射表（实盘 `activate.fes` + 各界面 `.fes`）。
pub const G1_SYSVOICE_EVENTS: &[SysVoiceEventSpec] = &[
    SysVoiceEventSpec { event_id: "logo", raw_814: 0, default_suffix: "001", char_override: None },
    SysVoiceEventSpec { event_id: "title", raw_814: 1, default_suffix: "002", char_override: None },
    SysVoiceEventSpec { event_id: "new_game", raw_814: 2, default_suffix: "003", char_override: None },
    SysVoiceEventSpec { event_id: "continue", raw_814: 3, default_suffix: "004", char_override: None },
    SysVoiceEventSpec { event_id: "config", raw_814: 4, default_suffix: "007", char_override: None },
    SysVoiceEventSpec { event_id: "extra", raw_814: 5, default_suffix: "005", char_override: None },
    SysVoiceEventSpec { event_id: "info", raw_814: 6, default_suffix: "006", char_override: None },
    SysVoiceEventSpec { event_id: "to_title", raw_814: 7, default_suffix: "008", char_override: None },
    SysVoiceEventSpec { event_id: "exit_confirm", raw_814: 8, default_suffix: "009", char_override: None },
    SysVoiceEventSpec { event_id: "save_open", raw_814: 9, default_suffix: "010", char_override: None },
    SysVoiceEventSpec { event_id: "load_open", raw_814: 10, default_suffix: "011", char_override: None },
    SysVoiceEventSpec { event_id: "sound_tab", raw_814: 11, default_suffix: "012", char_override: None },
    SysVoiceEventSpec { event_id: "text_tab", raw_814: 12, default_suffix: "013", char_override: None },
    SysVoiceEventSpec { event_id: "menu_open", raw_814: 13, default_suffix: "024", char_override: Some((6, "014")) },
    SysVoiceEventSpec { event_id: "delete_confirm", raw_814: 13, default_suffix: "024", char_override: Some((6, "014")) },
    SysVoiceEventSpec { event_id: "all_delete_confirm", raw_814: 14, default_suffix: "025", char_override: None },
    SysVoiceEventSpec { event_id: "qsave", raw_814: 15, default_suffix: "015", char_override: None },
    SysVoiceEventSpec { event_id: "qload", raw_814: 16, default_suffix: "016", char_override: None },
    SysVoiceEventSpec { event_id: "save_done", raw_814: 17, default_suffix: "017", char_override: None },
    SysVoiceEventSpec { event_id: "load_done", raw_814: 18, default_suffix: "018", char_override: None },
    SysVoiceEventSpec { event_id: "dialog_tab", raw_814: 19, default_suffix: "014", char_override: None },
    SysVoiceEventSpec { event_id: "jump_confirm", raw_814: 20, default_suffix: "019", char_override: None },
    SysVoiceEventSpec { event_id: "return_confirm", raw_814: 21, default_suffix: "020", char_override: None },
    SysVoiceEventSpec { event_id: "select_char", raw_814: -2, default_suffix: "021", char_override: None },
];

/// 第一部右侧 8 路核心角色音量表（实盘 `config_sound.fes` `#670..=677`，位于 `#670..=695` 段）。
pub const G1_CHAR_VOLUMES: &[CharVolumeSpec] = &[
    CharVolumeSpec { char_id: 0, display_name: "榊由美子", global_var_idx: 670, enable_global_var_idx: None, sample_voice: "se_yum_023", alt_sample_voice: None },
    CharVolumeSpec { char_id: 1, display_name: "周防天音", global_var_idx: 671, enable_global_var_idx: None, sample_voice: "se_ama_023", alt_sample_voice: None },
    CharVolumeSpec { char_id: 2, display_name: "松嶋满",   global_var_idx: 672, enable_global_var_idx: None, sample_voice: "se_mic_023", alt_sample_voice: None },
    CharVolumeSpec { char_id: 3, display_name: "入巢莳菜", global_var_idx: 673, enable_global_var_idx: None, sample_voice: "se_mak_023", alt_sample_voice: None },
    CharVolumeSpec { char_id: 4, display_name: "小岭幸",   global_var_idx: 674, enable_global_var_idx: None, sample_voice: "se_sac_023", alt_sample_voice: None },
    CharVolumeSpec { char_id: 5, display_name: "橘千鹤",   global_var_idx: 675, enable_global_var_idx: None, sample_voice: "se_chi_023", alt_sample_voice: None },
    CharVolumeSpec { char_id: 6, display_name: "ＪＢ",     global_var_idx: 676, enable_global_var_idx: None, sample_voice: "se_jb_023",  alt_sample_voice: None },
    CharVolumeSpec { char_id: 7, display_name: "其他角色", global_var_idx: 677, enable_global_var_idx: None, sample_voice: "se_nya_023", alt_sample_voice: None },
];

/// 第一部 16 段实证场景回想列表（实盘 `scnmode.fes` `#RC_DEC`）。
pub const G1_RECOLLECTIONS: &[RecollectionSceneSpec] = &[
    RecollectionSceneSpec { id: 0,  hero_group: "由美子", title: "由美子 回想 01", script_name: "yum_h_001",  kaisou_id: 11, unlock_global_var: 911, unlock_predicate: UnlockPredicate::VarNonZero(911), thumb_cg_hint: "yum_ev01a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 1,  hero_group: "由美子", title: "由美子 回想 02", script_name: "yum_h_002",  kaisou_id: 12, unlock_global_var: 912, unlock_predicate: UnlockPredicate::VarNonZero(912), thumb_cg_hint: "yum_ev02a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 2,  hero_group: "由美子", title: "由美子 回想 03", script_name: "yum_h_003",  kaisou_id: 13, unlock_global_var: 913, unlock_predicate: UnlockPredicate::VarNonZero(913), thumb_cg_hint: "yum_ev03a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 3,  hero_group: "天音",   title: "天音 回想 01",   script_name: "ama_h_01",   kaisou_id: 14, unlock_global_var: 914, unlock_predicate: UnlockPredicate::VarNonZero(914), thumb_cg_hint: "ama_ev01a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 4,  hero_group: "天音",   title: "天音 回想 02",   script_name: "ama_h_02",   kaisou_id: 15, unlock_global_var: 915, unlock_predicate: UnlockPredicate::VarNonZero(915), thumb_cg_hint: "ama_ev02a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 5,  hero_group: "天音",   title: "天音 回想 03",   script_name: "ama_h_03",   kaisou_id: 16, unlock_global_var: 916, unlock_predicate: UnlockPredicate::VarNonZero(916), thumb_cg_hint: "ama_ev03a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 6,  hero_group: "天音",   title: "天音 回想 04",   script_name: "ama_h_04",   kaisou_id: 17, unlock_global_var: 917, unlock_predicate: UnlockPredicate::VarNonZero(917), thumb_cg_hint: "ama_ev04a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 7,  hero_group: "天音",   title: "天音 回想 05",   script_name: "ama_h_05",   kaisou_id: 18, unlock_global_var: 918, unlock_predicate: UnlockPredicate::VarNonZero(918), thumb_cg_hint: "ama_ev05a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 8,  hero_group: "满",     title: "满 回想 01",     script_name: "mic_h_001",  kaisou_id: 19, unlock_global_var: 919, unlock_predicate: UnlockPredicate::VarNonZero(919), thumb_cg_hint: "mic_ev01a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 9,  hero_group: "满",     title: "满 回想 02",     script_name: "mic_h_002",  kaisou_id: 20, unlock_global_var: 920, unlock_predicate: UnlockPredicate::VarNonZero(920), thumb_cg_hint: "mic_ev02a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 10, hero_group: "莳菜",   title: "莳菜 回想 01",   script_name: "mak_h",      kaisou_id: 21, unlock_global_var: 921, unlock_predicate: UnlockPredicate::VarNonZero(921), thumb_cg_hint: "mak_ev01a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 11, hero_group: "莳菜",   title: "莳菜 回想 02",   script_name: "mak_015h",   kaisou_id: 22, unlock_global_var: 922, unlock_predicate: UnlockPredicate::VarNonZero(922), thumb_cg_hint: "mak_ev02a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 12, hero_group: "幸",     title: "幸 回想 01",     script_name: "sac_016h1",  kaisou_id: 23, unlock_global_var: 923, unlock_predicate: UnlockPredicate::VarNonZero(923), thumb_cg_hint: "sac_ev01a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 13, hero_group: "幸",     title: "幸 回想 02",     script_name: "sac_017h2",  kaisou_id: 24, unlock_global_var: 924, unlock_predicate: UnlockPredicate::VarNonZero(924), thumb_cg_hint: "sac_ev02a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 14, hero_group: "幸",     title: "幸 回想 03",     script_name: "sac_023bh2", kaisou_id: 25, unlock_global_var: 925, unlock_predicate: UnlockPredicate::VarNonZero(925), thumb_cg_hint: "sac_ev03a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
    RecollectionSceneSpec { id: 15, hero_group: "幸",     title: "幸 回想 04",     script_name: "sac_025h4",  kaisou_id: 26, unlock_global_var: 926, unlock_predicate: UnlockPredicate::VarNonZero(926), thumb_cg_hint: "sac_ev04a", btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, is_hscene: false },
];

/// 第一部全部 41 首实盘 `bgm.int` 曲目表。
pub const G1_BGM_TRACKS: &[BgmTrackSpec] = &[
    BgmTrackSpec { track_no: 1,  asset_name: "bgm01",  title: "01. 苹果树下 (Title)",        unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 2,  asset_name: "bgm02",  title: "02. 美滨学园的日常",          unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 3,  asset_name: "bgm03",  title: "03. 悠闲午后",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 4,  asset_name: "bgm04",  title: "04. 黄昏微风",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 5,  asset_name: "bgm05",  title: "05. 静谧之夜",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 6,  asset_name: "bgm06",  title: "06. 喧闹的走廊",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 7,  asset_name: "bgm07",  title: "07. 滑稽插曲",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 8,  asset_name: "bgm08",  title: "08. 小小骚动",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 9,  asset_name: "bgm09",  title: "09. 柔和的阳光",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 10, asset_name: "bgm10",  title: "10. 温暖时光",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 11, asset_name: "bgm11",  title: "11. 淡蓝思绪",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 12, asset_name: "bgm12",  title: "12. 寂寞的轮廓",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 13, asset_name: "bgm13",  title: "13. 心之伤痕",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 14, asset_name: "bgm14",  title: "14. 沉重回响",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 15, asset_name: "bgm15",  title: "15. 暗影逼近",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 16, asset_name: "bgm16",  title: "16. 紧迫对峙",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 17, asset_name: "bgm17",  title: "17. 失控边缘",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 18, asset_name: "bgm18",  title: "18. 危机时刻",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 19, asset_name: "bgm19",  title: "19. 寂静深渊",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 20, asset_name: "bgm20",  title: "20. 往日记忆",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 21, asset_name: "bgm21",  title: "21. 玻璃般的梦",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 22, asset_name: "bgm22",  title: "22. 温柔的眼泪",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 23, asset_name: "bgm23",  title: "23. 羁绊与承诺",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 24, asset_name: "bgm24",  title: "24. 破晓前夕",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 25, asset_name: "bgm25",  title: "25. 决意之风",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 26, asset_name: "bgm26",  title: "26. 晴朗天空",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 27, asset_name: "bgm27",  title: "27. 悸动心跳",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 28, asset_name: "bgm28",  title: "28. 靠近的距离",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 29, asset_name: "bgm29",  title: "29. 轻语之夜",                unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 30, asset_name: "bgm30",  title: "30. 融化的寒冰",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 31, asset_name: "bgm31",  title: "31. 微笑的果实",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 32, asset_name: "bgm32",  title: "32. 终末的乐章",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 33, asset_name: "bgm32b", title: "33. 终末的乐章 (变奏)",       unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 34, asset_name: "bgm33",  title: "34. 乐园的彼端",              unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 35, asset_name: "bgm33b", title: "35. 乐园的彼端 (变奏)",       unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 36, asset_name: "bgm34",  title: "36. 终末的碎片 (OP Inst.)",   unlock_global_var: None,      unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 37, asset_name: "bgm35",  title: "37. ED1 - 由美子线主题曲",    unlock_global_var: Some(721), unlock_predicate: UnlockPredicate::VarNonZero(721), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 38, asset_name: "bgm36",  title: "38. ED2 - 天音线主题曲",      unlock_global_var: Some(722), unlock_predicate: UnlockPredicate::VarNonZero(722), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 39, asset_name: "bgm37",  title: "39. ED3 - 满线主题曲",        unlock_global_var: Some(723), unlock_predicate: UnlockPredicate::VarNonZero(723), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 40, asset_name: "bgm38",  title: "40. ED4 - 莳菜线主题曲",      unlock_global_var: Some(724), unlock_predicate: UnlockPredicate::VarNonZero(724), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
    BgmTrackSpec { track_no: 41, asset_name: "bgm39",  title: "41. ED5 - 幸线主题曲",        unlock_global_var: Some(725), unlock_predicate: UnlockPredicate::VarNonZero(725), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_active: -1 },
];

/// 第一部全部 13 条实盘 `.ogv` 影片表（对应 `moviemode.fes` + 离线转码清单）。
pub const G1_MOVIES: &[MovieEntrySpec] = &[
    MovieEntrySpec { id: 1,  asset_name: "opmovie",      title: "Opening - 终末的碎片",     unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 2,  asset_name: "yumiko_ed",    title: "由美子 Ending",            unlock_global_var: Some((711, 12)), unlock_predicate: UnlockPredicate::VarGte(711, 12), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 3,  asset_name: "amane_ed",     title: "天音 Ending",              unlock_global_var: Some((712, 24)), unlock_predicate: UnlockPredicate::VarGte(712, 24), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 4,  asset_name: "michiru_ed_a", title: "满 Ending A",              unlock_global_var: Some((713, 24)), unlock_predicate: UnlockPredicate::VarGte(713, 24), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 5,  asset_name: "michiru_ed_b", title: "满 Ending B",              unlock_global_var: Some((713, 24)), unlock_predicate: UnlockPredicate::VarGte(713, 24), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 6,  asset_name: "makina_ed",    title: "莳菜 Ending",              unlock_global_var: Some((714, 20)), unlock_predicate: UnlockPredicate::VarGte(714, 20), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 7,  asset_name: "sachi_ed",     title: "幸 Ending",                unlock_global_var: Some((715, 32)), unlock_predicate: UnlockPredicate::VarGte(715, 32), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 8,  asset_name: "grisaia_pv",   title: "灰色的果实 PV",            unlock_global_var: None,            unlock_predicate: UnlockPredicate::Always,          btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 9,  asset_name: "yumiko_cm",    title: "角色预告 CM - 由美子",     unlock_global_var: Some((711, 12)), unlock_predicate: UnlockPredicate::VarGte(711, 12), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 10, asset_name: "amane_cm",     title: "角色预告 CM - 天音",       unlock_global_var: Some((712, 24)), unlock_predicate: UnlockPredicate::VarGte(712, 24), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 11, asset_name: "michiru_cm",   title: "角色预告 CM - 满",         unlock_global_var: Some((713, 24)), unlock_predicate: UnlockPredicate::VarGte(713, 24), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 12, asset_name: "makina_cm",    title: "角色预告 CM - 莳菜",       unlock_global_var: Some((714, 20)), unlock_predicate: UnlockPredicate::VarGte(714, 20), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
    MovieEntrySpec { id: 13, asset_name: "sachi_cm",     title: "角色预告 CM - 幸",         unlock_global_var: Some((715, 32)), unlock_predicate: UnlockPredicate::VarGte(715, 32), btn_hg3_asset: "", btn_entry_normal: -1, btn_entry_hover: -1, btn_entry_locked: -1 },
];

/// 单部作品的静态实证 Profile 元数据（驱动 `One Engine, Three Profiles`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameProfile {
    /// 作品标识。
    pub game_id: GameId,
    /// 逻辑画布宽（第一/二部 1024，第三部 1280）。
    pub screen_width: u32,
    /// 逻辑画布高（第一/二部 576，第三部 720）。
    pub screen_height: u32,
    /// 对话框头像 `fw` 纵向修正偏置（经三部曲 `meswnd.fes` `#MES_SETFACE` 实证均为 `-160`）。
    pub fw_y_bias: i32,
    /// 标题界面与退出鉴赏后恢复的默认主题 BGM（第一部 `"bgm01"`，第二部 `"bgm67"`）。
    pub title_bgm: &'static str,
    /// 默认新游戏入口脚本名（不含 `.cst` 后缀；第一部 `"start"`，第二部 `"yuj_001"`）。
    pub default_start_script: &'static str,
    /// 启动画面资源名序列（不含 `.hg3`）。
    pub splash_assets: &'static [&'static str],
    /// 标题画面主贴图资源名（第一/二部 `"title"`，第三部 `"sys_title"`）。
    pub title_hg3_asset: &'static str,
    /// 标题画面叠加图层 Entry 序列。
    pub title_bg_entries: &'static [i32],
    /// 标题底图首层是否随全局变量动态切换（第三部按 `$525`/`$710` 切 `10..=13`）。
    pub has_dynamic_title_bg: bool,
    /// 是否启用剧情选择入口界面（第二部 `scenario_select` / 第三部 `startselect`）。
    pub has_scenario_select: bool,
    /// 篇章选择面板形态标识（`"none"` / `"g2_scenario"` / `"g3_startselect"`）。
    pub start_select_mode: &'static str,
    /// 是否启用短篇集选择界面（第二部 `ss_select` 33 篇）。
    pub has_short_stories: bool,
    /// 是否启用独立 720p 戴夫频道选篇页与沙箱闭环（第三部 `dave_select`）。
    pub has_dave_channel: bool,
    /// Extra 鉴赏是否独立分设 H 回想页签（第二/三部）。
    pub has_hscene_tab: bool,
    /// Extra CG 鉴赏是否启用多篇章分组页签（第三部 4 页签 `bla`/`aft`/`pro`/`dav`）。
    pub has_cg_tabs: bool,
    /// Extra 鉴赏是否启用系统语音鉴赏页签（第三部 10 角色 × 29 事件）。
    pub has_sysvoice_gallery: bool,
    /// 系统设置是否含攻略进度页（第二部 `conf_progress` / 第三部 `conf_progless`）。
    pub has_progress_tab: bool,
    /// 攻略进度统计页模式标识（`"none"` / `"g2_routes"` / `"g3_weighted"`）。
    pub progress_mode: &'static str,
    /// 全局持久 `#var` 变量闭区间集合（实证均来自各部 `startup.xml` `<flag><global0>`）。
    pub global_var_ranges: &'static [(usize, usize)],
    /// 常规手动存档页数（第一部 9 页 + QL + Auto = 11 页签；第二部 20 页 + QL + Auto = 22 页签）。
    pub save_normal_pages: usize,
    /// 每页存档槽位数（固定 8 槽）。
    pub slots_per_page: usize,
    /// 移动端无 `.exe` 部署时的实证 `V_CODE2` 密钥回退值。
    pub v_code2_fallback: &'static str,
    /// 按作品隔离的默认角色语音前缀路由表（消除跨作品前缀污染）。
    pub default_voice_prefix_channels: &'static [(&'static str, i32)],
    /// 未命中前缀与说话人表时的兜底角色音轨通道 ID。
    pub fallback_voice_channel: i32,
    /// System Voice 角色列表（第一部 7 位，第二部 10 位）。
    pub sysvoice_chars: &'static [SysVoiceCharSpec],
    /// System Voice 触发事件映射表。
    pub sysvoice_events: &'static [SysVoiceEventSpec],
    /// Sound 页右侧核心角色音量表（绑定 `#670..=695` 及可选 `#760..=770` 开关）。
    pub char_volumes: &'static [CharVolumeSpec],
    /// Extra 剧情/场景回想列表（第一部 16 段，第二部 86 段）。
    pub recollections: &'static [RecollectionSceneSpec],
    /// Extra H 场景回想列表（第一部为空，第二部 19 段）。
    pub h_recollections: &'static [RecollectionSceneSpec],
    /// 第二部短篇集元信息表（33 篇）。
    pub short_stories: &'static [ShortStorySpec],
    /// Extra BGM 鉴赏曲目表（第一部 41 曲，第二部 63 曲）。
    pub bgm_tracks: &'static [BgmTrackSpec],
    /// Extra 影片鉴赏条目表（第一部 13 条，第二部 8 条）。
    pub movies: &'static [MovieEntrySpec],
}

impl GameProfile {
    /// 判断指定 `#var` 编号是否属于全局持久号段（需隔离存入 `global_state`）。
    #[inline]
    pub fn is_global_var(&self, var_index: usize) -> bool {
        self.global_var_ranges
            .iter()
            .any(|&(lo, hi)| var_index >= lo && var_index <= hi)
    }

    /// 返回当前逻辑画布中心点 `(screen_w / 2, screen_h / 2)`。
    #[inline]
    pub fn screen_center(&self) -> (i32, i32) {
        ((self.screen_width / 2) as i32, (self.screen_height / 2) as i32)
    }

    /// 根据当前系统语音角色 ID、语义事件名与全局变量表（如第二部 `$1001` 戴夫双语音开关），
    /// 数据驱动解析精确的 `se.int` 音频名（不含 `.ogg`），彻底零硬编码 `char_id`。
    pub fn resolve_sysvoice_asset_with_vars(
        &self,
        char_id: i32,
        event_id: &str,
        global_vars: &BTreeMap<usize, i32>,
    ) -> Option<String> {
        let ch = self
            .sysvoice_chars
            .iter()
            .find(|c| c.char_id == char_id)
            .or_else(|| self.sysvoice_chars.first())?;
        let ev_lo = event_id.trim().to_ascii_lowercase();
        if ev_lo == "select_char" || ev_lo == "sample" {
            return Some(ch.effective_sample_voice(global_vars).to_string());
        }
        let ev = self
            .sysvoice_events
            .iter()
            .find(|e| e.event_id.eq_ignore_ascii_case(&ev_lo))
            .or_else(|| {
                let raw_num: i32 = ev_lo.parse().ok()?;
                self.sysvoice_events.iter().find(|e| e.raw_814 == raw_num)
            })?;
        let suffix = match ev.char_override {
            Some((ov_cid, ov_suffix)) if ov_cid == ch.char_id => ov_suffix,
            _ => ev.default_suffix,
        };
        let prefix = ch.effective_prefix(global_vars);
        Some(format!("se_{prefix}_{suffix}"))
    }

    /// 兼容旧版签名：使用空全局变量表解析系统语音音频名。
    pub fn resolve_sysvoice_asset(&self, char_id: i32, event_id: &str) -> Option<String> {
        self.resolve_sysvoice_asset_with_vars(char_id, event_id, &BTreeMap::new())
    }
}

/// 单部作品的只读资产挂载配置。
#[derive(Debug, Clone)]
pub struct GameMountConfig {
    /// 作品标识。
    pub game_id: GameId,
    /// 原盘游戏根目录（严格只读）。
    pub game_root: PathBuf,
    /// 可选无壳 EXE 路径（用于动态提取 `V_CODE2`）；若省略则使用 `v_code2_override`。
    pub exe_path: Option<PathBuf>,
    /// 可选显式指定的 `V_CODE2`（当移动平台不部署 PC `.exe` 时使用）。
    pub v_code2_override: Option<String>,
    /// 可选独立补丁目录（如第一部 `灰色的果实-翻译补丁v1.2`，含 `UPDATE01.INT` 与 `uif_config.json`）。
    pub patch_bundle_dir: Option<PathBuf>,
    /// 可选外置 `patch/` 目录（最高优先级，UTF-8）。
    pub outer_patch_dir: Option<PathBuf>,
    /// 是否一并挂载全部音频封包（`bgm.int` / `se.int` / `pcm_*.int`）。
    pub mount_audio_archives: bool,
}

/// 根据 `GameMountConfig` 装配对应作品的统一只读 VFS（严格按层绑定 `EncodingPolicy`）。
pub fn mount_game_vfs(cfg: &GameMountConfig) -> Result<(Cs2Vfs, Option<u32>)> {
    let vhash = if let Some(ref exe) = cfg.exe_path {
        Some(extract_pe_keys_from_file(exe)?.vhash)
    } else if let Some(ref vc) = cfg.v_code2_override {
        Some(cs2_hash(vc.as_bytes()))
    } else {
        Some(cs2_hash(cfg.game_id.profile().v_code2_fallback.as_bytes()))
    };

    let mut vfs = Cs2Vfs::new();

    // 1. 最高优先级：外置散装 patch/ 目录（UTF-8）
    if let Some(ref outer) = cfg.outer_patch_dir {
        if outer.is_dir() {
            vfs.mount_dir("outer_patch", outer, EncodingPolicy::Utf8, None);
        }
    }

    // 2. 第一部汉化底座（patch_bundle/config/ 优先级高于 UPDATE01.INT，贴合 PC 实装覆写顺序）
    if let Some(ref bundle) = cfg.patch_bundle_dir {
        if let Some(uif_path) = find_file_in_dir_ci(bundle, "uif_config.json") {
            let table = UifTable::from_file(&uif_path)?;
            vfs.set_uif_table_with_path(Arc::new(table), uif_path);
        }
        if let Some(bundle_cfg) = find_subdir_in_dir_ci(bundle, "config") {
            vfs.mount_dir(
                "patch_bundle_config",
                bundle_cfg,
                EncodingPolicy::ShiftJisWithUif,
                Some("config"),
            );
        }
        if let Some(u01) = find_file_in_dir_ci(bundle, "UPDATE01.INT") {
            if file_non_empty(&u01) {
                let arc = Arc::new(KifArchive::open(&u01, vhash)?);
                vfs.mount_kif("update01", arc, EncodingPolicy::ShiftJisWithUif, None);
            }
        }
    }

    // 3. 原盘目录内 UPDATE01.INT / UPDATE00.INT 全域覆写（支持将 v1.2 平铺部署在 game_root 下的 iOS BYOA 形态）
    if cfg.patch_bundle_dir.is_none() {
        if let Some(root_uif) = find_file_in_dir_ci(&cfg.game_root, "uif_config.json") {
            let table = UifTable::from_file(&root_uif)?;
            vfs.set_uif_table_with_path(Arc::new(table), root_uif);
        }
    }
    if cfg.patch_bundle_dir.is_none() {
        if let Some(root_u01) = find_file_in_dir_ci(&cfg.game_root, "UPDATE01.INT") {
            if file_non_empty(&root_u01) {
                let policy = if vfs.uif_table().is_some() {
                    EncodingPolicy::ShiftJisWithUif
                } else {
                    EncodingPolicy::RawShiftJis
                };
                vfs.mount_kif(
                    "root_update01",
                    Arc::new(KifArchive::open(&root_u01, vhash)?),
                    policy,
                    None,
                );
            }
        }
    }
    if let Some(root_u00) = find_file_in_dir_ci(&cfg.game_root, "UPDATE00.INT") {
        if file_non_empty(&root_u00) {
            vfs.mount_kif(
                "update00",
                Arc::new(KifArchive::open(&root_u00, vhash)?),
                EncodingPolicy::RawShiftJis,
                None,
            );
        }
    }

    // 4. 第二部明文 EVB 容器 Grisaia2_cn.cpk（GB18030）
    if let Some(evb_path) = find_file_in_dir_ci(&cfg.game_root, "Grisaia2_cn.cpk") {
        if file_non_empty(&evb_path) {
            let evb = Arc::new(EvbArchive::open(&evb_path)?);
            vfs.mount_evb("grisaia2_cn_evb", evb, EncodingPolicy::Gb18030, true);
        }
    }

    // 5. 基础封包层：scene.int / config.int / fes.int / image(.lst|.int)
    if let Some(scene_path) = find_file_in_dir_ci(&cfg.game_root, "scene.int") {
        if file_non_empty(&scene_path) {
            let scene_arc = Arc::new(KifArchive::open(&scene_path, vhash)?);
            // 第三部未加密中文 scene.int 使用心愿屋 V1 补丁 GB18030（含 37B 括号转码 + CP932 章名译表）；其余原盘加密 scene.int 为纯日文 Shift-JIS
            let scene_policy = if cfg.game_id == GameId::Grisaia3 && !scene_arc.is_encrypted() {
                EncodingPolicy::Gb18030WishHouseV1
            } else {
                EncodingPolicy::RawShiftJis
            };
            vfs.mount_kif("scene", scene_arc, scene_policy, Some("scene"));
        }
    }

    // 磁盘散装 config/ 优先级高于打包的 config.int（与 CatSystem2 原生覆写一致；缺失时静默跳过）
    if let Some(cfg_dir) = find_subdir_in_dir_ci(&cfg.game_root, "config") {
        let cfg_dir_policy = if cfg.patch_bundle_dir.is_none() && vfs.uif_table().is_some() {
            EncodingPolicy::ShiftJisWithUif
        } else {
            EncodingPolicy::RawShiftJis
        };
        vfs.mount_dir("config_dir", cfg_dir, cfg_dir_policy, Some("config"));
    }
    if let Some(cfg_int) = find_file_in_dir_ci(&cfg.game_root, "config.int") {
        if file_non_empty(&cfg_int) {
            vfs.mount_kif(
                "config_int",
                Arc::new(KifArchive::open(&cfg_int, vhash)?),
                EncodingPolicy::RawShiftJis,
                Some("config"),
            );
        }
    }

    if let Some(fes_int) = find_file_in_dir_ci(&cfg.game_root, "fes.int") {
        if file_non_empty(&fes_int) {
            vfs.mount_kif(
                "fes",
                Arc::new(KifArchive::open(&fes_int, vhash)?),
                EncodingPolicy::RawShiftJis,
                Some("fes"),
            );
        }
    }

    // 图像封包：优先 image.lst 分卷，缺 image.lst 时兜底扫描 image00.int / image01.int 双卷，再回退单卷 image.int
    let mut mounted_image_vols = 0usize;
    if let Some(img_lst) = find_file_in_dir_ci(&cfg.game_root, "image.lst") {
        if let Ok(vols) = open_kif_list(&img_lst, vhash) {
            for (idx, vol) in vols.into_iter().enumerate() {
                vfs.mount_kif(
                    format!("image_vol{idx:02}"),
                    vol,
                    EncodingPolicy::RawShiftJis,
                    Some("image"),
                );
                mounted_image_vols += 1;
            }
        }
    }
    if mounted_image_vols == 0 {
        // 兜底自动扫描 image00.int / image01.int 等数字分卷（支持缺失 image.lst 的 BYOA 部署形态）
        if let Ok(read_dir) = std::fs::read_dir(&cfg.game_root) {
            let mut img_vols: Vec<PathBuf> = read_dir
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && file_non_empty(p)
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|s| {
                                let lo = s.to_ascii_lowercase();
                                lo.starts_with("image")
                                    && lo.ends_with(".int")
                                    && lo != "image.int"
                                    && lo[5..lo.len() - 4].chars().all(|c| c.is_ascii_digit())
                            })
                            .unwrap_or(false)
                })
                .collect();
            img_vols.sort_by_key(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default()
            });
            for (idx, vol_path) in img_vols.into_iter().enumerate() {
                if let Ok(arc) = KifArchive::open(&vol_path, vhash) {
                    vfs.mount_kif(
                        format!("image_vol{idx:02}"),
                        Arc::new(arc),
                        EncodingPolicy::RawShiftJis,
                        Some("image"),
                    );
                    mounted_image_vols += 1;
                }
            }
        }
    }
    if mounted_image_vols == 0 {
        if let Some(img_int) = find_file_in_dir_ci(&cfg.game_root, "image.int") {
            if file_non_empty(&img_int) {
                vfs.mount_kif(
                    "image",
                    Arc::new(KifArchive::open(&img_int, vhash)?),
                    EncodingPolicy::RawShiftJis,
                    Some("image"),
                );
            }
        }
    }

    if cfg.mount_audio_archives {
        for (layer_name, fname, prefix) in [
            ("bgm", "bgm.int", Some("bgm")),
            ("se", "se.int", Some("se")),
        ] {
            if let Some(p) = find_file_in_dir_ci(&cfg.game_root, fname) {
                if file_non_empty(&p) {
                    vfs.mount_kif(
                        layer_name,
                        Arc::new(KifArchive::open(&p, vhash)?),
                        EncodingPolicy::RawShiftJis,
                        prefix,
                    );
                }
            }
        }
        // 自动挂载语音封包（pcm.int / pcm_a.int / pcm_b.int / pcm_*.int 等）
        if let Ok(read_dir) = std::fs::read_dir(&cfg.game_root) {
            let mut pcm_files: Vec<PathBuf> = read_dir
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && file_non_empty(p)
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|s| {
                                let lo = s.to_ascii_lowercase();
                                lo.starts_with("pcm") && lo.ends_with(".int")
                            })
                            .unwrap_or(false)
                })
                .collect();
            pcm_files.sort_by_key(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default()
            });
            for p in pcm_files {
                let lname = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("pcm")
                    .to_ascii_lowercase();
                if let Ok(arc) = KifArchive::open(&p, vhash) {
                    vfs.mount_kif(lname, Arc::new(arc), EncodingPolicy::RawShiftJis, Some("pcm"));
                }
            }
        }
    }

    Ok((vfs, vhash))
}

fn file_non_empty(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false)
}
