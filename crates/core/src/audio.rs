//! CatSystem2 音频通道路由（8+ 路分角色语音 + BGM 整曲循环 + 多槽位 SE）与增量音频指令。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::NameTableEntry;

/// 角色音轨通道总数（与原盘 `adv.xml` `<chvol>` 26 路对齐）。
pub const MAX_VOICE_CHANNELS: usize = 26;

/// 默认角色前缀到通道 ID 的回退路由表（覆盖三部曲 12 路核心角色与龙套）。
const DEFAULT_PREFIX_CHANNELS: &[(&str, i32)] = &[
    ("yum", 0),  // 榊由美子
    ("ama", 1),  // 周防天音
    ("mic", 2),  // 松岛满
    ("mak", 3),  // 入巢莳菜
    ("sac", 4),  // 小岭幸
    ("chi", 5),  // 橘千鹤
    ("asa", 6),  // 日下部麻子
    ("jb", 7),   // JB
    ("kaz", 8),  // 风见一姬
    ("yuj", 9),  // 风见雄二
    ("mil", 10), // 米莉艾拉 / 玛丽翁等
    ("mob", 11), // 配角/龙套
];

/// 基于 `nametable.csv` 构建的角色语音路由器。
#[derive(Debug, Clone, Default)]
pub struct VoiceChannelRouter {
    prefix_to_channel: BTreeMap<String, i32>,
    speaker_to_channel: BTreeMap<String, i32>,
}

impl VoiceChannelRouter {
    /// 构造带默认回退映射的路由器。
    pub fn new() -> Self {
        let mut prefix_to_channel = BTreeMap::new();
        for &(p, ch) in DEFAULT_PREFIX_CHANNELS {
            prefix_to_channel.insert(p.to_string(), ch);
        }
        Self {
            prefix_to_channel,
            speaker_to_channel: BTreeMap::new(),
        }
    }

    /// 从已解析的 `nametable.csv` 构建路由器（覆盖默认回退并补充全部角色显示名）。
    pub fn from_nametable(entries: &[NameTableEntry]) -> Self {
        let mut router = Self::new();
        for e in entries {
            let p = e.voice_prefix.trim().to_ascii_lowercase();
            if !p.is_empty() {
                router.prefix_to_channel.insert(p, e.char_id);
            }
            let name = e.display_name.trim().to_string();
            if !name.is_empty() {
                router.speaker_to_channel.insert(name, e.char_id);
            }
        }
        router
    }

    /// 根据语音文件名（如 `"AMA_ama_001_001"`）与当前说话人名解析角色音轨通道 ID。
    pub fn resolve_channel(&self, pcm_name: &str, speaker: &str) -> i32 {
        let lower = pcm_name.trim().to_ascii_lowercase();
        // 1. 优先匹配语音文件前缀（如 `yum_`, `ama_`, `se_sac_`）
        let head = lower.split('_').next().unwrap_or("");
        if let Some(&ch) = self.prefix_to_channel.get(head) {
            return ch;
        }
        // 处理如 `se_mak_...` 的二级前缀
        if head == "se" {
            if let Some(second) = lower.split('_').nth(1) {
                if let Some(&ch) = self.prefix_to_channel.get(second) {
                    return ch;
                }
            }
        }
        // 前 3 字母模糊匹配（如 `yuj...`）
        if head.len() >= 3 {
            if let Some(&ch) = self.prefix_to_channel.get(&head[..3]) {
                return ch;
            }
        }
        // 2. 回退到当前说话人名称表
        let sp = speaker.trim();
        if !sp.is_empty() {
            if let Some(&ch) = self.speaker_to_channel.get(sp) {
                return ch;
            }
        }
        // 3. 兜底归入龙套/其他通道
        11
    }
}

/// 可持久化的当前活跃音频状态（用于存读档与回退快照精确恢复）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioStageState {
    /// 当前正在播放的 BGM 资产名（不含 `.ogg`）。
    pub bgm_name: Option<String>,
    /// BGM 相对音量（`0.0..=1.0`，对应脚本 `bgm 0 vol 50`）。
    pub bgm_volume: f32,
    /// 各槽位当前循环播放中的 SE（`slot -> (name, volume)`）。
    pub looping_se: BTreeMap<usize, (String, f32)>,
    /// 最近一句关联的语音资产名（供重听/履历使用）。
    pub last_voice_name: Option<String>,
    /// 最近一句语音的角色通道 ID。
    pub last_voice_channel: i32,
}

impl Default for AudioStageState {
    fn default() -> Self {
        Self {
            bgm_name: None,
            bgm_volume: 1.0,
            looping_se: BTreeMap::new(),
            last_voice_name: None,
            last_voice_channel: 11,
        }
    }
}

/// VM 产出的增量音频动作（由 Godot 桥接层/表现层消费）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AudioDelta {
    /// 播放 BGM（固定启用整曲循环 `loop_all = true`）。
    PlayBgm {
        name: String,
        volume: f32,
        fade_ms: u32,
        loop_all: bool,
    },
    /// 淡出/停止 BGM。
    StopBgm { fade_ms: u32 },
    /// 调节当前 BGM 音量。
    SetBgmVolume { volume: f32, fade_ms: u32 },
    /// 在指定槽位播放 SE（单次或循环）。
    PlaySe {
        slot: usize,
        name: String,
        looping: bool,
        volume: f32,
        fade_ms: u32,
    },
    /// 停止指定槽位 SE（`slot == None` 表示全部停止）。
    StopSe { slot: Option<usize>, fade_ms: u32 },
    /// 调节指定槽位 SE 音量。
    SetSeVolume {
        slot: usize,
        volume: f32,
        fade_ms: u32,
    },
    /// 播放角色语音（Skip 模式下已由 VM 拦截不会产出）。
    PlayVoice {
        name: String,
        channel_id: i32,
        interrupt_prev: bool,
    },
    /// 停止当前语音（切句中断语音开关开启或脚本裸 `pcm` 触发）。
    StopVoice,
}
