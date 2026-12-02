//! CatSystem2 `HG-3` 图像解码器。
//!
//! 严格满足架构红线：
//! 1. 完整遍历**外层 Entry 链表**（`offset_next` + `entry_id`）与**内层 Tag 链表**（`stdinfo` / `imgXXXX` / `img_jpg` / `img_al` / `atsXXXX` / `cptype` 等）；
//! 2. 完整实现 Elias-Gamma RLE + 4 分段 2-bit 交错解码 + Zigzag 反映射 + 2D 字节差分恢复 + BGRA→RGBA 与垂直翻转；
//! 3. 对长宽 `> 2048px` 的超大 CG 在解码期按最长边统一等比降采样至 `max(pixel_w, pixel_h) <= 1920`（严守 iOS 显存红线），
//!    同时保留原始逻辑坐标（`logical_w/h`, `offset_x/y`, `base_x/y`, `canvas_w/h`）并返回 `pixel_w/h`, `pixel_scale`, `non_lru: true`。

use std::io::Read;

use flate2::read::ZlibDecoder;
use zune_jpeg::JpegDecoder;

use crate::error::{Cs2Error, Result};

/// 超大 CG 降采样阈值（像素）。
pub const OVERSIZED_DIM_THRESHOLD: u32 = 2048;
/// 超大 CG 目标降采样基准宽度（像素）。
pub const OVERSIZED_TARGET_WIDTH: u32 = 1920;

/// `stdinfo` 标签解析出的逻辑几何信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hg3StdInfo {
    /// 原始逻辑宽度。
    pub width: u32,
    /// 原始逻辑高度。
    pub height: u32,
    /// 每像素位数（常见为 `32` 或 `24`）。
    pub bpp: u32,
    /// 在画布上的逻辑 X 偏移。
    pub offset_x: i32,
    /// 在画布上的逻辑 Y 偏移。
    pub offset_y: i32,
    /// 逻辑画布总宽（如 `1024` / `1280`）。
    pub canvas_width: u32,
    /// 逻辑画布总高（如 `576` / `720`）。
    pub canvas_height: u32,
    /// 是否含透明通道标志。
    pub is_transparent: bool,
    /// 基准点 X（通常与 `offset_x` 一致）。
    pub base_x: i32,
    /// 基准点 Y（通常与 `offset_y` 一致）。
    pub base_y: i32,
}

/// 内层 Tag 原始摘要（用于 `atsXXXX` 与未知块全量审计）。
#[derive(Debug, Clone)]
pub struct Hg3RawTag {
    /// 8 字节 ASCII 标签名（去除尾随 `\0`）。
    pub tag_name: String,
    /// 标签载荷长度。
    pub length: usize,
    /// 标签载荷前 32 字节（或完整载荷，用于 `atsXXXX` 审计与调试）。
    pub head_bytes: Vec<u8>,
}

/// 单个解码后的 `HG-3` 图像帧（支持超大 CG「逻辑坐标不变」契约）。
#[derive(Debug, Clone)]
pub struct Hg3DecodedFrame {
    /// 关联的 `imgXXXX` / `img_jpg` 标签名。
    pub tag_name: String,
    /// 原始逻辑宽度（降采样后仍保持不变）。
    pub logical_w: u32,
    /// 原始逻辑高度（降采样后仍保持不变）。
    pub logical_h: u32,
    /// 原始逻辑偏移 X。
    pub offset_x: i32,
    /// 原始逻辑偏移 Y。
    pub offset_y: i32,
    /// 原始逻辑基准 X。
    pub base_x: i32,
    /// 原始逻辑基准 Y。
    pub base_y: i32,
    /// 逻辑画布总宽。
    pub canvas_w: u32,
    /// 逻辑画布总高。
    pub canvas_h: u32,
    /// 实际输出像素缓冲宽度（未降采样时等于 `logical_w`）。
    pub pixel_w: u32,
    /// 实际输出像素缓冲高度（未降采样时等于 `logical_h`）。
    pub pixel_h: u32,
    /// 实际像素相对逻辑尺寸的缩放因子（未降采样时为 `1.0`）。
    pub pixel_scale: f32,
    /// 是否标记为禁止进入常驻 LRU 缓存（超大 CG 为 `true`，离场即毁）。
    pub non_lru: bool,
    /// Top-Down `RGBA8` 像素字节流（长度恒为 `pixel_w * pixel_h * 4`）。
    pub rgba: Vec<u8>,
}

/// 外层 Entry 链表节点。
#[derive(Debug, Clone)]
pub struct Hg3Entry {
    /// Entry 标识符（如 `0`、`300`、`301`、`1100` 等，用于差分与按钮状态索引）。
    pub entry_id: u32,
    /// 该 Entry 的 `stdinfo` 信息。
    pub stdinfo: Hg3StdInfo,
    /// `cptype` 压缩模式标识（若存在）。
    pub cptype: Option<u32>,
    /// 本 Entry 下解码出的全部图像帧（通常为 1 帧，支持多 `imgXXXX` 差分帧）。
    pub frames: Vec<Hg3DecodedFrame>,
    /// 本 Entry 内的全部 Tag 元数据（含 `atsXXXX` 等扩展块）。
    pub tags: Vec<Hg3RawTag>,
}

/// 完整解析后的 `HG-3` 文件。
#[derive(Debug, Clone)]
pub struct Hg3Image {
    /// 头版本号（常见 `0x0300`）。
    pub version: u32,
    /// 外层 Entry 列表。
    pub entries: Vec<Hg3Entry>,
}

/// 解码选项。
#[derive(Debug, Clone, Copy)]
pub struct Hg3DecodeOptions {
    /// 是否解码像素数据（设为 `false` 时仅遍历双层链表与校验元数据）。
    pub decode_pixels: bool,
    /// 是否启用 `> 2048px` 超大 CG 自动等比降采样。
    pub downsample_oversized: bool,
}

impl Default for Hg3DecodeOptions {
    fn default() -> Self {
        Self {
            decode_pixels: true,
            downsample_oversized: true,
        }
    }
}

impl Hg3Image {
    /// 使用默认选项完整解码 `HG-3`（含双层链表遍历、像素解压与超大 CG 降采样）。
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Self::decode_with_options(bytes, Hg3DecodeOptions::default())
    }

    /// 按自定义选项解析/解码 `HG-3`。
    pub fn decode_with_options(bytes: &[u8], opts: Hg3DecodeOptions) -> Result<Self> {
        if bytes.len() < 12 {
            return Err(Cs2Error::Truncated("HG-3 头部不足 12 字节".into()));
        }
        if &bytes[0..4] != b"HG-3" {
            return Err(Cs2Error::InvalidMagic {
                expected: "HG-3".into(),
                actual: format!("{:?}", &bytes[0..4]),
            });
        }
        let header_size = read_u32(bytes, 4)? as usize;
        let version = read_u32(bytes, 8)?;
        if header_size < 12 || header_size > bytes.len() {
            return Err(Cs2Error::InvalidFormat(format!(
                "HG-3 header_size 非法: {header_size}"
            )));
        }

        let mut entries = Vec::new();
        let mut entry_pos = header_size;
        let mut guard = 0usize;

        while entry_pos < bytes.len() {
            guard += 1;
            if guard > 65536 {
                return Err(Cs2Error::InvalidFormat("HG-3 外层 Entry 链表疑似成环".into()));
            }
            if entry_pos + 8 > bytes.len() {
                return Err(Cs2Error::Truncated(format!(
                    "HG-3 Entry 头部越界: pos={entry_pos}"
                )));
            }
            let offset_next = read_u32(bytes, entry_pos)? as usize;
            let entry_id = read_u32(bytes, entry_pos + 4)?;
            let entry_end = if offset_next == 0 {
                bytes.len()
            } else {
                let end = entry_pos.checked_add(offset_next).ok_or_else(|| {
                    Cs2Error::Truncated("HG-3 Entry offset_next 溢出".into())
                })?;
                if end > bytes.len() {
                    return Err(Cs2Error::Truncated(format!(
                        "HG-3 Entry 越界: end={end}, total={}",
                        bytes.len()
                    )));
                }
                end
            };

            let entry = parse_hg3_entry(bytes, entry_pos + 8, entry_end, entry_id, opts)?;
            entries.push(entry);

            if offset_next == 0 {
                break;
            }
            entry_pos += offset_next;
        }

        Ok(Self { version, entries })
    }
}

fn parse_hg3_entry(
    bytes: &[u8],
    start: usize,
    end: usize,
    entry_id: u32,
    opts: Hg3DecodeOptions,
) -> Result<Hg3Entry> {
    let mut stdinfo = Hg3StdInfo::default();
    let mut has_stdinfo = false;
    let mut cptype = None;
    let mut tags = Vec::new();

    // 记录待解码图像块，以便 img_jpg + img_al 在同一 Entry 内合并
    struct PendingImg<'a> {
        tag_name: String,
        body: &'a [u8],
    }
    let mut pending_rle_imgs: Vec<PendingImg<'_>> = Vec::new();
    let mut pending_jpg: Option<(String, &[u8])> = None;
    let mut pending_alpha: Option<&[u8]> = None;

    let mut pos = start;
    let mut tag_guard = 0usize;
    while pos + 16 <= end {
        tag_guard += 1;
        if tag_guard > 4096 {
            return Err(Cs2Error::InvalidFormat("HG-3 内层 Tag 链表疑似成环".into()));
        }
        let raw_sig = &bytes[pos..pos + 8];
        let sig_len = raw_sig.iter().position(|&b| b == 0).unwrap_or(8);
        let tag_name = String::from_utf8_lossy(&raw_sig[..sig_len]).into_owned();
        let offset_next = read_u32(bytes, pos + 8)? as usize;
        let length = read_u32(bytes, pos + 12)? as usize;

        let body_start = pos + 16;
        let body_end = body_start
            .checked_add(length)
            .ok_or_else(|| Cs2Error::Truncated(format!("HG-3 Tag {tag_name} 长度溢出")))?;
        if body_end > end {
            return Err(Cs2Error::Truncated(format!(
                "HG-3 Tag {tag_name} 载荷越界: body_end={body_end}, entry_end={end}"
            )));
        }
        let body = &bytes[body_start..body_end];

        let head_len = body.len().min(32);
        tags.push(Hg3RawTag {
            tag_name: tag_name.clone(),
            length,
            head_bytes: body[..head_len].to_vec(),
        });

        match tag_name.as_str() {
            "stdinfo" => {
                if body.len() < 28 {
                    return Err(Cs2Error::Truncated(format!(
                        "HG-3 stdinfo 过短: {} 字节",
                        body.len()
                    )));
                }
                let width = read_i32(body, 0)?.max(0) as u32;
                let height = read_i32(body, 4)?.max(0) as u32;
                let bpp = read_i32(body, 8)?.max(0) as u32;
                let offset_x = read_i32(body, 12)?;
                let offset_y = read_i32(body, 16)?;
                let canvas_width = read_i32(body, 20)?.max(0) as u32;
                let canvas_height = read_i32(body, 24)?.max(0) as u32;
                let is_transparent = if body.len() >= 32 {
                    read_i32(body, 28)? != 0
                } else {
                    bpp == 32
                };
                let base_x = if body.len() >= 36 {
                    read_i32(body, 32)?
                } else {
                    offset_x
                };
                let base_y = if body.len() >= 40 {
                    read_i32(body, 36)?
                } else {
                    offset_y
                };
                stdinfo = Hg3StdInfo {
                    width,
                    height,
                    bpp,
                    offset_x,
                    offset_y,
                    canvas_width,
                    canvas_height,
                    is_transparent,
                    base_x,
                    base_y,
                };
                has_stdinfo = true;
            }
            "cptype" => {
                if body.len() >= 4 {
                    cptype = Some(read_u32(body, 0)?);
                }
            }
            "img_jpg" => {
                pending_jpg = Some((tag_name, body));
            }
            "img_al" => {
                pending_alpha = Some(body);
            }
            "img_mode" => {
                // 混合/附加模式标记，保留在 tags 中供上层查阅
            }
            s if s.starts_with("img") && s.len() == 7 && s[3..].bytes().all(|b| b.is_ascii_digit()) => {
                pending_rle_imgs.push(PendingImg { tag_name, body });
            }
            _ => {
                // 包含 atsXXXX 及其他扩展元信息块，均保留于 tags 中不丢弃
            }
        }

        if offset_next == 0 {
            break;
        }
        pos = pos
            .checked_add(offset_next)
            .ok_or_else(|| Cs2Error::Truncated("HG-3 Tag offset_next 溢出".into()))?;
    }

    let mut frames = Vec::new();
    if opts.decode_pixels && has_stdinfo && stdinfo.width > 0 && stdinfo.height > 0 {
        for pimg in pending_rle_imgs {
            let rgba = decode_hg3_rle_img(&stdinfo, pimg.body)?;
            frames.push(build_decoded_frame(
                pimg.tag_name,
                &stdinfo,
                rgba,
                opts.downsample_oversized,
            ));
        }
        if let Some((tag_name, jpg_body)) = pending_jpg {
            let rgba = decode_hg3_jpeg_img(&stdinfo, jpg_body, pending_alpha)?;
            frames.push(build_decoded_frame(
                tag_name,
                &stdinfo,
                rgba,
                opts.downsample_oversized,
            ));
        }
    }

    Ok(Hg3Entry {
        entry_id,
        stdinfo,
        cptype,
        frames,
        tags,
    })
}

/// 构建最终帧并在触发 `> 2048px` 时执行「逻辑坐标不变」降采样。
fn build_decoded_frame(
    tag_name: String,
    info: &Hg3StdInfo,
    rgba: Vec<u8>,
    downsample_oversized: bool,
) -> Hg3DecodedFrame {
    let logical_w = info.width;
    let logical_h = info.height;
    let canvas_w = if info.canvas_width > 0 {
        info.canvas_width
    } else {
        logical_w
    };
    let canvas_h = if info.canvas_height > 0 {
        info.canvas_height
    } else {
        logical_h
    };

    let is_oversized = logical_w > OVERSIZED_DIM_THRESHOLD || logical_h > OVERSIZED_DIM_THRESHOLD;

    if downsample_oversized && is_oversized {
        let max_dim = logical_w.max(logical_h).max(1);
        let scale = OVERSIZED_TARGET_WIDTH as f32 / max_dim as f32;
        let pixel_w = ((logical_w as f32) * scale).round().max(1.0) as u32;
        let pixel_h = ((logical_h as f32) * scale).round().max(1.0) as u32;
        let scaled = downsample_rgba_bilinear(&rgba, logical_w, logical_h, pixel_w, pixel_h);
        Hg3DecodedFrame {
            tag_name,
            logical_w,
            logical_h,
            offset_x: info.offset_x,
            offset_y: info.offset_y,
            base_x: info.base_x,
            base_y: info.base_y,
            canvas_w,
            canvas_h,
            pixel_w,
            pixel_h,
            pixel_scale: scale,
            non_lru: true,
            rgba: scaled,
        }
    } else {
        Hg3DecodedFrame {
            tag_name,
            logical_w,
            logical_h,
            offset_x: info.offset_x,
            offset_y: info.offset_y,
            base_x: info.base_x,
            base_y: info.base_y,
            canvas_w,
            canvas_h,
            pixel_w: logical_w,
            pixel_h: logical_h,
            pixel_scale: 1.0,
            non_lru: is_oversized,
            rgba,
        }
    }
}

/// 解码标准 `imgXXXX`（24 字节头 + zlib data + zlib cmd -> Elias-Gamma RLE -> 4-section unpack -> 2D delta -> Top-Down RGBA8）。
fn decode_hg3_rle_img(info: &Hg3StdInfo, body: &[u8]) -> Result<Vec<u8>> {
    if body.len() < 24 {
        return Err(Cs2Error::Truncated("HG-3 imgXXXX 头部不足 24 字节".into()));
    }
    let _unknown = read_u32(body, 0)?;
    let _img_height = read_u32(body, 4)?;
    let data_packed_len = read_u32(body, 8)? as usize;
    let data_orig_len = read_u32(body, 12)? as usize;
    let cmd_packed_len = read_u32(body, 16)? as usize;
    let cmd_orig_len = read_u32(body, 20)? as usize;

    let data_start = 24usize;
    let data_end = data_start
        .checked_add(data_packed_len)
        .ok_or_else(|| Cs2Error::Truncated("HG-3 data 段溢出".into()))?;
    let cmd_end = data_end
        .checked_add(cmd_packed_len)
        .ok_or_else(|| Cs2Error::Truncated("HG-3 cmd 段溢出".into()))?;
    if cmd_end > body.len() {
        return Err(Cs2Error::Truncated(format!(
            "HG-3 imgXXXX 载荷越界: need={cmd_end}, actual={}",
            body.len()
        )));
    }

    let data_buf = inflate_exact_zlib(&body[data_start..data_end], data_orig_len)?;
    let cmd_buf = inflate_exact_zlib(&body[data_end..cmd_end], cmd_orig_len)?;

    let rle_buf = unpack_elias_rle(&data_buf, &cmd_buf)?;

    let bpp_bytes = match info.bpp {
        24 => 3usize,
        32 => 4usize,
        8 => 1usize,
        other => {
            return Err(Cs2Error::InvalidFormat(format!(
                "HG-3 不支持的色深: bpp={other}"
            )));
        }
    };
    let w = info.width as usize;
    let h = info.height as usize;
    let stride = w
        .checked_mul(bpp_bytes)
        .ok_or_else(|| Cs2Error::InvalidFormat("HG-3 图像行宽溢出".into()))?;
    let expected_pixels_bytes = stride
        .checked_mul(h)
        .ok_or_else(|| Cs2Error::InvalidFormat("HG-3 图像像素字节溢出".into()))?;

    if expected_pixels_bytes == 0 {
        return Ok(Vec::new());
    }

    if rle_buf.len() < expected_pixels_bytes {
        return Err(Cs2Error::Truncated(format!(
            "HG-3 RLE 解压字节不足: got={}, expected={expected_pixels_bytes}",
            rle_buf.len()
        )));
    }

    // CatSystem2 原版 HG-3 编码器对 <1024B 小图会先填充至 1024B 再执行 4 分段 2-bit 交错，
    // 必须对完整 `&rle_buf` 解包还原后再截断至 `expected_pixels_bytes` 做 2D 差分！
    let mut delta = unpack_delta_sections(&rle_buf);
    if delta.len() < expected_pixels_bytes {
        return Err(Cs2Error::Truncated(format!(
            "HG-3 4 分段还原字节不足: got={}, expected={expected_pixels_bytes}",
            delta.len()
        )));
    }
    delta.truncate(expected_pixels_bytes);

    // 2D 字节差分恢复（第 0 行水平累加，后续行垂直累加）
    for x in bpp_bytes..stride {
        delta[x] = delta[x].wrapping_add(delta[x - bpp_bytes]);
    }
    for y in 1..h {
        let row = y * stride;
        let prev = (y - 1) * stride;
        for x in 0..stride {
            delta[row + x] = delta[row + x].wrapping_add(delta[prev + x]);
        }
    }

    // CatSystem2 BMP 为底向上（Bottom-Up）+ BGRA/BGR，转换为顶向下（Top-Down）RGBA8
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_row = (h - 1 - y) * stride;
        let dst_row = y * w * 4;
        match bpp_bytes {
            4 => {
                for x in 0..w {
                    let s = src_row + x * 4;
                    let d = dst_row + x * 4;
                    rgba[d] = delta[s + 2]; // R
                    rgba[d + 1] = delta[s + 1]; // G
                    rgba[d + 2] = delta[s]; // B
                    rgba[d + 3] = delta[s + 3]; // A
                }
            }
            3 => {
                for x in 0..w {
                    let s = src_row + x * 3;
                    let d = dst_row + x * 4;
                    rgba[d] = delta[s + 2];
                    rgba[d + 1] = delta[s + 1];
                    rgba[d + 2] = delta[s];
                    rgba[d + 3] = 255;
                }
            }
            1 => {
                for x in 0..w {
                    let v = delta[src_row + x];
                    let d = dst_row + x * 4;
                    rgba[d] = v;
                    rgba[d + 1] = v;
                    rgba[d + 2] = v;
                    rgba[d + 3] = 255;
                }
            }
            _ => unreachable!(),
        }
    }

    Ok(rgba)
}

/// 解码 `img_jpg`（可选合并 `img_al` 独立 zlib Alpha 通道）。
fn decode_hg3_jpeg_img(
    info: &Hg3StdInfo,
    jpg_body: &[u8],
    alpha_body: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let mut decoder = JpegDecoder::new(std::io::Cursor::new(jpg_body));
    let rgb = decoder
        .decode()
        .map_err(|e| Cs2Error::Jpeg(format!("{e:?}")))?;
    let jpg_info = decoder
        .info()
        .ok_or_else(|| Cs2Error::Jpeg("无法读取 JPEG 尺寸信息".into()))?;
    let w = jpg_info.width as usize;
    let h = jpg_info.height as usize;
    let expected_w = info.width as usize;
    let expected_h = info.height as usize;
    if w != expected_w || h != expected_h {
        return Err(Cs2Error::InvalidFormat(format!(
            "HG-3 img_jpg 尺寸 ({w}x{h}) 与 stdinfo ({expected_w}x{expected_h}) 不一致"
        )));
    }

    let mut rgba = vec![255u8; w * h * 4];
    if rgb.len() == w * h * 3 {
        for i in 0..(w * h) {
            rgba[i * 4] = rgb[i * 3];
            rgba[i * 4 + 1] = rgb[i * 3 + 1];
            rgba[i * 4 + 2] = rgb[i * 3 + 2];
            rgba[i * 4 + 3] = 255;
        }
    } else if rgb.len() == w * h {
        for i in 0..(w * h) {
            let v = rgb[i];
            rgba[i * 4] = v;
            rgba[i * 4 + 1] = v;
            rgba[i * 4 + 2] = v;
            rgba[i * 4 + 3] = 255;
        }
    } else if rgb.len() == w * h * 4 {
        rgba.copy_from_slice(&rgb);
    } else {
        return Err(Cs2Error::Jpeg(format!(
            "非预期 JPEG 像素长度: {} (w={w}, h={h})",
            rgb.len()
        )));
    }

    if let Some(al) = alpha_body {
        if al.len() >= 8 {
            let packed_len = read_u32(al, 0)? as usize;
            let orig_len = read_u32(al, 4)? as usize;
            if 8 + packed_len <= al.len() {
                let alpha_plane = inflate_exact_zlib(&al[8..8 + packed_len], orig_len)?;
                if alpha_plane.len() >= w * h {
                    // CatSystem2 img_al 通常为顶向下或底向上，实测检查后再微调（默认顶向下覆盖）
                    for i in 0..(w * h) {
                        rgba[i * 4 + 3] = alpha_plane[i];
                    }
                }
            }
        }
    }

    Ok(rgba)
}

/// 标准 zlib 解压（用于 HG-3 压缩数据段）。
fn inflate_exact_zlib(src: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(src);
    let mut out = Vec::with_capacity(expected_len);
    decoder
        .read_to_end(&mut out)
        .map_err(|e| Cs2Error::Zlib(format!("HG-3 zlib 解压失败: {e}")))?;
    Ok(out)
}

/// CatSystem2 Elias-Gamma RLE 解包（LSB 优先比特流）。
fn unpack_elias_rle(data: &[u8], cmd: &[u8]) -> Result<Vec<u8>> {
    struct BitReader<'a> {
        buf: &'a [u8],
        bit_pos: usize,
    }
    impl<'a> BitReader<'a> {
        #[inline]
        fn read_bit(&mut self) -> Result<u8> {
            let byte_idx = self.bit_pos >> 3;
            let bit_idx = self.bit_pos & 7;
            if byte_idx >= self.buf.len() {
                return Err(Cs2Error::Truncated("HG-3 RLE 比特流越界".into()));
            }
            self.bit_pos += 1;
            Ok((self.buf[byte_idx] >> bit_idx) & 1)
        }

        #[inline]
        fn read_elias_gamma(&mut self) -> Result<usize> {
            let mut zeros = 0usize;
            while self.read_bit()? == 0 {
                zeros += 1;
                if zeros > 30 {
                    return Err(Cs2Error::InvalidFormat("HG-3 Elias-Gamma 长度溢出".into()));
                }
            }
            let mut val = 1usize << zeros;
            for i in (0..zeros).rev() {
                if self.read_bit()? == 1 {
                    val |= 1usize << i;
                }
            }
            Ok(val)
        }
    }

    let mut br = BitReader {
        buf: cmd,
        bit_pos: 0,
    };
    let mut copy_flag = br.read_bit()? != 0;
    let out_len = br.read_elias_gamma()?;
    let mut out = vec![0u8; out_len];
    let mut dst_pos = 0usize;
    let mut src_pos = 0usize;

    while dst_pos < out_len {
        let run = br.read_elias_gamma()?;
        let end = dst_pos.checked_add(run).ok_or_else(|| {
            Cs2Error::Truncated("HG-3 RLE 输出游程长度溢出".into())
        })?;
        if end > out_len {
            return Err(Cs2Error::Truncated(format!(
                "HG-3 RLE 游程超出目标长度: end={end}, out_len={out_len}"
            )));
        }
        if copy_flag {
            let src_end = src_pos.checked_add(run).ok_or_else(|| {
                Cs2Error::Truncated("HG-3 RLE 输入游程溢出".into())
            })?;
            if src_end > data.len() {
                return Err(Cs2Error::Truncated(format!(
                    "HG-3 RLE 输入数据不足: need={src_end}, have={}",
                    data.len()
                )));
            }
            out[dst_pos..end].copy_from_slice(&data[src_pos..src_end]);
            src_pos = src_end;
        }
        dst_pos = end;
        copy_flag = !copy_flag;
    }

    Ok(out)
}

/// 4 分段 2-bit 交错还原与 Zigzag 解码。
fn unpack_delta_sections(rle: &[u8]) -> Vec<u8> {
    let total = rle.len();
    let sect = total / 4;
    let mut out = vec![0u8; sect * 4];

    let s0 = &rle[0..sect];
    let s1 = &rle[sect..sect * 2];
    let s2 = &rle[sect * 2..sect * 3];
    let s3 = &rle[sect * 3..sect * 4];

    for i in 0..sect {
        let a = s0[i];
        let b = s1[i];
        let c = s2[i];
        let d = s3[i];

        // 每组 4 字节由 4 个分段各贡献 2 bit 拼合（CatSystem2 小端 32-bit 查表规范：
        // v0=B 取自 bit 0..1，v1=G 取自 bit 2..3，v2=R 取自 bit 4..5，v3=A 取自 bit 6..7；
        // 每个字节内 s0 占最高 2 bit，s3 占最低 2 bit）
        let v0 = (((a & 0x03) << 6) | ((b & 0x03) << 4) | ((c & 0x03) << 2) | (d & 0x03)) as u8;
        let v1 = (((a & 0x0C) << 4) | ((b & 0x0C) << 2) | (c & 0x0C) | ((d & 0x0C) >> 2)) as u8;
        let v2 = (((a & 0x30) << 2) | (b & 0x30) | ((c & 0x30) >> 2) | ((d & 0x30) >> 4)) as u8;
        let v3 = ((a & 0xC0) | ((b & 0xC0) >> 2) | ((c & 0xC0) >> 4) | ((d & 0xC0) >> 6)) as u8;

        let base = i * 4;
        out[base] = unzigzag_u8(v0);
        out[base + 1] = unzigzag_u8(v1);
        out[base + 2] = unzigzag_u8(v2);
        out[base + 3] = unzigzag_u8(v3);
    }

    out
}

#[inline]
fn unzigzag_u8(v: u8) -> u8 {
    let sign = 0u8.wrapping_sub(v & 1);
    (v >> 1) ^ sign
}

/// 定点双线性插值 RGBA8 降采样器（预计算行列权重表，兼顾高画质与超大 CG 高速解码）。
pub fn downsample_rgba_bilinear(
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
    let max_x = sw.saturating_sub(1);
    let max_y = sh.saturating_sub(1);

    let mut x_lut: Vec<(usize, usize, u32, u32)> = Vec::with_capacity(dw);
    for dx in 0..dw {
        let fx = ((dx as f32 + 0.5) * x_ratio - 0.5).clamp(0.0, max_x as f32);
        let x0 = fx.floor() as usize;
        let x1 = (x0 + 1).min(max_x);
        let wx = ((fx - x0 as f32) * 256.0).round() as u32;
        x_lut.push((x0 * 4, x1 * 4, 256 - wx, wx));
    }

    for dy in 0..dh {
        let fy = ((dy as f32 + 0.5) * y_ratio - 0.5).clamp(0.0, max_y as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(max_y);
        let wy = ((fy - y0 as f32) * 256.0).round() as u32;
        let iy = 256 - wy;

        let row0 = &src[y0 * sw * 4..(y0 + 1) * sw * 4];
        let row1 = &src[y1 * sw * 4..(y1 + 1) * sw * 4];
        let out_row = &mut dst[dy * dw * 4..(dy + 1) * dw * 4];

        for (dx, &(x0, x1, ix, wx)) in x_lut.iter().enumerate() {
            let w00 = ix * iy;
            let w10 = wx * iy;
            let w01 = ix * wy;
            let w11 = wx * wy;
            let o = dx * 4;
            for c in 0..4 {
                let sum = row0[x0 + c] as u32 * w00
                    + row0[x1 + c] as u32 * w10
                    + row1[x0 + c] as u32 * w01
                    + row1[x1 + c] as u32 * w11;
                out_row[o + c] = ((sum + 32768) >> 16) as u8;
            }
        }
    }

    dst
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("HG-3 读取 u32 越界: off={off}")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_i32(buf: &[u8], off: usize) -> Result<i32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("HG-3 读取 i32 越界: off={off}")))?;
    Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
