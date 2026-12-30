//! 和 `tools/glb-viewer/test/logic.mjs` 讀同一份案例，確認 Boa 與瀏覽器結果相同。

use logic_run::{CameraOrder, Event, GoScene, Input, Physics, Runner, Sensed, Sound, Spawn, Stick};
use serde_json::{Value, json};

/// 案例的輸入直接照欄位讀；`Input` 只需要寫出，不提供讀入。
fn input(v: &Value) -> Input {
    let events = v["events"].as_array().into_iter().flatten().map(|e| {
        let objects = || serde_json::from_value(e["objects"].clone()).unwrap();
        match e["type"].as_str().unwrap() {
            "click" => Event::Click { objects: objects() },
            "key" => Event::Key { key: e["key"].as_str().unwrap().into() },
            "button" => Event::Button { name: e["name"].as_str().unwrap().into() },
            "hit" => Event::Hit { objects: objects(), others: serde_json::from_value(e["others"].clone()).unwrap() },
            "answer" => Event::Answer { id: e["id"].as_u64().unwrap(), value: e["value"].as_str().unwrap().into() },
            "zone" => Event::Zone {
                objects: objects(),
                zone: e["zone"].as_str().unwrap().into(),
                inside: e["inside"].as_bool().unwrap(),
            },
            "ground" => Event::Ground { objects: objects() },
            other => panic!("案例沒有 {other}"),
        }
    });
    let mut out = Input { dt: v["dt"].as_f64().unwrap_or(0.0), events: events.collect(), ..Default::default() };
    out.physics = v.get("physics").map(|p| Sensed {
        speeds: serde_json::from_value(p["speeds"].clone()).unwrap(),
        touching: serde_json::from_value(p["touching"].clone()).unwrap(),
    });
    out.stick = v.get("stick").map(|s| {
        let at = |way: &str| s[way].as_f64().unwrap();
        Stick { right: at("right"), up: at("up"), x: at("x"), y: at("y") }
    });
    out.held = v["held"].as_str().map(str::to_owned);
    if let Some(values) = v.get("values") {
        out.values = serde_json::from_value(values.clone()).unwrap();
    }
    out
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-5,
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

#[test]
fn boa_matches_the_browser() {
    let cases: Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let mut setup = case["setup"].clone();
        let code: Vec<&str> = setup["code"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        setup["code"] = code.join("\n").into();
        let mut runner = Runner::new(&setup).unwrap();
        for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let mut out = None;
            for _ in 0..step["repeat"].as_u64().unwrap_or(1) {
                out = Some(runner.step(input(&step["input"])).unwrap());
            }
            let out = out.unwrap();
            let clip = out.clip.map(|c| json!({ "id": c.id, "time": c.time, "released": c.released }));
            let ask = out.ask.map(|a| json!({ "id": a.id, "text": a.text, "number": a.number }));
            let got = json!({
                "ask": ask,
                "values": out.values, "clip": clip, "show": out.show, "color": out.color, "drag": out.drag,
                "text": out.text, "steps": out.steps, "active": out.active,
                "errors": out.errors.iter().map(|e| &e.block).collect::<Vec<_>>(),
            });
            if let Some(want) = step["want"].get("physics") {
                let want: Vec<Physics> = serde_json::from_value(want.clone()).unwrap();
                assert_eq!(out.physics, want, "{} 第 {i} 步", case["name"]);
            }
            if let Some(want) = step["want"].get("camera") {
                let want: Vec<CameraOrder> = serde_json::from_value(want.clone()).unwrap();
                assert_eq!(out.camera, want, "{} 第 {i} 步", case["name"]);
            }
            if let Some(want) = step["want"].get("objects") {
                let want: Vec<Spawn> = serde_json::from_value(want.clone()).unwrap();
                assert_eq!(out.objects, want, "{} 第 {i} 步", case["name"]);
            }
            if let Some(want) = step["want"].get("sounds") {
                let want: Vec<Sound> = serde_json::from_value(want.clone()).unwrap();
                assert_eq!(out.sounds, want, "{} 第 {i} 步", case["name"]);
            }
            if let Some(want) = step["want"].get("scene") {
                let want: Option<GoScene> = serde_json::from_value(want.clone()).unwrap();
                assert_eq!(out.scene, want, "{} 第 {i} 步", case["name"]);
            }
            let others = |k: &&String| !["physics", "camera", "objects", "sounds", "scene"].contains(&k.as_str());
            for (k, want) in step["want"].as_object().unwrap().iter().filter(|(k, _)| others(k)) {
                // 錯誤訊息的文字由各引擎決定，只比是哪一塊
                let blocks = || want.as_array().unwrap().iter().map(|e| e["block"].clone()).collect();
                let want = if k == "errors" { Value::Array(blocks()) } else { want.clone() };
                assert!(same(&got[k], &want), "{} 第 {i} 步 {k}：{} 應為 {want}", case["name"], got[k]);
            }
        }
    }
}

#[test]
fn broken_code_is_an_error_not_a_crash() {
    assert!(Runner::new(&json!({ "code": "d123.on(", "nodes": {}, "clips": {} })).is_err());
}
