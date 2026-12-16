//! 動畫段落（0.32.0）：建立段落、加入動作、把某個時間的姿態設為目前位置。
//!
//! 桌面版用錄製產生動作；CLI／MCP 以等效指令直接寫入同一份段落資料，
//! 兩邊存出的 `.d123` 完全相同。段落與動作都不改模型位置（`apply_anim_pose`
//! 例外，它就是把姿態寫回模型）。

use crate::{ApiError, Code};
use geom::anim::{
    ActionKind, AnimAction, AnimClip, AnimTarget, Easing, LoopMode, PlaySettings, RefFrame,
    StartPose, StartRule,
};
use serde::Deserialize;
use session::{Command, Session};

/// 動作目標：一般節點用 `{"id": …}`，組裝內實例用
/// `{"assembly_id": …, "instance_id": …}`。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum TargetSpec {
    Instance { assembly_id: String, instance_id: String },
    Node { id: String },
}

impl TargetSpec {
    pub fn target(&self) -> AnimTarget {
        match self {
            Self::Instance { assembly_id, instance_id } => AnimTarget::instance(assembly_id, instance_id),
            Self::Node { id } => AnimTarget::node(id),
        }
    }
}

fn clip_err(e: String) -> ApiError {
    ApiError::new(Code::Op, e)
}

fn not_found(clip_id: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("找不到動畫段落：{clip_id}")).with_hint("先用 query --anim 查目前的段落 id")
}

/// 建立一個空的動畫段落。`created` 會帶新的段落 id，可用 `as` 綁別名。
pub fn clip_add(
    session: &mut Session,
    name: &str,
    loop_mode: Option<LoopMode>,
    export_repeats: Option<u32>,
) -> Result<String, ApiError> {
    if name.trim().is_empty() {
        return Err(ApiError::new(Code::Schema, "動畫段落需要名稱").with_field("name"));
    }
    if export_repeats == Some(0) {
        return Err(ApiError::new(Code::Schema, "export_repeats 必須大於 0").with_field("export_repeats"));
    }
    let defaults = PlaySettings::default();
    let clip = AnimClip {
        id: doc::new_id("clip"),
        name: name.trim().to_owned(),
        actions: Vec::new(),
        start_poses: Vec::new(),
        play: PlaySettings {
            loop_mode: loop_mode.unwrap_or(defaults.loop_mode),
            export_repeats: export_repeats.unwrap_or(defaults.export_repeats),
        },
    };
    session.execute(Command::UpsertAnimClip { clip }).map_err(clip_err)
}

/// `anim_action_add` 的全部欄位（JSON 端見 `Op::AnimActionAdd`）。
pub struct ActionAdd<'a> {
    pub clip_id: &'a str,
    pub motion: &'a ActionKind,
    pub targets: &'a [TargetSpec],
    pub name: Option<&'a str>,
    pub frame: Option<RefFrame>,
    pub duration: Option<f64>,
    pub start: Option<StartRule>,
    pub delay: Option<f64>,
    pub easing: Option<Easing>,
    pub reversed: bool,
}

/// 在段落最後加入一筆動作。第一次被帶動的目標以目前模型位置作為
/// 段落起始姿態（與桌面版錄製相同）。
pub fn action_add(session: &mut Session, a: ActionAdd<'_>) -> Result<String, ApiError> {
    let Some(mut clip) = session.doc.anim_clip(a.clip_id).cloned() else {
        return Err(not_found(a.clip_id));
    };
    match a.motion {
        ActionKind::Path(_) => {
            return Err(ApiError::new(Code::Schema, "沿路徑移動要用 anim_path_add（之後版本），這裡支援 move、rotate、scale、pose、dwell")
                .with_field("motion"));
        }
        ActionKind::Group { .. } => {
            return Err(ApiError::new(Code::Schema, "合併動作要用 anim_group，不能直接加入").with_field("motion"));
        }
        _ => {}
    }
    let is_dwell = matches!(a.motion, ActionKind::Dwell);
    let is_pose = matches!(a.motion, ActionKind::Pose { .. });
    let targets: Vec<AnimTarget> = a.targets.iter().map(TargetSpec::target).collect();
    if targets.is_empty() && !is_dwell && !is_pose {
        return Err(ApiError::new(Code::Schema, "動作至少要有一個目標").with_field("targets"));
    }
    let duration = a.duration.unwrap_or(1.0);
    if !duration.is_finite() || duration <= 0.0 {
        return Err(ApiError::new(Code::Schema, "時長 duration 必須大於 0 秒").with_field("duration"));
    }
    let delay = a.delay.unwrap_or(0.0);
    if !delay.is_finite() || delay < 0.0 {
        return Err(ApiError::new(Code::Schema, "延遲 delay 必須大於等於 0 秒").with_field("delay"));
    }
    let action = AnimAction {
        id: doc::new_id("act"),
        name: a.name.map(|s| s.trim().to_owned()).unwrap_or_default(),
        targets,
        frame: a.frame.unwrap_or_default(),
        kind: a.motion.clone(),
        duration,
        start: a.start.unwrap_or_default(),
        delay,
        easing: a.easing.unwrap_or_default(),
        disabled: false,
        reversed: a.reversed,
    };
    // 目標要存在於場景（節點任何深度、組裝實例）
    let scene = session.doc.anim_scene_nodes();
    for t in action.all_targets() {
        if !scene.nodes.contains_key(&t) {
            let what = match &t {
                AnimTarget::Node { id } => format!("找不到動畫目標物件：{id}"),
                AnimTarget::Instance { assembly_id, instance_id } => {
                    format!("找不到組裝實例：{assembly_id} / {instance_id}")
                }
            };
            return Err(ApiError::new(Code::NotFound, what).with_hint("先用 info 查目前的 id").with_field("targets"));
        }
    }
    for t in action.all_targets() {
        if clip.start_pose(&t).is_none()
            && let Some(n) = scene.nodes.get(&t)
        {
            clip.start_poses.push(StartPose { target: t.clone(), local: n.rest_local });
        }
    }
    clip.actions.push(action);
    session.execute(Command::UpsertAnimClip { clip }).map_err(clip_err)
}

/// 把段落在 `t` 秒的姿態寫回模型位置（桌面版「設為目前位置」）。
pub fn apply_pose(session: &mut Session, clip_id: &str, t: f64) -> Result<String, ApiError> {
    if !t.is_finite() {
        return Err(ApiError::new(Code::Schema, "時間 t 必須為有限數值").with_field("t"));
    }
    if session.doc.anim_clip(clip_id).is_none() {
        return Err(not_found(clip_id));
    }
    session
        .execute(Command::ApplyAnimPose { clip_id: clip_id.to_owned(), t })
        .map_err(clip_err)
}

#[cfg(test)]
mod tests {
    use crate::args::{QueryArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use serde_json::{json, Value};
    use std::path::Path;

    fn api(dir: &Path) -> Api {
        Api::new(Paths::rooted(dir).unwrap())
    }

    fn run(dir: &Path, file: &str, ops: Vec<Value>) -> ApiResult {
        api(dir).run(&RunArgs { file: file.into(), ops, out: Some("out.d123".into()), force: true, ..Default::default() })
    }

    /// 櫃體上的左門（繞門邊鉸鏈轉 90°）與第三層抽屜（接著拉出 300 mm）。
    fn cabinet(dir: &Path) -> Value {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        run(
            dir,
            "p.d123",
            vec![
                json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 400, "h": 600}, "as": "左門"}),
                json!({"op": "add_prim", "kind": "box", "params": {"w": 300, "d": 380, "h": 120}, "pos": [200, 0, 240], "as": "抽屜"}),
                json!({"op": "anim_clip_add", "name": "開門與抽屜", "as": "段"}),
                json!({"op": "anim_action_add", "clip_id": "$段", "targets": [{"id": "$左門"}],
                    "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": 90, "pivot": [10, 0, 0]},
                    "duration": 1.5, "as": "開門"}),
                json!({"op": "anim_action_add", "clip_id": "$段", "targets": [{"id": "$抽屜"}],
                    "motion": {"type": "move", "delta": [0, -300, 0]}}),
            ],
        )
        .unwrap()
    }

    fn pose(dir: &Path, clip: &str, t: f64) -> Value {
        api(dir)
            .query(&QueryArgs { file: "out.d123".into(), clip: Some(clip.into()), t: Some(t), ..Default::default() })
            .unwrap()
    }

    fn world_of<'a>(v: &'a Value, id: &str) -> &'a Value {
        v["poses"].as_array().unwrap().iter().find(|p| p["target"]["id"] == id).map(|p| &p["world"]).unwrap()
    }

    #[test]
    fn 建立段落與動作_created_可用別名_不改模型位置() {
        let dir = test_dir("anim-cabinet");
        let v = cabinet(&dir);
        let clip_id = v["aliases"]["段"][0].as_str().unwrap().to_owned();
        assert!(clip_id.starts_with("clip"));
        assert!(v["aliases"]["開門"][0].as_str().unwrap().starts_with("act"));
        let door = v["aliases"]["左門"][0].as_str().unwrap().to_owned();
        let drawer = v["aliases"]["抽屜"][0].as_str().unwrap().to_owned();

        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let doc = &loaded.session.doc;
        assert_eq!(doc.anim_clips.len(), 1);
        assert_eq!(doc.anim_clips[0].actions.len(), 2);
        assert_eq!(doc.anim_clips[0].start_poses.len(), 2);
        // 模型位置不變
        assert_eq!(doc.find(&door).unwrap().transform().p, [0.0, 0.0, 0.0]);
        assert_eq!(doc.find(&drawer).unwrap().transform().p, [200.0, 0.0, 240.0]);

        let list = api(&dir).query(&QueryArgs { file: "out.d123".into(), anim: true, ..Default::default() }).unwrap();
        let c = &list["clips"][0];
        assert_eq!(c["id"], clip_id.as_str());
        assert_eq!(c["duration"], 2.5);
        assert_eq!(c["actions"][0]["type"], "rotate");
        assert_eq!(c["actions"][0]["span"], json!({"start": 0.0, "end": 1.5}));
        assert_eq!(c["actions"][1]["span"], json!({"start": 1.5, "end": 2.5}));
        assert_eq!(c["diags"], json!([]));

        // 門轉完 90°：原點繞 (10,0) 轉到 (10,-10)
        let end = pose(&dir, &clip_id, 2.5);
        let w = world_of(&end, &door);
        assert_eq!(w["pos"], json!([10.0, -10.0, 0.0]));
        assert_eq!(w["rot_deg"][2], 90.0);
        assert_eq!(world_of(&end, &drawer)["pos"], json!([200.0, -300.0, 240.0]));
        // 門轉的期間抽屜還沒動
        let mid = pose(&dir, &clip_id, 0.75);
        assert_eq!(world_of(&mid, &door)["rot_deg"][2], 45.0);
        assert_eq!(world_of(&mid, &drawer)["pos"], json!([200.0, 0.0, 240.0]));
        assert_eq!(world_of(&pose(&dir, &clip_id, 2.0), &drawer)["pos"], json!([200.0, -150.0, 240.0]));
    }

    #[test]
    fn 設為目前位置_寫回模型() {
        let dir = test_dir("anim-apply");
        let v = cabinet(&dir);
        let clip_id = v["aliases"]["段"][0].as_str().unwrap().to_owned();
        let drawer = v["aliases"]["抽屜"][0].as_str().unwrap().to_owned();
        std::fs::rename(dir.join("out.d123"), dir.join("q.d123")).unwrap();
        run(&dir, "q.d123", vec![json!({"op": "apply_anim_pose", "clip_id": clip_id, "t": 99})]).unwrap();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let p = loaded.session.doc.find(&drawer).unwrap().transform().p;
        assert!((p[1] + 300.0).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn 錯誤_找不到段落或目標_路徑與合併要用專用指令() {
        let dir = test_dir("anim-errors");
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let base = || {
            vec![
                json!({"op": "add_prim", "kind": "box", "as": "b"}),
                json!({"op": "anim_clip_add", "name": "段", "as": "c"}),
            ]
        };
        let with = |op: Value| {
            let mut ops = base();
            ops.push(op);
            run(&dir, "p.d123", ops).unwrap_err()
        };
        let e = with(json!({"op": "anim_action_add", "clip_id": "沒有", "targets": [{"id": "$b"}], "motion": {"type": "dwell"}}));
        assert_eq!(e.code, Code::NotFound);
        let e = with(json!({"op": "anim_action_add", "clip_id": "$c", "targets": [{"id": "沒有"}], "motion": {"type": "move", "delta": [1, 0, 0]}}));
        assert_eq!(e.code, Code::NotFound);
        let e = with(json!({"op": "anim_action_add", "clip_id": "$c", "targets": [], "motion": {"type": "move", "delta": [1, 0, 0]}}));
        assert_eq!(e.code, Code::Schema);
        let e = with(json!({"op": "anim_action_add", "clip_id": "$c", "targets": [{"id": "$b"}], "motion": {"type": "move", "delta": [1, 0, 0]}, "duration": 0}));
        assert_eq!(e.code, Code::Schema);
        let e = with(json!({"op": "anim_action_add", "clip_id": "$c", "motion": {"type": "group", "children": []}}));
        assert_eq!(e.code, Code::Schema);
        let e = with(json!({"op": "anim_clip_add", "name": "  "}));
        assert_eq!(e.code, Code::Schema);
        // 停留不需要目標
        let mut ops = base();
        ops.push(json!({"op": "anim_action_add", "clip_id": "$c", "motion": {"type": "dwell"}, "duration": 0.5}));
        run(&dir, "p.d123", ops).unwrap();
        let q = api(&dir).query(&QueryArgs { file: "out.d123".into(), clip: Some("x".into()), ..Default::default() });
        assert_eq!(q.unwrap_err().code, Code::Usage);
    }
}
