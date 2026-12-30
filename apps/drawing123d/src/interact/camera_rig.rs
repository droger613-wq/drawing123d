//! 操控鏡頭與錄製的狀態：以誰為主、控制球、正在錄或播的那一段。

use super::camera_pad::CameraPad;
use crate::blocks::pad::Fingers;
use geom::Vec3;
use geom::anim::AnimTarget;
use geom::anim::math::{add, len, normalize, sub};
use geom::interact::{CameraAt, RigPush};
use std::collections::HashSet;

/// 鏡頭以這個物件為主。
pub(crate) struct About {
    pub(crate) target: AnimTarget,
    /// 第一人稱；否則是第三人稱。
    pub(crate) first: bool,
    /// 正在移到定位，先不固定鏡頭。
    pub(crate) entering: bool,
    /// 第一人稱現在的眼睛位置。
    pub(crate) eye: Vec3,
    /// 按鈕把物件推離模型裡的位置多遠；只改顯示，換主角或關掉面板就回原位。
    pub(crate) moved: Vec3,
    pub(crate) size: Size,
    /// 第一人稱時不畫的實體，才不會擋住畫面。
    pub(crate) hidden: HashSet<String>,
}

impl About {
    /// 物件現在的中心。
    pub(crate) fn center(&self) -> Vec3 {
        add(self.size.center, self.moved)
    }
}

/// 物件在模型裡的位置與大小；文件改了要重算。
#[derive(Clone, Copy)]
pub(crate) struct Size {
    pub(crate) rev: u64,
    pub(crate) center: Vec3,
    pub(crate) height: f64,
    /// 外接球的半徑。
    pub(crate) radius: f64,
}

pub(crate) enum Run {
    Record {
        /// 錄進這個鏡頭；沒有時新增一個。
        into: Option<String>,
        samples: Vec<(f64, CameraAt)>,
        rev: u64,
    },
    Play {
        id: String,
        start: f64,
        rev: u64,
    },
}

/// 正在轉到輸入的角度。
pub(crate) struct Turning {
    /// 左右、上下、歪斜。
    pub(crate) now: [f64; 3],
    pub(crate) want: [f64; 3],
    /// 上一次轉到的方向；被別的操作轉開就不再轉。
    pub(crate) placed: CameraAt,
}

impl Turning {
    /// 往輸入的角度靠近；到了是 `true`。
    pub(crate) fn step(&mut self, dt: f64) -> bool {
        let k = 1.0 - (-dt * TURN_EASE).exp();
        let mut there = true;
        for (now, want) in self.now.iter_mut().zip(self.want) {
            *now += (want - *now) * k;
            there &= (want - *now).abs() < 0.05;
        }
        if there {
            self.now = self.want;
        }
        there
    }

    /// 還朝著上一次轉到的方向，沒有被拖曳或方塊轉開；移動不算。
    pub(crate) fn untouched(&self, c: &CameraAt) -> bool {
        let way = |c: &CameraAt| normalize(sub(c.target, c.pos)).unwrap_or_default();
        len(sub(way(c), way(&self.placed))) < 2e-3 && (c.roll - self.placed.roll).abs() < 0.05
    }
}

pub(crate) struct Rig {
    pub(crate) pad: CameraPad,
    pub(crate) fingers: Fingers,
    /// 移動速度的倍數。
    pub(crate) speed: f64,
    /// 現在的速度；起步與停止都稍微放慢。
    pub(crate) moving: RigPush,
    pub(crate) turning: Option<Turning>,
    pub(crate) about: Option<About>,
    pub(crate) run: Option<Run>,
    /// 錄或播到第幾秒。
    pub(crate) secs: f64,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            pad: CameraPad::default(),
            fingers: Fingers::default(),
            speed: 1.0,
            moving: RigPush::default(),
            turning: None,
            about: None,
            run: None,
            secs: 0.0,
        }
    }
}

/// 每秒追上按著的速度的快慢。
const EASE: f64 = 7.0;
/// 轉到輸入的角度的快慢；大約半秒。
const TURN_EASE: f64 = 10.0;

impl Rig {
    /// 往按著的方向加速或放慢；完全停下來時是 `None`。
    pub(crate) fn ease(&mut self, want: &RigPush, dt: f64) -> Option<RigPush> {
        let k = 1.0 - (-dt * EASE).exp();
        let step = |now: f64, want: f64| {
            let next = now + (want * self.speed - now) * k;
            if want == 0.0 && next.abs() < 2e-3 { 0.0 } else { next }
        };
        let m = self.moving;
        self.moving = RigPush {
            right: step(m.right, want.right),
            up: step(m.up, want.up),
            ahead: step(m.ahead, want.ahead),
        };
        (self.moving != RigPush::default()).then_some(self.moving)
    }

    pub(crate) fn first(&self) -> bool {
        self.about.as_ref().is_some_and(|a| a.first)
    }
}

/// 分:秒.十分之一秒。
pub(crate) fn clock(secs: f64) -> String {
    let tenths = (secs.max(0.0) * 10.0).floor() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_speeds_up_then_glides_to_a_stop() {
        let mut rig = Rig { speed: 2.0, ..Default::default() };
        let want = RigPush { right: 1.0, ..Default::default() };
        let first = rig.ease(&want, 1.0 / 60.0).unwrap().right;
        assert!(first > 0.0 && first < 0.5);
        for _ in 0..120 {
            rig.ease(&want, 1.0 / 60.0);
        }
        assert!((rig.moving.right - 2.0).abs() < 1e-3);
        let gone = (0..200).position(|_| rig.ease(&RigPush::default(), 1.0 / 60.0).is_none());
        assert!(gone.is_some_and(|n| (10..90).contains(&n)), "{gone:?}");
    }

    #[test]
    fn the_clock_reads_minutes_and_seconds() {
        assert_eq!(clock(3.27), "0:03.2");
        assert_eq!(clock(125.0), "2:05.0");
    }
}
