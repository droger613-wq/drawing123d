use crate::info::info_json;
use crate::{Api, BatchOptions, Paths, topology};
use kernel_api::GeometryKernel;
use serde_json::{Value, json};
use session::Session;

struct House {
    api: Api,
    s: Session,
}

impl House {
    fn new() -> Self {
        Self { api: Api::new(Paths::unrestricted()), s: Session::default() }
    }

    fn run(&mut self, ops: Value) -> crate::ApiResult {
        let ops: Vec<Value> = serde_json::from_value(ops).unwrap();
        self.api.run_batch(&mut self.s, &ops, &BatchOptions::default())
    }

    /// 第一個有這個欄位的物件。
    fn object(&self, key: &str) -> Value {
        let info = info_json(&self.s.doc, "x");
        info["objects"].as_array().unwrap().iter().find(|o| !o[key].is_null()).cloned().unwrap_or_else(|| panic!("{info}"))
    }

    /// 體積，單位 10⁶ mm³，到小數一位。
    fn volume(&mut self, key: &str) -> f64 {
        let id = self.object(key)["id"].as_str().unwrap().to_owned();
        let flat = self.s.doc.flatten(false);
        let f = flat.iter().find(|f| f.id == id).unwrap();
        let out = self.api.kernel.mesh(&f.geom).unwrap();
        (topology::world_volume(&out.mesh, &f.world) / 1e5).round() / 10.0
    }

    fn wall_volume(&mut self) -> f64 {
        self.volume("wall")
    }
}

/// 6×4 公尺的房間，牆厚 150、高 3000：20000 × 150 × 3000 mm³。
#[test]
fn a_room_with_a_door_and_windows() {
    let mut h = House::new();
    h.run(json!([{"op": "add_wall", "points": [[0,0],[6000,0],[6000,4000],[0,4000]], "closed": true, "as": "牆"},
        {"op": "add_opening", "wall": "$牆", "kind": "door", "as": "試"},
        {"op": "edit_opening", "id": "$試", "width": 1000}, {"op": "delete", "ids": ["$試"]}])).unwrap();
    assert_eq!(h.wall_volume(), 9000.0);
    let wall = h.object("wall")["id"].clone();
    h.run(json!([
        {"op": "add_opening", "wall": wall, "kind": "door", "along": 1000},
        {"op": "add_opening", "wall": wall, "kind": "window", "segment": 2},
    ]))
    .unwrap();
    // 門 0.9×2.1、窗 1.2×1.2，共 3.33 平方公尺
    assert_eq!(h.wall_volume(), 9000.0 - 499.5);
    let door = h.object("opening");
    assert_eq!((&door["opening"]["kind"], &door["opening"]["along"]), (&json!("door"), &json!(1000.0)));
    h.run(json!([{"op": "edit_opening", "id": door["id"], "width": 1500, "along": 2000}, {"op": "edit_wall", "id": wall, "thickness": 200}])).unwrap();
    // 門 1.5×2.1、窗 1.2×1.2，共 4.59 平方公尺
    assert_eq!(h.wall_volume(), 12000.0 - 918.0);
    h.run(json!([{"op": "delete", "ids": [door["id"]]}])).unwrap();
    assert_eq!(h.wall_volume(), 12000.0 - 288.0);
    for bad in [
        json!({"op": "add_opening", "wall": wall, "kind": "door", "segment": 9}),
        json!({"op": "add_opening", "wall": wall, "kind": "window", "width": 9000}),
        json!({"op": "edit_wall", "id": wall, "segment": 0}),
        json!({"op": "edit_slab", "id": wall, "thickness": 9}),
    ] {
        assert!(h.run(json!([bad.clone()])).is_err(), "{bad}");
    }
}

#[test]
fn walls_and_slabs_from_a_sketch() {
    let mut h = House::new();
    let line = |a: [f64; 2], b: [f64; 2]| json!({"type": "line", "a": a, "b": b});
    let plan = [line([0.0, 0.0], [5000.0, 0.0]), line([5000.0, 0.0], [5000.0, 3000.0]), line([5000.0, 3000.0], [0.0, 3000.0]), line([0.0, 3000.0], [0.0, 0.0])];
    h.run(json!([
        {"op": "add_sketch", "entities": plan, "as": "平面"},
        {"op": "add_wall", "sketch": "$平面", "thickness": 100, "height": 2500, "align": "left"},
        {"op": "add_slab", "sketch": "$平面", "thickness": 200, "below": true, "as": "樓板"},
        {"op": "edit_slab", "id": "$樓板", "thickness": 120},
    ]))
    .unwrap();
    // 線是外牆面：(5×3 − 4.8×2.8) 平方公尺
    assert_eq!(h.wall_volume(), 3900.0);
    assert_eq!(h.volume("slab"), 1800.0);
    assert!(h.run(json!([{"op": "add_slab", "points": [[0,0],[10,0]]}])).is_err());
}

/// 樓梯：10 階、每階 180、踏面 300、寬 1000、梯板 150。
#[test]
fn stairs_of_every_shape() {
    let mut h = House::new();
    h.run(json!([{"op": "add_stairs", "height": 1800, "steps": 10, "going": 300}])).unwrap();
    let waist = 150.0 * 180.0_f64.hypot(300.0) / 300.0;
    let side = 9.0 * 300.0 * 180.0 / 2.0 + 2700.0 * waist - waist * waist * 300.0 / 180.0 / 2.0;
    assert!((h.volume("stairs") - side / 1000.0).abs() < 0.1);
    let id = h.object("stairs")["id"].clone();
    let mut last = h.volume("stairs");
    for shape in ["left", "right", "back_left", "back_right"] {
        h.run(json!([{"op": "edit_stairs", "id": id, "shape": shape}])).unwrap();
        let v = h.volume("stairs");
        // 少一階踏面，多一塊平台；左右對稱的一樣大
        assert!(v > 500.0 && (shape.ends_with("left") || (v - last).abs() < 0.2), "{shape} {v} {last}");
        last = v;
    }
    assert!(h.run(json!([{"op": "edit_stairs", "id": id, "steps": 2}])).is_err());
}

#[test]
fn roofs_of_every_kind_on_a_wall() {
    let mut h = House::new();
    h.run(json!([
        {"op": "add_wall", "points": [[0,0],[6000,0],[6000,4000],[0,4000]], "closed": true, "align": "left", "height": 2500, "as": "牆"},
        {"op": "add_roof", "wall": "$牆", "angle": 30, "overhang": 500, "thickness": 150, "gable": 0},
    ]))
    .unwrap();
    let id = h.object("roof")["id"].clone();
    let rise = 150.0 / 30.0_f64.to_radians().cos();
    // 斜板的體積等於平面範圍乘上垂直厚度
    let flat = 7000.0 * 5000.0 * rise / 1e6;
    assert!((h.volume("roof") - flat).abs() < 0.2);
    h.run(json!([{"op": "edit_roof", "id": id, "kind": "shed"}])).unwrap();
    assert!((h.volume("roof") - flat).abs() < 0.2);
    h.run(json!([{"op": "edit_roof", "id": id, "kind": "hip"}])).unwrap();
    assert!((h.volume("roof") - flat).abs() < 10.0, "{} {flat}", h.volume("roof"));
    for kind in ["gable", "shed"] {
        h.run(json!([{"op": "edit_roof", "id": id, "kind": kind, "gable": 200}])).unwrap();
        assert!(h.volume("roof") > flat + 400.0, "補上山牆");
    }
    assert!(h.run(json!([{"op": "add_roof", "width": 9}])).is_err());
}

#[test]
fn built_in_components_place_and_cut_walls() {
    let mut h = House::new();
    let res = h
        .run(json!([
            {"op": "add_wall", "points": [[0,0],[6000,0],[6000,4000],[0,4000]], "closed": true, "as": "w"},
            {"op": "add_component", "component": "door_double", "wall": "$w", "along": 2500, "as": "d"},
            {"op": "add_component", "component": "window_high", "wall": "$w", "segment": 2, "along": 2000},
            {"op": "add_component", "component": "sofa_3", "pos": [3000, 1500, 0], "turn": 90, "as": "sofa"},
            {"op": "add_component", "component": "bathtub", "pos": [1200, 3000, 0], "name": "主浴缸"},
            {"op": "translate", "ids": ["$sofa"], "delta": [100, 0, 0]},
        ]))
        .unwrap();
    // 牆 20m × 0.15m × 3m = 9000；扣除雙開門 1.5×2.1×0.15 = 472.5、高窗 0.8×0.5×0.15 = 60
    assert_eq!(h.wall_volume(), 9000.0 - 472.5 - 60.0);
    // 驗證別名 $sofa 指向單一群組
    assert_eq!(res["aliases"]["sofa"].as_array().unwrap().len(), 1);
    // 確認所有內建家具零件都能經 OCCT 成功建立網格
    for def in geom::build::COMPONENTS {
        if !matches!(def.kind, geom::build::ComponentKind::Furniture { .. }) {
            continue;
        }
        for part in geom::build::component_parts(def.id) {
            h.api.kernel.mesh(&part.geom).unwrap_or_else(|e| panic!("{} 網格失敗：{e}", def.id));
        }
    }
    for bad in [
        json!({"op": "add_component", "component": "nope"}),
        json!({"op": "add_component", "component": "door_single"}),
        json!({"op": "add_component", "component": "sofa_3", "wall": "$w"}),
    ] {
        assert!(h.run(json!([bad.clone()])).is_err(), "{bad}");
    }
}

fn solid_vol(h: &mut House, id: &str) -> f64 {
    let flat = h.s.doc.flatten(false);
    let f = flat.iter().find(|f| f.id == id).unwrap();
    let out = h.api.kernel.mesh(&f.geom).unwrap();
    (topology::world_volume(&out.mesh, &f.world) / 1e5).round() / 10.0
}

#[test]
fn stairs_handrails_and_auto_slab_opening() {
    let mut h = House::new();
    let room = [[0, 0], [8000, 0], [8000, 6000], [0, 6000]];
    let res = h
        .run(json!([
            {"op": "add_slab", "points": room, "thickness": 150, "below": false, "pos": [0, 0, 0], "as": "s1"},
            {"op": "add_slab", "points": room, "thickness": 150, "below": true, "pos": [0, 0, 3000], "as": "s2"},
            {"op": "add_slab", "points": room, "thickness": 150, "below": true, "pos": [0, 0, 6000], "as": "s3"},
            {"op": "add_stairs", "height": 3000, "steps": 17, "going": 270, "width": 1000, "pos": [4000, 1000, 0], "as": "st_bare"},
        ]))
        .unwrap();
    let s1 = res["aliases"]["s1"][0].as_str().unwrap().to_owned();
    let s2 = res["aliases"]["s2"][0].as_str().unwrap().to_owned();
    let s3 = res["aliases"]["s3"][0].as_str().unwrap().to_owned();
    let st = res["aliases"]["st_bare"][0].as_str().unwrap().to_owned();
    let bare_v = solid_vol(&mut h, &st);
    assert_eq!(solid_vol(&mut h, &s1), 7200.0);
    assert_eq!(solid_vol(&mut h, &s2), 7200.0 - 648.0);
    assert_eq!(solid_vol(&mut h, &s3), 7200.0);

    let info = info_json(&h.s.doc, "x");
    let s2_info = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == s2).unwrap();
    assert_eq!(s2_info["slab"]["openings"], 1);

    h.run(json!([{"op": "edit_stairs", "id": st, "rail": "both", "rail_height": 900}])).unwrap();
    assert!(solid_vol(&mut h, &st) > bare_v, "扶手應增加樓梯實體體積");
    for shape in ["left", "right", "back_left", "back_right"] {
        h.run(json!([{"op": "edit_stairs", "id": st, "shape": shape}])).unwrap();
        assert!(solid_vol(&mut h, &st) > 500.0, "{shape}");
        assert!(solid_vol(&mut h, &s2) < 7200.0, "{shape} 應切開二樓樓板");
    }

    // 貼齊樓板邊緣的直梯也能正常開孔
    h.run(json!([
        {"op": "edit_stairs", "id": st, "shape": "straight"},
        {"op": "translate", "ids": [st], "delta": [-3500, -1000, 0]},
    ]))
    .unwrap();
    assert_eq!(solid_vol(&mut h, &s2), 7200.0 - 648.0);

    h.run(json!([{"op": "delete", "ids": [st]}])).unwrap();
    assert_eq!(solid_vol(&mut h, &s2), 7200.0);
}

#[test]
fn non_rectangular_roof_follows_wall() {
    let mut h = House::new();
    let l_pts = [[0, 0], [6000, 0], [6000, 3000], [3000, 3000], [3000, 5000], [0, 5000]];
    let res = h
        .run(json!([
            {"op": "add_wall", "points": l_pts, "closed": true, "align": "left", "height": 3000, "as": "w"},
            {"op": "add_roof", "wall": "$w", "kind": "gable", "angle": 30, "overhang": 500, "thickness": 150, "gable": 0, "as": "r"},
            {"op": "add_roof", "width": 6000, "depth": 5000, "kind": "gable", "angle": 30, "overhang": 500, "thickness": 150, "gable": 0, "pos": [20000, 0, 3000], "as": "bbox_r"},
        ]))
        .unwrap();
    let w = res["aliases"]["w"][0].as_str().unwrap().to_owned();
    let r = res["aliases"]["r"][0].as_str().unwrap().to_owned();
    let bbox_r = res["aliases"]["bbox_r"][0].as_str().unwrap().to_owned();
    let bbox_v = solid_vol(&mut h, &bbox_r);
    let mut gable_no_infill = 0.0;
    for kind in ["gable", "hip", "shed"] {
        h.run(json!([{"op": "edit_roof", "id": r, "kind": kind}])).unwrap();
        let v = solid_vol(&mut h, &r);
        assert!(v > 500.0 && v < bbox_v, "L {kind}: {v} vs {bbox_v}");
        if kind == "gable" {
            gable_no_infill = v;
        }
    }
    h.run(json!([{"op": "edit_roof", "id": r, "kind": "gable", "gable": 150}])).unwrap();
    assert!(solid_vol(&mut h, &r) > gable_no_infill, "L gable infill should add volume");

    // 牆變高、平移、改形狀時，屋頂自動跟著更新
    h.run(json!([
        {"op": "edit_wall", "id": w, "height": 3600},
        {"op": "translate", "ids": [w], "delta": [500, 0, 0]},
    ]))
    .unwrap();
    let pos = h.s.doc.world_of(&r).unwrap().w_axis;
    assert!((pos.z - 3600.0).abs() < 1e-6 && (pos.x - 3500.0).abs() < 1e-6, "{pos}");

    // T 形與六角形四面斜屋頂都能通過 OCCT
    let t_pts = [[0, 0], [6000, 0], [6000, 3000], [4000, 3000], [4000, 6000], [2000, 6000], [2000, 3000], [0, 3000]];
    let hex_pts: Vec<[f64; 2]> = (0..6).map(|i| {
        let a = i as f64 * std::f64::consts::TAU / 6.0;
        [a.cos() * 3000.0 + 15000.0, a.sin() * 3000.0 + 15000.0]
    }).collect();
    let extra = h
        .run(json!([
            {"op": "add_wall", "points": t_pts, "closed": true, "align": "left", "height": 3000, "pos": [0, 12000, 0], "as": "wt"},
            {"op": "add_roof", "wall": "$wt", "kind": "hip", "as": "rt"},
            {"op": "add_wall", "points": hex_pts, "closed": true, "align": "left", "height": 3000, "as": "wh"},
            {"op": "add_roof", "wall": "$wh", "kind": "hip", "as": "rh"},
        ]))
        .unwrap();
    for key in ["rt", "rh"] {
        let id = extra["aliases"][key][0].as_str().unwrap();
        assert!(solid_vol(&mut h, id) > 500.0, "{key}");
    }
}

