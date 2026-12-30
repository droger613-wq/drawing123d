//! 裝進 MP4：檔頭放在最前面，瀏覽器邊下載邊播；畫面與聲音每秒交錯。

use crate::Shot;
use crate::aac::{LATE, PACKET, Sound};
use crate::h264::Head;

/// 整個檔案的時間單位（一秒幾格）。
const TICKS: u32 = 1000;
/// 畫面不轉不縮。
const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let len = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(len);
    out.extend((len as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|p| out.extend(*p));
    out
}

/// 一串 32 位元整數。
fn words(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// 一軌要寫進檔頭的內容。
struct Track {
    id: u32,
    /// 一秒幾格，以及每一筆幾格。
    scale: u32,
    step: u32,
    sizes: Vec<u32>,
    /// 每一塊有幾筆、在檔案的哪裡。
    chunks: Vec<(u32, u32)>,
    /// 解說這一軌的格式。
    entry: Vec<u8>,
    /// 播放幾秒，開頭跳過幾格。
    ticks: u32,
    skip: u32,
    /// 可以跳過去的位置；聲音每一筆都可以，不用寫。
    keys: Option<Vec<u32>>,
    size: [u32; 2],
}

impl Track {
    fn sound(&self) -> bool {
        self.keys.is_none()
    }

    fn table(&self) -> Vec<u8> {
        let count = self.sizes.len() as u32;
        let stsd = boxed(b"stsd", &[&words(&[0, 1]), &self.entry]);
        let stts = boxed(b"stts", &[&words(&[0, 1, count, self.step])]);
        let rows: Vec<u32> = self.chunks.iter().zip(1..).flat_map(|((n, _), i)| [i, *n, 1]).collect();
        let stsc = boxed(b"stsc", &[&words(&[0, self.chunks.len() as u32]), &words(&rows)]);
        let stsz = boxed(b"stsz", &[&words(&[0, 0, count]), &words(&self.sizes)]);
        let places: Vec<u32> = self.chunks.iter().map(|c| c.1).collect();
        let stco = boxed(b"stco", &[&words(&[0, places.len() as u32]), &words(&places)]);
        let keys = self.keys.as_ref().map(|k| boxed(b"stss", &[&words(&[0, k.len() as u32]), &words(k)])).unwrap_or_default();
        boxed(b"stbl", &[&stsd, &stts, &keys, &stsc, &stsz, &stco])
    }

    fn trak(&self) -> Vec<u8> {
        let loud = if self.sound() { 0x0100_0000 } else { 0 };
        let [w, h] = self.size.map(|v| v << 16);
        let tkhd = [&[3, 0, 0, self.id, 0, self.ticks, 0, 0, 0, loud][..], &MATRIX, &[w, h]].concat();
        let edit = boxed(b"elst", &[&words(&[0, 1, self.ticks, self.skip, 0x10000])]);
        let length = self.step * self.sizes.len() as u32;
        // 語言：沒有指定
        let mdhd = boxed(b"mdhd", &[&words(&[0, 0, 0, self.scale, length, 0x55c4_0000])]);
        let (kind, name): (&[u8; 4], &[u8]) = if self.sound() { (b"soun", b"SoundHandler\0") } else { (b"vide", b"VideoHandler\0") };
        let hdlr = boxed(b"hdlr", &[&words(&[0, 0]), kind, &words(&[0, 0, 0]), name]);
        let head = if self.sound() { boxed(b"smhd", &[&words(&[0, 0])]) } else { boxed(b"vmhd", &[&words(&[1, 0, 0])]) };
        // 內容就在這個檔案裡
        let dref = boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])]);
        let minf = boxed(b"minf", &[&head, &boxed(b"dinf", &[&dref]), &self.table()]);
        let mdia = boxed(b"mdia", &[&mdhd, &hdlr, &minf]);
        boxed(b"trak", &[&boxed(b"tkhd", &[&words(&tkhd)]), &boxed(b"edts", &[&edit]), &mdia])
    }
}

fn moov(tracks: &[Track]) -> Vec<u8> {
    let ticks = tracks.iter().map(|t| t.ticks).max().unwrap_or(0);
    let mvhd = [&[0, 0, 0, TICKS, ticks, 0x10000, 0x0100_0000, 0, 0][..], &MATRIX, &[0; 6], &[tracks.len() as u32 + 1]].concat();
    let traks: Vec<u8> = tracks.iter().flat_map(Track::trak).collect();
    boxed(b"moov", &[&boxed(b"mvhd", &[&words(&mvhd)]), &traks])
}

fn picture_entry(head: &Head) -> Vec<u8> {
    let [w, h] = head.size;
    let (sps, pps) = (&head.sps, &head.pps);
    let config = [
        &[1, sps[1], sps[2], sps[3], 0xff, 0xe1][..],
        &(sps.len() as u16).to_be_bytes(),
        sps,
        &[1],
        &(pps.len() as u16).to_be_bytes(),
        pps,
    ];
    // BT.709
    let color = boxed(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]);
    let front = words(&[0, 1, 0, 0, 0, 0, (w << 16) | h, 0x48_0000, 0x48_0000, 0]);
    let back = words(&[0x0018_ffff]);
    boxed(b"avc1", &[&front, &1u16.to_be_bytes(), &[0; 32], &back, &boxed(b"avcC", &config), &color])
}

fn sound_entry(sound: &Sound) -> Vec<u8> {
    let tag = |kind: u8, parts: &[&[u8]]| {
        let body = parts.concat();
        [&[kind, body.len() as u8][..], &body].concat()
    };
    let bytes: usize = sound.packets.iter().map(Vec::len).sum();
    let rate = (bytes as f64 * 8.0 / (sound.samples.max(1) as f64 / f64::from(sound.rate))) as u32;
    let setup = tag(5, &[&sound.setup]);
    let decoder = tag(4, &[&[0x40, 0x15, 0, 0x18, 0], &words(&[rate, rate]), &setup]);
    let esds = boxed(b"esds", &[&words(&[0]), &tag(3, &[&[0, 0, 0], &decoder, &tag(6, &[&[2]])])]);
    let front = words(&[0, 1, 0, 0, 0x0001_0010, 0, sound.rate << 16]);
    boxed(b"mp4a", &[&front, &esds])
}

/// 每一秒一塊畫面、一塊聲音；回傳每一塊有幾筆，照檔案的順序。
fn chunks(shots: usize, fps: u32, sound: Option<&Sound>) -> Vec<[usize; 2]> {
    let (packets, per) = sound.map_or((0, 1.0), |s| (s.packets.len(), f64::from(s.rate) / f64::from(PACKET)));
    let mut out = Vec::new();
    let (mut seen, mut heard) = (0, 0);
    while seen < shots || heard < packets {
        let next = (seen + fps as usize).min(shots);
        let until = if next == shots { packets } else { ((out.len() + 1) as f64 * per) as usize };
        out.push([next - seen, until.saturating_sub(heard)]);
        (seen, heard) = (next, until.max(heard));
    }
    out
}

pub(crate) fn file(head: &Head, shots: &[Shot], fps: u32, sound: Option<&Sound>) -> Vec<u8> {
    let video_ticks = (shots.len() as u64 * u64::from(TICKS) / u64::from(fps)) as u32;
    let mut tracks = vec![Track {
        id: 1,
        scale: fps * TICKS,
        step: TICKS,
        sizes: shots.iter().map(|s| s.data.len() as u32).collect(),
        chunks: Vec::new(),
        entry: picture_entry(head),
        ticks: video_ticks,
        skip: 0,
        keys: Some(shots.iter().zip(1..).filter(|(s, _)| s.key).map(|(_, i)| i).collect()),
        size: head.size,
    }];
    tracks.extend(sound.map(|s| Track {
        id: 2,
        scale: s.rate,
        step: PACKET,
        sizes: s.packets.iter().map(|p| p.len() as u32).collect(),
        chunks: Vec::new(),
        entry: sound_entry(s),
        ticks: (s.samples * u64::from(TICKS) / u64::from(s.rate)) as u32,
        skip: LATE,
        keys: None,
        size: [0, 0],
    }));
    let brand = boxed(b"ftyp", &[b"isom", &words(&[512]), b"isomiso2avc1mp41"]);
    let mut body = Vec::new();
    let (mut seen, mut heard) = (0, 0);
    for [pictures, packets] in chunks(shots.len(), fps, sound) {
        if pictures > 0 {
            tracks[0].chunks.push((pictures as u32, body.len() as u32));
            shots[seen..seen + pictures].iter().for_each(|s| body.extend(&s.data));
        }
        if let Some(s) = sound.filter(|_| packets > 0) {
            tracks[1].chunks.push((packets as u32, body.len() as u32));
            s.packets[heard..heard + packets].iter().for_each(|p| body.extend(p));
        }
        (seen, heard) = (seen + pictures, heard + packets);
    }
    // 檔頭的長度和位置的數值無關，先算長度再填真正的位置
    let start = (brand.len() + moov(&tracks).len() + 8) as u32;
    tracks.iter_mut().flat_map(|t| &mut t.chunks).for_each(|c| c.1 += start);
    [brand, moov(&tracks), boxed(b"mdat", &[&body])].concat()
}
