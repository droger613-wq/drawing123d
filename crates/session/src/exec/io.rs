//! 文件建立與匯入指令執行。
use doc::{Doc, SceneNode};
use geom::{Geom, MaterialSpec, Transform};
use crate::command::*;
use crate::Session;
use super::helpers::{prim_name_key};

impl Session {
    // 分組 helper 的 arm 與原單一 match 逐字相同；GLB 材質重映射
    // 獨立成 helper，但 history.push 仍在 arm 內先行，整批單筆 Undo 不變。
    pub(crate) fn exec_io(&mut self, cmd: Command) -> Result<String, String> {
        if matches!(
            cmd,
            Command::NewDoc |
            Command::AddPrim { .. } |
            Command::AddMesh { .. } |
            Command::ReplaceMesh { .. }
        ) {
            return self.exec_io_create(cmd);
        }
        if matches!(
            cmd,
            Command::ImportGlb { .. }
        ) {
            return self.exec_io_glb(cmd);
        }
        if matches!(
            cmd,
            Command::ConvertMeshes { .. } |
            Command::ImportStepSingle { .. } |
            Command::ImportStepAssembly { .. }
        ) {
            return self.exec_io_convert_step(cmd);
        }
        unreachable!("exec_io 只接受分派給它的指令")
    }

    fn exec_io_create(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::NewDoc => {
                self.doc = Doc::default();
                self.history.clear();
                self.selection.clear();
                self.dirty = false;
                Ok("已開新空白工作區".into())
            }
            Command::AddPrim { kind, params, t } => {
                self.history.push(&self.doc.to_data());
                let full_params = if params.is_empty() {
                    kind.default_params()
                } else {
                    params
                };
                let id = self.doc.add_auto_solid(
                    Geom::Prim {
                        kind,
                        params: full_params,
                    },
                    t,
                    prim_name_key(kind),
                    kind.display_name(),
                    None,
                );
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已放置{}", kind.display_name()))
            }
            Command::AddMesh { data, hash, name } => {
                self.history.push(&self.doc.to_data());
                let geom = Geom::Mesh {
                    data,
                    hash,
                    name: Some(name.clone()),
                    uv: None,
                };
                let id = self.doc.add_solid(geom, Transform::default(), &name, None);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!(
                    "已匯入網格「{name}」。這是網格不是實體：要布林運算或匯出 STEP，請按「修改」→「網格轉實體」"
                ))
            }
            Command::ReplaceMesh { id, data, hash } => {
                let name = match self.doc.find(&id) {
                    Some(SceneNode::Solid(sol)) => sol.name.clone(),
                    _ => return Err(format!("找不到要套用網格造型的實體：{id}")),
                };
                self.history.push(&self.doc.to_data());
                if let Some(SceneNode::Solid(sol)) = self.doc.find_mut(&id) {
                    sol.geom = Geom::Mesh {
                        data,
                        hash,
                        name: Some(name.clone()),
                        uv: None,
                    };
                    sol.holes.clear();
                    sol.shared_holes.clear();
                }
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已套用網格造型到「{name}」"))
            }
            _ => unreachable!("exec_io 只接受分派給它的指令"),
        }
    }

    fn exec_io_glb(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::ImportGlb { import } => {
                if import.items.is_empty() {
                    return Err("GLB 裡沒有可匯入的物件".into());
                }
                if let Some(rig) = &import.rig {
                    rig.validate()?;
                }
                self.history.push(&self.doc.to_data());
                let format = if import.source_format.is_empty() { "GLB" } else { import.source_format };
                let mat_ids = self.import_glb_materials(&import);
                let count = import.items.len();
                let mut ids: Vec<String> = Vec::with_capacity(count);
                let tags: Vec<_> = import.tags.iter().map(|(name, hidden)| self.doc.import_tag(name, *hidden)).collect();
                for item in import.items {
                    let id = self.doc.add_solid(
                        item.geom,
                        Transform::default(),
                        &item.name,
                        Some(&item.color),
                    );
                    // 名稱保留 GLB 原名；與既有物件重名時加序號
                    let mut name = item.name.clone();
                    let mut suffix = 2;
                    while self
                        .doc
                        .nodes
                        .iter()
                        .any(|n| n.id() != id && n.name() == name)
                    {
                        name = format!("{} {suffix}", item.name);
                        suffix += 1;
                    }
                    if let Some(SceneNode::Solid(solid)) = self.doc.find_mut(&id) {
                        solid.name = name;
                        solid.skin = item.skin;
                        if let Some(mi) = item.material {
                            if let Some(cm_id) = mat_ids.get(mi) {
                                solid.mat = Some(MaterialSpec {
                                    preset: "default".into(),
                                    overlay: false,
                                    custom: Some(cm_id.clone()),
                                });
                            }
                        }
                    }
                    if let Some(tag) = item.tag.and_then(|i| tags.get(i)).and_then(Option::as_deref) {
                        self.doc.assign_tag(std::slice::from_ref(&id), Some(tag))?;
                    }
                    ids.push(id);
                }
                let warn = if import.warnings.is_empty() {
                    String::new()
                } else {
                    format!("；{}", import.warnings.join("；"))
                };
                if let Some(rig) = import.rig {
                    return self.figure_from_import(&ids, rig, &warn);
                }
                self.selection = ids;
                self.dirty = true;
                Ok(format!(
                    "已匯入 {format}（{count} 個物件、{} 個材質）。這是網格不是實體：要布林運算或匯出 STEP，請按「修改」→「網格轉實體」{warn}",
                    mat_ids.len()
                ))
            }
            _ => unreachable!("exec_io 只接受分派給它的指令"),
        }
    }

    fn exec_io_convert_step(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::ConvertMeshes { items } => {
                if items.is_empty() {
                    return Err("沒有可套用的轉換結果".into());
                }
                for (id, geom) in &items {
                    if !matches!(self.doc.find(id), Some(SceneNode::Solid(s)) if matches!(s.geom, Geom::Mesh { .. }))
                    {
                        return Err("只有網格物件可以轉成實體".into());
                    }
                    if !matches!(geom, Geom::Imported { .. }) {
                        return Err("轉換結果必須是實體".into());
                    }
                }
                self.history.push(&self.doc.to_data());
                let count = items.len();
                for (id, geom) in items {
                    self.doc.replace_geom(&id, geom);
                }
                self.dirty = true;
                Ok(format!("已將 {count} 個網格轉成實體"))
            }
            Command::ImportStepSingle {
                data,
                hash,
                name,
                color,
            } => {
                self.history.push(&self.doc.to_data());
                let id = self.add_step_solid(data, hash, &name, color.as_deref());
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已匯入 STEP「{name}」"))
            }
            Command::ImportStepAssembly {
                data,
                hash,
                name,
                asm,
            } => {
                self.history.push(&self.doc.to_data());
                let gid = self.add_step_assembly(&data, &hash, &name, None, &asm);
                if !gid.is_empty() {
                    self.selection = vec![gid];
                }
                self.dirty = true;
                Ok(format!(
                    "已匯入裝配體「{name}」（{} 個實例，共用 {} 個原型）",
                    asm.instances.len(),
                    asm.proto_count
                ))
            }
            _ => unreachable!("exec_io 只接受分派給它的指令"),
        }
    }

    fn import_glb_materials(&mut self, import: &geom::glb::GlbImport) -> Vec<String> {
        // 材質/貼圖 id 換成不衝突的新 id 並重映射引用
        let mut tex_ids: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for tex in &import.textures {
            let mut n = self.doc.textures.len() + tex_ids.len() + 1;
            let mut id = format!("tex_{n}");
            while self.doc.textures.iter().any(|t| t.id == id)
                || tex_ids.values().any(|v| v == &id)
            {
                n += 1;
                id = format!("tex_{n}");
            }
            tex_ids.insert(tex.id.clone(), id.clone());
            let mut stored = tex.clone();
            stored.id = id;
            self.doc.textures.push(stored);
        }
        let mut mat_ids: Vec<String> = Vec::with_capacity(import.materials.len());
        for mat in &import.materials {
            let mut n = self.doc.custom_materials.len() + mat_ids.len() + 1;
            let mut id = format!("cm_{n}");
            while self.doc.custom_materials.iter().any(|m| m.id == id)
                || mat_ids.contains(&id)
            {
                n += 1;
                id = format!("cm_{n}");
            }
            let mut def = mat.clone();
            def.id = id.clone();
            for slot in [
                &mut def.textures.base_color,
                &mut def.textures.metallic_roughness,
                &mut def.textures.normal,
                &mut def.textures.emissive,
                &mut def.textures.occlusion,
            ] {
                if let Some(tref) = slot {
                    match tex_ids.get(&tref.texture) {
                        Some(new_id) => tref.texture = new_id.clone(),
                        None => *slot = None,
                    }
                }
            }
            self.doc.custom_materials.push(def);
            mat_ids.push(id);
        }
        mat_ids
    }
}
