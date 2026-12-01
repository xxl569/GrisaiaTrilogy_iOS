//! `cs2_core` 统一错误类型定义。

use thiserror::Error;

/// `cs2_core` 核心库统一错误枚举。
#[derive(Debug, Error)]
pub enum Cs2Error {
    /// 文件系统 I/O 错误。
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),

    /// JSON 解析或序列化错误。
    #[error("JSON 错误: {0}")]
    Json(#[from] serde_json::Error),

    /// 魔数不匹配。
    #[error("无效魔数: 期望 {expected}，实际 {actual}")]
    InvalidMagic { expected: String, actual: String },

    /// 数据截断或越界。
    #[error("数据截断或越界: {0}")]
    Truncated(String),

    /// 无效的格式或不支持的特性。
    #[error("格式解析错误: {0}")]
    InvalidFormat(String),

    /// PE 资源提取失败（如缺少 `KEY_CODE` / `V_CODE2`）。
    #[error("PE 资源缺失或损坏: {0}")]
    PeResource(String),

    /// Zlib 解压失败。
    #[error("Zlib 解压失败: {0}")]
    Zlib(String),

    /// JPEG 解码失败。
    #[error("JPEG 解码失败: {0}")]
    Jpeg(String),

    /// 虚拟文件系统未找到目标路径。
    #[error("VFS 路径不存在: {0}")]
    NotFound(String),

    /// `text_fix.json` 校验失败（CRC16 或控制符不匹配）。
    #[error("text_fix 校验失败: {0}")]
    TextFix(String),

    /// ANM 字节码执行触发死循环熔断。
    #[error("ANM 执行超出单帧最大指令熔断上限 ({max_ops})")]
    AnmFuseTripped { max_ops: usize },
}

/// `cs2_core` 统一结果别名。
pub type Result<T> = std::result::Result<T, Cs2Error>;
