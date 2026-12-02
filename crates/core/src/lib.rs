//! `cs2_core` —— CatSystem2（《灰色三部曲》）纯 Rust 核心库。
//!
//! 本 crate 严格零 `godot` / `gdext` 依赖，所有模块均以纯 Rust POD 结构体与字节缓冲对外交付。

pub mod anm;
pub mod audio;
pub(crate) mod blowfish_tables;
pub mod config;
pub mod crypto;
pub mod cst;
pub mod encoding;
pub mod error;
pub mod evb;
pub mod expr;
pub mod hg3;
pub mod kif;
pub mod profile;
pub mod profile_g2;
pub mod profile_g3;
pub mod richtext;
pub mod save;
pub mod stage;
pub mod text_fix;
pub mod vfs;
pub mod vm;

pub use error::{Cs2Error, Result};
