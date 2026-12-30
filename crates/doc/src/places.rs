//! 入口、觸發區與場景之間的路線。資料在 `geom::interact::Places`，每個場景各有一份。

use crate::Doc;
use crate::scenes::SceneView;
use geom::Vec3;
use geom::anim::eval::Poses;
use geom::anim::math;
use geom::interact::{Entry, Places, arrive};
use logic_ast::{Block, Place, Shape, Workspace, position};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// 積木裡的目的地寫法：`場景編號`，或 `場景編號/入口編號`。
pub fn entry_key(scene: &str, entry: Option<&str>) -> String {
    entry.map_or_else(|| scene.to_owned(), |entry| format!("{scene}/{entry}"))
}

/// 從一個場景去另一個場景的一條路，也就是一塊「換場景」積木。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub from: String,
    /// 去哪個場景；還沒選或已經刪掉時是 `None`。
    pub to: Option<String>,
    /// 從哪個入口出現；沒指定時照場景原來的樣子。
    pub entry: Option<String>,
    pub by: RouteBy,
    /// 那塊積木的編號。
    pub block: String,
}

/// 怎麼觸發。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteBy {
    Zone(String),
    Click(String),
    /// 按鍵、時間、碰撞等其他事件。
    Other,
    /// 沒有接在事件下面，不會執行。
    Never,
}

impl Doc {
    /// 取代目前場景的入口與觸發區。不正確時文件不變；回傳有沒有改變。
    pub fn set_interact_places(&mut self, places: Places) -> Result<bool, String> {
        places.validate()?;
        let scene = self.anim_scene_nodes();
        if places.entries.iter().filter_map(|e| e.object.as_ref()).any(|t| !scene.nodes.contains_key(t)) {
            return Err("找不到從入口出現的物件".into());
        }
        let changed = places != self.interact.places;
        self.interact.places = places;
        Ok(changed)
    }

    /// 積木可以選的目的地：（寫法, 場景, 入口），照場景與入口的順序；入口是 `None` 時只換場景。
    pub fn destinations(&self) -> Vec<(String, SceneView<'_>, Option<&Entry>)> {
        let mut out = Vec::new();
        for view in self.scene_views() {
            out.push((entry_key(view.id, None), view, None));
            out.extend(view.interact.places.entries.iter().map(|e| (entry_key(view.id, Some(&e.id)), view, Some(e))));
        }
        out
    }

    /// 目的地的場景與入口；已經不在了是 `None`。
    pub fn destination(&self, key: &str) -> Option<(String, Option<Entry>)> {
        let found = self.destinations().into_iter().find(|(k, ..)| k == key)?;
        Some((found.1.id.to_owned(), found.2.cloned()))
    }

    /// 把入口的物件搬到入口。`bounds` 是它現在的外框（世界座標）。
    /// 只用在試玩：文件是複本，不留復原。
    pub fn arrive(&mut self, entry: &Entry, bounds: (Vec3, Vec3)) {
        let Some(target) = &entry.object else { return };
        let scene = self.anim_scene_nodes();
        let Some(world) = scene.rest_world(target) else { return };
        let parent = scene.nodes.get(target).and_then(|n| n.parent.as_ref()).and_then(|p| scene.rest_world(p));
        let Some(back) = math::inverse(&parent.unwrap_or(math::IDENTITY)) else { return };
        let by = arrive(entry.at, entry.turn, bounds);
        // 接頭記的是世界座標，要跟著它的第一個物件走
        for joint in self.physics.joints.iter_mut().filter(|j| scene.is_ancestor_or_self(target, &j.a)) {
            joint.anchor = math::transform_point(&by, joint.anchor);
            joint.axis = math::transform_vector(&by, joint.axis);
        }
        self.apply_anim_pose(&Poses { local: [(target.clone(), math::mul3(&back, &by, &world))].into() });
    }

    /// 每個場景裡「換場景」積木走的路。
    pub fn routes(&self) -> Vec<Route> {
        let known: BTreeMap<String, (String, Option<String>)> = (self.destinations().into_iter())
            .map(|(key, view, entry)| (key, (view.id.to_owned(), entry.map(|e| e.id.clone()))))
            .collect();
        self.scene_views().flat_map(|view| scene_routes(&view, &known)).collect()
    }

    /// 加一條路後的積木：`object` 走進 `zone`（沒有時是被點一下）就去 `to`。
    /// 同樣的事件已經有積木時改它的目的地，或接在後面。不改文件。
    pub fn logic_with_route(&self, object: &str, zone: Option<&str>, to: &str) -> Result<String, String> {
        let text = &self.interact.logic;
        let read = if text.is_empty() { Ok(Workspace::default()) } else { Workspace::from_json(text) };
        let mut ws = read.map_err(|_| "積木資料的格式不正確".to_owned())?;
        let mut ids = ws.fresh_ids();
        let mut create = |kind: &str| Block::create(kind, &mut ids).ok_or_else(|| "沒有換場景的積木".to_owned());
        let mut go = create("d123_go_scene")?;
        go.set_text("ENTRY", to);
        let mut head = create(if zone.is_some() { "d123_on_zone" } else { "d123_on_click" })?;
        head.set_text("OBJ", object);
        if let Some(zone) = zone {
            head.set_text("ZONE", zone);
        }
        let same = |b: &Block| b.kind == head.kind && !b.disabled() && ["OBJ", "ZONE", "WAY"].iter().all(|f| b.text(f) == head.text(f));
        let found = ws.stacks.iter().position(|s| s.first().is_some_and(same));
        let last = found.and_then(|i| ws.stacks[i].last()).filter(|b| b.kind == go.kind || !b.is_last()).cloned();
        match last {
            Some(last) if last.kind == go.kind => {
                if let Some(b) = ws.find_mut(&last.id) {
                    b.set_text("ENTRY", to);
                }
            }
            Some(last) => ws.place(vec![go], &Place::After(last.id)).map_err(|_| "換場景的積木接不上去".to_owned())?,
            None => {
                let low = ws.stacks.iter().filter_map(|s| position(s.first())).map(|p| p.1).reduce(f64::max);
                let at = Place::Free { x: 20.0, y: low.map_or(20.0, |y| y + 200.0) };
                ws.place(vec![head, go], &at).map_err(|_| "換場景的積木接不上去".to_owned())?;
            }
        }
        Ok(ws.to_json())
    }

    /// 從開場場景走得到的場景。
    pub fn reachable_scenes(&self) -> BTreeSet<String> {
        let routes = self.routes();
        let mut out = BTreeSet::from([self.scenes().start().to_owned()]);
        loop {
            let open = routes.iter().filter(|r| r.by != RouteBy::Never && out.contains(&r.from));
            let more: Vec<String> = open.filter_map(|r| r.to.clone()).filter(|to| !out.contains(to)).collect();
            if more.is_empty() {
                return out;
            }
            out.extend(more);
        }
    }
}

fn scene_routes(view: &SceneView<'_>, known: &BTreeMap<String, (String, Option<String>)>) -> Vec<Route> {
    let ws = Workspace::from_json(&view.interact.logic).unwrap_or_default();
    // 函式裡的不知道誰會執行，當作其他
    let by = |id: &str| match ws.head_of(id).filter(|b| !b.disabled()) {
        Some(b) if b.kind == "d123_on_zone" => RouteBy::Zone(b.text("ZONE").to_owned()),
        Some(b) if b.kind == "d123_on_click" => RouteBy::Click(b.text("OBJ").to_owned()),
        Some(b) if matches!(b.shape(), Some(Shape::Event | Shape::Function)) => RouteBy::Other,
        _ => RouteBy::Never,
    };
    let go = ws.blocks().into_iter().filter(|b| b.kind == "d123_go_scene" && !b.disabled());
    go.map(|b| {
        let (to, entry) = known.get(b.text("ENTRY")).cloned().map_or((None, None), |(to, entry)| (Some(to), entry));
        Route { from: view.id.to_owned(), to, entry, by: by(&b.id), block: b.id.clone() }
    })
    .collect()
}

/// 執行程式要留意的（物件, 觸發區）；沒用到是 `None`。
pub(crate) fn zones_setup(ws: &Workspace, places: &Places) -> Option<Value> {
    let heads = ws.stacks.iter().filter_map(|s| s.first());
    let used = heads.filter(|b| b.kind == "d123_on_zone" && !b.disabled());
    let pairs: BTreeSet<(&str, &str)> = used.map(|b| (b.text("OBJ"), b.text("ZONE"))).collect();
    let list = pairs.into_iter().filter_map(|(object, id)| Some(json!({ "object": object, "zone": places.zone(id)? })));
    let list: Vec<Value> = list.collect();
    (!list.is_empty()).then(|| list.into())
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
