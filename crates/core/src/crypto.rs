//! CatSystem2 核心加解密算法与 PE `.rsrc` 密钥提取器。
//!
//! 包含：
//! - `cs2_hash`：每字节 8 轮移位后执行 `h = !h` 的 CatSystem2 变体 CRC32 哈希；
//! - `Mt19937_1999`：CatSystem2 使用的 1999 版 Mersenne Twister（乘数 69069，上下 16 位拼接）；
//! - `Blowfish`：标准 16 轮 Feistel 分组密码（小端 32-bit 对加解密）；
//! - `decrypt_kif_filename` / `encrypt_kif_filename`：KIF 目录项 52 字母表自反旋转；
//! - `extract_pe_keys`：直接从无壳 Windows PE 可执行文件 `.rsrc` 提取 `KEY_CODE` 与 `V_CODE2`。

use std::path::Path;

use crate::blowfish_tables::{P_INIT, S_INIT};
use crate::error::{Cs2Error, Result};

/// CatSystem2 专用文件名/密钥哈希（多项式 `0x04C11DB7`，每字节 8 轮移位后按位取反）。
pub fn cs2_hash(data: &[u8]) -> u32 {
    let mut h: u32 = 0xFFFF_FFFF;
    for &b in data {
        h ^= (b as u32) << 24;
        for _ in 0..8 {
            if (h & 0x8000_0000) != 0 {
                h = (h << 1) ^ 0x04C1_1DB7;
            } else {
                h <<= 1;
            }
        }
        h = !h;
    }
    h
}

/// CatSystem2 使用的 1999 年版 MT19937 伪随机数发生器。
#[derive(Clone)]
pub struct Mt19937_1999 {
    mt: [u32; 624],
    mti: usize,
}

impl Mt19937_1999 {
    const N: usize = 624;
    const M: usize = 397;
    const MATRIX_A: u32 = 0x9908_B0DF;
    const UPPER_MASK: u32 = 0x8000_0000;
    const LOWER_MASK: u32 = 0x7FFF_FFFF;

    /// 使用 32-bit 种子按 1999 原版算法初始化状态数组。
    pub fn new(seed: u32) -> Self {
        let mut mt = [0u32; Self::N];
        let mut s = seed;
        for slot in mt.iter_mut() {
            let hi = s & 0xFFFF_0000;
            s = s.wrapping_mul(69069).wrapping_add(1);
            let lo = (s & 0xFFFF_0000) >> 16;
            *slot = hi | lo;
            s = s.wrapping_mul(69069).wrapping_add(1);
        }
        Self { mt, mti: Self::N }
    }

    /// 仅计算首次输出的 `u32`（快速路径：只需生成前 398 个状态词，无需完整填充 624 词）。
    #[inline]
    pub fn first_u32(seed: u32) -> u32 {
        let mut s = seed;
        let mut m0 = 0u32;
        let mut m1 = 0u32;
        let mut m397 = 0u32;
        for i in 0..=Self::M {
            let hi = s & 0xFFFF_0000;
            s = s.wrapping_mul(69069).wrapping_add(1);
            let lo = (s & 0xFFFF_0000) >> 16;
            let val = hi | lo;
            s = s.wrapping_mul(69069).wrapping_add(1);
            match i {
                0 => m0 = val,
                1 => m1 = val,
                Self::M => m397 = val,
                _ => {}
            }
        }
        let mut y = (m0 & Self::UPPER_MASK) | (m1 & Self::LOWER_MASK);
        y = m397 ^ (y >> 1) ^ if (y & 1) != 0 { Self::MATRIX_A } else { 0 };
        Self::temper(y)
    }

    /// 生成下一个 32-bit 无符号随机整数。
    pub fn gen_u32(&mut self) -> u32 {
        if self.mti >= Self::N {
            self.twist();
        }
        let y = self.mt[self.mti];
        self.mti += 1;
        Self::temper(y)
    }

    #[inline]
    fn temper(mut y: u32) -> u32 {
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^= y >> 18;
        y
    }

    fn twist(&mut self) {
        const MAG01: [u32; 2] = [0, Mt19937_1999::MATRIX_A];
        for kk in 0..(Self::N - Self::M) {
            let y = (self.mt[kk] & Self::UPPER_MASK) | (self.mt[kk + 1] & Self::LOWER_MASK);
            self.mt[kk] = self.mt[kk + Self::M] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
        }
        for kk in (Self::N - Self::M)..(Self::N - 1) {
            let y = (self.mt[kk] & Self::UPPER_MASK) | (self.mt[kk + 1] & Self::LOWER_MASK);
            self.mt[kk] = self.mt[kk + Self::M - Self::N] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
        }
        let y = (self.mt[Self::N - 1] & Self::UPPER_MASK) | (self.mt[0] & Self::LOWER_MASK);
        self.mt[Self::N - 1] = self.mt[Self::M - 1] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
        self.mti = 0;
    }
}

/// 标准 Blowfish 分组密码（CatSystem2 采用小端 `u32` 对封装 8 字节块）。
#[derive(Clone)]
pub struct Blowfish {
    p: [u32; 18],
    s: [[u32; 256]; 4],
}

impl Blowfish {
    /// 使用任意非空字节密钥初始化 Blowfish 轮密钥与 S 盒。
    pub fn new(key: &[u8]) -> Result<Self> {
        if key.is_empty() {
            return Err(Cs2Error::InvalidFormat("Blowfish 密钥不能为空".into()));
        }
        let mut bf = Self {
            p: P_INIT,
            s: S_INIT,
        };
        let mut j = 0usize;
        for i in 0..18 {
            let mut data = 0u32;
            for _ in 0..4 {
                data = (data << 8) | (key[j] as u32);
                j += 1;
                if j >= key.len() {
                    j = 0;
                }
            }
            bf.p[i] ^= data;
        }
        let (mut l, mut r) = (0u32, 0u32);
        for i in (0..18).step_by(2) {
            (l, r) = bf.encrypt_block(l, r);
            bf.p[i] = l;
            bf.p[i + 1] = r;
        }
        for i in 0..4 {
            for k in (0..256).step_by(2) {
                (l, r) = bf.encrypt_block(l, r);
                bf.s[i][k] = l;
                bf.s[i][k + 1] = r;
            }
        }
        Ok(bf)
    }

    #[inline]
    fn f(&self, x: u32) -> u32 {
        let a = ((x >> 24) & 0xFF) as usize;
        let b = ((x >> 16) & 0xFF) as usize;
        let c = ((x >> 8) & 0xFF) as usize;
        let d = (x & 0xFF) as usize;
        let mut y = self.s[0][a].wrapping_add(self.s[1][b]);
        y ^= self.s[2][c];
        y.wrapping_add(self.s[3][d])
    }

    /// 加密单个 64-bit 分组 `(l, r)`。
    #[inline]
    pub fn encrypt_block(&self, mut l: u32, mut r: u32) -> (u32, u32) {
        for i in 0..16 {
            l ^= self.p[i];
            r ^= self.f(l);
            std::mem::swap(&mut l, &mut r);
        }
        std::mem::swap(&mut l, &mut r);
        r ^= self.p[16];
        l ^= self.p[17];
        (l, r)
    }

    /// 解密单个 64-bit 分组 `(l, r)`。
    #[inline]
    pub fn decrypt_block(&self, mut l: u32, mut r: u32) -> (u32, u32) {
        for i in (2..18).rev() {
            l ^= self.p[i];
            r ^= self.f(l);
            std::mem::swap(&mut l, &mut r);
        }
        std::mem::swap(&mut l, &mut r);
        r ^= self.p[1];
        l ^= self.p[0];
        (l, r)
    }

    /// 按小端 8 字节块就地解密缓冲区（末尾不足 8 字节的尾块按 CatSystem2 规范保持原样）。
    pub fn decrypt_le_in_place(&self, buf: &mut [u8]) {
        for chunk in buf.chunks_exact_mut(8) {
            let l = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let r = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let (dl, dr) = self.decrypt_block(l, r);
            chunk[0..4].copy_from_slice(&dl.to_le_bytes());
            chunk[4..8].copy_from_slice(&dr.to_le_bytes());
        }
    }

    /// 按小端 8 字节块就地加密缓冲区（末尾不足 8 字节保持原样）。
    pub fn encrypt_le_in_place(&self, buf: &mut [u8]) {
        for chunk in buf.chunks_exact_mut(8) {
            let l = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let r = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let (el, er) = self.encrypt_block(l, r);
            chunk[0..4].copy_from_slice(&el.to_le_bytes());
            chunk[4..8].copy_from_slice(&er.to_le_bytes());
        }
    }
}

const KIF_ALPHA: &[u8; 52] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

#[inline]
fn kif_alpha_index(b: u8) -> Option<usize> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as usize),
        b'a'..=b'z' => Some((b - b'a') as usize + 26),
        _ => None,
    }
}

/// 解密 KIF 目录项文件名（52 字母表自反旋转，随后按 Windows CP932 解码为 UTF-8）。
pub fn decrypt_kif_filename(enc: &[u8], vhash: u32, entry_index: u32) -> String {
    let k = Mt19937_1999::first_u32(vhash.wrapping_add(entry_index));
    let sh = (((k >> 24)
        .wrapping_add(k >> 16)
        .wrapping_add(k >> 8)
        .wrapping_add(k))
        & 0xFF) as i32;
    let mut out = Vec::with_capacity(enc.len());
    for (j, &b) in enc.iter().enumerate() {
        if let Some(p) = kif_alpha_index(b) {
            let idx = (51 - (p as i32) - sh - (j as i32)).rem_euclid(52) as usize;
            out.push(KIF_ALPHA[idx]);
        } else {
            out.push(b);
        }
    }
    crate::encoding::decode_cp932(&out)
}

/// 加密 KIF 目录项文件名（与 `decrypt_kif_filename` 互逆，用于构造单元测试封包）。
pub fn encrypt_kif_filename(plain: &[u8], vhash: u32, entry_index: u32) -> Vec<u8> {
    let k = Mt19937_1999::first_u32(vhash.wrapping_add(entry_index));
    let sh = (((k >> 24)
        .wrapping_add(k >> 16)
        .wrapping_add(k >> 8)
        .wrapping_add(k))
        & 0xFF) as i32;
    let mut out = Vec::with_capacity(plain.len());
    for (j, &b) in plain.iter().enumerate() {
        if let Some(p) = kif_alpha_index(b) {
            let idx = (51 - (p as i32) - sh - (j as i32)).rem_euclid(52) as usize;
            out.push(KIF_ALPHA[idx]);
        } else {
            out.push(b);
        }
    }
    out
}

/// 从无壳 Windows PE 可执行文件 `.rsrc` 提取出的 CatSystem2 密钥信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeKeyInfo {
    /// 解密后的 `KEY_CODE`（通常为 `"FRONTWING"`）。
    pub key_code: String,
    /// 解密后的 `V_CODE2`（如 `"FW-6JD55162"`）。
    pub v_code2: String,
    /// `cs2_hash(v_code2.as_bytes())` 预计算结果。
    pub vhash: u32,
}

/// 从文件路径读取 PE 可执行文件并提取 `KEY_CODE` 与 `V_CODE2`。
pub fn extract_pe_keys_from_file(path: &Path) -> Result<PeKeyInfo> {
    let bytes = std::fs::read(path)?;
    extract_pe_keys(&bytes)
}

/// 直接从内存中的无壳 PE 字节流解析 `.rsrc` 并提取 `KEY_CODE` 与 `V_CODE2`。
pub fn extract_pe_keys(exe_bytes: &[u8]) -> Result<PeKeyInfo> {
    if exe_bytes.len() < 0x40 || &exe_bytes[0..2] != b"MZ" {
        return Err(Cs2Error::InvalidMagic {
            expected: "MZ".into(),
            actual: format!("{:?}", &exe_bytes.get(0..2)),
        });
    }
    let pe_off = read_u32(exe_bytes, 0x3C)? as usize;
    if exe_bytes.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        return Err(Cs2Error::PeResource("无效 PE 签名".into()));
    }
    let num_sections = read_u16(exe_bytes, pe_off + 6)? as usize;
    let opt_hdr_size = read_u16(exe_bytes, pe_off + 20)? as usize;
    let sec_table_off = pe_off + 24 + opt_hdr_size;

    let mut rsrc_sec: Option<(u32, usize, usize)> = None;
    for i in 0..num_sections {
        let off = sec_table_off + i * 40;
        if off + 40 > exe_bytes.len() {
            return Err(Cs2Error::Truncated("PE 节表截断".into()));
        }
        let name = &exe_bytes[off..off + 8];
        if name.starts_with(b".rsrc\0") || name == b".rsrc\0\0\0" {
            let vaddr = read_u32(exe_bytes, off + 12)?;
            let raw_size = read_u32(exe_bytes, off + 16)? as usize;
            let raw_ptr = read_u32(exe_bytes, off + 20)? as usize;
            rsrc_sec = Some((vaddr, raw_ptr, raw_size));
            break;
        }
    }
    let (vaddr, raw_ptr, raw_size) =
        rsrc_sec.ok_or_else(|| Cs2Error::PeResource("未找到 .rsrc 节（可能被加壳）".into()))?;
    if raw_ptr.saturating_add(raw_size) > exe_bytes.len() {
        return Err(Cs2Error::Truncated(".rsrc 节越界".into()));
    }
    let rsrc = &exe_bytes[raw_ptr..raw_ptr + raw_size];

    let key_raw = find_rsrc_leaf_by_root_name(rsrc, vaddr, "KEY_CODE")?
        .ok_or_else(|| Cs2Error::PeResource("未在 .rsrc 中找到 KEY_CODE 资源".into()))?;
    let vcode2_raw = find_rsrc_leaf_by_root_name(rsrc, vaddr, "V_CODE2")?
        .ok_or_else(|| Cs2Error::PeResource("未在 .rsrc 中找到 V_CODE2 资源".into()))?;

    let key_bytes: Vec<u8> = key_raw.iter().map(|&b| b ^ 0xCD).collect();
    let key_trimmed = trim_nul(&key_bytes);
    let key_code = String::from_utf8_lossy(key_trimmed).into_owned();

    let bf = Blowfish::new(key_trimmed)?;
    let mut vcode2_dec = vcode2_raw.to_vec();
    bf.decrypt_le_in_place(&mut vcode2_dec);
    let vcode2_trimmed = trim_nul(&vcode2_dec);
    let v_code2 = String::from_utf8_lossy(vcode2_trimmed).into_owned();
    let vhash = cs2_hash(v_code2.as_bytes());

    Ok(PeKeyInfo {
        key_code,
        v_code2,
        vhash,
    })
}

fn trim_nul(bytes: &[u8]) -> &[u8] {
    match bytes.iter().position(|&b| b == 0) {
        Some(pos) => &bytes[..pos],
        None => bytes,
    }
}

fn find_rsrc_leaf_by_root_name<'a>(
    rsrc: &'a [u8],
    rsrc_vaddr: u32,
    target_root: &str,
) -> Result<Option<&'a [u8]>> {
    let n_named = read_u16(rsrc, 12)? as usize;
    let n_id = read_u16(rsrc, 14)? as usize;
    for i in 0..(n_named + n_id) {
        let e_off = 16 + i * 8;
        let name_or_id = read_u32(rsrc, e_off)?;
        let sub = read_u32(rsrc, e_off + 4)?;
        if (name_or_id & 0x8000_0000) == 0 {
            continue;
        }
        let s_off = (name_or_id & 0x7FFF_FFFF) as usize;
        let label = read_rsrc_utf16_name(rsrc, s_off)?;
        if label.eq_ignore_ascii_case(target_root) {
            return first_rsrc_leaf(rsrc, rsrc_vaddr, sub, 0);
        }
    }
    Ok(None)
}

fn first_rsrc_leaf<'a>(
    rsrc: &'a [u8],
    rsrc_vaddr: u32,
    entry_val: u32,
    depth: usize,
) -> Result<Option<&'a [u8]>> {
    if depth > 8 {
        return Err(Cs2Error::PeResource("资源目录递归层数异常".into()));
    }
    if (entry_val & 0x8000_0000) != 0 {
        let dir_off = (entry_val & 0x7FFF_FFFF) as usize;
        let n_named = read_u16(rsrc, dir_off + 12)? as usize;
        let n_id = read_u16(rsrc, dir_off + 14)? as usize;
        if n_named + n_id == 0 {
            return Ok(None);
        }
        let sub = read_u32(rsrc, dir_off + 16 + 4)?;
        first_rsrc_leaf(rsrc, rsrc_vaddr, sub, depth + 1)
    } else {
        let leaf_off = entry_val as usize;
        let data_rva = read_u32(rsrc, leaf_off)?;
        let size = read_u32(rsrc, leaf_off + 4)? as usize;
        if data_rva < rsrc_vaddr {
            return Err(Cs2Error::PeResource("资源数据 RVA 小于 .rsrc 基址".into()));
        }
        let rel = (data_rva - rsrc_vaddr) as usize;
        let end = rel
            .checked_add(size)
            .ok_or_else(|| Cs2Error::Truncated("资源长度溢出".into()))?;
        if end > rsrc.len() {
            return Err(Cs2Error::Truncated("资源叶子数据越界".into()));
        }
        Ok(Some(&rsrc[rel..end]))
    }
}

fn read_rsrc_utf16_name(rsrc: &[u8], off: usize) -> Result<String> {
    let len = read_u16(rsrc, off)? as usize;
    let byte_len = len * 2;
    let start = off + 2;
    if start + byte_len > rsrc.len() {
        return Err(Cs2Error::Truncated("资源名 UTF-16 越界".into()));
    }
    let units: Vec<u16> = rsrc[start..start + byte_len]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Ok(String::from_utf16_lossy(&units))
}

#[inline]
fn read_u16(buf: &[u8], off: usize) -> Result<u16> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| Cs2Error::Truncated(format!("读取 u16 越界: off={off}")))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("读取 u32 越界: off={off}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
