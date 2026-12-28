//! 試玩中的積木：引擎、還沒處理的事件，與目前的樣子。
//!
//! 只在記憶體裡，停止就丟掉；文件不變。引擎與事件的接法見 `app/blocks_play.rs`。

use super::copies::{Copies, called};
use super::pad::Pad;
use super::physics::PlayPhysics;
use crate::anim_ctrl::{CopyLook, PlayLook};
use crate::speaker::Speaker;
use doc::logic_object;
use geom::anim::{AnimScene, AnimTarget};
use logic_run::{Event, Output, Runner};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// 執行過的積木多亮一下，一瞬間就做完的才看得到。
const LIT_SECS: f64 = 0.25;
/// 畫面停頓過久時一幀最多走這麼多時間，和匯出的 HTML 相同。
const MAX_DT: f64 = 0.1;

pub(crate) struct Play {
    pub(crate) runner: Runner,
    /// 含草圖路徑的場景，播放動畫段落要用。
    pub(crate) scene: Rc<AnimScene>,
    pub(crate) events: Vec<Event>,
    pub(crate) out: Output,
    pub(crate) look: Rc<PlayLook>,
    /// 正在拖的物件，放開時的事件要用。
    pub(crate) dragging: Option<Vec<String>>,
    /// 用到物理積木時才有。
    pub(crate) physics: Option<PlayPhysics>,
    /// 正在回答的問題與打到一半的字。
    pub(crate) answer: Option<(u64, String)>,
    pub(crate) pad: Pad,
    pub(crate) copies: Copies,
    /// 有聲音積木、裝置也打得開時才有；停止試玩就跟著安靜。
    pub(crate) speaker: Option<Speaker>,
    clickable: HashSet<String>,
    lit: HashMap<String, f64>,
    last: Option<f64>,
}

impl Play {
    /// `setup` 是 `Doc::logic_setup` 的結果；`clickable` 是有「被點擊」事件的物件。
    pub(crate) fn new(setup: &Value, scene: Rc<AnimScene>, clickable: HashSet<String>) -> Result<Self, String> {
        Ok(Self {
            runner: Runner::new(setup)?,
            scene,
            events: Vec::new(),
            out: Output::default(),
            look: Rc::default(),
            dragging: None,
            physics: None,
            answer: None,
            pad: Pad::new(setup),
            copies: Copies::default(),
            speaker: None,
            clickable,
            lit: HashMap::new(),
            last: None,
        })
    }

    /// 離上一幀的秒數。
    pub(crate) fn advance(&mut self, now: f64) -> f64 {
        let dt = self.last.map_or(0.0, |t| (now - t).clamp(0.0, MAX_DT));
        self.last = Some(now);
        dt
    }

    /// 收下一幀的結果。
    pub(crate) fn update(&mut self, out: Output, now: f64) {
        self.lit.retain(|_, until| *until > now);
        for id in out.steps.iter().chain(&out.active) {
            self.lit.insert(id.clone(), now + LIT_SECS);
        }
        let changed = out.show != self.out.show || out.color != self.out.color;
        self.out = out;
        if changed {
            self.relook();
        }
    }

    /// 照目前的顯示、顏色與複製品重算物件的樣子。
    pub(crate) fn relook(&mut self) {
        let shown = resolve(&self.scene, &self.out.show, &self.copies);
        let mut hidden: HashSet<String> = shown.into_iter().filter(|(_, on)| !on).map(|(id, _)| id).collect();
        hidden.extend(self.copies.gone.iter().cloned());
        let look = |c: &super::copies::CopyPart| CopyLook { id: c.id.clone(), source: c.source.leaf_id().to_owned(), world: c.world };
        self.look = Rc::new(PlayLook {
            hidden,
            color: resolve(&self.scene, &self.out.color, &self.copies),
            copies: self.copies.list.iter().map(look).collect(),
        });
    }

    /// 正在執行、要亮起來的積木。
    pub(crate) fn lit(&self) -> HashSet<String> {
        self.lit.keys().cloned().collect()
    }

    /// 積木有沒有關掉這些物件的拖動；後來設定的優先。
    pub(crate) fn draggable(&self, objects: &[String]) -> bool {
        self.out.drag.iter().rev().find(|(id, _)| objects.contains(id)).is_none_or(|(_, on)| *on)
    }

    pub(crate) fn clickable(&self, objects: &[String]) -> bool {
        objects.iter().any(|id| self.clickable.contains(id))
    }
}

/// 物件與它外層的群組在積木裡的寫法；`carried_by` 是拖它時真正在動的物件。
pub(crate) fn chain(scene: &AnimScene, leaf: &AnimTarget, carried_by: Option<&AnimTarget>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in std::iter::once(leaf).chain(carried_by) {
        for t in std::iter::once(t.clone()).chain(scene.ancestors(t)) {
            let id = logic_object(&t);
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// 群組的設定套到裡面每個物件；清單照設定的先後，後面的蓋過前面的。
fn resolve<T: Clone>(scene: &AnimScene, list: &[(String, T)], copies: &Copies) -> HashMap<String, T> {
    let mut out = HashMap::new();
    for (id, value) in list {
        for c in copies.list.iter().filter(|c| called(&c.names, id)) {
            out.insert(c.id.clone(), value.clone());
        }
        let plain = id.strip_suffix('!').unwrap_or(id);
        let Some(group) = scene.nodes.keys().find(|t| logic_object(t) == plain) else { continue };
        for t in scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(group, t)) {
            out.insert(t.leaf_id().to_owned(), value.clone());
        }
    }
    out
}
