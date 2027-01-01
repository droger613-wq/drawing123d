//! 每幀的 uniform、疊加層與實例資料上傳。

use super::*;

/// 前景筆數接在深度測試筆數之後；上傳被截斷時兩者都要跟著縮，才不會畫到緩衝區外。
pub(super) fn split_counts(drawn: u32, depth: u32, overlay: u32) -> (u32, u32) {
    let depth = depth.min(drawn);
    (depth, overlay.min(drawn - depth))
}

impl GpuViewport {
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
    ) {
        self.upload_env_if_needed(queue, params.environment);
        let (scene_min, scene_max, has_opaque) = self.scene_bounds(params.instances);
        self.sync_mat_cache(device, queue, params.instances);
        let state = self.write_camera_uniform(queue, params, scene_min, scene_max, has_opaque);
        let gizmo_calls = Self::build_gizmo_calls(params);
        let counts = self.upload_overlays(device, queue, params);
        self.upload_instance_uniforms(device, queue, params, &gizmo_calls);
        let _ = self.ensure_targets(device, params.width, params.height);
        let targets = self.targets.as_ref().unwrap();
        let has_pass3 = !gizmo_calls.is_empty() || counts.overlay_line > 0 || counts.overlay_pt > 0;

        // Pass 0a: 陰影深度（渲染預覽；不透明實體投射）
        if state.shadow_on {
            self.shadow_pass(encoder, params);
        }

        // Pass 0b: SSAO G-buffer（半解析度法向＋深度）→ AO
        if state.ssao_on {
            self.ssao_passes(encoder, params, targets);
        }

        // Pass 1: 背景、格線、不透明與透明實體、邊線、面高亮與深度測試草圖線／點
        self.main_pass(encoder, params, targets, &state, &counts, has_pass3);

        // Pass 2: 選取高亮輪廓遮罩（對照主 Pass 深度，區分可見邊與被遮蔽邊）
        if state.any_selected {
            self.selection_mask_pass(encoder, params, targets);
        }

        // Pass 3: 前景疊加線／點與 3D Gizmo／特徵箭頭繪製（清深度並疊加於景深上方）
        if has_pass3 {
            self.overlay_pass(encoder, params, targets, &counts, &gizmo_calls);
        }
    }

    pub(super) fn upload_env_if_needed(&mut self, queue: &wgpu::Queue, environment: RenderEnvironment) {
        // 程序 IBL cubemap 首次 prepare／環境切換時上傳（new 只有 device、無 queue）
        if self.env_current != Some(environment) {
            for mip in 0..ENV_MIPS {
                let size = (ENV_SIZE >> mip).max(1);
                let data = env_mip_data(mip, environment);
                let face_bytes = (size * size * 4) as usize;
                for face in 0..6u32 {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &self.env_tex,
                            mip_level: mip,
                            origin: wgpu::Origin3d {
                                x: 0,
                                y: 0,
                                z: face,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &data[face as usize * face_bytes..(face as usize + 1) * face_bytes],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(size * 4),
                            rows_per_image: Some(size),
                        },
                        wgpu::Extent3d {
                            width: size,
                            height: size,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            self.env_current = Some(environment);
        }
    }

    pub(super) fn scene_bounds(&self, instances: &[RenderInstance]) -> (Vec3, Vec3, bool) {
        // 場景世界包圍盒（陰影相機／地面高度）；無實體時陰影關閉
        let mut scene_min = Vec3::splat(f32::INFINITY);
        let mut scene_max = Vec3::splat(f32::NEG_INFINITY);
        let mut has_opaque = false;
        for inst in instances {
            if let Some(m) = self.meshes.get(&inst.geom_key) {
                if inst.opacity >= 0.99 {
                    has_opaque = true;
                }
                for cx in [m.bbox_min.x, m.bbox_max.x] {
                    for cy in [m.bbox_min.y, m.bbox_max.y] {
                        for cz in [m.bbox_min.z, m.bbox_max.z] {
                            let p = inst.model.transform_point3(Vec3::new(cx, cy, cz));
                            scene_min = scene_min.min(p);
                            scene_max = scene_max.max(p);
                        }
                    }
                }
            }
        }
        (scene_min, scene_max, has_opaque)
    }

    pub(super) fn sync_mat_cache(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[RenderInstance],
    ) {
        // 材質貼圖上傳（0.3 階段 C）：新 key 上傳、不用了釋放
        {
            let mut active: HashSet<String> = HashSet::new();
            for inst in instances {
                if let Some(set) = &inst.texture_set {
                    active.insert(set.0.clone());
                    if !self.mat_cache.contains_key(&set.0) {
                        let bg = Self::upload_texture_set(
                            device,
                            queue,
                            &self.mat_bgl,
                            &self.mat_sampler,
                            &set.1,
                        );
                        self.mat_cache.insert(set.0.clone(), bg);
                    }
                }
            }
            self.mat_cache.retain(|k, _| active.contains(k));
        }
    }

    /// 一幀的相機 uniform 與旗標在此一次算好：陰影／SSAO 只在渲染預覽
    /// 且有不透明實體時開，pass 階段只讀 `FrameState` 不再重算條件。
    pub(super) fn write_camera_uniform(
        &self,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
        scene_min: Vec3,
        scene_max: Vec3,
        has_opaque: bool,
    ) -> FrameState {
        let render_preview = params.mode.is_render_preview();
        let shadow_on = render_preview && has_opaque && scene_min.is_finite();
        let ssao_on = render_preview && params.ssao && has_opaque;
        let (light_vp, ground_z) = if shadow_on {
            let center = (scene_min + scene_max) * 0.5;
            let radius = ((scene_max - scene_min).length() * 0.5).max(1.0);
            (light_view_proj(center, radius), scene_min.z)
        } else {
            (Mat4::IDENTITY, 0.0)
        };
        let aspect = params.width.max(1) as f32 / params.height.max(1) as f32;
        let vp = params.camera.view_proj(aspect);
        let any_selected = params
            .instances
            .iter()
            .any(|i| i.selected && self.meshes.contains_key(&i.geom_key));
        let cam_u = CameraUniform {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            cam_pos: [
                params.camera.pos.x,
                params.camera.pos.y,
                params.camera.pos.z,
                params.grid_z,
            ],
            flags: [
                if params.show_grid && !params.mode.hides_grid() {
                    1.0
                } else {
                    0.0
                },
                params.width.max(1) as f32,
                params.height.max(1) as f32,
                if any_selected { 1.0 } else { 0.0 },
            ],
            render: [
                if render_preview { 1.0 } else { 0.0 },
                params.exposure.clamp(0.05, 8.0),
                // 背景由格線開關衍生：渲染預覽隱藏格線＝全白（陰影保留），顯示＝環境
                if RenderBackground::effective(params.mode, params.show_grid).is_white() {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
            light_view_proj: light_vp.to_cols_array_2d(),
            view_mat: params.camera.view_matrix().to_cols_array_2d(),
            shadow: [
                if shadow_on { 1.0 } else { 0.0 },
                if ssao_on { 1.0 } else { 0.0 },
                params.environment.index(),
                ground_z,
            ],
        };
        queue.write_buffer(&self.cam_buf, 0, bytemuck::bytes_of(&cam_u));
        FrameState {
            any_selected,
            shadow_on,
            ssao_on,
        }
    }

    pub(super) fn build_gizmo_calls(params: &ViewportRenderParams<'_>) -> Vec<GizmoDrawCall> {
        let mut gizmo_calls = match params.gizmo {
            Some(g) if g.visible => {
                build_gizmo_draw_calls(g.mode, g.center, g.scale, g.hover, g.active)
            }
            _ => Vec::new(),
        };
        for (i, fa) in params.feature_arrow.iter().enumerate() {
            let rot = Quat::from_rotation_arc(Vec3::Z, fa.dir.normalize_or(Vec3::Z));
            let s = fa.scale.max(1.0);
            gizmo_calls.push(GizmoDrawCall {
                kind: GizmoMeshKind::Arrow,
                model: Mat4::from_scale_rotation_translation(Vec3::splat(s), rot, fa.origin),
                color: fa.color,
                opacity: 1.0,
                highlighted: fa.hovered,
            });
            // 中心球只畫第一支（微調三支箭頭共用同一個起點）
            if i == 0 {
                gizmo_calls.push(GizmoDrawCall {
                    kind: GizmoMeshKind::Sphere,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::splat(s * 0.075),
                        Quat::IDENTITY,
                        fa.origin,
                    ),
                    color: [0.97, 0.98, 1.0],
                    opacity: 1.0,
                    highlighted: fa.hovered,
                });
            }
        }
        gizmo_calls
    }

    pub(super) fn upload_overlays(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> OverlayCounts {
        // 上傳動態疊加幾何（面高亮／草圖填色、粗線段、端點標記）
        let flat = self.upload_flat_overlay(device, queue, params);
        let (depth_line, overlay_line) = self.upload_thick_overlay(device, queue, params);
        let (depth_pt, overlay_pt) = self.upload_point_overlay(device, queue, params);
        OverlayCounts {
            flat,
            depth_line,
            overlay_line,
            depth_pt,
            overlay_pt,
        }
    }

    pub(super) fn upload_flat_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> u32 {
        let mut flat_verts: Vec<FlatVertex> = Vec::new();
        for fh in params.face_highlights {
            for &p in &fh.tris {
                flat_verts.push(FlatVertex {
                    pos: p,
                    color: fh.color,
                });
            }
        }
        for sf in params.sketch_fills {
            for &p in &sf.tris {
                flat_verts.push(FlatVertex {
                    pos: p,
                    color: sf.color,
                });
            }
        }
        let drawn = Self::upload_dyn_vb(
            device,
            queue,
            &mut self.flat_buf,
            &mut self.flat_cap,
            "d123_flat_buf",
            &flat_verts,
        );
        drawn as u32
    }

    pub(super) fn upload_thick_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> (u32, u32) {
        let mut thick_depth = Vec::new();
        let mut thick_overlay = Vec::new();
        for l in params.thick_lines {
            let g = ThickLineGpu {
                a: l.a.to_array(),
                b: l.b.to_array(),
                width_px: l.width_px,
                color: l.color,
            };
            if l.depth_test {
                thick_depth.push(g);
            } else {
                thick_overlay.push(g);
            }
        }
        let depth_line_count = thick_depth.len() as u32;
        let overlay_line_count = thick_overlay.len() as u32;
        let mut all_thick = thick_depth;
        all_thick.extend(thick_overlay);
        let drawn = Self::upload_dyn_vb(
            device,
            queue,
            &mut self.thick_buf,
            &mut self.thick_cap,
            "d123_thick_buf",
            &all_thick,
        );
        split_counts(drawn as u32, depth_line_count, overlay_line_count)
    }

    pub(super) fn upload_point_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> (u32, u32) {
        let mut pts_depth = Vec::new();
        let mut pts_overlay = Vec::new();
        for p in params.point_markers {
            let g = PointGpu {
                pos: p.pos.to_array(),
                size_px: p.size_px,
                color: p.color,
            };
            if p.depth_test {
                pts_depth.push(g);
            } else {
                pts_overlay.push(g);
            }
        }
        let depth_pt_count = pts_depth.len() as u32;
        let overlay_pt_count = pts_overlay.len() as u32;
        let mut all_pts = pts_depth;
        all_pts.extend(pts_overlay);
        let drawn = Self::upload_dyn_vb(
            device,
            queue,
            &mut self.point_buf,
            &mut self.point_cap,
            "d123_point_buf",
            &all_pts,
        );
        split_counts(drawn as u32, depth_pt_count, overlay_pt_count)
    }

    pub(super) fn upload_instance_uniforms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
        gizmo_calls: &[GizmoDrawCall],
    ) {
        let total_uniforms = params.instances.len() + gizmo_calls.len();
        if total_uniforms > self.inst_cap {
            self.inst_cap = total_uniforms.next_power_of_two();
            self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("d123_inst_buf"),
                size: (self.inst_stride as usize * self.inst_cap) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.inst_bg = Self::make_inst_bg(device, &self.inst_bgl, &self.inst_buf);
        }

        if total_uniforms > 0 {
            let stride = self.inst_stride as usize;
            let mut staging = vec![0u8; stride * total_uniforms];
            for (i, inst) in params.instances.iter().enumerate() {
                let nmat = normal_matrix(inst.model);
                let u = InstanceUniform {
                    model: inst.model.to_cols_array_2d(),
                    normal_mat: nmat.to_cols_array_2d(),
                    color_sel: [
                        inst.color[0],
                        inst.color[1],
                        inst.color[2],
                        if inst.selected { 1.0 } else { 0.0 },
                    ],
                    mat_params: [inst.metalness, inst.roughness, inst.opacity, inst.clearcoat],
                    mat_extra: [
                        inst.texture_kind as f32,
                        if inst.hovered { 1.0 } else { 0.0 },
                        0.0,
                        0.0,
                    ],
                    emissive: [inst.emissive[0], inst.emissive[1], inst.emissive[2], 0.0],
                    tex_params: [
                        inst.texture_scale_mm.max(0.01),
                        if inst.use_uv { 1.0 } else { 0.0 },
                        inst.texture_set.as_ref().map_or(0.0, |set| {
                            let sl = &set.1;
                            (sl.base_color.is_some() as u32
                                | (sl.metallic_roughness.is_some() as u32) << 1
                                | (sl.normal.is_some() as u32) << 2
                                | (sl.emissive.is_some() as u32) << 3
                                | (sl.occlusion.is_some() as u32) << 4)
                                as f32
                        }),
                        inst.alpha_cutoff,
                    ],
                };
                let b = bytemuck::bytes_of(&u);
                staging[i * stride..i * stride + b.len()].copy_from_slice(b);
            }
            for (gi, g) in gizmo_calls.iter().enumerate() {
                let idx = params.instances.len() + gi;
                let nmat = normal_matrix(g.model);
                let u = InstanceUniform {
                    model: g.model.to_cols_array_2d(),
                    normal_mat: nmat.to_cols_array_2d(),
                    color_sel: [g.color[0], g.color[1], g.color[2], g.opacity],
                    mat_params: [0.0, 0.4, g.opacity, 0.0],
                    mat_extra: [0.0, if g.highlighted { 1.0 } else { 0.0 }, 0.0, 0.0],
                    emissive: [0.0; 4],
                    tex_params: [100.0, 0.0, 0.0, 0.0],
                };
                let b = bytemuck::bytes_of(&u);
                staging[idx * stride..idx * stride + b.len()].copy_from_slice(b);
            }
            queue.write_buffer(&self.inst_buf, 0, &staging);
        }
    }
}
