//! `collide`：動畫碰撞預覽（0.50.0，規劃 P1a）。沿一段動畫找每對零件的
//! 首次接觸時間、角度與位置；計算與顯示幀率無關。桌面與網頁的「碰撞檢查」
//! 用同一份 `collide::run::check_motion`。

use crate::args::CollideArgs;
use crate::{Api, ApiError, ApiResult, Code, project};
use collide::run::{ShapeCache, check_motion};
use collide::{CollideOpts, Control, ShapeMode};
use serde_json::json;
use std::collections::HashSet;

impl Api {
    pub fn collide(&mut self, a: &CollideArgs) -> ApiResult {
        let pos = |v: Option<f64>, name: &str, def: f64| -> Result<f64, ApiError> {
            let x = v.unwrap_or(def);
            if !x.is_finite() || x <= 0.0 {
                return Err(ApiError::new(Code::Usage, format!("{name} 必須是大於 0 的數字")).with_field(name));
            }
            Ok(x)
        };
        let def = CollideOpts::default();
        let shape = match a.shape.as_deref() {
            None => ShapeMode::Mesh,
            Some(s) => ShapeMode::parse(s).ok_or_else(|| {
                ApiError::new(Code::Usage, format!("不認得的碰撞形狀「{s}」"))
                    .with_hint("可用 mesh（預設，照外形）、hull（凸包，較快但會填滿孔槽）、convex（多個凸形）")
                    .with_field("shape")
            })?,
        };
        for (v, name) in [(a.from, "from"), (a.to, "to")] {
            if v.is_some_and(|t| !t.is_finite() || t < 0.0) {
                return Err(ApiError::new(Code::Usage, format!("{name} 必須是 0 以上的秒數")).with_field(name));
            }
        }
        if let (Some(f), Some(t)) = (a.from, a.to)
            && t < f
        {
            return Err(ApiError::new(Code::Usage, "to 不能小於 from").with_field("to"));
        }
        let loaded = project::load(&self.paths, &a.file)?;
        let doc = &loaded.session.doc;
        let clip = doc
            .anim_clip(&a.clip)
            .or_else(|| doc.anim_clips.iter().find(|c| c.name == a.clip))
            .ok_or_else(|| {
                let names: Vec<&str> = doc.anim_clips.iter().map(|c| c.name.as_str()).collect();
                let hint = if names.is_empty() {
                    "這個檔案沒有動畫段落".to_owned()
                } else {
                    format!("可用的段落：{}", names.join("、"))
                };
                ApiError::new(Code::NotFound, format!("找不到動畫段落：{}", a.clip)).with_hint(hint)
            })?;
        let known: HashSet<&str> = doc
            .flatten(true)
            .iter()
            .flat_map(|f| [f.id, f.top_id])
            .collect::<Vec<_>>()
            .into_iter()
            .collect();
        for id in &a.ids {
            if !known.contains(id.as_str()) {
                return Err(ApiError::new(Code::NotFound, format!("找不到實體：{id}")).with_field("ids"));
            }
        }
        let mut ignore = Vec::new();
        for p in &a.ignore {
            let [x, y] = p.as_slice() else {
                return Err(ApiError::new(Code::Usage, "ignore 每組要剛好兩個實體 id")
                    .with_hint("寫法：[[\"door\",\"wall\"]]")
                    .with_field("ignore"));
            };
            ignore.push((x.clone(), y.clone()));
        }
        let ids = &a.ids;
        let picked = |top: &str, id: &str| ids.is_empty() || ids.iter().any(|s| s == top || s == id);
        let plan = doc
            .collide_plan(Some(&clip.id), &picked)
            .map_err(|e| ApiError::new(Code::NotFound, e))?;
        // 忽略配對可以寫最上層 id：展開成底下的實體
        let expand = |id: &str| -> Vec<String> {
            let mut v: Vec<String> = doc
                .flatten(true)
                .iter()
                .filter(|f| f.top_id == id || f.id == id)
                .map(|f| f.id.to_owned())
                .collect();
            if v.is_empty() {
                v.push(id.to_owned());
            }
            v
        };
        let mut pairs = Vec::new();
        for (x, y) in &ignore {
            for i in expand(x) {
                for j in expand(y) {
                    pairs.push((i.clone(), j));
                }
            }
        }
        let opts = CollideOpts {
            contact_tol: pos(a.tol, "tol", def.contact_tol)?,
            path_tol: pos(a.path_tol, "path_tol", def.path_tol)?,
            shape,
            t0: a.from,
            t1: a.to,
            ignore: pairs,
            stop_at_first: a.stop,
            ..def
        };
        let ctl = Control::default();
        let mut cache = ShapeCache::default();
        let rep = check_motion(&mut self.kernel, &plan, &opts, &ctl, &mut cache)
            .map_err(|e| ApiError::new(Code::Kernel, e))?;
        let mut v = serde_json::to_value(&rep).map_err(|e| ApiError::new(Code::Internal, e.to_string()))?;
        v["clip"] = json!({"id": clip.id, "name": clip.name});
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use crate::args::{CollideArgs, RunArgs};
    use crate::{Api, Paths, project, test_dir};
    use serde_json::json;

    /// 門板 564×18×600 以左外緣為鉸鏈，1 秒轉 −90°；牆面在門前 400 mm。
    fn door_file(name: &str, easing: &str) -> Api {
        let dir = test_dir(name);
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 564, "d": 18, "h": 600}, "pos": [0, -191, 300], "as": "door"}),
            json!({"op": "add_prim", "kind": "box", "params": {"w": 4000, "d": 100, "h": 4000}, "pos": [0, -650, -1000], "as": "wall"}),
            json!({"op": "anim_clip_add", "name": "開門", "as": "open"}),
            json!({"op": "anim_action_add", "clip_id": "$open", "targets": [{"id": "$door"}],
                "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": -90, "pivot": [-282, -200, 0]},
                "frame": "world", "duration": 1, "easing": easing}),
        ];
        api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("out.d123".into()), force: true, ..Default::default() })
            .unwrap_or_else(|e| panic!("{e:?}"));
        api
    }

    fn args(clip: &str) -> CollideArgs {
        CollideArgs { file: "out.d123".into(), clip: clip.into(), ..Default::default() }
    }

    #[test]
    fn 門撞牆的角度與文件流程一致() {
        let expected = (400.0f64 / 564.0).asin().to_degrees();
        for easing in ["linear", "ease_in_out"] {
            let mut api = door_file(&format!("collide-door-{easing}"), easing);
            let v = api.collide(&args("開門")).unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(v["verdict"], "contact", "{v:#}");
            let e = &v["events"][0];
            assert_eq!(e["kind"], "contact");
            let ang = e["a_motion"]["angle_deg"].as_f64().unwrap();
            assert!((ang - expected).abs() < 0.5, "{easing}: {ang} vs {expected}");
            assert!((ang - expected).abs() < 0.05, "{easing}: {ang} vs {expected}");
            assert_eq!(v["clip"]["name"], "開門");
            assert_eq!(v["method"]["shape"], "mesh");
        }
    }

    #[test]
    fn 忽略配對與參數錯誤() {
        let mut api = door_file("collide-door-ignore", "linear");
        let loaded = project::load(&api.paths, "out.d123").unwrap();
        let ids: Vec<String> = loaded.session.doc.nodes.iter().map(|n| n.id().to_owned()).collect();
        let v = api
            .collide(&CollideArgs { ignore: vec![ids.clone()], ..args("開門") })
            .unwrap();
        assert_eq!(v["verdict"], "no_contact", "{v:#}");
        assert_eq!(v["stats"]["pairs_ignored"], 1);
        let e = api.collide(&args("nope")).unwrap_err();
        assert!(format!("{e:?}").contains("開門"), "{e:?}");
        let e = api.collide(&CollideArgs { shape: Some("ball".into()), ..args("開門") }).unwrap_err();
        assert!(format!("{e:?}").contains("ball"));
        // 只看門到 0.4 秒（約 36°）：還沒碰到
        let v = api.collide(&CollideArgs { to: Some(0.4), ..args("開門") }).unwrap();
        assert_eq!(v["verdict"], "no_contact", "{v:#}");
    }
}
