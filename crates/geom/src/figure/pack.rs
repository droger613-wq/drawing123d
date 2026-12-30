//! 動作軌道與頂點比重的壓縮：小端序排好、deflate，再轉 base64。

use super::{Channel, Track, VertexBones};
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use std::collections::HashMap;

/// 解開後最大多少（bytes），擋掉壞檔。
const LIMIT: usize = 256 << 20;

fn squeeze(raw: &[u8]) -> String {
    crate::b64::encode(&compress_to_vec(raw, 8))
}

fn open(text: &str) -> Result<Vec<u8>, String> {
    decompress_to_vec_with_limit(&crate::b64::decode(text)?, LIMIT).map_err(|_| bad())
}

fn bad() -> String {
    "人物的動作資料不正確".into()
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or_else(bad)?;
        self.0 = rest;
        Ok(*head)
    }

    fn count(&mut self) -> Result<usize, String> {
        self.take().map(|b| u32::from_le_bytes(b) as usize)
    }

    fn floats(&mut self, n: usize) -> Result<Vec<f32>, String> {
        if n > self.0.len() / 4 {
            return Err(bad());
        }
        (0..n).map(|_| self.take().map(f32::from_le_bytes)).collect()
    }
}

/// 時間點常常整段動作都一樣，只存一份。
pub(super) fn pack_tracks(tracks: &[Track]) -> String {
    let mut lists: Vec<&[f32]> = Vec::new();
    let mut known: HashMap<Vec<u32>, u32> = HashMap::new();
    let mut body = (tracks.len() as u32).to_le_bytes().to_vec();
    for t in tracks {
        let key = t.times.iter().map(|v| v.to_bits()).collect();
        let list = *known.entry(key).or_insert_with(|| {
            lists.push(&t.times);
            lists.len() as u32 - 1
        });
        body.extend(t.bone.to_le_bytes());
        body.extend([t.channel as u8, u8::from(t.step)]);
        body.extend(list.to_le_bytes());
        body.extend(t.values.iter().flat_map(|v| v.to_le_bytes()));
    }
    let mut raw = (lists.len() as u32).to_le_bytes().to_vec();
    for l in lists {
        raw.extend((l.len() as u32).to_le_bytes());
        raw.extend(l.iter().flat_map(|v| v.to_le_bytes()));
    }
    raw.extend(body);
    squeeze(&raw)
}

pub(super) fn unpack_tracks(text: &str) -> Result<Vec<Track>, String> {
    let raw = open(text)?;
    let mut r = Reader(&raw);
    let mut lists = Vec::new();
    for _ in 0..r.count()? {
        let n = r.count()?;
        lists.push(r.floats(n)?);
    }
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        let bone = u16::from_le_bytes(r.take()?);
        let [channel, step] = r.take()?;
        let channel = match channel {
            0 => Channel::Move,
            1 => Channel::Turn,
            2 => Channel::Scale,
            _ => return Err(bad()),
        };
        let times = lists.get(r.count()?).ok_or_else(bad)?.clone();
        let values = r.floats(times.len() * channel.width())?;
        out.push(Track { bone, channel, step: step != 0, times, values });
    }
    Ok(out)
}

pub(super) fn pack_weights(vertices: &[VertexBones]) -> String {
    // 同一種數字排在一起，壓得比較小
    let bones = vertices.iter().flatten().flat_map(|(b, _)| b.to_le_bytes());
    let weights = vertices.iter().flatten().flat_map(|(_, w)| ((w.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes());
    squeeze(&bones.chain(weights).collect::<Vec<u8>>())
}

pub(super) fn unpack_weights(text: &str) -> Result<Vec<VertexBones>, String> {
    let raw = open(text)?;
    if raw.len() % 16 != 0 {
        return Err(bad());
    }
    let at = |i: usize| u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
    let half = raw.len() / 4;
    let vertex = |v: usize| -> VertexBones {
        let all: VertexBones = std::array::from_fn(|k| (at(v * 4 + k), f32::from(at(half + v * 4 + k))));
        let sum: f32 = all.iter().map(|(_, w)| w).sum();
        all.map(|(b, w)| (b, if sum > 0.0 { w / sum } else { 0.0 }))
    };
    Ok((0..raw.len() / 16).map(vertex).collect())
}
