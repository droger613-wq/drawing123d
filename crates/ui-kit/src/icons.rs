//! V16 工具列圖示圖集與「上圖示、下文字」工具按鈕（配色比照 V16 `styles.css`）。

use crate::icon_names::{CELL, COLS, NAMES};
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui,
};

const SHEET: &[u8] = include_bytes!("../assets/icons.png");

pub const TEXT: Color32 = Color32::from_rgb(34, 49, 63);
pub const HOVER_FILL: Color32 = Color32::from_rgb(234, 243, 253);
pub const HOVER_STROKE: Color32 = Color32::from_rgb(143, 182, 226);
pub const ACTIVE_FILL: Color32 = Color32::from_rgb(198, 224, 252);
pub const ACTIVE_STROKE: Color32 = Color32::from_rgb(95, 151, 214);

#[derive(Clone)]
pub struct Icons {
    tex: TextureHandle,
    rows: u32,
}

impl Icons {
    pub fn load(ctx: &Context) -> Self {
        let (size, rgba) = decode_sheet();
        let img = ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], &rgba);
        Self { tex: ctx.load_texture("d123-icons", img, TextureOptions::LINEAR), rows: size[1] / CELL }
    }

    /// 在指定矩形繪製圖示；找不到名稱時不繪製。
    pub fn paint(&self, ui: &Ui, rect: Rect, name: &str, alpha: f32) {
        if crate::anim_icons::paint(ui.painter(), rect, name, alpha) {
            return;
        }
        // 「變零件」不在圖集裡：圖集由 V16 的 icons.ts 以無頭瀏覽器產生
        // （tools/gen-icons.mjs，來源不在本 repo），改二進位 PNG 也無法經
        // GitHub 連接器推送；改以向量繪製，配色比照圖集（藍面、深藍描邊、
        // 橘色強調）。日後把 SVG 補進 V16 來源重新產生圖集時可移除此分支。
        if name == "make-part" {
            paint_make_part(ui, rect, alpha);
            return;
        }
        // 「爆炸圖」同理不在圖集裡（0.23.1 重設計）：原本借用四向
        // 箭頭的 "move" 圖示，看起來像移動工具；改向量繪製分解
        // 擴散感（中心方塊＋往外散開的碎片與箭頭，見 paint_exploded）。
        if name == "exploded" {
            paint_exploded(ui, rect, alpha);
            return;
        }
        // 「AI 畫圖」同理不在圖集裡（0.28.0）：向量繪製方塊＋星芒。
        if name == "ai-draw" {
            paint_ai_draw(ui, rect, alpha);
            return;
        }
        // 「網格造型」同理不在圖集裡（0.38.0 入口誤用不存在的
        // "mesh" 名稱而空白）：向量繪製網格立方體＋右下小 +／-，
        // 表示簡化／細分等增減面數的造型操作，中英共用同一圖示。
        if name == "mesh" {
            paint_mesh_modeling(ui, rect, alpha);
            return;
        }
        // 「剖面顯示」同理不在圖集裡（0.38.2）：原本借用測量尺
        // "measure" 圖示，看不出剖面；改向量繪製方塊被平面切開、
        // 橘紅矩形剖面輪廓（比照剖面顯示的截面填色與外框）。
        if name == "section" {
            paint_section(ui, rect, alpha);
            return;
        }
        // 「動畫」同理不在圖集裡：原本借用 "transform" 圖示，看起來像
        // 移動工具；改向量繪製球體沿方向箭頭前進、後方拖著速度線。
        if name == "motion" {
            paint_motion(ui, rect, alpha);
            return;
        }
        // 輔助線與量角器是建築CAD模式新增的工具，圖集裡沒有。
        if name == "construct" || name == "construct-angle" {
            paint_construct(ui, rect, name == "construct-angle", alpha);
            return;
        }
        // 「橡皮擦」是建築CAD模式新增的工具，圖集裡沒有。
        if name == "eraser" {
            paint_eraser(ui, rect, alpha);
            return;
        }
        // 「全部工具」：九宮格，圖集裡也沒有。
        if name == "all-tools" {
            paint_all_tools(ui, rect, alpha);
            return;
        }
        let Some(i) = NAMES.iter().position(|n| *n == name) else { return };
        let (col, row) = ((i as u32 % COLS) as f32, (i as u32 / COLS) as f32);
        let uv = Rect::from_min_max(
            pos2(col / COLS as f32, row / self.rows as f32),
            pos2((col + 1.0) / COLS as f32, (row + 1.0) / self.rows as f32),
        );
        ui.painter().image(self.tex.id(), rect, uv, Color32::WHITE.gamma_multiply(alpha));
    }
}

/// 「變零件」圖示的面：等角方塊（實體）＋右上後方一顆淡色副本
/// （變成可重複加入的零件／Instance），右下橘色加號徽章表示納入零件庫。
/// 回傳（多邊形頂點、填色）清單，座標落在 `rect` 內；先畫後方副本。
/// 等角方塊三面：頂面最亮、左面中間、右面最暗（比照圖集 box）。
/// `cx`／`cy`／`r` 是以圖示邊長為 1 的正規化座標。
fn cube_faces(rect: Rect, cx: f32, cy: f32, r: f32, cols: [Color32; 3]) -> Vec<(Vec<egui::Pos2>, Color32)> {
    let u = rect.width().min(rect.height());
    let at = |x: f32, y: f32| pos2(rect.left() + x * u, rect.top() + y * u);
    let (top, ur, lr, bot, ll, ul, c) = (
        at(cx, cy - r),
        at(cx + r * 0.87, cy - r * 0.5),
        at(cx + r * 0.87, cy + r * 0.5),
        at(cx, cy + r),
        at(cx - r * 0.87, cy + r * 0.5),
        at(cx - r * 0.87, cy - r * 0.5),
        at(cx, cy),
    );
    vec![
        (vec![top, ur, c, ul], cols[0]),
        (vec![ul, c, bot, ll], cols[1]),
        (vec![c, ur, lr, bot], cols[2]),
    ]
}

fn make_part_faces(rect: Rect, alpha: f32) -> Vec<(Vec<egui::Pos2>, Color32)> {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    let mut faces = Vec::new();
    faces.extend(cube_faces(rect, 0.60, 0.35, 0.29, [rgb(207, 228, 247), rgb(185, 214, 242), rgb(165, 199, 235)]));
    faces.extend(cube_faces(rect, 0.40, 0.55, 0.35, [rgb(169, 207, 238), rgb(106, 169, 224), rgb(74, 134, 197)]));
    faces
}

/// 「爆炸圖」圖示的面：中心一顆實心方塊，四角各一顆較小、較淡的
/// 碎片方塊往外散開（分解擴散感，與四向移動箭頭區分）。先畫碎片
/// 再畫中心；座標落在 `rect` 內，24px 下仍可辨識。
fn exploded_faces(rect: Rect, alpha: f32) -> Vec<(Vec<egui::Pos2>, Color32)> {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    let frag = [rgb(207, 228, 247), rgb(165, 199, 235), rgb(133, 176, 222)];
    let mut faces = Vec::new();
    for (cx, cy) in [(0.17, 0.17), (0.83, 0.17), (0.17, 0.83), (0.83, 0.83)] {
        faces.extend(cube_faces(rect, cx, cy, 0.13, frag));
    }
    faces.extend(cube_faces(
        rect,
        0.50,
        0.50,
        0.21,
        [rgb(169, 207, 238), rgb(106, 169, 224), rgb(74, 134, 197)],
    ));
    faces
}

fn paint_exploded(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let outline = Color32::from_rgb(29, 58, 95).gamma_multiply(alpha);
    let stroke = Stroke::new((u * 0.04).max(1.0), outline);
    for (pts, fill) in exploded_faces(rect, alpha) {
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, stroke));
    }
    // 中心往四角的橘色短箭頭：強調「往外散開」，與碎片同方向
    let arrow = Stroke::new((u * 0.055).max(1.0), Color32::from_rgb(243, 156, 44).gamma_multiply(alpha));
    let at = |x: f32, y: f32| pos2(rect.left() + x * u, rect.top() + y * u);
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let from = at(0.50 + sx * 0.16, 0.50 + sy * 0.16);
        let to = at(0.50 + sx * 0.27, 0.50 + sy * 0.27);
        ui.painter().line_segment([from, to], arrow);
        // 箭頭兩翼（沿對角方向往回張開）
        let back = vec2(-sx, -sy) * (u * 0.07);
        let side = vec2(-sy, sx) * (u * 0.045);
        ui.painter().line_segment([to, to + back + side], arrow);
        ui.painter().line_segment([to, to + back - side], arrow);
    }
}

fn paint_ai_draw(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let outline = Color32::from_rgb(29, 58, 95).gamma_multiply(alpha);
    let stroke = Stroke::new((u * 0.04).max(1.0), outline);
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    for (pts, fill) in cube_faces(rect, 0.42, 0.58, 0.32, [rgb(207, 228, 247), rgb(185, 214, 242), rgb(165, 199, 235)]) {
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, stroke));
    }
    // 右上四角星芒（橘色）：AI 產生
    let c = pos2(rect.left() + u * 0.76, rect.top() + u * 0.24);
    let (r, w) = (u * 0.20, u * 0.055);
    let star = vec![
        c + vec2(0.0, -r), c + vec2(w, -w), c + vec2(r, 0.0), c + vec2(w, w),
        c + vec2(0.0, r), c + vec2(-w, w), c + vec2(-r, 0.0), c + vec2(-w, -w),
    ];
    ui.painter().add(egui::Shape::convex_polygon(star, rgb(243, 156, 44), stroke));
}

/// 「網格造型」圖示的面：偏左上的等角立方體（右下留給 +／- 徽章）。
fn mesh_modeling_faces(rect: Rect, alpha: f32) -> Vec<(Vec<egui::Pos2>, Color32)> {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    cube_faces(rect, 0.42, 0.46, 0.36, [rgb(207, 228, 247), rgb(106, 169, 224), rgb(74, 134, 197)])
}

/// 立方體三面上的網格線段（每面兩條內線，三等分），座標落在 `rect` 內。
fn mesh_modeling_grid(rect: Rect) -> Vec<[egui::Pos2; 2]> {
    let mut segs = Vec::new();
    for (pts, _) in mesh_modeling_faces(rect, 1.0) {
        // 面頂點順序為四邊形 [a, b, c, d]：內線連接對邊的 1/3、2/3 點
        for t in [1.0 / 3.0, 2.0 / 3.0] {
            let lerp = |p: egui::Pos2, q: egui::Pos2| p + (q - p) * t;
            segs.push([lerp(pts[0], pts[1]), lerp(pts[3], pts[2])]);
            segs.push([lerp(pts[0], pts[3]), lerp(pts[1], pts[2])]);
        }
    }
    segs
}

fn paint_mesh_modeling(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let outline = Color32::from_rgb(29, 58, 95).gamma_multiply(alpha);
    let stroke = Stroke::new((u * 0.04).max(1.0), outline);
    for (pts, fill) in mesh_modeling_faces(rect, alpha) {
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, stroke));
    }
    // 面上的深藍網格線：與一般實體方塊區分，一看是三角網格
    let grid = Stroke::new((u * 0.03).max(0.75), outline.gamma_multiply(0.65));
    for seg in mesh_modeling_grid(rect) {
        ui.painter().line_segment(seg, grid);
    }
    // 右下小 +／- 徽章（橘 +、灰藍 -）：增減面數（細分／簡化）
    let badge = |cy: f32, fill: Color32, plus: bool| {
        let c = pos2(rect.left() + u * 0.82, rect.top() + u * cy);
        let r = u * 0.14;
        ui.painter().circle_filled(c, r, fill.gamma_multiply(alpha));
        ui.painter().circle_stroke(c, r, stroke);
        let mark = Stroke::new((u * 0.055).max(1.0), Color32::WHITE.gamma_multiply(alpha));
        let a = u * 0.07;
        ui.painter().line_segment([c + vec2(-a, 0.0), c + vec2(a, 0.0)], mark);
        if plus {
            ui.painter().line_segment([c + vec2(0.0, -a), c + vec2(0.0, a)], mark);
        }
    };
    badge(0.58, Color32::from_rgb(243, 156, 44), true);
    badge(0.86, Color32::from_rgb(95, 125, 158), false);
}

/// 「剖面顯示」圖示的面：等角方塊（被剖切的物件）。
fn section_faces(rect: Rect, alpha: f32) -> Vec<(Vec<egui::Pos2>, Color32)> {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    cube_faces(rect, 0.50, 0.52, 0.38, [rgb(207, 228, 247), rgb(106, 169, 224), rgb(74, 134, 197)])
}

/// 剖切平面：穿過方塊的直立矩形（透視下為平行四邊形），
/// 頂點落在 `rect` 內，上下超出方塊表示切面。
fn section_plane(rect: Rect) -> Vec<egui::Pos2> {
    let u = rect.width().min(rect.height());
    let at = |x: f32, y: f32| pos2(rect.left() + x * u, rect.top() + y * u);
    vec![at(0.36, 0.10), at(0.66, 0.24), at(0.66, 0.90), at(0.36, 0.76)]
}

fn paint_section(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let outline = Color32::from_rgb(29, 58, 95).gamma_multiply(alpha);
    let stroke = Stroke::new((u * 0.04).max(1.0), outline);
    for (pts, fill) in section_faces(rect, alpha) {
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, stroke));
    }
    // 橘紅矩形剖面：半透明橘填色＋粗橘紅外框，比照剖面顯示畫面
    let fill = Color32::from_rgba_unmultiplied(243, 130, 44, 110).gamma_multiply(alpha);
    let edge = Stroke::new(
        (u * 0.075).max(1.5),
        Color32::from_rgb(232, 84, 32).gamma_multiply(alpha),
    );
    ui.painter().add(egui::Shape::convex_polygon(section_plane(rect), fill, edge));
}

/// 「動畫」圖示的幾何：速度線（左側三條）、球心與半徑、箭身與箭頭。
struct MotionShapes {
    speed: [[egui::Pos2; 2]; 3],
    ball: (egui::Pos2, f32),
    shaft: [egui::Pos2; 2],
    head: Vec<egui::Pos2>,
}

fn motion_shapes(rect: Rect) -> MotionShapes {
    let u = rect.width().min(rect.height());
    let at = |x: f32, y: f32| pos2(rect.left() + x * u, rect.top() + y * u);
    MotionShapes {
        speed: [[at(0.12, 0.20), at(0.36, 0.20)], [at(0.04, 0.40), at(0.32, 0.40)], [at(0.16, 0.60), at(0.36, 0.60)]],
        ball: (at(0.68, 0.40), u * 0.28),
        shaft: [at(0.06, 0.83), at(0.76, 0.83)],
        head: vec![at(0.72, 0.70), at(0.98, 0.83), at(0.72, 0.96)],
    }
}

fn paint_motion(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    let shapes = motion_shapes(rect);
    let speed = Stroke::new((u * 0.08).max(1.5), rgb(74, 134, 197));
    for line in shapes.speed {
        ui.painter().line_segment(line, speed);
    }
    let (center, radius) = shapes.ball;
    ui.painter().circle(center, radius, rgb(106, 169, 224), Stroke::new((u * 0.05).max(1.0), rgb(29, 58, 95)));
    // 左上高光，讓圓看起來是球體
    ui.painter().circle_filled(center - vec2(radius * 0.32, radius * 0.32), radius * 0.34, rgb(222, 240, 253));
    let orange = rgb(243, 130, 44);
    ui.painter().line_segment(shapes.shaft, Stroke::new((u * 0.10).max(1.5), orange));
    ui.painter().add(egui::Shape::convex_polygon(shapes.head, orange, Stroke::NONE));
}

/// 「橡皮擦」：斜放的粉紅擦頭與白色套，下方一條被擦掉的線。
fn eraser_faces(rect: Rect, alpha: f32) -> Vec<(Vec<egui::Pos2>, Color32)> {
    let u = rect.width().min(rect.height());
    let at = |x: f32, y: f32| pos2(rect.left() + x * u, rect.top() + y * u);
    let rgb = |r, g, b| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    vec![
        (vec![at(0.42, 0.36), at(0.64, 0.12), at(0.92, 0.38), at(0.70, 0.62)], rgb(238, 243, 249)),
        (vec![at(0.14, 0.66), at(0.42, 0.36), at(0.70, 0.62), at(0.48, 0.86), at(0.34, 0.86)], rgb(240, 150, 142)),
    ]
}

fn paint_eraser(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let stroke = Stroke::new((u * 0.05).max(1.0), Color32::from_rgb(29, 58, 95).gamma_multiply(alpha));
    for (pts, fill) in eraser_faces(rect, alpha) {
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, stroke));
    }
    let y = rect.top() + u * 0.90;
    ui.painter().line_segment([pos2(rect.left() + u * 0.40, y), pos2(rect.left() + u * 0.94, y)], stroke);
}

/// 輔助線：一條邊和旁邊平行的虛線；量角器版把虛線轉開並加一段弧。
fn paint_construct(ui: &Ui, rect: Rect, angled: bool, alpha: f32) {
    let u = rect.width().min(rect.height());
    let at = |x: f32, y: f32| pos2(rect.left() + x * u, rect.top() + y * u);
    let solid = Stroke::new((u * 0.07).max(1.0), Color32::from_rgb(29, 58, 95).gamma_multiply(alpha));
    let dash = Stroke::new((u * 0.06).max(1.0), Color32::from_rgb(122, 92, 190).gamma_multiply(alpha));
    let accent = Stroke::new((u * 0.06).max(1.0), Color32::from_rgb(243, 156, 44).gamma_multiply(alpha));
    let (edge, line) = if angled {
        ([at(0.12, 0.84), at(0.92, 0.84)], [at(0.12, 0.84), at(0.78, 0.12)])
    } else {
        ([at(0.10, 0.70), at(0.66, 0.92)], [at(0.34, 0.10), at(0.92, 0.33)])
    };
    ui.painter().line_segment(edge, solid);
    ui.painter().extend(egui::Shape::dashed_line(&line, dash, u * 0.13, u * 0.08));
    if angled {
        let arc = (0..=8).map(|i| {
            let t = i as f32 / 8.0 * 0.83;
            at(0.12 + 0.46 * t.cos(), 0.84 - 0.46 * t.sin())
        });
        ui.painter().add(egui::Shape::line(arc.collect(), accent));
    } else {
        ui.painter().line_segment([at(0.40, 0.78), at(0.60, 0.26)], accent);
    }
}

fn paint_all_tools(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let color = Color32::from_rgb(47, 111, 208).gamma_multiply(alpha);
    for i in 0..9 {
        let c = rect.center() + vec2((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0) * (u * 0.30);
        ui.painter().rect_filled(Rect::from_center_size(c, vec2(u, u) * 0.20), CornerRadius::same(1), color);
    }
}

fn paint_make_part(ui: &Ui, rect: Rect, alpha: f32) {
    let u = rect.width().min(rect.height());
    let outline = Color32::from_rgb(29, 58, 95).gamma_multiply(alpha);
    let stroke = Stroke::new((u * 0.04).max(1.0), outline);
    for (pts, fill) in make_part_faces(rect, alpha) {
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, stroke));
    }
    // 橘色加號徽章（右下）
    let c = pos2(rect.left() + u * 0.80, rect.top() + u * 0.80);
    let r = u * 0.175;
    ui.painter().circle_filled(c, r, Color32::from_rgb(243, 156, 44).gamma_multiply(alpha));
    ui.painter().circle_stroke(c, r, stroke);
    let plus = Stroke::new((u * 0.07).max(1.0), Color32::WHITE.gamma_multiply(alpha));
    let a = u * 0.09;
    ui.painter().line_segment([c + vec2(-a, 0.0), c + vec2(a, 0.0)], plus);
    ui.painter().line_segment([c + vec2(0.0, -a), c + vec2(0.0, a)], plus);
}

fn decode_sheet() -> ([u32; 2], Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(SHEET));
    let mut reader = decoder.read_info().expect("內建圖示圖集格式錯誤");
    let mut buf = vec![0; reader.output_buffer_size().expect("內建圖示圖集過大")];
    let info = reader.next_frame(&mut buf).expect("內建圖示圖集解碼失敗");
    assert_eq!(info.color_type, png::ColorType::Rgba, "內建圖示圖集必須為 RGBA");
    buf.truncate(info.buffer_size());
    ([info.width, info.height], buf)
}

/// 工具按鈕外觀設定。
pub struct Tile<'a> {
    pub icon: &'a str,
    pub label: &'a str,
    pub caret: bool,
    pub active: bool,
    pub enabled: bool,
    pub icon_size: f32,
    pub min_width: f32,
    /// 標籤字體大小；窄寬情境列縮小以塞下全部 tile（預設 12）。
    pub font_size: f32,
}

/// 上方圖示、下方文字的工具按鈕。停用時仍可顯示提示文字。
pub fn tool_tile(ui: &mut Ui, icons: &Icons, t: Tile<'_>) -> Response {
    let font = FontId::proportional(t.font_size);
    let color = if t.enabled { TEXT } else { TEXT.gamma_multiply(0.38) };
    let galley = ui.painter().layout_no_wrap(t.label.to_owned(), font, color);
    let caret_w = if t.caret { 9.0 } else { 0.0 };
    let width = (galley.size().x + caret_w + 8.0).max(t.min_width);
    let height = t.icon_size + t.font_size + 10.0;
    let sense = if t.enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), sense);

    let hovered = t.enabled && resp.hovered();
    if t.active || hovered {
        let (fill, stroke) = if t.active { (ACTIVE_FILL, ACTIVE_STROKE) } else { (HOVER_FILL, HOVER_STROKE) };
        ui.painter().rect(rect, CornerRadius::same(5), fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
    }
    let icon_rect = Rect::from_min_size(
        pos2(rect.center().x - t.icon_size * 0.5, rect.top() + 3.0),
        vec2(t.icon_size, t.icon_size),
    );
    icons.paint(ui, icon_rect, t.icon, if t.enabled { 1.0 } else { 0.38 });

    let text_pos = pos2(rect.center().x - (galley.size().x + caret_w) * 0.5, icon_rect.bottom() + 1.0);
    let text_w = galley.size().x;
    let text_h = galley.size().y;
    ui.painter().galley(text_pos, galley, color);
    if t.caret {
        let c = pos2(text_pos.x + text_w + 5.5, text_pos.y + text_h * 0.55);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![c + vec2(-3.0, -1.5), c + vec2(3.0, -1.5), c + vec2(0.0, 2.5)],
            color.gamma_multiply(0.75),
            Stroke::NONE,
        ));
    }
    resp
}

/// 實色底、白字的上圖示下文字按鈕，用在工具列的主要動作。
pub fn accent_tile(ui: &mut Ui, icons: &Icons, t: Tile<'_>, fill: Color32) -> Response {
    let font = FontId::proportional(t.font_size);
    let galley = ui.painter().layout_no_wrap(t.label.to_owned(), font, Color32::WHITE);
    let size = vec2((galley.size().x + 12.0).max(t.min_width), t.icon_size + t.font_size + 10.0);
    let sense = if t.enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let alpha = match (t.enabled, resp.hovered()) {
        (false, _) => 0.38,
        (true, true) => 0.85,
        (true, false) => 1.0,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), fill.gamma_multiply(alpha));
    let icon_rect = Rect::from_min_size(
        pos2(rect.center().x - t.icon_size * 0.5, rect.top() + 3.0),
        vec2(t.icon_size, t.icon_size),
    );
    icons.paint(ui, icon_rect, t.icon, 1.0);
    let text_pos = pos2(rect.center().x - galley.size().x * 0.5, icon_rect.bottom() + 1.0);
    ui.painter().galley(text_pos, galley, Color32::WHITE);
    resp
}

/// 只有圖示的方形按鈕（右側視角控制列）。
pub fn icon_button(ui: &mut Ui, icons: &Icons, icon: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    if active || resp.hovered() {
        let (fill, stroke) = if active { (ACTIVE_FILL, ACTIVE_STROKE) } else { (HOVER_FILL, HOVER_STROKE) };
        ui.painter().rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
    }
    icons.paint(ui, Rect::from_center_size(rect.center(), vec2(26.0, 26.0)), icon, 1.0);
    resp
}

/// 直立工具列的小圖示按鈕；`name` 給螢幕閱讀與測試用，畫面上只有圖示。
pub fn compact_icon_button(ui: &mut Ui, icons: &Icons, icon: &str, name: &str, active: bool, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), sense);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, name));
    if active || (enabled && resp.hovered()) {
        let (fill, stroke) = if active { (ACTIVE_FILL, ACTIVE_STROKE) } else { (HOVER_FILL, HOVER_STROKE) };
        ui.painter().rect(rect, CornerRadius::same(5), fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
    }
    let alpha = if enabled { 1.0 } else { 0.38 };
    icons.paint(ui, Rect::from_center_size(rect.center(), vec2(22.0, 22.0)), icon, alpha);
    resp
}

/// 彈出選單的一列：圖示、文字、右側快速鍵或勾選記號。
pub fn menu_row(ui: &mut Ui, icons: &Icons, icon: &str, label: &str, hint: &str, checked: bool, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(208.0, 30.0), sense);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, checked, label));
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), HOVER_FILL);
    }
    let color = if enabled { TEXT } else { TEXT.gamma_multiply(0.38) };
    if !icon.is_empty() {
        let r = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(20.0, 20.0));
        icons.paint(ui, r, icon, if enabled { 1.0 } else { 0.38 });
    }
    ui.painter().text(pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(13.0), color);
    let right = pos2(rect.right() - 10.0, rect.center().y);
    if checked {
        let c = right + vec2(-6.0, 0.0);
        let s = Stroke::new(2.0, Color32::from_rgb(29, 111, 208));
        ui.painter().line_segment([c + vec2(-4.0, 0.0), c + vec2(-1.0, 3.5)], s);
        ui.painter().line_segment([c + vec2(-1.0, 3.5), c + vec2(5.0, -4.0)], s);
    } else if !hint.is_empty() {
        ui.painter().text(right, Align2::RIGHT_CENTER, hint, FontId::proportional(11.0), Color32::from_rgb(128, 144, 163));
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_covers_every_icon_name() {
        let (size, rgba) = decode_sheet();
        assert_eq!(size[0], COLS * CELL);
        assert!(NAMES.len() as u32 <= COLS * (size[1] / CELL));
        assert_eq!(rgba.len(), (size[0] * size[1] * 4) as usize);
    }

    #[test]
    fn exploded_faces_stay_inside_rect() {
        // 向量圖示在下拉選單以 20–24px 繪製，頂點不得溢出圖示矩形
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(24.0, 24.0));
        let faces = exploded_faces(rect, 1.0);
        assert_eq!(faces.len(), 15, "四角碎片＋中心方塊各三面");
        for (pts, _) in &faces {
            assert_eq!(pts.len(), 4);
            for p in pts {
                assert!(rect.expand(0.01).contains(*p), "{p:?} 超出 {rect:?}");
            }
        }
    }

    #[test]
    fn eraser_faces_stay_inside_rect() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(22.0, 22.0));
        for (pts, _) in eraser_faces(rect, 1.0) {
            for p in pts {
                assert!(rect.contains(p), "{p:?} 超出 {rect:?}");
            }
        }
    }

    #[test]
    fn mesh_modeling_faces_and_grid_stay_inside_rect() {
        // 向量圖示在工具列以 24px 繪製，頂點與網格線不得溢出圖示矩形
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(24.0, 24.0));
        let faces = mesh_modeling_faces(rect, 1.0);
        assert_eq!(faces.len(), 3, "等角立方體三面");
        for (pts, _) in &faces {
            for p in pts {
                assert!(rect.expand(0.01).contains(*p), "{p:?} 超出 {rect:?}");
            }
        }
        let grid = mesh_modeling_grid(rect);
        assert_eq!(grid.len(), 12, "三面各四條內線");
        for seg in &grid {
            for p in seg {
                assert!(rect.expand(0.01).contains(*p), "{p:?} 超出 {rect:?}");
            }
        }
    }

    #[test]
    fn motion_shapes_stay_inside_rect() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(24.0, 24.0));
        let s = motion_shapes(rect);
        let (center, r) = s.ball;
        let points = s.speed.iter().flatten().chain(&s.shaft).chain(&s.head).copied();
        for p in points.chain([center - vec2(r, r), center + vec2(r, r)]) {
            assert!(rect.expand(0.01).contains(p), "{p:?} 超出 {rect:?}");
        }
    }

    #[test]
    fn section_faces_and_plane_stay_inside_rect() {
        // 向量圖示在工具列以 24px 繪製，方塊與剖面矩形不得溢出圖示矩形
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(24.0, 24.0));
        let faces = section_faces(rect, 1.0);
        assert_eq!(faces.len(), 3, "等角方塊三面");
        for (pts, _) in &faces {
            for p in pts {
                assert!(rect.expand(0.01).contains(*p), "{p:?} 超出 {rect:?}");
            }
        }
        let plane = section_plane(rect);
        assert_eq!(plane.len(), 4, "矩形剖面四頂點");
        for p in &plane {
            assert!(rect.expand(0.01).contains(*p), "{p:?} 超出 {rect:?}");
        }
    }

    #[test]
    fn make_part_faces_stay_inside_rect() {
        // 向量圖示在情境工具列以 24px 繪製，頂點不得溢出圖示矩形
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(24.0, 24.0));
        let faces = make_part_faces(rect, 1.0);
        assert_eq!(faces.len(), 6, "後方副本＋前方方塊各三面");
        for (pts, _) in &faces {
            assert_eq!(pts.len(), 4);
            for p in pts {
                assert!(rect.expand(0.01).contains(*p), "{p:?} 超出 {rect:?}");
            }
        }
    }
}
