//! 圖紙（圖紙排版）：建立、修改、匯出。用名稱或 id 指定；
//! 視圖（平面／立面／剖面）放在紙上座標（mm，原點左下角，`pos` 是
//! 視圖左下角），比例是分母（50 表示 1:50）。

use super::check::run_checked;
use super::op::Op;
use crate::{ApiError, Code, Kernel, Paths};
use doc::{Doc, Paper, SheetDim, SheetDir, SheetView, SheetViewKind};
use serde::Deserialize;
use serde_json::{Value, json};
use session::{Command, Session, SheetEdit as Edit};

/// 視圖規格（`add_sheet` 的 `views` 與 `edit_sheet` 的 `add_view` 共用）。
/// `kind` 是 plan／elevation／section；plan 可給 `storey`（樓層名稱或
/// id，省略用目前樓層），elevation 可給 `dir`（front／back／left／
/// right，預設 front），section 要給 `section`（剖面名稱或 id）。
/// `pos` 省略時依視圖序號排格位：`[15 + (i % 2) * 190, 15 + (i / 2) * 130]`。
/// `scale` 省略時用圖紙的比例。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetViewSpec {
    pub kind: String,
    #[serde(default)]
    pub storey: Option<String>,
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub pos: Option<[f64; 2]>,
    #[serde(default)]
    pub scale: Option<f64>,
}

/// `edit_sheet` 的 `move_view`：把視圖移到紙上座標 `pos`（mm）。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetMoveSpec {
    pub view: String,
    pub pos: [f64; 2],
}

/// `edit_sheet` 的 `add_dim`：`a`／`b` 相對視圖左下角（紙上 mm），
/// `offset` 是尺寸線偏移（mm，預設 8）；文字以距離 × 視圖比例自動算。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetDimSpec {
    pub view: String,
    pub a: [f64; 2],
    pub b: [f64; 2],
    #[serde(default)]
    pub offset: Option<f64>,
}

pub(super) fn is_sheet_op(op: &Op) -> bool {
    matches!(op, Op::AddSheet { .. } | Op::EditSheet { .. } | Op::ExportSheet { .. })
}

/// `info` 的 `sheets`，依建立順序。
pub fn sheets_json(doc: &Doc) -> Value {
    doc.sheets()
        .iter()
        .map(|s| {
            let views: Vec<Value> = s
                .views
                .iter()
                .map(|v| {
                    let mut view = json!({ "id": v.id, "pos": v.pos, "scale": v.scale_den });
                    match &v.kind {
                        SheetViewKind::Plan { storey_id } => {
                            view["kind"] = json!("plan");
                            view["storey_id"] = json!(storey_id);
                        }
                        SheetViewKind::Elevation { dir } => {
                            view["kind"] = json!("elevation");
                            view["dir"] = json!(dir_name(*dir));
                        }
                        SheetViewKind::Section { section_id } => {
                            view["kind"] = json!("section");
                            view["section_id"] = json!(section_id);
                        }
                    }
                    view
                })
                .collect();
            let dims: Vec<Value> = s.dims.iter().map(|d| json!({
                "id": d.id, "view_id": d.view_id, "a": d.a, "b": d.b, "offset": d.offset,
            })).collect();
            json!({
                "id": s.id, "name": s.name, "paper": paper_code(s.paper),
                "landscape": s.landscape, "scale": s.scale_den,
                "title": s.title, "subtitle": s.subtitle, "views": views, "dims": dims,
            })
        })
        .collect()
}

fn paper_code(paper: Paper) -> &'static str {
    match paper {
        Paper::A4 => "a4",
        Paper::A3 => "a3",
        Paper::A2 => "a2",
        Paper::A1 => "a1",
    }
}

fn dir_name(dir: SheetDir) -> &'static str {
    match dir {
        SheetDir::Front => "front",
        SheetDir::Back => "back",
        SheetDir::Left => "left",
        SheetDir::Right => "right",
    }
}

fn find(doc: &Doc, key: &str) -> Result<String, ApiError> {
    let key = key.trim();
    let hit = doc.sheets().iter().find(|s| s.id == key || s.name == key);
    hit.map(|s| s.id.clone())
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到圖紙：{key}")).with_hint("先用 info 查 sheets"))
}

fn find_storey(doc: &Doc, key: &str) -> Result<String, ApiError> {
    let key = key.trim();
    let hit = doc.storeys().list().iter().find(|s| s.id == key || s.name == key);
    hit.map(|s| s.id.clone())
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到樓層：{key}")).with_hint("先用 info 查 storeys"))
}

fn find_section(doc: &Doc, key: &str) -> Result<String, ApiError> {
    let key = key.trim();
    let hit = doc.sections().iter().find(|s| s.id == key || s.name == key);
    hit.map(|s| s.id.clone())
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到剖面：{key}")).with_hint("先用 info 查 sections"))
}

fn paper(name: &str) -> Result<Paper, ApiError> {
    match name.trim().to_ascii_lowercase().as_str() {
        "a4" => Ok(Paper::A4),
        "a3" => Ok(Paper::A3),
        "a2" => Ok(Paper::A2),
        "a1" => Ok(Paper::A1),
        _ => Err(ApiError::new(Code::Schema, "paper 只能是 a4、a3、a2、a1").with_field("paper")),
    }
}

fn check_scale(scale: Option<f64>) -> Result<Option<f64>, ApiError> {
    match scale {
        Some(den) if !(den.is_finite() && den > 0.0) => {
            Err(ApiError::new(Code::Schema, "scale 是比例分母，必須大於 0（50 表示 1:50）").with_field("scale"))
        }
        other => Ok(other),
    }
}

fn schema(field: &str, what: String) -> ApiError {
    ApiError::new(Code::Schema, what).with_field(field)
}

/// 視圖規格換成文件視圖；`index` 是它在圖紙上的序號（預設格位用）。
/// 引用（樓層／剖面）先解析成 id，找不到就失敗、不留痕。
fn to_view(doc: &Doc, spec: &SheetViewSpec, index: usize) -> Result<SheetView, ApiError> {
    let kind_name = spec.kind.trim().to_ascii_lowercase();
    let reject = |given: bool, field: &str| -> Result<(), ApiError> {
        if given {
            Err(schema(field, format!("{kind_name} 視圖不能給 {field}")))
        } else {
            Ok(())
        }
    };
    let kind = match kind_name.as_str() {
        "plan" => {
            reject(spec.dir.is_some(), "dir")?;
            reject(spec.section.is_some(), "section")?;
            let storey_id = spec.storey.as_deref().map(|s| find_storey(doc, s)).transpose()?;
            SheetViewKind::Plan { storey_id }
        }
        "elevation" => {
            reject(spec.storey.is_some(), "storey")?;
            reject(spec.section.is_some(), "section")?;
            let dir = match spec.dir.as_deref().map(str::trim).map(str::to_ascii_lowercase).as_deref() {
                None | Some("front") => SheetDir::Front,
                Some("back") => SheetDir::Back,
                Some("left") => SheetDir::Left,
                Some("right") => SheetDir::Right,
                Some(_) => {
                    return Err(schema("dir", "dir 只能是 front、back、left、right".into()));
                }
            };
            SheetViewKind::Elevation { dir }
        }
        "section" => {
            reject(spec.storey.is_some(), "storey")?;
            reject(spec.dir.is_some(), "dir")?;
            let section = spec
                .section
                .as_deref()
                .ok_or_else(|| schema("section", "section 視圖要給 section（剖面名稱或 id）".into()))?;
            SheetViewKind::Section { section_id: find_section(doc, section)? }
        }
        _ => return Err(schema("kind", "kind 只能是 plan、elevation、section".into())),
    };
    let pos = match spec.pos {
        Some(pos) if pos.iter().all(|c| c.is_finite()) => pos,
        Some(_) => return Err(schema("pos", "pos 必須是有限數值（紙上 mm）".into())),
        None => [15.0 + (index % 2) as f64 * 190.0, 15.0 + (index / 2) as f64 * 130.0],
    };
    Ok(SheetView { id: String::new(), kind, pos, scale_den: check_scale(spec.scale)? })
}

/// `add_sheet`／`edit_sheet` 先全部驗證、組好指令才執行，失敗不留痕。
fn edits(doc: &Doc, op: &Op) -> Result<Vec<Edit>, ApiError> {
    match op {
        Op::AddSheet { name, paper: paper_name, landscape, scale, title, subtitle, views } => {
            let paper = paper_name.as_deref().map(paper).transpose()?.unwrap_or(Paper::A3);
            let views = views
                .iter()
                .enumerate()
                .map(|(i, spec)| to_view(doc, spec, i))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(vec![Edit::Add {
                name: name.clone(),
                paper,
                landscape: landscape.unwrap_or(false),
                scale_den: check_scale(*scale)?.unwrap_or(50.0),
                title: title.clone().unwrap_or_default(),
                subtitle: subtitle.clone().unwrap_or_default(),
                views,
            }])
        }
        Op::EditSheet { sheet, name, paper: paper_name, landscape, scale, title, subtitle, add_view, remove_view, move_view, add_dim, remove_dim, delete } => {
            let id = find(doc, sheet)?;
            let updates = name.is_some()
                || paper_name.is_some()
                || landscape.is_some()
                || scale.is_some()
                || title.is_some()
                || subtitle.is_some();
            let alone = [remove_view.is_some(), move_view.is_some(), add_dim.is_some(), remove_dim.is_some()]
                .iter().filter(|x| **x).count();
            if *delete {
                if updates || add_view.is_some() || alone > 0 {
                    return Err(ApiError::new(Code::Schema, "delete 要單獨用"));
                }
                return Ok(vec![Edit::Delete { id }]);
            }
            if alone > 0 {
                if updates || add_view.is_some() || alone > 1 {
                    return Err(ApiError::new(Code::Schema, "remove_view／move_view／add_dim／remove_dim 要單獨用"));
                }
                if let Some(view_id) = remove_view {
                    return Ok(vec![Edit::RemoveView { id, view_id: view_id.clone() }]);
                }
                if let Some(mv) = move_view {
                    if !mv.pos.iter().all(|c| c.is_finite()) {
                        return Err(schema("pos", "pos 必須是有限數值（紙上 mm）".into()));
                    }
                    return Ok(vec![Edit::MoveView { id, view_id: mv.view.clone(), pos: mv.pos }]);
                }
                if let Some(dim) = add_dim {
                    let dim = SheetDim::new(dim.view.clone(), dim.a, dim.b, dim.offset.unwrap_or(8.0));
                    return Ok(vec![Edit::AddDim { id, dim }]);
                }
                let dim_id = remove_dim.clone().expect("alone 已確認");
                return Ok(vec![Edit::RemoveDim { id, dim_id }]);
            }
            if !updates && add_view.is_none() {
                let what = "name、paper、landscape、scale、title、subtitle、add_view 至少給一個；delete／remove_view／move_view／add_dim／remove_dim 要單獨用";
                return Err(ApiError::new(Code::Schema, what));
            }
            // add_view 的預設格位照它加入後的序號排。
            let view_count = doc.sheets().iter().find(|s| s.id == id).map_or(0, |s| s.views.len());
            let new_view = add_view.as_ref().map(|spec| to_view(doc, spec, view_count)).transpose()?;
            let mut todo = Vec::new();
            if updates {
                todo.push(Edit::Update {
                    id: id.clone(),
                    name: name.clone(),
                    paper: paper_name.as_deref().map(paper).transpose()?,
                    landscape: *landscape,
                    scale_den: check_scale(*scale)?,
                    title: title.clone(),
                    subtitle: subtitle.clone(),
                });
            }
            if let Some(view) = new_view {
                todo.push(Edit::AddView { id, view });
            }
            Ok(todo)
        }
        _ => unreachable!("分派已確認"),
    }
}

fn export(session: &mut Session, kernel: &mut Kernel, paths: &Paths, op: &Op) -> Result<String, ApiError> {
    let Op::ExportSheet { sheet, format, path, force } = op else { unreachable!("分派已確認") };
    let format = format.as_deref().unwrap_or("svg").trim().to_ascii_lowercase();
    if !matches!(format.as_str(), "svg" | "dxf" | "pdf") {
        return Err(schema("format", "format 只能是 svg、dxf、pdf".into()));
    }
    // PDF 是二進位，不能當訊息回傳，一定要給 path 寫檔。
    if format == "pdf" && path.is_none() {
        return Err(schema("path", "pdf 匯出要給 path（.pdf 檔案）".into()));
    }
    let id = find(&session.doc, sheet)?;
    let sheet = session
        .doc
        .sheets()
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到圖紙：{sheet}")))?;
    let bytes: Vec<u8> = match format.as_str() {
        "dxf" => crate::sheet::sheet_dxf(&session.doc, kernel, &sheet)
            .map_err(|e| ApiError::new(Code::Op, e))?
            .into_bytes(),
        "pdf" => crate::sheet::sheet_pdf(&session.doc, kernel, &sheet)
            .map_err(|e| ApiError::new(Code::Op, e))?,
        _ => crate::sheet::sheet_svg(&session.doc, kernel, &sheet)
            .map_err(|e| ApiError::new(Code::Op, e))?
            .into_bytes(),
    };
    match path {
        Some(path) => {
            let out = paths.output(path, &[format.as_str()], *force)?;
            std::fs::write(&out, bytes)
                .map_err(|e| ApiError::new(Code::Io, format!("寫入圖紙失敗：{e}")))?;
            Ok(format!("已匯出圖紙：{}", out.display()))
        }
        // svg／dxf 是文字，沒給 path 就內容當訊息回傳（pdf 上面已擋）。
        None => Ok(String::from_utf8(bytes).expect("svg／dxf 是 UTF-8 文字")),
    }
}

pub(super) fn apply(
    session: &mut Session,
    kernel: &mut Kernel,
    paths: &Paths,
    op: &Op,
) -> Result<String, ApiError> {
    if matches!(op, Op::ExportSheet { .. }) {
        return export(session, kernel, paths, op);
    }
    let mut msg = String::new();
    for edit in edits(&session.doc, op)? {
        msg = run_checked(session, kernel, Command::Sheet(edit))?;
    }
    Ok(msg)
}

#[cfg(test)]
#[path = "sheets_tests.rs"]
mod tests;
