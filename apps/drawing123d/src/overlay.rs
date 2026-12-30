//! 把文字和框疊到一張影像上：用看不見的 egui 排版，再由 CPU 塗上去，和畫面上的樣子一樣。

use eframe::egui::{self, Color32, ColorImage, ImageData, Mesh, Painter, Pos2, Rect, TextureId, pos2, vec2};
use eframe::egui::epaint::{ClippedPrimitive, Primitive};
use std::collections::HashMap;

pub(crate) struct Overlay {
    ctx: egui::Context,
    /// 字型的貼圖。
    textures: HashMap<TextureId, ColorImage>,
    size: [usize; 2],
    /// 一點幾個像素。
    scale: f32,
}

impl Overlay {
    pub(crate) fn new(size: [usize; 2], scale: f32) -> Self {
        let ctx = egui::Context::default();
        ui_kit::configure_style_and_fonts(&ctx);
        Self { ctx, textures: HashMap::new(), size, scale }
    }

    /// 整張影像，單位是點。
    pub(crate) fn stage(&self) -> Rect {
        let [w, h] = self.size.map(|v| v as f32 / self.scale);
        Rect::from_min_size(Pos2::ZERO, vec2(w, h))
    }

    /// 疊上 `draw` 畫的東西；`rgba` 由上到下。
    pub(crate) fn paint(&mut self, rgba: &mut [u8], draw: impl FnOnce(&Painter, Rect)) {
        let stage = self.stage();
        let mut raw = egui::RawInput { screen_rect: Some(stage), max_texture_side: Some(8192), ..Default::default() };
        raw.viewports.entry(raw.viewport_id).or_default().native_pixels_per_point = Some(self.scale);
        self.ctx.begin_pass(raw);
        draw(&self.ctx.layer_painter(egui::LayerId::background()), stage);
        let mut out = self.ctx.end_pass();
        for (id, deltas) in out.textures_delta.set.drain() {
            for delta in deltas {
                let ImageData::Color(image) = delta.image;
                match (delta.pos, self.textures.get_mut(&id)) {
                    (Some(at), Some(texture)) => patch(texture, &image, at),
                    _ => {
                        self.textures.insert(id, image.as_ref().clone());
                    }
                }
            }
        }
        for id in out.textures_delta.free.drain() {
            self.textures.remove(&id);
        }
        for ClippedPrimitive { clip_rect, primitive } in self.ctx.tessellate(out.shapes, out.pixels_per_point) {
            let Primitive::Mesh(mesh) = primitive else { continue };
            let Some(texture) = self.textures.get(&mesh.texture_id) else { continue };
            Canvas { rgba: &mut *rgba, size: self.size, scale: self.scale, clip: clip_rect * self.scale }.mesh(&mesh, texture);
        }
    }
}

/// 貼圖只更新一塊。
fn patch(texture: &mut ColorImage, part: &ColorImage, [x, y]: [usize; 2]) {
    let (width, [w, h]) = (texture.width(), part.size());
    for row in 0..h {
        let at = (y + row) * width + x;
        texture.pixels_mut()[at..at + w].copy_from_slice(&part.pixels()[row * w..(row + 1) * w]);
    }
}

struct Canvas<'a> {
    rgba: &'a mut [u8],
    size: [usize; 2],
    scale: f32,
    /// 只畫在這裡面，單位是像素。
    clip: Rect,
}

impl Canvas<'_> {
    fn mesh(&mut self, mesh: &Mesh, texture: &ColorImage) {
        for t in mesh.indices.chunks_exact(3) {
            let corner = |i: u32| {
                let v = &mesh.vertices[i as usize];
                Corner { at: pos2(v.pos.x * self.scale, v.pos.y * self.scale), uv: v.uv, color: v.color.to_array().map(f32::from) }
            };
            self.triangle([corner(t[0]), corner(t[1]), corner(t[2])], texture);
        }
    }

    fn triangle(&mut self, [a, mut b, mut c]: [Corner; 3], texture: &ColorImage) {
        let mut area = cross(a.at, b.at, c.at);
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
            area = -area;
        }
        let area_box = Rect::from_points(&[a.at, b.at, c.at]).intersect(self.clip);
        if area <= 0.0 || !area_box.is_positive() {
            return;
        }
        let end = |v: f32, max: usize| (v.max(0.0).ceil() as usize).min(max);
        let xs = area_box.min.x.max(0.0) as usize..end(area_box.max.x, self.size[0]);
        let ys = area_box.min.y.max(0.0) as usize..end(area_box.max.y, self.size[1]);
        // 相鄰的兩個三角形共用一條邊，邊上的點只能算其中一個的，才不會塗兩次
        let owns = |p: Pos2, q: Pos2| p.y > q.y || p.y == q.y && p.x < q.x;
        let sides = [(b.at, c.at), (c.at, a.at), (a.at, b.at)].map(|(p, q)| (p, q, owns(p, q)));
        for y in ys {
            for x in xs.clone() {
                let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                let near = sides.map(|(from, to, own)| (cross(from, to, p), own));
                if near.iter().all(|(v, own)| *v > 0.0 || *v == 0.0 && *own) && self.clip.contains(p) {
                    let share = near.map(|(v, _)| v / area);
                    self.blend(x, y, tint(share, [&a, &b, &c], texture));
                }
            }
        }
    }

    /// 顏色已經乘過透明度。
    fn blend(&mut self, x: usize, y: usize, color: [f32; 4]) {
        let at = (y * self.size[0] + x) * 4;
        let rest = 1.0 - color[3] / 255.0;
        for (under, over) in self.rgba[at..at + 3].iter_mut().zip(color) {
            *under = (over + f32::from(*under) * rest).round() as u8;
        }
    }
}

struct Corner {
    at: Pos2,
    uv: Pos2,
    color: [f32; 4],
}

/// `p` 在 `a`→`b` 的哪一側，大小是三角形面積的兩倍。兩端先排好順序再算，同一條邊從哪一邊算都一樣。
fn cross(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    if (a.y, a.x) > (b.y, b.x) {
        return -cross(b, a, p);
    }
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

/// 這一點的顏色：三個角的顏色照距離混合，再乘上貼圖。
fn tint(share: [f32; 3], corners: [&Corner; 3], texture: &ColorImage) -> [f32; 4] {
    let mix = |f: &dyn Fn(&Corner) -> f32| share.iter().zip(corners).map(|(s, c)| s * f(c)).sum::<f32>();
    let [w, h] = texture.size();
    let texel = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
    let color: Color32 = texture.pixels()[texel(mix(&|c| c.uv.y), h) * w + texel(mix(&|c| c.uv.x), w)];
    let texel = color.to_array();
    std::array::from_fn(|i| mix(&|c| c.color[i]) * f32::from(texel[i]) / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{FontId, Stroke};

    fn at(rgba: &[u8], x: usize, y: usize) -> [u8; 3] {
        let i = (y * 200 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    }

    #[test]
    fn boxes_blend_once_and_stay_inside_their_edges() {
        let mut look = Overlay::new([200, 100], 2.0);
        assert_eq!(look.stage().size(), vec2(100.0, 50.0));
        let mut rgba = vec![200; 200 * 100 * 4];
        look.paint(&mut rgba, |painter, stage| {
            painter.rect_filled(stage.shrink(10.0), 6.0, Color32::from_black_alpha(128));
            painter.line_segment([pos2(0.0, 2.0), pos2(100.0, 2.0)], Stroke::new(2.0, Color32::RED));
        });
        // 每一點都只塗一次，不然中間會出現更暗的接縫
        for y in 24..76 {
            for x in 40..160 {
                assert_eq!(at(&rgba, x, y), [100; 3], "{x},{y}");
            }
        }
        assert_eq!((at(&rgba, 10, 50), at(&rgba, 100, 4)), ([200; 3], [255, 0, 0]));
        assert!(at(&rgba, 21, 21)[0] > 150, "圓角");
    }

    #[test]
    fn letters_are_drawn_every_time() {
        let mut look = Overlay::new([200, 100], 2.0);
        for text in ["第一步", "Step 2", "第一步"] {
            let mut rgba = vec![0; 200 * 100 * 4];
            look.paint(&mut rgba, |painter, _| {
                let text = painter.layout(text.to_owned(), FontId::proportional(17.0), Color32::WHITE, 90.0);
                painter.galley(pos2(5.0, 5.0), text, Color32::WHITE);
            });
            let ink = rgba.chunks_exact(4).filter(|p| p[0] > 200).count();
            assert!(ink > 80, "{text}：{ink}");
        }
    }
}
