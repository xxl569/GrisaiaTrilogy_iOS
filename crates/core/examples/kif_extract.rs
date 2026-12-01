//! 灰色三部曲通用 KIF (`.int`) 封包列举、`.hg3` 多 Entry 查验与视频/资产高速解包工具。
//!
//! 示例：
//! - `cargo run --release -p cs2_core --example kif_extract -- list --archive movie.int --game grisaia1`
//! - `cargo run --release -p cs2_core --example kif_extract -- extract --archive movie.int --game grisaia1 --out-dir temp/mpg --ext .mpg`
//! - `cargo run --release -p cs2_core --example kif_extract -- inspect-hg3 --archive UPDATE01.INT --game grisaia1`

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use cs2_core::crypto::cs2_hash;
use cs2_core::hg3::{Hg3DecodeOptions, Hg3Image};
use cs2_core::kif::KifArchive;
use cs2_core::profile::GameId;

fn resolve_vhash(game: Option<&str>, vcode2: Option<&str>) -> Option<u32> {
    if let Some(vc) = vcode2 {
        return Some(cs2_hash(vc.as_bytes()));
    }
    if let Some(g) = game {
        if let Some(gid) = GameId::from_str_id(g) {
            return Some(cs2_hash(gid.profile().v_code2_fallback.as_bytes()));
        }
    }
    None
}

fn parse_flag(args: &[String], name: &str) -> Option<String> {
    for i in 0..args.len() {
        if args[i] == name && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
    }
    None
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("用法: kif_extract <list|extract|inspect-hg3> --archive <path> [--game grisaia1|grisaia2|grisaia3] [--vcode2 <key>] [--out-dir <dir>] [--ext <.mpg>] [--filter <substr>]");
        std::process::exit(2);
    }

    let sub = args[0].as_str();
    let archive_path = parse_flag(&args, "--archive").ok_or("缺少 --archive 参数")?;
    let game = parse_flag(&args, "--game");
    let vcode2 = parse_flag(&args, "--vcode2");
    let filter = parse_flag(&args, "--filter").map(|s| s.to_ascii_lowercase());
    let ext_filter = parse_flag(&args, "--ext").map(|s| s.to_ascii_lowercase());
    let vhash = resolve_vhash(game.as_deref(), vcode2.as_deref());

    let kif = KifArchive::open(Path::new(&archive_path), vhash)?;

    match sub {
        "list" => {
            let mut count = 0usize;
            for e in kif.entries() {
                let lo = e.raw_name.to_ascii_lowercase();
                if lo == "__key__.dat" {
                    continue;
                }
                if let Some(ref ext) = ext_filter {
                    if !lo.ends_with(ext) {
                        continue;
                    }
                }
                if let Some(ref flt) = filter {
                    if !lo.contains(flt) {
                        continue;
                    }
                }
                println!("{}\t{}", e.raw_name, e.length);
                count += 1;
            }
            eprintln!("共匹配 {count} 项 (encrypted={})", kif.is_encrypted());
        }
        "extract" => {
            let out_dir = PathBuf::from(parse_flag(&args, "--out-dir").ok_or("缺少 --out-dir 参数")?);
            let single = parse_flag(&args, "--name").map(|s| s.to_ascii_lowercase());
            fs::create_dir_all(&out_dir)?;
            let mut extracted = 0usize;
            for (idx, e) in kif.entries().iter().enumerate() {
                let lo = e.raw_name.to_ascii_lowercase();
                if lo == "__key__.dat" {
                    continue;
                }
                if let Some(ref target) = single {
                    if lo != *target {
                        continue;
                    }
                }
                if let Some(ref ext) = ext_filter {
                    if !lo.ends_with(ext) {
                        continue;
                    }
                }
                if let Some(ref flt) = filter {
                    if !lo.contains(flt) {
                        continue;
                    }
                }
                let data = kif.read_by_index(idx)?;
                let dst = out_dir.join(&e.raw_name);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&dst, &data)?;
                println!("EXTRACTED\t{}\t{}", e.raw_name, data.len());
                extracted += 1;
            }
            eprintln!("解包完成：{extracted} 个文件 -> {}", out_dir.display());
        }
        "inspect-hg3" => {
            let opts = Hg3DecodeOptions {
                decode_pixels: false,
                downsample_oversized: false,
            };
            for (idx, e) in kif.entries().iter().enumerate() {
                let lo = e.raw_name.to_ascii_lowercase();
                if !lo.ends_with(".hg3") {
                    continue;
                }
                if let Some(ref flt) = filter {
                    if !lo.contains(flt) {
                        continue;
                    }
                }
                let data = kif.read_by_index(idx)?;
                match Hg3Image::decode_with_options(&data, opts) {
                    Ok(img) => {
                        let summary: Vec<String> = img
                            .entries
                            .iter()
                            .map(|en| {
                                format!(
                                    "id={}:{}x{}@({},{})[cw={}x{}]",
                                    en.entry_id,
                                    en.stdinfo.width,
                                    en.stdinfo.height,
                                    en.stdinfo.offset_x,
                                    en.stdinfo.offset_y,
                                    en.stdinfo.canvas_width,
                                    en.stdinfo.canvas_height
                                )
                            })
                            .collect();
                        println!("{}\tentries={}\t{}", e.raw_name, img.entries.len(), summary.join(", "));
                    }
                    Err(err) => {
                        println!("{}\tERR\t{err}", e.raw_name);
                    }
                }
            }
        }
        _ => {
            eprintln!("未知子命令: {sub}");
            std::process::exit(2);
        }
    }

    Ok(())
}
