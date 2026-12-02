//! 确定性 CatScene 虚拟机（`CatSceneVm`）—— 零 Godot 依赖、单一真相源核心。
//!
//! 核心契约：
//! 1. 完整支持三部曲全部 45+ 核心指令、动态 `#(...)` 表达式与单行 `if (...) <sub_cmd>`；
//! 2. 双缓冲舞台提交：`bg/fg/cg/eg/pl/fw/wipe` 仅改 `staging`，遇 `rdraw`/带刷新的 `wait`/对白停顿才原子提交至 `committed` 并清空临时 `wipe`；
//! 3. Skip 与 `< Prev` / Load 恢复走 Instant Commit（`0ms` 立即落地）；
//! 4. 显式调用栈 `call_stack` 严格区分 `next/jump` 与 `call/ret`；
//! 5. 文本停顿点与 `fselect` 挂起前压入轻量确定性回退快照 Ring Buffer（容量 80，含 NVL 累积文本），分支点同步触发 Auto-Save；
//! 6. 严格区分局部 `#var` 与全局 `#var`（由 `GameProfile.global_var_ranges` 即 `512..=1023` 驱动，物理隔离写入 `GlobalState`）。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::anm::{AnmRng, DeterministicRng};
use crate::audio::{AudioDelta, AudioStageState, VoiceChannelRouter};
use crate::config::{parse_cglist_dat, parse_nametable_csv, parse_vram_xml, CgList};
use crate::cst::{tokenize_cs2_command, CatScene, CstEntryKind};
use crate::error::{Cs2Error, Result};
use crate::expr::{
    eval_bool, eval_i32, eval_scale_percent, parse_cs2_color_hex, parse_slot_selector,
    parse_var_assignment, split_if_statement, AssignOp,
};
use crate::kif::normalize_vfs_path;
use crate::profile::{translate_g3_chapter_title, GameId, GameProfile};
use crate::richtext::{expand_str_vars, parse_cs2_richtext, RichText, TextSpan};
use crate::save::{
    now_unix_secs, CallFrame, ChoiceOption, GlobalState, SaveSlotData, SAVE_SCHEMA_VERSION,
};
use crate::stage::{
    eval_slot_self_anims, frames_to_ms, query_sprite_ats_points, ColorMode, ContinuousAnim,
    DoubleBufferedStage, LayerGroup, LayerKey, LayerSlotState, SlotMotionKind, SlotMotionSpec,
    StageCommitDelta, StageSnapshot, TransitionSpec,
};
use crate::text_fix::{apply_builtin_script_fix, ControlCodeCheckMode, TextFixOverlay};
use crate::vfs::Cs2Vfs;

/// 回退快照 Ring Buffer 默认容量（规范要求 50~100 步，取 80 步）。
pub const DEFAULT_ROLLBACK_CAPACITY: usize = 80;
/// 履历 Backlog Ring Buffer 默认容量。
pub const DEFAULT_BACKLOG_CAPACITY: usize = 200;
/// 单次推进允许执行的最大连续非停顿指令数（防损坏脚本死循环）。
pub const MAX_OPS_PER_ADVANCE: usize = 8192;

/// 脏位掩码常量（供 Godot 表现层按需增量刷新，杜绝每帧全量重绘）。
pub mod dirty_flags {
    pub const STAGE: u32 = 1 << 0;
    pub const DIALOGUE: u32 = 1 << 1;
    pub const CHOICES: u32 = 1 << 2;
    pub const AUDIO: u32 = 1 << 3;
    pub const UI_FRAME: u32 = 1 << 4;
    pub const MOVIE: u32 = 1 << 5;
    pub const FES_EVENT: u32 = 1 << 6;
    pub const AUTO_SAVE: u32 = 1 << 7;
    pub const ENDED: u32 = 1 << 8;
}

/// VM 运行会话模式（区分主线剧情、Extra `#900/#540` 回想沙箱与第三部戴夫冲冲频道沙箱）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionMode {
    /// 正常主线游玩会话（允许 Save/Load/Q.Save/Auto-Save）。
    Normal,
    /// Extra 场景回想沙箱会话（注入沙箱 `#900`/`#540`，强制硬锁全部存盘，退出原子清理）。
    Recollection { kaisou_id: i32 },
    /// 第三部戴夫冲冲频道沙箱（播放 31 篇前戏 `$999` 与 8 篇特辑期间锁死主线存读档与自动存档，退出原子清零 `#540`/`#999` 与舞台）。
    DaveSandbox,
}

/// Eyecatch 过场演出样式枚举（按作品解耦 576p `eyecatch.hg3` 与 720p `sys_eyecatch.hg3`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EyecatchStyle {
    /// 第一/二部 576p 过场样式（`eyecatch.hg3`，含 `se906`）。
    #[default]
    Grisaia12,
    /// 第三部 720p 过场样式（`sys_eyecatch.hg3`，无 `se906`，兼容 `$154<0` 切换 `img_bgi[1]` ID `0/1` 及 `$154>=1000` 年份公式）。
    Grisaia3,
}

impl EyecatchStyle {
    /// 转为稳定小写字符串标识供 Godot 表现层分发。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Grisaia12 => "grisaia12",
            Self::Grisaia3 => "grisaia3",
        }
    }
}

/// 强类型 Eyecatch 过场演出语义指令（对应 `fesjs eyecatch02` / `eyecatch` / `eyecatch_no_se`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EyecatchDelta {
    /// 过场渲染样式枚举（`Grisaia12` vs `Grisaia3`）。
    #[serde(default)]
    pub style: EyecatchStyle,
    /// 过场变体：`"eyecatch02"` / `"eyecatch"` / `"eyecatch_no_se"`。
    pub kind: String,
    /// `$str50` 背景资产名（如 `"BG13"`）。
    pub bg_name: String,
    /// `#150` 分钟（`>=60` 显示连字符占位）。
    pub minute: i32,
    /// `#151` 小时。
    pub hour: i32,
    /// `#152` 日。
    pub day: i32,
    /// `#153` 月。
    pub month: i32,
    /// `#154` 原始年份值（G3 可能 `<0` 表示切 `img_bgi[1]=0`，或 `>=1000` 表示四位年份公式）。
    pub year: i32,
    /// G3 `sys_eyecatch.hg3` `img_bgi[1]` 覆盖图 ID（`$154 < 0` 时为 `0`，否则为 `1`）。
    #[serde(default)]
    pub bg_overlay_id: i32,
    /// 规范化非负显示年份（`year.abs()`，支持 `$154 >= 1000` 公式）。
    #[serde(default)]
    pub year_display: i32,
    /// `#155` 地点编号（对应 `eyecatch.hg3` / `sys_eyecatch.hg3` `1000 + place_id`）。
    pub place_id: i32,
    /// `eyecatch` / `eyecatch_no_se` 随机卡片索引（`0..=5`）。
    pub card_index: i32,
    /// 可选转场音效名（G1/G2 `eyecatch` 为 `Some("se906")`，G3 与其余变体为 `None`）。
    pub se_name: Option<String>,
}

/// VM 当前挂起/运行状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VmRunState {
    /// 尚未启动脚本。
    Idle,
    /// 等待玩家点击继续（对白展示中，或 `wait key`）。
    WaitingClick,
    /// 等待玩家从 `fselect` 列表中做出选择。
    WaitingChoice {
        /// 递增序列号（防跨帧双击误提交）。
        choice_seq: u64,
        /// 可选关联 `.fes` 界面名（如 `dave_select` / `select`）。
        fes_name: Option<String>,
        options: Vec<ChoiceOption>,
    },
    /// 等待定时动画/转场结束（`wait <frames>`）。
    WaitingTimer {
        remaining_ms: u32,
        skippable: bool,
    },
    /// 等待全屏影片播放完成（`movie <name> <skip> <vol>`）。
    WaitingMovie {
        name: String,
        skippable: bool,
        volume: u32,
    },
    /// 等待过场时间/地点 Eyecatch 演完（`fesjs eyecatch02` / `eyecatch` / `eyecatch_no_se`）。
    WaitingEyecatch(EyecatchDelta),
    /// 等待其他轻量 `.fes` 演完。
    WaitingFes { name: String },
    /// 剧情结束或执行 `title`，返回标题画面。
    EndedToTitle,
    /// 回想沙箱自然播完（命中 `end_of_kaisou` 或脚本结尾），原子清理后返回 Extra 回想列表。
    EndedRecollection,
    /// 第三部戴夫频道命中 `Go_DaveSelect`（`#540=301` + `title`），原子清理 `#540` 与舞台后直跳 720p 戴夫 8 选篇页。
    EndedToDaveSelect,
}

/// 履历单条记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BacklogEntry {
    pub script_name: String,
    pub entry_index: usize,
    pub speaker: String,
    pub plain_text: String,
    pub voice_name: Option<String>,
    pub voice_channel: i32,
}

/// 轻量确定性回退快照（存入 Ring Buffer，不含大像素缓冲）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RollbackSnapshot {
    pub script_name: String,
    pub pc: usize,
    pub call_stack: Vec<CallFrame>,
    pub local_vars: BTreeMap<usize, i32>,
    pub str_vars: BTreeMap<usize, String>,
    pub chapter_title: String,
    pub stage: StageSnapshot,
    pub audio: AudioStageState,
    pub novel_mode: bool,
    pub nvl_accumulated_raw: Vec<String>,
    pub nvl_clear_on_next_advance: bool,
    pub speaker: String,
    pub dialogue_raw: String,
    pub dialogue_entry_index: usize,
    pub pending_choices: Vec<ChoiceOption>,
    pub pending_choice_fes: Option<String>,
    pub frame_visible: bool,
    pub mesdraw_enabled: bool,
    pub silent_auto_active: bool,
    pub active_view: String,
}

/// 单次 `tick` / `advance` / `choose` / `step_back` 产出的批处理增量 Delta。
#[derive(Debug, Clone, Default)]
pub struct VmTickDelta {
    /// 脏位掩码（`dirty_flags::*` 按位或）。
    pub dirty_mask: u32,
    /// 当前 VM 运行状态。
    pub state: Option<VmRunState>,
    /// 本次提交的舞台变更 Diff。
    pub stage_delta: StageCommitDelta,
    /// 本次产出的音频指令队列。
    pub audio_deltas: Vec<AudioDelta>,
    /// 当前说话人名（已展开 `$strN` 并 `.trim()`）。
    pub speaker: String,
    /// 当前富文本 IR（普通模式为当前句，NVL 模式为当前页已累积全部段落）。
    pub richtext: RichText,
    /// 当前是否处于全屏小说模式。
    pub novel_mode: bool,
    /// 当前窗口视图模式（`"meswnd"` / `"meswnd02"` / `"meswnd_h"` / `"novel"`，供 HUD 隐藏 `click.hg3` 等）。
    pub window_mode: String,
    /// 对话框是否可见。
    pub frame_visible: bool,
    /// 当前句子是否已读（查询 `GlobalState`）。
    pub is_current_read: bool,
    /// 是否触发了分支挂起自动存档请求。
    pub auto_save_requested: bool,
    /// 可选的 `.fes` 事件名（如 `"eyecatch02"`）。
    pub fes_event: Option<String>,
    /// 强类型 Eyecatch 过场演出语义数据（非 Skip 模式触发时非空）。
    pub eyecatch: Option<EyecatchDelta>,
    /// 本次执行到的未知非笔误核心指令计数与样本（便于回归断言）。
    pub unknown_commands_seen: Vec<String>,
}

/// 纯 Rust 确定性 CatScene 虚拟机。
pub struct CatSceneVm {
    profile: GameProfile,
    vfs: Arc<Cs2Vfs>,
    text_fix: Option<Arc<TextFixOverlay>>,
    script_cache: HashMap<String, Arc<CatScene>>,
    ats_cache: HashMap<String, BTreeMap<u32, (i32, i32)>>,
    voice_router: VoiceChannelRouter,
    cg_list: Option<CgList>,
    cg_variant_to_group: HashMap<String, String>,

    /// 当前脚本与指令指针。
    current_script: Option<Arc<CatScene>>,
    pc: usize,
    call_stack: Vec<CallFrame>,
    /// 局部变量（严格不包含 `global_var_ranges` 区间）。
    local_vars: BTreeMap<usize, i32>,
    /// 字符串寄存器（`str <idx> <val>`）。
    str_vars: BTreeMap<usize, String>,
    /// 当前 UTF-8 章节标题。
    chapter_title: String,

    /// 双缓冲舞台。
    stage: DoubleBufferedStage,
    /// 音频状态。
    audio: AudioStageState,
    /// 当前语音（待绑定到下一句对白）。
    pending_voice_for_line: Option<(String, i32)>,
    /// 对白/NVL/UI 状态。
    novel_mode: bool,
    nvl_accumulated_raw: Vec<String>,
    nvl_clear_on_next_advance: bool,
    current_speaker: String,
    current_dialogue_raw: String,
    current_dialogue_entry_index: usize,
    frame_visible: bool,
    mesdraw_enabled: bool,
    silent_auto_active: bool,
    active_view: String,
    keyskip_enabled: bool,
    auto_mode: bool,
    skip_mode: bool,

    /// 状态机与序号。
    run_state: VmRunState,
    session_mode: SessionMode,
    /// 回想沙箱全局号段变量阴影表（进入回想时克隆并注入 `#900`，期间所有 `#512..=1023` 读写均隔离于此，绝不污染 `global_state`）。
    recollection_global_vars: BTreeMap<usize, i32>,
    choice_seq_counter: u64,
    rng: DeterministicRng,

    /// 80 步回退快照环与 200 条履历环。
    rollback_ring: VecDeque<RollbackSnapshot>,
    rollback_capacity: usize,
    backlog: VecDeque<BacklogEntry>,
    backlog_capacity: usize,

    /// 跨周目全局状态（物理隔离，引用/持有均可同步）。
    pub global_state: GlobalState,

    /// 运行期统计：未识别指令收集（用于全量脚本冒烟 0 未知核心指令审计）。
    pub unknown_command_log: HashSet<String>,
}

impl CatSceneVm {
    /// 使用只读 VFS、作品 Profile、可选外置 `text_fix.json` 与独立 `GlobalState` 初始化 VM。
    pub fn new(
        profile: GameProfile,
        vfs: Arc<Cs2Vfs>,
        text_fix: Option<Arc<TextFixOverlay>>,
        global_state: GlobalState,
    ) -> Self {
        // 按 Profile 隔离加载 nametable.csv 构建角色语音路由器（防止跨作品前缀污染与 `oth` 污染）
        let voice_router = vfs
            .read_resolved("config/nametable.csv")
            .map(|r| {
                let entries = parse_nametable_csv(&r.bytes, r.encoding, vfs.uif_table());
                VoiceChannelRouter::from_profile_and_nametable(&profile, &entries)
            })
            .unwrap_or_else(|_| VoiceChannelRouter::for_profile(&profile));

        // 加载 vram.xml 并执行 Profile 720p 坐标系动态校准
        let vram_cfg = vfs
            .read_resolved("config/vram.xml")
            .map(|r| parse_vram_xml(&r.bytes, r.encoding, vfs.uif_table()))
            .ok();

        // 加载 cglist.dat 建立变体名 -> 组名索引（用于自动 CG 解锁与 Extra CG 鉴赏）
        let mut cg_variant_to_group = HashMap::new();
        let mut cg_list = None;
        if let Ok(raw_cg) = vfs.read_bytes("config/cglist.dat") {
            if let Ok(parsed) = parse_cglist_dat(&raw_cg) {
                populate_cg_index(&parsed, &mut cg_variant_to_group);
                cg_list = Some(parsed);
            }
        }

        let mut global_state = global_state;
        global_state.sync_char_volumes_to_global_vars(&profile);

        let stage = DoubleBufferedStage::new(vram_cfg.as_ref(), &profile);

        Self {
            profile,
            vfs,
            text_fix,
            script_cache: HashMap::new(),
            ats_cache: HashMap::new(),
            voice_router,
            cg_list,
            cg_variant_to_group,
            current_script: None,
            pc: 0,
            call_stack: Vec::new(),
            local_vars: BTreeMap::new(),
            str_vars: BTreeMap::new(),
            chapter_title: String::new(),
            stage,
            audio: AudioStageState::default(),
            pending_voice_for_line: None,
            novel_mode: false,
            nvl_accumulated_raw: Vec::new(),
            nvl_clear_on_next_advance: false,
            current_speaker: String::new(),
            current_dialogue_raw: String::new(),
            current_dialogue_entry_index: 0,
            frame_visible: true,
            mesdraw_enabled: true,
            silent_auto_active: false,
            active_view: "meswnd".to_string(),
            keyskip_enabled: true,
            auto_mode: false,
            skip_mode: false,
            run_state: VmRunState::Idle,
            session_mode: SessionMode::Normal,
            recollection_global_vars: BTreeMap::new(),
            choice_seq_counter: 0,
            rng: DeterministicRng::new(0xC520_2026_0001),
            rollback_ring: VecDeque::with_capacity(DEFAULT_ROLLBACK_CAPACITY),
            rollback_capacity: DEFAULT_ROLLBACK_CAPACITY,
            backlog: VecDeque::with_capacity(DEFAULT_BACKLOG_CAPACITY),
            backlog_capacity: DEFAULT_BACKLOG_CAPACITY,
            global_state,
            unknown_command_log: HashSet::new(),
        }
    }

    /// 返回当前作品 Profile。
    pub fn profile(&self) -> GameProfile {
        self.profile
    }

    /// 返回底层 VFS 共享引用。
    pub fn vfs(&self) -> &Arc<Cs2Vfs> {
        &self.vfs
    }

    /// 替换运行期 `text_fix.json` 覆写索引（用于内嵌 JSON 直传回退）。
    pub fn set_text_fix(&mut self, text_fix: Option<Arc<TextFixOverlay>>) {
        self.text_fix = text_fix;
    }

    /// 返回当前已挂载 `text_fix.json` 条目数。
    pub fn text_fix_entries_count(&self) -> usize {
        self.text_fix.as_ref().map(|t| t.total_entries()).unwrap_or(0)
    }

    /// 返回已解析的 `cglist.dat`（供 Extra CG 鉴赏 165 组 / 568 差分直接读取）。
    pub fn cg_list(&self) -> Option<&CgList> {
        self.cg_list.as_ref()
    }

    /// 返回当前角色语音路由器只读引用。
    pub fn voice_router(&self) -> &VoiceChannelRouter {
        &self.voice_router
    }

    /// 返回当前 `view` 视图原始名（如 `"meswnd"` / `"meswnd02"` / `"meswnd_h"` / `"novel"`）。
    pub fn active_view(&self) -> &str {
        &self.active_view
    }

    /// 返回规范化当前窗口模式（全屏小说模式优先返回 `"novel"`，否则返回小写 `active_view`）。
    pub fn window_mode(&self) -> String {
        if self.novel_mode {
            "novel".to_string()
        } else if self.active_view.trim().is_empty() {
            "meswnd".to_string()
        } else {
            self.active_view.trim().to_ascii_lowercase()
        }
    }

    /// 判断当前是否处于 `meswnd02` 窗口模式（第二部该模式下须隐藏 `click.hg3` 翻页等待动画）。
    #[inline]
    pub fn is_meswnd02(&self) -> bool {
        !self.novel_mode && self.active_view.eq_ignore_ascii_case("meswnd02")
    }

    /// 判断当前是否处于第三部 H 场景专属对话框模式（`view 1 meswnd_h` -> `sys_hmwnd.hg3`）。
    #[inline]
    pub fn is_hmwnd(&self) -> bool {
        !self.novel_mode && self.active_view.eq_ignore_ascii_case("meswnd_h")
    }

    /// 读取持久全局整型变量（未设置返回 `0`，供 UI 读取 `$1001`、`$710..718`、`$716`、`$525` 等）。
    pub fn get_global_var(&self, var_index: usize) -> i32 {
        self.global_state
            .global_vars
            .get(&var_index)
            .copied()
            .unwrap_or(0)
    }

    /// 安全写入持久全局整型变量（仅允许写入 `profile.global_var_ranges` 号段，如 `512..=1023`）。
    pub fn set_global_var(&mut self, var_index: usize, value: i32) -> bool {
        if !self.profile.is_global_var(var_index) {
            return false;
        }
        self.global_state.global_vars.insert(var_index, value);
        true
    }

    /// 返回当前会话模式（主线 vs `#900` 回想沙箱 vs 第三部戴夫频道沙箱）。
    pub fn session_mode(&self) -> SessionMode {
        self.session_mode
    }

    /// 判断当前是否处于 Extra `#900` 回想沙箱模式。
    #[inline]
    pub fn is_recollection_mode(&self) -> bool {
        matches!(self.session_mode, SessionMode::Recollection { .. })
    }

    /// 判断当前是否处于第三部戴夫冲冲频道沙箱模式。
    #[inline]
    pub fn is_dave_sandbox_mode(&self) -> bool {
        matches!(self.session_mode, SessionMode::DaveSandbox)
    }

    /// 判断当前会话是否禁止主线存读档与自动存档（Extra 回想沙箱与第三部戴夫频道沙箱均硬锁）。
    #[inline]
    pub fn is_save_blocked(&self) -> bool {
        matches!(
            self.session_mode,
            SessionMode::Recollection { .. } | SessionMode::DaveSandbox
        )
    }

    #[inline]
    fn ended_state(&self) -> VmRunState {
        match self.session_mode {
            SessionMode::Recollection { .. } => VmRunState::EndedRecollection,
            SessionMode::DaveSandbox => VmRunState::EndedToDaveSelect,
            SessionMode::Normal => VmRunState::EndedToTitle,
        }
    }

    /// 返回当前 VM 运行状态。
    pub fn run_state(&self) -> &VmRunState {
        &self.run_state
    }

    /// 返回当前双缓冲舞台只读引用。
    pub fn stage(&self) -> &DoubleBufferedStage {
        &self.stage
    }

    /// 返回当前脚本名与 PC。
    pub fn current_location(&self) -> (String, usize) {
        let name = self
            .current_script
            .as_ref()
            .map(|s| s.script_name.clone())
            .unwrap_or_default();
        (name, self.pc)
    }

    /// 返回当前调用栈深度。
    pub fn call_stack_depth(&self) -> usize {
        self.call_stack.len()
    }

    /// 返回当前回退快照栈长度。
    pub fn rollback_len(&self) -> usize {
        self.rollback_ring.len()
    }

    /// 返回当前履历条数与分页切片（`offset` 从最新倒序计）。
    pub fn backlog_len(&self) -> usize {
        self.backlog.len()
    }

    /// 按页拉取履历条目（从最新向更早分页，避免一次性回传全部历史）。
    pub fn get_backlog_page(&self, offset: usize, limit: usize) -> Vec<BacklogEntry> {
        self.backlog
            .iter()
            .rev()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect()
    }

    /// 返回当前章节 UTF-8 标题。
    pub fn chapter_title(&self) -> &str {
        &self.chapter_title
    }

    /// 返回当前音频状态快照。
    pub fn audio_state(&self) -> &AudioStageState {
        &self.audio
    }

    /// 设置快进开关（Skip 模式启用时：拦截 `pcm` 语音解码、强制 Instant Commit、`wait` 瞬过）。
    pub fn set_skip_mode(&mut self, enabled: bool) {
        self.skip_mode = enabled;
    }

    /// 查询快进模式。
    pub fn is_skip_mode(&self) -> bool {
        self.skip_mode
    }

    /// 设置自动播放模式。
    pub fn set_auto_mode(&mut self, enabled: bool) {
        self.auto_mode = enabled;
    }

    /// 查询自动播放模式。
    pub fn is_auto_mode(&self) -> bool {
        self.auto_mode
    }

    /// 查询当前是否处于全屏 NVL 模式。
    pub fn is_novel_mode(&self) -> bool {
        self.novel_mode
    }

    /// `> Next` 跳至下一分支选项（临时启用 Instant Commit 快进推进直至命中 `WaitingChoice` / `WaitingMovie` / `EndedToTitle`）。
    pub fn jump_to_next_choice(&mut self) -> Result<VmTickDelta> {
        if matches!(
            self.run_state,
            VmRunState::WaitingChoice { .. }
                | VmRunState::EndedToTitle
                | VmRunState::EndedRecollection
                | VmRunState::EndedToDaveSelect
                | VmRunState::Idle
        ) {
            return Ok(self.make_empty_delta());
        }
        let old_committed = self.stage.committed.clone();
        let prev_skip = self.skip_mode;
        self.skip_mode = true;
        self.auto_mode = false;

        let mut last_delta = self.make_empty_delta();
        let mut steps = 0usize;
        const MAX_JUMP_STEPS: usize = 6000;
        while steps < MAX_JUMP_STEPS {
            steps += 1;
            let d = match self.run_state {
                VmRunState::WaitingChoice { .. }
                | VmRunState::WaitingMovie { .. }
                | VmRunState::EndedToTitle
                | VmRunState::EndedRecollection
                | VmRunState::EndedToDaveSelect
                | VmRunState::Idle => break,
                _ => self.advance_user_click()?,
            };
            last_delta = d;
            if matches!(
                self.run_state,
                VmRunState::WaitingChoice { .. }
                    | VmRunState::WaitingMovie { .. }
                    | VmRunState::EndedToTitle
                    | VmRunState::EndedRecollection
                    | VmRunState::EndedToDaveSelect
                    | VmRunState::Idle
            ) {
                break;
            }
        }
        self.skip_mode = prev_skip;

        // 计算跨场景跳转后的净舞台 Instant Diff，确保表现层精准同步当前全部活跃图层且无旧图残留
        let net_stage = self.stage.diff_since_committed(&old_committed);
        if net_stage.changed {
            last_delta.stage_delta = net_stage;
            last_delta.dirty_mask |= dirty_flags::STAGE;
        }
        // 同步重建最新音频状态（确保跨场景跳转后 BGM 正确切换）
        let mut audio_sync = vec![AudioDelta::StopVoice];
        if let Some(ref bgm) = self.audio.bgm_name {
            audio_sync.push(AudioDelta::PlayBgm {
                name: bgm.clone(),
                volume: self.audio.bgm_volume,
                fade_ms: 0,
                loop_all: true,
            });
        } else {
            audio_sync.push(AudioDelta::StopBgm { fade_ms: 0 });
        }
        last_delta.audio_deltas = audio_sync;
        last_delta.dirty_mask |= dirty_flags::AUDIO | dirty_flags::DIALOGUE | dirty_flags::UI_FRAME;
        Ok(last_delta)
    }

    /// 按 Profile 的 `global_var_ranges` 透明读取 `#var`（回想与戴夫沙箱下全局号段由独立阴影表接管，绝不污染主线全局状态）。
    pub fn get_var(&self, idx: usize) -> i32 {
        if self.profile.is_global_var(idx) {
            if self.is_save_blocked() {
                self.recollection_global_vars.get(&idx).copied().unwrap_or(0)
            } else {
                self.global_state.global_vars.get(&idx).copied().unwrap_or(0)
            }
        } else {
            self.local_vars.get(&idx).copied().unwrap_or(0)
        }
    }

    /// 按 Profile 的 `global_var_ranges` 透明写入 `#var`：
    /// - 回想沙箱：全部写入阴影表，绝不污染 `global_state`；
    /// - 戴夫沙箱：隔离写入阴影表，仅放行戴夫进度变量 `#721`（8 篇已读位掩码）与 `#722`（31 篇前戏进度）同步回 `global_state`。
    pub fn set_var(&mut self, idx: usize, value: i32) {
        if self.profile.is_global_var(idx) {
            match self.session_mode {
                SessionMode::Recollection { .. } => {
                    self.recollection_global_vars.insert(idx, value);
                }
                SessionMode::DaveSandbox => {
                    self.recollection_global_vars.insert(idx, value);
                    if idx == 721 || idx == 722 {
                        self.global_state.global_vars.insert(idx, value);
                    }
                }
                SessionMode::Normal => {
                    self.global_state.global_vars.insert(idx, value);
                }
            }
        } else {
            self.local_vars.insert(idx, value);
        }
    }

    /// 读取字符串寄存器 `$strN`。
    pub fn get_str(&self, idx: usize) -> &str {
        self.str_vars.get(&idx).map(String::as_str).unwrap_or("")
    }

    /// 写入字符串寄存器 `$strN`。
    pub fn set_str(&mut self, idx: usize, val: String) {
        self.str_vars.insert(idx, val);
    }

    /// 从默认入口脚本开启新局（重置单局状态，**严禁清空** `GlobalState`！）。
    pub fn start_new_game(&mut self) -> Result<VmTickDelta> {
        let entry = self.profile.default_start_script.to_string();
        self.start_script(&entry)
    }

    /// 从指定脚本启动新局（恢复 `SessionMode::Normal`，保留 `GlobalState`）。
    pub fn start_script(&mut self, script_name: &str) -> Result<VmTickDelta> {
        self.session_mode = SessionMode::Normal;
        self.recollection_global_vars.clear();
        self.reset_ephemeral_session_state();
        self.load_script_into_current(script_name, 0)?;
        self.run_until_yield()
    }

    /// 进入 Extra `#900` / `#540` 场景回想沙箱模式（阴影隔离全部全局号段、已读与 CG/BGM/影片解锁，绝不污染 `global_state`）。
    pub fn start_recollection(&mut self, script_name: &str, kaisou_id: i32) -> Result<VmTickDelta> {
        let kid = if kaisou_id <= 0 { 1 } else { kaisou_id };
        self.session_mode = SessionMode::Recollection { kaisou_id: kid };
        self.recollection_global_vars = self.global_state.global_vars.clone();
        self.recollection_global_vars.insert(900, kid);
        // 第二/三部回想脚本（如 `yuj_h01`/`sac_001h`/`dav_001`/`BLAOP1`）使用 `#540` 判定 `end_of_kaisou 1`
        if matches!(self.profile.game_id, GameId::Grisaia2 | GameId::Grisaia3) {
            self.recollection_global_vars.insert(540, kaisou_id);
        }
        self.reset_ephemeral_session_state();
        self.load_script_into_current(script_name, 0)?;
        self.run_until_yield()
    }

    /// 原子清理回想沙箱并恢复空闲常态（重置回想 VM、清空沙箱阴影表、清空舞台与音频状态）。
    pub fn exit_recollection(&mut self) {
        self.session_mode = SessionMode::Normal;
        self.recollection_global_vars.clear();
        self.reset_ephemeral_session_state();
        self.current_script = None;
        self.pc = 0;
    }

    /// 进入第三部戴夫冲冲频道沙箱（复用回想沙箱隔离架构，锁死主线存读档与自动存档）。
    ///
    /// - `script_name`: `"dav_op"` / `"dav_loop"` / `"dav_001"`..`"dav_008"` / `"davadv_001"`..`"davadv_031"`；
    /// - `prologue_enabled`: 若指定 `Some(flag)` 则设置沙箱 `#999`（`true -> 1`, `false -> 0`），否则继承当前 `global_state` 中的 `#999`。
    pub fn start_dave_sandbox(
        &mut self,
        script_name: &str,
        prologue_enabled: Option<bool>,
    ) -> Result<VmTickDelta> {
        self.session_mode = SessionMode::DaveSandbox;
        self.recollection_global_vars = self.global_state.global_vars.clone();
        self.recollection_global_vars.insert(540, -1);
        self.recollection_global_vars.insert(900, 0);
        if let Some(enabled) = prologue_enabled {
            let v = if enabled { 1 } else { 0 };
            self.recollection_global_vars.insert(999, v);
        }
        self.reset_ephemeral_session_state();
        self.load_script_into_current(script_name, 0)?;
        self.run_until_yield()
    }

    /// 原子退出第三部戴夫频道沙箱：清零 `#540` 与 `#999`、清空沙箱阴影表、清空舞台（含视频槽）与音频状态，防串档或误回标题。
    pub fn exit_dave_sandbox(&mut self) {
        self.session_mode = SessionMode::Normal;
        self.recollection_global_vars.clear();
        self.global_state.global_vars.insert(540, 0);
        self.global_state.global_vars.insert(999, 0);
        self.reset_ephemeral_session_state();
        self.current_script = None;
        self.pc = 0;
    }

    fn reset_ephemeral_session_state(&mut self) {
        self.local_vars.clear();
        self.str_vars.clear();
        self.call_stack.clear();
        self.chapter_title.clear();
        self.stage.committed.clear();
        self.stage.staging.clear();
        self.stage.pending_wipe = None;
        self.stage.pending_motions.clear();
        self.stage.anim_clock_ms = 0;
        self.audio = AudioStageState::default();
        self.pending_voice_for_line = None;
        self.novel_mode = false;
        self.nvl_accumulated_raw.clear();
        self.nvl_clear_on_next_advance = false;
        self.current_speaker.clear();
        self.current_dialogue_raw.clear();
        self.current_dialogue_entry_index = 0;
        self.frame_visible = true;
        self.mesdraw_enabled = true;
        self.silent_auto_active = false;
        self.active_view = "meswnd".to_string();
        self.auto_mode = false;
        self.skip_mode = false;
        self.rollback_ring.clear();
        self.backlog.clear();
        self.run_state = VmRunState::Idle;
    }

    /// 以 `dt_ms` 推进定时等待或自动状态，返回本帧增量 Delta。
    pub fn tick(&mut self, dt_ms: u32) -> Result<VmTickDelta> {
        match self.run_state.clone() {
            VmRunState::WaitingTimer {
                remaining_ms,
                skippable,
            } => {
                if self.skip_mode && skippable || dt_ms >= remaining_ms {
                    self.run_state = VmRunState::Idle;
                    self.run_until_yield()
                } else {
                    self.run_state = VmRunState::WaitingTimer {
                        remaining_ms: remaining_ms - dt_ms,
                        skippable,
                    };
                    Ok(self.make_empty_delta())
                }
            }
            VmRunState::WaitingEyecatch(_) => {
                // Skip 模式下 0 耗时直过；正常播放由表现层播完/单击调用 notify_eyecatch_finished() 推进
                if self.skip_mode {
                    self.run_state = VmRunState::Idle;
                    self.run_until_yield()
                } else {
                    Ok(self.make_empty_delta())
                }
            }
            VmRunState::WaitingFes { .. } => {
                if self.skip_mode || dt_ms > 0 {
                    self.run_state = VmRunState::Idle;
                    self.run_until_yield()
                } else {
                    Ok(self.make_empty_delta())
                }
            }
            VmRunState::WaitingClick if self.skip_mode => {
                // Skip 模式下若允许跳过当前句（已读或强制全快进），自动推进
                let can_skip = !self.global_state.prefs.skip_read_only
                    || self.is_current_dialogue_read();
                if can_skip {
                    self.advance_user_click()
                } else {
                    self.skip_mode = false;
                    Ok(self.make_empty_delta())
                }
            }
            _ => Ok(self.make_empty_delta()),
        }
    }

    /// 玩家点击推进（在 `WaitingClick` / `WaitingTimer` / `WaitingMovie` / `WaitingFes` 下生效）。
    pub fn advance_user_click(&mut self) -> Result<VmTickDelta> {
        let mut pre_audio = Vec::new();
        match &self.run_state {
            VmRunState::WaitingClick => {
                if self.global_state.prefs.cut_voice_on_advance {
                    pre_audio.push(AudioDelta::StopVoice);
                }
                // 仅在玩家确认推进到下一句时才清理上一句说话人，确保停顿期间存档能完整保留 speaker；
                // 若上一停顿点为 NVL `0x03` 清页停顿，在此处正式翻页清空累积文本。
                self.current_speaker.clear();
                self.current_dialogue_raw.clear();
                if self.nvl_clear_on_next_advance {
                    self.nvl_accumulated_raw.clear();
                    self.nvl_clear_on_next_advance = false;
                }
                self.run_state = VmRunState::Idle;
            }
            VmRunState::WaitingTimer { skippable, .. } => {
                if *skippable || self.skip_mode {
                    self.run_state = VmRunState::Idle;
                } else {
                    return Ok(self.make_empty_delta());
                }
            }
            VmRunState::WaitingMovie { skippable, .. } => {
                if *skippable || self.skip_mode {
                    self.run_state = VmRunState::Idle;
                } else {
                    return Ok(self.make_empty_delta());
                }
            }
            VmRunState::WaitingEyecatch(_) | VmRunState::WaitingFes { .. } => {
                self.run_state = VmRunState::Idle;
            }
            VmRunState::WaitingChoice { .. }
            | VmRunState::EndedToTitle
            | VmRunState::EndedRecollection
            | VmRunState::EndedToDaveSelect => {
                return Ok(self.make_empty_delta());
            }
            VmRunState::Idle => {}
        }

        let mut delta = self.run_until_yield()?;
        if !pre_audio.is_empty() {
            pre_audio.append(&mut delta.audio_deltas);
            delta.audio_deltas = pre_audio;
            delta.dirty_mask |= dirty_flags::AUDIO;
        }
        Ok(delta)
    }

    /// 外部影片播完通知（由 Godot VideoStreamPlayer 播放结束回调触发）。
    pub fn notify_movie_finished(&mut self) -> Result<VmTickDelta> {
        if matches!(self.run_state, VmRunState::WaitingMovie { .. }) {
            self.run_state = VmRunState::Idle;
            self.run_until_yield()
        } else {
            Ok(self.make_empty_delta())
        }
    }

    /// 外部 Eyecatch 演完或被单击跳过后的推进通知（严禁在期间压入 Prev 快照）。
    /// 对 `eyecatch02` / `eyecatch_no_se` 退场时自动清理舞台残留图层，杜绝离场闪回旧场景背景。
    pub fn notify_eyecatch_finished(&mut self) -> Result<VmTickDelta> {
        let should_clear_stage = match &self.run_state {
            VmRunState::WaitingEyecatch(spec) => {
                matches!(spec.kind.as_str(), "eyecatch02" | "eyecatch_no_se")
            }
            _ => return Ok(self.make_empty_delta()),
        };
        let pre_clear_removed: Vec<LayerKey> = if should_clear_stage {
            let removed: Vec<LayerKey> = self.stage.committed.keys().copied().collect();
            self.stage.staging.clear();
            self.stage.committed.clear();
            self.stage.pending_wipe = None;
            self.stage.pending_motions.clear();
            removed
        } else {
            Vec::new()
        };
        self.run_state = VmRunState::Idle;
        let mut delta = self.run_until_yield()?;
        if !pre_clear_removed.is_empty() {
            let upserted_keys: HashSet<LayerKey> =
                delta.stage_delta.upserted.iter().map(|(k, _)| *k).collect();
            for rk in pre_clear_removed {
                if !upserted_keys.contains(&rk) && !delta.stage_delta.removed.contains(&rk) {
                    delta.stage_delta.removed.push(rk);
                    delta.stage_delta.changed = true;
                    delta.dirty_mask |= dirty_flags::STAGE;
                }
            }
        }
        Ok(delta)
    }

    /// 检查已提交舞台当前是否存在活跃持续循环动画（`mcmove`/`mcarc`/`mcscalecos` 等）。
    pub fn has_active_stage_anims(&self) -> bool {
        self.stage.has_active_continuous_anims()
    }

    /// 按 `dt_ms` 推进舞台持续循环动效与 `pl` 父子 2D 仿射变换，返回轻量平铺增量 Diff。
    pub fn tick_stage_continuous(&mut self, dt_ms: u32) -> StageCommitDelta {
        self.stage.tick_continuous(dt_ms)
    }

    /// 提交分支选择（校验 `choice_seq` 与索引范围，防重复提交）。
    pub fn submit_choice(&mut self, choice_seq: u64, option_index: usize) -> Result<VmTickDelta> {
        let target = match &self.run_state {
            VmRunState::WaitingChoice {
                choice_seq: cur_seq,
                options,
                ..
            } => {
                if *cur_seq != choice_seq {
                    return Err(Cs2Error::InvalidFormat(format!(
                        "choice_seq 不匹配: 期望 {cur_seq}, 收到 {choice_seq}"
                    )));
                }
                let opt = options.get(option_index).ok_or_else(|| {
                    Cs2Error::InvalidFormat(format!(
                        "选项索引越界: index={option_index}, len={}",
                        options.len()
                    ))
                })?;
                opt.target_script.clone()
            }
            other => {
                return Err(Cs2Error::InvalidFormat(format!(
                    "当前状态 {other:?} 不处于分支选择挂起态"
                )));
            }
        };

        self.current_speaker.clear();
        self.current_dialogue_raw.clear();
        if self.nvl_clear_on_next_advance {
            self.nvl_accumulated_raw.clear();
            self.nvl_clear_on_next_advance = false;
        }
        self.run_state = VmRunState::Idle;
        self.load_script_into_current(&target, 0)?;
        self.run_until_yield()
    }

    /// `< Prev` 确定性回退一步（从快照环弹出上一停顿点，以 Instant Commit 0 耗时恢复）。
    pub fn step_back(&mut self) -> Result<Option<VmTickDelta>> {
        // 环顶通常是当前停顿点自身，先弹出当前再取上一条；若仅剩 1 条则返回 None
        if self.rollback_ring.len() < 2 {
            return Ok(None);
        }
        let _current = self.rollback_ring.pop_back();
        let Some(prev) = self.rollback_ring.back().cloned() else {
            return Ok(None);
        };
        let delta = self.restore_from_rollback(prev)?;
        Ok(Some(delta))
    }

    /// 导出当前单局完整存档数据（严格剔除 `global_var_ranges` 全局变量）。
    pub fn export_save_data(&self, slot_key: impl Into<String>) -> SaveSlotData {
        let (script_name, pc) = self.current_location();
        let (pending_choices, pending_choice_fes) = match &self.run_state {
            VmRunState::WaitingChoice {
                options, fes_name, ..
            } => (options.clone(), fes_name.clone()),
            _ => (Vec::new(), None),
        };
        // 防御性过滤：确保绝无任何全局号段变量混入单局存档
        let local_vars: BTreeMap<usize, i32> = self
            .local_vars
            .iter()
            .filter(|(&k, _)| !self.profile.is_global_var(k))
            .map(|(&k, &v)| (k, v))
            .collect();

        let rich = self.build_current_richtext();
        let preview_text: String = rich
            .plain_text
            .replace('\n', " ")
            .chars()
            .take(64)
            .collect();

        SaveSlotData {
            schema_version: SAVE_SCHEMA_VERSION,
            game_id: self.profile.game_id,
            slot_key: slot_key.into(),
            saved_at_unix: now_unix_secs(),
            chapter_title: self.chapter_title.clone(),
            preview_text,
            script_name,
            pc,
            call_stack: self.call_stack.clone(),
            local_vars,
            str_vars: self.str_vars.clone(),
            stage: self.stage.snapshot(),
            audio: self.audio.clone(),
            novel_mode: self.novel_mode,
            nvl_accumulated_raw: self.nvl_accumulated_raw.clone(),
            nvl_clear_on_next_advance: self.nvl_clear_on_next_advance,
            speaker: self.current_speaker.clone(),
            dialogue_raw: self.current_dialogue_raw.clone(),
            dialogue_entry_index: self.current_dialogue_entry_index,
            pending_choices,
            pending_choice_fes,
            frame_visible: self.frame_visible,
            mesdraw_enabled: self.mesdraw_enabled,
            silent_auto_active: self.silent_auto_active,
            active_view: self.active_view.clone(),
        }
    }

    /// 从单局存档恢复全部状态（Instant Commit 0 耗时补绘舞台与音频，**严禁覆盖** `GlobalState`！）。
    pub fn load_save_data(&mut self, data: SaveSlotData) -> Result<VmTickDelta> {
        if data.game_id != self.profile.game_id {
            return Err(Cs2Error::InvalidFormat(format!(
                "存档作品不匹配: 存档={:?}, 当前={:?}",
                data.game_id, self.profile.game_id
            )));
        }
        self.session_mode = SessionMode::Normal;
        self.recollection_global_vars.clear();
        self.load_script_into_current(&data.script_name, data.pc)?;
        self.call_stack = data.call_stack;
        // 再次过滤全局号段，确保坏存档也无法污染 GlobalState
        self.local_vars = data
            .local_vars
            .into_iter()
            .filter(|(k, _)| !self.profile.is_global_var(*k))
            .collect();
        self.str_vars = data.str_vars;
        self.chapter_title = data.chapter_title;
        self.novel_mode = data.novel_mode;
        self.nvl_accumulated_raw = data.nvl_accumulated_raw;
        self.nvl_clear_on_next_advance = data.nvl_clear_on_next_advance;
        self.current_speaker = data.speaker;
        self.current_dialogue_raw = data.dialogue_raw;
        self.current_dialogue_entry_index = data.dialogue_entry_index;
        self.frame_visible = data.frame_visible;
        self.mesdraw_enabled = data.mesdraw_enabled;
        self.silent_auto_active = data.silent_auto_active;
        self.active_view = data.active_view;
        self.pending_voice_for_line = None;
        self.skip_mode = false;
        self.auto_mode = false;
        self.rollback_ring.clear();

        let mut stage_delta = self.stage.restore_instant(data.stage);
        // 读档必须下发经父子 2D 仿射与当前时钟求值后的完整有效舞台快照，
        // 杜绝读档首帧或静止 pl 绑定图层闪现未变换原始局部坐标！
        stage_delta.upserted = self.stage.effective_committed_entries();
        stage_delta.changed = !stage_delta.upserted.is_empty() || !stage_delta.removed.is_empty();
        let audio_deltas = self.restore_audio_state(data.audio);

        let mut dirty_mask = dirty_flags::STAGE
            | dirty_flags::DIALOGUE
            | dirty_flags::UI_FRAME
            | dirty_flags::AUDIO;

        if !data.pending_choices.is_empty() {
            self.choice_seq_counter += 1;
            self.run_state = VmRunState::WaitingChoice {
                choice_seq: self.choice_seq_counter,
                fes_name: data.pending_choice_fes,
                options: data.pending_choices,
            };
            dirty_mask |= dirty_flags::CHOICES;
        } else {
            self.run_state = VmRunState::WaitingClick;
        }

        // 将恢复后的当前点压入快照环底座
        self.push_rollback_snapshot();

        Ok(VmTickDelta {
            dirty_mask,
            state: Some(self.run_state.clone()),
            stage_delta,
            audio_deltas,
            speaker: self.current_speaker.clone(),
            richtext: self.build_current_richtext(),
            novel_mode: self.novel_mode,
            window_mode: self.window_mode(),
            frame_visible: self.frame_visible,
            is_current_read: self.is_current_dialogue_read(),
            auto_save_requested: false,
            fes_event: None,
            eyecatch: None,
            unknown_commands_seen: Vec::new(),
        })
    }

    /// Wait 点静态前瞻扫描：从当前 `pc` 向前只读扫描 `lookahead_entries` 条指令，
    /// 提取即将用到的图像资源规格（`bg`/`cg`/`eg`/`fg`/`fw`）供后台预取线程使用。
    pub fn peek_upcoming_image_assets(&self, lookahead_entries: usize) -> Vec<String> {
        let Some(ref script) = self.current_script else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let end = (self.pc + lookahead_entries).min(script.entries.len());
        for entry in &script.entries[self.pc..end] {
            if entry.kind != CstEntryKind::Command {
                continue;
            }
            let toks = tokenize_cs2_command(entry.text.trim());
            if toks.len() < 3 {
                continue;
            }
            let head = toks[0].to_ascii_lowercase();
            if matches!(head.as_str(), "bg" | "cg" | "eg" | "fg" | "fw") {
                if toks[1].chars().all(|c| c.is_ascii_digit()) {
                    let mut asset = toks[2].trim().to_string();
                    for cont in &toks[3..] {
                        if cont.starts_with(',') {
                            asset.push_str(cont.trim());
                        } else {
                            break;
                        }
                    }
                    if !asset.is_empty()
                        && !asset.starts_with('$')
                        && !is_layer_subcommand(&asset.to_ascii_lowercase())
                        && seen.insert(asset.to_ascii_lowercase())
                    {
                        out.push(asset);
                    }
                }
            }
        }
        out
    }

    fn restore_from_rollback(&mut self, snap: RollbackSnapshot) -> Result<VmTickDelta> {
        self.load_script_into_current(&snap.script_name, snap.pc)?;
        self.call_stack = snap.call_stack;
        self.local_vars = snap.local_vars;
        self.str_vars = snap.str_vars;
        self.chapter_title = snap.chapter_title;
        self.novel_mode = snap.novel_mode;
        self.nvl_accumulated_raw = snap.nvl_accumulated_raw;
        self.nvl_clear_on_next_advance = snap.nvl_clear_on_next_advance;
        self.current_speaker = snap.speaker;
        self.current_dialogue_raw = snap.dialogue_raw;
        self.current_dialogue_entry_index = snap.dialogue_entry_index;
        self.frame_visible = snap.frame_visible;
        self.mesdraw_enabled = snap.mesdraw_enabled;
        self.silent_auto_active = snap.silent_auto_active;
        self.active_view = snap.active_view;
        self.pending_voice_for_line = None;
        self.skip_mode = false;

        let stage_delta = self.stage.restore_instant(snap.stage);
        let audio_deltas = self.restore_audio_state(snap.audio);

        let mut dirty_mask = dirty_flags::STAGE
            | dirty_flags::DIALOGUE
            | dirty_flags::UI_FRAME
            | dirty_flags::AUDIO;

        if !snap.pending_choices.is_empty() {
            self.choice_seq_counter += 1;
            self.run_state = VmRunState::WaitingChoice {
                choice_seq: self.choice_seq_counter,
                fes_name: snap.pending_choice_fes,
                options: snap.pending_choices,
            };
            dirty_mask |= dirty_flags::CHOICES;
        } else {
            self.run_state = VmRunState::WaitingClick;
        }

        Ok(VmTickDelta {
            dirty_mask,
            state: Some(self.run_state.clone()),
            stage_delta,
            audio_deltas,
            speaker: self.current_speaker.clone(),
            richtext: self.build_current_richtext(),
            novel_mode: self.novel_mode,
            window_mode: self.window_mode(),
            frame_visible: self.frame_visible,
            is_current_read: self.is_current_dialogue_read(),
            auto_save_requested: false,
            fes_event: None,
            eyecatch: None,
            unknown_commands_seen: Vec::new(),
        })
    }

    fn restore_audio_state(&mut self, target: AudioStageState) -> Vec<AudioDelta> {
        let mut deltas = Vec::new();
        if self.audio.bgm_name != target.bgm_name {
            match &target.bgm_name {
                Some(name) => deltas.push(AudioDelta::PlayBgm {
                    name: name.clone(),
                    volume: target.bgm_volume,
                    fade_ms: 0,
                    loop_all: true,
                }),
                None => deltas.push(AudioDelta::StopBgm { fade_ms: 0 }),
            }
        }
        deltas.push(AudioDelta::StopSe {
            slot: None,
            fade_ms: 0,
        });
        for (&slot, (name, vol)) in &target.looping_se {
            deltas.push(AudioDelta::PlaySe {
                slot,
                name: name.clone(),
                looping: true,
                volume: *vol,
                fade_ms: 0,
            });
        }
        deltas.push(AudioDelta::StopVoice);
        self.audio = target;
        deltas
    }

    fn load_script_into_current(&mut self, raw_name: &str, start_pc: usize) -> Result<()> {
        let mut key = normalize_vfs_path(raw_name.trim());
        if let Some(stripped) = key.strip_prefix("scene/") {
            key = stripped.to_string();
        }
        if !key.ends_with(".cst") {
            key.push_str(".cst");
        }
        let arc = if let Some(cached) = self.script_cache.get(&key) {
            Arc::clone(cached)
        } else {
            let resolved = self
                .vfs
                .read_resolved(&format!("scene/{key}"))
                .or_else(|_| self.vfs.read_resolved(&key))?;
            let mut parsed = CatScene::parse(
                &key,
                &resolved.bytes,
                resolved.encoding,
                self.vfs.uif_table(),
                self.text_fix.as_deref(),
                ControlCodeCheckMode::Strict,
            )?;
            // 定向无损修复只读原盘单处已知残留（如第二部 `dave_select_00.cst` 场景标题）
            for entry in &mut parsed.entries {
                if entry.kind == CstEntryKind::Command {
                    if let Some(fixed) =
                        apply_builtin_script_fix(self.profile.game_id, &key, 0x30, &entry.text)
                    {
                        entry.text = fixed;
                    }
                }
            }
            let arc = Arc::new(parsed);
            self.script_cache.insert(key, Arc::clone(&arc));
            arc
        };
        self.pc = start_pc.min(arc.entries.len());
        self.current_script = Some(arc);
        Ok(())
    }

    fn run_until_yield(&mut self) -> Result<VmTickDelta> {
        let mut delta = VmTickDelta::default();
        let mut ops = 0usize;

        while ops < MAX_OPS_PER_ADVANCE {
            ops += 1;

            let Some(script) = self.current_script.clone() else {
                self.run_state = self.ended_state();
                delta.dirty_mask |= dirty_flags::ENDED;
                break;
            };

            // 当前脚本执行完毕：若调用栈非空则 `ret` 返回父脚本，否则自然收尾回标题/回想列表
            if self.pc >= script.entries.len() {
                if let Some(frame) = self.call_stack.pop() {
                    self.load_script_into_current(&frame.script_name, frame.return_pc)?;
                    continue;
                }
                self.run_state = self.ended_state();
                delta.dirty_mask |= dirty_flags::ENDED;
                break;
            }

            let entry = script.entries[self.pc].clone();
            self.pc += 1;

            match entry.kind {
                CstEntryKind::DebugFile | CstEntryKind::DebugLine => continue,
                CstEntryKind::Speaker => {
                    let expanded = expand_str_vars(&entry.text, &self.str_vars);
                    self.current_speaker = expanded.trim().to_string();
                }
                CstEntryKind::Dialogue => {
                    // 隐式提交任何尚未刷新的图层变化（不误吞无图层改动的 pending_wipe）
                    if self.stage.has_pending_layer_changes() {
                        let sd = self.stage.commit(None, self.skip_mode);
                        merge_stage_delta(&mut delta, sd);
                    }
                    self.current_dialogue_entry_index = entry.index;
                    let text_line = entry.text.clone();

                    // NVL 模式：经三部曲实盘实证，`\r` 与 `\n\r` 为回车/空行排版而非清页，
                    // 真正的清页由 `0x01 0x03` (`WaitKey` / PageClear) 或 `novel off` 触发。
                    if self.novel_mode {
                        if !text_line.is_empty() {
                            self.nvl_accumulated_raw.push(text_line.clone());
                        }
                        self.current_dialogue_raw = text_line;
                    } else {
                        self.current_dialogue_raw = text_line;
                    }

                    // 若下一条就是 0x02(PageBreak) 或 0x03(WaitKey/PageClear)，由它统一完成停顿与快照；
                    // 若是纯控制符排版行（如 NVL 居中缩进的 `\r` / `\n\r`），绝不能触发虚假停顿！
                    let next_is_break = script
                        .entries
                        .get(self.pc)
                        .map(|e| matches!(e.kind, CstEntryKind::PageBreak | CstEntryKind::WaitKey))
                        .unwrap_or(false);
                    let visible_plain_non_empty = !parse_cs2_richtext(
                        &self.current_dialogue_raw,
                        &self.str_vars,
                    )
                    .plain_text
                    .trim()
                    .is_empty();
                    if !next_is_break && visible_plain_non_empty {
                        if !self.mesdraw_enabled || self.silent_auto_active {
                            // mesdraw 0 / auto on 0 0 隐藏文本（如 Eyecatch 前的日期时间分隔条）：仅静默记入履历，绝不黑屏停顿或压入 Prev 快照
                            let rt = self.build_current_richtext();
                            if !rt.plain_text.trim().is_empty() {
                                if self.backlog.len() >= self.backlog_capacity {
                                    self.backlog.pop_front();
                                }
                                self.backlog.push_back(BacklogEntry {
                                    script_name: script.script_name.clone(),
                                    entry_index: self.current_dialogue_entry_index,
                                    speaker: self.current_speaker.clone(),
                                    plain_text: rt.plain_text,
                                    voice_name: None,
                                    voice_channel: 11,
                                });
                            }
                            self.current_dialogue_raw.clear();
                            self.current_speaker.clear();
                            continue;
                        }
                        self.finalize_dialogue_yield(&script.script_name, &mut delta);
                        break;
                    }
                }
                CstEntryKind::PageBreak | CstEntryKind::WaitKey => {
                    // mesdraw 0 / auto on 0 0 隐藏句或 Eyecatch 后空对白（覆盖全 G1 211 处 `mesdraw 1` + `""` + `auto off`）：
                    // 静默记入履历后直接继续往下执行，绝不黑屏等待点击或污染 Prev 回退栈！
                    if !self.mesdraw_enabled || self.silent_auto_active {
                        let rt = self.build_current_richtext();
                        if !rt.plain_text.trim().is_empty() {
                            if self.backlog.len() >= self.backlog_capacity {
                                self.backlog.pop_front();
                            }
                            self.backlog.push_back(BacklogEntry {
                                script_name: script.script_name.clone(),
                                entry_index: self.current_dialogue_entry_index,
                                speaker: self.current_speaker.clone(),
                                plain_text: rt.plain_text,
                                voice_name: None,
                                voice_channel: 11,
                            });
                        }
                        self.current_dialogue_raw.clear();
                        self.current_speaker.clear();
                        if self.stage.has_pending_layer_changes() {
                            let sd = self.stage.commit(None, self.skip_mode);
                            merge_stage_delta(&mut delta, sd);
                        }
                        continue;
                    }
                    if self.stage.has_pending_layer_changes() {
                        let sd = self.stage.commit(None, self.skip_mode);
                        merge_stage_delta(&mut delta, sd);
                    }
                    // 经三部曲实盘实证：在 NVL 模式下 `0x01 0x03` (`WaitKey`) 表示本页展示完毕，
                    // 玩家点击继续后正式清页开启下一页（停顿期间仍展示完整一页供阅读/存档/回退）。
                    if self.novel_mode && entry.kind == CstEntryKind::WaitKey {
                        self.nvl_clear_on_next_advance = true;
                    }
                    self.finalize_dialogue_yield(&script.script_name, &mut delta);
                    break;
                }
                CstEntryKind::Command => {
                    let yield_now = self.exec_command(&entry.text, &script, &mut delta, 0)?;
                    if yield_now {
                        break;
                    }
                }
                CstEntryKind::Other(_, _) => continue,
            }
        }

        if ops >= MAX_OPS_PER_ADVANCE {
            return Err(Cs2Error::InvalidFormat(format!(
                "CatScene VM 单步执行超过安全上限 ({MAX_OPS_PER_ADVANCE})，疑似死循环: {:?}",
                self.current_location()
            )));
        }

        delta.state = Some(self.run_state.clone());
        delta.novel_mode = self.novel_mode;
        delta.window_mode = self.window_mode();
        delta.frame_visible = self.frame_visible;
        Ok(delta)
    }

    fn finalize_dialogue_yield(&mut self, script_name: &str, delta: &mut VmTickDelta) {
        let was_read = if self.is_recollection_mode() {
            true
        } else {
            let r = self
                .global_state
                .is_read(script_name, self.current_dialogue_entry_index);
            self.global_state
                .mark_read(script_name, self.current_dialogue_entry_index);
            r
        };

        let richtext = self.build_current_richtext();
        let speaker = self.current_speaker.clone();

        // CatSystem2 实机语义：frameoff 仅在过场/等待期间隐藏对话框；
        // 只要 mesdraw_enabled 为 true 且输出非空对白，自动重新显示对话框。
        if self.mesdraw_enabled && !richtext.plain_text.trim().is_empty() && !self.frame_visible {
            self.frame_visible = true;
            delta.dirty_mask |= dirty_flags::UI_FRAME;
        }

        // 触发挂起语音（Skip 模式下严格拦截 pcm 语音播放与解码！）
        let mut voice_for_log = None;
        let mut voice_ch_for_log = 11;
        if let Some((vname, ch)) = self.pending_voice_for_line.take() {
            self.audio.last_voice_name = Some(vname.clone());
            self.audio.last_voice_channel = ch;
            voice_for_log = Some(vname.clone());
            voice_ch_for_log = ch;
            if !self.skip_mode {
                delta.audio_deltas.push(AudioDelta::PlayVoice {
                    name: vname,
                    channel_id: ch,
                    interrupt_prev: true,
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
        } else {
            // 无语音句清空当前句重播槽，使 HUD 喇叭图标随每句状态动态置灰
            self.audio.last_voice_name = None;
        }

        // 记录履历（仅非空文本）
        if !richtext.plain_text.trim().is_empty() {
            if self.backlog.len() >= self.backlog_capacity {
                self.backlog.pop_front();
            }
            self.backlog.push_back(BacklogEntry {
                script_name: script_name.to_string(),
                entry_index: self.current_dialogue_entry_index,
                speaker: speaker.clone(),
                plain_text: richtext.plain_text.clone(),
                voice_name: voice_for_log,
                voice_channel: voice_ch_for_log,
            });
        }

        self.run_state = VmRunState::WaitingClick;
        self.push_rollback_snapshot();

        delta.dirty_mask |= dirty_flags::DIALOGUE;
        delta.speaker = speaker;
        delta.richtext = richtext;
        delta.is_current_read = was_read;
    }

    fn build_current_richtext(&self) -> RichText {
        if self.novel_mode {
            let mut combined = RichText::default();
            let mut prev_was_pure_break = true;
            for line in &self.nvl_accumulated_raw {
                let parsed = parse_cs2_richtext(line, &self.str_vars);
                let cur_is_pure_break = parsed.plain_text.trim().is_empty()
                    && parsed
                        .spans
                        .iter()
                        .all(|s| matches!(s, TextSpan::NewLine | TextSpan::ClearPage));
                let cur_starts_with_break = matches!(
                    parsed.spans.first(),
                    Some(TextSpan::NewLine | TextSpan::ClearPage)
                );
                if !combined.spans.is_empty()
                    && !prev_was_pure_break
                    && !cur_is_pure_break
                    && !cur_starts_with_break
                {
                    combined.spans.push(TextSpan::NewLine);
                    combined.plain_text.push('\n');
                }
                combined.spans.extend(parsed.spans);
                combined.plain_text.push_str(&parsed.plain_text);
                prev_was_pure_break = cur_is_pure_break;
            }
            combined
        } else {
            parse_cs2_richtext(&self.current_dialogue_raw, &self.str_vars)
        }
    }

    fn is_current_dialogue_read(&self) -> bool {
        if self.is_recollection_mode() {
            return true;
        }
        self.current_script
            .as_ref()
            .map(|s| {
                self.global_state
                    .is_read(&s.script_name, self.current_dialogue_entry_index)
            })
            .unwrap_or(false)
    }

    fn push_rollback_snapshot(&mut self) {
        let (script_name, pc) = self.current_location();
        let (pending_choices, pending_choice_fes) = match &self.run_state {
            VmRunState::WaitingChoice {
                options, fes_name, ..
            } => (options.clone(), fes_name.clone()),
            _ => (Vec::new(), None),
        };
        let snap = RollbackSnapshot {
            script_name,
            pc,
            call_stack: self.call_stack.clone(),
            local_vars: self.local_vars.clone(),
            str_vars: self.str_vars.clone(),
            chapter_title: self.chapter_title.clone(),
            stage: self.stage.snapshot(),
            audio: self.audio.clone(),
            novel_mode: self.novel_mode,
            nvl_accumulated_raw: self.nvl_accumulated_raw.clone(),
            nvl_clear_on_next_advance: self.nvl_clear_on_next_advance,
            speaker: self.current_speaker.clone(),
            dialogue_raw: self.current_dialogue_raw.clone(),
            dialogue_entry_index: self.current_dialogue_entry_index,
            pending_choices,
            pending_choice_fes,
            frame_visible: self.frame_visible,
            mesdraw_enabled: self.mesdraw_enabled,
            silent_auto_active: self.silent_auto_active,
            active_view: self.active_view.clone(),
        };
        if self.rollback_ring.len() >= self.rollback_capacity {
            self.rollback_ring.pop_front();
        }
        self.rollback_ring.push_back(snap);
    }

    fn make_empty_delta(&self) -> VmTickDelta {
        VmTickDelta {
            state: Some(self.run_state.clone()),
            novel_mode: self.novel_mode,
            window_mode: self.window_mode(),
            frame_visible: self.frame_visible,
            ..Default::default()
        }
    }

    /// 执行单条 `0x30` 指令。返回 `Ok(true)` 表示需要向调用方让出控制权（Yield）。
    fn exec_command(
        &mut self,
        raw_line: &str,
        script: &Arc<CatScene>,
        delta: &mut VmTickDelta,
        recursion_depth: usize,
    ) -> Result<bool> {
        if recursion_depth > 8 {
            return Ok(false);
        }
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("//")
            || line.starts_with("/%")
            || line.starts_with("/fw")
            || line.starts_with('@')
            || line == "\\n"
        {
            return Ok(false);
        }

        // 1. 单行 `if (<expr>) <sub_cmd>`
        if let Some((cond_str, rest_cmd)) = split_if_statement(line) {
            let cond_ok = eval_bool(cond_str, &|i| self.get_var(i)).unwrap_or(false);
            if cond_ok && !rest_cmd.is_empty() {
                return self.exec_command(rest_cmd, script, delta, recursion_depth + 1);
            }
            return Ok(false);
        }

        // 2. 变量赋值：`#100 = 1` / `#(950+#300)=512-256` / `#612=(#612|(1<<1))`
        if line.starts_with('#') {
            match parse_var_assignment(line, &|i| self.get_var(i)) {
                Ok(Some(assign)) => {
                    let cur = self.get_var(assign.target_var);
                    let new_val = match assign.op {
                        AssignOp::Set => assign.rhs_value,
                        AssignOp::Add => cur.wrapping_add(assign.rhs_value),
                        AssignOp::Sub => cur.wrapping_sub(assign.rhs_value),
                        AssignOp::Mul => cur.wrapping_mul(assign.rhs_value),
                        AssignOp::Div => {
                            if assign.rhs_value == 0 {
                                0
                            } else {
                                cur.wrapping_div(assign.rhs_value)
                            }
                        }
                        AssignOp::BitOr => cur | assign.rhs_value,
                        AssignOp::BitAnd => cur & assign.rhs_value,
                    };
                    self.set_var(assign.target_var, new_val);
                    return Ok(false);
                }
                Err(_) if line.contains('=') => {
                    // 宽容忽略极少数原盘脚本变量笔误（如 G2 `mak_004.cst` 的 `#300=b` / `#(955+b)=576`）
                    return Ok(false);
                }
                _ => {}
            }
        }

        let toks = tokenize_cs2_command(line);
        if toks.is_empty() {
            return Ok(false);
        }
        let head = toks[0].to_ascii_lowercase();

        match head.as_str() {
            // === 舞台 6 组图层命令（仅修改 staging，严禁绕过双缓冲直改 committed） ===
            "bg" => self.exec_layer_cmd(LayerGroup::Bg, &toks[1..]),
            "cg" => self.exec_layer_cmd(LayerGroup::Cg, &toks[1..]),
            "eg" => self.exec_layer_cmd(LayerGroup::Eg, &toks[1..]),
            "fg" => self.exec_layer_cmd(LayerGroup::Fg, &toks[1..]),
            "fw" => self.exec_layer_cmd(LayerGroup::Fw, &toks[1..]),
            "pl" => self.exec_layer_cmd(LayerGroup::Pl, &toks[1..]),

            // === 转场预设（写入 pending_wipe，不立即提交） ===
            "wipe" | "wipe2" => {
                let mask_name = toks.get(1).cloned();
                let frames = toks
                    .get(2)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(30)
                    .max(0) as u32;
                self.stage.pending_wipe = Some(TransitionSpec {
                    kind: head,
                    mask_name,
                    duration_ms: frames_to_ms(frames),
                    reversed: false,
                });
                Ok(false)
            }
            "wipedef" | "drawdef" => {
                self.stage.pending_wipe = None;
                Ok(false)
            }

            // === 原子舞台提交（rdraw / draw / rwipe / rwmos） ===
            "rdraw" | "draw" => {
                let frames = toks
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                let explicit = if self.stage.pending_wipe.is_some() {
                    None
                } else {
                    Some(TransitionSpec::fade_frames(frames))
                };
                let sd = self.stage.commit(explicit, self.skip_mode);
                merge_stage_delta(delta, sd);
                Ok(false)
            }
            "rwipe" => {
                let mask_name = toks.get(1).cloned();
                let frames = toks
                    .get(2)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(30)
                    .max(0) as u32;
                let trans = TransitionSpec {
                    kind: "rwipe".to_string(),
                    mask_name,
                    duration_ms: frames_to_ms(frames),
                    reversed: true,
                };
                let sd = self.stage.commit(Some(trans), self.skip_mode);
                merge_stage_delta(delta, sd);
                Ok(false)
            }
            "rwmos" => {
                let frames = toks
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(30)
                    .max(0) as u32;
                let trans = TransitionSpec {
                    kind: "mosaic".to_string(),
                    mask_name: None,
                    duration_ms: frames_to_ms(frames),
                    reversed: false,
                };
                let sd = self.stage.commit(Some(trans), self.skip_mode);
                merge_stage_delta(delta, sd);
                Ok(false)
            }

            // === 等待指令 ===
            "wait" => {
                // 仅当存在真实图层暂存改动时才隐式提交，避免 `wipe ...` + `wait 10` 提前误吞 `pending_wipe`
                if self.stage.has_pending_layer_changes() {
                    let sd = self.stage.commit(None, self.skip_mode);
                    merge_stage_delta(delta, sd);
                }
                if toks.len() == 1 {
                    return Ok(false);
                }
                let arg = toks[1].to_ascii_lowercase();
                if arg == "key" {
                    if self.skip_mode {
                        return Ok(false);
                    }
                    self.run_state = VmRunState::WaitingClick;
                    return Ok(true);
                }
                if arg == "pcm" || arg == "se" {
                    return Ok(false);
                }
                let frames = eval_i32(&toks[1], &|i| self.get_var(i), 0)
                    .unwrap_or(0)
                    .max(0) as u32;
                let ms = frames_to_ms(frames);
                if ms > 0 && !self.skip_mode {
                    self.run_state = VmRunState::WaitingTimer {
                        remaining_ms: ms,
                        skippable: self.keyskip_enabled,
                    };
                    return Ok(true);
                }
                Ok(false)
            }

            // === 全屏小说模式 ===
            "novel" => {
                let mode = toks
                    .get(1)
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if mode == "on" {
                    self.novel_mode = true;
                    self.nvl_accumulated_raw.clear();
                    self.nvl_clear_on_next_advance = false;
                } else {
                    self.novel_mode = false;
                    self.nvl_accumulated_raw.clear();
                    self.nvl_clear_on_next_advance = false;
                }
                delta.dirty_mask |= dirty_flags::UI_FRAME | dirty_flags::DIALOGUE;
                Ok(false)
            }

            // === 分支选择 `fselect`（读取紧邻的选项条目并挂起 + 自动存档） ===
            "fselect" => {
                if self.stage.has_pending_layer_changes() {
                    let sd = self.stage.commit(None, self.skip_mode);
                    merge_stage_delta(delta, sd);
                }
                let fes_name = toks.get(1).cloned();
                let mut options = Vec::new();
                while self.pc < script.entries.len() {
                    let cand = &script.entries[self.pc];
                    if matches!(cand.kind, CstEntryKind::DebugFile | CstEntryKind::DebugLine) {
                        self.pc += 1;
                        continue;
                    }
                    if cand.kind != CstEntryKind::Command {
                        break;
                    }
                    let c_line = cand.text.trim();
                    let Some((raw_id, target_script, label)) = parse_fselect_option_line(c_line)
                    else {
                        break;
                    };
                    options.push(ChoiceOption {
                        raw_id,
                        target_script,
                        label: expand_str_vars(&label, &self.str_vars),
                    });
                    self.pc += 1;
                }
                if options.is_empty() {
                    return Ok(false);
                }
                self.choice_seq_counter += 1;
                self.run_state = VmRunState::WaitingChoice {
                    choice_seq: self.choice_seq_counter,
                    fes_name,
                    options,
                };
                // 挂起前压入回退快照并请求自动存档
                self.push_rollback_snapshot();
                if self.is_save_blocked() {
                    delta.dirty_mask |= dirty_flags::CHOICES;
                    delta.auto_save_requested = false;
                } else {
                    delta.dirty_mask |= dirty_flags::CHOICES | dirty_flags::AUTO_SAVE;
                    delta.auto_save_requested = true;
                }
                Ok(true)
            }

            // === 过场界面脚本 `fesjs`（重点还原 `eyecatch02` / `eyecatch` / `eyecatch_no_se`） ===
            "fesjs" => {
                let name = toks.get(1).cloned().unwrap_or_default();
                let name_lo = name.to_ascii_lowercase();
                if matches!(name_lo.as_str(), "eyecatch02" | "eyecatch" | "eyecatch_no_se") {
                    // Skip 模式 0 耗时直过，不发射转场也不播 SE；eyecatch02/eyecatch_no_se 同步清场防旧景残留
                    if self.skip_mode {
                        if matches!(name_lo.as_str(), "eyecatch02" | "eyecatch_no_se") {
                            self.stage.staging.clear();
                        }
                        return Ok(false);
                    }
                    // 先落地已暂存的清场/舞台状态，严禁在此期间压入 Prev 快照
                    if self.stage.has_pending_layer_changes() {
                        let sd = self.stage.commit(None, false);
                        merge_stage_delta(delta, sd);
                    }
                    let is_g3 = self.profile.game_id == GameId::Grisaia3;
                    let style = if is_g3 {
                        EyecatchStyle::Grisaia3
                    } else {
                        EyecatchStyle::Grisaia12
                    };
                    let card_index = if is_g3 || name_lo == "eyecatch02" {
                        0
                    } else {
                        (self.rng.next_u32() % 6) as i32
                    };
                    // 实盘 `eyecatch.fes`：G3 全作 106 次 `fesjs eyecatch` 均走 720p `sys_eyecatch.hg3` 且无 `se906`
                    let se_name = if !is_g3 && name_lo == "eyecatch" {
                        Some("se906".to_string())
                    } else {
                        None
                    };
                    let raw_year = self.get_var(154);
                    let bg_overlay_id = if raw_year < 0 { 0 } else { 1 };
                    let year_display = raw_year.abs();
                    let spec = EyecatchDelta {
                        style,
                        kind: name_lo,
                        bg_name: self.get_str(50).trim().to_string(),
                        minute: self.get_var(150),
                        hour: self.get_var(151),
                        day: self.get_var(152),
                        month: self.get_var(153),
                        year: raw_year,
                        bg_overlay_id,
                        year_display,
                        place_id: self.get_var(155),
                        card_index,
                        se_name,
                    };
                    delta.fes_event = Some(name);
                    delta.eyecatch = Some(spec.clone());
                    delta.dirty_mask |= dirty_flags::FES_EVENT;
                    self.run_state = VmRunState::WaitingEyecatch(spec);
                    return Ok(true);
                }
                delta.fes_event = Some(name.clone());
                delta.dirty_mask |= dirty_flags::FES_EVENT;
                if !self.skip_mode && !name.is_empty() {
                    self.run_state = VmRunState::WaitingFes { name };
                    return Ok(true);
                }
                Ok(false)
            }

            // === 字符串与章节标题 ===
            "str" => {
                if let Some((idx, val)) = parse_str_command_preserving_spaces(line) {
                    let expanded = expand_str_vars(&val, &self.str_vars);
                    let mut trimmed = expanded.trim().to_string();
                    if idx == 155 && !trimmed.is_empty() {
                        if self.profile.game_id == GameId::Grisaia3 {
                            if let Some(zh) = translate_g3_chapter_title(&trimmed) {
                                trimmed = zh.to_string();
                            }
                        }
                        self.chapter_title = trimmed.clone();
                    }
                    self.str_vars.insert(idx, trimmed);
                }
                Ok(false)
            }
            "scene" => {
                let raw_title = strip_outer_ascii_quotes(line[5..].trim());
                let expanded = expand_str_vars(raw_title, &self.str_vars);
                let mut trimmed = expanded.trim().to_string();
                if !trimmed.is_empty() {
                    if self.profile.game_id == GameId::Grisaia3 {
                        if let Some(zh) = translate_g3_chapter_title(&trimmed) {
                            trimmed = zh.to_string();
                        }
                    }
                    self.chapter_title = trimmed;
                }
                Ok(false)
            }

            // === 控制流：next / jump / call / ret / title ===
            "next" | "jump" => {
                if let Some(target) = toks.get(1) {
                    self.load_script_into_current(target, 0)?;
                }
                Ok(false)
            }
            "call" => {
                if let Some(target) = toks.get(1) {
                    self.call_stack.push(CallFrame {
                        script_name: script.script_name.clone(),
                        return_pc: self.pc,
                    });
                    self.load_script_into_current(target, 0)?;
                }
                Ok(false)
            }
            "ret" | "return" => {
                if let Some(frame) = self.call_stack.pop() {
                    self.load_script_into_current(&frame.script_name, frame.return_pc)?;
                    Ok(false)
                } else {
                    self.run_state = self.ended_state();
                    delta.dirty_mask |= dirty_flags::ENDED;
                    Ok(true)
                }
            }
            "title" => {
                // 第三部戴夫频道 `Go_DaveSelect.cst` 专属钩子：`#540 = 301` + `title` -> 原子清零 `#540` 与舞台，直跳 720p 选篇页（回想沙箱除外）
                if self.profile.game_id == GameId::Grisaia3
                    && !self.is_recollection_mode()
                    && self.get_var(540) == 301
                {
                    self.set_var(540, 0);
                    self.global_state.global_vars.insert(540, 0);
                    self.stage.staging.clear();
                    let sd = self.stage.commit(None, true);
                    merge_stage_delta(delta, sd);
                    self.run_state = VmRunState::EndedToDaveSelect;
                    delta.dirty_mask |= dirty_flags::ENDED;
                    return Ok(true);
                }
                self.run_state = self.ended_state();
                delta.dirty_mask |= dirty_flags::ENDED;
                Ok(true)
            }

            // === 音频指令：pcm / bgm / se ===
            "pcm" => {
                if toks.len() == 1 || toks[1] == "0" {
                    self.pending_voice_for_line = None;
                    delta.audio_deltas.push(AudioDelta::StopVoice);
                    delta.dirty_mask |= dirty_flags::AUDIO;
                } else {
                    let voice_name = toks[1].clone();
                    let ch = self
                        .voice_router
                        .resolve_channel(&voice_name, &self.current_speaker);
                    self.pending_voice_for_line = Some((voice_name, ch));
                }
                Ok(false)
            }
            "bgm" => {
                self.exec_bgm_cmd(&toks[1..], delta);
                Ok(false)
            }
            "se" => {
                self.exec_se_cmd(&toks[1..], delta);
                Ok(false)
            }

            // === 影片与 CG 解锁 ===
            "movie" => {
                if let Some(mname) = toks.get(1) {
                    let norm_movie = mname.trim().to_ascii_lowercase();
                    let was_played = self.global_state.unlocked_movies.contains(&norm_movie);
                    if !self.is_recollection_mode() {
                        self.global_state.unlock_movie(mname);
                    }
                    let skip_flag = toks
                        .get(2)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                        .unwrap_or(2);
                    let vol = toks
                        .get(3)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                        .unwrap_or(100)
                        .clamp(0, 100) as u32;
                    let skippable = skip_flag != 0;
                    // System 页「自动跳过已观看过的过场影片/动画」实时生效
                    if was_played && self.global_state.prefs.skip_played_movie {
                        return Ok(false);
                    }
                    if self.skip_mode && skippable {
                        return Ok(false);
                    }
                    self.run_state = VmRunState::WaitingMovie {
                        name: mname.clone(),
                        skippable,
                        volume: vol,
                    };
                    delta.dirty_mask |= dirty_flags::MOVIE;
                    return Ok(true);
                }
                Ok(false)
            }
            "cgflag" | "cgreg" => {
                if let Some(name) = toks.get(1) {
                    self.unlock_cg_name(name);
                }
                Ok(false)
            }

            // === 随机与系统辅助 ===
            "rand" => {
                // rand <var_idx> <min> <max>
                if toks.len() >= 4 {
                    if let (Ok(var_idx), Ok(lo), Ok(hi)) = (
                        eval_i32(&toks[1], &|i| self.get_var(i), 0),
                        eval_i32(&toks[2], &|i| self.get_var(i), 0),
                        eval_i32(&toks[3], &|i| self.get_var(i), 0),
                    ) {
                        let v = self.rng.range_inclusive(lo, hi);
                        self.set_var(var_idx.max(0) as usize, v);
                    }
                }
                Ok(false)
            }
            "frameoff" => {
                self.frame_visible = false;
                delta.dirty_mask |= dirty_flags::UI_FRAME;
                Ok(false)
            }
            "frameon" => {
                self.frame_visible = true;
                delta.dirty_mask |= dirty_flags::UI_FRAME;
                Ok(false)
            }
            "view" => {
                if let Some(v) = toks.get(2).or_else(|| toks.get(1)) {
                    self.active_view = v.clone();
                    delta.dirty_mask |= dirty_flags::UI_FRAME;
                }
                Ok(false)
            }
            "mesdraw" => {
                let prev = self.mesdraw_enabled;
                self.mesdraw_enabled = toks
                    .get(1)
                    .and_then(|s| s.parse::<i32>().ok())
                    .map(|v| v != 0)
                    .unwrap_or(true);
                if !prev && self.mesdraw_enabled {
                    // 从 eyecatch（mesdraw 0 + auto on 0 0）恢复正文对白时，清除临时脚本自动推进
                    self.auto_mode = false;
                }
                delta.dirty_mask |= dirty_flags::UI_FRAME;
                Ok(false)
            }
            "auto" => {
                if let Some(arg) = toks.get(1) {
                    if arg.eq_ignore_ascii_case("on") {
                        // `auto on 0 0` 是原版配合 `mesdraw 0` 静默跳过时间条与转场后空对白的内部写法，不点亮玩家可见 Auto 开关
                        let is_silent_zero_auto =
                            toks.get(2).map(String::as_str) == Some("0")
                                && toks.get(3).map(String::as_str) == Some("0");
                        if is_silent_zero_auto {
                            self.silent_auto_active = true;
                        } else {
                            self.auto_mode = true;
                        }
                    } else if arg.eq_ignore_ascii_case("off") {
                        self.auto_mode = false;
                        self.silent_auto_active = false;
                    }
                }
                Ok(false)
            }
            "keyskip" => {
                if let Some(arg) = toks.get(1) {
                    self.keyskip_enabled = !arg.eq_ignore_ascii_case("off");
                }
                Ok(false)
            }
            "end_of_kaisou" => {
                // 若处于回想沙箱（SessionMode::Recollection）或 #900 == target 且非 0，则安全结束回想
                let kaisou_flag = self.get_var(900);
                let target = toks
                    .get(1)
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(40);
                let should_end = match self.session_mode {
                    SessionMode::Recollection { .. } => {
                        kaisou_flag == target || (target != 40 && kaisou_flag != 0)
                    }
                    SessionMode::DaveSandbox => false,
                    SessionMode::Normal => kaisou_flag == target && kaisou_flag != 0,
                };
                if should_end {
                    self.run_state = self.ended_state();
                    delta.dirty_mask |= dirty_flags::ENDED;
                    return Ok(true);
                }
                Ok(false)
            }
            "autoface" | "particle" | "place" | "jumpstop" | "undo" => Ok(false),

            // === 实证已知的原盘脚本笔误/无害残留（静默宽容，不计入未知核心指令） ===
            "wai" | "awit" | "wait120" | "wait_key" | "waits" | "waitt" | "wati" | "wiat"
            | "bgm_end" | "blend" | "charac" | "seの再生" => {
                if head == "bgm_end" {
                    self.audio.bgm_name = None;
                    delta.audio_deltas.push(AudioDelta::StopBgm { fade_ms: 0 });
                    delta.dirty_mask |= dirty_flags::AUDIO;
                }
                Ok(false)
            }
            // 原盘极少数残留的孤立立绘名行（如 G1/ama_old_003.cst 的 `Tkap01l,2,1,...`）
            other if other.contains(',') => Ok(false),

            other => {
                let sample = format!("{}: {}", script.script_name, line);
                self.unknown_command_log.insert(other.to_string());
                delta.unknown_commands_seen.push(sample);
                Ok(false)
            }
        }
    }

    fn exec_layer_cmd(&mut self, group: LayerGroup, args: &[String]) -> Result<bool> {
        // 裸命令：清空该组全部槽位（如 `bg` / `cg` / `fg` / `eg` / `pl` / `fw`）
        if args.is_empty() {
            self.stage.stage_clear_group(group);
            if group == LayerGroup::Pl {
                for st in self.stage.staging.values_mut() {
                    st.parent_plane = None;
                }
            }
            return Ok(false);
        }

        let first_lo = args[0].to_ascii_lowercase();
        // 整组属性命令（无槽位编号）
        if matches!(
            first_lo.as_str(),
            "stop" | "tone" | "mode" | "attr_def" | "move" | "m2move" | "amove1" | "amove2"
                | "fade" | "blend" | "shake" | "mcshake"
        ) {
            if first_lo == "tone" {
                let rgb = if args.len() == 1 {
                    [1.0, 1.0, 1.0]
                } else {
                    let r = args
                        .get(1)
                        .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                        .unwrap_or(1.0);
                    let g = args
                        .get(2)
                        .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                        .unwrap_or(r);
                    let b = args
                        .get(3)
                        .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                        .unwrap_or(g);
                    [r, g, b]
                };
                for (k, st) in self.stage.staging.iter_mut() {
                    if k.group == group {
                        st.tone_rgb = rgb;
                    }
                }
            } else if first_lo == "mode" {
                let cm = parse_color_mode(args.get(1).map(String::as_str));
                for (k, st) in self.stage.staging.iter_mut() {
                    if k.group == group {
                        st.color_mode = cm;
                    }
                }
            } else if first_lo == "blend" {
                if let Some(a) = args.get(1).and_then(|s| eval_i32(s, &|i| self.get_var(i), 255).ok()) {
                    for (k, st) in self.stage.staging.iter_mut() {
                        if k.group == group {
                            st.alpha = a.clamp(0, 255) as u8;
                        }
                    }
                }
            } else if first_lo == "stop" {
                let clock_ms = self.stage.anim_clock_ms;
                for (k, st) in self.stage.staging.iter_mut() {
                    if k.group == group && !st.continuous_anims.is_empty() {
                        let frozen = eval_slot_self_anims(st, clock_ms);
                        st.x = frozen.x;
                        st.y = frozen.y;
                        st.scale_x = frozen.scale_x;
                        st.scale_y = frozen.scale_y;
                        st.rot_deg = frozen.rot_deg;
                        st.alpha = frozen.alpha;
                        st.continuous_anims.clear();
                    }
                }
            }
            return Ok(false);
        }

        // 解析槽位选择器（单槽 `0` 或批量 `[0-5]` / `[1,2]`）
        let Some(slots) = parse_slot_selector(&args[0], group.max_slots()) else {
            // 原盘脚本极少数槽位名笔误（如 G1/yum_008.cst `cg Tjb01l...` 或 G2/mak_004.cst `cg b ...`）宽容忽略
            return Ok(false);
        };

        // 仅槽位号（如 `cg 0`、`eg 5`、`fg [0-5]`）→ 清空对应槽位
        if args.len() == 1 {
            for s in slots {
                self.stage.stage_remove(LayerKey::new(group, s));
                if group == LayerGroup::Pl {
                    for st in self.stage.staging.values_mut() {
                        if st.parent_plane == Some(s) {
                            st.parent_plane = None;
                        }
                    }
                }
            }
            return Ok(false);
        }

        let sub_lo = args[1].to_ascii_lowercase();
        let rest = &args[2..];

        // 检查子命令
        if is_layer_subcommand(&sub_lo) {
            for s in slots {
                let key = LayerKey::new(group, s);
                self.apply_layer_subcommand(key, &sub_lo, rest);
            }
            return Ok(false);
        }

        // 处理清空占位写法（如 `bg 0  0 0 0` → args = ["0", "0", "0", "0"]，资产位是纯数字 `0`）
        if args[1].chars().all(|c| c.is_ascii_digit()) {
            for s in slots {
                self.stage.stage_remove(LayerKey::new(group, s));
            }
            return Ok(false);
        }

        // 图像/纯色加载命令：`<group> <slot> <asset|$color> [x] [y] [flags...]`
        // 兼容原盘脚本差分列表误插空格笔误（如 `bla_017E.cst[806]`: `fw 0 Tmir01f,2,0,3,3 ,1 0 443 0`），
        // 通用合并后续以 `,` 开头的续接 token，避免坐标参数错位。
        let mut asset_token = args[1].clone();
        let mut rest_offset = 0usize;
        while let Some(next_tok) = rest.get(rest_offset) {
            if next_tok.starts_with(',') {
                asset_token.push_str(next_tok);
                rest_offset += 1;
            } else {
                break;
            }
        }
        let rest = &rest[rest_offset..];
        let solid_color = parse_cs2_color_hex(&asset_token);
        let (x, y, solid_rect) = if let Some(argb) = solid_color {
            let w = rest
                .first()
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .unwrap_or(self.profile.screen_width as i32)
                .max(1) as u32;
            let h = rest
                .get(1)
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .unwrap_or(self.profile.screen_height as i32)
                .max(1) as u32;
            let sx = rest
                .get(2)
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .unwrap_or(0);
            let sy = rest
                .get(3)
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .unwrap_or(0);
            (sx, sy, Some((argb, w, h)))
        } else {
            let sx = rest
                .first()
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .unwrap_or(0);
            let sy = rest
                .get(1)
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .unwrap_or(0);
            (sx, sy, None)
        };

        // 如果加载 CG/EG/BG 命中 cglist 变体名，自动解锁 CG 鉴赏
        if matches!(group, LayerGroup::Eg | LayerGroup::Bg) && solid_rect.is_none() {
            let lo = asset_token.to_ascii_lowercase();
            if self.cg_variant_to_group.contains_key(&lo) {
                self.unlock_cg_name(&lo);
            }
        }

        // 若为立绘/头像槽位，预查询 `atsXXXX` 坐标供后续 `cg <slot> attr` 使用（带缓存）
        let ats_points = if matches!(group, LayerGroup::Cg | LayerGroup::Fw) && solid_rect.is_none()
        {
            let cache_key = asset_token.to_ascii_lowercase();
            if let Some(cached) = self.ats_cache.get(&cache_key) {
                cached.clone()
            } else {
                let pts = query_sprite_ats_points(&self.vfs, &asset_token);
                self.ats_cache.insert(cache_key, pts.clone());
                pts
            }
        } else {
            BTreeMap::new()
        };

        // 解析第 4 参数 `parent_plane`（如 `eg 1 parts_gaitou 512 288 0 1` 绑定到 `pl 1`）
        let parent_plane = if matches!(
            group,
            LayerGroup::Bg | LayerGroup::Eg | LayerGroup::Cg | LayerGroup::Fg
        ) && solid_rect.is_none()
        {
            rest.get(3)
                .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                .and_then(|p| if p > 0 { Some(p as usize) } else { None })
        } else {
            None
        };

        // 第三部 `kx2.int` 分屏 3D 网格宽容适配：`half_planeL/R`、`str3_planeL/R/C` 注入廉价矩形 `clip_rect`（防分屏穿帮），
        // `delt_planeL/R` 宽容消费不报错，且均不作为缺失 `.hg3` 贴图下发。
        if group == LayerGroup::Pl && solid_rect.is_none() {
            let mesh_lo = asset_token.trim().to_ascii_lowercase();
            let sw = self.profile.screen_width as f32;
            let sh = self.profile.screen_height as f32;
            let split_clip: Option<Option<[f32; 4]>> = match mesh_lo.as_str() {
                "half_planel" => Some(Some([0.0, 0.0, sw * 0.5, sh])),
                "half_planer" => Some(Some([sw * 0.5, 0.0, sw * 0.5, sh])),
                "str3_planel" => Some(Some([0.0, 0.0, (400.0 * sw / 1280.0).round(), sh])),
                "str3_planer" => {
                    let x0 = (880.0 * sw / 1280.0).round();
                    Some(Some([x0, 0.0, (sw - x0).max(1.0), sh]))
                }
                "str3_planec" => {
                    let x0 = (400.0 * sw / 1280.0).round();
                    let w = (480.0 * sw / 1280.0).round();
                    Some(Some([x0, 0.0, w, sh]))
                }
                "delt_planel" | "delt_planer" => Some(None),
                _ => None,
            };
            if let Some(clip_opt) = split_clip {
                for s in slots {
                    let key = LayerKey::new(LayerGroup::Pl, s);
                    let (def_x, def_y, bx, by) = self.stage.plane_default_geometry(s);
                    let mut st = LayerSlotState::new(LayerGroup::Pl, s, String::new());
                    st.x = if rest.is_empty() { def_x } else { x };
                    st.y = if rest.len() < 2 { def_y } else { y };
                    st.base_x = bx;
                    st.base_y = by;
                    st.clip_rect = clip_opt;
                    self.stage.stage_upsert(key, st);
                }
                return Ok(false);
            }
        }

        for s in slots {
            let key = LayerKey::new(group, s);
            let prev = self.stage.staging.get(&key);
            let mut st = LayerSlotState::new(group, s, asset_token.clone());
            st.solid_rect = solid_rect;
            st.x = x;
            st.y = y;
            st.parent_plane = parent_plane;
            st.ats_points = ats_points.clone();
            if group == LayerGroup::Pl {
                let (_, _, bx, by) = self.stage.plane_default_geometry(s);
                st.base_x = bx;
                st.base_y = by;
            }
            // 保留此前单独设置的 scale/blend（如 op.cst 中先 `fg 0 blend 0` + `fg 0 scale 30% 30%` 再加载资产）
            if let Some(old) = prev {
                if old.asset.is_empty() {
                    st.alpha = old.alpha;
                    st.scale_x = old.scale_x;
                    st.scale_y = old.scale_y;
                }
            }
            self.stage.stage_upsert(key, st);
        }

        Ok(false)
    }

    fn apply_layer_subcommand(&mut self, key: LayerKey, sub: &str, rest: &[String]) {
        // `attr` 特殊处理：读取该槽位立绘的 `ats{id:04}` 写入两个 `#var`！
        // 实证样本：`cg 0 attr 1 (70+0) (80+0)`、`cg 0 attr 2 (75+0) (85+0)`
        if sub == "attr" {
            if rest.len() >= 3 {
                let ats_id = eval_i32(&rest[0], &|i| self.get_var(i), 0).unwrap_or(0).max(0) as u32;
                let var_x = eval_i32(&rest[1], &|i| self.get_var(i), 0).unwrap_or(0).max(0) as usize;
                let var_y = eval_i32(&rest[2], &|i| self.get_var(i), 0).unwrap_or(0).max(0) as usize;
                let (ax, ay) = self
                    .stage
                    .staging
                    .get(&key)
                    .or_else(|| self.stage.committed.get(&key))
                    .and_then(|st| st.ats_points.get(&ats_id).copied())
                    .unwrap_or((0, 0));
                self.set_var(var_x, ax);
                self.set_var(var_y, ay);
            }
            return;
        }

        // 确保槽位存在（op.cst 等脚本会先 `fg 0 blend 0`、`pl 1 rot 0 0 90` 再加载/变换）
        if !self.stage.staging.contains_key(&key) {
            if matches!(sub, "stop") {
                return;
            }
            let mut st = LayerSlotState::new(key.group, key.slot, String::new());
            if key.group == LayerGroup::Pl {
                let (px, py, bx, by) = self.stage.plane_default_geometry(key.slot);
                st.x = px;
                st.y = py;
                st.base_x = bx;
                st.base_y = by;
            }
            self.stage.stage_upsert(key, st);
        }

        let cur_x = self.stage.staging.get(&key).map(|s| s.x).unwrap_or(0);
        let cur_y = self.stage.staging.get(&key).map(|s| s.y).unwrap_or(0);
        let cur_alpha = self.stage.staging.get(&key).map(|s| s.alpha).unwrap_or(255);
        let cur_sx = self.stage.staging.get(&key).map(|s| s.scale_x).unwrap_or(1.0);
        let cur_sy = self.stage.staging.get(&key).map(|s| s.scale_y).unwrap_or(1.0);
        let cur_rot = self.stage.staging.get(&key).map(|s| s.rot_deg).unwrap_or(0.0);

        match sub {
            "blend" => {
                if let Some(a) = rest.first().and_then(|s| eval_i32(s, &|i| self.get_var(i), 255).ok()) {
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.alpha = a.clamp(0, 255) as u8;
                    }
                }
            }
            "fade" | "m2fade" | "fade2" => {
                // fade <frames> <from_alpha> <to_alpha>
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                let from_a = if rest.len() >= 3 {
                    rest.get(1)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_alpha as i32).ok())
                        .unwrap_or(cur_alpha as i32)
                        .clamp(0, 255) as u8
                } else {
                    cur_alpha
                };
                let to_a = rest
                    .get(2)
                    .or_else(|| rest.get(1))
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 255).ok())
                    .unwrap_or(255)
                    .clamp(0, 255) as u8;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.alpha = to_a;
                }
                let dur = frames_to_ms(frames);
                if dur > 0 {
                    self.stage.stage_push_motion(SlotMotionSpec {
                        slot_key: key,
                        duration_ms: dur,
                        kind: SlotMotionKind::Fade {
                            from_alpha: from_a,
                            to_alpha: to_a,
                        },
                    });
                }
            }
            "pos" => {
                let nx = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_x).ok())
                    .unwrap_or(cur_x);
                let ny = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_y).ok())
                    .unwrap_or(cur_y);
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.x = nx;
                    st.y = ny;
                    st.continuous_anims
                        .retain(|a| !matches!(a, ContinuousAnim::Move { .. }));
                }
            }
            "move" | "m2move" | "amove1" | "amove2" | "amove3" => {
                // move <frames> <target_x> [target_y]
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                let nx = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_x).ok())
                    .unwrap_or(cur_x);
                let ny = rest
                    .get(2)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_y).ok())
                    .unwrap_or(cur_y);
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.x = nx;
                    st.y = ny;
                    st.continuous_anims
                        .retain(|a| !matches!(a, ContinuousAnim::Move { .. }));
                }
                let dur = frames_to_ms(frames);
                if dur > 0 {
                    let ease = match sub {
                        "amove1" => "ease_in",
                        "amove2" => "ease_out",
                        "amove3" | "m2move" => "ease_in_out",
                        _ => "linear",
                    };
                    self.stage.stage_push_motion(SlotMotionSpec {
                        slot_key: key,
                        duration_ms: dur,
                        kind: SlotMotionKind::Move {
                            from_x: cur_x,
                            from_y: cur_y,
                            to_x: nx,
                            to_y: ny,
                            ease: ease.to_string(),
                        },
                    });
                }
            }
            "scale" | "mscale" => {
                let is_motion = sub == "mscale";
                let offset = if is_motion { 1 } else { 0 };
                let frames = if is_motion {
                    rest.first()
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                        .unwrap_or(0)
                        .max(0) as u32
                } else {
                    0
                };
                let sx = rest
                    .get(offset)
                    .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                    .unwrap_or(1.0)
                    .clamp(0.01, 100.0);
                let sy = rest
                    .get(offset + 1)
                    .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                    .unwrap_or(sx)
                    .clamp(0.01, 100.0);
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.scale_x = sx;
                    st.scale_y = sy;
                }
                let dur = frames_to_ms(frames);
                if is_motion && dur > 0 {
                    self.stage.stage_push_motion(SlotMotionSpec {
                        slot_key: key,
                        duration_ms: dur,
                        kind: SlotMotionKind::Scale {
                            from_sx: cur_sx,
                            from_sy: cur_sy,
                            to_sx: sx,
                            to_sy: sy,
                        },
                    });
                }
            }
            "rot" | "mrot" => {
                let is_motion = sub == "mrot";
                let offset = if is_motion { 1 } else { 0 };
                let frames = if is_motion {
                    rest.first()
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                        .unwrap_or(0)
                        .max(0) as u32
                } else {
                    0
                };
                let deg = rest
                    .get(offset + 2)
                    .or_else(|| rest.get(offset))
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0) as f32;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.rot_deg = deg;
                }
                let dur = frames_to_ms(frames);
                if is_motion && dur > 0 {
                    self.stage.stage_push_motion(SlotMotionSpec {
                        slot_key: key,
                        duration_ms: dur,
                        kind: SlotMotionKind::Rot {
                            from_deg: cur_rot,
                            to_deg: deg,
                        },
                    });
                }
            }
            "disp" => {
                let vis = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 1).ok())
                    .map(|v| v != 0)
                    .unwrap_or(true);
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.visible = vis;
                }
            }
            "pri" => {
                if let Some(z) = rest.first().and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok()) {
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.z_order = z;
                    }
                }
            }
            "tone" => {
                if rest.is_empty() {
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.tone_rgb = [1.0, 1.0, 1.0];
                    }
                } else {
                    let r = rest
                        .first()
                        .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                        .unwrap_or(1.0);
                    let g = rest
                        .get(1)
                        .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                        .unwrap_or(r);
                    let b = rest
                        .get(2)
                        .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                        .unwrap_or(g);
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.tone_rgb = [r, g, b];
                    }
                }
            }
            "mode" => {
                let cm = parse_color_mode(rest.first().map(String::as_str));
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.color_mode = cm;
                }
            }
            "blur" => {
                let bx = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0);
                let by = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), bx).ok())
                    .unwrap_or(bx);
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.blur = (bx, by);
                }
            }
            "video" => {
                if let Some(vname) = rest.first() {
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.asset.clear();
                        st.video_asset = Some(vname.clone());
                        st.video_playing = false;
                        st.video_loop = false;
                    }
                }
            }
            "vcom" => {
                let sub_cmd = rest
                    .first()
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                match sub_cmd.as_str() {
                    "play" => {
                        let loop_arg = rest
                            .get(1)
                            .and_then(|s| eval_i32(s, &|i| self.get_var(i), 1).ok())
                            .unwrap_or(1);
                        if let Some(st) = self.stage.stage_get_mut(key) {
                            st.video_playing = true;
                            st.video_loop = loop_arg < 0;
                        }
                    }
                    "stop" => {
                        if let Some(st) = self.stage.stage_get_mut(key) {
                            st.video_playing = false;
                            st.video_loop = false;
                            st.video_asset = None;
                        }
                    }
                    _ => {}
                }
            }
            "color" => {
                if let Some(argb) = rest.first().and_then(|s| parse_cs2_color_hex(s)) {
                    let (sw, sh) = (self.profile.screen_width, self.profile.screen_height);
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.solid_rect = Some((argb, sw, sh));
                    }
                }
            }
            "shake" | "m2shake" | "quake" | "mcquake" => {
                // 兼容原盘 5 参 `<frames> <cycles> <amp_x> <amp_y> [amp_z]` 与 3 参简写 `<frames> [amp_x] [amp_y]`
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 20).ok())
                    .unwrap_or(20)
                    .max(1) as u32;
                let (amp_x, amp_y, cycles) = if rest.len() >= 4 {
                    let cyc = rest
                        .get(1)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 4).ok())
                        .unwrap_or(4)
                        .clamp(1, 30) as u32;
                    let ax = rest
                        .get(2)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                        .unwrap_or(0)
                        .abs()
                        .min(128);
                    let ay = rest
                        .get(3)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), ax).ok())
                        .unwrap_or(ax)
                        .abs()
                        .min(128);
                    (ax, ay, cyc)
                } else {
                    let ax = rest
                        .get(1)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 12).ok())
                        .unwrap_or(12)
                        .abs()
                        .min(128);
                    let ay = rest
                        .get(2)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), ax).ok())
                        .unwrap_or(ax)
                        .abs()
                        .min(128);
                    (ax, ay, 4u32)
                };
                let dur = frames_to_ms(frames).max(100);
                self.stage.stage_push_motion(SlotMotionSpec {
                    slot_key: key,
                    duration_ms: dur,
                    kind: SlotMotionKind::Shake {
                        amp_x,
                        amp_y,
                        cycles,
                    },
                });
            }
            "base" => {
                let bx = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0);
                let by = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0);
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.base_x = bx;
                    st.base_y = by;
                }
            }
            "stop" => {
                // 停止前先冻结当前动画时钟处的几何/透明态，防止画面瞬间闪回动画启动前初始值
                let clock_ms = self.stage.anim_clock_ms;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    if !st.continuous_anims.is_empty() {
                        let frozen = eval_slot_self_anims(st, clock_ms);
                        st.x = frozen.x;
                        st.y = frozen.y;
                        st.scale_x = frozen.scale_x;
                        st.scale_y = frozen.scale_y;
                        st.rot_deg = frozen.rot_deg;
                        st.alpha = frozen.alpha;
                        st.continuous_anims.clear();
                    }
                }
            }
            "mcmove" => {
                // mcmove <frames> <end_x> [end_y]：从当前位置 (cur_x, cur_y) 锯齿循环移至 (end_x, end_y)
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 30).ok())
                    .unwrap_or(30)
                    .max(1) as u32;
                let end_x = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_x).ok())
                    .unwrap_or(cur_x);
                let end_y = rest
                    .get(2)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), cur_y).ok())
                    .unwrap_or(cur_y);
                let period_ms = frames_to_ms(frames).max(16);
                let start_clock_ms = self.stage.anim_clock_ms;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.continuous_anims
                        .retain(|a| !matches!(a, ContinuousAnim::Move { .. }));
                    st.continuous_anims.push(ContinuousAnim::Move {
                        period_ms,
                        start_x: cur_x,
                        start_y: cur_y,
                        end_x,
                        end_y,
                        start_clock_ms,
                    });
                }
            }
            "mcarc" => {
                // mcarc <frames> <start_deg> <end_deg> <rx> <ry> [rz]
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 60).ok())
                    .unwrap_or(60)
                    .max(1) as u32;
                let start_deg = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0) as f32;
                let end_deg = rest
                    .get(2)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 360).ok())
                    .unwrap_or(360) as f32;
                let rx = rest
                    .get(3)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0) as f32;
                let ry = rest
                    .get(4)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0) as f32;
                let period_ms = frames_to_ms(frames).max(16);
                let start_clock_ms = self.stage.anim_clock_ms;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.continuous_anims
                        .retain(|a| !matches!(a, ContinuousAnim::Arc { .. }));
                    st.continuous_anims.push(ContinuousAnim::Arc {
                        period_ms,
                        start_deg,
                        end_deg,
                        rx,
                        ry,
                        start_clock_ms,
                    });
                }
            }
            "mcscalecos" | "mcscalesin" => {
                // mcscalecos/mcscalesin <tx> <ty> <tz> <ax%> <ay%> <az%> <bx%> <by%> <bz%>
                let tx = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                // 兼容原盘 com49.cst[4992] 笔误 `200]`：解析失败时回退 tx
                let ty = rest
                    .get(1)
                    .and_then(|s| {
                        eval_i32(s.trim_end_matches(']'), &|i| self.get_var(i), tx as i32).ok()
                    })
                    .unwrap_or(tx as i32)
                    .max(0) as u32;
                let ax = rest
                    .get(3)
                    .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                    .unwrap_or(1.0)
                    .clamp(0.0, 100.0);
                let ay = rest
                    .get(4)
                    .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                    .unwrap_or(ax)
                    .clamp(0.0, 100.0);
                let bx = rest
                    .get(6)
                    .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                    .unwrap_or(1.0)
                    .clamp(0.0, 100.0);
                let by = rest
                    .get(7)
                    .and_then(|s| eval_scale_percent(s, &|i| self.get_var(i)).ok())
                    .unwrap_or(bx)
                    .clamp(0.0, 100.0);
                let period_x_ms = if tx > 0 { frames_to_ms(tx).max(16) } else { 0 };
                let period_y_ms = if ty > 0 { frames_to_ms(ty).max(16) } else { 0 };
                let start_clock_ms = self.stage.anim_clock_ms;
                let anim = if sub == "mcscalecos" {
                    ContinuousAnim::ScaleCos {
                        period_x_ms,
                        period_y_ms,
                        from_sx: ax,
                        from_sy: ay,
                        to_sx: bx,
                        to_sy: by,
                        start_clock_ms,
                    }
                } else {
                    ContinuousAnim::ScaleSin {
                        period_x_ms,
                        period_y_ms,
                        from_sx: ax,
                        from_sy: ay,
                        to_sx: bx,
                        to_sy: by,
                        start_clock_ms,
                    }
                };
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.continuous_anims.retain(|a| {
                        !matches!(
                            a,
                            ContinuousAnim::ScaleCos { .. } | ContinuousAnim::ScaleSin { .. }
                        )
                    });
                    st.continuous_anims.push(anim);
                }
            }
            "mcrot" => {
                // mcrot <rx_period> <ry_period> <rz_period>
                let rz = rest
                    .get(2)
                    .or_else(|| rest.first())
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0);
                if rz != 0 {
                    let sign = if rz < 0 { -1 } else { 1 };
                    let period_z_ms = sign * (frames_to_ms(rz.unsigned_abs()).max(16) as i32);
                    let start_clock_ms = self.stage.anim_clock_ms;
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.continuous_anims
                            .retain(|a| !matches!(a, ContinuousAnim::Rot { .. }));
                        st.continuous_anims.push(ContinuousAnim::Rot {
                            period_z_ms,
                            start_clock_ms,
                        });
                    }
                }
            }
            "mcfade" => {
                // mcfade <frames> <from_a> <to_a>
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 60).ok())
                    .unwrap_or(60)
                    .max(1) as u32;
                let from_a = rest
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 255).ok())
                    .unwrap_or(255)
                    .clamp(0, 255) as u8;
                let to_a = rest
                    .get(2)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .clamp(0, 255) as u8;
                let period_ms = frames_to_ms(frames).max(16);
                let start_clock_ms = self.stage.anim_clock_ms;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.continuous_anims
                        .retain(|a| !matches!(a, ContinuousAnim::Fade { .. }));
                    st.continuous_anims.push(ContinuousAnim::Fade {
                        period_ms,
                        from_alpha: from_a,
                        to_alpha: to_a,
                        start_clock_ms,
                    });
                }
            }
            "mcshake" => {
                // 兼容原盘 5 参 `<frames> <cycles> <amp_x> <amp_y> [amp_z]` 与 3 参简写 `<frames> [amp_x] [amp_y]`
                let frames = rest
                    .first()
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 20).ok())
                    .unwrap_or(20)
                    .max(1) as u32;
                let (amp_x, amp_y, period_ms) = if rest.len() >= 4 {
                    let cyc = rest
                        .get(1)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 4).ok())
                        .unwrap_or(4)
                        .max(1) as u32;
                    let ax = rest
                        .get(2)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 4).ok())
                        .unwrap_or(4)
                        .abs()
                        .min(64) as f32;
                    let ay = rest
                        .get(3)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), ax as i32).ok())
                        .unwrap_or(ax as i32)
                        .abs()
                        .min(64) as f32;
                    let p_ms = (frames_to_ms(frames) / cyc).max(32);
                    (ax, ay, p_ms)
                } else {
                    let ax = rest
                        .get(1)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), 4).ok())
                        .unwrap_or(4)
                        .abs()
                        .min(64) as f32;
                    let ay = rest
                        .get(2)
                        .and_then(|s| eval_i32(s, &|i| self.get_var(i), ax as i32).ok())
                        .unwrap_or(ax as i32)
                        .abs()
                        .min(64) as f32;
                    (ax, ay, frames_to_ms(frames).max(32))
                };
                let start_clock_ms = self.stage.anim_clock_ms;
                if let Some(st) = self.stage.stage_get_mut(key) {
                    st.continuous_anims
                        .retain(|a| !matches!(a, ContinuousAnim::Shake { .. }));
                    st.continuous_anims.push(ContinuousAnim::Shake {
                        period_ms,
                        amp_x,
                        amp_y,
                        start_clock_ms,
                    });
                }
            }
            "spline" => {
                // spline <f0,x0,y0> <f1,x1,y1> ...（一次性多段样条位移，支持 512+256 等表达式）
                let mut total_frames = 0u32;
                let mut last_x = cur_x;
                let mut last_y = cur_y;
                let mut parsed_any = false;
                for tok in rest {
                    let parts: Vec<&str> = tok.split(',').collect();
                    if parts.len() >= 3 {
                        let f = eval_i32(parts[0], &|i| self.get_var(i), 0)
                            .unwrap_or(0)
                            .max(0) as u32;
                        let px = eval_i32(parts[1], &|i| self.get_var(i), last_x).unwrap_or(last_x);
                        let py = eval_i32(parts[2], &|i| self.get_var(i), last_y).unwrap_or(last_y);
                        total_frames = total_frames.saturating_add(f);
                        last_x = px;
                        last_y = py;
                        parsed_any = true;
                    }
                }
                if parsed_any {
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.x = last_x;
                        st.y = last_y;
                        st.continuous_anims.retain(|a| {
                            !matches!(a, ContinuousAnim::Move { .. } | ContinuousAnim::Spline { .. })
                        });
                    }
                    let dur = frames_to_ms(total_frames);
                    if dur > 0 {
                        self.stage.stage_push_motion(SlotMotionSpec {
                            slot_key: key,
                            duration_ms: dur,
                            kind: SlotMotionKind::Move {
                                from_x: cur_x,
                                from_y: cur_y,
                                to_x: last_x,
                                to_y: last_y,
                                ease: "ease_in_out".to_string(),
                            },
                        });
                    }
                }
            }
            "mcspline" => {
                // mcspline <f0,x0,y0> <f1,x1,y1> ...（周期闭环样条路径循环微动）
                let mut points: Vec<(u32, i32, i32)> = Vec::with_capacity(rest.len());
                let mut prev_x = cur_x;
                let mut prev_y = cur_y;
                for tok in rest {
                    let parts: Vec<&str> = tok.split(',').collect();
                    if parts.len() >= 3 {
                        let f = eval_i32(parts[0], &|i| self.get_var(i), 60)
                            .unwrap_or(60)
                            .max(1) as u32;
                        let px = eval_i32(parts[1], &|i| self.get_var(i), prev_x).unwrap_or(prev_x);
                        let py = eval_i32(parts[2], &|i| self.get_var(i), prev_y).unwrap_or(prev_y);
                        let seg_ms = frames_to_ms(f).max(16);
                        points.push((seg_ms, px, py));
                        prev_x = px;
                        prev_y = py;
                    }
                }
                if !points.is_empty() {
                    let start_clock_ms = self.stage.anim_clock_ms;
                    if let Some(st) = self.stage.stage_get_mut(key) {
                        st.continuous_anims.retain(|a| {
                            !matches!(a, ContinuousAnim::Move { .. } | ContinuousAnim::Spline { .. })
                        });
                        st.continuous_anims.push(ContinuousAnim::Spline {
                            points,
                            start_clock_ms,
                        });
                    }
                }
            }
            // 其余动态圆弧/残影/光栅等均安全消费
            "arc" | "pend" | "mcpend" | "after" | "vram" | "raster" | "raster_x"
            | "bmode" | "delay" => {}
            _ => {}
        }
    }

    fn exec_bgm_cmd(&mut self, args: &[String], delta: &mut VmTickDelta) {
        if args.is_empty() {
            self.audio.bgm_name = None;
            delta.audio_deltas.push(AudioDelta::StopBgm { fade_ms: 0 });
            delta.dirty_mask |= dirty_flags::AUDIO;
            return;
        }
        // 兼容 `bgm 0` 裸停槽位
        if args.len() == 1 && args[0].chars().all(|c| c.is_ascii_digit()) {
            self.audio.bgm_name = None;
            delta.audio_deltas.push(AudioDelta::StopBgm { fade_ms: 0 });
            delta.dirty_mask |= dirty_flags::AUDIO;
            return;
        }
        // 兼容 `bgm bgm18`（无槽位号）和 `bgm 0 bgm08`（带槽位号）
        let sub_slice = if args[0].chars().all(|c| c.is_ascii_digit()) || args[0] == "0_100" {
            &args[1..]
        } else {
            args
        };
        if sub_slice.is_empty() {
            self.audio.bgm_name = None;
            delta.audio_deltas.push(AudioDelta::StopBgm { fade_ms: 0 });
            delta.dirty_mask |= dirty_flags::AUDIO;
            return;
        }
        let cmd = sub_slice[0].to_ascii_lowercase();
        match cmd.as_str() {
            "end" | "stop" => {
                let frames = sub_slice
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                self.audio.bgm_name = None;
                delta.audio_deltas.push(AudioDelta::StopBgm {
                    fade_ms: if self.skip_mode { 0 } else { frames_to_ms(frames) },
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
            "fade" => {
                let frames = sub_slice
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                let to_vol = sub_slice
                    .get(3)
                    .or_else(|| sub_slice.get(2))
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 100).ok())
                    .unwrap_or(100)
                    .clamp(0, 100) as f32
                    / 100.0;
                self.audio.bgm_volume = to_vol;
                delta.audio_deltas.push(AudioDelta::SetBgmVolume {
                    volume: to_vol,
                    fade_ms: if self.skip_mode { 0 } else { frames_to_ms(frames) },
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
            "vol" => {
                let vol = sub_slice
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 100).ok())
                    .unwrap_or(100)
                    .clamp(0, 100) as f32
                    / 100.0;
                self.audio.bgm_volume = vol;
                delta.audio_deltas.push(AudioDelta::SetBgmVolume {
                    volume: vol,
                    fade_ms: 0,
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
            _ => {
                let track = sub_slice[0].clone();
                if !self.is_recollection_mode() {
                    self.global_state.unlock_bgm(&track);
                }
                self.audio.bgm_name = Some(track.clone());
                self.audio.bgm_volume = 1.0;
                delta.audio_deltas.push(AudioDelta::PlayBgm {
                    name: track,
                    volume: 1.0,
                    fade_ms: 0,
                    loop_all: true,
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
        }
    }

    fn exec_se_cmd(&mut self, args: &[String], delta: &mut VmTickDelta) {
        if args.is_empty() {
            self.audio.looping_se.clear();
            delta.audio_deltas.push(AudioDelta::StopSe {
                slot: None,
                fade_ms: 0,
            });
            delta.dirty_mask |= dirty_flags::AUDIO;
            return;
        }
        // 处理 `se 0_end 30 0` 原盘笔误
        if args[0].eq_ignore_ascii_case("0_end") {
            let frames = args
                .get(1)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            self.audio.looping_se.remove(&0);
            delta.audio_deltas.push(AudioDelta::StopSe {
                slot: Some(0),
                fade_ms: if self.skip_mode { 0 } else { frames_to_ms(frames) },
            });
            delta.dirty_mask |= dirty_flags::AUDIO;
            return;
        }
        let (slot, sub_slice) = if let Ok(s) = args[0].parse::<usize>() {
            (s, &args[1..])
        } else {
            (0usize, args)
        };
        if sub_slice.is_empty() {
            self.audio.looping_se.remove(&slot);
            delta.audio_deltas.push(AudioDelta::StopSe {
                slot: Some(slot),
                fade_ms: 0,
            });
            delta.dirty_mask |= dirty_flags::AUDIO;
            return;
        }
        let cmd = sub_slice[0].to_ascii_lowercase();
        match cmd.as_str() {
            "end" | "stop" => {
                let frames = sub_slice
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                self.audio.looping_se.remove(&slot);
                delta.audio_deltas.push(AudioDelta::StopSe {
                    slot: Some(slot),
                    fade_ms: if self.skip_mode { 0 } else { frames_to_ms(frames) },
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
            "loop" => {
                if let Some(name) = sub_slice.get(1) {
                    self.audio.looping_se.insert(slot, (name.clone(), 1.0));
                    delta.audio_deltas.push(AudioDelta::PlaySe {
                        slot,
                        name: name.clone(),
                        looping: true,
                        volume: 1.0,
                        fade_ms: 0,
                    });
                    delta.dirty_mask |= dirty_flags::AUDIO;
                }
            }
            "fade" => {
                let frames = sub_slice
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 0).ok())
                    .unwrap_or(0)
                    .max(0) as u32;
                let to_vol = sub_slice
                    .get(3)
                    .or_else(|| sub_slice.get(2))
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 100).ok())
                    .unwrap_or(100)
                    .clamp(0, 100) as f32
                    / 100.0;
                if let Some(entry) = self.audio.looping_se.get_mut(&slot) {
                    entry.1 = to_vol;
                }
                delta.audio_deltas.push(AudioDelta::SetSeVolume {
                    slot,
                    volume: to_vol,
                    fade_ms: if self.skip_mode { 0 } else { frames_to_ms(frames) },
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
            "vol" => {
                let vol = sub_slice
                    .get(1)
                    .and_then(|s| eval_i32(s, &|i| self.get_var(i), 100).ok())
                    .unwrap_or(100)
                    .clamp(0, 100) as f32
                    / 100.0;
                if let Some(entry) = self.audio.looping_se.get_mut(&slot) {
                    entry.1 = vol;
                }
                delta.audio_deltas.push(AudioDelta::SetSeVolume {
                    slot,
                    volume: vol,
                    fade_ms: 0,
                });
                delta.dirty_mask |= dirty_flags::AUDIO;
            }
            "pos" | "move" => {}
            _ => {
                // 兼容原盘颠倒写法 `se 0 50 vol`
                if sub_slice.get(1).map(|s| s.eq_ignore_ascii_case("vol")).unwrap_or(false) {
                    return;
                }
                let name = sub_slice[0].clone();
                if !self.skip_mode {
                    delta.audio_deltas.push(AudioDelta::PlaySe {
                        slot,
                        name,
                        looping: false,
                        volume: 1.0,
                        fade_ms: 0,
                    });
                    delta.dirty_mask |= dirty_flags::AUDIO;
                }
            }
        }
    }

    fn unlock_cg_name(&mut self, name: &str) {
        if self.is_recollection_mode() {
            return;
        }
        let lo = name.trim().to_ascii_lowercase();
        self.global_state.unlock_cg(&lo);
        if let Some(group_base) = self.cg_variant_to_group.get(&lo).cloned() {
            self.global_state.unlock_cg(&group_base);
        }
    }
}

fn populate_cg_index(cglist: &CgList, out: &mut HashMap<String, String>) {
    for grp in &cglist.groups {
        let base = grp.base_name.trim().to_ascii_lowercase();
        if !base.is_empty() {
            out.insert(base.clone(), base.clone());
        }
        for v in &grp.variants {
            let vl = v.trim().to_ascii_lowercase();
            if !vl.is_empty() {
                out.insert(vl, base.clone());
            }
        }
    }
}

fn merge_stage_delta(delta: &mut VmTickDelta, sd: StageCommitDelta) {
    if !sd.changed {
        return;
    }
    delta.dirty_mask |= dirty_flags::STAGE;
    delta.stage_delta.changed = true;
    for (k, v) in sd.upserted {
        delta.stage_delta.removed.retain(|rk| rk != &k);
        if let Some(existing) = delta.stage_delta.upserted.iter_mut().find(|(ek, _)| ek == &k) {
            existing.1 = v;
        } else {
            delta.stage_delta.upserted.push((k, v));
        }
    }
    for rk in sd.removed {
        delta.stage_delta.upserted.retain(|(ek, _)| ek != &rk);
        if !delta.stage_delta.removed.contains(&rk) {
            delta.stage_delta.removed.push(rk);
        }
    }
    if sd.transition.is_some() {
        delta.stage_delta.transition = sd.transition;
    }
    if !sd.motions.is_empty() {
        delta.stage_delta.motions.extend(sd.motions);
    }
}

fn is_layer_subcommand(s: &str) -> bool {
    matches!(
        s,
        "blend"
            | "fade"
            | "fade2"
            | "m2fade"
            | "mcfade"
            | "pos"
            | "move"
            | "m2move"
            | "mcmove"
            | "amove1"
            | "amove2"
            | "amove3"
            | "spline"
            | "mcspline"
            | "scale"
            | "mscale"
            | "mcscalecos"
            | "mcscalesin"
            | "rot"
            | "mrot"
            | "mcrot"
            | "disp"
            | "pri"
            | "tone"
            | "mode"
            | "bmode"
            | "delay"
            | "blur"
            | "stop"
            | "attr"
            | "attr_def"
            | "shake"
            | "m2shake"
            | "mcshake"
            | "quake"
            | "mcquake"
            | "arc"
            | "mcarc"
            | "pend"
            | "mcpend"
            | "after"
            | "base"
            | "vram"
            | "video"
            | "vcom"
            | "color"
            | "raster"
            | "raster_x"
    )
}

fn parse_color_mode(arg: Option<&str>) -> ColorMode {
    match arg.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("sepia") => ColorMode::Sepia,
        Some("mono") | Some("gray") => ColorMode::Mono,
        Some("np") | Some("neg") => ColorMode::Negative,
        _ => ColorMode::Normal,
    }
}

/// 解析 `fselect` 紧随的选项行：`<int_id> <target_script> <label...>`（保留标签中的空格）。
fn parse_fselect_option_line(line: &str) -> Option<(i32, String, String)> {
    let mut parts = line.splitn(3, char::is_whitespace);
    let raw_id: i32 = parts.next()?.trim().parse().ok()?;
    let rest1 = parts.next()?.trim();
    if rest1.is_empty() {
        return None;
    }
    let label = parts.next().unwrap_or("").trim().to_string();
    Some((raw_id, rest1.to_string(), label))
}

/// 解析 `str <idx> <text...>`（保留值中可能包含的空格与全角空白）。
fn parse_str_command_preserving_spaces(line: &str) -> Option<(usize, String)> {
    let after_str = line.get(3..)?.trim_start();
    let split_pos = after_str
        .find(char::is_whitespace)
        .unwrap_or(after_str.len());
    let idx: usize = after_str[..split_pos].parse().ok()?;
    let val = strip_outer_ascii_quotes(after_str[split_pos..].trim_start()).to_string();
    Some((idx, val))
}

/// 若字符串首尾存在成对 ASCII 双引号（如 `"带空格 标题"`），剥离外层双引号；不影响中文弯引号 `“...”`。
fn strip_outer_ascii_quotes(s: &str) -> &str {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else {
        s
    }
}
