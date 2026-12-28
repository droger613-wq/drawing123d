//! 文字與位元組的雜湊。

/// FNV-1a 雜湊（與 V16 hashText 一致）。
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut h1: u32 = 0x811c_9dc5;
    let mut h2: u32 = 0x0100_0193;
    for &b in bytes {
        h1 = (h1 ^ b as u32).wrapping_mul(1677_7619);
        h2 = (h2 ^ b as u32).wrapping_mul(2246_822519);
    }
    format!("{h1:08x}{h2:08x}{:x}", bytes.len())
}

pub fn hash_text(s: &str) -> String {
    hash_bytes(s.as_bytes())
}
