//! 圖紙：一個場景可以有很多張，各排平面／立面／剖面視圖，之後出圖用。
//!
//! 視圖只記種類、紙上位置（mm）與可選的個別比例，引用同場景的樓層／剖面；
//! 圖紙本身記紙張、方向、比例與標題欄文字。

use crate::{Doc, SectionView, Storeys, is_false, new_id};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const NAME_LEN: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    A4,
    A3,
    A2,
    A1,
}

impl Paper {
    /// 紙張尺寸（mm，寬×高）；橫式交換寬高。
    pub fn size_mm(self, landscape: bool) -> [f64; 2] {
        let [w, h] = match self {
            Paper::A4 => [210.0, 297.0],
            Paper::A3 => [297.0, 420.0],
            Paper::A2 => [420.0, 594.0],
            Paper::A1 => [594.0, 841.0],
        };
        if landscape { [h, w] } else { [w, h] }
    }

    pub fn label(self) -> &'static str {
        match self {
            Paper::A4 => "A4",
            Paper::A3 => "A3",
            Paper::A2 => "A2",
            Paper::A1 => "A1",
        }
    }
}

/// 立面方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SheetDir {
    Front,
    Back,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SheetViewKind {
    /// 平面圖；`storey_id` 有值時只畫那一層，沒有時畫全部。
    Plan {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        storey_id: Option<String>,
    },
    Elevation { dir: SheetDir },
    /// 剖面圖，引用同場景存檔的剖面。
    Section { section_id: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetView {
    pub id: String,
    pub kind: SheetViewKind,
    /// 紙上位置（mm）。
    pub pos: [f64; 2],
    /// 個別比例分母；沒有時用圖紙的比例。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_den: Option<f64>,
}

impl SheetView {
    /// 新視圖，id 留空，加入圖紙時發號。
    pub fn new(kind: SheetViewKind, pos: [f64; 2], scale_den: Option<f64>) -> Self {
        Self { id: String::new(), kind, pos, scale_den }
    }
}

/// 圖紙尺寸：綁一個視圖，`a`／`b` 是相對視圖左下角的紙上座標（mm），
/// 視圖拖動時尺寸跟著走；`offset` 是尺寸線沿法向偏移（mm，正負決定側邊）。
/// 顯示文字不存：出圖時以紙上距離 × 視圖比例算實際長度（mm）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetDim {
    pub id: String,
    pub view_id: String,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub offset: f64,
}

impl SheetDim {
    /// 新尺寸，id 留空，加入圖紙時發號。
    pub fn new(view_id: String, a: [f64; 2], b: [f64; 2], offset: f64) -> Self {
        Self { id: String::new(), view_id, a, b, offset }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub id: String,
    pub name: String,
    pub paper: Paper,
    #[serde(default, skip_serializing_if = "is_false")]
    pub landscape: bool,
    /// 比例分母（50 表示 1:50）。
    pub scale_den: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<SheetView>,
    /// 尺寸（版號 22 才有）；空時不寫入，舊檔照開。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dims: Vec<SheetDim>,
}

fn good_scale(scale_den: f64) -> bool {
    scale_den.is_finite() && scale_den > 0.0
}

fn check_scale(scale_den: f64) -> Result<(), String> {
    if good_scale(scale_den) { Ok(()) } else { Err("圖紙比例必須是正數".into()) }
}

fn check_title(text: &str) -> Result<(), String> {
    if text.chars().count() <= NAME_LEN { Ok(()) } else { Err("圖紙標題最多 60 字".into()) }
}

/// 視圖引用的樓層／剖面要在同一個場景裡。
fn check_refs(kind: &SheetViewKind, sections: &[SectionView], storeys: &Storeys) -> Result<(), String> {
    match kind {
        SheetViewKind::Plan { storey_id: Some(id) } if storeys.list().iter().all(|s| &s.id != id) => {
            Err("圖紙引用的樓層不存在".into())
        }
        SheetViewKind::Section { section_id } if sections.iter().all(|s| &s.id != section_id) => {
            Err("圖紙引用的剖面不存在".into())
        }
        _ => Ok(()),
    }
}

fn check_view(view: &SheetView, sections: &[SectionView], storeys: &Storeys) -> Result<(), String> {
    if !view.pos.iter().all(|v| v.is_finite()) {
        return Err("圖紙位置必須是有限數值".into());
    }
    if let Some(scale_den) = view.scale_den {
        check_scale(scale_den)?;
    }
    check_refs(&view.kind, sections, storeys)
}

fn check_dim(sheet: &Sheet, dim: &SheetDim) -> Result<(), String> {
    if sheet.views.iter().all(|v| v.id != dim.view_id) {
        return Err("找不到這個圖紙視圖".into());
    }
    let finite = dim.a.iter().chain(&dim.b).all(|v| v.is_finite()) && dim.offset.is_finite();
    let apart = (dim.b[0] - dim.a[0]).hypot(dim.b[1] - dim.a[1]) > 1e-9;
    if finite && apart { Ok(()) } else { Err("圖紙尺寸的兩點不能重合，數值必須是有限數值".into()) }
}

/// 讀檔時的檢查：id 與名稱不重複、比例／位置／標題合理、引用存在。
pub(crate) fn check_sheets(list: &[Sheet], sections: &[SectionView], storeys: &Storeys) -> Result<(), String> {
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    for sheet in list {
        let name = sheet.name.trim();
        let good = !sheet.id.is_empty()
            && ids.insert(sheet.id.as_str())
            && !name.is_empty()
            && name.chars().count() <= NAME_LEN
            && names.insert(name)
            && good_scale(sheet.scale_den)
            && sheet.title.chars().count() <= NAME_LEN
            && sheet.subtitle.chars().count() <= NAME_LEN;
        if !good {
            return Err("檔案裡的圖紙清單不正確".into());
        }
        for view in &sheet.views {
            let good = !view.id.is_empty()
                && ids.insert(view.id.as_str())
                && view.pos.iter().all(|v| v.is_finite())
                && view.scale_den.is_none_or(good_scale);
            if !good {
                return Err("檔案裡的圖紙清單不正確".into());
            }
        }
        for dim in &sheet.dims {
            if !dim.id.is_empty() && ids.insert(dim.id.as_str()) && check_dim(sheet, dim).is_ok() {
                continue;
            }
            return Err("檔案裡的圖紙清單不正確".into());
        }
    }
    list.iter().flat_map(|s| &s.views).try_for_each(|v| check_refs(&v.kind, sections, storeys))
}

/// 發一個沒被用過的 id 並記進 `taken`。
fn unused_id(prefix: &str, taken: &mut HashSet<String>) -> String {
    loop {
        let id = new_id(prefix);
        if taken.insert(id.clone()) {
            return id;
        }
    }
}

/// 視圖 id 空的或撞到已有的就換新號，之後移除視圖才不會找錯。
fn settle_view_id(view: &mut SheetView, taken: &mut HashSet<String>) {
    if view.id.is_empty() || taken.contains(&view.id) {
        view.id = unused_id("view", taken);
    } else {
        taken.insert(view.id.clone());
    }
}

impl Doc {
    /// 目前場景的圖紙，依建立順序。
    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    /// 任一場景有圖紙。
    pub(crate) fn has_sheets(&self) -> bool {
        !self.sheets.is_empty() || self.scenes.parked().any(|c| !c.sheets.is_empty())
    }

    /// 任一場景的圖紙有尺寸（版號 22 才認得）。
    pub(crate) fn has_sheet_dims(&self) -> bool {
        self.sheets.iter().any(|s| !s.dims.is_empty())
            || self.scenes.parked().any(|c| c.sheets.iter().any(|s| !s.dims.is_empty()))
    }

    fn sheet_index(&self, id: &str) -> Result<usize, String> {
        self.sheets.iter().position(|s| s.id == id).ok_or_else(|| "找不到這張圖紙".into())
    }

    fn check_sheet_name(&self, name: &str, own: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_LEN {
            return Err("圖紙的名稱不能空白，最多 60 字".into());
        }
        if self.sheets.iter().any(|s| s.name == name && Some(s.id.as_str()) != own) {
            return Err("已經有同名的圖紙".into());
        }
        Ok(name.to_owned())
    }

    /// 目前場景全部圖紙與視圖用過的 id。
    fn sheet_ids(&self) -> HashSet<String> {
        self.sheets.iter().flat_map(|s| std::iter::once(&s.id).chain(s.views.iter().map(|v| &v.id)).chain(s.dims.iter().map(|d| &d.id))).cloned().collect()
    }

    /// 新增一張圖紙；沒給名稱就自動編號。先全部驗證再落筆，失敗不留痕。回傳新圖紙的 id。
    #[allow(clippy::too_many_arguments)]
    pub fn add_sheet(
        &mut self,
        name: Option<&str>,
        paper: Paper,
        landscape: bool,
        scale_den: f64,
        title: &str,
        subtitle: &str,
        mut views: Vec<SheetView>,
    ) -> Result<String, String> {
        let name = match name {
            Some(n) => self.check_sheet_name(n, None)?,
            None => (1..)
                .map(|n| format!("圖紙 {n}"))
                .find(|n| self.sheets.iter().all(|s| s.name != *n))
                .unwrap_or_default(),
        };
        check_scale(scale_den)?;
        check_title(title)?;
        check_title(subtitle)?;
        for view in &views {
            check_view(view, &self.sections, &self.storeys)?;
        }
        let mut taken = self.sheet_ids();
        taken.extend(views.iter().map(|v| v.id.clone()).filter(|id| !id.is_empty()));
        let id = unused_id("sheet", &mut taken);
        let mut taken = self.sheet_ids();
        taken.insert(id.clone());
        for view in &mut views {
            settle_view_id(view, &mut taken);
        }
        let sheet = Sheet {
            id: id.clone(),
            name,
            paper,
            landscape,
            scale_den,
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            views,
            dims: Vec::new(),
        };
        self.sheets.push(sheet);
        Ok(id)
    }

    /// 改圖紙的名稱／紙張／方向／比例／標題；沒給的維持原值。先全部驗證再寫入，失敗不留痕。
    #[allow(clippy::too_many_arguments)]
    pub fn update_sheet(
        &mut self,
        id: &str,
        name: Option<&str>,
        paper: Option<Paper>,
        landscape: Option<bool>,
        scale_den: Option<f64>,
        title: Option<&str>,
        subtitle: Option<&str>,
    ) -> Result<(), String> {
        let i = self.sheet_index(id)?;
        let name = name.map(|n| self.check_sheet_name(n, Some(id))).transpose()?;
        if let Some(scale_den) = scale_den {
            check_scale(scale_den)?;
        }
        if let Some(title) = title {
            check_title(title)?;
        }
        if let Some(subtitle) = subtitle {
            check_title(subtitle)?;
        }
        let sheet = &mut self.sheets[i];
        if let Some(name) = name {
            sheet.name = name;
        }
        if let Some(paper) = paper {
            sheet.paper = paper;
        }
        if let Some(landscape) = landscape {
            sheet.landscape = landscape;
        }
        if let Some(scale_den) = scale_den {
            sheet.scale_den = scale_den;
        }
        if let Some(title) = title {
            sheet.title = title.to_owned();
        }
        if let Some(subtitle) = subtitle {
            sheet.subtitle = subtitle.to_owned();
        }
        Ok(())
    }

    /// 在圖紙上加一個視圖；id 空的或撞到已有的就發新號。回傳視圖的 id。
    pub fn add_sheet_view(&mut self, id: &str, mut view: SheetView) -> Result<String, String> {
        let i = self.sheet_index(id)?;
        check_view(&view, &self.sections, &self.storeys)?;
        settle_view_id(&mut view, &mut self.sheet_ids());
        let view_id = view.id.clone();
        self.sheets[i].views.push(view);
        Ok(view_id)
    }

    pub fn remove_sheet_view(&mut self, id: &str, view_id: &str) -> Result<(), String> {
        let i = self.sheet_index(id)?;
        let j = self.sheets[i]
            .views
            .iter()
            .position(|v| v.id == view_id)
            .ok_or_else(|| "找不到這個圖紙視圖".to_string())?;
        self.sheets[i].views.remove(j);
        self.sheets[i].dims.retain(|d| d.view_id != view_id);
        Ok(())
    }

    /// 拖曳放開時改視圖紙上位置（單筆 Undo 由 session 保證）。
    pub fn move_sheet_view(&mut self, id: &str, view_id: &str, pos: [f64; 2]) -> Result<(), String> {
        if !pos.iter().all(|v| v.is_finite()) {
            return Err("圖紙位置必須是有限數值".into());
        }
        let i = self.sheet_index(id)?;
        let view = self.sheets[i].views.iter_mut().find(|v| v.id == view_id)
            .ok_or_else(|| "找不到這個圖紙視圖".to_string())?;
        view.pos = pos;
        Ok(())
    }

    /// 在圖紙上加一個尺寸；id 空的或撞到已有的就發新號。回傳尺寸的 id。
    pub fn add_sheet_dim(&mut self, id: &str, mut dim: SheetDim) -> Result<String, String> {
        let i = self.sheet_index(id)?;
        check_dim(&self.sheets[i], &dim)?;
        let mut taken = self.sheet_ids();
        if dim.id.is_empty() || taken.contains(&dim.id) {
            dim.id = unused_id("dim", &mut taken);
        }
        let dim_id = dim.id.clone();
        self.sheets[i].dims.push(dim);
        Ok(dim_id)
    }

    pub fn update_sheet_dim_offset(&mut self, id: &str, dim_id: &str, offset: f64) -> Result<(), String> {
        if !offset.is_finite() {
            return Err("圖紙尺寸的兩點不能重合，數值必須是有限數值".into());
        }
        let i = self.sheet_index(id)?;
        let dim = self.sheets[i].dims.iter_mut().find(|d| d.id == dim_id)
            .ok_or_else(|| "找不到這個圖紙尺寸".to_string())?;
        dim.offset = offset;
        Ok(())
    }

    pub fn remove_sheet_dim(&mut self, id: &str, dim_id: &str) -> Result<(), String> {
        let i = self.sheet_index(id)?;
        let j = self.sheets[i].dims.iter().position(|d| d.id == dim_id)
            .ok_or_else(|| "找不到這個圖紙尺寸".to_string())?;
        self.sheets[i].dims.remove(j);
        Ok(())
    }

    pub fn delete_sheet(&mut self, id: &str) -> Result<(), String> {
        let i = self.sheet_index(id)?;
        self.sheets.remove(i);
        Ok(())
    }
}

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;
