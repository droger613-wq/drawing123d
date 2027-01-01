//! L5 視口橋接層：透過 egui_wgpu::CallbackTrait 嵌入 3D 畫布，並整合 ViewCube、Gizmo 互動與吸附／尺寸疊加繪製。
use egui::{Color32, CornerRadius, CursorIcon, FontId, PaintCallbackInfo, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use egui_wgpu::{wgpu, Callback, CallbackResources, CallbackTrait, ScreenDescriptor};
use geom::sketch::SketchSnapKind;
use geom::DisplayMesh;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use viewport::gizmo::{pick_gizmo, GizmoHandle};
use viewport::snap::{SnapHit, SnapTargetKind};
use viewport::subpick::{pick_feature_arrows, SketchSnapHit};
use viewport::viewcube::{pick_viewcube, project_viewcube};
use viewport::clip::SceneSphere;
use viewport::{Camera, DisplayMode, RenderBackground, RenderEnvironment};
pub use viewport_gpu::{
    CaptureRequest, CaptureSink, CapturedImage, FaceHighlight, FeatureArrowDraw, GizmoDrawState,
    GpuViewport, PointMarker, RenderInstance, SketchFillOverlay, ThickLineSegment,
    ViewportRenderParams,
};

pub struct ViewportCallback {
    pub width_px: u32,
    pub height_px: u32,
    pub camera: Camera,
    pub mode: DisplayMode,
    pub show_grid: bool,
    /// 格線的高度。
    pub grid_z: f32,
    pub exposure: f32,
    pub environment: RenderEnvironment,
    pub background: RenderBackground,
    pub ssao: bool,
    pub instances: Arc<Vec<RenderInstance>>,
    pub gizmo: Option<GizmoDrawState>,
    pub face_highlights: Arc<Vec<FaceHighlight>>,
    pub sketch_fills: Arc<Vec<SketchFillOverlay>>,
    pub thick_lines: Arc<Vec<ThickLineSegment>>,
    pub point_markers: Arc<Vec<PointMarker>>,
    pub feature_arrow: Vec<FeatureArrowDraw>,
    pub new_meshes: Arc<Vec<(String, DisplayMesh)>>,
    pub active_keys: Arc<HashSet<String>>,
    /// 任意解析度離屏截圖請求（0.30.6）；有值時先擷取再畫顯示幀。
    pub capture: Option<CaptureRequest>,
}

impl CallbackTrait for ViewportCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = callback_resources.get_mut::<GpuViewport>() else {
            return Vec::new();
        };
        for (k, dm) in self.new_meshes.iter() {
            gpu.upload_mesh(device, k, dm);
        }
        gpu.retain_meshes(&self.active_keys);
        let params = ViewportRenderParams {
            width: self.width_px,
            height: self.height_px,
            camera: &self.camera,
            mode: self.mode,
            show_grid: self.show_grid,
            grid_z: self.grid_z,
            exposure: self.exposure,
            environment: self.environment,
            background: self.background,
            ssao: self.ssao,
            instances: &self.instances,
            gizmo: self.gizmo,
            face_highlights: &self.face_highlights,
            sketch_fills: &self.sketch_fills,
            thick_lines: &self.thick_lines,
            point_markers: &self.point_markers,
            feature_arrow: &self.feature_arrow,
        };
        // 截圖先以請求解析度離屏重算並 submit，之後才排顯示幀，
        // 兩幀的 camera uniform 寫入依佇列順序互不干擾。
        if let Some(req) = &self.capture {
            gpu.capture(device, queue, &params, req);
        }
        gpu.prepare(device, queue, egui_encoder, &params);
        Vec::new()
    }

    fn paint(
        &self,
        info: PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        if let Some(gpu) = callback_resources.get::<GpuViewport>() {
            let vp = info.viewport_in_pixels();
            render_pass.set_viewport(
                vp.left_px as f32,
                vp.top_px as f32,
                vp.width_px.max(1) as f32,
                vp.height_px.max(1) as f32,
                0.0,
                1.0,
            );
            gpu.paint_blit(render_pass);
        }
    }
}

pub struct DimOverlay {
    pub from: glam::Vec3,
    pub to: glam::Vec3,
    pub anchor: glam::Vec3,
    pub text: String,
}

/// 吸附標示的文字（3D 與草圖）。由呼叫端翻譯後傳入，viewport-egui 不依賴 i18n。
pub struct SnapLabels<'a> {
    /// 3D 吸附：端點、邊中點、邊線
    pub vertex: &'a str,
    pub midpoint: &'a str,
    pub edge: &'a str,
    /// 草圖吸附：端點、中點、圓心、邊線、格點（自由位置不顯示文字）
    pub sketch_end: &'a str,
    pub sketch_mid: &'a str,
    pub sketch_center: &'a str,
    pub sketch_edge: &'a str,
    pub sketch_grid: &'a str,
}

pub struct ViewportParams<'a> {
    pub rect: Rect,
    pub mode: DisplayMode,
    pub show_grid: bool,
    /// 格線的高度。
    pub grid_z: f32,
    pub exposure: f32,
    pub environment: RenderEnvironment,
    pub background: RenderBackground,
    pub ssao: bool,
    pub instances: Vec<RenderInstance>,
    pub meshes: &'a HashMap<String, DisplayMesh>,
    pub uploaded: &'a mut HashSet<String>,
    pub gizmo: Option<GizmoDrawState>,
    pub gizmo_dragging: bool,
    pub face_highlights: Vec<FaceHighlight>,
    pub sketch_fills: Vec<SketchFillOverlay>,
    pub thick_lines: Vec<ThickLineSegment>,
    pub point_markers: Vec<PointMarker>,
    pub feature_arrow: Vec<FeatureArrowDraw>,
    pub feature_arrow_dragging: bool,
    pub snap_hit: Option<&'a SnapHit>,
    pub sketch_snap_hit: Option<&'a SketchSnapHit>,
    pub dim_overlay: Option<DimOverlay>,
    pub dim_overlays: &'a [DimOverlay],
    pub crosshair_cursor: bool,
    pub nav: Option<NavMode>,
    /// 右上角要不要放 ViewCube 與主視圖按鈕
    pub show_cube: bool,
    /// 右上角主視圖按鈕的提示文字；由呼叫端翻譯後傳入，viewport-egui 不依賴 i18n
    pub home_tip: &'a str,
    /// ViewCube 懸停時的提示文字
    pub cube_tip: &'a str,
    /// ViewCube 六個面的標籤，依 `VIEWCUBE_FACES` 的 index 順序：右、左、後、前、上、下
    pub cube_labels: [&'a str; 6],
    /// 吸附標示的文字
    pub snap_labels: SnapLabels<'a>,
    /// 任意解析度離屏截圖請求（0.30.6），消費一次。
    pub capture: Option<CaptureRequest>,
}

/// 拖拉時按住的輔助鍵。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragMods {
    /// 暫停吸附。
    pub alt: bool,
    /// 只走直線；旋轉時每次 90°。
    pub shift: bool,
    /// 留下原件，移動的是複本（Ctrl，Mac 為 Cmd）。
    pub copy: bool,
}

pub enum ViewportEvent {
    Clicked { local_x: f32, local_y: f32, width: f32, height: f32, shift: bool },
    DoubleClicked { local_x: f32, local_y: f32, width: f32, height: f32 },
    HoverMove { local_x: f32, local_y: f32, width: f32, height: f32 },
    HoverLeave,
    /// 左鍵在 3D 場景開始拖拉（座標為按下位置）；框選或沿格面拖移物體由應用層決定。
    SceneDragStart { local_x: f32, local_y: f32, width: f32, height: f32, additive: bool },
    SceneDragMove { local_x: f32, local_y: f32, width: f32, height: f32, mods: DragMods },
    SceneDragEnd,
    GizmoHover(Option<GizmoHandle>),
    GizmoPress { handle: GizmoHandle, local_x: f32, local_y: f32, width: f32, height: f32 },
    GizmoDragMove { local_x: f32, local_y: f32, width: f32, height: f32, mods: DragMods },
    GizmoDragEnd,
    /// 懸停中的特徵箭頭索引（微調邊緣時即軸編號 0=X、1=Y、2=Z）。
    FeatureArrowHover(Option<usize>),
    /// 按下特徵箭頭；`axis` 為該箭頭的世界軸（單支箭頭特徵為 `None`）。
    FeatureArrowPress { axis: Option<usize>, local_x: f32, local_y: f32, width: f32, height: f32 },
    FeatureArrowDragMove { local_x: f32, local_y: f32, width: f32, height: f32 },
    FeatureArrowDragEnd,
}

pub fn init_gpu_viewport(render_state: &egui_wgpu::RenderState) {
    let samples = viewport_gpu::supported_sample_count(&render_state.adapter);
    let gpu = GpuViewport::new_with_samples(&render_state.device, render_state.target_format, samples);
    render_state.renderer.write().callback_resources.insert(gpu);
}

/// 視角方塊標籤的字形基準大小（像素）。字形越大，貼到面上後越清楚；實際大小由面的投影決定。
const CUBE_LABEL_BASE_PX: f32 = 24.0;

/// 標籤寬度佔面邊長的比例。留邊是為了字不貼到面的邊線。
const CUBE_LABEL_FACE_FRAC: f32 = 0.72;

/// 把單位正方形對應到四邊形：(0,0)、(1,0)、(1,1)、(0,1) 依序對應 `quad` 的四角。
/// 用投影對應（homography）而非雙線性內插，斜視時字的透視才會和面一致。
fn unit_square_to_quad(quad: &[[f32; 2]; 4], u: f32, v: f32) -> [f32; 2] {
    let [x0, y0] = quad[0];
    let [x1, y1] = quad[1];
    let [x2, y2] = quad[2];
    let [x3, y3] = quad[3];
    let dx1 = x1 - x2;
    let dx2 = x3 - x2;
    let sx = x0 - x1 + x2 - x3;
    let dy1 = y1 - y2;
    let dy2 = y3 - y2;
    let sy = y0 - y1 + y2 - y3;
    let den = dx1 * dy2 - dx2 * dy1;
    let (g, h) = if den.abs() < 1e-6 {
        (0.0, 0.0)
    } else {
        ((sx * dy2 - dx2 * sy) / den, (dx1 * sy - sx * dy1) / den)
    };
    let a = x1 - x0 + g * x1;
    let b = x3 - x0 + h * x3;
    let d = y1 - y0 + g * y1;
    let e = y3 - y0 + h * y3;
    let w = g * u + h * v + 1.0;
    [(a * u + b * v + x0) / w, (d * u + e * v + y0) / w]
}

/// 把字形貼在視角方塊的一個面上，回傳可畫的網格；面在螢幕上太小時回傳 `None`。
/// 文字先在面的座標系內保持原本比例（面是正方形，字不會因面而被拉伸），再經投影對應到螢幕，
/// 所以斜視時字會跟著面一起縮短、傾斜，而不是水平浮在面上。
fn cube_label_mesh(
    galley: &egui::Galley,
    corners: &[[f32; 2]; 4],
    tex_size: [usize; 2],
    fallback: Color32,
    offset: Vec2,
) -> Option<egui::Mesh> {
    let size = galley.size();
    if size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }
    let c = corners;
    // 面的 u、v 軸在螢幕上的方向：u 向右為正、v 向上為正，文字依此擺正
    let du = Vec2::new(
        (c[1][0] - c[0][0]) + (c[2][0] - c[3][0]),
        (c[1][1] - c[0][1]) + (c[2][1] - c[3][1]),
    ) * 0.5;
    let dv = Vec2::new(
        (c[3][0] - c[0][0]) + (c[2][0] - c[1][0]),
        (c[3][1] - c[0][1]) + (c[2][1] - c[1][1]),
    ) * 0.5;
    let su = if du.x >= 0.0 { 1.0 } else { -1.0 };
    let sv = if dv.y <= 0.0 { 1.0 } else { -1.0 };
    // 面內的文字框：寬取固定比例，高依字形比例；太高時改以高為準
    let aspect = size.y / size.x;
    let (w, h) = if aspect * CUBE_LABEL_FACE_FRAC <= CUBE_LABEL_FACE_FRAC {
        (CUBE_LABEL_FACE_FRAC, CUBE_LABEL_FACE_FRAC * aspect)
    } else {
        (CUBE_LABEL_FACE_FRAC / aspect, CUBE_LABEL_FACE_FRAC)
    };
    // 螢幕上太小就不畫，否則只會變成雜點
    if du.length() * w < 6.0 || dv.length() * h < 4.0 {
        return None;
    }
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::default());
    for row in &galley.rows {
        if row.visuals.mesh.is_empty() {
            continue;
        }
        let base = row.pos.to_vec2();
        let first = mesh.vertices.len() as u32;
        for v in &row.visuals.mesh.vertices {
            let p = base + v.pos.to_vec2();
            let s = 0.5 + su * (p.x / size.x - 0.5) * w;
            let t = 0.5 + sv * (0.5 - p.y / size.y) * h;
            let q = unit_square_to_quad(corners, s, t);
            let color = if v.color == Color32::PLACEHOLDER { fallback } else { v.color };
            mesh.vertices.push(egui::epaint::Vertex {
                pos: Pos2::new(q[0] + offset.x, q[1] + offset.y),
                uv: Pos2::new(v.uv.x / tex_size[0] as f32, v.uv.y / tex_size[1] as f32),
                color,
            });
        }
        mesh.indices.extend(row.visuals.mesh.indices.iter().map(|i| i + first));
    }
    (!mesh.is_empty()).then_some(mesh)
}

fn paint_viewcube(
    painter: &Painter,
    cube_rect: Rect,
    camera: &Camera,
    hover_quad: Option<[[f32; 2]; 4]>,
    hover_face_idx: Option<usize>,
    labels: &[&str; 6],
) {
    let origin = cube_rect.min;
    let to_pos = |pt: [f32; 2]| Pos2::new(origin.x + pt[0], origin.y + pt[1]);

    // 柔和半透明圓角底框
    painter.circle_filled(
        cube_rect.center(),
        cube_rect.width() * 0.49,
        Color32::from_rgba_unmultiplied(244, 248, 252, 165),
    );
    painter.circle_stroke(
        cube_rect.center(),
        cube_rect.width() * 0.49,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(178, 194, 212, 180)),
    );

    let (faces, triad) = project_viewcube(camera, cube_rect.width());

    // 先畫 XYZ 羅盤軸線
    let triad_orig = to_pos(triad[0]);
    let axes = [
        (to_pos(triad[1]), Color32::from_rgb(220, 56, 48), "X"),
        (to_pos(triad[2]), Color32::from_rgb(42, 174, 62), "Y"),
        (to_pos(triad[3]), Color32::from_rgb(47, 111, 224), "Z"),
    ];
    for (tip, col, lbl) in axes {
        painter.line_segment([triad_orig, tip], Stroke::new(1.8, col));
        let dir = (tip - triad_orig).normalized();
        painter.text(
            tip + dir * 7.0,
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::proportional(10.0),
            col,
        );
    }

    for face in &faces {
        let pts: Vec<Pos2> = face.corners_2d.iter().map(|&p| to_pos(p)).collect();
        // 原版 123D 的方塊面偏白，側面靠明暗區分；不用偏藍的灰底
        let l = (face.shade * 255.0).round().clamp(205.0, 255.0) as u8;
        let fill = Color32::from_rgb(l, l, l.saturating_sub(3));
        painter.add(Shape::convex_polygon(
            pts.clone(),
            fill,
            Stroke::new(1.2, Color32::from_rgb(112, 128, 148)),
        ));

        if hover_face_idx == Some(face.face_index)
            && let Some(hq) = hover_quad
        {
            let hpts: Vec<Pos2> = hq.iter().map(|&p| to_pos(p)).collect();
            painter.add(Shape::convex_polygon(
                hpts,
                Color32::from_rgba_unmultiplied(135, 192, 250, 220),
                Stroke::new(1.3, Color32::from_rgb(37, 99, 235)),
            ));
        }

        // 標籤大寫（與原版一致），貼在面上隨透視變形；字型只有一種字重，錯開 0.6px 重畫一次模擬粗體
        let label_color = Color32::from_rgb(38, 54, 74);
        let text = labels[face.face_index].to_uppercase();
        let galley = painter.layout_no_wrap(text, FontId::proportional(CUBE_LABEL_BASE_PX), label_color);
        let tex = painter.ctx().fonts(|f| f.font_image_resolution());
        for dx in [0.0, 0.6] {
            let offset = cube_rect.min.to_vec2() + Vec2::new(dx, 0.0);
            if let Some(mesh) = cube_label_mesh(&galley, &face.corners_2d, tex, label_color, offset) {
                painter.add(Shape::mesh(mesh));
            }
        }
    }
}

fn paint_home_button(painter: &Painter, rect: Rect, hovered: bool) {
    let fill = if hovered {
        Color32::from_rgb(219, 234, 254)
    } else {
        Color32::from_rgba_unmultiplied(248, 250, 253, 235)
    };
    let stroke_col = if hovered {
        Color32::from_rgb(37, 99, 235)
    } else {
        Color32::from_rgb(160, 174, 192)
    };
    painter.rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0, stroke_col), egui::StrokeKind::Inside);
    let c = rect.center();
    let roof = [
        Pos2::new(c.x - 6.5, c.y + 0.5),
        Pos2::new(c.x, c.y - 5.5),
        Pos2::new(c.x + 6.5, c.y + 0.5),
    ];
    painter.add(Shape::line(roof.to_vec(), Stroke::new(1.7, Color32::from_rgb(44, 62, 80))));
    painter.rect_stroke(
        Rect::from_min_max(Pos2::new(c.x - 4.2, c.y + 0.5), Pos2::new(c.x + 4.2, c.y + 5.8)),
        CornerRadius::ZERO,
        Stroke::new(1.4, Color32::from_rgb(44, 62, 80)),
        egui::StrokeKind::Inside,
    );
}

/// 3D 吸附標示的文字。
fn snap_target_label<'a>(labels: &SnapLabels<'a>, kind: SnapTargetKind) -> &'a str {
    match kind {
        SnapTargetKind::Vertex => labels.vertex,
        SnapTargetKind::Midpoint => labels.midpoint,
        SnapTargetKind::Edge => labels.edge,
    }
}

/// 草圖吸附標示的文字；自由位置不畫文字。
fn sketch_snap_label<'a>(labels: &SnapLabels<'a>, kind: SketchSnapKind) -> &'a str {
    match kind {
        SketchSnapKind::End => labels.sketch_end,
        SketchSnapKind::Mid => labels.sketch_mid,
        SketchSnapKind::Center => labels.sketch_center,
        SketchSnapKind::Edge => labels.sketch_edge,
        SketchSnapKind::Grid => labels.sketch_grid,
        SketchSnapKind::Free => "",
    }
}

fn paint_snap_marker(painter: &Painter, rect: Rect, hit: &SnapHit, labels: &SnapLabels) {
    let p = Pos2::new(rect.left() + hit.screen_pos[0], rect.top() + hit.screen_pos[1]);
    let col = match hit.kind {
        SnapTargetKind::Vertex => Color32::from_rgb(22, 163, 74),
        SnapTargetKind::Midpoint => Color32::from_rgb(217, 119, 6),
        SnapTargetKind::Edge => Color32::from_rgb(37, 99, 235),
    };
    match hit.kind {
        SnapTargetKind::Vertex => {
            painter.rect_stroke(
                Rect::from_center_size(p, Vec2::splat(9.0)),
                CornerRadius::ZERO,
                Stroke::new(2.0, col),
                egui::StrokeKind::Outside,
            );
        }
        SnapTargetKind::Midpoint => {
            let tri = vec![
                Pos2::new(p.x, p.y - 6.0),
                Pos2::new(p.x + 5.5, p.y + 4.5),
                Pos2::new(p.x - 5.5, p.y + 4.5),
            ];
            painter.add(Shape::closed_line(tri, Stroke::new(2.0, col)));
        }
        SnapTargetKind::Edge => {
            painter.circle_stroke(p, 5.0, Stroke::new(2.0, col));
        }
    }
    painter.text(
        p + Vec2::new(10.0, -10.0),
        egui::Align2::LEFT_BOTTOM,
        snap_target_label(labels, hit.kind),
        FontId::proportional(11.5),
        col,
    );
}

fn paint_sketch_snap_marker(painter: &Painter, rect: Rect, camera: &Camera, hit: &SketchSnapHit, labels: &SnapLabels) {
    let Some(sp) = camera.world_to_screen(hit.world, rect.width(), rect.height()) else {
        return;
    };
    let p = Pos2::new(rect.left() + sp[0], rect.top() + sp[1]);
    let col = match hit.kind {
        SketchSnapKind::End => Color32::from_rgb(22, 163, 74),
        SketchSnapKind::Mid => Color32::from_rgb(217, 119, 6),
        SketchSnapKind::Center => Color32::from_rgb(147, 51, 234),
        SketchSnapKind::Edge => Color32::from_rgb(37, 99, 235),
        SketchSnapKind::Grid => Color32::from_rgb(100, 116, 139),
        SketchSnapKind::Free => return,
    };
    match hit.kind {
        SketchSnapKind::End => {
            painter.rect_stroke(
                Rect::from_center_size(p, Vec2::splat(9.0)),
                CornerRadius::ZERO,
                Stroke::new(2.0, col),
                egui::StrokeKind::Outside,
            );
        }
        SketchSnapKind::Mid => {
            let tri = vec![
                Pos2::new(p.x, p.y - 6.0),
                Pos2::new(p.x + 5.5, p.y + 4.5),
                Pos2::new(p.x - 5.5, p.y + 4.5),
            ];
            painter.add(Shape::closed_line(tri, Stroke::new(2.0, col)));
        }
        SketchSnapKind::Center | SketchSnapKind::Edge => {
            painter.circle_stroke(p, 5.0, Stroke::new(2.0, col));
        }
        SketchSnapKind::Grid => {
            painter.line_segment([p - Vec2::new(5.0, 0.0), p + Vec2::new(5.0, 0.0)], Stroke::new(1.6, col));
            painter.line_segment([p - Vec2::new(0.0, 5.0), p + Vec2::new(0.0, 5.0)], Stroke::new(1.6, col));
        }
        SketchSnapKind::Free => {}
    }
    painter.text(
        p + Vec2::new(10.0, -10.0),
        egui::Align2::LEFT_BOTTOM,
        sketch_snap_label(labels, hit.kind),
        FontId::proportional(11.5),
        col,
    );
}

fn paint_dim_overlay(painter: &Painter, rect: Rect, camera: &Camera, dim: &DimOverlay) {
    let w = rect.width();
    let h = rect.height();
    if let (Some(a), Some(b)) = (
        camera.world_to_screen(dim.from, w, h),
        camera.world_to_screen(dim.to, w, h),
    ) {
        let pa = Pos2::new(rect.left() + a[0], rect.top() + a[1]);
        let pb = Pos2::new(rect.left() + b[0], rect.top() + b[1]);
        if (pb - pa).length() > 2.0 {
            let dir = (pb - pa).normalized();
            let perp = Vec2::new(-dir.y, dir.x) * 5.0;
            let stroke = Stroke::new(1.8, Color32::from_rgb(31, 53, 80));
            painter.line_segment([pa, pb], stroke);
            painter.line_segment([pa - perp, pa + perp], stroke);
            painter.line_segment([pb - perp, pb + perp], stroke);
        }
    }
    if let Some(anc) = camera.world_to_screen(dim.anchor, w, h) {
        let pos = Pos2::new(
            (rect.left() + anc[0] + 12.0).clamp(rect.left() + 8.0, rect.right() - 120.0),
            (rect.top() + anc[1] - 18.0).clamp(rect.top() + 8.0, rect.bottom() - 28.0),
        );
        let galley = painter.layout_no_wrap(dim.text.clone(), FontId::proportional(12.5), Color32::from_rgb(30, 41, 59));
        let box_rect = Rect::from_min_size(pos, galley.size() + Vec2::new(14.0, 8.0));
        painter.rect(
            box_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(255, 255, 255, 238),
            Stroke::new(1.0, Color32::from_rgb(37, 99, 235)),
            egui::StrokeKind::Inside,
        );
        painter.galley(box_rect.min + Vec2::new(7.0, 4.0), galley, Color32::from_rgb(30, 41, 59));
    }
}

/// 右側視角列啟用的左鍵導航模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavMode {
    Pan,
    Orbit,
    Zoom,
}

/// 有 `nav` 時左鍵用來轉畫面，事件只有點一下與點兩下，怎麼用由呼叫端決定。
pub fn show_viewport(ui: &mut Ui, camera: &mut Camera, mut params: ViewportParams<'_>) -> Vec<ViewportEvent> {
    let mut events = Vec::new();
    let now_sec = ui.input(|i| i.time);
    camera.scene = scene_sphere(&params);
    if camera.step_anim(now_sec) {
        ui.ctx().request_repaint();
    }

    let rect = params.rect;
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());

    let (new_meshes, active_keys) = sync_new_meshes(&mut params);
    let (arrow_tuples, arrow_axes) =
        add_paint_callback(ui, camera, &mut params, rect, new_meshes, active_keys);
    let pointer_in_cube = handle_viewcube(ui, camera, rect, now_sec, &params);
    paint_overlays(ui, camera, rect, &params);
    let has_multi_touch = handle_camera_ops(ui, camera, rect, &resp, pointer_in_cube);
    if let Some(nav) = &params.nav {
        handle_nav(ui, camera, rect, &resp, pointer_in_cube, !has_multi_touch, nav);
        if !has_multi_touch && !pointer_in_cube {
            click_events(ui, rect, &resp, &mut events);
        }
        return events;
    }
    let (suppress_scene_click, mods) = handle_pointer_events(
        ui, camera, rect, &resp, &params, pointer_in_cube, has_multi_touch,
        &arrow_tuples, &arrow_axes, &mut events,
    );
    if !suppress_scene_click {
        scene_drag_events(ui, rect, &resp, pointer_in_cube, mods, &mut events);
    }
    if !suppress_scene_click && !pointer_in_cube {
        click_events(ui, rect, &resp, &mut events);
    }
    events
}

/// 本幀顯示中實體的包圍球，供相機決定裁切面與縮放上限。
fn scene_sphere(params: &ViewportParams<'_>) -> Option<SceneSphere> {
    let corners = params.instances.iter().filter_map(|inst| {
        let b = &params.meshes.get(&inst.geom_key)?.bbox;
        Some((0..8).map(move |i| {
            let pick = |axis: usize| (if (i >> axis) & 1 == 0 { b.min[axis] } else { b.max[axis] }) as f32;
            inst.model.transform_point3(glam::Vec3::new(pick(0), pick(1), pick(2)))
        }))
    });
    SceneSphere::from_points(corners.flatten())
}

fn sync_new_meshes(
    params: &mut ViewportParams<'_>,
) -> (Vec<(String, DisplayMesh)>, HashSet<String>) {
    let mut new_meshes = Vec::new();
    let mut active_keys = HashSet::new();
    for inst in &params.instances {
        active_keys.insert(inst.geom_key.clone());
        if !params.uploaded.contains(&inst.geom_key)
            && let Some(dm) = params.meshes.get(&inst.geom_key)
        {
            new_meshes.push((inst.geom_key.clone(), dm.clone()));
            params.uploaded.insert(inst.geom_key.clone());
        }
    }
    params.uploaded.retain(|k| active_keys.contains(k));
    (new_meshes, active_keys)
}

/// 把本幀渲染資料 move 進 paint callback（`mem::take` 讓 params 其餘
/// 欄位還能給後面的互動處理用）；箭頭拾取資料先算好再 take。
fn add_paint_callback(
    ui: &mut Ui,
    camera: &Camera,
    params: &mut ViewportParams<'_>,
    rect: Rect,
    new_meshes: Vec<(String, DisplayMesh)>,
    active_keys: HashSet<String>,
) -> (Vec<(glam::Vec3, glam::Vec3, f32)>, Vec<Option<usize>>) {
    let ppp = ui.ctx().pixels_per_point();
    let w_px = (rect.width() * ppp).round().max(1.0) as u32;
    let h_px = (rect.height() * ppp).round().max(1.0) as u32;
    // 箭頭清單 move 進 callback 前先算好拾取用資料（origin/dir/scale 與軸編號），
    // 後面按下/懸停拾取還要用，不能 move 後再借用 params.feature_arrow。
    let arrow_tuples: Vec<_> = params.feature_arrow.iter().map(|fa| (fa.origin, fa.dir, fa.scale)).collect();
    let arrow_axes: Vec<_> = params.feature_arrow.iter().map(|fa| fa.axis).collect();
    let cb = Callback::new_paint_callback(
        rect,
        ViewportCallback {
            width_px: w_px,
            height_px: h_px,
            camera: camera.clone(),
            mode: params.mode,
            show_grid: params.show_grid,
            grid_z: params.grid_z,
            exposure: params.exposure,
            environment: params.environment,
            background: params.background,
            ssao: params.ssao,
            instances: Arc::new(std::mem::take(&mut params.instances)),
            gizmo: params.gizmo,
            face_highlights: Arc::new(std::mem::take(&mut params.face_highlights)),
            sketch_fills: Arc::new(std::mem::take(&mut params.sketch_fills)),
            thick_lines: Arc::new(std::mem::take(&mut params.thick_lines)),
            point_markers: Arc::new(std::mem::take(&mut params.point_markers)),
            feature_arrow: std::mem::take(&mut params.feature_arrow),
            new_meshes: Arc::new(new_meshes),
            active_keys: Arc::new(active_keys),
            capture: params.capture.take(),
        },
    );
    ui.painter().add(cb);
    (arrow_tuples, arrow_axes)
}

/// ViewCube 與主視圖按鈕在視口之後分配互動，確保指標事件優先於場景；
/// 回傳指標是否在方塊區，場景互動據此讓路。
fn handle_viewcube(
    ui: &mut Ui,
    camera: &mut Camera,
    rect: Rect,
    now_sec: f64,
    params: &ViewportParams<'_>,
) -> bool {
    // 右上角 3D ViewCube 與主視圖按鈕（分配於視口之後，確保優先接收指標事件）
    let mut pointer_in_cube = false;
    if params.show_cube && !camera.lock.turn && rect.width() > 165.0 && rect.height() > 150.0 {
        let cube_size = 112.0;
        let cube_rect = Rect::from_min_size(Pos2::new(rect.right() - cube_size - 10.0, rect.top() + 10.0), Vec2::splat(cube_size));
        let home_rect = Rect::from_min_size(Pos2::new(cube_rect.left() - 28.0, cube_rect.top() + 2.0), Vec2::splat(24.0));

        let home_resp = ui.interact(home_rect, ui.scope_id().with("viewcube_home"), Sense::click());

        if home_resp.clicked() {
            camera.animate_home(now_sec);
            ui.ctx().request_repaint();
        }
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
            pointer_in_cube = cube_rect.contains(p) || home_rect.contains(p);
        }
        let home_hovered = home_resp.hovered();
        if home_hovered {
            home_resp.on_hover_text(params.home_tip);
        }
        paint_home_button(ui.painter(), home_rect, home_hovered);
        viewcube(ui, camera, cube_rect, now_sec, params.cube_tip, &params.cube_labels);
    }
    pointer_in_cube
}

/// 視角方塊：拖曳轉動，點面、邊或角轉到那個方向。`rect` 要是正方形。
pub fn viewcube(ui: &mut Ui, camera: &mut Camera, rect: Rect, now_sec: f64, tip: &str, labels: &[&str; 6]) {
    let resp = ui.interact(rect, ui.scope_id().with("viewcube_cube"), Sense::click_and_drag());
    if resp.dragged_by(PointerButton::Primary) {
        let d = resp.drag_delta();
        camera.orbit(d.x * 1.4, d.y * 1.4);
    }
    let pick = |camera: &Camera, p: Pos2| pick_viewcube(camera, p.x - rect.left(), p.y - rect.top(), rect.width());
    let mut hover_quad = None;
    let mut hover_face = None;
    if let Some(p) = resp.hover_pos()
        && !resp.dragged()
        && let Some(hit) = pick(camera, p)
    {
        hover_quad = Some(hit.hovered_quad_2d);
        hover_face = Some(hit.face_index);
    }
    if resp.clicked_by(PointerButton::Primary)
        && let Some(p) = resp.interact_pointer_pos()
        && let Some(hit) = pick(camera, p)
    {
        camera.animate_to_dir(hit.dir, now_sec, None);
        ui.ctx().request_repaint();
    }
    if hover_face.is_some() {
        resp.on_hover_text(tip);
    }
    paint_viewcube(ui.painter(), rect, camera, hover_quad, hover_face, labels);
}

fn paint_overlays(ui: &mut Ui, camera: &Camera, rect: Rect, params: &ViewportParams<'_>) {
    // 尺寸輔助線與吸附標記
    for dim in params.dim_overlays {
        paint_dim_overlay(ui.painter(), rect, camera, dim);
    }
    if let Some(dim) = &params.dim_overlay {
        paint_dim_overlay(ui.painter(), rect, camera, dim);
    }
    if let Some(hit) = params.sketch_snap_hit {
        paint_sketch_snap_marker(ui.painter(), rect, camera, hit, &params.snap_labels);
    }
    if let Some(hit) = params.snap_hit {
        paint_snap_marker(ui.painter(), rect, hit, &params.snap_labels);
    }
}

fn handle_camera_ops(
    ui: &mut Ui,
    camera: &mut Camera,
    rect: Rect,
    resp: &egui::Response,
    pointer_in_cube: bool,
) -> bool {
    // 視口相機操作與 Gizmo / 物件點選互動
    let multi_touch = ui.input(|i| i.multi_touch());
    if let Some(mt) = multi_touch
        && mt.num_touches >= 2
        && !pointer_in_cube
    {
        if (mt.zoom_delta - 1.0).abs() > 1e-4 && mt.zoom_delta > 0.01 {
            let scroll_eq = -(mt.zoom_delta.ln() / 0.9982_f32.ln());
            camera.zoom(scroll_eq);
        }
        if mt.translation_delta.length_sq() > 0.01 {
            camera.pan(mt.translation_delta.x, mt.translation_delta.y, rect.height());
        }
    }
    if resp.hovered() && !pointer_in_cube {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.01 {
            camera.zoom(scroll);
        }
    }
    if resp.dragged_by(PointerButton::Secondary) {
        let d = resp.drag_delta();
        camera.orbit(d.x, d.y);
    }
    if resp.dragged_by(PointerButton::Middle) {
        let d = resp.drag_delta();
        camera.pan(d.x, d.y, rect.height());
    }
    multi_touch.is_some()
}

fn handle_nav(
    ui: &mut Ui,
    camera: &mut Camera,
    rect: Rect,
    resp: &egui::Response,
    pointer_in_cube: bool,
    no_multi_touch: bool,
    nav: &NavMode,
) {
        if no_multi_touch && resp.dragged_by(PointerButton::Primary) && !pointer_in_cube {
            let d = resp.drag_delta();
            match nav {
                NavMode::Pan => camera.pan(d.x, d.y, rect.height()),
                NavMode::Orbit => camera.orbit(d.x, d.y),
                NavMode::Zoom => camera.zoom(-d.y),
            }
        }
        if resp.hovered() && !pointer_in_cube {
            ui.ctx().set_cursor_icon(match nav {
                NavMode::Pan => CursorIcon::Move,
                NavMode::Orbit => CursorIcon::Grab,
                NavMode::Zoom => CursorIcon::ZoomIn,
            });
        }
}

/// 指標事件分派：拖拉中（箭頭／gizmo）只發 drag 事件；否則先拾取
/// 箭頭／gizmo 決定是否抑制場景點選，再發 hover 事件。
fn handle_pointer_events(
    ui: &mut Ui,
    camera: &Camera,
    rect: Rect,
    resp: &egui::Response,
    params: &ViewportParams<'_>,
    pointer_in_cube: bool,
    has_multi_touch: bool,
    arrow_tuples: &[(glam::Vec3, glam::Vec3, f32)],
    arrow_axes: &[Option<usize>],
    events: &mut Vec<ViewportEvent>,
) -> (bool, DragMods) {
    let mut suppress_scene_click = params.gizmo_dragging || params.feature_arrow_dragging || has_multi_touch;
    let primary_pressed = ui.input(|i| i.pointer.button_pressed(PointerButton::Primary));
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let primary_released = ui.input(|i| i.pointer.button_released(PointerButton::Primary));
    let mods = ui.input(|i| DragMods { alt: i.modifiers.alt, shift: i.modifiers.shift, copy: i.modifiers.command });
    let hover_pos = ui.input(|i| i.pointer.hover_pos());
    let dragging = drag_move_events(
        ui, rect, params, primary_down, primary_released, mods, events);
    if !dragging && !pointer_in_cube {
        if press_pick(
            camera, rect, resp, params, primary_pressed, hover_pos,
            arrow_tuples, arrow_axes, events,
        ) {
            suppress_scene_click = true;
        }
        hover_events(ui, camera, rect, resp, params, hover_pos, arrow_tuples, events);
    }
    (suppress_scene_click, mods)
}

fn drag_move_events(
    ui: &mut Ui,
    rect: Rect,
    params: &ViewportParams<'_>,
    primary_down: bool,
    primary_released: bool,
    mods: DragMods,
    events: &mut Vec<ViewportEvent>,
) -> bool {
    if params.feature_arrow_dragging {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if primary_down
            && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
        {
            events.push(ViewportEvent::FeatureArrowDragMove {
                local_x: pos.x - rect.left(),
                local_y: pos.y - rect.top(),
                width: rect.width(),
                height: rect.height(),
            });
        }
        if primary_released || !primary_down {
            events.push(ViewportEvent::FeatureArrowDragEnd);
        }
        true
    } else if params.gizmo_dragging {
        if primary_down
            && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
        {
            events.push(ViewportEvent::GizmoDragMove {
                local_x: pos.x - rect.left(),
                local_y: pos.y - rect.top(),
                width: rect.width(),
                height: rect.height(),
                mods,
            });
        }
        if primary_released || !primary_down {
            events.push(ViewportEvent::GizmoDragEnd);
        }
        true
    } else {
        false
    }
}

fn press_pick(
    camera: &Camera,
    rect: Rect,
    resp: &egui::Response,
    params: &ViewportParams<'_>,
    primary_pressed: bool,
    hover_pos: Option<Pos2>,
    arrow_tuples: &[(glam::Vec3, glam::Vec3, f32)],
    arrow_axes: &[Option<usize>],
    events: &mut Vec<ViewportEvent>,
) -> bool {
    let mut picked = false;
    if primary_pressed
        && resp.hovered()
        && let Some(pos) = resp.interact_pointer_pos().or(hover_pos)
        && rect.contains(pos)
    {
        let lx = pos.x - rect.left();
        let ly = pos.y - rect.top();
        if let Some(idx) = pick_feature_arrows(camera, rect.width(), rect.height(), lx, ly, arrow_tuples) {
            picked = true;
            events.push(ViewportEvent::FeatureArrowPress {
                axis: arrow_axes[idx],
                local_x: lx,
                local_y: ly,
                width: rect.width(),
                height: rect.height(),
            });
        } else if let Some(g) = params.gizmo
            && g.visible
        {
            let (orig, dir) = camera.ray_from_screen(lx, ly, rect.width(), rect.height());
            if let Some(handle) = pick_gizmo(orig, dir, g.center, g.scale, g.mode) {
                picked = true;
                events.push(ViewportEvent::GizmoPress {
                    handle,
                    local_x: lx,
                    local_y: ly,
                    width: rect.width(),
                    height: rect.height(),
                });
            }
        }
    }
    picked
}

fn hover_events(
    ui: &mut Ui,
    camera: &Camera,
    rect: Rect,
    resp: &egui::Response,
    params: &ViewportParams<'_>,
    hover_pos: Option<Pos2>,
    arrow_tuples: &[(glam::Vec3, glam::Vec3, f32)],
    events: &mut Vec<ViewportEvent>,
) {
    if let Some(pos) = hover_pos
        && rect.contains(pos)
        && resp.hovered()
    {
        let lx = pos.x - rect.left();
        let ly = pos.y - rect.top();
        let hover_arrow = pick_feature_arrows(camera, rect.width(), rect.height(), lx, ly, arrow_tuples);
        let hit_arrow = hover_arrow.is_some();
        events.push(ViewportEvent::FeatureArrowHover(hover_arrow));
        let mut hit_handle = None;
        if !hit_arrow
            && let Some(g) = params.gizmo
            && g.visible
        {
            let (orig, dir) = camera.ray_from_screen(lx, ly, rect.width(), rect.height());
            hit_handle = pick_gizmo(orig, dir, g.center, g.scale, g.mode);
        }
        events.push(ViewportEvent::GizmoHover(hit_handle));
        if hit_arrow || hit_handle.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        } else {
            if params.crosshair_cursor {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            events.push(ViewportEvent::HoverMove {
                local_x: lx,
                local_y: ly,
                width: rect.width(),
                height: rect.height(),
            });
        }
    } else {
        events.push(ViewportEvent::FeatureArrowHover(None));
        events.push(ViewportEvent::GizmoHover(None));
        events.push(ViewportEvent::HoverLeave);
    }
}

fn scene_drag_events(
    ui: &mut Ui,
    rect: Rect,
    resp: &egui::Response,
    pointer_in_cube: bool,
    mods: DragMods,
    events: &mut Vec<ViewportEvent>,
) {
    let local = |p: Pos2| (p.x - rect.left(), p.y - rect.top());
    if !pointer_in_cube
        && resp.drag_started_by(PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        let (local_x, local_y) = local(origin);
        let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        events.push(ViewportEvent::SceneDragStart { local_x, local_y, width: rect.width(), height: rect.height(), additive });
    }
    if resp.dragged_by(PointerButton::Primary)
        && let Some(p) = ui.input(|i| i.pointer.latest_pos())
    {
        let (local_x, local_y) = local(p);
        events.push(ViewportEvent::SceneDragMove { local_x, local_y, width: rect.width(), height: rect.height(), mods });
    }
    if resp.drag_stopped_by(PointerButton::Primary) {
        events.push(ViewportEvent::SceneDragEnd);
    }
}

fn click_events(
    ui: &mut Ui,
    rect: Rect,
    resp: &egui::Response,
    events: &mut Vec<ViewportEvent>,
) {
    if resp.double_clicked_by(PointerButton::Primary)
        && let Some(pos) = resp.interact_pointer_pos()
    {
        events.push(ViewportEvent::DoubleClicked {
            local_x: pos.x - rect.left(),
            local_y: pos.y - rect.top(),
            width: rect.width(),
            height: rect.height(),
        });
    } else if resp.clicked_by(PointerButton::Primary)
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let shift = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        events.push(ViewportEvent::Clicked {
            local_x: pos.x - rect.left(),
            local_y: pos.y - rect.top(),
            width: rect.width(),
            height: rect.height(),
            shift,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_square_to_quad_maps_corners_exactly() {
        let quad = [[10.0, 20.0], [50.0, 24.0], [44.0, 60.0], [6.0, 52.0]];
        for (i, &(u, v)) in [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].iter().enumerate() {
            let p = unit_square_to_quad(&quad, u, v);
            assert!(
                (p[0] - quad[i][0]).abs() < 1e-3 && (p[1] - quad[i][1]).abs() < 1e-3,
                "角 {i} 對應錯誤：{p:?}"
            );
        }
    }

    #[test]
    fn unit_square_to_quad_is_identity_on_unit_square() {
        let unit = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let p = unit_square_to_quad(&unit, 0.3, 0.7);
        assert!((p[0] - 0.3).abs() < 1e-5 && (p[1] - 0.7).abs() < 1e-5, "單位正方形應為恆等：{p:?}");
    }
}