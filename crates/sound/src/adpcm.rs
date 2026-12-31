//! IMA ADPCM：一點存成 4 位元，從安靜開始，前一點在低位。
//! `tools/glb-viewer/src/adpcm.js` 是同一套算法，`crates/voice/tests/expected.json` 確認結果相同。

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143,
    157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552,
    1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487,
    12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const TURN: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

#[derive(Default)]
struct State {
    now: i32,
    index: i32,
}

impl State {
    /// 照 4 位元的代碼走一點。
    fn step(&mut self, code: u8) -> i32 {
        let step = STEPS[self.index as usize];
        let bits = i32::from(code);
        let mut change = step >> 3;
        for (bit, shift) in [(4, 0), (2, 1), (1, 2)] {
            if bits & bit != 0 {
                change += step >> shift;
            }
        }
        let next = if bits & 8 != 0 { self.now - change } else { self.now + change };
        self.now = next.clamp(-32768, 32767);
        self.index = (self.index + TURN[(bits & 7) as usize]).clamp(0, 88);
        self.now
    }

    fn code(&mut self, want: i32) -> u8 {
        let step = STEPS[self.index as usize];
        let (sign, mut left) = if want < self.now { (8, self.now - want) } else { (0, want - self.now) };
        let mut code = sign;
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if left >= part {
                code |= bit;
                left -= part;
            }
        }
        self.step(code);
        code
    }
}

/// 波形（-1 到 1）壓起來；點數是奇數時補一點。
pub fn pack(samples: &[f32]) -> Vec<u8> {
    let mut state = State::default();
    let mut one = |v: f32| state.code((v.clamp(-1.0, 1.0) * 32767.0).round() as i32);
    samples.chunks(2).map(|c| one(c[0]) | one(c.get(1).copied().unwrap_or(c[0])) << 4).collect()
}

pub fn unpack(bytes: &[u8]) -> Vec<f32> {
    let mut state = State::default();
    bytes.iter().flat_map(|b| [b & 15, b >> 4]).map(|code| state.step(code) as f32 / 32768.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_survives_packing() {
        let tone: Vec<f32> = (0..4001).map(|i| (i as f32 * 0.12).sin() * 0.6).collect();
        let packed = pack(&tone);
        assert_eq!(packed.len(), 2001);
        let back = unpack(&packed);
        let off = tone.iter().zip(&back).skip(50).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 0.05, "差 {off}");
        assert!(unpack(&pack(&[0.0; 40])).iter().all(|v| v.abs() < 0.001), "安靜還是安靜");
    }
}
