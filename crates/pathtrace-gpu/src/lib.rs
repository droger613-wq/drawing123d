//! GPU 擬真算繪（原型 G0）：把 automation 的 CPU 路徑追蹤搬到 wgpu compute shader。
//!
//! - 場景由 automation 攤平（[`automation::pathtrace_prep`]，CPU 建 BVH），這裡只上傳與執行。
//! - 每次送出一批樣本就等 GPU 做完，單批控制在約 100 萬條相機射線，避免 Windows
//!   顯示卡逾時重置（TDR，預設 2 秒）。
//! - 降噪與色調映射在 CPU 端做，與 CPU 版共用同一個函式。
//! - 啟動時 [`install`] 掛進 automation；第一次算圖才建立裝置。失敗時 automation 的
//!   auto 模式自動改用 CPU。
//!
//! 只給桌面與 CLI 用；網頁版預設 WebGL2 沒有 compute shader，不掛。

use automation::denoise::{Layers, Pixel, denoise};
use automation::pathtrace::worker_count;
use automation::pathtrace_prep::{TracePrep, tonemap_sum};
use automation::render_engine::{GpuTracer, Quality};
use std::sync::{Mutex, OnceLock};
use wgpu::util::DeviceExt;

/// 每批最多幾條相機射線（像素 × 樣本）。影子邊緣每條要多查幾次，所以不能太多。
const RAYS_PER_BATCH: u64 = 1_000_000;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    cam_r: [f32; 4],
    cam_u: [f32; 4],
    cam_d: [f32; 4],
    light: [f32; 4],
    center: [f32; 4],
    dims: [u32; 4],
    info: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuNode {
    lo: [f32; 3],
    a: u32,
    hi: [f32; 3],
    count: u32,
}

struct Ctx {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    name: String,
    software: bool,
}

/// wgpu 後端；裝置延後到第一次算圖才建立，結果（含失敗原因）快取起來。
#[derive(Default)]
pub struct WgpuTracer {
    ctx: OnceLock<Result<Ctx, String>>,
    busy: Mutex<()>,
}

/// 掛進 automation（桌面主程式與 CLI 啟動時呼叫）。已掛過回 false。
pub fn install() -> bool {
    automation::render_engine::install_gpu_tracer(Box::new(WgpuTracer::default()))
}

impl GpuTracer for WgpuTracer {
    fn render(&self, prep: &TracePrep, quality: Quality, allow_software: bool) -> Result<Vec<u8>, String> {
        let ctx = self.ctx.get_or_init(init).as_ref().map_err(|e| e.clone())?;
        if ctx.software && !allow_software {
            return Err(format!("只有軟體模擬的 GPU（{}），改用 CPU", ctx.name));
        }
        let _guard = self.busy.lock().map_err(|_| "GPU 算繪鎖損壞".to_owned())?;
        let quality = Quality { spp: quality.spp.clamp(1, 256), ..quality };
        let mut sums = render_sums(ctx, prep, quality)?;
        let sum = if quality.denoise {
            denoise(layers(prep, quality.spp, &sums), worker_count(prep.height as usize))
        } else {
            sums.swap_remove(0)
        };
        Ok(tonemap_sum(&sum, quality.spp))
    }

    fn adapter_name(&self) -> Option<String> {
        self.ctx.get().and_then(|c| c.as_ref().ok()).map(|c| c.name.clone())
    }
}

fn init() -> Result<Ctx, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .or_else(|_| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            force_fallback_adapter: true,
            ..Default::default()
        }))
    })
    .map_err(|e| format!("找不到 GPU：{e}"))?;
    let info = adapter.get_info();
    let name = format!("{} ({:?})", info.name, info.backend);
    let software = info.device_type == wgpu::DeviceType::Cpu;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("d123_pathtrace"),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .map_err(|e| format!("GPU 裝置建立失敗：{e}"))?;
    // 驗證錯誤一律走 error scope 回報；未捕捉的錯誤只記錄，不讓程式 panic
    device.on_uncaptured_error(std::sync::Arc::new(|e: wgpu::Error| {
        eprintln!("[pathtrace-gpu] {e}");
    }));
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("d123_pathtrace_shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace.wgsl").into()),
    });
    let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("d123_pathtrace_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            storage(1, true),
            storage(2, true),
            storage(3, true),
            storage(4, false),
            storage(5, false),
            storage(6, false),
            storage(7, false),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("d123_pathtrace_layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("d123_pathtrace_pipeline"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    if let Some(e) = pollster::block_on(scope.pop()) {
        return Err(format!("GPU 著色器建立失敗：{e}"));
    }
    Ok(Ctx { device, queue, pipeline, layout, name, software })
}

/// 四層總和併成降噪要的樣子。
fn layers(prep: &TracePrep, spp: u32, sums: &[Vec<[f32; 4]>]) -> Layers {
    let pixels = (0..sums[0].len())
        .map(|i| Pixel { direct: sums[0][i], indirect: sums[1][i], normal: sums[2][i], albedo: sums[3][i] })
        .collect();
    Layers { width: prep.width as usize, spp, axes: [prep.cam_r, prep.cam_u, prep.dir], scale: prep.scale, pixels }
}

/// 每層每像素的總和：不降噪只有一層（全部的光），要降噪有四層（同 [`Pixel`] 的順序）。
fn render_sums(ctx: &Ctx, prep: &TracePrep, quality: Quality) -> Result<Vec<Vec<[f32; 4]>>, String> {
    let spp = quality.spp;
    let used = if quality.denoise { 4 } else { 1 };
    let Ctx { device, queue, pipeline, layout, .. } = ctx;
    let (w, h) = (prep.width, prep.height);
    let pixels = w as u64 * h as u64;
    let accum_size = pixels * 16;
    let nodes: Vec<GpuNode> = prep
        .nodes
        .iter()
        .map(|n| GpuNode { lo: n.lo, a: n.a, hi: n.hi, count: n.count })
        .collect();
    let limits = device.limits();
    let biggest = accum_size
        .max((nodes.len() * 32) as u64)
        .max((prep.tris.len() * 16) as u64);
    if biggest > limits.max_storage_buffer_binding_size || biggest > limits.max_buffer_size {
        return Err(format!("場景或圖太大，超過 GPU 緩衝上限（{biggest} 位元組）"));
    }
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let init = |label: &str, contents: &[u8], usage: wgpu::BufferUsages| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("d123_pt_params"),
        size: std::mem::size_of::<Params>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let ro = wgpu::BufferUsages::STORAGE;
    let node_buf = init("d123_pt_nodes", bytemuck::cast_slice(&nodes), ro);
    let tri_buf = init("d123_pt_tris", bytemuck::cast_slice(&prep.tris), ro);
    let mat_buf = init("d123_pt_mats", bytemuck::cast_slice(&prep.mats), ro);
    // 用不到的層也要綁，給最小的
    let sums: [wgpu::Buffer; 4] = std::array::from_fn(|i| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_pt_accum"),
            size: if i < used { accum_size } else { 16 },
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("d123_pt_readback"),
        size: accum_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("d123_pt_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: params_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: node_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: tri_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: mat_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: sums[0].as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: sums[1].as_entire_binding() },
            wgpu::BindGroupEntry { binding: 6, resource: sums[2].as_entire_binding() },
            wgpu::BindGroupEntry { binding: 7, resource: sums[3].as_entire_binding() },
        ],
    });
    let per_batch = (RAYS_PER_BATCH / pixels.max(1)).clamp(1, spp as u64) as u32;
    let mut done = 0u32;
    while done < spp {
        let n = per_batch.min(spp - done);
        let params = params_for(prep, quality, done, n);
        queue.write_buffer(&params_buf, 0, bytemuck::bytes_of(&params));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("d123_pt_batch") });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        queue.submit([enc.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("GPU 等待失敗：{e}"))?;
        done += n;
    }
    if let Some(e) = pollster::block_on(scope.pop()) {
        return Err(format!("GPU 算繪失敗：{e}"));
    }
    let out = sums[..used]
        .iter()
        .map(|sum| {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("d123_pt_copy") });
            enc.copy_buffer_to_buffer(sum, 0, &readback, 0, accum_size);
            queue.submit([enc.finish()]);
            read_back(device, &readback)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let last = spp - (spp - 1) % per_batch - 1;
    check_alive(ctx, &params_buf, &params_for(prep, quality, last, spp - last))?;
    Ok(out)
}

/// 顯示卡還活著嗎：把最後送上去的參數讀回來比。Windows 的顯示卡中途失效（逾時、驅動程式
/// 重啟）時 wgpu 會當成做完了，讀回來全是 0，不檢查就會變成一張黑圖。
fn check_alive(ctx: &Ctx, sent: &wgpu::Buffer, expect: &Params) -> Result<(), String> {
    let size = std::mem::size_of::<Params>() as u64;
    let back = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("d123_pt_alive"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(sent, 0, &back, 0, size);
    ctx.queue.submit([enc.finish()]);
    let got = read_back(&ctx.device, &back)?;
    if bytemuck::cast_slice::<_, u8>(&got) == bytemuck::bytes_of(expect) {
        Ok(())
    } else {
        Err(format!("GPU 中途失效（{}）", ctx.name))
    }
}

fn params_for(p: &TracePrep, quality: Quality, start: u32, count: u32) -> Params {
    let v4 = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    Params {
        cam_r: v4(p.cam_r, p.scale),
        cam_u: v4(p.cam_u, p.origin_dist),
        cam_d: v4(p.dir, p.eps),
        light: v4(p.light, 0.0),
        center: [p.center[0], p.center[1], 0.0, 0.0],
        dims: [p.width, p.height, start, count],
        info: [quality.spp, p.nodes.len() as u32, p.tri_count() as u32, u32::from(quality.denoise)],
    }
}

fn read_back(device: &wgpu::Device, buf: &wgpu::Buffer) -> Result<Vec<[f32; 4]>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("GPU 等待失敗：{e}"))?;
    rx.recv()
        .map_err(|_| "GPU 讀回沒有回應".to_owned())?
        .map_err(|e| format!("GPU 讀回失敗：{e}"))?;
    let out = {
        let view = buf.slice(..).get_mapped_range().map_err(|e| format!("GPU 讀回失敗：{e}"))?;
        view.chunks_exact(16)
            .map(|c| std::array::from_fn(|k| f32::from_le_bytes([c[k * 4], c[k * 4 + 1], c[k * 4 + 2], c[k * 4 + 3]])))
            .collect::<Vec<[f32; 4]>>()
    };
    buf.unmap();
    Ok(out)
}

#[cfg(test)]
mod tests;
