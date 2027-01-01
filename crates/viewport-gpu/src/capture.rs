//! 離屏截圖與貼回 egui。

use super::*;

impl GpuViewport {
    /// 任意解析度離屏截圖（0.30.6）：以請求尺寸重跑一幀 `prepare`，
    /// 再用畫面同一條 blit 合成（SSAO＋選取輪廓）畫進擷取貼圖並讀回。
    /// 呼叫端須在顯示尺寸的 `prepare` 之前呼叫：本函式先 submit 擷取
    /// 工作，之後顯示幀的 uniform 寫入才排進佇列，兩幀互不干擾。
    /// 結果經 `req.sink` 回傳；原生版同步 poll 等讀回，WASM 非同步 callback。
    pub fn capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
        req: &CaptureRequest,
    ) {
        let fail = |sink: &CaptureSink, msg: String| {
            if let Ok(mut s) = sink.lock() {
                *s = Some(Err(msg));
            }
        };
        let (w, h) = (req.width.max(1), req.height.max(1));
        let max_dim = device.limits().max_texture_dimension_2d;
        if w > max_dim || h > max_dim {
            fail(
                &req.sink,
                format!("{w}x{h} exceeds GPU texture limit {max_dim}"),
            );
            return;
        }
        let padded_row = (w * 4).div_ceil(256) * 256;
        if u64::from(padded_row) * u64::from(h) > device.limits().max_buffer_size {
            fail(
                &req.sink,
                format!("{w}x{h} exceeds GPU buffer limit"),
            );
            return;
        }
        let bgra = match self.target_format {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            other => {
                fail(&req.sink, format!("unsupported capture format {other:?}"));
                return;
            }
        };
        // 螢幕像素寬的粗線／標記依擷取倍率縮放，放大解析度時相對粗細不變
        // （拓撲邊線是 1px GPU 線段，高解析度下相對變細，靠 MSAA 抗鋸齒）。
        let scale = w as f32 / params.width.max(1) as f32;
        let thick_lines: Vec<ThickLineSegment> = params
            .thick_lines
            .iter()
            .map(|l| ThickLineSegment {
                width_px: l.width_px * scale,
                ..*l
            })
            .collect();
        let point_markers: Vec<PointMarker> = params
            .point_markers
            .iter()
            .map(|pt| PointMarker {
                size_px: pt.size_px * scale,
                ..*pt
            })
            .collect();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("d123_capture_encoder"),
        });
        self.prepare(
            device,
            queue,
            &mut encoder,
            &ViewportRenderParams {
                width: w,
                height: h,
                camera: params.camera,
                mode: params.mode,
                show_grid: params.show_grid,
                grid_z: params.grid_z,
                exposure: params.exposure,
                environment: params.environment,
                background: params.background,
                ssao: params.ssao,
                instances: params.instances,
                gizmo: params.gizmo,
                face_highlights: params.face_highlights,
                sketch_fills: params.sketch_fills,
                thick_lines: &thick_lines,
                point_markers: &point_markers,
                feature_arrow: params.feature_arrow,
            },
        );
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_capture_color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        {
            let targets = self.targets.as_ref().expect("prepare 建立 targets");
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_capture_blit_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, &self.cam_bg, &[]);
            pass.set_bind_group(1, &targets.blit_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        // copy_texture_to_buffer 的列寬須 256 對齊（padded_row 見上）
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_capture_readback"),
            size: u64::from(padded_row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(h),
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        let sink = req.sink.clone();
        let readback = buf.clone();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let out = result.map_err(|e| e.to_string()).and_then(|()| {
                let mapped = readback
                    .slice(..)
                    .get_mapped_range()
                    .map_err(|e| e.to_string())?;
                let row = (w * 4) as usize;
                let mut rgba = Vec::with_capacity(row * h as usize);
                for y in 0..h as usize {
                    let start = y * padded_row as usize;
                    rgba.extend_from_slice(&mapped[start..start + row]);
                }
                drop(mapped);
                readback.unmap();
                if bgra {
                    for px in rgba.chunks_exact_mut(4) {
                        px.swap(0, 2);
                    }
                }
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                Ok(CapturedImage {
                    width: w,
                    height: h,
                    rgba,
                })
            });
            if let Ok(mut s) = sink.lock() {
                *s = Some(out);
            }
        });
        // 原生版同步等讀回 callback；WASM 的 poll 是 no-op 且 callback
        // 由事件迴圈驅動，不可阻塞（WebGL2 亦同）。
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
    }

    pub fn paint_blit(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        if let Some(t) = &self.targets {
            render_pass.set_pipeline(&self.blit_pipeline);
            render_pass.set_bind_group(0, &self.cam_bg, &[]);
            render_pass.set_bind_group(1, &t.blit_bg, &[]);
            render_pass.draw(0..3, 0..1);
        }
    }
}
