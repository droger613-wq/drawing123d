use super::*;
use eframe::egui;
use glam::{DMat4, DVec3};
use crate::App;
use geom::{PrimKind, Transform};

fn add_box(app: &mut App) -> String {
    app.exec(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    });
    app.selection()
        .first()
        .cloned()
        .expect("放置後應自動選取新物件")
}

fn pos(app: &App, id: &str) -> [f64; 3] {
    app.doc().get(id).expect("物件存在").transform().p
}

fn only_clip(app: &App) -> AnimClip {
    assert_eq!(app.doc().anim_clips.len(), 1);
    app.doc().anim_clips[0].clone()
}

fn local_at(app: &App, clip: &str, t: f64, target: &AnimTarget) -> DMat4 {
    let (_, poses, _) = app.doc().anim_pose(clip, t).expect("段落存在");
    DMat4::from_cols_array(&poses.local[target])
}

#[test]
fn stop_restores_the_model_and_saves_one_undo_step() {
    let mut app = App::new();
    let id = add_box(&mut app);
    let undo_before = app.history_undo_len();
    app.anim_start_recording(false);
    assert!(app.anim.recording());
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [100.0, 0.0, 0.0],
    });
    assert!(!app.status_is_err(), "{}", app.status());
    assert!(
        (pos(&app, &id)[0] - 100.0).abs() < 1e-9,
        "錄製中模型照常移動"
    );
    app.exec(Command::Rotate {
        ids: vec![id.clone()],
        axis: [0.0, 0.0, 1.0],
        angle_deg: 270.0,
        pivot: [100.0, 0.0, 0.0],
    });
    assert!(!app.status_is_err(), "{}", app.status());
    app.anim_stop_recording();
    assert!(!app.anim.recording());
    assert!(!app.status_is_err(), "{}", app.status());
    // 歸位：模型回到開始錄製前
    assert!(pos(&app, &id)[0].abs() < 1e-9);
    assert_eq!(
        app.history_undo_len(),
        undo_before + 1,
        "整段錄製只佔一步復原"
    );
    let clip = only_clip(&app);
    assert_eq!(clip.actions.len(), 2);
    assert!(matches!(clip.actions[0].kind, ActionKind::Move { .. }));
    match &clip.actions[1].kind {
        ActionKind::Rotate { angle_deg, .. } => assert!(
            (angle_deg.abs() - 270.0).abs() < 1e-6,
            "保留 270°，不縮成 -90°"
        ),
        k => panic!("第二步應為旋轉：{k:?}"),
    }
    // 播到終點：在 100 處、轉了 270°
    let end = clip_duration(&clip);
    let m = local_at(&app, &clip.id, end, &AnimTarget::node(&id));
    assert!((m.w_axis.x - 100.0).abs() < 1e-6, "{m:?}");
    assert!(
        (m.x_axis.y - (-1.0)).abs() < 1e-6,
        "270° 後 X 軸指向 -Y：{m:?}"
    );
    // 復原一步：段落消失，模型仍在原位
    app.exec(Command::Undo);
    assert!(app.doc().anim_clips.is_empty());
    assert!(pos(&app, &id)[0].abs() < 1e-9);
}

#[test]
fn undo_while_recording_drops_the_last_step_and_cannot_go_past_start() {
    let mut app = App::new();
    let id = add_box(&mut app);
    app.anim_start_recording(false);
    app.exec(Command::Undo);
    assert!(app.status_is_err(), "開始前的步驟不能復原");
    assert_eq!(app.doc().flatten(true).len(), 1);
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [10.0, 0.0, 0.0],
    });
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [0.0, 20.0, 0.0],
    });
    app.exec(Command::Undo);
    assert!(!app.status_is_err(), "{}", app.status());
    app.exec(Command::Redo);
    assert!(!app.status_is_err(), "{}", app.status());
    app.exec(Command::Undo);
    // 改值：復原再做一次（屬性面板直接打數字的流程）
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [0.0, 0.0, 30.0],
    });
    app.anim_stop_recording();
    let clip = only_clip(&app);
    assert_eq!(clip.actions.len(), 2);
    let end = clip_duration(&clip);
    let m = local_at(&app, &clip.id, end, &AnimTarget::node(&id));
    assert!(
        (m.w_axis - glam::DVec4::new(10.0, 0.0, 30.0, 1.0)).length() < 1e-6,
        "{m:?}"
    );
}

#[test]
fn modelling_is_blocked_while_recording_and_cancel_restores() {
    let mut app = App::new();
    let id = add_box(&mut app);
    app.anim_start_recording(false);
    app.exec(Command::AddPrim {
        kind: PrimKind::Box,
        params: Default::default(),
        t: Transform::default(),
    });
    assert!(app.status_is_err());
    assert_eq!(app.doc().flatten(true).len(), 1);
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [5.0, 0.0, 0.0],
    });
    app.anim_cancel_recording();
    assert!(!app.anim.recording());
    assert!(app.doc().anim_clips.is_empty());
    assert!(pos(&app, &id)[0].abs() < 1e-9);
}

#[test]
fn empty_recording_saves_nothing() {
    let mut app = App::new();
    add_box(&mut app);
    app.anim_start_recording(false);
    app.anim_stop_recording();
    assert!(app.doc().anim_clips.is_empty());
}

#[test]
fn continue_recording_starts_from_the_end_pose_and_appends() {
    let mut app = App::new();
    let a = add_box(&mut app);
    let b = add_box(&mut app);
    app.anim_start_recording(false);
    app.exec(Command::Translate {
        ids: vec![a.clone()],
        delta: [50.0, 0.0, 0.0],
    });
    app.anim_stop_recording();
    let clip_id = only_clip(&app).id;
    app.anim.clip = Some(clip_id.clone());
    app.anim_start_recording(true);
    assert!(
        (pos(&app, &a)[0] - 50.0).abs() < 1e-9,
        "接續錄製從段落終點開始"
    );
    app.exec(Command::Translate {
        ids: vec![b.clone()],
        delta: [0.0, 0.0, 40.0],
    });
    app.anim_stop_recording();
    assert!(pos(&app, &a)[0].abs() < 1e-9, "停止後歸位");
    let clip = only_clip(&app);
    assert_eq!(clip.id, clip_id);
    assert_eq!(clip.actions.len(), 2);
    let end = clip_duration(&clip);
    assert!(
        (local_at(&app, &clip.id, end, &AnimTarget::node(&a))
            .w_axis
            .x
            - 50.0)
            .abs()
            < 1e-6
    );
    assert!(
        (local_at(&app, &clip.id, end, &AnimTarget::node(&b))
            .w_axis
            .z
            - 40.0)
            .abs()
            < 1e-6
    );
    // 前半段 b 還沒動
    assert!(
        local_at(&app, &clip.id, 0.5, &AnimTarget::node(&b))
            .w_axis
            .z
            .abs()
            < 1e-6
    );
}

#[test]
fn preview_shows_pose_without_moving_the_model_and_editing_ends_it() {
    let mut app = App::new();
    let id = add_box(&mut app);
    app.anim_start_recording(false);
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [80.0, 0.0, 0.0],
    });
    app.anim_stop_recording();
    let ctx = egui::Context::default();
    app.anim_tick(&ctx);
    let clip = only_clip(&app);
    app.anim.clip = Some(clip.id.clone());
    app.anim.t = clip_duration(&clip);
    app.anim.previewing = true;
    app.anim_tick(&ctx);
    let shown = display_solids(app.doc(), &app.anim, 0.0);
    let w = shown.iter().find(|f| f.id == id).expect("顯示中").world;
    assert!((w.w_axis.x - 80.0).abs() < 1e-6, "預覽顯示動畫終點");
    assert!(pos(&app, &id)[0].abs() < 1e-9, "模型本身沒動");
    assert_eq!(app.explode_percent(), 0.0);
    app.exec(Command::Translate {
        ids: vec![id.clone()],
        delta: [1.0, 0.0, 0.0],
    });
    assert!(!app.anim.previewing, "改模型就結束預覽");
    // 設為目前位置
    app.exec(Command::ApplyAnimPose {
        clip_id: clip.id.clone(),
        t: clip_duration(&clip),
    });
    assert!((pos(&app, &id)[0] - 80.0).abs() < 1e-6);
}

/// 做一段方塊移動的段落，再放一個更短的暫時模擬預覽，停在 `t`。
fn with_physics_preview(app: &mut App, t: f64) -> f64 {
    let id = add_box(app);
    app.anim_start_recording(false);
    app.exec(Command::Translate {
        ids: vec![id],
        delta: [80.0, 0.0, 0.0],
    });
    app.anim_stop_recording();
    let clip = only_clip(app);
    let mut preview = clip.clone();
    for a in &mut preview.actions {
        a.duration = 0.5;
    }
    let total = clip_duration(&preview);
    app.anim.clip = Some(clip.id);
    app.anim.physics_preview = Some(preview);
    app.anim.t = t;
    app.anim.previewing = true;
    total
}

fn press_play(app: &mut App) {
    let clip = only_clip(app);
    app.apply_play_gate(clip_duration(&clip), true);
}

#[test]
fn home_then_play_plays_the_selected_clip_not_the_physics_preview() {
    // 迴歸：模擬預覽後按歸位再播放，播的還是模擬預覽。
    let mut app = App::new();
    with_physics_preview(&mut app, 0.2);
    app.anim.stop_preview_pub();
    app.anim.t = 0.0;
    assert!(app.anim.physics_preview.is_none(), "歸位要丟掉模擬預覽");
    press_play(&mut app);
    assert!(app.anim.playing);
    assert!(app.anim.physics_preview.is_none());
}

#[test]
fn home_leaves_a_trial_run_that_has_no_clip_yet() {
    // 迴歸：第一次試跑還沒有段落，「歸位」灰顯，畫面停在落下後的位置。
    let mut app = App::new();
    with_physics_preview(&mut app, 0.2);
    let clip = only_clip(&app);
    app.exec(Command::DeleteAnimClip { id: clip.id.clone() });
    app.anim.clip = None;
    app.anim.physics_preview = Some(clip);
    app.anim.previewing = true;
    app.anim.home();
    assert!(app.anim.physics_preview.is_none() && !app.anim.previewing);
    assert!(app.anim.t.abs() < 1e-9);
}

#[test]
fn play_after_finished_physics_preview_starts_the_selected_clip() {
    let mut app = App::new();
    let total = with_physics_preview(&mut app, 0.5);
    assert!((total - 0.5).abs() < 1e-9);
    press_play(&mut app);
    assert!(app.anim.physics_preview.is_none());
    assert!(app.anim.playing);
    assert!(app.anim.t.abs() < 1e-9, "從段落開頭播");
}

#[test]
fn play_resumes_a_paused_physics_preview() {
    let mut app = App::new();
    with_physics_preview(&mut app, 0.2);
    press_play(&mut app);
    assert!(app.anim.physics_preview.is_some());
    assert!(app.anim.playing);
    assert!((app.anim.t - 0.2).abs() < 1e-9);
}

#[test]
fn editing_model_or_clip_drops_the_physics_preview() {
    let mut app = App::new();
    with_physics_preview(&mut app, 0.2);
    let id = app.doc().nodes[0].id().to_owned();
    app.exec(Command::Translate {
        ids: vec![id],
        delta: [1.0, 0.0, 0.0],
    });
    assert!(app.anim.physics_preview.is_none(), "改模型");
    let clip = only_clip(&app);
    app.anim.physics_preview = Some(clip.clone());
    app.exec(Command::UpsertAnimClip { clip });
    assert!(app.anim.physics_preview.is_none(), "改段落");
}

#[test]
fn playback_slider_rounding_does_not_pause_playback() {
    // 迴歸：fixed_decimals(2) 滑桿會把播放中的 t 四捨五入並標 changed，
    // 舊碼因此在播放第一幀就把自己暫停（畫面定格、按鈕跳回「播放」）。
    let mut app = App::new();
    let id = add_box(&mut app);
    app.anim_start_recording(false);
    app.exec(Command::Translate {
        ids: vec![id],
        delta: [80.0, 0.0, 0.0],
    });
    app.anim_stop_recording();
    let clip = only_clip(&app);
    app.anim.clip = Some(clip.id.clone());
    app.anim.t = 0.123_456;
    app.anim.clock = app.anim.t;
    app.anim.playing = true;
    app.anim.previewing = true;
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.anim_playback_ui(ui));
    out.textures_delta.clear();
    assert!(app.anim.playing, "滑桿四捨五入不能暫停播放");
}

fn add_assembly(app: &mut App) -> (String, String, String) {
    let node: doc::AssemblyNode = serde_json::from_value(serde_json::json!({
        "id": "asm_t1",
        "name": "櫃子",
        "t": serde_json::to_value(Transform::default()).unwrap(),
        "source_name": "x.step",
        "source_hash": "0",
        "data": "",
        "protos": [{"proto_id": 0}],
        "instances": [
            {"id": "inst_t1", "proto_id": 0, "matrix": DMat4::IDENTITY.to_cols_array()},
            {"id": "inst_t2", "proto_id": 0, "matrix": DMat4::from_translation(DVec3::new(0.0, 50.0, 0.0)).to_cols_array()}
        ]
    }))
    .expect("組裝節點");
    app.doc_mut_for_tests().nodes.push(doc::SceneNode::Assembly(node));
    ("asm_t1".into(), "inst_t1".into(), "inst_t2".into())
}

#[test]
fn recording_a_part_inside_an_assembly_moves_only_that_part() {
    let mut app = App::new();
    let (aid, i1, i2) = add_assembly(&mut app);
    *app.selection_mut() = vec![aid.clone()];
    app.set_selected_instance(Some((aid.clone(), i1.clone())));
    app.anim_start_recording(false);
    app.exec(Command::Translate {
        ids: vec![aid.clone()],
        delta: [30.0, 0.0, 0.0],
    });
    assert!(!app.status_is_err(), "{}", app.status());
    app.exec(Command::Rotate {
        ids: vec![aid.clone()],
        axis: [0.0, 0.0, 1.0],
        angle_deg: 90.0,
        pivot: [30.0, 0.0, 0.0],
    });
    assert!(!app.status_is_err(), "{}", app.status());
    app.exec(Command::Scale {
        ids: vec![aid.clone()],
        factor: [2.0; 3],
        pivot: None,
    });
    assert!(app.status_is_err(), "組裝裡的零件不能單獨縮放");
    app.anim_stop_recording();
    let clip = only_clip(&app);
    let end = clip_duration(&clip);
    let m1 = local_at(&app, &clip.id, end, &AnimTarget::instance(&aid, &i1));
    assert!((m1.w_axis.x - 30.0).abs() < 1e-6, "{m1:?}");
    assert!((m1.x_axis.y - 1.0).abs() < 1e-6, "{m1:?}");
    let (_, poses, _) = app.doc().anim_pose(&clip.id, end).unwrap();
    assert!(
        !poses.local.contains_key(&AnimTarget::instance(&aid, &i2)),
        "另一個零件不受影響"
    );
    assert!(
        !poses.local.contains_key(&AnimTarget::node(&aid)),
        "組裝本身不受影響"
    );
    // 歸位
    let a = app.doc().assembly(&aid).unwrap();
    assert_eq!(a.instances[0].matrix, DMat4::IDENTITY.to_cols_array());
}
