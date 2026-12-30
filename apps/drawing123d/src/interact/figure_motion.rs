//! 做動作的草稿：幾個時間點的姿勢、目前時間，以及在 3D 畫面轉骨頭。完成才寫進文件。

use super::dot::{self, DotDrag, Handle, Screen};
use geom::Transform;
use geom::figure::{Motion, Rig, Role, motion_from_poses};
use glam::{DMat4, DQuat, DVec3, Vec2, Vec3};
use viewport::Camera;
use viewport::gizmo::gizmo_scale;
use viewport_egui::{PointMarker, ThickLineSegment};

const BONE: [f32; 4] = [0.10, 0.42, 0.85, 1.0];
const JOINT: [f32; 4] = [0.95, 0.45, 0.10, 1.0];
const HOT: [f32; 4] = [1.0, 0.72, 0.05, 1.0];
/// 手指按得到的範圍（像素）。
const REACH: f32 = 22.0;
/// 差這麼近（秒）就是同一個姿勢。
const SAME: f64 = 0.02;
/// 新動作的長度（秒）。
const SECS: f64 = 1.0;

pub(crate) struct MotionDraft {
    /// 人物的群組 id。
    pub(crate) figure: String,
    rig: Rig,
    /// 要改的動作；新的是 `None`。
    id: Option<String>,
    pub(crate) name: String,
    pub(crate) secs: f64,
    /// 每個時間點的姿勢，由小到大，至少一個。
    keys: Vec<(f64, Vec<Transform>)>,
    pub(crate) at: f64,
    pub(crate) playing: bool,
    pub(crate) bone: Option<usize>,
    hover: Option<usize>,
    ring: Option<usize>,
    drag: Option<(DotDrag, DQuat)>,
}

fn blend(a: &Transform, b: &Transform, f: f64) -> Transform {
    let mix = |a: [f64; 3], b: [f64; 3]| DVec3::from(a).lerp(DVec3::from(b), f).to_array();
    let q = DQuat::from_array(a.q).normalize().slerp(DQuat::from_array(b.q).normalize(), f);
    Transform { p: mix(a.p, b.p), q: q.to_array(), s: mix(a.s, b.s) }
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl MotionDraft {
    pub(crate) fn new(figure: String, rig: Rig, name: String, id: Option<&str>) -> Result<Self, String> {
        let mut out = Self {
            figure,
            id: None,
            name,
            secs: SECS,
            keys: vec![(0.0, rig.rest())],
            rig,
            at: 0.0,
            playing: false,
            bone: None,
            hover: None,
            ring: None,
            drag: None,
        };
        let Some(m) = id.and_then(|id| out.rig.motion(id)) else { return Ok(out) };
        let tracks = m.tracks()?;
        let mut times: Vec<f32> = tracks.iter().flat_map(|t| t.times.iter().copied()).collect();
        times.sort_by(f32::total_cmp);
        times.dedup();
        if !times.is_empty() {
            out.keys = times.iter().map(|t| (f64::from(*t), out.rig.pose(&tracks, f64::from(*t)))).collect();
        }
        (out.id, out.name, out.secs) = (Some(m.id.clone()), m.name.clone(), m.secs);
        Ok(out)
    }

    pub(crate) fn times(&self) -> impl Iterator<Item = f64> {
        self.keys.iter().map(|(t, _)| *t)
    }

    /// 最短多長：不能切掉記下的姿勢。
    pub(crate) fn shortest(&self) -> f64 {
        self.keys.last().map_or(0.1, |(t, _)| t.max(0.1))
    }

    /// 目前時間正好記著的姿勢。
    pub(crate) fn key(&self) -> Option<usize> {
        self.keys.iter().position(|(t, _)| (t - self.at).abs() < SAME)
    }

    /// 目前時間每根骨頭的姿勢。
    pub(crate) fn pose(&self) -> Vec<Transform> {
        let next = self.keys.partition_point(|(t, _)| *t <= self.at);
        let Some((to, b)) = self.keys.get(next) else { return self.keys[self.keys.len() - 1].1.clone() };
        let Some((from, a)) = next.checked_sub(1).map(|i| &self.keys[i]) else { return b.clone() };
        let f = (self.at - from) / (to - from);
        a.iter().zip(b).map(|(a, b)| blend(a, b, f)).collect()
    }

    pub(crate) fn placed(&self) -> Vec<DMat4> {
        self.rig.placed(&self.pose())
    }

    /// 改目前時間的姿勢；還沒記的時間先記下來。
    fn change(&mut self, edit: impl FnOnce(&mut Vec<Transform>)) {
        let i = self.key().unwrap_or_else(|| {
            let key = (round(self.at), self.pose());
            let i = self.keys.partition_point(|(t, _)| *t < key.0);
            self.keys.insert(i, key);
            i
        });
        edit(&mut self.keys[i].1);
    }

    pub(crate) fn reset_bone(&mut self) {
        if let Some(i) = self.bone {
            let rest = self.rig.bones[i].rest.clone();
            self.change(|pose| pose[i] = rest);
        }
    }

    /// 身體比靜止時高多少（mm）。
    pub(crate) fn height(&self) -> f64 {
        self.pose()[0].p[2] - self.rig.bones[0].rest.p[2]
    }

    pub(crate) fn set_height(&mut self, by: f64) {
        let z = self.rig.bones[0].rest.p[2] + by;
        self.change(|pose| pose[0].p[2] = z);
    }

    pub(crate) fn remove_key(&mut self) {
        if let Some(i) = self.key().filter(|_| self.keys.len() > 1) {
            self.keys.remove(i);
        }
    }

    /// 開頭的姿勢放到最後。
    pub(crate) fn close_loop(&mut self) {
        let first = self.keys[0].1.clone();
        self.at = self.secs;
        self.change(|pose| *pose = first);
    }

    /// 播放中往前走，到底從頭來。
    pub(crate) fn tick(&mut self, dt: f64) {
        if self.playing {
            self.at = (self.at + dt) % self.secs.max(0.1);
        }
    }

    /// 完成後的整套骨架與動作。
    pub(crate) fn finish(mut self) -> Rig {
        let id = self.id.clone().unwrap_or_else(|| self.rig.next_motion_id());
        let name = Some(self.name.trim()).filter(|n| !n.is_empty()).unwrap_or(&id).to_owned();
        let motion = motion_from_poses(&self.rig, id, name, self.secs, &self.keys);
        match self.rig.motions.iter().position(|m: &Motion| m.id == motion.id) {
            Some(i) => self.rig.motions[i] = motion,
            None => self.rig.motions.push(motion),
        }
        self.rig
    }

    // ---------- 3D 畫面；`place` 把人物的座標換到世界座標 ----------

    /// 骨頭在世界座標的位置與方向，不含縮放。
    fn frame(&self, i: usize, place: &DMat4) -> DMat4 {
        let (_, q, p) = (*place * self.placed()[i]).to_scale_rotation_translation();
        DMat4::from_rotation_translation(q, p)
    }

    pub(crate) fn hit_ring(&self, s: &Screen<'_>, at: [f32; 2], place: &DMat4) -> Option<usize> {
        let frame = self.frame(self.bone?, place);
        dot::hit_ring(s, at, &frame, gizmo_scale(s.camera, frame.w_axis.truncate().as_vec3(), s.h))
    }

    pub(crate) fn hit_bone(&self, s: &Screen<'_>, at: [f32; 2], place: &DMat4) -> Option<usize> {
        let far = |m: &DMat4| {
            let p = place.transform_point3(m.w_axis.truncate()).as_vec3();
            Some((Vec2::from(s.camera.world_to_screen(p, s.w, s.h)?) - Vec2::from(at)).length())
        };
        let near = self.placed().iter().enumerate().filter_map(|(i, m)| Some((i, far(m)?))).filter(|(_, d)| *d <= REACH).collect::<Vec<_>>();
        near.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// 游標移動時標出來；回傳有沒有指到東西。
    pub(crate) fn point(&mut self, s: &Screen<'_>, at: [f32; 2], place: &DMat4) -> bool {
        self.ring = self.hit_ring(s, at, place);
        self.hover = if self.ring.is_some() { None } else { self.hit_bone(s, at, place) };
        self.ring.is_some() || self.hover.is_some()
    }

    pub(crate) fn begin(&mut self, ring: usize, place: &DMat4, (orig, dir): (Vec3, Vec3)) {
        let Some(i) = self.bone else { return };
        let frame = self.frame(i, place);
        let own = DQuat::from_array(self.pose()[i].q).normalize();
        // 上一層的方向：自己的世界方向扣掉自己轉的
        let up = DQuat::from_mat4(&frame) * own.inverse();
        self.playing = false;
        self.ring = Some(ring);
        self.drag = DotDrag::begin(Handle::Rotate(ring), frame, orig, dir).map(|d| (d, up));
    }

    pub(crate) fn update(&mut self, (orig, dir): (Vec3, Vec3)) {
        let (Some(i), Some((drag, up))) = (self.bone, &mut self.drag) else { return };
        let Some(frame) = drag.update(orig, dir, None) else { return };
        let q = (up.inverse() * DQuat::from_mat4(&frame)).normalize().to_array();
        self.change(|pose| pose[i].q = q);
    }

    pub(crate) fn end(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(crate) fn draw(&self, camera: &Camera, h: f32, place: &DMat4, lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
        let placed: Vec<DMat4> = self.placed().iter().map(|m| *place * *m).collect();
        let at = |i: usize| placed[i].w_axis.truncate().as_vec3();
        let mut line = |a: Vec3, b: Vec3| lines.push(ThickLineSegment { a, b, color: BONE, width_px: 3.0, depth_test: false });
        for (i, b) in self.rig.bones.iter().enumerate() {
            if let Some(p) = b.parent {
                line(at(usize::from(p)), at(i));
            }
            if let Some(tip) = b.tip {
                line(at(i), placed[i].transform_point3(DVec3::from(tip)).as_vec3());
            }
        }
        for i in 0..placed.len() {
            let on = self.bone == Some(i) || self.hover == Some(i);
            let (color, size_px) = if on { (HOT, 17.0) } else { (JOINT, 12.0) };
            marks.push(PointMarker { pos: at(i), color, size_px, depth_test: false });
        }
        if let Some(i) = self.bone.filter(|_| !self.playing) {
            dot::draw_rings(&self.frame(i, place), gizmo_scale(camera, at(i), h), self.ring, lines);
        }
    }

    pub(crate) fn role(&self) -> Option<Role> {
        self.rig.bones[self.bone?].role
    }
}

#[cfg(test)]
#[path = "figure_motion_tests.rs"]
mod tests;
