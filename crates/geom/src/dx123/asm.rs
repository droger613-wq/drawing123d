//! ASM／SAT 文字解析。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    Num(f64),
    Word(String),
}

impl Tok {
    pub(super) fn word(&self) -> Option<&str> {
        match self {
            Self::Word(w) => Some(w),
            Self::Num(_) => None,
        }
    }

    pub(super) fn num(&self) -> Option<f64> {
        match self {
            Self::Num(n) => Some(*n),
            Self::Word(_) => None,
        }
    }

    pub(super) fn is(&self, s: &str) -> bool {
        self.word() == Some(s)
    }
}

pub(super) struct Rec {
    pub(super) kind: String,
    pub(super) f: Vec<Tok>,
}

pub struct AsmModel {
    pub(super) recs: Vec<Rec>,
}

impl AsmModel {
    pub fn count(&self, kind: &str) -> usize {
        self.recs.iter().filter(|r| r.kind == kind).count()
    }

    pub fn body_count(&self) -> usize {
        self.count("body")
    }
}

fn to_token(w: &str) -> Tok {
    if w.is_empty() {
        return Tok::Num(0.0);
    }
    let numeric = w.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
    match w.parse::<f64>() {
        Ok(v) if numeric && !v.is_nan() => Tok::Num(v),
        _ => Tok::Word(w.to_owned()),
    }
}

/// 以空格切詞；`@N` 之後接長度 N 的字串（可含空格）。來源是單位元組文字（每個 char ≤ U+00FF）。
fn tokenize(line: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.next_if_eq(&' ').is_some() {}
        if chars.peek().is_none() {
            break;
        }
        let mut w = String::new();
        while let Some(c) = chars.next_if(|&c| c != ' ') {
            w.push(c);
        }
        // 有些詞前後黏著 Tab
        let w = w.trim_matches('\t');
        if let Some(len) = w.strip_prefix('@').filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
            chars.next(); // 一個空白
            out.push(Tok::Word(chars.by_ref().take(len.parse().unwrap_or(0)).collect()));
        } else if w.starts_with('$') {
            out.push(Tok::Word(w.to_owned()));
        } else if w.starts_with('#') {
            out.push(Tok::Word("#".into()));
        } else {
            out.push(to_token(w));
        }
    }
    out
}

fn header_value(text: &str, index: usize) -> Option<f64> {
    let line = text.lines().nth(2)?;
    tokenize(line).get(index)?.num().filter(|v| v.is_finite() && *v > 0.0)
}

/// 檔頭第三行第一個數字＝每個模型單位多少公釐；缺漏時當 1。
pub fn asm_unit_scale(text: &str) -> f64 {
    header_value(text, 0).unwrap_or(1.0)
}

/// 檔頭第三行第二個數字＝絕對容差（模型單位）；缺漏時 1e-6。
pub fn asm_res_abs(text: &str) -> f64 {
    header_value(text, 1).unwrap_or(1e-6)
}

/// 解析 ASM／SAT 文字：前三行為檔頭，其後每筆記錄以 `#` 結尾（可能跨行）。
pub fn parse_asm(text: &str) -> Result<AsmModel, String> {
    let mut recs = Vec::new();
    let mut buf = String::new();
    for line in text.lines().skip(3) {
        if line.starts_with("End-of-") {
            break;
        }
        if !buf.is_empty() {
            buf.push(' ');
        }
        buf.push_str(line);
        if !buf.trim_end().ends_with('#') {
            continue;
        }
        let mut f = tokenize(&buf);
        buf.clear();
        f.pop(); // '#'
        if f.is_empty() {
            continue;
        }
        let kind = match f.remove(0) {
            Tok::Word(w) => w,
            Tok::Num(n) => n.to_string(),
        };
        let kind = kind.strip_prefix('-').unwrap_or(&kind);
        // 容差版子類別（tvertex-vertex 等）前面的欄位與基底類別相同
        let kind = match kind {
            "tvertex-vertex" => "vertex",
            "tedge-edge" => "edge",
            "tcoedge-coedge" => "coedge",
            k => k,
        };
        recs.push(Rec { kind: kind.to_owned(), f });
    }
    if recs.is_empty() {
        return Err("不是可讀取的 ASM 資料".into());
    }
    Ok(AsmModel { recs })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_strings_pointers_and_numbers() {
        let t = tokenize("\tedge $-1 @5 a b c 1.5e2 \tI nan #");
        assert_eq!(
            t,
            vec![
                Tok::Word("edge".into()),
                Tok::Word("$-1".into()),
                Tok::Word("a b c".into()),
                Tok::Num(150.0),
                Tok::Word("I".into()),
                Tok::Word("nan".into()),
                Tok::Word("#".into())
            ]
        );
    }
}
