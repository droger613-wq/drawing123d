//! 積木上顯示的文字：句子取自語系檔，物件、節點、段落用名稱顯示。

use crate::interact::target_name;
use doc::{Doc, logic_axes, logic_object};
use geom::anim::{AnimScene, AnimTarget};
use i18n::I18n;
use logic_ast::{Block, FieldDef, FieldKind, InputDef, Names, References, Workspace, inputs_of, option_key, REFS};
use std::collections::BTreeMap;

pub(crate) struct NodeInfo {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) target: AnimTarget,
    pub(crate) axes: Vec<&'static str>,
    /// 沿路徑移動；數值是路徑長度。
    pub(crate) path: bool,
}

/// 文件裡積木可以用的東西與名稱；文件改變才重建。
pub(crate) struct Lookup {
    pub(crate) refs: References,
    objects: BTreeMap<String, String>,
    pub(crate) nodes: Vec<NodeInfo>,
    clips: Vec<(String, String)>,
    shots: Vec<(String, String)>,
    zones: Vec<(String, String)>,
    /// 目的地（寫法, 名稱），照場景與入口的順序。
    entries: Vec<(String, String)>,
}

impl Lookup {
    /// `first` 是還沒取名的場景要顯示的名稱。
    pub(crate) fn new(doc: &Doc, scene: &AnimScene, first: &str) -> Self {
        let refs = doc.logic_references();
        let nodes = doc.interact.nodes.iter().map(|n| NodeInfo {
            id: n.id.clone(),
            name: target_name(scene, &n.target),
            target: n.target.clone(),
            axes: logic_axes(n),
            path: refs.paths.contains(&n.id),
        });
        Self {
            objects: scene.nodes.keys().map(|t| (logic_object(t), target_name(scene, t))).collect(),
            nodes: nodes.collect(),
            clips: doc.anim_clips.iter().map(|c| (c.id.clone(), c.name.clone())).collect(),
            shots: doc.interact.camera.shots.iter().map(|s| (s.id.clone(), s.name.clone())).collect(),
            zones: doc.interact.places.zones.iter().map(|z| (z.id.clone(), z.name.clone())).collect(),
            entries: destination_names(doc, first),
            refs,
        }
    }

    /// 動畫段落（編號, 名稱）。
    pub(crate) fn clips(&self) -> &[(String, String)] {
        &self.clips
    }

    /// 鏡頭（編號, 名稱），照清單順序。
    pub(crate) fn shots(&self) -> &[(String, String)] {
        &self.shots
    }

    /// 觸發區（編號, 名稱）。
    pub(crate) fn zones(&self) -> &[(String, String)] {
        &self.zones
    }

    /// 換場景可以去的地方（寫法, 名稱）。
    pub(crate) fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// 匯出與匯入時對應物件用的名稱。
    pub(crate) fn names(&self) -> Names {
        Names {
            objects: self.objects.clone(),
            nodes: self.nodes.iter().map(|n| (n.id.clone(), n.name.clone())).collect(),
            clips: self.clips.iter().cloned().collect(),
            shots: self.shots.iter().cloned().collect(),
            zones: self.zones.iter().cloned().collect(),
            entries: self.entries.iter().cloned().collect(),
        }
    }

    pub(crate) fn node(&self, id: &str) -> Option<&NodeInfo> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

/// 目的地的名稱：「場景」或「場景 → 入口」。
pub(crate) fn destination_names(doc: &Doc, first: &str) -> Vec<(String, String)> {
    let scene = |id: &str| doc.scenes().get(id).map(|s| s.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(first).to_owned();
    let list = doc.destinations().into_iter();
    list.map(|(key, view, entry)| match entry {
        Some(e) => (key, format!("{} → {}", scene(view.id), e.name)),
        None => (key, scene(view.id)),
    })
    .collect()
}

pub(crate) enum Token<'a> {
    Word(String),
    Field(&'a FieldDef),
    Input(InputDef),
}

pub(crate) struct Words<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) look: &'a Lookup,
    pub(crate) ws: &'a Workspace,
}

impl Words<'_> {
    /// 一塊積木的句子拆成文字、欄位與輸入。
    pub(crate) fn tokens(&self, b: &Block) -> Vec<Token<'static>> {
        let Some(d) = b.def() else {
            return vec![Token::Word(format!("{}（{}）", self.i18n.t("panel.blocks.msg.d123_unknown"), b.kind))];
        };
        let key = format!("panel.blocks.msg.{}", b.label());
        let inputs = inputs_of(b, d);
        let gives = b.kind == "procedures_ifreturn" && inputs.iter().any(|i| i.name == "VALUE");
        let mut text = self.i18n.t(if gives { "panel.blocks.msg.return_value" } else { &key }).to_owned();
        if b.kind == "controls_if" {
            for i in 1..inputs.iter().filter(|i| i.name.starts_with("IF")).count() {
                let more = self.i18n.t("panel.blocks.msg.else_if");
                text += &more.replace("{IF}", &format!("{{IF{i}}}")).replace("{DO}", &format!("{{DO{i}}}"));
            }
            if inputs.iter().any(|i| i.name == "ELSE") {
                text += self.i18n.t("panel.blocks.msg.else");
            }
        }
        if inputs.iter().any(|i| i.name == "DIVISOR") && b.kind == "math_number_property" {
            text += " {DIVISOR}";
        }
        if b.item_count().is_some() {
            inputs.iter().for_each(|i| text += &format!(" {{{}}}", i.name));
        }
        let mut out = Vec::new();
        let mut rest = text.as_str();
        while let Some((word, tail)) = rest.split_once('{') {
            push_word(&mut out, word);
            let Some((name, tail)) = tail.split_once('}') else { break };
            self.function_words(b, name, &inputs, &mut out);
            if let Some(f) = d.fields.iter().find(|f| f.name == name) {
                out.push(Token::Field(f));
            } else if let Some(i) = inputs.iter().find(|i| i.name == name) {
                out.push(Token::Input(i.clone()));
            }
            rest = tail;
        }
        push_word(&mut out, rest);
        out
    }

    /// 函式的句子裡名稱與參數的部分，數量不固定。
    fn function_words(&self, b: &Block, part: &str, inputs: &[InputDef], out: &mut Vec<Token<'static>>) {
        match part {
            "PARAMS" => {
                let params = self.ws.function(b).map(|f| f.params).unwrap_or_default();
                let names: Vec<String> = params.iter().map(|p| short(&p.1)).collect();
                if !names.is_empty() {
                    out.push(Token::Word(format!("({})", names.join(", "))));
                }
            }
            "CALLED" => push_word(out, &short(b.call_name())),
            "ARGS" => {
                for (name, i) in b.call_params().iter().zip(inputs) {
                    push_word(out, &short(name));
                    out.push(Token::Input(i.clone()));
                }
            }
            _ => {}
        }
    }

    /// 欄位目前顯示的文字；還沒選時是提示。
    pub(crate) fn field(&self, b: &Block, f: &FieldDef) -> String {
        let value = b.text(&f.name);
        let named = |name: Option<String>| match name {
            _ if value.is_empty() => self.i18n.t("panel.blocks.choose").to_owned(),
            Some(name) => name,
            None => self.i18n.t("panel.blocks.gone").to_owned(),
        };
        match &f.kind {
            FieldKind::Object => named(self.look.objects.get(value).cloned()),
            FieldKind::Target => named(self.reference(value).or_else(|| self.look.objects.get(value).cloned())),
            FieldKind::Node | FieldKind::Path => named(self.look.node(value).map(|n| n.name.clone())),
            FieldKind::Clip => named(self.look.clips.iter().find(|c| c.0 == value).map(|c| c.1.clone())),
            FieldKind::Shot => named(self.look.shots.iter().find(|s| s.0 == value).map(|s| s.1.clone())),
            FieldKind::Zone => named(self.look.zones.iter().find(|z| z.0 == value).map(|z| z.1.clone())),
            FieldKind::Entry => named(self.look.entries.iter().find(|e| e.0 == value).map(|e| e.1.clone())),
            FieldKind::Variable => {
                named(self.ws.variables.iter().find(|v| v.id == value).map(|v| v.name.clone()))
            }
            FieldKind::Text | FieldKind::Color(_) => value.to_owned(),
            FieldKind::Number { .. } => number_text(b.number(&f.name).unwrap_or(0.0)),
            FieldKind::Choice(options) => match options.iter().find(|o| o.1 == value) {
                Some((label, value)) => self.option(b, f, label, value),
                None => value.to_owned(),
            },
        }
    }

    fn option(&self, b: &Block, f: &FieldDef, label: &str, value: &str) -> String {
        if f.name == "KEY" && value.len() == 1 {
            return value.to_owned();
        }
        // 沿路徑的節點只有一個數值，不是 X 軸
        if f.name == "AXIS" && self.look.node(b.text("NODE")).is_some_and(|n| n.path) {
            return self.i18n.t("panel.blocks.opt.axis_path").to_owned();
        }
        let key = format!("panel.blocks.opt.{}", option_key(label));
        self.i18n.t(&key).to_owned()
    }

    /// 欄位可以選的（值, 顯示文字）。
    pub(crate) fn options(&self, b: &Block, f: &FieldDef) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = match &f.kind {
            FieldKind::Object => self.look.objects.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            FieldKind::Node => self.nodes(|n| !n.axes.is_empty()),
            FieldKind::Path => self.nodes(|n| n.path),
            FieldKind::Clip => return self.look.clips.clone(),
            FieldKind::Shot => return self.look.shots.clone(),
            FieldKind::Zone => return self.look.zones.clone(),
            FieldKind::Entry => return self.look.entries.clone(),
            FieldKind::Variable => {
                return self.ws.variables.iter().map(|v| (v.id.clone(), v.name.clone())).collect();
            }
            FieldKind::Choice(options) => {
                let node = self.look.node(b.text("NODE"));
                let open = |v: &str| f.name != "AXIS" || node.is_none_or(|n| n.axes.contains(&v));
                let list = options.iter().filter(|(_, v)| open(v));
                return list.map(|(label, v)| (v.clone(), self.option(b, f, label, v))).collect();
            }
            FieldKind::Target => self.look.objects.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            FieldKind::Text | FieldKind::Number { .. } | FieldKind::Color(_) => Vec::new(),
        };
        out.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        // 「剛產生的」這些排在最前面
        if f.kind == FieldKind::Target {
            let refs = REFS.iter().filter_map(|r| Some(((*r).to_owned(), self.reference(r)?)));
            out.splice(0..0, refs);
        }
        out
    }

    /// 執行中才知道是哪一個的選項。
    fn reference(&self, value: &str) -> Option<String> {
        let name = value.strip_prefix('@').filter(|_| REFS.contains(&value))?;
        Some(self.i18n.t(&format!("panel.blocks.ref.{name}")).to_owned())
    }

    fn nodes(&self, wanted: impl Fn(&NodeInfo) -> bool) -> Vec<(String, String)> {
        self.look.nodes.iter().filter(|n| wanted(n)).map(|n| (n.id.clone(), n.name.clone())).collect()
    }
}

/// 名稱太長時截斷，積木才不會佔滿畫面。
fn short(name: &str) -> String {
    if name.chars().count() > 18 { name.chars().take(17).chain(['…']).collect() } else { name.to_owned() }
}

fn push_word(out: &mut Vec<Token<'static>>, word: &str) {
    let word = word.trim();
    if !word.is_empty() {
        out.push(Token::Word(word.to_owned()));
    }
}

/// 最多三位小數，不留尾端的 0。
pub(crate) fn number_text(v: f64) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.to_owned() }
}
