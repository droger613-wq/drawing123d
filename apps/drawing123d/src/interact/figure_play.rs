//! 在編輯器播放人物的動作：每個人物各播各的，重複播放；只影響畫面，不改文件。

use geom::figure::{Motion, Rig, Track};
use glam::{DMat4, DVec3};
use viewport_egui::{PointMarker, ThickLineSegment};

const BONE: [f32; 4] = [0.10, 0.42, 0.85, 1.0];
const JOINT: [f32; 4] = [0.95, 0.45, 0.10, 1.0];

pub(crate) struct Playing {
    figure: String,
    motion: Motion,
    tracks: Vec<Track>,
    pub(crate) at: f64,
    pub(crate) paused: bool,
}

impl Playing {
    pub(crate) fn secs(&self) -> f64 {
        self.motion.secs
    }
}

#[derive(Default)]
pub(crate) struct FigurePlay {
    list: Vec<Playing>,
    /// 看骨架。
    pub(crate) bones: bool,
}

impl FigurePlay {
    /// 從頭播；同一個人物原來的動作停掉。
    pub(crate) fn start(&mut self, figure: &str, motion: &Motion) -> Result<(), String> {
        let tracks = motion.tracks()?;
        self.stop(figure);
        self.list.push(Playing { figure: figure.to_owned(), motion: motion.clone(), tracks, at: 0.0, paused: false });
        Ok(())
    }

    pub(crate) fn stop(&mut self, figure: &str) {
        self.list.retain(|p| p.figure != figure);
    }

    pub(crate) fn stop_all(&mut self) {
        self.list.clear();
    }

    /// 這個人物正在播這個動作。
    pub(crate) fn of(&mut self, figure: &str, motion: &str) -> Option<&mut Playing> {
        self.list.iter_mut().find(|p| p.figure == figure && p.motion.id == motion)
    }

    /// 往前走；回傳有沒有人在動。
    pub(crate) fn tick(&mut self, dt: f64) -> bool {
        let mut moving = false;
        for p in self.list.iter_mut().filter(|p| !p.paused && p.motion.secs > 0.0) {
            p.at = (p.at + dt) % p.motion.secs;
            moving = true;
        }
        moving
    }

    /// 刪掉的人物和動作不再播，改過的換成新的。`find` 找出人物現在的骨架。
    pub(crate) fn check<'a>(&mut self, find: impl Fn(&str) -> Option<&'a Rig>) {
        self.list.retain_mut(|p| {
            let Some(now) = find(&p.figure).and_then(|rig| rig.motion(&p.motion.id)) else { return false };
            if *now == p.motion {
                return true;
            }
            let Ok(tracks) = now.tracks() else { return false };
            (p.tracks, p.motion) = (tracks, now.clone());
            p.at = p.at.min(p.motion.secs);
            true
        });
    }

    /// 播放中的人物每根骨頭在哪裡（人物座標）；沒在播是 `None`。
    pub(crate) fn placed(&self, figure: &str, rig: &Rig) -> Option<Vec<DMat4>> {
        let p = self.list.iter().find(|p| p.figure == figure)?;
        Some(rig.placed(&rig.pose(&p.tracks, p.at)))
    }
}

/// 畫出骨架；`placed` 是每根骨頭在世界的位置。
pub(crate) fn draw_bones(rig: &Rig, placed: &[DMat4], lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
    draw_sticks(rig, placed, lines);
    // 骨頭多的人物圓點小一點，才看得清楚
    let size_px = if placed.len() > 30 { 6.0 } else { 10.0 };
    marks.extend(placed.iter().map(|m| PointMarker { pos: m.w_axis.truncate().as_vec3(), color: JOINT, size_px, depth_test: false }));
}

/// 骨頭之間的連線。
pub(super) fn draw_sticks(rig: &Rig, placed: &[DMat4], lines: &mut Vec<ThickLineSegment>) {
    let at = |i: usize| placed[i].w_axis.truncate().as_vec3();
    let mut line = |a, b| lines.push(ThickLineSegment { a, b, color: BONE, width_px: 3.0, depth_test: false });
    for (i, b) in rig.bones.iter().enumerate() {
        if let Some(p) = b.parent {
            line(at(usize::from(p)), at(i));
        }
        if let Some(tip) = b.tip {
            line(at(i), placed[i].transform_point3(DVec3::from(tip)).as_vec3());
        }
    }
}

#[cfg(test)]
#[path = "figure_play_tests.rs"]
mod tests;
