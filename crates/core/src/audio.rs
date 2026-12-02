//! CatSystem2 音频通道路由（8+ 路分角色语音 + BGM 整曲循环 + 多槽位 SE）与增量音频指令。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::config::NameTableEntry;
use crate::profile::GameProfile;

/// 角色音轨通道总数（与原盘 `adv.xml` `<chvol>` 26 路对齐）。
pub const MAX_VOICE_CHANNELS: usize = 26;

/// 兼容旧版无 Profile 构造时的默认回退映射表（仅供未传入 `GameProfile` 的单测使用；
/// 正式引擎运行期统一通过 `VoiceChannelRouter::from_profile_and_nametable` 按作品隔离，严禁跨作品污染）。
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
];

/// 基于 `GameProfile` 与 `nametable.csv` 构建的角色语音路由器。
#[derive(Debug, Clone)]
pub struct VoiceChannelRouter {
    prefix_to_channel: BTreeMap<String, i32>,
    /// 受写保护的核心前缀集合（来自 `GameProfile.default_voice_prefix_channels`，严禁被 `nametable.csv` 合声/别名行覆写劫持）。
    protected_prefixes: BTreeSet<String>,
    speaker_to_channel: BTreeMap<String, i32>,
    fallback_channel: i32,
}

impl Default for VoiceChannelRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceChannelRouter {
    /// 构造兼容旧版签名的默认路由器（不推荐在多作品引擎运行期直接调用）。
    pub fn new() -> Self {
        let mut prefix_to_channel = BTreeMap::new();
        let mut protected_prefixes = BTreeSet::new();
        for &(p, ch) in DEFAULT_PREFIX_CHANNELS {
            let key = p.to_string();
            prefix_to_channel.insert(key.clone(), ch);
            protected_prefixes.insert(key);
        }
        Self {
            prefix_to_channel,
            protected_prefixes,
            speaker_to_channel: BTreeMap::new(),
            fallback_channel: 11,
        }
    }

    /// 严格按 `GameProfile` 构造角色语音路由器（按作品物理隔离通道映射，并对核心前缀开启写保护）。
    pub fn for_profile(profile: &GameProfile) -> Self {
        let mut prefix_to_channel = BTreeMap::new();
        let mut protected_prefixes = BTreeSet::new();
        for &(p, ch) in profile.default_voice_prefix_channels {
            let key = p.to_ascii_lowercase();
            prefix_to_channel.insert(key.clone(), ch);
            protected_prefixes.insert(key);
        }
        Self {
            prefix_to_channel,
            protected_prefixes,
            speaker_to_channel: BTreeMap::new(),
            fallback_channel: profile.fallback_voice_channel,
        }
    }

    /// 按 `GameProfile` + 已解析的 `nametable.csv` 构建路由器：
    /// - 严格隔离作品默认前缀表（G2 `mob1 -> 9`, `mob2/nya/osu -> 10`）；
    /// - 自动跳过 `nametable.csv` 中的通用占位前缀 `"oth"`，防止 `cid=2`（“满”）等 `oth` 条目污染全局前缀路由。
    pub fn from_profile_and_nametable(profile: &GameProfile, entries: &[NameTableEntry]) -> Self {
        let mut router = Self::for_profile(profile);
        router.merge_nametable(entries);
        router
    }

    /// 兼容旧版签名：从已解析的 `nametable.csv` 构建路由器（自动忽略 `"oth"` 占位前缀）。
    pub fn from_nametable(entries: &[NameTableEntry]) -> Self {
        let mut router = Self::new();
        router.merge_nametable(entries);
        router
    }

    fn merge_nametable(&mut self, entries: &[NameTableEntry]) {
        for e in entries {
            let p = e.voice_prefix.trim().to_ascii_lowercase();
            // 1. `oth` 为 CS2 通用占位前缀，严禁写入前缀表污染全局；
            // 2. 受 Profile 写保护的核心前缀（如 G3 `jb->6`、`mx->10`、`my->9`）严禁被 `nametable.csv`
            //    合声/神秘人行（如 L20 `8,"？？？","MX"`、L438/L462 `9,"ＪＢ・千鶴","JB"`）覆写劫持。
            if !p.is_empty() && p != "oth" && !self.protected_prefixes.contains(&p) {
                self.prefix_to_channel.insert(p, e.char_id);
            }
            let name = e.display_name.trim().to_string();
            if !name.is_empty() {
                self.speaker_to_channel.insert(name, e.char_id);
            }
        }
    }

    /// 根据语音文件名（如 `"AMA_ama_001_001"` / `"mob1_amaness1_004"` / `"MYA_bla_001_001"` / `"MXRE_..."`）
    /// 与当前说话人名解析角色音轨通道 ID。
    pub fn resolve_channel(&self, pcm_name: &str, speaker: &str) -> i32 {
        let lower = pcm_name.trim().to_ascii_lowercase();
        // 1. 优先精确匹配完整一级前缀（如 `mob1`, `mob2`, `yum`, `jb`, `osu`, `nya`, `my`, `mx`）
        let head = lower.split('_').next().unwrap_or("");
        if let Some(&ch) = self.prefix_to_channel.get(head) {
            return ch;
        }
        // 处理如 `se_mak_...` / `se_dav02_...` 的二级前缀
        if head == "se" {
            if let Some(second) = lower.split('_').nth(1) {
                if let Some(&ch) = self.prefix_to_channel.get(second) {
                    return ch;
                }
            }
        }
        // 前 3 字母模糊匹配（仅在精确前缀未命中时回退，且表内无 `"mob"` 截胡项）
        if head.len() >= 3 {
            if let Some(&ch) = self.prefix_to_channel.get(&head[..3]) {
                return ch;
            }
        }
        // 前 2 字母模糊匹配（覆盖 G3 全部 27 种 `my*`/`mx*` 含 4 字母 `mxre` -> `my->9`/`mx->10`）
        if head.len() >= 2 {
            if let Some(&ch) = self.prefix_to_channel.get(&head[..2]) {
                return ch;
            }
        }
        // 2. 回退到当前说话人名称表（兼容带或不带 `【】` 包裹）
        let sp = speaker.trim();
        if !sp.is_empty() {
            if let Some(&ch) = self.speaker_to_channel.get(sp) {
                return ch;
            }
            let stripped = sp
                .strip_prefix('【')
                .and_then(|s| s.strip_suffix('】'))
                .unwrap_or(sp);
            if stripped != sp {
                if let Some(&ch) = self.speaker_to_channel.get(stripped) {
                    return ch;
                }
            } else {
                let bracketed = format!("【{sp}】");
                if let Some(&ch) = self.speaker_to_channel.get(&bracketed) {
                    return ch;
                }
            }
        }
        // 3. 兜底归入当前 Profile 配置的其他/龙套通道
        self.fallback_channel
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
