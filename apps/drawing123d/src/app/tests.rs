//! 原 main.rs 的 i18n/設定解析測試，整段搬入；測試數不變。

use super::settings::*;
use super::state::*;
use crate::*;

#[test]
fn exposure_parse_clamps_and_rejects_bad() {
    assert_eq!(parse_exposure("1.5"), Some(1.5));
    assert_eq!(parse_exposure("99"), Some(3.0));
    assert_eq!(parse_exposure("0"), Some(0.2));
    assert_eq!(parse_exposure("abc"), None);
    assert_eq!(parse_exposure("inf"), None);
}

#[test]
fn ssao_and_env_parse() {
    assert_eq!(parse_ssao("1"), Some(true));
    assert_eq!(parse_ssao("0"), Some(false));
    assert_eq!(parse_ssao("yes"), None);
    for env in RenderEnvironment::ALL {
        assert_eq!(RenderEnvironment::from_code(env.code()), Some(env));
    }
    assert_eq!(RenderEnvironment::from_code("nope"), None);
    for bg in RenderBackground::ALL {
        assert_eq!(RenderBackground::from_code(bg.code()), Some(bg));
    }
    assert_eq!(RenderBackground::from_code("nope"), None);
}

#[test]
fn chrome_keys_resolve_in_both_languages() {
    // 工具列、選單、訊息用到的 key：每個語系都必須有值，否則會顯示 key 本身。
    let keys = [
        "menu.file.label",
        "menu.lang.reload",
        "tool.help.label",
        "tool.move.label",
        "tool.cat.edit.tip",
        "tool.prim_box.label",
        "tool.face_rect.label",
        "menu.display.pick_filter",
        "menu.display.general",
        "menu.display.render_preview",
        "menu.display.exposure",
        "menu.display.environment",
        "menu.display.env_studio",
        "menu.display.env_outdoor",
        "menu.display.env_indoor",
        "menu.display.background",
        "menu.display.bg_environment",
        "menu.display.bg_white",
        "menu.display.ssao",
        "menu.display.view_tip",
        "help.render.title",
        "help.interact.body",
        "tool.cat.interact.label",
        "tool.interact_nodes.tip",
        "tool.interact_track.tip",
        "tool.interact_blocks.tip",
        "tool.interact_camera.tip",
        "tool.interact_scenes.tip",
        "tool.interact_places.tip",
        "tool.interact_guide.tip",
        "tool.interact_figures.tip",
        "panel.interact.place_hint",
        "msg.interact.not_movable",
        "err.interact.tool_busy",
        "help.render.body",
        "help.material_library.title",
        "help.material_library.body",
        "dialog.shot.filter",
        "err.shot.empty",
        "msg.shot.saved",
        "msg.lang.reloaded",
        "tool.duplicate.label",
        "tool.duplicate.tip",
        "tool.select_all.label",
        "tool.select_all.tip",
        "tool.object_tree.label",
        "tool.object_tree.tip",
        "menu.file.import",
        "menu.file.export",
        "dialog.filter.all_import",
        "dialog.step_import.title",
        "dialog.step_import.prompt",
        "dialog.step_import.general",
        "dialog.step_import.assembly",
        "dialog.export_format.title",
        "dialog.export_format.stl",
        "dialog.export_format.3mf",
        "dialog.shot.title",
        "dialog.shot.note",
        "dialog.shot.width",
        "dialog.shot.height",
        "dialog.shot.keep_aspect",
        "dialog.shot.presets",
        "dialog.shot.current",
        "dialog.shot.invalid",
        "err.shot.timeout",
        "err.import.unsupported",
        "err.export.bad_ext",
        "tool.ctx_export_3mf.label",
        "panel.assembly.explode_window_title",
        "tool.ctx_face_sketch.tip_curved",
        "tool.ctx_pushpull.tip_unavailable",
        "tool.ctx_make_part.tip_not_solid",
        "tool.ai.label",
        "tool.ai.tip",
        "panel.ai.title",
        "panel.ai.settings",
        "panel.ai.provider_openai",
        "panel.ai.provider_anthropic",
        "panel.ai.base_url",
        "panel.ai.model",
        "panel.ai.api_key",
        "panel.ai.save_key",
        "panel.ai.delete_key",
        "panel.ai.key_status_saved",
        "panel.ai.key_status_memory",
        "panel.ai.key_status_none",
        "panel.ai.send",
        "panel.ai.apply",
        "panel.ai.discard",
        "panel.ai.preview_title",
        "panel.ai.wasm_unsupported",
        "panel.ai.privacy_note",
        "panel.material.custom_title",
        "panel.material.custom_delete",
        "panel.material.builtin_title",
        "panel.material.open_library",
        "panel.material.library_title",
        "panel.material.import_material",
        "panel.matlib.import",
        "panel.matlib.apply",
        "panel.matlib.add_to_lib",
        "dialog.matlib.title",
        "dialog.mat_import.title",
        "dialog.mat_import.advice_over",
        "dialog.mat_import.size_suggested",
        "dialog.mat_import.preview",
        "dialog.mat_import.preview_sphere",
        "dialog.mat_import.preview_cube",
        "dialog.mat_import.preview_preparing",
        "dialog.mat_import.preview_none",
        "dialog.mat_import.preview_hint",
        "dialog.mat_import.preview_images",
        "panel.material.metallic",
        "panel.material.roughness",
        "panel.material.clearcoat",
        "panel.material.texture_scale",
        "panel.material.builtin.wood",
        "panel.material.builtin.brushed",
        "panel.material.builtin.leather",
        "panel.material.builtin.stone",
        "err.material.texture_format",
        "lint.title",
        "lint.check",
        "lint.empty_document.label",
        "lint.thin_wall.label",
        "lint.interference.label",
    ];
    let mut app = App::new();
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for key in keys {
            assert_ne!(app.tr(key), key, "{lang} 缺少 {key}");
        }
    }
}

#[test]
fn import_export_kind_by_extension() {
    // 統一匯入／匯出依副檔名分流（大小寫不敏感）
    assert_eq!(import_kind_of("a.STL"), Some(ImportKind::Stl));
    assert_eq!(import_kind_of("a.step"), Some(ImportKind::Step));
    assert_eq!(import_kind_of("a.STP"), Some(ImportKind::Step));
    assert_eq!(import_kind_of("a.123dx"), Some(ImportKind::Dx123));
    assert_eq!(import_kind_of("a.svg"), Some(ImportKind::Vector2d));
    assert_eq!(import_kind_of("a.DXF"), Some(ImportKind::Vector2d));
    assert_eq!(import_kind_of("a.glb"), Some(ImportKind::Glb));
    assert_eq!(import_kind_of("House.SKP"), Some(ImportKind::Skp));
    assert_eq!(import_kind_of("a.d123"), None);
    assert_eq!(import_kind_of("noext"), None);
    assert_eq!(export_kind_of("model.stl"), Some(ExportKind::Stl));
    assert_eq!(export_kind_of("model.stp"), Some(ExportKind::Step));
    assert_eq!(export_kind_of("model.3MF"), Some(ExportKind::ThreeMf));
    assert_eq!(export_kind_of("model.glb"), Some(ExportKind::Glb));
    assert_eq!(export_kind_of("door.HTML"), Some(ExportKind::Html));
    assert_eq!(export_kind_of("door.htm"), Some(ExportKind::Html));
    assert_eq!(export_kind_of("door.zip"), Some(ExportKind::Bevy));
    assert_eq!(export_kind_of("view.svg"), Some(ExportKind::Svg));
    assert_eq!(export_kind_of("view.dxf"), Some(ExportKind::Dxf));
    assert_eq!(export_kind_of("model"), None);
    assert_eq!(export_kind_of("model.png"), None);
}

#[test]
fn shot_size_validation() {
    use crate::chrome::shot_size_valid;
    assert!(shot_size_valid(1920, 1080));
    assert!(shot_size_valid(3840, 2160));
    assert!(shot_size_valid(7680, 4320));
    assert!(!shot_size_valid(15, 1080));
    assert!(!shot_size_valid(8193, 100));
    assert!(!shot_size_valid(8192, 8192));
}

#[test]
fn assembly_keys_resolve_in_both_languages() {
    // V0.19 組裝匯入 UI 用到的 key：每個語系都必須有值
    let keys = [
        "dialog.step_import.assembly",
        "dialog.assembly_import.title",
        "dialog.assembly_import.prompt",
        "dialog.assembly_import.preview",
        "dialog.assembly_import.proto_line",
        "dialog.assembly_import.note",
        "dialog.assembly_import.reselect",
        "dialog.assembly_reimport.title",
        "dialog.assembly_reimport.body",
        "panel.assembly.kind",
        "panel.assembly.proto_count",
        "panel.assembly.instance_count",
        "panel.assembly.proto_line",
        "panel.assembly.proto_line_named",
        "panel.assembly.part",
        "panel.assembly.instance",
        "panel.assembly.position",
        "panel.assembly.inherit_color",
        "panel.assembly.reimport",
        "panel.assembly.reimport_hover",
        "panel.assembly.expand",
        "panel.assembly.collapse",
        "msg.assembly.cancelled",
        "msg.assembly.reimport_cancelled",
        "msg.assembly.instance_selected",
        "err.assembly.bad_ext",
        "err.assembly.parse_failed",
        "err.assembly.no_instances",
    ];
    let mut app = App::new();
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for key in keys {
            assert_ne!(app.tr(key), key, "{lang} 缺少 {key}");
        }
    }
}

#[test]
fn parts_library_keys_resolve_in_both_languages() {
    // V0.19 零件庫 UI 用到的 key：每個語系都必須有值
    let keys = [
        "panel.kind.instance",
        "panel.parts.title",
        "panel.parts.open_button",
        "panel.parts.empty",
        "panel.parts.empty_hint",
        "panel.parts.row_detail",
        "panel.parts.add_instance",
        "panel.parts.add_instance_hover",
        "panel.parts.edit",
        "panel.parts.edit_geometry",
        "panel.parts.edit_geometry_hover",
        "panel.parts.editing_title",
        "panel.parts.editing_hint",
        "panel.parts.editing_saving",
        "panel.parts.edit_finish",
        "panel.parts.edit_cancel",
        "panel.parts.delete",
        "panel.parts.delete_hover",
        "panel.parts.add_to_library",
        "panel.parts.add_to_library_hover",
        "tool.ctx_make_part.label",
        "tool.ctx_make_part.tip",
        "panel.parts.in_library",
        "panel.parts.no_color",
        "panel.shared.open_button",
        "panel.shared.defs_title",
        "panel.parts.instances_header",
        "panel.parts.no_instances",
        "msg.parts.located",
        "panel.shared.uses_header",
        "panel.shared.no_uses",
        "panel.shared.use_detail",
        "panel.shared.blind_depth",
        "panel.shared.template_row",
        "msg.shared.located",
        "dialog.parts.add_title",
        "dialog.parts.add_body",
        "dialog.parts.add_solid_body",
        "dialog.parts.name_label",
        "dialog.parts.edit_title",
        "dialog.parts.rename_apply",
        "dialog.parts.default_color",
        "dialog.parts.color_apply",
        "dialog.parts.color_clear",
        "dialog.parts.reimport_geometry",
        "dialog.parts.reimport_hover",
        "dialog.parts.reimport_title",
        "dialog.parts.reimport_body",
        "msg.parts.add_cancelled",
        "msg.parts.reimport_cancelled",
        "msg.parts.solid_converting",
        "msg.parts.edit_saving",
        "err.parts.bad_ext",
        "err.parts.no_instances",
        "err.parts.name_blank",
        "err.parts.solid_busy",
        "err.parts.solid_missing",
        "err.parts.solid_changed",
        "err.parts.solid_failed",
        "err.parts.edit_busy",
        "err.parts.edit_changed",
        "err.parts.edit_failed",
        "err.parts.edit_no_solid",
        "err.parts.edit_multi_solid",
        "err.parts.edit_has_assembly",
    ];
    let mut app = App::new();
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for key in keys {
            assert_ne!(app.tr(key), key, "{lang} 缺少 {key}");
        }
    }
}

#[test]
fn auto_node_names_follow_language_but_renamed_names_stay() {
    let mut app = App::new();
    // 自動名稱用到的 key：兩個語系都必須有值
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for key in [
            "panel.node.union_solid",
            "panel.node.cut_solid",
            "panel.node.common_solid",
            "panel.node.pushpull_solid",
            "panel.node.text_solid",
            "panel.node.extrude",
            "panel.node.revolve",
            "panel.node.sketch",
            "panel.node.group",
        ] {
            assert_ne!(app.i18n.t(key), key, "{lang} 缺少 {key}");
        }
    }
    let mut doc = doc::Doc::default();
    let id = doc.add_auto_solid(
        geom::Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        geom::Transform::default(),
        "tool.prim_box.label",
        "方塊",
        None,
    );
    for (lang, want) in [("zh-TW", "方塊 1"), ("en", "Box 1")] {
        app.i18n.set_lang(lang);
        assert_eq!(
            panels::node_label(doc.get(&id).unwrap(), &app.i18n),
            want,
            "{lang}"
        );
    }
    assert!(doc.rename(&id, "底座"));
    app.i18n.set_lang("en");
    assert_eq!(panels::node_label(doc.get(&id).unwrap(), &app.i18n), "底座");

    // 零件庫／共用孔／孔規格的預設名維持建立時的語言（0.21.2 還原
    // 語言中立 token）：名稱是純文字，切語系顯示不變。
    let mut doc2 = doc::Doc::default();
    let solid_id = doc2.add_auto_solid(
        geom::Geom::Prim {
            kind: geom::PrimKind::Box,
            params: Default::default(),
        },
        geom::Transform::default(),
        "panel.node.cut_solid",
        "差集實體",
        None,
    );
    let (part_id, _) = doc2
        .add_part_from_solid(
            &solid_id,
            "差集實體 1",
            "ISO-10303-21;".into(),
            "h".into(),
            "x.step".into(),
        )
        .unwrap();
    let shared_id = doc2
        .add_shared_hole(
            "共用孔 1".into(),
            vec![geom::SketchEntity::Circle {
                id: "e_1".into(),
                c: [0.0, 0.0],
                r: 2.0,
            }],
            Vec::new(),
            [0.0, 0.0],
            0.0,
        )
        .unwrap();
    let spec_id = doc2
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
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        assert_eq!(doc2.part(&part_id).unwrap().name, "差集實體 1", "{lang}");
        assert_eq!(
            doc2.shared_hole(&shared_id).unwrap().name,
            "共用孔 1",
            "{lang}"
        );
        assert_eq!(doc2.hole_spec(&spec_id).unwrap().name, "M6 螺孔", "{lang}");
    }
}

#[test]
fn viewcube_and_placement_names_resolve_in_both_languages() {
    // 視角方塊六個面、放置面板與游標提示用到的名稱：兩個語系都必須有值
    let mut app = App::new();
    let prims = [
        geom::PrimKind::Box,
        geom::PrimKind::Sphere,
        geom::PrimKind::Cylinder,
        geom::PrimKind::Cone,
        geom::PrimKind::Torus,
        geom::PrimKind::Wedge,
        geom::PrimKind::Prism,
        geom::PrimKind::Pyramid,
        geom::PrimKind::Hemisphere,
        geom::PrimKind::Thread,
    ];
    let faces = [
        geom::face_prim::FacePrimKind::Rect,
        geom::face_prim::FacePrimKind::Circle,
        geom::face_prim::FacePrimKind::Ellipse,
        geom::face_prim::FacePrimKind::Polygon,
    ];
    let mut keys: Vec<&str> = vec![
        "panel.viewcube.right",
        "panel.viewcube.left",
        "panel.viewcube.back",
        "panel.viewcube.front",
        "panel.viewcube.top",
        "panel.viewcube.bottom",
    ];
    keys.extend(prims.iter().map(|k| chrome::prim_key(*k)));
    keys.extend(faces.iter().map(|k| chrome::face_key(*k)));
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for key in &keys {
            assert_ne!(app.i18n.t(key), *key, "{lang} 缺少 {key}");
        }
    }
}

#[test]
fn every_arrange_mesh_snap_label_has_a_translation() {
    // 對齊提示、辨識種類、吸附標示原本直接用 geom／viewport 的中文 label()；改成翻譯 key 後，兩個語系都要有值
    let mut app = App::new();
    let mut keys: Vec<&str> = geom::align::AlignHandle::all()
        .map(arrange_ctrl::hint_key)
        .collect();
    keys.extend(
        geom::recognize::RebuildKind::ALL
            .iter()
            .map(|k| mesh_ctrl::kind_key(*k)),
    );
    keys.extend([
        "panel.snap.target_vertex",
        "panel.snap.target_mid",
        "panel.snap.target_edge",
        "panel.snap.sketch_end",
        "panel.snap.sketch_mid",
        "panel.snap.sketch_center",
        "panel.snap.sketch_edge",
        "panel.snap.sketch_grid",
    ]);
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for key in &keys {
            assert_ne!(app.i18n.t(key), *key, "{lang} 缺少 {key}");
        }
    }
}

#[test]
fn every_geom_param_label_has_a_translation() {
    // geom 的參數標籤是中文；每一個都要對應到翻譯 key，兩個語系都有值
    let mut app = App::new();
    let mut labels: Vec<&str> = Vec::new();
    for k in [
        geom::PrimKind::Box,
        geom::PrimKind::Sphere,
        geom::PrimKind::Cylinder,
        geom::PrimKind::Cone,
        geom::PrimKind::Torus,
        geom::PrimKind::Wedge,
        geom::PrimKind::Prism,
        geom::PrimKind::Pyramid,
        geom::PrimKind::Hemisphere,
        geom::PrimKind::Thread,
    ] {
        labels.extend(k.param_fields().iter().map(|(_, l, _)| *l));
    }
    for k in [
        geom::face_prim::FacePrimKind::Rect,
        geom::face_prim::FacePrimKind::Circle,
        geom::face_prim::FacePrimKind::Ellipse,
        geom::face_prim::FacePrimKind::Polygon,
    ] {
        labels.extend(k.param_fields().iter().map(|(_, l, _)| *l));
    }
    for lang in ["zh-TW", "en"] {
        app.i18n.set_lang(lang);
        for zh in &labels {
            let key = panels::param_label_key(zh)
                .unwrap_or_else(|| panic!("沒有對應的翻譯 key：{zh}"));
            assert_ne!(app.i18n.t(key), key, "{lang} 缺少 {key}");
        }
    }
}

#[test]
fn tr_defaults_to_zh_tw_then_follows_switch() {
    let mut app = App::new();
    assert_eq!(app.i18n.current_lang(), DEFAULT_LANG);
    assert_eq!(app.tr("menu.file.new"), "開新檔案");
    app.i18n.set_lang("en");
    assert_eq!(app.tr("menu.file.new"), "New Document");
}

#[test]
fn tr_missing_key_returns_key() {
    let app = App::new();
    assert_eq!(app.tr("no.such.key"), "no.such.key");
}

#[test]
fn tr_args_fills_placeholders() {
    let app = App::new();
    assert_eq!(app.tr_args("msg.count", &[("count", "3")]), "共 3 個物件");
}

#[test]
fn unknown_saved_lang_keeps_default() {
    let mut app = App::new();
    app.i18n.set_lang("xx-YY");
    assert_eq!(app.i18n.current_lang(), DEFAULT_LANG);
}

#[test]
fn parse_setting_reads_only_named_line() {
    assert_eq!(parse_setting("lang=en\n", "lang").as_deref(), Some("en"));
    assert_eq!(
        parse_setting("  lang = zh-TW  \r\n", "lang").as_deref(),
        Some("zh-TW")
    );
    assert_eq!(
        parse_setting("unit=in\nlang=en\n", "lang").as_deref(),
        Some("en")
    );
    assert_eq!(
        parse_setting("unit=in\nlang=en\n", "unit").as_deref(),
        Some("in")
    );
    assert_eq!(parse_setting("other=1\n", "lang"), None);
    assert_eq!(parse_setting("lang=\n", "lang"), None);
    assert_eq!(parse_setting("", "lang"), None);
}

#[test]
fn upsert_setting_keeps_other_keys() {
    // 切語言不可洗掉單位、切單位不可洗掉語言
    let s = upsert_setting("lang=en\nunit=in\n", "lang", "zh-TW");
    assert_eq!(parse_setting(&s, "lang").as_deref(), Some("zh-TW"));
    assert_eq!(parse_setting(&s, "unit").as_deref(), Some("in"));
    let s = upsert_setting(&s, "unit", "cm");
    assert_eq!(parse_setting(&s, "lang").as_deref(), Some("zh-TW"));
    assert_eq!(parse_setting(&s, "unit").as_deref(), Some("cm"));
    let s = upsert_setting("", "unit", "m");
    assert_eq!(s, "unit=m\n");
}

#[test]
fn failed_mesh_request_is_not_resubmitted() {
    use drawing123d_engine::direct::WorkerDone;
    let mut app = App::new();
    let key = "bad-geom".to_owned();
    app.requested_meshes.insert(key.clone());
    app.worker_done_mesh(WorkerDone::Mesh {
        key: key.clone(),
        result: Err("boom".to_owned()),
    });
    // ensure_meshes() 只在 insert 回 true 時送件，key 仍在就不會重送
    assert!(app.requested_meshes.contains(&key));
    assert!(app.status_err);
}
