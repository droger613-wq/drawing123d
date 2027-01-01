//! 轉換前的大小檢查：SketchUp 元件可以層層巢狀重複擺放（同一個定義被放
//! 很多次），展開後的數量可能是檔案大小的指數倍。這裡依定義記憶化走訪，
//! 時間與定義數成正比，不展開也不配置網格。

use std::collections::{HashMap, HashSet};

use openskp::{Definition, EntityId, SkpModel};

/// 元件巢狀層數上限（與 OpenSKP 自己的上限相同）。
const MAX_DEPTH: usize = 256;

/// 展開後（隱藏的不算）的總量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    /// 群組／元件擺放數（巢狀的逐一展開計算）。
    pub placements: u64,
    /// 面數（每個擺放裡的面都算一次）。
    pub faces: u64,
    /// 略過的隱藏擺放（每個定義只算一次，當提示用）。
    pub hidden: u64,
}

/// `with_off_tags`：關著的標記上的擺放也算。
pub(super) fn expanded_counts(model: &SkpModel, with_off_tags: bool) -> Result<Counts, String> {
    let hidden_layers: HashSet<&str> = model
        .layers
        .iter()
        .filter(|l| l.hidden && !with_off_tags)
        .map(|l| l.name.as_str())
        .collect();
    let mut walker = Walker {
        model,
        hidden_layers,
        memo: HashMap::new(),
        active: Vec::new(),
        hidden: 0,
    };
    let (placements, faces) = walker.definition(model.root())?;
    Ok(Counts {
        placements,
        faces,
        hidden: walker.hidden,
    })
}

struct Walker<'a> {
    model: &'a SkpModel,
    hidden_layers: HashSet<&'a str>,
    memo: HashMap<EntityId, (u64, u64)>,
    active: Vec<EntityId>,
    hidden: u64,
}

impl<'a> Walker<'a> {
    /// 回傳（擺放數, 面數），含這個定義自己的面。
    fn definition(&mut self, def: &'a Definition) -> Result<(u64, u64), String> {
        let model = self.model;
        let mut placements = 0u64;
        let mut faces = def.faces.len() as u64;
        for inst in &def.instances {
            let on_hidden_tag =
                !inst.layer.is_empty() && self.hidden_layers.contains(inst.layer.as_str());
            if inst.hidden || on_hidden_tag {
                self.hidden += 1;
                continue;
            }
            placements = placements.saturating_add(1);
            let Some(id) = inst.ref_idx else { continue };
            let Some(child) = model.definitions.get(&id) else {
                continue;
            };
            let (p, f) = match self.memo.get(&id) {
                Some(&c) => c,
                None => {
                    if self.active.contains(&id) {
                        return Err("SKP 的元件互相包含（循環），無法匯入".into());
                    }
                    if self.active.len() >= MAX_DEPTH {
                        return Err(format!("SKP 的元件巢狀超過 {MAX_DEPTH} 層，無法匯入"));
                    }
                    self.active.push(id);
                    let c = self.definition(child)?;
                    self.active.pop();
                    self.memo.insert(id, c);
                    c
                }
            };
            placements = placements.saturating_add(p);
            faces = faces.saturating_add(f);
        }
        Ok((placements, faces))
    }
}
