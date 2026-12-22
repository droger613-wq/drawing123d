//! 陰影、SSAO、主場景、選取輪廓、疊加與 Gizmo 各繪製 pass。

use super::*;

impl GpuViewport {
    pub(super) fn shadow_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
    ) {
        let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_shadow_pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        spass.set_pipeline(&self.shadow_pipeline);
        spass.set_bind_group(0, &self.cam_bg, &[]);
        for (i, inst) in params.instances.iter().enumerate() {
            if inst.opacity < 0.99 {
                continue;
            }
            if let Some(m) = self.meshes.get(&inst.geom_key) {
                let off = (i as u32) * self.inst_stride;
                spass.set_bind_group(1, &self.inst_bg, &[off]);
                spass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                spass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..m.index_count, 0, 0..1);
            }
        }
    }

    pub(super) fn ssao_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
    ) {
        {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_gbuffer_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.g_normal_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.g_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpass.set_pipeline(&self.gbuffer_pipeline);
            gpass.set_bind_group(0, &self.cam_bg, &[]);
            for (i, inst) in params.instances.iter().enumerate() {
                if inst.opacity < 0.99 {
                    continue;
                }
                if let Some(m) = self.meshes.get(&inst.geom_key) {
                    let off = (i as u32) * self.inst_stride;
                    gpass.set_bind_group(1, &self.inst_bg, &[off]);
                    gpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                    gpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..m.index_count, 0, 0..1);
                }
            }
        }
        let mut apass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_ssao_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.ssao_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        apass.set_pipeline(&self.ssao_pipeline);
        apass.set_bind_group(0, &self.cam_bg, &[]);
        apass.set_bind_group(1, &targets.ssao_bg, &[]);
        apass.draw(0..3, 0..1);
    }

    /// Pass 1 主畫面：天空→實體→邊線→深度測試疊加；有 Pass 3 時
    /// MSAA 不 resolve，留給前景疊加畫完再 resolve。
    pub(super) fn main_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
        state: &FrameState,
        counts: &OverlayCounts,
        has_pass3: bool,
    ) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_offscreen_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets.msaa_view.as_ref().unwrap_or(&targets.resolved_view),
                resolve_target: if targets.msaa_view.is_some() && !has_pass3 {
                    Some(&targets.resolved_view)
                } else {
                    None
                },
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.93,
                        g: 0.95,
                        b: 0.97,
                        a: 1.0,
                    }),
                    store: if targets.msaa_view.is_none() || has_pass3 {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: if state.any_selected {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        rpass.set_pipeline(&self.sky_pipeline);
        rpass.set_bind_group(0, &self.cam_bg, &[]);
        rpass.set_bind_group(1, &self.env_bg, &[]);
        rpass.draw(0..3, 0..1);
        self.draw_meshes(&mut rpass, params);
        self.draw_edges_overlays(&mut rpass, params, counts);
    }

    pub(super) fn draw_meshes(
        &self,
        rpass: &mut wgpu::RenderPass<'_>,
        params: &ViewportRenderParams<'_>,
    ) {
        if params.mode != DisplayMode::Wire {
            // 不透明實體先畫
            rpass.set_pipeline(&self.mesh_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_bind_group(2, &self.env_bg, &[]);
            let mut transparent_idx: Vec<(usize, f32)> = Vec::new();
            for (i, inst) in params.instances.iter().enumerate() {
                if inst.opacity < 0.99 {
                    let d2 =
                        (params.camera.pos - inst.model.w_axis.truncate()).length_squared();
                    transparent_idx.push((i, d2));
                    continue;
                }
                if let Some(m) = self.meshes.get(&inst.geom_key) {
                    let off = (i as u32) * self.inst_stride;
                    rpass.set_bind_group(1, &self.inst_bg, &[off]);
                    let mat_bg = inst
                        .texture_set
                        .as_ref()
                        .and_then(|set| self.mat_cache.get(&set.0))
                        .unwrap_or(&self.mat_dummy_bg);
                    rpass.set_bind_group(3, mat_bg, &[]);
                    rpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                    rpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..m.index_count, 0, 0..1);
                }
            }
            // 透明玻璃實體由遠到近繪製
            if !transparent_idx.is_empty() {
                transparent_idx.sort_by(|a, b| b.1.total_cmp(&a.1));
                rpass.set_pipeline(&self.trans_mesh_pipeline);
                rpass.set_bind_group(0, &self.cam_bg, &[]);
                rpass.set_bind_group(2, &self.env_bg, &[]);
                for (i, _) in transparent_idx {
                    let inst = &params.instances[i];
                    if let Some(m) = self.meshes.get(&inst.geom_key) {
                        let off = (i as u32) * self.inst_stride;
                        rpass.set_bind_group(1, &self.inst_bg, &[off]);
                        let mat_bg = inst
                            .texture_set
                            .as_ref()
                            .and_then(|set| self.mat_cache.get(&set.0))
                            .unwrap_or(&self.mat_dummy_bg);
                        rpass.set_bind_group(3, mat_bg, &[]);
                        rpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                        rpass
                            .set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..m.index_count, 0, 0..1);
                    }
                }
            }
        }
    }

    pub(super) fn draw_edges_overlays(
        &self,
        rpass: &mut wgpu::RenderPass<'_>,
        params: &ViewportRenderParams<'_>,
        counts: &OverlayCounts,
    ) {
        rpass.set_pipeline(&self.edge_pipeline);
        rpass.set_bind_group(0, &self.cam_bg, &[]);
        for (i, inst) in params.instances.iter().enumerate() {
            if params.mode.hides_edges() && !inst.selected {
                continue;
            }
            if let Some(m) = self.meshes.get(&inst.geom_key)
                && let Some(eb) = &m.edge_buf
            {
                let off = (i as u32) * self.inst_stride;
                rpass.set_bind_group(1, &self.inst_bg, &[off]);
                rpass.set_vertex_buffer(0, eb.slice(..));
                rpass.draw(0..m.edge_vert_count, 0..1);
            }
        }

        if counts.flat > 0 {
            rpass.set_pipeline(&self.flat_hi_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_vertex_buffer(0, self.flat_buf.slice(..));
            rpass.draw(0..counts.flat, 0..1);
        }
        if counts.depth_line > 0 {
            rpass.set_pipeline(&self.thick_line_depth_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_vertex_buffer(0, self.thick_buf.slice(..));
            rpass.draw(0..6, 0..counts.depth_line);
        }
        if counts.depth_pt > 0 {
            rpass.set_pipeline(&self.point_depth_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_vertex_buffer(0, self.point_buf.slice(..));
            rpass.draw(0..6, 0..counts.depth_pt);
        }
    }

    pub(super) fn selection_mask_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
    ) {
        let mut mpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_sel_mask_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets
                    .sel_msaa_view
                    .as_ref()
                    .unwrap_or(&targets.sel_resolved_view),
                resolve_target: targets
                    .sel_msaa_view
                    .as_ref()
                    .map(|_| &targets.sel_resolved_view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: if targets.sel_msaa_view.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        mpass.set_pipeline(&self.mask_occluded_pipeline);
        mpass.set_bind_group(0, &self.cam_bg, &[]);
        for (i, inst) in params.instances.iter().enumerate() {
            if inst.selected
                && let Some(m) = self.meshes.get(&inst.geom_key)
            {
                let off = (i as u32) * self.inst_stride;
                mpass.set_bind_group(1, &self.inst_bg, &[off]);
                mpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                mpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                mpass.draw_indexed(0..m.index_count, 0, 0..1);
            }
        }
        mpass.set_pipeline(&self.mask_visible_pipeline);
        mpass.set_bind_group(0, &self.cam_bg, &[]);
        for (i, inst) in params.instances.iter().enumerate() {
            if inst.selected
                && let Some(m) = self.meshes.get(&inst.geom_key)
            {
                let off = (i as u32) * self.inst_stride;
                mpass.set_bind_group(1, &self.inst_bg, &[off]);
                mpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                mpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                mpass.draw_indexed(0..m.index_count, 0, 0..1);
            }
        }
    }

    pub(super) fn overlay_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
        counts: &OverlayCounts,
        gizmo_calls: &[GizmoDrawCall],
    ) {
        let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_gizmo_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets.msaa_view.as_ref().unwrap_or(&targets.resolved_view),
                resolve_target: targets.msaa_view.as_ref().map(|_| &targets.resolved_view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: if targets.msaa_view.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if counts.overlay_line > 0 {
            gpass.set_pipeline(&self.thick_line_overlay_pipeline);
            gpass.set_bind_group(0, &self.cam_bg, &[]);
            gpass.set_vertex_buffer(0, self.thick_buf.slice(..));
            gpass.draw(
                0..6,
                counts.depth_line..(counts.depth_line + counts.overlay_line),
            );
        }
        if counts.overlay_pt > 0 {
            gpass.set_pipeline(&self.point_overlay_pipeline);
            gpass.set_bind_group(0, &self.cam_bg, &[]);
            gpass.set_vertex_buffer(0, self.point_buf.slice(..));
            gpass.draw(0..6, counts.depth_pt..(counts.depth_pt + counts.overlay_pt));
        }
        if !gizmo_calls.is_empty() {
            self.draw_gizmo_calls(&mut gpass, params, gizmo_calls);
        }
    }

    pub(super) fn draw_gizmo_calls(
        &self,
        gpass: &mut wgpu::RenderPass<'_>,
        params: &ViewportRenderParams<'_>,
        gizmo_calls: &[GizmoDrawCall],
    ) {
        gpass.set_pipeline(&self.gizmo_pipeline);
        gpass.set_bind_group(0, &self.cam_bg, &[]);
        for (gi, g) in gizmo_calls.iter().enumerate() {
            if g.opacity < 0.99 {
                continue;
            }
            let sub = self.gizmo_meshes.get(g.kind);
            let off = ((params.instances.len() + gi) as u32) * self.inst_stride;
            gpass.set_bind_group(1, &self.inst_bg, &[off]);
            gpass.set_vertex_buffer(0, sub.vertex_buf.slice(..));
            gpass.set_index_buffer(sub.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            gpass.draw_indexed(0..sub.index_count, 0, 0..1);
        }
        gpass.set_pipeline(&self.gizmo_alpha_pipeline);
        gpass.set_bind_group(0, &self.cam_bg, &[]);
        for (gi, g) in gizmo_calls.iter().enumerate() {
            if g.opacity >= 0.99 {
                continue;
            }
            let sub = self.gizmo_meshes.get(g.kind);
            let off = ((params.instances.len() + gi) as u32) * self.inst_stride;
            gpass.set_bind_group(1, &self.inst_bg, &[off]);
            gpass.set_vertex_buffer(0, sub.vertex_buf.slice(..));
            gpass.set_index_buffer(sub.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            gpass.draw_indexed(0..sub.index_count, 0, 0..1);
        }
    }
}
