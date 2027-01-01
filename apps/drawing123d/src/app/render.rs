//! 渲染實例組裝與拾取目標收集。

use doc::t_to_mat;
use geom::{MaterialSpec, geom_key};
use glam::DMat4;
use std::collections::HashMap;
use viewport::subpick::{SketchPickTarget, SolidPickTarget};
use viewport_gpu::RenderInstance;
use crate::arrange_ctrl;
use crate::nurbs_ctrl;
use super::state::{App};

impl App {
    /// 渲染實例每幀由文件狀態推導，不快取文件副本；
    /// 網格未算好時用 last_mesh_key 的舊網格，實體不消失。
    pub(crate) fn build_render_instances(&self) -> Vec<RenderInstance> {
        let (preview_top_deltas, hide_target_solid_id) = self.render_preview_deltas();
        let resize = self.resize_preview();
        let mut pattern_copies = self.pattern_preview();
        pattern_copies.extend(self.copy_ghosts());
        let mut instances = Vec::new();
        let import_live = self.import_preview_live();
        // 點零件設角色時，會掉落／被撞才動的零件換上角色色
        let roles = self
            .anim
            .role_picking()
            .then(|| crate::anim::role_ui::role_map(&self.session.doc));
        for flat in crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
        {
            if self.rig_hides(flat.id) || self.shots_hides(flat.id) {
                continue;
            }
            let start = instances.len();
            self.render_flat_instances(
                &flat,
                &pattern_copies,
                hide_target_solid_id.as_deref(),
                &preview_top_deltas,
                resize,
                &import_live,
                &mut instances,
            );
            self.split_painted(&flat, &mut instances, start);
            self.group_fade(flat.top_id, &mut instances[start..]);
            let hex = roles
                .as_ref()
                .and_then(|m| m.get(flat.id))
                .and_then(|k| crate::anim::role_ui::role_hex(*k));
            if let Some(hex) = hex {
                for inst in &mut instances[start..] {
                    let mut tinted = RenderInstance::from_material(
                        inst.geom_key.clone(),
                        inst.model,
                        hex,
                        None,
                        None,
                        false,
                        inst.hovered,
                    );
                    tinted.use_uv = inst.use_uv;
                    *inst = tinted;
                }
            }
        }
        self.render_preview_instances(&mut instances);
        instances
    }

    fn render_preview_deltas(&self) -> (HashMap<String, DMat4>, Option<String>) {
        let mut preview_top_deltas: HashMap<String, DMat4> = HashMap::new();
        // 複製時原件留在原位，複本另外畫（見 copy_series.rs）
        let dragging = !self.gizmo.copying && self.gizmo.drag.as_ref().is_some_and(|d| d.moved);
        if dragging {
            for n in &self.session.doc.nodes {
                if let Some(new_top) = self.gizmo.preview_top_matrix(n) {
                    let old_top = t_to_mat(n.transform());
                    preview_top_deltas.insert(n.id().to_owned(), new_top * old_top.inverse());
                }
            }
        }

        // 預覽取代原實體時隱藏原實體：in-place 特徵（圓角等）與布林
        // 擠出（差集預覽是 host 子集，不隱藏會被原實體完全遮住）。
        let hide_target_solid_id = self
            .feature_session
            .as_ref()
            .filter(|_| self.feature_preview.is_some())
            .and_then(|fs| {
                if fs.is_in_place_solid_feature() {
                    fs.target_solid_id().map(str::to_owned)
                } else {
                    fs.preview_host_id(&self.session)
                }
            });

        for n in &self.session.doc.nodes {
            if let Some(d) = self.input.drag_delta(n.id()) {
                preview_top_deltas.insert(n.id().to_owned(), DMat4::from_translation(d));
            }
        }
        for (id, d) in self.arrange_preview() {
            preview_top_deltas.insert(id, DMat4::from_translation(d));
        }
        (preview_top_deltas, hide_target_solid_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_flat_instances(
        &self,
        flat: &doc::FlatSolid<'_>,
        pattern_copies: &[(String, Vec<DMat4>)],
        hide_target_solid_id: Option<&str>,
        preview_top_deltas: &HashMap<String, DMat4>,
        resize: Option<(&str, DMat4)>,
        import_live: &Option<(
            &geom::CustomMaterial,
            Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
        )>,
        instances: &mut Vec<RenderInstance>,
    ) {
        // 偏差熱力圖開著時不畫原網格，免得它蓋住上色的實體
        if self.analysis.deviation.hides(flat.top_id) {
            return;
        }
        self.render_pattern_copies(flat, pattern_copies, instances);
        if hide_target_solid_id.as_deref() == Some(flat.id) || self.cut_through_preview().is_some_and(|c| c.hides(flat.id)) {
            return;
        }
        let (selected, hovered, k, eff_color, eff_mat, custom, tex_set) =
            self.render_flat_style(flat, import_live);
        self.render_flat_push(
            flat, selected, hovered, k, &eff_color, eff_mat, custom, tex_set,
            preview_top_deltas, resize, instances,
        );
    }

    fn render_pattern_copies(
        &self,
        flat: &doc::FlatSolid<'_>,
        pattern_copies: &[(String, Vec<DMat4>)],
        instances: &mut Vec<RenderInstance>,
    ) {
        for m in pattern_copies
            .iter()
            .filter(|(id, _)| id == flat.top_id)
            .flat_map(|(_, m)| m)
        {
            let mut copy = RenderInstance::from_material(
                geom_key(&flat.geom),
                (*m * flat.world).as_mat4(),
                &flat.color,
                flat.mat,
                self.session.doc.resolve_custom(flat.mat),
                false,
                false,
            );
            copy.opacity = 0.6;
            copy.texture_set = self.texture_set_for(self.session.doc.resolve_custom(flat.mat));
            copy.use_uv = flat.geom.has_uv();
            instances.push(copy);
        }
    }

    // 單一實體的選取/懸停/材質決策集中在 style，push 只負責
    // 依剖面/拖曳預覽/一般三種情形組 RenderInstance。
    fn render_flat_style<'a>(
        &'a self,
        flat: &doc::FlatSolid<'a>,
        import_live: &Option<(
            &'a geom::CustomMaterial,
            Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
        )>,
    ) -> (
        bool,
        bool,
        String,
        std::borrow::Cow<'a, str>,
        Option<&'a MaterialSpec>,
        Option<&'a geom::CustomMaterial>,
        Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
    ) {
        let top_selected = self
            .session
            .selection
            .iter()
            .any(|s| s == flat.top_id || s == flat.id);
        // 有實例選取時只有該實例反白；否則整組（top_id）反白維持既有行為
        let selected = match &self.assembly.selected_instance {
            Some((aid, iid)) if aid == flat.top_id => flat.instance_id == Some(iid.as_str()),
            _ => top_selected,
        };
        // 試玩時不套選取色，才看得到積木設定的顏色
        let playing = self.interact.play().is_some();
        let selected = selected && !playing;
        let hovered = self.erase_marks_top(flat.top_id)
            || !selected && self.hovered_top_id.as_deref() == Some(flat.top_id)
            || !selected && !playing && (self.blocks.marks.contains(flat.top_id) || self.guide.lit.contains(flat.id));
        let preview_key = self
            .mesh_preview_key(flat.id)
            .or_else(|| self.nurbs_edit_preview_key(flat.id))
            .or_else(|| self.figure_mesh_key(flat.id));
        // 檢視轉換結果時不套選取色，才看得清楚新的面與邊線
        let selected = selected && preview_key.is_none();
        let k = preview_key.unwrap_or_else(|| self.display_mesh_key(flat.id, &flat.geom));

        let (eff_color, eff_mat) = if let Some((ids, mat, col)) = &self.mat.live_preview
            && ids.iter().any(|id| id == flat.top_id || id == flat.id)
        {
            (std::borrow::Cow::Owned(col.clone()), Some(mat))
        } else {
            (flat.color.clone(), flat.mat)
        };
        // 0.31.2 匯入對話框的即時預覽：選取的物體換成預覽材質
        let (custom, tex_set) = match import_live {
            Some((m, t)) if top_selected => (Some(*m), t.clone()),
            _ => {
                let c = self.session.doc.resolve_custom(eff_mat);
                (c, self.texture_set_for(c))
            }
        };
        (selected, hovered, k, eff_color, eff_mat, custom, tex_set)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_flat_push(
        &self,
        flat: &doc::FlatSolid<'_>,
        selected: bool,
        hovered: bool,
        k: String,
        eff_color: &str,
        eff_mat: Option<&MaterialSpec>,
        custom: Option<&geom::CustomMaterial>,
        tex_set: Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
        preview_top_deltas: &HashMap<String, DMat4>,
        resize: Option<(&str, DMat4)>,
        instances: &mut Vec<RenderInstance>,
    ) {
        if self.render_flat_section(
            flat, selected, hovered, eff_color, eff_mat, custom, &tex_set, instances,
        ) {
            return;
        }
        // 錄製動畫移動組裝裡的單一零件：拖拉預覽只套在那個零件上
        let rec_inst = self.anim_rec_instance();
        let delta_for_flat = preview_top_deltas.get(flat.top_id).filter(|_| match &rec_inst {
            Some((aid, iid)) if aid == flat.top_id => flat.instance_id == Some(iid.as_str()),
            _ => true,
        });
        if let Some(delta_m) = delta_for_flat {
            // 拖拉中：原位置繪製淡灰殘影，預覽位置繪製完整材質實體
            instances.push(RenderInstance {
                geom_key: k.clone(),
                model: flat.world.as_mat4(),
                color: [0.55, 0.60, 0.66],
                selected: false,
                hovered: false,
                metalness: 0.0,
                roughness: 0.9,
                opacity: 0.24,
                clearcoat: 0.0,
                texture_kind: 0,
                emissive: [0.0; 3],
                texture_set: None,
                texture_scale_mm: 100.0,
                use_uv: false,
                alpha_cutoff: 0.0,
            });
            let moved_world = *delta_m * flat.world;
            let mut inst = RenderInstance::from_material(
                k,
                moved_world.as_mat4(),
                eff_color,
                eff_mat,
                custom,
                selected,
                false,
            );
            inst.texture_set = tex_set.clone();
            inst.use_uv = flat.geom.has_uv();
            instances.push(inst);
        } else {
            let world = match resize {
                Some((id, m)) if id == flat.top_id => m * flat.world,
                _ => flat.world,
            };
            let mut inst = RenderInstance::from_material(
                k,
                world.as_mat4(),
                eff_color,
                eff_mat,
                custom,
                selected,
                hovered,
            );
            inst.texture_set = tex_set.clone();
            inst.use_uv = flat.geom.has_uv();
            instances.push(inst);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_flat_section(
        &self,
        flat: &doc::FlatSolid<'_>,
        selected: bool,
        hovered: bool,
        eff_color: &str,
        eff_mat: Option<&MaterialSpec>,
        custom: Option<&geom::CustomMaterial>,
        tex_set: &Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
        instances: &mut Vec<RenderInstance>,
    ) -> bool {
        // 剖面顯示（0.38.1）：裁切網格已在世界座標，模型矩陣用單位矩陣
        if self.analysis.section_view
            && let Some(ck) = self.analysis.clipped.get(flat.id)
        {
            let mut inst = RenderInstance::from_material(
                ck.clone(),
                DMat4::IDENTITY.as_mat4(),
                eff_color,
                eff_mat,
                custom,
                selected,
                hovered,
            );
            inst.texture_set = tex_set.clone();
            inst.use_uv = flat.geom.has_uv();
            instances.push(inst);
            return true;
        }
        false
    }

    fn render_preview_instances(&self, instances: &mut Vec<RenderInstance>) {
    // 自由曲面工具的預覽網格已在座標系內，模型矩陣用單位矩陣
    if let Some(arrange_ctrl::Arrange::Nurbs(t)) = &self.arrange
        && t.kind != nurbs_ctrl::NurbsKind::Edit
        && let Some(pkey) = &t.preview_key
    {
        instances.push(RenderInstance {
            geom_key: pkey.clone(),
            model: DMat4::IDENTITY.as_mat4(),
            color: [0.18, 0.60, 0.96],
            selected: true,
            hovered: false,
            metalness: 0.12,
            roughness: 0.42,
            opacity: 0.82,
            clearcoat: 0.0,
            texture_kind: 0,
            emissive: [0.0; 3],
            texture_set: None,
            texture_scale_mm: 100.0,
            use_uv: false,
            alpha_cutoff: 0.0,
        });
    }
    let main = self.feature_preview.iter().map(|(pkey, _, world)| (pkey, world));
    let others = self.cut_through_preview().into_iter().flat_map(|c| &c.solids).map(|(key, world)| (key, world));
    for (pkey, world) in main.chain(others) {
        instances.push(RenderInstance {
            geom_key: pkey.clone(),
            model: world.as_mat4(),
            color: [0.18, 0.60, 0.96],
            selected: true,
            hovered: false,
            metalness: 0.12,
            roughness: 0.42,
            opacity: 0.82,
            clearcoat: 0.0,
            texture_kind: 0,
            emissive: [0.0; 3],
            texture_set: None,
            texture_scale_mm: 100.0,
            use_uv: false,
            alpha_cutoff: 0.0,
        });
    }
    }

    pub(crate) fn collect_solid_pick_targets(&self) -> Vec<SolidPickTarget<'_>> {
        super::display::solid_pick_targets(
            &self.session.doc,
            &self.anim,
            self.explode_percent(),
            &self.meshes,
        )
    }

    /// `fallback` 時幾何剛改變、網格還沒算好的實體用上一次的網格拾取：
    /// 共用孔／螺孔待挖連打時，剛挖完的面立刻能再點下一個位置，
    /// 不必等布林網格算完（一般選取維持嚴格，避免面編號對不上）。
    pub(crate) fn collect_solid_pick_targets_fallback(&self, fallback: bool) -> Vec<SolidPickTarget<'_>> {
        if fallback {
            super::display::solid_pick_targets_fallback(
                &self.session.doc,
                &self.anim,
                self.explode_percent(),
                &self.meshes,
                &self.last_mesh_key,
            )
        } else {
            self.collect_solid_pick_targets()
        }
    }

    pub(crate) fn collect_sketch_pick_targets(&self) -> Vec<SketchPickTarget<'_>> {
        crate::anim_ctrl::display_sketches(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter(|sk| self.session.doc.in_open_group(sk.top_id))
            .map(|sk| {
                let sig = sk.node.region_sig();
                let regs = self
                    .sketch_regions
                    .get(&sig)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                SketchPickTarget {
                    sketch_id: sk.node.id.as_str(),
                    top_id: sk.top_id,
                    world: sk.world,
                    entities: &sk.node.entities,
                    regions: regs,
                }
            })
            .collect()
    }
}
