//! 疊加層、後處理、預覽管線與環境／材質資源的建立。

use super::*;

impl GpuViewport {
    pub(super) fn create_overlay_pipelines(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        sky_layout: &wgpu::PipelineLayout,
        sample_count: u32,
    ) -> OverlayPipelines {
        let offscreen_depth = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        };
        let flat_hi = Self::flat_hi_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth);
        let thick_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ThickLineGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x3,
                2 => Float32,
                3 => Float32x4
            ],
        };
        let thick_depth = Self::thick_line_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &thick_vb_layout,
            "d123_thick_line_depth_pipeline", wgpu::CompareFunction::LessEqual);
        let thick_overlay = Self::thick_line_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &thick_vb_layout,
            "d123_thick_line_overlay_pipeline", wgpu::CompareFunction::Always);
        let point_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<PointGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x4],
        };
        let point_depth = Self::point_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &point_vb_layout,
            "d123_point_depth_pipeline", wgpu::CompareFunction::LessEqual);
        let point_overlay = Self::point_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &point_vb_layout,
            "d123_point_overlay_pipeline", wgpu::CompareFunction::Always);
        OverlayPipelines {
            flat_hi,
            thick_depth,
            thick_overlay,
            point_depth,
            point_overlay,
        }
    }

    pub(super) fn flat_hi_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_flat_hi_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_flat"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<FlatVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                bias: wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -1.5,
                    clamp: 0.0,
                },
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_flat"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn thick_line_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        thick_vb_layout: &wgpu::VertexBufferLayout<'_>,
        label: &str,
        depth_compare: wgpu::CompareFunction,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_thick_line"),
                buffers: &[Some(thick_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                depth_compare: Some(depth_compare),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_thick_line"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn point_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        point_vb_layout: &wgpu::VertexBufferLayout<'_>,
        label: &str,
        depth_compare: wgpu::CompareFunction,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_point"),
                buffers: &[Some(point_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                depth_compare: Some(depth_compare),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_point"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn create_dyn_buffers(
        device: &wgpu::Device,
    ) -> (wgpu::Buffer, usize, wgpu::Buffer, usize, wgpu::Buffer, usize) {
        let flat_cap = 256usize;
        let flat_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_flat_buf"),
            size: (std::mem::size_of::<FlatVertex>() * flat_cap) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let thick_cap = 256usize;
        let thick_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_thick_buf"),
            size: (std::mem::size_of::<ThickLineGpu>() * thick_cap) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let point_cap = 128usize;
        let point_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_point_buf"),
            size: (std::mem::size_of::<PointGpu>() * point_cap) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (flat_buf, flat_cap, thick_buf, thick_cap, point_buf, point_cap)
    }

    /// 合成後處理資源：blit 把離屏結果（含選取遮罩與 SSAO）合成到
    /// egui 目標格式，SSAO 管線讀 G-buffer 算 AO；兩者都不寫深度。
    pub(super) fn create_post_parts(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        cam_bgl: &wgpu::BindGroupLayout,
        egui_target_format: wgpu::TextureFormat,
    ) -> PostParts {
        let blit_bgl = Self::create_blit_bgl(device);
        let (blit_sampler, depth_sampler, shadow_sampler) = Self::create_samplers(device);
        let blit_pipeline =
            Self::blit_pipeline(device, shader, cam_bgl, &blit_bgl, egui_target_format);
        // SSAO（階段 B）：G-buffer（group1，rg 八面體法向＋ba 16-bit
        // 深度編碼進顏色通道；depth texture 無法合法取樣讀值）→ AO
        let ssao_bgl = Self::create_ssao_bgl(device);
        let ssao_pipeline = Self::ssao_pipeline(device, shader, cam_bgl, &ssao_bgl);
        PostParts {
            blit_bgl,
            blit_sampler,
            depth_sampler,
            shadow_sampler,
            blit_pipeline,
            ssao_bgl,
            ssao_pipeline,
        }
    }

    pub(super) fn create_blit_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        })
    }

    pub(super) fn create_samplers(
        device: &wgpu::Device,
    ) -> (wgpu::Sampler, wgpu::Sampler, wgpu::Sampler) {
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_blit_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let depth_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_depth_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_shadow_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        (blit_sampler, depth_sampler, shadow_sampler)
    }

    pub(super) fn blit_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        cam_bgl: &wgpu::BindGroupLayout,
        blit_bgl: &wgpu::BindGroupLayout,
        egui_target_format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_blit_layout"),
            bind_group_layouts: &[Some(cam_bgl), Some(blit_bgl)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_blit_pipeline"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_blit"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_blit"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: egui_target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn create_ssao_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_ssao_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        })
    }

    pub(super) fn ssao_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        cam_bgl: &wgpu::BindGroupLayout,
        ssao_bgl: &wgpu::BindGroupLayout,
    ) -> wgpu::RenderPipeline {
        let ssao_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_ssao_layout"),
            bind_group_layouts: &[Some(cam_bgl), Some(ssao_bgl)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_ssao_pipeline"),
            layout: Some(&ssao_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_blit"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_ssao"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    /// 渲染預覽專用資源（陰影／G-buffer／env cubemap／材質 dummy）：
    /// 平常編輯模式不繪製這些 pass，但資源先建好，切換預覽不卡頓。
    pub(super) fn create_preview_parts(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layouts: &LayoutParts,
        shadow_sampler: &wgpu::Sampler,
    ) -> PreviewParts {
        // 陰影深度管線（depth-only）與 SSAO G-buffer 管線，共用 scene_layout
        let mesh_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let shadow_pipeline =
            Self::shadow_pipeline(device, shader, &layouts.scene, &mesh_vb_layout);
        let gbuffer_pipeline =
            Self::gbuffer_pipeline(device, shader, &layouts.scene, &mesh_vb_layout);
        let shadow_view = Self::create_shadow_view(device);
        let (env_tex, env_bg) = Self::create_env_resources(
            device, &layouts.env_bgl, &shadow_view, shadow_sampler);
        let (mat_sampler, mat_dummy_bg) = Self::create_mat_dummy(device, &layouts.mat_bgl);
        PreviewParts {
            shadow_pipeline,
            gbuffer_pipeline,
            shadow_view,
            env_tex,
            env_bg,
            mat_sampler,
            mat_dummy_bg,
        }
    }

    pub(super) fn shadow_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_shadow_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn gbuffer_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_gbuffer_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_gbuffer"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_gbuffer"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(super) fn create_shadow_view(device: &wgpu::Device) -> wgpu::TextureView {
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_shadow_map"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        shadow_view
    }

    pub(super) fn create_env_resources(
        device: &wgpu::Device,
        env_bgl: &wgpu::BindGroupLayout,
        shadow_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
    ) -> (wgpu::Texture, wgpu::BindGroup) {
        let env_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_env_cube"),
            size: wgpu::Extent3d {
                width: ENV_SIZE,
                height: ENV_SIZE,
                depth_or_array_layers: 6,
            },
            mip_level_count: ENV_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let env_view = env_tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("d123_env_cube_view"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_env_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let env_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_env_bg"),
            layout: env_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&env_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&env_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
            ],
        });
        (env_tex, env_bg)
    }

    pub(super) fn create_mat_dummy(
        device: &wgpu::Device,
        mat_bgl: &wgpu::BindGroupLayout,
    ) -> (wgpu::Sampler, wgpu::BindGroup) {
        // 無貼圖時的 dummy bind group（1x1 白，槽位旗標為 0 不取樣）
        let mat_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_mat_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_mat_dummy"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dummy_view = dummy_tex.create_view(&Default::default());
        let mat_dummy_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_mat_dummy_bg"),
            layout: mat_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&mat_sampler),
                },
            ],
        });
        (mat_sampler, mat_dummy_bg)
    }
}
