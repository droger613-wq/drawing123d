//! Session 整合測試：以 Command 驅動完整建模流程，驗證 Undo/Redo、
//! 選取與文件狀態的一致性。用 `use super::*` 是因為要檢查 history、
//! selection 等 crate 內部狀態，不只公開 API 的回傳值。

use super::*;
use drawing123d_engine::direct::OcctManifoldKernel;

#[test]
fn undo_redo_keep_current_display_unit() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    // 快照裡是 mm，切換顯示單位不進 history
    s.doc.display_unit = geom::LengthUnit::In;
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty());
    assert_eq!(
        s.doc.display_unit,
        geom::LengthUnit::In,
        "undo 不可把單位改回快照的 mm"
    );
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
    assert_eq!(s.doc.display_unit, geom::LengthUnit::In);
}

#[test]
fn prim_and_face_prim_get_auto_names_and_undo_restores() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let id = s.selection[0].clone();
    let node = s.doc.get(&id).unwrap();
    assert_eq!(node.name(), "方塊 1");
    assert_eq!(
        node.auto(),
        Some(&doc::AutoName::new("tool.prim_box.label", 1))
    );
    s.execute(Command::AddFacePrim {
        kind: FacePrimKind::Rect,
        params: FacePrimKind::Rect.default_params(),
        t: Transform::default(),
        host_id: None,
    })
    .unwrap();
    let sk = s.doc.get(&s.selection[0]).unwrap();
    assert_eq!(sk.name(), "矩形面 1");
    assert_eq!(
        sk.auto().map(|a| a.key.as_str()),
        Some("tool.face_rect.label")
    );
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty());
}

#[test]
fn command_convert_meshes_replaces_geometry_in_one_undo_step() {
    let mut s = Session::default();
    let data = geom::encode_mesh_b64(&geom::WeldedMesh {
        positions: vec![
            0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0,
        ],
        indices: vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3],
    });
    for name in ["a", "b"] {
        s.execute(Command::AddMesh {
            data: data.clone(),
            hash: name.into(),
            name: name.into(),
        })
        .unwrap();
    }
    let ids: Vec<String> = s.doc.nodes.iter().map(|n| n.id().to_owned()).collect();
    let solid = Geom::Imported {
        format: "step".into(),
        data: "x".into(),
        hash: "x".into(),
        name: None,
        part: None,
    };
    let items: Vec<_> = ids.iter().map(|id| (id.clone(), solid.clone())).collect();
    s.execute(Command::ConvertMeshes {
        items: items.clone(),
    })
    .unwrap();
    let meshes = |s: &Session| {
        s.doc
            .flatten(false)
            .iter()
            .filter(|f| matches!(&*f.geom, Geom::Mesh { .. }))
            .count()
    };
    assert_eq!(meshes(&s), 0);
    assert!(
        s.execute(Command::ConvertMeshes { items }).is_err(),
        "已是實體就不能再轉"
    );
    s.execute(Command::Undo).unwrap();
    assert_eq!(meshes(&s), 2);
}

#[test]
fn command_add_boolean_and_undo() {
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let b_id = s.selection[0].clone();
    s.execute(Command::AddPrim {
        kind: PrimKind::Cylinder,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let c_id = s.selection[0].clone();
    s.boolean_sync(&mut k, BoolOp::Cut, vec![b_id, c_id])
        .unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
    let out = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    assert!((out.mesh.volume - (8000.0 - std::f64::consts::PI * 100.0 * 20.0)).abs() < 1e-2);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 2);
}

#[test]
fn mirrored_copy_works_with_the_kernel() {
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    let t = Transform {
        p: [30.0, 0.0, 0.0],
        ..Default::default()
    };
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t,
    })
    .unwrap();
    let a = s.selection[0].clone();
    let mirror = doc::pattern::Pattern::Mirror {
        point: [0.0; 3],
        normal: [1.0, 0.0, 0.0],
    };
    s.execute(Command::Pattern {
        ids: vec![a],
        pattern: mirror,
    })
    .unwrap();
    // 原件與鏡射件分離，聯集體積應為兩倍且為正
    let ids = s.selection.clone();
    s.boolean_sync(&mut k, BoolOp::Union, ids).unwrap();
    let out = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    assert!(
        (out.mesh.volume - 16000.0).abs() < 1e-2,
        "{}",
        out.mesh.volume
    );
}

#[test]
fn command_align_and_snap_face_are_single_undo_steps() {
    use geom::align::AlignMode;
    let mut s = Session::default();
    let add = |s: &mut Session, p: [f64; 3]| {
        let t = Transform {
            p,
            ..Default::default()
        };
        s.execute(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t,
        })
        .unwrap();
        s.selection[0].clone()
    };
    let a = add(&mut s, [0.0, 0.0, 0.0]);
    let b = add(&mut s, [50.0, 10.0, 5.0]);
    let boxed = |x: f64, z: f64| BBox {
        min: [x - 10.0, -10.0, z],
        max: [x + 10.0, 10.0, z + 20.0],
    };
    let items = vec![(a.clone(), boxed(0.0, 0.0)), (b.clone(), boxed(50.0, 5.0))];
    let handle = AlignHandle {
        axis: 2,
        mode: AlignMode::Min,
    };
    s.execute(Command::Align {
        items: items.clone(),
        handle,
    })
    .unwrap();
    assert_eq!(s.doc.get(&b).unwrap().transform().p, [50.0, 10.0, 0.0]);
    assert_eq!(s.doc.get(&a).unwrap().transform().p, [0.0; 3]);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.get(&b).unwrap().transform().p, [50.0, 10.0, 5.0]);
    let level = vec![(a.clone(), boxed(0.0, 0.0)), (b.clone(), boxed(50.0, 0.0))];
    assert!(
        s.execute(Command::Align {
            items: level,
            handle
        })
        .is_err()
    );
    assert!(
        s.execute(Command::Align {
            items: items[..1].to_vec(),
            handle
        })
        .is_err()
    );

    // b 的左面貼到 a 的頂面
    s.execute(Command::SnapFace {
        id: b.clone(),
        from_point: [40.0, 10.0, 15.0],
        from_normal: [-1.0, 0.0, 0.0],
        to_point: [0.0, 0.0, 20.0],
        to_normal: [0.0, 0.0, 1.0],
    })
    .unwrap();
    let p = s.doc.get(&b).unwrap().transform().p;
    assert!((p[2] - 30.0).abs() < 1e-9 && p[1].abs() < 1e-9, "{p:?}");
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.get(&b).unwrap().transform().p, [50.0, 10.0, 5.0]);
}

#[test]
fn ungroup_plain_solid_fails_without_extra_undo_step() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let id = s.selection[0].clone();
    // 非群組：回錯誤、物件還在；只有 AddPrim 一筆歷程，Undo 一次就回到空文件
    assert!(s.execute(Command::Ungroup { id: id.clone() }).is_err());
    assert_eq!(s.doc.nodes.len(), 1);
    assert!(s.doc.get(&id).is_some());
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty());
    assert!(!s.history.can_undo());
}

#[test]
fn command_annotations_undo_and_save() {
    let mut s = Session::default();
    let dim = AnnotationKind::Dim {
        a: [0.0; 3],
        b: [10.0, 0.0, 0.0],
        offset: None,
        label: None,
    };
    let note = AnnotationKind::Note {
        p: [0.0; 3],
        offset: [0.0, 0.0, 10.0],
        text: "備註".into(),
    };
    assert!(
        s.execute(Command::AddAnnotation {
            kind: AnnotationKind::Note {
                p: [0.0; 3],
                offset: [0.0; 3],
                text: " ".into()
            }
        })
        .is_err()
    );
    assert!(!s.history.can_undo());
    s.execute(Command::AddAnnotation { kind: dim.clone() })
        .unwrap();
    s.execute(Command::AddAnnotation { kind: note }).unwrap();
    let json = s.doc.to_project_json().unwrap();
    let first = s.doc.annotations[0].id.clone();
    s.execute(Command::RemoveAnnotation { id: first.clone() })
        .unwrap();
    assert!(s.execute(Command::RemoveAnnotation { id: first }).is_err());
    assert_eq!(s.doc.annotations.len(), 1);
    s.execute(Command::ClearAnnotations).unwrap();
    assert!(s.doc.annotations.is_empty());
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.annotations.len(), 2);

    let mut loaded = Doc::default();
    assert_eq!(loaded.load_data(Doc::parse_project_json(&json).unwrap()), 0);
    assert_eq!(loaded.annotations[0].kind, dim);
    let added = loaded.add_annotation(dim);
    assert!(loaded.annotations[..2].iter().all(|x| x.id != added));
}

#[test]
fn command_copy_paste_and_pattern() {
    use doc::pattern::PatternDir;
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let a = s.selection[0].clone();
    assert!(s.execute(Command::Paste).is_err());
    s.execute(Command::Copy {
        ids: vec![a.clone()],
    })
    .unwrap();
    s.execute(Command::Paste).unwrap();
    s.execute(Command::Paste).unwrap();
    assert_eq!(s.doc.nodes.len(), 3);
    let b = s.selection[0].clone();
    assert!(b != a && s.doc.get(&b).unwrap().transform().p[..2] == [20.0, 20.0]);
    assert_ne!(s.doc.get(&b).unwrap().name(), s.doc.get(&a).unwrap().name());
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 2);
    s.execute(Command::Duplicate {
        ids: vec![a.clone()],
    })
    .unwrap();
    assert_eq!(
        s.doc.get(&s.selection[0]).unwrap().transform().p[..2],
        [10.0, 10.0]
    );

    // 群組再製後子節點也要換新 id
    let ids: Vec<String> = s.doc.nodes.iter().map(|n| n.id().to_owned()).collect();
    s.execute(Command::Group { ids }).unwrap();
    let g = s.selection[0].clone();
    s.execute(Command::Duplicate { ids: vec![g] }).unwrap();
    let all: Vec<String> = s
        .doc
        .flatten(true)
        .iter()
        .map(|f| f.id.to_owned())
        .collect();
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(all.len(), unique.len());

    s.execute(Command::NewDoc).unwrap();
    let t = Transform {
        p: [30.0, 0.0, 0.0],
        ..Default::default()
    };
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t,
    })
    .unwrap();
    let a = s.selection[0].clone();
    let mirror = Pattern::Mirror {
        point: [0.0; 3],
        normal: [1.0, 0.0, 0.0],
    };
    s.execute(Command::Pattern {
        ids: vec![a.clone()],
        pattern: mirror,
    })
    .unwrap();
    assert_eq!(s.selection.len(), 2);
    let m = s.selection[1].clone();
    let t = s.doc.get(&m).unwrap().transform().clone();
    assert!(
        (t.p[0] + 30.0).abs() < 1e-9 && t.s.iter().product::<f64>() < 0.0,
        "{t:?}"
    );
    // 鏡射後的物體仍可改位置
    s.execute(Command::SetTransform { id: m, t }).unwrap();
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
    let dirs = vec![PatternDir {
        dir: [1.0, 0.0, 0.0],
        spacing: 30.0,
        count: 4,
    }];
    s.execute(Command::Pattern {
        ids: vec![a.clone()],
        pattern: Pattern::Rect { dirs },
    })
    .unwrap();
    assert_eq!(s.doc.nodes.len(), 4);
    let one = Pattern::Circular {
        point: [0.0; 3],
        axis: [0.0, 0.0, 1.0],
        count: 1,
        angle_deg: 360.0,
    };
    assert!(
        s.execute(Command::Pattern {
            ids: vec![a],
            pattern: one
        })
        .is_err()
    );
}

#[test]
fn command_transform_prim_params_and_material() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let id = s.selection[0].clone();

    s.execute(Command::Rotate {
        ids: vec![id.clone()],
        axis: [0.0, 0.0, 1.0],
        angle_deg: 90.0,
        pivot: [0.0, 0.0, 0.0],
    })
    .unwrap();
    s.execute(Command::Scale {
        ids: vec![id.clone()],
        factor: [2.0, 1.0, 1.0],
        pivot: Some([0.0, 0.0, 0.0]),
    })
    .unwrap();
    s.execute(Command::SetPrimParams {
        id: id.clone(),
        params: [("w".into(), 42.0)].into(),
    })
    .unwrap();
    s.execute(Command::SetMaterial {
        ids: vec![id.clone()],
        mat: MaterialSpec {
            preset: "polished-gold".into(),
            overlay: false,
            custom: None,
        },
        color: Some("#112233".into()),
    })
    .unwrap();
    s.execute(Command::SetColor {
        ids: vec![id.clone()],
        color: "#3fa34d".into(),
    })
    .unwrap();

    if let doc::SceneNode::Solid(sol) = s.doc.get(&id).unwrap() {
        assert_eq!(sol.color, "#3fa34d");
        assert!(sol.mat.as_ref().unwrap().overlay);
        if let Geom::Prim { params, .. } = &sol.geom {
            assert_eq!(params.get("w"), Some(&42.0));
        } else {
            panic!("expected prim");
        }
    }
    // 復原一次應回到 SetColor 前的顏色
    s.execute(Command::Undo).unwrap();
    if let doc::SceneNode::Solid(sol) = s.doc.get(&id).unwrap() {
        assert_eq!(sol.color, "#112233");
    }
}

#[test]
fn command_smart_scale_and_face_prims() {
    let mut s = Session::default();
    // 繞 Z 轉 90° 的方塊：局部 X 的修改要落在世界 Y
    let q = [
        0.0,
        0.0,
        std::f64::consts::FRAC_1_SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
    ];
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: PrimKind::Box.default_params(),
        t: Transform {
            p: [10.0, 20.0, 0.0],
            q,
            s: [1.0; 3],
        },
    })
    .unwrap();
    let id = s.selection[0].clone();
    s.execute(Command::SmartScale {
        id: id.clone(),
        factor: [2.0, 1.0, 1.0],
        offset: [5.0, 0.0, 0.0],
    })
    .unwrap();
    let t = s.doc.get(&id).unwrap().transform().clone();
    assert_eq!(t.s, [2.0, 1.0, 1.0]);
    assert!(
        (t.p[0] - 10.0).abs() < 1e-9 && (t.p[1] - 25.0).abs() < 1e-9,
        "{:?}",
        t.p
    );
    assert!(
        s.execute(Command::SmartScale {
            id: id.clone(),
            factor: [1.0; 3],
            offset: [0.0; 3]
        })
        .is_err()
    );
    assert!(
        s.execute(Command::SmartScale {
            id: id.clone(),
            factor: [0.0, 1.0, 1.0],
            offset: [0.0; 3]
        })
        .is_err()
    );
    assert!(
        s.execute(Command::SmartScale {
            id: "none".into(),
            factor: [2.0; 3],
            offset: [0.0; 3]
        })
        .is_err()
    );
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.get(&id).unwrap().transform().p, [10.0, 20.0, 0.0]);

    let kind = FacePrimKind::Polygon;
    let place = || Command::AddFacePrim {
        kind,
        params: kind.default_params(),
        t: Transform::default(),
        host_id: Some(id.clone()),
    };
    s.execute(place()).unwrap();
    let first = s.selection[0].clone();
    s.execute(place()).unwrap();
    let (Some(doc::SceneNode::Sketch(a)), Some(doc::SceneNode::Sketch(b))) =
        (s.doc.get(&first), s.doc.get(&s.selection[0]))
    else {
        panic!("expected sketches")
    };
    assert!(
        a.name.starts_with("多邊形面") && a.name != b.name,
        "{} / {}",
        a.name,
        b.name
    );
    assert_eq!(
        (a.entities.len(), a.host_id.as_deref()),
        (6, Some(id.as_str()))
    );
    assert!(
        s.execute(Command::AddFacePrim {
            kind,
            params: Default::default(),
            t: Transform::default(),
            host_id: None
        })
        .is_err()
    );
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
}

#[test]
fn command_import_2d_face_extrudes_all_contours_and_converts_to_sketch() {
    let svg = r#"<svg width="40mm" height="20mm" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z M5 5H15V15H5Z"/></svg>"#;
    let r = geom::import2d::parse_2d(svg, "plate.svg", None).unwrap();
    assert!(r.face);
    let mut k = OcctManifoldKernel::new();
    let mut s = Session::default();
    s.execute(Command::Import2d {
        name: "plate".into(),
        entities: r.entities,
        contours: Some(r.contours),
    })
    .unwrap();
    let id = s.selection[0].clone();
    let saved = serde_json::to_string(&s.doc.to_data()).unwrap();
    assert!(saved.contains("\"faceContours\""));
    s.execute_checked(
        &mut k,
        Command::ExtrudeSketch {
            sketch_id: id.clone(),
            point: [0.0, 0.0],
            dist: 5.0,
            draft: 0.0,
            mode: FeatureBoolMode::New,
            through: Vec::new(),
        },
    )
    .unwrap();
    let volume = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
    assert!((volume - (800.0 - 100.0) * 5.0).abs() < 1e-2, "{volume}");
    s.execute(Command::Undo).unwrap();
    s.execute(Command::FaceToSketch { id: id.clone() }).unwrap();
    assert!(
        matches!(s.doc.find(&id), Some(SceneNode::Sketch(sk)) if sk.face_contours.is_none() && sk.entities.len() == 8)
    );
    assert!(s.execute(Command::FaceToSketch { id: id.clone() }).is_err());
    s.execute(Command::Undo).unwrap();
    assert!(
        matches!(s.doc.find(&id), Some(SceneNode::Sketch(sk)) if sk.face_contours.is_some())
    );
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.find(&id).is_none(), "匯入為單一復原步驟");
}

#[test]
fn command_text_extrude_with_system_font() {
    // 讀不到微軟正黑體時改用內建字型（與其他平台一致），不跳過測試
    let font = std::fs::read(r"C:\Windows\Fonts\msjh.ttc").unwrap_or_else(|_| {
        include_bytes!("../../ui-kit/assets/fonts/SourceHanSansTC-Regular-subset.otf").to_vec()
    });
    let mut k = OcctManifoldKernel::new();
    for text in ["Drawing123D", "測試文字", "ABOQ&8@%"] {
        let contours = geom::text::text_contours(&[&font], text, 20.0, 0.0).unwrap();
        let mut s = Session::default();
        s.execute_checked(
            &mut k,
            Command::TextExtrude {
                contours,
                t: Transform::default(),
                dist: 5.0,
                embed: None,
                host_id: None,
                mode: FeatureBoolMode::New,
            },
        )
        .unwrap_or_else(|e| panic!("{text}: {e}"));
        let volume = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
        assert!(volume > 100.0, "{text}: volume {volume}");
    }
}

#[test]
fn command_sketch_extrude_revolve_and_brep_features() {
    use geom::sketch::{new_entity_id, rect_entities};

    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    let mut seq = 0u64;
    let mut mk_id = || new_entity_id(&mut seq);

    // 1. 建立草圖並擠出為實體
    let rect = rect_entities([-10.0, -10.0], [10.0, 10.0], &mut mk_id);
    s.execute(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: rect,
    })
    .unwrap();
    let sk_id = s.selection[0].clone();

    s.execute_checked(
        &mut k,
        Command::ExtrudeSketch {
            sketch_id: sk_id.clone(),
            point: [0.0, 0.0],
            dist: 20.0,
            draft: 0.0,
            mode: FeatureBoolMode::Auto,
            through: Vec::new(),
        },
    )
    .unwrap();
    let solid_id = s.selection[0].clone();

    let mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    assert!((mesh.mesh.volume - 8000.0).abs() < 1e-2);

    // 2. 圓角（有效與過大半徑測試）
    s.execute_checked(
        &mut k,
        Command::Fillet {
            id: solid_id.clone(),
            edges: vec![0, 1],
            r: 2.0,
        },
    )
    .unwrap();
    assert!(
        s.execute_checked(
            &mut k,
            Command::Fillet {
                id: solid_id.clone(),
                edges: vec![0],
                r: 500.0
            },
        )
        .is_err()
    );

    // 3. 復原回擠出後的方塊，再測試推拉面、倒角、抽殼、微調邊緣
    s.execute(Command::Undo).unwrap();
    let base_mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    let top_face = base_mesh
        .mesh
        .faces
        .iter()
        .enumerate()
        .find_map(|(fi, fr)| {
            let idx = base_mesh.mesh.indices[fr.start as usize * 3] as usize * 3;
            (base_mesh.mesh.normals[idx + 2] > 0.99).then_some(fi as u32)
        })
        .unwrap();

    s.execute_checked(
        &mut k,
        Command::FaceExtrude {
            id: solid_id.clone(),
            face: top_face,
            dist: 5.0,
            draft: 0.0,
            mode: FeatureBoolMode::Auto,
        },
    )
    .unwrap();
    let solid_id = s.selection[0].clone();
    let pushed_vol = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
    assert!((pushed_vol - 10000.0).abs() < 1e-2);

    s.execute_checked(
        &mut k,
        Command::Chamfer {
            id: solid_id.clone(),
            edges: vec![0],
            d: 1.5,
        },
    )
    .unwrap();
    let chamfer_mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    assert!(chamfer_mesh.mesh.volume < 10000.0);

    s.execute_checked(
        &mut k,
        Command::Shell {
            id: solid_id.clone(),
            faces: vec![top_face],
            t: 1.0,
            dir: ShellDir::In,
        },
    )
    .unwrap();
    let shell_mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    assert!(shell_mesh.mesh.volume < chamfer_mesh.mesh.volume);

    s.execute(Command::Undo).unwrap(); // 回到倒角
    s.execute(Command::Undo).unwrap(); // 回到推拉面
    s.execute_checked(
        &mut k,
        Command::EdgeTweak {
            id: solid_id.clone(),
            edges: Vec::new(),
            points: vec![[10.0, 10.0, 25.0]],
            delta: [0.0, 0.0, 5.0],
        },
    )
    .unwrap();
    let tweaked_vol = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
    assert!(tweaked_vol > 10000.0);

    // 4. 旋轉成形草圖
    let rev_rect = rect_entities([5.0, 0.0], [15.0, 10.0], &mut mk_id);
    s.execute(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: Some("旋轉草圖".into()),
        entities: rev_rect,
    })
    .unwrap();
    let rsk_id = s.selection[0].clone();
    s.execute_checked(
        &mut k,
        Command::RevolveSketch {
            sketch_id: rsk_id,
            point: [10.0, 5.0],
            axis: Axis3D {
                p: [0.0, 0.0, 0.0],
                d: [0.0, 1.0, 0.0],
            },
            angle_deg: 180.0,
            mode: FeatureBoolMode::New,
        },
    )
    .unwrap();
    let rev_sol_id = s.selection[0].clone();
    let rev_sol = match s.doc.get(&rev_sol_id).unwrap() {
        SceneNode::Solid(sol) => sol,
        _ => panic!("expected solid"),
    };
    let rev_vol = k.mesh(&rev_sol.geom).unwrap().mesh.volume;
    assert!((rev_vol - 1000.0 * std::f64::consts::PI).abs() < 15.0);
}

#[test]
fn command_import_123dx_single_undo() {
    let mut s = Session::default();
    let empty_asm = StepAssembly {
        proto_count: 1,
        instances: Vec::new(),
    };
    let parts = vec![
        StepImport {
            name: "part-1".into(),
            data: "ISO-10303-21;".into(),
            hash: "h1".into(),
            color: Some("#ff8000".into()),
            asm: empty_asm.clone(),
        },
        StepImport {
            name: "part-2".into(),
            data: "ISO-10303-21;".into(),
            hash: "h2".into(),
            color: None,
            asm: empty_asm,
        },
    ];
    let msg = s
        .execute(Command::Import123dx {
            file: "demo.123dx".into(),
            parts,
        })
        .unwrap();
    assert!(
        msg.contains("demo.123dx")
            && msg.contains("2 個零件")
            && msg.contains("已套用 1 個零件的顏色")
    );
    assert_eq!(s.doc.nodes.len(), 2);
    assert_eq!(s.selection.len(), 2);
    if let SceneNode::Solid(sol) = &s.doc.nodes[0] {
        assert_eq!(sol.color, "#ff8000");
    } else {
        panic!("expected solid");
    }

    // 單筆 Undo 一次清除全部匯入零件
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty());

    // Redo 一次還原全部匯入零件
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.nodes.len(), 2);
}

fn step_asm() -> StepAssembly {
    let inst = |proto_id: u32, tx: f64, color: Option<&str>| {
        let mut matrix = [0.0; 16];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[12] = tx;
        matrix[15] = 1.0;
        geom::StepAssemblyInstance {
            proto_id,
            matrix,
            color: color.map(str::to_owned),
            name: None,
            parent: None,
        }
    };
    StepAssembly {
        proto_count: 2,
        instances: vec![
            inst(0, 0.0, Some("#ff0000")),
            inst(1, 20.0, None),
            inst(0, 40.0, None),
        ],
    }
}

fn import_assembly(s: &mut Session, hash: &str) -> String {
    s.execute(Command::ImportAssembly {
        data: "ISO-10303-21;".into(),
        hash: hash.into(),
        name: "motor.step".into(),
        path: Some("/tmp/motor.step".into()),
        asm: step_asm(),
    })
    .unwrap();
    s.selection[0].clone()
}

#[test]
fn command_import_assembly_single_undo() {
    let mut s = Session::default();
    let id = import_assembly(&mut s, "h1");
    assert_eq!(s.doc.nodes.len(), 1);
    let asm = s.doc.assembly(&id).unwrap();
    assert_eq!(asm.instances.len(), 3);
    assert_eq!(asm.protos.len(), 2);
    // 原型顏色取該原型第一個有色實例
    assert_eq!(asm.protos[0].color.as_deref(), Some("#ff0000"));
    assert_eq!(asm.protos[1].color, None);
    assert_eq!(s.doc.flatten(false).len(), 3);
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty());
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
}

#[test]
fn command_reimport_assembly_keeps_hidden_and_single_undo() {
    let mut s = Session::default();
    let id = import_assembly(&mut s, "h1");
    let inst_id = s.doc.assembly(&id).unwrap().instances[0].id.clone();
    s.execute(Command::SetInstanceHidden {
        assembly_id: id.clone(),
        instance_id: inst_id.clone(),
        hidden: true,
    })
    .unwrap();
    s.execute(Command::ReimportAssembly {
        id: id.clone(),
        data: "ISO-10303-21;v2".into(),
        hash: "h2".into(),
        name: "motor.step".into(),
        path: Some("/tmp/motor.step".into()),
        asm: step_asm(),
    })
    .unwrap();
    let asm = s.doc.assembly(&id).unwrap();
    assert_eq!(asm.source_hash, "h2");
    assert_eq!(asm.instances[0].id, inst_id);
    assert!(asm.instances[0].hidden);
    assert_eq!(s.doc.flatten(false).len(), 2);
    // 單筆 Undo 回到重新匯入前（舊來源、隱藏狀態還在）
    s.execute(Command::Undo).unwrap();
    let asm = s.doc.assembly(&id).unwrap();
    assert_eq!(asm.source_hash, "h1");
    assert!(asm.instances[0].hidden);
}

#[test]
fn command_set_instance_hidden_single_undo() {
    let mut s = Session::default();
    let id = import_assembly(&mut s, "h1");
    let inst_id = s.doc.assembly(&id).unwrap().instances[1].id.clone();
    s.execute(Command::SetInstanceHidden {
        assembly_id: id.clone(),
        instance_id: inst_id,
        hidden: true,
    })
    .unwrap();
    assert_eq!(s.doc.flatten(false).len(), 2);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.flatten(false).len(), 3);
    // 目標不存在時失敗且不壓歷程
    assert!(
        s.execute(Command::SetInstanceHidden {
            assembly_id: id,
            instance_id: "i_nope".into(),
            hidden: true
        })
        .is_err()
    );
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty(), "失敗的指令不該多出一筆歷程");
}

#[test]
fn command_import_empty_assembly_fails_without_residue() {
    let mut s = Session::default();
    let empty = StepAssembly {
        proto_count: 0,
        instances: Vec::new(),
    };
    assert!(
        s.execute(Command::ImportAssembly {
            data: "x".into(),
            hash: "h".into(),
            name: "empty.step".into(),
            path: None,
            asm: empty
        })
        .is_err()
    );
    assert!(s.doc.nodes.is_empty());
    assert!(!s.history.can_undo());
    assert!(!s.dirty);
}

#[test]
fn command_part_library_flow_and_undo() {
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");

    // 納入零件庫：proto 0 的兩顆實例被連結
    let msg = s
        .execute(Command::AddPartToLibrary {
            assembly_id: asm_id.clone(),
            proto_id: 0,
            name: "螺絲".into(),
        })
        .unwrap();
    assert_eq!(msg, "已將「螺絲」納入零件庫（連結 2 個零件）");
    assert_eq!(s.doc.part_library.parts.len(), 1);
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    assert_eq!(s.doc.part_ref_count(&part_id), 2);
    // 重複納入被擋，且不壓歷程（下面 undo 次數會驗證）
    assert_eq!(
        s.execute(Command::AddPartToLibrary {
            assembly_id: asm_id.clone(),
            proto_id: 0,
            name: "螺絲".into()
        })
        .unwrap_err(),
        "這個零件已在零件庫中"
    );
    assert!(
        s.execute(Command::AddPartToLibrary {
            assembly_id: asm_id.clone(),
            proto_id: 9,
            name: "x".into()
        })
        .is_err()
    );
    assert!(
        s.execute(Command::AddPartToLibrary {
            assembly_id: "asm_nope".into(),
            proto_id: 0,
            name: "x".into()
        })
        .is_err()
    );

    // 加入 Instance：選取新節點，flatten 多一顆共用同一零件
    let msg = s
        .execute(Command::AddInstance {
            part_id: part_id.clone(),
            t: Transform::default(),
        })
        .unwrap();
    assert_eq!(msg, "已加入「螺絲」零件");
    let node_id = s.selection[0].clone();
    assert!(
        matches!(s.doc.get(&node_id), Some(SceneNode::Instance(i)) if i.part_id == part_id)
    );
    assert_eq!(s.doc.flatten(false).len(), 4);
    assert_eq!(s.doc.part_ref_count(&part_id), 3);
    assert!(
        s.execute(Command::AddInstance {
            part_id: "part_nope".into(),
            t: Transform::default()
        })
        .is_err()
    );

    // 改名／改色
    s.execute(Command::RenamePart {
        part_id: part_id.clone(),
        name: "螺絲 M6".into(),
    })
    .unwrap();
    assert_eq!(s.doc.part(&part_id).unwrap().name, "螺絲 M6");
    assert!(
        s.execute(Command::RenamePart {
            part_id: part_id.clone(),
            name: "  ".into()
        })
        .is_err()
    );
    s.execute(Command::SetPartColor {
        part_id: part_id.clone(),
        color: Some("#00ff00".into()),
    })
    .unwrap();
    assert_eq!(
        s.doc.part(&part_id).unwrap().color.as_deref(),
        Some("#00ff00")
    );
    // 未覆寫的連結實例與 Instance 節點跟著變
    let flat = s.doc.flatten(false);
    assert_eq!(
        &*flat.iter().find(|f| f.id == node_id).unwrap().color,
        "#00ff00"
    );
    assert!(
        s.execute(Command::SetPartColor {
            part_id: part_id.clone(),
            color: Some("不是色碼".into())
        })
        .is_err()
    );
    s.execute(Command::SetPartColor {
        part_id: part_id.clone(),
        color: None,
    })
    .unwrap();
    assert_eq!(s.doc.part(&part_id).unwrap().color, None);

    // 被引用時刪除被擋
    assert_eq!(
        s.execute(Command::DeletePart {
            part_id: part_id.clone()
        })
        .unwrap_err(),
        "仍有 3 個零件使用這個零件，無法刪除"
    );
    assert!(
        s.execute(Command::DeletePart {
            part_id: "part_nope".into()
        })
        .is_err()
    );

    // 刪掉 Instance 節點與組裝後引用歸零，可以刪零件
    s.execute(Command::Delete {
        ids: vec![node_id, asm_id],
    })
    .unwrap();
    assert_eq!(s.doc.part_ref_count(&part_id), 0);
    let msg = s
        .execute(Command::DeletePart {
            part_id: part_id.clone(),
        })
        .unwrap();
    assert_eq!(msg, "已刪除零件「螺絲 M6」");
    assert!(s.doc.part_library.is_empty());

    // Undo 還原：先還原零件，再還原被刪的節點
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.part_library.parts.len(), 1);
    assert!(s.doc.nodes.is_empty());
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 2);
    assert_eq!(s.doc.part_ref_count(&part_id), 3);
}

/// 一般實體匯出 STEP 再解析回來的形狀：單一原型、單一實例、單位矩陣。
fn single_step_asm() -> StepAssembly {
    let mut matrix = [0.0; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    StepAssembly {
        proto_count: 1,
        instances: vec![geom::StepAssemblyInstance {
            proto_id: 0,
            matrix,
            color: None,
            name: None,
            parent: None,
        }],
    }
}

#[test]
fn command_add_solid_to_library_converts_and_single_undo() {
    let mut s = Session::default();
    let t = Transform {
        p: [10.0, 0.0, 0.0],
        ..Default::default()
    };
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t,
    })
    .unwrap();
    let solid_id = s.selection[0].clone();
    s.execute(Command::SetColor {
        ids: vec![solid_id.clone()],
        color: "#123456".into(),
    })
    .unwrap();

    // 失敗不留殘留也不壓歷程：名稱空白、多個分離實體、非單位矩陣、找不到實體
    let cmd = |name: &str, asm: StepAssembly| Command::AddSolidToLibrary {
        solid_id: solid_id.clone(),
        name: name.into(),
        data: "ISO-10303-21;base".into(),
        hash: "hash-base".into(),
        source_name: "底座.step".into(),
        asm,
    };
    assert!(s.execute(cmd("  ", single_step_asm())).is_err());
    assert!(
        s.execute(cmd("底座", step_asm())).is_err(),
        "多個實例應擋下"
    );
    let mut shifted = single_step_asm();
    shifted.instances[0].matrix[12] = 5.0;
    assert!(s.execute(cmd("底座", shifted)).is_err(), "非單位矩陣應擋下");
    assert!(
        s.execute(Command::AddSolidToLibrary {
            solid_id: "s_nope".into(),
            name: "底座".into(),
            data: "ISO-10303-21;base".into(),
            hash: "hash-base".into(),
            source_name: "底座.step".into(),
            asm: single_step_asm(),
        })
        .is_err()
    );
    assert!(s.doc.part_library.is_empty());
    assert!(matches!(s.doc.get(&solid_id), Some(SceneNode::Solid(_))));

    let msg = s.execute(cmd("底座", single_step_asm())).unwrap();
    assert_eq!(msg, "已將「底座」納入零件庫（連結 1 個零件）");
    assert_eq!(
        s.selection,
        vec![solid_id.clone()],
        "選取保留在轉換後的節點"
    );
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    match s.doc.get(&solid_id) {
        Some(SceneNode::Instance(i)) => {
            assert_eq!(i.part_id, part_id);
            assert_eq!(i.t.p, [10.0, 0.0, 0.0]);
        }
        other => panic!("expected instance node, got {other:?}"),
    }
    assert_eq!(
        s.doc.part(&part_id).unwrap().color.as_deref(),
        Some("#123456")
    );

    // 加第二個 Instance 共用幾何，編輯條目全部一起變
    s.execute(Command::AddInstance {
        part_id: part_id.clone(),
        t: Transform {
            p: [50.0, 0.0, 0.0],
            ..Default::default()
        },
    })
    .unwrap();
    assert_eq!(s.doc.part_ref_count(&part_id), 2);
    s.execute(Command::SetPartColor {
        part_id: part_id.clone(),
        color: Some("#00ff00".into()),
    })
    .unwrap();
    assert!(s.doc.flatten(false).iter().all(|f| &*f.color == "#00ff00"));
    s.execute(Command::RenamePart {
        part_id: part_id.clone(),
        name: "底座 v2".into(),
    })
    .unwrap();
    assert_eq!(s.doc.part(&part_id).unwrap().name, "底座 v2");

    // 挖孔走既有 Instance 路徑：打在轉換後的 Instance 上
    s.execute(Command::AddHoleSpec {
        name: "孔 A".into(),
        diameter: 6.0,
        thread: None,
        pitch: None,
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    let spec_id = s.doc.hole_specs[0].id.clone();
    s.execute(Command::AddHole {
        target: HoleTarget::Instance {
            assembly_id: None,
            instance_id: solid_id.clone(),
        },
        position: [0.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id,
        depth_override: None,
    })
    .unwrap();
    let flat = s.doc.flatten(false);
    assert!(
        matches!(
            &*flat.iter().find(|f| f.id == solid_id).unwrap().geom,
            Geom::Bool { .. }
        ),
        "打孔後幾何應是布林切削"
    );
    assert!(
        matches!(
            &*flat.iter().find(|f| f.id != solid_id).unwrap().geom,
            Geom::Imported { .. }
        ),
        "另一顆 Instance 不受孔影響"
    );

    // 爆炸走既有 Instance 路徑
    s.execute(Command::SetExplode { percent: 100.0 }).unwrap();
    assert_ne!(
        s.doc.flatten_display(false)[0].world,
        s.doc.flatten(false)[0].world,
        "爆炸時顯示位置應與模型位置不同"
    );
    s.execute(Command::SetExplode { percent: 0.0 }).unwrap();

    // 整批單筆 Undo：依序退回爆炸歸零、爆炸、打孔、規格、改名、改色、
    // 加 Instance（爆炸開／關各占一筆歷程），再一筆就回到納入前的
    // 一般實體（失敗指令沒有多壓歷程）
    for _ in 0..8 {
        s.execute(Command::Undo).unwrap();
    }
    assert!(s.doc.part_library.is_empty());
    assert!(matches!(s.doc.get(&solid_id), Some(SceneNode::Solid(_))));
    // 再 Undo 是改色前，證明納入只占一筆
    s.execute(Command::Undo).unwrap();
    match s.doc.get(&solid_id) {
        Some(SceneNode::Solid(sol)) => assert_ne!(sol.color, "#123456"),
        other => panic!("expected solid node, got {other:?}"),
    }
}

#[test]
fn edge_tweak_offset_solid_edge_and_vertex_local_coords() {
    // 回歸：20mm 方塊擺在 (91, 89, 0)，頂點世界座標 (101, 99, 20)。
    // 舊 UI 把邊的點擊點（世界座標、通常不在頂點上）塞進 points，
    // 核心以實體局部座標比對頂點，永遠「找不到所選的端點」。
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform {
            p: [91.0, 89.0, 0.0],
            ..Default::default()
        },
    })
    .unwrap();
    let solid_id = s.selection[0].clone();
    let mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    // 找一條頂面邊（兩端 z=20，局部座標）
    let top_edge = mesh
        .mesh
        .edge_ranges
        .iter()
        .enumerate()
        .find_map(|(ei, er)| {
            let a = er.start as usize * 6;
            let b = (er.start + er.count - 1) as usize * 6 + 3;
            ((mesh.mesh.edges[a + 2] - 20.0).abs() < 1e-4
                && (mesh.mesh.edges[b + 2] - 20.0).abs() < 1e-4)
                .then_some(ei as u32)
        })
        .unwrap();

    // 舊行為重現：points 放世界座標點擊點 → 核心找不到端點
    let err = s
        .execute_checked(
            &mut k,
            Command::EdgeTweak {
                id: solid_id.clone(),
                edges: vec![top_edge],
                points: vec![[101.0, 99.0, 20.0]],
                delta: [0.0, 0.0, 5.0],
            },
        )
        .unwrap_err();
    assert!(err.contains("找不到所選的端點"), "{err}");

    // 邊選取（修復後）：只傳邊編號、points 留空 → 頂邊整條上移 5mm。
    // 只移動一條頂邊，增加的是三角柱 0.5×20×5×20=1000，體積 8000+1000=9000
    // （10000 是整個頂面上移 5mm 的結果）。
    s.execute_checked(
        &mut k,
        Command::EdgeTweak {
            id: solid_id.clone(),
            edges: vec![top_edge],
            points: Vec::new(),
            delta: [0.0, 0.0, 5.0],
        },
    )
    .unwrap();
    let vol = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
    assert!((vol - 9000.0).abs() < 1e-2, "vol={vol}");
    s.execute(Command::Undo).unwrap();

    // 端點選取（修復後）：points 是換算回局部座標的頂點 (10, 10, 20)
    s.execute_checked(
        &mut k,
        Command::EdgeTweak {
            id: solid_id.clone(),
            edges: Vec::new(),
            points: vec![[10.0, 10.0, 20.0]],
            delta: [0.0, 0.0, 5.0],
        },
    )
    .unwrap();
    let vol = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
    assert!(vol > 8000.0 && vol < 10000.0, "vol={vol}");
}

#[test]
fn edge_tweak_twisted_face_with_hole_lifts_corner_and_keeps_hole_open() {
    // 使用者實測：20mm 方塊頂面有圓孔，選角落端點 ΔZ 5 被擋
    // 「無法扭曲帶有孔洞的面」。放寬後：頂面扭曲重建、孔環維持
    // 原位（孔壁不變、仍貫通），體積增加但小於無孔時的上限。
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let b_id = s.selection[0].clone();
    let mut cyl = PrimKind::Cylinder.default_params();
    cyl.insert("r".into(), 3.0);
    cyl.insert("h".into(), 30.0);
    s.execute(Command::AddPrim {
        kind: PrimKind::Cylinder,
        params: cyl,
        t: Transform {
            p: [0.0, 0.0, -5.0],
            ..Default::default()
        },
    })
    .unwrap();
    let c_id = s.selection[0].clone();
    s.boolean_sync(&mut k, BoolOp::Cut, vec![b_id, c_id])
        .unwrap();
    let solid_id = s.selection[0].clone();
    let base = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh;
    let base_vol = 8000.0 - std::f64::consts::PI * 9.0 * 20.0;
    assert!((base.volume - base_vol).abs() < 1e-2, "{}", base.volume);
    assert_eq!(base.faces.len(), 7);

    // 角落端點出平面：頂面扭曲＋圓孔
    s.execute_checked(
        &mut k,
        Command::EdgeTweak {
            id: solid_id.clone(),
            edges: Vec::new(),
            points: vec![[10.0, 10.0, 20.0]],
            delta: [0.0, 0.0, 5.0],
        },
    )
    .unwrap();
    let mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh;
    assert!(mesh.volume > base_vol + 100.0, "vol={}", mesh.volume);
    // 孔仍貫通：體積小於同尺寸無孔方塊，且增加量小於無孔扭曲上限
    assert!(mesh.volume < 8000.0, "vol={}", mesh.volume);
    assert!(mesh.volume < base_vol + 700.0, "vol={}", mesh.volume);
    assert!(
        (mesh.bbox.max[2] - 25.0).abs() < 1e-3,
        "{:?}",
        mesh.bbox.max
    );
    // 頂面三角化後面數增加但有上限（孔環細取樣，不是無限細分）
    assert!(
        mesh.faces.len() > 7 && mesh.faces.len() < 200,
        "faces={}",
        mesh.faces.len()
    );
    s.execute(Command::Undo).unwrap();

    // 整條頂邊上移：孔環維持原位，頂面走扭曲帶孔重建（投影三角化），
    // 體積增加但小於傾斜平面解析值（三角柱 1000 減孔口抬升約 71）
    let base_mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap();
    let top_edge = base_mesh
        .mesh
        .edge_ranges
        .iter()
        .enumerate()
        .find_map(|(ei, er)| {
            let a = er.start as usize * 6;
            let b = (er.start + er.count - 1) as usize * 6 + 3;
            let e = &base_mesh.mesh.edges;
            ((e[a + 2] - 20.0).abs() < 1e-4
                && (e[b + 2] - 20.0).abs() < 1e-4
                && (e[a] - 10.0).abs() < 1e-4
                && (e[b] - 10.0).abs() < 1e-4)
                .then_some(ei as u32)
        })
        .unwrap();
    s.execute_checked(
        &mut k,
        Command::EdgeTweak {
            id: solid_id.clone(),
            edges: vec![top_edge],
            points: Vec::new(),
            delta: [0.0, 0.0, 5.0],
        },
    )
    .unwrap();
    let vol = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.volume;
    assert!(
        vol > base_vol + 50.0 && vol < base_vol + 1000.0,
        "vol={vol}"
    );
}

#[test]
fn edge_tweak_twisted_face_with_two_holes() {
    // 雙圓孔頂面扭曲也要能重建（投影三角化含多個孔環）
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let mut ids = vec![s.selection[0].clone()];
    for x in [-5.0, 5.0] {
        let mut cyl = PrimKind::Cylinder.default_params();
        cyl.insert("r".into(), 2.0);
        cyl.insert("h".into(), 30.0);
        s.execute(Command::AddPrim {
            kind: PrimKind::Cylinder,
            params: cyl,
            t: Transform {
                p: [x, 0.0, -5.0],
                ..Default::default()
            },
        })
        .unwrap();
        ids.push(s.selection[0].clone());
    }
    s.boolean_sync(&mut k, BoolOp::Cut, ids).unwrap();
    let solid_id = s.selection[0].clone();
    let base_vol = 8000.0 - 2.0 * std::f64::consts::PI * 4.0 * 20.0;
    s.execute_checked(
        &mut k,
        Command::EdgeTweak {
            id: solid_id,
            edges: Vec::new(),
            points: vec![[-10.0, -10.0, 20.0]],
            delta: [0.0, 0.0, 5.0],
        },
    )
    .unwrap();
    let mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh;
    assert!(
        mesh.volume > base_vol + 50.0 && mesh.volume < 8000.0,
        "vol={}",
        mesh.volume
    );
    assert!(
        mesh.faces.len() > 9 && mesh.faces.len() < 260,
        "faces={}",
        mesh.faces.len()
    );
}

#[test]
fn edge_tweak_instance_rejected_with_guidance_part_edit_scene_ok() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let solid_id = s.selection[0].clone();
    s.execute(Command::AddSolidToLibrary {
        solid_id: solid_id.clone(),
        name: "底座".into(),
        data: "ISO-10303-21;base".into(),
        hash: "hash-base".into(),
        source_name: "底座.step".into(),
        asm: single_step_asm(),
    })
    .unwrap();
    // Instance 不能直接微調：明確提示走零件庫編輯，不是「找不到所選的端點」
    let err = s
        .execute(Command::EdgeTweak {
            id: solid_id.clone(),
            edges: vec![0],
            points: Vec::new(),
            delta: [0.0, 0.0, 5.0],
        })
        .unwrap_err();
    assert!(err.contains("組裝實例／零件不能直接套用此特徵"), "{err}");
    assert!(!err.contains("找不到所選的端點"), "{err}");

    // 零件編輯場景內的實體（Geom::Imported）可以微調
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    s.execute(Command::BeginPartEdit { part_id }).unwrap();
    let edit_id = s.selection[0].clone();
    s.execute(Command::EdgeTweak {
        id: edit_id.clone(),
        edges: Vec::new(),
        points: vec![[10.0, 10.0, 20.0]],
        delta: [0.0, 0.0, 5.0],
    })
    .unwrap();
    match s.doc.get(&edit_id) {
        Some(SceneNode::Solid(sol)) => {
            assert!(
                matches!(&sol.geom, Geom::EdgeTweak { base, .. } if matches!(&**base, Geom::Imported { .. }))
            );
        }
        other => panic!("expected edit solid, got {other:?}"),
    }
}

#[test]
fn command_part_edit_save_cancel_and_undo() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let solid_id = s.selection[0].clone();
    s.execute(Command::AddSolidToLibrary {
        solid_id: solid_id.clone(),
        name: "底座".into(),
        data: "ISO-10303-21;base".into(),
        hash: "hash-base".into(),
        source_name: "底座.step".into(),
        asm: single_step_asm(),
    })
    .unwrap();
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    s.execute(Command::AddInstance {
        part_id: part_id.clone(),
        t: Transform {
            p: [50.0, 0.0, 0.0],
            ..Default::default()
        },
    })
    .unwrap();
    // 第一顆 Instance 打孔：編輯零件幾何後孔要保留（instance-local）
    s.execute(Command::AddHoleSpec {
        name: "孔 A".into(),
        diameter: 6.0,
        thread: None,
        pitch: None,
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    let spec_id = s.doc.hole_specs[0].id.clone();
    s.execute(Command::AddHole {
        target: HoleTarget::Instance {
            assembly_id: None,
            instance_id: solid_id.clone(),
        },
        position: [0.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id,
        depth_override: None,
    })
    .unwrap();
    s.selection = vec![solid_id.clone()];

    // 不在編輯中時存回／取消都失敗；零件不存在進不了編輯
    assert!(
        s.execute(Command::SavePartEdit {
            data: "x".into(),
            hash: "h".into(),
            asm: single_step_asm()
        })
        .is_err()
    );
    assert!(s.execute(Command::CancelPartEdit).is_err());
    assert!(
        s.execute(Command::BeginPartEdit {
            part_id: "part_nope".into()
        })
        .is_err()
    );
    assert!(s.part_editing().is_none());

    // 進入編輯：場景只剩一顆一般實體（零件幾何），原文件收起來
    let msg = s
        .execute(Command::BeginPartEdit {
            part_id: part_id.clone(),
        })
        .unwrap();
    assert!(msg.contains("正在編輯零件「底座」"), "{msg}");
    assert_eq!(s.part_editing(), Some((part_id.as_str(), "底座")));
    assert_eq!(s.doc.nodes.len(), 1);
    assert!(
        s.doc.part_library.parts.is_empty(),
        "編輯場景不帶零件條目（只種入共用孔定義）"
    );
    let edit_id = s.selection[0].clone();
    match s.doc.get(&edit_id) {
        Some(SceneNode::Solid(sol)) => {
            assert!(
                matches!(&sol.geom, Geom::Imported { part: Some(0), hash, .. } if hash == "hash-base")
            );
        }
        other => panic!("expected edit solid, got {other:?}"),
    }

    // 編輯期間零件庫／開新文件被擋下，一般建模照常；共用孔／
    // 螺紋孔可用（0.23.1，規格種入同 id），只有刪規格擋下
    assert!(
        s.execute(Command::DeletePart {
            part_id: part_id.clone()
        })
        .is_err()
    );
    assert!(
        s.execute(Command::AddInstance {
            part_id: part_id.clone(),
            t: Transform::default()
        })
        .is_err()
    );
    assert_eq!(s.doc.hole_specs.len(), 1, "原文件規格種入編輯場景");
    assert!(
        s.execute(Command::DeleteHoleSpec {
            spec_id: s.doc.hole_specs[0].id.clone()
        })
        .is_err()
    );
    assert!(s.execute(Command::NewDoc).is_err());
    assert!(
        s.execute(Command::BeginPartEdit {
            part_id: part_id.clone()
        })
        .is_err(),
        "不能重複進入編輯"
    );
    s.execute(Command::SmartScale {
        id: edit_id.clone(),
        factor: [2.0, 1.0, 1.0],
        offset: [0.0; 3],
    })
    .unwrap();
    s.execute(Command::AddPrim {
        kind: PrimKind::Cylinder,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    assert_eq!(s.doc.nodes.len(), 2);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 1, "編輯場景自己的 Undo 只退編輯操作");

    // 存回驗證失敗留在編輯場景：多個分離實體、非單位矩陣
    assert!(
        s.execute(Command::SavePartEdit {
            data: "ISO-10303-21;v2".into(),
            hash: "hash-v2".into(),
            asm: step_asm()
        })
        .is_err()
    );
    let mut shifted = single_step_asm();
    shifted.instances[0].matrix[12] = 5.0;
    assert!(
        s.execute(Command::SavePartEdit {
            data: "ISO-10303-21;v2".into(),
            hash: "hash-v2".into(),
            asm: shifted
        })
        .is_err()
    );
    assert!(s.part_editing().is_some(), "驗證失敗應留在編輯場景");

    // 存回成功：回到原文件，條目更新、全部 Instance 一起變、孔保留、選取還原
    let msg = s
        .execute(Command::SavePartEdit {
            data: "ISO-10303-21;v2".into(),
            hash: "hash-v2".into(),
            asm: single_step_asm(),
        })
        .unwrap();
    assert_eq!(msg, "已更新零件「底座」（2 個零件一起更新）");
    assert!(s.part_editing().is_none());
    assert_eq!(s.selection, vec![solid_id.clone()]);
    let entry = s.doc.part(&part_id).unwrap();
    assert_eq!(entry.source_step_hash, "hash-v2");
    assert_eq!(entry.proto_id, 0);
    assert_eq!(entry.source_name, "底座.step");
    assert_eq!(s.doc.part_ref_count(&part_id), 2);
    match s.doc.get(&solid_id) {
        Some(SceneNode::Instance(i)) => assert_eq!(i.holes.len(), 1, "孔保留"),
        other => panic!("expected instance node, got {other:?}"),
    }
    let flat = s.doc.flatten(false);
    assert_eq!(flat.len(), 2);
    // 沒打孔的那顆直接是新幾何；打孔的那顆是新幾何的布林切削
    assert!(
        flat.iter()
            .any(|f| matches!(&*f.geom, Geom::Imported { hash, .. } if hash == "hash-v2"))
    );
    assert!(flat.iter().any(|f| matches!(&*f.geom, Geom::Bool { .. })));

    // 存回是原文件的一筆 Undo：退回舊幾何、Redo 再套用
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.part(&part_id).unwrap().source_step_hash, "hash-base");
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.part(&part_id).unwrap().source_step_hash, "hash-v2");

    // roundtrip：存檔重開後新幾何與孔都在
    let json = s.doc.to_project_json().unwrap();
    let mut loaded = Doc::default();
    assert_eq!(loaded.load_data(Doc::parse_project_json(&json).unwrap()), 0);
    assert_eq!(loaded.part(&part_id).unwrap().source_step_hash, "hash-v2");
    assert_eq!(loaded.part_ref_count(&part_id), 2);

    // 取消編輯：改了也不存回，原文件原樣還原
    s.execute(Command::BeginPartEdit {
        part_id: part_id.clone(),
    })
    .unwrap();
    let edit_id = s.selection[0].clone();
    s.execute(Command::Delete { ids: vec![edit_id] }).unwrap();
    assert!(s.doc.nodes.is_empty());
    let msg = s.execute(Command::CancelPartEdit).unwrap();
    assert_eq!(msg, "已取消編輯零件「底座」，保留原零件");
    assert!(s.part_editing().is_none());
    assert_eq!(s.doc.part(&part_id).unwrap().source_step_hash, "hash-v2");
    assert_eq!(s.doc.part_ref_count(&part_id), 2);
    assert_eq!(s.selection, vec![solid_id]);
}

/// 零件編輯打孔測試的共同場景：底座變零件（模板有 1 螺孔＋
/// 1 共用孔），場景 2 顆零件，第一顆另有一顆 instance-local 螺孔。
/// 回傳 (session, part_id, 第一顆 id, 第二顆 id, spec_id, shared_id)。
fn part_edit_holes_scene() -> (Session, String, String, String, String, String) {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let solid_id = s.selection[0].clone();
    s.execute(Command::AddHoleSpec {
        name: "M6".into(),
        diameter: 5.0,
        thread: Some("M6 × 1.0".into()),
        pitch: Some(1.0),
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    let spec_id = s.doc.hole_specs[0].id.clone();
    s.execute(Command::AddHole {
        target: HoleTarget::Solid(solid_id.clone()),
        position: [-5.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: spec_id.clone(),
        depth_override: None,
    })
    .unwrap();
    s.execute(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: vec![SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 2.0,
        }],
    })
    .unwrap();
    let sketch_id = s.selection[0].clone();
    s.execute(Command::CaptureSharedHole {
        node_id: sketch_id,
        name: "圓孔".into(),
    })
    .unwrap();
    let shared_id = s.doc.part_library.shared_holes[0].id.clone();
    s.execute(Command::ApplySharedHole {
        target: SharedHoleTarget::Solid(solid_id.clone()),
        shared_id: shared_id.clone(),
        position: [5.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        x_dir: [1.0, 0.0, 0.0],
        depth: None,
    })
    .unwrap();
    s.execute(Command::AddSolidToLibrary {
        solid_id: solid_id.clone(),
        name: "底座".into(),
        data: "ISO-10303-21;base".into(),
        hash: "hash-base".into(),
        source_name: "底座.step".into(),
        asm: single_step_asm(),
    })
    .unwrap();
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    s.execute(Command::AddInstance {
        part_id: part_id.clone(),
        t: Transform {
            p: [50.0, 0.0, 0.0],
            ..Default::default()
        },
    })
    .unwrap();
    let inst2_id = s.selection[0].clone();
    // 第一顆自己的 instance-local 螺孔（不屬於零件定義）
    s.execute(Command::AddHole {
        target: HoleTarget::Instance {
            assembly_id: None,
            instance_id: solid_id.clone(),
        },
        position: [0.0, 5.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: spec_id.clone(),
        depth_override: None,
    })
    .unwrap();
    (s, part_id, solid_id, inst2_id, spec_id, shared_id)
}

fn instance_hole_counts(s: &Session, id: &str) -> (usize, usize) {
    match s.doc.get(id) {
        Some(SceneNode::Instance(i)) => (i.holes.len(), i.shared_holes.len()),
        other => panic!("expected instance node, got {other:?}"),
    }
}

#[test]
fn part_edit_drill_holes_syncs_all_instances_and_template() {
    let (mut s, part_id, inst1, inst2, spec_id, shared_id) = part_edit_holes_scene();
    assert_eq!(instance_hole_counts(&s, &inst1), (2, 1));
    assert_eq!(instance_hole_counts(&s, &inst2), (1, 1));

    // 進入編輯：規格／定義種入（同 id），模板孔在編輯實體上
    s.execute(Command::BeginPartEdit {
        part_id: part_id.clone(),
    })
    .unwrap();
    let edit_id = s.selection[0].clone();
    assert_eq!(s.doc.hole_specs.len(), 1);
    assert_eq!(s.doc.hole_specs[0].id, spec_id);
    assert_eq!(s.doc.part_library.shared_holes.len(), 1);
    assert_eq!(s.doc.part_library.shared_holes[0].id, shared_id);
    assert!(s.doc.part_library.parts.is_empty(), "零件條目本身不種入");
    match s.doc.get(&edit_id) {
        Some(SceneNode::Solid(sol)) => {
            assert_eq!(
                (sol.holes.len(), sol.shared_holes.len()),
                (1, 1),
                "模板孔種入"
            );
        }
        other => panic!("expected edit solid, got {other:?}"),
    }

    // 編輯場景打孔：既有規格螺孔、既有共用孔（盲孔）、新規格＋
    // 螺孔、新擷取共用孔＋挖洞，全部都要存回
    s.execute(Command::AddHole {
        target: HoleTarget::Solid(edit_id.clone()),
        position: [-5.0, 5.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: spec_id.clone(),
        depth_override: None,
    })
    .unwrap();
    s.execute(Command::ApplySharedHole {
        target: SharedHoleTarget::Solid(edit_id.clone()),
        shared_id: shared_id.clone(),
        position: [5.0, 5.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        x_dir: [1.0, 0.0, 0.0],
        depth: Some(8.0),
    })
    .unwrap();
    s.execute(Command::AddHoleSpec {
        name: "M4".into(),
        diameter: 3.3,
        thread: Some("M4 × 0.7".into()),
        pitch: Some(0.7),
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    let spec_b = s.doc.hole_specs[1].id.clone();
    s.execute(Command::AddHole {
        target: HoleTarget::Solid(edit_id.clone()),
        position: [0.0, -5.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: spec_b.clone(),
        depth_override: Some(HoleDepth::Blind(6.0)),
    })
    .unwrap();
    s.execute(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: vec![SketchEntity::Circle {
            id: "e_9".into(),
            c: [0.0, 0.0],
            r: 3.0,
        }],
    })
    .unwrap();
    let sketch_id = s.selection[0].clone();
    s.execute(Command::CaptureSharedHole {
        node_id: sketch_id,
        name: "大圓孔".into(),
    })
    .unwrap();
    let shared_b = s.doc.part_library.shared_holes[1].id.clone();
    s.execute(Command::ApplySharedHole {
        target: SharedHoleTarget::Solid(edit_id.clone()),
        shared_id: shared_b.clone(),
        position: [-5.0, -5.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        x_dir: [1.0, 0.0, 0.0],
        depth: None,
    })
    .unwrap();
    // 移動編輯實體：幾何烘進 STEP 時孔座標跟著換（z 10 → 15）
    s.execute(Command::Translate {
        ids: vec![edit_id],
        delta: [0.0, 0.0, 5.0],
    })
    .unwrap();

    s.execute(Command::SavePartEdit {
        data: "ISO-10303-21;v2".into(),
        hash: "hash-v2".into(),
        asm: single_step_asm(),
    })
    .unwrap();
    assert!(s.part_editing().is_none());
    // 模板更新、新規格／新定義合併回原文件（id 不變，連結不斷）。
    // 孔數：螺孔與共用孔各為種入的模板孔 1＋編輯場景新挖 2＝3；
    // 共用孔「定義」只有 2 個（原定義＋新擷取），已挖洞是 3 顆。
    let entry = s.doc.part(&part_id).unwrap();
    assert_eq!((entry.holes.len(), entry.shared_holes.len()), (3, 3));
    assert!(
        entry.holes.iter().all(|h| h.position[2] == 15.0),
        "模板孔座標跟著幾何烘入"
    );
    assert_eq!(s.doc.hole_specs.len(), 2);
    assert!(s.doc.hole_spec(&spec_b).is_some());
    assert_eq!(s.doc.part_library.shared_holes.len(), 2);
    assert!(s.doc.shared_hole(&shared_b).is_some());
    // 全部零件一起更新；第一顆的 instance-local 孔保留並跟著換座標
    assert_eq!(instance_hole_counts(&s, &inst1), (4, 3));
    assert_eq!(instance_hole_counts(&s, &inst2), (3, 3));
    match s.doc.get(&inst1) {
        Some(SceneNode::Instance(i)) => {
            assert!(
                i.holes.iter().all(|h| h.position[2] == 15.0),
                "instance-local 孔也跟著幾何"
            );
            assert!(i.holes.iter().any(|h| h.spec_id == spec_b));
        }
        other => panic!("expected instance node, got {other:?}"),
    }
    // 之後新增的零件繼承新模板
    s.execute(Command::AddInstance {
        part_id: part_id.clone(),
        t: Transform::default(),
    })
    .unwrap();
    let inst3 = s.selection[0].clone();
    assert_eq!(instance_hole_counts(&s, &inst3), (3, 3));

    // 存回是原文件的一筆 Undo（幾何＋孔＋規格一起退／進）
    s.execute(Command::Undo).unwrap(); // 退 AddInstance
    s.execute(Command::Undo).unwrap(); // 退 SavePartEdit
    assert_eq!(instance_hole_counts(&s, &inst1), (2, 1));
    assert_eq!(instance_hole_counts(&s, &inst2), (1, 1));
    assert_eq!(s.doc.hole_specs.len(), 1);
    assert_eq!(s.doc.part_library.shared_holes.len(), 1);
    s.execute(Command::Redo).unwrap();
    assert_eq!(instance_hole_counts(&s, &inst2), (3, 3));
    assert_eq!(s.doc.hole_specs.len(), 2);

    // roundtrip：存檔重開孔與連結都在（不新增欄位，舊檔格式相容）
    let json = s.doc.to_project_json().unwrap();
    let mut loaded = Doc::default();
    assert_eq!(loaded.load_data(Doc::parse_project_json(&json).unwrap()), 0);
    let entry = loaded.part(&part_id).unwrap();
    assert_eq!((entry.holes.len(), entry.shared_holes.len()), (3, 3));
    assert_eq!(loaded.hole_specs.len(), 2);
    assert_eq!(loaded.part_library.shared_holes.len(), 2);
}

#[test]
fn part_edit_holes_cancel_restores_and_delete_modify_sync() {
    let (mut s, part_id, inst1, inst2, spec_id, shared_id) = part_edit_holes_scene();
    // 第二規格先在原文件建好（改規格同步測試用）
    s.execute(Command::AddHoleSpec {
        name: "M4".into(),
        diameter: 3.3,
        thread: Some("M4 × 0.7".into()),
        pitch: Some(0.7),
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    let spec_b = s.doc.hole_specs[1].id.clone();

    // 取消還原：編輯場景刪孔、改規格、改名、新規格都不進原文件
    s.execute(Command::BeginPartEdit {
        part_id: part_id.clone(),
    })
    .unwrap();
    let edit_id = s.selection[0].clone();
    let (hole_id, use_id) = match s.doc.get(&edit_id) {
        Some(SceneNode::Solid(sol)) => {
            (sol.holes[0].id.clone(), sol.shared_holes[0].id.clone())
        }
        other => panic!("expected edit solid, got {other:?}"),
    };
    s.execute(Command::DeleteHole {
        target: HoleTarget::Solid(edit_id.clone()),
        hole_id,
    })
    .unwrap();
    s.execute(Command::DeleteSharedHoleUse {
        target: SharedHoleTarget::Solid(edit_id.clone()),
        hole_id: use_id,
    })
    .unwrap();
    s.execute(Command::UpdateHoleSpec {
        spec_id: spec_id.clone(),
        name: "M6".into(),
        diameter: 4.0,
        thread: Some("M6 × 1.0".into()),
        pitch: Some(1.0),
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    s.execute(Command::RenameSharedHole {
        shared_id: shared_id.clone(),
        name: "改名孔".into(),
    })
    .unwrap();
    s.execute(Command::CancelPartEdit).unwrap();
    assert_eq!(
        s.doc.hole_spec(&spec_id).unwrap().diameter,
        5.0,
        "取消不改原規格"
    );
    assert_eq!(
        s.doc.shared_hole(&shared_id).unwrap().name,
        "圓孔",
        "取消不改原定義"
    );
    let entry = s.doc.part(&part_id).unwrap();
    assert_eq!((entry.holes.len(), entry.shared_holes.len()), (1, 1));
    assert_eq!(instance_hole_counts(&s, &inst1), (2, 1));
    assert_eq!(instance_hole_counts(&s, &inst2), (1, 1));

    // 完成存回：模板螺孔改規格、共用孔已挖洞刪除，全部零件同步；
    // instance-local 孔保留
    s.execute(Command::BeginPartEdit {
        part_id: part_id.clone(),
    })
    .unwrap();
    let edit_id = s.selection[0].clone();
    let (hole_id, use_id) = match s.doc.get(&edit_id) {
        Some(SceneNode::Solid(sol)) => {
            (sol.holes[0].id.clone(), sol.shared_holes[0].id.clone())
        }
        other => panic!("expected edit solid, got {other:?}"),
    };
    s.execute(Command::SetHoleSpec {
        target: HoleTarget::Solid(edit_id.clone()),
        hole_id,
        spec_id: spec_b.clone(),
    })
    .unwrap();
    s.execute(Command::DeleteSharedHoleUse {
        target: SharedHoleTarget::Solid(edit_id),
        hole_id: use_id,
    })
    .unwrap();
    s.execute(Command::SavePartEdit {
        data: "ISO-10303-21;v2".into(),
        hash: "hash-v2".into(),
        asm: single_step_asm(),
    })
    .unwrap();
    let entry = s.doc.part(&part_id).unwrap();
    assert_eq!((entry.holes.len(), entry.shared_holes.len()), (1, 0));
    assert_eq!(entry.holes[0].spec_id, spec_b);
    assert_eq!(
        instance_hole_counts(&s, &inst1),
        (2, 0),
        "local 孔保留、模板共用孔移除"
    );
    assert_eq!(instance_hole_counts(&s, &inst2), (1, 0));
    match s.doc.get(&inst2) {
        Some(SceneNode::Instance(i)) => {
            assert_eq!(i.holes[0].spec_id, spec_b, "改規格同步到全部零件")
        }
        other => panic!("expected instance node, got {other:?}"),
    }
    match s.doc.get(&inst1) {
        Some(SceneNode::Instance(i)) => {
            assert!(
                i.holes.iter().any(|h| h.spec_id == spec_id),
                "local 孔規格不動"
            );
            assert!(i.holes.iter().any(|h| h.spec_id == spec_b));
        }
        other => panic!("expected instance node, got {other:?}"),
    }
}

#[test]
fn part_edit_nested_shared_hole_edit_and_delete_def_blocked() {
    let (mut s, part_id, _inst1, inst2, spec_id, shared_id) = part_edit_holes_scene();
    s.execute(Command::BeginPartEdit {
        part_id: part_id.clone(),
    })
    .unwrap();
    // 刪規格／刪定義擋下（原文件其他宿主可能還引用）
    let err = s
        .execute(Command::DeleteHoleSpec {
            spec_id: spec_id.clone(),
        })
        .unwrap_err();
    assert!(err.contains("不能刪除孔規格或共用孔定義"), "{err}");
    let err = s
        .execute(Command::DeleteSharedHole {
            shared_id: shared_id.clone(),
        })
        .unwrap_err();
    assert!(err.contains("不能刪除孔規格或共用孔定義"), "{err}");

    // 巢狀編輯共用孔草圖：期間不能完成／取消零件編輯
    s.execute(Command::BeginSharedHoleEdit {
        shared_id: shared_id.clone(),
    })
    .unwrap();
    assert!(s.shared_hole_editing().is_some());
    assert!(s.part_editing().is_some(), "零件編輯仍在外層");
    assert!(
        s.execute(Command::SavePartEdit {
            data: "x".into(),
            hash: "h".into(),
            asm: single_step_asm(),
        })
        .is_err()
    );
    assert!(s.execute(Command::CancelPartEdit).is_err());
    let sketch_id = s.selection[0].clone();
    s.execute(Command::SetSketchEntities {
        id: sketch_id,
        entities: vec![SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 4.0,
        }],
    })
    .unwrap();
    s.execute(Command::SaveSharedHoleEdit).unwrap();
    assert!(s.shared_hole_editing().is_none());
    assert!(s.part_editing().is_some(), "回到零件編輯場景");
    // 草圖存回的是編輯場景的定義複本（r4），原文件等完成編輯才合併
    match &s.doc.shared_hole(&shared_id).unwrap().entities[0] {
        SketchEntity::Circle { r, .. } => assert_eq!(*r, 4.0),
        other => panic!("expected circle, got {other:?}"),
    }
    s.execute(Command::SavePartEdit {
        data: "ISO-10303-21;v2".into(),
        hash: "hash-v2".into(),
        asm: single_step_asm(),
    })
    .unwrap();
    match &s.doc.shared_hole(&shared_id).unwrap().entities[0] {
        SketchEntity::Circle { r, .. } => assert_eq!(*r, 4.0, "定義合併回原文件"),
        other => panic!("expected circle, got {other:?}"),
    }
    assert_eq!(
        instance_hole_counts(&s, &inst2),
        (1, 1),
        "已挖洞保留、依新外型重挖"
    );
}

#[test]
fn command_reimport_part_updates_all_linked_instances() {
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");
    s.execute(Command::AddPartToLibrary {
        assembly_id: asm_id,
        proto_id: 0,
        name: "螺絲".into(),
    })
    .unwrap();
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    s.execute(Command::AddInstance {
        part_id: part_id.clone(),
        t: Transform::default(),
    })
    .unwrap();

    // 原型編號超出範圍／零件不存在都失敗且不壓歷程
    assert!(
        s.execute(Command::ReimportPart {
            part_id: part_id.clone(),
            data: "x".into(),
            hash: "h9".into(),
            name: "screw.step".into(),
            path: None,
            proto_id: 9,
            asm: step_asm(),
        })
        .is_err()
    );
    assert!(
        s.execute(Command::ReimportPart {
            part_id: "part_nope".into(),
            data: "x".into(),
            hash: "h9".into(),
            name: "screw.step".into(),
            path: None,
            proto_id: 0,
            asm: step_asm(),
        })
        .is_err()
    );
    assert_eq!(s.doc.part(&part_id).unwrap().source_step_hash, "h1");

    let msg = s
        .execute(Command::ReimportPart {
            part_id: part_id.clone(),
            data: "ISO-10303-21;screw-v2".into(),
            hash: "h9".into(),
            name: "screw-v2.step".into(),
            path: Some("/tmp/screw-v2.step".into()),
            proto_id: 0,
            asm: step_asm(),
        })
        .unwrap();
    assert_eq!(msg, "已重新匯入零件「螺絲」（全部連結的零件已更新）");
    let entry = s.doc.part(&part_id).unwrap();
    assert_eq!(entry.source_step_hash, "h9");
    assert_eq!(entry.source_name, "screw-v2.step");
    // 原型色取新檔 proto 0 第一個有色實例
    assert_eq!(entry.color.as_deref(), Some("#ff0000"));
    // 兩顆組裝實例＋一顆 Instance 節點的幾何 hash 一起變，未連結的維持 h1
    let hashes: Vec<String> = s
        .doc
        .flatten(false)
        .iter()
        .map(|f| match &*f.geom {
            Geom::Imported { hash, .. } => hash.clone(),
            other => panic!("expected imported geom, got {other:?}"),
        })
        .collect();
    assert_eq!(hashes.iter().filter(|h| *h == "h9").count(), 3);
    assert_eq!(hashes.iter().filter(|h| *h == "h1").count(), 1);

    // 單筆 Undo 回到重新匯入前
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.part(&part_id).unwrap().source_step_hash, "h1");
}

/// 圓柱曲面：底圓在 z=0、頂圓在 z=20，半徑 10，用 `from_entity` 產生的有理圓（u 沿斷面、v 沿高度）。
fn nurbs_cylinder() -> geom::nurbs::NurbsSurfaceData {
    let circle = geom::nurbs::NurbsCurveData::from_entity(&SketchEntity::Circle {
        id: "c".into(),
        c: [0.0, 0.0],
        r: 10.0,
    })
    .unwrap();
    let n = circle.points.len();
    let (mut points, mut weights) = (Vec::with_capacity(2 * n), Vec::with_capacity(2 * n));
    for (p, &w) in circle.points.iter().zip(&circle.weights) {
        points.push([p[0], p[1], 0.0]);
        points.push([p[0], p[1], 20.0]);
        weights.extend([w, w]);
    }
    geom::nurbs::NurbsSurfaceData {
        split: false,
        degree_u: circle.degree,
        degree_v: 1,
        knots_u: circle.knots.clone(),
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
        count_u: n as u32,
        count_v: 2,
        points,
        weights,
    }
}

/// 2×2 平面（u 方向不封閉，無法封口）。
fn nurbs_plane() -> geom::nurbs::NurbsSurfaceData {
    geom::nurbs::NurbsSurfaceData {
        split: false,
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
    }
}

fn geom_key_of(s: &Session, id: &str) -> String {
    match s.doc.find(id) {
        Some(SceneNode::Solid(sol)) => geom::geom_key(&sol.geom),
        _ => panic!("找不到實體 {id}"),
    }
}

#[test]
fn command_add_nurbs_is_one_undo_step() {
    let mut s = Session::default();
    s.execute(Command::AddNurbs {
        surface: nurbs_cylinder(),
        capped: true,
    })
    .unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
    assert_eq!(s.selection.len(), 1);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes.len(), 0);
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
}

#[test]
fn command_add_nurbs_rejects_bad_data() {
    let mut s = Session::default();
    let mut bad = nurbs_cylinder();
    bad.points.pop();
    bad.weights.pop();
    assert!(
        s.execute(Command::AddNurbs {
            surface: bad,
            capped: false
        })
        .is_err()
    );
    assert!(s.doc.nodes.is_empty());
    assert!(!s.history.can_undo());
}

#[test]
fn command_add_nurbs_rejects_uncappable() {
    let mut s = Session::default();
    let err = s
        .execute(Command::AddNurbs {
            surface: nurbs_plane(),
            capped: true,
        })
        .unwrap_err();
    assert!(err.contains("無法封口"), "{err}");
    assert!(s.doc.nodes.is_empty());
}

#[test]
fn command_set_nurbs_updates_and_undoes() {
    let mut s = Session::default();
    // 封口的圓柱：頂圈第 2 個控制點抬到 z=25，端圈不再平面，應拒絕且不留下歷程
    s.execute(Command::AddNurbs {
        surface: nurbs_cylinder(),
        capped: true,
    })
    .unwrap();
    let capped_id = s.selection[0].clone();
    let mut lifted = nurbs_cylinder();
    let p = lifted.point(2, 1);
    lifted.set_point(2, 1, [p[0], p[1], 25.0]);
    assert!(
        s.execute(Command::SetNurbs {
            id: capped_id.clone(),
            surface: lifted.clone()
        })
        .is_err()
    );

    // 開放的同一曲面可以改，改後幾何鍵改變；一次 Undo 還原
    s.execute(Command::AddNurbs {
        surface: nurbs_cylinder(),
        capped: false,
    })
    .unwrap();
    let id = s.selection[0].clone();
    let before = geom_key_of(&s, &id);
    s.execute(Command::SetNurbs {
        id: id.clone(),
        surface: lifted,
    })
    .unwrap();
    assert_ne!(geom_key_of(&s, &id), before);
    s.execute(Command::Undo).unwrap();
    assert_eq!(geom_key_of(&s, &id), before);
}

#[test]
fn command_set_nurbs_rejects_box() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let id = s.selection[0].clone();
    let err = s
        .execute(Command::SetNurbs {
            id,
            surface: nurbs_plane(),
        })
        .unwrap_err();
    assert!(err.contains("自由曲面"), "{err}");
}

#[test]
fn nurbs_solid_passes_execute_checked() {
    // 封口圓柱的哪些邊能圓角：每條邊各開一個新工作階段試，成功的邊列在下方
    let mut ok_edges = Vec::new();
    for edge in 0..3u32 {
        let mut s = Session::default();
        let mut k = OcctManifoldKernel::new();
        s.execute_checked(
            &mut k,
            Command::AddNurbs {
                surface: nurbs_cylinder(),
                capped: true,
            },
        )
        .unwrap();
        let id = s.selection[0].clone();
        if s.execute_checked(
            &mut k,
            Command::Fillet {
                id,
                edges: vec![edge],
                r: 1.0,
            },
        )
        .is_ok()
        {
            ok_edges.push(edge);
        }
    }
    // 實測（P4-07）：邊 0、2 可圓角，邊 1 失敗
    assert!(!ok_edges.is_empty(), "沒有任何邊可以圓角");
}

#[test]
fn sketch_constraints_add_remove_update_dimension_and_undo() {
    let mut s = Session::default();
    let sketch_id = s.doc.add_sketch(
        Transform::default(),
        None,
        Some("草圖 1"),
        vec![
            SketchEntity::Line {
                id: "e_1".into(),
                a: [0.0, 0.0],
                b: [10.0, 0.0],
            },
            SketchEntity::Circle {
                id: "e_2".into(),
                c: [20.0, 0.0],
                r: 3.0,
            },
        ],
    );
    // 加 Horizontal（線本來就水平），再加 Radius 驅動尺寸。
    s.execute(Command::AddConstraint {
        sketch_id: sketch_id.clone(),
        constraint: SketchConstraint::Horizontal {
            enabled: true,
            id: "c_1".into(),
            line: "e_1".into(),
        },
    })
    .unwrap();
    assert_eq!(s.doc.sketch_constraints(&sketch_id).unwrap().len(), 1);
    s.execute(Command::AddConstraint {
        sketch_id: sketch_id.clone(),
        constraint: SketchConstraint::Radius {
            enabled: true,
            id: "c_2".into(),
            circle: "e_2".into(),
            value: 4.0,
            reference: false,
        },
    })
    .unwrap();
    assert_eq!(s.doc.sketch_constraints(&sketch_id).unwrap().len(), 2);
    // 改尺寸 4 -> 5，圓跟著變；尺寸 <= 0 擋掉。
    s.execute(Command::UpdateDimension {
        sketch_id: sketch_id.clone(),
        constraint_id: "c_2".into(),
        value: 5.0,
    })
    .unwrap();
    assert!(matches!(
        s.doc.get(&sketch_id).unwrap(),
        SceneNode::Sketch(sk) if matches!(&sk.entities[1], SketchEntity::Circle { r, .. } if (*r - 5.0).abs() < 1e-6)
    ));
    assert!(
        s.execute(Command::UpdateDimension {
            sketch_id: sketch_id.clone(),
            constraint_id: "c_2".into(),
            value: 0.0
        })
        .is_err()
    );
    // 刪約束、undo 回來；再 undo 一次，尺寸回到 4。
    s.execute(Command::RemoveConstraint {
        sketch_id: sketch_id.clone(),
        constraint_id: "c_1".into(),
    })
    .unwrap();
    assert_eq!(s.doc.sketch_constraints(&sketch_id).unwrap().len(), 1);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.sketch_constraints(&sketch_id).unwrap().len(), 2);
    s.execute(Command::Undo).unwrap();
    assert!(matches!(
        s.doc.get(&sketch_id).unwrap(),
        SceneNode::Sketch(sk) if matches!(&sk.entities[1], SketchEntity::Circle { r, .. } if (*r - 4.0).abs() < 1e-6)
    ));
    // 衝突的約束加不進去：同一圓已有 Radius 4，又加 Radius 5，兩條永遠打架。
    assert!(
        s.execute(Command::AddConstraint {
            sketch_id: sketch_id.clone(),
            constraint: SketchConstraint::Radius {
                enabled: true,
                id: "c_3".into(),
                circle: "e_2".into(),
                value: 5.0,
                reference: false
            },
        })
        .is_err()
    );
    assert_eq!(s.doc.sketch_constraints(&sketch_id).unwrap().len(), 2);
}

/// 兩段共線的水平線（0→62→120），總寬 120 與左段 62 已決定右段。
fn two_segment_sketch(s: &mut Session) -> String {
    let id = s.doc.add_sketch(
        Transform::default(),
        None,
        Some("草圖 1"),
        vec![
            SketchEntity::Line {
                id: "e_1".into(),
                a: [0.0, 0.0],
                b: [62.0, 0.0],
            },
            SketchEntity::Line {
                id: "e_2".into(),
                a: [62.0, 0.0],
                b: [120.0, 0.0],
            },
        ],
    );
    let pr = |e: &str, p: EndPoint| PointRef {
        entity: e.into(),
        point: p,
    };
    let dist = |id: &str, a, b, v| SketchConstraint::Distance {
        enabled: true,
        id: id.into(),
        a,
        b,
        value: v,
        reference: false,
        axis: geom::DimAxis::Aligned,
    };
    for c in [
        SketchConstraint::Coincident {
            enabled: true,
            id: "c_1".into(),
            a: pr("e_1", EndPoint::End),
            b: pr("e_2", EndPoint::Start),
        },
        SketchConstraint::Horizontal {
            enabled: true,
            id: "c_2".into(),
            line: "e_1".into(),
        },
        SketchConstraint::Horizontal {
            enabled: true,
            id: "c_3".into(),
            line: "e_2".into(),
        },
        dist(
            "d_total",
            pr("e_1", EndPoint::Start),
            pr("e_2", EndPoint::End),
            120.0,
        ),
        dist(
            "d_left",
            pr("e_1", EndPoint::Start),
            pr("e_1", EndPoint::End),
            62.0,
        ),
    ] {
        s.execute(Command::AddConstraint {
            sketch_id: id.clone(),
            constraint: c,
        })
        .unwrap();
    }
    id
}

#[test]
fn reference_dimension_and_replace_with_undo() {
    let mut s = Session::default();
    let sketch_id = two_segment_sketch(&mut s);
    let right = |v: f64, reference: bool| SketchConstraint::Distance {
        enabled: true,
        id: "d_right".into(),
        a: PointRef {
            entity: "e_2".into(),
            point: EndPoint::Start,
        },
        b: PointRef {
            entity: "e_2".into(),
            point: EndPoint::End,
        },
        value: v,
        reference,
        axis: geom::DimAxis::Aligned,
    };
    // 驅動 85 會打架；當參考尺寸就加得進去，圖形不動。
    assert!(
        s.execute(Command::AddConstraint {
            sketch_id: sketch_id.clone(),
            constraint: right(85.0, false)
        })
        .is_err()
    );
    s.execute(Command::AddConstraint {
        sketch_id: sketch_id.clone(),
        constraint: right(58.0, true),
    })
    .unwrap();
    let cons = s.doc.sketch_constraints(&sketch_id).unwrap().to_vec();
    assert!(cons.last().unwrap().is_reference());
    // 參考尺寸不能直接改值，也不能改回驅動（已被總寬與左段決定）。
    assert!(
        s.execute(Command::UpdateDimension {
            sketch_id: sketch_id.clone(),
            constraint_id: "d_right".into(),
            value: 50.0
        })
        .is_err()
    );
    assert!(
        s.execute(Command::SetConstraintReference {
            sketch_id: sketch_id.clone(),
            constraint_id: "d_right".into(),
            reference: false
        })
        .is_err()
    );
    // 左段改成參考尺寸之後，右段就能改回驅動，值取量到的 58。
    s.execute(Command::SetConstraintReference {
        sketch_id: sketch_id.clone(),
        constraint_id: "d_left".into(),
        reference: true,
    })
    .unwrap();
    s.execute(Command::SetConstraintReference {
        sketch_id: sketch_id.clone(),
        constraint_id: "d_right".into(),
        reference: false,
    })
    .unwrap();
    let cons = s.doc.sketch_constraints(&sketch_id).unwrap().to_vec();
    let r = cons.iter().find(|c| c.id() == "d_right").unwrap();
    assert!(
        r.is_driving() && (r.dimension_value().unwrap() - 58.0).abs() < 1e-9,
        "{r:?}"
    );
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.sketch_constraints(&sketch_id).unwrap().len(), 5);

    // 「改用它」：停用左段 62，加右段 40 → 左段變 80，單筆 Undo 全部還原。
    let mut new = right(40.0, false);
    if let SketchConstraint::Distance { id, .. } = &mut new {
        *id = "d_new".into();
    }
    s.execute(Command::AddConstraintReplacing {
        sketch_id: sketch_id.clone(),
        constraint: new,
        disable: vec!["d_left".into()],
    })
    .unwrap();
    let sk = match s.doc.get(&sketch_id).unwrap() {
        SceneNode::Sketch(sk) => sk.clone(),
        _ => panic!("應是草圖"),
    };
    assert!(
        !sk.constraints
            .iter()
            .find(|c| c.id() == "d_left")
            .unwrap()
            .is_enabled()
    );
    assert!(
        matches!(&sk.entities[1], SketchEntity::Line { a, b, .. } if ((b[0] - a[0]) - 40.0).abs() < 1e-6)
    );
    s.execute(Command::Undo).unwrap();
    let cons = s.doc.sketch_constraints(&sketch_id).unwrap();
    assert_eq!(cons.len(), 5);
    assert!(cons.iter().all(|c| c.is_enabled()));
}

#[test]
fn sketch_edge_stretch_and_point_move_with_undo() {
    let mut s = Session::default();
    let sketch_id = s.doc.add_sketch(
        Transform::default(),
        None,
        Some("草圖 1"),
        vec![
            SketchEntity::Line {
                id: "e_1".into(),
                a: [0.0, 0.0],
                b: [10.0, 0.0],
            },
            SketchEntity::Line {
                id: "e_2".into(),
                a: [10.0, 0.0],
                b: [10.0, 5.0],
            },
        ],
    );
    s.execute(Command::AddConstraint {
        sketch_id: sketch_id.clone(),
        constraint: SketchConstraint::Coincident {
            enabled: true,
            id: "c_1".into(),
            a: PointRef {
                entity: "e_1".into(),
                point: EndPoint::End,
            },
            b: PointRef {
                entity: "e_2".into(),
                point: EndPoint::Start,
            },
        },
    })
    .unwrap();
    s.execute(Command::AddConstraint {
        sketch_id: sketch_id.clone(),
        constraint: SketchConstraint::Distance {
            enabled: true,
            id: "c_2".into(),
            a: PointRef {
                entity: "e_1".into(),
                point: EndPoint::Start,
            },
            b: PointRef {
                entity: "e_1".into(),
                point: EndPoint::End,
            },
            value: 10.0,
            reference: false,
            axis: geom::DimAxis::Aligned,
        },
    })
    .unwrap();
    // 輸入邊長 16：起點固定、終點與相鄰邊起點一起到 (16,0)，
    // Distance 約束值同步成 16。
    s.execute(Command::StretchSketchEdge {
        sketch_id: sketch_id.clone(),
        entity_id: "e_1".into(),
        length: 16.0,
        moving: EndPoint::End,
    })
    .unwrap();
    let sk = match s.doc.get(&sketch_id).unwrap() {
        SceneNode::Sketch(sk) => sk,
        _ => panic!("應是草圖"),
    };
    assert!(
        matches!(&sk.entities[0], SketchEntity::Line { a, b, .. } if *a == [0.0, 0.0] && (b[0] - 16.0).abs() < 1e-6 && b[1].abs() < 1e-6)
    );
    assert!(
        matches!(&sk.entities[1], SketchEntity::Line { a, .. } if (a[0] - 16.0).abs() < 1e-6)
    );
    assert!(
        matches!(&sk.constraints[1], SketchConstraint::Distance { value, .. } if *value == 16.0)
    );
    // 無效邊長擋下、不記歷程。
    assert!(
        s.execute(Command::StretchSketchEdge {
            sketch_id: sketch_id.clone(),
            entity_id: "e_1".into(),
            length: 0.0,
            moving: EndPoint::End,
        })
        .is_err()
    );
    // 拖端點到 (16,3)：重合夥伴跟著（Distance 約束會把起點拉到距離 16 處）。
    s.execute(Command::MoveSketchPoint {
        sketch_id: sketch_id.clone(),
        point: PointRef {
            entity: "e_1".into(),
            point: EndPoint::End,
        },
        to: [16.0, 3.0],
    })
    .unwrap();
    let sk = match s.doc.get(&sketch_id).unwrap() {
        SceneNode::Sketch(sk) => sk,
        _ => panic!("應是草圖"),
    };
    assert!(
        matches!(&sk.entities[0], SketchEntity::Line { b, .. } if (b[0] - 16.0).abs() < 1e-6 && (b[1] - 3.0).abs() < 1e-6)
    );
    assert!(
        matches!(&sk.entities[1], SketchEntity::Line { a, .. } if (a[0] - 16.0).abs() < 1e-6 && (a[1] - 3.0).abs() < 1e-6)
    );
    // Undo 兩次：先還原端點移動，再還原邊長拉伸（含約束值）。
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    let sk = match s.doc.get(&sketch_id).unwrap() {
        SceneNode::Sketch(sk) => sk,
        _ => panic!("應是草圖"),
    };
    assert!(
        matches!(&sk.entities[0], SketchEntity::Line { a, b, .. } if *a == [0.0, 0.0] && *b == [10.0, 0.0])
    );
    assert!(
        matches!(&sk.constraints[1], SketchConstraint::Distance { value, .. } if *value == 10.0)
    );
}

#[test]
fn sketch_constraint_disable_enable_and_undo() {
    let mut s = Session::default();
    let sketch_id = s.doc.add_sketch(
        Transform::default(),
        None,
        Some("草圖 1"),
        vec![SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 3.0,
        }],
    );
    s.execute(Command::AddConstraint {
        sketch_id: sketch_id.clone(),
        constraint: SketchConstraint::Radius {
            enabled: true,
            id: "c_1".into(),
            circle: "e_1".into(),
            value: 4.0,
            reference: false,
        },
    })
    .unwrap();
    // 停用：定義還在、圖元不動；同狀態再停用一次不記歷程。
    s.execute(Command::SetConstraintEnabled {
        sketch_id: sketch_id.clone(),
        constraint_id: "c_1".into(),
        enabled: false,
    })
    .unwrap();
    let cons = s.doc.sketch_constraints(&sketch_id).unwrap();
    assert_eq!(cons.len(), 1);
    assert!(!cons[0].is_enabled());
    s.execute(Command::SetConstraintEnabled {
        sketch_id: sketch_id.clone(),
        constraint_id: "c_1".into(),
        enabled: false,
    })
    .unwrap();
    // 找不到的約束 id 要報錯、不留殘留。
    assert!(
        s.execute(Command::SetConstraintEnabled {
            sketch_id: sketch_id.clone(),
            constraint_id: "c_nope".into(),
            enabled: true
        })
        .is_err()
    );
    // Undo 一次就回到啟用（同狀態那次沒記歷程）。
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.sketch_constraints(&sketch_id).unwrap()[0].is_enabled());
    s.execute(Command::Redo).unwrap();
    assert!(!s.doc.sketch_constraints(&sketch_id).unwrap()[0].is_enabled());
    // 重新啟用：求解把半徑拉回尺寸值 4。
    s.execute(Command::SetConstraintEnabled {
        sketch_id: sketch_id.clone(),
        constraint_id: "c_1".into(),
        enabled: true,
    })
    .unwrap();
    assert!(s.doc.sketch_constraints(&sketch_id).unwrap()[0].is_enabled());
    assert!(matches!(
        s.doc.get(&sketch_id).unwrap(),
        SceneNode::Sketch(sk) if matches!(&sk.entities[0], SketchEntity::Circle { r, .. } if (*r - 4.0).abs() < 1e-6)
    ));
}

fn add_hole_spec(s: &mut Session, name: &str, diameter: f64) -> String {
    s.execute(Command::AddHoleSpec {
        name: name.into(),
        diameter,
        thread: None,
        pitch: None,
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    s.doc.hole_specs.last().unwrap().id.clone()
}

#[test]
fn command_holes_flow_batch_and_undo() {
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");
    let ids: Vec<String> = s
        .doc
        .assembly(&asm_id)
        .unwrap()
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();
    let spec_a = add_hole_spec(&mut s, "孔 A：配 M6 螺絲", 6.0);
    let spec_b = add_hole_spec(&mut s, "孔 B：配 M8 螺絲", 8.0);

    // 在 proto 0 的兩顆實例打孔 A；proto 1 那顆不打、幾何不變
    for iid in [&ids[0], &ids[2]] {
        let msg = s
            .execute(Command::AddHole {
                target: HoleTarget::Instance {
                    assembly_id: Some(asm_id.clone()),
                    instance_id: iid.clone(),
                },
                position: [0.0, 0.0, 10.0],
                direction: [0.0, 0.0, 1.0],
                spec_id: spec_a.clone(),
                depth_override: None,
            })
            .unwrap();
        assert_eq!(
            msg,
            "已打孔（孔 A：配 M6 螺絲）；螺距未知，牙型未切削，僅切底孔（編輯規格補上螺距即可切真牙型）"
        );
    }
    let flat = s.doc.flatten(false);
    assert!(matches!(&*flat[0].geom, Geom::Bool { .. }));
    assert!(matches!(&*flat[1].geom, Geom::Imported { .. }));
    assert!(matches!(&*flat[2].geom, Geom::Bool { .. }));

    // 改規格內容：兩顆孔一起變；單筆 Undo 回原徑
    let msg = s
        .execute(Command::UpdateHoleSpec {
            spec_id: spec_a.clone(),
            name: "孔 A：配 M6 螺絲".into(),
            diameter: 6.5,
            thread: Some("M6 × 1.0".into()),
            pitch: Some(1.0),
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        })
        .unwrap();
    assert_eq!(
        msg,
        "已更新孔規格「孔 A：配 M6 螺絲」（2 顆孔一起更新）；底孔徑與公稱徑／螺距不合，牙型未切削，僅切底孔"
    );
    assert_eq!(s.doc.hole_spec(&spec_a).unwrap().diameter, 6.5);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.hole_spec(&spec_a).unwrap().diameter, 6.0);
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.hole_spec(&spec_a).unwrap().diameter, 6.5);

    // 單顆改規格只影響那一顆
    let hole0 = s.doc.holes_for(Some(&asm_id), &ids[0]).unwrap()[0]
        .id
        .clone();
    s.execute(Command::SetHoleSpec {
        target: HoleTarget::Instance {
            assembly_id: Some(asm_id.clone()),
            instance_id: ids[0].clone(),
        },
        hole_id: hole0.clone(),
        spec_id: spec_b.clone(),
    })
    .unwrap();
    assert_eq!(s.doc.hole_spec_ref_count(&spec_a), 1);
    assert_eq!(s.doc.hole_spec_ref_count(&spec_b), 1);

    // 被引用的規格刪不掉，訊息提示引用數
    assert_eq!(
        s.execute(Command::DeleteHoleSpec {
            spec_id: spec_b.clone()
        })
        .unwrap_err(),
        "仍有 1 顆孔使用這個規格，無法刪除；請先批次改指到其他規格"
    );

    // 全檔案批次 A→B：整批單筆 Undo
    let msg = s
        .execute(Command::ReplaceHoleSpec {
            from_spec_id: spec_a.clone(),
            to_spec_id: spec_b.clone(),
            scope: HoleSpecScope::All,
        })
        .unwrap();
    assert_eq!(
        msg,
        "已將 1 顆孔由「孔 A：配 M6 螺絲」改為「孔 B：配 M8 螺絲」"
    );
    assert_eq!(s.doc.hole_spec_ref_count(&spec_a), 0);
    assert_eq!(s.doc.hole_spec_ref_count(&spec_b), 2);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.hole_spec_ref_count(&spec_a), 1);
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.hole_spec_ref_count(&spec_a), 0);

    // 現在孔 A 沒被引用，可以刪；刪單顆孔也是單筆 Undo
    s.execute(Command::DeleteHoleSpec {
        spec_id: spec_a.clone(),
    })
    .unwrap();
    assert!(s.doc.hole_spec(&spec_a).is_none());
    s.execute(Command::DeleteHole {
        target: HoleTarget::Instance {
            assembly_id: Some(asm_id.clone()),
            instance_id: ids[0].clone(),
        },
        hole_id: hole0,
    })
    .unwrap();
    assert!(s.doc.holes_for(Some(&asm_id), &ids[0]).unwrap().is_empty());
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.holes_for(Some(&asm_id), &ids[0]).unwrap().len(), 1);
}

#[test]
fn command_named_thread_spec_preset_custom_and_drill() {
    // 命名螺孔流程：先設定規格命名存起來，之後照規格在 Instance 面上鑽
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");
    let inst_id = s.doc.assembly(&asm_id).unwrap().instances[0].id.clone();
    let preset = doc::thread_preset("M8").unwrap();
    s.execute(Command::AddHoleSpec {
        name: "M8 螺孔".into(),
        diameter: preset.tap_drill_diameter,
        thread: Some(preset.label()),
        pitch: Some(preset.pitch),
        depth: Some(12.0),
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    let spec_id = s.doc.hole_specs[0].id.clone();
    let spec = s.doc.hole_spec(&spec_id).unwrap();
    assert_eq!(spec.diameter, 6.8);
    assert_eq!(spec.pitch, Some(1.25));
    assert_eq!(spec.thread.as_deref(), Some("M8 × 1.25"));
    // 按命名孔鑽：深度用規格設定，連打兩顆
    for x in [0.0, 5.0] {
        s.execute(Command::AddHole {
            target: HoleTarget::Instance {
                assembly_id: Some(asm_id.clone()),
                instance_id: inst_id.clone(),
            },
            position: [x, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: spec_id.clone(),
            depth_override: None,
        })
        .unwrap();
    }
    assert_eq!(s.doc.holes_for(Some(&asm_id), &inst_id).unwrap().len(), 2);
    assert!(matches!(&*s.doc.flatten(false)[0].geom, Geom::Bool { .. }));
    // 客製規格：孔徑／螺距／名稱自填
    s.execute(Command::AddHoleSpec {
        name: "客製 M7 細牙".into(),
        diameter: 6.25,
        thread: Some("M7 × 0.75".into()),
        pitch: Some(0.75),
        depth: None,
        countersink: None,
        max_turns: None,
        profile: None,
        left_hand: false,
    })
    .unwrap();
    assert_eq!(s.doc.hole_specs[1].pitch, Some(0.75));
    // 螺距不合法：失敗且不留規格、不壓歷程
    let err = s
        .execute(Command::AddHoleSpec {
            name: "壞螺距".into(),
            diameter: 5.0,
            thread: None,
            pitch: Some(0.0),
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        })
        .unwrap_err();
    assert_eq!(err, "螺距必須大於 0");
    assert_eq!(s.doc.hole_specs.len(), 2);
}

#[test]
fn command_hole_failures_leave_no_history_or_residue() {
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");
    let inst_id = s.doc.assembly(&asm_id).unwrap().instances[0].id.clone();
    let spec_a = add_hole_spec(&mut s, "孔 A", 6.0);
    let spec_b = add_hole_spec(&mut s, "孔 B", 8.0);

    // 不正確的規格／目標／方向全部失敗
    assert!(
        s.execute(Command::AddHoleSpec {
            name: "壞規格".into(),
            diameter: 0.0,
            thread: None,
            pitch: None,
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        })
        .is_err()
    );
    assert!(
        s.execute(Command::AddHole {
            target: HoleTarget::Instance {
                assembly_id: Some(asm_id.clone()),
                instance_id: "i_nope".into()
            },
            position: [0.0; 3],
            direction: [0.0, 0.0, 1.0],
            spec_id: spec_a.clone(),
            depth_override: None,
        })
        .is_err()
    );
    assert!(
        s.execute(Command::AddHole {
            target: HoleTarget::Instance {
                assembly_id: Some(asm_id.clone()),
                instance_id: inst_id.clone()
            },
            position: [0.0; 3],
            direction: [0.0; 3],
            spec_id: spec_a.clone(),
            depth_override: None,
        })
        .is_err()
    );
    assert!(
        s.execute(Command::ReplaceHoleSpec {
            from_spec_id: spec_a.clone(),
            to_spec_id: spec_b.clone(),
            scope: HoleSpecScope::All,
        })
        .is_err()
    );
    assert_eq!(s.doc.hole_specs.len(), 2);
    assert!(s.doc.holes_for(Some(&asm_id), &inst_id).unwrap().is_empty());

    // Undo 次數只對應成功指令：刪規格 B、刪規格 A、匯入組裝
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.hole_specs.len(), 1);
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.hole_specs.is_empty());
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.nodes.is_empty(), "失敗的指令不該多出歷程");
}

#[test]
fn command_hole_on_instance_node_and_scoped_replace() {
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");
    s.execute(Command::AddPartToLibrary {
        assembly_id: asm_id.clone(),
        proto_id: 0,
        name: "螺絲".into(),
    })
    .unwrap();
    let part_id = s.doc.part_library.parts[0].part_id.clone();
    s.execute(Command::AddInstance {
        part_id,
        t: Transform::default(),
    })
    .unwrap();
    let node_id = s.selection[0].clone();
    let spec_a = add_hole_spec(&mut s, "孔 A", 6.0);
    let spec_b = add_hole_spec(&mut s, "孔 B", 8.0);
    // Instance 節點打兩顆 A，組裝實例打一顆 A
    for x in [0.0, 5.0] {
        s.execute(Command::AddHole {
            target: HoleTarget::Instance {
                assembly_id: None,
                instance_id: node_id.clone(),
            },
            position: [x, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: spec_a.clone(),
            depth_override: None,
        })
        .unwrap();
    }
    let inst_id = s.doc.assembly(&asm_id).unwrap().instances[0].id.clone();
    s.execute(Command::AddHole {
        target: HoleTarget::Instance {
            assembly_id: Some(asm_id.clone()),
            instance_id: inst_id.clone(),
        },
        position: [0.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        spec_id: spec_a.clone(),
        depth_override: None,
    })
    .unwrap();
    // 只批次改 Instance 節點內的孔，組裝實例那顆不動
    let msg = s
        .execute(Command::ReplaceHoleSpec {
            from_spec_id: spec_a.clone(),
            to_spec_id: spec_b.clone(),
            scope: HoleSpecScope::Instance {
                assembly_id: None,
                instance_id: node_id.clone(),
            },
        })
        .unwrap();
    assert!(msg.starts_with("已將 2 顆孔"), "{msg}");
    assert!(
        s.doc
            .holes_for(None, &node_id)
            .unwrap()
            .iter()
            .all(|h| h.spec_id == spec_b)
    );
    assert_eq!(
        s.doc.holes_for(Some(&asm_id), &inst_id).unwrap()[0].spec_id,
        spec_a
    );
    // 有孔的 Instance 節點 flatten 是布林切削，匯出走同一條 flatten
    let flat = s.doc.flatten(false);
    let node_flat = flat.iter().find(|f| f.id == node_id).unwrap();
    assert!(matches!(&*node_flat.geom, Geom::Bool { .. }));
}

#[test]
fn command_hole_on_solid_blind_through_and_scoped_replace() {
    // 一般實體直接打螺孔（不必先變零件）：深度逐顆選，貫穿／盲孔
    // 存成這顆孔的覆寫；選取宿主批次換規格、刪孔、Undo 都走指令
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let solid_id = s.selection[0].clone();
    let target = HoleTarget::Solid(solid_id.clone());
    let spec_a = add_hole_spec(&mut s, "孔 A", 6.0);
    let spec_b = add_hole_spec(&mut s, "孔 B", 4.0);
    for (x, depth_override) in [
        (-5.0, Some(HoleDepth::Through)),
        (5.0, Some(HoleDepth::Blind(4.0))),
    ] {
        let msg = s
            .execute(Command::AddHole {
                target: target.clone(),
                position: [x, 0.0, 10.0],
                direction: [0.0, 0.0, 1.0],
                spec_id: spec_a.clone(),
                depth_override,
            })
            .unwrap();
        assert_eq!(
            msg,
            "已打孔（孔 A）；螺距未知，牙型未切削，僅切底孔（編輯規格補上螺距即可切真牙型）"
        );
    }
    let holes = s.doc.holes_for_target(&target).unwrap();
    assert_eq!(holes.len(), 2);
    assert_eq!(holes[0].depth_override, Some(HoleDepth::Through));
    assert_eq!(holes[1].depth_override, Some(HoleDepth::Blind(4.0)));
    assert!(
        matches!(&*s.doc.flatten(false)[0].geom, Geom::Bool { .. }),
        "實體打孔後 flatten 是布林切削"
    );
    assert_eq!(s.doc.hole_spec_ref_count(&spec_a), 2);

    // 不正確的深度覆寫／宿主失敗且不留殘留、不壓歷程
    assert!(
        s.execute(Command::AddHole {
            target: target.clone(),
            position: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: spec_a.clone(),
            depth_override: Some(HoleDepth::Blind(-1.0)),
        })
        .is_err()
    );
    assert!(
        s.execute(Command::AddHole {
            target: HoleTarget::Solid("s_nope".into()),
            position: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: spec_a.clone(),
            depth_override: None,
        })
        .is_err()
    );
    assert_eq!(s.doc.holes_for_target(&target).unwrap().len(), 2);

    // 此宿主批次換規格（Target 範圍）：兩顆一起換，深度覆寫保留
    let msg = s
        .execute(Command::ReplaceHoleSpec {
            from_spec_id: spec_a.clone(),
            to_spec_id: spec_b.clone(),
            scope: HoleSpecScope::Target(target.clone()),
        })
        .unwrap();
    assert!(msg.starts_with("已將 2 顆孔"), "{msg}");
    let holes = s.doc.holes_for_target(&target).unwrap();
    assert!(holes.iter().all(|h| h.spec_id == spec_b));
    assert_eq!(holes[1].depth_override, Some(HoleDepth::Blind(4.0)));

    // 刪一顆，Undo 回來
    s.execute(Command::DeleteHole {
        target: target.clone(),
        hole_id: holes[0].id.clone(),
    })
    .unwrap();
    assert_eq!(s.doc.holes_for_target(&target).unwrap().len(), 1);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.holes_for_target(&target).unwrap().len(), 2);
}

#[test]
fn command_set_explode_objects_is_one_undo_step_and_blocks_align() {
    let mut s = Session::default();
    let mut ids = Vec::new();
    for x in [-10.0, 10.0] {
        s.execute(Command::AddPrim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
            t: geom::Transform {
                p: [x, 0.0, 0.0],
                ..Default::default()
            },
        })
        .unwrap();
        ids.push(s.selection[0].clone());
    }
    let msg = s
        .execute(Command::SetExplodeObjects {
            ids: ids.clone(),
            percent: 60.0,
        })
        .unwrap();
    assert_eq!(msg, "爆炸圖 60%");
    assert_eq!(s.doc.explode_ids, ids);
    assert_eq!(s.doc.explode_percent, 60.0);
    // 同樣內容再送一次不記歷程：Undo 一次回到沒有爆炸對象、0%
    s.execute(Command::SetExplodeObjects {
        ids: ids.clone(),
        percent: 60.0,
    })
    .unwrap();
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.explode_ids.is_empty());
    assert_eq!(s.doc.explode_percent, 0.0);
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.explode_ids.len(), 2);
    // 不存在的 id 被濾掉；非有限百分比拒絕
    assert!(
        s.execute(Command::SetExplodeObjects {
            ids: vec!["nope".into()],
            percent: 10.0
        })
        .is_ok()
    );
    assert!(s.doc.explode_ids.is_empty());
    assert!(
        s.execute(Command::SetExplodeObjects {
            ids: ids.clone(),
            percent: f64::NAN
        })
        .is_err()
    );
    // 爆炸中的物件不能面貼附，需先歸位
    s.execute(Command::SetExplodeObjects {
        ids: ids.clone(),
        percent: 50.0,
    })
    .unwrap();
    let r = s.execute(Command::SnapFace {
        id: ids[0].clone(),
        from_point: [0.0, 0.0, 0.0],
        from_normal: [0.0, 0.0, 1.0],
        to_point: [5.0, 0.0, 0.0],
        to_normal: [0.0, 0.0, 1.0],
    });
    assert!(r.is_err(), "爆炸狀態下不能面貼附");
}

#[test]
fn anim_clip_commands_undo_and_instance_pose() {
    use geom::anim::{ActionKind, AnimAction, AnimClip, AnimTarget, RefFrame, StartRule};
    let mut s = Session::default();
    let asm = import_assembly(&mut s, "h1");
    let inst = s.doc.assembly(&asm).unwrap().instances[0].id.clone();
    let rest = s.doc.world_of(&inst).unwrap();
    let clip = AnimClip {
        id: "clip_t".into(),
        name: "拉出".into(),
        actions: vec![AnimAction {
            id: "act_t".into(),
            name: String::new(),
            targets: vec![AnimTarget::instance(&asm, &inst)],
            frame: RefFrame::World,
            kind: ActionKind::Move {
                delta: [0.0, 0.0, 40.0],
            },
            duration: 2.0,
            start: StartRule::AfterPrevious,
            delay: 0.0,
            easing: Default::default(),
            disabled: false,
            reversed: false,
            stop: None,
        }],
        start_poses: vec![],
        play: Default::default(),
    };
    let mut bad = clip.clone();
    bad.actions[0].duration = 0.0;
    assert!(s.execute(Command::UpsertAnimClip { clip: bad }).is_err());
    assert!(
        s.execute(Command::UpsertAnimClip { clip: clip.clone() })
            .unwrap()
            .contains("已新增")
    );
    // 只移動單一實例，組裝其他實例與模型位置不變
    let (scene, poses, _) = s.doc.anim_pose("clip_t", 1.0).unwrap();
    let flat = s.doc.flatten_posed(true, &scene, &poses);
    let f = flat.iter().find(|f| f.id == inst).unwrap();
    let d =
        f.world.transform_point3(glam::DVec3::ZERO) - rest.transform_point3(glam::DVec3::ZERO);
    assert!((d - glam::DVec3::new(0.0, 0.0, 20.0)).length() < 1e-9);
    assert_eq!(s.doc.world_of(&inst).unwrap(), rest);
    s.execute(Command::ApplyAnimPose {
        clip_id: "clip_t".into(),
        t: 2.0,
    })
    .unwrap();
    let moved = s
        .doc
        .world_of(&inst)
        .unwrap()
        .transform_point3(glam::DVec3::ZERO);
    assert!(
        (moved - rest.transform_point3(glam::DVec3::ZERO) - glam::DVec3::new(0.0, 0.0, 40.0))
            .length()
            < 1e-9
    );
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.world_of(&inst).unwrap(), rest);
    s.execute(Command::DeleteAnimClip {
        id: "clip_t".into(),
    })
    .unwrap();
    assert!(s.doc.anim_clips.is_empty());
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.anim_clips.len(), 1);
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.anim_clips.is_empty());
}

#[test]
fn command_set_explode_undo_redo_and_override() {
    let mut s = Session::default();
    let id = import_assembly(&mut s, "h1");
    let inst_id = s.doc.assembly(&id).unwrap().instances[0].id.clone();

    let msg = s.execute(Command::SetExplode { percent: 50.0 }).unwrap();
    assert_eq!(msg, "爆炸圖 50%");
    assert_eq!(s.doc.explode_percent, 50.0);
    // 同值不記歷程：Undo 一次直接回到 0%
    s.execute(Command::SetExplode { percent: 50.0 }).unwrap();
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.explode_percent, 0.0);
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.explode_percent, 50.0);
    // 超過 100% 放大範圍（上限 300%）；夾範圍與非有限值
    s.execute(Command::SetExplode { percent: 120.0 }).unwrap();
    assert_eq!(s.doc.explode_percent, 120.0);
    s.execute(Command::SetExplode { percent: 400.0 }).unwrap();
    assert_eq!(s.doc.explode_percent, 300.0);
    assert!(
        s.execute(Command::SetExplode {
            percent: f64::INFINITY
        })
        .is_err()
    );

    // 覆寫單顆距離，Undo 回預設
    s.execute(Command::SetExplodeOverride {
        assembly_id: Some(id.clone()),
        instance_id: inst_id.clone(),
        dir: None,
        dist: Some(5.0),
    })
    .unwrap();
    assert_eq!(
        s.doc.assembly(&id).unwrap().instances[0].explode_dist,
        Some(5.0)
    );
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.assembly(&id).unwrap().instances[0].explode_dist, None);
    // 不正確的值／不存在的實例擋下
    assert!(
        s.execute(Command::SetExplodeOverride {
            assembly_id: Some(id.clone()),
            instance_id: inst_id.clone(),
            dir: Some([0.0; 3]),
            dist: None,
        })
        .is_err()
    );
    assert!(
        s.execute(Command::SetExplodeOverride {
            assembly_id: None,
            instance_id: inst_id,
            dir: None,
            dist: Some(1.0),
        })
        .is_err()
    );

    // 歸位
    let msg = s.execute(Command::SetExplode { percent: 0.0 }).unwrap();
    assert_eq!(msg, "已歸位（爆炸 0%）");
    assert_eq!(s.doc.explode_percent, 0.0);
}

#[test]
fn exploded_assembly_blocks_align_and_snap_until_reset() {
    use geom::align::AlignMode;
    let mut s = Session::default();
    let asm_id = import_assembly(&mut s, "h1");
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let box_id = s.selection[0].clone();
    let boxed = BBox {
        min: [-10.0; 3],
        max: [10.0; 3],
    };
    let handle = AlignHandle {
        axis: 2,
        mode: AlignMode::Min,
    };
    let align_items = vec![
        (asm_id.clone(), boxed),
        (
            box_id.clone(),
            BBox {
                min: [-10.0, -10.0, 5.0],
                max: [10.0, 10.0, 25.0],
            },
        ),
    ];

    s.execute(Command::SetExplode { percent: 50.0 }).unwrap();
    // 爆炸中對齊組裝、面貼附組裝都被擋下並提示先歸位
    let err = s
        .execute(Command::Align {
            items: align_items.clone(),
            handle,
        })
        .unwrap_err();
    assert!(err.contains("請先歸位"), "{err}");
    let err = s
        .execute(Command::SnapFace {
            id: asm_id.clone(),
            from_point: [0.0; 3],
            from_normal: [0.0, 0.0, -1.0],
            to_point: [0.0, 0.0, 20.0],
            to_normal: [0.0, 0.0, 1.0],
        })
        .unwrap_err();
    assert!(err.contains("請先歸位"), "{err}");
    // 一般實體面貼附不受爆炸影響
    s.execute(Command::SnapFace {
        id: box_id.clone(),
        from_point: [0.0, 0.0, -10.0],
        from_normal: [0.0, 0.0, -1.0],
        to_point: [0.0, 0.0, 20.0],
        to_normal: [0.0, 0.0, 1.0],
    })
    .unwrap();

    // 歸位後對齊恢復正常
    s.execute(Command::SetExplode { percent: 0.0 }).unwrap();
    s.execute(Command::Align {
        items: align_items,
        handle,
    })
    .unwrap();
}

#[test]
fn preview_solids_for_returns_host_world_for_boolean() {
    use geom::sketch::{new_entity_id, rect_entities};
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform {
            p: [76.0, 28.0, 0.0],
            ..Default::default()
        },
    })
    .unwrap();
    let host_id = s.selection[0].clone();
    let mut seq = 0u64;
    let rect = rect_entities([-2.0, -2.0], [2.0, 2.0], &mut || new_entity_id(&mut seq));
    let q = std::f64::consts::FRAC_1_SQRT_2;
    s.execute(Command::AddSketch {
        t: Transform {
            p: [75.6, 38.0, 13.0],
            q: [0.0, q, q, 0.0],
            s: [1.0, 1.0, 1.0],
        },
        host_id: Some(host_id),
        name: None,
        entities: rect,
    })
    .unwrap();
    let sketch_id = s.selection[0].clone();
    let cmd = |dist: f64, mode: FeatureBoolMode| Command::ExtrudeSketch {
        sketch_id: sketch_id.clone(),
        point: [0.0, 0.0],
        dist,
        draft: 0.0,
        mode,
        through: Vec::new(),
    };
    // 有 host 的聯集預覽：幾何在 host 座標系，world 必須是 host 的平移
    let solids = s
        .preview_solids_for(&cmd(20.0, FeatureBoolMode::Auto))
        .unwrap();
    assert_eq!(solids.len(), 1);
    let p = solids[0].1.transform_point3(DVec3::ZERO);
    assert!((p - DVec3::new(76.0, 28.0, 0.0)).length() < 1e-9, "{p:?}");
    // 負距離差集同理
    let solids = s
        .preview_solids_for(&cmd(-20.0, FeatureBoolMode::Auto))
        .unwrap();
    let p = solids[0].1.transform_point3(DVec3::ZERO);
    assert!((p - DVec3::new(76.0, 28.0, 0.0)).length() < 1e-9, "{p:?}");
    // 新建實體：world 是草圖矩陣
    let solids = s
        .preview_solids_for(&cmd(20.0, FeatureBoolMode::New))
        .unwrap();
    let p = solids[0].1.transform_point3(DVec3::ZERO);
    assert!((p - DVec3::new(75.6, 38.0, 13.0)).length() < 1e-9, "{p:?}");
}

#[test]
fn command_sketch_smart_scale_undo_and_roundtrip() {
    use geom::sketch::{new_entity_id, rect_entities};
    let mut s = Session::default();
    let mut seq = 0u64;
    let rect = rect_entities([0.0, 0.0], [20.0, 10.0], &mut || new_entity_id(&mut seq));
    // 草圖平面在 z=5、繞 X 轉 90°：縮放只改圖元，平面不動
    let q = [
        std::f64::consts::FRAC_1_SQRT_2,
        0.0,
        0.0,
        std::f64::consts::FRAC_1_SQRT_2,
    ];
    let t = Transform {
        p: [1.0, 2.0, 5.0],
        q,
        s: [1.0; 3],
    };
    s.execute(Command::AddSketch {
        t: t.clone(),
        host_id: None,
        name: None,
        entities: rect,
    })
    .unwrap();
    let id = s.selection[0].clone();
    s.execute(Command::SketchSmartScale {
        id: id.clone(),
        factor: [2.0, 0.5],
        offset: [-20.0, 2.5],
    })
    .unwrap();
    let Some(doc::SceneNode::Sketch(sk)) = s.doc.get(&id) else {
        panic!("expected sketch")
    };
    assert_eq!(sk.t, t, "草圖平面位置／方向不可被縮放改動");
    let bbox = geom::sketch::entities_bbox(&sk.entities).unwrap();
    assert_eq!(
        bbox,
        [-20.0, 2.5, 20.0, 7.5],
        "寬 20→40（中心固定）、高 10→5"
    );
    // 存檔往返：沒有新欄位，版本不升（純草圖仍寫 version 2）
    let json = s.doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":2"), "{json}");
    let mut back = doc::Doc::default();
    back.load_data(doc::Doc::parse_project_json(&json).unwrap());
    let Some(doc::SceneNode::Sketch(sk2)) = back.get(&id) else {
        panic!("expected sketch")
    };
    assert_eq!(geom::sketch::entities_bbox(&sk2.entities).unwrap(), bbox);
    // Undo 回到原尺寸；錯誤輸入不進歷程
    s.execute(Command::Undo).unwrap();
    let Some(doc::SceneNode::Sketch(sk)) = s.doc.get(&id) else {
        panic!("expected sketch")
    };
    assert_eq!(
        geom::sketch::entities_bbox(&sk.entities).unwrap(),
        [0.0, 0.0, 20.0, 10.0]
    );
    assert!(
        s.execute(Command::SketchSmartScale {
            id: id.clone(),
            factor: [1.0, 1.0],
            offset: [0.0, 0.0]
        })
        .is_err()
    );
    assert!(
        s.execute(Command::SketchSmartScale {
            id: "none".into(),
            factor: [2.0, 2.0],
            offset: [0.0, 0.0]
        })
        .is_err()
    );
}

#[test]
fn preview_extrude_cut_geometry_is_cut_not_tool() {
    // 差集預覽幾何必須是切削後結果（體積變小、面數增加），
    // 不是未切削的刀具或原方塊（v0.21.1 預覽被原實體遮住的迴歸）。
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    let mut seq = 0u64;
    let rect = geom::sketch::rect_entities([-10.0, -10.0], [10.0, 10.0], &mut || {
        geom::sketch::new_entity_id(&mut seq)
    });
    s.execute(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: rect,
    })
    .unwrap();
    let base_sketch = s.selection[0].clone();
    s.execute_checked(
        &mut k,
        Command::ExtrudeSketch {
            sketch_id: base_sketch,
            point: [0.0, 0.0],
            dist: 20.0,
            draft: 0.0,
            mode: FeatureBoolMode::Auto,
            through: Vec::new(),
        },
    )
    .unwrap();
    let host_id = s.selection[0].clone();
    s.execute(Command::AddSketch {
        t: Transform {
            p: [0.0, 0.0, 20.0],
            ..Default::default()
        },
        host_id: Some(host_id),
        name: None,
        entities: vec![SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 2.0,
        }],
    })
    .unwrap();
    let sketch_id = s.selection[0].clone();
    // 面數：貫穿孔 7（4 側＋上下環面＋圓柱壁）；盲孔 8（再加孔底圓盤）；
    // 聯集凸柱 8（4 側＋底面＋頂環面＋圓柱壁＋柱頂圓盤）。
    for (dist, mode, want_faces, want_volume) in [
        (
            -54.0,
            FeatureBoolMode::Auto,
            7usize,
            8000.0 - 80.0 * std::f64::consts::PI,
        ),
        (
            -5.0,
            FeatureBoolMode::Cut,
            8usize,
            8000.0 - 20.0 * std::f64::consts::PI,
        ),
        (
            5.0,
            FeatureBoolMode::Auto,
            8usize,
            8000.0 + 20.0 * std::f64::consts::PI,
        ),
    ] {
        let solids = s
            .preview_solids_for(&Command::ExtrudeSketch {
                sketch_id: sketch_id.clone(),
                point: [0.0, 0.0],
                dist,
                draft: 0.0,
                mode,
                through: Vec::new(),
            })
            .unwrap();
        assert_eq!(solids.len(), 1);
        let mesh = k.mesh(&solids[0].0).unwrap().mesh;
        assert_eq!(mesh.faces.len(), want_faces, "dist={dist} mode={mode:?}");
        assert!(
            (mesh.volume - want_volume).abs() < 0.05,
            "dist={dist} mode={mode:?} 預覽體積應為切削／聯集後結果 {want_volume}：{}",
            mesh.volume
        );
    }
    // 預覽不改文件：原方塊還在、沒有新實體
    assert_eq!(s.doc.flatten(false).len(), 1);
}

#[test]
fn sketch_extrude_embed_opens_hole_entrance() {
    use geom::sketch::{new_entity_id, rect_entities};
    // 20mm 方塊（z 0..20）頂面貼一張圓 r2 草圖，草圖 z 因 f32 誤差落在
    // 面內側 15nm；沒有 embed 時 cutter 入口被薄皮蓋住（面數 8）
    let run = |dist: f64| {
        let mut s = Session::default();
        let mut k = OcctManifoldKernel::new();
        let mut seq = 0u64;
        let rect = rect_entities([-10.0, -10.0], [10.0, 10.0], &mut || {
            new_entity_id(&mut seq)
        });
        s.execute(Command::AddSketch {
            t: Transform::default(),
            host_id: None,
            name: None,
            entities: rect,
        })
        .unwrap();
        let base_sketch = s.selection[0].clone();
        s.execute_checked(
            &mut k,
            Command::ExtrudeSketch {
                sketch_id: base_sketch,
                point: [0.0, 0.0],
                dist: 20.0,
                draft: 0.0,
                mode: FeatureBoolMode::Auto,
                through: Vec::new(),
            },
        )
        .unwrap();
        let host_id = s.selection[0].clone();
        s.execute(Command::AddSketch {
            t: Transform {
                p: [0.0, 0.0, 19.999985],
                ..Default::default()
            },
            host_id: Some(host_id),
            name: None,
            entities: vec![SketchEntity::Circle {
                id: "e_1".into(),
                c: [0.0, 0.0],
                r: 2.0,
            }],
        })
        .unwrap();
        let sketch_id = s.selection[0].clone();
        s.execute_checked(
            &mut k,
            Command::ExtrudeSketch {
                sketch_id,
                point: [0.0, 0.0],
                dist,
                draft: 0.0,
                mode: FeatureBoolMode::Auto,
                through: Vec::new(),
            },
        )
        .unwrap();
        let flat = s.doc.flatten(false);
        assert_eq!(flat.len(), 1);
        let mesh = k.mesh(&flat[0].geom).unwrap().mesh;
        (s, mesh)
    };

    // 貫穿孔：入口打開，面數 7（4 側面＋上下環面＋圓柱面）
    let (_, mesh) = run(-57.0);
    assert_eq!(mesh.faces.len(), 7, "入口不應被薄皮蓋住");
    assert!((mesh.volume - 7748.6726).abs() < 0.05, "{}", mesh.volume);

    // 盲孔：深度不變（孔底仍在 z≈15），存下的 operand 遠端不變
    let (s, mesh) = run(-5.0);
    assert!(
        (mesh.volume - (8000.0 - 20.0 * std::f64::consts::PI)).abs() < 0.05,
        "{}",
        mesh.volume
    );
    let geom = s.doc.flatten(false)[0].geom.clone().into_owned();
    let Geom::Bool { groups, .. } = geom else {
        panic!("expected boolean result")
    };
    let cutter = &groups[1][0];
    let eff_dist = match &cutter.geom {
        Geom::Extrude { dist, .. } => *dist,
        _ => panic!("expected extrude cutter"),
    };
    assert!((eff_dist - (-5.25)).abs() < 1e-9, "{eff_dist}");
    assert!(
        (cutter.m[14] + eff_dist - 14.999985).abs() < 1e-6,
        "孔底 z={}",
        cutter.m[14] + eff_dist
    );

    // 聯集凸柱：體積與頂面高度正確
    let (_, mesh) = run(5.0);
    assert!(
        (mesh.volume - (8000.0 + 20.0 * std::f64::consts::PI)).abs() < 0.05,
        "{}",
        mesh.volume
    );
    assert!(
        (mesh.bbox.max[2] - 25.0).abs() < 1e-3,
        "{:?}",
        mesh.bbox.max
    );
}

#[test]
fn shared_hole_same_face_multiple_uses_and_relink() {
    // 同一個面連打多個共用孔（v0.21.1）：擷取原孔後在同一頂面
    // 再挖兩個，孔數／體積正確；改定義半徑全部一起重挖。
    let mut s = Session::default();
    let mut k = OcctManifoldKernel::new();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: PrimKind::Box.default_params(),
        t: Transform::default(),
    })
    .unwrap();
    let host_id = s.selection[0].clone();
    s.execute(Command::AddSketch {
        t: Transform {
            p: [-5.0, 0.0, 20.0],
            ..Default::default()
        },
        host_id: Some(host_id.clone()),
        name: None,
        entities: vec![SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 2.0,
        }],
    })
    .unwrap();
    let sketch_id = s.selection[0].clone();
    s.execute_checked(
        &mut k,
        Command::ExtrudeSketch {
            sketch_id,
            point: [0.0, 0.0],
            dist: -20.0,
            draft: 0.0,
            mode: FeatureBoolMode::Auto,
            through: Vec::new(),
        },
    )
    .unwrap();
    let solid_id = s.selection[0].clone();
    s.execute(Command::CaptureSharedHole {
        node_id: solid_id.clone(),
        name: "圓孔".into(),
    })
    .unwrap();
    let shared_id = s.doc.part_library.shared_holes[0].id.clone();
    assert_eq!(s.doc.shared_hole_ref_count(&shared_id), 1);
    // 同一頂面不同位置連打兩個（待挖連打的 session 語義）
    for pos in [[5.0, 0.0, 20.0], [0.0, 5.0, 20.0]] {
        s.execute(Command::ApplySharedHole {
            target: SharedHoleTarget::Solid(solid_id.clone()),
            shared_id: shared_id.clone(),
            position: pos,
            direction: [0.0, 0.0, 1.0],
            x_dir: [1.0, 0.0, 0.0],
            depth: None,
        })
        .unwrap();
    }
    assert_eq!(s.doc.shared_hole_ref_count(&shared_id), 3);
    let flat = s.doc.flatten(false);
    assert_eq!(flat.len(), 1);
    let mesh = k.mesh(&flat[0].geom).unwrap().mesh;
    assert_eq!(mesh.faces.len(), 9, "4 側面＋上下環面＋3 圓柱面");
    assert!(
        (mesh.volume - (8000.0 - 240.0 * std::f64::consts::PI)).abs() < 0.1,
        "{}",
        mesh.volume
    );
    // 連結重挖：半徑 2→3，三個洞一起變大
    s.execute(Command::UpdateSharedHole {
        shared_id: shared_id.clone(),
        entities: vec![SketchEntity::Circle {
            id: "e_1".into(),
            c: [0.0, 0.0],
            r: 3.0,
        }],
        constraints: Vec::new(),
    })
    .unwrap();
    let mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh;
    assert!(
        (mesh.volume - (8000.0 - 540.0 * std::f64::consts::PI)).abs() < 0.1,
        "{}",
        mesh.volume
    );
    // Undo 回到 r2 的三孔
    s.execute(Command::Undo).unwrap();
    let mesh = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh;
    assert!(
        (mesh.volume - (8000.0 - 240.0 * std::f64::consts::PI)).abs() < 0.1,
        "{}",
        mesh.volume
    );
}

#[test]
fn command_shared_hole_capture_apply_edit_and_undo() {
    let mut s = Session::default();
    // 方塊 + 矩形草圖擠出差集（比照 ExtrudeSketch Cut 的幾何形狀）
    let rect = vec![
        SketchEntity::Line {
            id: "e1".into(),
            a: [-2.0, 1.0],
            b: [6.0, 1.0],
        },
        SketchEntity::Line {
            id: "e2".into(),
            a: [6.0, 1.0],
            b: [6.0, 5.0],
        },
        SketchEntity::Line {
            id: "e3".into(),
            a: [6.0, 5.0],
            b: [-2.0, 5.0],
        },
        SketchEntity::Line {
            id: "e4".into(),
            a: [-2.0, 5.0],
            b: [-2.0, 1.0],
        },
    ];
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[14] = 10.0;
    m[15] = 1.0;
    let geom = Geom::Bool {
        op: BoolOp::Cut,
        groups: vec![
            vec![geom::Operand {
                geom: Geom::Prim {
                    kind: PrimKind::Box,
                    params: Default::default(),
                },
                m: {
                    let mut i = [0.0; 16];
                    i[0] = 1.0;
                    i[5] = 1.0;
                    i[10] = 1.0;
                    i[15] = 1.0;
                    i
                },
            }],
            vec![geom::Operand {
                geom: Geom::Extrude {
                    profile: ProfileRef {
                        entities: rect,
                        point: [2.0, 3.0],
                    },
                    dist: -6.0,
                    draft: 0.0,
                },
                m,
            }],
        ],
    };
    let solid_id = s.doc.add_solid(geom, Transform::default(), "方塊", None);
    let other_id = s.doc.add_solid(
        Geom::Prim {
            kind: PrimKind::Box,
            params: Default::default(),
        },
        Transform::default(),
        "方塊",
        None,
    );

    // 擷取：原孔連結、定義進零件庫
    s.execute(Command::CaptureSharedHole {
        node_id: solid_id.clone(),
        name: "矩形孔".into(),
    })
    .unwrap();
    let shared_id = s.doc.part_library.shared_holes[0].id.clone();
    assert_eq!(s.doc.shared_hole_ref_count(&shared_id), 1);
    // 被引用刪不掉
    let err = s
        .execute(Command::DeleteSharedHole {
            shared_id: shared_id.clone(),
        })
        .unwrap_err();
    assert!(err.contains("1 個已挖洞"), "{err}");

    // 應用到別的實體（貫穿）
    s.execute(Command::ApplySharedHole {
        target: SharedHoleTarget::Solid(other_id.clone()),
        shared_id: shared_id.clone(),
        position: [0.0, 0.0, 10.0],
        direction: [0.0, 0.0, 1.0],
        x_dir: [1.0, 0.0, 0.0],
        depth: None,
    })
    .unwrap();
    assert_eq!(s.doc.shared_hole_ref_count(&shared_id), 2);

    // 編輯草圖：進編輯場景（只有一張草圖）、改圖元、存回全部重挖
    s.execute(Command::BeginSharedHoleEdit {
        shared_id: shared_id.clone(),
    })
    .unwrap();
    assert!(s.shared_hole_editing().is_some());
    assert_eq!(s.doc.nodes.len(), 1);
    // 編輯期間擋下零件庫／共用孔管理指令
    assert!(
        s.execute(Command::DeleteSharedHole {
            shared_id: shared_id.clone()
        })
        .is_err()
    );
    let sketch_id = s.selection[0].clone();
    s.execute(Command::SetSketchEntities {
        id: sketch_id,
        entities: vec![SketchEntity::Circle {
            id: "e1".into(),
            c: [0.0, 0.0],
            r: 2.0,
        }],
    })
    .unwrap();
    s.execute(Command::SaveSharedHoleEdit).unwrap();
    assert!(s.shared_hole_editing().is_none());
    let def = s.doc.shared_hole(&shared_id).unwrap();
    assert!(matches!(def.entities[0], SketchEntity::Circle { r, .. } if r == 2.0));
    assert_eq!(s.doc.shared_hole_ref_count(&shared_id), 2);
    // 存回是單筆 Undo：undo 回矩形外型
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.shared_hole(&shared_id).unwrap().entities.len(), 4);
    s.execute(Command::Redo).unwrap();

    // 取消編輯保留原外型
    s.execute(Command::BeginSharedHoleEdit {
        shared_id: shared_id.clone(),
    })
    .unwrap();
    let sketch_id = s.selection[0].clone();
    s.execute(Command::SetSketchEntities {
        id: sketch_id,
        entities: Vec::new(),
    })
    .unwrap();
    // 空外型存回被擋、留在編輯中
    assert!(s.execute(Command::SaveSharedHoleEdit).is_err());
    assert!(s.shared_hole_editing().is_some());
    s.execute(Command::CancelSharedHoleEdit).unwrap();
    assert_eq!(s.doc.shared_hole(&shared_id).unwrap().entities.len(), 1);

    // 改名與刪洞
    s.execute(Command::RenameSharedHole {
        shared_id: shared_id.clone(),
        name: "圓孔".into(),
    })
    .unwrap();
    assert_eq!(s.doc.shared_hole(&shared_id).unwrap().name, "圓孔");
    let hole_id = s
        .doc
        .shared_holes_for(&SharedHoleTarget::Solid(other_id.clone()))
        .unwrap()[0]
        .id
        .clone();
    s.execute(Command::DeleteSharedHoleUse {
        target: SharedHoleTarget::Solid(other_id),
        hole_id,
    })
    .unwrap();
    assert_eq!(s.doc.shared_hole_ref_count(&shared_id), 1);
}
#[test]
fn upsert_custom_material_apply_edit_linked_and_undo() {
    let mut s = Session::default();
    s.execute(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    })
    .unwrap();
    let id = s.selection[0].clone();
    let mat = CustomMaterial {
        id: "cm_builtin_wood".into(),
        name: "木紋".into(),
        base_color: [0.55, 0.38, 0.22, 1.0],
        metallic: 0.0,
        roughness: 0.65,
        builtin_texture: Some("wood".into()),
        texture_scale_mm: 300.0,
        ..Default::default()
    };
    s.execute(Command::UpsertCustomMaterial {
        material: mat.clone(),
        textures: Vec::new(),
        apply_ids: vec![id.clone()],
    })
    .unwrap();
    let flat = s.doc.flatten(false);
    assert_eq!(
        flat[0].mat.and_then(|m| m.custom.as_deref()),
        Some("cm_builtin_wood")
    );
    // 數值編輯：改定義、連結更新、不重複套用
    let mut edited = mat.clone();
    edited.metallic = 2.0; // 超界應 clamp
    edited.roughness = 0.3;
    s.execute(Command::UpsertCustomMaterial {
        material: edited,
        textures: Vec::new(),
        apply_ids: Vec::new(),
    })
    .unwrap();
    let def = s.doc.custom_material("cm_builtin_wood").unwrap();
    assert_eq!(def.metallic, 1.0);
    assert_eq!(def.roughness, 0.3);
    // 單筆 Undo 回編輯前
    s.execute(Command::Undo).unwrap();
    assert_eq!(
        s.doc.custom_material("cm_builtin_wood").unwrap().roughness,
        0.65
    );
    // 再 Undo 套用消失
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.custom_material("cm_builtin_wood").is_none());
    assert!(
        s.doc.flatten(false)[0]
            .mat
            .and_then(|m| m.custom.as_deref())
            .is_none()
    );
}
