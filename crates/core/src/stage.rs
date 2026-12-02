//! CatSystem2 双缓冲舞台状态机、G3 720p `vram.xml` 坐标系动态校准、立绘差分 CPU 预合成与软件整屏校验渲染器。
//!
//! 核心契约：
//! 1. **双缓冲原子提交**：`bg`/`fg`/`cg`/`eg`/`pl`/`fw`/`wipe` 仅修改 `staging`；
//!    仅当遇到 `rdraw` / `draw` / 带隐式刷新的 `wait` / 对白输出时，才执行 Diff 原子提交至 `committed` 并清空临时 `pending_wipe`；
//! 2. **Skip 与 Prev/Load 走 Instant Commit**：转场耗时强制清零（`0ms` 立即落地）；
//! 3. **立绘 CPU 差分预合成**：将 `Tama03l,1,1,2,2` 等多部件 `.hg3` 按 `stdinfo (offset_x, offset_y)` 预合成为单张紧凑包围盒 RGBA，
//!    并按实证结论（`atsXXXX` 恒为原始逻辑画布坐标）输出 `ats` 绝对坐标与相对包围盒的独立小贴片锚点；
//! 4. **G3 720p 坐标校准**：将第三部 `vram.xml` 中遗留的 `pl00..pl07` `(512, 288)` 动态校准为 `(640, 360)`，超大降采样 CG 逻辑尺寸不变。

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::Path;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};

use crate::config::{VramConfig, VramPlaneConfig};
use crate::error::{Cs2Error, Result};
use crate::expr::parse_cs2_color_hex;
use crate::hg3::{Hg3DecodeOptions, Hg3DecodedFrame, Hg3Entry, Hg3Image};
use crate::profile::GameProfile;
use crate::vfs::Cs2Vfs;

/// 舞台图层分组（渲染顺序严格从底到顶：`Bg < Eg < Cg < Fg < Pl < Fw`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LayerGroup {
    Bg,
    Eg,
    Cg,
    Fg,
    Pl,
    Fw,
}

impl LayerGroup {
    /// 返回稳定字符串前缀（供 Godot Slot 键与调试日志使用）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Bg => "bg",
            Self::Eg => "eg",
            Self::Cg => "cg",
            Self::Fg => "fg",
            Self::Pl => "pl",
            Self::Fw => "fw",
        }
    }

    /// 返回默认基础 Z 深度值（同组内再叠加 slot 序号）。
    pub fn base_z_order(&self) -> i32 {
        match self {
            Self::Bg => 100,
            Self::Eg => 200,
            Self::Cg => 300,
            Self::Fg => 400,
            Self::Pl => 500,
            Self::Fw => 600,
        }
    }

    /// 返回该组最大槽位数。
    pub fn max_slots(&self) -> usize {
        match self {
            Self::Bg | Self::Eg | Self::Cg | Self::Fg => 8,
            Self::Fw => 4,
            Self::Pl => 32,
        }
    }
}

/// 舞台槽位唯一定位键（序列化为 `"bg_0"` 等稳定字符串，满足 JSON Object 键规范）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerKey {
    pub group: LayerGroup,
    pub slot: usize,
}

impl LayerKey {
    pub fn new(group: LayerGroup, slot: usize) -> Self {
        Self { group, slot }
    }

    pub fn id_string(&self) -> String {
        format!("{}_{}", self.group.as_str(), self.slot)
    }

    pub fn from_id_string(s: &str) -> Option<Self> {
        let (g, idx) = s.split_once('_')?;
        let group = match g {
            "bg" => LayerGroup::Bg,
            "eg" => LayerGroup::Eg,
            "cg" => LayerGroup::Cg,
            "fg" => LayerGroup::Fg,
            "pl" => LayerGroup::Pl,
            "fw" => LayerGroup::Fw,
            _ => return None,
        };
        let slot = idx.parse::<usize>().ok()?;
        Some(Self { group, slot })
    }
}

impl Serialize for LayerKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.id_string())
    }
}

impl<'de> Deserialize<'de> for LayerKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_id_string(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("非法的 LayerKey: {s}")))
    }
}

/// 色彩滤镜模式（对应 `mode sepia` / `mode mono` / `mode np`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ColorMode {
    #[default]
    Normal,
    Sepia,
    Mono,
    Negative,
}

/// 持续循环动画描述符（对应 `mcmove` / `mcarc` / `mcscalecos` / `mcscalesin` / `mcrot` / `mcfade` / `mcshake`）。
///
/// 完整纳入 `LayerSlotState` 随存档与 Prev 回退快照持久化，并在 Rust 侧 `DoubleBufferedStage::tick_continuous`
/// 中按 60fps 数学公式确定性求值，以平铺世界坐标推送给 Godot 固定 Slot 池（严守 `runtime_add_child_count == 0`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ContinuousAnim {
    /// 周期锯齿循环位移（`mcmove <frames> <end_x> <end_y>`）：
    /// 在 `period_ms` 内从 `(start_x, start_y)` 线性移至 `(end_x, end_y)`，到点锯齿折返重来。
    Move {
        period_ms: u32,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
        start_clock_ms: u64,
    },
    /// 周期椭圆/圆弧位移（`mcarc <frames> <start_deg> <end_deg> <rx> <ry>`）：
    /// 相对基坐标叠加 `rx * (cos(ang) - cos(start))` 与 `ry * (sin(ang) - sin(start))`。
    Arc {
        period_ms: u32,
        start_deg: f32,
        end_deg: f32,
        rx: f32,
        ry: f32,
        start_clock_ms: u64,
    },
    /// 余弦周期缩放（`mcscalecos <tx> <ty> <tz> <ax%> <ay%> <az%> <bx%> <by%> <bz%>`）：
    /// 精确公式 `a + (b - a) * 0.5 * (1 - cos(2*pi*u))`，确保 `u=0 -> a`、`u=0.5 -> b`、`u=1 -> a` 平滑闭环。
    ScaleCos {
        period_x_ms: u32,
        period_y_ms: u32,
        from_sx: f32,
        from_sy: f32,
        to_sx: f32,
        to_sy: f32,
        start_clock_ms: u64,
    },
    /// 正弦周期缩放（`mcscalesin <tx> <ty> <tz> <ax%> <ay%> <az%> <bx%> <by%> <bz%>`）。
    ScaleSin {
        period_x_ms: u32,
        period_y_ms: u32,
        from_sx: f32,
        from_sy: f32,
        to_sx: f32,
        to_sy: f32,
        start_clock_ms: u64,
    },
    /// 持续匀速旋转（`mcrot <rx_period> <ry_period> <rz_period>`，负值逆时针）。
    Rot {
        period_z_ms: i32,
        start_clock_ms: u64,
    },
    /// 周期淡入淡出（`mcfade <frames> <from_a> <to_a>`）。
    Fade {
        period_ms: u32,
        from_alpha: u8,
        to_alpha: u8,
        start_clock_ms: u64,
    },
    /// 周期持续微幅抖动（`mcshake <frames> <amp_x> <amp_y>`）。
    Shake {
        period_ms: u32,
        amp_x: f32,
        amp_y: f32,
        start_clock_ms: u64,
    },
    /// 周期闭环样条路径移动（`mcspline <f0,x0,y0> <f1,x1,y1> ...`）：
    /// 按各段耗时在控制点之间平滑余弦插值循环。
    Spline {
        /// 控制点序列：`(seg_duration_ms, target_x, target_y)`。
        points: Vec<(u32, i32, i32)>,
        start_clock_ms: u64,
    },
}

/// 单槽位舞台状态（纯 POD，可直接快照与 Diff 对比）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerSlotState {
    /// 资产规格串（如 `"bg02"`、`"Tama03l,1,1,2,2"`、`"$80000000"`、`"black"`）。
    pub asset: String,
    /// 若为纯色填充块，记录 `(argb_u32, width, height)`。
    pub solid_rect: Option<(u32, u32, u32)>,
    /// 舞台逻辑 X 坐标（立绘为 `base_x` 对齐点；背景为左上角偏移；`Pl` 为经 `vram.xml` 校准后的平面原点）。
    pub x: i32,
    /// 舞台逻辑 Y 坐标。
    pub y: i32,
    /// 相对缩放（`1.0` = `100%`）。
    pub scale_x: f32,
    pub scale_y: f32,
    /// Z 轴旋转角度（度）。
    pub rot_deg: f32,
    /// 不透明度（`0..=255`）。
    pub alpha: u8,
    /// 是否可见（`disp 0/1`）。
    pub visible: bool,
    /// 渲染深度（越小越靠后）。
    pub z_order: i32,
    /// 色调倍率 `(r, g, b)`（`1.0` 为正常，对应 `tone 180% 180% 180%`）。
    pub tone_rgb: [f32; 3],
    /// 色彩滤镜模式。
    pub color_mode: ColorMode,
    /// 高斯模糊强度（`blur x y`）。
    pub blur: (i32, i32),
    /// 关联的位图内嵌视频名（如 `pl 2 video amane_ed.mpg`）。
    pub video_asset: Option<String>,
    /// 关联的动态坐标 `atsXXXX` 锚点缓存（原始画布坐标，供 `cg <slot> attr` 读取）。
    pub ats_points: BTreeMap<u32, (i32, i32)>,
    /// 绑定的父平面编号（对应 `bg/eg/cg/fg` 第 4 参数 `parent_plane`，`None` 或 `Some(0)` 表示根画布）。
    #[serde(default)]
    pub parent_plane: Option<usize>,
    /// 平面局部枢轴坐标（对 `Pl` 组默认来自 `vram.xml` 校准后的 `(base_x, base_y)`）。
    #[serde(default)]
    pub base_x: i32,
    #[serde(default)]
    pub base_y: i32,
    /// 当前槽位活跃的持续循环动画列表（随存档与 Prev 快照持久化）。
    #[serde(default)]
    pub continuous_anims: Vec<ContinuousAnim>,
}

impl LayerSlotState {
    /// 构造默认可见的新槽位。
    pub fn new(group: LayerGroup, slot: usize, asset: impl Into<String>) -> Self {
        Self {
            asset: asset.into(),
            solid_rect: None,
            x: 0,
            y: 0,
            scale_x: 1.0,
            scale_y: 1.0,
            rot_deg: 0.0,
            alpha: 255,
            visible: true,
            z_order: group.base_z_order() + slot as i32,
            tone_rgb: [1.0, 1.0, 1.0],
            color_mode: ColorMode::Normal,
            blur: (0, 0),
            video_asset: None,
            ats_points: BTreeMap::new(),
            parent_plane: None,
            base_x: 0,
            base_y: 0,
            continuous_anims: Vec::new(),
        }
    }
}

/// 转场效果规格（由 `wipe`/`rwipe`/`wipe2`/`rdraw`/`draw`/`rwmos` 设置，提交后立即清空）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionSpec {
    /// 转场类型：`"fade"` / `"wipe"` / `"rwipe"` / `"wipe2"` / `"mosaic"` / `"instant"`。
    pub kind: String,
    /// 遮罩贴图名（如 `"wipe03b"`，淡入淡出时为空）。
    pub mask_name: Option<String>,
    /// 转场时长（毫秒，`0` 表示瞬间落地）。
    pub duration_ms: u32,
    /// 是否反向擦除。
    pub reversed: bool,
}

impl TransitionSpec {
    /// 瞬间无过渡提交。
    pub fn instant() -> Self {
        Self {
            kind: "instant".to_string(),
            mask_name: None,
            duration_ms: 0,
            reversed: false,
        }
    }

    /// 按 60fps 帧数构造淡入淡出转场。
    pub fn fade_frames(frames: u32) -> Self {
        Self {
            kind: if frames == 0 { "instant" } else { "fade" }.to_string(),
            mask_name: None,
            duration_ms: frames_to_ms(frames),
            reversed: false,
        }
    }
}

/// 60fps 帧数换算毫秒（四舍五入）。
#[inline]
pub fn frames_to_ms(frames: u32) -> u32 {
    (frames.saturating_mul(1000) + 30) / 60
}

/// 可序列化的舞台双缓冲完整快照（用于存读档与回退 Ring Buffer）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StageSnapshot {
    pub committed: BTreeMap<LayerKey, LayerSlotState>,
    pub staging: BTreeMap<LayerKey, LayerSlotState>,
    /// 持续动效单调时钟（毫秒），确保读档/回退后相位连续衔接。
    #[serde(default)]
    pub anim_clock_ms: u64,
}

/// 单槽位连续补间动画指令（由 `move`/`fade`/`scale`/`rot`/`shake` 产生，仅本帧瞬态下发，不进入持久化快照）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SlotMotionKind {
    Move {
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
        ease: String,
    },
    Fade {
        from_alpha: u8,
        to_alpha: u8,
    },
    Scale {
        from_sx: f32,
        from_sy: f32,
        to_sx: f32,
        to_sy: f32,
    },
    Rot {
        from_deg: f32,
        to_deg: f32,
    },
    Shake {
        amp_x: i32,
        amp_y: i32,
        cycles: u32,
    },
}

/// 绑定到具体舞台槽位的补间规格。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotMotionSpec {
    pub slot_key: LayerKey,
    pub duration_ms: u32,
    pub kind: SlotMotionKind,
}

/// 舞台原子提交产出的最小增量 Diff。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StageCommitDelta {
    /// 新增或发生属性变更的槽位（已平铺合成 `pl` 父子 2D 仿射变换与当前持续动效时刻）。
    pub upserted: Vec<(LayerKey, LayerSlotState)>,
    /// 本次被移除/清空的槽位键。
    pub removed: Vec<LayerKey>,
    /// 本次提交携带的转场（Instant Commit 时强制为 `duration_ms == 0`）。
    pub transition: Option<TransitionSpec>,
    /// 本次提交携带的连续补间动画列表（Instant Commit 时恒为空）。
    pub motions: Vec<SlotMotionSpec>,
    /// 是否发生任何实质变化。
    pub changed: bool,
    /// 是否为每帧持续循环动效（`mcmove`/`mcarc`/`mcscalecos` 等）产出的轻量平铺刷新帧。
    #[serde(default)]
    pub continuous_tick: bool,
}

/// 双缓冲舞台核心控制器。
#[derive(Debug, Clone, Default)]
pub struct DoubleBufferedStage {
    /// 当前已提交呈现的舞台槽位表（保留原始局部坐标与 `parent_plane`/`continuous_anims`）。
    pub committed: BTreeMap<LayerKey, LayerSlotState>,
    /// 正在编辑的暂存舞台槽位表。
    pub staging: BTreeMap<LayerKey, LayerSlotState>,
    /// 待消费的临时转场规格（提交后立即清空，严禁残留至下一帧）。
    pub pending_wipe: Option<TransitionSpec>,
    /// 待消费的连续补间指令（提交后立即清空，Instant Commit 时丢弃）。
    pub pending_motions: Vec<SlotMotionSpec>,
    /// 经当前 Profile 校准后的 `vram.xml` 平面表。
    pub calibrated_planes: Vec<VramPlaneConfig>,
    /// 逻辑画布中心 `(w/2, h/2)`（`vram.xml` 未显式定义平面时的默认原点）。
    pub screen_center: (i32, i32),
    /// 持续循环动画全局时钟（毫秒）。
    pub anim_clock_ms: u64,
}

impl DoubleBufferedStage {
    /// 构造并按当前 Profile 校准 `vram.xml` 坐标系。
    pub fn new(vram: Option<&VramConfig>, profile: &GameProfile) -> Self {
        let calibrated_planes = vram
            .map(|v| calibrate_vram_planes(v, profile))
            .unwrap_or_default();
        Self {
            committed: BTreeMap::new(),
            staging: BTreeMap::new(),
            pending_wipe: None,
            pending_motions: Vec::new(),
            calibrated_planes,
            screen_center: profile.screen_center(),
            anim_clock_ms: 0,
        }
    }

    /// 返回指定 `pl <slot>` 经 `vram.xml` 校准后的默认 `(pos_x, pos_y, base_x, base_y)`。
    pub fn plane_default_geometry(&self, slot: usize) -> (i32, i32, i32, i32) {
        let target_name = format!("pl{slot:02}");
        if let Some(p) = self
            .calibrated_planes
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&target_name))
        {
            (p.pos_x, p.pos_y, p.base_x, p.base_y)
        } else {
            let (cx, cy) = self.screen_center;
            (cx, cy, cx, cy)
        }
    }

    /// 导出可序列化双缓冲快照。
    pub fn snapshot(&self) -> StageSnapshot {
        StageSnapshot {
            committed: self.committed.clone(),
            staging: self.staging.clone(),
            anim_clock_ms: self.anim_clock_ms,
        }
    }

    /// 以 Instant Commit（0 耗时）从快照恢复舞台，并产出相对旧 `committed` 的完整平铺 Diff。
    pub fn restore_instant(&mut self, snap: StageSnapshot) -> StageCommitDelta {
        let old_eff = self.build_effective_map(&self.committed, self.anim_clock_ms);
        self.committed = snap.committed;
        self.staging = snap.staging;
        self.anim_clock_ms = snap.anim_clock_ms;
        self.pending_wipe = None;
        self.pending_motions.clear();
        let new_eff = self.build_effective_map(&self.committed, self.anim_clock_ms);
        compute_stage_diff(&old_eff, &new_eff, Some(TransitionSpec::instant()))
    }

    /// 记录一条待下发的连续补间动画。
    pub fn stage_push_motion(&mut self, spec: SlotMotionSpec) {
        self.pending_motions.push(spec);
    }

    /// 计算从历史 `old_committed` 到当前 `self.committed` 的净 Instant Diff（供 `> Next` 跨场景跳转使用）。
    pub fn diff_since_committed(&self, old_committed: &BTreeMap<LayerKey, LayerSlotState>) -> StageCommitDelta {
        let old_eff = self.build_effective_map(old_committed, self.anim_clock_ms);
        let new_eff = self.build_effective_map(&self.committed, self.anim_clock_ms);
        compute_stage_diff(&old_eff, &new_eff, Some(TransitionSpec::instant()))
    }

    /// 返回当前已提交舞台的完整平铺有效槽位列表（已过滤纯变换载体空 `Pl` 并应用父子 2D 仿射与当前持续动效求值，供读档补绘使用）。
    pub fn effective_committed_entries(&self) -> Vec<(LayerKey, LayerSlotState)> {
        self.build_effective_map(&self.committed, self.anim_clock_ms)
            .into_iter()
            .collect()
    }

    /// 暂存区设置或更新指定槽位。
    pub fn stage_upsert(&mut self, key: LayerKey, state: LayerSlotState) {
        self.staging.insert(key, state);
    }

    /// 暂存区获取可变槽位引用。
    pub fn stage_get_mut(&mut self, key: LayerKey) -> Option<&mut LayerSlotState> {
        self.staging.get_mut(&key)
    }

    /// 暂存区清空单个槽位。
    pub fn stage_remove(&mut self, key: LayerKey) {
        self.staging.remove(&key);
    }

    /// 暂存区清空某分组下全部槽位（对应裸 `bg` / `cg` / `fg` / `eg` / `pl` / `fw`）。
    pub fn stage_clear_group(&mut self, group: LayerGroup) {
        self.staging.retain(|k, _| k.group != group);
    }

    /// 检查当前已提交舞台中是否存在任意活跃的持续循环动画（供表现层按需触发每帧推进）。
    pub fn has_active_continuous_anims(&self) -> bool {
        self.committed
            .values()
            .any(|st| !st.continuous_anims.is_empty())
    }

    /// 按 `dt_ms` 推进持续循环动画时钟，计算受影响槽位的平铺世界变换并返回轻量 `StageCommitDelta`。
    pub fn tick_continuous(&mut self, dt_ms: u32) -> StageCommitDelta {
        if dt_ms == 0 || !self.has_active_continuous_anims() {
            return StageCommitDelta::default();
        }
        self.anim_clock_ms = self.anim_clock_ms.saturating_add(dt_ms as u64);

        // 收集带活跃持续动画的平面索引集合
        let mut animated_planes = std::collections::HashSet::new();
        for (k, st) in &self.committed {
            if k.group == LayerGroup::Pl && !st.continuous_anims.is_empty() {
                animated_planes.insert(k.slot);
            }
        }

        let mut upserted = Vec::new();
        for (k, st) in &self.committed {
            let affected_self = !st.continuous_anims.is_empty() && k.group != LayerGroup::Pl;
            let affected_by_pl = st
                .parent_plane
                .map(|p| p > 0 && animated_planes.contains(&p))
                .unwrap_or(false);
            let animated_solid_pl = k.group == LayerGroup::Pl
                && !st.continuous_anims.is_empty()
                && (!st.asset.is_empty() || st.solid_rect.is_some());
            if affected_self || affected_by_pl || animated_solid_pl {
                let eff = self.compute_effective_slot_in(&self.committed, *k, st, self.anim_clock_ms);
                upserted.push((*k, eff));
            }
        }

        let changed = !upserted.is_empty();
        StageCommitDelta {
            upserted,
            removed: Vec::new(),
            transition: None,
            motions: Vec::new(),
            changed,
            continuous_tick: true,
        }
    }

    /// 计算单槽位在指定时钟时刻叠加自身持续动画与 `pl` 父子 2D 仿射变换后的世界态（供单测与提交复用）。
    pub fn compute_effective_slot(&self, key: LayerKey, st: &LayerSlotState) -> LayerSlotState {
        self.compute_effective_slot_in(&self.committed, key, st, self.anim_clock_ms)
    }

    fn build_effective_map(
        &self,
        map: &BTreeMap<LayerKey, LayerSlotState>,
        clock_ms: u64,
    ) -> BTreeMap<LayerKey, LayerSlotState> {
        let mut out = BTreeMap::new();
        for (k, st) in map {
            // 纯变换载体 Pl（无图像且无纯色矩形）仅作为父平面矩阵源，不下发为空贴图槽位干扰表现层
            if k.group == LayerGroup::Pl && st.asset.is_empty() && st.solid_rect.is_none() {
                continue;
            }
            out.insert(*k, self.compute_effective_slot_in(map, *k, st, clock_ms));
        }
        out
    }

    fn compute_effective_slot_in(
        &self,
        map: &BTreeMap<LayerKey, LayerSlotState>,
        key: LayerKey,
        st: &LayerSlotState,
        clock_ms: u64,
    ) -> LayerSlotState {
        let mut eff = eval_slot_self_anims(st, clock_ms);
        if key.group != LayerGroup::Pl {
            if let Some(pl_idx) = st.parent_plane {
                if pl_idx > 0 {
                    let (px, py, psx, psy, prot, palpha, pvis, pbx, pby) =
                        if let Some(pl_raw) = map.get(&LayerKey::new(LayerGroup::Pl, pl_idx)) {
                            let pl_eff = eval_slot_self_anims(pl_raw, clock_ms);
                            (
                                pl_eff.x as f32,
                                pl_eff.y as f32,
                                pl_eff.scale_x,
                                pl_eff.scale_y,
                                pl_eff.rot_deg,
                                pl_eff.alpha,
                                pl_eff.visible,
                                pl_raw.base_x as f32,
                                pl_raw.base_y as f32,
                            )
                        } else {
                            let (dx, dy, dbx, dby) = self.plane_default_geometry(pl_idx);
                            (dx as f32, dy as f32, 1.0, 1.0, 0.0, 255, true, dbx as f32, dby as f32)
                        };

                    // 标准 2D 仿射变换链：T(pl_pos) · R(pl_rot) · S(pl_scale) · T(child_local)
                    // 其中 child_local = (child_pos - pl_base)
                    let lx = (eff.x as f32 - pbx) * psx;
                    let ly = (eff.y as f32 - pby) * psy;
                    let rad = prot.to_radians();
                    let cos_r = rad.cos();
                    let sin_r = rad.sin();
                    let rx = lx * cos_r - ly * sin_r;
                    let ry = lx * sin_r + ly * cos_r;

                    eff.x = (px + rx).round() as i32;
                    eff.y = (py + ry).round() as i32;
                    eff.scale_x *= psx;
                    eff.scale_y *= psy;
                    eff.rot_deg += prot;
                    eff.alpha = (((eff.alpha as u32) * (palpha as u32)) / 255) as u8;
                    eff.visible = eff.visible && pvis;
                }
            }
        }
        eff
    }

    /// 检查暂存区图层本身是否相对已提交区存在未提交改动（不含纯 `pending_wipe` 预设）。
    pub fn has_pending_layer_changes(&self) -> bool {
        self.staging != self.committed || !self.pending_motions.is_empty()
    }

    /// 检查暂存区是否相对已提交区存在未提交改动或待消费转场。
    pub fn has_pending_changes(&self) -> bool {
        self.staging != self.committed || self.pending_wipe.is_some() || !self.pending_motions.is_empty()
    }

    /// 将 `staging` 原子提交到 `committed`，生成增量 `StageCommitDelta`，并清空临时 `pending_wipe`。
    ///
    /// - `explicit_transition`: 若由 `rdraw`/`draw`/`rwipe` 指定则优先采用，否则消费 `pending_wipe`；
    /// - `instant`: Skip 模式或回退/读档恢复时为 `true`，强制将转场耗时归零。
    pub fn commit(
        &mut self,
        explicit_transition: Option<TransitionSpec>,
        instant: bool,
    ) -> StageCommitDelta {
        let queued = self.pending_wipe.take();
        let motions = if instant {
            self.pending_motions.clear();
            Vec::new()
        } else {
            std::mem::take(&mut self.pending_motions)
        };
        let mut trans = explicit_transition.or(queued);
        if instant {
            trans = Some(TransitionSpec::instant());
        }
        let raw_changed = self.staging != self.committed;
        let old_eff = self.build_effective_map(&self.committed, self.anim_clock_ms);
        let new_eff = self.build_effective_map(&self.staging, self.anim_clock_ms);
        let mut diff = compute_stage_diff(&old_eff, &new_eff, trans);
        let expanded_motions = self.expand_plane_motions(motions, &self.staging, &new_eff);
        if !expanded_motions.is_empty() {
            diff.motions = expanded_motions;
            diff.changed = true;
        }
        if raw_changed || diff.changed {
            self.committed = self.staging.clone();
        }
        diff
    }

    /// 将作用于纯变换载体空 `Pl` 的一次性补间（`shake`/`fade`/`move`/`scale`/`rot`）扇出透传给所有绑定子槽位，
    /// 彻底避免全盘 300+ 次 `pl <n> shake` 与 `pl <n> move/fade/mrot` 因空 `Pl` 无可视节点被静默丢弃。
    fn expand_plane_motions(
        &self,
        motions: Vec<SlotMotionSpec>,
        staging: &BTreeMap<LayerKey, LayerSlotState>,
        new_eff: &BTreeMap<LayerKey, LayerSlotState>,
    ) -> Vec<SlotMotionSpec> {
        let mut out = Vec::with_capacity(motions.len());
        for m in motions {
            let is_virtual_plane = m.slot_key.group == LayerGroup::Pl
                && !new_eff.contains_key(&m.slot_key);
            if !is_virtual_plane {
                out.push(m);
                continue;
            }
            let pl_slot = m.slot_key.slot;
            let pl_raw = staging.get(&m.slot_key);
            let (pl_x, pl_y, pl_sx, pl_sy, pl_rot, pl_bx, pl_by) = if let Some(p) = pl_raw {
                (p.x as f32, p.y as f32, p.scale_x, p.scale_y, p.rot_deg, p.base_x as f32, p.base_y as f32)
            } else {
                let (dx, dy, dbx, dby) = self.plane_default_geometry(pl_slot);
                (dx as f32, dy as f32, 1.0, 1.0, 0.0, dbx as f32, dby as f32)
            };
            for (ck, cst) in staging {
                if ck.group == LayerGroup::Pl || cst.parent_plane != Some(pl_slot) {
                    continue;
                }
                if !new_eff.contains_key(ck) {
                    continue;
                }
                let child_kind = match &m.kind {
                    SlotMotionKind::Shake { amp_x, amp_y, cycles } => SlotMotionKind::Shake {
                        amp_x: *amp_x,
                        amp_y: *amp_y,
                        cycles: *cycles,
                    },
                    SlotMotionKind::Fade { from_alpha, to_alpha } => SlotMotionKind::Fade {
                        from_alpha: (((cst.alpha as u32) * (*from_alpha as u32)) / 255) as u8,
                        to_alpha: (((cst.alpha as u32) * (*to_alpha as u32)) / 255) as u8,
                    },
                    SlotMotionKind::Move { from_x, from_y, to_x, to_y, ease } => {
                        let lx = (cst.x as f32 - pl_bx) * pl_sx;
                        let ly = (cst.y as f32 - pl_by) * pl_sy;
                        let rad = pl_rot.to_radians();
                        let rx = lx * rad.cos() - ly * rad.sin();
                        let ry = lx * rad.sin() + ly * rad.cos();
                        SlotMotionKind::Move {
                            from_x: (*from_x as f32 + rx).round() as i32,
                            from_y: (*from_y as f32 + ry).round() as i32,
                            to_x: (*to_x as f32 + rx).round() as i32,
                            to_y: (*to_y as f32 + ry).round() as i32,
                            ease: ease.clone(),
                        }
                    }
                    SlotMotionKind::Scale { from_sx, from_sy, to_sx, to_sy } => SlotMotionKind::Scale {
                        from_sx: cst.scale_x * *from_sx,
                        from_sy: cst.scale_y * *from_sy,
                        to_sx: cst.scale_x * *to_sx,
                        to_sy: cst.scale_y * *to_sy,
                    },
                    SlotMotionKind::Rot { from_deg, to_deg } => {
                        let _ = (pl_x, pl_y);
                        SlotMotionKind::Rot {
                            from_deg: cst.rot_deg + *from_deg,
                            to_deg: cst.rot_deg + *to_deg,
                        }
                    }
                };
                out.push(SlotMotionSpec {
                    slot_key: *ck,
                    duration_ms: m.duration_ms,
                    kind: child_kind,
                });
            }
        }
        out
    }
}

/// 在给定单调时钟 `clock_ms` 处对单个槽位的持续循环动画求值。
pub fn eval_slot_self_anims(st: &LayerSlotState, clock_ms: u64) -> LayerSlotState {
    if st.continuous_anims.is_empty() {
        return st.clone();
    }
    let mut out = st.clone();
    let mut cur_x = st.x as f32;
    let mut cur_y = st.y as f32;
    let mut cur_sx = st.scale_x;
    let mut cur_sy = st.scale_y;
    let mut cur_rot = st.rot_deg;
    let mut cur_alpha = st.alpha as f32;

    for anim in &st.continuous_anims {
        match anim {
            &ContinuousAnim::Move {
                period_ms,
                start_x,
                start_y,
                end_x,
                end_y,
                start_clock_ms,
            } => {
                let p = period_ms.max(1) as u64;
                let elapsed = clock_ms.saturating_sub(start_clock_ms);
                let u = (elapsed % p) as f32 / p as f32;
                cur_x = start_x as f32 + (end_x - start_x) as f32 * u;
                cur_y = start_y as f32 + (end_y - start_y) as f32 * u;
            }
            &ContinuousAnim::Arc {
                period_ms,
                start_deg,
                end_deg,
                rx,
                ry,
                start_clock_ms,
            } => {
                let p = period_ms.max(1) as u64;
                let elapsed = clock_ms.saturating_sub(start_clock_ms);
                let u = (elapsed % p) as f32 / p as f32;
                let start_rad = start_deg.to_radians();
                let ang_rad = (start_deg + (end_deg - start_deg) * u).to_radians();
                cur_x += rx * (ang_rad.cos() - start_rad.cos());
                cur_y += ry * (ang_rad.sin() - start_rad.sin());
            }
            &ContinuousAnim::ScaleCos {
                period_x_ms,
                period_y_ms,
                from_sx,
                from_sy,
                to_sx,
                to_sy,
                start_clock_ms,
            } => {
                let elapsed = clock_ms.saturating_sub(start_clock_ms);
                if period_x_ms > 0 {
                    let ux = (elapsed % period_x_ms as u64) as f32 / period_x_ms as f32;
                    let w = 0.5 * (1.0 - (std::f32::consts::TAU * ux).cos());
                    cur_sx = from_sx + (to_sx - from_sx) * w;
                }
                if period_y_ms > 0 {
                    let uy = (elapsed % period_y_ms as u64) as f32 / period_y_ms as f32;
                    let w = 0.5 * (1.0 - (std::f32::consts::TAU * uy).cos());
                    cur_sy = from_sy + (to_sy - from_sy) * w;
                }
            }
            &ContinuousAnim::ScaleSin {
                period_x_ms,
                period_y_ms,
                from_sx,
                from_sy,
                to_sx,
                to_sy,
                start_clock_ms,
            } => {
                let elapsed = clock_ms.saturating_sub(start_clock_ms);
                if period_x_ms > 0 {
                    let ux = (elapsed % period_x_ms as u64) as f32 / period_x_ms as f32;
                    let w = 0.5 * (1.0 + (std::f32::consts::TAU * ux).sin());
                    cur_sx = from_sx + (to_sx - from_sx) * w;
                }
                if period_y_ms > 0 {
                    let uy = (elapsed % period_y_ms as u64) as f32 / period_y_ms as f32;
                    let w = 0.5 * (1.0 + (std::f32::consts::TAU * uy).sin());
                    cur_sy = from_sy + (to_sy - from_sy) * w;
                }
            }
            &ContinuousAnim::Rot {
                period_z_ms,
                start_clock_ms,
            } => {
                if period_z_ms != 0 {
                    let elapsed = clock_ms.saturating_sub(start_clock_ms) as f32;
                    cur_rot += (elapsed / period_z_ms as f32) * 360.0;
                }
            }
            &ContinuousAnim::Fade {
                period_ms,
                from_alpha,
                to_alpha,
                start_clock_ms,
            } => {
                let p = period_ms.max(1) as u64;
                let elapsed = clock_ms.saturating_sub(start_clock_ms);
                let u = (elapsed % p) as f32 / p as f32;
                let w = 0.5 * (1.0 - (std::f32::consts::TAU * u).cos());
                cur_alpha = from_alpha as f32 + (to_alpha as f32 - from_alpha as f32) * w;
            }
            &ContinuousAnim::Shake {
                period_ms,
                amp_x,
                amp_y,
                start_clock_ms,
            } => {
                let p = period_ms.max(1) as u64;
                let elapsed = clock_ms.saturating_sub(start_clock_ms);
                let u = (elapsed % p) as f32 / p as f32;
                let s = (std::f32::consts::TAU * u).sin();
                cur_x += amp_x * s;
                cur_y += amp_y * (std::f32::consts::TAU * u * 1.37).cos();
            }
            ContinuousAnim::Spline {
                points,
                start_clock_ms,
            } => {
                if !points.is_empty() {
                    let total_ms: u64 = points
                        .iter()
                        .map(|(dur, _, _)| (*dur).max(1) as u64)
                        .sum::<u64>()
                        .max(1);
                    let mut rem = clock_ms.saturating_sub(*start_clock_ms) % total_ms;
                    let n = points.len();
                    for idx in 0..n {
                        let seg_ms = points[idx].0.max(1) as u64;
                        if rem < seg_ms || idx + 1 == n {
                            let prev = if idx == 0 { points[n - 1] } else { points[idx - 1] };
                            let curr = points[idx];
                            let u = (rem as f32 / seg_ms as f32).clamp(0.0, 1.0);
                            let w = 0.5 * (1.0 - (std::f32::consts::PI * u).cos());
                            cur_x = prev.1 as f32 + (curr.1 - prev.1) as f32 * w;
                            cur_y = prev.2 as f32 + (curr.2 - prev.2) as f32 * w;
                            break;
                        }
                        rem -= seg_ms;
                    }
                }
            }
        }
    }

    out.x = cur_x.round() as i32;
    out.y = cur_y.round() as i32;
    out.scale_x = cur_sx.clamp(0.0, 100.0);
    out.scale_y = cur_sy.clamp(0.0, 100.0);
    out.rot_deg = cur_rot;
    out.alpha = cur_alpha.round().clamp(0.0, 255.0) as u8;
    out
}

fn compute_stage_diff(
    old: &BTreeMap<LayerKey, LayerSlotState>,
    new: &BTreeMap<LayerKey, LayerSlotState>,
    transition: Option<TransitionSpec>,
) -> StageCommitDelta {
    let mut upserted = Vec::new();
    let mut removed = Vec::new();

    for (k, new_val) in new {
        match old.get(k) {
            Some(old_val) if old_val == new_val => {}
            _ => upserted.push((*k, new_val.clone())),
        }
    }
    for k in old.keys() {
        if !new.contains_key(k) {
            removed.push(*k);
        }
    }
    let changed = !upserted.is_empty() || !removed.is_empty();
    StageCommitDelta {
        upserted,
        removed,
        transition: if changed { transition } else { None },
        motions: Vec::new(),
        changed,
        continuous_tick: false,
    }
}

/// 按当前 Profile 实际分辨率动态校准 `vram.xml` 平面锚点。
///
/// 实证事实：第三部《灰色的乐园》逻辑分辨率为 `1280×720`，但其 `config.int/vram.xml` 与第一/二部字节级相同，
/// `pl00..pl07` 仍静态写着 `base=(512, 288), pos=(512, 288)`（`1024×576` 中心），而 `pl08..pl17` 为 `pos=(640, 360)`。
/// 校准规则：当逻辑画布非 `1024×576` 时，对仍停留在 `(512, 288)` 的 `pl00..pl07` 动态校准为 `(screen_w/2, screen_h/2)`。
pub fn calibrate_vram_planes(vram: &VramConfig, profile: &GameProfile) -> Vec<VramPlaneConfig> {
    let (cx, cy) = profile.screen_center();
    vram.planes
        .iter()
        .cloned()
        .map(|mut pl| {
            let is_legacy_576_center = |x: i32, y: i32| x == 512 && y == 288;
            let is_low_plane = pl
                .name
                .strip_prefix("pl")
                .and_then(|n| n.parse::<usize>().ok())
                .map(|idx| idx <= 7)
                .unwrap_or(false);
            if is_low_plane && (cx != 512 || cy != 288) {
                if is_legacy_576_center(pl.base_x, pl.base_y) {
                    pl.base_x = cx;
                    pl.base_y = cy;
                }
                if is_legacy_576_center(pl.pos_x, pl.pos_y) {
                    pl.pos_x = cx;
                    pl.pos_y = cy;
                }
            }
            pl
        })
        .collect()
}

/// 独立眼眨 (`ats0001`) / 口型 (`ats0002`) 或扩展小贴片锚点（已同时提供画布坐标与合成包围盒局部坐标）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtsPatchAnchor {
    /// 原始标签名（如 `"ats0001"`、`"ats0002"`）。
    pub tag_name: String,
    /// 标签数值编号（如 `1`, `2`）。
    pub ats_id: u32,
    /// 在 HG-3 原始逻辑画布坐标系 `(canvas_w × canvas_h)` 中的坐标与宽高。
    pub canvas_x: i32,
    pub canvas_y: i32,
    pub width: i32,
    pub height: i32,
    /// 相对于 CPU 预合成紧凑包围盒左上角 `(bbox_x, bbox_y)` 的局部坐标。
    pub local_x: i32,
    pub local_y: i32,
    /// 原始 RGBA 辅助色值。
    pub color_rgba: u32,
}

/// CPU 预合成后的单张舞台纹理包（可直接上传 Godot `ImageTexture` 并立即 `drop(rgba)`）。
#[derive(Debug, Clone)]
pub struct ComposedSprite {
    /// 原始资产规格名。
    pub asset_spec: String,
    /// 合成后纹理在逻辑画布中的包围盒左上角 `(bbox_x, bbox_y)`。
    pub bbox_x: i32,
    pub bbox_y: i32,
    /// 合成后逻辑尺寸（降采样超大 CG 仍保留原始逻辑宽高）。
    pub logical_w: u32,
    pub logical_h: u32,
    /// 逻辑画布总尺寸（来自 `stdinfo`）。
    pub canvas_w: u32,
    pub canvas_h: u32,
    /// 相对合成包围盒左上角的渲染对齐锚点（立绘即 `(base_x - bbox_x, base_y - bbox_y)`，背景通常为 `(0, 0)`）。
    pub anchor_x: i32,
    pub anchor_y: i32,
    /// 原始逻辑基准点 `(base_x, base_y)`。
    pub base_x: i32,
    pub base_y: i32,
    /// 实际输出像素尺寸（未降采样时等于 `logical_w/h`）。
    pub pixel_w: u32,
    pub pixel_h: u32,
    /// 实际像素相对逻辑尺寸的缩放因子（超大 CG `< 1.0`，普通资源 `1.0`）。
    pub pixel_scale: f32,
    /// 超大 CG 标记：禁止进常驻 LRU，离场即毁。
    pub non_lru: bool,
    /// 提取出的全部 `atsXXXX` 锚点（含 `ats0001`/`ats0002`）。
    pub ats_anchors: Vec<AtsPatchAnchor>,
    /// Top-Down `RGBA8` 紧凑像素缓冲（长度 = `pixel_w * pixel_h * 4`）。
    pub rgba: Vec<u8>,
}

impl ComposedSprite {
    /// 计算本合成图放在舞台坐标 `(stage_x, stage_y)` 时的逻辑左上角位置。
    ///
    /// - 对立绘/锚点图（`base_x != 0 || base_y != 0`）：以 `(base_x, base_y)` 对齐 `(stage_x, stage_y)`，
    ///   即左上角 = `(stage_x - anchor_x, stage_y - anchor_y)`；
    /// - 对全屏背景/CG（`base_x == 0 && base_y == 0`）：以 `(offset_x, offset_y)` 对齐 `(stage_x, stage_y)`，
    ///   即左上角 = `(stage_x + bbox_x, stage_y + bbox_y)`。
    pub fn stage_top_left(&self, stage_x: i32, stage_y: i32) -> (i32, i32) {
        if self.base_x != 0 || self.base_y != 0 {
            (stage_x - self.anchor_x, stage_y - self.anchor_y)
        } else {
            (stage_x + self.bbox_x, stage_y + self.bbox_y)
        }
    }
}

/// 将 CatSystem2 资产规格串展开为待叠加的 VFS `.hg3` 文件路径列表。
///
/// 实证规则：
/// - 单资源如 `"bg02"` → `["image/bg02.hg3"]`；
/// - 复合立绘如 `"Tama03l,1,1,2,2"` → 依次尝试：
///   - 第 1 段 `"1"` → `image/tama03l_1.hg3`（0 个前导零）
///   - 第 2 段 `"1"` → `image/tama03l_01.hg3`（1 个前导零）
///   - 第 3 段 `"2"` → `image/tama03l_002.hg3`（2 个前导零）
///   - 第 4 段 `"2"` → `image/tama03l_0002.hg3`（3 个前导零）
///   （若某段为 `"0"` 或空则跳过；只保留在 VFS 中真实存在的分层文件）。
pub fn resolve_sprite_layer_paths(vfs: &Cs2Vfs, asset_spec: &str) -> Vec<String> {
    let spec = asset_spec.trim();
    if spec.is_empty() {
        return Vec::new();
    }
    if !spec.contains(',') {
        let lower = spec.to_ascii_lowercase();
        let candidates = if lower.ends_with(".hg3") || lower.ends_with(".png") {
            vec![format!("image/{lower}"), lower]
        } else {
            vec![
                format!("image/{lower}.hg3"),
                format!("{lower}.hg3"),
                format!("image/{lower}.png"),
            ]
        };
        for c in candidates {
            if vfs.exists(&c) {
                return vec![c];
            }
        }
        return Vec::new();
    }

    let mut parts = spec.split(',');
    let prefix = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    if prefix.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (idx, raw_part) in parts.enumerate() {
        let p = raw_part.trim().to_ascii_lowercase();
        if p.is_empty() || p == "0" {
            continue;
        }
        let zeros = "0".repeat(idx);
        let cand = format!("image/{prefix}_{zeros}{p}.hg3");
        if vfs.exists(&cand) {
            out.push(cand);
            continue;
        }
        // 兼容极少数两位数后缀不带额外零或直接根路径形式
        let alt = format!("{prefix}_{zeros}{p}.hg3");
        if vfs.exists(&alt) {
            out.push(alt);
        }
    }
    // 若所有分片均未命中但底座整图存在，回退到底座图
    if out.is_empty() {
        let base_cand = format!("image/{prefix}.hg3");
        if vfs.exists(&base_cand) {
            out.push(base_cand);
        }
    }
    out
}

/// 仅提取指定资产规格的 `atsXXXX` 坐标（不解码像素，供 `cg <slot> attr` 指令微秒级查询）。
pub fn query_sprite_ats_points(vfs: &Cs2Vfs, asset_spec: &str) -> BTreeMap<u32, (i32, i32)> {
    let mut map = BTreeMap::new();
    let paths = resolve_sprite_layer_paths(vfs, asset_spec);
    let opts = Hg3DecodeOptions {
        decode_pixels: false,
        downsample_oversized: false,
    };
    for p in paths {
        if let Ok(bytes) = vfs.read_bytes(&p) {
            if let Ok(img) = Hg3Image::decode_with_options(&bytes, opts) {
                if let Some(entry) = img.entries.first() {
                    for (id, x, y, _, _, _) in extract_entry_ats(entry) {
                        map.entry(id).or_insert((x, y));
                    }
                }
            }
        }
    }
    map
}

/// 从 VFS 读取并 CPU 预合成指定资产（单图 / 多部件立绘差分 / 纯色块），返回紧凑包围盒 `ComposedSprite`。
pub fn compose_sprite_from_vfs(
    vfs: &Cs2Vfs,
    asset_spec: &str,
    solid_rect: Option<(u32, u32, u32)>,
    profile: &GameProfile,
) -> Result<ComposedSprite> {
    // 1. 纯色块或关键字（"black" / "white" / "$AARRGGBB"）
    if let Some((argb, w, h)) = solid_rect.or_else(|| parse_builtin_solid(asset_spec, profile)) {
        let w = w.max(1);
        let h = h.max(1);
        let a = ((argb >> 24) & 0xFF) as u8;
        let r = ((argb >> 16) & 0xFF) as u8;
        let g = ((argb >> 8) & 0xFF) as u8;
        let b = (argb & 0xFF) as u8;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[0] = r;
            px[1] = g;
            px[2] = b;
            px[3] = a;
        }
        return Ok(ComposedSprite {
            asset_spec: asset_spec.to_string(),
            bbox_x: 0,
            bbox_y: 0,
            logical_w: w,
            logical_h: h,
            canvas_w: profile.screen_width,
            canvas_h: profile.screen_height,
            anchor_x: 0,
            anchor_y: 0,
            base_x: 0,
            base_y: 0,
            pixel_w: w,
            pixel_h: h,
            pixel_scale: 1.0,
            non_lru: false,
            ats_anchors: Vec::new(),
            rgba,
        });
    }

    let paths = resolve_sprite_layer_paths(vfs, asset_spec);
    if paths.is_empty() {
        return Err(Cs2Error::NotFound(format!("找不到图像资产: {asset_spec}")));
    }

    let mut decoded_layers: Vec<(Hg3DecodedFrame, Vec<(u32, i32, i32, i32, i32, u32)>)> =
        Vec::with_capacity(paths.len());
    for p in &paths {
        let bytes = vfs.read_bytes(p)?;
        let stem = extract_asset_stem(p);
        let meta_opts = Hg3DecodeOptions {
            decode_pixels: false,
            downsample_oversized: false,
        };
        if let Ok(meta_img) = Hg3Image::decode_with_options(&bytes, meta_opts) {
            if let Some(meta_entry) = meta_img.entries.first() {
                if let Some((pw, ph, rgba)) =
                    resolve_evb_png_override_rgba(vfs, &stem, meta_entry.entry_id, 0)
                {
                    let st = meta_entry.stdinfo;
                    let ats = extract_entry_ats(meta_entry);
                    let logical_w = if st.width > 0 { st.width } else { pw };
                    let logical_h = if st.height > 0 { st.height } else { ph };
                    let pixel_scale = if logical_w > 0 {
                        pw as f32 / logical_w as f32
                    } else {
                        1.0
                    };
                    let frame = Hg3DecodedFrame {
                        tag_name: format!("evb_png_{}", meta_entry.entry_id),
                        logical_w,
                        logical_h,
                        offset_x: st.offset_x,
                        offset_y: st.offset_y,
                        base_x: st.base_x,
                        base_y: st.base_y,
                        canvas_w: st.canvas_width,
                        canvas_h: st.canvas_height,
                        pixel_w: pw,
                        pixel_h: ph,
                        pixel_scale,
                        non_lru: false,
                        rgba,
                    };
                    decoded_layers.push((frame, ats));
                    continue;
                }
            }
        }

        let img = Hg3Image::decode(&bytes)?;
        let entry = img
            .entries
            .into_iter()
            .next()
            .ok_or_else(|| Cs2Error::InvalidFormat(format!("{p}: HG-3 无可用 Entry")))?;
        let ats = extract_entry_ats(&entry);
        let frame = entry
            .frames
            .into_iter()
            .next()
            .ok_or_else(|| Cs2Error::InvalidFormat(format!("{p}: HG-3 无可解码像素帧")))?;
        decoded_layers.push((frame, ats));
    }

    // 2. 单层快路径（完美保留超大 CG 降采样 `pixel_scale` 与 `non_lru` 契约，零额外拷贝）
    if decoded_layers.len() == 1 {
        let (frame, raw_ats) = decoded_layers.into_iter().next().unwrap();
        let bbox_x = frame.offset_x;
        let bbox_y = frame.offset_y;
        let ats_anchors = raw_ats
            .into_iter()
            .map(|(id, ax, ay, aw, ah, col)| AtsPatchAnchor {
                tag_name: format!("ats{id:04}"),
                ats_id: id,
                canvas_x: ax,
                canvas_y: ay,
                width: aw,
                height: ah,
                local_x: ax - bbox_x,
                local_y: ay - bbox_y,
                color_rgba: col,
            })
            .collect();
        return Ok(ComposedSprite {
            asset_spec: asset_spec.to_string(),
            bbox_x,
            bbox_y,
            logical_w: frame.logical_w,
            logical_h: frame.logical_h,
            canvas_w: frame.canvas_w,
            canvas_h: frame.canvas_h,
            anchor_x: frame.base_x - bbox_x,
            anchor_y: frame.base_y - bbox_y,
            base_x: frame.base_x,
            base_y: frame.base_y,
            pixel_w: frame.pixel_w,
            pixel_h: frame.pixel_h,
            pixel_scale: frame.pixel_scale,
            non_lru: frame.non_lru,
            ats_anchors,
            rgba: frame.rgba,
        });
    }

    // 3. 多层立绘差分 CPU 紧凑包围盒预合成（底图 + 服装 + 静态表情）
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut canvas_w = 0u32;
    let mut canvas_h = 0u32;
    let mut base_x = 0i32;
    let mut base_y = 0i32;
    let mut any_non_lru = false;

    for (f, _) in &decoded_layers {
        min_x = min_x.min(f.offset_x);
        min_y = min_y.min(f.offset_y);
        max_x = max_x.max(f.offset_x + f.pixel_w as i32);
        max_y = max_y.max(f.offset_y + f.pixel_h as i32);
        canvas_w = canvas_w.max(f.canvas_w);
        canvas_h = canvas_h.max(f.canvas_h);
        if base_x == 0 && base_y == 0 && (f.base_x != 0 || f.base_y != 0) {
            base_x = f.base_x;
            base_y = f.base_y;
        }
        any_non_lru |= f.non_lru;
    }

    let bbox_w = (max_x - min_x).max(1) as u32;
    let bbox_h = (max_y - min_y).max(1) as u32;
    let mut out_rgba = vec![0u8; (bbox_w as usize) * (bbox_h as usize) * 4];
    let mut ats_dedup: BTreeMap<u32, AtsPatchAnchor> = BTreeMap::new();

    for (frame, raw_ats) in decoded_layers {
        let dx = frame.offset_x - min_x;
        let dy = frame.offset_y - min_y;
        alpha_blit_src_over(
            &mut out_rgba,
            bbox_w,
            bbox_h,
            &frame.rgba,
            frame.pixel_w,
            frame.pixel_h,
            dx,
            dy,
            255,
        );
        for (id, ax, ay, aw, ah, col) in raw_ats {
            ats_dedup.entry(id).or_insert(AtsPatchAnchor {
                tag_name: format!("ats{id:04}"),
                ats_id: id,
                canvas_x: ax,
                canvas_y: ay,
                width: aw,
                height: ah,
                local_x: ax - min_x,
                local_y: ay - min_y,
                color_rgba: col,
            });
        }
    }

    Ok(ComposedSprite {
        asset_spec: asset_spec.to_string(),
        bbox_x: min_x,
        bbox_y: min_y,
        logical_w: bbox_w,
        logical_h: bbox_h,
        canvas_w,
        canvas_h,
        anchor_x: base_x - min_x,
        anchor_y: base_y - min_y,
        base_x,
        base_y,
        pixel_w: bbox_w,
        pixel_h: bbox_h,
        pixel_scale: 1.0,
        non_lru: any_non_lru,
        ats_anchors: ats_dedup.into_values().collect(),
        rgba: out_rgba,
    })
}

fn parse_builtin_solid(spec: &str, profile: &GameProfile) -> Option<(u32, u32, u32)> {
    let lo = spec.trim().to_ascii_lowercase();
    if lo == "black" {
        return Some((0xFF00_0000, profile.screen_width, profile.screen_height));
    }
    if lo == "white" {
        return Some((0xFFFF_FFFF, profile.screen_width, profile.screen_height));
    }
    parse_cs2_color_hex(&lo).map(|c| (c, profile.screen_width, profile.screen_height))
}

fn extract_entry_ats(entry: &Hg3Entry) -> Vec<(u32, i32, i32, i32, i32, u32)> {
    let mut out = Vec::new();
    for t in &entry.tags {
        if let Some(suffix) = t.tag_name.strip_prefix("ats") {
            if t.head_bytes.len() >= 20 {
                if let Ok(id) = suffix.parse::<u32>() {
                    let x = i32::from_le_bytes(t.head_bytes[0..4].try_into().unwrap());
                    let y = i32::from_le_bytes(t.head_bytes[4..8].try_into().unwrap());
                    let w = i32::from_le_bytes(t.head_bytes[8..12].try_into().unwrap());
                    let h = i32::from_le_bytes(t.head_bytes[12..16].try_into().unwrap());
                    let col = u32::from_le_bytes(t.head_bytes[16..20].try_into().unwrap());
                    out.push((id, x, y, w, h, col));
                }
            }
        }
    }
    out
}

/// 标准 Porter-Duff `SrcOver` 软件像素合成（支持全局槽位不透明度 `slot_alpha`）。
#[allow(clippy::too_many_arguments)]
pub fn alpha_blit_src_over(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_x: i32,
    dst_y: i32,
    slot_alpha: u8,
) {
    if slot_alpha == 0 || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return;
    }
    let start_x = dst_x.max(0);
    let start_y = dst_y.max(0);
    let end_x = (dst_x + src_w as i32).min(dst_w as i32);
    let end_y = (dst_y + src_h as i32).min(dst_h as i32);
    if start_x >= end_x || start_y >= end_y {
        return;
    }

    for py in start_y..end_y {
        let sy = (py - dst_y) as usize;
        let dy = py as usize;
        for px in start_x..end_x {
            let sx = (px - dst_x) as usize;
            let dx = px as usize;
            let si = (sy * src_w as usize + sx) * 4;
            let sa = ((src[si + 3] as u32 * slot_alpha as u32) + 127) / 255;
            if sa == 0 {
                continue;
            }
            let di = (dy * dst_w as usize + dx) * 4;
            if sa == 255 {
                dst[di] = src[si];
                dst[di + 1] = src[si + 1];
                dst[di + 2] = src[si + 2];
                dst[di + 3] = 255;
            } else {
                let da = dst[di + 3] as u32;
                let inv_sa = 255 - sa;
                let out_a = sa + (da * inv_sa + 127) / 255;
                if out_a == 0 {
                    continue;
                }
                for c in 0..3 {
                    let sc = src[si + c] as u32;
                    let dc = dst[di + c] as u32;
                    let premul = sc * sa + ((dc * da + 127) / 255) * inv_sa;
                    dst[di + c] = (premul / out_a).min(255) as u8;
                }
                dst[di + 3] = out_a.min(255) as u8;
            }
        }
    }
}

/// 将已提交舞台渲染为整屏逻辑分辨率 `(screen_w × screen_h)` RGBA8 帧（供阶段合成验证与截图目检）。
///
/// 完整处理：
/// - 按 `z_order` 升序绘制；
/// - 正确处理超大降采样 CG（`pixel_scale < 1.0` 时按逻辑尺寸双线性/最近邻回放至逻辑窗口）；
/// - 正确处理立绘 `base` 锚点对齐与 `scale_x`/`scale_y` 缩放。
pub fn render_committed_stage_to_rgba(
    stage: &BTreeMap<LayerKey, LayerSlotState>,
    vfs: &Cs2Vfs,
    profile: &GameProfile,
) -> Vec<u8> {
    let sw = profile.screen_width;
    let sh = profile.screen_height;
    let mut canvas = vec![0u8; (sw as usize) * (sh as usize) * 4];
    // 不透明黑底
    for px in canvas.chunks_exact_mut(4) {
        px[3] = 255;
    }

    let mut ordered: Vec<&LayerSlotState> = stage
        .values()
        .filter(|s| s.visible && s.alpha > 0 && (!s.asset.is_empty() || s.solid_rect.is_some()))
        .collect();
    ordered.sort_by_key(|s| s.z_order);

    for slot in ordered {
        let Ok(sprite) = compose_sprite_from_vfs(vfs, &slot.asset, slot.solid_rect, profile) else {
            continue;
        };
        let (tl_x, tl_y) = if sprite.base_x != 0 || sprite.base_y != 0 {
            (
                slot.x - ((sprite.anchor_x as f32) * slot.scale_x).round() as i32,
                slot.y - ((sprite.anchor_y as f32) * slot.scale_y).round() as i32,
            )
        } else {
            sprite.stage_top_left(slot.x, slot.y)
        };
        let draw_w = ((sprite.logical_w as f32) * slot.scale_x).round().max(1.0) as i32;
        let draw_h = ((sprite.logical_h as f32) * slot.scale_y).round().max(1.0) as i32;

        if draw_w as u32 == sprite.pixel_w && draw_h as u32 == sprite.pixel_h {
            alpha_blit_src_over(
                &mut canvas,
                sw,
                sh,
                &sprite.rgba,
                sprite.pixel_w,
                sprite.pixel_h,
                tl_x,
                tl_y,
                slot.alpha,
            );
        } else {
            // 按逻辑尺寸重采样绘制（覆盖超大降采样 CG `pixel_scale < 1.0` 与脚本 `scale` 缩放）
            let start_x = tl_x.max(0);
            let start_y = tl_y.max(0);
            let end_x = (tl_x + draw_w).min(sw as i32);
            let end_y = (tl_y + draw_h).min(sh as i32);
            if start_x >= end_x || start_y >= end_y {
                continue;
            }
            for py in start_y..end_y {
                let sy = (((py - tl_y) as f32 / draw_h as f32) * sprite.pixel_h as f32)
                    .floor()
                    .clamp(0.0, (sprite.pixel_h - 1) as f32) as usize;
                for px in start_x..end_x {
                    let sx = (((px - tl_x) as f32 / draw_w as f32) * sprite.pixel_w as f32)
                        .floor()
                        .clamp(0.0, (sprite.pixel_w - 1) as f32) as usize;
                    let si = (sy * sprite.pixel_w as usize + sx) * 4;
                    let sa = ((sprite.rgba[si + 3] as u32 * slot.alpha as u32) + 127) / 255;
                    if sa == 0 {
                        continue;
                    }
                    let di = (py as usize * sw as usize + px as usize) * 4;
                    let inv = 255 - sa;
                    for c in 0..3 {
                        let sc = sprite.rgba[si + c] as u32;
                        let dc = canvas[di + c] as u32;
                        canvas[di + c] = ((sc * sa + dc * inv + 127) / 255) as u8;
                    }
                    canvas[di + 3] = 255;
                }
            }
        }
    }

    canvas
}

/// 纯 Rust 零额外依赖将 `RGBA8` 像素写出为标准 PNG 文件（供验证截图落盘与目检）。
pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = Vec::with_capacity((width as usize * height as usize) / 2 + 128);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    fn push_chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(ty);
        out.extend_from_slice(data);
        let mut crc = 0xFFFF_FFFFu32;
        for &b in ty.iter().chain(data.iter()) {
            crc ^= b as u32;
            for _ in 0..8 {
                if (crc & 1) != 0 {
                    crc = (crc >> 1) ^ 0xEDB8_8320;
                } else {
                    crc >>= 1;
                }
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    }

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    push_chunk(&mut out, b"IHDR", &ihdr);

    let row_bytes = width as usize * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw)?;
    let idat = enc.finish()?;
    push_chunk(&mut out, b"IDAT", &idat);
    push_chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out)?;
    Ok(())
}

/// 单个 UI `.hg3` Entry 的解码像素与逻辑布局元数据。
#[derive(Debug, Clone)]
pub struct UiEntryRgba {
    pub entry_id: u32,
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub rgba: Vec<u8>,
}

/// 仅含几何元数据的 HG-3 Entry 描述（不解码像素，用于读取 `sys_mwnd.hg3` 布局基准）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiEntryMeta {
    pub entry_id: u32,
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub canvas_w: u32,
    pub canvas_h: u32,
}

/// 仅解析 `.hg3` 文件中多个指定 `entry_id` 的几何元数据（零像素解码，供 HUD 布局参数化初始化一次调用）。
pub fn decode_hg3_entries_metadata(
    vfs: &Cs2Vfs,
    asset_name: &str,
    entry_ids: &[u32],
) -> Result<BTreeMap<u32, UiEntryMeta>> {
    let lower = asset_name.trim().to_ascii_lowercase();
    let base = if lower.ends_with(".hg3") {
        lower
    } else {
        format!("{lower}.hg3")
    };
    let candidates = [base.clone(), format!("image/{base}")];
    let bytes = candidates
        .iter()
        .find_map(|p| vfs.read_bytes(p).ok())
        .ok_or_else(|| Cs2Error::NotFound(format!("找不到 HG-3 UI 资产: {asset_name}")))?;

    let opts = Hg3DecodeOptions {
        decode_pixels: false,
        downsample_oversized: false,
    };
    let img = Hg3Image::decode_with_options(&bytes, opts)?;
    let mut out = BTreeMap::new();
    for entry in img.entries {
        if entry_ids.contains(&entry.entry_id) && !out.contains_key(&entry.entry_id) {
            let st = entry.stdinfo;
            out.insert(
                entry.entry_id,
                UiEntryMeta {
                    entry_id: entry.entry_id,
                    width: st.width,
                    height: st.height,
                    offset_x: st.offset_x,
                    offset_y: st.offset_y,
                    canvas_w: st.canvas_width,
                    canvas_h: st.canvas_height,
                },
            );
        }
    }
    Ok(out)
}

/// 提取资产路径的小写裸文件名（去除目录前缀与 `.hg3`/`.png` 后缀）。
pub fn extract_asset_stem(asset_or_path: &str) -> String {
    let norm = asset_or_path.trim().replace('\\', "/").to_ascii_lowercase();
    let file = norm.rsplit('/').next().unwrap_or(&norm);
    file.strip_suffix(".hg3")
        .or_else(|| file.strip_suffix(".png"))
        .unwrap_or(file)
        .to_string()
}

/// 构造第二部 EVB 汉化 PNG 覆写路径：`_pic/<asset>/<asset>_<eid>_<frame:03>.png`。
pub fn evb_png_override_path(asset_stem: &str, entry_id: u32, frame_idx: usize) -> String {
    let stem = extract_asset_stem(asset_stem);
    format!("_pic/{stem}/{stem}_{entry_id}_{frame_idx:03}.png")
}

/// 将标准 PNG 字节流解码为 Top-Down `RGBA8` 紧凑像素缓冲 `(width, height, rgba)`。
pub fn decode_png_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| Cs2Error::InvalidFormat(format!("PNG 头部解析失败: {e}")))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| Cs2Error::InvalidFormat(format!("PNG 像素解码失败: {e}")))?;
    let w = info.width;
    let h = info.height;
    let raw = &buf[..info.buffer_size()];
    let pixel_count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| Cs2Error::InvalidFormat("PNG 尺寸溢出".into()))?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => {
            let need = pixel_count * 4;
            if raw.len() < need {
                return Err(Cs2Error::Truncated("PNG RGBA 像素缓冲不足".into()));
            }
            raw[..need].to_vec()
        }
        png::ColorType::Rgb => {
            let need = pixel_count * 3;
            if raw.len() < need {
                return Err(Cs2Error::Truncated("PNG RGB 像素缓冲不足".into()));
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for px in raw[..need].chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let need = pixel_count * 2;
            if raw.len() < need {
                return Err(Cs2Error::Truncated("PNG GA 像素缓冲不足".into()));
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for px in raw[..need].chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            if raw.len() < pixel_count {
                return Err(Cs2Error::Truncated("PNG 灰度像素缓冲不足".into()));
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in &raw[..pixel_count] {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => {
            return Err(Cs2Error::InvalidFormat(format!(
                "不支持的 PNG 颜色类型: {other:?}"
            )));
        }
    };
    Ok((w, h, rgba))
}

/// 检查 VFS（如第二部 `Grisaia2_cn.cpk`）中是否存在指定资产与 Entry 的汉化 PNG 像素覆写。
pub fn resolve_evb_png_override_rgba(
    vfs: &Cs2Vfs,
    asset_stem: &str,
    entry_id: u32,
    frame_idx: usize,
) -> Option<(u32, u32, Vec<u8>)> {
    let png_path = evb_png_override_path(asset_stem, entry_id, frame_idx);
    let png_bytes = vfs.read_bytes(&png_path).ok()?;
    decode_png_rgba8(&png_bytes).ok()
}

/// 从 VFS 解码任意 `.hg3` 文件中指定 `entry_id` 的图像帧（`entry_id < 0` 时取首个 Entry）。
///
/// 路径查找顺序：优先查根路径 `<name>.hg3`（命中 `UPDATE01.INT` 汉化 UI 覆写），其次查 `image/<name>.hg3`；
/// 若 VFS 中存在对应 EVB `_pic/<asset>/<asset>_<eid>_000.png` 汉化贴图，则优先替换 RGBA 像素，
/// 并 **100% 原样保留原 `.hg3` 的 `stdinfo` 几何偏移与画布尺寸**。
pub fn decode_hg3_entry_rgba(
    vfs: &Cs2Vfs,
    asset_name: &str,
    entry_id: i32,
) -> Result<UiEntryRgba> {
    let lower = asset_name.trim().to_ascii_lowercase();
    let stem = extract_asset_stem(&lower);
    let base = if lower.ends_with(".hg3") {
        lower
    } else {
        format!("{lower}.hg3")
    };
    let candidates = [base.clone(), format!("image/{base}")];
    let bytes = candidates
        .iter()
        .find_map(|p| vfs.read_bytes(p).ok())
        .ok_or_else(|| Cs2Error::NotFound(format!("找不到 HG-3 UI 资产: {asset_name}")))?;

    // 优先极速扫描元数据，若命中 EVB 汉化 PNG 覆写则仅替换 RGBA 像素、100% 保留原 .hg3 stdinfo
    let meta_opts = Hg3DecodeOptions {
        decode_pixels: false,
        downsample_oversized: false,
    };
    if let Ok(meta_img) = Hg3Image::decode_with_options(&bytes, meta_opts) {
        let meta_entry = if entry_id < 0 {
            meta_img.entries.into_iter().next()
        } else {
            let want = entry_id as u32;
            meta_img.entries.into_iter().find(|e| e.entry_id == want)
        };
        if let Some(entry) = meta_entry {
            if let Some((pw, ph, rgba)) =
                resolve_evb_png_override_rgba(vfs, &stem, entry.entry_id, 0)
            {
                let st = entry.stdinfo;
                return Ok(UiEntryRgba {
                    entry_id: entry.entry_id,
                    width: pw,
                    height: ph,
                    offset_x: st.offset_x,
                    offset_y: st.offset_y,
                    canvas_w: st.canvas_width,
                    canvas_h: st.canvas_height,
                    rgba,
                });
            }
        }
    }

    let img = Hg3Image::decode(&bytes)?;
    let entry = if entry_id < 0 {
        img.entries.into_iter().next()
    } else {
        let want = entry_id as u32;
        img.entries.into_iter().find(|e| e.entry_id == want)
    }
    .ok_or_else(|| {
        Cs2Error::NotFound(format!(
            "HG-3 资产 {asset_name} 中不存在 entry_id={entry_id}"
        ))
    })?;

    let frame = entry
        .frames
        .into_iter()
        .next()
        .ok_or_else(|| Cs2Error::InvalidFormat(format!("{asset_name}#{entry_id} 无像素帧")))?;

    Ok(UiEntryRgba {
        entry_id: entry.entry_id,
        width: frame.pixel_w,
        height: frame.pixel_h,
        offset_x: frame.offset_x,
        offset_y: frame.offset_y,
        canvas_w: frame.canvas_w,
        canvas_h: frame.canvas_h,
        rgba: frame.rgba,
    })
}

/// 立绘独立眼眨/口型极小子贴片（绝不重合成整张立绘底图）。
#[derive(Debug, Clone)]
pub struct SpriteSubPatch {
    pub patch_name: String,
    pub local_x: i32,
    pub local_y: i32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 单个立绘槽位可用的极小独立眼眨/口型子贴片集合。
#[derive(Debug, Clone, Default)]
pub struct SpriteAnimPatchSet {
    pub blink_patch: Option<SpriteSubPatch>,
    pub lip_patches: Vec<SpriteSubPatch>,
}

/// 为复合立绘（如 `Tama03l,1,1,2,2` 或 `Tama08l,1,1,1,1`）提取极小眼眨/口型独立子贴片，
/// 返回相对主立绘包围盒 `(parent_bbox_x, parent_bbox_y)` 的局部偏移坐标。
pub fn decode_sprite_anim_patches(
    vfs: &Cs2Vfs,
    asset_spec: &str,
    parent_bbox_x: i32,
    parent_bbox_y: i32,
) -> SpriteAnimPatchSet {
    let mut set = SpriteAnimPatchSet::default();
    let spec = asset_spec.trim();
    if !spec.contains(',') {
        return set;
    }
    let parts: Vec<String> = spec
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    if parts.len() < 4 {
        return set;
    }
    let prefix = &parts[0];
    let cur_eye = parts.get(3).map(String::as_str).unwrap_or("");
    let cur_mouth = parts.get(4).map(String::as_str).unwrap_or("");

    // 1. 眼眨极小子贴片：优先挑选与当前表情不同且为常见闭眼/柔和编号的 `_00<c>.hg3`（典型尺寸 ~145×91）
    let blink_candidates = ["9", "d", "l", "4", "b", "c", "2", "1"];
    for cand in blink_candidates {
        if cand == cur_eye {
            continue;
        }
        let path = format!("image/{prefix}_00{cand}.hg3");
        if let Some(patch) = try_decode_small_patch(vfs, &path, parent_bbox_x, parent_bbox_y, 260, 220) {
            set.blink_patch = Some(patch);
            break;
        }
    }

    // 2. 口型极小子贴片：优先读取 `_000<c>.hg3`（典型尺寸 ~53×36），最多取 2 帧开口变体
    let lip_candidates = ["2", "3", "4", "1", "5", "6"];
    for cand in lip_candidates {
        if cand == cur_mouth {
            continue;
        }
        let path = format!("image/{prefix}_000{cand}.hg3");
        if let Some(patch) = try_decode_small_patch(vfs, &path, parent_bbox_x, parent_bbox_y, 180, 140) {
            set.lip_patches.push(patch);
            if set.lip_patches.len() >= 2 {
                break;
            }
        }
    }

    set
}

fn try_decode_small_patch(
    vfs: &Cs2Vfs,
    vfs_path: &str,
    parent_bbox_x: i32,
    parent_bbox_y: i32,
    max_w: u32,
    max_h: u32,
) -> Option<SpriteSubPatch> {
    let bytes = vfs.read_bytes(vfs_path).ok()?;
    let img = Hg3Image::decode(&bytes).ok()?;
    let entry = img.entries.into_iter().next()?;
    let frame = entry.frames.into_iter().next()?;
    if frame.pixel_w == 0 || frame.pixel_h == 0 || frame.pixel_w > max_w || frame.pixel_h > max_h {
        return None;
    }
    Some(SpriteSubPatch {
        patch_name: vfs_path.to_string(),
        local_x: frame.offset_x - parent_bbox_x,
        local_y: frame.offset_y - parent_bbox_y,
        width: frame.pixel_w,
        height: frame.pixel_h,
        rgba: frame.rgba,
    })
}

/// CPU 侧解码 CG 并当场等比缩至 `<= max_w × max_h`（如 `208×117`），立即释放原尺寸 RGBA 缓冲。
///
/// 供 Extra CG 鉴赏 12 格固定缩略图池使用，严禁将超大原尺寸 RGBA 直接传给 Godot 或塞入 GPU LRU。
pub fn decode_cg_thumbnail_rgba(
    vfs: &Cs2Vfs,
    asset_name: &str,
    max_w: u32,
    max_h: u32,
    profile: &GameProfile,
) -> Result<(u32, u32, Vec<u8>)> {
    let composed = compose_sprite_from_vfs(vfs, asset_name, None, profile)?;
    let src_w = composed.pixel_w;
    let src_h = composed.pixel_h;
    if src_w == 0 || src_h == 0 || composed.rgba.is_empty() {
        return Err(Cs2Error::NotFound(format!("CG 缩略图解码为空: {asset_name}")));
    }
    let mw = max_w.clamp(32, 512);
    let mh = max_h.clamp(18, 288);
    let scale = (mw as f32 / src_w as f32)
        .min(mh as f32 / src_h as f32)
        .min(1.0);
    let dst_w = ((src_w as f32 * scale).round() as u32).max(1);
    let dst_h = ((src_h as f32 * scale).round() as u32).max(1);

    let thumb = if dst_w == src_w && dst_h == src_h {
        composed.rgba
    } else {
        let resized = downsample_rgba_bilinear(&composed.rgba, src_w, src_h, dst_w, dst_h);
        // 立刻显式释放原尺寸大 RGBA 缓冲
        drop(composed);
        resized
    };
    Ok((dst_w, dst_h, thumb))
}

/// CPU 侧解码全屏 CG 差分（返回 `ComposedSprite` 并强制标记 `non_lru = true`，切图即毁不入 LRU）。
pub fn decode_cg_fullscreen_rgba(
    vfs: &Cs2Vfs,
    asset_name: &str,
    profile: &GameProfile,
) -> Result<ComposedSprite> {
    let mut composed = compose_sprite_from_vfs(vfs, asset_name, None, profile)?;
    composed.non_lru = true;
    Ok(composed)
}

/// 轻量双线性 RGBA 下采样（无额外外部图像库依赖，内存峰值严格为 `dst_w * dst_h * 4`）。
fn downsample_rgba_bilinear(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut dst = vec![0u8; dw * dh * 4];
    let x_ratio = sw as f32 / dw as f32;
    let y_ratio = sh as f32 / dh as f32;

    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * y_ratio - 0.5).clamp(0.0, (sh.saturating_sub(1)) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh.saturating_sub(1));
        let fy = sy - y0 as f32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) * x_ratio - 0.5).clamp(0.0, (sw.saturating_sub(1)) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw.saturating_sub(1));
            let fx = sx - x0 as f32;

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let di = (y * dw + x) * 4;

            for c in 0..4 {
                let c00 = src[i00 + c] as f32;
                let c10 = src[i10 + c] as f32;
                let c01 = src[i01 + c] as f32;
                let c11 = src[i11 + c] as f32;
                let top = c00 + (c10 - c00) * fx;
                let bot = c01 + (c11 - c01) * fx;
                let val = top + (bot - top) * fy;
                dst[di + c] = val.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}
