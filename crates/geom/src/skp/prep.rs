//! 轉 GLB 前整理 OpenSKP 的場景：
//! - 隱藏的群組／元件擺放不匯入；在關著的標記（tag）上的，放得下才匯入。
//! - SketchUp 的面有正反兩面，OpenSKP 把背面另外輸出成反向三角形；
//!   Drawing123D 的網格是單面的，背面複本會變成重疊的雙層面，
//!   之後轉實體也會失敗，所以只留正面，並把沒用到的頂點收掉。

use std::collections::{BTreeMap, HashSet};

use openskp::{GlbPrimitive, InstancedNode, InstancedScene, LocalPrimitive, Scene};

fn layer_is_hidden(layer_hidden: &BTreeMap<String, bool>, layer: &str) -> bool {
    !layer.is_empty() && layer_hidden.get(layer).copied().unwrap_or(false)
}

/// 保留群組／元件的場景：剪掉隱藏擺放，拿掉背面複本。
/// 關著的標記上的擺放，`keep_off_tags` 為真時留著。
pub(super) fn prepare_instanced(scene: &mut InstancedScene, keep_off_tags: bool) {
    let none = BTreeMap::new();
    let layer_hidden = if keep_off_tags { &none } else { &scene.layer_hidden };
    prune_nodes(&mut scene.scene_hierarchy, layer_hidden);
    for res in &mut scene.mesh_resources {
        res.primitives.retain(|p| !p.unpainted_back);
        for p in &mut res.primitives {
            strip_local(p);
        }
        res.primitives.retain(|p| !p.indices.is_empty());
    }
}

fn prune_nodes(node: &mut InstancedNode, layer_hidden: &BTreeMap<String, bool>) {
    node.children.retain(|c| {
        c.hidden != Some(true) && !layer_is_hidden(layer_hidden, &c.layer)
    });
    for child in &mut node.children {
        prune_nodes(child, layer_hidden);
    }
}

/// 依材質合併的場景：剪掉隱藏標記上的網格，拿掉背面複本。
/// （隱藏擺放 OpenSKP 在這條路徑預設就不輸出。）
pub(super) fn prepare_flat(scene: &mut Scene) {
    let hidden_meshes: HashSet<String> = scene
        .mesh_index
        .iter()
        .filter(|(_, m)| layer_is_hidden(&scene.layer_hidden, &m.layer))
        .map(|(k, _)| k.clone())
        .collect();
    scene
        .glb_primitives
        .retain(|p| !p.unpainted_back && !hidden_meshes.contains(&p.geom_name));
    for p in &mut scene.glb_primitives {
        strip_glb(p);
    }
    scene.glb_primitives.retain(|p| !p.indices.is_empty());
}

fn strip_local(p: &mut LocalPrimitive) {
    strip_back(
        &mut p.positions,
        &mut p.normals,
        &mut p.uvs,
        &mut p.indices,
        &mut p.back_triangles,
    );
}

fn strip_glb(p: &mut GlbPrimitive) {
    strip_back(
        &mut p.positions,
        &mut p.normals,
        &mut p.uvs,
        &mut p.indices,
        &mut p.back_triangles,
    );
}

/// 刪掉 `back` 列出的三角形（三角形序號），再把沒用到的頂點收掉並重編索引。
/// 法向量／UV 只有在長度和頂點數對得上時才跟著收；對不上就清空，
/// 避免輸出長度不一致的 GLB。
pub(super) fn strip_back(
    positions: &mut Vec<f32>,
    normals: &mut Vec<f32>,
    uvs: &mut Vec<f32>,
    indices: &mut Vec<u32>,
    back: &mut Vec<u32>,
) {
    if back.is_empty() {
        return;
    }
    let tri_count = indices.len() / 3;
    let skip: HashSet<usize> = back
        .iter()
        .map(|&t| t as usize)
        .filter(|&t| t < tri_count)
        .collect();
    back.clear();
    if skip.is_empty() {
        return;
    }
    let nv = positions.len() / 3;
    let has_normals = normals.len() == nv * 3;
    let has_uvs = uvs.len() == nv * 2;
    let mut remap = vec![u32::MAX; nv];
    let (mut pos, mut nor, mut uv) = (Vec::new(), Vec::new(), Vec::new());
    let mut out = Vec::with_capacity(indices.len());
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        if skip.contains(&t) || tri.iter().any(|&i| i as usize >= nv) {
            continue;
        }
        for &i in tri {
            let i = i as usize;
            if remap[i] == u32::MAX {
                remap[i] = (pos.len() / 3) as u32;
                pos.extend_from_slice(&positions[i * 3..i * 3 + 3]);
                if has_normals {
                    nor.extend_from_slice(&normals[i * 3..i * 3 + 3]);
                }
                if has_uvs {
                    uv.extend_from_slice(&uvs[i * 2..i * 2 + 2]);
                }
            }
            out.push(remap[i]);
        }
    }
    *positions = pos;
    *normals = nor;
    *uvs = uv;
    *indices = out;
}
