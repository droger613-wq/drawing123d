//! MP4 封裝（0.36.0）：Motion JPEG 影格寫入 ISO BMFF（ftyp/moov/mdat）。
//! 純 Rust、無外部編碼器；VLC／ffmpeg／QuickTime 可播。影格為 JPEG，
//! 每格獨立可解碼（全關鍵格），檔案較 H.264 大，換取跨平台與 WASM 可用。

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(payload.len() + 8);
    v.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}
fn full(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![version, (flags >> 16) as u8, (flags >> 8) as u8, flags as u8];
    p.extend_from_slice(payload);
    bx(kind, &p)
}

/// RGBA 影格編成 JPEG（品質 90）。
pub fn encode_jpeg(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or("影格尺寸與資料不符")?;
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// 把 JPEG 影格封裝成 MP4。`fps_num/fps_den` 為幀率，影格等長。
pub fn mux_mjpeg_mp4(frames: &[Vec<u8>], width: u32, height: u32, fps_num: u32, fps_den: u32) -> Vec<u8> {
    let timescale = fps_num.max(1);
    let delta = fps_den.max(1);
    let duration = delta as u64 * frames.len() as u64;
    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(b"isom");
    ftyp.extend_from_slice(&512u32.to_be_bytes());
    ftyp.extend_from_slice(b"isomiso2mp41");
    let ftyp = bx(b"ftyp", &ftyp);

    // mdat 先算偏移：ftyp + mdat header
    let mdat_header = 8u64;
    let chunk_offset = ftyp.len() as u64 + mdat_header;
    let mut mdat_payload = Vec::new();
    for f in frames { mdat_payload.extend_from_slice(f); }
    let mdat = bx(b"mdat", &mdat_payload);

    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // creation
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // modification
    mvhd.extend_from_slice(&timescale.to_be_bytes());
    mvhd.extend_from_slice(&(duration as u32).to_be_bytes());
    mvhd.extend_from_slice(&0x00010000u32.to_be_bytes()); // rate 1.0
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume
    mvhd.extend_from_slice(&0u16.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 8]);
    for v in [0x00010000u32, 0, 0, 0, 0x00010000, 0, 0, 0, 0x40000000] {
        mvhd.extend_from_slice(&v.to_be_bytes());
    }
    mvhd.extend_from_slice(&[0u8; 24]);
    mvhd.extend_from_slice(&2u32.to_be_bytes()); // next track id
    let mvhd = full(b"mvhd", 0, 0, &mvhd);

    let mut tkhd = Vec::new();
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&1u32.to_be_bytes()); // track id
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&(duration as u32).to_be_bytes());
    tkhd.extend_from_slice(&[0u8; 8]);
    tkhd.extend_from_slice(&0i16.to_be_bytes()); // layer
    tkhd.extend_from_slice(&0i16.to_be_bytes()); // alternate group
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // volume (video=0)
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    for v in [0x00010000u32, 0, 0, 0, 0x00010000, 0, 0, 0, 0x40000000] {
        tkhd.extend_from_slice(&v.to_be_bytes());
    }
    tkhd.extend_from_slice(&(width << 16).to_be_bytes());
    tkhd.extend_from_slice(&(height << 16).to_be_bytes());
    let tkhd = full(b"tkhd", 0, 7, &tkhd);

    let mut mdhd = Vec::new();
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&timescale.to_be_bytes());
    mdhd.extend_from_slice(&(duration as u32).to_be_bytes());
    mdhd.extend_from_slice(&0x55c4u16.to_be_bytes()); // und
    mdhd.extend_from_slice(&0u16.to_be_bytes());
    let mdhd = full(b"mdhd", 0, 0, &mdhd);

    let mut hdlr = Vec::new();
    hdlr.extend_from_slice(&0u32.to_be_bytes());
    hdlr.extend_from_slice(b"vide");
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.extend_from_slice(b"VideoHandler\0");
    let hdlr = full(b"hdlr", 0, 0, &hdlr);

    let vmhd = full(b"vmhd", 0, 1, &[0u8; 8]);
    let mut url = Vec::new();
    let url = full(b"url ", 0, 1, &url);
    let dref = full(b"dref", 0, 0, &[&1u32.to_be_bytes()[..], &url[..]].concat());
    let dinf = bx(b"dinf", &dref);

    // jpeg sample entry
    let mut jpeg = Vec::new();
    jpeg.extend_from_slice(&[0u8; 6]);
    jpeg.extend_from_slice(&1u16.to_be_bytes()); // data ref idx
    jpeg.extend_from_slice(&0u16.to_be_bytes()); // version
    jpeg.extend_from_slice(&0u16.to_be_bytes()); // revision
    jpeg.extend_from_slice(&[0u8; 12]); // vendor/temporal/spatial quality
    jpeg.extend_from_slice(&(width as u16).to_be_bytes());
    jpeg.extend_from_slice(&(height as u16).to_be_bytes());
    jpeg.extend_from_slice(&0x00480000u32.to_be_bytes()); // 72 dpi
    jpeg.extend_from_slice(&0x00480000u32.to_be_bytes());
    jpeg.extend_from_slice(&0u32.to_be_bytes());
    jpeg.extend_from_slice(&1u16.to_be_bytes()); // frame count
    jpeg.push(0); // compressor name length
    jpeg.extend_from_slice(&[0u8; 31]);
    jpeg.extend_from_slice(&0x0018u16.to_be_bytes()); // depth 24
    jpeg.extend_from_slice(&0xffffu16.to_be_bytes());
    let jpeg = bx(b"jpeg", &jpeg);
    let stsd = full(b"stsd", 0, 0, &[&1u32.to_be_bytes()[..], &jpeg[..]].concat());

    let mut stts = Vec::new();
    stts.extend_from_slice(&1u32.to_be_bytes());
    stts.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    stts.extend_from_slice(&delta.to_be_bytes());
    let stts = full(b"stts", 0, 0, &stts);
    let stss = {
        let mut p = Vec::new();
        p.extend_from_slice(&(frames.len() as u32).to_be_bytes());
        for i in 1..=frames.len() as u32 { p.extend_from_slice(&i.to_be_bytes()); }
        full(b"stss", 0, 0, &p)
    };
    let mut stsc = Vec::new();
    stsc.extend_from_slice(&1u32.to_be_bytes());
    stsc.extend_from_slice(&1u32.to_be_bytes());
    stsc.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    stsc.extend_from_slice(&1u32.to_be_bytes());
    let stsc = full(b"stsc", 0, 0, &stsc);
    let mut stsz = Vec::new();
    stsz.extend_from_slice(&0u32.to_be_bytes());
    stsz.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    for f in frames { stsz.extend_from_slice(&(f.len() as u32).to_be_bytes()); }
    let stsz = full(b"stsz", 0, 0, &stsz);
    let mut stco = Vec::new();
    stco.extend_from_slice(&1u32.to_be_bytes());
    stco.extend_from_slice(&(chunk_offset as u32).to_be_bytes());
    let stco = full(b"stco", 0, 0, &stco);

    let stbl = bx(b"stbl", &[stsd, stts, stss, stsc, stsz, stco].concat());
    let minf = bx(b"minf", &[vmhd, dinf, stbl].concat());
    let mdia = bx(b"mdia", &[mdhd, hdlr, minf].concat());
    let trak = bx(b"trak", &[tkhd, mdia].concat());
    let moov = bx(b"moov", &[mvhd, trak].concat());
    [ftyp, mdat, moov].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mp4_boxes_and_jpeg_roundtrip() {
        let rgba = vec![255u8; 16 * 16 * 4];
        let jpg = encode_jpeg(&rgba, 16, 16).unwrap();
        assert_eq!(&jpg[..2], &[0xff, 0xd8]);
        let mp4 = mux_mjpeg_mp4(&[jpg.clone(), jpg], 16, 16, 30, 1);
        assert_eq!(&mp4[4..8], b"ftyp");
        assert!(mp4.windows(4).any(|w| w == b"moov"));
        assert!(mp4.windows(4).any(|w| w == b"jpeg"));
        assert!(mp4.windows(4).any(|w| w == b"mdat"));
    }
}
