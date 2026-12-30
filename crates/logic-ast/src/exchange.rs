//! 和別的 Blockly 或別的專案交換積木。
//!
//! 積木以編號指定物件，換到別的專案可能剛好是另一個物件，所以匯出時一起記下名稱，
//! 匯入時編號與名稱都相同才沿用，否則改找同名的，找不到就留空讓使用者重選。

use crate::catalog::{FieldKind, Shape};
use crate::edit::{position, set_position};
use crate::functions::same_name;
use crate::{Block, LoadError, Stack, Workspace, xml};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// 匯出檔裡記名稱的地方；Blockly 會略過它不認得的項目。
const KEY: &str = "d123";

/// 編號與名稱的對照。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub objects: BTreeMap<String, String>,
    pub nodes: BTreeMap<String, String>,
    pub clips: BTreeMap<String, String>,
    pub shots: BTreeMap<String, String>,
    pub zones: BTreeMap<String, String>,
    pub entries: BTreeMap<String, String>,
}

impl Names {
    fn list(&self, kind: &FieldKind) -> Option<&BTreeMap<String, String>> {
        match kind {
            FieldKind::Object | FieldKind::Target => Some(&self.objects),
            FieldKind::Node | FieldKind::Path => Some(&self.nodes),
            FieldKind::Clip => Some(&self.clips),
            FieldKind::Shot => Some(&self.shots),
            FieldKind::Zone => Some(&self.zones),
            FieldKind::Entry => Some(&self.entries),
            _ => None,
        }
    }

    fn read(v: &Value) -> Self {
        let list = |key: &str| {
            let all = v.get(key).and_then(Value::as_object).into_iter().flatten();
            all.filter_map(|(id, name)| Some((id.clone(), name.as_str()?.to_owned()))).collect()
        };
        Self {
            objects: list("objects"),
            nodes: list("nodes"),
            clips: list("clips"),
            shots: list("shots"),
            zones: list("zones"),
            entries: list("entries"),
        }
    }
}

impl Workspace {
    /// 讀別處來的檔案：Blockly 的 JSON、舊的 XML，或單獨一塊積木的 JSON。
    pub fn read_any(text: &str) -> Result<Self, LoadError> {
        let text = text.trim_start_matches('\u{feff}').trim();
        if text.starts_with('<') {
            return xml::read(text);
        }
        let wrap = |list: &str| Self::from_json(&format!("{{\"blocks\":{{\"blocks\":{list}}}}}"));
        let mut out = if text.starts_with('[') { wrap(text)? } else { Self::from_json(text)? };
        if out.stacks.is_empty() && out.extra.get("type").is_some_and(Value::is_string) {
            out = wrap(&format!("[{text}]"))?;
        }
        out.each_block(&mut |b| {
            let Some(Value::String(old)) = b.extra.get("extraState") else { return };
            if let Some(state) = xml::state_from_text(&b.kind, old) {
                b.extra.insert("extraState".into(), state);
            }
        });
        Ok(out)
    }

    /// 給別的 Blockly 或別的專案用的檔案，附上用到的物件、節點與段落的名稱。
    pub fn export(&self, names: &Names) -> String {
        let mut used: BTreeMap<&str, Map<String, Value>> = BTreeMap::new();
        for b in self.blocks() {
            for f in b.def().map(|d| d.fields.as_slice()).unwrap_or_default() {
                let id = b.text(&f.name);
                let Some(name) = names.list(&f.kind).and_then(|l| l.get(id)) else { continue };
                let key = match f.kind {
                    FieldKind::Object | FieldKind::Target => "objects",
                    FieldKind::Clip => "clips",
                    FieldKind::Shot => "shots",
                    FieldKind::Zone => "zones",
                    FieldKind::Entry => "entries",
                    _ => "nodes",
                };
                used.entry(key).or_default().insert(id.to_owned(), name.as_str().into());
            }
        }
        let mut out = self.clone();
        out.extra.insert(KEY.into(), json!(used));
        out.to_json()
    }

    /// 依名稱對應到這個專案的物件、節點與段落；回傳有幾個欄位要重新選。
    /// 檔案沒有記名稱時照原來的編號。
    pub fn relink(&mut self, now: &Names) -> usize {
        let Some(was) = self.extra.remove(KEY).map(|v| Names::read(&v)) else { return 0 };
        let mut lost = 0;
        self.each_block(&mut |b| {
            for f in b.def().map(|d| d.fields.as_slice()).unwrap_or_default() {
                let id = b.text(&f.name).to_owned();
                let (Some(was), Some(now)) = (was.list(&f.kind), now.list(&f.kind)) else { continue };
                let name = was.get(&id);
                if id.is_empty() || name.is_some() && now.get(&id) == name {
                    continue;
                }
                let mut same = now.iter().filter(|(_, n)| Some(*n) == name);
                let found = same.next().filter(|_| same.next().is_none());
                lost += usize::from(found.is_none());
                b.set_text(&f.name, found.map_or("", |(id, _)| id.as_str()));
            }
        });
        lost
    }

    /// 一般的 Blockly 程式沒有事件，由上到下直接執行；接在一塊「開始時」下面才會在這裡執行。
    /// 有事件，或有不認得的積木開頭（可能是別家的事件）時不改。
    pub fn add_start(&mut self) -> bool {
        let shapes: Option<Vec<Shape>> = self.stacks.iter().filter_map(|s| s.first()).map(Block::shape).collect();
        let Some(shapes) = shapes else { return false };
        if shapes.contains(&Shape::Event) || !shapes.contains(&Shape::Statement) {
            return false;
        }
        let Some(start) = Block::create("d123_on_start", &mut self.fresh_ids()) else { return false };
        let is_loose = |s: &Stack| s.first().and_then(Block::shape) == Some(Shape::Statement);
        let (mut loose, rest): (Vec<Stack>, Vec<Stack>) = std::mem::take(&mut self.stacks).into_iter().partition(is_loose);
        // Blockly 的執行順序：由上到下，高度相近的先左後右
        let score = |s: &Stack| position(s.first()).map_or(0.0, |(x, y)| y + x * 3f64.to_radians().sin());
        loose.sort_by(|a, b| score(a).total_cmp(&score(b)));
        let mut all = vec![start];
        let at = loose.first().and_then(|s| position(s.first())).unwrap_or_default();
        set_position(&mut all[0], Some(at));
        self.stacks = rest;
        for mut s in loose {
            if all.last().is_some_and(Block::is_last) {
                self.stacks.push(s);
                continue;
            }
            set_position(&mut s[0], None);
            all.append(&mut s);
        }
        self.stacks.insert(0, all);
        true
    }

    /// 這裡沒有的積木（種類, 數量）；會保留，但不能執行。
    pub fn unknown_kinds(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for b in self.blocks().into_iter().filter(|b| b.def().is_none()) {
            *out.entry(b.kind.clone()).or_default() += 1;
        }
        out
    }

    /// 讓 `other` 可以放進來：同名的變數共用，重複的積木編號換新，同名的函式加上數字。
    pub fn adopt(&self, other: &mut Self) {
        let mut both = self.clone();
        both.stacks.extend(other.stacks.iter().cloned());
        both.variables.extend(other.variables.iter().cloned());
        let mut fresh = both.fresh_ids();
        let mut vars: HashMap<String, String> = HashMap::new();
        for v in &mut other.variables {
            let id = match self.variables.iter().find(|x| same_name(&x.name, &v.name)) {
                Some(x) => x.id.clone(),
                None if self.variables.iter().any(|x| x.id == v.id) => fresh(),
                None => continue,
            };
            vars.insert(std::mem::replace(&mut v.id, id.clone()), id);
        }
        let mut used: HashSet<String> = self.blocks().iter().map(|b| b.id.clone()).collect();
        other.each_block(&mut |b| {
            if let Some(to) = b.variable().and_then(|v| vars.get(v)).cloned() {
                let from = b.variable().unwrap_or_default().to_owned();
                b.swap_variable(&from, &to);
            }
            b.swap_params(&vars);
            if !used.insert(b.id.clone()) {
                b.id = fresh();
                used.insert(b.id.clone());
            }
        });
        let taken = self.functions();
        for f in other.functions() {
            let free = |n: &str| both.functions().iter().all(|x| !same_name(&x.name, n));
            if taken.iter().any(|x| same_name(&x.name, &f.name)) {
                let name = (2..).map(|i| format!("{} {i}", f.name)).find(|n| free(n)).unwrap_or_default();
                other.rename_function(&f.block, &name);
            }
        }
    }

    /// 放進另一份積木，保留它的位置。
    pub fn absorb(&mut self, mut other: Self) {
        self.adopt(&mut other);
        for v in other.variables {
            if self.variables.iter().all(|x| x.id != v.id) {
                self.variables.push(v);
            }
        }
        self.stacks.append(&mut other.stacks);
        if let Some(Value::Array(notes)) = other.extra.remove("workspaceComments") {
            match self.extra.entry("workspaceComments").or_insert_with(|| json!([])) {
                Value::Array(list) => list.extend(notes),
                other => *other = notes.into(),
            }
        }
    }

    fn each_block(&mut self, f: &mut dyn FnMut(&mut Block)) {
        self.stacks.iter_mut().flatten().for_each(|b| b.each_mut(f));
    }
}
