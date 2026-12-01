//! CatSystem2 独立递归下降表达式求值器与变量赋值解析器。
//!
//! 实证覆盖三部曲全部脚本表达式语法：
//! - 整数常量（十进制、`0xHEX`、`$HEX`）；
//! - 百分比字面量（如 `150%`，在整型求值中取数值部分，另提供 `eval_scale_factor`）；
//! - 静态与动态索引变量读取：`#100`、`#(950+#300)`、`#(1050+0)`（支持任意层嵌套）；
//! - 当前值锚点：`@`（如 `@-512`、`@+288`，用于 `move` / `shake` 等相对坐标计算）；
//! - 完整运算符优先级：`||` < `&&` < `|` < `^` < `&` < `== !=` < `< <= > >=` < `<< >>` < `+ -` < `* / %` < 一元 `+ - ! ~`；
//! - 左值赋值：`#100 = 1`、`#(950+#300)=512-256`、`#612=(#612|(1<<1))` 及 `+= -= *= /= |= &=`；
//! - 批量槽位选择器：`0`、`[0-5]`、`[1,2]`、`[0,2-4]`。

use crate::error::{Cs2Error, Result};

/// 表达式求值上下文（仅提供只读变量查询与可选 `@` 当前值）。
pub trait VarLookup {
    /// 读取编号为 `index` 的 `#var` 整数值（越界返回 `0`）。
    fn get_var(&self, index: usize) -> i32;
}

impl<F> VarLookup for F
where
    F: Fn(usize) -> i32,
{
    fn get_var(&self, index: usize) -> i32 {
        self(index)
    }
}

/// 赋值运算符类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    BitOr,
    BitAnd,
}

/// 解析后的单行变量赋值语句：`#(lhs_expr) <op> <rhs_expr>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAssignment {
    /// 目标变量编号（已求值后的索引）。
    pub target_var: usize,
    /// 赋值运算符。
    pub op: AssignOp,
    /// 右值求值结果。
    pub rhs_value: i32,
}

const MAX_RECURSION_DEPTH: usize = 64;

struct Parser<'a, V: VarLookup> {
    src: &'a [u8],
    pos: usize,
    vars: &'a V,
    at_value: i32,
    depth: usize,
}

impl<'a, V: VarLookup> Parser<'a, V> {
    fn new(input: &'a str, vars: &'a V, at_value: i32) -> Self {
        Self {
            src: input.as_bytes(),
            pos: 0,
            vars,
            at_value,
            depth: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn starts_with(&mut self, lit: &[u8]) -> bool {
        self.skip_ws();
        self.src[self.pos..].starts_with(lit)
    }

    fn consume_if(&mut self, lit: &[u8]) -> bool {
        if self.starts_with(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn parse_expr(&mut self) -> Result<i64> {
        self.depth += 1;
        if self.depth > MAX_RECURSION_DEPTH {
            return Err(Cs2Error::InvalidFormat("表达式递归层数超限".into()));
        }
        let val = self.parse_logical_or();
        self.depth -= 1;
        val
    }

    fn parse_logical_or(&mut self) -> Result<i64> {
        let mut lhs = self.parse_logical_and()?;
        while self.consume_if(b"||") {
            let rhs = self.parse_logical_and()?;
            lhs = i64::from(lhs != 0 || rhs != 0);
        }
        Ok(lhs)
    }

    fn parse_logical_and(&mut self) -> Result<i64> {
        let mut lhs = self.parse_bit_or()?;
        while self.consume_if(b"&&") {
            let rhs = self.parse_bit_or()?;
            lhs = i64::from(lhs != 0 && rhs != 0);
        }
        Ok(lhs)
    }

    fn parse_bit_or(&mut self) -> Result<i64> {
        let mut lhs = self.parse_bit_xor()?;
        loop {
            self.skip_ws();
            if self.src[self.pos..].starts_with(b"|") && !self.src[self.pos..].starts_with(b"||") {
                self.pos += 1;
                let rhs = self.parse_bit_xor()?;
                lhs |= rhs;
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_bit_xor(&mut self) -> Result<i64> {
        let mut lhs = self.parse_bit_and()?;
        while self.consume_if(b"^") {
            let rhs = self.parse_bit_and()?;
            lhs ^= rhs;
        }
        Ok(lhs)
    }

    fn parse_bit_and(&mut self) -> Result<i64> {
        let mut lhs = self.parse_equality()?;
        loop {
            self.skip_ws();
            if self.src[self.pos..].starts_with(b"&") && !self.src[self.pos..].starts_with(b"&&") {
                self.pos += 1;
                let rhs = self.parse_equality()?;
                lhs &= rhs;
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self) -> Result<i64> {
        let mut lhs = self.parse_relational()?;
        loop {
            if self.consume_if(b"==") {
                let rhs = self.parse_relational()?;
                lhs = i64::from(lhs == rhs);
            } else if self.consume_if(b"!=") || self.consume_if(b"<>") {
                let rhs = self.parse_relational()?;
                lhs = i64::from(lhs != rhs);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_relational(&mut self) -> Result<i64> {
        let mut lhs = self.parse_shift()?;
        loop {
            if self.consume_if(b"<=") {
                let rhs = self.parse_shift()?;
                lhs = i64::from(lhs <= rhs);
            } else if self.consume_if(b">=") {
                let rhs = self.parse_shift()?;
                lhs = i64::from(lhs >= rhs);
            } else if self.starts_with(b"<") && !self.starts_with(b"<<") {
                self.pos += 1;
                let rhs = self.parse_shift()?;
                lhs = i64::from(lhs < rhs);
            } else if self.starts_with(b">") && !self.starts_with(b">>") {
                self.pos += 1;
                let rhs = self.parse_shift()?;
                lhs = i64::from(lhs > rhs);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_shift(&mut self) -> Result<i64> {
        let mut lhs = self.parse_additive()?;
        loop {
            if self.consume_if(b"<<") {
                let rhs = self.parse_additive()?;
                let shift = (rhs.clamp(0, 63)) as u32;
                lhs = (lhs as i32).wrapping_shl(shift) as i64;
            } else if self.consume_if(b">>") {
                let rhs = self.parse_additive()?;
                let shift = (rhs.clamp(0, 63)) as u32;
                lhs = (lhs as i32).wrapping_shr(shift) as i64;
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_additive(&mut self) -> Result<i64> {
        let mut lhs = self.parse_multiplicative()?;
        loop {
            if self.consume_if(b"+") {
                let rhs = self.parse_multiplicative()?;
                lhs = lhs.wrapping_add(rhs);
            } else if self.consume_if(b"-") {
                let rhs = self.parse_multiplicative()?;
                lhs = lhs.wrapping_sub(rhs);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_multiplicative(&mut self) -> Result<i64> {
        let mut lhs = self.parse_unary()?;
        loop {
            if self.consume_if(b"*") {
                let rhs = self.parse_unary()?;
                lhs = lhs.wrapping_mul(rhs);
            } else if self.consume_if(b"/") {
                let rhs = self.parse_unary()?;
                lhs = if rhs == 0 { 0 } else { lhs.wrapping_div(rhs) };
            } else if self.consume_if(b"%") {
                // 若 % 后紧接合法操作数起始符（如 `10%3` / `10 % 3`），执行整型取模；
                // 否则视为百分比字面量后缀（如 `150%` / `(100+50)%`），直接消费 `%` 并保持原值。
                self.skip_ws();
                if self.pos < self.src.len()
                    && matches!(
                        self.src[self.pos],
                        b'0'..=b'9' | b'(' | b'#' | b'@' | b'$' | b'+' | b'-' | b'!' | b'~'
                    )
                {
                    let rhs = self.parse_unary()?;
                    lhs = if rhs == 0 { 0 } else { lhs.wrapping_rem(rhs) };
                }
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<i64> {
        if self.consume_if(b"+") {
            return self.parse_unary();
        }
        if self.consume_if(b"-") {
            return Ok(self.parse_unary()?.wrapping_neg());
        }
        if self.consume_if(b"!") {
            return Ok(i64::from(self.parse_unary()? == 0));
        }
        if self.consume_if(b"~") {
            return Ok(!(self.parse_unary()?));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<i64> {
        let Some(b) = self.peek() else {
            return Err(Cs2Error::InvalidFormat("表达式意外结束".into()));
        };
        match b {
            b'(' => {
                self.pos += 1;
                let v = self.parse_expr()?;
                if !self.consume_if(b")") {
                    return Err(Cs2Error::InvalidFormat("表达式缺少右括号 ')'".into()));
                }
                Ok(v)
            }
            b'#' => {
                self.pos += 1;
                let idx = if self.consume_if(b"(") {
                    let v = self.parse_expr()?;
                    if !self.consume_if(b")") {
                        return Err(Cs2Error::InvalidFormat("动态变量引用 '#(...)' 缺少 ')'".into()));
                    }
                    v
                } else {
                    self.parse_decimal_digits()?
                };
                if idx < 0 {
                    Ok(0)
                } else {
                    Ok(self.vars.get_var(idx as usize) as i64)
                }
            }
            b'@' => {
                self.pos += 1;
                Ok(self.at_value as i64)
            }
            b'$' => {
                self.pos += 1;
                self.parse_hex_digits()
            }
            b'0'..=b'9' => {
                if self.src[self.pos..].starts_with(b"0x") || self.src[self.pos..].starts_with(b"0X") {
                    self.pos += 2;
                    self.parse_hex_digits()
                } else {
                    self.parse_decimal_digits()
                }
            }
            other => Err(Cs2Error::InvalidFormat(format!(
                "表达式遇到非法字符 '{}'",
                other as char
            ))),
        }
    }

    fn parse_decimal_digits(&mut self) -> Result<i64> {
        let start = self.pos;
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(Cs2Error::InvalidFormat("期望十进制整数".into()));
        }
        let s = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|e| Cs2Error::InvalidFormat(e.to_string()))?;
        s.parse::<i64>()
            .map_err(|e| Cs2Error::InvalidFormat(format!("整数解析失败 '{s}': {e}")))
    }

    fn parse_hex_digits(&mut self) -> Result<i64> {
        let start = self.pos;
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_hexdigit() {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(Cs2Error::InvalidFormat("期望十六进制数字".into()));
        }
        let s = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|e| Cs2Error::InvalidFormat(e.to_string()))?;
        u64::from_str_radix(s, 16)
            .map(|u| u as i64)
            .map_err(|e| Cs2Error::InvalidFormat(format!("十六进制解析失败 '{s}': {e}")))
    }
}

/// 求值完整整数表达式，返回 `i32`。
pub fn eval_i32<V: VarLookup>(expr: &str, vars: &V, at_value: i32) -> Result<i32> {
    let mut p = Parser::new(expr, vars, at_value);
    let val = p.parse_expr()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(Cs2Error::InvalidFormat(format!(
            "表达式 '{}' 末尾存在未消费字符: '{}'",
            expr,
            &expr[p.pos..]
        )));
    }
    Ok(val as i32)
}

/// 求值布尔条件表达式（非 0 为真）。
pub fn eval_bool<V: VarLookup>(expr: &str, vars: &V) -> Result<bool> {
    Ok(eval_i32(expr, vars, 0)? != 0)
}

/// 求值比例参数（支持 `"150%"` → `1.5`，以及无 `%` 时的百分数如 `"50"` → `0.5`）。
pub fn eval_scale_percent<V: VarLookup>(expr: &str, vars: &V) -> Result<f32> {
    let v = eval_i32(expr.trim(), vars, 100)?;
    Ok((v as f32) / 100.0)
}

/// 解析形如 `if (<cond>) <rest>` 或 `if(<cond>) <rest>` 的单行条件语句，返回 `(cond_str, rest_cmd)`。
pub fn split_if_statement(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    let lower_prefix = trimmed.get(0..2)?;
    if !lower_prefix.eq_ignore_ascii_case("if") {
        return None;
    }
    let after_if = trimmed[2..].trim_start();
    if !after_if.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_quote = false;
    for (idx, ch) in after_if.char_indices() {
        if ch == '"' {
            in_quote = !in_quote;
            continue;
        }
        if in_quote {
            continue;
        }
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                let cond = &after_if[1..idx];
                let rest = after_if[idx + 1..].trim();
                return Some((cond, rest));
            }
        }
    }
    None
}

/// 解析单行 `#var` 赋值语句（如 `#194=68`、`#(950+#300)=512-256`、`#612=(#612|(1<<1))`）。
pub fn parse_var_assignment<V: VarLookup>(line: &str, vars: &V) -> Result<Option<ParsedAssignment>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('#') {
        return Ok(None);
    }
    // 解析左值索引：#digits 或 #(...)
    let rest = &trimmed[1..];
    let (var_idx, after_lhs) = if rest.starts_with('(') {
        let mut depth = 0usize;
        let mut close_pos = None;
        for (idx, ch) in rest.char_indices() {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    close_pos = Some(idx);
                    break;
                }
            }
        }
        let Some(end) = close_pos else {
            return Err(Cs2Error::InvalidFormat(format!("左值动态变量缺少 ')': {line}")));
        };
        let idx_val = eval_i32(&rest[1..end], vars, 0)?;
        (idx_val.max(0) as usize, rest[end + 1..].trim_start())
    } else {
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if end == 0 {
            return Ok(None);
        }
        let idx_val = rest[..end]
            .parse::<usize>()
            .map_err(|e| Cs2Error::InvalidFormat(format!("左值变量编号非法: {e}")))?;
        (idx_val, rest[end..].trim_start())
    };

    if after_lhs.starts_with("++") {
        return Ok(Some(ParsedAssignment {
            target_var: var_idx,
            op: AssignOp::Add,
            rhs_value: 1,
        }));
    }
    if after_lhs.starts_with("--") {
        return Ok(Some(ParsedAssignment {
            target_var: var_idx,
            op: AssignOp::Sub,
            rhs_value: 1,
        }));
    }

    let (op, rhs_str) = if let Some(s) = after_lhs.strip_prefix("+=") {
        (AssignOp::Add, s)
    } else if let Some(s) = after_lhs.strip_prefix("-=") {
        (AssignOp::Sub, s)
    } else if let Some(s) = after_lhs.strip_prefix("*=") {
        (AssignOp::Mul, s)
    } else if let Some(s) = after_lhs.strip_prefix("/=") {
        (AssignOp::Div, s)
    } else if let Some(s) = after_lhs.strip_prefix("|=") {
        (AssignOp::BitOr, s)
    } else if let Some(s) = after_lhs.strip_prefix("&=") {
        (AssignOp::BitAnd, s)
    } else if let Some(s) = after_lhs.strip_prefix('=') {
        // 避免误判 ==
        if s.starts_with('=') {
            return Ok(None);
        }
        (AssignOp::Set, s)
    } else {
        return Ok(None);
    };

    let rhs_clean = rhs_str.split("//").next().unwrap_or(rhs_str).trim();
    let rhs_value = eval_i32(rhs_clean, vars, 0)?;
    Ok(Some(ParsedAssignment {
        target_var: var_idx,
        op,
        rhs_value,
    }))
}

/// 解析 CatSystem2 批量槽位选择器：
/// - `"0"` → `[0]`
/// - `"[0-5]"` → `[0, 1, 2, 3, 4, 5]`
/// - `"[1,2]"` → `[1, 2]`
/// - `"[0,2-4]"` → `[0, 2, 3, 4]`
pub fn parse_slot_selector(token: &str, max_slots: usize) -> Option<Vec<usize>> {
    let t = token.trim();
    if t.starts_with('[') && t.ends_with(']') {
        let inner = &t[1..t.len() - 1];
        let mut out = Vec::new();
        for part in inner.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((a, b)) = p.split_once('-') {
                let lo: usize = a.trim().parse().ok()?;
                let hi: usize = b.trim().parse().ok()?;
                let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
                for s in lo..=hi.min(max_slots.saturating_sub(1)) {
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            } else {
                let s: usize = p.parse().ok()?;
                if s < max_slots && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    } else if let Ok(s) = t.parse::<usize>() {
        if s < max_slots {
            Some(vec![s])
        } else {
            None
        }
    } else {
        None
    }
}

/// 解析 CatSystem2 `$AARRGGBB` 或 `$RRGGBB` 颜色字面量为 `u32` (ARGB)。
pub fn parse_cs2_color_hex(token: &str) -> Option<u32> {
    let t = token.trim();
    let hex = t.strip_prefix('$').or_else(|| t.strip_prefix("0x")).or_else(|| t.strip_prefix("0X"))?;
    if hex.len() == 6 {
        let rgb = u32::from_str_radix(hex, 16).ok()?;
        Some(0xFF00_0000 | rgb)
    } else if hex.len() == 8 {
        u32::from_str_radix(hex, 16).ok()
    } else {
        None
    }
}
