//! CatSystem2 二进制动画（`.anm`）解析器与确定性中间表示 `AnmProgram`。
//!
//! 满足架构红线：
//! - 完整解析 `ANM\0` 32 字节头 + `line_count` × 68 字节指令行（`cmd_type: u32` + `8 × (param_kind: u32, value: i32)`）；
//! - 在 `cs2_core` 内收口为确定性状态机 `AnmProgram`，提供 `step(dt_ms, rng) -> Result<FrameState>`；
//! - 内置 `max_ops_per_tick = 64` 死循环熔断上限，彻底防止恶意或损坏 `.anm` 字节码卡死主线程。

use crate::error::{Cs2Error, Result};

/// 单帧步进允许执行的最大字节码指令数（默认熔断上限 = 64）。
pub const DEFAULT_MAX_OPS_PER_TICK: usize = 64;

/// ANM 寄存器槽位数量（CatSystem2 `@0..@15`）。
pub const ANM_REG_COUNT: usize = 16;

/// 单条 ANM 参数（支持立即数与 `@reg` 寄存器间接寻址）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnmParam {
    /// 参数模式：`0` = 立即数，`1` = 寄存器引用（`@value`），其他保留。
    pub kind: u32,
    /// 参数数值（立即数或寄存器编号）。
    pub value: i32,
}

/// 单条 ANM 二进制指令行（68 字节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnmLine {
    /// 指令码（如 `0` = `Frame/Set`、`1` = `SetVar`、`2` = `AddVar`、`3` = `Loop/Jump`、`4` = `CondJump` 等）。
    pub opcode: u32,
    /// 8 个固定槽位参数。
    pub params: [AnmParam; 8],
}

/// 解析后的原始 `.anm` 二进制结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnmFile {
    /// 头部保留字段 1（偏移 `0x04`）。
    pub header_flags: u32,
    /// 指令行列表。
    pub lines: Vec<AnmLine>,
}

/// ANM 确定性随机数发生器接口（便于 100% 确定性回放与单元测试）。
pub trait AnmRng {
    /// 生成下一个 32-bit 伪随机数。
    fn next_u32(&mut self) -> u32;

    /// 生成闭区间 `[min, max]` 内的伪随机整数。
    fn range_inclusive(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        let span = (max as i64 - min as i64 + 1) as u64;
        let v = (self.next_u32() as u64) % span;
        (min as i64 + v as i64) as i32
    }
}

/// 轻量级确定性 XorShift64 随机数发生器（默认配套 `AnmProgram` 使用）。
#[derive(Debug, Clone, Copy)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    /// 以非零种子构造确定性 RNG（种子为 0 时自动回退为固定魔数）。
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }
}

impl AnmRng for DeterministicRng {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        (x >> 32) as u32
    }
}

/// `AnmProgram::step` 返回的当前动画帧状态（纯 Rust POD，零 Godot 依赖）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameState {
    /// 当前显示的图层/帧 ID（对应 `HG-3` `entry_id` 或图像索引）。
    pub frame_id: i32,
    /// 当前帧附加水平偏移（像素）。
    pub offset_x: i32,
    /// 当前帧附加垂直偏移（像素）。
    pub offset_y: i32,
    /// 当前帧不透明度（`0..=255`）。
    pub alpha: u8,
    /// 当前帧剩余停留时间（毫秒）。
    pub remaining_wait_ms: u32,
    /// 当前程序计数器（指令行号）。
    pub pc: usize,
    /// 动画是否已执行完毕并停机。
    pub finished: bool,
    /// 本次 `step` 实际执行的指令条数。
    pub ops_executed: usize,
}

/// 确定性 ANM 动画执行器 IR。
#[derive(Debug, Clone)]
pub struct AnmProgram {
    lines: Vec<AnmLine>,
    pc: usize,
    regs: [i32; ANM_REG_COUNT],
    loop_starts: [usize; ANM_REG_COUNT],
    wait_remaining_ms: u32,
    frame_id: i32,
    offset_x: i32,
    offset_y: i32,
    alpha: u8,
    finished: bool,
    /// 单帧最大指令执行熔断上限（默认 `64`）。
    pub max_ops_per_tick: usize,
}

impl AnmFile {
    /// 从 `.anm` 原始字节流解析指令表。
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 32 {
            return Err(Cs2Error::Truncated("ANM 头部不足 32 字节".into()));
        }
        if &bytes[0..4] != b"ANM\0" {
            return Err(Cs2Error::InvalidMagic {
                expected: "ANM\\0".into(),
                actual: format!("{:?}", &bytes[0..4]),
            });
        }
        let header_flags = read_u32(bytes, 4)?;
        let line_count = read_u32(bytes, 8)? as usize;
        let expected_size = 32usize
            .checked_add(line_count.saturating_mul(68))
            .ok_or_else(|| Cs2Error::Truncated("ANM 行数溢出".into()))?;
        if expected_size > bytes.len() {
            return Err(Cs2Error::Truncated(format!(
                "ANM 数据截断: expected={expected_size}, actual={}",
                bytes.len()
            )));
        }

        let mut lines = Vec::with_capacity(line_count);
        for i in 0..line_count {
            let base = 32 + i * 68;
            let opcode = read_u32(bytes, base)?;
            let mut params = [AnmParam::default(); 8];
            for p in 0..8 {
                let poff = base + 4 + p * 8;
                params[p] = AnmParam {
                    kind: read_u32(bytes, poff)?,
                    value: read_i32(bytes, poff + 4)?,
                };
            }
            lines.push(AnmLine { opcode, params });
        }

        Ok(Self {
            header_flags,
            lines,
        })
    }

    /// 转换为确定性 `AnmProgram` 运行时实例。
    pub fn into_program(self) -> AnmProgram {
        AnmProgram::from_lines(self.lines)
    }
}

impl AnmProgram {
    /// 从指令行构造确定性动画执行器（默认 `max_ops_per_tick = 64`）。
    pub fn from_lines(lines: Vec<AnmLine>) -> Self {
        Self {
            lines,
            pc: 0,
            regs: [0; ANM_REG_COUNT],
            loop_starts: [0; ANM_REG_COUNT],
            wait_remaining_ms: 0,
            frame_id: 0,
            offset_x: 0,
            offset_y: 0,
            alpha: 255,
            finished: false,
            max_ops_per_tick: DEFAULT_MAX_OPS_PER_TICK,
        }
    }

    /// 重置动画到初始状态。
    pub fn reset(&mut self) {
        self.pc = 0;
        self.regs = [0; ANM_REG_COUNT];
        self.loop_starts = [0; ANM_REG_COUNT];
        self.wait_remaining_ms = 0;
        self.frame_id = 0;
        self.offset_x = 0;
        self.offset_y = 0;
        self.alpha = 255;
        self.finished = false;
    }

    /// 读取寄存器快照（便于测试断言）。
    pub fn register(&self, index: usize) -> i32 {
        self.regs.get(index).copied().unwrap_or(0)
    }

    /// 获取全部指令行只读切片。
    pub fn lines(&self) -> &[AnmLine] {
        &self.lines
    }

    #[inline]
    fn eval_param(&self, param: AnmParam) -> i32 {
        if param.kind == 1 {
            let idx = param.value.max(0) as usize;
            self.regs.get(idx).copied().unwrap_or(0)
        } else {
            param.value
        }
    }

    #[inline]
    fn write_reg(&mut self, reg_idx: i32, val: i32) {
        if reg_idx >= 0 && (reg_idx as usize) < ANM_REG_COUNT {
            self.regs[reg_idx as usize] = val;
        }
    }

    /// 以确定性时间增量 `dt_ms` 与外部 `rng` 推进动画状态机，返回当前帧状态。
    ///
    /// 若单次 `step` 内执行指令数超过 `self.max_ops_per_tick`（默认 `64`），立即触发死循环熔断并返回 `Err(Cs2Error::AnmFuseTripped)`。
    pub fn step(&mut self, dt_ms: u32, rng: &mut impl AnmRng) -> Result<FrameState> {
        if self.finished || self.lines.is_empty() {
            self.finished = true;
            return Ok(self.snapshot(0));
        }

        // 先消耗当前帧的等待时间
        let mut budget_ms = dt_ms;
        if self.wait_remaining_ms > 0 {
            if budget_ms < self.wait_remaining_ms {
                self.wait_remaining_ms -= budget_ms;
                return Ok(self.snapshot(0));
            }
            budget_ms -= self.wait_remaining_ms;
            self.wait_remaining_ms = 0;
        }

        let mut ops = 0usize;
        loop {
            if self.pc >= self.lines.len() {
                self.finished = true;
                break;
            }
            if ops >= self.max_ops_per_tick {
                return Err(Cs2Error::AnmFuseTripped {
                    max_ops: self.max_ops_per_tick,
                });
            }
            let line = self.lines[self.pc];
            ops += 1;

            match line.opcode {
                // 0: 显示帧并等待 (param[0]=frame_id, param[1]=min_wait, param[2]=max_wait,
                //    param[3]=dx, param[4]=dy, param[5]=alpha_or_flags)
                // 注：CatSystem2 等待单位通常为 1/60s 帧或 10ms tick（此处按 10ms/单位或若为 60fps 帧按 16ms 换算；
                //     采用 1 单位 = 16ms 以精确对齐 60Hz，实际单位可结合全量扫雷样本微调）。
                0 => {
                    self.frame_id = self.eval_param(line.params[0]);
                    let w_min = self.eval_param(line.params[1]).max(0);
                    let w_max = self.eval_param(line.params[2]).max(w_min);
                    let wait_ticks = rng.range_inclusive(w_min, w_max).max(0) as u32;
                    let wait_ms = wait_ticks.saturating_mul(16);
                    self.offset_x = self.eval_param(line.params[3]);
                    self.offset_y = self.eval_param(line.params[4]);
                    let p5 = self.eval_param(line.params[5]);
                    if p5 > 0 && p5 <= 255 {
                        self.alpha = p5 as u8;
                    }
                    self.pc += 1;
                    if wait_ms > 0 {
                        if budget_ms < wait_ms {
                            self.wait_remaining_ms = wait_ms - budget_ms;
                            break;
                        } else {
                            budget_ms -= wait_ms;
                        }
                    }
                }
                // 1: 循环/随机变量初始化 (param[0]=reg_id, param[1]=min, param[2]=max)
                // 实测 hamon.anm: `[01] op=1 (0,1) (0,10) (0,10)` 后紧接循环体，配 `[28] op=4 (0,1)` 回跳。
                1 => {
                    let reg = line.params[0].value;
                    let lo = self.eval_param(line.params[1]);
                    let hi = self.eval_param(line.params[2]).max(lo);
                    let count = rng.range_inclusive(lo, hi);
                    self.write_reg(reg, count);
                    if reg >= 0 && (reg as usize) < ANM_REG_COUNT {
                        self.loop_starts[reg as usize] = self.pc + 1;
                    }
                    self.pc += 1;
                }
                // 2: 寄存器算术加法 @reg += delta
                2 => {
                    let reg = line.params[0].value;
                    let delta = self.eval_param(line.params[1]);
                    let cur = self.register(reg.max(0) as usize);
                    self.write_reg(reg, cur.wrapping_add(delta));
                    self.pc += 1;
                }
                // 3: 无条件跳转 / 循环回跳 (param[0]=target_line)
                // 实测 anm_aseri / anm_boml / bge015_S_anim: 开头 `op=3 (0,1)` 跳至首帧，结尾 `op=3 (0,0)` 回跳循环。
                3 => {
                    let target = self.eval_param(line.params[0]);
                    if target < 0 || (target as usize) >= self.lines.len() {
                        self.finished = true;
                        break;
                    }
                    self.pc = target as usize;
                }
                // 4: 计数循环回跳 (param[0]=reg_id): 若 @reg > 1 则自减并回跳到对应 `op=1` 下一行，否则继续/停机
                4 => {
                    let reg = line.params[0].value;
                    let cur = self.register(reg.max(0) as usize);
                    if cur > 1 && reg >= 0 && (reg as usize) < ANM_REG_COUNT {
                        self.write_reg(reg, cur - 1);
                        self.pc = self.loop_starts[reg as usize];
                    } else {
                        self.write_reg(reg, 0);
                        self.pc += 1;
                    }
                }
                // 5: 设值 @reg = val
                5 => {
                    let reg = line.params[0].value;
                    let val = self.eval_param(line.params[1]);
                    self.write_reg(reg, val);
                    self.pc += 1;
                }
                // 6: 加法 @reg += val
                6 => {
                    let reg = line.params[0].value;
                    let delta = self.eval_param(line.params[1]);
                    let cur = self.register(reg.max(0) as usize);
                    self.write_reg(reg, cur.wrapping_add(delta));
                    self.pc += 1;
                }
                // 7: 随机数 @reg = rand(min..=max)
                7 => {
                    let reg = line.params[0].value;
                    let lo = self.eval_param(line.params[1]);
                    let hi = self.eval_param(line.params[2]);
                    let v = rng.range_inclusive(lo, hi);
                    self.write_reg(reg, v);
                    self.pc += 1;
                }
                // 8: 条件跳转 if @reg == cmp { pc = target }
                8 => {
                    let reg = self.eval_param(line.params[0]);
                    let cmp = self.eval_param(line.params[1]);
                    let target = self.eval_param(line.params[2]);
                    if reg == cmp {
                        self.pc = target.max(0) as usize;
                    } else {
                        self.pc += 1;
                    }
                }
                // 其他扩展指令：安全前移 PC（不在核心库 panic，由全量扫雷统计所有真实 opcode）
                _ => {
                    self.pc += 1;
                }
            }
        }

        Ok(self.snapshot(ops))
    }

    fn snapshot(&self, ops_executed: usize) -> FrameState {
        FrameState {
            frame_id: self.frame_id,
            offset_x: self.offset_x,
            offset_y: self.offset_y,
            alpha: self.alpha,
            remaining_wait_ms: self.wait_remaining_ms,
            pc: self.pc,
            finished: self.finished,
            ops_executed,
        }
    }
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("ANM 读取 u32 越界: off={off}")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_i32(buf: &[u8], off: usize) -> Result<i32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("ANM 读取 i32 越界: off={off}")))?;
    Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
