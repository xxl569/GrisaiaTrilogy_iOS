//! 物理隔离的 `GlobalState` 与 11 页签 UTF-8 存档系统。
//!
//! 架构红线：
//! 1. **严格物理隔离**：已读标记、`cgflag/cgreg`、BGM/影片解锁、通关标志、全局 `#var` 号段（`512..=1023`）与 26 路分角色音量配置
//!    仅存储于独立 `global_state.json`，绝不混入单局存档；单局存档读档时绝不覆盖或污染全局状态；
//! 2. **11 页签体系**：常规页 `01..=09`（第一部 9×8=72 槽，二/三部支持扩展至 20×8=160 槽）+ `QL`（快速存档 8 槽）+ `Auto`（自动存档 8 槽）；
//! 3. **UTF-8 章节标题与原子写盘**：先写 `.tmp` 再原子替换目标文件，确保移动端闪退/杀进程不坏档。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::audio::AudioStageState;
use crate::config::CgGroup;
use crate::error::{Cs2Error, Result};
use crate::profile::{
    BgmTrackSpec, GameId, GameProfile, MovieEntrySpec, RecollectionSceneSpec, ShortStorySpec,
    UnlockPredicate,
};
use crate::stage::StageSnapshot;

/// 存档文件格式版本号。
pub const SAVE_SCHEMA_VERSION: u32 = 1;

fn default_true() -> bool {
    true
}

fn default_skip_speed_ms() -> u32 {
    35
}

/// 玩家音频/文本/交互全局偏好设置（存于 `GlobalState`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreferences {
    /// 主音量（`0.0..=1.0`）。
    pub master_volume: f32,
    /// BGM 音量（`0.0..=1.0`）。
    pub bgm_volume: f32,
    /// SE 音量（`0.0..=1.0`）。
    pub se_volume: f32,
    /// 语音总音量（`0.0..=1.0`）。
    pub voice_volume: f32,
    /// 影片音量（`0.0..=1.0`）。
    pub movie_volume: f32,
    /// 系统语音音量（`0.0..=1.0`）。
    pub sysvoice_volume: f32,
    /// BGM 播放总开关。
    #[serde(default = "default_true")]
    pub bgm_enabled: bool,
    /// SE 播放总开关。
    #[serde(default = "default_true")]
    pub se_enabled: bool,
    /// VOICE 播放总开关。
    #[serde(default = "default_true")]
    pub voice_enabled: bool,
    /// SYSTEM VOICE 播放总开关。
    #[serde(default = "default_true")]
    pub sysvoice_enabled: bool,
    /// 当前选中的系统语音角色编号（`0..=6` 对应 7 位系统语音角色）。
    pub sysvoice_char_id: i32,
    /// 26 路分角色独立语音音量（`char_id -> 0.0..=1.0`，默认 `1.0`）。
    pub char_volumes: BTreeMap<i32, f32>,
    /// 分角色独立语音开关（`char_id -> bool`，默认 `true`）。
    #[serde(default)]
    pub char_enabled: BTreeMap<i32, bool>,
    /// 切句中断语音开关（`true` 表示翻到下一句时立刻切断上一句未播完的语音；对应 Sound 页 VOICE SKIP）。
    pub cut_voice_on_advance: bool,
    /// 允许点击跳过影片开关（对应 Sound 页 MOVIE SKIP）。
    #[serde(default = "default_true")]
    pub movie_skip_enabled: bool,
    /// 文本打字机速度（字/秒，`0` 表示瞬间显示）。
    pub text_speed_cps: u32,
    /// 快进每句间隔（毫秒，`10..=200`）。
    #[serde(default = "default_skip_speed_ms")]
    pub skip_speed_ms: u32,
    /// 自动播放等待时间（毫秒）。
    pub auto_wait_ms: u32,
    /// 是否仅快进已读文本（`false` 表示允许未读快进）。
    pub skip_read_only: bool,
    /// 对话框不透明度（`0.0..=1.0`）。
    pub dialog_opacity: f32,
    /// `> Next` 跳至下一选项时是否跳过确认弹窗（对应底部复选框）。
    #[serde(default)]
    pub skip_jump_confirm: bool,
    /// 返回标题确认弹窗开关（Dialog 页）。
    #[serde(default = "default_true")]
    pub confirm_to_title: bool,
    /// 结束游戏确认弹窗开关（Dialog 页）。
    #[serde(default = "default_true")]
    pub confirm_game_end: bool,
    /// 覆盖存档确认弹窗开关（Dialog 页）。
    #[serde(default = "default_true")]
    pub confirm_save_overwrite: bool,
    /// 读取存档确认弹窗开关（Dialog 页）。
    #[serde(default = "default_true")]
    pub confirm_load: bool,
    /// 删除存档确认弹窗开关（Dialog 页）。
    #[serde(default = "default_true")]
    pub confirm_delete: bool,
    /// 跳过已观看过场影片/动画开关（System 页，原生替代失效 `cs2conf.dll`）。
    #[serde(default)]
    pub skip_played_movie: bool,
    /// 全屏显示开关（PC 端生效，System 页）。
    #[serde(default)]
    pub fullscreen_mode: bool,
    /// 独立的「鉴赏全解锁预览」开关：仅内存/展示层放行 Extra 浏览，绝不篡改真实 `unlocked_cgs` / `cleared_routes` / `global_vars`。
    #[serde(default)]
    pub preview_unlock_all: bool,
}

impl Default for UserPreferences {
    fn default() -> Self {
        let mut char_volumes = BTreeMap::new();
        let mut char_enabled = BTreeMap::new();
        for ch in 0..12 {
            char_volumes.insert(ch, 1.0);
            char_enabled.insert(ch, true);
        }
        Self {
            master_volume: 1.0,
            bgm_volume: 0.8,
            se_volume: 0.85,
            voice_volume: 1.0,
            movie_volume: 0.9,
            sysvoice_volume: 0.9,
            bgm_enabled: true,
            se_enabled: true,
            voice_enabled: true,
            sysvoice_enabled: true,
            sysvoice_char_id: 0,
            char_volumes,
            char_enabled,
            cut_voice_on_advance: true,
            movie_skip_enabled: true,
            text_speed_cps: 45,
            skip_speed_ms: 35,
            auto_wait_ms: 1800,
            skip_read_only: true,
            dialog_opacity: 0.9,
            skip_jump_confirm: false,
            confirm_to_title: true,
            confirm_game_end: true,
            confirm_save_overwrite: true,
            confirm_load: true,
            confirm_delete: true,
            skip_played_movie: false,
            fullscreen_mode: false,
            preview_unlock_all: false,
        }
    }
}

/// 跨周目、跨存档物理隔离的全局状态（独立存盘 `global_state.json`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalState {
    /// 格式版本。
    pub schema_version: u32,
    /// 所属作品 ID。
    pub game_id: GameId,
    /// 全局持久 `#var` 寄存器（仅允许落入 `profile.global_var_ranges`，即 `512..=1023`）。
    pub global_vars: BTreeMap<usize, i32>,
    /// 已读对白索引表：`script_name_lower -> 已读条目 index 集合`。
    pub read_flags: BTreeMap<String, BTreeSet<usize>>,
    /// 已解锁 CG 资产/分组名集合（归一小写，供 Extra CG 鉴赏）。
    pub unlocked_cgs: BTreeSet<String>,
    /// 已解锁 BGM 资产名集合（归一小写，供 Extra BGM 鉴赏）。
    pub unlocked_bgms: BTreeSet<String>,
    /// 已解锁影片资产名集合（归一小写，供 Extra 影片鉴赏）。
    pub unlocked_movies: BTreeSet<String>,
    /// 已通关路线/回想标志集合。
    pub cleared_routes: BTreeSet<String>,
    /// 最近写入的任意存档槽位键（单点驱动 Save/Load 界面的 `New` 角标，单删该槽同步清标记）。
    #[serde(default)]
    pub last_saved_slot: Option<String>,
    /// 最近写入的常规/快速/自动存档槽位键。
    pub latest_normal_slot: Option<String>,
    pub latest_quick_slot: Option<String>,
    pub latest_auto_slot: Option<String>,
    /// 下一个循环写入的 Quick / Auto 槽索引（`0..8`）。
    pub next_quick_index: u8,
    pub next_auto_index: u8,
    /// 音频/文本/交互全局偏好配置。
    pub prefs: UserPreferences,
}

impl GlobalState {
    /// 为指定作品构造默认空 `GlobalState`。
    pub fn new(game_id: GameId) -> Self {
        Self {
            schema_version: SAVE_SCHEMA_VERSION,
            game_id,
            global_vars: BTreeMap::new(),
            read_flags: BTreeMap::new(),
            unlocked_cgs: BTreeSet::new(),
            unlocked_bgms: BTreeSet::new(),
            unlocked_movies: BTreeSet::new(),
            cleared_routes: BTreeSet::new(),
            last_saved_slot: None,
            latest_normal_slot: None,
            latest_quick_slot: None,
            latest_auto_slot: None,
            next_quick_index: 0,
            next_auto_index: 0,
            prefs: UserPreferences::default(),
        }
    }

    /// 标记指定脚本的某条目为已读。
    pub fn mark_read(&mut self, script_name: &str, entry_index: usize) {
        let key = script_name.to_ascii_lowercase();
        self.read_flags.entry(key).or_default().insert(entry_index);
    }

    /// 查询指定脚本的某条目是否已读。
    pub fn is_read(&self, script_name: &str, entry_index: usize) -> bool {
        let key = script_name.to_ascii_lowercase();
        self.read_flags
            .get(&key)
            .map(|set| set.contains(&entry_index))
            .unwrap_or(false)
    }

    /// 解锁 CG 标记（自动归一化小写）。
    pub fn unlock_cg(&mut self, cg_name: &str) {
        let key = cg_name.trim().to_ascii_lowercase();
        if !key.is_empty() {
            self.unlocked_cgs.insert(key);
        }
    }

    /// 解锁 BGM 标记。
    pub fn unlock_bgm(&mut self, bgm_name: &str) {
        let key = bgm_name.trim().to_ascii_lowercase();
        if !key.is_empty() {
            self.unlocked_bgms.insert(key);
        }
    }

    /// 解锁影片标记。
    pub fn unlock_movie(&mut self, movie_name: &str) {
        let key = movie_name.trim().to_ascii_lowercase();
        if !key.is_empty() {
            self.unlocked_movies.insert(key);
        }
    }

    /// 读取指定角色语音有效音量（综合总开关、角色开关与 `master * voice * char_vol`）。
    pub fn effective_voice_volume(&self, char_id: i32) -> f32 {
        if !self.prefs.voice_enabled {
            return 0.0;
        }
        let ch_on = self.prefs.char_enabled.get(&char_id).copied().unwrap_or(true);
        if !ch_on {
            return 0.0;
        }
        let ch_vol = self.prefs.char_volumes.get(&char_id).copied().unwrap_or(1.0);
        (self.prefs.master_volume * self.prefs.voice_volume * ch_vol).clamp(0.0, 1.0)
    }

    /// 同步分角色独立音量（`#670..=695`）与分角色独立开关（如第二部 `#760..=770`）到全局整型变量段。
    pub fn sync_char_volumes_to_global_vars(&mut self, profile: &GameProfile) {
        for spec in profile.char_volumes {
            let v = self
                .prefs
                .char_volumes
                .get(&spec.char_id)
                .copied()
                .unwrap_or(1.0);
            let pct = (v.clamp(0.0, 1.0) * 100.0).round() as i32;
            self.global_vars.insert(spec.global_var_idx, pct);
            if let Some(enable_var_idx) = spec.enable_global_var_idx {
                let on = self
                    .prefs
                    .char_enabled
                    .get(&spec.char_id)
                    .copied()
                    .unwrap_or(true);
                self.global_vars.insert(enable_var_idx, if on { 1 } else { 0 });
            }
        }
    }

    /// 评估跨作品通用解锁谓词（支持 `Always` / `VarNonZero` / `VarGte` / `VarBit` / `AnyOf` / `AllOf`）。
    pub fn eval_unlock_predicate(&self, pred: UnlockPredicate) -> bool {
        match pred {
            UnlockPredicate::Always => true,
            UnlockPredicate::VarNonZero(idx) => {
                self.global_vars.get(&idx).copied().unwrap_or(0) != 0
            }
            UnlockPredicate::VarGte(idx, min_v) => {
                self.global_vars.get(&idx).copied().unwrap_or(0) >= min_v
            }
            UnlockPredicate::VarBit(idx, bit) => {
                if bit >= 32 {
                    false
                } else {
                    let val = self.global_vars.get(&idx).copied().unwrap_or(0);
                    (val & (1i32 << bit)) != 0
                }
            }
            UnlockPredicate::AnyOf(list) => list.iter().any(|&p| self.eval_unlock_predicate(p)),
            UnlockPredicate::AllOf(list) => list.iter().all(|&p| self.eval_unlock_predicate(p)),
        }
    }

    /// 判断 Extra 鉴赏总入口是否允许开放（`preview_unlock_all` 仅放行展示，绝不篡改真实通关状态）。
    pub fn is_extra_unlocked(&self) -> bool {
        self.prefs.preview_unlock_all
            || !self.cleared_routes.is_empty()
            || self.global_vars.get(&525).copied().unwrap_or(0) > 0
    }

    /// 判断第三部 `startselect` 4 栏是否已全开放（原盘首周目 `$525==0` 仅开序章/正篇 `bla_001A`；
    /// 通关置 `$525!=0` 或玩家在设置页开启「一键全解锁」`preview_unlock_all` 后全开 4 栏，绝不篡改真实 `$525`）。
    pub fn is_startselect_unlocked(&self) -> bool {
        self.prefs.preview_unlock_all
            || self.global_vars.get(&525).copied().unwrap_or(0) != 0
    }

    /// 判断指定戴夫频道单篇是否可点击（受 `preview_unlock_all` 无损放行，不篡改 `$721`）。
    pub fn is_dave_episode_unlocked(&self, pred: UnlockPredicate) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        self.eval_unlock_predicate(pred)
    }

    /// 判断指定 CG 分组是否可展示（`preview_unlock_all` 仅内存放行）。
    pub fn is_cg_group_unlocked(&self, group: &CgGroup) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        let base_lo = group.base_name.to_ascii_lowercase();
        if self.unlocked_cgs.contains(&base_lo) {
            return true;
        }
        group
            .variants
            .iter()
            .any(|v| self.unlocked_cgs.contains(&v.to_ascii_lowercase()))
    }

    /// 判断指定 CG 差分是否可展示。
    pub fn is_cg_variant_unlocked(&self, variant_name: &str) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        self.unlocked_cgs
            .contains(&variant_name.trim().to_ascii_lowercase())
    }

    /// 判断指定 BGM 曲目是否已解锁。
    pub fn is_bgm_track_unlocked(&self, track: &BgmTrackSpec) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        if self
            .unlocked_bgms
            .contains(&track.asset_name.to_ascii_lowercase())
        {
            return true;
        }
        match track.unlock_predicate {
            UnlockPredicate::Always => self.is_extra_unlocked(),
            pred => self.eval_unlock_predicate(pred),
        }
    }

    /// 判断指定影片条目是否已解锁。
    pub fn is_movie_entry_unlocked(&self, mv: &MovieEntrySpec) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        if self
            .unlocked_movies
            .contains(&mv.asset_name.to_ascii_lowercase())
        {
            return true;
        }
        self.eval_unlock_predicate(mv.unlock_predicate)
    }

    /// 判断指定场景回想（常规剧情回想或 H 回想）是否已解锁。
    pub fn is_recollection_unlocked(&self, rec: &RecollectionSceneSpec) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        if self.eval_unlock_predicate(rec.unlock_predicate) {
            return true;
        }
        self.cleared_routes.contains(rec.script_name)
    }

    /// 判断指定短篇集条目是否已解锁（受 `preview_unlock_all` 无损预览控制）。
    pub fn is_short_story_unlocked(&self, ss: &ShortStorySpec) -> bool {
        if self.prefs.preview_unlock_all {
            return true;
        }
        self.eval_unlock_predicate(ss.unlock_predicate)
    }

    /// 判断指定短篇集条目是否已读（检查 `$717/$718` 对应位掩码）。
    pub fn is_short_story_read(&self, ss: &ShortStorySpec) -> bool {
        self.eval_unlock_predicate(UnlockPredicate::VarBit(ss.read_global_var, ss.read_bit))
    }

    /// 序列化为确定性 UTF-8 JSON 字符串。
    pub fn to_json_pretty(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// 从 UTF-8 JSON 字符串反序列化。
    pub fn from_json_str(s: &str) -> Result<Self> {
        let gs: Self = serde_json::from_str(s)?;
        if gs.schema_version != SAVE_SCHEMA_VERSION {
            return Err(Cs2Error::InvalidFormat(format!(
                "不支持的 global_state 版本: {}",
                gs.schema_version
            )));
        }
        Ok(gs)
    }
}

/// 11 页签存档槽位定位键（`01..=09` + `QL` + `Auto`，二/三部支持 `01..=20`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SaveSlotId {
    /// 常规页签：`page` 为 `1..=save_normal_pages`，`slot` 为 `0..=7`。
    Normal { page: u8, slot: u8 },
    /// 快速存档页签 (`QL`)：`slot` 为 `0..=7`。
    Quick { slot: u8 },
    /// 自动存档页签 (`Auto`)：`slot` 为 `0..=7`。
    Auto { slot: u8 },
}

impl SaveSlotId {
    /// 转为稳定文件与界面键名（如 `"p01_s00"`, `"ql_s03"`, `"auto_s00"`）。
    pub fn key(&self) -> String {
        match *self {
            Self::Normal { page, slot } => format!("p{page:02}_s{slot:02}"),
            Self::Quick { slot } => format!("ql_s{slot:02}"),
            Self::Auto { slot } => format!("auto_s{slot:02}"),
        }
    }

    /// 返回所属页签名称（`"01"`..`"09"` / `"QL"` / `"Auto"`）。
    pub fn tab_name(&self) -> String {
        match *self {
            Self::Normal { page, .. } => format!("{page:02}"),
            Self::Quick { .. } => "QL".to_string(),
            Self::Auto { .. } => "Auto".to_string(),
        }
    }

    /// 从页签名与槽位下标构造合法的 `SaveSlotId`。
    pub fn from_tab(tab: &str, slot: u8, profile: &GameProfile) -> Option<Self> {
        if slot as usize >= profile.slots_per_page {
            return None;
        }
        let t = tab.trim().to_ascii_uppercase();
        if t == "QL" || t == "QUICK" {
            return Some(Self::Quick { slot });
        }
        if t == "AUTO" {
            return Some(Self::Auto { slot });
        }
        let page: u8 = t.parse().ok()?;
        if page >= 1 && (page as usize) <= profile.save_normal_pages {
            Some(Self::Normal { page, slot })
        } else {
            None
        }
    }

    /// 列出该作品全部页签名（第一部精确为 11 页签：`["01",..,"09","QL","Auto"]`）。
    pub fn all_tabs(profile: &GameProfile) -> Vec<String> {
        let mut tabs = Vec::with_capacity(profile.save_normal_pages + 2);
        for p in 1..=profile.save_normal_pages {
            tabs.push(format!("{p:02}"));
        }
        tabs.push("QL".to_string());
        tabs.push("Auto".to_string());
        tabs
    }
}

/// 脚本调用栈帧（区分 `next` 切换与 `call/ret` 子脚本调用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallFrame {
    /// 所属脚本名（小写含 `.cst` 或裸名归一化）。
    pub script_name: String,
    /// 返回后继续执行的条目索引。
    pub return_pc: usize,
}

/// 分支选项条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceOption {
    /// 原始选项编号（来自脚本行首整数，可能不从 0 连续）。
    pub raw_id: i32,
    /// 选中后跳转的目标脚本名。
    pub target_script: String,
    /// 选项显示文本（UTF-8）。
    pub label: String,
}

/// 单局完整存档数据（严格不含任何全局号段变量）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveSlotData {
    /// 格式版本。
    pub schema_version: u32,
    /// 作品标识。
    pub game_id: GameId,
    /// 槽位定位键（如 `"p01_s00"`）。
    pub slot_key: String,
    /// 存盘 Unix 时间戳（秒）。
    pub saved_at_unix: u64,
    /// UTF-8 章节标题（来自 `scene` / `str 155`）。
    pub chapter_title: String,
    /// UTF-8 对白预览摘要（供存档卡片显示）。
    pub preview_text: String,
    /// 当前脚本名。
    pub script_name: String,
    /// 当前条目指针（读档后恢复至该停顿点）。
    pub pc: usize,
    /// 显式子脚本调用栈。
    pub call_stack: Vec<CallFrame>,
    /// 局部整型变量（严格剔除 `profile.global_var_ranges` 区间）。
    pub local_vars: BTreeMap<usize, i32>,
    /// 字符串寄存器（如 `$str50`, `$str60`, `$str155`）。
    pub str_vars: BTreeMap<usize, String>,
    /// 完整舞台快照（已提交 + 暂存）。
    pub stage: StageSnapshot,
    /// 当前音频状态（BGM 与循环 SE）。
    pub audio: AudioStageState,
    /// 是否处于全屏小说模式 (`novel on`)。
    pub novel_mode: bool,
    /// NVL 模式下已累积的文本段落原文（供读档与回退完整复原全屏小说页）。
    pub nvl_accumulated_raw: Vec<String>,
    /// NVL 模式下是否在下次点击推进时清页（对应停在 `0x01 0x03` 清页停顿点）。
    #[serde(default)]
    pub nvl_clear_on_next_advance: bool,
    /// 当前对白说话人。
    pub speaker: String,
    /// 当前对白原文（UTF-8）。
    pub dialogue_raw: String,
    /// 当前对白所属脚本条目索引（供读档后精准查询 `GlobalState::is_read`）。
    #[serde(default)]
    pub dialogue_entry_index: usize,
    /// 若在 `fselect` 挂起态存盘，保存全部候选项。
    pub pending_choices: Vec<ChoiceOption>,
    /// 若在 `fselect <fes>` 挂起态存盘，保存关联的 `.fes` 界面名（如 `"dave_select"`）。
    #[serde(default)]
    pub pending_choice_fes: Option<String>,
    /// 对话框是否可见。
    pub frame_visible: bool,
    /// `mesdraw` 状态。
    pub mesdraw_enabled: bool,
    /// 原版 `auto on 0 0` 内部静默自动推进标记（不点亮玩家 Auto 开关，防止 `eyecatch02` 后空句卡黑屏）。
    #[serde(default)]
    pub silent_auto_active: bool,
    /// 当前视图名称（`meswnd` / `meswnd02` / `novel` 等）。
    pub active_view: String,
}

impl SaveSlotData {
    /// 序列化为确定性 UTF-8 JSON 字符串（`BTreeMap` 保证键有序，往返字节级一致）。
    pub fn to_json_pretty(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// 从 UTF-8 JSON 字符串反序列化。
    pub fn from_json_str(s: &str) -> Result<Self> {
        let data: Self = serde_json::from_str(s)?;
        if data.schema_version != SAVE_SCHEMA_VERSION {
            return Err(Cs2Error::InvalidFormat(format!(
                "不支持的单局存档版本: {}",
                data.schema_version
            )));
        }
        Ok(data)
    }
}

/// 存档列表单槽轻量摘要（供 Godot 按页拉取，不回传整套舞台大对象）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSlotSummary {
    pub slot_key: String,
    pub tab: String,
    pub slot_index: u8,
    pub exists: bool,
    pub is_latest: bool,
    pub saved_at_unix: u64,
    pub chapter_title: String,
    pub preview_text: String,
    pub script_name: String,
}

/// 磁盘存档读写管理器（读写目录完全由外部注入，零硬编码路径）。
#[derive(Debug, Clone)]
pub struct SaveManager {
    root_dir: PathBuf,
    profile: GameProfile,
}

impl SaveManager {
    /// 使用外部注入的存档目录构造管理器（目录不存在时自动创建）。
    pub fn new(root_dir: impl Into<PathBuf>, profile: GameProfile) -> Result<Self> {
        let root_dir = root_dir.into();
        fs::create_dir_all(&root_dir)?;
        Ok(Self { root_dir, profile })
    }

    /// 返回 `global_state.json` 完整路径。
    pub fn global_state_path(&self) -> PathBuf {
        self.root_dir.join("global_state.json")
    }

    /// 返回指定存档槽位的 JSON 路径。
    pub fn slot_path(&self, slot: SaveSlotId) -> PathBuf {
        self.root_dir.join(format!("save_{}.json", slot.key()))
    }

    /// 返回指定存档槽位的 `192×108` JPEG 缩略图路径。
    pub fn thumb_path(&self, slot: SaveSlotId) -> PathBuf {
        self.root_dir.join(format!("save_{}.jpg", slot.key()))
    }

    /// 加载或初始化 `GlobalState`。
    pub fn load_global_state(&self) -> Result<GlobalState> {
        let p = self.global_state_path();
        if !p.is_file() {
            return Ok(GlobalState::new(self.profile.game_id));
        }
        let txt = fs::read_to_string(&p)?;
        GlobalState::from_json_str(&txt)
    }

    /// 原子保存 `GlobalState`（`*.tmp -> flush -> sync_all -> rename`）。
    pub fn save_global_state(&self, gs: &GlobalState) -> Result<()> {
        let json = gs.to_json_pretty()?;
        atomic_write_utf8(&self.global_state_path(), &json)
    }

    /// 原子写入单局存档（不带缩略图），并同步更新 `GlobalState` 最新标记。
    pub fn save_slot(
        &self,
        slot: SaveSlotId,
        data: &SaveSlotData,
        gs: &mut GlobalState,
    ) -> Result<()> {
        self.save_slot_with_thumbnail(slot, data, None, gs)
    }

    /// 原子写入单局存档与可选 `192×108` JPEG 缩略图，并单点更新 `last_saved_slot`。
    pub fn save_slot_with_thumbnail(
        &self,
        slot: SaveSlotId,
        data: &SaveSlotData,
        thumb_jpeg: Option<&[u8]>,
        gs: &mut GlobalState,
    ) -> Result<()> {
        let json = data.to_json_pretty()?;
        atomic_write_utf8(&self.slot_path(slot), &json)?;
        let tp = self.thumb_path(slot);
        match thumb_jpeg {
            Some(jpeg) if !jpeg.is_empty() => {
                atomic_write_bytes(&tp, jpeg)?;
            }
            _ => {
                // 覆写槽位但未提供新缩略图（如无图自动存盘轮转）时必须清除旧 .jpg，严防缩略图张冠李戴
                if tp.is_file() {
                    let _ = fs::remove_file(&tp);
                }
            }
        }
        let key = slot.key();
        gs.last_saved_slot = Some(key.clone());
        match slot {
            SaveSlotId::Normal { .. } => gs.latest_normal_slot = Some(key),
            SaveSlotId::Quick { .. } => gs.latest_quick_slot = Some(key),
            SaveSlotId::Auto { .. } => gs.latest_auto_slot = Some(key),
        }
        self.save_global_state(gs)?;
        Ok(())
    }

    /// 按需读取单槽 JPEG 缩略图字节（仅切页时对当前页 8 槽调用）。
    pub fn read_slot_thumbnail(&self, slot: SaveSlotId) -> Option<Vec<u8>> {
        let tp = self.thumb_path(slot);
        if tp.is_file() {
            fs::read(&tp).ok()
        } else {
            None
        }
    }

    /// 读取指定槽位单局存档。
    pub fn load_slot(&self, slot: SaveSlotId) -> Result<SaveSlotData> {
        let p = self.slot_path(slot);
        if !p.is_file() {
            return Err(Cs2Error::NotFound(format!("存档槽位不存在: {}", slot.key())));
        }
        let txt = fs::read_to_string(&p)?;
        SaveSlotData::from_json_str(&txt)
    }

    /// 删除指定槽位单局存档及其缩略图。
    pub fn delete_slot(&self, slot: SaveSlotId) -> Result<bool> {
        let p = self.slot_path(slot);
        let tp = self.thumb_path(slot);
        if tp.is_file() {
            let _ = fs::remove_file(tp);
        }
        if p.is_file() {
            fs::remove_file(p)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// 删除单槽存档并同步清理 `last_saved_slot` / `latest_*_slot` 角标（绝不动其余全局进度）。
    pub fn delete_slot_with_gs(&self, slot: SaveSlotId, gs: &mut GlobalState) -> Result<bool> {
        let removed = self.delete_slot(slot)?;
        if removed {
            let key = slot.key();
            let mut dirty = false;
            if gs.last_saved_slot.as_deref() == Some(key.as_str()) {
                gs.last_saved_slot = None;
                dirty = true;
            }
            if gs.latest_normal_slot.as_deref() == Some(key.as_str()) {
                gs.latest_normal_slot = None;
                dirty = true;
            }
            if gs.latest_quick_slot.as_deref() == Some(key.as_str()) {
                gs.latest_quick_slot = None;
                dirty = true;
            }
            if gs.latest_auto_slot.as_deref() == Some(key.as_str()) {
                gs.latest_auto_slot = None;
                dirty = true;
            }
            if dirty {
                self.save_global_state(gs)?;
            }
        }
        Ok(removed)
    }

    /// 一键清空全部常规手动存档（不触碰 `GlobalState` 通关/已读/CG/偏好）。
    pub fn delete_all_normal(&self, gs: &mut GlobalState) -> Result<usize> {
        let mut removed = 0usize;
        for page in 1..=(self.profile.save_normal_pages as u8) {
            for slot in 0..(self.profile.slots_per_page as u8) {
                let sid = SaveSlotId::Normal { page, slot };
                if self.delete_slot(sid)? {
                    removed += 1;
                }
            }
        }
        if let Some(ref last) = gs.last_saved_slot {
            if last.starts_with('p') {
                gs.last_saved_slot = None;
            }
        }
        gs.latest_normal_slot = None;
        self.save_global_state(gs)?;
        Ok(removed)
    }

    /// 一键清空全部存档槽（常规 `01..=09` + `QL` + `Auto` 及其 `.jpg`），绝不触碰 `GlobalState` 进度与偏好。
    pub fn delete_all_saves(&self, gs: &mut GlobalState) -> Result<usize> {
        let mut removed = 0usize;
        for page in 1..=(self.profile.save_normal_pages as u8) {
            for slot in 0..(self.profile.slots_per_page as u8) {
                if self.delete_slot(SaveSlotId::Normal { page, slot })? {
                    removed += 1;
                }
            }
        }
        for slot in 0..(self.profile.slots_per_page as u8) {
            if self.delete_slot(SaveSlotId::Quick { slot })? {
                removed += 1;
            }
            if self.delete_slot(SaveSlotId::Auto { slot })? {
                removed += 1;
            }
        }
        gs.last_saved_slot = None;
        gs.latest_normal_slot = None;
        gs.latest_quick_slot = None;
        gs.latest_auto_slot = None;
        self.save_global_state(gs)?;
        Ok(removed)
    }

    /// 单独原子更新已存在槽位的 `192×108` JPEG 缩略图（不改变存档数据与 `last_saved_slot`）。
    pub fn write_slot_thumbnail(&self, slot: SaveSlotId, thumb_jpeg: &[u8]) -> Result<bool> {
        if !self.slot_path(slot).is_file() || thumb_jpeg.is_empty() {
            return Ok(false);
        }
        atomic_write_bytes(&self.thumb_path(slot), thumb_jpeg)?;
        Ok(true)
    }

    /// 检查磁盘上是否存在任意有效存档槽（常规 `01..=N` / `QL` / `Auto`），避免单删最新槽后误判无存档。
    pub fn has_any_save(&self) -> bool {
        for page in 1..=(self.profile.save_normal_pages as u8) {
            for slot in 0..(self.profile.slots_per_page as u8) {
                if self.slot_path(SaveSlotId::Normal { page, slot }).is_file() {
                    return true;
                }
            }
        }
        for slot in 0..(self.profile.slots_per_page as u8) {
            if self.slot_path(SaveSlotId::Quick { slot }).is_file()
                || self.slot_path(SaveSlotId::Auto { slot }).is_file()
            {
                return true;
            }
        }
        false
    }

    /// 按页拉取指定页签（`"01"`..`"09"` / `"QL"` / `"Auto"`）的 8 个槽位轻量摘要。
    ///
    /// `is_latest`（即界面 `NEW` 角标）严格仅由 `gs.last_saved_slot` 单点驱动，单删清空后绝不复活旧槽角标。
    pub fn list_tab_summaries(&self, tab: &str, gs: &GlobalState) -> Vec<SaveSlotSummary> {
        let mut out = Vec::with_capacity(self.profile.slots_per_page);
        let single_new_key = gs.last_saved_slot.as_deref();
        for s in 0..(self.profile.slots_per_page as u8) {
            let Some(id) = SaveSlotId::from_tab(tab, s, &self.profile) else {
                continue;
            };
            let key = id.key();
            let is_latest = single_new_key == Some(key.as_str());
            if let Ok(data) = self.load_slot(id) {
                out.push(SaveSlotSummary {
                    slot_key: key,
                    tab: id.tab_name(),
                    slot_index: s,
                    exists: true,
                    is_latest,
                    saved_at_unix: data.saved_at_unix,
                    chapter_title: data.chapter_title,
                    preview_text: data.preview_text,
                    script_name: data.script_name,
                });
            } else {
                out.push(SaveSlotSummary {
                    slot_key: key,
                    tab: id.tab_name(),
                    slot_index: s,
                    exists: false,
                    is_latest: false,
                    saved_at_unix: 0,
                    chapter_title: String::new(),
                    preview_text: String::new(),
                    script_name: String::new(),
                });
            }
        }
        out
    }
}

/// 获取当前 Unix 秒时间戳。
pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 原子写入 UTF-8 文本文件（严格 `*.tmp -> flush -> sync_all -> atomic rename`）。
fn atomic_write_utf8(target: &Path, content: &str) -> Result<()> {
    atomic_write_bytes(target, content.as_bytes())
}

/// 原子写入任意二进制文件（防 iOS Jetsam / 断电半写坏档）。
fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp",
        target
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("data")
    );
    let tmp = target.with_file_name(tmp_name);
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
    }
    if fs::rename(&tmp, target).is_err() {
        if target.exists() {
            let _ = fs::remove_file(target);
        }
        fs::rename(&tmp, target)?;
    }
    Ok(())
}
