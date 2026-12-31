//! 站著等和走路用的動作，以及兩個姿勢之間慢慢變過去。

use super::{Preset, Rig, Role, Track};
use crate::Transform;
use glam::{DQuat, DVec3};

/// 骨架有多高、腳踩在哪裡（群組座標）。
#[derive(Clone, Copy, Debug)]
pub(super) struct Stature {
    pub(super) foot: DVec3,
    pub(super) height: f64,
}

/// 解開的一段動作。
#[derive(Clone, Debug, Default)]
pub(super) struct Clip {
    tracks: Vec<Track>,
    pub(super) secs: f64,
    /// 頭尾的姿勢一樣，可以一直重複。
    pub(super) cycles: bool,
    /// 動作自己會往前移動的骨頭與一次移動多少；走路時改由人物的位置決定。
    drift: Option<(usize, DVec3)>,
}

impl Stature {
    pub(super) fn of(rig: &Rig) -> Self {
        let placed = rig.placed(&rig.rest());
        let tips = rig.bones.iter().zip(&placed).filter_map(|(b, m)| Some(m.transform_point3(b.tip?.into())));
        let points = placed.iter().map(|m| m.w_axis.truncate()).chain(tips);
        let (lo, hi) = points.fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
        // 自己裝的骨架：關節在腳裡面，腳底還要再低一點，比例和 `Body` 擺的一樣
        let sole = rig.bones.iter().zip(&placed).filter(|(b, _)| matches!(b.role, Some(Role::LeftFoot | Role::RightFoot)));
        let sole = sole.filter_map(|(b, m)| Some(m.transform_point3(b.tip?.into()).z * 5.0 / 3.0 - m.w_axis.z * 2.0 / 3.0));
        let lo = lo.with_z(sole.reduce(f64::min).unwrap_or(lo.z));
        // 腳尖伸在前面，站的位置看身體不看腳尖
        let body = rig.bones.iter().position(|b| b.role.is_some()).map(|i| placed[i].w_axis);
        let y = body.map_or((lo.y + hi.y) * 0.5, |p| p.y);
        Self { foot: DVec3::new((lo.x + hi.x) * 0.5, y, lo.z), height: (hi.z - lo.z).max(1.0) }
    }
}

/// 名稱最短的最單純，例如「Idle」和「2H_Melee_Idle」要用前一個。
fn named<'a>(rig: &'a Rig, words: &[&str], not: &[&str]) -> Option<&'a super::Motion> {
    let fits = |m: &&super::Motion| {
        let name = m.name.to_lowercase();
        m.secs > 0.0 && words.iter().any(|w| name.contains(w)) && !not.iter().any(|w| name.contains(w))
    };
    rig.motions.iter().filter(fits).min_by_key(|m| m.name.chars().count())
}

impl Clip {
    fn new(rig: &Rig, tracks: Vec<Track>, secs: f64) -> Self {
        let mut out = Self { tracks, secs, cycles: false, drift: None };
        let (first, last) = (out.pose(rig, 0.0), out.pose(rig, secs));
        let tall = Stature::of(rig).height;
        let moved = |i: usize| DVec3::from(last[i].p) - DVec3::from(first[i].p);
        let far = (0..first.len()).max_by(|a, b| moved(*a).length().total_cmp(&moved(*b).length()));
        out.drift = far.map(|i| (i, moved(i))).filter(|(_, by)| by.length() > tall * 0.1);
        let turned = |a: &Transform, b: &Transform| DQuat::from_array(a.q).normalize().dot(DQuat::from_array(b.q).normalize()).abs() < 0.9995;
        out.cycles = secs > 0.0
            && (0..first.len()).all(|i| moved(i).length() < tall * 0.01 && !turned(&first[i], &last[i]));
        out
    }

    pub(super) fn of(rig: &Rig, motion: &str) -> Option<Self> {
        let m = rig.motion(motion)?;
        Some(Self::new(rig, m.tracks().ok()?, m.secs))
    }

    fn preset(rig: &Rig, preset: Preset) -> Option<Self> {
        let m = rig.motion_from_keys(String::new(), &preset.keys()).ok()?;
        Some(Self::new(rig, m.tracks().ok()?, m.secs))
    }

    fn pick(rig: &Rig, words: &[&str], not: &[&str], preset: Preset) -> Self {
        let own = named(rig, words, not).and_then(|m| Self::of(rig, &m.id));
        own.or_else(|| Self::preset(rig, preset)).unwrap_or_default()
    }

    /// 站著等；沒有這種動作的匯入人物維持原來的姿勢。
    pub(super) fn idle(rig: &Rig) -> Self {
        Self::pick(rig, &["idle", "stand", "站"], &["sit", "lie", "jump"], Preset::Stand)
    }

    pub(super) fn walk(rig: &Rig) -> Self {
        Self::pick(rig, &["walk", "走"], &["back", "left", "right", "倒"], Preset::Walk)
    }

    fn pose(&self, rig: &Rig, at: f64) -> Vec<Transform> {
        rig.pose(&self.tracks, at)
    }

    /// 播了 `at` 秒；能重複的一直重複，不能的停在最後。
    pub(super) fn play(&self, rig: &Rig, at: f64) -> Vec<Transform> {
        self.pose(rig, if self.cycles { at.rem_euclid(self.secs) } else { at.clamp(0.0, self.secs) })
    }

    /// 走了 `phase` 圈的姿勢，不含動作自己的前進。
    pub(super) fn stroll(&self, rig: &Rig, phase: f64) -> Vec<Transform> {
        let f = phase.rem_euclid(1.0);
        let mut pose = self.pose(rig, f * self.secs);
        if let Some((bone, by)) = self.drift {
            pose[bone].p = (DVec3::from(pose[bone].p) - by * f).to_array();
        }
        pose
    }

    /// 走一圈前進多少，腳才不會在地上滑：腳在地上時往後移的距離，左右各一次。
    pub(super) fn stride(&self, rig: &Rig, body: Stature) -> f64 {
        let steps = 24;
        let frames: Vec<_> = (0..steps).map(|i| rig.placed(&self.stroll(rig, f64::from(i) / f64::from(steps)))).collect();
        let rest = rig.placed(&rig.rest());
        let low = |i: &usize| rest[*i].w_axis.z - body.foot.z < body.height * 0.15;
        let swing = |i: usize| {
            let y = |f: fn(f64, f64) -> f64, from| frames.iter().map(|p| p[i].w_axis.y).fold(from, f);
            y(f64::max, f64::NEG_INFINITY) - y(f64::min, f64::INFINITY)
        };
        let far = (0..rest.len()).filter(low).map(swing).fold(0.0, f64::max) * 2.0;
        if far > body.height * 0.05 { far } else { body.height * 0.8 }
    }
}

/// 從姿勢 `a` 往 `b` 變 `f` 成。
pub(super) fn blend(a: &[Transform], b: &[Transform], f: f64) -> Vec<Transform> {
    let f = f.clamp(0.0, 1.0);
    let mix = |a: [f64; 3], b: [f64; 3]| DVec3::from(a).lerp(b.into(), f).to_array();
    let one = |(a, b): (&Transform, &Transform)| {
        let q = DQuat::from_array(a.q).normalize().slerp(DQuat::from_array(b.q).normalize(), f);
        Transform { p: mix(a.p, b.p), q: q.to_array(), s: mix(a.s, b.s) }
    };
    a.iter().zip(b).map(one).collect()
}
