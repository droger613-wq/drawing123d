//! 離屏目標、網格與貼圖上傳。

use super::*;

/// 單一緩衝區最多放得下幾筆 `elem_size` 位元組的資料。取 12 的倍數，
/// 截斷時三角形（3 點）不會被切開，大小也必為 4 位元組的倍數。
pub(super) fn max_elements(elem_size: usize, max_buffer_size: u64) -> usize {
    let n = max_buffer_size / elem_size.max(1) as u64;
    usize::try_from(n - n % 12).unwrap_or(usize::MAX - usize::MAX % 12)
}

/// 擴充後的容量：平常取 2 的次方減少重配次數，但不超過上限。
/// `len` 須已不大於 `max_len`。
pub(super) fn grown_capacity(len: usize, max_len: usize) -> usize {
    len.checked_next_power_of_two().unwrap_or(max_len).min(max_len)
}

impl GpuViewport {
    /// 上傳動態頂點／實例資料，回傳實際放得下的筆數。繪製筆數必須以回傳值為準：
    /// 超出顯示卡單一緩衝區上限的部分不畫，而不是讓 wgpu 驗證失敗、整個程式中止。
    pub(super) fn upload_dyn_vb<T: Pod>(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        buf: &mut wgpu::Buffer,
        cap: &mut usize,
        label: &str,
        data: &[T],
    ) -> usize {
        let elem = std::mem::size_of::<T>();
        let max_len = max_elements(elem, device.limits().max_buffer_size);
        let data = &data[..data.len().min(max_len)];
        if data.is_empty() {
            return 0;
        }
        if data.len() > *cap {
            *cap = grown_capacity(data.len(), max_len);
            *buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (elem * *cap) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(buf, 0, bytemuck::cast_slice(data));
        data.len()
    }

    pub(super) fn make_inst_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_inst_bg"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: buf,
                    offset: 0,
                    size: std::num::NonZeroU64::new(std::mem::size_of::<InstanceUniform>() as u64),
                }),
            }],
        })
    }

    pub(super) fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) -> &RenderTargets {
        let w = width.max(1);
        let h = height.max(1);
        let recreate = self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != w || t.height != h);
        if recreate {
            let size = wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            };
            let mk_tex = |label, samples, usage, format| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let msaa_view = (self.sample_count > 1).then(|| {
                mk_tex(
                    "d123_msaa_color",
                    self.sample_count,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                    OFFSCREEN_FORMAT,
                )
                .create_view(&Default::default())
            });
            let resolved_tex = mk_tex(
                "d123_resolved_color",
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                OFFSCREEN_FORMAT,
            );
            let depth_tex = mk_tex(
                "d123_depth",
                self.sample_count,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                wgpu::TextureFormat::Depth32Float,
            );
            let sel_msaa_view = (self.sample_count > 1).then(|| {
                mk_tex(
                    "d123_sel_msaa",
                    self.sample_count,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                    OFFSCREEN_FORMAT,
                )
                .create_view(&Default::default())
            });
            let sel_resolved_tex = mk_tex(
                "d123_sel_resolved",
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                OFFSCREEN_FORMAT,
            );

            let resolved_view = resolved_tex.create_view(&Default::default());
            let sel_resolved_view = sel_resolved_tex.create_view(&Default::default());
            // SSAO G-buffer 與 AO 結果（半解析度，效能底線）
            let half = wgpu::Extent3d {
                width: (w / 2).max(1),
                height: (h / 2).max(1),
                depth_or_array_layers: 1,
            };
            let mk_half = |label, format, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: half,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let g_normal_view = mk_half(
                "d123_g_normal",
                OFFSCREEN_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default());
            // 只作 G-buffer pass 的深度附件（遮擋），不再綁定取樣：
            // 深度值由 fs_gbuffer 編碼進 g_normal 的 ba 通道。
            let g_depth_view = mk_half(
                "d123_g_depth",
                wgpu::TextureFormat::Depth32Float,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&Default::default());
            let ssao_view = mk_half(
                "d123_ssao",
                OFFSCREEN_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default());
            let ssao_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("d123_ssao_bg"),
                layout: &self.ssao_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&g_normal_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.depth_sampler),
                    },
                ],
            });
            let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("d123_blit_bg"),
                layout: &self.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&resolved_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&sel_resolved_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&ssao_view),
                    },
                ],
            });
            self.targets = Some(RenderTargets {
                width: w,
                height: h,
                msaa_view,
                resolved_view,
                depth_view: depth_tex.create_view(&Default::default()),
                sel_msaa_view,
                sel_resolved_view,
                blit_bg,
                g_normal_view,
                g_depth_view,
                ssao_view,
                ssao_bg,
            });
        }
        self.targets.as_ref().unwrap()
    }

    pub fn upload_mesh(&mut self, device: &wgpu::Device, key: &str, dm: &DisplayMesh) {
        if self.meshes.contains_key(key) {
            return;
        }
        let nv = dm.positions.len() / 3;
        if nv == 0 || dm.indices.is_empty() {
            return;
        }
        // 超出單一緩衝區上限的網格不上傳：畫不出來，但不能讓程式中止
        let max = device.limits().max_buffer_size;
        let vertex_bytes = (nv * std::mem::size_of::<MeshVertex>()) as u64;
        let index_bytes = std::mem::size_of_val(dm.indices.as_slice()) as u64;
        let edge_bytes = std::mem::size_of_val(dm.edges.as_slice()) as u64;
        if vertex_bytes > max || index_bytes > max || edge_bytes > max {
            return;
        }
        let mut verts = Vec::with_capacity(nv);
        let mut bbox_min = Vec3::splat(f32::INFINITY);
        let mut bbox_max = Vec3::splat(f32::NEG_INFINITY);
        for i in 0..nv {
            let k = i * 3;
            let p = Vec3::new(dm.positions[k], dm.positions[k + 1], dm.positions[k + 2]);
            bbox_min = bbox_min.min(p);
            bbox_max = bbox_max.max(p);
            let uv = if dm.uv.len() >= nv * 2 {
                [dm.uv[i * 2], dm.uv[i * 2 + 1]]
            } else {
                [0.0, 0.0]
            };
            verts.push(MeshVertex {
                pos: p.to_array(),
                norm: [dm.normals[k], dm.normals[k + 1], dm.normals[k + 2]],
                uv,
            });
        }
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("d123_mesh_vb"),
            contents: bytemuck::cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("d123_mesh_ib"),
            contents: bytemuck::cast_slice(&dm.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let edge_vert_count = (dm.edges.len() / 3) as u32;
        let edge_buf = (!dm.edges.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("d123_edge_vb"),
                contents: bytemuck::cast_slice(&dm.edges),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        self.meshes.insert(
            key.to_owned(),
            GpuMeshEntry {
                vertex_buf,
                index_buf,
                index_count: dm.indices.len() as u32,
                edge_buf,
                edge_vert_count,
                bbox_min,
                bbox_max,
            },
        );
    }

    pub fn retain_meshes(&mut self, active_keys: &HashSet<String>) {
        self.meshes.retain(|k, _| active_keys.contains(k));
    }

    /// 上傳一組材質貼圖槽位（0.3 階段 C）：base/emissive 用 sRGB 格式
    /// （GPU 解碼 linear），其餘 linear；CPU 生成 mip（box 平均）。
    /// 缺槽位以 dummy 白貼圖代填，shader 以旗標決定是否取樣。
    pub(super) fn upload_texture_set(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        slots: &TextureSlots,
    ) -> wgpu::BindGroup {
        fn mip_chain(w: u32, h: u32, rgba: &[u8]) -> Vec<(u32, u32, Vec<u8>)> {
            let mut levels = vec![(w, h, rgba.to_vec())];
            loop {
                let (pw, ph, prev) = levels.last().unwrap();
                if *pw <= 1 && *ph <= 1 {
                    break;
                }
                let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
                let mut next = vec![0u8; (nw * nh * 4) as usize];
                for y in 0..nh {
                    for x in 0..nw {
                        for c in 0..4 {
                            let mut sum = 0u32;
                            let mut cnt = 0u32;
                            for dy in 0..2 {
                                for dx in 0..2 {
                                    let sx = (x * 2 + dx).min(pw - 1);
                                    let sy = (y * 2 + dy).min(ph - 1);
                                    sum += prev[((sy * pw + sx) * 4) as usize + c] as u32;
                                    cnt += 1;
                                }
                            }
                            next[((y * nw + x) * 4) as usize + c] = (sum / cnt) as u8;
                        }
                    }
                }
                levels.push((nw, nh, next));
            }
            levels
        }
        let mut views: Vec<wgpu::TextureView> = Vec::new();
        let slot_list = [
            (slots.base_color.as_ref(), true),
            (slots.metallic_roughness.as_ref(), false),
            (slots.normal.as_ref(), false),
            (slots.emissive.as_ref(), true),
            (slots.occlusion.as_ref(), false),
        ];
        for (slot, srgb) in slot_list {
            let (w, h, rgba) = match slot {
                Some(t)
                    if t.width > 0
                        && t.height > 0
                        && t.rgba.len() >= (t.width * t.height * 4) as usize =>
                {
                    (t.width, t.height, t.rgba.clone())
                }
                _ => (1, 1, vec![255, 255, 255, 255]),
            };
            let levels = mip_chain(w, h, &rgba);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("d123_mat_tex"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if srgb {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (mip, (lw, lh, data)) in levels.iter().enumerate() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: mip as u32,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(lw * 4),
                        rows_per_image: Some(*lh),
                    },
                    wgpu::Extent3d {
                        width: *lw,
                        height: *lh,
                        depth_or_array_layers: 1,
                    },
                );
            }
            views.push(tex.create_view(&Default::default()));
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_mat_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&views[2]),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&views[3]),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&views[4]),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }
}
