//! 個人材質庫（與桌面版共用同一個檔案）：列出、匯入貼圖組／GLB、刪除、匯出、合併，
//! 以及把材質庫裡的材質套用到專案、把專案裡的材質加回材質庫。
//! 只給命令列用；MCP 的檔案沙箱碰不到使用者的設定資料夾，不開放。

use crate::ops::{require_top, run_checked};
use crate::project::{self, PROJECT_EXTS};
use crate::{Api, ApiError, ApiResult, Code};
use geom::material_lib::{
    self, ImportImage, ImportOptions, LIBRARY_EXT, LibraryMaterial, MaterialLibrary, PbrSlot,
};
use geom::material_preview::{self, PreviewShape};
use serde_json::{Value, json};
use session::Command;
use std::path::{Path, PathBuf};

/// 材質庫指令的共同參數。`lib` 省略時用桌面版的材質庫檔。
#[derive(Clone, Debug, Default)]
pub struct MaterialArgs {
    pub action: MaterialAction,
    pub lib: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub enum MaterialAction {
    /// 列出材質庫。
    #[default]
    List,
    /// 只分析要匯入的檔案（槽位、解析度建議），不寫入。
    Check {
        files: Vec<String>,
        slots: Vec<String>,
        /// 0.31.2：把組好的材質畫在球或方塊上存成 PNG（和桌面版匯入預覽同一套畫法）。
        preview: Option<String>,
        shape: PreviewShape,
        force: bool,
    },
    /// 匯入貼圖組（png／jpg／zip）與 GLB 內的材質。
    Import {
        files: Vec<String>,
        name: Option<String>,
        /// 最長邊上限；None＝照建議，Some(0)＝保留原圖。
        size: Option<u32>,
        scale_mm: Option<f32>,
        slots: Vec<String>,
    },
    Remove {
        material: String,
    },
    Export {
        out: String,
        force: bool,
    },
    Merge {
        file: String,
    },
    /// 材質庫的材質套用到專案裡的物件（材質跟著存進專案）。
    Apply {
        file: String,
        material: String,
        ids: Vec<String>,
        out: Option<String>,
        in_place: bool,
        force: bool,
    },
    /// 專案裡用到的自訂材質加入材質庫。
    AddFromFile {
        file: String,
        material: String,
    },
}

/// 桌面版材質庫檔的位置（與 GUI 相同規則）。
pub fn default_library_path() -> Option<PathBuf> {
    geom::app_dirs::material_library_file(geom::app_dirs::current_os(), |k| std::env::var_os(k))
}

fn library_path(lib: &Option<String>) -> Result<PathBuf, ApiError> {
    match lib {
        Some(p) => Ok(PathBuf::from(p)),
        None => default_library_path().ok_or_else(|| {
            ApiError::new(Code::Io, "找不到設定資料夾，無法定位材質庫")
                .with_hint("用 --lib 指定材質庫檔案")
        }),
    }
}

fn read_library(path: &Path) -> Result<MaterialLibrary, ApiError> {
    match std::fs::read_to_string(path) {
        Ok(text) => MaterialLibrary::from_json(text.trim_start_matches('\u{feff}'))
            .map_err(|e| ApiError::new(Code::Format, format!("{}：{e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MaterialLibrary::default()),
        Err(e) => Err(ApiError::new(
            Code::Io,
            format!("讀取 {} 失敗：{e}", path.display()),
        )),
    }
}

fn write_library(path: &Path, lib: &MaterialLibrary) -> Result<(), ApiError> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)
            .map_err(|e| ApiError::new(Code::Io, format!("建立 {} 失敗：{e}", dir.display())))?;
    }
    let text = lib
        .to_json()
        .map_err(|e| ApiError::new(Code::Internal, e))?;
    project::write_atomic(path, text.as_bytes())
}

fn slot_names(m: &geom::CustomMaterial) -> Vec<&'static str> {
    let t = &m.textures;
    let mut v = Vec::new();
    if t.base_color.is_some() {
        v.push("base_color");
    }
    if t.normal.is_some() {
        v.push("normal");
    }
    if t.metallic_roughness.is_some() {
        v.push("metallic_roughness");
    }
    if t.occlusion.is_some() {
        v.push("occlusion");
    }
    if t.emissive.is_some() {
        v.push("emissive");
    }
    v
}

fn item_json(item: &LibraryMaterial) -> Value {
    let m = &item.material;
    json!({
        "id": m.id,
        "name": m.name,
        "color": m.display_hex(),
        "metallic": m.metallic,
        "roughness": m.roughness,
        "texture_scale_mm": m.texture_scale_mm,
        "textures": slot_names(m),
        "texture_bytes": item.texture_bytes(),
    })
}

/// 用 id 或名稱找材質；名稱重複時要求改用 id。
fn find_in_library<'a>(
    lib: &'a MaterialLibrary,
    key: &str,
) -> Result<&'a LibraryMaterial, ApiError> {
    if let Some(item) = lib.get(key) {
        return Ok(item);
    }
    let hits: Vec<&LibraryMaterial> = lib
        .materials
        .iter()
        .filter(|m| m.material.name == key)
        .collect();
    match hits.len() {
        1 => Ok(hits[0]),
        0 => Err(
            ApiError::new(Code::NotFound, format!("材質庫裡沒有這個材質：{key}"))
                .with_hint("用 drawing123d-cli material list 查 id 或名稱"),
        ),
        n => Err(
            ApiError::new(Code::Ambiguous, format!("材質庫裡有 {n} 個材質叫「{key}」"))
                .with_hint("請改用 id"),
        ),
    }
}

/// `--slot 檔名=槽位` 解析。
fn parse_slots(raw: &[String]) -> Result<Vec<(String, PbrSlot)>, ApiError> {
    raw.iter()
        .map(|s| {
            let (file, key) = s.rsplit_once('=').ok_or_else(|| {
                ApiError::new(
                    Code::Usage,
                    format!("--slot 格式應為 檔名=槽位（收到：{s}）"),
                )
            })?;
            let slot = PbrSlot::from_key(key.trim()).ok_or_else(|| {
                let all: Vec<&str> = PbrSlot::ALL.iter().map(|s| s.key()).collect();
                ApiError::new(Code::Usage, format!("沒有這個槽位：{key}"))
                    .with_hint(format!("可用：{}", all.join("、")))
            })?;
            Ok((file.trim().to_owned(), slot))
        })
        .collect()
}

/// 讀檔、展開 zip、自動配槽位、算解析度建議（GUI 匯入對話框的同一套流程）。
struct Prepared {
    images: Vec<(String, Vec<u8>, (u32, u32), PbrSlot)>,
    glbs: Vec<(String, material_lib::GlbMaterial)>,
    glb_errors: Vec<String>,
    skipped: usize,
    name: String,
    advice: Option<material_lib::ResolutionAdvice>,
}

fn prepare(files: &[String], slots: &[String]) -> Result<Prepared, ApiError> {
    if files.is_empty() {
        return Err(ApiError::new(
            Code::Usage,
            "請指定要匯入的檔案（png、jpg、zip、glb）",
        ));
    }
    let overrides = parse_slots(slots)?;
    let mut raw = Vec::new();
    for f in files {
        let bytes =
            std::fs::read(f).map_err(|e| ApiError::new(Code::Io, format!("讀取 {f} 失敗：{e}")))?;
        let name = Path::new(f)
            .file_name()
            .map_or_else(|| f.clone(), |n| n.to_string_lossy().into_owned());
        raw.push((name, bytes));
    }
    let expanded =
        material_lib::expand_import_files(raw).map_err(|e| ApiError::new(Code::Format, e))?;
    let mut glbs = Vec::new();
    let mut glb_errors = Vec::new();
    for (file, bytes) in &expanded.glbs {
        match material_lib::materials_from_glb(bytes, file) {
            Ok(found) => glbs.extend(found.into_iter().map(|g| (file.clone(), g))),
            Err(e) => glb_errors.push(format!("{file}：{e}")),
        }
    }
    let names: Vec<&str> = expanded.images.iter().map(|(n, _)| n.as_str()).collect();
    let auto = material_lib::auto_assign(&names);
    let name = material_lib::suggest_material_name(&names);
    let mut images = Vec::new();
    for ((n, bytes), slot) in expanded.images.into_iter().zip(auto) {
        let size = material_lib::image_size(&bytes)
            .map_err(|e| ApiError::new(Code::Format, format!("{n}：{e}")))?;
        let slot = overrides
            .iter()
            .find(|(f, _)| *f == n)
            .map_or(slot, |(_, s)| *s);
        images.push((n, bytes, size, slot));
    }
    for (f, _) in &overrides {
        if !images.iter().any(|(n, ..)| n == f) {
            return Err(ApiError::new(
                Code::NotFound,
                format!("--slot 指定的檔案不在匯入清單裡：{f}"),
            ));
        }
    }
    if images.is_empty() && glbs.is_empty() {
        return Err(match glb_errors.first() {
            Some(e) => ApiError::new(Code::Format, e.clone()),
            None => ApiError::new(Code::Format, "沒有可匯入的貼圖或 GLB 材質"),
        });
    }
    let mut sizes: Vec<(u32, u32)> = images
        .iter()
        .filter(|(_, _, _, s)| s.is_used())
        .map(|(_, _, size, _)| *size)
        .collect();
    sizes.extend(glbs.iter().filter_map(|(_, g)| g.largest));
    let advice = material_lib::set_advice(&sizes);
    Ok(Prepared {
        images,
        glbs,
        glb_errors,
        skipped: expanded.skipped,
        name,
        advice,
    })
}

fn advice_json(a: &Option<material_lib::ResolutionAdvice>) -> Value {
    match a {
        None => Value::Null,
        Some(a) => json!({
            "largest": [a.width, a.height],
            "suggested_max": a.suggested,
            "over_limit": a.over_limit,
            "low": a.low,
            "non_square": a.non_square,
            "message": advice_text(a),
        }),
    }
}

/// 給人看的建議（與 GUI 匯入對話框同一套文字）。
fn advice_text(a: &material_lib::ResolutionAdvice) -> String {
    let max = geom::texture::MAX_TEXTURE_DIM;
    let mut parts = vec![format!("最大的圖是 {}×{}", a.width, a.height)];
    if a.over_limit {
        parts.push(format!(
            "超過 {max} 的部分顯示時用不到，只會讓檔案變大，建議縮到 {}",
            a.suggested
        ));
    } else {
        parts.push(format!("不超過 {max}，可以保留原圖"));
    }
    if a.low {
        parts.push("解析度偏低，近看可能會糊".into());
    }
    if a.non_square {
        parts.push("圖不是正方形，重複貼的時候可能會拉長".into());
    }
    parts.join("；")
}

/// `check --preview` 的圖邊長（像素）。
const PREVIEW_PX: u32 = 512;

/// 畫 `check --preview` 的圖：有用到的貼圖就畫貼圖組成的材質，
/// 沒有就畫第一個 GLB 材質。貼圖先縮到 512 再組，和桌面版預覽一樣。
fn render_check_preview(p: &Prepared, shape: PreviewShape) -> Result<(String, Vec<u8>), ApiError> {
    let fmt = |e: String| ApiError::new(Code::Format, e);
    let item = if p.images.iter().any(|(.., s)| s.is_used()) {
        let mut images = Vec::new();
        for (n, bytes, _, slot) in p.images.iter().filter(|(.., s)| s.is_used()) {
            images.push(ImportImage {
                name: n.clone(),
                bytes: material_lib::preview_image_bytes(bytes, 512)
                    .map_err(|e| fmt(format!("{n}：{e}")))?,
                slot: *slot,
            });
        }
        let opts = ImportOptions {
            name: p.name.clone(),
            max_dim: 0,
            texture_scale_mm: 100.0,
        };
        material_lib::build_material(&images, &opts).map_err(fmt)?
    } else if let Some((_, g)) = p.glbs.first() {
        let mut item = g.item.clone();
        material_lib::fit_library_material(&mut item, 512).map_err(fmt)?;
        item
    } else {
        return Err(ApiError::new(Code::Format, "沒有會用到的貼圖，畫不出預覽"));
    };
    let slots = material_lib::texture_slots(&item);
    let (yaw, pitch) = shape.default_view();
    let rgba =
        material_preview::render_preview(&item.material, &slots, shape, PREVIEW_PX, yaw, pitch);
    let png = crate::snapshot::encode_png(&rgba, PREVIEW_PX, PREVIEW_PX)?;
    Ok((item.material.name, png))
}

fn prepared_json(p: &Prepared) -> Value {
    json!({
        "suggested_name": p.name,
        "images": p.images.iter().map(|(n, _, (w, h), s)| json!({"file": n, "size": [w, h], "slot": s.key()})).collect::<Vec<_>>(),
        "glb_materials": p.glbs.iter().map(|(f, g)| json!({"file": f, "name": g.item.material.name, "largest": g.largest})).collect::<Vec<_>>(),
        "glb_errors": p.glb_errors,
        "skipped": p.skipped,
        "advice": advice_json(&p.advice),
    })
}

impl Api {
    pub fn material(&mut self, a: &MaterialArgs) -> ApiResult {
        let path = library_path(&a.lib)?;
        let lib_display = path.display().to_string();
        match &a.action {
            MaterialAction::List => {
                let lib = read_library(&path)?;
                Ok(json!({
                    "action": "list",
                    "library": lib_display,
                    "materials": lib.materials.iter().map(item_json).collect::<Vec<_>>(),
                }))
            }
            MaterialAction::Check {
                files,
                slots,
                preview,
                shape,
                force,
            } => {
                let p = prepare(files, slots)?;
                let mut data = prepared_json(&p);
                data["action"] = json!("check");
                if let Some(out) = preview {
                    let out_path = self.paths.output(out, &["png"], *force)?;
                    let (label, png) = render_check_preview(&p, *shape)?;
                    project::write_atomic(&out_path, &png)?;
                    data["preview"] = json!({
                        "out": out_path.display().to_string(),
                        "shape": match shape { PreviewShape::Sphere => "sphere", PreviewShape::Cube => "cube" },
                        "material": label,
                        "size": PREVIEW_PX,
                    });
                }
                Ok(data)
            }
            MaterialAction::Import {
                files,
                name,
                size,
                scale_mm,
                slots,
            } => {
                let p = prepare(files, slots)?;
                let max_dim = size.unwrap_or_else(|| p.advice.map_or(0, |a| a.suggested));
                let scale = scale_mm.unwrap_or(100.0);
                if !(scale.is_finite() && scale > 0.0) {
                    return Err(ApiError::new(Code::Schema, "貼圖比例必須大於 0"));
                }
                let mut items = Vec::new();
                if !p.images.is_empty() {
                    let images: Vec<ImportImage> = p
                        .images
                        .iter()
                        .map(|(n, b, _, s)| ImportImage {
                            name: n.clone(),
                            bytes: b.clone(),
                            slot: *s,
                        })
                        .collect();
                    let opts = ImportOptions {
                        name: name
                            .clone()
                            .filter(|n| !n.trim().is_empty())
                            .unwrap_or_else(|| p.name.clone()),
                        max_dim,
                        texture_scale_mm: scale,
                    };
                    items.push(
                        material_lib::build_material(&images, &opts)
                            .map_err(|e| ApiError::new(Code::Op, e))?,
                    );
                }
                for (_, g) in &p.glbs {
                    let mut item = g.item.clone();
                    material_lib::fit_library_material(&mut item, max_dim)
                        .map_err(|e| ApiError::new(Code::Op, e))?;
                    items.push(item);
                }
                let mut lib = read_library(&path)?;
                let imported: Vec<Value> = items.iter().map(item_json).collect();
                for item in items {
                    lib.upsert(item);
                }
                write_library(&path, &lib)?;
                let mut data = prepared_json(&p);
                data["action"] = json!("import");
                data["library"] = json!(lib_display);
                data["max_size"] = json!(max_dim);
                data["imported"] = json!(imported);
                Ok(data)
            }
            MaterialAction::Remove { material } => {
                let mut lib = read_library(&path)?;
                let item = find_in_library(&lib, material)?.clone();
                lib.remove(&item.material.id);
                write_library(&path, &lib)?;
                Ok(json!({"action": "remove", "library": lib_display, "removed": item_json(&item)}))
            }
            MaterialAction::Export { out, force } => {
                let lib = read_library(&path)?;
                let out_path = self.paths.output(out, &[LIBRARY_EXT], *force)?;
                write_library(&out_path, &lib)?;
                Ok(
                    json!({"action": "export", "library": lib_display, "out": out_path.display().to_string(), "count": lib.materials.len()}),
                )
            }
            MaterialAction::Merge { file } => {
                let src_path = self.paths.input(file, &[LIBRARY_EXT, "json"])?;
                let other = read_library(&src_path)?;
                let mut lib = read_library(&path)?;
                let added = lib.merge(other);
                write_library(&path, &lib)?;
                Ok(
                    json!({"action": "merge", "library": lib_display, "file": src_path.display().to_string(), "added": added, "total": lib.materials.len()}),
                )
            }
            MaterialAction::Apply {
                file,
                material,
                ids,
                out,
                in_place,
                force,
            } => {
                if out.is_some() == *in_place {
                    return Err(ApiError::new(
                        Code::Usage,
                        "請指定 --out 或 --in-place 其中一個",
                    ));
                }
                if ids.is_empty() {
                    return Err(ApiError::new(Code::Usage, "請用 --id 指定要套用的物件"));
                }
                let lib = read_library(&path)?;
                let item = find_in_library(&lib, material)?.clone();
                let loaded = project::load(&self.paths, file)?;
                let out_path = match out {
                    Some(o) => Some(self.paths.output(o, &PROJECT_EXTS, *force)?),
                    None => None,
                };
                let mut session = loaded.session;
                require_top(&session.doc, ids)?;
                let message = run_checked(
                    &mut session,
                    &mut self.kernel,
                    Command::UpsertCustomMaterial {
                        material: item.material.clone(),
                        textures: item.textures.clone(),
                        apply_ids: ids.clone(),
                    },
                )?;
                let saved_to =
                    save_project(&session, &loaded.path, &loaded.hash, out_path.as_deref())?;
                Ok(json!({
                    "action": "apply",
                    "library": lib_display,
                    "file": loaded.path.display().to_string(),
                    "out": saved_to,
                    "material": item_json(&item),
                    "ids": ids,
                    "message": message,
                }))
            }
            MaterialAction::AddFromFile { file, material } => {
                let loaded = project::load(&self.paths, file)?;
                let doc = &loaded.session.doc;
                let m = doc.custom_material(material).or_else(|| {
                    let hits: Vec<_> = doc
                        .custom_materials
                        .iter()
                        .filter(|m| m.name == *material)
                        .collect();
                    (hits.len() == 1).then(|| hits[0])
                });
                let m = m.ok_or_else(|| {
                    ApiError::new(
                        Code::NotFound,
                        format!("專案裡沒有這個自訂材質：{material}"),
                    )
                    .with_hint("用 drawing123d-cli info 查 custom_materials")
                })?;
                let item = material_lib::library_item_from(m, &doc.textures);
                let mut lib = read_library(&path)?;
                let added = lib.upsert(item.clone());
                write_library(&path, &lib)?;
                Ok(
                    json!({"action": "add_from_file", "library": lib_display, "material": item_json(&item), "added": added}),
                )
            }
        }
    }
}

/// 存專案：有 out 就另存；否則原地存（先確認沒被改過、留 .bak），與 `run` 相同。
fn save_project(
    session: &session::Session,
    src: &Path,
    hash: &str,
    out: Option<&Path>,
) -> Result<String, ApiError> {
    if let Some(out) = out {
        project::save(session, out)?;
        return Ok(out.display().to_string());
    }
    let current = std::fs::read(src)
        .map_err(|e| ApiError::new(Code::Io, format!("讀取 {} 失敗：{e}", src.display())))?;
    if geom::hash_bytes(&current) != hash {
        return Err(
            ApiError::new(Code::Conflict, "原檔在讀入後已被改動，未寫入")
                .with_hint("請用 --out 另存新檔，或重新執行"),
        );
    }
    let mut bak = src.as_os_str().to_owned();
    bak.push(".bak");
    std::fs::copy(src, &bak).map_err(|e| ApiError::new(Code::Io, format!("建立備份失敗：{e}")))?;
    project::save(session, src)?;
    Ok(src.display().to_string())
}
