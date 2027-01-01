//! 樓層：由下往上疊，每層有自己的高度。物件屬於哪一層記在最上層物件的標記裡。
//!
//! 目前樓層決定新物件放在哪個高度、屬於哪一層；指令做完後由 `settle_storeys` 補上。

use crate::{Doc, SceneNode, is_zero, new_id};
use geom::build::{Build, Stairs};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const NAME_LEN: usize = 60;
/// 一層樓的高度範圍（mm）。
const HEIGHT: std::ops::RangeInclusive<f64> = 100.0..=1_000_000.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Storey {
    pub id: String,
    pub name: String,
    /// 這一層地面到上一層地面的高度。
    pub h: f64,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub hidden: bool,
}

/// 一個場景的全部樓層，由下往上。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Storeys {
    /// 最下面那一層的地面高度；往下加地下室時變低，其他樓層不動。
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) base: f64,
    pub(crate) list: Vec<Storey>,
    /// 正在畫的樓層；沒有時畫在地面，物件不分樓層。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) active: Option<String>,
}

/// 指令執行前，最上層物件各屬於哪一層。
pub struct StoreyFrames(Vec<(String, Option<String>)>);

impl Storeys {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn list(&self) -> &[Storey] {
        &self.list
    }

    pub fn active(&self) -> Option<&Storey> {
        self.list.iter().find(|s| Some(&s.id) == self.active.as_ref())
    }

    /// 第 `i` 層的地面高度。
    pub fn floor(&self, i: usize) -> f64 {
        self.base + self.list[..i].iter().map(|s| s.h).sum::<f64>()
    }

    /// 現在畫圖的地面高度。
    pub fn work_z(&self) -> f64 {
        self.list.iter().position(|s| Some(&s.id) == self.active.as_ref()).map_or(0.0, |i| self.floor(i))
    }

    pub(crate) fn off(&self) -> HashSet<&str> {
        self.list.iter().filter(|s| s.hidden).map(|s| s.id.as_str()).collect()
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        self.list.iter().position(|s| s.id == id).ok_or_else(|| "找不到這個樓層".into())
    }

    fn check_name(&self, name: &str, own: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_LEN {
            return Err("樓層的名稱不能空白，最多 60 字".into());
        }
        if self.list.iter().any(|s| s.name == name && Some(s.id.as_str()) != own) {
            return Err("已經有同名的樓層".into());
        }
        Ok(name.to_owned())
    }

    fn auto_name(&self, below: bool) -> String {
        let name = |n: usize| if below { format!("B{n}") } else { format!("{n}F") };
        (1..).map(name).find(|n| self.list.iter().all(|s| s.name != *n)).unwrap_or_default()
    }

    /// 在第 `i` 層上面插一層時的名稱：「2F」這類編號往上順延。
    fn name_above(&mut self, i: usize) -> String {
        let number = |s: &Storey| s.name.strip_suffix('F')?.parse::<u32>().ok()?.checked_add(1);
        let next = number(&self.list[i]).map(|n| format!("{n}F"));
        if next.is_some() {
            for s in &mut self.list[i + 1..] {
                if let Some(n) = number(s) {
                    s.name = format!("{n}F");
                }
            }
        }
        next.filter(|n| self.list.iter().all(|s| s.name != *n)).unwrap_or_else(|| self.auto_name(false))
    }

    /// 讀檔時的檢查。
    pub(crate) fn check(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        let good = |s: &Storey| !s.id.is_empty() && HEIGHT.contains(&s.h);
        if !self.base.is_finite() || !self.list.iter().all(|s| good(s) && seen.insert(&s.id)) {
            return Err("檔案裡的樓層清單不正確".into());
        }
        Ok(())
    }
}

fn height(h: f64) -> Result<f64, String> {
    if HEIGHT.contains(&h) { Ok(h) } else { Err("樓層的高度要在 100～1000000 mm".into()) }
}

/// 樓層只記在最上層物件；裡面的清掉。
fn put(n: &mut SceneNode, storey: Option<&str>) {
    if n.mark().storey.as_deref() != storey {
        n.mark_mut().storey = storey.map(str::to_owned);
    }
    if let SceneNode::Group(g) = n {
        g.children.iter_mut().for_each(|c| put(c, None));
    }
}

fn holds(n: &SceneNode, id: &str) -> bool {
    n.id() == id || matches!(n, SceneNode::Group(g) if g.children.iter().any(|c| holds(c, id)))
}

impl Doc {
    pub fn storeys(&self) -> &Storeys {
        &self.storeys
    }

    /// 有樓層，或物件還記著樓層。
    pub(crate) fn has_storeys(&self) -> bool {
        !self.storeys.is_empty() || self.scenes.parked().any(|c| !c.storeys.is_empty())
    }

    /// 這一層的物件；掛在牆上的門窗跟著牆，也算在內。
    pub fn on_storey(&self, id: &str) -> Vec<String> {
        let on = |n: &&SceneNode| n.mark().storey.as_deref() == Some(id);
        self.nodes.iter().filter(on).map(|n| n.id().to_owned()).collect()
    }

    /// 新增一層並切過去：疊在最上面，或往下加一層。第一層收下現有的全部物件。
    pub fn add_storey(&mut self, name: Option<&str>, h: f64, below: bool) -> Result<String, String> {
        let name = match name {
            Some(n) => self.storeys.check_name(n, None)?,
            None => self.storeys.auto_name(below && !self.storeys.is_empty()),
        };
        let storey = Storey { id: new_id("st"), name, h: height(h)?, hidden: false };
        let id = storey.id.clone();
        if self.storeys.is_empty() {
            self.nodes.iter_mut().for_each(|n| put(n, Some(&id)));
        }
        if below && !self.storeys.is_empty() {
            self.storeys.base -= h;
            self.storeys.list.insert(0, storey);
        } else {
            self.storeys.list.push(storey);
        }
        self.storeys.active = Some(id.clone());
        self.refresh_tags();
        Ok(id)
    }

    /// 整層複製到正上方，原本在上面的樓層往上移；回傳新樓層與複製出來的物件。
    pub fn copy_storey(&mut self, id: &str) -> Result<(String, Vec<String>), String> {
        let i = self.storeys.index(id)?;
        let h = self.storeys.list[i].h;
        let src = self.copy_nodes(&self.on_storey(id));
        self.lift_above(i, h);
        let new = Storey { id: new_id("st"), name: self.storeys.name_above(i), h, hidden: false };
        let made = self.paste(&src, [0.0, 0.0, h]);
        for id in &made {
            if let Some(n) = self.get_mut(id) {
                put(n, Some(&new.id));
            }
        }
        let new_id = new.id.clone();
        self.storeys.list.insert(i + 1, new);
        self.storeys.active = Some(new_id.clone());
        self.refresh_tags();
        Ok((new_id, made))
    }

    /// 第 `i` 層以上（不含）的物件往上移 `d`。
    fn lift_above(&mut self, i: usize, d: f64) {
        let above: HashSet<&str> = self.storeys.list[i + 1..].iter().map(|s| s.id.as_str()).collect();
        for n in &mut self.nodes {
            if n.mark().storey.as_deref().is_some_and(|s| above.contains(s)) {
                n.transform_mut().p[2] += d;
            }
        }
    }

    pub fn rename_storey(&mut self, id: &str, name: &str) -> Result<(), String> {
        let i = self.storeys.index(id)?;
        self.storeys.list[i].name = self.storeys.check_name(name, Some(id))?;
        Ok(())
    }

    /// 改一層的高度：上面的樓層跟著移動，這一層和原本樓高一樣高的牆與樓梯也跟著改。
    pub fn set_storey_height(&mut self, id: &str, h: f64) -> Result<(), String> {
        let i = self.storeys.index(id)?;
        let old = self.storeys.list[i].h;
        let d = height(h)? - old;
        if d == 0.0 {
            return Ok(());
        }
        self.lift_above(i, d);
        for id in self.on_storey(id) {
            let full = |x: f64| (x - old).abs() < 1e-6;
            let new = match self.live_build(&id) {
                Some(Build::Wall(w)) if full(w.h) => Build::Wall(geom::build::Wall { h, ..w.clone() }),
                Some(Build::Stairs(s)) if full(s.h) => {
                    let steps = if s.steps == Stairs::steps_for(s.h) { Stairs::steps_for(h) } else { s.steps };
                    Build::Stairs(Stairs { h, steps, ..s.clone() })
                }
                _ => continue,
            };
            self.set_build(&id, new)?;
        }
        self.storeys.list[i].h = h;
        Ok(())
    }

    /// 刪掉一層：物件和高度併到下面那一層（最下面的併到上面）；物件都不移動。
    pub fn delete_storey(&mut self, id: &str) -> Result<(), String> {
        let i = self.storeys.index(id)?;
        let gone = self.storeys.list.remove(i);
        let top = i == self.storeys.list.len();
        let heir = if i > 0 {
            if !top {
                self.storeys.list[i - 1].h += gone.h;
            }
            Some(self.storeys.list[i - 1].id.clone())
        } else {
            self.storeys.base += gone.h;
            self.storeys.list.first().map(|s| s.id.clone())
        };
        if self.storeys.is_empty() {
            self.storeys = Storeys::default();
        }
        for n in self.nodes.iter_mut().filter(|n| n.mark().storey.as_deref() == Some(id)) {
            put(n, heir.as_deref());
        }
        if self.storeys.active.as_deref() == Some(id) {
            self.storeys.active = heir;
        }
        self.refresh_tags();
        Ok(())
    }

    /// 切換正在畫的樓層；`None` 是不分樓層。
    pub fn set_active_storey(&mut self, id: Option<&str>) -> Result<(), String> {
        if let Some(id) = id {
            let i = self.storeys.index(id)?;
            self.storeys.list[i].hidden = false;
        }
        self.storeys.active = id.map(str::to_owned);
        self.refresh_tags();
        Ok(())
    }

    pub fn set_storey_hidden(&mut self, id: &str, hidden: bool) -> Result<(), String> {
        let i = self.storeys.index(id)?;
        self.storeys.list[i].hidden = hidden;
        // 關掉的樓層不能再畫，否則新物件一放就看不到
        if hidden && self.storeys.active.as_deref() == Some(id) {
            self.storeys.active = None;
        }
        self.refresh_tags();
        Ok(())
    }

    /// 只顯示一層並切過去；`None` 是全部顯示。
    pub fn show_storey(&mut self, only: Option<&str>) -> Result<(), String> {
        if let Some(id) = only {
            self.storeys.index(id)?;
            self.storeys.active = Some(id.to_owned());
        }
        for s in &mut self.storeys.list {
            s.hidden = only.is_some_and(|id| s.id != id);
        }
        self.refresh_tags();
        Ok(())
    }

    /// 最上層物件歸到一層，位置不動；`None` 是不分樓層。
    pub fn assign_storey(&mut self, ids: &[String], storey: Option<&str>) -> Result<(), String> {
        if let Some(s) = storey {
            self.storeys.index(s)?;
        }
        for id in ids {
            put(self.get_mut(id).ok_or("找不到目標物體")?, storey);
        }
        self.openings_with_walls();
        self.refresh_tags();
        Ok(())
    }

    /// 門窗和它掛的牆同一層；回傳有沒有改。
    fn openings_with_walls(&mut self) -> bool {
        let host = |n: &SceneNode| match n {
            SceneNode::Group(g) => g.opening.as_ref()?.host.clone(),
            _ => None,
        };
        let hung = self.nodes.iter().enumerate().filter_map(|(i, n)| Some((i, host(n)?)));
        let edits: Vec<(usize, Option<String>)> = hung
            .filter_map(|(i, host)| {
                let wall = self.nodes.iter().find(|n| holds(n, &host))?.mark().storey.clone();
                (wall != self.nodes[i].mark().storey).then_some((i, wall))
            })
            .collect();
        for (i, s) in &edits {
            put(&mut self.nodes[*i], s.as_deref());
        }
        !edits.is_empty()
    }

    pub fn storey_frames(&self) -> StoreyFrames {
        StoreyFrames(self.nodes.iter().map(|n| (n.id().to_owned(), n.mark().storey.clone())).collect())
    }

    /// 指令做完後：由舊物件變出來的沿用原本的樓層，全新的屬於正在畫的樓層。
    pub fn settle_storeys(&mut self, before: &StoreyFrames) {
        let marked = self.nodes.iter().any(|n| n.mark().storey.is_some());
        if self.group_open() {
            // 新物件屬於打開的群組，不另外記樓層
            let old: HashSet<&str> = before.0.iter().map(|(id, _)| id.as_str()).collect();
            self.nodes.iter_mut().filter(|n| !old.contains(n.id())).for_each(|n| put(n, None));
            return;
        }
        if self.storeys.is_empty() && !marked {
            return;
        }
        let known: HashSet<String> = self.storeys.list.iter().map(|s| s.id.clone()).collect();
        let old: HashMap<&str, &Option<String>> = before.0.iter().map(|(id, s)| (id.as_str(), s)).collect();
        let now: HashSet<&str> = self.nodes.iter().map(SceneNode::id).collect();
        let gone = before.0.iter().find(|(id, _)| !now.contains(id.as_str()));
        let fresh = match gone {
            Some((_, s)) => s.clone().filter(|s| known.contains(s)),
            None => self.storeys.active.clone(),
        };
        let mut changed = false;
        for n in &mut self.nodes {
            let own = n.mark().storey.as_ref().filter(|s| known.contains(*s)).cloned();
            let want = if own.is_none() && !old.contains_key(n.id()) { fresh.clone() } else { own };
            if want != n.mark().storey || !old.contains_key(n.id()) {
                put(n, want.as_deref());
                changed = true;
            }
        }
        if self.openings_with_walls() || changed {
            self.refresh_tags();
        }
    }
}

#[cfg(test)]
#[path = "storey_tests.rs"]
mod tests;
