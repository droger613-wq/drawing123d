//! 最小 ZIP 讀取（stored 與 deflate）。
const NOT_ZIP: &str = "不是有效的 .123dx（找不到 ZIP 目錄）";
const BROKEN: &str = "ZIP 目錄損毀";
/// 解壓總量上限，避免惡意或損毀檔案耗盡記憶體。
const MAX_TOTAL: usize = 512 << 20;

pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

fn u16_at(b: &[u8], o: usize) -> Result<usize, String> {
    let s = b.get(o..o + 2).ok_or(BROKEN)?;
    Ok(u16::from_le_bytes([s[0], s[1]]) as usize)
}

fn u32_at(b: &[u8], o: usize) -> Result<usize, String> {
    let s = b.get(o..o + 4).ok_or(BROKEN)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

pub fn read_zip(buf: &[u8]) -> Result<Vec<ZipEntry>, String> {
    let last = buf.len().checked_sub(22).ok_or(NOT_ZIP)?;
    let eocd = (buf.len().saturating_sub(65557)..=last)
        .rev()
        .find(|&i| buf[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or(NOT_ZIP)?;
    let count = u16_at(buf, eocd + 10)?;
    let mut p = u32_at(buf, eocd + 16)?;
    let mut out = Vec::new();
    let mut total = 0usize;
    for _ in 0..count {
        if u32_at(buf, p)? != 0x0201_4b50 {
            return Err(BROKEN.into());
        }
        let method = u16_at(buf, p + 10)?;
        let size = u32_at(buf, p + 20)?;
        let (nlen, elen, clen) = (u16_at(buf, p + 28)?, u16_at(buf, p + 30)?, u16_at(buf, p + 32)?);
        let local = u32_at(buf, p + 42)?;
        let name = String::from_utf8_lossy(buf.get(p + 46..p + 46 + nlen).ok_or(BROKEN)?).into_owned();
        p += 46 + nlen + elen + clen;
        if name.ends_with('/') {
            continue;
        }
        let start = local + 30 + u16_at(buf, local + 26)? + u16_at(buf, local + 28)?;
        let raw = buf.get(start..start + size).ok_or(BROKEN)?;
        let data = match method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, MAX_TOTAL - total)
                .map_err(|_| format!("ZIP 解壓失敗：{name}"))?,
            m => return Err(format!("不支援的壓縮方式 {m}")),
        };
        total += data.len();
        if total > MAX_TOTAL {
            return Err("檔案解壓後過大".into());
        }
        out.push(ZipEntry { name, data });
    }
    Ok(out)
}
