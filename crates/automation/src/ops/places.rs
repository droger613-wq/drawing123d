//! 入口、觸發區與換場景的操作，並在 `info` 列出場景之間的路。

use super::anim::TargetSpec;
use super::scenes;
use crate::{ApiError, Code};
use doc::{Doc, RouteBy, entry_key, logic_object};
use geom::interact::{Entry, Places, Zone};
use serde::Deserialize;
use serde_json::{Value, json};
use session::Command;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntrySpec {
    pub name: String,
    pub at: [f64; 3],
    #[serde(default)]
    pub turn: f64,
    pub object: Option<TargetSpec>,
    /// 省略時沿用同名入口的 id，沒有才新增。
    pub id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneSpec {
    pub name: String,
    pub at: [f64; 3],
    pub size: [f64; 3],
    #[serde(default)]
    pub turn: f64,
    pub id: Option<String>,
}

fn missing(what: &str, field: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("找不到這個{what}")).with_field(field).with_hint("用 info 的 interact_places 與 scenes 查 id 與名稱")
}

pub fn places_set(doc: &Doc, entries: &[EntrySpec], zones: &[ZoneSpec], own_vars: &[String]) -> Result<Command, ApiError> {
    let old = &doc.interact.places;
    let ws = logic_ast::Workspace::from_json(&doc.interact.logic).unwrap_or_default();
    let vars = own_vars.iter().map(|key| {
        let list = &ws.variables;
        let found = list.iter().find(|v| v.id == *key).or_else(|| list.iter().find(|v| v.name == *key));
        found.map(|v| v.id.clone()).ok_or_else(|| missing("變數", "own_vars"))
    });
    let id = |given: &Option<String>, was: Option<&String>, prefix: &str| {
        given.clone().or_else(|| was.cloned()).unwrap_or_else(|| doc::new_id(prefix))
    };
    let entry = |e: &EntrySpec| Entry {
        id: id(&e.id, old.entries.iter().find(|o| o.name == e.name).map(|o| &o.id), "en"),
        name: e.name.clone(),
        at: e.at,
        turn: e.turn,
        object: e.object.as_ref().map(TargetSpec::target),
    };
    let zone = |z: &ZoneSpec| Zone {
        id: id(&z.id, old.zones.iter().find(|o| o.name == z.name).map(|o| &o.id), "zone"),
        name: z.name.clone(),
        at: z.at,
        size: z.size,
        turn: z.turn,
    };
    let places = Places {
        entries: entries.iter().map(entry).collect(),
        zones: zones.iter().map(zone).collect(),
        own_vars: vars.collect::<Result<_, _>>()?,
    };
    Ok(Command::SetInteractPlaces { places, logic: None })
}

/// 物件走進 `zone`（省略時是被點一下）就去 `scene_id`，從 `entry` 出現。
pub fn route_add(doc: &Doc, object: &TargetSpec, zone: Option<&str>, scene_id: &str, entry: Option<&str>) -> Result<Command, ApiError> {
    let places = &doc.interact.places;
    let zone = zone.map(|key| {
        let list = &places.zones;
        let found = list.iter().find(|z| z.id == key).or_else(|| list.iter().find(|z| z.name == key));
        found.map(|z| z.id.as_str()).ok_or_else(|| missing("觸發區", "zone"))
    });
    let zone = zone.transpose()?;
    let scene = scenes::find(doc, scene_id, "scene_id")?;
    let view = doc.scene_views().find(|v| v.id == scene).ok_or_else(|| missing("場景", "scene_id"))?;
    let entry = entry.map(|key| {
        let list = &view.interact.places.entries;
        let found = list.iter().find(|e| e.id == key).or_else(|| list.iter().find(|e| e.name == key));
        found.map(|e| e.id.as_str()).ok_or_else(|| missing("入口", "entry"))
    });
    let to = entry_key(&scene, entry.transpose()?);
    let object = object.target();
    if !doc.anim_scene_nodes().nodes.contains_key(&object) {
        return Err(missing("物件", "object"));
    }
    let logic = doc.logic_with_route(&logic_object(&object), zone, &to).map_err(|e| ApiError::new(Code::Usage, e))?;
    Ok(Command::SetInteractLogic { workspace: logic })
}

/// `info` 的 `interact_places`：目前場景的入口與觸發區。
pub fn places_json(doc: &Doc) -> Value {
    let p = &doc.interact.places;
    json!({ "entries": p.entries, "zones": p.zones, "own_vars": p.own_vars })
}

/// `info` 的 `routes`：整個檔案裡換場景的路。
pub fn routes_json(doc: &Doc) -> Value {
    let route = |r: doc::Route| {
        let by = match &r.by {
            RouteBy::Zone(id) => json!({ "zone": id }),
            RouteBy::Click(object) => json!({ "click": object }),
            RouteBy::Other => json!("other"),
            RouteBy::Never => json!("never"),
        };
        json!({ "from": r.from, "to": r.to, "entry": r.entry, "by": by, "block": r.block })
    };
    doc.routes().into_iter().map(route).collect()
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::Session;

    #[test]
    fn 兩個場景用觸發區和入口接起來() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default());
        let first = s.doc.scenes().active().to_owned();
        run(&mut s, &[
            json!({ "op": "add_prim", "kind": "box", "as": "人" }),
            json!({ "op": "interact_places_set", "zones": [{ "name": "門", "at": [100, 0, 0], "size": [40, 40, 80] }] }),
            json!({ "op": "scene_add", "copy_id": first, "name": "森林" }),
        ])
        .unwrap();
        let there = s.doc.nodes[0].id().to_owned();
        let set = json!({ "op": "interact_places_set", "entries": [{ "name": "南邊", "at": [0, 0, 0], "turn": 90, "object": { "id": there } }] });
        run(&mut s, &[set.clone(), json!({ "op": "scene_switch", "id": first })]).unwrap();
        let info = info_json(&s.doc, "in-memory");
        assert_eq!(info["interact_places"]["zones"][0]["name"], json!("門"));
        assert_eq!((&info["scenes"][1]["reachable"], &info["routes"]), (&json!(false), &json!([])));
        let here = s.doc.nodes[0].id().to_owned();
        let go = |zone: &str| json!({ "op": "interact_route_add", "object": { "id": here }, "zone": zone, "scene_id": "森林", "entry": "南邊" });
        assert!(run(&mut s, &[go("窗")]).is_err());
        run(&mut s, &[go("門")]).unwrap();
        let info = info_json(&s.doc, "in-memory");
        assert_eq!(info["routes"][0]["by"]["zone"], info["interact_places"]["zones"][0]["id"]);
        assert_eq!(info["scenes"][1]["reachable"], json!(true));
        assert_eq!(info["interact_logic"]["issues"], json!([]));
        // 重設時同名的沿用編號，路還在
        let id = info["interact_places"]["zones"][0]["id"].clone();
        run(&mut s, &[json!({ "op": "interact_places_set", "zones": [{ "name": "門", "at": [0, 0, 0], "size": [9, 9, 9] }] })]).unwrap();
        assert_eq!(info_json(&s.doc, "in-memory")["interact_places"]["zones"][0]["id"], id);
        let bad = json!({ "op": "interact_places_set", "own_vars": ["沒有"] });
        assert!(run(&mut s, &[bad]).is_err());
    }
}
