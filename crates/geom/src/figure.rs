//! 人物的骨架與動作。
//!
//! 人物是一個群組，它的實體用 [`Skin`] 說明怎麼跟著骨頭動；骨架和動作放在文件的
//! 骨架清單，同一個人物放幾份都共用同一套。座標是群組裡的座標（mm、Z 朝上）。

mod act;
mod bind;
mod body;
mod deform;
mod frame;
mod gait;
mod limb;
mod motions;
mod pack;
mod preset;
mod reel;
mod script;
mod stage;

use crate::{Transform, Vec3};
use glam::{DMat4, DQuat, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub use act::{ACT_MAX, Beats, FigureAct, Grip, Hold, check_acts, walk_secs};
pub use bind::{bind_mesh, bind_to, bind_whole};
pub use body::{Body, NAMES, POINTS, Role};
pub(crate) use deform::WHOLE;
pub use deform::{VertexMap, Worn};
pub use frame::{ActFrame, act_frame};
pub use preset::{Key, Preset, motion_from_poses};
pub use reel::Reel;
pub use script::{Member, Script, ScriptStep, node_bounds};
pub use stage::{Bounds, Shown, ShownFigure, Stage, World};

/// 一套骨架最多幾根骨頭。
pub const MAX_BONES: usize = 1024;
/// 一個頂點最多跟著幾根骨頭。
pub const VERTEX_BONES: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub name: String,
    /// 在人形裡是哪一根；匯入的骨架沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// 上一層骨頭；一定排在自己前面。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u16>,
    /// 沒有動作時的姿勢，相對於上一層。
    pub rest: Transform,
    /// 下面沒有骨頭時的末端（指尖、腳尖、頭頂），自己的座標。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<Vec3>,
}

/// 一段動作，例如「走路」。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// 這套骨架裡不重複的編號。
    pub id: String,
    pub name: String,
    pub secs: f64,
    /// 壓縮過的軌道，見 [`Motion::tracks`]。
    #[serde(with = "crate::guide_sound::shared")]
    data: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Move,
    Turn,
    Scale,
}

impl Channel {
    /// 一個時間點有幾個數字。
    pub fn width(self) -> usize {
        if self == Self::Turn { 4 } else { 3 }
    }
}

/// 一根骨頭的位置、角度或大小怎麼隨時間變。沒有軌道的部分維持 [`Bone::rest`]。
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub bone: u16,
    pub channel: Channel,
    /// 停在上一個時間點，不慢慢變過去。
    pub step: bool,
    /// 由小到大（秒）。
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}

/// 一整套骨架和它的動作。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rig {
    pub id: String,
    pub name: String,
    pub bones: Vec<Bone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<Motion>,
}

/// 一個實體怎麼跟著骨架動。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Skin {
    /// 用到的骨頭，以及把畫好的形狀換到那根骨頭座標的矩陣（一欄一欄排，省略最後一列）。
    pub bones: Vec<(u16, [f32; 12])>,
    /// 每個頂點跟著哪些骨頭；`None` 是整個跟著第一根。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<Weights>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weights {
    /// 對應哪一份網格（`Geom::Mesh` 的 `hash`）。網格改過就對不上，改成整個跟著第一根骨頭。
    pub mesh: String,
    #[serde(with = "crate::guide_sound::shared")]
    data: Arc<str>,
}

/// 一個頂點跟著的骨頭（[`Skin::bones`] 的位置）與比重；比重合計 1。
pub type VertexBones = [(u16, f32); VERTEX_BONES];

fn mat(t: &Transform) -> DMat4 {
    DMat4::from_scale_rotation_translation(DVec3::from(t.s), DQuat::from_array(t.q).normalize(), DVec3::from(t.p))
}

/// 省略最後一列的矩陣。
pub fn short(m: DMat4) -> [f32; 12] {
    let c = m.to_cols_array();
    std::array::from_fn(|i| c[i / 3 * 4 + i % 3] as f32)
}

fn full(m: &[f32; 12]) -> DMat4 {
    let at = |c: usize| DVec3::new(m[c * 3].into(), m[c * 3 + 1].into(), m[c * 3 + 2].into());
    DMat4::from_cols(at(0).extend(0.0), at(1).extend(0.0), at(2).extend(0.0), at(3).extend(1.0))
}

fn finite(t: &Transform) -> bool {
    t.p.iter().chain(&t.q).chain(&t.s).all(|v| v.is_finite()) && DQuat::from_array(t.q).length_squared() > 1e-12
}

impl Motion {
    pub fn new(id: String, name: String, secs: f64, tracks: &[Track]) -> Self {
        Self { id, name, secs, data: pack::pack_tracks(tracks).into() }
    }

    pub fn tracks(&self) -> Result<Vec<Track>, String> {
        pack::unpack_tracks(&self.data)
    }
}

impl Track {
    /// 第 `at` 秒的數值；頭尾以外停在頭尾。
    fn sample(&self, at: f32) -> [f64; 4] {
        let n = self.channel.width();
        let key = |i: usize| -> [f64; 4] { std::array::from_fn(|k| if k < n { self.values[i * n + k].into() } else { 0.0 }) };
        let next = self.times.partition_point(|t| *t <= at);
        if next == 0 {
            return key(0);
        }
        if self.step || next == self.times.len() {
            return key(next - 1);
        }
        let (from, to) = (self.times[next - 1], self.times[next]);
        let f = f64::from((at - from) / (to - from));
        let (a, b) = (key(next - 1), key(next));
        if self.channel == Channel::Turn {
            return DQuat::from_array(a).normalize().slerp(DQuat::from_array(b).normalize(), f).to_array();
        }
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
    }

    fn valid(&self, bones: usize) -> bool {
        usize::from(self.bone) < bones
            && !self.times.is_empty()
            && self.values.len() == self.times.len() * self.channel.width()
            && self.times.windows(2).all(|w| w[0] < w[1])
            && self.times.iter().chain(&self.values).all(|v| v.is_finite())
    }
}

impl Rig {
    pub fn motion(&self, id: &str) -> Option<&Motion> {
        self.motions.iter().find(|m| m.id == id)
    }

    /// 還沒用過的動作編號。
    pub fn next_motion_id(&self) -> String {
        let used = self.motions.iter().filter_map(|m| m.id.strip_prefix("mo_")?.parse::<u32>().ok());
        format!("mo_{}", used.max().unwrap_or(0) + 1)
    }

    /// 骨頭的順序、動作的編號合不合理；軌道等到要用時才檢查。
    pub fn validate(&self) -> Result<(), String> {
        let order = |(i, b): (usize, &Bone)| b.parent.is_none_or(|p| usize::from(p) < i) && finite(&b.rest);
        if self.bones.is_empty() || self.bones.len() > MAX_BONES || !self.bones.iter().enumerate().all(order) {
            return Err("人物的骨架資料不正確".into());
        }
        let mut seen = std::collections::HashSet::new();
        if !self.motions.iter().all(|m| !m.id.is_empty() && seen.insert(&m.id) && m.secs.is_finite() && m.secs >= 0.0) {
            return Err("人物的動作資料不正確".into());
        }
        Ok(())
    }

    /// 沒有動作時每根骨頭的姿勢。
    pub fn rest(&self) -> Vec<Transform> {
        self.bones.iter().map(|b| b.rest.clone()).collect()
    }

    /// 動作播到第 `at` 秒時每根骨頭的姿勢；`tracks` 來自 [`Motion::tracks`]。
    pub fn pose(&self, tracks: &[Track], at: f64) -> Vec<Transform> {
        let mut out = self.rest();
        for t in tracks.iter().filter(|t| t.valid(self.bones.len())) {
            let v = t.sample(at as f32);
            let bone = &mut out[usize::from(t.bone)];
            match t.channel {
                Channel::Move => bone.p = [v[0], v[1], v[2]],
                Channel::Turn => bone.q = v,
                Channel::Scale => bone.s = [v[0], v[1], v[2]],
            }
        }
        out
    }

    /// 站著的高度（群組座標）。
    pub fn tall(&self) -> f64 {
        gait::Stature::of(self).height
    }

    /// 站的位置：兩腳中間的地面（群組座標）。
    pub fn foot(&self) -> Vec3 {
        gait::Stature::of(self).foot.to_array()
    }

    /// 每根骨頭在群組裡的矩陣。
    pub fn placed(&self, pose: &[Transform]) -> Vec<DMat4> {
        let mut out: Vec<DMat4> = Vec::with_capacity(self.bones.len());
        for (b, t) in self.bones.iter().zip(pose) {
            let up = b.parent.and_then(|p| out.get(usize::from(p))).copied().unwrap_or(DMat4::IDENTITY);
            out.push(up * mat(t));
        }
        out
    }
}

impl Weights {
    pub fn new(mesh: String, vertices: &[VertexBones]) -> Self {
        Self { mesh, data: pack::pack_weights(vertices).into() }
    }

    pub fn vertices(&self) -> Result<Vec<VertexBones>, String> {
        pack::unpack_weights(&self.data)
    }
}

impl Skin {
    /// 整個跟著一根骨頭。
    pub fn rigid(bone: u16, bind: DMat4) -> Self {
        Self { bones: vec![(bone, short(bind))], weights: None }
    }

    /// 真正帶動形狀的骨頭。匯入的檔案常把控制點也列進來，那些沒有比重。
    pub fn movers(&self) -> Vec<u16> {
        let Some(all) = self.weights.as_ref().and_then(|w| w.vertices().ok()) else {
            return self.bones.first().map(|(b, _)| *b).into_iter().collect();
        };
        let mut used = vec![false; self.bones.len()];
        for (i, _) in all.iter().flatten().filter(|(_, w)| *w > 0.0) {
            if let Some(u) = used.get_mut(usize::from(*i)) {
                *u = true;
            }
        }
        self.bones.iter().zip(used).filter(|(_, u)| *u).map(|((b, _), _)| *b).collect()
    }

    /// 每根用到的骨頭，把形狀換到那根骨頭座標的矩陣；`place` 是形狀的座標換到人物座標。
    pub fn binds(&self, place: DMat4) -> Vec<DMat4> {
        self.bones.iter().map(|(_, bind)| full(bind) * place).collect()
    }

    /// 每根用到的骨頭把畫好的形狀帶到哪裡；`placed` 來自 [`Rig::placed`]。
    pub fn carry(&self, placed: &[DMat4]) -> Vec<DMat4> {
        let one = |(b, bind): &(u16, [f32; 12])| placed.get(usize::from(*b)).map_or(DMat4::IDENTITY, |m| *m * full(bind));
        self.bones.iter().map(one).collect()
    }
}

/// 一個頂點跟著骨頭移到哪裡；`carry` 來自 [`Skin::carry`]。
pub fn carried(carry: &[DMat4], to: &VertexBones, at: Vec3) -> Vec3 {
    let at = DVec3::from(at);
    let one = |(b, w): &(u16, f32)| carry.get(usize::from(*b)).map_or(at, |m| m.transform_point3(at)) * f64::from(*w);
    to.iter().filter(|(_, w)| *w > 0.0).map(one).sum::<DVec3>().to_array()
}

#[cfg(test)]
#[path = "figure_tests.rs"]
mod tests;
