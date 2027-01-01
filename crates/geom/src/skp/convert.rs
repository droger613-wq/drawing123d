//! `.skp` → GLB → `GlbImport`。

use openskp::{GlbOptions, InstancedGlbOptions, ParseOptions};

use super::codec::ImageCrateCodec;
use super::count::expanded_counts;
use super::{prep, tags};
use crate::glb::{GlbImport, parse_glb};

/// 匯入上限。超過面數直接拒絕；超過擺放數改成依材質合併成少數物件
/// （每個擺放一個物件時，上千個物件會讓物件樹與重繪都變慢）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkpLimits {
    /// 檔案大小上限（位元組）。
    pub max_bytes: usize,
    /// 展開後的面數上限。
    pub max_faces: u64,
    /// 保留群組／元件為個別物件的擺放數上限。
    pub max_placements: u64,
}

impl Default for SkpLimits {
    fn default() -> Self {
        Self {
            max_bytes: 300 * 1024 * 1024,
            max_faces: 2_000_000,
            max_placements: 2_000,
        }
    }
}

/// 解析 `.skp`（SketchUp 3 到 2026 的 classic 與 2021 起的 VFF 格式）。
/// 標記跟著群組／元件進來，關著的維持關著。
/// 每個群組／元件擺放的每種材質各成一個物件，名稱用擺放名或定義名；
/// 根層的散面用 `fallback_name`（通常是檔名）。只匯入面，不匯入線條、
/// 文字、尺寸與剖面。單位：SketchUp 英吋 → GLB 公尺 → mm Z-up。
pub fn parse_skp(bytes: &[u8], fallback_name: &str) -> Result<GlbImport, String> {
    parse_skp_with(bytes, fallback_name, SkpLimits::default())
}

/// 同 `parse_skp`，可指定上限（測試與大型檔案用）。
pub fn parse_skp_with(
    bytes: &[u8],
    fallback_name: &str,
    limits: SkpLimits,
) -> Result<GlbImport, String> {
    if bytes.len() > limits.max_bytes {
        return Err(format!(
            "SKP 檔案太大（{} MB，上限 {} MB）",
            bytes.len() / (1024 * 1024),
            limits.max_bytes / (1024 * 1024)
        ));
    }
    let options = parse_options();
    let model = openskp::parse_skp(bytes, &options).map_err(|e| format!("SKP 解析失敗：{e}"))?;
    // 關著的標記上的也想匯入；會超過上限時只匯入看得到的
    let mut counts = expanded_counts(&model, true)?;
    let keep_off_tags = counts.faces <= limits.max_faces && counts.placements <= limits.max_placements;
    if !keep_off_tags {
        counts = expanded_counts(&model, false)?;
    }
    if counts.faces > limits.max_faces {
        return Err(format!(
            "SKP 模型太大：展開後有 {} 個面，上限 {}（請在 SketchUp 刪減或分批匯出）",
            counts.faces, limits.max_faces
        ));
    }
    let mut warnings = Vec::new();
    if model.unread_root_entities > 0 {
        warnings.push(format!(
            "SKP 有 {} 個頂層物件讀不出來，已略過（模型可能不完整）",
            model.unread_root_entities
        ));
    }
    drop(model);
    let (glb, tags) = if counts.placements <= limits.max_placements {
        instanced_glb(bytes, &options, fallback_name, keep_off_tags)?
    } else {
        warnings.push(format!(
            "群組／元件共 {} 個，超過 {} 個，已依材質合併成少數物件",
            counts.placements, limits.max_placements
        ));
        (flat_glb(bytes, &options)?, tags::Tags::new())
    };
    let mut import = parse_glb(&glb, fallback_name).map_err(|e| {
        if e.contains("沒有可匯入") {
            "SKP 裡沒有可匯入的面（只匯入面，不匯入線條與文字）".to_owned()
        } else {
            format!("SKP 轉出的網格無法匯入：{e}")
        }
    })?;
    tags::read(&mut import, tags);
    rename_generated(&mut import, fallback_name);
    import.source_format = "SKP";
    if counts.hidden > 0 {
        warnings.push(format!(
            "略過 {} 個隱藏的群組／元件（含隱藏標記上的）",
            counts.hidden
        ));
    }
    warnings.append(&mut import.warnings);
    import.warnings = warnings;
    Ok(import)
}

fn parse_options() -> ParseOptions {
    let mut options = ParseOptions::new().with_image_codec(ImageCrateCodec);
    // 線條不匯入，省掉走訪
    options.include_curve_sets = false;
    options
}

fn instanced_glb(
    bytes: &[u8],
    options: &ParseOptions,
    name: &str,
    keep_off_tags: bool,
) -> Result<(Vec<u8>, tags::Tags), String> {
    let mut scene =
        openskp::build_instanced_scene(bytes, options).map_err(|e| format!("SKP 解析失敗：{e}"))?;
    prep::prepare_instanced(&mut scene, keep_off_tags);
    let tags = tags::write(&mut scene);
    // 根層散面掛在根節點上，名稱用檔名
    scene.scene_hierarchy.name = name.to_owned();
    let glb_options = InstancedGlbOptions::new()
        .with_textures(true)
        .with_image_codec(ImageCrateCodec);
    let glb = openskp::to_instanced_glb(&scene, &glb_options).map_err(|e| format!("SKP 轉換失敗：{e}"))?;
    Ok((glb, tags))
}

fn flat_glb(bytes: &[u8], options: &ParseOptions) -> Result<Vec<u8>, String> {
    let mut scene = openskp::build_scene(bytes, options).map_err(|e| format!("SKP 解析失敗：{e}"))?;
    prep::prepare_flat(&mut scene);
    let glb_options = GlbOptions::new()
        .with_textures(true)
        .with_image_codec(ImageCrateCodec);
    openskp::to_glb(&scene, &glb_options).map_err(|e| format!("SKP 轉換失敗：{e}"))
}

/// OpenSKP 自動產生的節點名（"OpenSKP Scene 2" 等）換成檔名。
fn rename_generated(import: &mut GlbImport, fallback_name: &str) {
    for item in &mut import.items {
        for prefix in ["OpenSKP Instanced Scene", "OpenSKP Scene", "OpenSKP Mesh"] {
            if let Some(rest) = item.name.strip_prefix(prefix) {
                item.name = format!("{fallback_name}{rest}");
                break;
            }
        }
    }
}
