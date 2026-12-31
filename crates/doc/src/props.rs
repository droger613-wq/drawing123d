//! 自訂屬性：在物件上填「名稱＝值」，匯出後遊戲程式讀得到。值一律是文字。

use crate::{Doc, SceneNode};
use geom::anim::AnimTarget;
use geom::interact::object_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prop {
    pub name: String,
    pub value: String,
}

const MOST: usize = 32;
const NAME_LEN: usize = 40;
const VALUE_LEN: usize = 200;

/// 名稱去掉頭尾空白後檢查。
fn checked(mut props: Vec<Prop>) -> Result<Vec<Prop>, String> {
    props.iter_mut().for_each(|p| p.name = p.name.trim().to_owned());
    let repeated = |i: usize| props[..i].iter().any(|p| p.name == props[i].name);
    if (0..props.len()).any(|i| props[i].name.is_empty() || repeated(i)) {
        return Err("自訂屬性的名稱不能空白，也不能重複".into());
    }
    let long = |p: &Prop| p.name.chars().count() > NAME_LEN || p.value.chars().count() > VALUE_LEN;
    if props.len() > MOST || props.iter().any(long) {
        return Err("自訂屬性最多 32 個，名稱最多 40 字，值最多 200 字".into());
    }
    Ok(props)
}

fn any_props(nodes: &[SceneNode]) -> bool {
    nodes.iter().any(|n| {
        let inside = if let SceneNode::Group(g) = n { any_props(&g.children) } else { false };
        inside || !n.props().is_empty()
    })
}

impl SceneNode {
    pub fn props(&self) -> &[Prop] {
        match self {
            Self::Solid(s) => &s.props,
            Self::Group(g) => &g.props,
            Self::Assembly(a) => &a.props,
            Self::Instance(i) => &i.props,
            Self::Sketch(_) => &[],
        }
    }

    /// 草圖不會匯出，沒有自訂屬性。
    fn props_mut(&mut self) -> Option<&mut Vec<Prop>> {
        match self {
            Self::Solid(s) => Some(&mut s.props),
            Self::Group(g) => Some(&mut g.props),
            Self::Assembly(a) => Some(&mut a.props),
            Self::Instance(i) => Some(&mut i.props),
            Self::Sketch(_) => None,
        }
    }
}

impl Doc {
    /// 換掉一個物件的全部自訂屬性；群組裡的物件也可以。
    pub fn set_props(&mut self, id: &str, props: Vec<Prop>) -> Result<(), String> {
        let props = checked(props)?;
        let node = self.find_mut(id).ok_or("找不到目標物體")?;
        *node.props_mut().ok_or("草圖不能加自訂屬性")? = props;
        Ok(())
    }

    /// 寫進模型檔的物件資料：編號、名稱與自訂屬性。
    pub(crate) fn object_extras(&self, target: &AnimTarget, name: &str) -> Value {
        let mut out = json!({ "id": object_id(target), "name": name });
        let node = if let AnimTarget::Node { id } = target { self.find(id) } else { None };
        let props = node.map_or(&[][..], SceneNode::props);
        if !props.is_empty() {
            out["props"] = props.iter().map(|p| (p.name.clone(), json!(p.value))).collect();
        }
        out
    }

    /// 有場景用到自訂屬性。
    pub(crate) fn has_props(&self) -> bool {
        self.scene_nodes().any(any_props)
    }
}

#[cfg(test)]
#[path = "props_tests.rs"]
mod tests;
