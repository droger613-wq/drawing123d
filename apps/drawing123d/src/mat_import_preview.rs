//! 0.31.2 匯入材質對話框的即時預覽。
//!
//! - 對話框一開就把每張圖（和 GLB 裡的材質貼圖）縮成最長邊 512 的小圖：
//!   桌面版在背景執行緒做，網頁版每幀做一張，對話框不會卡住。
//! - 小圖備齊後，依目前每張圖的用途組出材質（和真正匯入同一套
//!   `build_material`，只是換成小圖），用 CPU 畫在球或方塊上。
//!   改用途、設成不使用、勾掉 GLB 材質，都會重組重畫。
//! - 組好的材質也提供給主畫面：勾選「套用到選取的物體」時，選取的
//!   物體即時換成這個材質（只是畫的時候替換，文件不變；關掉對話框
//!   就恢復）。
//! - 按「匯入」時照舊用原圖、依選的解析度建材質，預覽的小圖不會存進去。

use eframe::egui;
use geom::CustomMaterial;
use geom::material_lib::{self, ImportImage, ImportOptions, LibraryMaterial, PbrSlot};
use geom::material_preview::{self, PreviewShape};
use geom::texture::TextureSlots;
use std::sync::Arc;

/// 預覽小圖的最長邊。
const PREVIEW_TEX_DIM: u32 = 512;
/// 預覽畫面邊長（點）。
pub(crate) const VIEW_PT: f32 = 200.0;

type TexSet = Arc<(String, TextureSlots)>;

enum PrepJob {
    File(usize, Vec<u8>),
    Glb(usize, LibraryMaterial),
}

enum PrepDone {
    File(usize, Option<Vec<u8>>),
    Glb(usize, Option<LibraryMaterial>),
}

fn run_job(job: PrepJob) -> PrepDone {
    match job {
        PrepJob::File(i, bytes) => PrepDone::File(
            i,
            material_lib::preview_image_bytes(&bytes, PREVIEW_TEX_DIM).ok(),
        ),
        PrepJob::Glb(i, mut item) => PrepDone::Glb(
            i,
            material_lib::fit_library_material(&mut item, PREVIEW_TEX_DIM)
                .ok()
                .map(|()| item),
        ),
    }
}

/// 縮小圖的工作：還沒開始、進行中（剩幾件）、做完。
enum Prep {
    Waiting(Vec<PrepJob>),
    #[cfg(not(target_arch = "wasm32"))]
    Running {
        rx: std::sync::mpsc::Receiver<PrepDone>,
        remaining: usize,
    },
    #[cfg(target_arch = "wasm32")]
    Running {
        queue: std::collections::VecDeque<PrepJob>,
    },
    Done,
}

/// 預覽要看哪個材質。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Candidate {
    /// 對話框裡的貼圖組成的那一個。
    Images,
    /// 第幾個 GLB 材質。
    Glb(usize),
}

/// 組材質需要的對話框目前狀態（每幀由對話框提供）。
pub(crate) struct PreviewInputs<'a> {
    /// 每張圖的檔名與用途（順序同對話框）。
    pub(crate) files: &'a [(String, PbrSlot)],
    /// 每個 GLB 材質是否勾選。
    pub(crate) glb_keep: &'a [bool],
    pub(crate) name: &'a str,
    pub(crate) scale_mm: f32,
}

impl PreviewInputs<'_> {
    pub(crate) fn candidates(&self) -> Vec<Candidate> {
        let mut v = Vec::new();
        if self.files.iter().any(|(_, s)| s.is_used()) {
            v.push(Candidate::Images);
        }
        v.extend(
            self.glb_keep
                .iter()
                .enumerate()
                .filter(|(_, k)| **k)
                .map(|(i, _)| Candidate::Glb(i)),
        );
        v
    }
}

pub(crate) struct ImportPreview {
    prep: Prep,
    small_files: Vec<Option<Vec<u8>>>,
    small_glb: Vec<Option<LibraryMaterial>>,
    pub(crate) shape: PreviewShape,
    yaw: f32,
    pitch: f32,
    /// 使用者選的預覽對象（None＝第一個）。
    pub(crate) pick: Option<Candidate>,
    /// 材質要重組（用途或勾選改了、小圖剛備好）。
    dirty: bool,
    /// 只要重畫（轉動、換形狀）。
    redraw: bool,
    /// 目前組好的材質與它的貼圖（給畫面與選取物體用）。
    built: Option<(CustomMaterial, TexSet)>,
    /// 組好的是哪個對象（貼圖組時才跟著比例滑桿改）。
    built_for: Option<Candidate>,
    image: Option<egui::TextureHandle>,
    seq: u64,
}

impl ImportPreview {
    pub(crate) fn new(files: Vec<Vec<u8>>, glb: Vec<LibraryMaterial>) -> Self {
        let mut jobs: Vec<PrepJob> = Vec::new();
        let (nf, ng) = (files.len(), glb.len());
        jobs.extend(
            files
                .into_iter()
                .enumerate()
                .map(|(i, b)| PrepJob::File(i, b)),
        );
        jobs.extend(glb.into_iter().enumerate().map(|(i, g)| PrepJob::Glb(i, g)));
        let shape = PreviewShape::Sphere;
        let (yaw, pitch) = shape.default_view();
        Self {
            prep: if jobs.is_empty() {
                Prep::Done
            } else {
                Prep::Waiting(jobs)
            },
            small_files: vec![None; nf],
            small_glb: vec![None; ng],
            shape,
            yaw,
            pitch,
            pick: None,
            dirty: true,
            redraw: true,
            built: None,
            built_for: None,
            image: None,
            seq: 0,
        }
    }

    /// 小圖還在準備中。
    pub(crate) fn preparing(&self) -> bool {
        !matches!(self.prep, Prep::Done)
    }

    /// 開始或推進縮小圖的工作，收回做好的結果。每幀呼叫。
    fn pump(&mut self, ctx: &egui::Context) {
        if let Prep::Waiting(jobs) = &mut self.prep {
            let jobs = std::mem::take(jobs);
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (tx, rx) = std::sync::mpsc::channel();
                let remaining = jobs.len();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    for job in jobs {
                        if tx.send(run_job(job)).is_err() {
                            // 對話框已關，不用再做
                            return;
                        }
                        ctx.request_repaint();
                    }
                });
                self.prep = Prep::Running { rx, remaining };
            }
            #[cfg(target_arch = "wasm32")]
            {
                self.prep = Prep::Running { queue: jobs.into() };
            }
        }
        let mut done: Vec<PrepDone> = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        if let Prep::Running { rx, remaining } = &mut self.prep {
            while let Ok(d) = rx.try_recv() {
                done.push(d);
                *remaining -= 1;
            }
            if *remaining == 0 {
                self.prep = Prep::Done;
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Prep::Running { queue } = &mut self.prep {
            // 網頁沒有執行緒：每幀做一張，畫面還會動
            if let Some(job) = queue.pop_front() {
                done.push(run_job(job));
            }
            if queue.is_empty() {
                self.prep = Prep::Done;
            } else {
                ctx.request_repaint();
            }
        }
        for d in done {
            match d {
                PrepDone::File(i, b) => {
                    if let Some(slot) = self.small_files.get_mut(i) {
                        *slot = b;
                    }
                }
                PrepDone::Glb(i, g) => {
                    if let Some(slot) = self.small_glb.get_mut(i) {
                        *slot = g;
                    }
                }
            }
            self.dirty = true;
        }
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn set_shape(&mut self, shape: PreviewShape) {
        if self.shape != shape {
            self.shape = shape;
            (self.yaw, self.pitch) = shape.default_view();
            self.redraw = true;
        }
    }

    /// 拖曳轉動。
    pub(crate) fn rotate(&mut self, delta: egui::Vec2) {
        if delta != egui::Vec2::ZERO {
            self.yaw += delta.x * 0.012;
            self.pitch = (self.pitch + delta.y * 0.012).clamp(-1.35, 1.35);
            self.redraw = true;
        }
    }

    /// 目前預覽的對象（使用者選的若已不存在就用第一個）。
    pub(crate) fn current(&self, inp: &PreviewInputs) -> Option<Candidate> {
        let c = inp.candidates();
        match self.pick {
            Some(p) if c.contains(&p) => Some(p),
            _ => c.first().copied(),
        }
    }

    /// 依目前狀態組出預覽材質（用小圖）。
    fn build(&self, inp: &PreviewInputs, cand: Candidate) -> Option<LibraryMaterial> {
        match cand {
            Candidate::Images => {
                let images: Vec<ImportImage> = inp
                    .files
                    .iter()
                    .zip(&self.small_files)
                    .filter(|((_, slot), _)| slot.is_used())
                    .filter_map(|((name, slot), small)| {
                        Some(ImportImage {
                            name: name.clone(),
                            bytes: small.clone()?,
                            slot: *slot,
                        })
                    })
                    .collect();
                let opts = ImportOptions {
                    name: inp.name.to_owned(),
                    max_dim: 0,
                    texture_scale_mm: inp.scale_mm,
                };
                material_lib::build_material(&images, &opts).ok()
            }
            Candidate::Glb(i) => self.small_glb.get(i).cloned().flatten(),
        }
    }

    /// 需要時重組材質、重畫預覽圖。每幀呼叫（在畫預覽之前）。
    pub(crate) fn update(&mut self, ctx: &egui::Context, inp: &PreviewInputs) {
        self.pump(ctx);
        if self.preparing() {
            return;
        }
        let cand = self.current(inp);
        if self.built_for != cand {
            self.dirty = true;
        }
        if self.dirty {
            self.dirty = false;
            self.redraw = true;
            self.built_for = cand;
            self.built = cand.and_then(|c| self.build(inp, c)).map(|item| {
                self.seq += 1;
                let slots = material_lib::texture_slots(&item);
                (
                    item.material,
                    Arc::new((format!("mat-import-preview|{}", self.seq), slots)),
                )
            });
        }
        // 比例滑桿只影響主畫面的貼圖大小，不必重組
        if self.built_for == Some(Candidate::Images)
            && let Some((m, _)) = &mut self.built
        {
            m.texture_scale_mm = inp.scale_mm.clamp(1.0, 100_000.0);
        }
        if self.redraw {
            self.redraw = false;
            match &self.built {
                Some((mat, tex)) => {
                    let px = (VIEW_PT * ctx.pixels_per_point())
                        .round()
                        .clamp(64.0, 480.0) as u32;
                    let rgba = material_preview::render_preview(
                        mat, &tex.1, self.shape, px, self.yaw, self.pitch,
                    );
                    let img =
                        egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba);
                    match &mut self.image {
                        Some(h) => h.set(img, egui::TextureOptions::LINEAR),
                        None => {
                            self.image = Some(ctx.load_texture(
                                "mat_import_preview",
                                img,
                                egui::TextureOptions::LINEAR,
                            ))
                        }
                    }
                }
                None => self.image = None,
            }
        }
    }

    pub(crate) fn image(&self) -> Option<&egui::TextureHandle> {
        self.image.as_ref()
    }

    /// 給主畫面用：組好的材質與貼圖（沒有貼圖時貼圖為 None）。
    pub(crate) fn live(&self) -> Option<(&CustomMaterial, Option<TexSet>)> {
        let (m, t) = self.built.as_ref()?;
        Some((m, (!t.1.is_empty()).then(|| t.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4×4 的紅色 PNG。
    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4, 8, 2,
        0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 56, 97, 100, 4, 71, 12,
        196, 113, 0, 241, 35, 18, 193, 155, 181, 36, 192, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
        130,
    ];

    fn wait_ready(p: &mut ImportPreview, ctx: &egui::Context, inp: &PreviewInputs) {
        for _ in 0..500 {
            p.update(ctx, inp);
            if !p.preparing() {
                p.update(ctx, inp);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("預覽小圖一直沒備好");
    }

    #[test]
    fn 改用途或設成不使用_預覽材質跟著變() {
        let ctx = egui::Context::default();
        let mut p = ImportPreview::new(vec![TINY_PNG.to_vec(), TINY_PNG.to_vec()], vec![]);
        let mut files = vec![
            ("a_color.png".to_owned(), PbrSlot::BaseColor),
            ("a_normal.png".to_owned(), PbrSlot::Normal),
        ];
        let inp = PreviewInputs {
            files: &files,
            glb_keep: &[],
            name: "a",
            scale_mm: 100.0,
        };
        wait_ready(&mut p, &ctx, &inp);
        let (m, tex) = p.live().unwrap();
        assert!(m.textures.base_color.is_some());
        assert!(m.textures.normal.is_some());
        let tex = tex.unwrap();
        assert!(tex.1.base_color.is_some() && tex.1.normal.is_some());
        assert!(p.image().is_some());
        let first_key = tex.0.clone();

        // 法線設成不使用
        files[1].1 = PbrSlot::Ignore;
        p.mark_dirty();
        let inp = PreviewInputs {
            files: &files,
            glb_keep: &[],
            name: "a",
            scale_mm: 250.0,
        };
        p.update(&ctx, &inp);
        let (m, tex) = p.live().unwrap();
        assert!(m.textures.normal.is_none());
        assert_eq!(m.texture_scale_mm, 250.0);
        let tex = tex.unwrap();
        assert!(tex.1.normal.is_none());
        assert_ne!(tex.0, first_key, "每次重組換新的貼圖 key，畫面才會重新上傳");

        // 全部不使用：沒有東西可預覽
        files[0].1 = PbrSlot::Ignore;
        p.mark_dirty();
        let inp = PreviewInputs {
            files: &files,
            glb_keep: &[],
            name: "a",
            scale_mm: 100.0,
        };
        p.update(&ctx, &inp);
        assert!(p.live().is_none());
        assert!(p.image().is_none());
    }

    #[test]
    fn 預覽對象_選的不存在時用第一個() {
        let p = ImportPreview::new(vec![], vec![]);
        let files = vec![("x.png".to_owned(), PbrSlot::Ignore)];
        let inp = PreviewInputs {
            files: &files,
            glb_keep: &[false, true],
            name: "",
            scale_mm: 100.0,
        };
        assert_eq!(inp.candidates(), vec![Candidate::Glb(1)]);
        assert_eq!(p.current(&inp), Some(Candidate::Glb(1)));
        let mut p = p;
        p.pick = Some(Candidate::Images);
        assert_eq!(p.current(&inp), Some(Candidate::Glb(1)));
    }
}
