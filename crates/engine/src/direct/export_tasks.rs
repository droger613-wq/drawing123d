//! 匯出類背景任務（桌面寫檔、WASM 回傳位元組）。

use super::*;

/// 每個匯出 helper 都有桌面/wasm 雙路徑：桌面直接寫 path 回訊息，
/// wasm 不能寫檔，改回 ExportBytes 由瀏覽器下載；檔名取 path 的
/// file_name，取不到時用各格式的預設名。
pub(super) fn run_export_task(kernel: &mut OcctManifoldKernel, task: WorkerTask) -> WorkerDone {
    match task {
        WorkerTask::Export2dView {
            path,
            dxf,
            unit,
            solids,
            sketches,
            cam,
        } => export_2d_view_task(kernel, path, dxf, unit, solids, sketches, cam),
        WorkerTask::ExportStep { path, items } => {
            export_step_task(kernel, path, items)
        }
        WorkerTask::SolidPartStep {
            request_id,
            geom,
            matrix,
        } => solid_part_step_task(kernel, request_id, geom, matrix),
        WorkerTask::ExportStl {
            path,
            items,
            linear,
            unit,
        } => export_stl_task(kernel, path, items, linear, unit),
        WorkerTask::Export3mf {
            path,
            items,
            linear,
        } => export_3mf_task(kernel, path, items, linear),
        WorkerTask::ExportGlb {
            path,
            items,
            linear,
        } => export_glb_task(kernel, path, items, linear),
        WorkerTask::ExportAnim {
            path,
            meshes,
            nodes,
            animations,
            linear,
            html,
        } => export_anim_task(kernel, path, meshes, nodes, animations, linear, html),
        _ => unreachable!("run_export_task 只接受分派給它的任務"),
    }
}

fn export_2d_view_task(
    kernel: &mut OcctManifoldKernel,
    path: PathBuf,
    dxf: bool,
    unit: geom::LengthUnit,
    solids: Vec<([f64; 16], Geom)>,
    sketches: Vec<geom::view2d::ViewSketch>,
    cam: ([f64; 3], [f64; 3], [f64; 3]),
) -> WorkerDone {
    let kind = if dxf { "DXF" } else { "SVG" };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let message = kernel
            .export_view_2d(&solids, &sketches, cam, dxf, unit)
            .and_then(|(text, size)| {
                std::fs::write(&path, text)
                    .map_err(|e| format!("寫入 {kind} 失敗：{e}"))?;
                Ok(format!(
                    "已匯出目前視圖為 2D {kind}（{:.1}×{:.1} mm）：{}",
                    size[0],
                    size[1],
                    path.display()
                ))
            });
        WorkerDone::ExportFinished { message }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(if dxf { "view.dxf" } else { "view.svg" })
            .to_owned();
        match kernel.export_view_2d(&solids, &sketches, cam, dxf, unit) {
            Ok((text, size)) => WorkerDone::ExportBytes {
                message: format!(
                    "已匯出目前視圖為 2D {kind}（{:.1}×{:.1} mm）：{filename}",
                    size[0], size[1]
                ),
                filename,
                bytes: text.into_bytes(),
            },
            Err(e) => WorkerDone::ExportFinished { message: Err(e) },
        }
    }
}

fn export_step_task(
    kernel: &mut OcctManifoldKernel,
    path: PathBuf,
    items: Vec<([f64; 16], Geom)>,
) -> WorkerDone {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let message = kernel
            .export_step(&items)
            .and_then(|bytes| {
                std::fs::write(&path, bytes).map_err(|e| format!("寫入 STEP 失敗：{e}"))
            })
            .map(|()| format!("已匯出 STEP：{}", path.display()));
        WorkerDone::ExportFinished { message }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model.step")
            .to_owned();
        match kernel.export_step(&items) {
            Ok(bytes) => WorkerDone::ExportBytes {
                message: format!("已匯出 STEP：{filename}"),
                filename,
                bytes,
            },
            Err(e) => WorkerDone::ExportFinished { message: Err(e) },
        }
    }
}

fn solid_part_step_task(
    kernel: &mut OcctManifoldKernel,
    request_id: u64,
    geom: Geom,
    matrix: [f64; 16],
) -> WorkerDone {
    // matrix 烘進幾何（export_step 內 BRepBuilderAPI_Transform copy），
    // 解析回來的實例擺放應為單位矩陣，session 才會接受
    let result = kernel
        .export_step(&[(matrix, geom)])
        .and_then(|bytes| {
            String::from_utf8(bytes).map_err(|_| "STEP 文字編碼無效".to_owned())
        })
        .and_then(|text| {
            let hash = hash_text(&text);
            let asm = kernel.step_assembly(text.as_bytes(), &hash)?;
            if asm.proto_count != 1 || asm.instances.len() != 1 {
                return Err(
                    "這個實體包含多個分離的實體，無法存成單一零件；請先合併成單一實體"
                        .to_owned(),
                );
            }
            Ok((text, hash, asm))
        });
    WorkerDone::SolidPartStep { request_id, result }
}

fn export_stl_task(
    kernel: &mut OcctManifoldKernel,
    path: PathBuf,
    items: Vec<([f64; 16], Geom)>,
    linear: f64,
    unit: geom::LengthUnit,
) -> WorkerDone {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let message = kernel
            .export_stl(&items, linear)
            .map(|tris| write_binary_stl_unit(&tris, unit))
            .and_then(|bytes| {
                std::fs::write(&path, bytes).map_err(|e| format!("寫入 STL 失敗：{e}"))
            })
            .map(|()| format!("已匯出 STL：{}", path.display()));
        WorkerDone::ExportFinished { message }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model.stl")
            .to_owned();
        match kernel
            .export_stl(&items, linear)
            .map(|tris| write_binary_stl_unit(&tris, unit))
        {
            Ok(bytes) => WorkerDone::ExportBytes {
                message: format!("已匯出 STL：{filename}"),
                filename,
                bytes,
            },
            Err(e) => WorkerDone::ExportFinished { message: Err(e) },
        }
    }
}

fn export_3mf_task(
    kernel: &mut OcctManifoldKernel,
    path: PathBuf,
    items: Vec<ExportItem>,
    linear: f64,
) -> WorkerDone {
    // 逐物件取三角形（世界座標烘入），名稱與實際顯示色一起寫入
    let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
    let mut result: Result<Vec<u8>, String> = Ok(Vec::new());
    for item in &items {
        match kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear) {
            Ok(tris) => tris_list.push(tris),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    if result.is_ok() {
        let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
        let mf_items: Vec<geom::mesh3mf::ThreeMfItem<'_>> = items
            .iter()
            .zip(&tris_list)
            .zip(&colors)
            .map(|((item, tris), color)| geom::mesh3mf::ThreeMfItem {
                tris,
                name: &item.name,
                color: Some(color.as_str()),
            })
            .collect();
        result = geom::mesh3mf::write_3mf_items(&mf_items);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let message = result
            .and_then(|bytes| {
                std::fs::write(&path, bytes).map_err(|e| format!("寫入 3MF 失敗：{e}"))
            })
            .map(|()| format!("已匯出 3MF：{}", path.display()));
        WorkerDone::ExportFinished { message }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model.3mf")
            .to_owned();
        match result {
            Ok(bytes) => WorkerDone::ExportBytes {
                message: format!("已匯出 3MF：{filename}"),
                filename,
                bytes,
            },
            Err(e) => WorkerDone::ExportFinished { message: Err(e) },
        }
    }
}

fn export_glb_task(
    kernel: &mut OcctManifoldKernel,
    path: PathBuf,
    items: Vec<ExportItem>,
    linear: f64,
) -> WorkerDone {
    // 逐物件取三角形（世界座標烘入），名稱與 PBR 材質一起寫入
    let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
    let mut uv_list: Vec<Option<Vec<f32>>> = Vec::with_capacity(items.len());
    let mut result: Result<Vec<u8>, String> = Ok(Vec::new());
    for item in &items {
        // 含 UV 的網格走 soup＋UV 路徑保留 TEXCOORD_0，其餘走 kernel
        if let Some((tris, uv)) = geom::glb::mesh_uv_soup(item) {
            tris_list.push(tris);
            uv_list.push(Some(uv));
            continue;
        }
        match kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear) {
            Ok(tris) => {
                tris_list.push(tris);
                uv_list.push(None);
            }
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    if result.is_ok() {
        let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
        let glb_items: Vec<geom::glb::GlbItem<'_>> = items
            .iter()
            .zip(&tris_list)
            .zip(&uv_list)
            .zip(&colors)
            .map(|(((item, tris), uv), color)| geom::glb::GlbItem {
                tris,
                name: &item.name,
                color: color.as_str(),
                mat: item.mat.as_ref(),
                custom: item.custom.as_ref(),
                double_sided: matches!(&item.geom, Geom::Nurbs { capped: false, .. }),
                uv: uv.as_deref(),
                textures: &item.textures,
            })
            .collect();
        result = geom::glb::write_glb(&glb_items);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let message = result
            .and_then(|bytes| {
                std::fs::write(&path, bytes).map_err(|e| format!("寫入 GLB 失敗：{e}"))
            })
            .map(|()| format!("已匯出 GLB：{}", path.display()));
        WorkerDone::ExportFinished { message }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model.glb")
            .to_owned();
        match result {
            Ok(bytes) => WorkerDone::ExportBytes {
                message: format!("已匯出 GLB：{filename}"),
                filename,
                bytes,
            },
            Err(e) => WorkerDone::ExportFinished { message: Err(e) },
        }
    }
}

fn export_anim_task(
    kernel: &mut OcctManifoldKernel,
    path: PathBuf,
    meshes: Vec<ExportItem>,
    nodes: Vec<geom::glb::GlbSceneNode>,
    animations: Vec<geom::glb::GlbAnimation>,
    linear: f64,
    html: Option<crate::anim_export::HtmlOpts>,
) -> WorkerDone {
    let result = crate::anim_export::scene_export(
        kernel,
        &meshes,
        &nodes,
        &animations,
        linear,
        html.as_ref(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    {
        let kind = if html.is_some() { "HTML" } else { "GLB" };
        let message = result
            .and_then(|bytes| {
                std::fs::write(&path, bytes).map_err(|e| format!("寫入 {kind} 失敗：{e}"))
            })
            .map(|()| match html {
                Some(_) => format!("已匯出 HTML：{}", path.display()),
                None => format!("已匯出 GLB：{}", path.display()),
            });
        WorkerDone::ExportFinished { message }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(if html.is_some() { "animation.html" } else { "model.glb" })
            .to_owned();
        match result {
            Ok(bytes) => WorkerDone::ExportBytes {
                message: match html {
                    Some(_) => format!("已匯出 HTML：{filename}"),
                    None => format!("已匯出 GLB：{filename}"),
                },
                filename,
                bytes,
            },
            Err(e) => WorkerDone::ExportFinished { message: Err(e) },
        }
    }
}
