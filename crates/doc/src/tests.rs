//! Doc 模型測試：.d123 存讀檔往返與舊檔相容（缺欄位預設、版本
//! 演進）、自動命名編號、Undo/Redo、群組與貼附幾何。用
//! `use super::*` 是因為要檢查節點樹與計數器等 crate 內部狀態。

use super::*;

#[test]
fn display_unit_roundtrips_and_old_files_default_mm() {
    // mm 不寫入檔案（舊版程式讀新檔不受影響），舊檔無欄位預設 mm
    let mut doc = Doc::default();
    assert_eq!(doc.display_unit, LengthUnit::Mm);
    let json = doc.to_project_json().unwrap();
    assert!(!json.contains("display_unit"), "{json}");
    let mut back = Doc::default();
    back.display_unit = LengthUnit::In;
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.display_unit, LengthUnit::Mm, "載入舊檔要覆寫回 mm");

    // 非 mm 寫入並往返保留
    doc.display_unit = LengthUnit::In;
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"display_unit\":\"in\""), "{json}");
    assert!(
        json.contains("\"units\":\"mm\""),
        "檔案座標單位永遠是 mm：{json}"
    );
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.display_unit, LengthUnit::In);

    // units 不是 mm 的檔案明確拒絕
    let bad = json.replace("\"units\":\"mm\"", "\"units\":\"inch\"");
    assert!(Doc::parse_project_json(&bad).is_err());
}

#[test]
fn sketch_world_bbox_follows_transform_and_scale() {
    let mut doc = Doc::default();
    let mut t = Transform::default();
    t.p = [100.0, 20.0, 5.0];
    t.s = [2.0, 3.0, 1.0];
    let id = doc.add_sketch(
        t,
        None,
        Some("矩形面"),
        vec![
            SketchEntity::Line {
                id: "a".into(),
                a: [0.0, 0.0],
                b: [10.0, 0.0],
            },
            SketchEntity::Line {
                id: "b".into(),
                a: [10.0, 0.0],
                b: [10.0, 4.0],
            },
        ],
    );
    let b = doc.sketch_world_bbox(&id).unwrap();
    assert_eq!(b.min, [100.0, 20.0, 5.0]);
    assert_eq!(b.max, [120.0, 32.0, 5.0]);
    assert!(doc.sketch_world_bbox("不存在").is_none());
}

fn all_ids(nodes: &[SceneNode], out: &mut Vec<String>) {
    for n in nodes {
        out.push(n.id().to_owned());
        if let SceneNode::Group(g) = n {
            all_ids(&g.children, out);
        }
    }
}

fn solid(id: &str) -> SceneNode {
    SceneNode::Solid(SolidNode {
        id: id.into(),
        name: "方塊 1".into(),
        auto: None,
        t: Transform::default(),
        geom: Geom::Prim {
            kind: geom::PrimKind::Box,
            params: [("w".into(), 10.0)].into(),
        },
        color: DEFAULT_COLOR.into(),
        mat: None,
        hidden: false,
        holes: Vec::new(),
        shared_holes: Vec::new(),
    })
}

fn auto_solid(doc: &mut Doc, key: &str, base: &str) -> String {
    doc.add_auto_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        key,
        base,
        None,
    )
}

#[test]
fn auto_names_number_per_key_and_keep_fallback_text() {
    let mut doc = Doc::default();
    let a = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
    let b = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
    let na = doc.get(&a).unwrap();
    assert_eq!(na.name(), "方塊 1");
    assert_eq!(na.auto(), Some(&AutoName::new("tool.prim_box.label", 1)));
    assert_eq!(doc.get(&b).unwrap().name(), "方塊 2");
    assert_eq!(doc.get(&b).unwrap().auto().map(|x| x.index), Some(2));
}

#[test]
fn rename_clears_auto_name() {
    let mut doc = Doc::default();
    let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
    assert!(doc.rename(&id, "底座"));
    let n = doc.get(&id).unwrap();
    assert_eq!(n.name(), "底座");
    assert!(n.auto().is_none());
}

#[test]
fn copied_auto_name_keeps_key_and_takes_next_index() {
    let mut doc = Doc::default();
    let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
    let clip = vec![doc.get(&id).unwrap().clone()];
    let copy = doc.clone_fresh(&clip);
    assert_eq!(copy[0].name(), "方塊 2");
    assert_eq!(
        copy[0].auto(),
        Some(&AutoName::new("tool.prim_box.label", 2))
    );
}

#[test]
fn loaded_auto_names_advance_counters() {
    let mut src = Doc::default();
    auto_solid(&mut src, "tool.prim_box.label", "方塊");
    auto_solid(&mut src, "tool.prim_box.label", "方塊");
    let mut doc = Doc::default();
    doc.load_data(src.to_data());
    let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
    assert_eq!(doc.get(&id).unwrap().name(), "方塊 3");
}

#[test]
fn old_file_names_keep_numbering_after_auto_names() {
    // 舊版存的檔沒有 auto 欄位，只有中文名稱「方塊 1」
    let mut doc = Doc::default();
    doc.load_data(DocData {
        nodes: vec![solid("s_1")],
        annotations: Vec::new(),
        part_library: PartLibrary::default(),
        hole_specs: Vec::new(),
        explode_percent: 0.0,
        explode_ids: Vec::new(),
        explode_overrides: Default::default(),
        display_unit: LengthUnit::Mm,
        custom_materials: Vec::new(),
        textures: Vec::new(),
        anim_clips: Vec::new(),
        physics: Default::default(),
        interact: Default::default(),
    });
    let id = auto_solid(&mut doc, "tool.prim_box.label", "方塊");
    assert_eq!(doc.get(&id).unwrap().name(), "方塊 2");
}

#[test]
fn default_names_keep_creation_language_text_and_rename_stays() {
    // 零件庫／共用孔／孔規格的預設名以建立當下語言寫入 name，
    // 不存語言中立 token；改名原樣保留、存檔往返不變。
    let mut doc = Doc::default();
    let id = auto_solid(&mut doc, "panel.node.cut_solid", "差集實體");
    let (part_id, created) = doc
        .add_part_from_solid(
            &id,
            "差集實體 1",
            "ISO-10303-21;".into(),
            "h".into(),
            "x.step".into(),
        )
        .unwrap();
    assert!(created);
    assert_eq!(doc.part(&part_id).unwrap().name, "差集實體 1");
    // 從零件庫加 Instance：名稱以零件名編號、無 auto（切語系不變）
    let inst_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    assert_eq!(doc.get(&inst_id).unwrap().name(), "差集實體 1 1");
    assert_eq!(doc.get(&inst_id).unwrap().auto(), None);
    // 改名保留
    assert!(doc.rename_part(&part_id, "底座"));
    assert_eq!(doc.part(&part_id).unwrap().name, "底座");

    let circle = vec![geom::SketchEntity::Circle {
        id: "e_1".into(),
        c: [0.0, 0.0],
        r: 2.0,
    }];
    let shared = doc
        .add_shared_hole("共用孔 1".into(), circle, Vec::new(), [0.0, 0.0], 0.0)
        .unwrap();
    assert_eq!(doc.shared_hole(&shared).unwrap().name, "共用孔 1");
    assert!(doc.rename_shared_hole(&shared, "圓孔"));
    assert_eq!(doc.shared_hole(&shared).unwrap().name, "圓孔");

    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(doc.hole_spec(&spec).unwrap().name, "M6 螺孔");
    doc.update_hole_spec(
        &spec,
        "配底座的孔".into(),
        5.0,
        Some("M6 × 1.0".into()),
        Some(1.0),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(doc.hole_spec(&spec).unwrap().name, "配底座的孔");

    // 存檔不出現零件庫／共用孔／孔規格的 auto token，往返名稱不變
    let json = doc.to_project_json().unwrap();
    assert!(!json.contains("instance_of"), "{json}");
    assert!(!json.contains("default_thread_name"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.part(&part_id).unwrap().name, "底座");
    assert_eq!(back.shared_hole(&shared).unwrap().name, "圓孔");
    assert_eq!(back.hole_spec(&spec).unwrap().name, "配底座的孔");
    assert_eq!(back.get(&inst_id).unwrap().name(), "差集實體 1 1");
}

#[test]
fn v0211_auto_token_file_loads_and_roundtrips_to_plain_names() {
    // 0.21.1 存的檔：零件／共用孔／孔規格帶 auto、Instance 帶
    // instance_of token（含 arg）。載入不壞檔，名稱取 name 裡
    // 建立當下的文字；存檔後 token 消失、回到原格式。
    let json = r##"{
        "format": "Drawing123D", "version": 7, "units": "mm",
        "doc": {
            "nodes": [{
                "kind": "instance", "id": "i_1", "name": "差集實體 1 1",
                "auto": {"key": "panel.node.instance_of", "index": 1, "arg": "panel.node.cut_solid|1|"},
                "t": {"p": [0,0,0], "q": [0,0,0,1], "s": [1,1,1]},
                "part_id": "part_1"
            }, {
                "kind": "solid", "id": "s_1", "name": "方塊 1",
                "auto": {"key": "tool.prim_box.label", "index": 1},
                "t": {"p": [0,0,0], "q": [0,0,0,1], "s": [1,1,1]},
                "geom": {"type": "prim", "kind": "box", "params": {}},
                "color": "#888888"
            }],
            "part_library": {
                "parts": [{
                    "part_id": "part_1", "name": "差集實體 1",
                    "auto": {"key": "panel.node.cut_solid", "index": 1},
                    "source_name": "x.step", "source_step_hash": "h",
                    "proto_id": 0, "data": "ISO-10303-21;"
                }],
                "shared_holes": [{
                    "id": "shared_1", "name": "共用孔 1",
                    "auto": {"key": "panel.shared.default_name", "index": 1},
                    "entities": [{"type": "circle", "id": "e_1", "c": [0,0], "r": 2}],
                    "point": [0,0]
                }]
            },
            "hole_specs": [{
                "id": "spec_1", "name": "M6 螺孔",
                "auto": {"key": "panel.holes.default_thread_name", "index": 0, "arg": "M6"},
                "diameter": 5.0, "thread": "M6 × 1.0", "pitch": 1.0
            }]
        }
    }"##;
    let mut doc = Doc::default();
    doc.load_data(Doc::parse_project_json(json).unwrap());
    assert_eq!(doc.part("part_1").unwrap().name, "差集實體 1");
    assert_eq!(doc.shared_hole("shared_1").unwrap().name, "共用孔 1");
    assert_eq!(doc.hole_spec("spec_1").unwrap().name, "M6 螺孔");
    // Instance 的 0.21.1 token 清除、保留建立當下名稱
    assert_eq!(doc.get("i_1").unwrap().name(), "差集實體 1 1");
    assert_eq!(doc.get("i_1").unwrap().auto(), None);
    // 既有節點 auto 保留（0.21.0 前機制）
    assert_eq!(
        doc.get("s_1").unwrap().auto(),
        Some(&AutoName::new("tool.prim_box.label", 1))
    );
    // 存檔往返：token 不再出現，名稱不變
    let out = doc.to_project_json().unwrap();
    assert!(!out.contains("instance_of"), "{out}");
    assert!(!out.contains("default_name"), "{out}");
    assert!(!out.contains("default_thread_name"), "{out}");
    assert!(!out.contains("\"arg\""), "{out}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&out).unwrap());
    assert_eq!(back.part("part_1").unwrap().name, "差集實體 1");
    assert_eq!(back.get("i_1").unwrap().name(), "差集實體 1 1");
}

#[test]
fn auto_field_is_omitted_when_empty_and_optional_on_read() {
    // 沒有自動名稱的物體存檔時不出現 auto 欄位，舊版存的檔也能讀入
    let mut doc = Doc::default();
    let id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let mut v = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
    assert!(v.get("auto").is_none(), "{v}");
    v["auto"] = serde_json::json!({"key": "tool.prim_box.label", "index": 1});
    let back: SceneNode = serde_json::from_value(v).unwrap();
    assert_eq!(back.auto().map(|a| a.index), Some(1));
    let mut old = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("auto");
    let parsed: SceneNode = serde_json::from_value(old).unwrap();
    assert!(parsed.auto().is_none());
}

#[test]
fn constraints_field_defaults_to_empty_for_old_files() {
    // v0.18 之前存的檔沒有 constraints 欄位，讀入後視為空陣列；空陣列不寫入檔案。
    // 寫入一條約束後重讀，內容一致；刪掉欄位的舊檔讀入不壞檔。
    use geom::sketch_constraints::SketchConstraint;
    let mut doc = Doc::default();
    let id = doc.add_sketch(
        Transform::default(),
        None,
        Some("草圖 1"),
        vec![geom::SketchEntity::Line {
            id: "e_1".into(),
            a: [0.0, 0.0],
            b: [10.0, 0.0],
        }],
    );
    let v = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
    assert!(v.get("constraints").is_none(), "{v}");
    let old: SceneNode = serde_json::from_value(v).unwrap();
    assert!(matches!(&old, SceneNode::Sketch(sk) if sk.constraints.is_empty()));
    let c = SketchConstraint::Horizontal {
        enabled: true,
        id: "c_1".into(),
        line: "e_1".into(),
    };
    assert!(doc.set_sketch_constraints(&id, vec![c.clone()]));
    let v = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
    assert_eq!(v["constraints"].as_array().unwrap().len(), 1);
    let back: SceneNode = serde_json::from_value(v).unwrap();
    assert!(matches!(&back, SceneNode::Sketch(sk) if sk.constraints == vec![c]));
    let mut old = serde_json::to_value(doc.get(&id).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("constraints");
    let parsed: SceneNode = serde_json::from_value(old).unwrap();
    assert!(matches!(&parsed, SceneNode::Sketch(sk) if sk.constraints.is_empty()));
}

#[test]
fn ungroup_leaves_non_group_untouched() {
    let mut doc = Doc::default();
    let id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    assert!(doc.ungroup(&id).is_empty());
    assert_eq!(doc.nodes.len(), 1);
    assert_eq!(doc.nodes[0].id(), id);
}

#[test]
fn load_registers_annotation_ids_from_new_list() {
    use crate::annot::{Annotation, AnnotationKind};
    let mut doc = Doc::default();
    let dim = AnnotationKind::Dim {
        a: [0.0; 3],
        b: [1.0, 0.0, 0.0],
        offset: None,
        label: None,
    };
    let annotations = vec![
        Annotation {
            id: "a_900".into(),
            kind: dim.clone(),
        },
        Annotation {
            id: "a_900".into(),
            kind: dim.clone(),
        },
    ];
    // 同編號的第二筆要換號；換號後兩筆不同，之後新增的標註也不能撞到它們
    assert_eq!(
        doc.load_data(DocData {
            nodes: Vec::new(),
            annotations,
            part_library: PartLibrary::default(),
            hole_specs: Vec::new(),
            explode_percent: 0.0,
            explode_ids: Vec::new(),
            explode_overrides: Default::default(),
            display_unit: LengthUnit::Mm,
            custom_materials: Vec::new(),
            textures: Vec::new(),
            anim_clips: Vec::new(),
            physics: Default::default(),
            interact: Default::default(),
        }),
        1
    );
    let ids: Vec<String> = doc.annotations.iter().map(|a| a.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    let added = doc.add_annotation(dim);
    assert!(!ids.contains(&added), "{added}");
}

#[test]
fn new_ids_never_collide_with_loaded_ids() {
    // 模擬開啟另一次執行時存的檔：id 流水號比目前的大
    let base = ID_SEQ.load(Ordering::Relaxed) + 1000;
    let mut doc = Doc::default();
    let loaded: Vec<SceneNode> = (base..base + 20)
        .map(|n| solid(&format!("s_{n}")))
        .collect();
    let mut nodes = vec![SceneNode::Group(GroupNode {
        id: format!("g_{}", base + 500),
        name: "群組 1".into(),
        auto: None,
        t: Transform::default(),
        children: loaded,
        hidden: false,
    })];
    // V16 格式與異常大的號碼都不可讓流水號出錯
    nodes.push(solid("slx2k9a1b7q"));
    nodes.push(solid(&format!("s_{}", u64::MAX)));
    assert_eq!(
        doc.load_data(DocData {
            nodes,
            annotations: Vec::new(),
            part_library: PartLibrary::default(),
            hole_specs: Vec::new(),
            explode_percent: 0.0,
            explode_ids: Vec::new(),
            explode_overrides: Default::default(),
            display_unit: LengthUnit::Mm,
            custom_materials: Vec::new(),
            textures: Vec::new(),
            anim_clips: Vec::new(),
            physics: Default::default(),
            interact: Default::default(),
        }),
        0
    );
    let added = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let n: u64 = added.rsplit_once('_').unwrap().1.parse().unwrap();
    assert!(n > base + 500 && n < u64::MAX / 2, "{added}");
}

#[test]
fn load_repairs_duplicate_ids() {
    let mut doc = Doc::default();
    let group = SceneNode::Group(GroupNode {
        id: "g_7".into(),
        name: "群組 1".into(),
        auto: None,
        t: Transform::default(),
        children: vec![solid("s_5"), solid("s_6")],
        hidden: false,
    });
    let sketch = SceneNode::Sketch(SketchNode {
        id: "k_8".into(),
        name: "草圖 1".into(),
        auto: None,
        t: Transform::default(),
        host_id: Some("s_5".into()),
        entities: Vec::new(),
        constraints: Vec::new(),
        face_contours: None,
        hidden: false,
    });
    let nodes = vec![group, solid("s_5"), solid("s_6"), solid("s_5"), sketch];
    assert_eq!(
        doc.load_data(DocData {
            nodes,
            annotations: Vec::new(),
            part_library: PartLibrary::default(),
            hole_specs: Vec::new(),
            explode_percent: 0.0,
            explode_ids: Vec::new(),
            explode_overrides: Default::default(),
            display_unit: LengthUnit::Mm,
            custom_materials: Vec::new(),
            textures: Vec::new(),
            anim_clips: Vec::new(),
            physics: Default::default(),
            interact: Default::default(),
        }),
        3
    );
    let mut ids = Vec::new();
    all_ids(&doc.nodes, &mut ids);
    // 第一個出現者保留原 id（草圖宿主仍指向它）
    assert_eq!(&ids[..3], ["g_7", "s_5", "s_6"]);
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        ids.len(),
        "{ids:?}"
    );
    assert!(
        matches!(doc.find("k_8"), Some(SceneNode::Sketch(k)) if k.host_id.as_deref() == Some("s_5"))
    );
}

#[test]
fn save_keeps_only_custom_materials_in_use() {
    let mut doc = Doc::default();
    let b = Geom::Prim {
        kind: geom::PrimKind::Box,
        params: geom::PrimKind::Box.default_params(),
    };
    let id = doc.add_solid(b, Transform::default(), "方塊", None);
    let tex = |id: &str| geom::StoredTexture {
        id: id.into(),
        mime: "image/png".into(),
        data: "aGVsbG8=".into(),
        name: None,
    };
    doc.textures.push(tex("tex_used"));
    doc.textures.push(tex("tex_unused"));
    let mat = |id: &str, t: &str| geom::CustomMaterial {
        id: id.into(),
        name: id.into(),
        textures: geom::MaterialTextures {
            base_color: Some(geom::TextureRef {
                texture: t.into(),
                tex_coord: 0,
                transform: None,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    doc.custom_materials.push(mat("cm_used", "tex_used"));
    doc.custom_materials.push(mat("cm_unused", "tex_unused"));
    // 都沒用到：檔案不帶自訂材質，版本維持舊版號
    let json = doc.to_project_json().unwrap();
    assert!(
        !json.contains("custom_materials") && json.contains("\"version\":2"),
        "{json}"
    );
    doc.set_material(
        std::slice::from_ref(&id),
        MaterialSpec {
            preset: "default".into(),
            overlay: false,
            custom: Some("cm_used".into()),
        },
        None,
    );
    let parsed = Doc::parse_project_json(&doc.to_project_json().unwrap()).unwrap();
    let ids: Vec<_> = parsed
        .custom_materials
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(ids, ["cm_used"]);
    let tids: Vec<_> = parsed.textures.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(tids, ["tex_used"]);
    // 記憶體裡的文件不動
    assert_eq!(doc.custom_materials.len(), 2);
}

#[test]
fn custom_material_roundtrip_uses_version_9_and_old_file_defaults() {
    let mut doc = Doc::default();
    let b = Geom::Prim {
        kind: geom::PrimKind::Box,
        params: geom::PrimKind::Box.default_params(),
    };
    let id = doc.add_solid(b, Transform::default(), "方塊", None);
    // 無自訂材質時維持舊版號、欄位不寫入（舊版照開）
    let plain = doc.to_project_json().unwrap();
    assert!(plain.contains("\"version\":2"), "{plain}");
    assert!(!plain.contains("custom_materials"), "{plain}");
    let parsed_plain = Doc::parse_project_json(&plain).unwrap();
    assert!(parsed_plain.custom_materials.is_empty() && parsed_plain.textures.is_empty());

    doc.textures.push(geom::StoredTexture {
        id: "tex_1".into(),
        mime: "image/png".into(),
        data: "aGVsbG8=".into(),
        name: Some("wood".into()),
    });
    doc.custom_materials.push(geom::CustomMaterial {
        id: "cm_1".into(),
        name: "Imported Oak".into(),
        base_color: [0.5, 0.25, 0.1, 0.8],
        metallic: 0.1,
        roughness: 0.6,
        emissive: [0.01, 0.0, 0.0],
        double_sided: true,
        alpha_mode: geom::AlphaMode::Blend,
        clearcoat: 0.4,
        clearcoat_roughness: 0.2,
        textures: geom::MaterialTextures {
            base_color: Some(geom::TextureRef {
                texture: "tex_1".into(),
                tex_coord: 0,
                transform: None,
            }),
            ..Default::default()
        },
        ..Default::default()
    });
    doc.set_material(
        std::slice::from_ref(&id),
        MaterialSpec {
            preset: "default".into(),
            overlay: false,
            custom: Some("cm_1".into()),
        },
        None,
    );
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":9"), "含自訂材質須升 9：{json}");
    let parsed = Doc::parse_project_json(&json).unwrap();
    assert_eq!(parsed.custom_materials.len(), 1);
    assert_eq!(parsed.custom_materials[0].name, "Imported Oak");
    assert_eq!(parsed.custom_materials[0].base_color, [0.5, 0.25, 0.1, 0.8]);
    assert_eq!(parsed.textures[0].data, "aGVsbG8=");
    // 版本 14（未來）明確拒絕
    let future = json.replace("\"version\":9", "\"version\":15");
    assert!(Doc::parse_project_json(&future).is_err());

    // 刪除保護：仍被引用擋下；解除引用後可刪且孤兒貼圖一併清掉
    assert_eq!(doc.delete_custom_material("cm_1"), Err(1));
    doc.set_material(
        std::slice::from_ref(&id),
        MaterialSpec {
            preset: "default".into(),
            overlay: false,
            custom: None,
        },
        None,
    );
    assert_eq!(doc.delete_custom_material("cm_1"), Ok(()));
    assert!(doc.custom_materials.is_empty() && doc.textures.is_empty());
    assert!(!doc.has_custom_material_data());
}

#[test]
fn mesh_uv_roundtrip_uses_version_9() {
    let mut doc = Doc::default();
    let mesh = Geom::Mesh {
        data: "AAAA".into(),
        hash: "h".into(),
        name: Some("m".into()),
        uv: Some("AAAAAA==".into()),
    };
    doc.add_solid(mesh, Transform::default(), "網格", None);
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":9"), "含 UV 須升 9：{json}");
    let parsed = Doc::parse_project_json(&json).unwrap();
    match &parsed.nodes[0] {
        SceneNode::Solid(s) => match &s.geom {
            Geom::Mesh { uv, .. } => assert_eq!(uv.as_deref(), Some("AAAAAA==")),
            other => panic!("expected mesh, got {other:?}"),
        },
        other => panic!("expected solid, got {other:?}"),
    }
}

#[test]
fn d123_roundtrip_and_undo_redo() {
    let mut doc = Doc::default();
    let mut hist = History::default();
    let b = Geom::Prim {
        kind: geom::PrimKind::Box,
        params: [("w".into(), 10.0), ("d".into(), 20.0), ("h".into(), 30.0)].into(),
    };
    hist.push(&doc.to_data());
    let id = doc.add_solid(b, Transform::default(), "方塊", None);
    assert_eq!(doc.nodes.len(), 1);
    doc.translate(std::slice::from_ref(&id), [5.0, 0.0, 0.0]);
    let json = doc.to_project_json().unwrap();
    let parsed = Doc::parse_project_json(&json).unwrap();
    assert_eq!(parsed.nodes.len(), 1);

    let prev = hist.undo(&doc.to_data()).unwrap();
    doc.load_data(prev);
    assert_eq!(doc.nodes.len(), 0);
    let next = hist.redo(&doc.to_data()).unwrap();
    doc.load_data(next);
    assert_eq!(doc.nodes.len(), 1);
}

#[test]
fn snap_face_makes_normals_opposite_and_points_coincide() {
    let t = Transform {
        p: [5.0, 6.0, 7.0],
        ..Default::default()
    };
    let local = t_to_mat(&t).inverse();
    // 一般角度，以及兩法向相同（需翻轉 180°）
    for to_normal in [
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [0.6, 0.0, 0.8],
    ] {
        let (ps, ns, pt) = (
            DVec3::new(5.0, 6.0, 17.0),
            DVec3::Z,
            DVec3::new(40.0, 2.0, 3.0),
        );
        let out = snap_face_to_face(&t, ps.to_array(), ns.to_array(), pt.to_array(), to_normal);
        let m = t_to_mat(&out);
        let moved = m.transform_point3(local.transform_point3(ps));
        let n = m.transform_vector3(local.transform_vector3(ns));
        assert!((moved - pt).length() < 1e-9, "{moved:?}");
        assert!((n + DVec3::from_array(to_normal)).length() < 1e-9, "{n:?}");
    }
}

#[test]
fn rotate_scale_material_and_prim_params() {
    let mut doc = Doc::default();
    let b = Geom::Prim {
        kind: geom::PrimKind::Box,
        params: geom::PrimKind::Box.default_params(),
    };
    let id = doc.add_solid(
        b,
        Transform {
            p: [10.0, 0.0, 0.0],
            ..Default::default()
        },
        "方塊",
        None,
    );
    doc.rotate(
        std::slice::from_ref(&id),
        [0.0, 0.0, 1.0],
        std::f64::consts::FRAC_PI_2,
        [0.0, 0.0, 0.0],
    );
    let t = doc.get(&id).unwrap().transform();
    assert!(t.p[0].abs() < 1e-6 && (t.p[1] - 10.0).abs() < 1e-6);

    doc.scale(
        std::slice::from_ref(&id),
        [2.0, 1.0, 0.5],
        Some([0.0, 0.0, 0.0]),
    );
    let t2 = doc.get(&id).unwrap().transform();
    assert_eq!(t2.s, [2.0, 1.0, 0.5]);

    doc.set_material(
        std::slice::from_ref(&id),
        MaterialSpec {
            preset: "brushed-aluminum".into(),
            overlay: false,
            custom: None,
        },
        Some("#ff5500"),
    );
    if let SceneNode::Solid(s) = doc.get(&id).unwrap() {
        assert_eq!(s.mat.as_ref().unwrap().preset, "brushed-aluminum");
        assert_eq!(s.color, "#ff5500");
    } else {
        panic!("expected solid");
    }

    doc.set_prim_params(&id, [("w".into(), 35.0)].into())
        .unwrap();
    assert!(
        doc.set_prim_params(&id, [("w".into(), -5.0)].into())
            .is_err()
    );

    let deg = quat_to_euler_deg(euler_deg_to_quat([15.0, -30.0, 45.0]));
    assert!((deg[0] - 15.0).abs() < 1e-2);
    assert!((deg[1] + 30.0).abs() < 1e-2);
    assert!((deg[2] - 45.0).abs() < 1e-2);
}

fn assembly_instance(id: &str, proto_id: u32, tx: f64) -> AssemblyInstance {
    let mut matrix = [0.0; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[12] = tx;
    matrix[15] = 1.0;
    AssemblyInstance {
        id: id.into(),
        proto_id,
        matrix,
        name: None,
        parent: None,
        color: None,
        hidden: false,
        part_id: None,
        holes: Vec::new(),
        shared_holes: Vec::new(),
        explode_dir: None,
        explode_dist: None,
    }
}

fn doc_with_assembly() -> (Doc, String) {
    let mut doc = Doc::default();
    let mut second = assembly_instance("", 1, 20.0);
    second.color = Some("#ff0000".into());
    let id = doc.add_assembly(
        "motor.step",
        "motor.step".into(),
        "hash1".into(),
        Some("/tmp/motor.step".into()),
        "ISO-10303-21;".into(),
        vec![
            AssemblyProto {
                proto_id: 0,
                name: None,
                color: Some("#00ff00".into()),
            },
            AssemblyProto {
                proto_id: 1,
                name: None,
                color: None,
            },
        ],
        vec![
            assembly_instance("", 0, 0.0),
            second,
            assembly_instance("", 0, 40.0),
        ],
    );
    (doc, id)
}

#[test]
fn assembly_roundtrip_uses_version_5_and_keeps_fields() {
    let (doc, id) = doc_with_assembly();
    let asm = doc.assembly(&id).unwrap();
    assert_eq!(asm.name, "motor.step 1");
    assert_eq!(asm.instances.len(), 3);
    // 空白的實例 id 由 add_assembly 補上且不重複
    assert!(asm.instances.iter().all(|i| i.id.starts_with("i_")));
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":5"), "{json}");
    assert!(json.contains("\"kind\":\"assembly\""), "{json}");
    let data = Doc::parse_project_json(&json).unwrap();
    let mut back = Doc::default();
    back.load_data(data);
    let asm = back.assembly(&id).unwrap();
    assert_eq!(asm.source_name, "motor.step");
    assert_eq!(asm.source_hash, "hash1");
    assert_eq!(asm.source_path.as_deref(), Some("/tmp/motor.step"));
    assert_eq!(asm.data, "ISO-10303-21;");
    assert_eq!(asm.protos.len(), 2);
    assert_eq!(asm.protos[0].color.as_deref(), Some("#00ff00"));
    assert_eq!(asm.instances[1].color.as_deref(), Some("#ff0000"));
    assert_eq!(asm.instances[2].matrix[12], 40.0);

    // 沒有組裝時仍寫版本 2，舊檔（無組裝節點）照常可讀
    let mut plain = Doc::default();
    plain.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let json = plain.to_project_json().unwrap();
    assert!(json.contains("\"version\":2"), "{json}");
    assert_eq!(Doc::parse_project_json(&json).unwrap().nodes.len(), 1);
    // 比 13 更新的版本拒絕開啟
    let newer = json.replace("\"version\":2", "\"version\":15");
    assert!(Doc::parse_project_json(&newer).is_err());
}

#[test]
fn assembly_flatten_expands_instances_and_skips_hidden() {
    let (mut doc, id) = doc_with_assembly();
    let flat = doc.flatten(false);
    assert_eq!(flat.len(), 3);
    assert!(
        flat.iter()
            .all(|f| f.top_id == id && f.instance_id == Some(f.id))
    );
    assert!(
        matches!(&*flat[0].geom, Geom::Imported { part: Some(0), hash, .. } if hash == "hash1")
    );
    // 顏色：實例色優先，其次原型色
    assert_eq!(&*flat[0].color, "#00ff00");
    assert_eq!(&*flat[1].color, "#ff0000");
    assert!((flat[1].world.transform_point3(DVec3::ZERO).x - 20.0).abs() < 1e-9);

    let inst_id = doc.assembly(&id).unwrap().instances[1].id.clone();
    assert!(doc.set_instance_hidden(&id, &inst_id, true));
    assert!(!doc.set_instance_hidden(&id, "i_nope", true));
    assert!(!doc.set_instance_hidden("asm_nope", &inst_id, true));
    assert_eq!(doc.flatten(false).len(), 2);
    let all = doc.flatten(true);
    assert_eq!(all.len(), 3);
    assert!(all.iter().find(|f| f.id == inst_id).unwrap().hidden);

    // 組裝本身隱藏時整棵跳過；ungroup 不會把組裝拆掉
    doc.set_hidden(std::slice::from_ref(&id), true);
    assert!(doc.flatten(false).is_empty());
    assert!(doc.ungroup(&id).is_empty());
    assert_eq!(doc.nodes.len(), 1);
}

#[test]
fn reimport_assembly_keeps_hidden_color_name_and_id_by_index_and_proto() {
    let (mut doc, id) = doc_with_assembly();
    let first_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    assert!(doc.set_instance_hidden(&id, &first_id, true));
    doc.set_color(std::slice::from_ref(&id), "#123456");
    // 第二顆改名（直接寫欄位，模擬之後 UI 的實例改名）
    if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
        a.instances[1].name = Some("轉子".into());
    }
    let ok = doc.reimport_assembly(
        &id,
        "motor-v2.step".into(),
        "hash2".into(),
        None,
        "ISO-10303-21;v2".into(),
        vec![AssemblyProto {
            proto_id: 0,
            name: None,
            color: None,
        }],
        // index 0/1 同 proto；index 2 換了 proto，不保留舊狀態
        vec![
            assembly_instance("", 0, 1.0),
            assembly_instance("", 1, 2.0),
            assembly_instance("", 1, 3.0),
        ],
    );
    assert!(ok);
    let asm = doc.assembly(&id).unwrap();
    assert_eq!(asm.source_hash, "hash2");
    assert_eq!(asm.name, "motor.step 1");
    assert_eq!(asm.instances[0].id, first_id);
    assert!(asm.instances[0].hidden);
    assert_eq!(asm.instances[0].color.as_deref(), Some("#123456"));
    assert_eq!(asm.instances[1].name.as_deref(), Some("轉子"));
    assert_eq!(asm.instances[1].color.as_deref(), Some("#123456"));
    assert!(!asm.instances[2].hidden);
    assert_eq!(asm.instances[2].color, None);
    assert!(!doc.reimport_assembly(
        "asm_nope",
        "x".into(),
        "h".into(),
        None,
        "d".into(),
        Vec::new(),
        Vec::new()
    ));
}

#[test]
fn assembly_clone_fresh_reids_instances_and_remaps_parent() {
    let mut doc = Doc::default();
    let mut child = assembly_instance("i_child", 0, 10.0);
    child.parent = Some("i_root".into());
    let mut orphan = assembly_instance("i_orphan", 0, 20.0);
    orphan.parent = Some("i_missing".into());
    let id = doc.add_assembly(
        "asm.step",
        "asm.step".into(),
        "h".into(),
        None,
        "data".into(),
        vec![AssemblyProto {
            proto_id: 0,
            name: None,
            color: None,
        }],
        vec![assembly_instance("i_root", 0, 0.0), child, orphan],
    );
    // parent 指向不存在實例的在 add_assembly 時已清掉
    assert_eq!(doc.assembly(&id).unwrap().instances[2].parent, None);
    let clip = doc.copy_nodes(std::slice::from_ref(&id));
    let pasted = doc.paste(&clip, [0.0, 0.0, 0.0]);
    let copy = doc.assembly(&pasted[0]).unwrap();
    let old_ids: Vec<&str> = doc
        .assembly(&id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.as_str())
        .collect();
    assert!(
        copy.instances
            .iter()
            .all(|i| !old_ids.contains(&i.id.as_str()))
    );
    assert_eq!(
        copy.instances[1].parent.as_deref(),
        Some(copy.instances[0].id.as_str())
    );
    assert_eq!(copy.instances[2].parent, None);
}

#[test]
fn load_repairs_duplicate_instance_ids() {
    let (doc, _id) = doc_with_assembly();
    let mut data = doc.to_data();
    if let SceneNode::Assembly(a) = &mut data.nodes[0] {
        a.instances[1].id = a.instances[0].id.clone();
        a.instances[2].id = a.id.clone();
    }
    let mut back = Doc::default();
    assert_eq!(back.load_data(data), 2);
    let asm = match &back.nodes[0] {
        SceneNode::Assembly(a) => a,
        _ => panic!("expected assembly"),
    };
    let mut ids: Vec<&str> = vec![asm.id.as_str()];
    ids.extend(asm.instances.iter().map(|i| i.id.as_str()));
    assert_eq!(
        ids.iter().collect::<HashSet<_>>().len(),
        ids.len(),
        "{ids:?}"
    );
}

#[test]
fn nurbs_project_roundtrip_uses_version_4() {
    let surface = geom::nurbs::NurbsSurfaceData {
        degree_u: 1,
        degree_v: 1,
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
        count_u: 2,
        count_v: 2,
        points: vec![
            [0.0, 0.0, 0.0],
            [0.0, 20.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 20.0, 0.0],
        ],
        weights: vec![1.0; 4],
    };
    let mut doc = Doc::default();
    doc.add_solid(
        Geom::nurbs(surface, false),
        Transform::default(),
        "自由曲面",
        None,
    );
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":4"));
    let data = Doc::parse_project_json(&json).unwrap();
    assert_eq!(data.nodes.len(), 1);

    let mut plain = Doc::default();
    plain.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    assert!(plain.to_project_json().unwrap().contains("\"version\":2"));
}

fn flat_imported(f: &FlatSolid) -> (String, Option<u32>) {
    match &*f.geom {
        Geom::Imported { hash, part, .. } => (hash.clone(), *part),
        other => panic!("expected imported geom, got {other:?}"),
    }
}

#[test]
fn part_library_links_instances_and_edits_apply_to_all() {
    let (mut doc, id) = doc_with_assembly();
    // 名稱空白、組裝／原型不存在都失敗且不留殘留
    assert!(doc.add_part_from_assembly(&id, 0, "  ").is_err());
    assert!(doc.add_part_from_assembly("asm_nope", 0, "螺絲").is_err());
    assert!(doc.add_part_from_assembly(&id, 9, "螺絲").is_err());
    assert!(doc.part_library.is_empty());

    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    assert!(part_id.starts_with("part_"));
    // 重複納入被擋
    assert_eq!(
        doc.add_part_from_assembly(&id, 0, "螺絲").unwrap_err(),
        "已在零件庫中"
    );
    assert_eq!(doc.part_library.parts.len(), 1);
    assert_eq!(
        doc.part_for_proto("hash1", 0).map(|p| p.part_id.as_str()),
        Some(part_id.as_str())
    );
    // proto 0 的兩顆實例被連結，proto 1 的沒有
    let asm = doc.assembly(&id).unwrap();
    assert_eq!(asm.instances[0].part_id.as_deref(), Some(part_id.as_str()));
    assert_eq!(asm.instances[1].part_id, None);
    assert_eq!(asm.instances[2].part_id.as_deref(), Some(part_id.as_str()));
    assert_eq!(doc.part_ref_count(&part_id), 2);
    // 條目預設色取原型色
    assert_eq!(
        doc.part(&part_id).unwrap().color.as_deref(),
        Some("#00ff00")
    );

    // 改零件預設色：未覆寫的連結實例跟著變；先給第一顆覆寫色，它就不跟著變
    if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
        a.instances[0].color = Some("#111111".into());
    }
    assert!(doc.set_part_color(&part_id, Some("#0000ff".into())));
    let flat = doc.flatten(false);
    assert_eq!(&*flat[0].color, "#111111");
    assert_eq!(&*flat[1].color, "#ff0000");
    assert_eq!(&*flat[2].color, "#0000ff");

    // 重新匯入零件換幾何：全部連結實例的 hash 一起變，未連結的維持組裝 hash；
    // color 給 None 時保留舊預設色
    assert!(doc.reimport_part(
        &part_id,
        "ISO-10303-21;screw-v2".into(),
        "hash-screw-v2".into(),
        "screw-v2.step".into(),
        None,
        0,
        None,
    ));
    assert_eq!(
        doc.part(&part_id).unwrap().color.as_deref(),
        Some("#0000ff")
    );
    let flat = doc.flatten(false);
    assert_eq!(flat_imported(&flat[0]), ("hash-screw-v2".into(), Some(0)));
    assert_eq!(flat_imported(&flat[1]), ("hash1".into(), Some(1)));
    assert_eq!(flat_imported(&flat[2]), ("hash-screw-v2".into(), Some(0)));
    assert_eq!(&*flat[2].color, "#0000ff");
    assert!(!doc.reimport_part(
        "part_nope",
        "d".into(),
        "h".into(),
        "n".into(),
        None,
        0,
        None
    ));
}

#[test]
fn add_instance_shares_part_and_delete_part_is_blocked_while_referenced() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    assert!(
        doc.add_instance("part_nope", Transform::default())
            .is_none()
    );

    let t = Transform {
        p: [100.0, 0.0, 0.0],
        ..Default::default()
    };
    let node_id = doc.add_instance(&part_id, t).unwrap();
    assert_eq!(doc.get(&node_id).unwrap().name(), "螺絲 1");
    assert_eq!(doc.part_ref_count(&part_id), 3);
    // flatten 多一個共用同一 hash+part 的實例，本身是頂層節點
    let flat = doc.flatten(false);
    assert_eq!(flat.len(), 4);
    let added = flat.iter().find(|f| f.id == node_id).unwrap();
    assert_eq!(flat_imported(added), ("hash1".into(), Some(0)));
    assert_eq!(added.top_id, node_id);
    assert_eq!(added.instance_id, None);
    assert!((added.world.transform_point3(DVec3::ZERO).x - 100.0).abs() < 1e-9);

    // 被引用時刪不掉，回報引用數；不存在回 Err(0)
    assert_eq!(doc.delete_part(&part_id), Err(3));
    assert_eq!(doc.delete_part("part_nope"), Err(0));
    // 刪掉 Instance 節點與組裝後引用歸零，可以刪
    doc.remove(&[node_id, id]);
    assert_eq!(doc.part_ref_count(&part_id), 0);
    // 來源組裝已刪，零件庫條目自帶 blob 仍可加入 Instance
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    assert_eq!(doc.flatten(false).len(), 1);
    doc.remove(std::slice::from_ref(&node_id));
    assert_eq!(doc.delete_part(&part_id), Ok(()));
    assert!(doc.part_library.is_empty());
}

#[test]
fn apply_part_edit_holes_syncs_assembly_instances_empty_template() {
    // 組裝來源零件（模板為空，舊檔亦然）：連結的組裝實例各有
    // instance-local 孔，編輯場景新打的孔要補到全部連結實例、
    // 未連結實例不動、local 孔保留並跟著幾何換座標
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    let local = HoleFeature {
        id: "hole_local".into(),
        position: [1.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: "spec_1".into(),
        depth_override: None,
    };
    if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
        a.instances[0].holes.push(local.clone());
        a.instances[1].holes.push(local);
    }
    let new_hole = HoleFeature {
        id: "hole_new".into(),
        position: [-1.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: "spec_1".into(),
        depth_override: Some(HoleDepth::Blind(6.0)),
    };
    let world = DMat4::from_translation(DVec3::new(0.0, 0.0, 5.0));
    assert!(doc.apply_part_edit_holes(
        &part_id,
        &[],
        &[],
        std::slice::from_ref(&new_hole),
        &[],
        world,
    ));
    assert!(!doc.apply_part_edit_holes("part_nope", &[], &[], &[], &[], world));
    let asm = doc.assembly(&id).unwrap();
    // 連結實例 0：local 保留（z 10→15）＋新孔補入（z 15、盲孔深不變）
    assert_eq!(asm.instances[0].holes.len(), 2);
    assert!(asm.instances[0].holes.iter().all(|h| h.position[2] == 15.0));
    // 未連結實例 1：不動
    assert_eq!(asm.instances[1].holes.len(), 1);
    assert_eq!(asm.instances[1].holes[0].position[2], 10.0);
    // 連結實例 2：補新孔
    assert_eq!(asm.instances[2].holes.len(), 1);
    assert_eq!(asm.instances[2].holes[0].position, [-1.0, 0.0, 15.0]);
    // 模板換成新孔（原型座標），之後新增零件繼承
    let entry = doc.part(&part_id).unwrap();
    assert_eq!(entry.holes.len(), 1);
    assert_eq!(entry.holes[0].position, [-1.0, 0.0, 15.0]);
    assert_eq!(entry.holes[0].depth_override, Some(HoleDepth::Blind(6.0)));
}

#[test]
fn instance_clone_fresh_reids_node_and_holes_but_keeps_part() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    if let Some(SceneNode::Instance(i)) = doc.find_mut(&node_id) {
        i.holes.push(HoleFeature {
            id: "hole_1".into(),
            position: [1.0, 2.0, 3.0],
            direction: [0.0, 0.0, -1.0],
            spec_id: "spec_1".into(),
            depth_override: None,
        });
    }
    let clip = doc.copy_nodes(std::slice::from_ref(&node_id));
    let pasted = doc.paste(&clip, [10.0, 0.0, 0.0]);
    assert_ne!(pasted[0], node_id);
    match doc.get(&pasted[0]) {
        Some(SceneNode::Instance(i)) => {
            assert_eq!(i.part_id, part_id);
            assert_eq!(i.holes.len(), 1);
            assert_ne!(i.holes[0].id, "hole_1");
            assert_eq!(i.t.p[0], 10.0);
        }
        other => panic!("expected instance node, got {other:?}"),
    }
    assert_eq!(doc.part_ref_count(&part_id), 4);
}

#[test]
fn solid_to_part_library_converts_node_and_shares_geometry() {
    let mut doc = Doc::default();
    let t = Transform {
        p: [10.0, 20.0, 0.0],
        s: [2.0, 1.0, 1.0],
        ..Default::default()
    };
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        t.clone(),
        "底座",
        Some("#123456"),
    );
    // 失敗不留殘留：名稱空白、節點不存在、blob 空白
    assert!(
        doc.add_part_from_solid(&solid_id, "  ", "STEP".into(), "h".into(), "x.step".into())
            .is_err()
    );
    assert!(
        doc.add_part_from_solid("s_nope", "底座", "STEP".into(), "h".into(), "x.step".into())
            .is_err()
    );
    assert!(
        doc.add_part_from_solid(&solid_id, "底座", " ".into(), "h".into(), "x.step".into())
            .is_err()
    );
    assert!(doc.part_library.is_empty());
    assert!(matches!(doc.get(&solid_id), Some(SceneNode::Solid(_))));

    let (part_id, created) = doc
        .add_part_from_solid(
            &solid_id,
            "底座零件",
            "ISO-10303-21;base".into(),
            "hash-base".into(),
            "底座零件.step".into(),
        )
        .unwrap();
    assert!(created);
    // 原節點就地轉 Instance：id／名稱／擺放保留，顏色進零件預設色
    match doc.get(&solid_id) {
        Some(SceneNode::Instance(i)) => {
            assert_eq!(i.part_id, part_id);
            assert_eq!(i.name, "底座 1");
            assert_eq!(i.t, t);
            assert_eq!(i.color, None);
            assert!(!i.hidden);
        }
        other => panic!("expected instance node, got {other:?}"),
    }
    let entry = doc.part(&part_id).unwrap();
    assert_eq!(entry.name, "底座零件");
    assert_eq!(entry.proto_id, 0);
    assert_eq!(entry.color.as_deref(), Some("#123456"));
    assert_eq!(doc.part_ref_count(&part_id), 1);
    let flat = doc.flatten(false);
    assert_eq!(flat.len(), 1);
    assert_eq!(flat_imported(&flat[0]), ("hash-base".into(), Some(0)));
    assert_eq!(&*flat[0].color, "#123456");

    // 第二個 Instance 共用同一幾何；改預設色／重新匯入全部一起變
    let second = doc
        .add_instance(
            &part_id,
            Transform {
                p: [50.0, 0.0, 0.0],
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(doc.part_ref_count(&part_id), 2);
    assert!(doc.set_part_color(&part_id, Some("#00ff00".into())));
    assert!(doc.flatten(false).iter().all(|f| &*f.color == "#00ff00"));
    assert!(doc.reimport_part(
        &part_id,
        "ISO-10303-21;base-v2".into(),
        "hash-base-v2".into(),
        "base-v2.step".into(),
        None,
        0,
        None
    ));
    assert!(
        doc.flatten(false)
            .iter()
            .all(|f| flat_imported(f) == ("hash-base-v2".into(), Some(0)))
    );

    // 隱藏保留：藏起轉換後的 Instance，flatten 排除、含隱藏時仍在
    doc.set_hidden(std::slice::from_ref(&solid_id), true);
    assert_eq!(doc.flatten(false).len(), 1);
    assert_eq!(doc.flatten(true).len(), 2);

    // roundtrip：一般實體納入的條目與 STEP 零件同格式，寫版本 5
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":5"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.part(&part_id).unwrap().name, "底座零件");
    assert_eq!(back.part_ref_count(&part_id), 2);
    assert!(matches!(back.get(&second), Some(SceneNode::Instance(i)) if i.part_id == part_id));

    // 同 STEP 雜湊的第二顆實體直接連結既有條目，不重複建
    let other = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "底座",
        None,
    );
    let (again, created) = doc
        .add_part_from_solid(
            &other,
            "別的名字",
            "ISO-10303-21;base-v2".into(),
            "hash-base-v2".into(),
            "x.step".into(),
        )
        .unwrap();
    assert_eq!(again, part_id);
    assert!(!created);
    assert_eq!(doc.part_library.parts.len(), 1);
    assert_eq!(doc.part_ref_count(&part_id), 3);
}

#[test]
fn solid_in_group_converts_in_place_and_group_itself_is_rejected() {
    let mut doc = Doc::default();
    let a = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "甲",
        None,
    );
    let b = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Cylinder,
            params: Default::default(),
        },
        Transform {
            p: [30.0, 0.0, 0.0],
            ..Default::default()
        },
        "乙",
        None,
    );
    let group_id = doc.group(&[a.clone(), b.clone()], Some("組")).unwrap();
    // 群組本身不能整組納入，失敗不留殘留
    assert!(
        doc.add_part_from_solid(
            &group_id,
            "組零件",
            "STEP".into(),
            "h".into(),
            "g.step".into()
        )
        .is_err()
    );
    assert!(doc.part_library.is_empty());
    // 群組內的實體可以，就地轉 Instance、群組結構不變
    let (part_id, _) = doc
        .add_part_from_solid(
            &a,
            "甲零件",
            "ISO-10303-21;a".into(),
            "hash-a".into(),
            "甲零件.step".into(),
        )
        .unwrap();
    assert!(matches!(doc.find(&a), Some(SceneNode::Instance(i)) if i.part_id == part_id));
    assert!(matches!(doc.get(&group_id), Some(SceneNode::Group(g)) if g.children.len() == 2));
    assert_eq!(doc.flatten(false).len(), 2);
    assert_eq!(doc.part_ref_count(&part_id), 1);
}

#[test]
fn part_library_roundtrip_version_5_and_old_file_without_field() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":5"), "{json}");
    assert!(json.contains("\"part_library\""), "{json}");
    assert!(json.contains("\"kind\":\"instance\""), "{json}");
    let data = Doc::parse_project_json(&json).unwrap();
    let mut back = Doc::default();
    back.load_data(data);
    assert_eq!(back.part_library.parts.len(), 1);
    assert_eq!(back.part(&part_id).unwrap().name, "螺絲");
    assert_eq!(back.part_ref_count(&part_id), 3);
    assert!(matches!(back.get(&node_id), Some(SceneNode::Instance(i)) if i.part_id == part_id));
    assert_eq!(back.flatten(false).len(), 4);

    // 只有零件庫、沒有組裝／Instance 節點時也寫版本 5
    back.remove(&[node_id, id]);
    let json = back.to_project_json().unwrap();
    assert!(json.contains("\"version\":5"), "{json}");

    // 舊檔 JSON 沒有 part_library 欄位：可讀且零件庫為空
    let mut plain = Doc::default();
    plain.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let json = plain.to_project_json().unwrap();
    assert!(!json.contains("part_library"), "{json}");
    let data = Doc::parse_project_json(&json).unwrap();
    assert!(data.part_library.is_empty());
}

#[test]
fn orphan_part_reference_falls_back_to_assembly_proto() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    // 模擬零件庫條目遺失（孤兒引用）：組裝實例退回原型幾何、不消失；
    // Instance 節點則跳過不輸出
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    doc.part_library.parts.clear();
    let flat = doc.flatten(false);
    assert_eq!(flat.len(), 3);
    assert!(flat.iter().all(|f| f.id != node_id));
    assert_eq!(flat_imported(&flat[0]), ("hash1".into(), Some(0)));
    assert_eq!(&*flat[0].color, "#00ff00");
}

#[test]
fn reimport_assembly_keeps_part_id_and_holes() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    if let Some(SceneNode::Assembly(a)) = doc.find_mut(&id) {
        a.instances[0].holes.push(HoleFeature {
            id: "hole_1".into(),
            position: [0.0, 0.0, 0.0],
            direction: [0.0, 0.0, -1.0],
            spec_id: "spec_1".into(),
            depth_override: None,
        });
    }
    let ok = doc.reimport_assembly(
        &id,
        "motor-v2.step".into(),
        "hash2".into(),
        None,
        "ISO-10303-21;v2".into(),
        vec![
            AssemblyProto {
                proto_id: 0,
                name: None,
                color: None,
            },
            AssemblyProto {
                proto_id: 1,
                name: None,
                color: None,
            },
        ],
        vec![
            assembly_instance("", 0, 0.0),
            assembly_instance("", 1, 20.0),
            assembly_instance("", 0, 40.0),
        ],
    );
    assert!(ok);
    let asm = doc.assembly(&id).unwrap();
    assert_eq!(asm.instances[0].part_id.as_deref(), Some(part_id.as_str()));
    assert_eq!(asm.instances[0].holes.len(), 1);
    assert_eq!(asm.instances[0].holes[0].id, "hole_1");
    assert_eq!(asm.instances[2].part_id.as_deref(), Some(part_id.as_str()));
    assert_eq!(doc.part_ref_count(&part_id), 2);
}

fn hole_cutter_radius(f: &FlatSolid) -> f64 {
    match &*f.geom {
        Geom::Bool {
            op: BoolOp::Cut,
            groups,
        } => match &groups[1][0].geom {
            Geom::Prim {
                kind: geom::PrimKind::Cylinder,
                params,
            } => params["r"],
            // 真牙型刀具：小徑半徑 = 公稱徑/2 − 牙高（clearance）
            Geom::Prim {
                kind: geom::PrimKind::Thread,
                params,
            } => params["d"] / 2.0 - params["clearance"],
            other => panic!("expected hole cutter, got {other:?}"),
        },
        other => panic!("expected hole boolean, got {other:?}"),
    }
}

#[test]
fn hole_is_instance_local_and_spec_edit_updates_all_referencing_holes() {
    let (mut doc, id) = doc_with_assembly();
    let ids: Vec<String> = doc
        .assembly(&id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();
    let spec_a = doc
        .add_hole_spec(
            "孔 A：配 M6 螺絲".into(),
            6.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    // 只在 proto 0 的兩顆實例打孔；proto 1 那顆不打
    doc.add_hole(
        Some(&id),
        &ids[0],
        [1.0, 2.0, 10.0],
        [0.0, 0.0, 2.0],
        &spec_a,
    )
    .unwrap();
    doc.add_hole(
        Some(&id),
        &ids[2],
        [1.0, 2.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec_a,
    )
    .unwrap();
    // 方向正規化存入
    assert_eq!(
        doc.holes_for(Some(&id), &ids[0]).unwrap()[0].direction,
        [0.0, 0.0, 1.0]
    );
    let flat = doc.flatten(false);
    assert_eq!(hole_cutter_radius(&flat[0]), 3.0);
    // 沒打孔的實例維持共用 Imported 幾何，不受影響
    assert!(matches!(
        &*flat[1].geom,
        Geom::Imported { part: Some(1), .. }
    ));
    assert_eq!(hole_cutter_radius(&flat[2]), 3.0);
    let before = flat[0].geom.clone().into_owned();

    // 改規格內容：全部引用孔 A 的孔一起變徑，幾何（與 geom_key 輸入）跟著變
    doc.update_hole_spec(
        &spec_a,
        "孔 A：配 M6 螺絲".into(),
        10.0,
        Some("M6 × 1.0".into()),
        Some(1.0),
        None,
        None,
        None,
    )
    .unwrap();
    let flat = doc.flatten(false);
    assert_eq!(hole_cutter_radius(&flat[0]), 5.0);
    assert_eq!(hole_cutter_radius(&flat[2]), 5.0);
    assert_ne!(before, flat[0].geom.clone().into_owned());
    assert!(matches!(
        &*flat[1].geom,
        Geom::Imported { part: Some(1), .. }
    ));
    assert_eq!(doc.hole_spec_ref_count(&spec_a), 2);
}

#[test]
fn hole_batch_and_single_spec_replace_and_delete_referenced_spec() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    let ids: Vec<String> = doc
        .assembly(&id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();
    let spec_a = doc
        .add_hole_spec("孔 A".into(), 6.0, None, None, None, None, None)
        .unwrap();
    let spec_b = doc
        .add_hole_spec("孔 B".into(), 8.0, None, None, None, None, None)
        .unwrap();
    let hole0 = doc
        .add_hole(Some(&id), &ids[0], [0.0; 3], [0.0, 0.0, 1.0], &spec_a)
        .unwrap();
    doc.add_hole(Some(&id), &ids[2], [0.0; 3], [0.0, 0.0, 1.0], &spec_a)
        .unwrap();
    doc.add_hole(None, &node_id, [0.0; 3], [0.0, 0.0, 1.0], &spec_a)
        .unwrap();

    // 單顆改規格只影響那一顆
    doc.set_hole_spec(Some(&id), &ids[0], &hole0, &spec_b)
        .unwrap();
    assert_eq!(
        doc.holes_for(Some(&id), &ids[0]).unwrap()[0].spec_id,
        spec_b
    );
    assert_eq!(
        doc.holes_for(Some(&id), &ids[2]).unwrap()[0].spec_id,
        spec_a
    );
    assert_eq!(doc.holes_for(None, &node_id).unwrap()[0].spec_id, spec_a);

    // 單一 Instance 內批次換規格：只改該 Instance
    assert_eq!(
        doc.replace_hole_spec(&spec_a, &spec_b, Some((Some(&id), &ids[2])))
            .unwrap(),
        1
    );
    assert_eq!(
        doc.holes_for(Some(&id), &ids[2]).unwrap()[0].spec_id,
        spec_b
    );
    assert_eq!(doc.holes_for(None, &node_id).unwrap()[0].spec_id, spec_a);

    // 全檔案批次換規格：剩下的孔 A 一次改完
    assert_eq!(doc.replace_hole_spec(&spec_a, &spec_b, None).unwrap(), 1);
    assert_eq!(doc.hole_spec_ref_count(&spec_a), 0);
    assert_eq!(doc.hole_spec_ref_count(&spec_b), 3);

    // 被引用的規格刪不掉並回報引用數；沒被引用的可以刪；不存在回 Err(0)
    assert_eq!(doc.delete_hole_spec(&spec_b), Err(3));
    assert_eq!(doc.delete_hole_spec("spec_nope"), Err(0));
    assert_eq!(doc.delete_hole_spec(&spec_a), Ok(()));
    // 同規格批次更換與不存在的規格被擋
    assert!(doc.replace_hole_spec(&spec_b, &spec_b, None).is_err());
    assert!(doc.replace_hole_spec(&spec_b, "spec_nope", None).is_err());

    // 刪單顆孔
    assert!(doc.delete_hole(Some(&id), &ids[0], &hole0));
    assert!(doc.holes_for(Some(&id), &ids[0]).unwrap().is_empty());
    assert!(!doc.delete_hole(Some(&id), &ids[0], &hole0));
}

#[test]
fn hole_blind_depth_and_countersink_cutters() {
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    let spec = doc
        .add_hole_spec(
            "沉孔 A".into(),
            6.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            Some(12.0),
            Some(HoleCountersink {
                diameter: 11.0,
                depth: 4.0,
                conical: true,
            }),
            None,
        )
        .unwrap();
    doc.add_hole(
        Some(&id),
        &inst_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("expected hole boolean");
    };
    assert_eq!(groups[1].len(), 2, "主孔刀具＋沉孔刀具");
    // margin = clamp(6*0.1, 0.1, 2) = 0.6；盲孔刀具長 = margin + 孔深
    let Geom::Prim { params, .. } = &groups[1][0].geom else {
        panic!("cylinder")
    };
    assert!((params["h"] - 12.6).abs() < 1e-9);
    // 錐形埋頭收斂到孔半徑，底半徑大於表面開口半徑（外推 margin）
    let Geom::Prim {
        kind: geom::PrimKind::Cone,
        params,
    } = &groups[1][1].geom
    else {
        panic!("cone countersink");
    };
    assert_eq!(params["r2"], 3.0);
    assert!(params["r1"] > 5.5);
    assert!((params["h"] - 4.6).abs() < 1e-9);

    // 改成平底沉孔：第二支刀具變圓柱
    doc.update_hole_spec(
        &spec,
        "沉孔 A".into(),
        6.0,
        None,
        None,
        Some(12.0),
        Some(HoleCountersink {
            diameter: 11.0,
            depth: 4.0,
            conical: false,
        }),
        None,
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("boolean")
    };
    let Geom::Prim {
        kind: geom::PrimKind::Cylinder,
        params,
    } = &groups[1][1].geom
    else {
        panic!("counterbore cylinder");
    };
    assert_eq!(params["r"], 5.5);
}

#[test]
fn hole_spec_validation_and_bad_hole_leave_no_residue() {
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    assert!(
        doc.add_hole_spec("  ".into(), 6.0, None, None, None, None, None)
            .is_err()
    );
    assert!(
        doc.add_hole_spec("孔".into(), 0.0, None, None, None, None, None)
            .is_err()
    );
    assert!(
        doc.add_hole_spec("孔".into(), 6.0, None, None, Some(-1.0), None, None)
            .is_err()
    );
    assert!(
        doc.add_hole_spec(
            "孔".into(),
            6.0,
            None,
            None,
            Some(5.0),
            Some(HoleCountersink {
                diameter: 6.0,
                depth: 2.0,
                conical: false
            }),
            None
        )
        .is_err()
    );
    assert!(
        doc.add_hole_spec(
            "孔".into(),
            6.0,
            None,
            None,
            Some(5.0),
            Some(HoleCountersink {
                diameter: 10.0,
                depth: 5.0,
                conical: false
            }),
            None
        )
        .is_err()
    );
    assert!(doc.hole_specs.is_empty());

    let spec = doc
        .add_hole_spec("孔 A".into(), 6.0, None, None, None, None, None)
        .unwrap();
    assert!(
        doc.add_hole(Some(&id), &inst_id, [0.0; 3], [0.0; 3], &spec)
            .is_err()
    );
    assert!(
        doc.add_hole(Some(&id), "i_nope", [0.0; 3], [0.0, 0.0, 1.0], &spec)
            .is_err()
    );
    assert!(
        doc.add_hole(Some(&id), &inst_id, [0.0; 3], [0.0, 0.0, 1.0], "spec_nope")
            .is_err()
    );
    assert!(doc.holes_for(Some(&id), &inst_id).unwrap().is_empty());
    // 更新成不正確內容不改原規格
    assert!(
        doc.update_hole_spec(&spec, "孔 A".into(), -1.0, None, None, None, None, None)
            .is_err()
    );
    assert_eq!(doc.hole_spec(&spec).unwrap().diameter, 6.0);
}

#[test]
fn hole_roundtrip_uses_version_6_and_old_file_defaults_empty() {
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    // 只有規格、還沒打孔也要寫版本 6（舊版會把規格庫丟掉）
    let spec = doc
        .add_hole_spec(
            "孔 A：配 M6 螺絲".into(),
            6.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            Some(15.0),
            Some(HoleCountersink {
                diameter: 11.0,
                depth: 4.0,
                conical: false,
            }),
            None,
        )
        .unwrap();
    assert!(doc.to_project_json().unwrap().contains("\"version\":6"));
    doc.add_hole(
        Some(&id),
        &inst_id,
        [1.0, 2.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
    )
    .unwrap();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":6"), "{json}");
    assert!(json.contains("\"hole_specs\""), "{json}");
    assert!(json.contains("\"holes\""), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.hole_specs.len(), 1);
    assert_eq!(back.hole_spec(&spec).unwrap().name, "孔 A：配 M6 螺絲");
    assert_eq!(back.hole_spec(&spec).unwrap().depth, Some(15.0));
    assert_eq!(back.hole_spec(&spec).unwrap().pitch, Some(1.0));
    assert!(json.contains("\"pitch\":1.0"), "{json}");
    assert_eq!(back.holes_for(Some(&id), &inst_id).unwrap().len(), 1);
    assert_eq!(hole_cutter_radius(&back.flatten(false)[0]), 3.0);

    // 舊檔（版本 5、沒有 hole_specs 欄位）照常開啟，規格庫為空
    let (plain, _) = doc_with_assembly();
    let json = plain.to_project_json().unwrap();
    assert!(json.contains("\"version\":5"), "{json}");
    assert!(!json.contains("hole_specs"), "{json}");
    let data = Doc::parse_project_json(&json).unwrap();
    assert!(data.hole_specs.is_empty());
}

#[test]
fn thread_presets_table_values() {
    // 共用規格表（螺孔與實體螺紋同一份）：代號、標示、公稱徑
    // （實體外徑）、螺距、攻牙底孔徑、牙型。順序即兩邊下拉順序。
    let table: Vec<(&str, &str, f64, f64, f64, ThreadProfile)> = THREAD_PRESETS
        .iter()
        .map(|p| {
            (
                p.designation,
                p.label,
                p.nominal_diameter,
                p.pitch,
                p.tap_drill_diameter,
                p.profile,
            )
        })
        .collect();
    use ThreadProfile::{Trapezoid, Triangle};
    assert_eq!(
        table,
        vec![
            ("M3", "M3 × 0.5", 3.0, 0.5, 2.5, Triangle),
            ("M4", "M4 × 0.7", 4.0, 0.7, 3.3, Triangle),
            ("M5", "M5 × 0.8", 5.0, 0.8, 4.2, Triangle),
            ("M6", "M6 × 1.0", 6.0, 1.0, 5.0, Triangle),
            ("M8", "M8 × 1.25", 8.0, 1.25, 6.8, Triangle),
            ("M10", "M10 × 1.5", 10.0, 1.5, 8.5, Triangle),
            ("M12", "M12 × 1.75", 12.0, 1.75, 10.2, Triangle),
            ("M14", "M14 × 2.0", 14.0, 2.0, 12.0, Triangle),
            ("M16", "M16 × 2.0", 16.0, 2.0, 14.0, Triangle),
            ("M20", "M20 × 2.5", 20.0, 2.5, 17.5, Triangle),
            ("Tr8", "Tr8 × 2", 8.0, 2.0, 6.0, Trapezoid),
            ("Tr10", "Tr10 × 2", 10.0, 2.0, 8.0, Trapezoid),
            ("Tr12", "Tr12 × 3", 12.0, 3.0, 9.0, Trapezoid),
            ("Tr16", "Tr16 × 4", 16.0, 4.0, 12.0, Trapezoid),
            ("Tr20", "Tr20 × 4", 20.0, 4.0, 16.0, Trapezoid),
            ("#8-32", "#8-32 UNC (4.17mm)", 4.166, 0.794, 3.45, Triangle),
            (
                "#10-24",
                "#10-24 UNC (4.83mm)",
                4.826,
                1.058,
                3.80,
                Triangle
            ),
            (
                "1/4-20",
                "1/4\"-20 UNC (6.35mm)",
                6.35,
                1.27,
                5.11,
                Triangle
            ),
            (
                "5/16-18",
                "5/16\"-18 UNC (7.94mm)",
                7.938,
                1.411,
                6.53,
                Triangle
            ),
            (
                "3/8-16",
                "3/8\"-16 UNC (9.53mm)",
                9.525,
                1.588,
                7.94,
                Triangle
            ),
            (
                "1/2-13",
                "1/2\"-13 UNC (12.7mm)",
                12.7,
                1.954,
                10.72,
                Triangle
            ),
            (
                "1/4-28",
                "1/4\"-28 UNF (6.35mm)",
                6.35,
                0.907,
                5.41,
                Triangle
            ),
            (
                "3/8-24",
                "3/8\"-24 UNF (9.53mm)",
                9.525,
                1.058,
                8.43,
                Triangle
            ),
        ]
    );
    assert_eq!(thread_preset("M6").unwrap().label(), "M6 × 1.0");
    assert_eq!(thread_preset("m8").unwrap().label(), "M8 × 1.25");
    assert_eq!(thread_preset("Tr12").unwrap().label(), "Tr12 × 3");
    assert_eq!(thread_preset("Tr12 × 3").unwrap().designation, "Tr12");
    assert_eq!(thread_preset("#8-32").unwrap().nominal_diameter, 4.166);
    assert!(thread_preset("M7").is_none());
    assert!(thread_preset("").is_none());
    // 改螺距標示跟著改；預設螺距保留完整標示
    assert_eq!(
        thread_preset("M6").unwrap().label_with_pitch(0.75),
        "M6 × 0.75"
    );
    assert_eq!(
        thread_preset("#8-32").unwrap().label_with_pitch(0.794),
        "#8-32 UNC (4.17mm)"
    );
}

#[test]
fn preset_and_custom_thread_spec_drill_with_tap_drill_diameter() {
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    // 內建 M6：底孔徑 5.0、螺距 1.0，命名存起來後照規格鑽
    let preset = thread_preset("M6").unwrap();
    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            preset.tap_drill_diameter,
            Some(preset.label()),
            Some(preset.pitch),
            None,
            None,
            None,
        )
        .unwrap();
    doc.add_hole(
        Some(&id),
        &inst_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
    )
    .unwrap();
    assert_eq!(hole_cutter_radius(&doc.flatten(false)[0]), 2.5);
    // 客製規格：孔徑／螺距自填，沒給標示自動補客製標示
    let custom = doc
        .add_hole_spec(
            "客製細牙".into(),
            4.5,
            None,
            Some(0.75),
            Some(8.0),
            None,
            None,
        )
        .unwrap();
    let custom = doc.hole_spec(&custom).unwrap();
    assert_eq!(custom.thread.as_deref(), Some("custom × 0.75"));
    assert_eq!(custom.pitch, Some(0.75));
    assert_eq!(custom.depth, Some(8.0));
    // 螺距不合法擋下且不留殘留
    let before = doc.hole_specs.len();
    assert!(
        doc.add_hole_spec("壞".into(), 5.0, None, Some(0.0), None, None, None)
            .is_err()
    );
    assert!(
        doc.add_hole_spec("壞".into(), 5.0, None, Some(-0.5), None, None, None)
            .is_err()
    );
    assert_eq!(doc.hole_specs.len(), before);
}

#[test]
fn legacy_hole_spec_migrates_to_custom_thread_spec() {
    // 舊檔（V0.20 一般孔規格：無 thread、無 pitch）開啟後遷移為
    // 客製螺紋規格，孔徑與既有孔實例不變，切削半徑相同
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    doc.hole_specs.push(HoleSpec {
        id: "spec_legacy".into(),
        name: "舊孔 A".into(),
        diameter: 6.0,
        thread: None,
        pitch: None,
        depth: Some(9.0),
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    });
    doc.hole_specs.push(HoleSpec {
        id: "spec_legacy2".into(),
        name: "舊孔 B".into(),
        diameter: 5.0,
        thread: Some("M6 × 1.0".into()),
        pitch: None,
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    });
    doc.hole_specs.push(HoleSpec {
        id: "spec_legacy3".into(),
        name: "舊孔 C".into(),
        diameter: 4.5,
        thread: Some("客製螺紋 × 0.75".into()),
        pitch: Some(0.75),
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    });
    doc.add_hole(
        Some(&id),
        &inst_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        "spec_legacy",
    )
    .unwrap();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":6"), "{json}");
    // 只有本來就有螺距的 spec_legacy3 寫 pitch；無 pitch 的舊規格不寫欄位
    assert_eq!(
        json.matches("\"pitch\"").count(),
        1,
        "舊規格沒有 pitch 欄位：{json}"
    );
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    let migrated = back.hole_spec("spec_legacy").unwrap();
    assert_eq!(migrated.thread.as_deref(), Some("custom Ø6"));
    assert_eq!(migrated.pitch, None, "螺距未知不捏造");
    assert_eq!(migrated.diameter, 6.0);
    assert_eq!(migrated.depth, Some(9.0));
    // 舊檔已有螺紋標示者原樣保留
    assert_eq!(
        back.hole_spec("spec_legacy2").unwrap().thread.as_deref(),
        Some("M6 × 1.0")
    );
    // 舊檔已存中文客製標示者轉語言中立 token，顯示時依語系組字
    assert_eq!(
        back.hole_spec("spec_legacy3").unwrap().thread.as_deref(),
        Some("custom × 0.75")
    );
    // 舊孔實例保留、切削不變
    assert_eq!(back.holes_for(Some(&id), &inst_id).unwrap().len(), 1);
    assert_eq!(hole_cutter_radius(&back.flatten(false)[0]), 3.0);
    // 遷移後存回仍是版本 6，標示寫入檔案
    let json2 = back.to_project_json().unwrap();
    assert!(json2.contains("\"version\":6"), "{json2}");
    assert!(json2.contains("custom Ø6"), "{json2}");
    assert!(!json2.contains("客製螺紋"), "標示不存中文：{json2}");
}

fn flat_x(doc: &Doc, id: &str) -> f64 {
    doc.flatten_display(false)
        .iter()
        .find(|f| f.id == id)
        .unwrap()
        .world
        .transform_point3(DVec3::ZERO)
        .x
}

#[test]
fn explode_moves_instances_outward_and_back() {
    // 三顆實例在 x = 0 / 20 / 40，中心 x=20，預設距離 = 最大半徑 20
    let (mut doc, id) = doc_with_assembly();
    let ids: Vec<String> = doc
        .assembly(&id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert!(doc.has_explodable());
    assert_eq!(doc.explode_percent, 0.0);

    // 0%：顯示位置 = 組裝位置
    assert!((flat_x(&doc, &ids[0]) - 0.0).abs() < 1e-9);
    assert!((flat_x(&doc, &ids[2]) - 40.0).abs() < 1e-9);

    // 100%：兩端各往外移 20；正中央那顆方向無定義，用散開方向，
    // 但位移量同樣是 20（不留在原地被兩端包住）
    assert!(doc.set_explode_percent(100.0));
    assert!((flat_x(&doc, &ids[0]) + 20.0).abs() < 1e-9);
    assert!((flat_x(&doc, &ids[2]) - 60.0).abs() < 1e-9);
    let mid = doc
        .flatten_display(false)
        .into_iter()
        .find(|f| f.id == ids[1])
        .unwrap()
        .world
        .transform_point3(DVec3::ZERO);
    assert!(((mid - DVec3::new(20.0, 0.0, 0.0)).length() - 20.0).abs() < 1e-9);

    // 50%：位移減半；flatten（模型真值）永遠未爆炸
    assert!(doc.set_explode_percent(50.0));
    assert!((flat_x(&doc, &ids[0]) + 10.0).abs() < 1e-9);
    let model = doc.flatten(false);
    assert!((model[0].world.transform_point3(DVec3::ZERO).x - 0.0).abs() < 1e-9);
    // 原始矩陣不被爆炸改動
    assert_eq!(doc.assembly(&id).unwrap().instances[0].matrix[12], 0.0);

    // 歸位回 0%，並夾範圍／拒絕非有限值
    assert!(doc.set_explode_percent(0.0));
    assert!((flat_x(&doc, &ids[0]) - 0.0).abs() < 1e-9);
    assert!(doc.set_explode_percent(150.0));
    assert_eq!(doc.explode_percent, 150.0, "0.33.5 起可超過 100%");
    assert!(doc.set_explode_percent(999.0));
    assert_eq!(doc.explode_percent, EXPLODE_PERCENT_MAX);
    assert!(!doc.set_explode_percent(f64::NAN));
    assert_eq!(doc.explode_percent, EXPLODE_PERCENT_MAX);
}

#[test]
fn explode_override_changes_only_that_instance() {
    let (mut doc, id) = doc_with_assembly();
    let ids: Vec<String> = doc
        .assembly(&id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();
    doc.set_explode_percent(100.0);
    // 改第一顆距離為 5：只它變，其他不動
    assert!(doc.set_explode_override(Some(&id), &ids[0], None, Some(5.0)));
    assert!((flat_x(&doc, &ids[0]) + 5.0).abs() < 1e-9);
    assert!((flat_x(&doc, &ids[2]) - 60.0).abs() < 1e-9);
    // 改方向為 +Z（非單位向量也會正規化）：x 回到原位、z 移距離
    assert!(doc.set_explode_override(Some(&id), &ids[0], Some([0.0, 0.0, 2.0]), Some(5.0)));
    let p = doc
        .flatten_display(false)
        .into_iter()
        .find(|f| f.id == ids[0])
        .unwrap()
        .world
        .transform_point3(DVec3::ZERO);
    assert!((p.x - 0.0).abs() < 1e-9 && (p.z - 5.0).abs() < 1e-9);
    let (dir, dist, is_override) = doc.explode_effective(Some(&id), &ids[0]).unwrap();
    assert_eq!(dir, [0.0, 0.0, 1.0]);
    assert_eq!(dist, 5.0);
    assert!(is_override);
    // 恢復預設
    assert!(doc.set_explode_override(Some(&id), &ids[0], None, None));
    assert!((flat_x(&doc, &ids[0]) + 20.0).abs() < 1e-9);
    assert!(!doc.explode_effective(Some(&id), &ids[0]).unwrap().2);
    // 不正確的值與不存在的實例被擋下
    assert!(!doc.set_explode_override(Some(&id), &ids[0], Some([0.0, 0.0, 0.0]), None));
    assert!(!doc.set_explode_override(Some(&id), &ids[0], None, Some(-1.0)));
    assert!(!doc.set_explode_override(Some(&id), "i_nope", None, Some(1.0)));
    assert!(!doc.set_explode_override(None, &ids[0], None, Some(1.0)));
}

#[test]
fn explode_includes_instance_nodes_and_hidden_keeps_center() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    // Instance 節點放在 x=80：四顆位置 0/20/40/80，中心 35，最大半徑 45
    let mut t = Transform::default();
    t.p = [80.0, 0.0, 0.0];
    let node_id = doc.add_instance(&part_id, t).unwrap();
    doc.set_explode_percent(100.0);
    assert!((flat_x(&doc, &node_id) - 125.0).abs() < 1e-9);
    // Instance 節點也能設覆寫
    assert!(doc.set_explode_override(None, &node_id, None, Some(10.0)));
    assert!((flat_x(&doc, &node_id) - 90.0).abs() < 1e-9);
    assert!(doc.set_explode_override(None, &node_id, None, None));

    // 隱藏一顆不改變中心：其他顆位置不跳，隱藏顆不輸出
    let ids: Vec<String> = doc
        .assembly(&id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();
    let before = flat_x(&doc, &ids[0]);
    assert!(doc.set_instance_hidden(&id, &ids[2], true));
    assert!((flat_x(&doc, &ids[0]) - before).abs() < 1e-9);
    assert!(doc.flatten_display(false).iter().all(|f| f.id != ids[2]));
    assert_eq!(doc.flatten_display(true).len(), 4);
}

#[test]
fn explode_moves_selected_free_objects_apart_and_back() {
    let mut doc = Doc::default();
    let at = |x: f64| Transform {
        p: [x, 0.0, 0.0],
        ..Default::default()
    };
    let a = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        at(-10.0),
        "方塊",
        None,
    );
    let b = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        at(10.0),
        "方塊",
        None,
    );
    let c = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        at(100.0),
        "方塊",
        None,
    );
    // 沒設定爆炸對象：滑桿拉到 100% 也不動
    assert!(
        doc.flatten_display_at(false, 100.0)
            .iter()
            .all(|f| f.world.w_axis.y.abs() < 1e-9
                && (f.world.w_axis.x - doc.get(f.id).unwrap().transform().p[0]).abs() < 1e-9)
    );
    assert!(doc.set_explode_ids(&[a.clone(), b.clone(), "nope".into(), a.clone()]));
    assert_eq!(doc.explode_ids, vec![a.clone(), b.clone()]);
    assert!(
        !doc.set_explode_ids(&[a.clone(), b.clone()]),
        "內容相同不算變更"
    );
    let x_of = |doc: &Doc, id: &str, pct: f64| {
        doc.flatten_display_at(false, pct)
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .world
            .w_axis
            .x
    };
    // 兩個物件往中心的反方向分開，未選取的 c 不動
    assert!(x_of(&doc, &a, 100.0) < -10.0 - 1.0);
    assert!(x_of(&doc, &b, 100.0) > 10.0 + 1.0);
    assert!((x_of(&doc, &c, 100.0) - 100.0).abs() < 1e-9);
    // 一半百分比只移一半，0% 回到原位
    let full = x_of(&doc, &b, 100.0) - 10.0;
    assert!((x_of(&doc, &b, 50.0) - 10.0 - full / 2.0).abs() < 1e-9);
    assert!((x_of(&doc, &b, 0.0) - 10.0).abs() < 1e-9);
    // 原始 Transform 不被改
    assert_eq!(doc.get(&b).unwrap().transform().p[0], 10.0);
}

#[test]
fn explode_free_objects_include_sketches_and_roundtrip() {
    let mut doc = Doc::default();
    let s = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    doc.nodes.push(SceneNode::Sketch(SketchNode {
        id: "sk_1".into(),
        name: "草圖 1".into(),
        auto: None,
        t: Transform {
            p: [40.0, 0.0, 0.0],
            ..Default::default()
        },
        entities: Vec::new(),
        constraints: Vec::new(),
        face_contours: None,
        host_id: None,
        hidden: false,
    }));
    assert!(doc.set_explode_ids(&[s.clone(), "sk_1".into()]));
    let moved = doc.sketches_display_at(true, 100.0);
    let base = doc.sketches(true);
    assert!(
        moved[0].world.w_axis.x > base[0].world.w_axis.x + 1.0,
        "草圖也要被推開"
    );
    // 存檔往返與舊檔預設
    let json = serde_json::to_string(&doc.to_data()).unwrap();
    assert!(json.contains("explode_ids"), "{json}");
    let mut back = Doc::default();
    back.load_data(serde_json::from_str(&json).unwrap());
    assert_eq!(back.explode_ids.len(), 2);
    doc.set_explode_ids(&[]);
    assert!(
        !serde_json::to_string(&doc.to_data())
            .unwrap()
            .contains("explode_ids")
    );
}

#[test]
fn explode_coincident_and_single_instance() {
    // 全部重合（例如零件庫 Instance 都加在原點）：用散開方向＋50mm 分開
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    let a = doc.add_instance(&part_id, Transform::default()).unwrap();
    let b = doc.add_instance(&part_id, Transform::default()).unwrap();
    // 只留這兩顆 Instance（刪組裝）：兩顆都在原點
    doc.remove(&[id]);
    doc.set_explode_percent(100.0);
    let pa = doc
        .flatten_display(false)
        .into_iter()
        .find(|f| f.id == a)
        .unwrap()
        .world
        .transform_point3(DVec3::ZERO);
    let pb = doc
        .flatten_display(false)
        .into_iter()
        .find(|f| f.id == b)
        .unwrap()
        .world
        .transform_point3(DVec3::ZERO);
    assert!((pa.length() - 50.0).abs() < 1e-9);
    assert!((pb.length() - 50.0).abs() < 1e-9);
    assert!((pa - pb).length() > 1.0);

    // 只有一顆：預設不移動（中心就是自己）
    doc.remove(&[b]);
    let pa = doc
        .flatten_display(false)
        .into_iter()
        .find(|f| f.id == a)
        .unwrap()
        .world
        .transform_point3(DVec3::ZERO);
    assert!(pa.length() < 1e-9);
}

#[test]
fn explode_state_roundtrip_and_old_file_defaults_zero() {
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    doc.set_explode_percent(50.0);
    assert!(doc.set_explode_override(Some(&id), &inst_id, Some([1.0, 0.0, 0.0]), Some(30.0)));
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":5"), "{json}");
    assert!(json.contains("\"explode_percent\":50.0"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.explode_percent, 50.0);
    let inst = &back.assembly(&id).unwrap().instances[0];
    assert_eq!(inst.explode_dir, Some([1.0, 0.0, 0.0]));
    assert_eq!(inst.explode_dist, Some(30.0));
    // 存檔重開後爆炸位置一致
    assert!((flat_x(&back, &inst_id) - flat_x(&doc, &inst_id)).abs() < 1e-9);

    // 舊檔沒有 explode 欄位：百分比 0、不炸開；0% 也不寫欄位
    let (plain, _) = doc_with_assembly();
    let json = plain.to_project_json().unwrap();
    assert!(!json.contains("explode"), "{json}");
    let data = Doc::parse_project_json(&json).unwrap();
    assert_eq!(data.explode_percent, 0.0);
}

// ---------- 共用孔（草圖外型） ----------

fn rect_entities(cx: f64, cy: f64, w: f64, h: f64) -> Vec<SketchEntity> {
    let (x0, x1, y0, y1) = (cx - w / 2.0, cx + w / 2.0, cy - h / 2.0, cy + h / 2.0);
    vec![
        SketchEntity::Line {
            id: "e1".into(),
            a: [x0, y0],
            b: [x1, y0],
        },
        SketchEntity::Line {
            id: "e2".into(),
            a: [x1, y0],
            b: [x1, y1],
        },
        SketchEntity::Line {
            id: "e3".into(),
            a: [x1, y1],
            b: [x0, y1],
        },
        SketchEntity::Line {
            id: "e4".into(),
            a: [x0, y1],
            b: [x0, y0],
        },
    ]
}

/// 方塊被矩形草圖擠出差集挖孔的幾何（比照 session ExtrudeSketch Cut 的形狀）：
/// 刀具在 z=10 平面、profile 中心 (2,3)、往 -Z 挖 6mm。
fn cut_box_geom(entities: Vec<SketchEntity>, point: Vec2) -> Geom {
    let mut m = DMat4::IDENTITY.to_cols_array();
    m[14] = 10.0;
    Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![Operand {
                geom: Geom::Prim {
                    kind: geom::PrimKind::Box,
                    params: [("w".into(), 20.0)].into(),
                },
                m: DMat4::IDENTITY.to_cols_array(),
            }],
            vec![Operand {
                geom: Geom::Extrude {
                    profile: ProfileRef { entities, point },
                    dist: -6.0,
                    draft: 0.0,
                },
                m,
            }],
        ],
    }
}

fn shared_cutter(flat: &FlatSolid<'_>) -> (Vec<SketchEntity>, f64, [f64; 16]) {
    let Geom::Bool {
        op: BoolOp::Cut,
        groups,
    } = &*flat.geom
    else {
        panic!("expected shared-hole boolean, got {:?}", flat.geom);
    };
    let operand = groups[1].last().unwrap();
    let Geom::Extrude { profile, dist, .. } = &operand.geom else {
        panic!("expected extrude cutter");
    };
    (profile.entities.clone(), *dist, operand.m)
}

#[test]
fn capture_shared_hole_from_rect_cut_links_original_hole() {
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        cut_box_geom(rect_entities(2.0, 3.0, 8.0, 4.0), [2.0, 3.0]),
        Transform::default(),
        "方塊",
        None,
    );
    let (shared_id, hole_id) = doc.capture_shared_hole(&solid_id, "矩形孔").unwrap();
    // 定義：外型正規化到區域點為原點（矩形中心移到 0,0）
    let def = doc.shared_hole(&shared_id).unwrap();
    assert_eq!(def.point, [0.0, 0.0]);
    let SketchEntity::Line { a, b, .. } = &def.entities[0] else {
        panic!("line")
    };
    assert_eq!((*a, *b), ([-4.0, -2.0], [4.0, -2.0]));
    // 原孔納入連結：刀具從幾何移除、改記已挖洞（位置=區域點、深=原擠出距離）
    let holes = doc
        .shared_holes_for(&SharedHoleTarget::Solid(solid_id.clone()))
        .unwrap();
    assert_eq!(holes.len(), 1);
    assert_eq!(holes[0].id, hole_id);
    assert_eq!(holes[0].position, [2.0, 3.0, 10.0]);
    assert_eq!(holes[0].direction, [0.0, 0.0, 1.0]);
    assert_eq!(holes[0].depth, Some(6.0));
    assert_eq!(doc.shared_hole_ref_count(&shared_id), 1);
    // flatten 現組刀具：盲孔長 = margin + 6（外型半寬 4 → margin 0.4）
    let flat = doc.flatten(false);
    let (entities, dist, _m) = shared_cutter(&flat[0]);
    assert_eq!(entities.len(), 4);
    assert!((dist + 6.4).abs() < 1e-9, "dist={dist}");
    // 被引用時刪不掉並回報引用數
    assert_eq!(doc.delete_shared_hole(&shared_id), Err(1));
}

#[test]
fn capture_shared_hole_circle_and_reject_non_sketch_cut() {
    let mut doc = Doc::default();
    let circle = vec![SketchEntity::Circle {
        id: "e1".into(),
        c: [5.0, 5.0],
        r: 3.0,
    }];
    let solid_id = doc.add_solid(
        cut_box_geom(circle, [5.0, 5.0]),
        Transform::default(),
        "方塊",
        None,
    );
    let (shared_id, _) = doc.capture_shared_hole(&solid_id, "圓孔").unwrap();
    let def = doc.shared_hole(&shared_id).unwrap();
    let SketchEntity::Circle { c, r, .. } = &def.entities[0] else {
        panic!("circle")
    };
    assert_eq!((*c, *r), ([0.0, 0.0], 3.0));

    // 布林差集實體（刀具是基本形體）：擷取不到，給明確提示且不留殘留
    let bool_cut = Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![Operand {
                geom: Geom::Prim {
                    kind: geom::PrimKind::Box,
                    params: Default::default(),
                },
                m: DMat4::IDENTITY.to_cols_array(),
            }],
            vec![Operand {
                geom: Geom::Prim {
                    kind: geom::PrimKind::Cylinder,
                    params: Default::default(),
                },
                m: DMat4::IDENTITY.to_cols_array(),
            }],
        ],
    };
    let other = doc.add_solid(bool_cut, Transform::default(), "方塊", None);
    let err = doc.capture_shared_hole(&other, "x").unwrap_err();
    assert!(err.contains("不是草圖擠出差集"), "{err}");
    // 一般實體（沒挖孔）也擷取不到
    let plain = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    assert!(doc.capture_shared_hole(&plain, "x").is_err());
    assert_eq!(doc.part_library.shared_holes.len(), 1);
}

#[test]
fn capture_shared_hole_from_sketch_keeps_constraints() {
    let mut doc = Doc::default();
    let sketch_id = doc.add_sketch(
        Transform::default(),
        None,
        None,
        rect_entities(10.0, 10.0, 8.0, 4.0),
    );
    doc.set_sketch_constraints(
        &sketch_id,
        vec![SketchConstraint::Horizontal {
            id: "c1".into(),
            line: "e1".into(),
            enabled: true,
        }],
    );
    let shared_id = doc.add_shared_hole_from_sketch(&sketch_id, "方孔").unwrap();
    let def = doc.shared_hole(&shared_id).unwrap();
    assert_eq!(def.constraints.len(), 1);
    let SketchEntity::Line { a, .. } = &def.entities[0] else {
        panic!("line")
    };
    assert_eq!(*a, [-4.0, -2.0], "外框中心正規化為原點");
    // 草圖擷取不產生已挖洞
    assert_eq!(doc.shared_hole_ref_count(&shared_id), 0);
    assert_eq!(doc.delete_shared_hole(&shared_id), Ok(()));
}

#[test]
fn apply_shared_hole_through_blind_and_edit_redigs_all() {
    let mut doc = Doc::default();
    let shared_id = doc
        .add_shared_hole(
            "矩形孔".into(),
            rect_entities(0.0, 0.0, 8.0, 4.0),
            Vec::new(),
            [0.0, 0.0],
            0.0,
        )
        .unwrap();
    let a = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let b = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    // 貫穿與盲孔各一；x_dir 給面內方向
    doc.add_shared_hole_use(
        &SharedHoleTarget::Solid(a.clone()),
        &shared_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        None,
    )
    .unwrap();
    doc.add_shared_hole_use(
        &SharedHoleTarget::Solid(b.clone()),
        &shared_id,
        [1.0, 1.0, 10.0],
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
        Some(5.0),
    )
    .unwrap();
    assert_eq!(doc.shared_hole_ref_count(&shared_id), 2);
    let flat = doc.flatten(false);
    let (_, dist_a, _) = shared_cutter(&flat[0]);
    assert!(dist_a < -10_000.0, "貫穿刀具夠長 dist={dist_a}");
    let (_, dist_b, m_b) = shared_cutter(&flat[1]);
    assert!((dist_b + 5.4).abs() < 1e-9, "盲孔 dist={dist_b}");
    // x_dir=[0,1,0]：刀具 X 欄向量沿 +Y（面內旋轉基準生效）
    assert!(
        (m_b[1] - 1.0).abs() < 1e-9 && m_b[0].abs() < 1e-9,
        "m={m_b:?}"
    );
    let before = flat[0].geom.clone().into_owned();

    // 編輯定義外型（改成圓）：全部已挖洞一起重挖，幾何跟著變
    doc.update_shared_hole(
        &shared_id,
        vec![SketchEntity::Circle {
            id: "e1".into(),
            c: [0.0, 0.0],
            r: 2.0,
        }],
        Vec::new(),
    )
    .unwrap();
    let flat = doc.flatten(false);
    for f in &flat {
        let (entities, _, _) = shared_cutter(f);
        assert!(matches!(entities[0], SketchEntity::Circle { r, .. } if r == 2.0));
    }
    assert_ne!(before, flat[0].geom.clone().into_owned());
    // 空外型編輯被擋、不留殘留
    assert!(
        doc.update_shared_hole(&shared_id, Vec::new(), Vec::new())
            .is_err()
    );
    assert_eq!(doc.shared_hole(&shared_id).unwrap().entities.len(), 1);
    // 刪洞後引用數下降；全刪完才能刪定義
    let hole_a = doc
        .shared_holes_for(&SharedHoleTarget::Solid(a.clone()))
        .unwrap()[0]
        .id
        .clone();
    assert!(doc.delete_shared_hole_use(&SharedHoleTarget::Solid(a), &hole_a));
    assert_eq!(doc.delete_shared_hole(&shared_id), Err(1));
}

#[test]
fn shared_hole_on_instance_and_roundtrip_version_7() {
    let (mut doc, id) = doc_with_assembly();
    let part_id = doc.add_part_from_assembly(&id, 0, "螺絲").unwrap();
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    let shared_id = doc
        .add_shared_hole(
            "圓孔".into(),
            vec![SketchEntity::Circle {
                id: "e1".into(),
                c: [0.0, 0.0],
                r: 3.0,
            }],
            Vec::new(),
            [0.0, 0.0],
            0.0,
        )
        .unwrap();
    doc.add_shared_hole_use(
        &SharedHoleTarget::Instance {
            assembly_id: Some(id.clone()),
            instance_id: inst_id,
        },
        &shared_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        None,
    )
    .unwrap();
    doc.add_shared_hole_use(
        &SharedHoleTarget::Instance {
            assembly_id: None,
            instance_id: node_id.clone(),
        },
        &shared_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        Some(4.0),
    )
    .unwrap();
    // 同一個 Instance 同一面再挖第二個（連打）：引用數 3，
    // flatten 的刀具組有兩支刀具
    doc.add_shared_hole_use(
        &SharedHoleTarget::Instance {
            assembly_id: None,
            instance_id: node_id.clone(),
        },
        &shared_id,
        [5.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        Some(4.0),
    )
    .unwrap();
    assert_eq!(doc.shared_hole_ref_count(&shared_id), 3);
    let cutters = doc
        .flatten(false)
        .iter()
        .filter_map(|f| match &*f.geom {
            Geom::Bool { groups, .. } if groups.len() > 1 => Some(groups[1].len()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert_eq!(cutters, 2, "同一 Instance 兩洞要有兩支刀具");
    // flatten：組裝實例與 Instance 都切了外型刀具
    let flat = doc.flatten(false);
    assert!(
        flat.iter()
            .filter(|f| matches!(&*f.geom, Geom::Bool { .. }))
            .count()
            >= 2
    );

    // 存檔：含共用孔寫版本 7，roundtrip 定義與已挖洞都在
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":7"), "{json}");
    assert!(json.contains("\"shared_holes\""), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.part_library.shared_holes.len(), 1);
    assert_eq!(back.shared_hole_ref_count(&shared_id), 3);
    // 版本 14（未來版）明確拒絕；舊檔（無 shared_holes）照常開啟
    let future = json.replace("\"version\":7", "\"version\":15");
    assert!(Doc::parse_project_json(&future).is_err());
    let (plain, _) = doc_with_assembly();
    let json = plain.to_project_json().unwrap();
    assert!(!json.contains("shared_holes"), "{json}");
    let data = Doc::parse_project_json(&json).unwrap();
    assert!(data.part_library.shared_holes.is_empty());
}

#[test]
fn make_part_keeps_shared_holes_for_new_instances() {
    // 回歸：多共用孔實體變零件後，新 Instance 只剩 STEP 原有孔——
    // 共用孔已挖洞是 instance-local、STEP 只有原始幾何，模板沒存
    // 就繼承不到。變零件要把已挖洞存成零件模板，新增 Instance 複製。
    let mut doc = Doc::default();
    let shared_id = doc
        .add_shared_hole(
            "圓孔".into(),
            vec![SketchEntity::Circle {
                id: "e1".into(),
                c: [0.0, 0.0],
                r: 1.5,
            }],
            Vec::new(),
            [0.0, 0.0],
            0.0,
        )
        .unwrap();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    for x in [-5.0, 0.0, 5.0] {
        doc.add_shared_hole_use(
            &SharedHoleTarget::Solid(solid_id.clone()),
            &shared_id,
            [x, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            None,
        )
        .unwrap();
    }
    let (part_id, created) = doc
        .add_part_from_solid(
            &solid_id,
            "多孔零件",
            "ISO-10303-21;".into(),
            "hash-multi".into(),
            "多孔零件.step".into(),
        )
        .unwrap();
    assert!(created);
    assert_eq!(
        doc.part(&part_id).unwrap().shared_holes.len(),
        3,
        "模板要存變零件當下的已挖洞"
    );

    // 新 Instance 繼承全部 3 孔（位置相同、id 換新），flatten 切 3 支刀具
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    let holes = doc
        .shared_holes_for(&SharedHoleTarget::Instance {
            assembly_id: None,
            instance_id: node_id.clone(),
        })
        .unwrap();
    assert_eq!(holes.len(), 3);
    let mut xs: Vec<f64> = holes.iter().map(|h| h.position[0]).collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(xs, vec![-5.0, 0.0, 5.0]);
    let orig = doc
        .shared_holes_for(&SharedHoleTarget::Instance {
            assembly_id: None,
            instance_id: solid_id.clone(),
        })
        .unwrap();
    assert!(
        holes.iter().all(|h| orig.iter().all(|o| o.id != h.id)),
        "繼承的洞要換新 id"
    );
    let cutters = doc
        .flatten(false)
        .iter()
        .filter_map(|f| match &*f.geom {
            Geom::Bool { groups, .. } if groups.len() > 1 => Some(groups[1].len()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert_eq!(cutters, 3, "新 Instance 要切 3 支共用孔刀具");
    // 模板引用定義：定義刪不掉
    assert!(doc.delete_shared_hole(&shared_id).is_err());

    // 存檔往返後模板還在，新 Instance 一樣繼承 3 孔
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":7"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.part(&part_id).unwrap().shared_holes.len(), 3);
    let node2 = back.add_instance(&part_id, Transform::default()).unwrap();
    assert_eq!(
        back.shared_holes_for(&SharedHoleTarget::Instance {
            assembly_id: None,
            instance_id: node2
        })
        .unwrap()
        .len(),
        3
    );

    // 舊檔（條目沒有模板）：退回複製既有 Instance 的已挖洞
    back.part_library.parts[0].shared_holes.clear();
    let node3 = back.add_instance(&part_id, Transform::default()).unwrap();
    assert_eq!(
        back.shared_holes_for(&SharedHoleTarget::Instance {
            assembly_id: None,
            instance_id: node3
        })
        .unwrap()
        .len(),
        3,
        "舊檔無模板也要從原 Instance 繼承"
    );
}
#[test]
fn solid_hole_through_blind_override_and_spec_depth() {
    // 一般實體直接打螺孔（不必先變零件）：同一規格（盲孔深 12）
    // 打三顆，深度逐顆選——貫穿覆寫、盲孔覆寫、無覆寫用規格深
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let target = HoleTarget::Solid(solid_id.clone());
    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            6.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            Some(12.0),
            None,
            None,
        )
        .unwrap();
    doc.add_hole_target(
        &target,
        [-5.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Through),
    )
    .unwrap();
    doc.add_hole_target(
        &target,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(5.0)),
    )
    .unwrap();
    doc.add_hole_target(&target, [5.0, 0.0, 10.0], [0.0, 0.0, 2.0], &spec, None)
        .unwrap();
    assert_eq!(doc.hole_spec_ref_count(&spec), 3, "實體上的孔也計入引用數");
    assert_eq!(doc.delete_hole_spec(&spec), Err(3));
    let holes = doc.holes_for_target(&target).unwrap();
    assert_eq!(holes[2].direction, [0.0, 0.0, 1.0], "方向正規化存入");

    // flatten 現組三支刀具：margin = clamp(6*0.1, 0.1, 2) = 0.6
    let flat = doc.flatten(false);
    let Geom::Bool {
        op: BoolOp::Cut,
        groups,
    } = &*flat[0].geom
    else {
        panic!("expected hole boolean, got {:?}", flat[0].geom);
    };
    assert_eq!(groups[1].len(), 3);
    let heights: Vec<f64> = groups[1]
        .iter()
        .map(|op| match &op.geom {
            Geom::Prim {
                kind: geom::PrimKind::Cylinder,
                params,
            } => params["h"],
            other => panic!("expected cylinder cutter, got {other:?}"),
        })
        .collect();
    assert!(heights[0] > 10_000.0, "貫穿覆寫刀具夠長：{}", heights[0]);
    assert!(
        (heights[1] - 5.6).abs() < 1e-9,
        "盲孔覆寫深 5：{}",
        heights[1]
    );
    assert!(
        (heights[2] - 12.6).abs() < 1e-9,
        "無覆寫用規格深 12：{}",
        heights[2]
    );

    // 改規格深度只影響無覆寫的那顆，覆寫的兩顆不變
    doc.update_hole_spec(
        &spec,
        "M6 螺孔".into(),
        6.0,
        Some("M6 × 1.0".into()),
        Some(1.0),
        Some(8.0),
        None,
        None,
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("boolean")
    };
    let heights: Vec<f64> = groups[1]
        .iter()
        .map(|op| match &op.geom {
            Geom::Prim { params, .. } => params["h"],
            other => panic!("cylinder: {other:?}"),
        })
        .collect();
    assert!(heights[0] > 10_000.0 && (heights[1] - 5.6).abs() < 1e-9);
    assert!(
        (heights[2] - 8.6).abs() < 1e-9,
        "規格深改 8：{}",
        heights[2]
    );

    // 單顆換規格（覆寫保留）、此宿主批次換規格、刪孔
    let spec_b = doc
        .add_hole_spec("孔 B".into(), 4.0, None, None, None, None, None)
        .unwrap();
    doc.set_hole_spec_target(&target, &holes[1].id, &spec_b)
        .unwrap();
    let holes = doc.holes_for_target(&target).unwrap();
    assert_eq!(holes[1].spec_id, spec_b);
    assert_eq!(
        holes[1].depth_override,
        Some(HoleDepth::Blind(5.0)),
        "換規格保留深度覆寫"
    );
    assert_eq!(
        doc.replace_hole_spec_target(&spec, &spec_b, Some(&target))
            .unwrap(),
        2,
        "只改此實體內引用舊規格的兩顆"
    );
    assert_eq!(doc.hole_spec_ref_count(&spec), 0);
    assert!(doc.delete_hole_target(&target, &holes[0].id));
    assert_eq!(doc.holes_for_target(&target).unwrap().len(), 2);
    // 不正確的深度覆寫／宿主被擋、不留殘留
    assert!(
        doc.add_hole_target(
            &target,
            [0.0; 3],
            [0.0, 0.0, 1.0],
            &spec_b,
            Some(HoleDepth::Blind(0.0))
        )
        .is_err()
    );
    assert!(
        doc.add_hole_target(
            &HoleTarget::Solid("s_nope".into()),
            [0.0; 3],
            [0.0, 0.0, 1.0],
            &spec_b,
            None
        )
        .is_err()
    );
    assert_eq!(doc.holes_for_target(&target).unwrap().len(), 2);
}

#[test]
fn thread_profile_derivation_and_fallback() {
    let spec = |diameter: f64, thread: Option<&str>, pitch: Option<f64>| HoleSpec {
        id: "s".into(),
        name: "規格".into(),
        diameter,
        thread: thread.map(str::to_owned),
        pitch,
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    };
    // 內建粗牙：標示解析公稱徑，牙高約半個螺距，全部可切真牙
    for p in THREAD_PRESETS {
        let s = spec(p.tap_drill_diameter, Some(&p.label()), Some(p.pitch));
        assert_eq!(
            s.nominal_diameter(),
            Some(p.nominal_diameter),
            "{}",
            p.designation
        );
        assert_eq!(
            s.thread_profile(),
            Some(ThreadCut {
                nominal_diameter: p.nominal_diameter,
                pitch: p.pitch,
                profile: p.profile,
                left_hand: false,
            }),
            "{}",
            p.designation
        );
        assert_eq!(s.thread_notice(None), None);
    }
    // 客製標示沒有公稱徑：底孔徑＋螺距推導（M5×0.75 底孔 4.25 → 5.0）
    let custom = spec(4.25, Some("custom × 0.75"), Some(0.75));
    assert_eq!(custom.nominal_diameter(), Some(5.0));
    assert_eq!(
        custom.thread_profile(),
        Some(ThreadCut {
            nominal_diameter: 5.0,
            pitch: 0.75,
            profile: ThreadProfile::Triangle,
            left_hand: false
        })
    );
    // 舊檔遷移客製規格（螺距未知）：退回底孔並提示補螺距
    let legacy = spec(5.0, Some("custom Ø5"), None);
    assert_eq!(legacy.thread_profile(), None);
    assert!(legacy.thread_notice(None).unwrap().contains("螺距未知"));
    // 底孔徑等於公稱徑（牙高 0）或底孔太小（牙高 > 0.7 螺距）：退回底孔
    assert_eq!(
        spec(6.0, Some("M6 × 1.0"), Some(1.0)).thread_profile(),
        None
    );
    assert_eq!(
        spec(3.0, Some("M6 × 1.0"), Some(1.0)).thread_profile(),
        None
    );
    assert!(
        spec(6.0, Some("M6 × 1.0"), Some(1.0))
            .thread_notice(None)
            .unwrap()
            .contains("僅切底孔")
    );
    // 自動上限＝建議圈數：盲孔再深都切滿、不提示
    let m6 = spec(5.0, Some("M6 × 1.0"), Some(1.0));
    assert_eq!(m6.thread_notice(Some(500.0)), None);
    // 自訂上限小於需要圈數：提示牙型只切前段；上限內不提示
    let mut capped = m6.clone();
    capped.max_turns = Some(10.0);
    assert_eq!(capped.thread_notice(Some(10.0)), None);
    assert!(
        capped
            .thread_notice(Some(11.0))
            .unwrap()
            .contains("牙數超過上限")
    );
}

#[test]
fn thread_cutters_blind_through_and_cap() {
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let target = HoleTarget::Solid(solid_id);
    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    // 盲孔 6（上限內）：一支真牙型刀具，長 = margin 0.5 + 6
    doc.add_hole_target(
        &target,
        [-5.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(6.0)),
    )
    .unwrap();
    // 貫穿（宿主高 20、孔在 z=10）：估厚度 10，自動上限＝
    // 建議 10 圈，只切需要的牙長；底孔圓柱補確保打通
    doc.add_hole_target(
        &target,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Through),
    )
    .unwrap();
    // 盲孔 200（自動上限＝建議 200 圈，不再被固定 160 封頂）：
    // 牙型切滿 200mm，不必底孔圓柱補切
    doc.add_hole_target(
        &target,
        [5.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(200.0)),
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("boolean")
    };
    let kinds: Vec<(geom::PrimKind, f64)> = groups[1]
        .iter()
        .map(|op| match &op.geom {
            Geom::Prim { kind, params } => (*kind, params["h"]),
            other => panic!("prim cutter: {other:?}"),
        })
        .collect();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    assert_eq!(kinds[0], (geom::PrimKind::Thread, 6.5), "盲孔真牙型刀具");
    assert_eq!(
        kinds[1],
        (geom::PrimKind::Thread, 10.5),
        "貫穿只切估計厚度牙長"
    );
    assert!(
        kinds[2].0 == geom::PrimKind::Cylinder && kinds[2].1 > 10_000.0,
        "貫穿底孔補切"
    );
    assert_eq!(
        kinds[3],
        (geom::PrimKind::Thread, 200.5),
        "自動上限依深度算，超深盲孔切滿"
    );
    // 牙型刀具參數：d=公稱徑、clearance=牙高、profile=2 內螺紋
    let Geom::Prim { params, .. } = &groups[1][0].geom else {
        panic!("thread prim")
    };
    assert_eq!(params["d"], 6.0);
    assert_eq!(params["pitch"], 1.0);
    assert_eq!(params["clearance"], 0.5);
    assert_eq!(params["profile"], 2.0);
}

#[test]
fn trapezoid_left_hand_cutter_and_legacy_json() {
    // Tr12×3 左旋規格：牙溝刀具 profile=3（梯形）、hand=-1、
    // d=公稱徑 12、clearance=牙高 (12-9)/2=1.5
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let preset = thread_preset("Tr12").unwrap();
    let spec = doc
        .add_hole_spec_full(
            "Tr12 左旋螺孔".into(),
            preset.tap_drill_diameter,
            Some(preset.label()),
            Some(preset.pitch),
            None,
            None,
            None,
            Some(preset.profile),
            true,
        )
        .unwrap();
    doc.add_hole_target(
        &HoleTarget::Solid(solid_id),
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(12.0)),
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("boolean")
    };
    let Geom::Prim { kind, params } = &groups[1][0].geom else {
        panic!("thread prim")
    };
    assert_eq!(*kind, geom::PrimKind::Thread);
    assert_eq!(params["d"], 12.0);
    assert_eq!(params["pitch"], 3.0);
    assert_eq!(params["clearance"], 1.5);
    assert_eq!(params["profile"], 3.0, "梯形牙溝");
    assert_eq!(params["hand"], -1.0, "左旋");
    assert_eq!(params["leadIn"], 0.0, "螺孔無導角");
    // 存檔往返保留 profile/left_hand
    let json = serde_json::to_string(doc.hole_spec(&spec).unwrap()).unwrap();
    assert!(json.contains("\"profile\":\"trapezoid\""), "{json}");
    assert!(json.contains("\"left_hand\":true"), "{json}");
    let back: HoleSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(back.effective_profile(), ThreadProfile::Trapezoid);
    assert!(back.left_hand);
    // 舊檔 JSON（無 profile/left_hand）：三角牙右旋照常切削；
    // 標示是 Tr 預設時推導梯形牙（手填標示的舊規格）
    let legacy: HoleSpec = serde_json::from_str(
        r#"{"id":"s1","name":"M6","diameter":5.0,"thread":"M6 × 1.0","pitch":1.0}"#,
    )
    .unwrap();
    assert_eq!(legacy.profile, None);
    assert!(!legacy.left_hand);
    assert_eq!(legacy.effective_profile(), ThreadProfile::Triangle);
    assert!(legacy.thread_profile().is_some());
    let legacy_tr: HoleSpec = serde_json::from_str(
        r#"{"id":"s2","name":"Tr12","diameter":9.0,"thread":"Tr12 × 3","pitch":3.0}"#,
    )
    .unwrap();
    assert_eq!(legacy_tr.effective_profile(), ThreadProfile::Trapezoid);
    assert_eq!(legacy_tr.nominal_diameter(), Some(12.0));
    // 右旋三角規格不寫 profile/left_hand 欄位（與舊檔同形）
    let plain_json = serde_json::to_string(&legacy).unwrap();
    assert!(!plain_json.contains("profile"), "{plain_json}");
    assert!(!plain_json.contains("left_hand"), "{plain_json}");
}

#[test]
fn through_thread_covers_thick_host() {
    // bolt2.d123 回歸：100mm 方塊 M6×1.0 貫穿，舊上限 48 圈
    // 牙型只到一半；現在自動上限＝建議 100 圈，切滿 100mm。
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: [
                ("w".into(), 100.0),
                ("d".into(), 100.0),
                ("h".into(), 100.0),
            ]
            .into(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    doc.add_hole_target(
        &HoleTarget::Solid(solid_id),
        [0.0, 0.0, 100.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Through),
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("boolean")
    };
    let thread_h = groups[1]
        .iter()
        .find_map(|op| match &op.geom {
            Geom::Prim {
                kind: geom::PrimKind::Thread,
                params,
            } => Some(params["h"]),
            _ => None,
        })
        .expect("thread cutter");
    assert_eq!(thread_h, 100.5, "margin 0.5＋建議 100 圈×螺距 1");
}

#[test]
fn thread_turn_suggestion_custom_cap_and_legacy_compat() {
    // 建議值：需要牙長÷螺距無條件進位、至少 1 圈；不合法回 None
    assert_eq!(suggested_thread_turns(100.0, 1.0), Some(100.0));
    assert_eq!(suggested_thread_turns(10.0, 1.25), Some(8.0));
    assert_eq!(suggested_thread_turns(10.1, 1.25), Some(9.0));
    assert_eq!(suggested_thread_turns(0.2, 1.0), Some(1.0));
    assert_eq!(suggested_thread_turns(0.0, 1.0), None);
    assert_eq!(suggested_thread_turns(10.0, 0.0), None);
    assert_eq!(suggested_thread_turns(f64::NAN, 1.0), None);

    // 自動預設：上限＝建議值；需要長度未知退回 160；自訂優先
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let target = HoleTarget::Solid(solid_id);
    let auto = doc
        .add_hole_spec(
            "M6 自動".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    let auto_spec = doc.hole_spec(&auto).unwrap().clone();
    assert_eq!(auto_spec.max_turns, None, "預設自動");
    assert_eq!(auto_spec.effective_max_turns(Some(100.0), 1.0), 100.0);
    assert_eq!(
        auto_spec.effective_max_turns(None, 1.0),
        FALLBACK_THREAD_TURNS
    );

    // 自訂上限生效：實際圈數 = min(需要, 上限)，其餘底孔補切
    let capped = doc
        .add_hole_spec(
            "M6 上限10".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            Some(10.0),
        )
        .unwrap();
    assert_eq!(
        doc.hole_spec(&capped)
            .unwrap()
            .effective_max_turns(Some(100.0), 1.0),
        10.0
    );
    doc.add_hole_target(
        &target,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &capped,
        Some(HoleDepth::Blind(200.0)),
    )
    .unwrap();
    let flat = doc.flatten(false);
    let Geom::Bool { groups, .. } = &*flat[0].geom else {
        panic!("boolean")
    };
    let kinds: Vec<(geom::PrimKind, f64)> = groups[1]
        .iter()
        .map(|op| match &op.geom {
            Geom::Prim { kind, params } => (*kind, params["h"]),
            other => panic!("prim cutter: {other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            (geom::PrimKind::Thread, 10.5),
            (geom::PrimKind::Cylinder, 200.5)
        ],
        "自訂 10 圈＋底孔補到孔底"
    );
    // 上限不合法擋下
    assert!(
        doc.add_hole_spec("壞".into(), 5.0, None, Some(1.0), None, None, Some(0.0))
            .is_err()
    );
    assert!(
        doc.add_hole_spec(
            "壞".into(),
            5.0,
            None,
            Some(1.0),
            None,
            None,
            Some(f64::INFINITY)
        )
        .is_err()
    );

    // 舊檔相容：沒有 max_turns 欄位的規格 JSON 載入為自動；
    // 自訂值存檔往返保留，自動不寫欄位
    let legacy: HoleSpec = serde_json::from_str(
        r#"{"id":"s1","name":"M6","diameter":5.0,"thread":"M6 × 1.0","pitch":1.0}"#,
    )
    .unwrap();
    assert_eq!(legacy.max_turns, None, "舊檔＝自動");
    let auto_json = serde_json::to_string(&legacy).unwrap();
    assert!(
        !auto_json.contains("max_turns"),
        "自動不寫欄位：{auto_json}"
    );
    let custom_json = serde_json::to_string(doc.hole_spec(&capped).unwrap()).unwrap();
    assert!(custom_json.contains("\"max_turns\":10.0"), "{custom_json}");
    let back: HoleSpec = serde_json::from_str(&custom_json).unwrap();
    assert_eq!(back.max_turns, Some(10.0));
}

#[test]
fn old_file_holes_become_threaded_or_stay_tap_drill() {
    // 相容策略：不新增欄位、不升版。舊檔規格有 pitch → 既有孔
    // 載入後自動切真牙型；pitch 未知（舊檔遷移客製）→ 僅底孔。
    let build = |pitch: Option<f64>| {
        let mut doc = Doc::default();
        let solid_id = doc.add_solid(
            Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            Transform::default(),
            "方塊",
            None,
        );
        let spec = doc
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                pitch,
                Some(6.0),
                None,
                None,
            )
            .unwrap();
        doc.add_hole_target(
            &HoleTarget::Solid(solid_id),
            [0.0, 0.0, 10.0],
            [0.0, 0.0, 1.0],
            &spec,
            None,
        )
        .unwrap();
        let json = doc.to_project_json().unwrap();
        assert!(json.contains("\"version\":8"), "不升版：{json}");
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&json).unwrap());
        let flat = back.flatten(false);
        let Geom::Bool { groups, .. } = &*flat[0].geom else {
            panic!("boolean")
        };
        groups[1]
            .iter()
            .map(|op| match &op.geom {
                Geom::Prim { kind, .. } => *kind,
                other => panic!("prim cutter: {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        build(Some(1.0)),
        vec![geom::PrimKind::Thread],
        "有螺距的舊孔變真牙"
    );
    assert_eq!(
        build(None),
        vec![geom::PrimKind::Cylinder],
        "螺距未知的舊孔僅底孔"
    );
}

#[test]
fn solid_hole_roundtrip_version_8_and_old_file_defaults() {
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    let target = HoleTarget::Solid(solid_id.clone());
    doc.add_hole_target(
        &target,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(6.0)),
    )
    .unwrap();
    // 一般實體螺孔是舊版認不得的欄位，含它必須寫版本 8
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":8"), "{json}");
    assert!(
        json.contains("\"depth_override\":{\"blind\":6.0}"),
        "{json}"
    );
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    let holes = back.holes_for_target(&target).unwrap();
    assert_eq!(holes.len(), 1);
    assert_eq!(holes[0].depth_override, Some(HoleDepth::Blind(6.0)));
    assert_eq!(back.hole_spec_ref_count(&spec), 1);
    // 未來版（14）明確拒絕
    let future = json.replace("\"version\":8", "\"version\":15");
    assert!(Doc::parse_project_json(&future).is_err());

    // 舊檔（實體沒有 holes 欄位）照常開啟、孔清單為空、版本不升
    let mut plain = Doc::default();
    let plain_id = plain.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let json = plain.to_project_json().unwrap();
    assert!(json.contains("\"version\":2"), "{json}");
    assert!(!json.contains("\"holes\""), "空孔清單不寫入：{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert!(
        back.holes_for_target(&HoleTarget::Solid(plain_id))
            .unwrap()
            .is_empty()
    );

    // 舊檔的 Instance 孔沒有 depth_override：用規格深度、版本維持 6
    let (mut doc, id) = doc_with_assembly();
    let inst_id = doc.assembly(&id).unwrap().instances[0].id.clone();
    let spec = doc
        .add_hole_spec("孔 A".into(), 6.0, None, None, Some(9.0), None, None)
        .unwrap();
    doc.add_hole(
        Some(&id),
        &inst_id,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
    )
    .unwrap();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":6"), "{json}");
    assert!(!json.contains("depth_override"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    let hole = &back.holes_for(Some(&id), &inst_id).unwrap()[0];
    assert_eq!(hole.depth_override, None);
    assert_eq!(
        hole.effective_depth(back.hole_spec(&spec).unwrap()),
        Some(9.0)
    );
}

#[test]
fn make_part_keeps_solid_holes_for_new_instances() {
    // 實體打好螺孔再變零件：原實體轉 Instance 保留孔，模板存一份，
    // 之後新增的 Instance 繼承（換新 id）；在 Instance 上另外打的
    // 孔是 instance-local，不被下一個新 Instance 繼承
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let spec = doc
        .add_hole_spec(
            "M6 螺孔".into(),
            5.0,
            Some("M6 × 1.0".into()),
            Some(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    let target = HoleTarget::Solid(solid_id.clone());
    doc.add_hole_target(
        &target,
        [-5.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Through),
    )
    .unwrap();
    doc.add_hole_target(
        &target,
        [5.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(4.0)),
    )
    .unwrap();
    let orig_ids: Vec<String> = doc
        .holes_for_target(&target)
        .unwrap()
        .iter()
        .map(|h| h.id.clone())
        .collect();

    let (part_id, created) = doc
        .add_part_from_solid(
            &solid_id,
            "多孔零件",
            "ISO-10303-21;".into(),
            "hash-holes".into(),
            "多孔零件.step".into(),
        )
        .unwrap();
    assert!(created);
    assert_eq!(
        doc.part(&part_id).unwrap().holes.len(),
        2,
        "模板要存變零件當下的螺孔"
    );
    // 原實體就地轉 Instance，孔保留（id 不變）
    let orig = doc
        .holes_for_target(&HoleTarget::Instance {
            assembly_id: None,
            instance_id: solid_id.clone(),
        })
        .unwrap();
    assert_eq!(
        orig.iter().map(|h| h.id.clone()).collect::<Vec<_>>(),
        orig_ids
    );

    // 新 Instance 繼承模板兩孔（位置／深度相同、id 換新）
    let node_id = doc.add_instance(&part_id, Transform::default()).unwrap();
    let holes = doc.holes_for(None, &node_id).unwrap();
    assert_eq!(holes.len(), 2);
    assert!(
        holes.iter().all(|h| !orig_ids.contains(&h.id)),
        "繼承的孔要換新 id"
    );
    assert_eq!(holes[0].depth_override, Some(HoleDepth::Through));
    assert_eq!(holes[1].depth_override, Some(HoleDepth::Blind(4.0)));
    // 引用數含模板：模板 2＋原 Instance 2＋新 Instance 2
    assert_eq!(doc.hole_spec_ref_count(&spec), 6);
    assert_eq!(doc.delete_hole_spec(&spec), Err(6));

    // 在新 Instance 上另外打一顆，下一個新 Instance 只繼承模板兩顆
    doc.add_hole(None, &node_id, [0.0, 0.0, 10.0], [0.0, 0.0, 1.0], &spec)
        .unwrap();
    let node2 = doc.add_instance(&part_id, Transform::default()).unwrap();
    assert_eq!(
        doc.holes_for(None, &node2).unwrap().len(),
        2,
        "instance-local 孔不進模板"
    );

    // 全檔案批次換規格含模板：之後新增的 Instance 繼承到的也是新規格
    let spec_b = doc
        .add_hole_spec("孔 B".into(), 4.0, None, None, None, None, None)
        .unwrap();
    let changed = doc.replace_hole_spec(&spec, &spec_b, None).unwrap();
    assert_eq!(changed, doc.hole_spec_ref_count(&spec_b));
    assert_eq!(doc.hole_spec_ref_count(&spec), 0);
    let node3 = doc.add_instance(&part_id, Transform::default()).unwrap();
    assert!(
        doc.holes_for(None, &node3)
            .unwrap()
            .iter()
            .all(|h| h.spec_id == spec_b)
    );

    // 存檔往返（版本 8）後模板還在，新 Instance 一樣繼承
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":8"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.part(&part_id).unwrap().holes.len(), 2);
    let node4 = back.add_instance(&part_id, Transform::default()).unwrap();
    assert_eq!(back.holes_for(None, &node4).unwrap().len(), 2);
}

#[test]
fn duplicate_solid_reids_holes_and_load_dedupes_solid_hole_ids() {
    let mut doc = Doc::default();
    let solid_id = doc.add_solid(
        Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );
    let spec = doc
        .add_hole_spec("孔 A".into(), 6.0, None, None, None, None, None)
        .unwrap();
    let target = HoleTarget::Solid(solid_id.clone());
    doc.add_hole_target(
        &target,
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        &spec,
        Some(HoleDepth::Blind(3.0)),
    )
    .unwrap();
    let orig_id = doc.holes_for_target(&target).unwrap()[0].id.clone();

    // 複製實體：副本的孔換新 id，規格引用保留
    let clip = doc.copy_nodes(std::slice::from_ref(&solid_id));
    let pasted = doc.paste(&clip, [20.0, 0.0, 0.0]);
    let copy_holes = doc
        .holes_for_target(&HoleTarget::Solid(pasted[0].clone()))
        .unwrap();
    assert_eq!(copy_holes.len(), 1);
    assert_ne!(copy_holes[0].id, orig_id);
    assert_eq!(copy_holes[0].spec_id, spec);
    assert_eq!(doc.hole_spec_ref_count(&spec), 2);

    // 載入時實體孔 id 重複／空白換新號（比照 Instance 孔）
    let mut data = doc.to_data();
    if let SceneNode::Solid(sol) = &mut data.nodes[0] {
        sol.holes[0].id = "hole_dup".into();
    }
    if let SceneNode::Solid(sol) = &mut data.nodes[1] {
        sol.holes[0].id = "hole_dup".into();
    }
    let mut back = Doc::default();
    let fixed = back.load_data(data);
    assert!(fixed >= 1, "重複孔 id 要換號");
    let a = back.holes_for_target(&target).unwrap()[0].id.clone();
    let b = back
        .holes_for_target(&HoleTarget::Solid(pasted[0].clone()))
        .unwrap()[0]
        .id
        .clone();
    assert_ne!(a, b);
}
