//! 逐格輸出的時序與 `frames.json`（M3，規劃 6.2、6.3）。
//!
//! 影格涵蓋半開區間 `[0, L)`，`L` 是播放長度（一次＝段長，循環＝段長×次數，
//! 往返＝段長×2×次數）：第 `i` 格在 `i / fps` 秒，共 `ceil(L·fps)` 格，檔名從
//! `frame_0001.png` 起算。PNG 不多輸出結束那一格（GLB 才保留精確終點）。
//! 時間由格號乘分數幀率直接算，不累加。

use super::timing::{clip_duration, clip_time, export_length};
use super::{AnimClip, LoopMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 每秒影格數，以分數表示（例：30000/1001）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fps {
    #[serde(rename = "numerator")]
    pub num: u32,
    #[serde(rename = "denominator")]
    pub den: u32,
}

/// 幀率上限。
pub const MAX_FPS: f64 = 240.0;

impl Fps {
    pub fn new(num: u32, den: u32) -> Option<Self> {
        (num > 0 && den > 0 && num as f64 / den as f64 <= MAX_FPS).then_some(Self { num, den })
    }

    /// 解析 "30"、"29.97"、"30000/1001"（上限 240 fps）。
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some((a, b)) = s.split_once('/') {
            return Self::new(a.trim().parse().ok()?, b.trim().parse().ok()?);
        }
        if let Ok(n) = s.parse::<u32>() {
            return Self::new(n, 1);
        }
        let v: f64 = s.parse().ok()?;
        if !(v.is_finite() && v > 0.0 && v <= MAX_FPS) {
            return None;
        }
        Self::new((v * 1000.0).round() as u32, 1000)
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// 顯示用文字：整數幀率顯示整數，其餘顯示分數。
    pub fn label(self) -> String {
        if self.num % self.den == 0 {
            (self.num / self.den).to_string()
        } else {
            format!("{}/{}", self.num, self.den)
        }
    }

    /// 第 `i` 格的時間（秒），由格號直接算。
    pub fn time(self, i: u64) -> f64 {
        i as f64 * self.den as f64 / self.num as f64
    }

    /// 長度 `len` 秒的影格數（半開區間），至少 1。
    pub fn count(self, len: f64) -> u64 {
        if !(len.is_finite() && len > 0.0) {
            return 1;
        }
        let n = (len * self.num as f64 / self.den as f64 - 1e-9).ceil();
        n.max(1.0) as u64
    }
}

/// 檔名的數字位數：至少四位，超過 9999 格時加寬。
fn digits(total: u64) -> usize {
    total.to_string().len().max(4)
}

/// 影格檔名，從 1 起算；`i` 從 0 起算。
pub fn frame_name(i: u64, total: u64) -> String {
    format!("frame_{:0width$}.png", i + 1, width = digits(total))
}

/// `frames.json` 記錄的編號規則（printf 形式，ffmpeg 可直接讀）。
pub fn file_pattern(total: u64) -> String {
    format!("frame_%0{}d.png", digits(total))
}

/// 一段動畫的逐格排程。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramePlan {
    pub fps: Fps,
    /// 段落原長（秒）。
    pub duration: f64,
    /// 播放長度（秒），含往返與重複次數。
    pub playback: f64,
    pub frame_count: u64,
    pub loop_mode: LoopMode,
    pub repeats: u32,
}

impl FramePlan {
    pub fn new(clip: &AnimClip, fps: Fps) -> Self {
        let duration = clip_duration(clip);
        let repeats = clip.play.export_repeats.max(1);
        let loop_mode = clip.play.loop_mode;
        let playback = export_length(loop_mode, duration, repeats);
        Self {
            fps,
            duration,
            playback,
            frame_count: fps.count(playback),
            loop_mode,
            repeats,
        }
    }

    /// 第 `i` 格在影片中的時間。
    pub fn out_time(&self, i: u64) -> f64 {
        self.fps.time(i)
    }

    /// 第 `i` 格對應的段落時間（循環、往返已換算）。
    pub fn clip_time(&self, i: u64) -> f64 {
        clip_time(self.loop_mode, self.duration, self.out_time(i))
    }

    /// 實際片長：格數 ÷ 幀率（例：1.25 秒、30 fps → 38 格 → 38/30 秒）。
    pub fn output_duration(&self) -> f64 {
        self.fps.time(self.frame_count)
    }
}

/// 工作狀態。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramesStatus {
    Running,
    Paused,
    Cancelled,
    Done,
}

/// `frames.json`（規劃 6.3）。範圍兩端都是已完成的檔案編號（從 1 起算）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FramesManifest {
    pub schema_version: u32,
    pub generator: String,
    pub clip_id: String,
    pub clip_name: String,
    pub fps: Fps,
    pub frame_count: u64,
    /// 段落原長。
    pub duration_seconds: f64,
    /// 播放長度（循環、往返乘上次數）。
    pub playback_seconds: f64,
    /// 實際片長（格數 ÷ 幀率）。
    pub output_duration_seconds: f64,
    pub loop_mode: LoopMode,
    pub repeats: u32,
    pub width: u32,
    pub height: u32,
    pub first_file_number: u64,
    pub file_pattern: String,
    /// `viewport`（桌面與網頁的視口）或 `cli_raster`（指令列的軟體算繪）。
    pub renderer: String,
    /// 場景、段落、相機、算繪與輸出設定的內容摘要；不同就是另一份工作。
    pub job_id: String,
    pub status: FramesStatus,
    pub completed_file_ranges: Vec<[u64; 2]>,
    /// 每個已完成檔案的校驗值（`crc32:xxxxxxxx`）。
    #[serde(default)]
    pub checksums: BTreeMap<String, String>,
}

impl FramesManifest {
    pub fn new(
        clip: &AnimClip,
        plan: &FramePlan,
        size: (u32, u32),
        renderer: &str,
        job_id: String,
        generator: &str,
    ) -> Self {
        Self {
            schema_version: 1,
            generator: generator.to_owned(),
            clip_id: clip.id.clone(),
            clip_name: clip.name.clone(),
            fps: plan.fps,
            frame_count: plan.frame_count,
            duration_seconds: plan.duration,
            playback_seconds: plan.playback,
            output_duration_seconds: plan.output_duration(),
            loop_mode: plan.loop_mode,
            repeats: plan.repeats,
            width: size.0,
            height: size.1,
            first_file_number: 1,
            file_pattern: file_pattern(plan.frame_count),
            renderer: renderer.to_owned(),
            job_id,
            status: FramesStatus::Running,
            completed_file_ranges: Vec::new(),
            checksums: BTreeMap::new(),
        }
    }

    pub fn file_name(&self, i: u64) -> String {
        frame_name(i, self.frame_count)
    }

    /// 第 `i` 格（從 0 起算）是否已登記完成。
    pub fn is_done(&self, i: u64) -> bool {
        let n = i + 1;
        self.completed_file_ranges
            .iter()
            .any(|r| r[0] <= n && n <= r[1])
    }

    /// 登記第 `i` 格完成（合併相鄰範圍）。
    pub fn mark_done(&mut self, i: u64, checksum: String) {
        self.checksums.insert(self.file_name(i), checksum);
        if self.is_done(i) {
            return;
        }
        let n = i + 1;
        self.completed_file_ranges.push([n, n]);
        self.completed_file_ranges.sort_unstable();
        let mut merged: Vec<[u64; 2]> = Vec::new();
        for r in self.completed_file_ranges.drain(..) {
            match merged.last_mut() {
                Some(last) if r[0] <= last[1] + 1 => last[1] = last[1].max(r[1]),
                _ => merged.push(r),
            }
        }
        self.completed_file_ranges = merged;
    }

    /// 取消登記（檔案遺失或損壞時）。
    pub fn unmark(&mut self, i: u64) {
        let n = i + 1;
        self.checksums.remove(&self.file_name(i));
        let mut out = Vec::new();
        for r in self.completed_file_ranges.drain(..) {
            if r[0] <= n && n <= r[1] {
                if r[0] < n {
                    out.push([r[0], n - 1]);
                }
                if n < r[1] {
                    out.push([n + 1, r[1]]);
                }
            } else {
                out.push(r);
            }
        }
        self.completed_file_ranges = out;
    }

    pub fn done_count(&self) -> u64 {
        self.completed_file_ranges
            .iter()
            .map(|r| r[1] + 1 - r[0])
            .sum()
    }

    /// 從 `from` 起下一個未完成的格號（從 0 起算）。
    pub fn next_missing(&self, from: u64) -> Option<u64> {
        (from..self.frame_count).find(|&i| !self.is_done(i))
    }

    /// 設定是否相同（除了進度、狀態與產生器以外的欄位）。
    pub fn same_job(&self, other: &Self) -> bool {
        self.job_id == other.job_id
            && self.clip_id == other.clip_id
            && self.fps == other.fps
            && self.frame_count == other.frame_count
            && self.width == other.width
            && self.height == other.height
            && self.renderer == other.renderer
            && self.file_pattern == other.file_pattern
    }
}

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// CRC-32（IEEE，與 ZIP、PNG 相同）。
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// 寫進 `frames.json` 的單格校驗值。
pub fn checksum(bytes: &[u8]) -> String {
    format!("crc32:{:08x}", crc32(bytes))
}

/// 工作識別：各部分內容（含長度）的 64 位元 FNV-1a 摘要，16 位十六進位。
pub fn job_digest(parts: &[&[u8]]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for part in parts {
        for &b in (part.len() as u64).to_le_bytes().iter() {
            eat(b);
        }
        for &b in part.iter() {
            eat(b);
        }
    }
    format!("{h:016x}")
}

/// 只儲存不壓縮的 ZIP：網頁版把影格分批打包下載用（PNG 本身已壓縮）。
#[derive(Default)]
pub struct StoreZip {
    data: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl StoreZip {
    /// 加入一個檔案。總大小由呼叫端控制在 4 GiB 以下。
    pub fn add(&mut self, name: &str, bytes: &[u8]) {
        let crc = crc32(bytes);
        let offset = self.data.len() as u32;
        let size = bytes.len() as u32;
        let name_b = name.as_bytes();
        // 共同欄位：版本、旗標（UTF-8 檔名）、不壓縮、時間、日期 1980-01-01、CRC、大小
        let mut common = Vec::with_capacity(26);
        common.extend_from_slice(&0x0800u16.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        common.extend_from_slice(&0x21u16.to_le_bytes());
        common.extend_from_slice(&crc.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes()); // extra
        // local header
        self.data.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.data.extend_from_slice(&20u16.to_le_bytes());
        self.data.extend_from_slice(&common);
        self.data.extend_from_slice(name_b);
        self.data.extend_from_slice(bytes);
        // central directory
        self.central
            .extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes());
        self.central.extend_from_slice(&common);
        self.central.extend_from_slice(&0u16.to_le_bytes()); // comment
        self.central.extend_from_slice(&0u16.to_le_bytes()); // disk
        self.central.extend_from_slice(&0u16.to_le_bytes()); // internal
        self.central.extend_from_slice(&0u32.to_le_bytes()); // external
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name_b);
        self.count += 1;
    }

    /// 目前資料大小，分批時判斷用。
    pub fn len(&self) -> usize {
        self.data.len() + self.central.len()
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn file_count(&self) -> u16 {
        self.count
    }

    pub fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.data.len() as u32;
        let cd_size = self.central.len() as u32;
        self.data.extend_from_slice(&self.central);
        self.data.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(&self.count.to_le_bytes());
        self.data.extend_from_slice(&self.count.to_le_bytes());
        self.data.extend_from_slice(&cd_size.to_le_bytes());
        self.data.extend_from_slice(&cd_offset.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{
        ActionKind, AnimAction, AnimTarget, Easing, PlaySettings, RefFrame, StartRule,
    };

    fn clip(dur: f64, loop_mode: LoopMode, repeats: u32) -> AnimClip {
        AnimClip {
            id: "c".into(),
            name: "Clip".into(),
            actions: vec![AnimAction {
                id: "a".into(),
                name: String::new(),
                targets: vec![AnimTarget::node("x")],
                frame: RefFrame::default(),
                kind: ActionKind::Move {
                    delta: [1.0, 0.0, 0.0].into(),
                },
                duration: dur,
                start: StartRule::default(),
                delay: 0.0,
                easing: Easing::default(),
                disabled: false,
                reversed: false,
                stop: None,
            }],
            start_poses: Vec::new(),
            play: PlaySettings {
                loop_mode,
                export_repeats: repeats,
                stop_at: None,
            },
        }
    }

    #[test]
    fn 半開區間格數與時間() {
        let f = Fps::new(30, 1).unwrap();
        assert_eq!(f.count(2.0), 60);
        assert_eq!(f.count(2.01), 61);
        assert_eq!(f.count(0.0), 1);
        let ntsc = Fps::parse("30000/1001").unwrap();
        assert_eq!(ntsc.count(1001.0 / 30000.0 * 90.0), 90);
        assert_eq!(ntsc.label(), "30000/1001");
        assert_eq!(f.label(), "30");
        assert_eq!(
            Fps::parse("29.97").unwrap(),
            Fps {
                num: 29970,
                den: 1000
            }
        );
        assert!(Fps::parse("0").is_none());
        assert!(Fps::parse("500").is_none());
        // 大格號不累加誤差
        assert_eq!(f.time(108_000), 3600.0);
    }

    #[test]
    fn 規劃例子_5秒與1點25秒() {
        let p = FramePlan::new(&clip(5.0, LoopMode::Once, 1), Fps::new(30, 1).unwrap());
        assert_eq!(p.frame_count, 150);
        assert_eq!(p.clip_time(0), 0.0);
        assert!((p.clip_time(149) - 149.0 / 30.0).abs() < 1e-12);
        assert_eq!(p.output_duration(), 5.0);
        let p = FramePlan::new(&clip(1.25, LoopMode::Once, 1), Fps::new(30, 1).unwrap());
        assert_eq!(p.frame_count, 38);
        assert!((p.output_duration() - 38.0 / 30.0).abs() < 1e-12);
        assert_eq!(p.duration, 1.25);
        // 中途暫停的例子：下一個檔案是 frame_0061.png，索引 60，時間 2 秒
        assert_eq!(frame_name(60, 150), "frame_0061.png");
        assert_eq!(p.fps.time(60), 2.0);
    }

    #[test]
    fn 往返取樣到轉折點() {
        let p = FramePlan::new(&clip(1.0, LoopMode::PingPong, 1), Fps::new(10, 1).unwrap());
        assert_eq!(p.playback, 2.0);
        assert_eq!(p.frame_count, 20);
        assert!((p.clip_time(10) - 1.0).abs() < 1e-12, "第 11 格是轉折點");
        assert!((p.clip_time(15) - 0.5).abs() < 1e-12);
        let p = FramePlan::new(&clip(1.0, LoopMode::Loop, 3), Fps::new(10, 1).unwrap());
        assert_eq!(p.frame_count, 30);
        assert!((p.clip_time(12) - 0.2).abs() < 1e-9);
    }

    #[test]
    fn 完成範圍合併與取消() {
        let c = clip(5.0, LoopMode::Once, 1);
        let p = FramePlan::new(&c, Fps::new(30, 1).unwrap());
        let mut m = FramesManifest::new(&c, &p, (1280, 720), "viewport", "demo".into(), "test");
        for i in 0..60 {
            m.mark_done(i, checksum(&[i as u8]));
        }
        assert_eq!(m.completed_file_ranges, vec![[1, 60]]);
        assert_eq!(m.next_missing(0), Some(60));
        m.mark_done(61, "x".into());
        assert_eq!(m.completed_file_ranges, vec![[1, 60], [62, 62]]);
        m.mark_done(60, "x".into());
        assert_eq!(m.completed_file_ranges, vec![[1, 62]]);
        m.unmark(29);
        assert_eq!(m.completed_file_ranges, vec![[1, 29], [31, 62]]);
        assert_eq!(m.done_count(), 61);
        assert_eq!(m.next_missing(0), Some(29));
        assert!(!m.checksums.contains_key("frame_0030.png"));
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(json["fps"]["numerator"], 30);
        assert_eq!(json["fps"]["denominator"], 1);
        assert_eq!(json["file_pattern"], "frame_%04d.png");
        assert_eq!(json["status"], "running");
        assert_eq!(json["loop_mode"], "once");
        let back: FramesManifest = serde_json::from_value(json).unwrap();
        assert_eq!(back, m);
        assert!(back.same_job(&m));
    }

    #[test]
    fn 檔名補零與加寬() {
        assert_eq!(frame_name(0, 60), "frame_0001.png");
        assert_eq!(frame_name(12344, 20000), "frame_12345.png");
        assert_eq!(file_pattern(150), "frame_%04d.png");
        assert_eq!(file_pattern(20000), "frame_%05d.png");
    }

    #[test]
    fn crc32_與_zip_結構() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let mut z = StoreZip::default();
        z.add("frame_0001.png", b"abc");
        z.add("frames.json", b"{}");
        assert_eq!(z.file_count(), 2);
        let bytes = z.finish();
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let eocd = bytes.len() - 22;
        assert_eq!(&bytes[eocd..eocd + 4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]), 2);
    }

    #[test]
    fn 工作識別隨內容改變() {
        let a = job_digest(&[b"scene", b"cam"]);
        assert_eq!(a, job_digest(&[b"scene", b"cam"]));
        assert_ne!(a, job_digest(&[b"scenec", b"am"]));
        assert_eq!(a.len(), 16);
    }
}
