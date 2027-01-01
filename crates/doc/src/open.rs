//! 打開群組編輯裡面的物件。
//!
//! 打開時群組拆到最上層，原有的選取、移動、布林等工具照常能用；存檔與復原紀錄仍是合起來的樣子
//! （見 `to_data`）。沒動過的物件合回去時數值和打開前完全一樣。

use crate::{Doc, GroupNode, SceneNode, mat_to_t, t_to_mat};
use geom::Transform;
use glam::DMat4;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// 打開中的一層群組。
#[derive(Clone, Debug)]
pub(crate) struct Opened {
    /// 群組本身，子物件已經拿出去。
    group: GroupNode,
    index: usize,
    /// 打開時不在這個群組裡的最上層物件；之後新增的都算在群組裡。
    outside: HashSet<String>,
    /// 子物件拿出來之後與原本在群組裡的位置。
    kids: HashMap<String, (Transform, Transform)>,
}

fn same(a: DMat4, b: DMat4) -> bool {
    let size = b.to_cols_array().iter().fold(1.0_f64, |m, v| m.max(v.abs()));
    a.abs_diff_eq(b, size * 1e-7)
}

/// 換成位置、旋轉、縮放；斜掉的形狀寫不下，回傳 None。
fn exact(m: DMat4) -> Option<Transform> {
    let t = mat_to_t(m);
    (m.is_finite() && same(t_to_mat(&t), m)).then_some(t)
}

impl Opened {
    /// 子物件放回 `frame` 裡的位置。
    fn local(&self, n: &SceneNode, frame: &Transform) -> Option<Transform> {
        if let Some((lifted, local)) = self.kids.get(n.id())
            && lifted == n.transform()
            && *frame == self.group.t
        {
            return Some(local.clone());
        }
        exact(t_to_mat(frame).inverse() * t_to_mat(n.transform()))
    }

    fn fold(&self, nodes: &mut Vec<SceneNode>) {
        let (mut rest, mut kids): (Vec<_>, Vec<_>) =
            std::mem::take(nodes).into_iter().partition(|n| self.outside.contains(n.id()));
        // 裡面全刪掉了，群組也就沒有了
        if !kids.is_empty() {
            // 各方向縮放不同的群組放不下轉過的子物件時，改由子物件自己帶縮放
            let plain = Transform { s: [1.0; 3], ..self.group.t.clone() };
            let fits = |frame: &Transform| kids.iter().map(|n| self.local(n, frame)).collect::<Option<Vec<_>>>();
            let (t, at) = match fits(&self.group.t) {
                Some(at) => (self.group.t.clone(), at),
                None => {
                    let inv = t_to_mat(&plain).inverse();
                    let at = kids.iter().map(|n| mat_to_t(inv * t_to_mat(n.transform()))).collect();
                    (plain, at)
                }
            };
            for (n, t) in kids.iter_mut().zip(at) {
                *n.transform_mut() = t;
            }
            let group = GroupNode { t, children: kids, ..self.group.clone() };
            rest.insert(self.index.min(rest.len()), SceneNode::Group(group));
        }
        *nodes = rest;
    }
}

impl Doc {
    /// 打開最上層的群組；已經打開一個群組時，可以再打開它裡面的群組。
    pub fn open_group(&mut self, id: &str) -> Result<(), String> {
        let found = self.nodes.iter().position(|n| n.id() == id).filter(|_| self.in_open_group(id));
        let Some((index, SceneNode::Group(g))) = found.map(|i| (i, &self.nodes[i])) else {
            return Err("只能打開群組".into());
        };
        if g.rig.is_some() {
            return Err("人物不能當成一般群組打開".into());
        }
        if g.mark.locked {
            return Err(format!("「{}」已鎖定，請先解除鎖定", g.name));
        }
        if self.nodes[index].hidden() {
            return Err("群組是隱藏的，請先顯示再打開".into());
        }
        let base = t_to_mat(&g.t);
        let lift = |n: &SceneNode| exact(base * t_to_mat(n.transform()));
        let lifted = g.children.iter().map(lift).collect::<Option<Vec<_>>>();
        let lifted = lifted.ok_or("群組拉伸後裡面的物件已經變斜，請解除群組再編輯")?;
        let SceneNode::Group(mut group) = self.nodes.remove(index) else {
            unreachable!("上面已經確認是群組");
        };
        let outside = self.nodes.iter().map(|n| n.id().to_owned()).collect();
        let mut kids = HashMap::new();
        let mut children = std::mem::take(&mut group.children);
        for (n, t) in children.iter_mut().zip(lifted) {
            let local = std::mem::replace(n.transform_mut(), t.clone());
            kids.insert(n.id().to_owned(), (t, local));
        }
        self.nodes.splice(index..index, children);
        self.open.push(Opened { group, index, outside, kids });
        Ok(())
    }

    /// 合起最裡面一層，回傳群組 id；裡面全刪掉時沒有群組可以回傳。
    pub fn close_group(&mut self) -> Option<String> {
        let o = self.open.pop()?;
        o.fold(&mut self.nodes);
        self.get(&o.group.id).map(|n| n.id().to_owned())
    }

    pub fn close_groups(&mut self) {
        while !self.open.is_empty() {
            self.close_group();
        }
    }

    pub fn group_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub(crate) fn opened_groups(&self) -> impl Iterator<Item = &GroupNode> {
        self.open.iter().map(|o| &o.group)
    }

    /// 打開中的群組，由外到內：(id, 名稱)。
    pub fn open_path(&self) -> Vec<(String, String)> {
        self.open.iter().map(|o| (o.group.id.clone(), o.group.name.clone())).collect()
    }

    /// 這個最上層物件現在能不能編輯；沒打開群組時都可以。
    pub fn in_open_group(&self, top_id: &str) -> bool {
        self.open.last().is_none_or(|o| !o.outside.contains(top_id))
    }

    /// 合起來的文件內容。
    pub fn closed(&self) -> Cow<'_, Doc> {
        if self.open.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut doc = self.clone();
        doc.close_groups();
        Cow::Owned(doc)
    }

    /// 存檔與復原紀錄用的物件樹。
    pub(crate) fn closed_nodes(&self) -> Vec<SceneNode> {
        let mut nodes = self.nodes.clone();
        for o in self.open.iter().rev() {
            o.fold(&mut nodes);
        }
        nodes
    }
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
