//! 螺紋孔與命名螺紋孔規格操作：`add_hole_spec`、`update_hole_spec`、
//! `delete_hole_spec`、`add_hole`、`delete_hole`、`set_hole_spec`、
//! `replace_hole_spec`。
//!
//! HoleSpec 是螺紋專用（V0.21）：`preset` 給內建規格代號
//! （與實體螺紋共用同一份預設表：M3–M20 粗牙、Tr8/Tr10/Tr12/
//! Tr16/Tr20 梯形牙、#8-32 等 UNC／UNF，info 的 thread_presets
//! 揭露全表）自動帶攻牙底孔徑、螺距與牙型，
//! `diameter`／`pitch`／`thread` 可覆寫；不用 preset 就是客製規格
//! （孔徑／螺距／名稱自填）。切削切真螺旋牙型（底孔為小徑、牙溝
//! 切到公稱徑；牙型 `profile`（"triangle"／"trapezoid"）與旋向
//! `left_hand` 與實體螺紋對齊，上下導角不適用螺孔（入口倒角用
//! countersink）；圈數上限預設自動（依需要牙長÷螺距算建議圈數，
//! 貫穿用估計宿主厚度、盲孔用深度），`max_turns` 可自訂上限
//! （實際切削 = min(需要圈數, 上限)；估不出厚度且未自訂時
//! 退回 160 圈）；螺距未知或參數不合退回底孔，info 的
//! hole_specs.thread_profile 揭露 modeled／tap_drill_only）。
//! 孔是 host-local：只影響打孔的那個宿主——一般實體（`solid_id`，
//! 不必先變零件）、Instance 節點（`instance_id`）、或組裝實例
//! （再加 `assembly_id`），二選一；位置／方向是宿主局部座標
//! （`direction` 是打孔面外法線）。深度逐顆選：`through: true`
//! 貫穿、`depth` 盲孔深，兩者都省略用規格深度（舊腳本行為）。
//! 規格共用：改規格內容或批次換規格，一次影響全部引用它的孔。
//!
//! 執行路徑：孔切削在 flatten 時包成 `Geom::Bool` Cut（刀具圓柱的
//! 半徑／長度與擺放矩陣都進 `geom_key`），所以孔／規格變更不會被
//! `preview_geoms_for` 的去重濾掉——`add_hole`、`delete_hole`、
//! `set_hole_spec`、`replace_hole_spec`、`update_hole_spec` 走
//! `run_checked`，核心先驗算切削後的幾何，失敗不留殘留（隱藏中的
//! 實例不在 preview 的 flatten 內，其切削要等顯示／query 時才驗算）。
//! `add_hole_spec`／`delete_hole_spec` 不改幾何，直接 `execute`。
//!
//! 前置檢查：id 存在性（`NotFound`＋hint）、數值範圍（`Schema`）；
//! 規格內容的細部規則（沉孔直徑須大於孔徑等）與被引用不能刪，
//! 透傳 session／doc 的中文訊息（`Op`）。

use super::{check_name, require_hole, require_hole_target, require_spec, run_checked};
use crate::{ApiError, Code, Kernel};
use doc::{HoleCountersink, HoleDepth, ThreadProfile};
use serde::Deserialize;
use session::{Command, HoleSpecScope, Session};

/// 沉孔／埋頭的 JSON 形式：`conical` 省略為平底沉孔，`true` 為錐形埋頭。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountersinkSpec {
    pub diameter: f64,
    pub depth: f64,
    #[serde(default)]
    pub conical: bool,
}

impl CountersinkSpec {
    fn to_doc(self) -> HoleCountersink {
        HoleCountersink { diameter: self.diameter, depth: self.depth, conical: self.conical }
    }
}

/// `replace_hole_spec` 的範圍：省略＝全檔案；給物件＝只改該宿主
/// 內的孔（`solid_id` 一般實體，或 `instance_id` Instance 節點、
/// 組裝實例再加 `assembly_id`，與其他孔操作的慣例一致）。
/// 巢狀的 id 一樣可以用 `$別名`。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeSpec {
    #[serde(default)]
    pub solid_id: Option<String>,
    #[serde(default)]
    pub assembly_id: Option<String>,
    #[serde(default)]
    pub instance_id: Option<String>,
}

/// 規格欄位的 automation 層檢查：名稱非空、底孔徑／螺距／孔深／沉孔
/// 尺寸為大於 0 的有限數值。回傳去除頭尾空白的名稱。
fn check_spec(
    name: &str,
    diameter: f64,
    pitch: Option<f64>,
    depth: Option<f64>,
    countersink: Option<CountersinkSpec>,
    max_turns: Option<f64>,
) -> Result<String, ApiError> {
    let name = check_name(name, "孔規格")?;
    if !diameter.is_finite() || diameter <= 0.0 {
        return Err(ApiError::new(Code::Schema, "底孔徑 diameter 必須是大於 0 的有限數值（mm）"));
    }
    if pitch.is_some_and(|p| !p.is_finite() || p <= 0.0) {
        return Err(ApiError::new(Code::Schema, "螺距 pitch 必須是大於 0 的有限數值（mm）"));
    }
    if depth.is_some_and(|d| !d.is_finite() || d <= 0.0) {
        return Err(ApiError::new(Code::Schema, "孔深 depth 必須是大於 0 的有限數值（mm）；省略表示貫穿"));
    }
    if max_turns.is_some_and(|t| !t.is_finite() || t <= 0.0) {
        return Err(ApiError::new(
            Code::Schema,
            "牙型圈數上限 max_turns 必須是大於 0 的有限數值（圈）；省略表示自動（依需要牙長÷螺距算建議圈數）",
        ));
    }
    if let Some(cs) = countersink
        && (!cs.diameter.is_finite() || cs.diameter <= 0.0 || !cs.depth.is_finite() || cs.depth <= 0.0)
    {
        return Err(ApiError::new(
            Code::Schema,
            "沉孔 countersink 的 diameter 與 depth 必須是大於 0 的有限數值（mm）",
        ));
    }
    Ok(name)
}

/// 解析螺紋規格欄位：`preset`（內建代號）帶入底孔徑／螺距／標示／
/// 牙型預設，明確給的 `diameter`／`pitch`／`thread`／`profile`
/// 覆寫預設（改螺距時標示跟著改，例如 preset M6＋pitch 0.75 →
/// `M6 × 0.75`，除非也給了 thread）。沒給 preset 就是客製規格，
/// 必須給 `diameter`；`thread` 省略時由 doc 補客製標示，
/// `profile` 省略時依標示推導。回傳 (底孔徑, 螺紋標示, 螺距, 牙型)。
fn resolve_thread(
    preset: Option<&str>,
    diameter: Option<f64>,
    thread: Option<&str>,
    pitch: Option<f64>,
    profile: Option<&str>,
) -> Result<(f64, Option<String>, Option<f64>, Option<ThreadProfile>), ApiError> {
    let preset = match preset {
        Some(designation) => Some(doc::thread_preset(designation).ok_or_else(|| {
            ApiError::new(
                Code::Schema,
                format!(
                    "未知內建螺紋規格 preset「{designation}」；可用 {}",
                    doc::THREAD_PRESETS
                        .iter()
                        .map(|p| p.designation)
                        .collect::<Vec<_>>()
                        .join("/")
                ),
            )
        })?),
        None => None,
    };
    let diameter = diameter
        .or_else(|| preset.map(|p| p.tap_drill_diameter))
        .ok_or_else(|| {
            ApiError::new(
                Code::Schema,
                "必須給 diameter（攻牙底孔徑 mm），或給 preset（M3–M20／Tr8–Tr20／UNC／UNF，見 info thread_presets）自動帶入",
            )
        })?;
    let pitch = pitch.or_else(|| preset.map(|p| p.pitch));
    let thread = thread.map(str::to_owned).or_else(|| {
        preset.map(|p| match pitch {
            Some(pitch) => p.label_with_pitch(pitch),
            None => p.label(),
        })
    });
    let profile = match profile {
        Some(name) => Some(ThreadProfile::from_str_name(name).ok_or_else(|| {
            ApiError::new(
                Code::Schema,
                format!("未知牙型 profile「{name}」；可用 triangle/trapezoid"),
            )
        })?),
        None => preset.map(|p| p.profile),
    };
    Ok((diameter, thread, pitch, profile))
}

/// 新增命名螺紋孔規格；新 spec id 出現在 created（可用 `as` 綁定）。
/// `preset` 給內建規格代號自動帶底孔徑／螺距，`name` 省略時用螺紋
/// 標示當名稱；客製規格給 `name`／`diameter`／`pitch`，
/// `profile`／`left_hand` 對齊實體螺紋牙型與旋向。`depth`
/// 省略＝貫穿。切真螺旋牙型：底孔徑是小徑，牙溝切到公稱徑
/// （標示 M<數字> 推導，客製規格用底孔徑＋螺距）。
#[allow(clippy::too_many_arguments)]
pub fn add_hole_spec(
    session: &mut Session,
    name: Option<&str>,
    preset: Option<&str>,
    diameter: Option<f64>,
    thread: Option<&str>,
    pitch: Option<f64>,
    depth: Option<f64>,
    countersink: Option<CountersinkSpec>,
    max_turns: Option<f64>,
    profile: Option<&str>,
    left_hand: Option<bool>,
) -> Result<String, ApiError> {
    let (diameter, thread, pitch, profile) = resolve_thread(preset, diameter, thread, pitch, profile)?;
    // 名稱省略：用螺紋標示（preset 或自填 thread）；客製又沒標示就要求命名
    let name = match name {
        Some(name) => name.to_owned(),
        None => thread.clone().ok_or_else(|| {
            ApiError::new(Code::Schema, "客製螺紋規格必須給 name 命名（或給 preset／thread）")
        })?,
    };
    let name = check_spec(&name, diameter, pitch, depth, countersink, max_turns)?;
    session
        .execute(Command::AddHoleSpec {
            name,
            diameter,
            thread,
            pitch,
            depth,
            countersink: countersink.map(CountersinkSpec::to_doc),
            max_turns,
            profile,
            left_hand: left_hand.unwrap_or(false),
        })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 編輯命名螺紋孔規格內容（整份取代：省略的 `depth`／`countersink`／
/// `max_turns` 變成沒有／自動；`preset` 可帶入底孔徑／螺距／標示
/// 預設，明確欄位覆寫）；
/// 全部引用它的孔一起變。
#[allow(clippy::too_many_arguments)]
pub fn update_hole_spec(
    session: &mut Session,
    kernel: &mut Kernel,
    spec_id: &str,
    name: &str,
    preset: Option<&str>,
    diameter: Option<f64>,
    thread: Option<&str>,
    pitch: Option<f64>,
    depth: Option<f64>,
    countersink: Option<CountersinkSpec>,
    max_turns: Option<f64>,
    profile: Option<&str>,
    left_hand: Option<bool>,
) -> Result<String, ApiError> {
    require_spec(&session.doc, spec_id)?;
    let (diameter, thread, pitch, profile) = resolve_thread(preset, diameter, thread, pitch, profile)?;
    let name = check_spec(name, diameter, pitch, depth, countersink, max_turns)?;
    run_checked(
        session,
        kernel,
        Command::UpdateHoleSpec {
            spec_id: spec_id.to_owned(),
            name,
            diameter,
            thread,
            pitch,
            depth,
            countersink: countersink.map(CountersinkSpec::to_doc),
            max_turns,
            profile,
            left_hand: left_hand.unwrap_or(false),
        },
    )
}

/// 刪除共用孔規格；仍被孔引用時 session 擋下並回報引用數。
pub fn delete_hole_spec(session: &mut Session, spec_id: &str) -> Result<String, ApiError> {
    require_spec(&session.doc, spec_id)?;
    session
        .execute(Command::DeleteHoleSpec { spec_id: spec_id.to_owned() })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 在宿主（一般實體／Instance／組裝實例）上打螺孔；新 hole id
/// 出現在 created（可用 `as` 綁定）。`through`／`depth` 是這顆孔
/// 的深度選擇（貫穿／盲孔），都省略用規格深度。不驗證位置是否打
/// 在實體上（同 session 語義），但切削幾何會先驗算。
#[allow(clippy::too_many_arguments)]
pub fn add_hole(
    session: &mut Session,
    kernel: &mut Kernel,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    position: [f64; 3],
    direction: [f64; 3],
    spec_id: &str,
    through: Option<bool>,
    depth: Option<f64>,
) -> Result<String, ApiError> {
    let target = require_hole_target(&session.doc, solid_id, assembly_id, instance_id)?;
    require_spec(&session.doc, spec_id)?;
    if position.iter().any(|v| !v.is_finite()) {
        return Err(ApiError::new(Code::Schema, "孔位置 position 必須是有限數值（宿主局部座標，mm）"));
    }
    if direction.iter().any(|v| !v.is_finite()) || direction == [0.0; 3] {
        return Err(ApiError::new(
            Code::Schema,
            "孔方向 direction 必須是非零的有限向量（打孔面外法線，宿主局部座標）",
        ));
    }
    let depth_override = match (through, depth) {
        (None, None) => None,
        (Some(true), None) => Some(HoleDepth::Through),
        (Some(true), Some(_)) => {
            return Err(ApiError::new(
                Code::Schema,
                "through 與 depth 不能同時給：through: true 是貫穿，depth 是盲孔深",
            ));
        }
        (_, Some(d)) => {
            if !d.is_finite() || d <= 0.0 {
                return Err(ApiError::new(
                    Code::Schema,
                    "孔深 depth 必須是大於 0 的有限數值（mm）；貫穿請給 through: true",
                ));
            }
            Some(HoleDepth::Blind(d))
        }
        (Some(false), None) => {
            return Err(ApiError::new(
                Code::Schema,
                "through: false 是盲孔，必須同時給 depth 孔深（mm）",
            ));
        }
    };
    run_checked(
        session,
        kernel,
        Command::AddHole {
            target,
            position,
            direction,
            spec_id: spec_id.to_owned(),
            depth_override,
        },
    )
}

pub fn delete_hole(
    session: &mut Session,
    kernel: &mut Kernel,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    hole_id: &str,
) -> Result<String, ApiError> {
    let target = require_hole(&session.doc, solid_id, assembly_id, instance_id, hole_id)?;
    run_checked(
        session,
        kernel,
        Command::DeleteHole { target, hole_id: hole_id.to_owned() },
    )
}

/// 只改一顆孔引用的規格（深度覆寫保留），其他孔不受影響。
pub fn set_hole_spec(
    session: &mut Session,
    kernel: &mut Kernel,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    hole_id: &str,
    spec_id: &str,
) -> Result<String, ApiError> {
    let target = require_hole(&session.doc, solid_id, assembly_id, instance_id, hole_id)?;
    require_spec(&session.doc, spec_id)?;
    run_checked(
        session,
        kernel,
        Command::SetHoleSpec {
            target,
            hole_id: hole_id.to_owned(),
            spec_id: spec_id.to_owned(),
        },
    )
}

/// 批次把引用 `from_spec_id` 的孔改指 `to_spec_id`；`scope` 省略＝
/// 全檔案（含一般實體與零件模板），給物件＝只改該宿主內的孔。
pub fn replace_hole_spec(
    session: &mut Session,
    kernel: &mut Kernel,
    from_spec_id: &str,
    to_spec_id: &str,
    scope: Option<&ScopeSpec>,
) -> Result<String, ApiError> {
    require_spec(&session.doc, from_spec_id)?;
    require_spec(&session.doc, to_spec_id)?;
    if from_spec_id == to_spec_id {
        return Err(ApiError::new(Code::Schema, "批次更換前後規格相同"));
    }
    let scope = match scope {
        None => HoleSpecScope::All,
        Some(s) => HoleSpecScope::Target(require_hole_target(
            &session.doc,
            s.solid_id.as_deref(),
            s.assembly_id.as_deref(),
            s.instance_id.as_deref(),
        )?),
    };
    run_checked(
        session,
        kernel,
        Command::ReplaceHoleSpec {
            from_spec_id: from_spec_id.to_owned(),
            to_spec_id: to_spec_id.to_owned(),
            scope,
        },
    )
}

#[cfg(test)]
mod tests {
    use crate::args::{InfoArgs, QueryArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use kernel_api::GeometryKernel;
    use serde_json::{json, Value};
    use std::path::Path;

    fn new_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
    }

    fn run_on(dir: &Path, file: &str, ops: Vec<Value>, out: &str) -> ApiResult {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.run(&RunArgs { file: file.into(), ops, out: Some(out.into()), ..Default::default() })
    }

    fn info_of(dir: &Path, file: &str) -> Value {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.info(&InfoArgs { file: file.into() }).unwrap()
    }

    fn query(dir: &Path, file: &str) -> Value {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.query(&QueryArgs { file: file.into(), ..Default::default() }).unwrap()
    }

    fn volume_of(dir: &Path, file: &str, id: &str) -> f64 {
        let v = query(dir, file);
        v["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == id)
            .and_then(|o| o["volume"].as_f64())
            .expect("應有該實體的體積")
    }

    /// 場景：邊長 10 的方塊 STEP 匯入成組裝、納入零件庫、再加一個
    /// Instance 節點。結果檔 lib.d123，回傳 (組裝 id, 組裝實例 id,
    /// Instance 節點 id)。方塊原型局部座標：XY 置中、z 0..10，
    /// 頂面打孔位置 [0,0,10]、外法線 [0,0,1]。
    fn setup(dir: &Path) -> (String, String, String) {
        run_on(
            dir,
            "p.d123",
            vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}})],
            "src.d123",
        )
        .unwrap();
        let loaded = project::load(&Paths::rooted(dir).unwrap(), "src.d123").unwrap();
        let items: Vec<([f64; 16], geom::Geom)> = loaded
            .session
            .doc
            .flatten(true)
            .into_iter()
            .map(|f| (f.world.to_cols_array(), f.geom.clone().into_owned()))
            .collect();
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        std::fs::write(dir.join("cube.step"), api.kernel.export_step(&items).unwrap()).unwrap();

        run_on(dir, "p.d123", vec![json!({"op": "import_assembly", "path": "cube.step"})], "asm.d123")
            .unwrap();
        let info = info_of(dir, "asm.d123");
        let asm_id = info["objects"][0]["id"].as_str().unwrap().to_owned();
        let inst_id = info["objects"][0]["instances"][0]["id"].as_str().unwrap().to_owned();
        let proto_id = info["objects"][0]["instances"][0]["proto_id"].as_u64().unwrap();
        let v = run_on(
            dir,
            "asm.d123",
            vec![
                json!({"op": "add_part_to_library", "assembly_id": asm_id, "proto_id": proto_id,
                       "name": "方塊", "as": "part"}),
                json!({"op": "add_instance", "part_id": "$part", "pos": [30, 0, 0], "as": "inst"}),
            ],
            "lib.d123",
        )
        .unwrap();
        let node_id = v["aliases"]["inst"][0].as_str().unwrap().to_owned();
        (asm_id, inst_id, node_id)
    }

    #[test]
    fn 孔全流程_規格_打孔_體積變小_改規格_刪孔_刪規格() {
        let dir = test_dir("holes-flow");
        new_project(&dir);
        let (_asm_id, _inst_id, node_id) = setup(&dir);
        let before = volume_of(&dir, "lib.d123", &node_id);

        let ops = vec![
            json!({"op": "add_hole_spec", "name": "M4 沉孔", "diameter": 4, "thread": "M4",
                   "countersink": {"diameter": 7, "depth": 2}, "as": "spec"}),
            json!({"op": "add_hole", "instance_id": node_id, "position": [0, 0, 10],
                   "direction": [0, 0, 1], "spec_id": "$spec", "as": "hole"}),
        ];
        let v = run_on(&dir, "lib.d123", ops, "holed.d123").unwrap();
        let spec_id = v["aliases"]["spec"][0].as_str().unwrap().to_owned();
        let hole_id = v["aliases"]["hole"][0].as_str().unwrap().to_owned();
        assert_eq!(v["results"][0]["created"], json!([spec_id]), "spec id 進 created");
        assert_eq!(v["results"][1]["created"], json!([hole_id]), "hole id 進 created");

        let after = volume_of(&dir, "holed.d123", &node_id);
        assert!(after < before - 50.0, "打孔後體積應明顯變小：{before} -> {after}");

        let info = info_of(&dir, "holed.d123");
        let specs = info["hole_specs"].as_array().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0]["id"], spec_id.as_str());
        assert_eq!(specs[0]["diameter"], 4.0);
        assert_eq!(specs[0]["thread"], "M4");
        assert_eq!(specs[0]["pitch"], Value::Null, "沒給 pitch／preset 時為 null（客製未填）");
        assert_eq!(specs[0]["depth"], Value::Null, "省略 depth＝貫穿");
        assert_eq!(specs[0]["nominal_diameter"], 4.0, "標示 M4 推導公稱徑");
        assert_eq!(specs[0]["thread_profile"], "tap_drill_only", "螺距未知僅切底孔");
        assert_eq!(specs[0]["countersink"], json!({"diameter": 7.0, "depth": 2.0, "conical": false}));
        assert_eq!(specs[0]["ref_count"], 1);
        let node = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == node_id.as_str()).unwrap();
        assert_eq!(node["holes"][0]["id"], hole_id.as_str());
        assert_eq!(node["holes"][0]["spec_id"], spec_id.as_str());
        assert_eq!(node["holes"][0]["position"], json!([0.0, 0.0, 10.0]));

        // 改規格內容（孔徑 4 -> 6，整份取代、沉孔拿掉）：孔跟著變大
        run_on(
            &dir,
            "holed.d123",
            vec![json!({"op": "update_hole_spec", "spec_id": spec_id, "name": "M6", "diameter": 6})],
            "holed2.d123",
        )
        .unwrap();
        let bigger = volume_of(&dir, "holed2.d123", &node_id);
        assert!(bigger < after, "孔徑變大體積應再變小：{after} -> {bigger}");
        assert_eq!(info_of(&dir, "holed2.d123")["hole_specs"][0]["countersink"], Value::Null);
        assert_eq!(info_of(&dir, "holed2.d123")["hole_specs"][0]["pitch"], Value::Null);

        // 被引用時 delete_hole_spec 被擋下（Op），不寫檔
        let err = run_on(
            &dir,
            "holed2.d123",
            vec![json!({"op": "delete_hole_spec", "spec_id": spec_id})],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Op);
        assert!(err.message.contains("無法刪除"), "{}", err.message);
        assert!(!dir.join("bad.d123").exists());

        // 刪孔後體積回來，規格就能刪
        run_on(
            &dir,
            "holed2.d123",
            vec![
                json!({"op": "delete_hole", "instance_id": node_id, "hole_id": hole_id}),
                json!({"op": "delete_hole_spec", "spec_id": spec_id}),
            ],
            "clean.d123",
        )
        .unwrap();
        let restored = volume_of(&dir, "clean.d123", &node_id);
        assert!((restored - before).abs() / before < 0.01, "刪孔後體積應回來：{before} vs {restored}");
        assert!(info_of(&dir, "clean.d123")["hole_specs"].as_array().unwrap().is_empty());
    }

    #[test]
    fn set_hole_spec_與_replace_範圍_單一_instance_與全檔案() {
        let dir = test_dir("holes-replace");
        new_project(&dir);
        let (asm_id, inst_id, node_id) = setup(&dir);
        // 規格 A、B；組裝實例 1 顆 A、Instance 節點 2 顆 A
        let ops = vec![
            json!({"op": "add_hole_spec", "name": "A", "diameter": 3, "as": "a"}),
            json!({"op": "add_hole_spec", "name": "B", "diameter": 5, "as": "b"}),
            json!({"op": "add_hole", "assembly_id": asm_id, "instance_id": inst_id,
                   "position": [0, 0, 10], "direction": [0, 0, 1], "spec_id": "$a", "as": "h1"}),
            json!({"op": "add_hole", "instance_id": node_id,
                   "position": [-2, 0, 10], "direction": [0, 0, 1], "spec_id": "$a", "as": "h2"}),
            json!({"op": "add_hole", "instance_id": node_id,
                   "position": [2, 0, 10], "direction": [0, 0, 1], "spec_id": "$a"}),
        ];
        let v = run_on(&dir, "lib.d123", ops, "holed.d123").unwrap();
        let a_id = v["aliases"]["a"][0].as_str().unwrap().to_owned();
        let b_id = v["aliases"]["b"][0].as_str().unwrap().to_owned();
        let h2_id = v["aliases"]["h2"][0].as_str().unwrap().to_owned();
        let ref_counts = |file: &str| {
            let info = info_of(&dir, file);
            let get = |id: &str| {
                info["hole_specs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["id"] == id)
                    .map(|s| s["ref_count"].as_u64().unwrap())
                    .unwrap()
            };
            (get(&a_id), get(&b_id))
        };
        assert_eq!(ref_counts("holed.d123"), (3, 0));

        // 只換 Instance 節點內的孔（scope 物件，instance_id 可用別名綁過的 id）
        run_on(
            &dir,
            "holed.d123",
            vec![json!({"op": "replace_hole_spec", "from_spec_id": a_id, "to_spec_id": b_id,
                        "scope": {"instance_id": node_id}})],
            "r1.d123",
        )
        .unwrap();
        assert_eq!(ref_counts("r1.d123"), (1, 2), "組裝實例那顆不動");

        // 全檔案換（省略 scope）
        run_on(
            &dir,
            "r1.d123",
            vec![json!({"op": "replace_hole_spec", "from_spec_id": a_id, "to_spec_id": b_id})],
            "r2.d123",
        )
        .unwrap();
        assert_eq!(ref_counts("r2.d123"), (0, 3));

        // 單顆改回 A
        run_on(
            &dir,
            "r2.d123",
            vec![json!({"op": "set_hole_spec", "instance_id": node_id, "hole_id": h2_id,
                        "spec_id": a_id})],
            "r3.d123",
        )
        .unwrap();
        assert_eq!(ref_counts("r3.d123"), (1, 2));

        // query 來源標示：組裝實例帶 assembly_id/proto_id/part_id/hole_count，
        // Instance 節點帶 part_id/hole_count
        let q = query(&dir, "r3.d123");
        let objects = q["objects"].as_array().unwrap();
        let asm_entry = objects.iter().find(|o| o["id"] == inst_id.as_str()).unwrap();
        assert_eq!(asm_entry["assembly_id"], asm_id.as_str());
        assert!(asm_entry["proto_id"].is_u64());
        assert!(asm_entry["part_id"].is_string(), "已連結零件庫：{asm_entry}");
        assert_eq!(asm_entry["hole_count"], 1);
        let node_entry = objects.iter().find(|o| o["id"] == node_id.as_str()).unwrap();
        assert!(node_entry["part_id"].is_string());
        assert_eq!(node_entry["hole_count"], 2);
        assert!(node_entry.get("assembly_id").is_none());
    }

    #[test]
    fn 螺紋規格_preset_客製_與錯誤路徑() {
        let dir = test_dir("holes-thread");
        new_project(&dir);
        let (_asm_id, _inst_id, node_id) = setup(&dir);

        // preset M6：自動帶底孔徑 5.0、螺距 1.0、標示 M6 × 1.0，name 省略用標示
        // preset M8 改孔徑與深度；客製規格孔徑／螺距／名稱自填
        let v = run_on(
            &dir,
            "lib.d123",
            vec![
                json!({"op": "add_hole_spec", "preset": "M6", "as": "m6"}),
                json!({"op": "add_hole_spec", "name": "M8 深孔", "preset": "m8",
                       "diameter": 7.0, "depth": 12, "as": "m8"}),
                json!({"op": "add_hole_spec", "name": "客製細牙", "diameter": 4.5,
                       "pitch": 0.75, "thread": "M5 × 0.75", "max_turns": 12, "as": "custom"}),
                json!({"op": "add_hole", "instance_id": node_id, "position": [0, 0, 10],
                       "direction": [0, 0, 1], "spec_id": "$m6", "as": "hole"}),
            ],
            "threaded.d123",
        )
        .unwrap();
        let _ = v;
        let info = info_of(&dir, "threaded.d123");
        let specs = info["hole_specs"].as_array().unwrap();
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0]["name"], "M6 × 1.0");
        assert_eq!(specs[0]["diameter"], 5.0, "M6 攻牙底孔徑");
        assert_eq!(specs[0]["pitch"], 1.0);
        assert_eq!(specs[0]["thread"], "M6 × 1.0");
        assert_eq!(specs[0]["depth"], Value::Null, "省略 depth＝貫穿");
        assert_eq!(specs[0]["nominal_diameter"], 6.0, "標示推導公稱徑");
        assert_eq!(specs[0]["thread_profile"], "modeled", "M6 切真牙型");
        assert_eq!(specs[0]["max_turns"], Value::Null, "省略 max_turns＝自動上限");
        assert_eq!(specs[2]["max_turns"], 12.0, "自訂牙型圈數上限");
        assert_eq!(specs[0]["ref_count"], 1);
        // query 揭露孔的規格螺紋／螺距／底孔徑
        let q = query(&dir, "threaded.d123");
        let qnode = q["objects"].as_array().unwrap().iter()
            .find(|o| o["id"] == node_id.as_str()).unwrap();
        assert_eq!(qnode["hole_count"], 1);
        assert_eq!(qnode["holes"][0]["thread"], "M6 × 1.0");
        assert_eq!(qnode["holes"][0]["pitch"], 1.0);
        assert_eq!(qnode["holes"][0]["diameter"], 5.0);
        assert_eq!(qnode["holes"][0]["depth"], Value::Null);
        assert_eq!(qnode["holes"][0]["nominal_diameter"], 6.0);
        assert_eq!(qnode["holes"][0]["thread_profile"], "modeled");
        assert_eq!(specs[1]["diameter"], 7.0, "明確 diameter 覆寫 preset 底孔徑 6.8");
        assert_eq!(specs[1]["pitch"], 1.25);
        assert_eq!(specs[1]["thread"], "M8 × 1.25");
        assert_eq!(specs[1]["depth"], 12.0);
        assert_eq!(specs[2]["diameter"], 4.5);
        assert_eq!(specs[2]["pitch"], 0.75);
        assert_eq!(specs[2]["nominal_diameter"], 5.0, "客製標示 M5 推導公稱徑");
        assert_eq!(specs[2]["thread_profile"], "modeled");
        // info 揭露內建規格表，CLI 使用者查得到可用 preset
        let presets = info["thread_presets"].as_array().unwrap();
        assert_eq!(presets.len(), 23, "與實體螺紋共用同一份預設表");
        assert_eq!(presets[3]["preset"], "M6");
        assert_eq!(presets[3]["tap_drill_diameter"], 5.0);
        assert_eq!(presets[3]["pitch"], 1.0);
        assert_eq!(presets[9]["preset"], "M20");
        assert_eq!(presets[9]["tap_drill_diameter"], 17.5);
        assert_eq!(presets[12]["preset"], "Tr12");
        assert_eq!(presets[12]["label"], "Tr12 × 3");
        assert_eq!(presets[12]["tap_drill_diameter"], 9.0);
        assert_eq!(presets[12]["profile"], "trapezoid");

        // update 用 preset 換規格：客製改成 M10，底孔徑／螺距／標示一起換
        let custom_id = specs[2]["id"].as_str().unwrap().to_owned();
        run_on(
            &dir,
            "threaded.d123",
            vec![json!({"op": "update_hole_spec", "spec_id": custom_id,
                        "name": "改 M10", "preset": "M10"})],
            "threaded2.d123",
        )
        .unwrap();
        let info2 = info_of(&dir, "threaded2.d123");
        let updated = info2["hole_specs"].as_array().unwrap().iter()
            .find(|s| s["id"] == custom_id.as_str()).unwrap();
        assert_eq!(updated["diameter"], 8.5);
        assert_eq!(updated["pitch"], 1.5);
        assert_eq!(updated["thread"], "M10 × 1.5");
        assert_eq!(updated["max_turns"], Value::Null, "update 省略 max_turns 回自動");

        // 錯誤路徑：未知 preset、沒給 diameter 也沒 preset、螺距不合法
        for (i, op) in [
            json!({"op": "add_hole_spec", "preset": "M7"}),
            json!({"op": "add_hole_spec", "name": "沒孔徑"}),
            json!({"op": "add_hole_spec", "name": "壞螺距", "diameter": 5, "pitch": 0}),
            json!({"op": "add_hole_spec", "name": "壞上限", "diameter": 5, "pitch": 1, "max_turns": 0}),
            json!({"op": "add_hole_spec", "diameter": 5, "pitch": 0.75}),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("bad-thread{i}.d123");
            let err = run_on(&dir, "threaded.d123", vec![op], &out).unwrap_err();
            assert_eq!(err.code, Code::Schema, "第 {i} 個：{}", err.message);
            assert!(!dir.join(&out).exists());
        }
    }

    #[test]
    fn 孔失敗路徑不留殘留() {
        let dir = test_dir("holes-errors");
        new_project(&dir);
        let (_asm_id, _inst_id, node_id) = setup(&dir);
        // 孔徑不合法 Schema，整批不寫檔（前面的 add_hole_spec 也不留）
        let err = run_on(
            &dir,
            "lib.d123",
            vec![
                json!({"op": "add_hole_spec", "name": "ok", "diameter": 3}),
                json!({"op": "add_hole_spec", "name": "bad", "diameter": 0}),
            ],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Schema);
        assert_eq!(err.op_index, Some(1));
        assert!(!dir.join("bad.d123").exists());

        let v = run_on(
            &dir,
            "lib.d123",
            vec![json!({"op": "add_hole_spec", "name": "A", "diameter": 3, "as": "a"})],
            "spec.d123",
        )
        .unwrap();
        let a_id = v["aliases"]["a"][0].as_str().unwrap().to_owned();
        for (i, (op, code)) in [
            // 方向零向量 Schema
            (json!({"op": "add_hole", "instance_id": node_id, "position": [0, 0, 10],
                    "direction": [0, 0, 0], "spec_id": a_id}), Code::Schema),
            // 規格不存在 NotFound
            (json!({"op": "add_hole", "instance_id": node_id, "position": [0, 0, 10],
                    "direction": [0, 0, 1], "spec_id": "spec_nope"}), Code::NotFound),
            // Instance 不存在 NotFound
            (json!({"op": "add_hole", "instance_id": "i_nope", "position": [0, 0, 10],
                    "direction": [0, 0, 1], "spec_id": a_id}), Code::NotFound),
            // 孔不存在 NotFound
            (json!({"op": "delete_hole", "instance_id": node_id, "hole_id": "hole_nope"}),
             Code::NotFound),
            // 批次換成自己 Schema
            (json!({"op": "replace_hole_spec", "from_spec_id": a_id, "to_spec_id": a_id}),
             Code::Schema),
            // 規格內容細部規則透傳 session（Op）：沉孔直徑須大於孔徑
            (json!({"op": "add_hole_spec", "name": "bad-cs", "diameter": 6,
                    "countersink": {"diameter": 5, "depth": 1}}), Code::Op),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("bad{i}.d123");
            let err = run_on(&dir, "spec.d123", vec![op], &out).unwrap_err();
            assert_eq!(err.code, code, "第 {i} 個：{}", err.message);
            assert!(!dir.join(&out).exists());
        }
    }
    #[test]
    fn 一般實體打螺孔_貫穿盲孔深度_體積與_info() {
        // 一般實體直接打螺孔（不必先變零件）：深度逐顆選
        // through／depth，都省略用規格深度（舊腳本行為）
        let dir = test_dir("holes-solid");
        new_project(&dir);
        let v = run_on(
            &dir,
            "p.d123",
            vec![
                json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 20, "h": 10}, "as": "box"}),
                json!({"op": "add_hole_spec", "name": "A", "diameter": 6, "depth": 8, "as": "a"}),
                json!({"op": "add_hole_spec", "name": "B", "diameter": 4, "as": "b"}),
            ],
            "box.d123",
        )
        .unwrap();
        let box_id = v["aliases"]["box"][0].as_str().unwrap().to_owned();
        let a_id = v["aliases"]["a"][0].as_str().unwrap().to_owned();
        let b_id = v["aliases"]["b"][0].as_str().unwrap().to_owned();
        assert!((volume_of(&dir, "box.d123", &box_id) - 4000.0).abs() < 1.0);

        // 貫穿（深 10）＋盲孔覆寫 5＋規格深 8：r=3，體積扣 π·9·(10+5+8)
        let v = run_on(
            &dir,
            "box.d123",
            vec![
                json!({"op": "add_hole", "solid_id": box_id, "position": [-5, 0, 10],
                       "direction": [0, 0, 1], "spec_id": a_id, "through": true, "as": "h1"}),
                json!({"op": "add_hole", "solid_id": box_id, "position": [5, 0, 10],
                       "direction": [0, 0, 1], "spec_id": a_id, "depth": 5, "as": "h2"}),
                json!({"op": "add_hole", "solid_id": box_id, "position": [0, 5, 10],
                       "direction": [0, 0, 1], "spec_id": a_id}),
            ],
            "holed.d123",
        )
        .unwrap();
        let h1_id = v["aliases"]["h1"][0].as_str().unwrap().to_owned();
        let h2_id = v["aliases"]["h2"][0].as_str().unwrap().to_owned();
        assert_eq!(v["results"][0]["created"], json!([h1_id]), "實體螺孔 id 進 created");
        let expect = 4000.0 - std::f64::consts::PI * 9.0 * 23.0;
        let vol = volume_of(&dir, "holed.d123", &box_id);
        assert!((vol - expect).abs() < 2.0, "實體螺孔體積 {vol} vs {expect}");

        // info 揭露實體螺孔與逐顆深度覆寫；引用數含實體孔
        let info = info_of(&dir, "holed.d123");
        let node = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == box_id.as_str()).unwrap();
        assert_eq!(node["type"], "solid");
        assert_eq!(node["holes"].as_array().unwrap().len(), 3);
        assert_eq!(node["holes"][0]["depth_override"], "through");
        assert_eq!(node["holes"][1]["depth_override"], 5.0);
        assert_eq!(node["holes"][2]["depth_override"], Value::Null, "省略深度選擇＝用規格深");
        let spec_a = info["hole_specs"].as_array().unwrap().iter().find(|s| s["id"] == a_id.as_str()).unwrap();
        assert_eq!(spec_a["ref_count"], 3);

        // 此實體批次換規格（scope 給 solid_id）：孔徑變小、體積回升。
        // 深度：h1 貫穿覆寫（10）、h2 盲孔覆寫 5 都保留；第三顆沒有
        // 覆寫，跟隨新規格 B 的深度（省略＝貫穿 10），總深 10+5+10=25
        run_on(
            &dir,
            "holed.d123",
            vec![json!({"op": "replace_hole_spec", "from_spec_id": a_id, "to_spec_id": b_id,
                        "scope": {"solid_id": box_id}})],
            "replaced.d123",
        )
        .unwrap();
        let expect_b = 4000.0 - std::f64::consts::PI * 4.0 * 25.0;
        let vol_b = volume_of(&dir, "replaced.d123", &box_id);
        assert!((vol_b - expect_b).abs() < 2.0, "換規格後體積 {vol_b} vs {expect_b}");

        // 單顆改回 A（深度覆寫保留）、刪一顆
        run_on(
            &dir,
            "replaced.d123",
            vec![
                json!({"op": "set_hole_spec", "solid_id": box_id, "hole_id": h2_id, "spec_id": a_id}),
                json!({"op": "delete_hole", "solid_id": box_id, "hole_id": h1_id}),
            ],
            "clean.d123",
        )
        .unwrap();
        let info = info_of(&dir, "clean.d123");
        let node = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == box_id.as_str()).unwrap();
        assert_eq!(node["holes"].as_array().unwrap().len(), 2);
        assert_eq!(node["holes"][0]["spec_id"], a_id.as_str());
        assert_eq!(node["holes"][0]["depth_override"], 5.0, "換規格保留深度覆寫");

        // 錯誤路徑：宿主二選一、through 與 depth 同給、盲孔沒給 depth
        for (i, op) in [
            json!({"op": "add_hole", "solid_id": box_id, "instance_id": box_id,
                   "position": [0, 0, 10], "direction": [0, 0, 1], "spec_id": a_id}),
            json!({"op": "add_hole", "position": [0, 0, 10], "direction": [0, 0, 1], "spec_id": a_id}),
            json!({"op": "add_hole", "solid_id": box_id, "position": [0, 0, 10],
                   "direction": [0, 0, 1], "spec_id": a_id, "through": true, "depth": 5}),
            json!({"op": "add_hole", "solid_id": box_id, "position": [0, 0, 10],
                   "direction": [0, 0, 1], "spec_id": a_id, "through": false}),
            json!({"op": "add_hole", "solid_id": box_id, "position": [0, 0, 10],
                   "direction": [0, 0, 1], "spec_id": a_id, "depth": 0}),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("bad-solid{i}.d123");
            let err = run_on(&dir, "clean.d123", vec![op], &out).unwrap_err();
            assert_eq!(err.code, Code::Schema, "第 {i} 個：{}", err.message);
            assert!(!dir.join(&out).exists());
        }
    }

}
