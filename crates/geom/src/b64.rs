//! 零依賴精簡 Base64 編解碼（相容 V16 .d123 內的 MeshGeom.data 格式）。
const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 { TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[b2 & 0x3f] as char } else { '=' });
    }
    out
}

pub fn decode(input: &str) -> Result<Vec<u8>, String> {
    let mut val = [0xffu8; 256];
    for (i, &c) in TABLE.iter().enumerate() {
        val[c as usize] = i as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return Err("Base64 長度不正確".into());
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks_exact(4) {
        let mut v = [0u8; 4];
        let mut pad = 0;
        for i in 0..4 {
            if chunk[i] == b'=' {
                pad += 1;
            } else {
                let d = val[chunk[i] as usize];
                if d == 0xff {
                    return Err("Base64 字元無效".into());
                }
                v[i] = d;
            }
        }
        out.push((v[0] << 2) | (v[1] >> 4));
        if pad < 2 {
            out.push((v[1] << 4) | (v[2] >> 2));
        }
        if pad == 0 {
            out.push((v[2] << 6) | v[3]);
        }
    }
    Ok(out)
}
