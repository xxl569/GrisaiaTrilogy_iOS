//! 灰色三部曲 Godot 4.3 GDExtension 桥接入口。
//!
//! 入口符号严格定义为 `grisaia_gdext_init`，与 `project/grisaia.gdextension` 精确一致。

pub mod prefetch;
pub mod runtime;
pub mod tex_cache;

use godot::prelude::*;

pub use runtime::Cs2Runtime;

struct GrisaiaExtension;

#[gdextension(entry_symbol = grisaia_gdext_init)]
unsafe impl ExtensionLibrary for GrisaiaExtension {}
