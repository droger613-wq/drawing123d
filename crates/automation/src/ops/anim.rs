//! 動畫段落（0.32.0）：建立段落、加入與編輯動作、合併、反向、爆炸轉動畫，
//! 以及把某個時間的姿態設為目前位置。
//!
//! 桌面版用錄製產生動作；CLI／MCP 以等效指令直接寫入同一份段落資料，
//! 兩邊存出的 `.d123` 完全相同。每個函式只依文件內容規劃出一筆 `Command`
//! （單步復原），CLI 用 `exec` 執行，桌面與網頁版用同一批函式再經 `App::exec`。段落與動作都不改模型位置（`apply_anim_pose`
//! 例外，它就是把姿態寫回模型）。

use crate::{ApiError, Code};
use geom::anim::edit;
use geom::anim::{
    ActionKind, AnimAction, AnimClip, AnimScene, AnimTarget, Easing, LoopMode, PlaySettings,
    RefFrame, StartPose, StartRule,
};
use serde::Deserialize;
use doc::Doc;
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

/// 執行由下面各函式規劃好的指令（CLI／MCP 用；桌面版走 `App::exec`）。
pub fn exec(session: &mut Session, cmd: Result<Command, ApiError>) -> Result<String, ApiError> {
    session.execute(cmd?).map_err(|e| ApiError::new(Code::Op, e))
}

/// 同 `exec`，並把注意事項接在訊息後面。
pub fn exec_noted(session: &mut Session, planned: Result<(Command, Vec<String>), ApiError>) -> Result<String, ApiError> {
    let (cmd, notes) = planned?;
    let mut msg = exec(session, Ok(cmd))?;
    for n in notes {
        msg.push_str("；注意：");
        msg.push_str(&n);
    }
    Ok(msg)
}

fn not_found(clip_id: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("找不到動畫段落：{clip_id}")).with_hint("先用 query --anim 查目前的段落 id")
}

/// 建立一個空的動畫段落。`created` 會帶新的段落 id，可用 `as` 綁別名。
pub fn clip_add(
    _doc: &Doc,
    name: &str,
    loop_mode: Option<LoopMode>,
    export_repeats: Option<u32>,
) -> Result<Command, ApiError> {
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
    Ok(Command::UpsertAnimClip { clip })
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
pub fn action_add(doc: &Doc, a: ActionAdd<'_>) -> Result<Command, ApiError> {
    let Some(mut clip) = doc.anim_clip(a.clip_id).cloned() else {
        return Err(not_found(a.clip_id));
    };
    check_motion(a.motion)?;
    let targets: Vec<AnimTarget> = a.targets.iter().map(TargetSpec::target).collect();
    check_targets_needed(a.motion, &targets)?;
    let duration = a.duration.unwrap_or(1.0);
    check_duration(duration)?;
    let delay = a.delay.unwrap_or(0.0);
    check_delay(delay)?;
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
    let scene = doc.anim_scene_nodes();
    check_exists(&scene, &action)?;
    clip.actions.push(action);
    sync_start_poses(&mut clip, &scene);
    Ok(Command::UpsertAnimClip { clip })
}

fn check_motion(kind: &ActionKind) -> Result<(), ApiError> {
    match kind {
        ActionKind::Path(_) => Err(ApiError::new(
            Code::Schema,
            "沿路徑移動要用 anim_path_add（之後版本），這裡支援 move、rotate、scale、pose、dwell",
        )
        .with_field("motion")),
        ActionKind::Group { .. } => {
            Err(ApiError::new(Code::Schema, "合併動作要用 anim_group，不能直接加入").with_field("motion"))
        }
        _ => Ok(()),
    }
}

fn check_targets_needed(kind: &ActionKind, targets: &[AnimTarget]) -> Result<(), ApiError> {
    let free = matches!(kind, ActionKind::Dwell | ActionKind::Pose { .. } | ActionKind::Group { .. });
    if targets.is_empty() && !free {
        return Err(ApiError::new(Code::Schema, "動作至少要有一個目標").with_field("targets"));
    }
    Ok(())
}

fn check_duration(d: f64) -> Result<(), ApiError> {
    if !d.is_finite() || d <= 0.0 {
        return Err(ApiError::new(Code::Schema, "時長 duration 必須大於 0 秒").with_field("duration"));
    }
    Ok(())
}

fn check_delay(d: f64) -> Result<(), ApiError> {
    if !d.is_finite() || d < 0.0 {
        return Err(ApiError::new(Code::Schema, "延遲 delay 必須大於等於 0 秒").with_field("delay"));
    }
    Ok(())
}

/// 目標要存在於場景（節點任何深度、組裝實例）。
fn check_exists(scene: &AnimScene, action: &AnimAction) -> Result<(), ApiError> {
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
    Ok(())
}

/// 段落內所有動作（含暫停的）用到的目標。
fn used_targets(clip: &AnimClip) -> Vec<AnimTarget> {
    let mut out: Vec<AnimTarget> = Vec::new();
    for a in &clip.actions {
        for t in a.all_targets() {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// 新用到的目標以目前模型位置補起始姿態；不再用到的移除。
fn sync_start_poses(clip: &mut AnimClip, scene: &AnimScene) {
    let used = used_targets(clip);
    clip.start_poses.retain(|p| used.contains(&p.target));
    for t in used {
        if clip.start_pose(&t).is_none()
            && let Some(n) = scene.nodes.get(&t)
        {
            clip.start_poses.push(StartPose { target: t, local: n.rest_local });
        }
    }
}

fn get_clip(doc: &Doc, clip_id: &str) -> Result<AnimClip, ApiError> {
    doc.anim_clip(clip_id).cloned().ok_or_else(|| not_found(clip_id))
}

fn action_not_found(clip: &AnimClip, id: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("動畫「{}」裡找不到動作：{id}", clip.name))
        .with_hint("先用 query --anim 查動作 id")
        .with_field("action_id")
}

fn path_of(clip: &AnimClip, id: &str) -> Result<Vec<usize>, ApiError> {
    edit::action_path(&clip.actions, id).ok_or_else(|| action_not_found(clip, id))
}

/// 多筆動作要在同一層且連續；回傳 (所在層路徑, 起訖範圍)。
fn sibling_range(clip: &AnimClip, ids: &[String]) -> Result<(Vec<usize>, std::ops::Range<usize>), ApiError> {
    if ids.is_empty() {
        return Err(ApiError::new(Code::Schema, "至少要指定一筆動作").with_field("action_ids"));
    }
    let mut prefix: Option<Vec<usize>> = None;
    let mut idx = Vec::new();
    for id in ids {
        let mut p = path_of(clip, id)?;
        let i = p.pop().unwrap_or(0);
        match &prefix {
            None => prefix = Some(p),
            Some(q) if *q != p => {
                return Err(ApiError::new(Code::Op, "這些動作不在同一層，不能一起處理").with_field("action_ids"));
            }
            _ => {}
        }
        idx.push(i);
    }
    idx.sort_unstable();
    idx.dedup();
    if idx.len() != ids.len() || idx.windows(2).any(|w| w[1] != w[0] + 1) {
        return Err(ApiError::new(Code::Op, "要處理的動作必須是同一層連續的幾筆，且不重複").with_field("action_ids"));
    }
    Ok((prefix.unwrap_or_default(), idx[0]..idx[idx.len() - 1] + 1))
}

fn commit(doc: &Doc, mut clip: AnimClip) -> Result<Command, ApiError> {
    let scene = doc.anim_scene_nodes();
    sync_start_poses(&mut clip, &scene);
    Ok(Command::UpsertAnimClip { clip })
}

/// `anim_action_edit` 的欄位；沒給的不變。
pub struct ActionEdit<'a> {
    pub clip_id: &'a str,
    pub action_id: &'a str,
    pub name: Option<&'a str>,
    pub targets: Option<&'a [TargetSpec]>,
    pub motion: Option<&'a ActionKind>,
    pub frame: Option<RefFrame>,
    pub duration: Option<f64>,
    pub start: Option<StartRule>,
    pub delay: Option<f64>,
    pub easing: Option<Easing>,
    pub reversed: Option<bool>,
    pub disabled: Option<bool>,
}

/// 修改一筆動作（含合併動作裡的子動作）。也用來重新指定失效的目標或暫停動作。
pub fn action_edit(doc: &Doc, e: ActionEdit<'_>) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, e.clip_id)?;
    let path = path_of(&clip, e.action_id)?;
    let a = edit::action_at_mut(&mut clip.actions, &path).expect("path checked");
    let is_group = matches!(a.kind, ActionKind::Group { .. });
    if let Some(m) = e.motion {
        if is_group {
            return Err(ApiError::new(Code::Op, "合併動作沒有自己的移動內容，請改子動作").with_field("motion"));
        }
        check_motion(m)?;
        a.kind = m.clone();
    }
    if let Some(n) = e.name {
        a.name = n.trim().to_owned();
    }
    if let Some(ts) = e.targets {
        if is_group {
            return Err(ApiError::new(Code::Op, "合併動作沒有自己的目標，請改子動作").with_field("targets"));
        }
        a.targets = ts.iter().map(TargetSpec::target).collect();
    }
    if let Some(f) = e.frame {
        a.frame = f;
    }
    if let Some(d) = e.duration {
        if is_group {
            return Err(ApiError::new(Code::Op, "合併動作的時長由子動作決定").with_field("duration"));
        }
        check_duration(d)?;
        a.duration = d;
    }
    if let Some(st) = e.start {
        a.start = st;
    }
    if let Some(d) = e.delay {
        check_delay(d)?;
        a.delay = d;
    }
    if let Some(x) = e.easing {
        a.easing = x;
    }
    if let Some(r) = e.reversed {
        a.reversed = r;
    }
    if let Some(d) = e.disabled {
        a.disabled = d;
    }
    check_targets_needed(&a.kind, &a.targets)?;
    let a = a.clone();
    let scene = doc.anim_scene_nodes();
    if e.targets.is_some() || e.motion.is_some() {
        check_exists(&scene, &a)?;
    }
    commit(doc, clip)
}

/// 用整筆動作取代同 id 的動作（桌面版編輯面板用）：檢查數值與目標，補起始姿態。
pub fn replace_action(doc: &Doc, clip_id: &str, action: AnimAction) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    let path = path_of(&clip, &action.id)?;
    if !matches!(action.kind, ActionKind::Group { .. }) {
        check_duration(action.duration)?;
    }
    check_delay(action.delay)?;
    check_targets_needed(&action.kind, &action.targets)?;
    check_exists(&doc.anim_scene_nodes(), &action)?;
    *edit::action_at_mut(&mut clip.actions, &path).expect("path checked") = action;
    commit(doc, clip)
}

/// 刪除動作（可多筆、可在合併動作裡）。
pub fn action_delete(doc: &Doc, clip_id: &str, ids: &[String]) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    if ids.is_empty() {
        return Err(ApiError::new(Code::Schema, "至少要指定一筆動作").with_field("action_ids"));
    }
    for id in ids {
        let mut p = path_of(&clip, id)?;
        let i = p.pop().unwrap_or(0);
        if let Some(l) = edit::list_at_mut(&mut clip.actions, &p) {
            l.remove(i);
        }
    }
    commit(doc, clip)
}

/// 調整動作順序：移到同一層的 `index`（0 起算，超過就放最後）。
pub fn action_move(doc: &Doc, clip_id: &str, id: &str, index: usize) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    let mut p = path_of(&clip, id)?;
    let i = p.pop().unwrap_or(0);
    let l = edit::list_at_mut(&mut clip.actions, &p).expect("path checked");
    let a = l.remove(i);
    let to = index.min(l.len());
    l.insert(to, a);
    commit(doc, clip)
}

/// 反向：一筆就翻轉它的反向旗標；同一層連續多筆就整串倒過來（順序與時間鏡射）。
pub fn action_reverse(doc: &Doc, clip_id: &str, ids: &[String]) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    let (prefix, range) = sibling_range(&clip, ids)?;
    let l = edit::list_at_mut(&mut clip.actions, &prefix).expect("path checked");
    if range.len() == 1 {
        l[range.start].reversed = !l[range.start].reversed;
    } else {
        let first = (l[range.start].start, l[range.start].delay);
        let mut rev = edit::reverse_list(&l[range.clone()]);
        if let Some(r) = rev.first_mut() {
            r.start = first.0;
            r.delay += first.1;
        }
        l.splice(range, rev);
    }
    commit(doc, clip)
}

/// 複製動作並貼到段落最後（可另指定段落與新目標）。新動作與子動作都換新 id。
pub fn action_copy(
    doc: &Doc,
    clip_id: &str,
    ids: &[String],
    to_clip_id: Option<&str>,
    targets: Option<&[TargetSpec]>,
) -> Result<Command, ApiError> {
    let src = get_clip(doc, clip_id)?;
    let (prefix, range) = sibling_range(&src, ids)?;
    let mut src_actions = src.actions.clone();
    let list = edit::list_at_mut(&mut src_actions, &prefix).expect("path checked");
    let mut copies = edit::copy_actions(&list[range], &mut || doc::new_id("act"));
    if let Some(ts) = targets {
        let ts: Vec<AnimTarget> = ts.iter().map(TargetSpec::target).collect();
        if ts.is_empty() {
            return Err(ApiError::new(Code::Schema, "新目標不能是空的").with_field("targets"));
        }
        fn retarget(list: &mut [AnimAction], ts: &[AnimTarget]) {
            for a in list {
                match &mut a.kind {
                    ActionKind::Group { children } => retarget(children, ts),
                    ActionKind::Pose { .. } => {}
                    _ => a.targets = ts.to_vec(),
                }
            }
        }
        retarget(&mut copies, &ts);
    }
    let mut dst = match to_clip_id {
        Some(id) if id != clip_id => get_clip(doc, id)?,
        _ => src,
    };
    let scene = doc.anim_scene_nodes();
    for a in &copies {
        check_exists(&scene, a)?;
    }
    dst.actions.extend(copies);
    commit(doc, dst)
}

/// 把同一層連續的幾筆動作合併成一個合併動作。
pub fn group(doc: &Doc, clip_id: &str, ids: &[String], name: Option<&str>) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    let (prefix, range) = sibling_range(&clip, ids)?;
    let l = edit::list_at_mut(&mut clip.actions, &prefix).expect("path checked");
    edit::group(l, range, doc::new_id("act"), name.map(|s| s.trim().to_owned()).unwrap_or_default());
    commit(doc, clip)
}

/// 解除合併動作，子動作放回原位置。
pub fn ungroup(doc: &Doc, clip_id: &str, id: &str) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    let mut p = path_of(&clip, id)?;
    let i = p.pop().unwrap_or(0);
    let l = edit::list_at_mut(&mut clip.actions, &p).expect("path checked");
    if !edit::ungroup(l, i) {
        return Err(ApiError::new(Code::Op, "這筆不是合併動作").with_field("action_id"));
    }
    commit(doc, clip)
}

/// 改段落名稱。
pub fn clip_rename(doc: &Doc, clip_id: &str, name: &str) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    if name.trim().is_empty() {
        return Err(ApiError::new(Code::Schema, "動畫段落需要名稱").with_field("name"));
    }
    clip.name = name.trim().to_owned();
    Ok(Command::UpsertAnimClip { clip })
}

/// 改段落播放設定（循環方式、匯出重複次數）。
pub fn clip_play(
    doc: &Doc,
    clip_id: &str,
    loop_mode: Option<LoopMode>,
    export_repeats: Option<u32>,
) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    if export_repeats == Some(0) {
        return Err(ApiError::new(Code::Schema, "export_repeats 必須大於 0").with_field("export_repeats"));
    }
    if let Some(l) = loop_mode {
        clip.play.loop_mode = l;
    }
    if let Some(r) = export_repeats {
        clip.play.export_repeats = r;
    }
    Ok(Command::UpsertAnimClip { clip })
}

fn copy_name(name: &str, suffix: &str) -> String {
    format!("{name}{suffix}")
}

/// 複製整個段落（動作換新 id）。改副本不影響原段。
pub fn clip_copy(doc: &Doc, clip_id: &str, name: Option<&str>) -> Result<Command, ApiError> {
    let clip = get_clip(doc, clip_id)?;
    let name = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| copy_name(&clip.name, "（副本）"));
    let copy = edit::copy_clip(&clip, doc::new_id("clip"), name, &mut || doc::new_id("act"));
    Ok(Command::UpsertAnimClip { clip: copy })
}

/// 刪除段落。
pub fn clip_delete(doc: &Doc, clip_id: &str) -> Result<Command, ApiError> {
    get_clip(doc, clip_id)?;
    Ok(Command::DeleteAnimClip { id: clip_id.to_owned() })
}

/// 調整段落順序（0 起算）。
pub fn clip_reorder(doc: &Doc, clip_id: &str, index: usize) -> Result<Command, ApiError> {
    get_clip(doc, clip_id)?;
    Ok(Command::MoveAnimClip { id: clip_id.to_owned(), index })
}

/// 建立反向段落（開門→關門）：從原段末姿態開始，時間對應 `T − t`。
pub fn clip_reverse(doc: &Doc, clip_id: &str, name: Option<&str>) -> Result<(Command, Vec<String>), ApiError> {
    let clip = get_clip(doc, clip_id)?;
    let scene = doc.anim_scene_nodes();
    let (mut rev, diags) = edit::reverse_clip(&scene, &clip);
    rev.id = doc::new_id("clip");
    rev.name = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| copy_name(&clip.name, "（反向）"));
    rev.actions = edit::copy_actions(&rev.actions, &mut || doc::new_id("act"));
    let notes = diags
        .into_iter()
        .map(|d| format!("動作 {} 和 {} 在同一物件上同時進行，反向只能近似", d.detail, d.action_id.unwrap_or_default()))
        .collect();
    Ok((Command::UpsertAnimClip { clip: rev }, notes))
}

/// 更新動畫起始姿態：段落用到的物件改以目前模型位置為起點（整櫃移位後用）。
pub fn clip_update_start(doc: &Doc, clip_id: &str) -> Result<Command, ApiError> {
    let mut clip = get_clip(doc, clip_id)?;
    let scene = doc.anim_scene_nodes();
    clip.start_poses.clear();
    sync_start_poses(&mut clip, &scene);
    Ok(Command::UpsertAnimClip { clip })
}

/// 爆炸圖轉動畫的欄位。
pub struct FromExplode<'a> {
    pub percent: Option<f64>,
    pub duration: Option<f64>,
    pub clip_id: Option<&'a str>,
    pub name: Option<&'a str>,
    pub action_id: Option<&'a str>,
}

/// 爆炸圖轉動畫：依文件目前的爆炸設定（方向、距離覆寫、參與對象）產生一筆
/// 「每件平行移動」的姿態動作。不改文件的爆炸百分比。
/// - 沒給 `clip_id`：建新段落。
/// - 給 `action_id`：重新產生那筆動作（保留 id、名稱與時間，百分比沒給就沿用）。
pub fn from_explode(doc: &Doc, x: FromExplode<'_>) -> Result<Command, ApiError> {
    let mut clip = match x.clip_id {
        Some(id) => get_clip(doc, id)?,
        None => {
            if x.action_id.is_some() {
                return Err(ApiError::new(Code::Usage, "重新產生要同時給 clip_id 與 action_id").with_field("clip_id"));
            }
            AnimClip {
                id: doc::new_id("clip"),
                name: x.name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| "爆炸".to_owned()),
                actions: vec![],
                start_poses: vec![],
                play: Default::default(),
            }
        }
    };
    let old = match x.action_id {
        Some(id) => {
            let p = path_of(&clip, id)?;
            let a = edit::action_at_mut(&mut clip.actions, &p).expect("path checked").clone();
            if !matches!(a.kind, ActionKind::Pose { explode_percent: Some(_), .. }) {
                return Err(ApiError::new(Code::Op, "這筆動作不是由爆炸圖產生的").with_field("action_id"));
            }
            Some((p, a))
        }
        None => None,
    };
    let percent = x
        .percent
        .or_else(|| match old.as_ref().map(|(_, a)| &a.kind) {
            Some(ActionKind::Pose { explode_percent, .. }) => *explode_percent,
            _ => None,
        })
        .unwrap_or(100.0);
    if !percent.is_finite() || percent <= 0.0 || percent > 100.0 {
        return Err(ApiError::new(Code::Schema, "爆炸百分比要在 0 到 100 之間（不含 0）").with_field("percent"));
    }
    let offsets = doc.explode_anim_offsets(percent);
    if offsets.iter().all(|(_, v)| v.iter().all(|c| c.abs() < 1e-12)) {
        return Err(ApiError::new(Code::Op, "目前沒有會移動的爆炸對象")
            .with_hint("模型要有組裝或零件庫實例，或先用 set_explode_objects 指定物件"));
    }
    let duration = x.duration.or(old.as_ref().map(|(_, a)| a.duration)).unwrap_or(1.0);
    check_duration(duration)?;
    let name = x
        .name
        .filter(|_| x.clip_id.is_some())
        .map(|s| s.trim().to_owned())
        .or(old.as_ref().map(|(_, a)| a.name.clone()))
        .unwrap_or_else(|| format!("爆炸 {percent}%"));
    let mut a = edit::pose_from_offsets(doc::new_id("act"), name, &offsets, duration, Some(percent));
    match old {
        Some((p, o)) => {
            a.id = o.id;
            a.start = o.start;
            a.delay = o.delay;
            a.easing = o.easing;
            a.disabled = o.disabled;
            a.reversed = o.reversed;
            *edit::action_at_mut(&mut clip.actions, &p).expect("path checked") = a;
        }
        None => clip.actions.push(a),
    }
    commit(doc, clip)
}

/// 把段落在 `t` 秒的姿態寫回模型位置（桌面版「設為目前位置」）。
pub fn apply_pose(doc: &Doc, clip_id: &str, t: f64) -> Result<Command, ApiError> {
    if !t.is_finite() {
        return Err(ApiError::new(Code::Schema, "時間 t 必須為有限數值").with_field("t"));
    }
    if doc.anim_clip(clip_id).is_none() {
        return Err(not_found(clip_id));
    }
    Ok(Command::ApplyAnimPose { clip_id: clip_id.to_owned(), t })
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

    /// 在上一次的輸出上再跑一批指令（out.d123 → q.d123 → out.d123）。
    fn more(dir: &Path, ops: Vec<Value>) -> ApiResult {
        std::fs::rename(dir.join("out.d123"), dir.join("q.d123")).unwrap();
        run(dir, "q.d123", ops)
    }

    fn clip_list(dir: &Path) -> Value {
        api(dir).query(&QueryArgs { file: "out.d123".into(), anim: true, ..Default::default() }).unwrap()
    }

    fn spans(c: &Value) -> Vec<(f64, f64)> {
        c["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| (a["span"]["start"].as_f64().unwrap(), a["span"]["end"].as_f64().unwrap()))
            .collect()
    }

    fn id_of(v: &Value, alias: &str) -> String {
        v["aliases"][alias][0].as_str().unwrap().to_owned()
    }

    #[test]
    fn 規劃書例子_開門五秒與抽屜同時_下一步接續() {
        let dir = test_dir("anim-plan-5-2");
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        run(
            &dir,
            "p.d123",
            vec![
                json!({"op": "add_prim", "kind": "box", "as": "門"}),
                json!({"op": "add_prim", "kind": "box", "pos": [100, 0, 0], "as": "抽屜"}),
                json!({"op": "anim_clip_add", "name": "開櫃", "as": "c"}),
                json!({"op": "anim_action_add", "clip_id": "$c", "targets": [{"id": "$門"}],
                    "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": 90, "pivot": [0, 0, 0]}, "duration": 5}),
                json!({"op": "anim_action_add", "clip_id": "$c", "targets": [{"id": "$抽屜"}],
                    "motion": {"type": "move", "delta": [0, -300, 0]}, "start": "with_previous", "as": "拉"}),
                json!({"op": "anim_action_add", "clip_id": "$c", "motion": {"type": "dwell"}, "duration": 0.5}),
            ],
        )
        .unwrap();
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(spans(c), vec![(0.0, 5.0), (0.0, 1.0), (5.0, 5.5)]);
        assert_eq!(c["duration"], 5.5);
        // 同組延遲 1 秒 → 從第 1 秒開始，下一步仍在第 5 秒
        let clip_id = c["id"].as_str().unwrap().to_owned();
        let drawer = c["actions"][1]["id"].as_str().unwrap().to_owned();
        more(&dir, vec![json!({"op": "anim_action_edit", "clip_id": clip_id, "action_id": drawer, "delay": 1})]).unwrap();
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(spans(c), vec![(0.0, 5.0), (1.0, 2.0), (5.0, 5.5)]);
        // 抽屜改成接續 → 從第 5 秒開始
        more(&dir, vec![json!({"op": "anim_action_edit", "clip_id": clip_id, "action_id": drawer, "start": "after_previous", "delay": 0})]).unwrap();
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(spans(c), vec![(0.0, 5.0), (5.0, 6.0), (6.0, 6.5)]);
    }

    #[test]
    fn 反向段落_姿態等於原段_t_減() {
        let dir = test_dir("anim-reverse-clip");
        let v = cabinet(&dir);
        let clip_id = id_of(&v, "段");
        let door = id_of(&v, "左門");
        let drawer = id_of(&v, "抽屜");
        let v = more(&dir, vec![json!({"op": "anim_clip_reverse", "clip_id": clip_id, "as": "關"})]).unwrap();
        let rev = id_of(&v, "關");
        let list = clip_list(&dir);
        assert_eq!(list["clips"][1]["name"], "開門與抽屜（反向）");
        assert_eq!(list["clips"][1]["duration"], 2.5);
        for t in [0.0, 0.3, 0.75, 1.0, 1.6, 2.2, 2.5] {
            let a = pose(&dir, &rev, t);
            let b = pose(&dir, &clip_id, 2.5 - t);
            for id in [&door, &drawer] {
                let (pa, pb) = (&world_of(&a, id)["matrix"], &world_of(&b, id)["matrix"]);
                for k in 0..16 {
                    let d = pa[k].as_f64().unwrap() - pb[k].as_f64().unwrap();
                    assert!(d.abs() < 1e-9, "t={t} {id} k={k}: {pa} vs {pb}");
                }
            }
        }
    }

    #[test]
    fn 合併解除_反向_調序_刪除_都是單步復原() {
        let dir = test_dir("anim-edit-ops");
        let v = cabinet(&dir);
        let clip_id = id_of(&v, "段");
        let open = id_of(&v, "開門");
        let c = &clip_list(&dir)["clips"][0];
        let pull = c["actions"][1]["id"].as_str().unwrap().to_owned();
        let before = spans(c);

        // 合併後整體時間不變
        let v = more(&dir, vec![json!({"op": "anim_group", "clip_id": clip_id, "action_ids": [open, pull], "name": "開櫃", "as": "g"})]).unwrap();
        let g = id_of(&v, "g");
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(c["actions"].as_array().unwrap().len(), 1);
        assert_eq!(c["actions"][0]["type"], "group");
        assert_eq!(c["duration"], 2.5);
        // 子動作也能改
        more(&dir, vec![json!({"op": "anim_action_edit", "clip_id": clip_id, "action_id": pull, "duration": 2})]).unwrap();
        assert_eq!(clip_list(&dir)["clips"][0]["duration"], 3.5);
        // 解除合併 → 回到兩筆
        more(&dir, vec![json!({"op": "anim_ungroup", "clip_id": clip_id, "action_id": g})]).unwrap();
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(spans(c), vec![(0.0, 1.5), (1.5, 3.5)]);

        // 一筆反向：翻轉旗標
        more(&dir, vec![json!({"op": "anim_action_reverse", "clip_id": clip_id, "action_ids": [open]})]).unwrap();
        assert_eq!(clip_list(&dir)["clips"][0]["actions"][0]["reversed"], true);
        // 兩筆整串反向：順序倒過來
        more(&dir, vec![json!({"op": "anim_action_reverse", "clip_id": clip_id, "action_ids": [open, pull]})]).unwrap();
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(c["actions"][0]["id"], pull.as_str());
        assert_eq!(c["actions"][0]["reversed"], true);
        assert_eq!(c["actions"][1]["reversed"], false);
        assert_eq!(spans(c), vec![(0.0, 2.0), (2.0, 3.5)]);

        // 調序
        more(&dir, vec![json!({"op": "anim_action_move", "clip_id": clip_id, "action_id": open, "index": 0})]).unwrap();
        assert_eq!(clip_list(&dir)["clips"][0]["actions"][0]["id"], open.as_str());

        // 刪除一筆，接著復原：每個指令都是一步
        more(
            &dir,
            vec![
                json!({"op": "anim_action_delete", "clip_id": clip_id, "action_ids": [pull]}),
                json!({"op": "undo"}),
            ],
        )
        .unwrap();
        assert_eq!(clip_list(&dir)["clips"][0]["actions"].as_array().unwrap().len(), 2);
        more(&dir, vec![json!({"op": "anim_action_delete", "clip_id": clip_id, "action_ids": [pull]})]).unwrap();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        // 抽屜不再用到，起始姿態移除
        assert_eq!(loaded.session.doc.anim_clips[0].start_poses.len(), 1);
        assert_eq!(before, vec![(0.0, 1.5), (1.5, 2.5)]);

        // 不連續或不同層的不能一起處理
        let e = more(&dir, vec![json!({"op": "anim_group", "clip_id": clip_id, "action_ids": [open, "沒有"]})]).unwrap_err();
        assert_eq!(e.code, Code::NotFound);
    }

    #[test]
    fn 段落改名複製刪除排序_副本獨立() {
        let dir = test_dir("anim-clip-ops");
        let v = cabinet(&dir);
        let clip_id = id_of(&v, "段");
        let open = id_of(&v, "開門");
        let v = more(
            &dir,
            vec![
                json!({"op": "anim_clip_rename", "clip_id": clip_id, "name": "開櫃"}),
                json!({"op": "anim_clip_copy", "clip_id": clip_id, "as": "副"}),
                json!({"op": "anim_clip_play", "clip_id": clip_id, "loop_mode": "ping_pong", "export_repeats": 3}),
            ],
        )
        .unwrap();
        let copy = id_of(&v, "副");
        let list = clip_list(&dir);
        assert_eq!(list["clips"][0]["name"], "開櫃");
        assert_eq!(list["clips"][0]["loop_mode"], "ping_pong");
        assert_eq!(list["clips"][0]["export_repeats"], 3);
        assert_eq!(list["clips"][1]["name"], "開櫃（副本）");
        let copy_open = list["clips"][1]["actions"][0]["id"].as_str().unwrap().to_owned();
        assert_ne!(copy_open, open);
        // 改副本不影響原段
        more(&dir, vec![json!({"op": "anim_action_edit", "clip_id": copy, "action_id": copy_open, "duration": 4})]).unwrap();
        let list = clip_list(&dir);
        assert_eq!(list["clips"][0]["duration"], 2.5);
        assert_eq!(list["clips"][1]["duration"], 5.0);
        // 排序、刪除
        more(&dir, vec![json!({"op": "anim_clip_reorder", "clip_id": copy, "index": 0})]).unwrap();
        assert_eq!(clip_list(&dir)["clips"][0]["id"], copy.as_str());
        more(&dir, vec![json!({"op": "anim_clip_delete", "clip_id": copy})]).unwrap();
        let list = clip_list(&dir);
        assert_eq!(list["clips"].as_array().unwrap().len(), 1);
        assert_eq!(list["clips"][0]["id"], clip_id.as_str());
    }

    #[test]
    fn 複製動作到另一個物件_與整櫃移位後更新起始姿態() {
        let dir = test_dir("anim-copy-start");
        let v = cabinet(&dir);
        let clip_id = id_of(&v, "段");
        let open = id_of(&v, "開門");
        let drawer = id_of(&v, "抽屜");
        let v = more(
            &dir,
            vec![
                json!({"op": "add_prim", "kind": "box", "pos": [500, 0, 0], "as": "右門"}),
                json!({"op": "anim_action_copy", "clip_id": clip_id, "action_ids": [open], "targets": [{"id": "$右門"}]}),
            ],
        )
        .unwrap();
        let right = id_of(&v, "右門");
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(c["actions"].as_array().unwrap().len(), 3);
        assert_eq!(c["actions"][2]["targets"][0]["id"], right.as_str());

        // 抽屜移到別處，起始姿態還是舊的；更新後從新位置開始
        more(&dir, vec![json!({"op": "translate", "ids": [drawer], "delta": [0, 0, 100]})]).unwrap();
        assert_eq!(world_of(&pose(&dir, &clip_id, 0.0), &drawer)["pos"], json!([200.0, 0.0, 240.0]));
        more(&dir, vec![json!({"op": "anim_clip_update_start", "clip_id": clip_id})]).unwrap();
        assert_eq!(world_of(&pose(&dir, &clip_id, 0.0), &drawer)["pos"], json!([200.0, 0.0, 340.0]));
        assert_eq!(world_of(&pose(&dir, &clip_id, 2.5), &drawer)["pos"], json!([200.0, -300.0, 340.0]));
    }

    #[test]
    fn 爆炸轉動畫_與爆炸顯示一致_可重新產生() {
        let dir = test_dir("anim-explode");
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let v = run(
            &dir,
            "p.d123",
            vec![
                json!({"op": "add_prim", "kind": "box", "pos": [-200, 0, 0], "as": "a"}),
                json!({"op": "add_prim", "kind": "box", "pos": [0, 150, 0], "as": "b"}),
                json!({"op": "add_prim", "kind": "box", "pos": [300, 0, 80], "as": "c"}),
                json!({"op": "set_explode_objects", "ids": ["$a", "$b", "$c"], "percent": 0}),
                json!({"op": "anim_from_explode", "percent": 100, "duration": 2, "as": "爆"}),
            ],
        )
        .unwrap();
        let clip_id = id_of(&v, "爆");
        let check = |dir: &Path, pairs: &[(f64, f64)]| {
            let loaded = project::load(&Paths::rooted(dir).unwrap(), "out.d123").unwrap();
            let doc = &loaded.session.doc;
            assert_eq!(doc.explode_percent, 0.0, "不改文件的爆炸百分比");
            for &(t, percent) in pairs {
                let (scene, poses, diags) = doc.anim_pose(&clip_id, t).unwrap();
                assert!(diags.is_empty(), "{diags:?}");
                let posed = doc.flatten_posed(true, &scene, &poses);
                let shown = doc.flatten_display_at(true, percent);
                assert_eq!(posed.len(), shown.len());
                for (a, b) in posed.iter().zip(&shown) {
                    assert_eq!(a.id, b.id);
                    let (ma, mb) = (a.world.to_cols_array(), b.world.to_cols_array());
                    for k in 0..16 {
                        assert!((ma[k] - mb[k]).abs() < 1e-9, "t={t} {}: {ma:?} vs {mb:?}", a.id);
                    }
                }
            }
        };
        // 漸快漸慢在一半時間剛好走一半
        check(&dir, &[(0.0, 0.0), (1.0, 50.0), (2.0, 100.0)]);
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(c["name"], "爆炸");
        assert_eq!(c["actions"][0]["motion"]["explode_percent"], 100.0);
        let act = c["actions"][0]["id"].as_str().unwrap().to_owned();
        // 重新產生成 50%，保留 id 與時間
        more(&dir, vec![json!({"op": "anim_from_explode", "clip_id": clip_id, "action_id": act, "percent": 50})]).unwrap();
        let c = &clip_list(&dir)["clips"][0];
        assert_eq!(c["actions"][0]["id"], act.as_str());
        assert_eq!(c["duration"], 2.0);
        check(&dir, &[(0.0, 0.0), (2.0, 50.0)]);
        // 沒有爆炸對象時說明原因
        project::save(&session::Session::default(), &dir.join("e.d123")).unwrap();
        let e = run(&dir, "e.d123", vec![json!({"op": "anim_from_explode"})]).unwrap_err();
        assert_eq!(e.code, Code::Op);
    }
}
