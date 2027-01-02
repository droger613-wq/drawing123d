//! 存檔的剖面：一個場景可以有很多個，各記軸向與位置，點選就回到那個剖面。
//!
//! 只記剖面平面（軸向 0=X、1=Y、2=Z 與沿該軸的位置 mm），不記物件；
//! 之後圖紙排版（平面／立面／剖面圖）也從這份清單取用。

use crate::{Doc, new_id};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NAME_LEN: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionView {
    pub id: String,
    pub name: String,
    /// 剖面軸向：0=X、1=Y、2=Z（平面垂直這個軸）。
    pub axis: usize,
    /// 沿軸向的位置（mm，世界座標）。
    pub offset: f64,
}

/// 讀檔時的檢查：id 與名稱不重複、軸向與位置合理。
pub(crate) fn check_sections(list: &[SectionView]) -> Result<(), String> {
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    let good = |s: &SectionView| {
        !s.id.is_empty()
            && !s.name.trim().is_empty()
            && s.name.chars().count() <= NAME_LEN
            && s.axis <= 2
            && s.offset.is_finite()
    };
    if !list.iter().all(|s| good(s) && ids.insert(&s.id) && names.insert(&s.name)) {
        return Err("檔案裡的剖面清單不正確".into());
    }
    Ok(())
}

fn check_axis(axis: usize) -> Result<usize, String> {
    if axis <= 2 { Ok(axis) } else { Err("剖面軸向只能是 X、Y 或 Z".into()) }
}

fn check_offset(offset: f64) -> Result<f64, String> {
    if offset.is_finite() { Ok(offset) } else { Err("剖面位置必須是有限數值".into()) }
}

impl Doc {
    /// 目前場景存檔的剖面，依建立順序。
    pub fn sections(&self) -> &[SectionView] {
        &self.sections
    }

    /// 任一場景有存檔的剖面。
    pub(crate) fn has_sections(&self) -> bool {
        !self.sections.is_empty() || self.scenes.parked().any(|c| !c.sections.is_empty())
    }

    fn section_index(&self, id: &str) -> Result<usize, String> {
        self.sections.iter().position(|s| s.id == id).ok_or_else(|| "找不到這個剖面".into())
    }

    fn check_section_name(&self, name: &str, own: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_LEN {
            return Err("剖面的名稱不能空白，最多 60 字".into());
        }
        if self.sections.iter().any(|s| s.name == name && Some(s.id.as_str()) != own) {
            return Err("已經有同名的剖面".into());
        }
        Ok(name.to_owned())
    }

    /// 儲存一個剖面；沒給名稱就自動編號。回傳新剖面的 id。
    pub fn add_section(&mut self, name: Option<&str>, axis: usize, offset: f64) -> Result<String, String> {
        let name = match name {
            Some(n) => self.check_section_name(n, None)?,
            None => (1..)
                .map(|n| format!("剖面 {n}"))
                .find(|n| self.sections.iter().all(|s| s.name != *n))
                .unwrap_or_default(),
        };
        let view = SectionView { id: new_id("sec"), name, axis: check_axis(axis)?, offset: check_offset(offset)? };
        let id = view.id.clone();
        self.sections.push(view);
        Ok(id)
    }

    pub fn rename_section(&mut self, id: &str, name: &str) -> Result<(), String> {
        let i = self.section_index(id)?;
        self.sections[i].name = self.check_section_name(name, Some(id))?;
        Ok(())
    }

    /// 改剖面的軸向或位置；沒給的維持原值。先全部驗證再寫入，失敗不留痕。
    pub fn update_section(&mut self, id: &str, axis: Option<usize>, offset: Option<f64>) -> Result<(), String> {
        let i = self.section_index(id)?;
        let axis = axis.map(check_axis).transpose()?;
        let offset = offset.map(check_offset).transpose()?;
        if let Some(axis) = axis {
            self.sections[i].axis = axis;
        }
        if let Some(offset) = offset {
            self.sections[i].offset = offset;
        }
        Ok(())
    }

    pub fn delete_section(&mut self, id: &str) -> Result<(), String> {
        let i = self.section_index(id)?;
        let used = self
            .sheets
            .iter()
            .flat_map(|s| &s.views)
            .any(|v| matches!(&v.kind, crate::SheetViewKind::Section { section_id } if section_id == id));
        if used {
            return Err("這個剖面被圖紙使用，請先從圖紙移除".into());
        }
        self.sections.remove(i);
        Ok(())
    }
}

#[cfg(test)]
#[path = "section_view_tests.rs"]
mod tests;
