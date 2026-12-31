//! 人物自己的每一段動作，給匯出的遊戲專案隨時播放。

use super::{Channel, Motion, Rig, Script, Track};
use crate::glb::{GlbAnimation, GlbChannel, GlbPath, GlbSceneNode};
use glam::DQuat;
use serde_json::{Value, json};

/// 停在上一個時間點的軌道，換過去前多寫的那一格離多近（秒）。
const JUMP: f64 = 1e-4;

impl Script {
    /// 要加進模型檔的動畫，以及人物清單 `[{id, name, motions: [{id, name}]}]`；動畫照清單的順序。
    pub fn motions(&self, nodes: &[GlbSceneNode]) -> (Vec<GlbAnimation>, Value) {
        let mut animations = Vec::new();
        let mut list = Vec::new();
        for member in &self.cast {
            let mut motions = Vec::new();
            for motion in &member.rig.motions {
                let channels = channels(&member.rig, motion, member.bones);
                if channels.is_empty() {
                    continue;
                }
                let name = format!("{}/{}", member.id, motion.id);
                animations.push(GlbAnimation { name, channels, extras: Value::Null, compact: true });
                motions.push(json!({ "id": motion.id, "name": motion.name }));
            }
            list.push(json!({ "id": member.id, "name": nodes[member.node].name, "motions": motions }));
        }
        (animations, list.into())
    }
}

/// `first` 是第一根骨頭的節點；第一條軌道一定寫到動作結束，重複播放時才不會提早接回去。
fn channels(rig: &Rig, motion: &Motion, first: usize) -> Vec<GlbChannel> {
    let tracks = motion.tracks().unwrap_or_default();
    let tracks = tracks.iter().filter(|t| t.valid(rig.bones.len()));
    let mut out: Vec<GlbChannel> = tracks.map(|t| channel(t, first)).collect();
    if let Some(c) = out.first_mut()
        && c.times.last().is_some_and(|t| *t < motion.secs - JUMP)
    {
        let width = c.values.len() / c.times.len();
        c.values.extend_from_within(c.values.len() - width..);
        c.times.push(motion.secs);
    }
    out
}

fn channel(track: &Track, first: usize) -> GlbChannel {
    let width = track.channel.width();
    let (mut times, mut values): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    for (t, key) in track.times.iter().zip(track.values.chunks_exact(width)) {
        let t = f64::from(*t);
        if track.step && times.last().is_some_and(|last| last + JUMP < t - JUMP) {
            times.push(t - JUMP);
            values.extend_from_within(values.len() - width..);
        }
        times.push(t);
        let mut key: Vec<f64> = key.iter().map(|v| f64::from(*v)).collect();
        if let Ok(turn) = <[f64; 4]>::try_from(key.as_slice()) {
            key = DQuat::from_array(turn).normalize().to_array().to_vec();
        }
        values.extend(key);
    }
    let path = match track.channel {
        Channel::Move => GlbPath::Translation,
        Channel::Turn => GlbPath::Rotation,
        Channel::Scale => GlbPath::Scale,
    };
    GlbChannel { node: first + usize::from(track.bone), path, times, values }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::{Bone, Member};
    use std::sync::Arc;

    #[test]
    fn every_motion_becomes_an_animation() {
        let bone = |parent| Bone { parent, ..Default::default() };
        let track = |channel: Channel, step, times: &[f32]| {
            let values = (0..times.len() * channel.width()).map(|i| i as f32 + 1.0).collect();
            Track { bone: 1, channel, step, times: times.to_vec(), values }
        };
        let motion = |id: &str, tracks: &[Track]| Motion::new(id.into(), format!("動作{id}"), 2.0, tracks);
        let rig = Rig {
            bones: vec![bone(None), bone(Some(0))],
            motions: vec![
                motion("a", &[track(Channel::Turn, false, &[0.0, 1.0]), track(Channel::Move, true, &[0.0, 1.0])]),
                motion("b", &[]),
            ],
            ..Default::default()
        };
        let node = GlbSceneNode { name: "小明".into(), extras: None, parent: None, local: crate::anim::math::IDENTITY, mesh: None };
        let member = Member { id: "g".into(), rig: Arc::new(rig), base: glam::DMat4::IDENTITY, node: 0, bones: 5, acts: false };
        let script = Script { cast: vec![member], ..Default::default() };
        let (animations, list) = script.motions(&[node]);
        // 沒有內容的動作不放
        assert_eq!(list, json!([{ "id": "g", "name": "小明", "motions": [{ "id": "a", "name": "動作a" }] }]));
        assert_eq!(animations.len(), 1);
        let [turn, step] = &animations[0].channels[..] else { panic!("要有兩條") };
        assert_eq!((turn.node, &turn.times[..]), (6, &[0.0, 1.0, 2.0][..]), "寫到動作結束");
        assert!((turn.values[..4].iter().map(|v| v * v).sum::<f64>() - 1.0).abs() < 1e-9);
        assert_eq!(turn.values[4..8], turn.values[8..]);
        assert_eq!((step.times.len(), &step.values[3..6]), (3, &[1.0, 2.0, 3.0][..]), "換過去之前停在原來的地方");
    }
}
